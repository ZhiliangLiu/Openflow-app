use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use types::CancellationToken;
use uuid::Uuid;
use workspace::{DirectoryPageRequest, EntryType, Workspace, WorkspacePath, WorkspaceRoot};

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
        let text = if self.0.is_empty() {
            MEDIA_ROOT.to_owned()
        } else {
            format!("{MEDIA_ROOT}/{}", self.0)
        };
        WorkspacePath::parse(&text).map_err(AppError::from)
    }

    fn import_directory(&self) -> Result<WorkspacePath, AppError> {
        if self.0.is_empty() {
            return WorkspacePath::parse("media/imports").map_err(AppError::from);
        }
        if self.0 == "imports" || self.0.starts_with("imports/") {
            return self.workspace_path();
        }
        Err(app_error("app.invalid_path"))
    }

    fn mutable_directory(&self) -> Result<WorkspacePath, AppError> {
        if self.0.is_empty() {
            return Err(WorkspaceError::Protected.into());
        }
        if self.0 == "imports"
            || self.0.starts_with("imports/")
            || self.0 == "outputs"
            || self.0.starts_with("outputs/")
        {
            return self.workspace_path();
        }
        WorkspacePath::parse(&format!("media/imports/{}", self.0)).map_err(AppError::from)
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
            let base = match directory.import_directory() {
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
                let mut failed = false;
                while attempt < 1000 {
                    let name = if attempt == 0 {
                        file_name.to_owned()
                    } else {
                        suffixed_name(file_name, attempt)
                    };
                    let target = match base.join(&name) {
                        Ok(target) => target,
                        Err(error) => {
                            report.failed.push((source.clone(), error.into()));
                            failed = true;
                            break;
                        }
                    };
                    match workspace.import_external(&source, &target, &cancel).await {
                        Ok(_) => {
                            let relative = target
                                .as_str()
                                .strip_prefix("media/")
                                .unwrap_or(target.as_str());
                            match AssetPath::parse(relative) {
                                Ok(path) => imported = Some(path),
                                Err(_) => {
                                    report
                                        .failed
                                        .push((source.clone(), app_error("app.invalid_path")));
                                    failed = true;
                                }
                            }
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
                            failed = true;
                            break;
                        }
                    }
                }
                if let Some(path) = imported {
                    report.imported.push(path);
                } else if !cancelled && !failed {
                    report
                        .failed
                        .push((source.clone(), app_error("app.conflict")));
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
                    logging::warn!(task_id = %task_id, "app.asset_import_result_was_not_recorded");
                }
            }
            app.finish_task_execution(&task_id, execution_id, terminal);
            logging::info!(
                task_id = %task_id,
                imported = report.imported.len(),
                failed = report.failed.len(),
                "app.assets_imported"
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
        let target = path.mutable_directory()?;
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
        let from = from.mutable_directory()?;
        let to_path = to.mutable_directory()?;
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
        let target = path.mutable_directory()?;
        let info = match workspace.stat(&target).await {
            Ok(Some(info)) => info,
            Ok(None) | Err(WorkspaceError::NotFound) => return Err(app_error("app.not_found")),
            Err(error) => return Err(error.into()),
        };
        let mut files = Vec::new();
        let mut subdirectories = Vec::new();
        if info.entry_type() == EntryType::Directory {
            if !recursive {
                return Err(WorkspaceError::UnsupportedEntry.into());
            }
            collect_media_entries(&workspace, &target, &mut files, &mut subdirectories).await?;
        } else {
            files.push(target.clone());
        }
        let mut request = MediaTrashRequest::new();
        for file in &files {
            let info = match workspace.stat(file).await? {
                Some(info) => info,
                None => return Err(app_error("app.not_found")),
            };
            request = request
                .with_candidate(MediaTrashCandidate::from_listing(info, TrashReason::Manual));
        }
        if !files.is_empty() {
            let report = self.trash_media(request, CancellationToken::new()).await?;
            if !report.retained().is_empty() {
                return Err(app_error("app.conflict"));
            }
        }
        if info.entry_type() == EntryType::Directory {
            for directory in subdirectories.into_iter().rev() {
                let deletion = workspace.prepare_deletion(&directory, false).await?;
                workspace.remove(deletion.confirmed_by_user()).await?;
            }
            let deletion = workspace.prepare_deletion(&target, false).await?;
            workspace.remove(deletion.confirmed_by_user()).await?;
        }
        Ok(())
    }

    pub async fn add_asset_to_canvas(
        &self,
        canvas: &WorkspacePath,
        assets: Vec<AssetPath>,
        position: Point,
    ) -> Result<CanvasImportReport, AppError> {
        let handle = self.clone();
        let canvas = canvas.clone();
        self.on_runtime(async move {
            let mut media = Vec::new();
            let cancel = CancellationToken::new();
            let (_, workspace) = handle.asset_workspace().await?;
            for asset in assets {
                let path = asset.workspace_path()?;
                match workspace.stat(&path).await {
                    Ok(Some(info)) if info.entry_type() == EntryType::File => media.push(path),
                    Ok(_) => {}
                    Err(WorkspaceError::NotFound) => {}
                    Err(error) => return Err(error.into()),
                }
            }
            handle
                .mount_media_nodes(&canvas, media, position, &cancel)
                .await
        })
        .await
    }

    pub async fn import_files_to_canvas(
        &self,
        canvas: &WorkspacePath,
        sources: Vec<PathBuf>,
        position: Point,
    ) -> Result<CanvasImportReport, AppError> {
        let handle = self.clone();
        let canvas = canvas.clone();
        self.on_runtime(async move {
            let (_, workspace) = handle.asset_workspace().await?;
            let cancel = CancellationToken::new();
            let imports = WorkspacePath::parse("media/imports")?;
            workspace.create_directory(&imports).await?;
            let mut imported = Vec::new();
            for source in sources {
                let Some(leaf) = source.file_name().and_then(|name| name.to_str()) else {
                    return Err(app_error("app.invalid_path"));
                };
                let target = unique_media_path(&workspace, leaf).await?;
                workspace.import_external(&source, &target, &cancel).await?;
                imported.push(target);
            }
            handle
                .mount_media_nodes(&canvas, imported, position, &cancel)
                .await
        })
        .await
    }

    async fn mount_media_nodes(
        &self,
        canvas: &WorkspacePath,
        media: Vec<WorkspacePath>,
        position: Point,
        cancel: &CancellationToken,
    ) -> Result<CanvasImportReport, AppError> {
        let view = self.open_semantic_canvas(canvas).await?;
        let mut index = view.document().nodes().len();
        let mut patches = Vec::new();
        let mut failed = Vec::new();
        for (offset, path) in media.into_iter().enumerate() {
            let content = match MediaContent::new(path.as_str().to_owned()) {
                Ok(content) => content,
                Err(error) => {
                    failed.push((path.as_str().to_owned(), error.into()));
                    continue;
                }
            };
            let point = match Point::new(
                position.x() + offset as f64 * 32.0,
                position.y() + offset as f64 * 32.0,
            ) {
                Ok(point) => point,
                Err(error) => return Err(error.into()),
            };
            let node = CanvasNode::new(NodeId::new(), CanvasNodeData::Media(content), point);
            patches.push(ViewPatch::AddNode { index, node });
            index += 1;
        }
        if patches.is_empty() {
            return Err(failed
                .into_iter()
                .next()
                .map(|(_, error)| error)
                .unwrap_or_else(|| app_error("app.asset_unsupported_type")));
        }
        let receipt = self
            .apply_semantic_canvas_edit(
                SemanticCanvasEdit::new(canvas.clone())
                    .expected_revision(view.revision().clone())
                    .with_patches(patches),
                cancel.clone(),
            )
            .await?;
        Ok(CanvasImportReport {
            nodes: receipt.node_ids().to_vec(),
            failed,
        })
    }

    async fn asset_workspace(&self) -> Result<(WorkspaceRoot, Workspace), AppError> {
        let (workspace, root) = self.current_project()?;
        Ok((root, workspace))
    }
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
    let relative = path
        .as_str()
        .strip_prefix("media/")
        .unwrap_or(path.as_str());
    Ok(Some(AssetEntry {
        path: AssetPath::parse(relative)?,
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
        "weba" => "audio/webm",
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

fn suffixed_name(name: &str, number: usize) -> String {
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => (stem, format!(".{extension}")),
        _ => (name, String::new()),
    };
    format!("{stem} ({number}){extension}")
}

const MEDIA_ROOT: &str = "media";

async fn collect_media_entries(
    workspace: &Workspace,
    directory: &WorkspacePath,
    files: &mut Vec<WorkspacePath>,
    subdirectories: &mut Vec<WorkspacePath>,
) -> Result<(), AppError> {
    for entry in workspace.list(directory).await? {
        if entry.entry_type() == EntryType::Directory {
            subdirectories.push(entry.path().clone());
            Box::pin(collect_media_entries(
                workspace,
                entry.path(),
                files,
                subdirectories,
            ))
            .await?;
        } else {
            files.push(entry.path().clone());
        }
    }
    Ok(())
}

async fn unique_media_path(workspace: &Workspace, leaf: &str) -> Result<WorkspacePath, AppError> {
    let (stem, extension) = match leaf.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() && !extension.is_empty() => (stem, extension),
        _ => (leaf, "bin"),
    };
    let mut sanitized = String::new();
    for character in stem.chars() {
        if character.is_ascii_alphanumeric() || character == '-' || character == '_' {
            sanitized.push(character.to_ascii_lowercase());
        }
        if sanitized.len() >= 48 {
            break;
        }
    }
    if sanitized.is_empty() {
        sanitized.push_str("media");
    }
    let extension = extension
        .chars()
        .filter(|character| character.is_ascii_alphanumeric())
        .take(16)
        .collect::<String>()
        .to_ascii_lowercase();
    let extension = if extension.is_empty() {
        "bin".to_owned()
    } else {
        extension
    };
    for _ in 0..8 {
        let candidate = format!(
            "media/imports/{}-{}.{}",
            sanitized,
            Uuid::new_v4().simple(),
            extension
        );
        let path = WorkspacePath::parse(&candidate)?;
        if workspace.stat(&path).await?.is_none() {
            return Ok(path);
        }
    }
    Err(app_error("app.conflict"))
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
