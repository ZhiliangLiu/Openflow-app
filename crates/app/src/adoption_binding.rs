use project_model::{AdoptedDigestRecord, ProjectId, SymbolId};
use serde::{Deserialize, Serialize};
use types::{AppError, CancellationToken};
use workspace::{FileRevision, Workspace, WorkspaceError, WorkspacePath};

use crate::app_error;

pub(crate) const ADOPTION_BINDING_VERSION: u32 = 1;
pub(crate) const ADOPTION_BINDING_DIRECTORY: &str = ".openflow/tasks/adoptions";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct AdoptedNodeBinding {
    pub(crate) version: u32,
    pub(crate) project_id: String,
    pub(crate) node_id: String,
    pub(crate) task_id: String,
    pub(crate) output_index: u32,
    pub(crate) run_fingerprint: String,
    pub(crate) output_revision: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) consumed_summary: Option<AdoptedDigestRecord>,
}

impl AdoptedNodeBinding {
    pub(crate) fn path_for_node(node: &SymbolId) -> Result<WorkspacePath, AppError> {
        WorkspacePath::parse(&format!(
            "{ADOPTION_BINDING_DIRECTORY}/{}.json",
            node.as_str()
        ))
        .map_err(Into::into)
    }

    pub(crate) fn is_valid_for(&self, project_id: &ProjectId, node: &SymbolId) -> bool {
        self.version == ADOPTION_BINDING_VERSION
            && self.project_id == project_id.as_str()
            && self.node_id == node.as_str()
            && !self.run_fingerprint.is_empty()
            && !self.output_revision.is_empty()
    }
}

pub(crate) fn encode_adoption_binding(binding: &AdoptedNodeBinding) -> Result<Vec<u8>, AppError> {
    serde_json::to_vec_pretty(binding).map_err(|_| app_error("app.semantic_transaction_invalid"))
}

pub(crate) async fn read_adoption_binding(
    workspace: &Workspace,
    project_id: &ProjectId,
    node: &SymbolId,
    cancel: &CancellationToken,
) -> Result<Option<(AdoptedNodeBinding, FileRevision)>, AppError> {
    let path = AdoptedNodeBinding::path_for_node(node)?;
    match workspace.read(&path, cancel).await {
        Ok(content) => {
            let (bytes, revision) = content.into_parts();
            match serde_json::from_slice::<AdoptedNodeBinding>(&bytes) {
                Ok(binding) if binding.is_valid_for(project_id, node) => {
                    Ok(Some((binding, revision)))
                }
                Ok(_) | Err(_) => Ok(None),
            }
        }
        Err(WorkspaceError::NotFound) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

pub(crate) async fn read_adoption_binding_revision(
    workspace: &Workspace,
    node: &SymbolId,
    cancel: &CancellationToken,
) -> Result<Option<FileRevision>, AppError> {
    let path = AdoptedNodeBinding::path_for_node(node)?;
    match workspace.read(&path, cancel).await {
        Ok(content) => Ok(Some(content.into_parts().1)),
        Err(WorkspaceError::NotFound) => Ok(None),
        Err(error) => Err(error.into()),
    }
}
