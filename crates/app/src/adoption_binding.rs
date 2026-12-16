use project_model::{AdoptedDigestRecord, NodeKey, ProjectId, SymbolId, SymbolScope};
use serde::{Deserialize, Serialize};
use types::{AppError, CancellationToken};
use workspace::{FileRevision, Workspace, WorkspaceError, WorkspacePath};

use crate::app_error;

pub(crate) const ADOPTION_BINDING_VERSION: u32 = 1;
pub(crate) const ADOPTION_BINDING_DIRECTORY: &str = ".openflow/tasks/adoptions";

fn default_scope() -> String {
    "global".to_owned()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct AdoptedNodeBinding {
    pub(crate) version: u32,
    pub(crate) project_id: String,
    pub(crate) node_id: String,
    #[serde(default = "default_scope")]
    pub(crate) scope: String,
    pub(crate) task_id: String,
    pub(crate) output_index: u32,
    pub(crate) run_fingerprint: String,
    pub(crate) output_revision: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) consumed_summary: Option<AdoptedDigestRecord>,
}

impl AdoptedNodeBinding {
    pub(crate) fn path_for_key(key: &NodeKey) -> Result<WorkspacePath, AppError> {
        let path = match key.scope() {
            SymbolScope::Global => format!(
                "{ADOPTION_BINDING_DIRECTORY}/{}.json",
                key.id().as_str()
            ),
            SymbolScope::Canvas(canvas) => format!(
                "{ADOPTION_BINDING_DIRECTORY}/canvas/{canvas}/{}.json",
                key.id().as_str()
            ),
            SymbolScope::Scratch(session) => format!(
                "{ADOPTION_BINDING_DIRECTORY}/scratch/{session}/{}.json",
                key.id().as_str()
            ),
            _ => return Err(app_error("app.semantic_transaction_invalid")),
        };
        WorkspacePath::parse(&path).map_err(Into::into)
    }

    pub(crate) fn path_for_node(node: &SymbolId) -> Result<WorkspacePath, AppError> {
        Self::path_for_key(&NodeKey::global(node.clone()))
    }

    pub(crate) fn scope(&self) -> SymbolScope {
        SymbolScope::parse(&self.scope).unwrap_or(SymbolScope::Global)
    }

    pub(crate) fn key(&self) -> Option<NodeKey> {
        let id = SymbolId::parse(&self.node_id).ok()?;
        Some(NodeKey::new(self.scope(), id))
    }

    pub(crate) fn is_valid_for(&self, project_id: &ProjectId, key: &NodeKey) -> bool {
        self.version == ADOPTION_BINDING_VERSION
            && self.project_id == project_id.as_str()
            && self.node_id == key.id().as_str()
            && self.scope() == *key.scope()
            && !self.run_fingerprint.is_empty()
            && !self.output_revision.is_empty()
    }
}

pub(crate) fn key_from_path(path: &str) -> Option<NodeKey> {
    let rest = path
        .strip_prefix(ADOPTION_BINDING_DIRECTORY)?
        .strip_prefix('/')?;
    let stem = rest.strip_suffix(".json")?;
    let parts = stem.split('/').collect::<Vec<_>>();
    match parts.as_slice() {
        [id] => Some(NodeKey::global(SymbolId::parse(id).ok()?)),
        ["canvas", canvas, id] => Some(NodeKey::new(
            SymbolScope::Canvas(SymbolId::parse(canvas).ok()?),
            SymbolId::parse(id).ok()?,
        )),
        ["scratch", session, id] => Some(NodeKey::new(
            SymbolScope::scratch(*session).ok()?,
            SymbolId::parse(id).ok()?,
        )),
        _ => None,
    }
}

pub(crate) fn encode_adoption_binding(binding: &AdoptedNodeBinding) -> Result<Vec<u8>, AppError> {
    serde_json::to_vec_pretty(binding).map_err(|_| app_error("app.semantic_transaction_invalid"))
}

pub(crate) async fn read_adoption_binding(
    workspace: &Workspace,
    project_id: &ProjectId,
    key: &NodeKey,
    cancel: &CancellationToken,
) -> Result<Option<(AdoptedNodeBinding, FileRevision)>, AppError> {
    let path = AdoptedNodeBinding::path_for_key(key)?;
    match workspace.read(&path, cancel).await {
        Ok(content) => {
            let (bytes, revision) = content.into_parts();
            match serde_json::from_slice::<AdoptedNodeBinding>(&bytes) {
                Ok(binding) if binding.is_valid_for(project_id, key) => {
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
    key: &NodeKey,
    cancel: &CancellationToken,
) -> Result<Option<FileRevision>, AppError> {
    let path = AdoptedNodeBinding::path_for_key(key)?;
    match workspace.read(&path, cancel).await {
        Ok(content) => Ok(Some(content.into_parts().1)),
        Err(WorkspaceError::NotFound) => Ok(None),
        Err(error) => Err(error.into()),
    }
}
