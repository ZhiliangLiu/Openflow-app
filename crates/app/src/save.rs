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
        Ok(self
            .edit_canvas(id, |session| session.apply(command).map(Some))?
            .unwrap_or_default())
    }

    pub async fn undo(&self, id: &CanvasId) -> Result<Option<CanvasChange>, AppError> {
        self.edit_canvas(id, |session| Ok(session.undo()))
    }

    pub async fn redo(&self, id: &CanvasId) -> Result<Option<CanvasChange>, AppError> {
        self.edit_canvas(id, |session| Ok(session.redo()))
    }

    fn edit_canvas(
        &self,
        id: &CanvasId,
        edit: impl FnOnce(&mut CanvasSession) -> Result<Option<CanvasChange>, canvas::CanvasError>,
    ) -> Result<Option<CanvasChange>, AppError> {
        let mut state = self.state();
        state.available()?;
        let canvas = state.canvas_mut(id)?;
        let revision = canvas.session.edit_revision();
        let was_dirty = canvas.session.is_modified();
        let change = edit(&mut canvas.session)?;
        if canvas.session.edit_revision() != revision {
            self.schedule_save(*id, canvas);
            if let Some(change) = change.clone() {
                state.emit(AppEvent::CanvasChanged {
                    canvas: *id,
                    change,
                });
            }
            if !was_dirty {
                state.emit(AppEvent::CanvasDirty {
                    canvas: *id,
                    dirty: true,
                });
            }
        }
        Ok(change)
    }

    pub(super) fn schedule_save(&self, id: CanvasId, canvas: &mut OpenCanvas) {
        canvas.cancel_timer();
        if canvas.conflict {
            return;
        }
        let deadline = Instant::now() + AUTOSAVE_DELAY;
        canvas.deadline = Some(deadline);
        let weak = Arc::downgrade(&self.0);
        let lane = canvas.lane.clone();
        let timer = tokio::spawn(async move {
            sleep_until(deadline).await;
            let lane = lane.lock_owned().await;
            if let Some(shared) = weak.upgrade() {
                tokio::spawn(async move {
                    let _lane = lane;
                    let handle = AppHandle(shared);
                    if let Err(error) = handle.save_locked(id, None, Some(deadline), false).await {
                        let state = handle.state();
                        if !state.closing
                            && !state.closed
                            && state
                                .canvas(&id)
                                .is_ok_and(|canvas| canvas.save_error.is_none())
                        {
                            logging::warn!(error.code = %error.code(), error.id = %error.id(), "autosave did not complete");
                        }
                    }
                });
            }
        });
        canvas.timer = Some(timer.abort_handle());
    }

    pub async fn save_canvas(
        &self,
        id: &CanvasId,
        resolution: Option<SaveResolution>,
    ) -> Result<(), AppError> {
        let handle = self.clone();
        let id = *id;
        tokio::spawn(async move { handle.save_inner(id, resolution, false).await })
            .await
            .map_err(join_error)?
    }

    pub(super) async fn save_inner(
        &self,
        id: CanvasId,
        resolution: Option<SaveResolution>,
        closing: bool,
    ) -> Result<(), AppError> {
        let lane = {
            let mut state = self.state();
            let canvas = state.canvas_mut(&id)?;
            if matches!(&resolution, Some(SaveResolution::Reload { .. })) {
                canvas.cancel_timer();
            }
            canvas.lane.clone()
        };
        let _lane = lane.lock().await;
        self.save_locked(id, resolution, None, closing).await
    }

    async fn save_locked(
        &self,
        id: CanvasId,
        resolution: Option<SaveResolution>,
        deadline: Option<Instant>,
        closing: bool,
    ) -> Result<(), AppError> {
        if let Some(SaveResolution::Reload { edit_revision }) = resolution {
            let (workspace, path) = {
                let state = self.state();
                state.available()?;
                let canvas = state.canvas(&id)?;
                if canvas.session.edit_revision() != edit_revision {
                    return Err(app_error("app.stale_edit"));
                }
                (state.project()?.workspace.clone(), canvas.path.clone())
            };
            return self
                .reload_canvas(&workspace, id, &path, edit_revision)
                .await;
        }

        let (workspace, path, entry, revision, document, mode) = {
            let mut state = self.state();
            if state.closed || (!closing && state.closing) {
                return Err(app_error("app.shutdown_in_progress"));
            }
            let workspace = state.project()?.workspace.clone();
            let canvas = state.canvas_mut(&id)?;
            if deadline.is_some() && canvas.deadline != deadline {
                return Ok(());
            }
            let mode = match &resolution {
                Some(SaveResolution::SaveCopy(_)) => WriteMode::CreateNew,
                Some(SaveResolution::Overwrite { observed_revision }) => match observed_revision {
                    Some(expected) => WriteMode::Overwrite {
                        expected: Some(expected.clone()),
                    },
                    None => WriteMode::CreateNew,
                },
                Some(SaveResolution::Reload { .. }) => return Err(app_error("app.stale_edit")),
                None => {
                    canvas.cancel_timer();
                    if canvas.conflict {
                        return Err(canvas
                            .save_error
                            .clone()
                            .unwrap_or_else(|| app_error("app.conflict")));
                    }
                    if !canvas.session.is_modified() {
                        return Ok(());
                    }
                    WriteMode::Overwrite {
                        expected: Some(canvas.disk_revision.clone()),
                    }
                }
            };
            (
                workspace,
                canvas.path.clone(),
                canvas.entry.clone(),
                canvas.session.edit_revision(),
                canvas.session.document().clone(),
                mode,
            )
        };

        let bytes = match tokio::task::spawn_blocking(move || document.to_bytes()).await {
            Ok(bytes) => bytes,
            Err(error) => return self.save_failed(id, join_error(error), false),
        };
        if let Some(SaveResolution::SaveCopy(destination)) = resolution {
            workspace.write(&destination, &bytes?, mode).await?;
            return Ok(());
        }
        let writing = match bytes {
            Ok(bytes) => workspace.write_checked(&path, &bytes, mode, &entry).await,
            Err(error) => return self.save_failed(id, error.into(), false),
        };
        match writing {
            Ok(disk_revision) => self.save_completed(id, revision, disk_revision),
            Err(error @ (WorkspaceError::Conflict | WorkspaceError::AlreadyExists)) => {
                let observed = workspace.read(&path, &CancellationToken::default()).await;
                if let Err(observation_error) = self.record_observation(id, observed) {
                    logging::warn!(error.code = %observation_error.code(), error.id = %observation_error.id(), "could not read save conflict target");
                }
                let conflict = AppError::builder(ErrorCode::from_static("app.conflict"))
                    .retryable(true)
                    .cause(error.code())
                    .build();
                self.save_failed(id, conflict, true)
            }
            Err(error) => self.save_failed(id, error.into(), false),
        }
    }

    fn save_completed(
        &self,
        id: CanvasId,
        edit_revision: u64,
        disk_revision: FileRevision,
    ) -> Result<(), AppError> {
        let mut state = self.state();
        let canvas = state.canvas_mut(&id)?;
        let was_dirty = canvas.session.is_modified();
        canvas.disk_revision = disk_revision;
        canvas.session.mark_saved(edit_revision);
        canvas.save_error = None;
        canvas.conflict = false;
        let dirty = canvas.session.is_modified();
        if dirty && canvas.deadline.is_none() && !state.closing {
            self.schedule_save(id, state.canvas_mut(&id)?);
        }
        state.set_external_change(id, None)?;
        if was_dirty != dirty {
            state.emit(AppEvent::CanvasDirty { canvas: id, dirty });
        }
        state.emit(AppEvent::SaveSucceeded { canvas: id });
        Ok(())
    }

    fn save_failed(&self, id: CanvasId, error: AppError, conflict: bool) -> Result<(), AppError> {
        let mut state = self.state();
        let canvas = state.canvas_mut(&id)?;
        canvas.save_error = Some(error.clone());
        canvas.conflict |= conflict;
        if canvas.conflict {
            canvas.cancel_timer();
        }
        logging::warn!(error.code = %error.code(), error.id = %error.id(), "canvas save failed");
        state.emit(AppEvent::SaveFailed {
            canvas: id,
            error: error.clone(),
        });
        Err(error)
    }

    async fn reload_canvas(
        &self,
        workspace: &Workspace,
        id: CanvasId,
        path: &WorkspacePath,
        edit_revision: u64,
    ) -> Result<(), AppError> {
        let snapshot = workspace.read(path, &CancellationToken::default()).await?;
        let path = snapshot.path().clone();
        let entry = snapshot.entry_key().clone();
        let (bytes, revision) = snapshot.into_parts();
        let document = tokio::task::spawn_blocking(move || CanvasDocument::parse(&bytes))
            .await
            .map_err(join_error)??;
        let mut state = self.state();
        state.available()?;
        if state.canvas(&id)?.session.edit_revision() != edit_revision {
            return Err(app_error("app.stale_edit"));
        }
        if state
            .project()?
            .canvases
            .iter()
            .any(|(other, canvas)| *other != id && canvas.entry == entry)
        {
            return Err(app_error("app.canvas_already_open"));
        }
        let new_id = CanvasId(state.id());
        if let Some(project) = &mut state.project {
            project.canvases.remove(&id);
            project
                .canvases
                .insert(new_id, OpenCanvas::new(path, entry, revision, document));
        }
        state.emit(AppEvent::CanvasReloaded {
            previous: id,
            canvas: new_id,
        });
        Ok(())
    }

    pub(super) async fn refresh_external_change(&self, id: CanvasId) {
        let lane = match self.state().canvas(&id) {
            Ok(canvas) => canvas.lane.clone(),
            Err(_) => return,
        };
        let _lane = lane.lock().await;
        let (workspace, path) = {
            let state = self.state();
            let (Ok(project), Ok(canvas)) = (state.project(), state.canvas(&id)) else {
                return;
            };
            (project.workspace.clone(), canvas.path.clone())
        };
        let observed = workspace.read(&path, &CancellationToken::default()).await;
        if let Err(error) = self.record_observation(id, observed) {
            let mut state = self.state();
            if state.canvas(&id).is_ok() {
                logging::warn!(error.code = %error.code(), error.id = %error.id(), "canvas file check failed");
                state.emit(AppEvent::CanvasCheckFailed { canvas: id, error });
            }
        }
    }

    fn record_observation(
        &self,
        id: CanvasId,
        observed: Result<FileContent, WorkspaceError>,
    ) -> Result<(), AppError> {
        let mut state = self.state();
        let canvas = state.canvas(&id)?;
        let change = match observed {
            Ok(snapshot) => {
                let same_entry = snapshot.entry_key() == &canvas.entry;
                let (_, revision) = snapshot.into_parts();
                if same_entry && revision == canvas.disk_revision {
                    None
                } else {
                    Some(ExternalFileChange::Modified { revision })
                }
            }
            Err(WorkspaceError::NotFound) => Some(ExternalFileChange::Removed),
            Err(error) => return Err(error.into()),
        };
        state.set_external_change(id, change)
    }
}

