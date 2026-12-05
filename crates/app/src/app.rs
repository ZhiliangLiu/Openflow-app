pub mod contracts;
mod project;
mod save;

use std::collections::HashMap;
use std::sync::{Arc, Mutex as StateMutex, MutexGuard, Weak};
use std::time::Duration;

use canvas::CanvasSession;
use logging::{LogGuard, LogHandle};
use tokio::sync::{Mutex, broadcast};
use types::ErrorCode;
use workspace::{
    ProjectEditLease, ProjectRegistry, Workspace, WorkspaceEntryKey, WorkspaceError, WorkspaceRoot,
};

pub use contracts::*;

pub struct App {
    handle: AppHandle,
    logs: LogHandle,
    log_guard: Option<LogGuard>,
}

#[derive(Clone)]
pub struct AppHandle(Arc<Shared>);

struct Shared {
    installation: WorkspaceRoot,
    lock_directory: std::path::PathBuf,
    registry: Option<ProjectRegistry>,
    settings: Option<workspace::SettingsStore>,
    lifecycle: Mutex<()>,
    state: StateMutex<State>,
}

struct State {
    project: Option<Project>,
    closing: bool,
    closed: bool,
    sequence: u64,
    next_id: u64,
    events: Option<broadcast::Sender<(u64, AppEvent)>>,
    unavailable: Vec<AppError>,
}

struct Project {
    id: u64,
    root: WorkspaceRoot,
    workspace: Workspace,
    summary: ProjectSummary,
    canvases: HashMap<CanvasId, OpenCanvas>,
    watcher: Option<tokio::task::AbortHandle>,
    watch_revision: u64,
    _lease: ProjectEditLease,
}

impl Drop for Project {
    fn drop(&mut self) {
        if let Some(watcher) = &self.watcher {
            watcher.abort();
        }
    }
}

struct OpenCanvas {
    path: WorkspacePath,
    entry: WorkspaceEntryKey,
    session: CanvasSession,
    disk_revision: FileRevision,
    lane: Arc<Mutex<()>>,
    timer: Option<tokio::task::AbortHandle>,
    deadline: Option<tokio::time::Instant>,
    save_error: Option<AppError>,
    external_change: Option<ExternalFileChange>,
    conflict: bool,
}

impl Drop for OpenCanvas {
    fn drop(&mut self) {
        self.cancel_timer();
    }
}

impl OpenCanvas {
    fn new(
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

    fn view(&self, id: CanvasId) -> CanvasView {
        CanvasView {
            id,
            path: self.path.clone(),
            document: self.session.document().clone(),
            edit_revision: self.session.edit_revision(),
            can_undo: self.session.can_undo(),
            can_redo: self.session.can_redo(),
        }
    }

    fn save_state(&self, id: CanvasId) -> CanvasSaveState {
        CanvasSaveState {
            canvas: id,
            modified: self.session.is_modified(),
            save_error: self.save_error.clone(),
            external_change: self.external_change.clone(),
        }
    }

    fn cancel_timer(&mut self) {
        self.deadline = None;
        if let Some(timer) = self.timer.take() {
            timer.abort();
        }
    }
}

impl State {
    fn emit(&mut self, event: AppEvent) {
        self.sequence += 1;
        if let Some(events) = &self.events {
            match events.send((self.sequence, event)) {
                Ok(_) | Err(broadcast::error::SendError(_)) => {}
            }
        }
    }

    fn id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    fn available(&self) -> Result<(), AppError> {
        if self.closing || self.closed {
            return Err(app_error("app.shutdown_in_progress"));
        }
        Ok(())
    }

    fn project(&self) -> Result<&Project, AppError> {
        self.project
            .as_ref()
            .ok_or_else(|| app_error("app.no_project"))
    }

    fn canvas(&self, id: &CanvasId) -> Result<&OpenCanvas, AppError> {
        self.project()?
            .canvases
            .get(id)
            .ok_or_else(|| app_error("app.not_found"))
    }

