use std::path::{Path, PathBuf};

use connectors::{FetchOptions, SearchOptions, WebClient};
use types::CancellationToken;

use crate::adapters::{
    chat_image, dialogs, file_manager, project_clone, project_export, url_opener,
};
use crate::*;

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
        let cancel = CancellationToken::new();
        let task_cancel = cancel.clone();
        let task_id = TaskId::new();
        let task_log = task_id.clone();
        let handle = self.clone();
        let opener = self.clone();
        logging::info!(task_id = %task_id, "project clone started");
        let result = Box::pin(async move {
            let outcome = handle
                .on_runtime(async move {
                    if cancel.is_cancelled() {
                        return Err(app_error("app.cancelled"));
                    }
                    let Some(parent) = dialogs.select_directory().await else {
                        return Err(app_error("app.cancelled"));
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
                })
                .await;
            match &outcome {
                Ok(_) => logging::info!(
                    task_id = %task_log,
                    state = "success",
                    "project clone finished"
                ),
                Err(error) => logging::warn!(
                    task_id = %task_log,
                    state = "failed",
                    "error.code" = %error.code(),
                    "project clone failed"
                ),
            }
            outcome
        });
        Ok(TaskHandle {
            id: task_id,
            cancel: Some(Arc::new(move || task_cancel.cancel())),
            result: Some(result),
        })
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
        let workspace = self.current_project()?.0;
        let cancel = CancellationToken::new();
        let task_cancel = cancel.clone();
        let task_id = TaskId::new();
        let task_log = task_id.clone();
        let handle = self.clone();
        logging::info!(task_id = %task_id, "project export started");
        let result = Box::pin(async move {
            let outcome = handle
                .on_runtime(
                    async move { project_export::export(&workspace, &target, cancel).await },
                )
                .await;
            match &outcome {
                Ok(export) => logging::info!(
                    task_id = %task_log,
                    state = "success",
                    entries = export.summary().entries(),
                    archive_bytes = export.summary().archive_bytes(),
                    "project export finished"
                ),
                Err(error) => logging::warn!(
                    task_id = %task_log,
                    state = "failed",
                    "error.code" = %error.code(),
                    "project export failed"
                ),
            }
            outcome
        });
        Ok(TaskHandle {
            id: task_id,
            cancel: Some(Arc::new(move || task_cancel.cancel())),
            result: Some(result),
        })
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
            let (workspace, case_insensitive) = {
                let state = handle.state();
                let project = state.project()?;
                (project.workspace.clone(), project.case_insensitive_root)
            };
            let target = workspace.prepare_deletion(&path, recursive).await?;
            ensure_not_last_canvas(&workspace, &path, recursive, case_insensitive).await?;
            workspace.remove(target.confirmed_by_user()).await?;
            Ok(())
        })
        .await
    }

    pub async fn copy_canvas_nodes(
        &self,
        _canvas: &CanvasId,
        _selection: &[NodeId],
    ) -> Result<(), AppError> {
        Err(unavailable())
    }

    pub async fn paste_canvas_nodes(
        &self,
        _canvas: &CanvasId,
        _token: &str,
        _position: Point,
    ) -> Result<CanvasChange, AppError> {
        Err(unavailable())
    }
}

const MAX_CANVAS_BYTES: u64 = 20 * 1024 * 1024;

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
    path.as_str()
        .split('/')
        .any(|segment| segment.eq_ignore_ascii_case("assets") || segment == ".agent")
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
