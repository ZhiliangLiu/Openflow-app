use std::path::Path;

use workspace::WriteMode;

use crate::*;

const INITIAL_CANVAS: &str = "画布1.json";

impl AppHandle {
    pub async fn create_project(&self, request: NewProject) -> Result<ProjectSummary, AppError> {
        let handle = self.clone();
        self.on_runtime(async move { handle.create_project_inner(request).await })
            .await
    }

    async fn create_project_inner(&self, request: NewProject) -> Result<ProjectSummary, AppError> {
        self.state().available()?;
        let root = WorkspaceRoot::open(&request.directory).await?;
        super::project_checks::check_project_location(&self.0, &root)?;
        let workspace = Workspace::new(root.clone());
        let empty_path = WorkspacePath::parse("")?;
        let empty = workspace.list(&empty_path).await?.is_empty();
        if !empty && request.message.is_some() {
            return Err(app_error("app.project_not_empty"));
        }
        let created = if empty {
            let path = WorkspacePath::parse(INITIAL_CANVAS)?;
            let bytes = CanvasDocument::new().to_bytes()?;
            let revision = workspace.write(&path, &bytes, WriteMode::CreateNew).await?;
            Some((path, revision))
        } else {
            None
        };
        let summary = match self
            .open_project(ProjectLocation::new(root.path().to_path_buf()))
            .await
        {
            Ok(summary) => summary,
            Err(error) => {
                if let Some((path, revision)) = &created {
                    cleanup_created_canvas(&workspace, path, revision).await;
                }
                return Err(error);
            }
        };
        if let Some(message) = request.message
            && (!message.content().trim().is_empty() || !message.attachments().is_empty())
        {
            self.store_pending_agent_message(message)?;
        }
        logging::info!("project created");
        Ok(summary)
    }

    pub async fn relocate_project(
        &self,
        previous: &Path,
        location: ProjectLocation,
    ) -> Result<ProjectSummary, AppError> {
        let handle = self.clone();
        let previous = previous.to_path_buf();
        self.on_runtime(async move { handle.relocate_project_inner(&previous, location).await })
            .await
    }

    async fn relocate_project_inner(
        &self,
        previous: &Path,
        location: ProjectLocation,
    ) -> Result<ProjectSummary, AppError> {
        let summary = self.open_project(location).await?;
        let root = {
            let state = self.state();
            state.project()?.root.clone()
        };
        self.register_relocated(&root, previous).await?;
        logging::info!("project relocated");
        Ok(summary)
    }

    async fn register_relocated(
        &self,
        root: &WorkspaceRoot,
        previous: &Path,
    ) -> Result<(), AppError> {
        let Some(registry) = &self.0.registry else {
            return Ok(());
        };
        match registry.register(root, None, Some(previous)).await {
            Ok(_) => Ok(()),
            Err(WorkspaceError::Conflict) => {
                let Some(settings) = &self.0.settings else {
                    return Err(WorkspaceError::Conflict.into());
                };
                settings.reload().await?;
                registry.register(root, None, Some(previous)).await?;
                Ok(())
            }
            Err(error) => Err(error.into()),
        }
    }

    pub async fn forget_project(&self, directory: &Path) -> Result<(), AppError> {
        let handle = self.clone();
        let directory = directory.to_path_buf();
        self.on_runtime(async move { handle.forget_project_inner(&directory).await })
            .await
    }

    async fn forget_project_inner(&self, directory: &Path) -> Result<(), AppError> {
        self.state().available()?;
        let current = {
            let state = self.state();
            state.project.as_ref().map(|project| project.root.clone())
        };
        let open = match current {
            Some(root) => is_same_project(&root, directory).await?,
            None => false,
        };
        if open {
            return Err(app_error("app.project_is_open"));
        }
        let Some(registry) = &self.0.registry else {
            return Ok(());
        };
        match registry.forget(directory).await {
            Ok(()) => {}
            Err(WorkspaceError::Conflict) => {
                let Some(settings) = &self.0.settings else {
                    return Err(WorkspaceError::Conflict.into());
                };
                settings.reload().await?;
                registry.forget(directory).await?;
            }
            Err(error) => return Err(error.into()),
        }
        logging::info!("project forgotten");
        Ok(())
    }