    fn canvas_mut(&mut self, id: &CanvasId) -> Result<&mut OpenCanvas, AppError> {
        self.project
            .as_mut()
            .ok_or_else(|| app_error("app.no_project"))?
            .canvases
            .get_mut(id)
            .ok_or_else(|| app_error("app.not_found"))
    }

    fn capability_unavailable(&mut self, error: AppError) {
        logging::warn!(error.code = %error.code(), error.id = %error.id(), "application capability unavailable");
        self.unavailable
            .retain(|existing| existing.code() != error.code());
        self.unavailable.push(error.clone());
        self.emit(AppEvent::CapabilityUnavailable(error));
    }
}

impl App {
    pub async fn start(config: AppConfig, _ports: PlatformPorts) -> Result<Self, AppError> {
        let lock_directory = project::project_lock_directory()?;
        let installation = WorkspaceRoot::open(&config.installation_directory).await?;
        let (logs, log_guard) =
            tokio::task::spawn_blocking(move || logging::init(config.log_config))
                .await
                .map_err(join_error)?
                .map_err(|error| {
                    AppError::builder(ErrorCode::from_static("app.logging_unavailable"))
                        .source(error)
                        .build()
                })?;
        let (settings, registry, settings_error) =
            match workspace::SettingsStore::open(&config.data_directory).await {
                Ok(settings) => {
                    let registry = ProjectRegistry::new(settings.clone());
                    match registry.recent().and_then(|_| registry.current()) {
                        Ok(_) => (Some(settings), Some(registry), None),
                        Err(error) => (None, None, Some(error.into())),
                    }
                }
                Err(error) => (None, None, Some(error.into())),
            };
        let (events, _) = broadcast::channel(256);
        let handle = AppHandle(Arc::new(Shared {
            installation,
            lock_directory,
            registry,
            settings,
            lifecycle: Mutex::new(()),
            state: StateMutex::new(State {
                project: None,
                closing: false,
                closed: false,
                sequence: 0,
                next_id: 0,
                events: Some(events),
                unavailable: Vec::new(),
            }),
        }));
        if let Some(error) = settings_error {
            handle.state().capability_unavailable(error);
        }
        if let Some(registry) = &handle.0.registry {
            match registry.current() {
                Ok(Some(project)) => {
                    if let Err(error) = handle
                        .open_project(ProjectLocation::new(project.directory().to_path_buf()))
                        .await
                    {
                        handle.state().capability_unavailable(error);
                    }
                }
                Ok(None) => {}
                Err(error) => handle.state().capability_unavailable(error.into()),
            }
        }
        logging::info!("application started");
        Ok(Self {
            handle,
            logs,
            log_guard: Some(log_guard),
        })
    }

    pub fn handle(&self) -> AppHandle {
        self.handle.clone()
    }

    pub async fn shutdown(&mut self) -> Result<FlushOutcome, AppError> {
        self.handle.close(true).await?;
        let logs = self.logs.clone();
        let guard = self.log_guard.take();
        logging::info!("application stopped");
        tokio::task::spawn_blocking(move || {
            let outcome = logs.flush(Duration::from_secs(2));
            drop(guard);
            outcome
        })
        .await
        .map_err(join_error)
    }
}

impl AppHandle {
    fn state(&self) -> MutexGuard<'_, State> {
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
        };
        (
            snapshot,
            AppEvents(state.events.as_ref().map(broadcast::Sender::subscribe)),
        )
    }

    pub fn canvas_view(&self, id: &CanvasId) -> Result<CanvasView, AppError> {
        Ok(self.state().canvas(id)?.view(*id))
    }
}

fn app_error(code: &'static str) -> AppError {
    AppError::new(ErrorCode::from_static(code))
}

fn join_error(error: tokio::task::JoinError) -> AppError {
    AppError::builder(ErrorCode::from_static("app.worker_failed"))
        .source(error)
        .build()
}
