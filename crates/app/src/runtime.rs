use std::path::PathBuf;
use std::sync::MutexGuard;
use std::sync::OnceLock;

use crate::*;

#[derive(Clone)]
pub struct AppHandle(pub(crate) Arc<Shared>);

pub(crate) struct ClipboardEntry {
    pub(crate) token: String,
    pub(crate) source_project: String,
    pub(crate) source_directory: PathBuf,
    pub(crate) source_scope: project_model::SymbolScope,
    pub(crate) clipboard: canvas::CanvasClipboard,
}

pub(crate) struct Shared {
    pub(crate) runtime: tokio::runtime::Handle,
    pub(crate) installation: WorkspaceRoot,
    pub(crate) data_directory: PathBuf,
    pub(crate) data_root: Option<WorkspaceRoot>,
    pub(crate) user_directory: Option<PathBuf>,
    pub(crate) user_root: OnceLock<WorkspaceRoot>,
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
    pub(crate) generating_nodes: Arc<crate::generating_nodes::GeneratingNodes>,
    pub(crate) plugins: Arc<crate::plugins_runtime::PluginCoordinator>,
    pub(crate) agent: Arc<crate::adapters::session_store::AgentCoordinator>,
    pub(crate) clipboard: StateMutex<Option<ClipboardEntry>>,
    pub(crate) clipboard_lock: Mutex<()>,
    pub(crate) settings_error: Option<AppError>,
    pub(crate) lifecycle: Mutex<()>,
    pub(crate) personalization_lock: Mutex<()>,
    pub(crate) connector_settings_lock: Mutex<()>,
    pub(crate) balance_cache: StateMutex<crate::provider_settings::BalanceCache>,
    pub(crate) quote_cache: StateMutex<crate::semantic_run::QuoteCache>,
    pub(crate) prompt_readbacks: StateMutex<crate::prompt_readback::ReadbackCache>,
    pub(crate) media_loopback_downloads: bool,
    pub(crate) audio_conversion_slots: Arc<tokio::sync::Semaphore>,
    pub(crate) audio_staging_directory: PathBuf,
    pub(crate) media_registry: crate::adapters::media_provider_plugin::MediaRegistryService,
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
    pub(crate) documents: HashMap<DocumentId, Arc<crate::documents::DocumentSlot>>,
    pub(crate) semantic: Arc<crate::semantic::SemanticProject>,
    pub(crate) watcher: Option<tokio::task::AbortHandle>,
    pub(crate) watch_revision: u64,
    pub(crate) watch_metrics: Arc<crate::watcher::WatchBatchCounters>,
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

impl Shared {
    pub(crate) async fn data_root(&self) -> Result<WorkspaceRoot, AppError> {
        if let Some(root) = &self.data_root {
            return Ok(root.clone());
        }
        Ok(WorkspaceRoot::open(&self.data_directory).await?)
    }

    pub(crate) async fn user_root(&self) -> Option<WorkspaceRoot> {
        let directory = self.user_directory.as_deref()?;
        if let Some(root) = self.user_root.get() {
            return Some(root.clone());
        }
        if !directory.is_dir() {
            return None;
        }
        let root = WorkspaceRoot::open(directory).await.ok()?;
        Some(self.user_root.get_or_init(|| root).clone())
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

    pub(crate) fn document(&self, id: &DocumentId) -> Result<&Arc<DocumentSlot>, AppError> {
        self.project()?
            .documents
            .get(id)
            .ok_or_else(|| app_error("app.not_found"))
    }

    pub(crate) fn capability_unavailable(&mut self, error: AppError) {
        logging::log_app_error!(warn, error, "app.capability_unavailable");
        self.unavailable
            .retain(|existing| existing.code() != error.code());
        self.unavailable.push(error.clone());
        self.emit(AppEvent::CapabilityUnavailable(error));
    }
}

impl AppHandle {
    pub fn watch_batch_metrics(&self) -> crate::watcher::WatchBatchMetrics {
        let state = self.state();
        state
            .project
            .as_ref()
            .map(|project| project.watch_metrics.snapshot())
            .unwrap_or_default()
    }

    pub(crate) fn state(&self) -> MutexGuard<'_, State> {
        self.0
            .state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }

    pub(crate) async fn data_root(&self) -> Result<WorkspaceRoot, AppError> {
        self.0.data_root().await
    }

    pub(crate) async fn user_root(&self) -> Option<WorkspaceRoot> {
        self.0.user_root().await
    }

    pub fn storage_paths(&self) -> StoragePaths {
        self.0.storage.clone()
    }

    pub fn subscribe(&self) -> (AppSnapshot, AppEvents) {
        let mut pending_approvals = self.connector_pending_approvals();
        let state = self.state();
        let documents = state
            .project
            .iter()
            .flat_map(|project| &project.documents)
            .map(|(_, document)| document.save_state())
            .collect();
        pending_approvals.extend(state.tasks.pending_approvals());
        pending_approvals.sort_by(|left, right| left.id().as_str().cmp(right.id().as_str()));
        let (can_undo, can_redo) = state.project.as_ref().map_or((false, false), |project| {
            (project.semantic.can_undo(), project.semantic.can_redo())
        });
        let snapshot = AppSnapshot {
            sequence: state.sequence,
            project: state
                .project
                .as_ref()
                .map(|project| project.summary.clone()),
            unavailable: state.unavailable.clone(),
            tasks: state.tasks.snapshots(),
            pending_questions: state.tasks.pending_questions(),
            pending_approvals,
            documents,
            can_undo,
            can_redo,
        };
        (
            snapshot,
            AppEvents(state.events.as_ref().map(broadcast::Sender::subscribe)),
        )
    }

    pub(crate) fn cancel_all_for_project(&self, project_id: u64) {
        self.cancel_project_tasks(project_id);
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
