use std::path::PathBuf;
use std::sync::MutexGuard;

use crate::*;

#[derive(Clone)]
pub struct AppHandle(pub(crate) Arc<Shared>);

pub(crate) struct ClipboardEntry {
    pub(crate) token: String,
    pub(crate) source_project: String,
    pub(crate) source_directory: PathBuf,
    pub(crate) clipboard: canvas::CanvasClipboard,
}

pub(crate) struct Shared {
    pub(crate) runtime: tokio::runtime::Handle,
    pub(crate) installation: WorkspaceRoot,
    pub(crate) data_directory: PathBuf,
    pub(crate) storage: StoragePaths,
    pub(crate) startup_directory: Option<PathBuf>,
    pub(crate) lock_directory: PathBuf,
    pub(crate) lock_error: Option<AppError>,
    pub(crate) ports: PlatformPorts,
    pub(crate) credentials: Arc<dyn CredentialStore>,
    pub(crate) updates: Arc<crate::updates::UpdateCoordinator>,
    pub(crate) registry: Option<ProjectRegistry>,
    pub(crate) settings: Option<workspace::SettingsStore>,
    pub(crate) logs: Option<LogHandle>,
    pub(crate) media: Arc<crate::media_generation::MediaCoordinator>,
    pub(crate) agent: Arc<crate::adapters::session_store::AgentCoordinator>,
    pub(crate) clipboard: StateMutex<Option<ClipboardEntry>>,
    pub(crate) clipboard_lock: Mutex<()>,
    pub(crate) settings_error: Option<AppError>,
    pub(crate) lifecycle: Mutex<()>,
    pub(crate) personalization_lock: Mutex<()>,
    pub(crate) balance_cache: StateMutex<crate::provider_settings::BalanceCache>,
    pub(crate) quote_cache: StateMutex<crate::semantic_run::QuoteCache>,
    #[cfg(feature = "test-support")]
    pub(crate) scripted_text: StateMutex<Option<Arc<crate::test_support::ScriptedTextProvider>>>,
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
    pub(crate) tasks: crate::tasks::TaskRegistry,
    pub(crate) refused_legacy_project: Option<PathBuf>,
}

pub(crate) struct Project {
    pub(crate) id: u64,
    pub(crate) root: WorkspaceRoot,
    pub(crate) case_insensitive_root: bool,
    pub(crate) workspace: Workspace,
    pub(crate) summary: ProjectSummary,
    pub(crate) canvases: HashMap<CanvasId, Arc<CanvasSlot>>,
    pub(crate) documents: HashMap<DocumentId, Arc<crate::documents::DocumentSlot>>,
    pub(crate) node_runs: crate::canvas_run::NodeRunStates,
    pub(crate) semantic: Option<Arc<crate::semantic::SemanticProject>>,
    pub(crate) watcher: Option<tokio::task::AbortHandle>,
    pub(crate) watch_revision: u64,
    pub(crate) file_ops: Arc<Mutex<()>>,
    pub(crate) _lease: ProjectEditLease,
}

impl Drop for Project {
    fn drop(&mut self) {
        if let Some(watcher) = &self.watcher {
            watcher.abort();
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

    pub(crate) fn canvas(&self, id: &CanvasId) -> Result<&Arc<CanvasSlot>, AppError> {
        self.project()?
            .canvases
            .get(id)
            .ok_or_else(|| app_error("app.not_found"))
    }

    pub(crate) fn document(&self, id: &DocumentId) -> Result<&Arc<DocumentSlot>, AppError> {
        self.project()?
            .documents
            .get(id)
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

    pub fn storage_paths(&self) -> StoragePaths {
        self.0.storage.clone()
    }

    pub fn subscribe(&self) -> (AppSnapshot, AppEvents) {
        let mut pending_approvals = self.connector_pending_approvals();
        let state = self.state();
        let canvases = state
            .project
            .iter()
            .flat_map(|project| &project.canvases)
            .map(|(_, canvas)| canvas.save_state())
            .collect();
        let documents = state
            .project
            .iter()
            .flat_map(|project| &project.documents)
            .map(|(_, document)| document.save_state())
            .collect();
        pending_approvals.extend(state.tasks.pending_approvals());
        pending_approvals.sort_by(|left, right| left.id().as_str().cmp(right.id().as_str()));
        let snapshot = AppSnapshot {
            sequence: state.sequence,
            project: state
                .project
                .as_ref()
                .map(|project| project.summary.clone()),
            canvases,
            unavailable: state.unavailable.clone(),
            tasks: state.tasks.snapshots(),
            pending_questions: state.tasks.pending_questions(),
            pending_approvals,
            documents,
        };
        (
            snapshot,
            AppEvents(state.events.as_ref().map(broadcast::Sender::subscribe)),
        )
    }

    pub fn canvas_view(&self, id: &CanvasId) -> Result<CanvasView, AppError> {
        let slot = {
            let state = self.state();
            Arc::clone(state.canvas(id)?)
        };
        Ok((*slot.shared_view()).clone())
    }

    pub fn canvas_save_state(&self, id: &CanvasId) -> Result<CanvasSaveState, AppError> {
        let slot = self.canvas_slot(id)?;
        Ok(slot.save_state())
    }

    pub(crate) fn canvas_slot(&self, id: &CanvasId) -> Result<Arc<CanvasSlot>, AppError> {
        let state = self.state();
        Ok(Arc::clone(state.canvas(id)?))
    }

    #[cfg(feature = "test-support")]
    pub(crate) fn scripted_text(&self) -> Option<Arc<crate::test_support::ScriptedTextProvider>> {
        self.0
            .scripted_text
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    pub(crate) async fn on_runtime<T: Send + 'static>(
        &self,
        task: impl std::future::Future<Output = Result<T, AppError>> + Send + 'static,
    ) -> Result<T, AppError> {
        self.0.runtime.spawn(task).await.map_err(join_error)?
    }
}

pub(crate) fn app_error(code: &'static str) -> AppError {
    AppError::new(ErrorCode::from_static(code))
}

impl AppHandle {
    pub fn take_refused_legacy_project(&self) -> Option<PathBuf> {
        self.state().refused_legacy_project.take()
    }
}

pub(crate) fn join_error(error: tokio::task::JoinError) -> AppError {
    AppError::builder(ErrorCode::from_static("app.worker_failed"))
        .source(error)
        .build()
}
