use std::collections::HashSet;
use std::path::{Path, PathBuf};

use connectors::{FetchOptions, SearchOptions, WebClient};
use serde_json::{Map, Value};
use types::CancellationToken;
use workspace::{Workspace, WriteMode};

use crate::adapters::{
    attachment_store, chat_image, dialogs, file_manager, project_clone, project_export,
    session_store::ProjectStoreMode, url_opener,
};
use crate::runtime::ClipboardEntry;
use crate::tasks::TaskDescriptor;
use crate::*;

const WORKSPACE_REFERENCE_KEYS: &[&str] = &["textPath", "trumanMapPath"];

fn port_unavailable() -> AppError {
    app_error("app.port_unavailable")
}

impl AppHandle {
    fn current_project(&self) -> Result<(Workspace, WorkspaceRoot), AppError> {
        let state = self.state();
        let project = state.project()?;
        Ok((project.workspace.clone(), project.root.clone()))
    }

    pub fn clone_project(
        &self,
        request: CloneProjectRequest,
    ) -> Result<TaskHandle<ProjectSummary>, AppError> {
        self.state().available()?;
        project_clone::validate_request(&request)?;
        let dialogs = self
            .0
            .ports
            .dialogs()
            .cloned()
            .ok_or_else(port_unavailable)?;
        let client = WebClient::new(SearchOptions::default(), FetchOptions::default())
            .map_err(AppError::from)?;
        let descriptor = TaskDescriptor::new(TaskType::ProjectClone)
            .named(request.name().unwrap_or_default().to_owned());
        let registration =
            self.register_task_with(TaskId::new(), None, TaskState::Queued, descriptor, None);
        let (result_tx, result_rx) = tokio::sync::oneshot::channel();
        let task_handle = self.make_task_handle(&registration, result_rx);
        let task_id = registration.task_id.clone();
        let execution_id = registration.execution_id;
        let cancel = registration.cancel.clone();
        let opener = self.clone();
        logging::info!(task_id = %task_id, "project clone started");
        self.0.runtime.spawn(async move {
            let outcome = async {
                if cancel.is_cancelled()
                    || !opener.update_task_state(&task_id, execution_id, TaskState::Running, None)
                {
                    return Err(app_error("app.cancelled"));
                }
                let parent = tokio::select! {
                    _ = cancel.cancelled() => return Err(app_error("app.cancelled")),
                    selected = dialogs.select_directory() => match selected {
                        Some(directory) => directory,
                        None => return Err(app_error("app.cancelled")),
                    },
                };
                let parent = WorkspaceRoot::open(&parent).await?;
                crate::project_checks::check_project_location(&opener.0, &parent)?;
                if cancel.is_cancelled() {
                    return Err(app_error("app.cancelled"));
                }
                let summary =
                    project_clone::clone(&client, parent, &request, cancel.clone()).await?;
                if cancel.is_cancelled() {
                    return Err(app_error("app.cancelled"));
                }
                opener
                    .open_project(ProjectLocation::new(summary.directory().to_path_buf()))
                    .await
            }
            .await;
            let terminal = match &outcome {
                Ok(_) => {
                    logging::info!(
                        task_id = %task_id,
                        state = "success",
                        "project clone finished"
                    );
                    TaskState::Succeeded
                }
                Err(error) if error.code().as_str() == "app.cancelled" => {
                    logging::info!(
                        task_id = %task_id,
                        state = "cancelled",
                        "project clone cancelled"
                    );
                    TaskState::Cancelled
                }
                Err(error) => {
                    logging::warn!(
                        task_id = %task_id,
                        state = "failed",
                        "error.code" = %error.code(),
                        "project clone failed"
                    );
                    TaskState::Failed(error.clone())
                }
            };
            opener.finish_task_execution(&task_id, execution_id, terminal);
            drop(result_tx.send(outcome));
        });
        Ok(task_handle)
    }

