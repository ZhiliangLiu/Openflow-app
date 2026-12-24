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
                .switch_project(location, crate::semantic::ProjectOpenMode::Semantic, None)
                .await
        })
        .await
    }

    pub(crate) async fn switch_project(
        &self,
        location: ProjectLocation,
        mode: crate::semantic::ProjectOpenMode,
        relocate_from: Option<PathBuf>,
    ) -> Result<ProjectSummary, AppError> {
        let started = std::time::Instant::now();
        let result = self
            .switch_project_inner(location, mode, relocate_from, started)
            .await;
        if let Err(error) = &result {
            logging::log_app_error!(
                warn,
                error,
                duration_ms = started.elapsed().as_millis() as u64,
                "app.project_open_failed"
            );
        }
        result
    }

    async fn switch_project_inner(
        &self,
        location: ProjectLocation,
        mode: crate::semantic::ProjectOpenMode,
        relocate_from: Option<PathBuf>,
        started: std::time::Instant,
    ) -> Result<ProjectSummary, AppError> {
        let _lifecycle = self.0.lifecycle.lock().await;
        self.state().available()?;
        let workspace_open_started = std::time::Instant::now();
        let root = WorkspaceRoot::open(&location.0).await?;
        super::project_checks::check_project_location(&self.0, &root)?;
        let workspace_open_ms = workspace_open_started.elapsed().as_millis() as u64;
        if let Some(project) = &self.state().project
            && project.root.same_directory(&root)
        {
            return Ok(project.summary.clone());
        }
        let workspace = Workspace::new(root.clone());
        let resolve_plan_started = std::time::Instant::now();
        let plan = self.resolve_semantic_open(&root, &workspace, mode).await?;
        let lease = root.try_lock_editing(&self.0.lock_directory).await?;
        let plan = if plan.copy {
            self.rewrite_copy_identity(&workspace, plan).await?
        } else {
            plan
        };
        let plan = crate::semantic::SemanticOpenPlan {
            relocate_from: relocate_from.clone(),
            ..plan
        };
        let resolve_plan_ms = resolve_plan_started.elapsed().as_millis() as u64;
        self.freeze_project();
        let previous_id = self.state().project.as_ref().map(|project| project.id);
        let runtime_id = self.state().id();
        let weak = Arc::downgrade(&self.0);
        let watch_started = std::time::Instant::now();
        let watcher = workspace.watch().await;
        let watch_ms = watch_started.elapsed().as_millis() as u64;
        let watcher_failure = match &watcher {
            Ok(_) => None,
            Err(error) => Some(super::watcher::watcher_error(Some(error.code()))),
        };
        let mut settle_ms = 0;
        let mut prepare_ms = 0;
        let mut close_prev = std::time::Duration::ZERO;
        let result: Result<(ProjectSummary, crate::semantic::SemanticOpen), AppError> = async {
            let settle_started = std::time::Instant::now();
            self.settle_project_operations().await?;
            settle_ms = settle_started.elapsed().as_millis() as u64;
            let epoch = ProjectEpoch::new(plan.manifest.id().clone(), runtime_id);
            let prepare_started = std::time::Instant::now();
            let opened = self
                .prepare_semantic_project(&root, &workspace, plan, epoch)
                .await?;
            prepare_ms = prepare_started.elapsed().as_millis() as u64;
            let close_started = std::time::Instant::now();
            if previous_id.is_some() {
                self.close_history_hooks().await;
            }
            if let Some(previous_id) = previous_id {
                self.close_all_for_project(previous_id).await;
                self.cancel_all_for_project(previous_id);
            }
            close_prev += close_started.elapsed();
            let (project_id, name) = opened.project.manifest_summary();
            let summary = ProjectSummary::new(
                root.path().to_path_buf(),
                name,
                Some(project_id.as_str().to_owned()),
            );
            Ok((summary, opened))
        }
        .await;
        let (summary, semantic_open) = match result {
            Ok(result) => result,
            Err(error) => {
                self.resume_project();
                return Err(error);
            }
        };
        let close_started = std::time::Instant::now();
        if let Some(previous_id) = previous_id {
            self.0.plugins.invalidate_project(previous_id);
            self.invalidate_project_interactions(previous_id);
            self.0.agent.on_project_closed(previous_id).await;
            self.0.media.on_project_closed(previous_id).await;
            self.0.plugins.on_project_closed(previous_id).await;
        }
        close_prev += close_started.elapsed();
        let timings = semantic_open.timings;
        let case_insensitive_root = super::project_checks::case_insensitive_root(root.path());
        let warnings = semantic_open.warnings;
        let recovered_tasks = semantic_open.recovered_tasks;
        let semantic = semantic_open.project;
        let snapshot = semantic.snapshot();
        let symbols = crate::semantic::snapshot_symbols(&snapshot);
        let semantic_project = semantic.epoch().project().clone();
        let history_version = semantic.history_version();
        let can_undo = semantic.can_undo();
        let can_redo = semantic.can_redo();
        let previous = {
            let mut state = self.state();
            state.clear_watcher_failure();
            let id = runtime_id;
            let previous = state.project.replace(Project {
                id,
                root,
                case_insensitive_root,
                workspace,
                summary: summary.clone(),
                documents: HashMap::new(),
                semantic: semantic.clone(),
                watcher: None,
                watch_revision: 0,
                watch_metrics: Arc::new(super::watcher::WatchBatchCounters::default()),
                file_ops: Arc::new(Mutex::new(())),
                _lease: lease,
            });
            state.closing = false;
            let recovered_tasks = state.tasks.seed_recovered_tasks(id, recovered_tasks);
            state.emit(AppEvent::ProjectChanged(Some(summary.clone())));
            state.emit(AppEvent::ProjectsChanged);
            for task in recovered_tasks {
                state.emit(AppEvent::TaskChanged { task });
            }
            {
                state.emit(AppEvent::SemanticSnapshotChanged {
                    project: semantic_project.clone(),
                    version: snapshot.version(),
                    snapshot,
                    paths: Vec::new(),
                    symbols,
                });
                state.emit(AppEvent::ProjectHistoryChanged {
                    project: semantic_project,
                    version: history_version,
                    can_undo,
                    can_redo,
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
        let close_started = std::time::Instant::now();
        if let Some(mut previous) = previous {
            if let Some(watcher) = previous.watcher.take() {
                watcher.abort();
            }
            let _previous_id = previous.id;
            if let Err(error) = self.close_connector_browser_inner().await {
                logging::warn!(
                    error.code = %error.code(),
                    "app.connector_browser_close_failed_on_project_switch"
                );
            }
            drop(previous);
        }
        close_prev += close_started.elapsed();
        if let Ok(mut watcher) = watcher {
            let pending = watcher.drain_pending();
            let handle = tokio::spawn(super::watcher::watch_project(weak, runtime_id, watcher))
                .abort_handle();
            {
                let mut state = self.state();
                if let Some(project) = state
                    .project
                    .as_mut()
                    .filter(|project| project.id == runtime_id)
                {
                    project.watcher = Some(handle);
                }
            }
            if !pending.is_empty() {
                super::watcher::process_watch_changes(self, runtime_id, pending, true).await;
            }
        }
        self.0.runtime.spawn({
            let handle = self.clone();
            async move { handle.clean_up_opened_project(runtime_id).await }
        });
        logging::info!(
            project_id = %runtime_id,
            duration_ms = started.elapsed().as_millis() as u64,
            workspace_open_ms,
            resolve_plan_ms,
            watch_ms,
            settle_ms,
            prepare_ms,
            discover_ms = timings.discover_ms,
            snapshot_ms = timings.snapshot_ms,
            recover_tasks_ms = timings.recover_tasks_ms,
            registry_ms = timings.registry_ms,
            close_prev_ms = close_prev.as_millis() as u64,
            "app.project_opened"
        );
        Ok(summary)
    }

    async fn clean_up_opened_project(&self, runtime_id: u64) {
        let Ok(operation) = self.begin_in_flight_operation(true) else {
            return;
        };
        let cancel = operation.cancellation();
        let Some((workspace, semantic)) = self.claim_housekeeping(runtime_id, &cancel) else {
            return;
        };
        {
            let _lane = semantic.lane.lock().await;
            crate::scratch::sweep_scratch_sessions(
                &workspace,
                std::time::SystemTime::now(),
                crate::scratch::SCRATCH_SESSION_MAX_AGE,
                &cancel,
            )
            .await;
        }
        if cancel.is_cancelled() {
            return;
        }
        if let Err(error) = self.purge_expired_trash(&workspace, &semantic).await {
            logging::warn!(
                error.code = %error.code(),
                "app.project_trash_expiry_failed_on_open"
            );
        }
    }

    fn claim_housekeeping(
        &self,
        runtime_id: u64,
        cancel: &CancellationToken,
    ) -> Option<(Workspace, Arc<crate::semantic::SemanticProject>)> {
        let state = self.state();
        state.available().ok()?;
        let project = state
            .project
            .as_ref()
            .filter(|project| project.id == runtime_id)?;
        project.semantic.housekeeping.set(cancel.clone()).ok()?;
        Some((project.workspace.clone(), Arc::clone(&project.semantic)))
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
        self.freeze_project();
        let result = async {
            self.settle_project_operations().await?;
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
            self.close_history_hooks().await;
            let open_project_id = self.state().project.as_ref().map(|project| project.id);
            if let Some(project_id) = open_project_id {
                self.close_all_for_project(project_id).await;
                self.cancel_all_for_project(project_id);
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
                    logging::info!("app.project_closed_discarding_unsaved_edits");
                } else {
                    logging::info!("app.project_closed");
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
            self.0.plugins.invalidate_project(closed_project_id);
            self.invalidate_project_interactions(closed_project_id);
            self.0.agent.on_project_closed(closed_project_id).await;
            self.0.media.on_project_closed(closed_project_id).await;
            self.0.plugins.on_project_closed(closed_project_id).await;
            if let Err(error) = self.close_connector_browser_inner().await {
                logging::warn!(
                    error.code = %error.code(),
                    "app.connector_browser_close_failed_on_project_close"
                );
            }
            drop(project);
        }
        Ok(())
    }

    fn freeze_project(&self) {
        let mut state = self.state();
        state.closing = true;
        if let Some(cancel) = state
            .project
            .as_ref()
            .and_then(|project| project.semantic.housekeeping.get())
        {
            cancel.cancel();
        }
    }

    fn resume_project(&self) {
        self.state().closing = false;
    }
}

impl State {
    fn clear_watcher_failure(&mut self) {
        self.unavailable
            .retain(|error| error.code().as_str() != "app.workspace_watcher_unavailable");
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;
    use std::time::{Duration, SystemTime};

    use super::*;

    fn write_scratch_session(directory: &Path, session: &str, age: Duration) -> PathBuf {
        let session = directory.join(".openflow/scratch").join(session);
        fs::create_dir_all(session.join("nodes")).expect("scratch session");
        fs::write(session.join("nodes/node.xml"), "<image-gen />").expect("scratch node");
        fs::File::open(&session)
            .expect("open scratch session")
            .set_times(fs::FileTimes::new().set_modified(SystemTime::now() - age))
            .expect("age scratch session");
        session
    }

    async fn app_with_project(temp: &Path) -> (App, AppHandle, PathBuf) {
        let data = temp.join("data");
        let installation = temp.join("installation");
        let directory = temp.join("project");
        for path in [&data, &installation, &directory] {
            fs::create_dir_all(path).expect("directory");
        }
        let config = AppConfig::new(
            data,
            installation,
            logging::LogConfig::new(temp.join("logs"), "test").with_stderr(false),
        )
        .with_lock_directory(temp.join("locks"))
        .with_runtime(tokio::runtime::Handle::current());
        let app = App::start(config, PlatformPorts::default())
            .await
            .expect("app");
        let handle = app.handle();
        handle
            .create_semantic_project(NewSemanticProject::new(directory.clone(), "Cleanup"))
            .await
            .expect("create project");
        (app, handle, directory)
    }

    #[tokio::test]
    async fn closing_a_project_cancels_its_cleanup_without_waiting_for_the_settle_deadline() {
        let temp = tempfile::tempdir().expect("temp");
        let (mut app, handle, _) = app_with_project(temp.path()).await;
        let (_, semantic) = handle.semantic_workspace().expect("project");
        let cancel = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let Some(cancel) = semantic.housekeeping.get() {
                    break cancel.clone();
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("cleanup starts after opening");
        assert!(!cancel.is_cancelled());

        let lane = semantic.lane.lock().await;
        let closer = tokio::spawn({
            let handle = handle.clone();
            async move { handle.close_project().await }
        });
        tokio::time::timeout(Duration::from_secs(5), cancel.cancelled())
            .await
            .expect("closing cancels the cleanup before the settle deadline");
        drop(lane);
        closer.await.expect("join close").expect("close project");
        app.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn opened_project_cleanup_runs_in_the_background_and_skips_closed_projects() {
        let temp = tempfile::tempdir().expect("temp");
        let (mut app, handle, directory) = app_with_project(temp.path()).await;
        let closed_id = handle.state().project().expect("project").id;
        handle.close_project().await.expect("close project");

        let day = Duration::from_secs(24 * 60 * 60);
        let old = write_scratch_session(&directory, "old", day * 8);
        let fresh = write_scratch_session(&directory, "fresh", day * 6);
        handle.clean_up_opened_project(closed_id).await;
        assert!(old.exists(), "cleanup of a closed project is skipped");

        handle
            .open_project(ProjectLocation::new(directory))
            .await
            .expect("reopen project");
        tokio::time::timeout(Duration::from_secs(10), async {
            while old.exists() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("old scratch session is swept after opening");
        assert!(fresh.exists());
        app.shutdown().await.expect("shutdown");
    }
}
