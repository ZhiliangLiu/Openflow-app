use std::any::Any;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{SystemTime, UNIX_EPOCH};

use agent::{
    AgentError, SessionFile, SessionListing, SessionRevision, SessionStore, StoredSession,
    WorkspaceId,
};
use types::CancellationToken;
use workspace::{
    EntryType, Workspace, WorkspaceError, WorkspacePath, WorkspaceRoot, WriteMode, WriteOptions,
};

use crate::PortFuture;

const LEGACY_SESSION_ROOT: &str = ".agent/sessions";
const SEMANTIC_SESSION_ROOT: &str = ".openflow/sessions";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ProjectStoreMode {
    Legacy,
    Semantic,
}

pub(crate) const fn session_root(mode: ProjectStoreMode) -> &'static str {
    match mode {
        ProjectStoreMode::Legacy => LEGACY_SESSION_ROOT,
        ProjectStoreMode::Semantic => SEMANTIC_SESSION_ROOT,
    }
}

pub(crate) struct WorkspaceSessionStore {
    workspace: Workspace,
    workspace_id: WorkspaceId,
    mode: ProjectStoreMode,
}

impl WorkspaceSessionStore {
    pub(crate) fn new(root: WorkspaceRoot, workspace_id: WorkspaceId) -> Self {
        Self::with_mode(root, workspace_id, ProjectStoreMode::Legacy)
    }

    pub(crate) fn with_mode(
        root: WorkspaceRoot,
        workspace_id: WorkspaceId,
        mode: ProjectStoreMode,
    ) -> Self {
        Self {
            workspace: Workspace::new(root),
            workspace_id,
            mode,
        }
    }

    fn root(&self) -> &'static str {
        session_root(self.mode)
    }

    async fn ensure_directory(&self) -> Result<(), AgentError> {
        let path = WorkspacePath::parse(self.root()).map_err(|_| AgentError::SessionStoreIo)?;
        self.workspace
            .create_directory(&path)
            .await
            .map_err(session_error)
    }

    fn session_path(&self, file: &SessionFile) -> Result<WorkspacePath, AgentError> {
        WorkspacePath::parse(&format!("{}/{}", self.root(), file.as_str()))
            .map_err(|_| AgentError::InvalidCommand("session_file".to_owned()))
    }
}

impl SessionStore for WorkspaceSessionStore {
    fn list(
        &self,
        workspace: WorkspaceId,
    ) -> PortFuture<'_, Result<Vec<SessionListing>, AgentError>> {
        Box::pin(async move {
            if workspace != self.workspace_id {
                return Err(AgentError::SessionNotFound);
            }
            let root = WorkspacePath::parse(self.root()).map_err(|_| AgentError::SessionStoreIo)?;
            let entries = match self.workspace.list(&root).await {
                Ok(entries) => entries,
                Err(WorkspaceError::NotFound | WorkspaceError::UnsupportedEntry) => {
                    return Ok(Vec::new());
                }
                Err(error) => return Err(session_error(error)),
            };
            let mut listings = Vec::new();
            for entry in entries {
                if entry.entry_type() != EntryType::File {
                    continue;
                }
                let name = entry.path().as_str().rsplit('/').next().unwrap_or_default();
                let Ok(file) = SessionFile::parse(name) else {
                    continue;
                };
                let Some(info) = self
                    .workspace
                    .stat(entry.path())
                    .await
                    .map_err(session_error)?
                else {
                    continue;
                };
                if info.entry_type() != EntryType::File {
                    continue;
                }
                let modified_ms = system_time_ms(info.modified());
                let revision = match self
                    .workspace
                    .read(entry.path(), &CancellationToken::new())
                    .await
                {
                    Ok(content) => SessionRevision::from_host(content.into_parts().1.as_str()),
                    Err(WorkspaceError::Cancelled) => return Err(AgentError::Cancelled),
                    Err(_) => SessionRevision::from_host(format!(
                        "unreadable:{modified_ms}:{}",
                        info.size()
                    )),
                };
                listings.push(SessionListing::new(
                    file,
                    revision,
                    modified_ms,
                    info.size(),
                ));
            }
            listings.sort_by(|left, right| left.file.as_str().cmp(right.file.as_str()));
            Ok(listings)
        })
    }

    fn load(
        &self,
        workspace: WorkspaceId,
        file: SessionFile,
    ) -> PortFuture<'_, Result<StoredSession, AgentError>> {
        Box::pin(async move {
            if workspace != self.workspace_id {
                return Err(AgentError::SessionNotFound);
            }
            let path = self.session_path(&file)?;
            let content = self
                .workspace
                .read(&path, &CancellationToken::new())
                .await
                .map_err(session_error)?;
            let (bytes, revision) = content.into_parts();
            Ok(StoredSession {
                bytes,
                revision: SessionRevision::from_host(revision.as_str()),
            })
        })
    }

    fn create(
        &self,
        workspace: WorkspaceId,
        file: SessionFile,
        bytes: Vec<u8>,
    ) -> PortFuture<'_, Result<SessionRevision, AgentError>> {
        Box::pin(async move {
            if workspace != self.workspace_id {
                return Err(AgentError::SessionNotFound);
            }
            let path = self.session_path(&file)?;
            self.ensure_directory().await?;
            let revision = self
                .workspace
                .write_with_options(
                    &path,
                    &bytes,
                    WriteMode::CreateNew,
                    WriteOptions::default().owner_only(),
                )
                .await
                .map_err(session_error)?;
            Ok(SessionRevision::from_host(revision.as_str()))
        })
    }

    fn replace(
        &self,
        workspace: WorkspaceId,
        file: SessionFile,
        expected: SessionRevision,
        bytes: Vec<u8>,
    ) -> PortFuture<'_, Result<SessionRevision, AgentError>> {
        Box::pin(async move {
            if workspace != self.workspace_id {
                return Err(AgentError::SessionNotFound);
            }
            let path = self.session_path(&file)?;
            let content = self
                .workspace
                .read(&path, &CancellationToken::new())
                .await
                .map_err(session_error)?;
            let entry_key = content.entry_key().clone();
            let (_, current) = content.into_parts();
            if current.as_str() != expected.as_str() {
                return Err(AgentError::SessionWriteConflict);
            }
            let revision = self
                .workspace
                .write_with_options(
                    &path,
                    &bytes,
                    WriteMode::Overwrite {
                        expected: Some(current),
                    },
                    WriteOptions::default()
                        .owner_only()
                        .with_expected_entry(entry_key),
                )
                .await
                .map_err(session_error)?;
            Ok(SessionRevision::from_host(revision.as_str()))
        })
    }
}

