use std::collections::BTreeMap;
use std::sync::Arc;

use canvas::{
    CanvasDocumentV2, CanvasNode, CanvasNodeData, CanvasPatch, CanvasSessionV2, NodeId, ViewPatch,
    Viewport,
};
use project_model::{SymbolId, Target, resolve};
use types::CancellationToken;
use workspace::{EntryType, FileRevision, Workspace, WorkspaceError, WorkspacePath};

use crate::project_transaction::{ProjectPatch, ProjectTransaction, TransactionReceipt};
use crate::{AppError, AppHandle, SemanticSnapshot, app_error};

const MAX_CANVAS_SCAN_ENTRIES: usize = 500;
const MAX_CANVAS_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct SemanticCanvasView {
    path: WorkspacePath,
    document: Arc<CanvasDocumentV2>,
    revision: FileRevision,
    snapshot_version: u64,
}

impl SemanticCanvasView {
    pub fn path(&self) -> &WorkspacePath {
        &self.path
    }

    pub fn document(&self) -> &CanvasDocumentV2 {
        self.document.as_ref()
    }

    pub fn shared_document(&self) -> Arc<CanvasDocumentV2> {
        Arc::clone(&self.document)
    }

    pub fn revision(&self) -> &FileRevision {
        &self.revision
    }

