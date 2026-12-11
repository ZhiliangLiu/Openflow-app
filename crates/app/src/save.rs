use std::sync::Arc;

use tokio::time::{Instant, sleep_until};
use types::CancellationToken;
use workspace::{FileContent, WriteMode};

use super::*;

const AUTOSAVE_DELAY: Duration = Duration::from_millis(500);

impl AppHandle {
    pub async fn apply_canvas(
        &self,
        id: &CanvasId,
        command: CanvasCommand,
    ) -> Result<CanvasChange, AppError> {
        let handle = self.clone();
        let id = *id;
        self.on_runtime(async move {
            handle
                .apply_canvas_inner_checked(
                    id,
                    command,
                    Option::<fn() -> Result<(), AppError>>::None,
                )
                .await
        })
        .await
    }

    pub(crate) async fn apply_canvas_checked<F>(
        &self,
        id: &CanvasId,
        command: CanvasCommand,
        check: F,
    ) -> Result<CanvasChange, AppError>
    where
        F: FnOnce() -> Result<(), AppError> + Send + 'static,
    {
        let handle = self.clone();
        let id = *id;
        self.on_runtime(async move {
            handle
                .apply_canvas_inner_checked(id, command, Some(check))
                .await
        })
        .await
    }

    async fn apply_canvas_inner_checked<F>(
        &self,
        id: CanvasId,
        command: CanvasCommand,
        check: Option<F>,
    ) -> Result<CanvasChange, AppError>
    where
        F: FnOnce() -> Result<(), AppError>,
    {
        self.state().available()?;
        let slot = self.canvas_slot(&id)?;
        let mut session = slot.session.lock().await;
        if let Some(check) = check {
            check()?;
        }
        let revision = session.edit_revision();
        let was_dirty = session.is_modified();
        let change = session.apply(command)?;
        if session.edit_revision() != revision {
            slot.publish(&session);
            let dirty = session.is_modified();
            drop(session);
            self.schedule_save(Arc::clone(&slot));
            let mut state = self.state();
            state.emit(AppEvent::CanvasChanged {
                canvas: id,
                change: change.clone(),
            });
            if !was_dirty && dirty {
                state.emit(AppEvent::CanvasDirty {
                    canvas: id,
                    dirty: true,
                });
            }
        }
        Ok(change)
    }

    pub async fn undo(&self, id: &CanvasId) -> Result<Option<CanvasChange>, AppError> {
        self.history(*id, false).await
    }

    pub async fn redo(&self, id: &CanvasId) -> Result<Option<CanvasChange>, AppError> {
        self.history(*id, true).await
    }

