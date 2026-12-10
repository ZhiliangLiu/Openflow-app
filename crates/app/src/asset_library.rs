use std::collections::HashSet;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;
use types::CancellationToken;
use uuid::Uuid;
use workspace::{
    DirectoryPageRequest, EntryType, Workspace, WorkspacePath, WorkspaceRoot, WriteMode,
};

use crate::tasks::{TaskDescriptor, TaskRetryInput};
use crate::*;

const MAX_ASSETS: usize = 5000;
const MAX_IMPORT_BYTES: u64 = 100 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AssetPath(String);

impl AssetPath {
    pub fn root() -> Self {
        Self(String::new())
    }

    pub fn parse(text: &str) -> Result<Self, AppError> {
        WorkspacePath::parse(text).map_err(AppError::from)?;
        Ok(Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub(crate) fn workspace_path(&self) -> Result<WorkspacePath, AppError> {
        WorkspacePath::parse(&self.0).map_err(AppError::from)
    }
}

impl AppHandle {
    pub async fn list_assets(
        &self,
        directory: &AssetPath,
        query: AssetQuery,
    ) -> Result<AssetPage, AppError> {
        let handle = self.clone();
        let directory = directory.clone();
        self.on_runtime(async move { handle.list_assets_in_runtime(&directory, query).await })
            .await
    }

    async fn list_assets_in_runtime(
        &self,
        directory: &AssetPath,
        query: AssetQuery,
    ) -> Result<AssetPage, AppError> {
        let (_, workspace) = self.asset_workspace().await?;
        let path = directory.workspace_path()?;
        if let Some(text) = query.text.as_deref().filter(|text| !text.trim().is_empty()) {
            let mut request = DirectoryPageRequest::new(50).with_query(text);
            if let Some(cursor) = &query.cursor {
                let parsed = workspace::DirectoryCursor::parse(cursor.as_str())
                    .map_err(|_| app_error("app.stale_cursor"))?;
                request = request.with_cursor(parsed);
            }
            let page = workspace
                .list_page(&path, &request, &CancellationToken::new())
                .await
                .map_err(|error| match error {
                    WorkspaceError::StaleCursor => app_error("app.stale_cursor"),
                    other => other.into(),
                })?;
            let mut entries = Vec::new();
            for entry in page.entries() {
                if entry.entry_type() != EntryType::File {
                    continue;
                }
                if let Some(entry) = asset_entry(&workspace, entry.path(), &query.types).await? {
                    entries.push(entry);
                }
            }
            return Ok(AssetPage {
                entries,
                next: page
                    .next()
                    .map(|cursor| AssetCursor(cursor.as_str().to_owned())),
                truncated: false,
            });
        }
        let mut entries = workspace.list(&path).await?;
        entries.sort_by(|left, right| left.path().as_str().cmp(right.path().as_str()));
        let mut page = Vec::new();
        let mut truncated = false;
        for entry in entries {
            if page.len() >= MAX_ASSETS {
                truncated = true;
                break;
            }
            if let Some(entry) = asset_entry(&workspace, entry.path(), &query.types).await? {
                page.push(entry);
            }
        }
        page.sort_by(|left, right| compare_assets(left, right, query.sort));
        Ok(AssetPage {
            entries: page,
            next: None,
            truncated,
        })
    }

    pub async fn asset_file_source(&self, path: &AssetPath) -> Result<AssetFileSource, AppError> {
        let handle = self.clone();
        let path = path.clone();
        self.on_runtime(async move { handle.asset_file_source_in_runtime(&path).await })
            .await
    }

    async fn asset_file_source_in_runtime(
        &self,
        path: &AssetPath,
    ) -> Result<AssetFileSource, AppError> {
        let (root, workspace) = self.asset_workspace().await?;
        let target = path.workspace_path()?;
        let info = match workspace.stat(&target).await {
            Ok(Some(info)) => info,
            Ok(None) | Err(WorkspaceError::NotFound) => return Err(app_error("app.not_found")),
            Err(error) => return Err(error.into()),
        };
        if info.entry_type() != EntryType::File {
            return Err(WorkspaceError::UnsupportedEntry.into());
        }
        Ok(AssetFileSource {
            path: path.clone(),
            absolute_path: root.path().join(target.as_str()),
            size: info.size(),
            mime_type: mime_type_for_path(target.as_str()).to_owned(),
            modified_ms: system_time_ms(info.modified()),
        })
    }

    pub fn import_assets(
        &self,
        sources: Vec<PathBuf>,
        directory: AssetPath,
    ) -> Result<TaskHandle<AssetImportReport>, AppError> {
        self.state().available()?;
        let name = match sources.as_slice() {
            [source] => source
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_default()
                .to_owned(),
            _ => String::new(),
        };
        let descriptor = TaskDescriptor::new(TaskType::AssetImport)
            .named(name)
            .with_source(TaskSource::default().with_asset(directory.clone()))
            .with_retry(TaskRetryInput::AssetImport {
                sources: sources.clone(),
                directory: directory.clone(),
            });
        let registration =
            self.register_task_with(TaskId::new(), None, TaskState::Queued, descriptor, None);
        let (result_tx, result_rx) = tokio::sync::oneshot::channel();
        let handle = self.make_task_handle(&registration, result_rx);
        let task_id = registration.task_id.clone();
        let execution_id = registration.execution_id;
        let cancel = registration.cancel.clone();
        let app = self.clone();
        self.0.runtime.spawn(async move {
            let mut report = AssetImportReport {
                imported: Vec::new(),
                failed: Vec::new(),
            };
            if cancel.is_cancelled()
                || !app.update_task_state(&task_id, execution_id, TaskState::Running, None)
            {
                app.finish_task_execution(&task_id, execution_id, TaskState::Cancelled);
                drop(result_tx.send(Ok(report)));
                return;
            }
            let workspace = match app.asset_workspace().await {
                Ok((_, workspace)) => workspace,
                Err(error) => {
                    app.finish_task_execution(
                        &task_id,
                        execution_id,
                        TaskState::Failed(error.clone()),
                    );
                    drop(result_tx.send(Err(error)));
                    return;
                }
            };
            let base = match directory.workspace_path() {
                Ok(path) => path,
                Err(error) => {
                    app.finish_task_execution(
                        &task_id,
                        execution_id,
                        TaskState::Failed(error.clone()),
                    );
                    drop(result_tx.send(Err(error)));
                    return;
                }
            };
            let mut cancelled = false;
            for source in sources {
                if cancel.is_cancelled() {
                    cancelled = true;
                    break;
                }
                let Some(file_name) = source.file_name().and_then(|name| name.to_str()) else {
                    report.failed.push((source, app_error("app.invalid_path")));
                    continue;
                };
                match tokio::fs::metadata(&source).await {
                    Ok(metadata) if metadata.len() > MAX_IMPORT_BYTES => {
                        report
                            .failed
                            .push((source, WorkspaceError::FileTooLarge.into()));
                        continue;
                    }
                    Ok(_) => {}
                    Err(error) => {
                        report.failed.push((source, app_io_error(error)));
                        continue;
                    }
                }
                let mut attempt = 0usize;
                let mut imported = None;
                while attempt < 1000 {
                    let name = if attempt == 0 {
                        file_name.to_owned()
                    } else {
                        suffixed_name(file_name, attempt)
                    };
                    let Ok(target) = base.join(&name) else {
                        break;
                    };
                    match workspace.import_external(&source, &target, &cancel).await {
                        Ok(_) => {
                            imported = AssetPath::parse(target.as_str()).ok();
                            break;
                        }
                        Err(WorkspaceError::AlreadyExists) => {
                            attempt += 1;
                        }
                        Err(WorkspaceError::Cancelled) => {
                            cancelled = true;
                            break;
                        }
                        Err(error) => {
                            report.failed.push((source.clone(), error.into()));
                            break;
                        }
                    }
                }
                if let Some(path) = imported {
                    report.imported.push(path);
                }
            }
            let terminal = if cancelled {
                TaskState::Cancelled
            } else {
                TaskState::Succeeded
            };
            if matches!(&terminal, TaskState::Succeeded) {
                let result = TaskResult::media(
                    report
                        .imported
                        .iter()
                        .map(|path| {
                            TaskResultMedia::asset(path.clone(), asset_type_for_path(path.as_str()))
                        })
                        .collect(),
                );
                if !result.is_empty() && !app.set_task_result(&task_id, execution_id, result) {
                    logging::warn!(task_id = %task_id, "asset import result was not recorded");
                }
            }
            app.finish_task_execution(&task_id, execution_id, terminal);
            logging::info!(
                task_id = %task_id,
                imported = report.imported.len(),
                failed = report.failed.len(),
                "assets imported"
            );
            drop(result_tx.send(Ok(report)));
        });
        Ok(handle)
    }

    pub async fn create_asset_directory(&self, path: &AssetPath) -> Result<(), AppError> {
        let handle = self.clone();
        let path = path.clone();
        self.on_runtime(async move { handle.create_asset_directory_in_runtime(&path).await })
            .await
    }

    async fn create_asset_directory_in_runtime(&self, path: &AssetPath) -> Result<(), AppError> {
        let (_, workspace) = self.asset_workspace().await?;
        let target = path.workspace_path()?;
        if target.as_str().is_empty() {
            return Err(WorkspaceError::Protected.into());
        }
        workspace.create_directory(&target).await?;
        Ok(())
    }

    pub async fn rename_asset(&self, from: &AssetPath, to: &AssetPath) -> Result<(), AppError> {
        let handle = self.clone();
        let from = from.clone();
        let to = to.clone();
        self.on_runtime(async move { handle.rename_asset_in_runtime(&from, &to).await })
            .await
    }

    async fn rename_asset_in_runtime(
        &self,
        from: &AssetPath,
        to: &AssetPath,
    ) -> Result<(), AppError> {
        let (_, workspace) = self.asset_workspace().await?;
        let from = from.workspace_path()?;
        let to_path = to.workspace_path()?;
        if from.as_str().is_empty() || to_path.as_str().is_empty() {
            return Err(WorkspaceError::Protected.into());
        }
        let from_lower = from.as_str().to_lowercase();
        let to_lower = to_path.as_str().to_lowercase();
        if to_lower == from_lower || to_lower.starts_with(&format!("{from_lower}/")) {
            return Err(app_error("app.asset_move_into_self"));
        }
        workspace.rename(&from, &to_path).await?;
        Ok(())
    }

    pub async fn delete_asset(&self, path: &AssetPath, recursive: bool) -> Result<(), AppError> {
        let handle = self.clone();
        let path = path.clone();
        self.on_runtime(async move { handle.delete_asset_in_runtime(&path, recursive).await })
            .await
    }

    async fn delete_asset_in_runtime(
        &self,
        path: &AssetPath,
        recursive: bool,
    ) -> Result<(), AppError> {
        let (_, workspace) = self.asset_workspace().await?;
        let target = path.workspace_path()?;
        if target.as_str().is_empty() {
            return Err(WorkspaceError::Protected.into());
        }
        let deletion = workspace.prepare_deletion(&target, recursive).await?;
        workspace.remove(deletion.confirmed_by_user()).await?;
        Ok(())
    }

    pub async fn add_asset_to_canvas(
        &self,
        canvas: &CanvasId,
        assets: Vec<AssetPath>,
        position: Point,
    ) -> Result<CanvasImportReport, AppError> {
        let handle = self.clone();
        let canvas = *canvas;
        self.on_runtime(async move {
            handle
                .add_asset_to_canvas_in_runtime(&canvas, assets, position)
                .await
        })
        .await
    }

    async fn add_asset_to_canvas_in_runtime(
        &self,
        canvas: &CanvasId,
        assets: Vec<AssetPath>,
        position: Point,
    ) -> Result<CanvasImportReport, AppError> {
        let (_, asset_workspace) = self.asset_workspace().await?;
        let mut files = Vec::new();
        for asset in assets {
            let path = asset.workspace_path()?;
            let bytes = asset_workspace
                .read(&path, &CancellationToken::new())
                .await?
                .into_parts()
                .0;
            files.push(CanvasSource {
                name: path
                    .as_str()
                    .rsplit('/')
                    .next()
                    .unwrap_or(path.as_str())
                    .to_owned(),
                bytes,
            });
        }
        self.import_canvas_sources(canvas, files, position).await
    }

    pub async fn import_files_to_canvas(
        &self,
        canvas: &CanvasId,
        sources: Vec<PathBuf>,
        position: Point,
    ) -> Result<CanvasImportReport, AppError> {
        let handle = self.clone();
        let canvas = *canvas;
        self.on_runtime(async move {
            handle
                .import_files_to_canvas_in_runtime(&canvas, sources, position)
                .await
        })
        .await
    }

    async fn import_files_to_canvas_in_runtime(
        &self,
        canvas: &CanvasId,
        sources: Vec<PathBuf>,
        position: Point,
    ) -> Result<CanvasImportReport, AppError> {
        let mut files = Vec::new();
        for source in sources {
            let Some(name) = source.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            let bytes = tokio::fs::read(&source).await.map_err(app_io_error)?;
            files.push(CanvasSource {
                name: name.to_owned(),
                bytes,
            });
        }
        self.import_canvas_sources(canvas, files, position).await
    }

    async fn import_canvas_sources(
        &self,
        canvas: &CanvasId,
        files: Vec<CanvasSource>,
        position: Point,
    ) -> Result<CanvasImportReport, AppError> {
        let project_workspace = {
            let state = self.state();
            state.project()?.workspace.clone()
        };
        let slot = self.canvas_slot(canvas)?;
        let view = slot.shared_view();
        let available = view
            .document()
            .nodes()
            .iter()
            .filter_map(|node| node.node_type().map(str::to_owned))
            .collect::<HashSet<_>>();
        let mut commands = Vec::new();
        let mut nodes = Vec::new();
        let mut failed = Vec::new();
        let mut copied = Vec::new();
        for (index, file) in files.into_iter().enumerate() {
            let Some(kind) = canvas_kind(&file.name, &file.bytes) else {
                failed.push((file.name, app_error("app.asset_unsupported_type")));
                continue;
            };
            let node_type = format!("remote-{kind}Node");
            if !available.is_empty() && !available.contains(&node_type) {
                failed.push((file.name, app_error("app.node_type_unavailable")));
                continue;
            }
            let id = NodeId::new();
            let offset = index as f64 * 32.0;
            let data = if kind == "text" {
                let Ok(text) = String::from_utf8(file.bytes) else {
                    failed.push((file.name, app_error("app.unsupported_text_encoding")));
                    continue;
                };
                serde_json::json!({"label": file.name, "textSnapshot": text})
            } else {
                let extension = file
                    .name
                    .rsplit_once('.')
                    .map(|(_, extension)| extension)
                    .unwrap_or("bin");
                let directory = match WorkspacePath::parse(&format!("assets/{id}")) {
                    Ok(path) => path,
                    Err(error) => {
                        failed.push((file.name, error.into()));
                        continue;
                    }
                };
                if let Err(error) = project_workspace.create_directory(&directory).await {
                    failed.push((file.name, error.into()));
                    continue;
                }
                let target = match WorkspacePath::parse(&format!(
                    "assets/{id}/{}.{extension}",
                    Uuid::new_v4()
                )) {
                    Ok(path) => path,
                    Err(error) => {
                        failed.push((file.name, error.into()));
                        continue;
                    }
                };
                if let Err(error) = project_workspace
                    .write(&target, &file.bytes, WriteMode::CreateNew)
                    .await
                {
                    failed.push((file.name, error.into()));
                    continue;
                }
                copied.push(target.clone());
                let data_type = match kind {
                    "image" => "IMAGE",
                    "audio" => "AUDIO",
                    _ => "VIDEO",
                };
                serde_json::json!({
                    "label": file.name,
                    "outputs": {
                        kind: {
                            "dataType": data_type,
                            "value": {
                                "url": target.as_str(),
                                "mimeType": mime_type_for_path(&file.name),
                            }
                        }
                    }
                })
            };
            commands.push(CanvasCommand::AddNode {
                id: Some(id.clone()),
                node_type,
                position: Point::new(position.x() + offset, position.y() + offset)
                    .map_err(AppError::from)?,
                data,
                parent: None,
            });
            nodes.push(id);
        }
        if commands.is_empty() {
            return Err(failed
                .into_iter()
                .next()
                .map(|(_, error)| error)
                .unwrap_or_else(|| app_error("app.asset_unsupported_type")));
        }
        let change = self
            .apply_canvas(canvas, CanvasCommand::Batch { commands })
            .await;

        let change = match change {
            Ok(change) => Some(change),
            Err(error) => {
                for path in &copied {
                    if let Ok(deletion) = project_workspace.prepare_deletion(path, false).await
                        && let Err(error) =
                            project_workspace.remove(deletion.confirmed_by_user()).await
                    {
                        logging::warn!(
                            error.code = %error.code(),
                            "canvas import cleanup failed"
                        );
                    }
                }
                return Err(error);
            }
        };
        Ok(CanvasImportReport {
            change,
            nodes,
            failed,
        })
    }

    pub async fn save_selection_to_assets(
        &self,
        canvas: &CanvasId,
        request: SaveToAssets,
    ) -> Result<AssetSaveReport, AppError> {
        let handle = self.clone();
        let canvas = *canvas;
        self.on_runtime(async move {
            handle
                .save_selection_to_assets_in_runtime(&canvas, request)
                .await
        })
        .await
    }

    async fn save_selection_to_assets_in_runtime(
        &self,
        canvas: &CanvasId,
        request: SaveToAssets,
    ) -> Result<AssetSaveReport, AppError> {
        let (_, asset_workspace) = self.asset_workspace().await?;
        let (project_workspace, view) = {
            let state = self.state();
            let project = state.project()?;
            let slot = Arc::clone(state.canvas(canvas)?);
            (project.workspace.clone(), slot.shared_view())
        };
        let directory = request.directory.workspace_path()?;
        let mut saved = Vec::new();
        let mut failed = Vec::new();
        for node_id in &request.nodes {
            let Some(node) = view.document().node(node_id) else {
                failed.push((node_id.to_string(), app_error("app.not_found")));
                continue;
            };
            let outputs = node_outputs(node);
            let selected = match &request.output_id {
                Some(output_id) => outputs
                    .into_iter()
                    .filter(|output| &output.id == output_id)
                    .collect::<Vec<_>>(),
                None => outputs,
            };
            for output in selected {
                let Some((bytes, extension)) = output_bytes(&project_workspace, &output).await
                else {
                    failed.push((output.name, app_error("app.node_input_missing")));
                    continue;
                };
                let base = if request.output_id.is_some() {
                    request.file_name.clone().unwrap_or_else(|| {
                        format!("{}{}", sanitize_file_name(&node_label(node)), extension)
                    })
                } else {
                    format!("{}{}", sanitize_file_name(&node_label(node)), extension)
                };
                let mut attempt = 0usize;
                let mut stored = None;
                while attempt < 1000 {
                    let name = if attempt == 0 {
                        base.clone()
                    } else {
                        suffixed_name(&base, attempt + 1)
                    };
                    let Ok(target) = directory.join(&name) else {
                        break;
                    };
                    match asset_workspace
                        .write(&target, &bytes, WriteMode::CreateNew)
                        .await
                    {
                        Ok(_) => {
                            stored = AssetPath::parse(target.as_str()).ok();
                            break;
                        }
                        Err(WorkspaceError::AlreadyExists) => attempt += 1,
                        Err(error) => {
                            failed.push((name, error.into()));
                            break;
                        }
                    }
                }
                if let Some(path) = stored {
                    saved.push(path);
                }
            }
        }
        logging::info!(
            saved = saved.len(),
            failed = failed.len(),
            "selection saved to assets"
        );
        Ok(AssetSaveReport { saved, failed })
    }

    async fn asset_workspace(&self) -> Result<(WorkspaceRoot, Workspace), AppError> {
        let data_root = WorkspaceRoot::open_or_create(&self.0.data_directory).await?;
        let data = Workspace::new(data_root);
        let assets = WorkspacePath::parse("assets")?;
        data.create_directory(&assets).await?;
        let root = data.open_directory_root(&assets).await?;
        Ok((root.clone(), Workspace::new(root)))
    }
}

struct CanvasSource {
    name: String,
    bytes: Vec<u8>,
}

struct SavedOutput {
    id: String,
    name: String,
    data_type: String,
    value: Option<Value>,
    text_path: Option<String>,
}

fn node_label(node: &canvas::Node) -> String {
    node.label()
        .filter(|label| !label.trim().is_empty())
        .unwrap_or(node.id().as_str())
        .to_owned()
}

fn node_outputs(node: &canvas::Node) -> Vec<SavedOutput> {
    let mut outputs: Vec<SavedOutput> = Vec::new();
    let Some(data) = node.data().and_then(Value::as_object) else {
        return outputs;
    };
    if let Some(values) = data.get("outputs").and_then(Value::as_object) {
        for (id, output) in values {
            let Some(object) = output.as_object() else {
                continue;
            };
            let Some(data_type) = object.get("dataType").and_then(Value::as_str) else {
                continue;
            };
            outputs.push(SavedOutput {
                id: id.clone(),
                name: id.clone(),
                data_type: data_type.to_owned(),
                value: object.get("value").cloned(),
                text_path: None,
            });
        }
    }
    if outputs.is_empty() && node.node_type() == Some("remote-textNode") {
        if let Some(text) = data.get("textSnapshot").and_then(Value::as_str) {
            outputs.push(SavedOutput {
                id: "text".to_owned(),
                name: "文本输出".to_owned(),
                data_type: "STRING".to_owned(),
                value: Some(Value::String(text.to_owned())),
                text_path: None,
            });
        } else if let Some(path) = data.get("textPath").and_then(Value::as_str) {
            outputs.push(SavedOutput {
                id: "text".to_owned(),
                name: "文本输出".to_owned(),
                data_type: "STRING".to_owned(),
                value: None,
                text_path: Some(path.to_owned()),
            });
        }
    }
    outputs
}

async fn output_bytes(workspace: &Workspace, output: &SavedOutput) -> Option<(Vec<u8>, String)> {
    if output.data_type == "STRING" {
        if let Some(Value::String(text)) = &output.value {
            return Some((text.as_bytes().to_vec(), ".txt".to_owned()));
        }
        let path = WorkspacePath::parse(output.text_path.as_deref()?).ok()?;
        let content = workspace
            .read(&path, &CancellationToken::new())
            .await
            .ok()?;
        return Some((content.into_parts().0, ".txt".to_owned()));
    }
    let value = output.value.as_ref()?;
    if let Some(url) = value.get("url").and_then(Value::as_str) {
        let path = WorkspacePath::parse(url).ok()?;
        let content = workspace
            .read(&path, &CancellationToken::new())
            .await
            .ok()?;
        let extension = url
            .rsplit_once('.')
            .map(|(_, extension)| format!(".{extension}"))
            .unwrap_or_else(|| ".bin".to_owned());
        return Some((content.into_parts().0, extension));
    }
    Some((serde_json::to_vec(value).ok()?, ".json".to_owned()))
}

async fn asset_entry(
    workspace: &Workspace,
    path: &WorkspacePath,
    filter: &AssetTypeFilter,
) -> Result<Option<AssetEntry>, AppError> {
    let info = match workspace.stat(path).await {
        Ok(Some(info)) => info,
        Ok(None) | Err(WorkspaceError::NotFound) => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let directory = info.entry_type() == EntryType::Directory;
    let asset_type = if directory {
        AssetType::Directory
    } else {
        asset_type_for_path(path.as_str())
    };
    if let AssetTypeFilter::Only(only) = filter
        && *only != asset_type
    {
        return Ok(None);
    }
    Ok(Some(AssetEntry {
        path: AssetPath::parse(path.as_str())?,
        name: path
            .as_str()
            .rsplit('/')
            .next()
            .unwrap_or(path.as_str())
            .to_owned(),
        asset_type,
        size: (!directory).then_some(info.size()),
        modified_ms: Some(system_time_ms(info.modified())),
        mime_type: (!directory).then(|| mime_type_for_path(path.as_str()).to_owned()),
    }))
}

fn compare_assets(left: &AssetEntry, right: &AssetEntry, sort: AssetSort) -> std::cmp::Ordering {
    let directory = right
        .asset_type
        .eq(&AssetType::Directory)
        .cmp(&left.asset_type.eq(&AssetType::Directory));
    if directory != std::cmp::Ordering::Equal {
        return directory;
    }
    let primary = match sort {
        AssetSort::Name => std::cmp::Ordering::Equal,
        AssetSort::ModifiedNewest => right.modified_ms.cmp(&left.modified_ms),
        AssetSort::Size => right.size.cmp(&left.size),
    };
    primary.then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
}

pub(crate) fn asset_type_for_path(path: &str) -> AssetType {
    let extension = path
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase())
        .unwrap_or_default();
    let mime = mime_type_for_path(path);
    if mime.starts_with("image/") {
        AssetType::Image
    } else if mime.starts_with("video/") {
        AssetType::Video
    } else if mime.starts_with("audio/") {
        AssetType::Audio
    } else if matches!(
        extension.as_str(),
        "glb" | "gltf" | "obj" | "fbx" | "stl" | "usdz"
    ) {
        AssetType::Model3d
    } else if matches!(
        extension.as_str(),
        "md" | "txt" | "csv" | "json" | "xml" | "html" | "css" | "js" | "ts" | "pdf"
    ) {
        AssetType::Document
    } else {
        AssetType::Other
    }
}

fn mime_type_for_path(path: &str) -> &'static str {
    let extension = path
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase())
        .unwrap_or_default();
    match extension.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "flac" => "audio/flac",
        "m4a" => "audio/mp4",
        "json" => "application/json",
        "md" => "text/markdown",
        "txt" | "csv" | "log" => "text/plain",
        "html" => "text/html",
        "css" => "text/css",
        "js" => "text/javascript",
        "pdf" => "application/pdf",
        _ => "application/octet-stream",
    }
}

fn canvas_kind(name: &str, bytes: &[u8]) -> Option<&'static str> {
    let mime = mime_type_for_path(name);
    if mime.starts_with("image/") {
        Some("image")
    } else if mime.starts_with("audio/") {
        Some("audio")
    } else if mime.starts_with("video/") {
        Some("video")
    } else if mime.starts_with("text/")
        || matches!(
            mime,
            "application/json" | "application/xml" | "text/javascript"
        )
        || std::str::from_utf8(bytes).is_ok()
    {
        Some("text")
    } else {
        None
    }
}

fn sanitize_file_name(name: &str) -> String {
    let name = name.replace(['/', '\\'], "_");
    let name = name.trim();
    if name.is_empty() {
        "asset".to_owned()
    } else {
        name.to_owned()
    }
}

fn suffixed_name(name: &str, number: usize) -> String {
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => (stem, format!(".{extension}")),
        _ => (name, String::new()),
    };
    format!("{stem} ({number}){extension}")
}

fn app_io_error(error: std::io::Error) -> AppError {
    AppError::builder(ErrorCode::from_static("app.io"))
        .source(error)
        .build()
}

fn system_time_ms(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .map(|duration| u64::try_from(duration.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}