    pub fn snapshot_version(&self) -> u64 {
        self.snapshot_version
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct SemanticCanvasEdit {
    path: WorkspacePath,
    expected: Option<FileRevision>,
    patches: Vec<ViewPatch>,
}

impl SemanticCanvasEdit {
    pub fn new(path: WorkspacePath) -> Self {
        Self {
            path,
            expected: None,
            patches: Vec::new(),
        }
    }

    pub fn expected_revision(mut self, revision: FileRevision) -> Self {
        self.expected = Some(revision);
        self
    }

    pub fn with_patch(mut self, patch: ViewPatch) -> Self {
        self.patches.push(patch);
        self
    }

    pub fn with_patches(mut self, patches: Vec<ViewPatch>) -> Self {
        self.patches.extend(patches);
        self
    }

    pub fn path(&self) -> &WorkspacePath {
        &self.path
    }

    pub fn expected(&self) -> Option<&FileRevision> {
        self.expected.as_ref()
    }

    pub fn patches(&self) -> &[ViewPatch] {
        &self.patches
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct SemanticCanvasReceipt {
    path: WorkspacePath,
    snapshot_version: u64,
    node_ids: Vec<NodeId>,
}

impl SemanticCanvasReceipt {
    pub(crate) fn new(path: WorkspacePath, snapshot_version: u64, node_ids: Vec<NodeId>) -> Self {
        Self {
            path,
            snapshot_version,
            node_ids,
        }
    }

    pub fn path(&self) -> &WorkspacePath {
        &self.path
    }

    pub fn snapshot_version(&self) -> u64 {
        self.snapshot_version
    }

    pub fn node_ids(&self) -> &[NodeId] {
        &self.node_ids
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct SemanticCanvasMount {
    path: WorkspacePath,
    position: canvas::Point,
    index: Option<usize>,
}

impl SemanticCanvasMount {
    pub fn new(path: WorkspacePath, position: canvas::Point) -> Self {
        Self {
            path,
            position,
            index: None,
        }
    }

    pub fn with_index(mut self, index: usize) -> Self {
        self.index = Some(index);
        self
    }

    pub fn path(&self) -> &WorkspacePath {
        &self.path
    }

    pub fn position(&self) -> canvas::Point {
        self.position
    }

    pub fn index(&self) -> Option<usize> {
        self.index
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct SemanticEntityMountReceipt {
    entity: crate::SemanticEntityReceipt,
    canvas: SemanticCanvasReceipt,
}

impl SemanticEntityMountReceipt {
    pub(crate) fn new(entity: crate::SemanticEntityReceipt, canvas: SemanticCanvasReceipt) -> Self {
        Self { entity, canvas }
    }

    pub fn entity(&self) -> &crate::SemanticEntityReceipt {
        &self.entity
    }

    pub fn canvas(&self) -> &SemanticCanvasReceipt {
        &self.canvas
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct SemanticInputBindingRequest {
    node: project_model::SymbolId,
    role: String,
    target: String,
}

impl SemanticInputBindingRequest {
    pub fn new(
        node: project_model::SymbolId,
        role: impl Into<String>,
        target: impl Into<String>,
    ) -> Self {
        Self {
            node,
            role: role.into(),
            target: target.into(),
        }
    }

    pub fn node(&self) -> &project_model::SymbolId {
        &self.node
    }

    pub fn role(&self) -> &str {
        &self.role
    }

    pub fn target(&self) -> &str {
        &self.target
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct SemanticInputRemoval {
    node: project_model::SymbolId,
    roles: Vec<String>,
    address: String,
}

impl SemanticInputRemoval {
    pub fn new(
        node: project_model::SymbolId,
        roles: Vec<String>,
        address: impl Into<String>,
    ) -> Self {
        Self {
            node,
            roles,
            address: address.into(),
        }
    }

    pub fn node(&self) -> &project_model::SymbolId {
        &self.node
    }

    pub fn roles(&self) -> &[String] {
        &self.roles
    }

    pub fn address(&self) -> &str {
        &self.address
    }
}

impl AppHandle {
    pub async fn open_semantic_canvas(
        &self,
        path: &WorkspacePath,
    ) -> Result<SemanticCanvasView, AppError> {
        let handle = self.clone();
        let path = path.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            let (workspace, semantic) = handle.semantic_workspace()?;
            let cancel = CancellationToken::new();
            let content = workspace.read(&path, &cancel).await?;
            let (bytes, revision) = content.into_parts();
            let document = CanvasDocumentV2::parse(&bytes)?;
            Ok(SemanticCanvasView {
                path,
                document: Arc::new(document),
                revision,
                snapshot_version: semantic.snapshot().version(),
            })
        })
        .await
    }

    pub async fn apply_semantic_canvas_edit(
        &self,
        edit: SemanticCanvasEdit,
        cancel: CancellationToken,
    ) -> Result<SemanticCanvasReceipt, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            let epoch = handle.project_epoch()?;
            let (_project_id, workspace, semantic) = handle.transaction_target(Some(&epoch))?;
            let lane = semantic.lane.lock().await;
            handle.validate_epoch(&semantic, Some(&epoch))?;
            let expected = edit
                .expected
                .clone()
                .ok_or_else(|| app_error("app.stale_edit"))?;
            let snapshot = semantic.snapshot();
            let content = workspace.read(&edit.path, &cancel).await?;
            let (bytes, revision) = content.into_parts();
            if revision != expected {
                return Err(app_error("project_model.revision_conflict"));
            }
            let document = CanvasDocumentV2::parse(&bytes)?;
            validate_canvas_patches(&snapshot, &edit.patches)?;
            let (bytes, node_ids) = encode_canvas_patches(&document, &edit.patches)?;
            let transaction = ProjectTransaction::new(epoch).with_patch(ProjectPatch::write(
                edit.path.clone(),
                bytes,
                Some(revision),
            ));
            let receipt = handle.commit_locked(transaction, cancel).await?;
            let updated_revision = semantic.source_revision(&edit.path).unwrap_or(expected);
            {
                let mut state = handle.state();
                state.emit(crate::AppEvent::SemanticCanvasChanged {
                    path: edit.path.clone(),
                    revision: updated_revision,
                    snapshot_version: receipt.snapshot_version(),
                });
            }
            drop(lane);
            Ok(SemanticCanvasReceipt {
                path: edit.path,
                snapshot_version: receipt.snapshot_version(),
                node_ids,
            })
        })
        .await
    }

    pub async fn set_semantic_canvas_viewport(
        &self,
        path: WorkspacePath,
        viewport: Viewport,
    ) -> Result<(), AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            let mut state = handle.local_project_state()?;
            state.set_viewport(path.as_str(), viewport);
            handle.save_local_project_state(state).await
        })
        .await
    }

    pub async fn bind_semantic_generation_input(
        &self,
        request: SemanticInputBindingRequest,
        cancel: CancellationToken,
    ) -> Result<TransactionReceipt, AppError> {
        self.bind_semantic_generation_inputs(vec![request], cancel)
            .await
    }

    pub async fn bind_semantic_generation_inputs(
        &self,
        requests: Vec<SemanticInputBindingRequest>,
        cancel: CancellationToken,
    ) -> Result<TransactionReceipt, AppError> {
        if requests.is_empty() {
            return Err(app_error("app.semantic_transaction_invalid"));
        }
        let handle = self.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            let epoch = handle.project_epoch()?;
            let (_project_id, workspace, semantic) = handle.transaction_target(Some(&epoch))?;
            let lane = semantic.lane.lock().await;
            handle.validate_epoch(&semantic, Some(&epoch))?;
            let snapshot = semantic.snapshot();
            let mut pending = BTreeMap::<WorkspacePath, PendingBindingFile>::new();
            for request in &requests {
                let row = snapshot
                    .row(request.node.as_str())
                    .ok_or_else(|| app_error("project_model.ref.root_missing"))?;
                if row.category() != project_model::SymbolCategory::GenerationNode {
                    return Err(app_error("project_model.ref.selector_forbidden"));
                }
                if row.root() != &request.node || !row.members().is_empty() {
                    return Err(app_error("project_model.ref.selector_forbidden"));
                }
                let path = WorkspacePath::parse(row.file())?;
                if !pending.contains_key(&path) {
                    let content = workspace.read(&path, &cancel).await?;
                    let (bytes, revision) = content.into_parts();
                    let source = String::from_utf8(bytes)
                        .map_err(|_| app_error("project_model.invalid_schema"))?;
                    let parsed = project_model::parse_generation_node(&source, revision.as_str());
                    let generation = parsed
                        .value()
                        .ok_or_else(|| app_error("project_model.invalid_schema"))?;
                    pending.insert(
                        path.clone(),
                        PendingBindingFile {
                            revision,
                            source,
                            kind: generation.kind(),
                            inputs: generation.inputs().to_vec(),
                        },
                    );
                }
                let Some(file) = pending.get_mut(&path) else {
                    return Err(app_error("app.semantic_transaction_invalid"));
                };
                let role = project_model::InputRole::parse(&request.role)
                    .ok_or_else(|| app_error("project_model.ref.unexpected_token"))?;
                ensure_role_allowed(file.kind, role)?;
                let target = Target::parse(&request.target)
                    .map_err(|_| app_error("project_model.ref.unexpected_token"))?;
                let resolved = resolve(snapshot.core(), &target).map_err(|diagnostic| {
                    AppError::builder(types::ErrorCode::from_static(diagnostic.code().as_str()))
                        .build()
                })?;
                ensure_role_matches_target(role, &resolved)?;
                file.inputs = updated_inputs(&file.inputs, role, &request.target);
            }
            let mut patches = Vec::with_capacity(pending.len());
            for (path, file) in pending {
                let (range, replacement) = inputs_replacement(&file.source, &file.inputs)?;
                let expected_text = file
                    .source
                    .get(range.clone())
                    .ok_or_else(|| app_error("project_model.invalid_schema"))?
                    .to_owned();
                patches.push(ProjectPatch::text(
                    path,
                    file.revision,
                    range,
                    expected_text,
                    replacement,
                ));
            }
            let transaction = ProjectTransaction::new(epoch).with_patches(patches);
            let receipt = handle.commit_locked(transaction, cancel).await?;
            drop(lane);
            Ok(receipt)
        })
        .await
    }

    pub(crate) async fn replace_semantic_generation_inputs_for_roles(
        &self,
        node: SymbolId,
        replaced_roles: &[project_model::InputRole],
        requests: Vec<SemanticInputBindingRequest>,
        cancel: CancellationToken,
    ) -> Result<TransactionReceipt, AppError> {
        let handle = self.clone();
        let replaced_roles = replaced_roles.to_vec();
        self.on_runtime(async move {
            handle.state().available()?;
            let epoch = handle.project_epoch()?;
            let (_project_id, workspace, semantic) = handle.transaction_target(Some(&epoch))?;
            let lane = semantic.lane.lock().await;
            handle.validate_epoch(&semantic, Some(&epoch))?;
            let snapshot = semantic.snapshot();
            let row = snapshot
                .row(node.as_str())
                .ok_or_else(|| app_error("project_model.ref.root_missing"))?;
            if row.category() != project_model::SymbolCategory::GenerationNode
                || row.root() != &node
                || !row.members().is_empty()
            {
                return Err(app_error("project_model.ref.selector_forbidden"));
            }
            let path = WorkspacePath::parse(row.file())?;
            let content = workspace.read(&path, &cancel).await?;
            let (bytes, revision) = content.into_parts();
            let source =
                String::from_utf8(bytes).map_err(|_| app_error("project_model.invalid_schema"))?;
            let parsed = project_model::parse_generation_node(&source, revision.as_str());
            let generation = parsed
                .value()
                .ok_or_else(|| app_error("project_model.invalid_schema"))?;
            let mut inputs = generation
                .inputs()
                .iter()
                .filter(|binding| {
                    project_model::InputRole::parse(binding.role())
                        .is_none_or(|role| !replaced_roles.contains(&role))
                })
                .cloned()
                .collect::<Vec<_>>();
            for request in &requests {
                if request.node != node {
                    return Err(app_error("app.semantic_transaction_invalid"));
                }
                let role = project_model::InputRole::parse(&request.role)
                    .ok_or_else(|| app_error("project_model.ref.unexpected_token"))?;
                ensure_role_allowed(generation.kind(), role)?;
                let target = Target::parse(&request.target)
                    .map_err(|_| app_error("project_model.ref.unexpected_token"))?;
                let resolved = resolve(snapshot.core(), &target).map_err(|diagnostic| {
                    AppError::builder(types::ErrorCode::from_static(diagnostic.code().as_str()))
                        .build()
                })?;
                ensure_role_matches_target(role, &resolved)?;
                inputs = updated_inputs(&inputs, role, &request.target);
            }
            let (range, replacement) = if inputs.is_empty() {
                match inputs_range(&source)? {
                    Some(range) => (range, String::new()),
                    None => {
                        let receipt = handle
                            .commit_locked(ProjectTransaction::new(epoch), cancel)
                            .await?;
                        drop(lane);
                        return Ok(receipt);
                    }
                }
            } else {
                inputs_replacement(&source, &inputs)?
            };
            let expected_text = source
                .get(range.clone())
                .ok_or_else(|| app_error("project_model.invalid_schema"))?
                .to_owned();
            let patch = ProjectPatch::text(path, revision, range, expected_text, replacement);
            let transaction = ProjectTransaction::new(epoch).with_patch(patch);
            let receipt = handle.commit_locked(transaction, cancel).await?;
            drop(lane);
            Ok(receipt)
        })
        .await
    }

    pub async fn remove_semantic_generation_inputs(
        &self,
        removals: Vec<SemanticInputRemoval>,
        cancel: CancellationToken,
    ) -> Result<TransactionReceipt, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            let epoch = handle.project_epoch()?;
            let (_project_id, workspace, semantic) = handle.transaction_target(Some(&epoch))?;
            let lane = semantic.lane.lock().await;
            handle.validate_epoch(&semantic, Some(&epoch))?;
            let snapshot = semantic.snapshot();
            let mut grouped: BTreeMap<WorkspacePath, Vec<SemanticInputRemoval>> = BTreeMap::new();
            for removal in removals {
                let row = snapshot
                    .row(removal.node().as_str())
                    .ok_or_else(|| app_error("project_model.ref.root_missing"))?;
                if row.category() != project_model::SymbolCategory::GenerationNode
                    || row.root() != removal.node()
                    || !row.members().is_empty()
                {
                    return Err(app_error("project_model.ref.selector_forbidden"));
                }
                grouped
                    .entry(WorkspacePath::parse(row.file())?)
                    .or_default()
                    .push(removal);
            }
            let mut patches = Vec::new();
            for (path, removals) in grouped {
                let content = workspace.read(&path, &cancel).await?;
                let (bytes, revision) = content.into_parts();
                let source = std::str::from_utf8(&bytes)
                    .map_err(|_| app_error("project_model.invalid_schema"))?;
                let parsed = project_model::parse_generation_node(source, revision.as_str());
                let generation = parsed
                    .value()
                    .ok_or_else(|| app_error("project_model.invalid_schema"))?;
                let inputs = generation
                    .inputs()
                    .iter()
                    .filter(|binding| {
                        !removals
                            .iter()
                            .any(|removal| input_matches(binding, removal))
                    })
                    .cloned()
                    .collect::<Vec<_>>();
                if inputs.len() == generation.inputs().len() {
                    continue;
                }
                let Some(range) = inputs_range(source)? else {
                    continue;
                };
                let expected_text = source
                    .get(range.clone())
                    .ok_or_else(|| app_error("project_model.invalid_schema"))?
                    .to_owned();
                let replacement = if inputs.is_empty() {
                    String::new()
                } else {
                    inputs_xml(&inputs)
                };
                patches.push(ProjectPatch::text(
                    path,
                    revision,
                    range,
                    expected_text,
                    replacement,
                ));
            }
            let transaction = ProjectTransaction::new(epoch).with_patches(patches);
            let receipt = handle.commit_locked(transaction, cancel).await?;
            drop(lane);
            Ok(receipt)
        })
        .await
    }
}