impl State {
    fn set_external_change(
        &mut self,
        id: CanvasId,
        change: Option<ExternalFileChange>,
    ) -> Result<(), AppError> {
        let canvas = self.canvas_mut(&id)?;
        if canvas.external_change != change {
            canvas.external_change = change.clone();
            let path = canvas.path.clone();
            self.emit(AppEvent::ExternalChange { path, change });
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
        let handle = AppHandle(Arc::new(Shared {
            installation: root.clone(),
            lock_directory: directory.join("locks"),
            registry: None,
            settings: None,
            lifecycle: Mutex::new(()),
            state: StateMutex::new(State {
                project: Some(Project {
                    id: 1,
                    workspace: workspace.clone(),
                    root,
                    _lease: lease,
                    watcher: None,
                    watch_revision: 0,
                    summary: ProjectSummary {
                        directory: directory.to_path_buf(),
                        name: "test".into(),
                    },
                    canvases: HashMap::from([(
                        id,
                        OpenCanvas::new(path.clone(), entry, baseline, initial),
                    )]),
                }),
                closing: false,
                closed: false,
                sequence: 0,
                next_id: 2,
                events: None,
                unavailable: Vec::new(),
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
            (canvas.entry.clone(), canvas.disk_revision.clone())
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
        handle
            .save_completed(id, submitted.edit_revision(), published)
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
        let lane = handle.state().canvas(&id).expect("canvas").lane.clone();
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
                .state()
                .canvas(&id)
                .expect("canvas")
                .deadline
                .is_none()
            {
                break;
            }
            tokio::task::yield_now().await;
        }
        assert!(
            handle
                .state()
                .canvas(&id)
                .expect("canvas")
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

    fn viewport(x: f64) -> CanvasCommand {
        CanvasCommand::SetViewport {
            viewport: Viewport::new(x, 0.0, 1.0).expect("viewport"),
        }
    }
}
