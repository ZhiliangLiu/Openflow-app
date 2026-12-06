use types::CancellationToken;

use super::*;

impl AppHandle {
    pub async fn open_project(
        &self,
        location: ProjectLocation,
    ) -> Result<ProjectSummary, AppError> {
        if let Some(error) = &self.0.lock_error {
            return Err(error.clone());
        }
        let handle = self.clone();
        self.on_runtime(async move { handle.switch_project(location).await })
            .await
    }

    async fn switch_project(&self, location: ProjectLocation) -> Result<ProjectSummary, AppError> {
        let _lifecycle = self.0.lifecycle.lock().await;
        self.state().available()?;
        let root = WorkspaceRoot::open(&location.0).await?;
        super::project_checks::check_project_location(&self.0, &root)?;
        if let Some(project) = &self.state().project
            && project.root.same_directory(&root)
        {
            return Ok(project.summary.clone());
        }
        let lease = root.try_lock_editing(&self.0.lock_directory).await?;
        let ids = self.freeze_project();
        let result = async {
            self.settle_project_operations().await?;
            self.flush_canvases(ids).await?;
            self.register_project(&root).await
        }
        .await;
        let summary = match result {
            Ok(summary) => summary,
            Err(error) => {
                self.resume_project();
                return Err(error);
            }
        };
        let workspace = Workspace::new(root.clone());
        let watcher = workspace.watch().await;
        let mut state = self.state();
        state.clear_watcher_failure();
        let id = state.id();
        let weak = Arc::downgrade(&self.0);
        let (watcher, watcher_failure) = match watcher {
            Ok(watcher) => (
                Some(tokio::spawn(super::watcher::watch_project(weak, id, watcher)).abort_handle()),
                None,
            ),
            Err(error) => (None, Some(super::watcher::watcher_error(Some(error)))),
        };
        let previous = state.project.replace(Project {
            id,
            root,
            workspace,
            summary: summary.clone(),
            canvases: HashMap::new(),
            watcher,
            watch_revision: 0,
            _lease: lease,
        });
        state.closing = false;
        state.emit(AppEvent::ProjectChanged(Some(summary.clone())));
        if let Some(error) = watcher_failure {
            state.capability_unavailable(error);
        }
        drop(state);
        drop(previous);
        logging::info!("project opened");
        Ok(summary)
    }

    async fn register_project(&self, root: &WorkspaceRoot) -> Result<ProjectSummary, AppError> {
        if let Some(registry) = &self.0.registry {
            let result = registry.register(root, None, None).await;
            let entry = if matches!(result, Err(WorkspaceError::Conflict))
                && let Some(settings) = &self.0.settings
            {
                settings.reload().await?;
                registry.register(root, None, None).await?
            } else {
                result?
            };
            return Ok(ProjectSummary {
                directory: entry.directory().to_path_buf(),
                name: entry.name().to_owned(),
            });
        }
        let name = root
            .path()
            .file_name()
            .unwrap_or(root.path().as_os_str())
            .to_string_lossy()
            .into_owned();
        Ok(ProjectSummary {
            directory: root.path().to_path_buf(),
            name,
        })
    }