pub(crate) async fn resolve_canvas_path(
    workspace: &Workspace,
    requested: Option<&str>,
    default: Option<&str>,
    last: Option<&str>,
    cancel: &CancellationToken,
) -> Result<WorkspacePath, AppError> {
    let mut canvases = Vec::new();
    let mut queue = vec![WorkspacePath::parse("canvases")?];
    let mut inspected = 0usize;
    while let Some(directory) = queue.pop() {
        if cancel.is_cancelled() {
            return Err(app_error("app.cancelled"));
        }
        let entries = match workspace.list(&directory).await {
            Ok(entries) => entries,
            Err(WorkspaceError::NotFound | WorkspaceError::UnsupportedEntry) => continue,
            Err(error) => return Err(error.into()),
        };
        for entry in entries {
            inspected += 1;
            if inspected > MAX_CANVAS_SCAN_ENTRIES {
                break;
            }
            if entry.entry_type() == EntryType::Directory {
                queue.push(entry.path().clone());
                continue;
            }
            if !entry
                .path()
                .as_str()
                .to_ascii_lowercase()
                .ends_with(".json")
            {
                continue;
            }
            let Ok(content) = workspace
                .read_limited(entry.path(), MAX_CANVAS_BYTES, cancel)
                .await
            else {
                continue;
            };
            let (bytes, _) = content.into_parts();
            if let Ok(document) = CanvasDocumentV2::parse(&bytes) {
                canvases.push((entry.path().clone(), document.id().to_owned()));
            }
        }
    }
    canvases.sort_by(|left, right| left.0.as_str().cmp(right.0.as_str()));
    if let Some(requested) = requested {
        if let Some((path, _)) = canvases
            .iter()
            .find(|(path, id)| path.as_str() == requested || id == requested)
        {
            return Ok(path.clone());
        }
        let path = WorkspacePath::parse(requested)?;
        if path.as_str().starts_with("canvases/") {
            return Ok(path);
        }
        return Err(app_error("app.not_found"));
    }
    for candidate in [default, last].into_iter().flatten() {
        if let Some((path, _)) = canvases.iter().find(|(path, _)| path.as_str() == candidate) {
            return Ok(path.clone());
        }
    }
    if canvases.len() == 1
        && let Some((path, _)) = canvases.first()
    {
        return Ok(path.clone());
    }
    Err(app_error("app.not_found"))
}

