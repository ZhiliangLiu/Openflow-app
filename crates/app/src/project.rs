use std::path::PathBuf;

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
        self.on_runtime(async move {
            handle
                .switch_project(location, crate::semantic::ProjectOpenMode::Auto, None)
                .await
        })
        .await
    }

    pub(crate) async fn switch_project_with_mode(
        &self,
        location: ProjectLocation,
        mode: crate::semantic::ProjectOpenMode,
    ) -> Result<ProjectSummary, AppError> {
        self.switch_project(location, mode, None).await
    }

    pub(crate) async fn switch_project(
        &self,
        location: ProjectLocation,
        mode: crate::semantic::ProjectOpenMode,
        relocate_from: Option<PathBuf>,
    ) -> Result<ProjectSummary, AppError> {
        let _lifecycle = self.0.lifecycle.lock().await;
        self.state().available()?;
        let root = WorkspaceRoot::open(&location.0).await?;
        super::project_checks::check_project_location(&self.0, &root)?;
        let same_directory = {
            let state = self.state();
            if let Some(project) = &state.project
                && project.root.same_directory(&root)
            {
                let current_is_semantic = project.semantic.is_some();
                let reuse = match mode {
                    crate::semantic::ProjectOpenMode::Auto => true,
                    crate::semantic::ProjectOpenMode::Semantic
                    | crate::semantic::ProjectOpenMode::SemanticCopy
                    | crate::semantic::ProjectOpenMode::SemanticRelocate => current_is_semantic,
                };
                if reuse {
                    return Ok(project.summary.clone());
                }
                true
            } else {
                false
            }
        };
        let workspace = Workspace::new(root.clone());
        let mut semantic_plan = self.resolve_semantic_open(&root, &workspace, mode).await?;
        let mut new_lease = if same_directory {
            None
        } else {
            Some(root.try_lock_editing(&self.0.lock_directory).await?)
        };
        if let Some(plan) = semantic_plan.take() {
            let plan = if plan.copy {
                self.rewrite_copy_identity(&workspace, plan).await?
            } else {
                plan
            };
            let plan = crate::semantic::SemanticOpenPlan {
                relocate_from: relocate_from.clone(),
                ..plan
            };
            semantic_plan = Some(plan);
        }
        let ids = self.freeze_project();
        let previous_id = self.state().project.as_ref().map(|project| project.id);
        let runtime_id = self.state().id();
        let result: Result<(ProjectSummary, Option<crate::semantic::SemanticOpen>), AppError> =
            async {
                self.settle_project_operations().await?;
                self.flush_canvases(ids).await?;
                match semantic_plan {
                    Some(plan) => {
                        let epoch = ProjectEpoch::new(plan.manifest.id().clone(), runtime_id);
                        let opened = self
                            .prepare_semantic_project(&root, &workspace, plan, epoch)
                            .await?;
                        let (project_id, name) = opened.project.manifest_summary();
                        let summary = ProjectSummary::new(
                            root.path().to_path_buf(),
                            name,
                            Some(project_id.as_str().to_owned()),
                        );
                        Ok((summary, Some(opened)))
                    }
                    None => Ok((self.register_project(&root).await?, None)),
                }
            }
            .await;
        let (summary, semantic_open) = match result {
            Ok(result) => result,
            Err(error) => {
                self.resume_project();
                return Err(error);
            }
        };
        if previous_id.is_some() {
            self.close_history_hooks().await;
        }
        if let Some(previous_id) = previous_id {
            self.close_all_for_project(previous_id).await;
            self.cancel_all_for_project(previous_id);
            self.invalidate_project_interactions(previous_id);
            self.0.agent.on_project_closed(previous_id).await;
            self.0.media.on_project_closed(previous_id).await;
        }
        let case_insensitive_root = super::project_checks::case_insensitive_root(root.path());
        let watcher = workspace.watch().await;
        let (warnings, semantic) = match semantic_open {
            Some(opened) => (opened.warnings, Some(opened.project)),
            None => (Vec::new(), None),
        };
        let previous = {
            let mut state = self.state();
            state.clear_watcher_failure();
            let id = runtime_id;
            let weak = Arc::downgrade(&self.0);
            let (watcher, watcher_failure) = match watcher {
                Ok(watcher) => (
                    Some(
                        tokio::spawn(super::watcher::watch_project(weak, id, watcher))
                            .abort_handle(),
                    ),
                    None,
                ),
                Err(error) => (None, Some(super::watcher::watcher_error(Some(error)))),
            };
            let mut previous = state.project.take();
            let lease = new_lease
                .take()
                .or_else(|| previous.as_mut().and_then(|project| project._lease.take()));
            state.project = Some(Project {
                id,
                root,
                case_insensitive_root,
                workspace,
                summary: summary.clone(),
                canvases: HashMap::new(),
                documents: HashMap::new(),
                node_runs: HashMap::new(),
                semantic: semantic.clone(),
                watcher,
                watch_revision: 0,
                file_ops: Arc::new(Mutex::new(())),
                _lease: lease,
            });
            state.closing = false;
            state.emit(AppEvent::ProjectChanged(Some(summary.clone())));
            state.emit(AppEvent::ProjectsChanged);
            if let Some(semantic) = &semantic {
                let snapshot = semantic.snapshot();
                let symbols = crate::semantic::snapshot_symbols(&snapshot);
                let project = semantic.epoch().project().clone();
                state.emit(AppEvent::SemanticSnapshotChanged {
                    project: project.clone(),
                    version: snapshot.version(),
                    snapshot,
                    paths: Vec::new(),
                    symbols,
                });
                state.emit(AppEvent::ProjectHistoryChanged {
                    project,
                    version: semantic.history_version(),
                    can_undo: semantic.can_undo(),
                    can_redo: semantic.can_redo(),
                });
            }
            if let Some(error) = watcher_failure {
                state.capability_unavailable(error);
            }
            for warning in warnings {
                state.capability_unavailable(warning);
            }
            previous
        };
        if let Some(mut previous) = previous {
            if let Some(watcher) = previous.watcher.take() {
                watcher.abort();
            }
            let _previous_id = previous.id;
            if let Err(error) = self.close_connector_browser_inner().await {
                logging::warn!(
                    error.code = %error.code(),
                    "connector browser close failed on project switch"
                );
            }
            drop(previous);
        }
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
            return Ok(ProjectSummary::new(
                entry.directory().to_path_buf(),
                entry.name().to_owned(),
                entry.project_id().map(str::to_owned),
            ));
        }
        let name = root
            .path()
            .file_name()
            .unwrap_or(root.path().as_os_str())
            .to_string_lossy()
            .into_owned();
        Ok(ProjectSummary::new(root.path().to_path_buf(), name, None))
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
                .map(|entry| {
                    ProjectSummary::new(
                        entry.directory().to_path_buf(),
                        entry.name().to_owned(),
                        entry.project_id().map(str::to_owned),
                    )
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
        self.on_runtime(async move { handle.close_inner(shutdown, false).await })
            .await
    }

    pub(super) async fn close_inner(
        &self,
        shutdown: bool,
        discard_unsaved: bool,
    ) -> Result<(), AppError> {
        let _lifecycle = self.0.lifecycle.lock().await;
        if self.state().closed {
            return if shutdown {
                Ok(())
            } else {
                Err(app_error("app.shutdown_in_progress"))
            };
        }
        if !shutdown && discard_unsaved && self.state().project.is_none() {
            return Ok(());
        }
        let ids = self.freeze_project();
        let result = async {
            self.settle_project_operations().await?;
            if discard_unsaved {
                self.discard_canvases(ids).await?;
            } else {
                self.flush_canvases(ids).await?;
                self.close_history_hooks().await;
            }
            let directory = self
                .state()
                .project
                .as_ref()
                .map(|project| project.root.path().to_path_buf());
            let open_project_id = self.state().project.as_ref().map(|project| project.id);
            if let Some(project_id) = open_project_id {
                self.close_all_for_project(project_id).await;
                self.cancel_all_for_project(project_id);
            }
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
        let project = {
            let mut state = self.state();
            let project = state.project.take();
            state.clear_watcher_failure();
            state.closing = false;
            state.closed = shutdown;
            if project.is_some() {
                state.emit(AppEvent::ProjectChanged(None));
                state.emit(AppEvent::ProjectsChanged);
                if discard_unsaved {
                    logging::info!("project closed discarding unsaved edits");
                } else {
                    logging::info!("project closed");
                }
            }
            if shutdown {
                state.events = None;
            }
            project
        };
        if let Some(mut project) = project {
            if let Some(watcher) = project.watcher.take() {
                watcher.abort();
            }
            let closed_project_id = project.id;
            self.invalidate_project_interactions(closed_project_id);
            self.0.agent.on_project_closed(closed_project_id).await;
            self.0.media.on_project_closed(closed_project_id).await;
            if let Err(error) = self.close_connector_browser_inner().await {
                logging::warn!(
                    error.code = %error.code(),
                    "connector browser close failed on project close"
                );
            }
            drop(project);
        }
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

    async fn discard_canvases(&self, ids: Vec<CanvasId>) -> Result<(), AppError> {
        for id in ids {
            let slot = self.canvas_slot(&id)?;
            let lane = Arc::clone(&slot.lane);
            let _lane = lane.lock().await;
            slot.cancel_timer();
            let mut session = slot.session.lock().await;
            let revision = session.edit_revision();
            session.mark_saved(revision);
            slot.publish(&session);
            drop(session);
            let mut save = slot.save();
            save.conflict = false;
            save.save_error = None;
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
        let handle = self.clone();
        self.0
            .runtime
            .spawn(async move { handle.resume_pending_node_tasks(id).await });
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
