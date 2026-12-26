use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use canvas::{
    CanvasDocument, CanvasError, CanvasNode, CanvasNodeData, CanvasPatch, CanvasSessionV2,
    FilmShot, MediaContent, MediaNodeKind, NodeId, NodeLayout, ViewPatch, Viewport, film_order,
};
use project_model::{
    EntityKind, GenerationKind, InputRole, NodeKey, SelectorValue, SymbolId, SymbolRow,
    SymbolScope, Target, resolve_in_scope,
};
use providers::{ExclusiveRolePair, InputRoleSpec, ReferenceRole};
use types::CancellationToken;
use workspace::{EntryType, FileRevision, Workspace, WorkspaceError, WorkspacePath};

use crate::adoption_binding::{AdoptedNodeBinding, read_adoption_binding_revision};
use crate::perf::micros;
use crate::project_transaction::{
    ProjectEpoch, ProjectPatch, ProjectTransaction, TransactionReceipt,
};
use crate::platform_entry::{
    extract_reference_video_frame, probe_reference_video_facts, select_reference_video_frame,
};
use crate::project_trash::{
    TrashReason, remove_trash_entry_directory, stage_paths_trash,
};
use crate::{
    AppError, AppHandle, SemanticGenerationNodeRequest, SemanticSnapshot, app_error,
};

const MAX_CANVAS_SCAN_ENTRIES: usize = 500;
const MAX_CANVAS_BYTES: u64 = 2 * 1024 * 1024;
const MAX_COPY_MEDIA_BYTES: u64 = 100 * 1024 * 1024;
const MAX_MEDIA_NODE_IMAGE_BYTES: usize = crate::semantic::ENTITY_IMAGE_BYTE_LIMIT;
const MAX_MEDIA_NODE_VIDEO_BYTES: usize = 1024 * 1024 * 1024;
const MAX_MEDIA_NODE_AUDIO_BYTES: usize = 512 * 1024 * 1024;

pub const MOUNT_ROW_STEP: f64 = 288.0;
pub(crate) const CANVAS_FILE_NAME: &str = "canvas.json";

pub(crate) fn canvas_scope(path: &WorkspacePath) -> Option<project_model::SymbolScope> {
    let rest = path.as_str().strip_prefix("canvases/")?;
    let (canvas, tail) = rest.split_once('/')?;
    if tail != CANVAS_FILE_NAME {
        return None;
    }
    let canvas = SymbolId::parse(canvas).ok()?;
    Some(project_model::SymbolScope::Canvas(canvas))
}

pub(crate) fn canvas_id(scope: &project_model::SymbolScope) -> Option<&SymbolId> {
    match scope {
        project_model::SymbolScope::Canvas(canvas) => Some(canvas),
        project_model::SymbolScope::Global | project_model::SymbolScope::Scratch(_) => None,
        _ => None,
    }
}

pub(crate) fn scope_directory(scope: &project_model::SymbolScope) -> Option<String> {
    match scope {
        project_model::SymbolScope::Global => None,
        project_model::SymbolScope::Canvas(canvas) => Some(format!("canvases/{canvas}")),
        project_model::SymbolScope::Scratch(session) => Some(format!(".openflow/scratch/{session}")),
        _ => None,
    }
}

pub(crate) fn canvas_path_for_id(canvas: &SymbolId) -> Result<WorkspacePath, AppError> {
    WorkspacePath::parse(&format!("canvases/{canvas}/{CANVAS_FILE_NAME}")).map_err(AppError::from)
}

pub(crate) fn node_path_in(
    scope: &project_model::SymbolScope,
    node: &SymbolId,
) -> Result<WorkspacePath, AppError> {
    let directory = scope_directory(scope).ok_or_else(|| app_error("app.invalid_path"))?;
    WorkspacePath::parse(&format!("{directory}/nodes/{node}.xml")).map_err(AppError::from)
}

pub(crate) fn result_path_in(
    scope: &project_model::SymbolScope,
    node: &SymbolId,
) -> Result<WorkspacePath, AppError> {
    let directory = scope_directory(scope).ok_or_else(|| app_error("app.invalid_path"))?;
    WorkspacePath::parse(&format!("{directory}/results/{node}.json")).map_err(AppError::from)
}

pub(crate) fn result_path_for_key(
    key: &project_model::NodeKey,
) -> Result<WorkspacePath, AppError> {
    result_path_in(key.scope(), key.id())
}