pub(crate) fn encode_canvas_patches(
    document: &CanvasDocumentV2,
    patches: &[ViewPatch],
) -> Result<(Vec<u8>, Vec<NodeId>), AppError> {
    let mut session = CanvasSessionV2::open(document.clone());
    let patch = CanvasPatch::new(session.content_revision()).with_patches(patches.to_vec());
    session.apply(patch)?;
    let node_ids = patches
        .iter()
        .filter_map(|patch| match patch {
            ViewPatch::AddNode { node, .. } => Some(node.id().clone()),
            ViewPatch::RemoveNode { .. }
            | ViewPatch::MoveNode { .. }
            | ViewPatch::ResizeNode { .. }
            | ViewPatch::ClearSize { .. }
            | ViewPatch::SetParent { .. }
            | ViewPatch::SetData { .. } => None,
            _ => None,
        })
        .collect();
    let bytes = session.document().to_bytes()?;
    Ok((bytes, node_ids))
}

pub(crate) fn validate_canvas_patches(
    snapshot: &SemanticSnapshot,
    patches: &[ViewPatch],
) -> Result<(), AppError> {
    for patch in patches {
        let node = match patch {
            ViewPatch::AddNode { node, .. } => Some(node),
            ViewPatch::SetData { data, .. } => {
                validate_canvas_data(snapshot, data)?;
                None
            }
            ViewPatch::RemoveNode { .. }
            | ViewPatch::MoveNode { .. }
            | ViewPatch::ResizeNode { .. }
            | ViewPatch::ClearSize { .. }
            | ViewPatch::SetParent { .. } => None,
            _ => None,
        };
        if let Some(node) = node {
            validate_canvas_data(snapshot, node.data())?;
        }
    }
    Ok(())
}

