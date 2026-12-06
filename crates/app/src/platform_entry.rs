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
        let installation = self.0.installation.clone();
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
                    if parent.same_directory(&installation)
                        || parent.path().starts_with(installation.path())
                    {
                        return Err(app_error("app.project_in_installation"));
                    }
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
        self.state().available()?;
        let port = self.0.ports.dialogs().cloned();
        dialogs::select_save_file(port.as_ref(), file_name).await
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
        self.state().available()?;
        let workspace = self.current_project()?.0;
        let entries = workspace.list(path).await?;
        Ok(entries
            .into_iter()
            .map(|entry| ProjectEntry { entry })
            .collect())
    }

    pub async fn read_project_file(&self, path: &WorkspacePath) -> Result<Vec<u8>, AppError> {
        self.state().available()?;
        let workspace = self.current_project()?.0;
        let content = workspace.read(path, &CancellationToken::new()).await?;
        Ok(content.into_parts().0)
    }

    pub async fn rename_project_entry(
        &self,
        from: &WorkspacePath,
        to: &WorkspacePath,
    ) -> Result<(), AppError> {
        self.state().available()?;
        let workspace = self.current_project()?.0;
        workspace.rename(from, to).await?;
        Ok(())
    }

    pub async fn copy_project_entry(
        &self,
        source: &WorkspacePath,
        target: &WorkspacePath,
    ) -> Result<(), AppError> {
        self.state().available()?;
        let workspace = self.current_project()?.0;
        workspace.copy(source, target).await?;
        Ok(())
    }

    pub async fn create_project_directory(&self, path: &WorkspacePath) -> Result<(), AppError> {
        self.state().available()?;
        let workspace = self.current_project()?.0;
        workspace.create_directory(path).await?;
        Ok(())
    }

    pub async fn project_file_source(
        &self,
        path: &WorkspacePath,
    ) -> Result<ProjectFileSource, AppError> {
        self.state().available()?;
        let (workspace, root) = self.current_project()?;
        let info = match workspace.stat(path).await {
            Ok(Some(info)) => info,
            Ok(None) => return Err(app_error("app.not_found")),
            Err(WorkspaceError::NotFound) => return Err(app_error("app.not_found")),
            Err(error) => return Err(error.into()),
        };
        if info.entry_type() != EntryType::File {
            return Err(WorkspaceError::UnsupportedEntry.into());
        }
        Ok(ProjectFileSource {
            path: path.clone(),
            absolute_path: absolute_path(root.path(), path),
            size: info.size(),
            mime_type: mime_type(path).to_owned(),
        })
    }

    pub async fn reveal_project_entry(&self, path: &WorkspacePath) -> Result<(), AppError> {
        self.state().available()?;
        let (workspace, root) = self.current_project()?;
        match workspace.stat(path).await {
            Ok(Some(_)) => {}
            Ok(None) | Err(WorkspaceError::NotFound) => {
                return Err(app_error("app.not_found"));
            }
            Err(error) => return Err(error.into()),
        }
        let port = self.0.ports.file_manager().cloned();
        file_manager::reveal(port.as_ref(), absolute_path(root.path(), path)).await
    }

    pub async fn import_chat_image(&self, url: &str) -> Result<ImportedImage, AppError> {
        self.state().available()?;
        let workspace = self.current_project()?.0;
        let client = WebClient::new(SearchOptions::default(), FetchOptions::default())
            .map_err(AppError::from)?;
        let image = chat_image::import(&workspace, &client, url).await?;
        logging::info!(
            state = "success",
            bytes = image.size(),
            "chat image imported"
        );
        Ok(image)
    }

    pub async fn save_project_file_as(
        &self,
        path: &WorkspacePath,
        target: SaveTarget,
    ) -> Result<(), AppError> {
        self.state().available()?;
        let workspace = self.current_project()?.0;
        project_export::save_as(&workspace, path, &target, CancellationToken::new()).await
    }

    pub async fn open_url(&self, url: &str) -> Result<(), AppError> {
        self.state().available()?;
        let port = self.0.ports.url_opener().cloned();
        url_opener::open(port.as_ref(), url).await
    }

    pub async fn delete_project_entry(
        &self,
        _path: &WorkspacePath,
        _recursive: bool,
    ) -> Result<(), AppError> {
        Err(unavailable())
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