    async fn history(&self, id: CanvasId, redo: bool) -> Result<Option<CanvasChange>, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            let slot = handle.canvas_slot(&id)?;
            let mut session = slot.session.lock().await;
            let revision = session.edit_revision();
            let was_dirty = session.is_modified();
            let change = if redo {
                session.redo()?
            } else {
                session.undo()?
            };
            if session.edit_revision() != revision {
                slot.publish(&session);
                let dirty = session.is_modified();
                drop(session);
                handle.schedule_save(Arc::clone(&slot));
                let mut state = handle.state();
                if let Some(change) = change.clone() {
                    state.emit(AppEvent::CanvasChanged { canvas: id, change });
                }
                if !was_dirty && dirty {
                    state.emit(AppEvent::CanvasDirty {
                        canvas: id,
                        dirty: true,
                    });
                }
            }
            Ok(change)
        })
        .await
    }

    pub(super) fn schedule_save(&self, slot: Arc<CanvasSlot>) {
        slot.cancel_timer();
        let deadline = Instant::now() + AUTOSAVE_DELAY;
        let id = slot.id;
        let weak = Arc::downgrade(&self.0);
        let lane = Arc::clone(&slot.lane);
        {
            let mut save = slot.save();
            if save.conflict {
                return;
            }
            save.deadline = Some(deadline);
            let timer = self.0.runtime.spawn(async move {
                sleep_until(deadline).await;
                let lane = lane.lock_owned().await;
                let Some(shared) = weak.upgrade() else {
                    return;
                };
                let handle = AppHandle(shared);
                let _lane = lane;
                let Ok(slot) = handle.canvas_slot(&id) else {
                    return;
                };
                if let Err(error) = handle
                    .save_locked(slot, None, Some(deadline), false, true)
                    .await
                {
                    let state = handle.state();
                    if !state.closing
                        && !state.closed
                        && state
                            .canvas(&id)
                            .is_ok_and(|canvas| canvas.save().save_error.is_none())
                    {
                        logging::warn!(error.code = %error.code(), error.id = %error.id(), "autosave did not complete");
                    }
                }
            });
            save.timer = Some(timer.abort_handle());
        }
    }

    pub async fn save_canvas(
        &self,
        id: &CanvasId,
        resolution: Option<SaveResolution>,
    ) -> Result<(), AppError> {
        let slot = self.canvas_slot(id)?;
        let handle = self.clone();
        self.on_runtime(async move { handle.save_inner(slot, resolution, false).await })
            .await
    }

    pub(super) async fn save_inner(
        &self,
        slot: Arc<CanvasSlot>,
        resolution: Option<SaveResolution>,
        closing: bool,
    ) -> Result<(), AppError> {
        if matches!(&resolution, Some(SaveResolution::Reload { .. })) {
            slot.cancel_timer();
        }
        let lane = Arc::clone(&slot.lane);
        let _lane = lane.lock().await;
        self.save_locked(slot, resolution, None, closing, false)
            .await
    }

    async fn save_locked(
        &self,
        slot: Arc<CanvasSlot>,
        resolution: Option<SaveResolution>,
        deadline: Option<Instant>,
        closing: bool,
        from_timer: bool,
    ) -> Result<(), AppError> {
        if let Some(SaveResolution::Reload { edit_revision }) = resolution {
            let workspace = {
                let state = self.state();
                state.available()?;
                state.project()?.workspace.clone()
            };
            {
                let session = slot.session.lock().await;
                if session.edit_revision() != edit_revision {
                    return Err(app_error("app.stale_edit"));
                }
            }
            return self.reload_canvas(&workspace, slot, edit_revision).await;
        }

        let workspace = {
            let state = self.state();
            if state.closed || (!closing && state.closing) {
                return Err(app_error("app.shutdown_in_progress"));
            }
            state.project()?.workspace.clone()
        };
        let mode = {
            let mut save = slot.save();
            if deadline.is_some() && save.deadline != deadline {
                return Ok(());
            }
            match &resolution {
                Some(SaveResolution::SaveCopy(_)) => WriteMode::CreateNew,
                Some(SaveResolution::Overwrite { observed_revision }) => match observed_revision {
                    Some(expected) => WriteMode::Overwrite {
                        expected: Some(expected.clone()),
                    },
                    None => WriteMode::CreateNew,
                },
                Some(SaveResolution::Reload { .. }) => return Err(app_error("app.stale_edit")),
                None => {
                    save.deadline = None;
                    if let Some(timer) = save.timer.take()
                        && !from_timer
                    {
                        timer.abort();
                    }
                    if save.conflict {
                        return Err(save
                            .save_error
                            .clone()
                            .unwrap_or_else(|| app_error("app.conflict")));
                    }
                    WriteMode::Overwrite {
                        expected: Some(save.disk_revision.clone()),
                    }
                }
            }
        };

        let (edit_revision, document) = {
            let session = slot.session.lock().await;
            if resolution.is_none() && !session.is_modified() {
                return Ok(());
            }
            (session.edit_revision(), session.shared_document())
        };
        let bytes = match tokio::task::spawn_blocking(move || document.to_bytes()).await {
            Ok(bytes) => bytes,
            Err(error) => return self.save_failed(&slot, join_error(error), false),
        };
        if let Some(SaveResolution::SaveCopy(destination)) = resolution {
            workspace.write(&destination, &bytes?, mode).await?;
            return Ok(());
        }
        let writing = match bytes {
            Ok(bytes) => {
                workspace
                    .write_checked(&slot.path, &bytes, mode, &slot.entry)
                    .await
            }
            Err(error) => return self.save_failed(&slot, error.into(), false),
        };
        match writing {
            Ok(disk_revision) => {
                self.save_completed(&slot, edit_revision, disk_revision)
                    .await
            }
            Err(error @ (WorkspaceError::Conflict | WorkspaceError::AlreadyExists)) => {
                let observed = workspace
                    .read(&slot.path, &CancellationToken::default())
                    .await;
                if let Err(observation_error) = self.record_observation(&slot, observed) {
                    logging::warn!(error.code = %observation_error.code(), error.id = %observation_error.id(), "could not read save conflict target");
                }
                let conflict = AppError::builder(ErrorCode::from_static("app.conflict"))
                    .retryable(true)
                    .cause(error.code())
                    .build();
                self.save_failed(&slot, conflict, true)
            }
            Err(error) => self.save_failed(&slot, error.into(), false),
        }
    }

    async fn save_completed(
        &self,
        slot: &Arc<CanvasSlot>,
        edit_revision: u64,
        disk_revision: FileRevision,
    ) -> Result<(), AppError> {
        let (was_dirty, dirty) = {
            let mut session = slot.session.lock().await;
            let was_dirty = session.is_modified();
            session.mark_saved(edit_revision);
            slot.publish(&session);
            let dirty = session.is_modified();
            let mut save = slot.save();
            save.disk_revision = disk_revision;
            save.save_error = None;
            save.conflict = false;
            save.external_change = None;
            save.saved_at = Some(std::time::Instant::now());
            (was_dirty, dirty)
        };
        let mut state = self.state();
        if state
            .canvas(&slot.id)
            .is_ok_and(|current| Arc::ptr_eq(current, slot))
        {
            if was_dirty != dirty {
                state.emit(AppEvent::CanvasDirty {
                    canvas: slot.id,
                    dirty,
                });
            }
            state.emit(AppEvent::SaveSucceeded { canvas: slot.id });
        }
        let closing = state.closing;
        drop(state);
        if dirty && !closing {
            self.schedule_save(Arc::clone(slot));
        }
        Ok(())
    }

    fn save_failed(
        &self,
        slot: &Arc<CanvasSlot>,
        error: AppError,
        conflict: bool,
    ) -> Result<(), AppError> {
        {
            let mut save = slot.save();
            save.save_error = Some(error.clone());
            save.conflict |= conflict;
            if save.conflict {
                save.deadline = None;
                if let Some(timer) = save.timer.take() {
                    timer.abort();
                }
            }
        }
        logging::warn!(error.code = %error.code(), error.id = %error.id(), "canvas save failed");
        self.state().emit(AppEvent::SaveFailed {
            canvas: slot.id,
            error: error.clone(),
        });
        Err(error)
    }

    async fn reload_canvas(
        &self,
        workspace: &Workspace,
        slot: Arc<CanvasSlot>,
        edit_revision: u64,
    ) -> Result<(), AppError> {
        let snapshot = workspace
            .read(&slot.path, &CancellationToken::default())
            .await?;
        let path = snapshot.path().clone();
        let entry = snapshot.entry_key().clone();
        let (bytes, revision) = snapshot.into_parts();
        let document = tokio::task::spawn_blocking(move || CanvasDocument::parse(&bytes))
            .await
            .map_err(join_error)??;
        let session = slot.session.lock().await;
        if session.edit_revision() != edit_revision {
            return Err(app_error("app.stale_edit"));
        }
        let old_id = slot.id;
        {
            let mut state = self.state();
            state.available()?;
            if !Arc::ptr_eq(state.canvas(&old_id)?, &slot) {
                return Err(app_error("app.not_found"));
            }
            if state
                .project()?
                .canvases
                .iter()
                .any(|(other, canvas)| *other != old_id && canvas.entry == entry)
            {
                return Err(app_error("app.canvas_already_open"));
            }
            let new_id = CanvasId(state.id());
            let new_slot = CanvasSlot::new(new_id, path, entry, revision, document);
            if let Some(project) = &mut state.project {
                project.canvases.remove(&old_id);
                project.canvases.insert(new_id, new_slot);
            }
            state.emit(AppEvent::CanvasReloaded {
                previous: old_id,
                canvas: new_id,
            });
        }
        self.cancel_for_canvas(old_id);
        Ok(())
    }

    pub(super) async fn refresh_external_change(&self, id: CanvasId) {
        let Ok(slot) = self.canvas_slot(&id) else {
            return;
        };
        let lane = Arc::clone(&slot.lane);
        let _lane = lane.lock().await;
        let workspace = {
            let state = self.state();
            let Ok(project) = state.project() else {
                return;
            };
            project.workspace.clone()
        };
        let observed = workspace
            .read(&slot.path, &CancellationToken::default())
            .await;
        if let Err(error) = self.record_observation(&slot, observed) {
            let mut state = self.state();
            if state.canvas(&id).is_ok() {
                logging::warn!(error.code = %error.code(), error.id = %error.id(), "canvas file check failed");
                state.emit(AppEvent::CanvasCheckFailed { canvas: id, error });
            }
        }
    }

    fn record_observation(
        &self,
        slot: &Arc<CanvasSlot>,
        observed: Result<FileContent, WorkspaceError>,
    ) -> Result<(), AppError> {
        let change = match observed {
            Ok(snapshot) => {
                let same_entry = snapshot.entry_key() == &slot.entry;
                let (_, revision) = snapshot.into_parts();
                let baseline = slot.save().disk_revision.clone();
                if same_entry && revision == baseline {
                    None
                } else {
                    Some(ExternalFileChange::Modified { revision })
                }
            }
            Err(WorkspaceError::NotFound) => Some(ExternalFileChange::Removed),
            Err(error) => return Err(error.into()),
        };
        let path = slot.path.clone();
        let mut save = slot.save();
        if save.external_change != change {
            save.external_change = change.clone();
            drop(save);
            self.state().emit(AppEvent::ExternalChange { path, change });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use canvas::Viewport;

    async fn app_with_canvas(directory: &Path) -> (AppHandle, CanvasId, WorkspacePath, Workspace) {
        let root = WorkspaceRoot::open(directory).await.expect("root");
        let lease = root
            .try_lock_editing(&directory.join("locks"))
            .await
            .expect("lease");
        let workspace = Workspace::new(root.clone());
        let path = WorkspacePath::parse("Canvas.json").expect("path");
        let initial = CanvasDocument::new();
        workspace
            .write(
                &path,
                &initial.to_bytes().expect("bytes"),
                WriteMode::CreateNew,
            )
            .await
            .expect("initial file");
        let snapshot = workspace
            .read(&path, &CancellationToken::default())
            .await
            .expect("snapshot");
        let entry = snapshot.entry_key().clone();
        let (_, baseline) = snapshot.into_parts();
        let id = CanvasId(2);
        let slot = CanvasSlot::new(id, path.clone(), entry, baseline, initial);
        let handle = AppHandle(Arc::new(Shared {
            runtime: tokio::runtime::Handle::current(),
            installation: root.clone(),
            data_directory: directory.to_path_buf(),
            storage: StoragePaths::from_app_config(&AppConfig::new(
                directory.to_path_buf(),
                root.path().to_path_buf(),
                LogConfig::new(directory.join("logs"), "test").with_stderr(false),
            )),
            startup_directory: None,
            lock_directory: directory.join("locks"),
            lock_error: None,
            ports: PlatformPorts::default(),
            credentials: Arc::new(crate::credentials::SystemCredentialStore::new()),
            updates: Arc::new(crate::updates::UpdateCoordinator::new(
                UpdateConfig::development(),
            )),
            registry: None,
            settings: None,
            logs: None,
            media: Arc::new(crate::media_generation::MediaCoordinator::new()),
            agent: Arc::new(crate::adapters::session_store::AgentCoordinator::new()),
            clipboard: StateMutex::new(None),
            clipboard_lock: Mutex::new(()),
            settings_error: None,
            lifecycle: Mutex::new(()),
            personalization_lock: Mutex::new(()),
            balance_cache: StateMutex::new(Default::default()),
            quote_cache: StateMutex::new(Default::default()),
            media_loopback_downloads: false,
            #[cfg(feature = "test-support")]
            scripted_text: StateMutex::new(None),
            state: StateMutex::new(State {
                project: Some(Project {
                    id: 1,
                    workspace: workspace.clone(),
                    case_insensitive_root: super::project_checks::case_insensitive_root(
                        root.path(),
                    ),
                    root,
                    _lease: Some(lease),
                    watcher: None,
                    watch_revision: 0,
                    file_ops: Arc::new(Mutex::new(())),
                    summary: ProjectSummary::new(directory.to_path_buf(), "test".into(), None),
                    semantic: None,
                    canvases: HashMap::from([(id, slot)]),
                    documents: HashMap::new(),
                    node_runs: HashMap::new(),
                }),
                closing: false,
                closed: false,
                sequence: 0,
                next_id: 2,
                events: None,
                unavailable: Vec::new(),
                tasks: crate::tasks::TaskRegistry::default(),
            }),
        }));
        (handle, id, path, workspace)
    }

    #[tokio::test(start_paused = true)]
    async fn older_completion_advances_disk_baseline_without_clearing_new_edit() {
        let directory = tempfile::tempdir().expect("project");
        let (handle, id, path, workspace) = app_with_canvas(directory.path()).await;
        let (entry, baseline) = {
            let state = handle.state();
            let canvas = state.canvas(&id).expect("canvas");
            (canvas.entry.clone(), canvas.save().disk_revision.clone())
        };

        handle
            .apply_canvas(&id, viewport(1.0))
            .await
            .expect("first edit");
        let submitted = handle.canvas_view(&id).expect("first snapshot");
        handle
            .apply_canvas(&id, viewport(2.0))
            .await
            .expect("second edit");
        let published = workspace
            .write_checked(
                &path,
                &submitted.document().to_bytes().expect("first bytes"),
                WriteMode::Overwrite {
                    expected: Some(baseline),
                },
                &entry,
            )
            .await
            .expect("first publication");
        let slot = handle.canvas_slot(&id).expect("slot");
        handle
            .save_completed(&slot, submitted.edit_revision(), published)
            .await
            .expect("older completion");
        assert!(handle.subscribe().0.canvases()[0].is_modified());

        handle
            .save_canvas(&id, None)
            .await
            .expect("save against updated disk baseline");
        assert!(!handle.subscribe().0.canvases()[0].is_modified());
        let saved = workspace
            .read(&path, &CancellationToken::default())
            .await
            .expect("saved file");
        let (bytes, _) = saved.into_parts();
        assert_eq!(
            CanvasDocument::parse(&bytes)
                .expect("saved canvas")
                .viewport()
                .x(),
            2.0
        );
    }

    #[tokio::test(start_paused = true)]
    async fn reload_cancels_queued_autosave_before_reading_disk() {
        let directory = tempfile::tempdir().expect("project");
        let (handle, id, path, workspace) = app_with_canvas(directory.path()).await;
        let lane = handle.canvas_slot(&id).expect("slot").lane.clone();
        let guard = lane.lock().await;
        handle
            .apply_canvas(&id, viewport(10.0))
            .await
            .expect("local edit");
        let edit_revision = handle.canvas_view(&id).expect("view").edit_revision();
        tokio::time::advance(AUTOSAVE_DELAY).await;
        for _ in 0..8 {
            tokio::task::yield_now().await;
        }
        let reload = {
            let handle = handle.clone();
            tokio::spawn(async move {
                handle
                    .save_canvas(&id, Some(SaveResolution::Reload { edit_revision }))
                    .await
            })
        };
        for _ in 0..16 {
            if handle
                .canvas_slot(&id)
                .expect("canvas")
                .save()
                .deadline
                .is_none()
            {
                break;
            }
            tokio::task::yield_now().await;
        }
        assert!(
            handle
                .canvas_slot(&id)
                .expect("canvas")
                .save()
                .deadline
                .is_none()
        );
        let mut external = CanvasSession::open(CanvasDocument::new());
        external.apply(viewport(20.0)).expect("external edit");
        let bytes = external.document().to_bytes().expect("external bytes");
        workspace
            .write(&path, &bytes, WriteMode::Overwrite { expected: None })
            .await
            .expect("external write");
        drop(guard);
        reload.await.expect("join").expect("reload");
        let reopened = handle.open_canvas(&path).await.expect("reopened canvas");
        assert_eq!(reopened.document().viewport().x(), 20.0);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn reload_cancels_an_active_run_without_holding_the_state_lock() {
        let directory = tempfile::tempdir().expect("project");
        let (handle, id, path, _workspace) = app_with_canvas(directory.path()).await;
        let registration = handle.register_task_with(
            TaskId::new(),
            Some(1),
            TaskState::Queued,
            crate::tasks::TaskDescriptor::new(crate::TaskType::CanvasRun),
            None,
        );
        crate::canvas_run::insert_active_run_for_test(
            &handle,
            id,
            1,
            registration.task_id.clone(),
            registration.execution_id,
        );
        let edit_revision = handle.canvas_view(&id).expect("view").edit_revision();
        let reload = {
            let handle = handle.clone();
            tokio::spawn(async move {
                handle
                    .save_canvas(&id, Some(SaveResolution::Reload { edit_revision }))
                    .await
            })
        };
        let result = tokio::time::timeout(Duration::from_secs(5), reload)
            .await
            .expect("reload must not deadlock while cancelling the active run")
            .expect("join");
        result.expect("reload");
        assert!(registration.cancel.is_cancelled());
        handle.open_canvas(&path).await.expect("reopened canvas");
    }

    fn viewport(x: f64) -> CanvasCommand {
        CanvasCommand::SetViewport {
            viewport: Viewport::new(x, 0.0, 1.0).expect("viewport"),
        }
    }
}