pub(crate) fn validate_canvas_data(
    snapshot: &SemanticSnapshot,
    data: &CanvasNodeData,
) -> Result<(), AppError> {
    let CanvasNodeData::Reference(view) = data else {
        return Ok(());
    };
    let target = Target::parse(view.target())
        .map_err(|_| app_error("project_model.ref.unexpected_token"))?;
    resolve(snapshot.core(), &target)
        .map(|_| ())
        .map_err(|diagnostic| {
            AppError::builder(types::ErrorCode::from_static(diagnostic.code().as_str())).build()
        })
}

pub(crate) fn mount_node(
    id: NodeId,
    target: &project_model::SymbolId,
    position: canvas::Point,
) -> Result<CanvasNode, AppError> {
    let view = canvas::ReferenceView::new(target.as_str().to_owned())?;
    Ok(CanvasNode::new(
        id,
        CanvasNodeData::Reference(view),
        position,
    ))
}

fn ensure_role_allowed(
    kind: project_model::GenerationKind,
    role: project_model::InputRole,
) -> Result<(), AppError> {
    let allowed = match kind {
        project_model::GenerationKind::Image => matches!(
            role,
            project_model::InputRole::ReferenceImage
                | project_model::InputRole::StyleReference
                | project_model::InputRole::InpaintMask
                | project_model::InputRole::ControlDepth
                | project_model::InputRole::ControlPose
        ),
        project_model::GenerationKind::Video => matches!(
            role,
            project_model::InputRole::FirstFrame
                | project_model::InputRole::LastFrame
                | project_model::InputRole::ReferenceImage
                | project_model::InputRole::StyleReference
                | project_model::InputRole::ReferenceVideo
                | project_model::InputRole::AudioReference
                | project_model::InputRole::LipSyncAudio
        ),
        project_model::GenerationKind::Audio => matches!(
            role,
            project_model::InputRole::VoiceReference
                | project_model::InputRole::AudioReference
                | project_model::InputRole::BackgroundAudio
                | project_model::InputRole::LipSyncAudio
        ),
        project_model::GenerationKind::Text => matches!(
            role,
            project_model::InputRole::SystemContext | project_model::InputRole::Attachment
        ),
        _ => false,
    };
    if allowed {
        Ok(())
    } else {
        Err(app_error("project_model.ref.selector_forbidden"))
    }
}