    pub async fn select_file(&self) -> Result<Option<PathBuf>, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            let port = handle
                .0
                .ports
                .dialogs()
                .cloned()
                .ok_or_else(port_unavailable)?;
            Ok(port.select_file().await)
        })
        .await
    }

    pub async fn select_save_file(
        &self,
        file_name: String,
    ) -> Result<Option<SaveTarget>, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            let port = handle.0.ports.dialogs().cloned();
            dialogs::select_save_file(port.as_ref(), file_name).await
        })
        .await
    }

    pub fn export_project(
        &self,
        target: SaveTarget,
    ) -> Result<TaskHandle<ProjectExport>, AppError> {
        self.state().available()?;
        project_export::validate_target(&target)?;
        let (project_id, workspace) = {
            let state = self.state();
            let project = state.project()?;
            (project.id, project.workspace.clone())
        };
        let registration = self.register_task_with(
            TaskId::new(),
            Some(project_id),
            TaskState::Queued,
            TaskDescriptor::new(TaskType::ProjectExport),
            None,
        );
        let (result_tx, result_rx) = tokio::sync::oneshot::channel();
        let task_handle = self.make_task_handle(&registration, result_rx);
        let task_id = registration.task_id.clone();
        let execution_id = registration.execution_id;
        let cancel = registration.cancel.clone();
        let handle = self.clone();
        logging::info!(task_id = %task_id, "project export started");
        self.0.runtime.spawn(async move {
            let outcome = if cancel.is_cancelled()
                || !handle.update_task_state(&task_id, execution_id, TaskState::Running, None)
            {
                Err(app_error("app.cancelled"))
            } else {
                project_export::export(&workspace, &target, cancel).await
            };
            let terminal = match &outcome {
                Ok(export) => {
                    logging::info!(
                        task_id = %task_id,
                        state = "success",
                        entries = export.summary().entries(),
                        archive_bytes = export.summary().archive_bytes(),
                        "project export finished"
                    );
                    TaskState::Succeeded
                }
                Err(error)
                    if error.code().as_str() == "app.cancelled"
                        || error.code().as_str() == "workspace.cancelled" =>
                {
                    logging::info!(
                        task_id = %task_id,
                        state = "cancelled",
                        "project export cancelled"
                    );
                    TaskState::Cancelled
                }
                Err(error) => {
                    logging::warn!(
                        task_id = %task_id,
                        state = "failed",
                        "error.code" = %error.code(),
                        "project export failed"
                    );
                    TaskState::Failed(error.clone())
                }
            };
            handle.finish_task_execution(&task_id, execution_id, terminal);
            drop(result_tx.send(outcome));
        });
        Ok(task_handle)
    }

    pub async fn list_project_entries(
        &self,
        path: &WorkspacePath,
    ) -> Result<Vec<ProjectEntry>, AppError> {
        let handle = self.clone();
        let path = path.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            let workspace = handle.current_project()?.0;
            let entries = workspace.list(&path).await?;
            Ok(entries
                .into_iter()
                .map(|entry| ProjectEntry { entry })
                .collect())
        })
        .await
    }

    pub async fn read_project_file(&self, path: &WorkspacePath) -> Result<Vec<u8>, AppError> {
        let handle = self.clone();
        let path = path.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            let workspace = handle.current_project()?.0;
            let content = workspace.read(&path, &CancellationToken::new()).await?;
            Ok(content.into_parts().0)
        })
        .await
    }

    pub async fn create_project_file(&self, path: &WorkspacePath) -> Result<(), AppError> {
        let handle = self.clone();
        let path = path.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            let workspace = handle.current_project()?.0;
            workspace.write(&path, b"", WriteMode::CreateNew).await?;
            Ok(())
        })
        .await
    }

    pub async fn write_project_file(
        &self,
        path: &WorkspacePath,
        text: &str,
        expected: Option<FileRevision>,
    ) -> Result<FileRevision, AppError> {
        let handle = self.clone();
        let path = path.clone();
        let text = text.to_owned();
        self.on_runtime(async move {
            handle.state().available()?;
            let workspace = handle.current_project()?.0;
            let mode = match expected {
                Some(revision) => WriteMode::Overwrite {
                    expected: Some(revision),
                },
                None => WriteMode::CreateNew,
            };
            Ok(workspace.write(&path, text.as_bytes(), mode).await?)
        })
        .await
    }

    pub async fn import_attachment(&self, source: PathBuf) -> Result<Attachment, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            let (workspace, _) = handle.current_project()?;
            let metadata = tokio::fs::metadata(&source).await.map_err(|error| {
                AppError::builder(ErrorCode::from_static("agent.attachment_read_failed"))
                    .source(error)
                    .build()
            })?;
            if !metadata.is_file() || metadata.len() == 0 {
                return Err(AppError::new(ErrorCode::from_static(
                    "agent.attachment_invalid",
                )));
            }
            if metadata.len() > 100 * 1024 * 1024 {
                return Err(AppError::new(ErrorCode::from_static(
                    "agent.attachment_invalid",
                )));
            }
            let name = source
                .file_name()
                .and_then(|name| name.to_str())
                .filter(|name| !name.is_empty())
                .unwrap_or("attachment")
                .to_owned();
            let semantic = {
                let state = handle.state();
                let project = state.project()?;
                project.semantic.is_some()
            };
            if semantic {
                let bytes = tokio::fs::read(&source).await.map_err(|error| {
                    AppError::builder(ErrorCode::from_static("agent.attachment_read_failed"))
                        .source(error)
                        .build()
                })?;
                let extension = sanitized_extension(&source);
                let hash = attachment_store::sha256_hex(&bytes);
                let root = attachment_store::attachment_root(ProjectStoreMode::Semantic);
                let root_path = WorkspacePath::parse(root)?;
                workspace.create_directory(&root_path).await?;
                let target = WorkspacePath::parse(&format!("{root}/{hash}.{extension}"))?;
                attachment_store::store_content_addressed(&workspace, &target, &bytes)
                    .await
                    .map_err(AppError::from)?;
                return Ok(Attachment {
                    name,
                    path: target.as_str().to_owned(),
                    mime_type: mime_type(&target).to_owned(),
                });
            }
            workspace
                .create_directory(&WorkspacePath::parse(".agent/attachments")?)
                .await?;
            let extension = source
                .extension()
                .and_then(|extension| extension.to_str())
                .unwrap_or("bin")
                .to_owned();
            let target = WorkspacePath::parse(&format!(
                ".agent/attachments/{}.{}",
                uuid::Uuid::new_v4(),
                extension
            ))?;
            workspace
                .import_external(&source, &target, &CancellationToken::new())
                .await?;
            Ok(Attachment {
                name,
                path: target.as_str().to_owned(),
                mime_type: mime_type(&target).to_owned(),
            })
        })
        .await
    }

    pub async fn import_node_file(
        &self,
        canvas: &CanvasId,
        node: &NodeId,
        source: PathBuf,
        expected_content_revision: u64,
    ) -> Result<CanvasChange, AppError> {
        let handle = self.clone();
        let canvas = *canvas;
        let node = node.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            let view = handle.canvas_view(&canvas)?;
            if view.content_revision() != expected_content_revision {
                return Err(app_error("app.stale_edit"));
            }
            let node_type = view
                .document()
                .node(&node)
                .and_then(|node| node.node_type())
                .unwrap_or_default()
                .to_owned();
            let (workspace, _) = handle.current_project()?;
            if node_type.contains("text") {
                let bytes = tokio::fs::read(&source).await.map_err(|error| {
                    AppError::builder(ErrorCode::from_static("agent.attachment_read_failed"))
                        .source(error)
                        .build()
                })?;
                let text = String::from_utf8(bytes).map_err(|_| {
                    AppError::new(ErrorCode::from_static("agent.attachment_invalid"))
                })?;
                let directory = WorkspacePath::parse(&format!("assets/{}", node.as_str()))?;
                workspace.create_directory(&directory).await?;
                let target = WorkspacePath::parse(&format!(
                    "assets/{}/content-{}.md",
                    node.as_str(),
                    uuid::Uuid::new_v4()
                ))?;
                workspace
                    .write(&target, text.as_bytes(), WriteMode::CreateNew)
                    .await?;
                let mut set = Map::new();
                set.insert(
                    "textPath".to_owned(),
                    Value::String(target.as_str().to_owned()),
                );
                return match handle
                    .apply_canvas(
                        &canvas,
                        CanvasCommand::PatchNodeData {
                            id: node,
                            set,
                            remove: vec!["textSnapshot".to_owned()],
                        },
                    )
                    .await
                {
                    Ok(change) => Ok(change),
                    Err(error) => {
                        remove_imported_file(&workspace, &target).await;
                        Err(error)
                    }
                };
            }
            let kind = if node_type.contains("video") {
                "video"
            } else if node_type.contains("audio") {
                "audio"
            } else {
                "image"
            };
            let data_type = match kind {
                "video" => "VIDEO",
                "audio" => "AUDIO",
                _ => "IMAGE",
            };
            let directory = WorkspacePath::parse(&format!("assets/{}", node.as_str()))?;
            workspace.create_directory(&directory).await?;
            let extension = source
                .extension()
                .and_then(|extension| extension.to_str())
                .unwrap_or("bin")
                .to_owned();
            let target = WorkspacePath::parse(&format!(
                "assets/{}/{}.{}",
                node.as_str(),
                uuid::Uuid::new_v4(),
                extension
            ))?;
            workspace
                .import_external(&source, &target, &CancellationToken::new())
                .await?;
            let current = handle.canvas_view(&canvas)?;
            if current.content_revision() != expected_content_revision {
                remove_imported_file(&workspace, &target).await;
                return Err(app_error("app.stale_edit"));
            }
            let mut outputs = current
                .document()
                .node(&node)
                .and_then(|node| node.data())
                .and_then(|data| data.get("outputs"))
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            outputs.insert(
                kind.to_owned(),
                serde_json::json!({
                    "dataType": data_type,
                    "value": {
                        "url": target.as_str(),
                        "mimeType": mime_type(&target),
                    }
                }),
            );
            let mut set = Map::new();
            set.insert("outputs".to_owned(), Value::Object(outputs));
            match handle
                .apply_canvas(
                    &canvas,
                    CanvasCommand::PatchNodeData {
                        id: node,
                        set,
                        remove: Vec::new(),
                    },
                )
                .await
            {
                Ok(change) => Ok(change),
                Err(error) => {
                    remove_imported_file(&workspace, &target).await;
                    Err(error)
                }
            }
        })
        .await
    }

    pub async fn rename_project_entry(
        &self,
        from: &WorkspacePath,
        to: &WorkspacePath,
    ) -> Result<(), AppError> {
        let handle = self.clone();
        let from = from.clone();
        let to = to.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            let workspace = handle.current_project()?.0;
            workspace.rename(&from, &to).await?;
            handle.coordinate_entry_change(&from, Some(&to)).await;
            Ok(())
        })
        .await
    }

    pub async fn copy_project_entry(
        &self,
        source: &WorkspacePath,
        target: &WorkspacePath,
    ) -> Result<(), AppError> {
        let handle = self.clone();
        let source = source.clone();
        let target = target.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            let workspace = handle.current_project()?.0;
            workspace.copy(&source, &target).await?;
            Ok(())
        })
        .await
    }

    pub async fn create_project_directory(&self, path: &WorkspacePath) -> Result<(), AppError> {
        let handle = self.clone();
        let path = path.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            let workspace = handle.current_project()?.0;
            workspace.create_directory(&path).await?;
            Ok(())
        })
        .await
    }

    pub async fn project_file_source(
        &self,
        path: &WorkspacePath,
    ) -> Result<ProjectFileSource, AppError> {
        let handle = self.clone();
        let path = path.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            let (workspace, root) = handle.current_project()?;
            let info = match workspace.stat(&path).await {
                Ok(Some(info)) => info,
                Ok(None) => return Err(app_error("app.not_found")),
                Err(WorkspaceError::NotFound) => return Err(app_error("app.not_found")),
                Err(error) => return Err(error.into()),
            };
            if info.entry_type() != EntryType::File {
                return Err(WorkspaceError::UnsupportedEntry.into());
            }
            Ok(ProjectFileSource {
                absolute_path: absolute_path(root.path(), &path),
                size: info.size(),
                modified_ms: info
                    .modified()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|duration| duration.as_millis() as u64)
                    .unwrap_or_default(),
                mime_type: mime_type(&path).to_owned(),
                path,
            })
        })
        .await
    }

    pub async fn reveal_project_entry(&self, path: &WorkspacePath) -> Result<(), AppError> {
        let handle = self.clone();
        let path = path.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            let (workspace, root) = handle.current_project()?;
            match workspace.stat(&path).await {
                Ok(Some(_)) => {}
                Ok(None) | Err(WorkspaceError::NotFound) => {
                    return Err(app_error("app.not_found"));
                }
                Err(error) => return Err(error.into()),
            }
            let port = handle.0.ports.file_manager().cloned();
            file_manager::reveal(port.as_ref(), absolute_path(root.path(), &path)).await
        })
        .await
    }

    pub async fn reveal_storage_path(&self, path: PathBuf) -> Result<(), AppError> {
        let paths = self.storage_paths();
        if !path.starts_with(paths.data()) && !path.starts_with(paths.logs()) {
            return Err(app_error("app.invalid_path"));
        }
        self.reveal_path(path).await
    }

    pub async fn reveal_registered_project(&self, directory: &Path) -> Result<(), AppError> {
        let registered = self
            .list_projects()
            .await?
            .iter()
            .any(|project| project.directory() == directory);
        if !registered {
            return Err(app_error("app.project_not_registered"));
        }
        self.reveal_path(directory.to_path_buf()).await
    }

    async fn reveal_path(&self, path: PathBuf) -> Result<(), AppError> {
        let port = self.0.ports.file_manager().cloned();
        self.on_runtime(async move { file_manager::reveal(port.as_ref(), path).await })
            .await
    }

    pub async fn import_chat_image(&self, url: &str) -> Result<ImportedImage, AppError> {
        let handle = self.clone();
        let url = url.to_owned();
        self.on_runtime(async move {
            handle.state().available()?;
            let workspace = handle.current_project()?.0;
            let client = WebClient::new(SearchOptions::default(), FetchOptions::default())
                .map_err(AppError::from)?;
            let image = chat_image::import(&workspace, &client, &url).await?;
            logging::info!(
                state = "success",
                bytes = image.size(),
                "chat image imported"
            );
            Ok(image)
        })
        .await
    }

    pub async fn save_project_file_as(
        &self,
        path: &WorkspacePath,
        target: SaveTarget,
    ) -> Result<(), AppError> {
        let handle = self.clone();
        let path = path.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            let workspace = handle.current_project()?.0;
            project_export::save_as(&workspace, &path, &target, CancellationToken::new()).await
        })
        .await
    }

    pub async fn open_url(&self, url: &str) -> Result<(), AppError> {
        let handle = self.clone();
        let url = url.to_owned();
        self.on_runtime(async move {
            handle.state().available()?;
            let port = handle.0.ports.url_opener().cloned();
            url_opener::open(port.as_ref(), &url).await
        })
        .await
    }

    pub async fn delete_project_entry(
        &self,
        path: &WorkspacePath,
        recursive: bool,
    ) -> Result<(), AppError> {
        let handle = self.clone();
        let path = path.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            let (project_id, workspace, case_insensitive, file_ops) = {
                let state = handle.state();
                let project = state.project()?;
                (
                    project.id,
                    project.workspace.clone(),
                    project.case_insensitive_root,
                    Arc::clone(&project.file_ops),
                )
            };
            let _guard = file_ops.lock().await;
            let affected: Vec<(CanvasId, Arc<CanvasSlot>)> = {
                let state = handle.state();
                let project = state.project()?;
                if project.id != project_id {
                    return Err(app_error("app.no_project"));
                }
                project
                    .canvases
                    .iter()
                    .filter(|(_, slot)| {
                        deletion_affects(&slot.path, &path, recursive, case_insensitive)
                    })
                    .map(|(id, slot)| (*id, Arc::clone(slot)))
                    .collect()
            };
            for (_, slot) in &affected {
                slot.cancel_timer();
                let _writer = slot.lane.lock().await;
            }
            let target = workspace.prepare_deletion(&path, recursive).await?;
            ensure_not_last_canvas(&workspace, &path, recursive, case_insensitive).await?;
            workspace.remove(target.confirmed_by_user()).await?;
            handle.coordinate_entry_change(&path, None).await;
            if !affected.is_empty() {
                for (id, _) in &affected {
                    handle.cancel_for_canvas(*id);
                }
                let mut state = handle.state();
                if let Some(project) = &mut state.project
                    && project.id == project_id
                {
                    for (id, slot) in &affected {
                        slot.cancel_timer();
                        project.canvases.remove(id);
                    }
                }
            }
            Ok(())
        })
        .await
    }

    pub async fn copy_canvas_nodes(
        &self,
        canvas: &CanvasId,
        selection: &[NodeId],
    ) -> Result<(), AppError> {
        let handle = self.clone();
        let canvas = *canvas;
        let selection = selection.to_vec();
        self.on_runtime(async move {
            handle.state().available()?;
            let (project_id, workspace, slot) = {
                let state = handle.state();
                let project = state.project()?;
                let slot = Arc::clone(state.canvas(&canvas)?);
                (project.id, project.workspace.clone(), slot)
            };
            let document = slot.shared_view().shared_document();
            let data_patches = collect_copy_data_patches(&workspace, &document, &selection).await;
            let payload = canvas::ClipboardPayload::copy(&document, &selection, &data_patches)?;
            let clipboard = handle
                .0
                .ports
                .clipboard()
                .cloned()
                .ok_or_else(port_unavailable)?;
            let _clipboard_guard = handle.0.clipboard_lock.lock().await;
            let token = format!("openflow:paste-node:{}", uuid::Uuid::new_v4());
            clipboard.write_text(token.clone()).await?;
            *handle
                .0
                .clipboard
                .lock()
                .unwrap_or_else(|error| error.into_inner()) = Some(ClipboardEntry {
                token,
                project_id,
                payload,
            });
            Ok(())
        })
        .await
    }

    pub async fn paste_canvas_nodes(
        &self,
        canvas: &CanvasId,
        token: &str,
        position: Point,
    ) -> Result<CanvasChange, AppError> {
        let handle = self.clone();
        let canvas = *canvas;
        let token = token.to_owned();
        self.on_runtime(async move {
            handle.state().available()?;
            let current_project_id = {
                let state = handle.state();
                let project = state.project()?;
                state.canvas(&canvas)?;
                project.id
            };
            let payload = {
                let clipboard = handle
                    .0
                    .clipboard
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                let Some(entry) = clipboard.as_ref() else {
                    return Err(app_error("app.clipboard_expired"));
                };
                if entry.token != token {
                    return Err(app_error("app.clipboard_expired"));
                }
                if entry.project_id != current_project_id
                    && entry
                        .payload
                        .has_workspace_references(WORKSPACE_REFERENCE_KEYS)
                {
                    return Err(app_error("app.clipboard_project_mismatch"));
                }
                entry.payload.clone()
            };
            handle
                .apply_canvas(
                    &canvas,
                    CanvasCommand::Paste {
                        payload,
                        at: position,
                    },
                )
                .await
        })
        .await
    }
}