    pub async fn list_projects(&self) -> Result<Vec<ProjectSummary>, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            let Some(registry) = &handle.0.registry else {
                return Ok(Vec::new());
            };
            Ok(registry
                .recent()?
                .into_iter()
                .map(|entry| ProjectSummary {
                    directory: entry.directory().to_path_buf(),
                    name: entry.name().to_owned(),
                })
                .collect())
        })
        .await
    }

    pub async fn close_project(&self) -> Result<(), AppError> {
        self.close(false).await
    }

    pub(super) async fn close(&self, shutdown: bool) -> Result<(), AppError> {
        let handle = self.clone();
        self.on_runtime(async move { handle.close_inner(shutdown).await })
            .await
    }

    async fn close_inner(&self, shutdown: bool) -> Result<(), AppError> {
        let _lifecycle = self.0.lifecycle.lock().await;
        if self.state().closed {
            return if shutdown {
                Ok(())
            } else {
                Err(app_error("app.shutdown_in_progress"))
            };
        }
        let ids = self.freeze_project();
        let result = async {
            self.settle_project_operations().await?;
            self.flush_canvases(ids).await?;
            let directory = self
                .state()
                .project
                .as_ref()
                .map(|project| project.root.path().to_path_buf());
            if !shutdown && let (Some(registry), Some(path)) = (&self.0.registry, directory) {
                let result = registry.clear_current(&path).await;
                if matches!(result, Err(WorkspaceError::Conflict))
                    && let Some(settings) = &self.0.settings
                {
                    settings.reload().await?;
                    registry.clear_current(&path).await?;
                } else {
                    result?;
                }
            }
            Ok::<(), AppError>(())
        }
        .await;
        if let Err(error) = result {
            self.resume_project();
            return Err(error);
        }
        let mut state = self.state();
        let project = state.project.take();
        state.clear_watcher_failure();
        state.closing = false;
        state.closed = shutdown;
        if project.is_some() {
            state.emit(AppEvent::ProjectChanged(None));
            logging::info!("project closed");
        }
        if shutdown {
            state.events = None;
        }
        drop(state);
        drop(project);
        Ok(())
    }

    fn freeze_project(&self) -> Vec<CanvasId> {
        let mut state = self.state();
        state.closing = true;
        let Some(project) = &mut state.project else {
            return Vec::new();
        };
        for canvas in project.canvases.values() {
            canvas.cancel_timer();
        }
        project.canvases.keys().copied().collect()
    }

    fn resume_project(&self) {
        let mut state = self.state();
        state.closing = false;
        let canvases = state
            .project
            .as_ref()
            .map(|project| {
                project
                    .canvases
                    .values()
                    .filter(|canvas| canvas.is_modified() && canvas.save().save_error.is_none())
                    .cloned()
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        drop(state);
        for canvas in canvases {
            self.schedule_save(canvas);
        }
    }

    async fn flush_canvases(&self, ids: Vec<CanvasId>) -> Result<(), AppError> {
        for id in ids {
            let slot = self.canvas_slot(&id)?;
            self.save_inner(slot, None, true).await?;
        }
        Ok(())
    }

    pub async fn open_canvas(&self, path: &WorkspacePath) -> Result<CanvasView, AppError> {
        let handle = self.clone();
        let path = path.clone();
        self.on_runtime(async move { handle.open_canvas_inner(path).await })
            .await
    }

    async fn open_canvas_inner(&self, path: WorkspacePath) -> Result<CanvasView, AppError> {
        let (project_id, watch_revision, workspace) = {
            let state = self.state();
            state.available()?;
            let project = state.project()?;
            if let Some((_, canvas)) = project
                .canvases
                .iter()
                .find(|(_, canvas)| canvas.path == path)
            {
                return Ok(canvas.view());
            }
            (
                project.id,
                project.watch_revision,
                project.workspace.clone(),
            )
        };
        let snapshot = workspace.read(&path, &CancellationToken::default()).await?;
        let path = snapshot.path().clone();
        let entry = snapshot.entry_key().clone();
        let (bytes, revision) = snapshot.into_parts();
        let document = tokio::task::spawn_blocking(move || CanvasDocument::parse(&bytes))
            .await
            .map_err(join_error)?;
        let mut state = self.state();
        state.available()?;
        let project = state.project()?;
        if project.id != project_id {
            return Err(app_error("app.not_found"));
        }
        if let Some((_, canvas)) = project
            .canvases
            .iter()
            .find(|(_, canvas)| canvas.entry == entry || canvas.path == path)
        {
            return Ok(canvas.view());
        }
        let needs_check = project.watch_revision != watch_revision;
        let id = CanvasId(state.id());
        let canvas = CanvasSlot::new(id, path, entry, revision, document?);
        let view = canvas.view();
        if let Some(project) = &mut state.project {
            project.canvases.insert(id, canvas);
        }
        state.emit(AppEvent::CanvasOpened { canvas: id });
        drop(state);
        if needs_check {
            let handle = self.clone();
            self.0
                .runtime
                .spawn(async move { handle.refresh_external_change(id).await });
        }
        Ok(view)
    }
}

impl State {
    fn clear_watcher_failure(&mut self) {
        self.unavailable
            .retain(|error| error.code().as_str() != "app.workspace_watcher_unavailable");
    }
}
