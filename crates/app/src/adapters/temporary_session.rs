#![allow(dead_code, reason = "host ports are wired by the app assembly")]

use std::collections::HashMap;

use agent::{
    AgentError, AgentRuntime, ClientToolResult, RunHandle, TemporaryControl, TemporaryEvents,
    TemporaryHandle, TemporaryOptions, TemporaryRun as TemporaryRunRequest, TemporaryStatus,
    WorkspaceId,
};
use types::AppError;
use workspace::{PrivateTemporaryDirectory, PrivateTemporaryRoot, WorkspaceRoot};

pub(crate) struct TemporaryDirectories {
    root: PrivateTemporaryRoot,
}

impl TemporaryDirectories {
    pub(crate) async fn open(data_root: &WorkspaceRoot) -> Result<Self, AppError> {
        let root = PrivateTemporaryRoot::open(data_root).await?;
        Ok(Self { root })
    }

    pub(crate) async fn create(&self, prefix: &str) -> Result<PrivateTemporaryDirectory, AppError> {
        let directory = self.root.create_directory(prefix).await?;
        Ok(directory)
    }
}

struct TemporarySlot {
    directory: PrivateTemporaryDirectory,
    owner: String,
}

pub(crate) struct TemporarySessions {
    directories: TemporaryDirectories,
    runtime: AgentRuntime,
    sessions: tokio::sync::Mutex<HashMap<TemporaryHandle, TemporarySlot>>,
}

impl TemporarySessions {
    pub(crate) async fn new(
        data_root: &WorkspaceRoot,
        runtime: AgentRuntime,
    ) -> Result<Self, AppError> {
        let directories = TemporaryDirectories::open(data_root).await?;
        Ok(Self {
            directories,
            runtime,
            sessions: tokio::sync::Mutex::new(HashMap::new()),
        })
    }

    pub(crate) async fn create(
        &self,
        mut options: TemporaryOptions,
    ) -> Result<TemporaryHandle, AgentError> {
        let directory = self
            .directories
            .create("assistant")
            .await
            .map_err(|_| AgentError::InvalidCommand("temporary_directory".to_owned()))?;
        let path = match directory.path().to_str() {
            Some(path) => path.to_owned(),
            None => {
                discard(directory).await;
                return Err(AgentError::InvalidCommand("temporary_directory".to_owned()));
            }
        };
        let workspace = match WorkspaceId::parse(&path) {
            Ok(workspace) => workspace,
            Err(error) => {
                discard(directory).await;
                return Err(error);
            }
        };
        options.workspace = Some(workspace);
        let handle = match self.runtime.create_temporary(options).await {
            Ok(handle) => handle,
            Err(error) => {
                discard(directory).await;
                return Err(error);
            }
        };
        let owner = uuid::Uuid::new_v4().to_string();
        self.sessions
            .lock()
            .await
            .insert(handle.clone(), TemporarySlot { directory, owner });
        Ok(handle)
    }

    pub(crate) async fn owner(&self, handle: &TemporaryHandle) -> Option<String> {
        self.sessions
            .lock()
            .await
            .get(handle)
            .map(|slot| slot.owner.clone())
    }

    pub(crate) async fn run(
        &self,
        handle: &TemporaryHandle,
        run: TemporaryRunRequest,
    ) -> Result<(RunHandle, TemporaryEvents), AgentError> {
        if !self.sessions.lock().await.contains_key(handle) {
            return Err(AgentError::SessionNotFound);
        }
        self.runtime.run_temporary(handle, run).await
    }

    pub(crate) async fn control(
        &self,
        handle: &TemporaryHandle,
        run_id: Option<types::RunId>,
        action: TemporaryControl,
    ) -> Result<TemporaryStatus, AgentError> {
        if !self.sessions.lock().await.contains_key(handle) {
            return Err(AgentError::SessionNotFound);
        }
        let status = self
            .runtime
            .control_temporary(handle, run_id, action)
            .await?;
        if matches!(action, TemporaryControl::Close) {
            let slot = self.sessions.lock().await.remove(handle);
            if let Some(slot) = slot
                && let Err(error) = slot.directory.remove().await
            {
                logging::warn!(
                    error.code = %error.code(),
                    "temporary session directory cleanup failed"
                );
            }
        }
        Ok(status)
    }

    pub(crate) async fn submit(
        &self,
        handle: &TemporaryHandle,
        call_id: String,
        result: ClientToolResult,
    ) -> Result<(), AgentError> {
        if !self.sessions.lock().await.contains_key(handle) {
            return Err(AgentError::SessionNotFound);
        }
        self.runtime
            .submit_client_tool_result(handle, call_id, result)
            .await
    }
}

async fn discard(directory: PrivateTemporaryDirectory) {
    if let Err(error) = directory.remove().await {
        logging::warn!(
            error.code = %error.code(),
            "temporary session directory cleanup failed"
        );
    }
}