const MAX_CANVAS_BYTES: u64 = 20 * 1024 * 1024;

fn selection_tree_ids(document: &CanvasDocument, selection: &[NodeId]) -> Vec<NodeId> {
    let mut selected: HashSet<NodeId> = selection
        .iter()
        .filter(|id| document.node(id).is_some())
        .cloned()
        .collect();
    if selected.is_empty() {
        return Vec::new();
    }
    let mut expanded = true;
    while expanded {
        expanded = false;
        for node in document.nodes() {
            if selected.contains(node.id()) {
                continue;
            }
            if let Some(parent) = node.parent().and_then(|parent| NodeId::parse(parent).ok())
                && selected.contains(&parent)
            {
                selected.insert(node.id().clone());
                expanded = true;
            }
        }
    }
    document
        .nodes()
        .iter()
        .filter(|node| selected.contains(node.id()))
        .map(|node| node.id().clone())
        .collect()
}

const MAX_TEXT_SNAPSHOT_BYTES: u64 = 400_000;

async fn collect_copy_data_patches(
    workspace: &Workspace,
    document: &CanvasDocument,
    selection: &[NodeId],
) -> HashMap<NodeId, Map<String, Value>> {
    let mut patches = HashMap::new();
    let cancel = CancellationToken::new();
    for id in selection_tree_ids(document, selection) {
        let Some(node) = document.node(&id) else {
            continue;
        };
        let Some(text_path) = node
            .data()
            .and_then(|data| data.get("textPath"))
            .and_then(Value::as_str)
            .filter(|path| !path.is_empty())
        else {
            continue;
        };
        let Ok(path) = WorkspacePath::parse(text_path) else {
            continue;
        };
        if path
            .as_str()
            .split('/')
            .any(|segment| segment.eq_ignore_ascii_case(".agent"))
        {
            continue;
        }
        let Ok(content) = workspace
            .read_limited(&path, MAX_TEXT_SNAPSHOT_BYTES, &cancel)
            .await
        else {
            continue;
        };
        let Ok(text) = String::from_utf8(content.into_parts().0) else {
            continue;
        };
        let mut patch = Map::new();
        patch.insert("textSnapshot".to_owned(), Value::String(text));
        patch.insert("textPath".to_owned(), Value::Null);
        patches.insert(id, patch);
    }
    patches
}

