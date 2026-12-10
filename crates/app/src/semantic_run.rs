#![expect(
    dead_code,
    reason = "the semantic generation parts implement these interfaces during task 3C"
)]

use std::collections::BTreeMap;
use std::sync::Arc;

use agent::ModelSelection;
use project_model::{
    BoundSlot, CompilePlan, Diagnostic, PromptPart, SelectorValue, SlotTransform, SymbolId,
    TypedParams,
};
use providers::{MediaRequest, MediaType, PriceRequest, TextRequest};
use types::{CancellationToken, RunId, TaskId};
use workspace::{FileRevision, Workspace, WorkspacePath};

use crate::*;

pub(crate) fn generation_not_ready() -> AppError {
    crate::app_error("generation.not_ready")
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct SemanticReadToken {
    snapshot_version: u64,
    watch_generation: u64,
}

impl SemanticReadToken {
    pub fn new(snapshot_version: u64, watch_generation: u64) -> Self {
        Self {
            snapshot_version,
            watch_generation,
        }
    }

    pub fn snapshot_version(self) -> u64 {
        self.snapshot_version
    }

    pub fn watch_generation(self) -> u64 {
        self.watch_generation
    }
}

#[derive(Clone)]
pub struct SemanticRunScope {
    epoch: ProjectEpoch,
    runtime_id: u64,
    workspace: Workspace,
    read_token: SemanticReadToken,
    snapshot: Arc<SemanticSnapshot>,
}

impl SemanticRunScope {
    pub fn new(
        epoch: ProjectEpoch,
        runtime_id: u64,
        workspace: Workspace,
        read_token: SemanticReadToken,
        snapshot: Arc<SemanticSnapshot>,
    ) -> Self {
        Self {
            epoch,
            runtime_id,
            workspace,
            read_token,
            snapshot,
        }
    }

    pub fn epoch(&self) -> &ProjectEpoch {
        &self.epoch
    }

    pub fn runtime_id(&self) -> u64 {
        self.runtime_id
    }

    pub fn workspace(&self) -> &Workspace {
        &self.workspace
    }

    pub fn read_token(&self) -> SemanticReadToken {
        self.read_token
    }

    pub fn snapshot(&self) -> &Arc<SemanticSnapshot> {
        &self.snapshot
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SemanticFileBaseline {
    path: WorkspacePath,
    revision: Option<FileRevision>,
    digest: Option<String>,
}

impl SemanticFileBaseline {
    pub fn new(
        path: WorkspacePath,
        revision: Option<FileRevision>,
        digest: Option<String>,
    ) -> Self {
        Self {
            path,
            revision,
            digest,
        }
    }

    pub fn absent(path: WorkspacePath) -> Self {
        Self {
            path,
            revision: None,
            digest: None,
        }
    }

    pub fn path(&self) -> &WorkspacePath {
        &self.path
    }

    pub fn revision(&self) -> Option<&FileRevision> {
        self.revision.as_ref()
    }

    pub fn digest(&self) -> Option<&str> {
        self.digest.as_deref()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SemanticMediaRange {
    start_milliseconds: u64,
    end_milliseconds: u64,
}

impl SemanticMediaRange {
    pub fn new(start_milliseconds: u64, end_milliseconds: u64) -> Option<Self> {
        if end_milliseconds <= start_milliseconds {
            return None;
        }
        Some(Self {
            start_milliseconds,
            end_milliseconds,
        })
    }

    pub fn start_milliseconds(self) -> u64 {
        self.start_milliseconds
    }

    pub fn end_milliseconds(self) -> u64 {
        self.end_milliseconds
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SemanticMediaSource {
    path: WorkspacePath,
    revision: FileRevision,
    selector: Option<SelectorValue>,
    transform: SlotTransform,
    media_type: MediaType,
    digest: Option<String>,
    time_range: Option<SemanticMediaRange>,
}

impl SemanticMediaSource {
    pub fn new(
        path: WorkspacePath,
        revision: FileRevision,
        selector: Option<SelectorValue>,
        transform: SlotTransform,
        media_type: MediaType,
    ) -> Self {
        Self {
            path,
            revision,
            selector,
            transform,
            media_type,
            digest: None,
            time_range: None,
        }
    }

    pub fn with_digest(mut self, digest: impl Into<String>) -> Self {
        self.digest = Some(digest.into());
        self
    }

    pub fn with_time_range(mut self, time_range: SemanticMediaRange) -> Self {
        self.time_range = Some(time_range);
        self
    }

    pub fn path(&self) -> &WorkspacePath {
        &self.path
    }

    pub fn revision(&self) -> &FileRevision {
        &self.revision
    }

    pub fn selector(&self) -> Option<SelectorValue> {
        self.selector
    }

    pub fn transform(&self) -> SlotTransform {
        self.transform
    }

    pub fn media_type(&self) -> MediaType {
        self.media_type
    }

    pub fn digest(&self) -> Option<&str> {
        self.digest.as_deref()
    }

    pub fn time_range(&self) -> Option<SemanticMediaRange> {
        self.time_range
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RenderInputs {
    prompt: Vec<PromptPart>,
    slots: Vec<BoundSlot>,
    parameters: TypedParams,
    media_sources: Vec<SemanticMediaSource>,
}

impl RenderInputs {
    pub fn new(
        prompt: Vec<PromptPart>,
        slots: Vec<BoundSlot>,
        parameters: TypedParams,
        media_sources: Vec<SemanticMediaSource>,
    ) -> Self {
        Self {
            prompt,
            slots,
            parameters,
            media_sources,
        }
    }

    pub fn prompt(&self) -> &[PromptPart] {
        &self.prompt
    }

    pub fn slots(&self) -> &[BoundSlot] {
        &self.slots
    }

    pub fn parameters(&self) -> &TypedParams {
        &self.parameters
    }

    pub fn media_sources(&self) -> &[SemanticMediaSource] {
        &self.media_sources
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SemanticProviderIdentity {
    provider_id: String,
    adapter_identity: String,
    connection_revision: String,
}

impl SemanticProviderIdentity {
    pub fn new(
        provider_id: impl Into<String>,
        adapter_identity: impl Into<String>,
        connection_revision: impl Into<String>,
    ) -> Self {
        Self {
            provider_id: provider_id.into(),
            adapter_identity: adapter_identity.into(),
            connection_revision: connection_revision.into(),
        }
    }

    pub fn provider_id(&self) -> &str {
        &self.provider_id
    }

    pub fn adapter_identity(&self) -> &str {
        &self.adapter_identity
    }

    pub fn connection_revision(&self) -> &str {
        &self.connection_revision
    }
}

#[derive(Clone, Debug)]
pub struct PreparedSemanticRequest {
    plan: CompilePlan,
    render_inputs: RenderInputs,
    fingerprint: String,
    provider: SemanticProviderIdentity,
    price_request: Option<PriceRequest>,
}

impl PreparedSemanticRequest {
    pub fn new(
        plan: CompilePlan,
        render_inputs: RenderInputs,
        fingerprint: impl Into<String>,
        provider: SemanticProviderIdentity,
        price_request: Option<PriceRequest>,
    ) -> Self {
        Self {
            plan,
            render_inputs,
            fingerprint: fingerprint.into(),
            provider,
            price_request,
        }
    }

    pub fn plan(&self) -> &CompilePlan {
        &self.plan
    }

    pub fn render_inputs(&self) -> &RenderInputs {
        &self.render_inputs
    }

    pub fn fingerprint(&self) -> &str {
        &self.fingerprint
    }

    pub fn provider(&self) -> &SemanticProviderIdentity {
        &self.provider
    }

    pub fn price_request(&self) -> Option<PriceRequest> {
        self.price_request.clone()
    }
}

#[derive(Clone, Debug)]
#[expect(
    clippy::large_enum_variant,
    reason = "the prepared request carries the compiled plan it was produced from"
)]
pub enum PreparedSemanticGeneration {
    Invalid(Vec<Diagnostic>),
    Ready(PreparedSemanticRequest),
}

#[derive(Clone, Debug)]
#[expect(
    clippy::large_enum_variant,
    reason = "provider requests carry the protocol request that will be submitted"
)]
pub enum SemanticProviderRequest {
    Media {
        request: MediaRequest,
        identity: SemanticProviderIdentity,
    },
    Text {
        request: TextRequest,
        selection: ModelSelection,
    },
}

impl SemanticProviderRequest {
    pub fn media_request(&self) -> Option<&MediaRequest> {
        match self {
            Self::Media { request, .. } => Some(request),
            Self::Text { .. } => None,
        }
    }

    pub fn text_request(&self) -> Option<&TextRequest> {
        match self {
            Self::Text { request, .. } => Some(request),
            Self::Media { .. } => None,
        }
    }

    pub fn provider_identity(&self) -> Option<&SemanticProviderIdentity> {
        match self {
            Self::Media { identity, .. } => Some(identity),
            Self::Text { .. } => None,
        }
    }

    pub fn model_selection(&self) -> Option<&ModelSelection> {
        match self {
            Self::Text { selection, .. } => Some(selection),
            Self::Media { .. } => None,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct SemanticPriceAuthorization {
    per_node_maximums: BTreeMap<SymbolId, Option<f64>>,
    cumulative_cap: Option<f64>,
    authorized_at_milliseconds: u64,
    expires_at_milliseconds: Option<u64>,
}

impl SemanticPriceAuthorization {
    pub(crate) fn new(
        per_node_maximums: BTreeMap<SymbolId, Option<f64>>,
        cumulative_cap: Option<f64>,
        authorized_at_milliseconds: u64,
        expires_at_milliseconds: Option<u64>,
    ) -> Self {
        Self {
            per_node_maximums,
            cumulative_cap,
            authorized_at_milliseconds,
            expires_at_milliseconds,
        }
    }

    pub(crate) fn per_node_maximums(&self) -> &BTreeMap<SymbolId, Option<f64>> {
        &self.per_node_maximums
    }

    pub(crate) fn cumulative_cap(&self) -> Option<f64> {
        self.cumulative_cap
    }

    pub(crate) fn authorized_at_milliseconds(&self) -> u64 {
        self.authorized_at_milliseconds
    }

    pub(crate) fn expires_at_milliseconds(&self) -> Option<u64> {
        self.expires_at_milliseconds
    }
}

#[derive(Clone, Debug)]
pub(crate) struct RunQuoteBinding {
    targets: Vec<SymbolId>,
    closure: Vec<SymbolId>,
    edges: BTreeMap<SymbolId, Vec<SymbolId>>,
    source_revisions: BTreeMap<WorkspacePath, FileRevision>,
    output_baselines: BTreeMap<SymbolId, SemanticFileBaseline>,
    schema_revisions: BTreeMap<SymbolId, String>,
    connection_revisions: BTreeMap<String, String>,
    price_authorization: Option<SemanticPriceAuthorization>,
}

impl RunQuoteBinding {
    #[expect(
        clippy::too_many_arguments,
        reason = "the quote binding records each independent frozen input of the run plan"
    )]
    pub(crate) fn new(
        targets: Vec<SymbolId>,
        closure: Vec<SymbolId>,
        edges: BTreeMap<SymbolId, Vec<SymbolId>>,
        source_revisions: BTreeMap<WorkspacePath, FileRevision>,
        output_baselines: BTreeMap<SymbolId, SemanticFileBaseline>,
        schema_revisions: BTreeMap<SymbolId, String>,
        connection_revisions: BTreeMap<String, String>,
        price_authorization: Option<SemanticPriceAuthorization>,
    ) -> Self {
        Self {
            targets,
            closure,
            edges,
            source_revisions,
            output_baselines,
            schema_revisions,
            connection_revisions,
            price_authorization,
        }
    }

    pub(crate) fn targets(&self) -> &[SymbolId] {
        &self.targets
    }

    pub(crate) fn closure(&self) -> &[SymbolId] {
        &self.closure
    }

    pub(crate) fn edges(&self) -> &BTreeMap<SymbolId, Vec<SymbolId>> {
        &self.edges
    }

    pub(crate) fn source_revisions(&self) -> &BTreeMap<WorkspacePath, FileRevision> {
        &self.source_revisions
    }

    pub(crate) fn output_baselines(&self) -> &BTreeMap<SymbolId, SemanticFileBaseline> {
        &self.output_baselines
    }

    pub(crate) fn schema_revisions(&self) -> &BTreeMap<SymbolId, String> {
        &self.schema_revisions
    }

    pub(crate) fn connection_revisions(&self) -> &BTreeMap<String, String> {
        &self.connection_revisions
    }

    pub(crate) fn price_authorization(&self) -> Option<&SemanticPriceAuthorization> {
        self.price_authorization.as_ref()
    }
}

#[derive(Clone, Debug)]
pub(crate) struct SemanticAttempt {
    run_id: RunId,
    attempt_id: TaskId,
    node: SymbolId,
    fingerprint: String,
    approved_quote: RunQuote,
    source_baselines: Vec<SemanticFileBaseline>,
    output_baselines: Vec<SemanticFileBaseline>,
}

impl SemanticAttempt {
    pub(crate) fn new(
        run_id: RunId,
        attempt_id: TaskId,
        node: SymbolId,
        fingerprint: impl Into<String>,
        approved_quote: RunQuote,
        source_baselines: Vec<SemanticFileBaseline>,
        output_baselines: Vec<SemanticFileBaseline>,
    ) -> Self {
        Self {
            run_id,
            attempt_id,
            node,
            fingerprint: fingerprint.into(),
            approved_quote,
            source_baselines,
            output_baselines,
        }
    }

    pub(crate) fn run_id(&self) -> &RunId {
        &self.run_id
    }

    pub(crate) fn attempt_id(&self) -> &TaskId {
        &self.attempt_id
    }

    pub(crate) fn node(&self) -> &SymbolId {
        &self.node
    }

    pub(crate) fn fingerprint(&self) -> &str {
        &self.fingerprint
    }

    pub(crate) fn approved_quote(&self) -> &RunQuote {
        &self.approved_quote
    }

    pub(crate) fn source_baselines(&self) -> &[SemanticFileBaseline] {
        &self.source_baselines
    }

    pub(crate) fn output_baselines(&self) -> &[SemanticFileBaseline] {
        &self.output_baselines
    }
}

impl AppHandle {
    pub(crate) async fn execute_semantic_generation(
        &self,
        _scope: &SemanticRunScope,
        _attempt: SemanticAttempt,
        _request: SemanticProviderRequest,
        _cancel: CancellationToken,
    ) -> Result<Vec<CandidateTake>, AppError> {
        Err(generation_not_ready())
    }
}
