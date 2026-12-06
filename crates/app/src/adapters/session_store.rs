#![allow(dead_code, reason = "host ports are wired by the app assembly")]

use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use agent::{
    AgentError, SessionFile, SessionListing, SessionRevision, SessionStore, StoredSession,
    WorkspaceId,
};
use types::CancellationToken;
use workspace::{
    EntryType, Workspace, WorkspaceError, WorkspacePath, WorkspaceRoot, WriteMode, WriteOptions,
};

use crate::PortFuture;

const SESSION_ROOT: &str = ".agent/sessions";

pub(crate) struct WorkspaceSessionStore {
    workspace: Workspace,
    workspace_id: WorkspaceId,
}

impl WorkspaceSessionStore {
    pub(crate) fn new(root: WorkspaceRoot, workspace_id: WorkspaceId) -> Self {
        Self {
            workspace: Workspace::new(root),
            workspace_id,
        }
    }
    async fn ensure_directory(&self) -> Result<(), AgentError> {
        let path = WorkspacePath::parse(SESSION_ROOT).map_err(|_| AgentError::SessionStoreIo)?;
        self.workspace
            .create_directory(&path)
            .await
            .map_err(session_error)
    }

    fn session_path(&self, file: &SessionFile) -> Result<WorkspacePath, AgentError> {
        WorkspacePath::parse(&format!("{SESSION_ROOT}/{}", file.as_str()))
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
            let root =
                WorkspacePath::parse(SESSION_ROOT).map_err(|_| AgentError::SessionStoreIo)?;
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

#[cfg(not(test))]
mod handle_ports {
    use agent::{AgentCommand, EventStream, SessionFile, SessionHandle, SessionSnapshot};
    use types::AppError;

    use crate::{
        AgentCommandResult, AgentMessage, AgentOutput, AppHandle, TaskHandle, unavailable,
    };

    impl AppHandle {
        pub async fn open_agent_session(
            &self,
            _file: Option<SessionFile>,
        ) -> Result<SessionHandle, AppError> {
            Err(unavailable())
        }

        pub async fn subscribe_agent_session(
            &self,
            _session: &SessionHandle,
        ) -> Result<(SessionSnapshot, EventStream), AppError> {
            Err(unavailable())
        }

        pub async fn send_agent_message(
            &self,
            _request: AgentMessage,
        ) -> Result<TaskHandle<AgentOutput>, AppError> {
            Err(unavailable())
        }

        pub async fn apply_agent_command(
            &self,
            _session: &SessionHandle,
            _command: AgentCommand,
        ) -> Result<AgentCommandResult, AppError> {
            Err(unavailable())
        }
    }
}