async fn ensure_not_last_canvas(
    workspace: &Workspace,
    target: &WorkspacePath,
    recursive: bool,
    case_insensitive: bool,
) -> Result<(), AppError> {
    let cancel = CancellationToken::new();
    let mut pending = vec![WorkspacePath::parse("").map_err(AppError::from)?];
    let mut removes_canvas = false;
    let mut remaining_canvas = false;
    while let Some(directory) = pending.pop() {
        for entry in workspace.list(&directory).await? {
            let entry_path = entry.path();
            if has_ignored_canvas_segment(entry_path) {
                continue;
            }
            if entry.entry_type() == EntryType::Directory {
                pending.push(entry_path.clone());
                continue;
            }
            if !entry_path.as_str().to_ascii_lowercase().ends_with(".json") {
                continue;
            }
            let info = match workspace.stat(entry_path).await {
                Ok(Some(info)) => info,
                Ok(None) | Err(WorkspaceError::NotFound) => continue,
                Err(error) => return Err(error.into()),
            };
            if info.entry_type() != EntryType::File || info.size() > MAX_CANVAS_BYTES {
                continue;
            }
            let content = match workspace
                .read_limited(entry_path, MAX_CANVAS_BYTES, &cancel)
                .await
            {
                Ok(content) => content,
                Err(WorkspaceError::NotFound) => continue,
                Err(error) => return Err(error.into()),
            };
            let (bytes, _) = content.into_parts();
            let parsed = tokio::task::spawn_blocking(move || CanvasDocument::parse(&bytes))
                .await
                .map_err(join_error)?;
            if parsed.is_err() {
                continue;
            }
            if deletion_affects(entry_path, target, recursive, case_insensitive) {
                removes_canvas = true;
            } else {
                remaining_canvas = true;
            }
            if removes_canvas && remaining_canvas {
                return Ok(());
            }
        }
    }
    if removes_canvas && !remaining_canvas {
        return Err(app_error("app.last_canvas"));
    }
    Ok(())
}