pub(crate) fn node_key_for_path(path: &WorkspacePath) -> Option<project_model::NodeKey> {
    let text = path.as_str();
    let leaf = text.rsplit('/').next()?;
    let stem = leaf.rsplit_once('.')?.0;
    let id = SymbolId::parse(stem).ok()?;
    let scope = project_model::classify_project_path(text).0;
    let key = project_model::NodeKey::new(scope, id);
    Some(key)
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct SemanticCanvasView {
    path: WorkspacePath,
    document: Arc<CanvasDocument>,
    revision: FileRevision,
    snapshot_version: u64,
}

impl SemanticCanvasView {
    pub fn path(&self) -> &WorkspacePath {
        &self.path
    }

    pub fn document(&self) -> &CanvasDocument {
        self.document.as_ref()
    }

    pub fn shared_document(&self) -> Arc<CanvasDocument> {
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
    rebase_layout_only: bool,
}

impl SemanticCanvasEdit {
    pub fn new(path: WorkspacePath) -> Self {
        Self {
            path,
            expected: None,
            patches: Vec::new(),
            rebase_layout_only: false,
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

    pub fn rebase_layout_only(mut self, rebase_layout_only: bool) -> Self {
        self.rebase_layout_only = rebase_layout_only;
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

    pub fn rebases_layout_only(&self) -> bool {
        self.rebase_layout_only
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct SemanticCanvasReceipt {
    path: WorkspacePath,
    snapshot_version: u64,
    node_ids: Vec<NodeId>,
    transaction: crate::project_transaction::TransactionId,
    revision: FileRevision,
    applied_nodes: Vec<NodeId>,
    skipped_nodes: Vec<NodeId>,
    rebased: bool,
    latest_document: Option<Arc<CanvasDocument>>,
}

impl SemanticCanvasReceipt {
    pub(crate) fn new(
        path: WorkspacePath,
        snapshot_version: u64,
        node_ids: Vec<NodeId>,
        transaction: crate::project_transaction::TransactionId,
        revision: FileRevision,
    ) -> Self {
        Self {
            path,
            snapshot_version,
            node_ids: node_ids.clone(),
            transaction,
            revision,
            applied_nodes: node_ids,
            skipped_nodes: Vec::new(),
            rebased: false,
            latest_document: None,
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

    pub fn transaction(&self) -> &crate::project_transaction::TransactionId {
        &self.transaction
    }

    pub fn revision(&self) -> &FileRevision {
        &self.revision
    }

    pub fn applied_nodes(&self) -> &[NodeId] {
        &self.applied_nodes
    }

    pub fn skipped_nodes(&self) -> &[NodeId] {
        &self.skipped_nodes
    }

    pub fn rebased(&self) -> bool {
        self.rebased
    }

    pub fn latest_document(&self) -> Option<&CanvasDocument> {
        self.latest_document.as_deref()
    }

    pub fn shared_latest_document(&self) -> Option<Arc<CanvasDocument>> {
        self.latest_document.clone()
    }

    pub fn latest_node_ids(&self) -> Vec<NodeId> {
        let Some(document) = self.latest_document.as_ref() else {
            return Vec::new();
        };
        document
            .nodes()
            .iter()
            .map(|node| node.id().clone())
            .chain(document.layouts().iter().map(|layout| layout.id().clone()))
            .collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct SemanticSymbolDeleteImpact {
    key: NodeKey,
    symbol: SymbolId,
    display_name: String,
    reference_count: usize,
}

impl SemanticSymbolDeleteImpact {
    pub(crate) fn new(key: NodeKey, display_name: String, reference_count: usize) -> Self {
        Self {
            symbol: key.id().clone(),
            key,
            display_name,
            reference_count,
        }
    }

    pub fn key(&self) -> &NodeKey {
        &self.key
    }

    pub fn symbol(&self) -> &SymbolId {
        &self.symbol
    }

    pub fn display_name(&self) -> &str {
        &self.display_name
    }

    pub fn reference_count(&self) -> usize {
        self.reference_count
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SemanticImagePlacement {
    MediaNode,
    Entity,
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct SemanticImageDrop {
    canvas: WorkspacePath,
    position: canvas::Point,
    sources: Vec<PathBuf>,
    placement: SemanticImagePlacement,
    category: String,
}

impl SemanticImageDrop {
    pub fn new(
        canvas: WorkspacePath,
        position: canvas::Point,
        sources: Vec<PathBuf>,
        placement: SemanticImagePlacement,
    ) -> Self {
        Self {
            canvas,
            position,
            sources,
            placement,
            category: "other".to_owned(),
        }
    }

    pub fn with_category(mut self, category: impl Into<String>) -> Self {
        self.category = category.into();
        self
    }

    pub fn canvas(&self) -> &WorkspacePath {
        &self.canvas
    }

    pub fn position(&self) -> canvas::Point {
        self.position
    }

    pub fn sources(&self) -> &[PathBuf] {
        &self.sources
    }

    pub fn placement(&self) -> SemanticImagePlacement {
        self.placement
    }

    pub fn category(&self) -> &str {
        &self.category
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct SemanticImageDropReceipt {
    canvas: SemanticCanvasReceipt,
    entities: Vec<crate::SemanticEntityReceipt>,
}

impl SemanticImageDropReceipt {
    pub(crate) fn new(
        canvas: SemanticCanvasReceipt,
        entities: Vec<crate::SemanticEntityReceipt>,
    ) -> Self {
        Self { canvas, entities }
    }

    pub fn canvas(&self) -> &SemanticCanvasReceipt {
        &self.canvas
    }

    pub fn entities(&self) -> &[crate::SemanticEntityReceipt] {
        &self.entities
    }
}

pub const SEAM_PREVIEW: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SeamJoin {
    Continue,
    Cut,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SeamEdge {
    First,
    Last,
}

impl SeamEdge {
    fn selector(self) -> project_model::SelectorValue {
        match self {
            Self::First => project_model::SelectorValue::First,
            Self::Last => project_model::SelectorValue::Last,
        }
    }

    fn input_role(self) -> InputRole {
        match self {
            Self::First => InputRole::FirstFrame,
            Self::Last => InputRole::LastFrame,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct SeamInput {
    role: InputRole,
    name: String,
    target: String,
    inline: bool,
}

impl SeamInput {
    pub fn role(&self) -> InputRole {
        self.role
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn target(&self) -> &str {
        &self.target
    }

    pub fn inline(&self) -> bool {
        self.inline
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct SeamShot {
    node: NodeKey,
    title: String,
    clip: Option<WorkspacePath>,
}

impl SeamShot {
    pub(crate) fn from_row(core: &project_model::SemanticSnapshot, row: &SymbolRow) -> Self {
        let node = NodeKey::new(row.scope().clone(), row.root().clone());
        let clip = core
            .output_media_in(&node)
            .filter(|(_, media_type)| media_type.is_video())
            .and_then(|(path, _)| WorkspacePath::parse(path).ok());
        Self {
            title: row.display_name().to_owned(),
            node,
            clip,
        }
    }

    pub fn node(&self) -> &NodeKey {
        &self.node
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn clip(&self) -> Option<&WorkspacePath> {
        self.clip.as_ref()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct VideoSeam {
    outgoing: SeamShot,
    incoming: SeamShot,
    join: SeamJoin,
}

impl VideoSeam {
    pub fn outgoing(&self) -> &SeamShot {
        &self.outgoing
    }

    pub fn incoming(&self) -> &SeamShot {
        &self.incoming
    }

    pub fn join(&self) -> SeamJoin {
        self.join
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct SeamFrame {
    image: Arc<[u8]>,
    time: Duration,
}

impl SeamFrame {
    pub fn image(&self) -> &Arc<[u8]> {
        &self.image
    }

    pub fn time(&self) -> Duration {
        self.time
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct SemanticInputBindingRequest {
    node: NodeKey,
    role: String,
    target: String,
}

impl SemanticInputBindingRequest {
    pub fn new(
        node: NodeKey,
        role: impl Into<String>,
        target: impl Into<String>,
    ) -> Self {
        Self {
            node,
            role: role.into(),
            target: target.into(),
        }
    }

    pub fn node(&self) -> &NodeKey {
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
    node: NodeKey,
    roles: Vec<String>,
    address: String,
}

impl SemanticInputRemoval {
    pub fn new(
        node: NodeKey,
        roles: Vec<String>,
        address: impl Into<String>,
    ) -> Self {
        Self {
            node,
            roles,
            address: address.into(),
        }
    }

    pub fn node(&self) -> &NodeKey {
        &self.node
    }

    pub fn roles(&self) -> &[String] {
        &self.roles
    }

    pub fn address(&self) -> &str {
        &self.address
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct SemanticMediaImport {
    source: PathBuf,
    name: Option<String>,
}

impl SemanticMediaImport {
    pub fn new(source: PathBuf) -> Self {
        Self { source, name: None }
    }

    pub fn with_name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    pub fn source(&self) -> &std::path::Path {
        &self.source
    }

    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct SemanticMediaImportReceipt {
    path: WorkspacePath,
    bytes: u64,
}

impl SemanticMediaImportReceipt {
    pub fn path(&self) -> &WorkspacePath {
        &self.path
    }

    pub fn bytes(&self) -> u64 {
        self.bytes
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct SemanticMediaMount {
    canvas: WorkspacePath,
    expected: FileRevision,
    media: WorkspacePath,
    position: canvas::Point,
    label: Option<String>,
    index: Option<usize>,
}

impl SemanticMediaMount {
    pub fn new(
        canvas: WorkspacePath,
        expected: FileRevision,
        media: WorkspacePath,
        position: canvas::Point,
    ) -> Self {
        Self {
            canvas,
            expected,
            media,
            position,
            label: None,
            index: None,
        }
    }

    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn with_index(mut self, index: usize) -> Self {
        self.index = Some(index);
        self
    }

    pub fn canvas(&self) -> &WorkspacePath {
        &self.canvas
    }

    pub fn expected(&self) -> &FileRevision {
        &self.expected
    }

    pub fn media(&self) -> &WorkspacePath {
        &self.media
    }

    pub fn position(&self) -> canvas::Point {
        self.position
    }

    pub fn label(&self) -> Option<&str> {
        self.label.as_deref()
    }

    pub fn index(&self) -> Option<usize> {
        self.index
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct SemanticCanvasCreation {
    path: WorkspacePath,
    id: String,
    name: String,
}

impl SemanticCanvasCreation {
    pub fn new(path: WorkspacePath, id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            path,
            id: id.into(),
            name: name.into(),
        }
    }

    pub fn path(&self) -> &WorkspacePath {
        &self.path
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct SemanticCanvasCopyReceipt {
    token: String,
}

impl SemanticCanvasCopyReceipt {
    pub fn token(&self) -> &str {
        &self.token
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct SemanticCanvasPaste {
    canvas: WorkspacePath,
    expected: FileRevision,
    token: String,
    position: canvas::Point,
}

impl SemanticCanvasPaste {
    pub fn new(
        canvas: WorkspacePath,
        expected: FileRevision,
        token: impl Into<String>,
        position: canvas::Point,
    ) -> Self {
        Self {
            canvas,
            expected,
            token: token.into(),
            position,
        }
    }

    pub fn canvas(&self) -> &WorkspacePath {
        &self.canvas
    }

    pub fn expected(&self) -> &FileRevision {
        &self.expected
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    pub fn position(&self) -> canvas::Point {
        self.position
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct SemanticScratchMove {
    epoch: crate::project_transaction::ProjectEpoch,
    node: NodeKey,
    canvas: WorkspacePath,
    position: canvas::Point,
}

impl SemanticScratchMove {
    pub fn new(
        epoch: crate::project_transaction::ProjectEpoch,
        node: NodeKey,
        canvas: WorkspacePath,
        position: canvas::Point,
    ) -> Self {
        Self {
            epoch,
            node,
            canvas,
            position,
        }
    }

    pub fn epoch(&self) -> &crate::project_transaction::ProjectEpoch {
        &self.epoch
    }

    pub fn node(&self) -> &NodeKey {
        &self.node
    }

    pub fn canvas(&self) -> &WorkspacePath {
        &self.canvas
    }

    pub fn position(&self) -> canvas::Point {
        self.position
    }
}

impl AppHandle {
    pub async fn create_semantic_canvas(
        &self,
        creation: SemanticCanvasCreation,
        cancel: CancellationToken,
    ) -> Result<SemanticCanvasView, AppError> {
        let canvas = SymbolId::parse(&creation.id).map_err(|_| app_error("app.invalid_path"))?;
        let expected = canvas_path_for_id(&canvas)?;
        if creation.path != expected {
            return Err(app_error("app.invalid_path"));
        }
        let document = CanvasDocument::new(creation.id.clone(), creation.name.clone())?;
        let bytes = document.to_bytes()?;
        let handle = self.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            let epoch = handle.project_epoch()?;
            let transaction = ProjectTransaction::new(epoch).with_patch(ProjectPatch::write(
                creation.path.clone(),
                bytes,
                None,
            ));
            handle.commit_project_edit(transaction, cancel).await?;
            handle.open_semantic_canvas(&creation.path).await
        })
        .await
    }

    pub async fn import_semantic_media(
        &self,
        request: SemanticMediaImport,
        cancel: CancellationToken,
    ) -> Result<SemanticMediaImportReceipt, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            let (_project_id, workspace, semantic) = handle.transaction_target(None)?;
            let _lane = semantic.lane.lock().await;
            let target = unique_media_path(&workspace, &request, &cancel).await?;
            let imported = workspace
                .import_external_with_revision(request.source(), &target, &cancel)
                .await?;
            semantic.remember_file_revision(&target, imported.info(), imported.revision().clone());
            Ok(SemanticMediaImportReceipt {
                path: target,
                bytes: imported.info().size(),
            })
        })
        .await
    }

    pub async fn mount_semantic_media(
        &self,
        request: SemanticMediaMount,
        cancel: CancellationToken,
    ) -> Result<SemanticCanvasReceipt, AppError> {
        let id = NodeId::new();
        let mut content =
            MediaContent::new(request.media.as_str().to_owned()).map_err(AppError::from)?;
        if let Some(label) = &request.label {
            content = content.with_label(label.clone()).map_err(AppError::from)?;
        }
        let node = CanvasNode::new(id, CanvasNodeData::Media(content), request.position);
        let index = request.index.unwrap_or_default();
        let edit = SemanticCanvasEdit::new(request.canvas)
            .expected_revision(request.expected)
            .with_patch(ViewPatch::AddNode { index, node });
        self.apply_semantic_canvas_edit(edit, cancel).await
    }

    pub async fn mount_semantic_media_batch(
        &self,
        requests: Vec<SemanticMediaMount>,
        cancel: CancellationToken,
    ) -> Result<SemanticCanvasReceipt, AppError> {
        let Some(first) = requests.first() else {
            return Err(app_error("app.semantic_transaction_invalid"));
        };
        let canvas = first.canvas.clone();
        let expected = first.expected.clone();
        let view = self.open_semantic_canvas(&canvas).await?;
        let mut index = view.document().nodes().len();
        let mut patches = Vec::with_capacity(requests.len());
        for request in requests {
            if request.canvas != canvas || request.expected != expected {
                return Err(app_error("app.semantic_transaction_invalid"));
            }
            let mut content =
                MediaContent::new(request.media.as_str().to_owned()).map_err(AppError::from)?;
            if let Some(label) = &request.label {
                content = content.with_label(label.clone()).map_err(AppError::from)?;
            }
            let node = CanvasNode::new(
                NodeId::new(),
                CanvasNodeData::Media(content),
                request.position,
            );
            patches.push(ViewPatch::AddNode { index, node });
            index = index.saturating_add(1);
        }
        self.apply_semantic_canvas_edit(
            SemanticCanvasEdit::new(canvas)
                .expected_revision(expected)
                .with_patches(patches),
            cancel,
        )
        .await
    }

    pub async fn place_semantic_images_on_canvas(
        &self,
        request: SemanticImageDrop,
        cancel: CancellationToken,
    ) -> Result<SemanticImageDropReceipt, AppError> {
        let SemanticImageDrop {
            canvas,
            position,
            sources,
            placement,
            category,
        } = request;
        if sources.is_empty() {
            return Err(app_error("app.asset_unsupported_type"));
        }
        match placement {
            SemanticImagePlacement::MediaNode => {
                self.import_images_as_media_nodes(canvas, position, sources, cancel)
                    .await
            }
            SemanticImagePlacement::Entity => {
                let view = self.open_semantic_canvas(&canvas).await?;
                let (entities, receipt) = self
                    .create_semantic_entities_from_images(sources, &category, cancel)
                    .await?;
                Ok(SemanticImageDropReceipt::new(
                    SemanticCanvasReceipt::new(
                        canvas,
                        receipt.snapshot_version(),
                        Vec::new(),
                        receipt.transaction().clone(),
                        view.revision().clone(),
                    ),
                    entities,
                ))
            }
        }
    }

    pub async fn import_media_as_media_nodes(
        &self,
        canvas: WorkspacePath,
        position: canvas::Point,
        sources: Vec<PathBuf>,
        cancel: CancellationToken,
    ) -> Result<SemanticImageDropReceipt, AppError> {
        self.import_media_files_as_media_nodes(canvas, position, sources, false, cancel)
            .await
    }

    async fn import_images_as_media_nodes(
        &self,
        canvas: WorkspacePath,
        position: canvas::Point,
        sources: Vec<PathBuf>,
        cancel: CancellationToken,
    ) -> Result<SemanticImageDropReceipt, AppError> {
        self.import_media_files_as_media_nodes(canvas, position, sources, true, cancel)
            .await
    }

    async fn import_media_files_as_media_nodes(
        &self,
        canvas: WorkspacePath,
        position: canvas::Point,
        sources: Vec<PathBuf>,
        images_only: bool,
        cancel: CancellationToken,
    ) -> Result<SemanticImageDropReceipt, AppError> {
        if sources.is_empty() {
            return Err(app_error("app.asset_unsupported_type"));
        }
        let handle = self.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            let mut prepared = Vec::with_capacity(sources.len());
            for source in sources {
                if cancel.is_cancelled() {
                    return Err(app_error("app.cancelled"));
                }
                let (_, kind) = crate::semantic::media_node_extension(&source)?;
                if images_only && kind != MediaNodeKind::Image {
                    return Err(app_error("agent.attachment_invalid"));
                }
                let bytes = read_media_node_source_bytes(&source, kind, &cancel).await?;
                let label = default_media_node_label(&source);
                prepared.push((source, kind, bytes, label));
            }
            let epoch = handle.project_epoch()?;
            let (_project_id, workspace, semantic) = handle.transaction_target(Some(&epoch))?;
            let lane = semantic.lane.lock().await;
            handle.validate_epoch(&semantic, Some(&epoch))?;
            let content = workspace.read(&canvas, &cancel).await?;
            let (canvas_bytes, revision) = content.into_parts();
            let document = CanvasDocument::parse(&canvas_bytes)?;
            let base_index = document.nodes().len();
            let mut patches = Vec::new();
            let mut mount_patches = Vec::new();
            let mut node_ids = Vec::new();
            for (offset, (source, kind, bytes, label)) in prepared.into_iter().enumerate() {
                let target =
                    unique_media_path(&workspace, &SemanticMediaImport::new(source), &cancel)
                        .await?;
                let content = MediaContent::new(target.as_str().to_owned())
                    .map_err(AppError::from)?
                    .with_kind(kind)
                    .with_label(label)
                    .map_err(AppError::from)?;
                let node_position = canvas::Point::new(
                    position.x() + MOUNT_ROW_STEP * offset as f64,
                    position.y(),
                )?;
                let node_id = NodeId::new();
                let node = CanvasNode::new(
                    node_id.clone(),
                    CanvasNodeData::Media(content),
                    node_position,
                );
                patches.push(ProjectPatch::write(target, bytes, None));
                mount_patches.push(ViewPatch::AddNode {
                    index: base_index + offset,
                    node,
                });
                node_ids.push(node_id);
            }
            let snapshot = semantic.snapshot();
            let scope = canvas_scope(&canvas).ok_or_else(|| app_error("app.invalid_path"))?;
            let (updated, _) = encode_canvas_patches(&document, &mount_patches, &snapshot, &scope)?;
            patches.push(ProjectPatch::write(
                canvas.clone(),
                updated,
                Some(revision.clone()),
            ));
            let receipt = handle
                .commit_locked(ProjectTransaction::new(epoch).with_patches(patches), cancel)
                .await?;
            let updated_revision = semantic.source_revision(&canvas).unwrap_or(revision);
            drop(lane);
            Ok(SemanticImageDropReceipt::new(
                SemanticCanvasReceipt::new(
                    canvas,
                    receipt.snapshot_version(),
                    node_ids,
                    receipt.transaction().clone(),
                    updated_revision,
                ),
                Vec::new(),
            ))
        })
        .await
    }

    pub async fn create_placeholder_media_node(
        &self,
        canvas: WorkspacePath,
        position: canvas::Point,
        kind: MediaNodeKind,
        label: Option<String>,
        cancel: CancellationToken,
    ) -> Result<SemanticCanvasReceipt, AppError> {
        let mut content = MediaContent::placeholder(kind);
        if let Some(label) = label {
            content = content.with_label(label).map_err(AppError::from)?;
        }
        let view = self.open_semantic_canvas(&canvas).await?;
        let index = view.document().nodes().len();
        let node = CanvasNode::new(NodeId::new(), CanvasNodeData::Media(content), position);
        self.apply_semantic_canvas_edit(
            SemanticCanvasEdit::new(canvas)
                .expected_revision(view.revision().clone())
                .with_patch(ViewPatch::AddNode { index, node }),
            cancel,
        )
        .await
    }

    pub async fn replace_media_node_file(
        &self,
        canvas: WorkspacePath,
        node_id: NodeId,
        source_path: PathBuf,
        expected_kind: Option<MediaNodeKind>,
        cancel: CancellationToken,
    ) -> Result<SemanticCanvasReceipt, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            if cancel.is_cancelled() {
                return Err(app_error("app.cancelled"));
            }
            let (_, kind) = crate::semantic::media_node_extension(&source_path)?;
            if expected_kind.is_some_and(|expected| expected != kind) {
                return Err(app_error("agent.attachment_invalid"));
            }
            let bytes = read_media_node_source_bytes(&source_path, kind, &cancel).await?;
            let default_label = default_media_node_label(&source_path);
            let epoch = handle.project_epoch()?;
            let (_project_id, workspace, semantic) = handle.transaction_target(Some(&epoch))?;
            let lane = semantic.lane.lock().await;
            handle.validate_epoch(&semantic, Some(&epoch))?;
            let content = workspace.read(&canvas, &cancel).await?;
            let (canvas_bytes, revision) = content.into_parts();
            let document = CanvasDocument::parse(&canvas_bytes)?;
            let node = document.node(&node_id).ok_or(CanvasError::NodeNotFound)?;
            let CanvasNodeData::Media(existing) = node.data() else {
                return Err(CanvasError::InvalidCommand.into());
            };
            let target =
                unique_media_path(&workspace, &SemanticMediaImport::new(source_path), &cancel)
                    .await?;
            let label = existing.label().map(str::to_owned).unwrap_or(default_label);
            let media = MediaContent::new(target.as_str().to_owned())
                .map_err(AppError::from)?
                .with_kind(kind)
                .with_label(label)
                .map_err(AppError::from)?;
            let media_patches = vec![ViewPatch::SetData {
                node: node_id.clone(),
                data: CanvasNodeData::Media(media),
            }];
            let snapshot = semantic.snapshot();
            let scope = canvas_scope(&canvas).ok_or_else(|| app_error("app.invalid_path"))?;
            let (updated, _) = encode_canvas_patches(&document, &media_patches, &snapshot, &scope)?;
            let patches = vec![
                ProjectPatch::write(target, bytes, None),
                ProjectPatch::write(canvas.clone(), updated, Some(revision.clone())),
            ];
            let receipt = handle
                .commit_locked(ProjectTransaction::new(epoch).with_patches(patches), cancel)
                .await?;
            let updated_revision = semantic.source_revision(&canvas).unwrap_or(revision);
            drop(lane);
            Ok(SemanticCanvasReceipt::new(
                canvas,
                receipt.snapshot_version(),
                vec![node_id],
                receipt.transaction().clone(),
                updated_revision,
            ))
        })
        .await
    }

    pub async fn rename_media_node_label(
        &self,
        canvas: WorkspacePath,
        node_id: NodeId,
        label: impl Into<String>,
        cancel: CancellationToken,
    ) -> Result<SemanticCanvasReceipt, AppError> {
        let label = label.into();
        let view = self.open_semantic_canvas(&canvas).await?;
        let node = view
            .document()
            .node(&node_id)
            .ok_or(CanvasError::NodeNotFound)?;
        let CanvasNodeData::Media(existing) = node.data() else {
            return Err(CanvasError::InvalidCommand.into());
        };
        let trimmed = label.trim();
        let media = if trimmed.is_empty() {
            existing.clone().without_label()
        } else {
            existing
                .clone()
                .with_label(trimmed.to_owned())
                .map_err(AppError::from)?
        };
        self.apply_semantic_canvas_edit(
            SemanticCanvasEdit::new(canvas)
                .expected_revision(view.revision().clone())
                .with_patch(ViewPatch::SetData {
                    node: node_id,
                    data: CanvasNodeData::Media(media),
                }),
            cancel,
        )
        .await
    }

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
            let bytes_len = bytes.len() as u64;
            let started = Instant::now();
            let document = parse_semantic_canvas(&bytes)?;
            logging::debug!(
                target: "canvas::perf",
                duration_ms = started.elapsed().as_secs_f64() * 1000.0,
                bytes = bytes_len,
                nodes = document.nodes().len() as u64,
                "canvas.perf_open_read"
            );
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
            let lane_started = Instant::now();
            let lane = semantic.lane.lock().await;
            let lane_wait_us = micros(lane_started.elapsed());
            handle.validate_epoch(&semantic, Some(&epoch))?;
            let SemanticCanvasEdit {
                path,
                expected,
                patches,
                rebase_layout_only,
            } = edit;
            let expected = expected.ok_or_else(|| app_error("app.stale_edit"))?;
            let snapshot = semantic.snapshot();
            let read_started = Instant::now();
            let content = workspace.read(&path, &cancel).await?;
            let read_us = micros(read_started.elapsed());
            let (bytes, revision) = content.into_parts();
            let scope = canvas_scope(&path).ok_or_else(|| app_error("app.invalid_path"))?;
            let rebased = revision != expected;
            let parse_started = Instant::now();
            let (document, patches, applied_nodes, skipped_nodes) = if rebased {
                if !rebase_layout_only || !patches.iter().all(is_layout_only_patch) {
                    return Err(app_error("project_model.revision_conflict"));
                }
                let document = parse_semantic_canvas(&bytes)?;
                let (patches, applied_nodes, skipped_nodes) =
                    rebase_layout_patches(&snapshot, &scope, &document, &patches);
                (document, patches, applied_nodes, skipped_nodes)
            } else {
                let document = parse_semantic_canvas(&bytes)?;
                let applied_nodes = canvas_patch_nodes(&patches);
                (document, patches, applied_nodes, Vec::new())
            };
            let parse_us = micros(parse_started.elapsed());
            validate_canvas_patches(&snapshot, &scope, &document, &patches)?;
            let patch_count = patches.len() as u64;
            let encode_started = Instant::now();
            let encoded = if patches.is_empty() {
                None
            } else {
                Some(encode_canvas_patches_with_document(
                    &document,
                    &patches,
                    &snapshot,
                    &scope,
                    rebased,
                )?)
            };
            let encode_us = micros(encode_started.elapsed());
            let (bytes, node_ids, latest_document) = match encoded {
                Some((bytes, node_ids, encoded_document)) => {
                    let latest_document = if rebased {
                        Some(Arc::new(encoded_document))
                    } else {
                        None
                    };
                    (Some(bytes), node_ids, latest_document)
                }
                None => {
                    let latest_document = if rebased {
                        Some(Arc::new(document))
                    } else {
                        None
                    };
                    (None, Vec::new(), latest_document)
                }
            };
            let bytes_len = bytes.as_ref().map_or(0, |bytes| bytes.len()) as u64;
            let wrote_canvas = bytes.is_some();
            let transaction = match bytes {
                Some(bytes) => ProjectTransaction::new(epoch).with_patch(ProjectPatch::write(
                    path.clone(),
                    bytes,
                    Some(revision.clone()),
                )),
                None => ProjectTransaction::new(epoch),
            };
            let write_started = Instant::now();
            let receipt = handle.commit_locked(transaction, cancel).await?;
            let write_us = micros(write_started.elapsed());
            let updated_revision = if wrote_canvas {
                semantic.source_revision(&path).unwrap_or(revision)
            } else {
                revision
            };
            let emit_started = Instant::now();
            {
                let mut state = handle.state();
                state.emit(crate::AppEvent::SemanticCanvasChanged {
                    path: path.clone(),
                    revision: updated_revision.clone(),
                    snapshot_version: receipt.snapshot_version(),
                });
            }
            let emit_us = micros(emit_started.elapsed());
            logging::debug!(
                target: "canvas::perf",
                lane_wait_us = lane_wait_us,
                read_us = read_us,
                parse_us = parse_us,
                encode_us = encode_us,
                write_us = write_us,
                emit_us = emit_us,
                bytes = bytes_len,
                patches = patch_count,
                "canvas.perf_save_detail"
            );
            drop(lane);
            Ok(SemanticCanvasReceipt {
                path,
                snapshot_version: receipt.snapshot_version(),
                node_ids,
                transaction: receipt.transaction().clone(),
                revision: updated_revision,
                applied_nodes,
                skipped_nodes,
                rebased,
                latest_document,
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
            handle
                .update_local_project_state(move |state| {
                    state.set_viewport(path.as_str(), viewport);
                    Ok(())
                })
                .await
        })
        .await
    }

    pub async fn video_seams(&self, node: NodeKey) -> Result<Vec<VideoSeam>, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            let (workspace, semantic) = handle.semantic_workspace()?;
            let snapshot = semantic.snapshot();
            let core = snapshot.core();
            let shots = film_ordered_shots(&workspace, core, node.scope()).await?;
            Ok(seams_of(core, &shots, node.id()))
        })
        .await
    }

    pub async fn video_edge_frame(
        &self,
        clip: WorkspacePath,
        edge: SeamEdge,
        cancel: CancellationToken,
    ) -> Result<SeamFrame, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            let (workspace, root) = handle.current_project()?;
            let digest = workspace.digest_file(&clip, &cancel).await?;
            let facts =
                probe_reference_video_facts(&handle, &root, &clip, digest.blake3(), &cancel)
                    .await?;
            let location = select_reference_video_frame(Some(edge.selector()), &facts)?;
            let bytes = extract_reference_video_frame(
                &handle,
                &root,
                &clip,
                digest.blake3(),
                location,
                &cancel,
            )
            .await?;
            Ok(SeamFrame {
                image: Arc::from(bytes),
                time: location.presentation_time(),
            })
        })
        .await
    }

    pub async fn video_edge_time(
        &self,
        clip: WorkspacePath,
        edge: SeamEdge,
        cancel: CancellationToken,
    ) -> Result<Duration, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            let (workspace, root) = handle.current_project()?;
            let digest = workspace.digest_file(&clip, &cancel).await?;
            let facts =
                probe_reference_video_facts(&handle, &root, &clip, digest.blake3(), &cancel)
                    .await?;
            select_reference_video_frame(Some(edge.selector()), &facts)
                .map(|location| location.presentation_time())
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
                    .core()
                    .row_in_scope(request.node.scope(), request.node.id().as_str())
                    .ok_or_else(|| app_error("project_model.ref.root_missing"))?;
                if row.category() != project_model::SymbolCategory::GenerationNode {
                    return Err(app_error("project_model.ref.selector_forbidden"));
                }
                if row.root() != request.node.id() || !row.members().is_empty() {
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
                let resolved =
                    resolve_binding_target(&snapshot, request.node.scope(), &target)?;
                ensure_role_matches_target(role, &resolved, target.selector())?;
                let bound = default_frame_binding(&file.inputs, role, &resolved, &target)
                    .filter(|bound| {
                        resolve_binding_target(&snapshot, request.node.scope(), bound).is_ok()
                    })
                    .map_or_else(|| request.target.clone(), |bound| bound.as_str().to_owned());
                file.inputs = updated_inputs(&file.inputs, role, &bound);
            }
            let mut patches = Vec::with_capacity(pending.len());
            for (path, file) in pending {
                patches.push(inputs_patch(path, file.revision, &file.source, &file.inputs)?);
            }
            let transaction = ProjectTransaction::new(epoch).with_patches(patches);
            let receipt = handle.commit_locked(transaction, cancel).await?;
            drop(lane);
            Ok(receipt)
        })
        .await
    }

    pub async fn create_video_keyframes(
        &self,
        video: NodeKey,
        keyframes: Vec<(SeamEdge, SemanticGenerationNodeRequest, canvas::Point)>,
        cancel: CancellationToken,
    ) -> Result<Vec<(NodeKey, Option<InputRole>)>, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            let epoch = keyframes
                .first()
                .map(|(_, request, _)| request.epoch().clone())
                .ok_or_else(|| app_error("app.semantic_transaction_invalid"))?;
            let schema = handle.semantic_node_schema_in_runtime(&video).await;
            let limits = schema
                .as_ref()
                .map(|schema| (schema.input_roles(), schema.exclusive_role_groups()));
            let (_project_id, workspace, semantic) = handle.transaction_target(Some(&epoch))?;
            let lane = semantic.lane.lock().await;
            handle.validate_epoch(&semantic, Some(&epoch))?;
            let snapshot = semantic.snapshot();
            let scope = video.scope();
            let row = snapshot
                .core()
                .row_in_scope(scope, video.id().as_str())
                .ok_or_else(|| app_error("project_model.ref.root_missing"))?;
            if row.generation_kind() != Some(GenerationKind::Video) || !row.members().is_empty() {
                return Err(app_error("project_model.ref.selector_forbidden"));
            }
            let canvas_path = canvas_path_for_id(
                canvas_id(scope).ok_or_else(|| app_error("app.invalid_path"))?,
            )?;
            let video_path = WorkspacePath::parse(row.file())?;
            let (video_bytes, video_revision) =
                workspace.read(&video_path, &cancel).await?.into_parts();
            let source = String::from_utf8(video_bytes)
                .map_err(|_| app_error("project_model.invalid_schema"))?;
            let parsed = project_model::parse_generation_node(&source, video_revision.as_str());
            let node = parsed
                .value()
                .ok_or_else(|| app_error("project_model.invalid_schema"))?;
            let references = keyframe_references(snapshot.core(), scope, node);
            let references = [references.looks, references.previous].concat();
            let mut bound = bound_media(snapshot.core(), scope, node)
                .iter()
                .map(SeamInput::role)
                .collect::<Vec<_>>();
            let mut inputs = node.inputs().to_vec();
            let mut occupied = occupied_ids(snapshot.core(), scope);
            let mut patches = Vec::new();
            let mut layouts = Vec::new();
            let mut created = Vec::new();
            for (edge, request, position) in keyframes {
                if request.kind() != GenerationKind::Image || request.name().trim().is_empty() {
                    return Err(app_error("app.semantic_transaction_invalid"));
                }
                let (id, patch) = still_card(
                    scope,
                    node.params().get("aspect-ratio"),
                    request.name(),
                    request.prompt(),
                    &references,
                    &occupied,
                )?;
                occupied.insert(id.clone());
                patches.push(patch);
                let role = keyframe_role(edge, &bound, limits);
                if let Some(role) = role {
                    if role == InputRole::FirstFrame {
                        inputs = with_replaced_frame_sequence(snapshot.core(), scope, inputs);
                    }
                    inputs = updated_inputs(&inputs, role, id.as_str());
                    bound.push(role);
                }
                layouts.push(ViewPatch::SetLayout {
                    layout: NodeLayout::new(NodeId::parse(id.as_str())?, position),
                });
                created.push((NodeKey::new(scope.clone(), id), role));
            }
            if created.iter().any(|(_, role)| role.is_some()) {
                patches.push(inputs_patch(video_path, video_revision, &source, &inputs)?);
            }
            let (canvas_bytes, canvas_revision) =
                workspace.read(&canvas_path, &cancel).await?.into_parts();
            let document = parse_semantic_canvas(&canvas_bytes)?;
            let (canvas_bytes, _) = encode_canvas_patches(&document, &layouts, &snapshot, scope)?;
            patches.push(ProjectPatch::write(
                canvas_path,
                canvas_bytes,
                Some(canvas_revision),
            ));
            let transaction = ProjectTransaction::new(epoch).with_patches(patches);
            handle.commit_locked(transaction, cancel).await?;
            drop(lane);
            Ok(created)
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
                    .core()
                    .row_in_scope(removal.node().scope(), removal.node().id().as_str())
                    .ok_or_else(|| app_error("project_model.ref.root_missing"))?;
                if row.category() != project_model::SymbolCategory::GenerationNode
                    || row.root() != removal.node().id()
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
                let Some(slot) = project_model::generation_inputs_slot(source, revision.as_str())
                else {
                    continue;
                };
                if !slot.present() {
                    continue;
                }
                let range = slot.range();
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
    pub async fn semantic_symbol_delete_impact(
        &self,
        symbol: &NodeKey,
    ) -> Result<SemanticSymbolDeleteImpact, AppError> {
        let handle = self.clone();
        let symbol = symbol.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            let (_workspace, semantic) = handle.semantic_workspace()?;
            let snapshot = semantic.snapshot();
            let row = snapshot
                .core()
                .row_in_scope(symbol.scope(), symbol.id().as_str())
                .ok_or_else(|| app_error("app.not_found"))?;
            ensure_deletable_symbol(row, symbol.id())?;
            let display_name = row.display_name().to_owned();
            let reference_count = semantic_reference_count(snapshot.core(), &symbol);
            Ok(SemanticSymbolDeleteImpact::new(
                symbol,
                display_name,
                reference_count,
            ))
        })
        .await
    }

    pub async fn delete_semantic_symbol_permanently(
        &self,
        epoch: ProjectEpoch,
        symbol: NodeKey,
        cancel: CancellationToken,
    ) -> Result<TransactionReceipt, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            if cancel.is_cancelled() {
                return Err(app_error("app.cancelled"));
            }
            let (_project_id, workspace, semantic) = handle.transaction_target(Some(&epoch))?;
            let lane = semantic.lane.lock().await;
            handle.validate_epoch(&semantic, Some(&epoch))?;
            let snapshot = semantic.snapshot();
            let row = snapshot
                .core()
                .row_in_scope(symbol.scope(), symbol.id().as_str())
                .ok_or_else(|| app_error("app.not_found"))?;
            ensure_deletable_symbol(row, symbol.id())?;
            let generation_node =
                row.category() == project_model::SymbolCategory::GenerationNode;
            let file_path = WorkspacePath::parse(row.file())?;
            let content = workspace.read(&file_path, &cancel).await?;
            let (_, revision) = content.into_parts();
            let mut patches = vec![ProjectPatch::delete(file_path, revision)];
            if generation_node {
                let result_path = result_path_for_key(&symbol)?;
                match workspace.read(&result_path, &cancel).await {
                    Ok(content) => {
                        let (_, result_revision) = content.into_parts();
                        patches.push(ProjectPatch::delete(result_path, result_revision));
                    }
                    Err(WorkspaceError::NotFound) => {}
                    Err(error) => return Err(error.into()),
                }
                if let Some(binding_revision) =
                    read_adoption_binding_revision(&workspace, &symbol, &cancel).await?
                {
                    patches.push(ProjectPatch::delete(
                        AdoptedNodeBinding::path_for_key(&symbol)?,
                        binding_revision,
                    ));
                }
                let card_id = NodeId::parse(symbol.id().as_str()).map_err(AppError::from)?;
                let canvases = scan_project_canvases(&workspace, &cancel).await?;
                for (canvas_path, canvas_revision, document) in canvases {
                    let Some(canvas_symbol_scope) = canvas_scope(&canvas_path) else {
                        continue;
                    };
                    if &canvas_symbol_scope != symbol.scope() {
                        continue;
                    }
                    if document.layout(&card_id).is_none() {
                        continue;
                    }
                    let removals = vec![ViewPatch::RemoveNode { node: card_id.clone() }];
                    let (bytes, _) = encode_canvas_patches(
                        &document,
                        &removals,
                        &snapshot,
                        &canvas_symbol_scope,
                    )?;
                    patches.push(ProjectPatch::write(
                        canvas_path,
                        bytes,
                        Some(canvas_revision),
                    ));
                }
            }
            let receipt = handle
                .commit_locked(ProjectTransaction::new(epoch).with_patches(patches), cancel)
                .await?;
            drop(lane);
            if generation_node
                && let Err(error) = handle
                    .detach_prompt_help_session_in_runtime(symbol.id())
                    .await
            {
                logging::warn!(
                    error.code = %error.code(),
                    "app.prompt_help_session_detach_failed"
                );
            }
            Ok(receipt)
        })
        .await
    }

    pub async fn delete_canvas_generation_node(
        &self,
        canvas: WorkspacePath,
        card_node_id: NodeId,
        cancel: CancellationToken,
    ) -> Result<TransactionReceipt, AppError> {
        self.delete_canvas_generation_nodes(canvas, vec![card_node_id], cancel)
            .await
    }

    pub async fn delete_canvas_generation_nodes(
        &self,
        canvas: WorkspacePath,
        card_node_ids: Vec<NodeId>,
        cancel: CancellationToken,
    ) -> Result<TransactionReceipt, AppError> {
        self.delete_canvas_cards(canvas, card_node_ids, Vec::new(), cancel)
            .await
    }

    pub async fn delete_canvas_cards(
        &self,
        canvas: WorkspacePath,
        generation_ids: Vec<NodeId>,
        freeform_ids: Vec<NodeId>,
        cancel: CancellationToken,
    ) -> Result<TransactionReceipt, AppError> {
        let mut card_node_ids = Vec::with_capacity(generation_ids.len());
        for id in generation_ids {
            if !card_node_ids.contains(&id) {
                card_node_ids.push(id);
            }
        }
        let mut freeform_ids_unique = Vec::with_capacity(freeform_ids.len());
        for id in freeform_ids {
            if !freeform_ids_unique.contains(&id) {
                freeform_ids_unique.push(id);
            }
        }
        if card_node_ids.is_empty() && freeform_ids_unique.is_empty() {
            return Err(app_error("app.semantic_transaction_invalid"));
        }
        let handle = self.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            if cancel.is_cancelled() {
                return Err(app_error("app.cancelled"));
            }
            let epoch = handle.project_epoch()?;
            let (_project_id, workspace, semantic) = handle.transaction_target(Some(&epoch))?;
            let lane = semantic.lane.lock().await;
            handle.validate_epoch(&semantic, Some(&epoch))?;
            let scope = canvas_scope(&canvas).ok_or_else(|| app_error("app.invalid_path"))?;
            let content = workspace.read(&canvas, &cancel).await?;
            let (bytes, revision) = content.into_parts();
            let document = parse_semantic_canvas(&bytes)?;
            let snapshot = semantic.snapshot();
            let mut paths: Vec<WorkspacePath> = Vec::new();
            let mut removals = Vec::new();
            let mut keys = Vec::new();
            for card_node_id in &card_node_ids {
                let symbol = SymbolId::parse(card_node_id.as_str())
                    .map_err(|_| app_error("app.not_found"))?;
                let row = snapshot
                    .core()
                    .row_in_scope(&scope, symbol.as_str())
                    .ok_or_else(|| app_error("app.not_found"))?;
                if row.category() != project_model::SymbolCategory::GenerationNode
                    || row.root() != &symbol
                    || !row.members().is_empty()
                {
                    return Err(app_error("project_model.ref.selector_forbidden"));
                }
                let key = NodeKey::new(scope.clone(), symbol);
                let node_path = WorkspacePath::parse(row.file())?;
                if !paths.contains(&node_path) {
                    paths.push(node_path);
                }
                let result_path = result_path_for_key(&key)?;
                if !paths.contains(&result_path) {
                    paths.push(result_path);
                }
                if document.layout(card_node_id).is_some() {
                    removals.push(ViewPatch::RemoveNode {
                        node: card_node_id.clone(),
                    });
                }
                keys.push(key);
            }
            for id in &freeform_ids_unique {
                if document.node(id).is_none() {
                    return Err(CanvasError::NodeNotFound.into());
                }
                removals.push(ViewPatch::RemoveNode { node: id.clone() });
            }
            let mut binding_deletions = Vec::new();
            for key in &keys {
                if let Some(binding_revision) =
                    read_adoption_binding_revision(&workspace, key, &cancel).await?
                {
                    binding_deletions.push((
                        AdoptedNodeBinding::path_for_key(key)?,
                        binding_revision,
                    ));
                }
            }
            let staging =
                stage_paths_trash(&workspace, &paths, TrashReason::Manual, &cancel).await?;
            let mut patches = staging.patches.clone();
            for (binding_path, binding_revision) in binding_deletions {
                patches.push(ProjectPatch::delete(binding_path, binding_revision));
            }
            if !removals.is_empty() {
                let (canvas_bytes, _) =
                    encode_canvas_patches(&document, &removals, &snapshot, &scope)?;
                patches.push(ProjectPatch::write(
                    canvas.clone(),
                    canvas_bytes,
                    Some(revision),
                ));
            }
            let transaction = ProjectTransaction::new(epoch).with_patches(patches);
            let receipt = match handle.commit_locked(transaction, cancel).await {
                Ok(receipt) => receipt,
                Err(error) => {
                    for id in &staging.created_trash_entries {
                        remove_trash_entry_directory(&workspace, id).await;
                    }
                    return Err(error);
                }
            };
            drop(lane);
            if !staging.trashed_files.is_empty() {
                handle.emit_trash_changed(&semantic);
            }
            for key in &keys {
                if let Err(error) = handle
                    .detach_prompt_help_session_in_runtime(key.id())
                    .await
                {
                    logging::warn!(
                        error.code = %error.code(),
                        "app.prompt_help_session_detach_failed"
                    );
                }
            }
            Ok(receipt)
        })
        .await
    }

    pub async fn delete_semantic_canvas(
        &self,
        canvas: WorkspacePath,
        cancel: CancellationToken,
    ) -> Result<TransactionReceipt, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            if cancel.is_cancelled() {
                return Err(app_error("app.cancelled"));
            }
            let epoch = handle.project_epoch()?;
            let (_project_id, workspace, semantic) = handle.transaction_target(Some(&epoch))?;
            let lane = semantic.lane.lock().await;
            handle.validate_epoch(&semantic, Some(&epoch))?;
            let scope = canvas_scope(&canvas).ok_or_else(|| app_error("app.invalid_path"))?;
            let canvas_id = canvas_id(&scope).cloned().ok_or_else(|| app_error("app.invalid_path"))?;
            let directory = WorkspacePath::parse(&format!("canvases/{canvas_id}"))?;
            let files = directory_files(&workspace, &directory, &cancel).await?;
            let staging = stage_paths_trash(&workspace, &files, TrashReason::Manual, &cancel).await?;
            let transaction = ProjectTransaction::new(epoch).with_patches(staging.patches.clone());
            let receipt = match handle.commit_locked(transaction, cancel).await {
                Ok(receipt) => receipt,
                Err(error) => {
                    for id in &staging.created_trash_entries {
                        remove_trash_entry_directory(&workspace, id).await;
                    }
                    return Err(error);
                }
            };
            drop(lane);
            if !staging.trashed_files.is_empty() {
                handle.emit_trash_changed(&semantic);
            }
            Ok(receipt)
        })
        .await
    }

    pub async fn duplicate_semantic_canvas(
        &self,
        canvas: &WorkspacePath,
        new_name: impl Into<String>,
        cancel: CancellationToken,
    ) -> Result<SemanticCanvasView, AppError> {
        let handle = self.clone();
        let canvas = canvas.clone();
        let new_name = new_name.into();
        self.on_runtime(async move {
            handle.state().available()?;
            if cancel.is_cancelled() {
                return Err(app_error("app.cancelled"));
            }
            let trimmed = new_name.trim().to_owned();
            if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
                return Err(app_error("project_model.invalid_schema"));
            }
            let epoch = handle.project_epoch()?;
            let (_project_id, workspace, semantic) =
                handle.transaction_target(Some(&epoch))?;
            let lane = semantic.lane.lock().await;
            handle.validate_epoch(&semantic, Some(&epoch))?;
            let source_scope =
                canvas_scope(&canvas).ok_or_else(|| app_error("app.invalid_path"))?;
            let source_dir = scope_directory(&source_scope)
                .ok_or_else(|| app_error("app.invalid_path"))?;
            let content = workspace.read(&canvas, &cancel).await?;
            let (bytes, _) = content.into_parts();
            let document = parse_semantic_canvas(&bytes)?;
            let canvases = scan_project_canvases(&workspace, &cancel).await?;
            let occupied = canvases
                .iter()
                .filter_map(|(_, _, document)| SymbolId::parse(document.id()).ok())
                .collect::<BTreeSet<_>>();
            let new_id = project_model::generate_id(&trimmed, "canvas", &occupied);
            let new_path = canvas_path_for_id(&new_id)?;
            match workspace.stat(&new_path).await {
                Ok(Some(_)) => return Err(app_error("app.conflict")),
                Ok(None) | Err(WorkspaceError::NotFound) => {}
                Err(error) => return Err(error.into()),
            }
            let nodes = document
                .nodes()
                .iter()
                .map(|node| (**node).clone())
                .collect::<Vec<_>>();
            let layouts = document
                .layouts()
                .iter()
                .map(|layout| (**layout).clone())
                .collect::<Vec<_>>();
            let copy = CanvasDocument::new(new_id.as_str().to_owned(), trimmed)?
                .with_aliases(document.aliases().to_vec())?
                .with_nodes(nodes)?
                .with_layout(layouts)?;
            let copy_bytes = copy.to_bytes()?;
            let files =
                directory_files(&workspace, &WorkspacePath::parse(&source_dir)?, &cancel).await?;
            let mut patches = vec![ProjectPatch::write(new_path.clone(), copy_bytes, None)];
            for file in files {
                if file == canvas {
                    continue;
                }
                let relative = file
                    .as_str()
                    .strip_prefix(&format!("{source_dir}/"))
                    .ok_or_else(|| app_error("project_model.invalid_schema"))?;
                let target = WorkspacePath::parse(&format!("canvases/{new_id}/{relative}"))?;
                let content = workspace.read(&file, &cancel).await?;
                let (bytes, _) = content.into_parts();
                patches.push(ProjectPatch::write(target, bytes, None));
            }
            let transaction = ProjectTransaction::new(epoch).with_patches(patches);
            handle
                .commit_locked(transaction, cancel.clone())
                .await?;
            drop(lane);
            handle.open_semantic_canvas(&new_path).await
        })
        .await
    }

    pub async fn copy_semantic_canvas_nodes(
        &self,
        path: &WorkspacePath,
        selection: &[NodeId],
    ) -> Result<SemanticCanvasCopyReceipt, AppError> {
        let handle = self.clone();
        let path = path.clone();
        let selection = selection.to_vec();
        self.on_runtime(async move {
            handle.state().available()?;
            let (_project_id, workspace, semantic) = handle.transaction_target(None)?;
            let cancel = CancellationToken::new();
            let content = workspace.read(&path, &cancel).await?;
            let (bytes, _) = content.into_parts();
            let document = parse_semantic_canvas(&bytes)?;
            let source_scope =
                canvas_scope(&path).ok_or_else(|| app_error("app.invalid_path"))?;
            let project = semantic.epoch().project().as_str().to_owned();
            let clipboard = canvas::CanvasClipboard::copy(&document, &selection, &project)?;
            let source_directory = {
                let state = handle.state();
                state.project()?.root.path().to_path_buf()
            };
            let port = handle
                .0
                .ports
                .clipboard()
                .cloned()
                .ok_or_else(|| app_error("app.port_unavailable"))?;
            let _clipboard_guard = handle.0.clipboard_lock.lock().await;
            let token = format!("openflow:paste-node:{}", uuid::Uuid::new_v4());
            port.write_text(token.clone()).await?;
            *handle
                .0
                .clipboard
                .lock()
                .unwrap_or_else(|error| error.into_inner()) =
                Some(crate::runtime::ClipboardEntry {
                    token: token.clone(),
                    source_project: project,
                    source_directory,
                    source_scope,
                    clipboard,
                });
            Ok(SemanticCanvasCopyReceipt { token })
        })
        .await
    }

    pub async fn paste_semantic_canvas_nodes(
        &self,
        request: SemanticCanvasPaste,
        cancel: CancellationToken,
    ) -> Result<SemanticCanvasReceipt, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            let (_project_id, workspace, semantic) = handle.transaction_target(None)?;
            let epoch = semantic.epoch().clone();
            let entry = {
                let clipboard = handle
                    .0
                    .clipboard
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                let Some(entry) = clipboard.as_ref() else {
                    return Err(app_error("app.clipboard_expired"));
                };
                if entry.token != request.token {
                    return Err(app_error("app.clipboard_expired"));
                }
                (
                    entry.source_project.clone(),
                    entry.source_directory.clone(),
                    entry.source_scope.clone(),
                    entry.clipboard.clone(),
                )
            };
            let (source_project, source_directory, source_scope, clipboard) = entry;
            let content = workspace.read(&request.canvas, &cancel).await?;
            let (bytes, revision) = content.into_parts();
            if revision != request.expected {
                return Err(app_error("project_model.revision_conflict"));
            }
            let document = parse_semantic_canvas(&bytes)?;
            let project = epoch.project().as_str().to_owned();
            let target_scope =
                canvas_scope(&request.canvas).ok_or_else(|| app_error("app.invalid_path"))?;
            let snapshot = semantic.snapshot();
            let (writes, patches) = if source_project == project {
                let (layout_ids, writes) = clone_generation_layouts(
                    &workspace,
                    &snapshot,
                    &clipboard,
                    &source_scope,
                    &target_scope,
                    &cancel,
                )
                .await?;
                let patches = canvas::paste_canvas_nodes_with_layouts(
                    &document,
                    &clipboard,
                    request.position,
                    &project,
                    &layout_ids,
                )?;
                (writes, patches)
            } else {
                if clipboard.contains_generation_nodes() {
                    return Err(app_error("app.clipboard_project_mismatch"));
                }
                let mut writes = Vec::new();
                let mut nodes = Vec::new();
                let source_root = workspace::WorkspaceRoot::open(&source_directory).await?;
                let source_workspace = Workspace::new(source_root);
                for node in clipboard.nodes() {
                    let data = match node.data() {
                        CanvasNodeData::Note(_) => node.data().clone(),
                        CanvasNodeData::Media(media) if media.is_empty() => {
                            let mut media_content = MediaContent::placeholder(media.inferred_kind());
                            if let Some(label) = media.label() {
                                media_content = media_content
                                    .with_label(label.to_owned())
                                    .map_err(AppError::from)?;
                            }
                            CanvasNodeData::Media(media_content)
                        }
                        CanvasNodeData::Media(media) => {
                            if !media.src().starts_with("media/") {
                                return Err(app_error("app.clipboard_project_mismatch"));
                            }
                            let source_path = WorkspacePath::parse(media.src())?;
                            let content = source_workspace
                                .read_limited(&source_path, MAX_COPY_MEDIA_BYTES, &cancel)
                                .await?;
                            let target =
                                unique_media_target(&workspace, media.src(), &cancel).await?;
                            writes.push(ProjectPatch::write(
                                target.clone(),
                                content.into_parts().0,
                                None,
                            ));
                            let mut media_content = MediaContent::new(target.as_str().to_owned())
                                .map_err(AppError::from)?;
                            if let Some(kind) = media.kind() {
                                media_content = media_content.with_kind(kind);
                            }
                            if let Some(label) = media.label() {
                                media_content = media_content
                                    .with_label(label.to_owned())
                                    .map_err(AppError::from)?;
                            }
                            CanvasNodeData::Media(media_content)
                        }
                        _ => return Err(app_error("app.clipboard_project_mismatch")),
                    };
                    let mut copy = CanvasNode::new(node.id().clone(), data, node.position());
                    if let Some(size) = node.size() {
                        copy = copy.with_size(size);
                    }
                    nodes.push(copy);
                }
                let rebased = canvas::CanvasClipboard::with_project_nodes(&project, nodes)?;
                let patches = canvas::paste_canvas_nodes(
                    &document,
                    &rebased,
                    request.position,
                    &project,
                )?;
                (writes, patches)
            };
            let mut node_ids = Vec::new();
            for patch in &patches {
                match patch {
                    ViewPatch::AddNode { node, .. } => node_ids.push(node.id().clone()),
                    ViewPatch::SetLayout { layout } => node_ids.push(layout.id().clone()),
                    ViewPatch::RemoveNode { .. }
                    | ViewPatch::MoveNode { .. }
                    | ViewPatch::ResizeNode { .. }
                    | ViewPatch::ClearSize { .. }
                    | ViewPatch::SetData { .. }
                    | ViewPatch::BringNodesToFront { .. } => {}
                    _ => {}
                }
            }
            let (canvas_bytes, _) =
                encode_canvas_patches(&document, &patches, &snapshot, &target_scope)?;
            let transaction = ProjectTransaction::new(epoch.clone())
                .with_patches(writes)
                .with_patch(ProjectPatch::write(
                    request.canvas.clone(),
                    canvas_bytes,
                    Some(revision),
                ));
            let receipt = handle.commit_project_edit(transaction, cancel).await?;
            let updated_revision = semantic
                .source_revision(&request.canvas)
                .unwrap_or_else(|| FileRevision::from_bytes(b""));
            {
                let mut state = handle.state();
                state.emit(crate::AppEvent::SemanticCanvasChanged {
                    path: request.canvas.clone(),
                    revision: updated_revision.clone(),
                    snapshot_version: receipt.snapshot_version(),
                });
            }
            Ok(SemanticCanvasReceipt {
                path: request.canvas,
                snapshot_version: receipt.snapshot_version(),
                applied_nodes: node_ids.clone(),
                node_ids,
                transaction: receipt.transaction().clone(),
                revision: updated_revision,
                skipped_nodes: Vec::new(),
                rebased: false,
                latest_document: None,
            })
        })
        .await
    }

    pub async fn move_semantic_scratch_node_to_canvas(
        &self,
        request: SemanticScratchMove,
        cancel: CancellationToken,
    ) -> Result<crate::SemanticGenerationNodeReceipt, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            if cancel.is_cancelled() {
                return Err(app_error("app.cancelled"));
            }
            let SymbolScope::Scratch(session) = request.node.scope().clone() else {
                return Err(app_error("app.invalid_path"));
            };
            let target_scope =
                canvas_scope(&request.canvas).ok_or_else(|| app_error("app.invalid_path"))?;
            let (_, workspace, semantic) = handle.transaction_target(Some(request.epoch()))?;
            let lane = semantic.lane.lock().await;
            handle.validate_epoch(&semantic, Some(request.epoch()))?;
            let snapshot = semantic.snapshot();
            let row = snapshot
                .core()
                .row_in_scope(request.node.scope(), request.node.id().as_str())
                .ok_or_else(|| app_error("app.not_found"))?;
            if row.category() != project_model::SymbolCategory::GenerationNode {
                return Err(app_error("app.not_found"));
            }
            let Some(kind) = row.generation_kind() else {
                return Err(app_error("app.not_found"));
            };
            let old_path = WorkspacePath::parse(row.file())?;
            let node_content = workspace.read(&old_path, &cancel).await?;
            let (node_bytes, node_revision) = node_content.into_parts();
            let node_text = String::from_utf8(node_bytes)
                .map_err(|_| app_error("project_model.invalid_schema"))?;
            let parsed = project_model::parse_generation_node(&node_text, node_revision.as_str());
            let Some(generation) = parsed.value() else {
                return Err(app_error("project_model.invalid_schema"));
            };
            let new_id = project_model::generate_scoped_id(
                row.display_name(),
                crate::semantic::generation_kind_prefix(kind),
                &target_scope,
                snapshot.core(),
            );
            let new_path = node_path_in(&target_scope, &new_id)?;
            let mut moved = project_model::GenerationNode::new(
                new_id.clone(),
                generation.kind(),
                generation.name(),
                generation.params().clone(),
                generation.prompt(),
            )
            .with_aliases(generation.aliases().to_vec())
            .with_locked(generation.locked())
            .with_prompt_metadata(generation.prompt_metadata().clone());
            for input in generation.inputs() {
                moved = moved.with_input(input.clone());
            }
            for marker in generation.markers() {
                moved = moved.with_marker(marker.clone());
            }
            let moved_xml = moved.to_xml();
            let moved_revision = FileRevision::from_bytes(moved_xml.as_bytes());
            let mut patches = vec![
                ProjectPatch::write(new_path.clone(), moved_xml.into_bytes(), None),
                ProjectPatch::delete(old_path, node_revision),
            ];
            let old_result_json = result_path_for_key(&request.node)?;
            match workspace.read(&old_result_json, &cancel).await {
                Ok(content) => {
                    let (bytes, revision) = content.into_parts();
                    let moved_record =
                        crate::media_generation::moved_output_record_bytes(&bytes, new_id.as_str())?;
                    let new_result_json = result_path_in(&target_scope, &new_id)?;
                    patches.push(ProjectPatch::write(new_result_json, moved_record, None));
                    patches.push(ProjectPatch::delete(old_result_json, revision));
                }
                Err(WorkspaceError::NotFound) => {}
                Err(error) => return Err(error.into()),
            }
            let canvas_content = workspace.read(&request.canvas, &cancel).await?;
            let (canvas_bytes, canvas_revision) = canvas_content.into_parts();
            let document = parse_semantic_canvas(&canvas_bytes)?;
            let card_id = NodeId::parse(new_id.as_str()).map_err(AppError::from)?;
            let layout = NodeLayout::new(card_id.clone(), request.position);
            let (canvas_bytes, _) = encode_canvas_patches(
                &document,
                &[ViewPatch::SetLayout { layout }],
                &snapshot,
                &target_scope,
            )?;
            patches.push(ProjectPatch::write(
                request.canvas.clone(),
                canvas_bytes,
                Some(canvas_revision.clone()),
            ));
            let transaction = ProjectTransaction::new(request.epoch().clone()).with_patches(patches);
            let receipt = handle.commit_locked(transaction, cancel.clone()).await?;
            let updated_revision = semantic
                .source_revision(&request.canvas)
                .unwrap_or(canvas_revision);
            {
                let mut state = handle.state();
                state.emit(crate::AppEvent::SemanticCanvasChanged {
                    path: request.canvas.clone(),
                    revision: updated_revision.clone(),
                    snapshot_version: receipt.snapshot_version(),
                });
            }
            let old_key = request.node.clone();
            let new_key = NodeKey::new(target_scope, new_id);
            drop(lane);
            if let Err(error) = crate::media_generation::rekey_generation_ownership(
                &workspace,
                &handle.0.media,
                request.epoch().project(),
                &old_key,
                &new_key,
                &cancel,
            )
            .await
            {
                logging::warn!(
                    error.code = %error.code(),
                    "app.scratch_move_rekey_failed"
                );
            }
            crate::scratch::remove_empty_session_directories(&workspace, &session, &cancel).await;
            let canvas_receipt = SemanticCanvasReceipt::new(
                request.canvas,
                receipt.snapshot_version(),
                vec![card_id],
                receipt.transaction().clone(),
                updated_revision,
            );
            Ok(crate::SemanticGenerationNodeReceipt::new(
                new_key,
                new_path,
                moved_revision,
                receipt,
                Some(canvas_receipt),
            ))
        })
        .await
    }
}

async fn directory_files(
    workspace: &Workspace,
    directory: &WorkspacePath,
    cancel: &CancellationToken,
) -> Result<Vec<WorkspacePath>, AppError> {
    let mut files = Vec::new();
    let mut queue = vec![directory.clone()];
    while let Some(current) = queue.pop() {
        if cancel.is_cancelled() {
            return Err(app_error("app.cancelled"));
        }
        let entries = match workspace.list(&current).await {
            Ok(entries) => entries,
            Err(WorkspaceError::NotFound) => continue,
            Err(error) => return Err(error.into()),
        };
        for entry in entries {
            match entry.entry_type() {
                EntryType::Directory => queue.push(entry.path().clone()),
                EntryType::File => files.push(entry.path().clone()),
                _ => {}
            }
        }
    }
    files.sort_by(|left, right| left.as_str().cmp(right.as_str()));
    Ok(files)
}

async fn clone_generation_layouts(
    workspace: &Workspace,
    snapshot: &crate::SemanticSnapshot,
    clipboard: &canvas::CanvasClipboard,
    source_scope: &project_model::SymbolScope,
    target_scope: &project_model::SymbolScope,
    cancel: &CancellationToken,
) -> Result<(std::collections::HashMap<NodeId, NodeId>, Vec<ProjectPatch>), AppError> {
    if clipboard.layouts().is_empty() {
        return Ok((std::collections::HashMap::new(), Vec::new()));
    }
    let mut occupied = BTreeSet::new();
    for scope in [SymbolScope::Global, target_scope.clone()] {
        for row in snapshot.core().rows_in_scope(&scope) {
            if row.members().is_empty() {
                occupied.insert(row.root().clone());
            }
        }
    }
    let mut writes = Vec::new();
    let mut layout_ids = std::collections::HashMap::new();
    for layout in clipboard.layouts() {
        let symbol = SymbolId::parse(layout.id().as_str())
            .map_err(|_| app_error("project_model.ref.root_missing"))?;
        let row = snapshot
            .core()
            .row_in_scope(source_scope, symbol.as_str())
            .ok_or_else(|| app_error("project_model.ref.root_missing"))?;
        if row.category() != project_model::SymbolCategory::GenerationNode
            || row.root() != &symbol
            || !row.members().is_empty()
        {
            return Err(app_error("app.semantic_transaction_invalid"));
        }
        let Some(kind) = row.generation_kind() else {
            return Err(app_error("app.semantic_transaction_invalid"));
        };
        let new_id = project_model::generate_id(
            row.display_name(),
            crate::semantic::generation_kind_prefix(kind),
            &occupied,
        );
        occupied.insert(new_id.clone());
        let source_path = WorkspacePath::parse(row.file())?;
        let content = workspace.read(&source_path, cancel).await?;
        let (bytes, revision) = content.into_parts();
        let text =
            String::from_utf8(bytes).map_err(|_| app_error("project_model.invalid_schema"))?;
        let parsed = project_model::parse_generation_node(&text, revision.as_str());
        let generation = parsed
            .value()
            .ok_or_else(|| app_error("project_model.invalid_schema"))?;
        let mut cloned = project_model::GenerationNode::new(
            new_id.clone(),
            generation.kind(),
            generation.name(),
            generation.params().clone(),
            generation.prompt(),
        )
        .with_aliases(generation.aliases().to_vec())
        .with_locked(generation.locked())
        .with_prompt_metadata(generation.prompt_metadata().clone());
        for input in generation.inputs() {
            cloned = cloned.with_input(input.clone());
        }
        for marker in generation.markers() {
            cloned = cloned.with_marker(marker.clone());
        }
        let path = node_path_in(target_scope, &new_id)?;
        writes.push(ProjectPatch::write(
            path,
            cloned.to_xml().into_bytes(),
            None,
        ));
        let card_id = NodeId::parse(new_id.as_str()).map_err(AppError::from)?;
        layout_ids.insert(layout.id().clone(), card_id);
    }
    Ok((layout_ids, writes))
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
    'scan: while let Some(directory) = queue.pop() {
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
                break 'scan;
            }
            if entry.entry_type() == EntryType::Directory {
                queue.push(entry.path().clone());
                continue;
            }
            if canvas_scope(entry.path()).is_none() {
                continue;
            }
            let Ok(content) = workspace
                .read_limited(entry.path(), MAX_CANVAS_BYTES, cancel)
                .await
            else {
                continue;
            };
            let (bytes, _) = content.into_parts();
            if crate::project_checks::is_legacy_canvas_bytes(&bytes) {
                continue;
            }
            if let Ok(document) = CanvasDocument::parse(&bytes) {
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
            if let Ok(content) = workspace
                .read_limited(&path, MAX_CANVAS_BYTES, cancel)
                .await
            {
                let (bytes, _) = content.into_parts();
                if crate::project_checks::is_legacy_canvas_bytes(&bytes) {
                    return Err(app_error("project_model.legacy_project"));
                }
            }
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

async fn scan_project_canvases(
    workspace: &Workspace,
    cancel: &CancellationToken,
) -> Result<Vec<(WorkspacePath, FileRevision, CanvasDocument)>, AppError> {
    let mut canvases = Vec::new();
    let mut queue = vec![WorkspacePath::parse("canvases")?];
    let mut inspected = 0usize;
    'scan: while let Some(directory) = queue.pop() {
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
                break 'scan;
            }
            if entry.entry_type() == EntryType::Directory {
                queue.push(entry.path().clone());
                continue;
            }
            if canvas_scope(entry.path()).is_none() {
                continue;
            }
            if cancel.is_cancelled() {
                return Err(app_error("app.cancelled"));
            }
            let Ok(content) = workspace
                .read_limited(entry.path(), MAX_CANVAS_BYTES, cancel)
                .await
            else {
                continue;
            };
            let (bytes, revision) = content.into_parts();
            if crate::project_checks::is_legacy_canvas_bytes(&bytes) {
                continue;
            }
            if let Ok(document) = CanvasDocument::parse(&bytes) {
                canvases.push((entry.path().clone(), revision, document));
            }
        }
    }
    canvases.sort_by(|left, right| left.0.as_str().cmp(right.0.as_str()));
    Ok(canvases)
}

pub(crate) fn parse_semantic_canvas(bytes: &[u8]) -> Result<CanvasDocument, AppError> {
    match CanvasDocument::parse(bytes) {
        Ok(document) => Ok(document),
        Err(error) => {
            if crate::project_checks::is_legacy_canvas_bytes(bytes) {
                Err(app_error("project_model.legacy_project"))
            } else {
                Err(error.into())
            }
        }
    }
}

pub fn auto_place_canvas_cards(
    existing: &[(canvas::Point, Option<canvas::Size>)],
    missing: &[NodeId],
) -> Vec<(NodeId, canvas::Point)> {
    const COLUMNS: usize = 3;
    const GAP: f64 = 160.0;
    const CELL_WIDTH: f64 = 360.0;
    const CELL_HEIGHT: f64 = 240.0;
    const CARD_WIDTH: f64 = 320.0;
    let mut ids: Vec<&NodeId> = missing.iter().collect();
    ids.sort_by(|left, right| left.as_str().cmp(right.as_str()));
    ids.dedup();
    let mut max_right: Option<f64> = None;
    let mut min_y: Option<f64> = None;
    for (position, size) in existing {
        let width = size.map_or(CARD_WIDTH, |size| size.width());
        let right = position.x() + width;
        max_right = Some(max_right.map_or(right, |current| current.max(right)));
        min_y = Some(min_y.map_or(position.y(), |current| current.min(position.y())));
    }
    let (start_x, start_y) = match (max_right, min_y) {
        (Some(right), Some(y)) => (right + GAP, y),
        _ => (0.0, 0.0),
    };
    let mut placed = Vec::with_capacity(ids.len());
    for (index, id) in ids.into_iter().enumerate() {
        let column = index % COLUMNS;
        let row = index / COLUMNS;
        let x = start_x + column as f64 * CELL_WIDTH;
        let y = start_y + row as f64 * CELL_HEIGHT;
        if let Ok(position) = canvas::Point::new(x, y) {
            placed.push((id.clone(), position));
        }
    }
    placed
}

pub(crate) fn generation_card_positions(
    document: &CanvasDocument,
    ids: impl IntoIterator<Item = NodeId>,
) -> Vec<(NodeId, canvas::Point)> {
    let mut existing: Vec<(canvas::Point, Option<canvas::Size>)> = document
        .nodes()
        .iter()
        .map(|node| (node.position(), node.size()))
        .collect();
    let mut missing = Vec::new();
    let mut positions = Vec::new();
    for id in ids {
        if let Some(layout) = document.layout(&id) {
            existing.push((layout.position(), layout.size()));
            positions.push((id, layout.position()));
        } else {
            missing.push(id);
        }
    }
    positions.extend(auto_place_canvas_cards(&existing, &missing));
    positions
}

pub(crate) async fn film_ordered_shots<'a>(
    workspace: &Workspace,
    core: &'a project_model::SemanticSnapshot,
    scope: &SymbolScope,
) -> Result<Vec<&'a SymbolRow>, AppError> {
    let Some(canvas) = canvas_id(scope) else {
        return Ok(Vec::new());
    };
    let rows = core
        .rows_in_scope(scope)
        .filter(|row| {
            row.category() == project_model::SymbolCategory::GenerationNode
                && row.members().is_empty()
        })
        .collect::<Vec<_>>();
    let content = workspace
        .read_limited(
            &canvas_path_for_id(canvas)?,
            MAX_CANVAS_BYTES,
            &CancellationToken::new(),
        )
        .await?;
    let (bytes, _) = content.into_parts();
    let document = parse_semantic_canvas(&bytes)?;
    let ids = rows
        .iter()
        .filter_map(|row| NodeId::parse(row.root().as_str()).ok());
    let positions = generation_card_positions(&document, ids);
    let (shots, cards): (Vec<_>, Vec<_>) = positions
        .iter()
        .filter_map(|(id, position)| {
            let row = rows.iter().copied().find(|row| {
                row.root().as_str() == id.as_str()
                    && row.generation_kind() == Some(GenerationKind::Video)
            })?;
            let size = document.layout(id).and_then(NodeLayout::size);
            Some((row, FilmShot::new(row.root().clone(), *position, size)))
        })
        .unzip();
    let mut edges = Vec::new();
    for shot in &shots {
        let target = Target::symbol(shot.root().clone(), Vec::new());
        for usage in core.references_in(scope, &target) {
            if usage.role() == Some("sequence")
                && let Some(next) = shots.iter().find(|next| next.file() == usage.path())
            {
                edges.push((shot.root().clone(), next.root().clone()));
            }
        }
    }
    Ok(film_order(cards, &edges)
        .iter()
        .filter_map(|symbol| shots.iter().copied().find(|shot| shot.root() == symbol))
        .collect())
}

fn first_frame_source<'a>(
    core: &project_model::SemanticSnapshot,
    shots: &[&'a SymbolRow],
    incoming: &SymbolRow,
) -> Option<(&'a SymbolRow, Target)> {
    let parsed =
        project_model::parse_generation_node(core.text(incoming.file())?, incoming.revision());
    parsed
        .value()?
        .inputs()
        .iter()
        .filter(|binding| {
            project_model::InputRole::parse(binding.role())
                == Some(project_model::InputRole::FirstFrame)
        })
        .find_map(|binding| {
            let target = Target::parse(binding.target()).ok()?;
            let source = shots
                .iter()
                .copied()
                .find(|shot| Some(shot.root()) == target.root() && shot.root() != incoming.root())?;
            Some((source, target))
        })
}

fn seams_of(
    core: &project_model::SemanticSnapshot,
    shots: &[&SymbolRow],
    node: &SymbolId,
) -> Vec<VideoSeam> {
    let mut previous = None;
    let mut seams = Vec::new();
    for incoming in shots.iter().copied() {
        let linked = first_frame_source(core, shots, incoming);
        let film = previous.replace(incoming).filter(|shot: &&SymbolRow| {
            linked.as_ref().is_none_or(|(source, _)| source.root() != shot.root())
        });
        let linked = linked.map(|(source, target)| {
            let join = if target.selector() == Some(project_model::SelectorValue::Last) {
                SeamJoin::Continue
            } else {
                SeamJoin::Cut
            };
            (source, join)
        });
        for (outgoing, join) in linked
            .into_iter()
            .chain(film.map(|shot| (shot, SeamJoin::Cut)))
        {
            if outgoing.root() == node || incoming.root() == node {
                seams.push(VideoSeam {
                    outgoing: SeamShot::from_row(core, outgoing),
                    incoming: SeamShot::from_row(core, incoming),
                    join,
                });
            }
        }
    }
    seams
}

pub(crate) fn is_generation_node_row(
    snapshot: &SemanticSnapshot,
    scope: &project_model::SymbolScope,
    id: &NodeId,
) -> bool {
    let Ok(symbol) = SymbolId::parse(id.as_str()) else {
        return false;
    };
    snapshot
        .core()
        .row_in_scope(scope, symbol.as_str())
        .is_some_and(|row| {
            row.category() == project_model::SymbolCategory::GenerationNode
                && row.root() == &symbol
                && row.members().is_empty()
        })
}

fn append_unique_node(nodes: &mut Vec<NodeId>, node: NodeId) {
    if !nodes.contains(&node) {
        nodes.push(node);
    }
}

fn is_layout_only_patch(patch: &ViewPatch) -> bool {
    matches!(
        patch,
        ViewPatch::MoveNode { .. }
            | ViewPatch::ResizeNode { .. }
            | ViewPatch::ClearSize { .. }
            | ViewPatch::BringNodesToFront { .. }
            | ViewPatch::SetLayout { .. }
    )
}

fn canvas_patch_nodes(patches: &[ViewPatch]) -> Vec<NodeId> {
    let mut nodes = Vec::new();
    for patch in patches {
        match patch {
            ViewPatch::AddNode { node, .. } => append_unique_node(&mut nodes, node.id().clone()),
            ViewPatch::RemoveNode { node }
            | ViewPatch::MoveNode { node, .. }
            | ViewPatch::ResizeNode { node, .. }
            | ViewPatch::ClearSize { node }
            | ViewPatch::SetData { node, .. } => append_unique_node(&mut nodes, node.clone()),
            ViewPatch::BringNodesToFront { nodes: raised } => {
                for node in raised {
                    append_unique_node(&mut nodes, node.clone());
                }
            }
            ViewPatch::SetLayout { layout } => {
                append_unique_node(&mut nodes, layout.id().clone());
            }
            _ => {}
        }
    }
    nodes
}

fn rebase_layout_patches(
    snapshot: &SemanticSnapshot,
    scope: &project_model::SymbolScope,
    document: &CanvasDocument,
    patches: &[ViewPatch],
) -> (Vec<ViewPatch>, Vec<NodeId>, Vec<NodeId>) {
    let mut applied_patches = Vec::new();
    let mut applied_nodes = Vec::new();
    let mut skipped_nodes = Vec::new();
    let exists = |node: &NodeId| document.node(node).is_some() || document.layout(node).is_some();
    for patch in patches {
        match patch {
            ViewPatch::MoveNode { node, .. } => {
                if exists(node) || is_generation_node_row(snapshot, scope, node) {
                    append_unique_node(&mut applied_nodes, node.clone());
                    applied_patches.push(patch.clone());
                } else {
                    append_unique_node(&mut skipped_nodes, node.clone());
                }
            }
            ViewPatch::ResizeNode { node, .. } | ViewPatch::ClearSize { node } => {
                if exists(node) {
                    append_unique_node(&mut applied_nodes, node.clone());
                    applied_patches.push(patch.clone());
                } else {
                    append_unique_node(&mut skipped_nodes, node.clone());
                }
            }
            ViewPatch::BringNodesToFront { nodes } => {
                let mut present = Vec::with_capacity(nodes.len());
                for node in nodes {
                    if exists(node) {
                        append_unique_node(&mut applied_nodes, node.clone());
                        append_unique_node(&mut present, node.clone());
                    } else {
                        append_unique_node(&mut skipped_nodes, node.clone());
                    }
                }
                if !present.is_empty() {
                    applied_patches.push(ViewPatch::BringNodesToFront { nodes: present });
                }
            }
            ViewPatch::SetLayout { layout } => {
                let node = layout.id();
                let valid = document.node(node).is_none()
                    && (document.layout(node).is_some()
                        || is_generation_node_row(snapshot, scope, node));
                if valid {
                    append_unique_node(&mut applied_nodes, node.clone());
                    applied_patches.push(patch.clone());
                } else {
                    append_unique_node(&mut skipped_nodes, node.clone());
                }
            }
            ViewPatch::AddNode { .. } | ViewPatch::RemoveNode { .. } | ViewPatch::SetData { .. } => {}
            _ => {}
        }
    }
    (applied_patches, applied_nodes, skipped_nodes)
}

fn patch_touches_layout(patch: &ViewPatch, id: &NodeId) -> bool {
    match patch {
        ViewPatch::SetLayout { layout } => layout.id() == id,
        ViewPatch::MoveNode { node, .. }
        | ViewPatch::ResizeNode { node, .. }
        | ViewPatch::ClearSize { node, .. } => node == id,
        ViewPatch::AddNode { .. }
        | ViewPatch::RemoveNode { .. }
        | ViewPatch::SetData { .. }
        | ViewPatch::BringNodesToFront { .. } => false,
        _ => false,
    }
}

pub(crate) fn encode_canvas_patches(
    document: &CanvasDocument,
    patches: &[ViewPatch],
    snapshot: &SemanticSnapshot,
    scope: &project_model::SymbolScope,
) -> Result<(Vec<u8>, Vec<NodeId>), AppError> {
    let (bytes, node_ids, _) =
        encode_canvas_patches_with_document(document, patches, snapshot, scope, false)?;
    Ok((bytes, node_ids))
}

pub(crate) fn encode_canvas_patches_with_document(
    document: &CanvasDocument,
    patches: &[ViewPatch],
    snapshot: &SemanticSnapshot,
    scope: &project_model::SymbolScope,
    preserve_layouts: bool,
) -> Result<(Vec<u8>, Vec<NodeId>, CanvasDocument), AppError> {
    let mut session = CanvasSessionV2::open(document.clone());
    let patch = CanvasPatch::new(session.content_revision()).with_patches(patches.to_vec());
    session.apply(patch)?;
    let mut pruned = session.document().clone();
    if !preserve_layouts {
        pruned.retain_layout(|id| {
            is_generation_node_row(snapshot, scope, id)
                || patches
                    .iter()
                    .any(|patch| patch_touches_layout(patch, id))
        });
    }
    let node_ids = patches
        .iter()
        .filter_map(|patch| match patch {
            ViewPatch::AddNode { node, .. } => Some(node.id().clone()),
            ViewPatch::SetLayout { layout } => Some(layout.id().clone()),
            ViewPatch::RemoveNode { .. }
            | ViewPatch::MoveNode { .. }
            | ViewPatch::ResizeNode { .. }
            | ViewPatch::ClearSize { .. }
            | ViewPatch::SetData { .. }
            | ViewPatch::BringNodesToFront { .. } => None,
            _ => None,
        })
        .collect();
    let bytes = pruned.to_bytes()?;
    Ok((bytes, node_ids, pruned))
}

pub(crate) fn validate_canvas_patches(
    snapshot: &SemanticSnapshot,
    scope: &project_model::SymbolScope,
    document: &CanvasDocument,
    patches: &[ViewPatch],
) -> Result<(), AppError> {
    for patch in patches {
        match patch {
            ViewPatch::AddNode { node, .. } => {
                if document.node(node.id()).is_some() || document.layout(node.id()).is_some() {
                    return Err(CanvasError::InvalidCommand.into());
                }
            }
            ViewPatch::SetData { node, .. } => {
                if document.node(node).is_none() {
                    return Err(CanvasError::NodeNotFound.into());
                }
            }
            ViewPatch::MoveNode { node, .. } => {
                if document.node(node).is_none()
                    && document.layout(node).is_none()
                    && !is_generation_node_row(snapshot, scope, node)
                {
                    return Err(CanvasError::NodeNotFound.into());
                }
            }
            ViewPatch::ResizeNode { node, .. } | ViewPatch::ClearSize { node } => {
                if document.node(node).is_none() && document.layout(node).is_none() {
                    return Err(CanvasError::NodeNotFound.into());
                }
            }
            ViewPatch::RemoveNode { node } => {
                if document.node(node).is_none() && document.layout(node).is_none() {
                    return Err(CanvasError::NodeNotFound.into());
                }
            }
            ViewPatch::BringNodesToFront { nodes } => {
                for node in nodes {
                    if document.node(node).is_none() && document.layout(node).is_none() {
                        return Err(CanvasError::NodeNotFound.into());
                    }
                }
            }
            ViewPatch::SetLayout { layout } => {
                if document.node(layout.id()).is_some() {
                    return Err(CanvasError::InvalidCommand.into());
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn media_node_byte_limit(kind: MediaNodeKind) -> usize {
    match kind {
        MediaNodeKind::Image => MAX_MEDIA_NODE_IMAGE_BYTES,
        MediaNodeKind::Video => MAX_MEDIA_NODE_VIDEO_BYTES,
        MediaNodeKind::Audio => MAX_MEDIA_NODE_AUDIO_BYTES,
    }
}

async fn read_media_node_source_bytes(
    source: &Path,
    kind: MediaNodeKind,
    cancel: &CancellationToken,
) -> Result<Vec<u8>, AppError> {
    crate::semantic::read_media_node_bytes(source, media_node_byte_limit(kind), cancel).await
}

fn default_media_node_label(path: &Path) -> String {
    let raw = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("media");
    let cleaned: String = raw
        .chars()
        .filter(|character| !character.is_control())
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "media".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn ensure_deletable_symbol(
    row: &project_model::SymbolRow,
    symbol: &SymbolId,
) -> Result<(), AppError> {
    if row.root() != symbol || !row.members().is_empty() {
        return Err(app_error("project_model.ref.selector_forbidden"));
    }
    match row.category() {
        project_model::SymbolCategory::GenerationNode | project_model::SymbolCategory::Entity => {
            Ok(())
        }
        _ => Err(app_error("project_model.ref.selector_forbidden")),
    }
}

fn semantic_reference_count(
    snapshot: &project_model::SemanticSnapshot,
    symbol: &NodeKey,
) -> usize {
    let mut seen = BTreeSet::new();
    for row in snapshot.symbols().filter(|row| {
        row.root() == symbol.id() && row.scope() == symbol.scope()
    }) {
        let target = Target::symbol(symbol.id().clone(), row.members().to_vec());
        for usage in snapshot.references_in(symbol.scope(), &target) {
            seen.insert((
                usage.path().to_owned(),
                usage.range().start,
                usage.range().end,
            ));
        }
    }
    seen.len()
}

async fn unique_media_path(
    workspace: &Workspace,
    request: &SemanticMediaImport,
    cancel: &CancellationToken,
) -> Result<WorkspacePath, AppError> {
    let source_leaf = request
        .name()
        .map(str::to_owned)
        .or_else(|| {
            request
                .source()
                .file_name()
                .and_then(|name| name.to_str())
                .map(str::to_owned)
        })
        .ok_or_else(|| app_error("app.invalid_file_name"))?;
    unique_media_target(workspace, &source_leaf, cancel).await
}

async fn unique_media_target(
    workspace: &Workspace,
    leaf: &str,
    cancel: &CancellationToken,
) -> Result<WorkspacePath, AppError> {
    let sanitized = sanitize_media_leaf(leaf);
    for _ in 0..8 {
        let candidate = format!(
            "media/imports/{}-{}.{}",
            sanitized.0,
            uuid::Uuid::new_v4().simple(),
            sanitized.1
        );
        let path = WorkspacePath::parse(&candidate)?;
        if workspace.stat(&path).await?.is_none() {
            return Ok(path);
        }
        if cancel.is_cancelled() {
            return Err(app_error("app.cancelled"));
        }
    }
    Err(app_error("app.conflict"))
}

fn sanitize_media_leaf(leaf: &str) -> (String, String) {
    let (stem, extension) = match leaf.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() && !extension.is_empty() => (stem, extension),
        _ => (leaf, "bin"),
    };
    let mut sanitized = String::new();
    for character in stem.chars() {
        if character.is_ascii_alphanumeric() {
            sanitized.push(character.to_ascii_lowercase());
        } else if character == '-' || character == '_' {
            sanitized.push(character);
        }
        if sanitized.len() >= 48 {
            break;
        }
    }
    if sanitized.is_empty() {
        sanitized.push_str("media");
    }
    let extension: String = extension
        .chars()
        .filter(|character| character.is_ascii_alphanumeric())
        .take(16)
        .map(|character| character.to_ascii_lowercase())
        .collect();
    let extension = if extension.is_empty() {
        "bin".to_owned()
    } else {
        extension
    };
    (sanitized, extension)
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
                | project_model::InputRole::Sequence
        ),
        project_model::GenerationKind::Audio => matches!(
            role,
            project_model::InputRole::VoiceReference
                | project_model::InputRole::AudioReference
                | project_model::InputRole::BackgroundAudio
                | project_model::InputRole::LipSyncAudio
        ),
        _ => false,
    };
    if allowed {
        Ok(())
    } else {
        Err(app_error("project_model.ref.selector_forbidden"))
    }
}

fn prompt_targets(prompt: &str) -> Vec<Target> {
    let range = 0..prompt.len();
    project_model::scan_references(prompt, std::slice::from_ref(&range))
        .filter(|reference| reference.is_valid())
        .filter_map(|reference| Target::parse(&reference.canonical()).ok())
        .collect()
}

#[derive(Default)]
pub(crate) struct KeyframeReferences {
    pub(crate) looks: Vec<String>,
    pub(crate) previous: Vec<String>,
    pub(crate) missing: Vec<String>,
}

pub(crate) fn keyframe_references(
    core: &project_model::SemanticSnapshot,
    scope: &SymbolScope,
    video: &project_model::GenerationNode,
) -> KeyframeReferences {
    let mut references = KeyframeReferences::default();
    let inputs = video
        .inputs()
        .iter()
        .filter_map(|binding| {
            let target = Target::parse(binding.target()).ok()?;
            Some((InputRole::parse(binding.role()), target))
        });
    let inline = prompt_targets(video.prompt())
        .into_iter()
        .map(|target| (None, target));
    for (role, target) in inputs.chain(inline) {
        let Ok(resolved) = resolve_in_scope(core, scope, &target) else {
            continue;
        };
        let audio_media = resolved.category() == project_model::SymbolCategory::Media
            && resolved.media().is_some_and(|media| media.media_type().is_audio());
        if audio_media || role.is_some_and(InputRole::is_audio) {
            continue;
        }
        match resolved.entity_kind() {
            Some(EntityKind::Voice) => {}
            Some(_) => {
                let image = target.clone().with_selector(SelectorValue::Image);
                let selected = if resolve_in_scope(core, scope, &image).is_ok() {
                    image
                } else {
                    let name = resolved.display_name().to_owned();
                    if !references.missing.contains(&name) {
                        references.missing.push(name);
                    }
                    target.with_selector(if resolved.anchor_en().is_some() {
                        SelectorValue::Anchor
                    } else {
                        SelectorValue::Desc
                    })
                };
                let reference = selected.as_braced();
                if !references.looks.contains(&reference) {
                    references.looks.push(reference);
                }
            }
            None => {
                let visual = resolved.media().is_some_and(|media| {
                    media.media_type().is_image() || media.media_type().is_video()
                });
                let linked = matches!(role, Some(InputRole::Sequence | InputRole::FirstFrame));
                if linked && visual && resolved.generation_kind() == Some(GenerationKind::Video) {
                    let selector = target.selector().unwrap_or(SelectorValue::Last);
                    let reference = target.with_selector(selector).as_braced();
                    if !references.previous.contains(&reference) {
                        references.previous.push(reference);
                    }
                }
            }
        }
    }
    references
}

pub(crate) fn occupied_ids(
    core: &project_model::SemanticSnapshot,
    scope: &SymbolScope,
) -> BTreeSet<SymbolId> {
    [SymbolScope::Global, scope.clone()]
        .iter()
        .flat_map(|scope| core.rows_in_scope(scope))
        .filter(|row| row.members().is_empty())
        .map(|row| row.root().clone())
        .collect()
}

pub(crate) fn still_card(
    scope: &SymbolScope,
    ratio: Option<&str>,
    name: &str,
    prompt: &str,
    references: &[String],
    occupied: &BTreeSet<SymbolId>,
) -> Result<(SymbolId, ProjectPatch), AppError> {
    let id = project_model::generate_id(
        name,
        crate::semantic::generation_kind_prefix(GenerationKind::Image),
        occupied,
    );
    let prompt = [prompt, &references.join(" ")]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n");
    let mut params = project_model::GenerationParams::new();
    if let Some(ratio) = ratio.filter(|ratio| ratio.contains(':')) {
        params = params.with_attribute("aspect-ratio", ratio);
    }
    let still = project_model::GenerationNode::new(
        id.clone(),
        GenerationKind::Image,
        name.trim(),
        params,
        prompt,
    );
    let patch = ProjectPatch::write(node_path_in(scope, &id)?, still.to_xml().into_bytes(), None);
    Ok((id, patch))
}

pub(crate) fn with_replaced_frame_sequence(
    core: &project_model::SemanticSnapshot,
    scope: &SymbolScope,
    mut inputs: Vec<project_model::InputBinding>,
) -> Vec<project_model::InputBinding> {
    let role = |binding: &project_model::InputBinding| InputRole::parse(binding.role());
    if inputs
        .iter()
        .any(|binding| role(binding) == Some(InputRole::Sequence))
    {
        return inputs;
    }
    let previous = inputs
        .iter()
        .filter(|binding| role(binding) == Some(InputRole::FirstFrame))
        .filter_map(|binding| Target::parse(binding.target()).ok())
        .find(|target| {
            resolve_in_scope(core, scope, target)
                .is_ok_and(|resolved| resolved.generation_kind() == Some(GenerationKind::Video))
        })
        .and_then(|target| target.root().cloned());
    if let Some(previous) = previous {
        inputs.push(project_model::InputBinding::new(
            InputRole::Sequence.as_str(),
            previous.as_str(),
        ));
    }
    inputs
}

pub(crate) fn bound_media(
    core: &project_model::SemanticSnapshot,
    scope: &SymbolScope,
    video: &project_model::GenerationNode,
) -> Vec<SeamInput> {
    let mut bound = video
        .inputs()
        .iter()
        .filter_map(|binding| {
            let name = Target::parse(binding.target())
                .ok()
                .and_then(|target| resolve_in_scope(core, scope, &target).ok())
                .map_or_else(
                    || binding.target().to_owned(),
                    |resolved| resolved.display_name().to_owned(),
                );
            Some(SeamInput {
                role: InputRole::parse(binding.role())?,
                name,
                target: binding.target().to_owned(),
                inline: false,
            })
        })
        .collect::<Vec<_>>();
    let mut seen = BTreeSet::new();
    for target in prompt_targets(video.prompt()) {
        if matches!(
            target.selector(),
            Some(
                SelectorValue::Name
                    | SelectorValue::Summary
                    | SelectorValue::Desc
                    | SelectorValue::Anchor
            )
        ) || !seen.insert(target.as_str().to_owned())
        {
            continue;
        }
        let Ok(resolved) = resolve_in_scope(core, scope, &target) else {
            continue;
        };
        if let Some(role) = inline_role(&resolved, target.selector()) {
            bound.push(SeamInput {
                role,
                name: resolved.display_name().to_owned(),
                target: target.as_str().to_owned(),
                inline: true,
            });
        }
    }
    bound
}

fn inline_role(
    resolved: &project_model::ResolvedTarget,
    selector: Option<SelectorValue>,
) -> Option<InputRole> {
    let kind = resolved.generation_kind();
    let media_type = resolved.media().map(|media| media.media_type());
    let is = |check: fn(project_model::MediaType) -> bool, generated: GenerationKind| {
        media_type.is_some_and(check) || kind == Some(generated)
    };
    if is(project_model::MediaType::is_image, GenerationKind::Image) {
        Some(InputRole::ReferenceImage)
    } else if is(project_model::MediaType::is_video, GenerationKind::Video) {
        Some(if selector_is_frame(selector) {
            InputRole::ReferenceImage
        } else {
            InputRole::ReferenceVideo
        })
    } else if is(project_model::MediaType::is_audio, GenerationKind::Audio)
        || resolved.audio_media().is_some()
    {
        Some(if resolved.entity_kind().is_some() {
            InputRole::AudioReference
        } else {
            InputRole::LipSyncAudio
        })
    } else {
        None
    }
}

pub(crate) fn excluded_roles(role: InputRole, exclusive: &[ExclusiveRolePair]) -> Vec<InputRole> {
    let lists = |side: &[ReferenceRole]| {
        side.iter()
            .any(|candidate| candidate.as_str() == role.as_str())
    };
    exclusive
        .iter()
        .flat_map(|pair| {
            let right = lists(&pair.left).then_some(&pair.right);
            let left = lists(&pair.right).then_some(&pair.left);
            right.into_iter().chain(left).flatten()
        })
        .filter_map(|excluded| InputRole::parse(excluded.as_str()))
        .collect()
}

fn keyframe_role(
    edge: SeamEdge,
    bound: &[InputRole],
    limits: Option<(&[InputRoleSpec], &[ExclusiveRolePair])>,
) -> Option<InputRole> {
    let fits = |role: InputRole| {
        let Some((specs, exclusive)) = limits else {
            return role == InputRole::ReferenceImage
                || !bound.iter().any(|bound| {
                    matches!(
                        bound,
                        InputRole::ReferenceImage
                            | InputRole::StyleReference
                            | InputRole::ReferenceVideo
                    )
                });
        };
        let used = if role.is_single_value() {
            0
        } else {
            bound.iter().filter(|bound| **bound == role).count()
        };
        let excluded = excluded_roles(role, exclusive);
        specs
            .iter()
            .any(|spec| spec.role.as_str() == role.as_str() && used < usize::from(spec.maximum))
            && !bound.iter().any(|bound| excluded.contains(bound))
    };
    [edge.input_role(), InputRole::ReferenceImage]
        .into_iter()
        .find(|role| fits(*role))
}

fn selector_is_frame(selector: Option<project_model::SelectorValue>) -> bool {
    matches!(
        selector,
        Some(
            project_model::SelectorValue::Image
                | project_model::SelectorValue::First
                | project_model::SelectorValue::Last
                | project_model::SelectorValue::Time(_)
                | project_model::SelectorValue::Frame(_)
                | project_model::SelectorValue::Ratio(_)
        )
    )
}

fn default_frame_binding(
    current: &[project_model::InputBinding],
    role: project_model::InputRole,
    resolved: &project_model::ResolvedTarget,
    target: &Target,
) -> Option<Target> {
    if role != project_model::InputRole::FirstFrame || target.selector().is_some() {
        return None;
    }
    let is_video = match resolved.media() {
        Some(media) => media.media_type() == project_model::MediaType::Video,
        None => resolved.generation_kind() == Some(GenerationKind::Video),
    };
    let already_bound = current.iter().any(|binding| {
        project_model::InputRole::parse(binding.role()) == Some(role)
            && Target::parse(binding.target()).is_ok_and(|bound| bound.as_str() == target.as_str())
    });
    (is_video && !already_bound).then(|| {
        target
            .clone()
            .with_selector(project_model::SelectorValue::Last)
    })
}

fn resolve_binding_target(
    snapshot: &SemanticSnapshot,
    scope: &SymbolScope,
    target: &Target,
) -> Result<project_model::ResolvedTarget, AppError> {
    resolve_in_scope(snapshot.core(), scope, target).map_err(|failure| {
        AppError::builder(types::ErrorCode::from_static(failure.code().as_str())).build()
    })
}

fn ensure_role_matches_target(
    role: project_model::InputRole,
    resolved: &project_model::ResolvedTarget,
    selector: Option<project_model::SelectorValue>,
) -> Result<(), AppError> {
    let media_type = match role {
        project_model::InputRole::Sequence => {
            return if resolved.generation_kind() == Some(project_model::GenerationKind::Video)
                || resolved
                    .media()
                    .is_some_and(|media| media.media_type() == project_model::MediaType::Video)
            {
                Ok(())
            } else {
                Err(app_error("project_model.ref.selector_forbidden"))
            };
        }
        other => other
            .media_type()
            .ok_or_else(|| app_error("project_model.ref.selector_forbidden"))?,
    };
    let frame_selector = selector_is_frame(selector);
    let compatible = match media_type {
        project_model::MediaType::Audio => {
            resolved
                .audio_media()
                .or_else(|| resolved.media())
                .is_some_and(|media| media.media_type() == project_model::MediaType::Audio)
                || (resolved.media().is_none()
                    && resolved.generation_kind() == Some(project_model::GenerationKind::Audio))
        }
        project_model::MediaType::Image => {
            resolved.media().is_some_and(|media| {
                media.media_type() == project_model::MediaType::Image
                    || media.media_type() == project_model::MediaType::Video
            }) || (resolved.media().is_none()
                && matches!(
                    resolved.generation_kind(),
                    Some(
                        project_model::GenerationKind::Image | project_model::GenerationKind::Video
                    )
                ))
        }
        project_model::MediaType::Video => {
            !frame_selector
                && (resolved
                    .media()
                    .is_some_and(|media| media.media_type() == project_model::MediaType::Video)
                    || (resolved.media().is_none()
                        && resolved.generation_kind()
                            == Some(project_model::GenerationKind::Video)))
        }
        _ => false,
    };
    if compatible {
        Ok(())
    } else {
        Err(app_error("project_model.ref.selector_forbidden"))
    }
}

pub(crate) fn updated_inputs(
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

pub(crate) fn inputs_patch(
    path: WorkspacePath,
    revision: FileRevision,
    source: &str,
    inputs: &[project_model::InputBinding],
) -> Result<ProjectPatch, AppError> {
    let (range, replacement) = inputs_replacement(source, revision.as_str(), inputs)?;
    let expected_text = source
        .get(range.clone())
        .ok_or_else(|| app_error("project_model.invalid_schema"))?
        .to_owned();
    Ok(ProjectPatch::text(path, revision, range, expected_text, replacement))
}

fn inputs_replacement(
    source: &str,
    revision: &str,
    inputs: &[project_model::InputBinding],
) -> Result<(std::ops::Range<usize>, String), AppError> {
    let slot = project_model::generation_inputs_slot(source, revision)
        .ok_or_else(|| app_error("project_model.invalid_schema"))?;
    Ok(inputs_slot_replacement(&slot, inputs))
}

fn inputs_slot_replacement(
    slot: &project_model::GenerationInputsSlot,
    inputs: &[project_model::InputBinding],
) -> (std::ops::Range<usize>, String) {
    if slot.present() {
        let replacement = if inputs.is_empty() {
            String::new()
        } else {
            inputs_xml(inputs)
        };
        return (slot.range(), replacement);
    }
    let at = slot.range().start;
    let insertion = if inputs.is_empty() {
        String::new()
    } else {
        format!("{}\n  ", inputs_xml(inputs))
    };
    (at..at, insertion)
}

fn input_matches(binding: &project_model::InputBinding, removal: &SemanticInputRemoval) -> bool {
    removal.roles().iter().any(|role| role == binding.role())
        && input_key(binding.target()).as_deref() == Some(removal.address())
}

fn input_key(target: &str) -> Option<String> {
    Some(Target::parse(target).ok()?.as_str().to_owned())
}

#[cfg(all(test, feature = "test-support"))]
mod tests {
    use super::*;
    use crate::NewSemanticProject;
    use crate::test_support::TestAppHarness;

    async fn start_project() -> (TestAppHarness, AppHandle, WorkspacePath) {
        let harness = TestAppHarness::start().await.expect("harness");
        let handle = harness.handle();
        let directory = harness.data_directory().join("project");
        std::fs::create_dir_all(&directory).expect("project directory");
        handle
            .create_semantic_project(NewSemanticProject::new(directory, "Canvas Test"))
            .await
            .expect("create project");
        let canvas = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
        (harness, handle, canvas)
    }

    async fn write_new(handle: &AppHandle, path_text: &str, text: &str) {
        let path = WorkspacePath::parse(path_text).expect("workspace path");
        handle
            .write_project_file(&path, text, None)
            .await
            .expect("write project file");
    }

    async fn overwrite_canvas(handle: &AppHandle, path_text: &str, text: &str) {
        let path = WorkspacePath::parse(path_text).expect("workspace path");
        let view = handle
            .open_semantic_canvas(&path)
            .await
            .expect("open canvas");
        handle
            .write_project_file(&path, text, Some(view.revision().clone()))
            .await
            .expect("overwrite canvas");
    }

    async fn read_text(handle: &AppHandle, path_text: &str) -> String {
        let path = WorkspacePath::parse(path_text).expect("workspace path");
        let bytes = handle
            .read_project_file(&path)
            .await
            .expect("read project file");
        String::from_utf8(bytes).expect("utf8 project file")
    }

    #[tokio::test]
    async fn deleting_semantic_symbol_removes_file_and_canvas_cards_atomically_and_undoes() {
        let (_harness, handle, _canvas) = start_project().await;
        let shot_xml = "<video-gen id=\"shot\" name=\"街景\">\n  <params model=\"image-preview\" provider=\"studio\" />\n  <prompt>雨夜街道。</prompt>\n</video-gen>\n";
        let talk_xml = "<image-gen id=\"talk\" name=\"旁白\">\n  <params model=\"image-preview\" provider=\"studio\" />\n  <prompt>@{shot#last}</prompt>\n</image-gen>\n";
        write_new(&handle, "canvases/main/nodes/shot.xml", shot_xml).await;
        write_new(&handle, "canvases/main/nodes/talk.xml", talk_xml).await;
        handle
            .refresh_semantic_snapshot()
            .await
            .expect("refresh snapshot");
        let main_json = r#"{"openflowCanvas":true,"version":3,"id":"main","name":"Canvas Test","layout":{"shot":{"position":{"x":10,"y":20}}},"nodes":[{"id":"note-1","type":"note","position":{"x":0,"y":0},"data":{"text":"keep"}}]}"#;
        let scene_json = r#"{"openflowCanvas":true,"version":3,"id":"scene","name":"Scene","layout":{"shot":{"position":{"x":5,"y":6}}},"nodes":[]}"#;
        overwrite_canvas(&handle, "canvases/main/canvas.json", main_json).await;
        write_new(&handle, "canvases/scene/canvas.json", scene_json).await;
        let shot = SymbolId::parse("shot").expect("symbol");
        let shot_key = NodeKey::new(
            SymbolScope::Canvas(SymbolId::parse("main").expect("main")),
            shot.clone(),
        );
        let impact = handle
            .semantic_symbol_delete_impact(&shot_key)
            .await
            .expect("delete impact");
        assert_eq!(impact.symbol(), &shot);
        assert_eq!(impact.display_name(), "街景");
        assert_eq!(impact.reference_count(), 1);
        let epoch = handle.project_epoch().expect("epoch");
        handle
            .delete_semantic_symbol_permanently(epoch, shot_key, CancellationToken::new())
            .await
            .expect("delete symbol");
        assert!(
            handle
                .read_project_file(
                    &WorkspacePath::parse("canvases/main/nodes/shot.xml").expect("path"),
                )
                .await
                .is_err()
        );
        let main_after = read_text(&handle, "canvases/main/canvas.json").await;
        let main_document = CanvasDocument::parse(main_after.as_bytes()).expect("canvas");
        assert!(main_document.layout(&NodeId::parse("shot").expect("id")).is_none());
        assert!(main_document.node(&NodeId::parse("note-1").expect("id")).is_some());
        assert!(main_document.to_bytes().is_ok());
        let scene_after = read_text(&handle, "canvases/scene/canvas.json").await;
        let scene_document = CanvasDocument::parse(scene_after.as_bytes()).expect("scene canvas");
        assert!(scene_document.layout(&NodeId::parse("shot").expect("id")).is_some());
        handle
            .undo_project()
            .await
            .expect("undo")
            .expect("undo step");
        assert_eq!(
            read_text(&handle, "canvases/main/nodes/shot.xml").await,
            shot_xml
        );
        assert_eq!(
            read_text(&handle, "canvases/main/canvas.json").await,
            main_json
        );
        assert_eq!(
            read_text(&handle, "canvases/scene/canvas.json").await,
            scene_json
        );
    }

    #[tokio::test]
    async fn placeholder_media_node_replace_rename_and_undo_work() {
        let (harness, handle, canvas) = start_project().await;
        let created = handle
            .create_placeholder_media_node(
                canvas.clone(),
                canvas::Point::new(10.0, 20.0).expect("point"),
                MediaNodeKind::Video,
                None,
                CancellationToken::new(),
            )
            .await
            .expect("placeholder");
        assert_eq!(created.node_ids().len(), 1);
        let node_id = created.node_ids()[0].clone();
        let view = handle.open_semantic_canvas(&canvas).await.expect("view");
        let node = view.document().node(&node_id).expect("placeholder node");
        let CanvasNodeData::Media(media) = node.data() else {
            panic!("media node");
        };
        assert!(media.is_empty());
        assert_eq!(media.src(), "");
        assert_eq!(media.kind(), Some(MediaNodeKind::Video));
        assert_eq!(media.label(), None);
        drop(view);
        let source = harness.data_directory().join("clip.mp4");
        std::fs::write(&source, b"video-bytes").expect("source video");
        let replaced = handle
            .replace_media_node_file(
                canvas.clone(),
                node_id.clone(),
                source,
                Some(MediaNodeKind::Video),
                CancellationToken::new(),
            )
            .await
            .expect("replace media");
        assert_eq!(replaced.node_ids().len(), 1);
        assert_eq!(&replaced.node_ids()[0], &node_id);
        let imported_path = {
            let view = handle.open_semantic_canvas(&canvas).await.expect("view");
            let node = view.document().node(&node_id).expect("replaced node");
            let CanvasNodeData::Media(media) = node.data() else {
                panic!("media node");
            };
            assert!(!media.is_empty());
            assert!(media.src().starts_with("media/imports/"));
            assert_eq!(media.kind(), Some(MediaNodeKind::Video));
            assert_eq!(media.label(), Some("clip.mp4"));
            WorkspacePath::parse(media.src()).expect("imported path")
        };
        assert!(
            !handle
                .read_project_file(&imported_path)
                .await
                .expect("imported bytes")
                .is_empty()
        );
        handle
            .rename_media_node_label(
                canvas.clone(),
                node_id.clone(),
                "My Clip",
                CancellationToken::new(),
            )
            .await
            .expect("rename label");
        let view = handle.open_semantic_canvas(&canvas).await.expect("view");
        let node = view.document().node(&node_id).expect("renamed node");
        let CanvasNodeData::Media(media) = node.data() else {
            panic!("media node");
        };
        assert_eq!(media.label(), Some("My Clip"));
        assert_eq!(media.src(), imported_path.as_str());
        assert_eq!(media.kind(), Some(MediaNodeKind::Video));
        drop(view);
        assert!(
            !handle
                .read_project_file(&imported_path)
                .await
                .expect("imported bytes after rename")
                .is_empty()
        );
        handle
            .rename_media_node_label(
                canvas.clone(),
                node_id.clone(),
                "   ",
                CancellationToken::new(),
            )
            .await
            .expect("clear label");
        let view = handle.open_semantic_canvas(&canvas).await.expect("view");
        let node = view.document().node(&node_id).expect("cleared node");
        let CanvasNodeData::Media(media) = node.data() else {
            panic!("media node");
        };
        assert_eq!(media.label(), None);
        assert_eq!(media.src(), imported_path.as_str());
        drop(view);
        handle
            .undo_project()
            .await
            .expect("undo")
            .expect("undo clear label");
        let view = handle.open_semantic_canvas(&canvas).await.expect("view");
        let node = view
            .document()
            .node(&node_id)
            .expect("restored rename node");
        let CanvasNodeData::Media(media) = node.data() else {
            panic!("media node");
        };
        assert_eq!(media.label(), Some("My Clip"));
        drop(view);
        handle
            .undo_project()
            .await
            .expect("undo")
            .expect("undo rename");
        let view = handle.open_semantic_canvas(&canvas).await.expect("view");
        let node = view
            .document()
            .node(&node_id)
            .expect("node after undo rename");
        let CanvasNodeData::Media(media) = node.data() else {
            panic!("media node");
        };
        assert_eq!(media.label(), Some("clip.mp4"));
        assert_eq!(media.src(), imported_path.as_str());
        drop(view);
        handle
            .undo_project()
            .await
            .expect("undo")
            .expect("undo replace");
        let view = handle.open_semantic_canvas(&canvas).await.expect("view");
        let node = view
            .document()
            .node(&node_id)
            .expect("node after undo replace");
        let CanvasNodeData::Media(media) = node.data() else {
            panic!("media node");
        };
        assert!(media.is_empty());
        assert_eq!(media.src(), "");
        assert_eq!(media.kind(), Some(MediaNodeKind::Video));
        assert_eq!(media.label(), None);
        drop(view);
        assert!(handle.read_project_file(&imported_path).await.is_err());
        handle
            .undo_project()
            .await
            .expect("undo")
            .expect("undo placeholder");
        let view = handle.open_semantic_canvas(&canvas).await.expect("view");
        assert!(view.document().node(&node_id).is_none());
    }

    #[tokio::test]
    async fn importing_video_and_audio_media_nodes_works_and_undoes() {
        let (harness, handle, canvas) = start_project().await;
        let source_directory = harness.data_directory().join("media-sources");
        std::fs::create_dir_all(&source_directory).expect("source directory");
        let video = source_directory.join("clip.mp4");
        let audio = source_directory.join("voice.wav");
        std::fs::write(&video, b"video-bytes").expect("video file");
        std::fs::write(&audio, b"audio-bytes").expect("audio file");
        let dropped = handle
            .import_media_as_media_nodes(
                canvas.clone(),
                canvas::Point::new(64.0, 72.0).expect("point"),
                vec![video, audio],
                CancellationToken::new(),
            )
            .await
            .expect("import media nodes");
        assert_eq!(dropped.canvas().node_ids().len(), 2);
        let expected = [
            (MediaNodeKind::Video, "clip.mp4"),
            (MediaNodeKind::Audio, "voice.wav"),
        ];
        let mut imported = Vec::new();
        {
            let view = handle.open_semantic_canvas(&canvas).await.expect("view");
            for (node_id, (kind, label)) in dropped.canvas().node_ids().iter().zip(expected) {
                let node = view.document().node(node_id).expect("imported node");
                let CanvasNodeData::Media(media) = node.data() else {
                    panic!("media node");
                };
                assert_eq!(media.kind(), Some(kind));
                assert_eq!(media.inferred_kind(), kind);
                assert_eq!(media.label(), Some(label));
                assert!(media.src().starts_with("media/imports/"));
                assert!(!media.is_empty());
                imported.push(WorkspacePath::parse(media.src()).expect("imported path"));
            }
        }
        for path in &imported {
            assert!(
                !handle
                    .read_project_file(path)
                    .await
                    .expect("imported file")
                    .is_empty()
            );
        }
        handle
            .undo_project()
            .await
            .expect("undo")
            .expect("undo import");
        let view = handle.open_semantic_canvas(&canvas).await.expect("view");
        assert!(view.document().nodes().is_empty());
        drop(view);
        for path in &imported {
            assert!(handle.read_project_file(path).await.is_err());
        }
    }

    fn video_node(id: &str, inputs: &str) -> String {
        format!(
            "<video-gen id=\"{id}\" name=\"{id}\">\n  <params model=\"video-preview\" provider=\"studio\" />{inputs}\n  <prompt>Rain.</prompt>\n</video-gen>\n"
        )
    }

    #[tokio::test]
    async fn new_first_frame_bindings_from_video_default_to_the_last_frame() {
        let (_harness, handle, _canvas) = start_project().await;
        let bare = "\n  <inputs>\n    <ref role=\"first-frame\" target=\"opening\" />\n  </inputs>";
        write_new(
            &handle,
            "canvases/main/nodes/opening.xml",
            &video_node("opening", ""),
        )
        .await;
        write_new(
            &handle,
            "canvases/main/nodes/still.xml",
            "<image-gen id=\"still\" name=\"Still\">\n  <params model=\"image-preview\" provider=\"studio\" />\n  <prompt>Rain.</prompt>\n</image-gen>\n",
        )
        .await;
        write_new(
            &handle,
            "entities/walker.xml",
            "<entity id=\"walker\" kind=\"character\" name=\"Walker\">\n  <variant id=\"default\" name=\"Default\">\n    <desc>Rain</desc>\n    <media id=\"clip\" src=\"media/imports/walker.mp4\" name=\"Clip\" />\n  </variant>\n</entity>\n",
        )
        .await;
        write_new(
            &handle,
            "canvases/main/nodes/fresh.xml",
            &video_node("fresh", ""),
        )
        .await;
        write_new(
            &handle,
            "canvases/main/nodes/existing.xml",
            &video_node("existing", bare),
        )
        .await;
        handle
            .refresh_semantic_snapshot()
            .await
            .expect("refresh snapshot");
        let key = |id: &str| {
            NodeKey::new(
                SymbolScope::Canvas(SymbolId::parse("main").expect("main")),
                SymbolId::parse(id).expect("node"),
            )
        };
        for (role, target, stored) in [
            ("first-frame", "opening", "opening#last"),
            ("first-frame", "opening#first", "opening#first"),
            ("first-frame", "opening#t=2.5s", "opening#t=2.5s"),
            ("first-frame", "opening#output", "opening#output"),
            ("first-frame", "walker", "walker"),
            ("first-frame", "walker/default/clip", "walker/default/clip#last"),
            ("first-frame", "still", "still"),
            ("last-frame", "opening", "opening"),
            ("sequence", "opening", "opening"),
        ] {
            handle
                .bind_semantic_generation_input(
                    SemanticInputBindingRequest::new(key("fresh"), role, target),
                    CancellationToken::new(),
                )
                .await
                .expect("bind input");
            let text = read_text(&handle, "canvases/main/nodes/fresh.xml").await;
            assert!(
                text.contains(&format!("role=\"{role}\" target=\"{stored}\"")),
                "{role} {target}: {text}"
            );
        }
        for (role, target) in [("sequence", "opening"), ("first-frame", "opening")] {
            handle
                .bind_semantic_generation_input(
                    SemanticInputBindingRequest::new(key("existing"), role, target),
                    CancellationToken::new(),
                )
                .await
                .expect("bind input");
            let text = read_text(&handle, "canvases/main/nodes/existing.xml").await;
            assert!(text.contains("role=\"first-frame\" target=\"opening\""));
        }
    }

    #[test]
    fn keyframe_roles_never_mix_exclusive_inputs() {
        let specs = [
            InputRoleSpec::single(ReferenceRole::FirstFrame),
            InputRoleSpec::single(ReferenceRole::LastFrame),
            InputRoleSpec::new(ReferenceRole::ReferenceImage, 2),
        ];
        let exclusive = [ExclusiveRolePair::new(
            vec![ReferenceRole::FirstFrame, ReferenceRole::LastFrame],
            vec![ReferenceRole::ReferenceImage],
        )];
        let no_pairs: &[ExclusiveRolePair] = &[];
        let limits = Some((specs.as_slice(), exclusive.as_slice()));
        let image = InputRole::ReferenceImage;
        for (edge, bound, limits, expected) in [
            (SeamEdge::First, vec![], limits, Some(InputRole::FirstFrame)),
            (
                SeamEdge::First,
                vec![InputRole::FirstFrame, InputRole::Sequence],
                limits,
                Some(InputRole::FirstFrame),
            ),
            (
                SeamEdge::Last,
                vec![InputRole::FirstFrame],
                limits,
                Some(InputRole::LastFrame),
            ),
            (SeamEdge::First, vec![image], limits, Some(image)),
            (SeamEdge::First, vec![image, image], limits, None),
            (SeamEdge::Last, vec![InputRole::FirstFrame, image], limits, None),
            (
                SeamEdge::First,
                vec![image],
                Some((specs.as_slice(), no_pairs)),
                Some(InputRole::FirstFrame),
            ),
            (SeamEdge::Last, vec![], None, Some(InputRole::LastFrame)),
            (SeamEdge::Last, vec![image], None, Some(image)),
        ] {
            assert_eq!(
                keyframe_role(edge, &bound, limits),
                expected,
                "{edge:?} {bound:?}"
            );
        }
    }

    #[tokio::test]
    async fn locking_keyframes_creates_wires_and_undoes_in_one_step_without_generating() {
        use crate::test_support::ScriptedMediaProvider;
        use providers::{MediaType, ProviderDescriptor, ProviderModel, ProviderModelType, ReferenceRole};

        let (harness, handle, _canvas) = start_project().await;
        let mut descriptor = ProviderDescriptor::new("studio", "Studio", "1");
        descriptor.models = vec![ProviderModel::new(
            "video-preview",
            "Video",
            ProviderModelType::Video,
        )];
        descriptor.requires_secret = false;
        let provider = Arc::new(
            ScriptedMediaProvider::new(descriptor).with_input_roles(
                "video-preview",
                MediaType::Video,
                &[
                    ReferenceRole::FirstFrame,
                    ReferenceRole::LastFrame,
                    ReferenceRole::ReferenceImage,
                ],
            ),
        );
        harness.install_media_provider(provider.clone());
        write_new(
            &handle,
            "entities/walker.xml",
            "<entity id=\"walker\" kind=\"character\" name=\"Walker\">\n  <variant id=\"default\" name=\"Default\">\n    <desc>Grey coat</desc>\n    <media id=\"front\" src=\"media/imports/walker.png\" name=\"Front\" />\n  </variant>\n</entity>\n",
        )
        .await;
        write_new(
            &handle,
            "entities/pier.xml",
            "<entity id=\"pier\" kind=\"location\" name=\"Pier\">\n  <variant id=\"default\" name=\"Default\">\n    <desc>Wooden pier</desc>\n  </variant>\n</entity>\n",
        )
        .await;
        let plain = video_node("plain", "").replace("Rain.", "Rain on @{pier#desc}.");
        let cast = video_node("cast", "").replace("Rain.", "@{walker#image} @{walker#desc} walks.");
        write_new(&handle, "canvases/main/nodes/plain.xml", &plain).await;
        write_new(&handle, "canvases/main/nodes/cast.xml", &cast).await;
        let follow = video_node(
            "follow",
            "\n  <inputs>\n    <ref role=\"first-frame\" target=\"plain#last\" />\n  </inputs>",
        );
        write_new(&handle, "canvases/main/nodes/follow.xml", &follow).await;
        handle
            .refresh_semantic_snapshot()
            .await
            .expect("refresh snapshot");
        let canvas_before = read_text(&handle, "canvases/main/canvas.json").await;
        let key = |id: &str| {
            NodeKey::new(
                SymbolScope::Canvas(SymbolId::parse("main").expect("main")),
                SymbolId::parse(id).expect("node"),
            )
        };
        let epoch = handle.project_epoch().expect("epoch");
        let draft = |edge, x| {
            (
                edge,
                SemanticGenerationNodeRequest::new(
                    epoch.clone(),
                    "Keyframe",
                    GenerationKind::Image,
                )
                .with_prompt("One still."),
                canvas::Point::new(x, 0.0).expect("point"),
            )
        };

        let both = handle
            .create_video_keyframes(
                key("plain"),
                vec![draft(SeamEdge::First, -480.0), draft(SeamEdge::Last, -840.0)],
                CancellationToken::new(),
            )
            .await
            .expect("lock both frames");
        assert_eq!(
            both.iter().map(|(_, role)| *role).collect::<Vec<_>>(),
            [Some(InputRole::FirstFrame), Some(InputRole::LastFrame)]
        );
        assert_ne!(both[0].0, both[1].0);
        let wired = read_text(&handle, "canvases/main/nodes/plain.xml").await;
        let document = CanvasDocument::parse(
            read_text(&handle, "canvases/main/canvas.json").await.as_bytes(),
        )
        .expect("canvas");
        for ((created, _), role) in both.iter().zip(["first-frame", "last-frame"]) {
            assert!(wired.contains(&format!("role=\"{role}\" target=\"{}\"", created.id())));
            let card = NodeId::parse(created.id().as_str()).expect("card");
            assert!(document.layout(&card).is_some());
            let path = format!("canvases/main/nodes/{}.xml", created.id());
            let keyframe = read_text(&handle, &path).await;
            assert!(keyframe.starts_with("<image-gen"));
            assert!(keyframe.contains("One still.\n\n@{pier#desc}"));
        }
        handle
            .undo_project()
            .await
            .expect("undo")
            .expect("one undo step");
        assert_eq!(read_text(&handle, "canvases/main/nodes/plain.xml").await, plain);
        assert_eq!(read_text(&handle, "canvases/main/canvas.json").await, canvas_before);
        for (created, _) in &both {
            let path = node_path_in(created.scope(), created.id()).expect("path");
            assert!(handle.read_project_file(&path).await.is_err());
        }

        let unwired = handle
            .create_video_keyframes(
                key("cast"),
                vec![draft(SeamEdge::First, -480.0)],
                CancellationToken::new(),
            )
            .await
            .expect("lock with a full reference slot");
        assert_eq!(unwired[0].1, None);
        assert_eq!(read_text(&handle, "canvases/main/nodes/cast.xml").await, cast);
        let path = format!("canvases/main/nodes/{}.xml", unwired[0].0.id());
        let keyframe = read_text(&handle, &path).await;
        assert!(keyframe.contains("@{walker#image}"));
        assert!(!keyframe.contains("@{walker#desc}"));

        let followed = handle
            .create_video_keyframes(
                key("follow"),
                vec![draft(SeamEdge::First, -480.0)],
                CancellationToken::new(),
            )
            .await
            .expect("lock a linked shot");
        let linked = read_text(&handle, "canvases/main/nodes/follow.xml").await;
        assert!(linked.contains("role=\"sequence\" target=\"plain\""));
        assert!(linked.contains(&format!(
            "role=\"first-frame\" target=\"{}\"",
            followed[0].0.id()
        )));
        assert!(!linked.contains("plain#last"));
        assert!(provider.recorded_requests().is_empty());
    }

    #[tokio::test]
    async fn video_seams_pair_frame_links_and_film_neighbours() {
        let (_harness, handle, _canvas) = start_project().await;
        let input = |role: &str, target: &str| {
            format!("\n  <inputs>\n    <ref role=\"{role}\" target=\"{target}\" />\n  </inputs>")
        };
        for (id, inputs) in [
            ("one", String::new()),
            ("two", input("first-frame", "one#last")),
            ("three", input("first-frame", "two")),
            ("four", input("sequence", "three")),
        ] {
            write_new(
                &handle,
                &format!("canvases/main/nodes/{id}.xml"),
                &video_node(id, &inputs),
            )
            .await;
        }
        let canvas = r#"{"openflowCanvas":true,"version":3,"id":"main","name":"Canvas Test","layout":{"one":{"position":{"x":0,"y":0}},"two":{"position":{"x":400,"y":0}},"three":{"position":{"x":800,"y":0}},"four":{"position":{"x":1200,"y":0}}},"nodes":[]}"#;
        overwrite_canvas(&handle, "canvases/main/canvas.json", canvas).await;
        handle
            .refresh_semantic_snapshot()
            .await
            .expect("refresh snapshot");
        let mut pairs = Vec::new();
        for id in ["two", "three"] {
            let seams = handle
                .video_seams(NodeKey::new(
                    SymbolScope::Canvas(SymbolId::parse("main").expect("main")),
                    SymbolId::parse(id).expect("node"),
                ))
                .await
                .expect("video seams");
            pairs.push(
                seams
                    .iter()
                    .map(|seam| {
                        (
                            seam.outgoing().title().to_owned(),
                            seam.incoming().title().to_owned(),
                            seam.join(),
                        )
                    })
                    .collect::<Vec<_>>(),
            );
        }
        let pair = |outgoing: &str, incoming: &str, join| {
            (outgoing.to_owned(), incoming.to_owned(), join)
        };
        assert_eq!(
            pairs,
            [
                vec![
                    pair("one", "two", SeamJoin::Continue),
                    pair("two", "three", SeamJoin::Cut),
                ],
                vec![
                    pair("two", "three", SeamJoin::Cut),
                    pair("three", "four", SeamJoin::Cut),
                ],
            ]
        );
    }

    #[tokio::test]
    async fn duplicating_semantic_canvas_preserves_generation_node_layouts() {
        let (_harness, handle, canvas) = start_project().await;
        let shot_xml = "<image-gen id=\"shot\" name=\"Opening Shot\">\n  <params model=\"image-preview\" provider=\"studio\" />\n  <prompt>Neon rain.</prompt>\n</image-gen>\n";
        write_new(&handle, "canvases/main/nodes/shot.xml", shot_xml).await;
        handle
            .refresh_semantic_snapshot()
            .await
            .expect("refresh snapshot");
        let main_json = r#"{"openflowCanvas":true,"version":3,"id":"main","name":"Canvas Test","layout":{"shot":{"position":{"x":120,"y":240},"size":{"width":360,"height":420},"collapsed":true}},"nodes":[{"id":"note-1","type":"note","position":{"x":10,"y":20},"data":{"text":"keep"}}]}"#;
        overwrite_canvas(&handle, "canvases/main/canvas.json", main_json).await;
        handle
            .refresh_semantic_snapshot()
            .await
            .expect("refresh snapshot after layout");
        let duplicated = handle
            .duplicate_semantic_canvas(&canvas, "Duplicated Scene", CancellationToken::new())
            .await
            .expect("duplicate semantic canvas");
        let shot_id = NodeId::parse("shot").expect("shot node id");
        let layout = duplicated
            .document()
            .layout(&shot_id)
            .expect("preserved generation node layout");
        assert_eq!(
            layout.position(),
            canvas::Point::new(120.0, 240.0).expect("point")
        );
        assert_eq!(
            layout.size(),
            Some(canvas::Size::new(360.0, 420.0).expect("size"))
        );
        assert!(layout.collapsed());
        assert_eq!(duplicated.document().nodes().len(), 1);
    }
}