    pub async fn close_project_discarding_unsaved(&self) -> Result<(), AppError> {
        let handle = self.clone();
        self.on_runtime(async move { handle.discard_project().await })
            .await
    }

    async fn discard_project(&self) -> Result<(), AppError> {
        {
            let mut state = self.state();
            state.available()?;
            if state.project.is_none() {
                return Ok(());
            }
            state.closing = true;
        }
        if let Err(error) = self.settle_project_operations().await {
            self.state().closing = false;
            return Err(error);
        }
        let canvases = {
            let state = self.state();
            state
                .project
                .as_ref()
                .map(|project| project.canvases.values().cloned().collect::<Vec<_>>())
                .unwrap_or_default()
        };
        for canvas in canvases {
            canvas.cancel_timer();
            let mut session = canvas.session.lock().await;
            let revision = session.edit_revision();
            session.mark_saved(revision);
            canvas.publish(&session);
            drop(session);
            let mut save = canvas.save();
            save.conflict = false;
            save.save_error = None;
        }
        match self.close(false).await {
            Ok(()) => {
                logging::info!("project closed discarding unsaved edits");
                Ok(())
            }
            Err(error) => {
                self.state().closing = false;
                Err(error)
            }
        }
    }

    pub fn take_pending_agent_message(&self) -> Option<PendingAgentMessage> {
        self.take_stored_agent_message()
    }

    pub async fn check_project_directory(
        &self,
        directory: &Path,
    ) -> Result<ProjectDirectoryStatus, AppError> {
        let directory = directory.to_path_buf();
        self.on_runtime(async move {
            let exists = tokio::fs::metadata(&directory).await.is_ok();
            let empty = if exists {
                let mut entries = tokio::fs::read_dir(&directory)
                    .await
                    .map_err(project_io_error)?;
                entries
                    .next_entry()
                    .await
                    .map_err(project_io_error)?
                    .is_none()
            } else {
                true
            };
            let writable = match tokio::fs::metadata(&directory).await {
                Ok(metadata) => !metadata.permissions().readonly(),
                Err(_) => true,
            };
            Ok(ProjectDirectoryStatus::new(exists, empty, writable))
        })
        .await
    }
}

async fn is_same_project(root: &WorkspaceRoot, directory: &Path) -> Result<bool, AppError> {
    if root.path() == directory {
        return Ok(true);
    }
    match WorkspaceRoot::open(directory).await {
        Ok(candidate) => Ok(root.same_directory(&candidate)),
        Err(WorkspaceError::NotFound) => Ok(false),
        Err(error) => Err(error.into()),
    }
}

fn project_io_error(error: std::io::Error) -> AppError {
    AppError::builder(ErrorCode::from_static("app.io"))
        .source(error)
        .build()
}

async fn cleanup_created_canvas(
    workspace: &Workspace,
    path: &WorkspacePath,
    revision: &workspace::FileRevision,
) {
    let Ok(content) = workspace
        .read(path, &types::CancellationToken::default())
        .await
    else {
        return;
    };
    let (_, current) = content.into_parts();
    if &current != revision {
        return;
    }
    let Ok(target) = workspace.prepare_deletion(path, false).await else {
        return;
    };
    if let Err(error) = workspace.remove(target.confirmed_by_user()).await {
        logging::warn!(
            state = "degraded",
            "error.code" = %error.code(),
            "new project canvas cleanup failed"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn cleanup_removes_only_the_unchanged_new_canvas() {
        let directory = tempfile::tempdir().expect("project");
        let workspace = Workspace::new(
            WorkspaceRoot::open(directory.path())
                .await
                .expect("workspace"),
        );
        let path = WorkspacePath::parse(INITIAL_CANVAS).expect("path");
        let revision = workspace
            .write(&path, b"created", WriteMode::CreateNew)
            .await
            .expect("write");
        cleanup_created_canvas(&workspace, &path, &revision).await;
        assert!(workspace.stat(&path).await.expect("stat").is_none());

        let other = WorkspacePath::parse("other.json").expect("path");
        let old = workspace
            .write(&other, b"old", WriteMode::CreateNew)
            .await
            .expect("write");
        workspace
            .write(&other, b"new", WriteMode::Overwrite { expected: None })
            .await
            .expect("overwrite");
        cleanup_created_canvas(&workspace, &other, &old).await;
        assert!(workspace.stat(&other).await.expect("stat").is_some());
    }
}
