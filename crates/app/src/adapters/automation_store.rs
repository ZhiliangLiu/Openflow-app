use std::path::{Path, PathBuf};
use std::sync::Weak;

use agent::{
    AgentError, AutomationLease, AutomationRevision, AutomationSnapshot, AutomationStore,
    WorkspaceId,
};
use types::CancellationToken;
use workspace::{
    ProjectEditLease, Workspace, WorkspaceError, WorkspacePath, WorkspaceRoot, WriteMode,
    WriteOptions,
};

use crate::{AppHandle, PortFuture, Shared};

const AUTOMATIONS_FILE: &str = "agentAutomations.json";
const MISSING_REVISION: &str = "missing";
const AUTOMATION_LOCK_NAMESPACE: &str = "automations";

pub(crate) struct WorkspaceAutomationStore {
    handle: Weak<Shared>,
    data_directory: PathBuf,
    data_root: Option<WorkspaceRoot>,
    lock_directory: PathBuf,
}

impl WorkspaceAutomationStore {
    pub(crate) fn new(handle: &AppHandle) -> Self {
        let data_directory = handle.0.data_directory.clone();
        let data_root = handle.0.data_root.clone();
        let lock_directory = handle
            .0
            .lock_directory
            .parent()
            .map(|parent| parent.join(AUTOMATION_LOCK_NAMESPACE))
            .unwrap_or_else(|| handle.0.lock_directory.join(AUTOMATION_LOCK_NAMESPACE));
        Self {
            handle: std::sync::Arc::downgrade(&handle.0),
            data_directory,
            data_root,
            lock_directory,
        }
    }

    async fn open_data_root(&self) -> Result<WorkspaceRoot, AgentError> {
        if let Some(root) = &self.data_root {
            return Ok(root.clone());
        }
        WorkspaceRoot::open(&self.data_directory)
            .await
            .map_err(automation_error)
    }
}

pub(crate) struct WorkspaceAutomationLease {
    workspace: Workspace,
    _lease: ProjectEditLease,
}

impl AutomationLease for WorkspaceAutomationLease {
    fn replace<'lease>(
        &'lease self,
        expected: &'lease AutomationRevision,
        bytes: &'lease [u8],
    ) -> PortFuture<'lease, Result<AutomationRevision, AgentError>> {
        Box::pin(async move {
            let path = WorkspacePath::parse(AUTOMATIONS_FILE)
                .map_err(|_| AgentError::AutomationStoreIo)?;
            let revision = if expected.as_str() == MISSING_REVISION {
                self.workspace
                    .write_with_options(
                        &path,
                        bytes,
                        WriteMode::CreateNew,
                        WriteOptions::default().owner_only(),
                    )
                    .await
                    .map_err(automation_error)?
            } else {
                let content = self
                    .workspace
                    .read(&path, &CancellationToken::new())
                    .await
                    .map_err(automation_error)?;
                let entry_key = content.entry_key().clone();
                let (_, current) = content.into_parts();
                if current.as_str() != expected.as_str() {
                    return Err(AgentError::AutomationConflict);
                }
                self.workspace
                    .write_with_options(
                        &path,
                        bytes,
                        WriteMode::Overwrite {
                            expected: Some(current),
                        },
                        WriteOptions::default()
                            .owner_only()
                            .with_expected_entry(entry_key),
                    )
                    .await
                    .map_err(automation_error)?
            };
            Ok(AutomationRevision::from_host(revision.as_str()))
        })
    }
}

impl AutomationStore for WorkspaceAutomationStore {
    fn claim_scheduler(&self) -> PortFuture<'_, Result<Box<dyn AutomationLease>, AgentError>> {
        Box::pin(async move {
            let Some(handle) = self.handle.upgrade().map(AppHandle) else {
                return Err(AgentError::AutomationUnavailable);
            };
            if handle.0.lock_error.is_some() || self.lock_directory.as_os_str().is_empty() {
                return Err(AgentError::AutomationUnavailable);
            }
            let root = self.open_data_root().await?;
            let lease = root
                .try_lock_editing(&self.lock_directory)
                .await
                .map_err(|error| match error {
                    WorkspaceError::ProjectInUse => AgentError::AutomationUnavailable,
                    other => automation_error(other),
                })?;
            Ok(Box::new(WorkspaceAutomationLease {
                workspace: Workspace::new(root),
                _lease: lease,
            }) as Box<dyn AutomationLease>)
        })
    }

    fn load(&self) -> PortFuture<'_, Result<AutomationSnapshot, AgentError>> {
        Box::pin(async move {
            let root = self.open_data_root().await?;
            let workspace = Workspace::new(root);
            let path = WorkspacePath::parse(AUTOMATIONS_FILE)
                .map_err(|_| AgentError::AutomationStoreIo)?;
            match workspace.read(&path, &CancellationToken::new()).await {
                Ok(content) => {
                    let (bytes, revision) = content.into_parts();
                    Ok(AutomationSnapshot {
                        bytes: Some(bytes),
                        revision: AutomationRevision::from_host(revision.as_str()),
                    })
                }
                Err(WorkspaceError::NotFound) => Ok(AutomationSnapshot {
                    bytes: None,
                    revision: AutomationRevision::from_host(MISSING_REVISION),
                }),
                Err(error) => Err(automation_error(error)),
            }
        })
    }

    fn workspace_for_directory(
        &self,
        directory: &str,
    ) -> PortFuture<'_, Result<Option<WorkspaceId>, AgentError>> {
        let directory = directory.to_owned();
        Box::pin(async move {
            let Some(handle) = self.handle.upgrade().map(AppHandle) else {
                return Ok(None);
            };
            let current_workspace = {
                let state = handle.state();
                state
                    .project
                    .as_ref()
                    .map(|project| format!("project-{}", project.id))
            };
            if current_workspace.as_deref() == Some(directory.as_str()) {
                return Ok(Some(WorkspaceId::parse(&directory)?));
            }
            let candidate = match WorkspaceRoot::open(Path::new(&directory)).await {
                Ok(root) => root,
                Err(_) => return Ok(None),
            };
            let matched = {
                let state = handle.state();
                state
                    .project
                    .as_ref()
                    .filter(|project| project.root.same_directory(&candidate))
                    .map(|project| project.id)
            };
            let Some(project_id) = matched else {
                return Ok(None);
            };
            let workspace_id = WorkspaceId::parse(&format!("project-{project_id}"))?;
            Ok(Some(workspace_id))
        })
    }
}

fn automation_error(error: WorkspaceError) -> AgentError {
    match error {
        WorkspaceError::Cancelled => AgentError::Cancelled,
        WorkspaceError::Conflict | WorkspaceError::AlreadyExists => AgentError::AutomationConflict,
        WorkspaceError::ProjectInUse => AgentError::AutomationUnavailable,
        _ => AgentError::AutomationStoreIo,
    }
}