fn session_error(error: WorkspaceError) -> AgentError {
    match error {
        WorkspaceError::Cancelled => AgentError::Cancelled,
        WorkspaceError::NotFound => AgentError::SessionNotFound,
        WorkspaceError::Conflict | WorkspaceError::AlreadyExists => {
            AgentError::SessionWriteConflict
        }
        _ => AgentError::SessionStoreIo,
    }
}

fn system_time_ms(time: SystemTime) -> i64 {
    time.duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

pub(crate) trait AgentLifecycle: Send + Sync {
    fn on_project_closed(&self, project_id: u64) -> PortFuture<'_, ()>;
    fn on_shutdown(&self) -> PortFuture<'_, ()>;
}

struct InstalledAgent {
    lifecycle: Arc<dyn AgentLifecycle>,
    handle: Arc<dyn Any + Send + Sync>,
}

#[derive(Default)]
pub(crate) struct AgentCoordinator {
    installed: StdMutex<Option<InstalledAgent>>,
}

impl AgentCoordinator {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn get_or_init<T, E>(
        &self,
        init: impl FnOnce() -> Result<Arc<T>, E>,
    ) -> Result<Arc<T>, E>
    where
        T: AgentLifecycle + 'static,
    {
        let mut slot = self
            .installed
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Some(existing) = slot.as_ref()
            && let Ok(typed) = Arc::clone(&existing.handle).downcast::<T>()
        {
            return Ok(typed);
        }
        let created = init()?;
        let lifecycle = Arc::clone(&created) as Arc<dyn AgentLifecycle>;
        let handle = Arc::clone(&created) as Arc<dyn Any + Send + Sync>;
        *slot = Some(InstalledAgent { lifecycle, handle });
        Ok(created)
    }

    pub(crate) async fn on_project_closed(&self, project_id: u64) {
        let lifecycle = self
            .installed
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .as_ref()
            .map(|entry| Arc::clone(&entry.lifecycle));
        if let Some(lifecycle) = lifecycle {
            lifecycle.on_project_closed(project_id).await;
        }
    }

    pub(crate) async fn on_shutdown(&self) {
        let lifecycle = self
            .installed
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take()
            .map(|entry| entry.lifecycle);
        if let Some(lifecycle) = lifecycle {
            lifecycle.on_shutdown().await;
        }
    }
}
