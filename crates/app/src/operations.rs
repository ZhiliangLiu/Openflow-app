use std::sync::OnceLock;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;

use tokio::sync::watch;
use types::CancellationToken;

use crate::*;

const SETTLE_DEADLINE: Duration = Duration::from_secs(10);

static APP_OPERATIONS: OnceLock<StateMutex<HashMap<usize, AppOperations>>> = OnceLock::new();
static NEXT_OPERATION: AtomicU64 = AtomicU64::new(1);

#[derive(Default)]
struct AppOperations {
    entries: HashMap<u64, Arc<OperationEntry>>,
    pending_message: Option<(std::path::PathBuf, PendingAgentMessage)>,
}

struct OperationEntry {
    project: u64,
    cancellable: bool,
    cancellation: CancellationToken,
    done: watch::Sender<bool>,
}

#[doc(hidden)]
pub struct InFlightOperation {
    app: usize,
    id: u64,
    entry: Arc<OperationEntry>,
}

impl InFlightOperation {
    pub fn cancellation(&self) -> CancellationToken {
        self.entry.cancellation.clone()
    }
}

impl Drop for InFlightOperation {
    fn drop(&mut self) {
        self.entry.done.send_replace(true);
        let mut operations = registry().lock().unwrap_or_else(|error| error.into_inner());
        if let Some(app) = operations.get_mut(&self.app) {
            app.entries.remove(&self.id);
        }
    }
}

fn registry() -> &'static StateMutex<HashMap<usize, AppOperations>> {
    APP_OPERATIONS.get_or_init(|| StateMutex::new(HashMap::new()))
}

impl AppHandle {
    fn operation_key(&self) -> usize {
        Arc::as_ptr(&self.0) as usize
    }

    #[doc(hidden)]
    pub fn begin_in_flight_operation(
        &self,
        cancellable: bool,
    ) -> Result<InFlightOperation, AppError> {
        let app = self.operation_key();
        let mut operations = registry().lock().unwrap_or_else(|error| error.into_inner());
        let project = {
            let state = self.state();
            state.available()?;
            state.project()?.id
        };
        let id = NEXT_OPERATION.fetch_add(1, Ordering::Relaxed);
        let entry = Arc::new(OperationEntry {
            project,
            cancellable,
            cancellation: CancellationToken::new(),
            done: watch::channel(false).0,
        });
        operations
            .entry(app)
            .or_default()
            .entries
            .insert(id, Arc::clone(&entry));
        Ok(InFlightOperation { app, id, entry })
    }

    pub(crate) async fn settle_project_operations(&self) -> Result<(), AppError> {
        let project = {
            let state = self.state();
            let Some(project) = &state.project else {
                return Ok(());
            };
            project.id
        };
        let entries = {
            let operations = registry().lock().unwrap_or_else(|error| error.into_inner());
            operations
                .get(&self.operation_key())
                .map(|app| {
                    app.entries
                        .values()
                        .filter(|entry| entry.project == project)
                        .cloned()
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        };
        if entries.is_empty() {
            return Ok(());
        }
        if tokio::time::timeout(SETTLE_DEADLINE, wait_operations(&entries))
            .await
            .is_ok()
        {
            return Ok(());
        }
        let mut cancellable = Vec::new();
        let mut writes = Vec::new();
        for entry in entries {
            if entry.cancellable {
                entry.cancellation.cancel();
                cancellable.push(entry);
            } else {
                writes.push(entry);
            }
        }
        if !cancellable.is_empty()
            && tokio::time::timeout(SETTLE_DEADLINE, wait_operations(&cancellable))
                .await
                .is_err()
        {
            return Err(app_error("app.operation_in_progress"));
        }
        wait_operations(&writes).await;
        Ok(())
    }

    pub(crate) fn store_pending_agent_message(
        &self,
        message: PendingAgentMessage,
    ) -> Result<(), AppError> {
        let directory = {
            let state = self.state();
            state.project()?.root.path().to_path_buf()
        };
        let mut operations = registry().lock().unwrap_or_else(|error| error.into_inner());
        operations
            .entry(self.operation_key())
            .or_default()
            .pending_message = Some((directory, message));
        Ok(())
    }

    pub(crate) fn take_stored_agent_message(&self) -> Option<PendingAgentMessage> {
        let directory = self
            .state()
            .project
            .as_ref()
            .map(|project| project.root.path().to_path_buf());
        let mut operations = registry().lock().unwrap_or_else(|error| error.into_inner());
        let app = operations.get_mut(&self.operation_key())?;
        match (&app.pending_message, directory) {
            (Some((owner, _)), Some(directory)) if owner == &directory => {
                app.pending_message.take().map(|(_, message)| message)
            }
            _ => None,
        }
    }
}

async fn wait_operations(entries: &[Arc<OperationEntry>]) {
    for entry in entries {
        let mut done = entry.done.subscribe();
        while !*done.borrow_and_update() {
            if done.changed().await.is_err() {
                break;
            }
        }
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        let key = self as *const Shared as usize;
        registry()
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(&key);
    }
}