fn ensure_role_matches_target(
    role: project_model::InputRole,
    resolved: &project_model::ResolvedTarget,
) -> Result<(), AppError> {
    let media_type = match role {
        project_model::InputRole::SystemContext => {
            return if resolved.media().is_none() && resolved.output_text().is_some() {
                Ok(())
            } else {
                Err(app_error("project_model.ref.selector_forbidden"))
            };
        }
        project_model::InputRole::Attachment => return Ok(()),
        other => other
            .media_type()
            .ok_or_else(|| app_error("project_model.ref.selector_forbidden"))?,
    };
    let resolved_media = match media_type {
        project_model::MediaType::Audio => resolved.audio_media().or_else(|| resolved.media()),
        project_model::MediaType::Image | project_model::MediaType::Video => resolved.media(),
        _ => None,
    };
    if resolved_media.is_some_and(|media| media.media_type() == media_type) {
        Ok(())
    } else {
        Err(app_error("project_model.ref.selector_forbidden"))
    }
}

fn updated_inputs(
    current: &[project_model::InputBinding],
    role: project_model::InputRole,
    target: &str,
) -> Vec<project_model::InputBinding> {
    let mut inputs = Vec::new();
    if role.is_single_value() {
        for binding in current {
            if project_model::InputRole::parse(binding.role()) != Some(role) {
                inputs.push(binding.clone());
            }
        }
    } else {
        inputs.extend(current.iter().cloned());
        let already_bound = inputs.iter().any(|binding| {
            project_model::InputRole::parse(binding.role()) == Some(role)
                && binding.target() == target
        });
        if already_bound {
            return inputs;
        }
    }
    inputs.push(project_model::InputBinding::new(role.as_str(), target));
    inputs
}

