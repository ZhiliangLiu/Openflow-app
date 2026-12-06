use std::path::PathBuf;
use std::sync::MutexGuard;

use crate::*;

#[derive(Clone)]
pub struct AppHandle(pub(crate) Arc<Shared>);

pub(crate) struct Shared {
    pub(crate) installation: WorkspaceRoot,
    pub(crate) lock_directory: PathBuf,
    pub(crate) registry: Option<ProjectRegistry>,
    pub(crate) settings: Option<workspace::SettingsStore>,
    pub(crate) lifecycle: Mutex<()>,
    pub(crate) state: StateMutex<State>,
}

pub(crate) struct State {
    pub(crate) project: Option<Project>,
    pub(crate) closing: bool,
    pub(crate) closed: bool,
    pub(crate) sequence: u64,
    pub(crate) next_id: u64,
    pub(crate) events: Option<broadcast::Sender<(u64, AppEvent)>>,
    pub(crate) unavailable: Vec<AppError>,
}

pub(crate) struct Project {
    pub(crate) id: u64,
    pub(crate) root: WorkspaceRoot,
    pub(crate) workspace: Workspace,
    pub(crate) summary: ProjectSummary,
    pub(crate) canvases: HashMap<CanvasId, OpenCanvas>,
    pub(crate) watcher: Option<tokio::task::AbortHandle>,
    pub(crate) watch_revision: u64,
    pub(crate) _lease: ProjectEditLease,
}

impl Drop for Project {
    fn drop(&mut self) {
        if let Some(watcher) = &self.watcher {
            watcher.abort();
        }
    }
}

pub(crate) struct OpenCanvas {
    pub(crate) path: WorkspacePath,
    pub(crate) entry: WorkspaceEntryKey,
    pub(crate) session: CanvasSession,
    pub(crate) disk_revision: FileRevision,
    pub(crate) lane: Arc<Mutex<()>>,
    pub(crate) timer: Option<tokio::task::AbortHandle>,
    pub(crate) deadline: Option<tokio::time::Instant>,
    pub(crate) save_error: Option<AppError>,
    pub(crate) external_change: Option<ExternalFileChange>,
    pub(crate) conflict: bool,
}

impl Drop for OpenCanvas {
    fn drop(&mut self) {
        self.cancel_timer();
    }
}

impl OpenCanvas {
    pub(crate) fn new(
        path: WorkspacePath,
        entry: WorkspaceEntryKey,
        disk_revision: FileRevision,
        document: CanvasDocument,
    ) -> Self {
        Self {
            path,
            entry,
            disk_revision,
            session: CanvasSession::open(document),
            lane: Arc::new(Mutex::new(())),
            timer: None,
            deadline: None,
            save_error: None,
            external_change: None,
            conflict: false,
        }
    }

    pub(crate) fn view(&self, id: CanvasId) -> CanvasView {
        CanvasView {
            id,
            path: self.path.clone(),
            document: self.session.document().clone(),
            edit_revision: self.session.edit_revision(),
            can_undo: self.session.can_undo(),
            can_redo: self.session.can_redo(),
        }
    }

    pub(crate) fn save_state(&self, id: CanvasId) -> CanvasSaveState {
        CanvasSaveState {
            canvas: id,
            modified: self.session.is_modified(),
            save_error: self.save_error.clone(),
            external_change: self.external_change.clone(),
        }
    }

    pub(crate) fn cancel_timer(&mut self) {
        self.deadline = None;
        if let Some(timer) = self.timer.take() {
            timer.abort();
        }
    }
}

impl State {
    pub(crate) fn emit(&mut self, event: AppEvent) {
        self.sequence += 1;
        if let Some(events) = &self.events {
            match events.send((self.sequence, event)) {
                Ok(_) | Err(broadcast::error::SendError(_)) => {}
            }
        }
    }

    pub(crate) fn id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    pub(crate) fn available(&self) -> Result<(), AppError> {
        if self.closing || self.closed {
            return Err(app_error("app.shutdown_in_progress"));
        }
        Ok(())
    }

    pub(crate) fn project(&self) -> Result<&Project, AppError> {
        self.project
            .as_ref()
            .ok_or_else(|| app_error("app.no_project"))
    }

    pub(crate) fn canvas(&self, id: &CanvasId) -> Result<&OpenCanvas, AppError> {
        self.project()?
            .canvases
            .get(id)
            .ok_or_else(|| app_error("app.not_found"))
    }

    pub(crate) fn canvas_mut(&mut self, id: &CanvasId) -> Result<&mut OpenCanvas, AppError> {
        self.project
            .as_mut()
            .ok_or_else(|| app_error("app.no_project"))?
            .canvases
            .get_mut(id)
            .ok_or_else(|| app_error("app.not_found"))
    }

    pub(crate) fn capability_unavailable(&mut self, error: AppError) {
        logging::warn!(
            error.code = %error.code(),
            error.id = %error.id(),
            "application capability unavailable"
        );
        self.unavailable
            .retain(|existing| existing.code() != error.code());
        self.unavailable.push(error.clone());
        self.emit(AppEvent::CapabilityUnavailable(error));
    }
}

impl AppHandle {
    pub(crate) fn state(&self) -> MutexGuard<'_, State> {
        self.0
            .state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }

    pub fn subscribe(&self) -> (AppSnapshot, AppEvents) {
        let state = self.state();
        let canvases = state
            .project
            .iter()
            .flat_map(|project| &project.canvases)
            .map(|(id, canvas)| canvas.save_state(*id))
            .collect();
        let snapshot = AppSnapshot {
            sequence: state.sequence,
            project: state
                .project
                .as_ref()
                .map(|project| project.summary.clone()),
            canvases,
            unavailable: state.unavailable.clone(),
            tasks: Vec::new(),
            pending_questions: Vec::new(),
            pending_approvals: Vec::new(),
        };
        (
            snapshot,
            AppEvents(state.events.as_ref().map(broadcast::Sender::subscribe)),
        )
    }

    pub fn canvas_view(&self, id: &CanvasId) -> Result<CanvasView, AppError> {
        Ok(self.state().canvas(id)?.view(*id))
    }

    pub fn task(&self, _task: &TaskId) -> Option<TaskSnapshot> {
        None
    }

    pub fn cancel(&self, _task: &TaskId) -> Result<(), AppError> {
        Err(unavailable())
    }
}

pub(crate) fn app_error(code: &'static str) -> AppError {
    AppError::new(ErrorCode::from_static(code))
}

pub(crate) fn join_error(error: tokio::task::JoinError) -> AppError {
    AppError::builder(ErrorCode::from_static("app.worker_failed"))
        .source(error)
        .build()
}