fn has_ignored_canvas_segment(path: &WorkspacePath) -> bool {
    path.as_str().split('/').any(|segment| {
        segment.eq_ignore_ascii_case("assets") || segment.eq_ignore_ascii_case(".agent")
    })
}

fn deletion_affects(
    candidate: &WorkspacePath,
    target: &WorkspacePath,
    recursive: bool,
    case_insensitive: bool,
) -> bool {
    let (candidate, target) = if case_insensitive {
        (
            candidate.as_str().to_lowercase(),
            target.as_str().to_lowercase(),
        )
    } else {
        (candidate.as_str().to_owned(), target.as_str().to_owned())
    };
    if candidate == target {
        return true;
    }
    recursive
        && candidate
            .strip_prefix(&target)
            .is_some_and(|rest| rest.starts_with('/'))
}

fn absolute_path(root: &Path, path: &WorkspacePath) -> PathBuf {
    path.as_str()
        .split('/')
        .filter(|segment| !segment.is_empty())
        .fold(root.to_path_buf(), |joined, segment| joined.join(segment))
}

async fn remove_imported_file(workspace: &Workspace, path: &WorkspacePath) {
    match workspace.prepare_deletion(path, false).await {
        Ok(deletion) => {
            if let Err(error) = workspace.remove(deletion.confirmed_by_user()).await {
                logging::warn!(
                    error.code = %AppError::from(error).code(),
                    "failed to remove imported node file"
                );
            }
        }
        Err(error) => logging::warn!(
            error.code = %AppError::from(error).code(),
            "failed to prepare imported node file removal"
        ),
    }
}

fn sanitized_extension(source: &Path) -> String {
    source
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .filter(|extension| {
            !extension.is_empty()
                && extension.len() <= 16
                && extension.bytes().all(|byte| byte.is_ascii_alphanumeric())
        })
        .unwrap_or_else(|| "bin".to_owned())
}

fn mime_type(path: &WorkspacePath) -> &'static str {
    let Some(leaf) = path.as_str().rsplit('/').next() else {
        return "application/octet-stream";
    };
    let Some((_, extension)) = leaf.rsplit_once('.') else {
        return "application/octet-stream";
    };
    match extension.to_ascii_lowercase().as_str() {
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
        "json" => "application/json",
        "txt" | "md" => "text/plain",
        "html" => "text/html",
        "css" => "text/css",
        "js" => "text/javascript",
        "ts" => "text/plain",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        _ => "application/octet-stream",
    }
}