struct PendingBindingFile {
    revision: FileRevision,
    source: String,
    kind: project_model::GenerationKind,
    inputs: Vec<project_model::InputBinding>,
}

fn inputs_xml(inputs: &[project_model::InputBinding]) -> String {
    let mut output = String::from("<inputs>");
    for binding in inputs {
        output.push_str("\n    <ref role=\"");
        output.push_str(&project_model::escape_xml_attribute(binding.role()));
        output.push_str("\" target=\"");
        output.push_str(&project_model::escape_xml_attribute(binding.target()));
        output.push_str("\" />");
    }
    output.push_str("\n  </inputs>");
    output
}

fn inputs_replacement(
    source: &str,
    inputs: &[project_model::InputBinding],
) -> Result<(std::ops::Range<usize>, String), AppError> {
    if let Some(range) = inputs_range(source)? {
        return Ok((range, inputs_xml(inputs)));
    }
    let prompt = source
        .find("<prompt")
        .ok_or_else(|| app_error("project_model.invalid_schema"))?;
    Ok((prompt..prompt, format!("{}\n  ", inputs_xml(inputs))))
}

fn inputs_range(source: &str) -> Result<Option<std::ops::Range<usize>>, AppError> {
    let Some(start) = source.find("<inputs") else {
        return Ok(None);
    };
    let end = source
        .get(start..)
        .and_then(|rest| rest.find("</inputs>"))
        .map(|offset| start + offset + "</inputs>".len())
        .ok_or_else(|| app_error("project_model.invalid_schema"))?;
    Ok(Some(start..end))
}

fn input_matches(binding: &project_model::InputBinding, removal: &SemanticInputRemoval) -> bool {
    removal.roles().iter().any(|role| role == binding.role())
        && input_key(binding.target()).as_deref() == Some(removal.address())
}

fn input_key(target: &str) -> Option<String> {
    let target = Target::parse(target).ok()?;
    match target.root() {
        Some(root) => Some(root.as_str().to_owned()),
        None => Some(
            target
                .media_path()
                .map(|path| path.strip_prefix("media/").unwrap_or(path).to_owned())
                .unwrap_or_else(|| target.as_str().to_owned()),
        ),
    }
}
