use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::future::Future;
use std::sync::{Arc, Mutex as StdMutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::prompt_translation::PromptTranslation;
use crate::tasks::TaskDescriptor;
use crate::*;
use project_model::{
    CompilePlan, CompileResult, Diagnostic, DiagnosticCode, DiagnosticError, NodeKey, PromptPart,
    SelectorValue, Severity, SkipReason, SkippedNode, SymbolCategory, SymbolId, SymbolScope,
    batch_recipe_media_paths, compute_batch_recipe_fingerprint, inherited_generation_model,
    plan_run_in,
};
use providers::{
    MediaCheckpoint, MediaClient, MediaRequest, MediaType, PriceRequest, ProviderPrice,
    TaskCheckpointSink,
};
use tokio::time::Instant;
use types::{CancellationToken, RunId, TaskId};
use workspace::{FileRevision, Workspace, WorkspaceError, WorkspacePath};

const SEMANTIC_MAX_CONCURRENCY: usize = 4;
const SEMANTIC_QUOTE_TTL_MILLIS: u64 = 10 * 60 * 1000;
const ADMITTED_QUOTE_LIMIT: usize = 512;
const QUOTE_TIMEOUT: Duration = Duration::from_secs(8);
const QUOTE_SUCCESS_TTL: Duration = Duration::from_secs(30);
const QUOTE_FAILURE_TTL: Duration = Duration::from_secs(5);
const QUOTE_CACHE_LIMIT: usize = 500;

#[derive(Default)]
pub(crate) struct QuoteCache {
    entries: HashMap<String, CachedQuote>,
}

struct CachedQuote {
    price: Option<ProviderPrice>,
    success: bool,
    at: Instant,
}

impl QuoteCache {
    fn get(&self, key: &str) -> Option<Option<ProviderPrice>> {
        let entry = self.entries.get(key)?;
        let ttl = if entry.success {
            QUOTE_SUCCESS_TTL
        } else {
            QUOTE_FAILURE_TTL
        };
        if entry.at.elapsed() > ttl {
            return None;
        }
        Some(entry.price.clone())
    }

    fn insert(&mut self, key: String, price: Option<ProviderPrice>, success: bool) {
        if self.entries.len() >= QUOTE_CACHE_LIMIT && !self.entries.contains_key(&key) {
            self.entries.clear();
        }
        self.entries.insert(
            key,
            CachedQuote {
                price,
                success,
                at: Instant::now(),
            },
        );
    }
}

async fn price_cached(
    app: &AppHandle,
    client: &MediaClient,
    price_request: PriceRequest,
    cache_key: String,
    fresh: bool,
    cancel: CancellationToken,
) -> Result<Option<ProviderPrice>, AppError> {
    if !fresh
        && let Some(price) = app
            .0
            .quote_cache
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(&cache_key)
    {
        return Ok(price);
    }
    let result = tokio::time::timeout(QUOTE_TIMEOUT, client.price(price_request, cancel))
        .await
        .map_err(|_| app_error("providers.network"))?
        .map_err(AppError::from);
    let (price, success) = match result {
        Ok(price) => (price, true),
        Err(error) => {
            if error.code().as_str() != "app.cancelled" {
                app.0
                    .quote_cache
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .insert(cache_key, None, false);
            }
            return Err(error);
        }
    };
    app.0
        .quote_cache
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .insert(cache_key, price.clone(), success);
    Ok(price)
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CompiledPromptPart {
    Text(String),
    Slot {
        index: usize,
        source: String,
        required: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct CompiledPrompt {
    text: String,
    parts: Vec<CompiledPromptPart>,
}

impl CompiledPrompt {
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn parts(&self) -> &[CompiledPromptPart] {
        &self.parts
    }
}

pub fn compiled_prompt(plan: &CompilePlan) -> CompiledPrompt {
    let rendered = plan.rendered_prompt();
    let mut text = String::new();
    let mut parts = Vec::new();
    for part in plan.prompt() {
        match part {
            PromptPart::Text(value) => {
                if rendered.is_none() {
                    text.push_str(value);
                }
                parts.push(CompiledPromptPart::Text(value.clone()));
            }
            PromptPart::Slot(index) => {
                let slot = plan.slots().iter().find(|slot| slot.index() == *index);
                let source = slot
                    .map(|slot| slot.source().identity())
                    .unwrap_or_default();
                let required = slot.is_some_and(|slot| slot.required());
                if rendered.is_none() {
                    text.push_str(&format!("{{{{slot:{index}:{source}}}}}"));
                }
                parts.push(CompiledPromptPart::Slot {
                    index: *index,
                    source,
                    required,
                });
            }
            _ => {}
        }
    }
    if let Some(rendered) = rendered {
        text = rendered.to_owned();
    }
    CompiledPrompt { text, parts }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct SemanticReadToken {
    snapshot_version: u64,
    watch_generation: u64,
}

impl SemanticReadToken {
    pub(crate) fn new(snapshot_version: u64, watch_generation: u64) -> Self {
        Self {
            snapshot_version,
            watch_generation,
        }
    }

    pub(crate) fn snapshot_version(self) -> u64 {
        self.snapshot_version
    }

    pub(crate) fn watch_generation(self) -> u64 {
        self.watch_generation
    }
}

#[derive(Clone)]
#[non_exhaustive]
pub struct SemanticRunScope {
    epoch: ProjectEpoch,
    runtime_id: u64,
    workspace: Workspace,
    read_token: SemanticReadToken,
    snapshot: Arc<SemanticSnapshot>,
}

impl SemanticRunScope {
    pub(crate) fn new(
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

    pub(crate) fn epoch(&self) -> &ProjectEpoch {
        &self.epoch
    }

    pub(crate) fn runtime_id(&self) -> u64 {
        self.runtime_id
    }

    pub(crate) fn workspace(&self) -> &Workspace {
        &self.workspace
    }

    pub(crate) fn read_token(&self) -> SemanticReadToken {
        self.read_token
    }

    pub(crate) fn snapshot(&self) -> &Arc<SemanticSnapshot> {
        &self.snapshot
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SemanticFileBaseline {
    path: WorkspacePath,
    revision: Option<FileRevision>,
    digest: Option<String>,
}

impl SemanticFileBaseline {
    pub(crate) fn new(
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

    pub(crate) fn absent(path: WorkspacePath) -> Self {
        Self {
            path,
            revision: None,
            digest: None,
        }
    }

    pub(crate) fn path(&self) -> &WorkspacePath {
        &self.path
    }

    pub(crate) fn revision(&self) -> Option<&FileRevision> {
        self.revision.as_ref()
    }

    pub(crate) fn digest(&self) -> Option<&str> {
        self.digest.as_deref()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SemanticMediaRange {
    start_milliseconds: u64,
    end_milliseconds: u64,
}

impl SemanticMediaRange {
    pub(crate) fn new(start_milliseconds: u64, end_milliseconds: u64) -> Option<Self> {
        if end_milliseconds <= start_milliseconds {
            return None;
        }
        Some(Self {
            start_milliseconds,
            end_milliseconds,
        })
    }

    pub(crate) fn start_milliseconds(self) -> u64 {
        self.start_milliseconds
    }

    pub(crate) fn end_milliseconds(self) -> u64 {
        self.end_milliseconds
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SemanticMediaSource {
    path: WorkspacePath,
    selector: Option<SelectorValue>,
    media_type: MediaType,
    digest: Option<String>,
    time_range: Option<SemanticMediaRange>,
}

impl SemanticMediaSource {
    pub(crate) fn new(
        path: WorkspacePath,
        selector: Option<SelectorValue>,
        media_type: MediaType,
    ) -> Self {
        Self {
            path,
            selector,
            media_type,
            digest: None,
            time_range: None,
        }
    }

    pub(crate) fn with_digest(mut self, digest: impl Into<String>) -> Self {
        self.digest = Some(digest.into());
        self
    }

    pub(crate) fn with_time_range(mut self, time_range: SemanticMediaRange) -> Self {
        self.time_range = Some(time_range);
        self
    }

    pub(crate) fn path(&self) -> &WorkspacePath {
        &self.path
    }

    pub(crate) fn selector(&self) -> Option<SelectorValue> {
        self.selector
    }

    pub(crate) fn media_type(&self) -> MediaType {
        self.media_type
    }

    pub(crate) fn digest(&self) -> Option<&str> {
        self.digest.as_deref()
    }

    pub(crate) fn time_range(&self) -> Option<SemanticMediaRange> {
        self.time_range
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct RenderInputs {
    media_sources: Vec<SemanticMediaSource>,
}

impl RenderInputs {
    pub(crate) fn new(media_sources: Vec<SemanticMediaSource>) -> Self {
        Self { media_sources }
    }

    pub(crate) fn media_sources(&self) -> &[SemanticMediaSource] {
        &self.media_sources
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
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
#[non_exhaustive]
pub struct PreparedSemanticRequest {
    node: NodeKey,
    plan: CompilePlan,
    render_inputs: RenderInputs,
    fingerprint: String,
    provider: SemanticProviderIdentity,
    price_request: Option<PriceRequest>,
    translation: Option<PromptTranslation>,
}

impl PreparedSemanticRequest {
    pub(crate) fn new(
        node: NodeKey,
        plan: CompilePlan,
        render_inputs: RenderInputs,
        fingerprint: impl Into<String>,
        provider: SemanticProviderIdentity,
        price_request: Option<PriceRequest>,
    ) -> Self {
        Self {
            node,
            plan,
            render_inputs,
            fingerprint: fingerprint.into(),
            provider,
            price_request,
            translation: None,
        }
    }

    pub(crate) fn with_translation(mut self, translation: Option<PromptTranslation>) -> Self {
        self.translation = translation;
        self
    }

    pub(crate) fn translation(&self) -> Option<&PromptTranslation> {
        self.translation.as_ref()
    }

    pub(crate) fn node_key(&self) -> &NodeKey {
        &self.node
    }

    pub(crate) fn plan(&self) -> &CompilePlan {
        &self.plan
    }

    pub(crate) fn render_inputs(&self) -> &RenderInputs {
        &self.render_inputs
    }

    pub(crate) fn fingerprint(&self) -> &str {
        &self.fingerprint
    }

    pub fn legacy_fingerprint(&self) -> &str {
        self.plan.legacy_fingerprint()
    }

    pub(crate) fn provider(&self) -> &SemanticProviderIdentity {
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
#[non_exhaustive]
pub enum PreparedSemanticGeneration {
    Invalid(Vec<Diagnostic>),
    Ready(PreparedSemanticRequest),
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct SemanticProviderRequest {
    pub request: MediaRequest,
    pub identity: SemanticProviderIdentity,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct SemanticPriceAuthorization {
    expires_at_milliseconds: Option<u64>,
}

impl SemanticPriceAuthorization {
    pub(crate) fn new(expires_at_milliseconds: Option<u64>) -> Self {
        Self {
            expires_at_milliseconds,
        }
    }

    pub(crate) fn expires_at_milliseconds(&self) -> Option<u64> {
        self.expires_at_milliseconds
    }
}

#[derive(Clone, Debug)]
pub(crate) struct RunQuoteBinding {
    targets: Vec<NodeKey>,
    closure: Vec<NodeKey>,
    edges: BTreeMap<NodeKey, Vec<NodeKey>>,
    output_baselines: BTreeMap<NodeKey, Vec<SemanticFileBaseline>>,
    schema_revisions: BTreeMap<NodeKey, String>,
    connection_revisions: BTreeMap<String, String>,
    price_authorization: Option<SemanticPriceAuthorization>,
    recipe_fingerprints: BTreeMap<NodeKey, String>,
}

impl RunQuoteBinding {
    pub(crate) fn new(
        targets: Vec<NodeKey>,
        closure: Vec<NodeKey>,
        edges: BTreeMap<NodeKey, Vec<NodeKey>>,
        output_baselines: BTreeMap<NodeKey, Vec<SemanticFileBaseline>>,
        schema_revisions: BTreeMap<NodeKey, String>,
        connection_revisions: BTreeMap<String, String>,
        price_authorization: Option<SemanticPriceAuthorization>,
    ) -> Self {
        Self {
            targets,
            closure,
            edges,
            output_baselines,
            schema_revisions,
            connection_revisions,
            price_authorization,
            recipe_fingerprints: BTreeMap::new(),
        }
    }

    pub(crate) fn with_recipe_fingerprints(
        mut self,
        recipe_fingerprints: BTreeMap<NodeKey, String>,
    ) -> Self {
        self.recipe_fingerprints = recipe_fingerprints;
        self
    }

    pub(crate) fn targets(&self) -> &[NodeKey] {
        &self.targets
    }

    pub(crate) fn closure(&self) -> &[NodeKey] {
        &self.closure
    }

    pub(crate) fn edges(&self) -> &BTreeMap<NodeKey, Vec<NodeKey>> {
        &self.edges
    }

    pub(crate) fn output_baselines(&self) -> &BTreeMap<NodeKey, Vec<SemanticFileBaseline>> {
        &self.output_baselines
    }

    pub(crate) fn schema_revisions(&self) -> &BTreeMap<NodeKey, String> {
        &self.schema_revisions
    }

    pub(crate) fn connection_revisions(&self) -> &BTreeMap<String, String> {
        &self.connection_revisions
    }

    pub(crate) fn price_authorization(&self) -> Option<&SemanticPriceAuthorization> {
        self.price_authorization.as_ref()
    }

    pub(crate) fn recipe_fingerprints(&self) -> &BTreeMap<NodeKey, String> {
        &self.recipe_fingerprints
    }
}

#[derive(Clone, Debug)]
pub(crate) struct SemanticAttempt {
    run_id: RunId,
    attempt_id: TaskId,
    node: NodeKey,
    fingerprint: String,
    legacy_fingerprint: Option<String>,
    approved_quote: RunQuote,
    source_baselines: Vec<SemanticFileBaseline>,
    output_baselines: Vec<SemanticFileBaseline>,
}

impl SemanticAttempt {
    pub(crate) fn new(
        run_id: RunId,
        attempt_id: TaskId,
        node: NodeKey,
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
            legacy_fingerprint: None,
            approved_quote,
            source_baselines,
            output_baselines,
        }
    }

    pub(crate) fn with_legacy_fingerprint(mut self, fingerprint: impl Into<String>) -> Self {
        self.legacy_fingerprint = Some(fingerprint.into());
        self
    }

    pub(crate) fn run_id(&self) -> &RunId {
        &self.run_id
    }

    pub(crate) fn attempt_id(&self) -> &TaskId {
        &self.attempt_id
    }

    pub(crate) fn node(&self) -> &NodeKey {
        &self.node
    }

    pub(crate) fn fingerprint(&self) -> &str {
        &self.fingerprint
    }

    pub(crate) fn legacy_fingerprint(&self) -> Option<&str> {
        self.legacy_fingerprint.as_deref()
    }

    pub(crate) fn matches_recorded(&self, recorded: &str) -> bool {
        self.fingerprint.as_str() == recorded
            || self.legacy_fingerprint.as_deref() == Some(recorded)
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

struct SemanticCheckpointSink;

impl TaskCheckpointSink for SemanticCheckpointSink {
    fn save<'a>(
        &'a self,
        _task_id: &'a TaskId,
        _checkpoint: &'a MediaCheckpoint,
    ) -> crate::PortFuture<'a, Result<(), providers::ProviderError>> {
        Box::pin(async { Ok(()) })
    }
}

struct SemanticLayers {
    scope: SymbolScope,
    layers: Vec<Vec<NodeKey>>,
    skipped: Vec<SkippedNode>,
}

impl SemanticLayers {
    fn skipped_key(&self, skipped: &SkippedNode) -> NodeKey {
        NodeKey::new(self.scope.clone(), skipped.node().clone())
    }

    fn scheduled(&self) -> Vec<NodeKey> {
        self.layers.iter().flatten().cloned().collect()
    }

    fn closure(&self) -> Vec<NodeKey> {
        let mut nodes = BTreeSet::new();
        for node in self.layers.iter().flatten() {
            nodes.insert(node.clone());
        }
        for skipped in &self.skipped {
            nodes.insert(self.skipped_key(skipped));
        }
        nodes.into_iter().collect()
    }
}

static ADMITTED_QUOTES: OnceLock<StdMutex<(HashSet<TaskId>, VecDeque<TaskId>)>> = OnceLock::new();

fn admit_semantic_quote(id: &TaskId) -> bool {
    let holder = ADMITTED_QUOTES.get_or_init(|| StdMutex::new((HashSet::new(), VecDeque::new())));
    let mut state = holder.lock().unwrap_or_else(|error| error.into_inner());
    if !state.0.insert(id.clone()) {
        return false;
    }
    state.1.push_back(id.clone());
    while state.1.len() > ADMITTED_QUOTE_LIMIT {
        if let Some(oldest) = state.1.pop_front() {
            state.0.remove(&oldest);
        }
    }
    true
}

pub fn reject_automatic_cascade_for_agent(mode: CascadeMode) -> Result<CascadeMode, AppError> {
    match mode {
        CascadeMode::Automatic => Err(app_error("app.invalid_parameter")),
        CascadeMode::Single | CascadeMode::StepWithGate => Ok(mode),
    }
}

async fn prompt_translation_route(
    app: &AppHandle,
    scope: &SemanticRunScope,
    node: &NodeKey,
) -> Result<Option<PromptTranslator>, AppError> {
    if app.configured_prompt_translator().is_none() {
        return Ok(None);
    }
    let core = scope.snapshot().core();
    let Some(metadata) = core
        .row_in_scope(node.scope(), node.id().as_str())
        .map(|row| row.generation_prompt_metadata())
        .filter(|metadata| metadata.is_checked())
    else {
        return Ok(None);
    };
    let schema = app.semantic_node_schema_in_scope(scope, node).await?;
    Ok(schema.and_then(|schema| {
        app.prompt_translator_for(
            schema.prompt_policy(),
            metadata.keeps_language_for(schema.provider(), schema.model()),
        )
    }))
}

async fn semantic_recipe_fingerprint(
    app: &AppHandle,
    scope: &SemanticRunScope,
    node: &NodeKey,
    in_batch: &BTreeSet<NodeKey>,
    cancel: &CancellationToken,
) -> Result<Option<String>, AppError> {
    let snapshot = scope.snapshot();
    let core = snapshot.core();
    let Some(recipe) = compute_batch_recipe_fingerprint(core, node, in_batch) else {
        return Ok(None);
    };
    let mut parts = vec![recipe];
    if let Some(selection) =
        inherited_generation_model(core, node, snapshot.manifest().model_defaults())
    {
        parts.push(selection.provider().to_owned());
        parts.push(selection.model().to_owned());
    }
    if let Some(translator) = prompt_translation_route(app, scope, node).await? {
        parts.extend([
            "prompt-translation".to_owned(),
            translator.provider_id,
            translator.model_id,
            translator.connection_revision,
        ]);
    }
    for path in batch_recipe_media_paths(core, node, in_batch) {
        let content = match recipe_media_digest(scope, &path, cancel).await {
            Ok(digest) => digest,
            Err(error) if error.code().as_str() == "app.cancelled" => return Err(error),
            Err(error) => error.code().as_str().to_owned(),
        };
        parts.push(path);
        parts.push(content);
    }
    let mut hasher = blake3::Hasher::new();
    for part in &parts {
        hasher.update(&(part.len() as u64).to_le_bytes());
        hasher.update(part.as_bytes());
    }
    Ok(Some(hasher.finalize().to_hex().to_string()))
}

async fn recipe_media_digest(
    scope: &SemanticRunScope,
    path: &str,
    cancel: &CancellationToken,
) -> Result<String, AppError> {
    let path = WorkspacePath::parse(path)?;
    let baseline = output_baseline(scope, &path, cancel).await?;
    Ok(baseline.digest().unwrap_or_default().to_owned())
}

async fn ensure_recipe_current(
    app: &AppHandle,
    quote: &RunQuote,
    scope: &SemanticRunScope,
    node: &NodeKey,
    in_batch: &BTreeSet<NodeKey>,
    cancel: &CancellationToken,
) -> Result<(), AppError> {
    let current = semantic_recipe_fingerprint(app, scope, node, in_batch, cancel).await?;
    if quote.binding().recipe_fingerprints().get(node) != current.as_ref() {
        return Err(app_error("project_model.stale_plan"));
    }
    Ok(())
}

fn now_milliseconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

fn plan_diagnostic_error(diagnostic: Diagnostic) -> AppError {
    let mut builder = AppError::builder(ErrorCode::from_static(plan_diagnostic_code(
        diagnostic.code().as_str(),
    )));
    if let Some(field) = diagnostic.field() {
        builder = builder.param("field", field);
    }
    if let Some(expected) = diagnostic.expected() {
        builder = builder.param("expected", expected);
    }
    builder.build()
}

fn plan_diagnostic_code(code: &'static str) -> &'static str {
    let bare = code.strip_prefix("project_model.").unwrap_or(code);
    match bare {
        "dependency_cycle" => "project_model.dependency_cycle",
        "duplicate_id" => "project_model.duplicate_id",
        "output_owner_conflict" => "project_model.output_owner_conflict",
        "ref.root_missing" => "project_model.ref.root_missing",
        "invalid_xml" => "project_model.invalid_xml",
        "invalid_manifest" => "project_model.invalid_manifest",
        "invalid_schema" => "project_model.invalid_schema",
        "identity.invalid_alias" => "project_model.identity.invalid_alias",
        "identity.duplicate_search_name" => "project_model.identity.duplicate_search_name",
        "xml.unknown_attribute" => "project_model.xml.unknown_attribute",
        "entity.default_variant_missing" => "project_model.entity.default_variant_missing",
        "entity.default_variant_duplicate" => "project_model.entity.default_variant_duplicate",
        "manifest.unknown_key" => "project_model.manifest.unknown_key",
        "manifest.required_field" => "project_model.manifest.required_field",
        "manifest.invalid_value" => "project_model.manifest.invalid_value",
        "manifest.unsupported_version" => "project_model.manifest.unsupported_version",
        "manifest.model_pair" => "project_model.manifest.model_pair",
        "invalid_markdown" => "project_model.invalid_markdown",
        "upstream_source_invalid" => "project_model.upstream_source_invalid",
        "generation.invalid_creative_default" => "project_model.generation.invalid_creative_default",
        "missing_output" => "project_model.missing_output",
        "model_unavailable" => "project_model.model_unavailable",
        "invalid_parameter" => "project_model.invalid_parameter",
        "required_slot_unavailable" => "project_model.required_slot_unavailable",
        "unsupported_input_role" => "project_model.unsupported_input_role",
        "incompatible_input_media" => "project_model.incompatible_input_media",
        "upstream_output_pending" => "project_model.upstream_output_pending",
        "mutually_exclusive_roles" => "project_model.mutually_exclusive_roles",
        "limit_exceeded" => "project_model.limit_exceeded",
        "implicit_slot_dropped" => "project_model.implicit_slot_dropped",
        "no_variant_media" => "project_model.no_variant_media",
        "stale_plan" => "project_model.stale_plan",
        "manifest.identity_changed" => "project_model.manifest.identity_changed",
        "manifest.read_only_field" => "project_model.manifest.read_only_field",
        _ if code.starts_with("project_model.") => code,
        _ => "project_model.invalid_parameter",
    }
}

fn provider_schema_diagnostic_code(raw: &str) -> Option<DiagnosticCode> {
    match raw {
        "providers.parameter_invalid" => Some(DiagnosticCode::new("providers.parameter_invalid")),
        "providers.parameter_unknown" => Some(DiagnosticCode::new("providers.parameter_unknown")),
        "providers.parameter_missing" => Some(DiagnosticCode::new("providers.parameter_missing")),
        "providers.parameter_combination" => {
            Some(DiagnosticCode::new("providers.parameter_combination"))
        }
        "providers.parameter_invalid_default" => {
            Some(DiagnosticCode::new("providers.parameter_invalid_default"))
        }
        "providers.schema_unavailable" => {
            Some(DiagnosticCode::new("providers.schema_unavailable"))
        }
        "providers.slot_unavailable" => Some(DiagnosticCode::new("providers.slot_unavailable")),
        "providers.slot_count" => Some(DiagnosticCode::new("providers.slot_count")),
        "providers.slot_media_type" => Some(DiagnosticCode::new("providers.slot_media_type")),
        "providers.negative_prompt_unsupported" => {
            Some(DiagnosticCode::new("providers.negative_prompt_unsupported"))
        }
        "providers.mutually_exclusive_roles" => {
            Some(DiagnosticCode::new("providers.mutually_exclusive_roles"))
        }
        _ => None,
    }
}

fn diagnostic_from_error(error: &AppError) -> Diagnostic {
    let raw = error.code().as_str();
    let bare = raw.strip_prefix("project_model.").unwrap_or(raw);
    let code = if let Some(code) = provider_schema_diagnostic_code(raw) {
        code
    } else {
        match bare {
            "stale_plan" => DiagnosticCode::STALE_PLAN,
            "model_unavailable" => DiagnosticCode::MODEL_UNAVAILABLE,
            "required_slot_unavailable" => DiagnosticCode::REQUIRED_SLOT_UNAVAILABLE,
            "providers.mutually_exclusive_roles" | "mutually_exclusive_roles" => {
                DiagnosticCode::MUTUALLY_EXCLUSIVE_ROLES
            }
            "revision_conflict" => DiagnosticCode::new("revision_conflict"),
            "media_purged" => DiagnosticCode::new("media_purged"),
            _ if raw.starts_with("project_model.")
                || !raw.contains('.')
                || raw == "app.invalid_parameter"
                || error_param(error, "parameter").is_some() =>
            {
                DiagnosticCode::INVALID_PARAMETER
            }
            _ => DiagnosticCode::RUN_FAILURE,
        }
    };
    let mut diagnostic = Diagnostic::new(code, Severity::Error, 0..0, String::new());
    if let Some(field) = error_param(error, "field").or_else(|| error_param(error, "parameter")) {
        diagnostic = diagnostic.with_field(field);
    }
    if let Some(label) = error_param(error, "label") {
        diagnostic = diagnostic.with_label(label);
    }
    if let Some(value) = error_param(error, "value") {
        diagnostic = diagnostic.with_value(value);
    }
    if let Some(allowed_values) = error_param(error, "allowed_values") {
        diagnostic = diagnostic.with_allowed_values(
            allowed_values
                .split(", ")
                .map(str::to_owned)
                .collect::<Vec<_>>(),
        );
    }
    if let Some(expected) = error_param(error, "expected") {
        diagnostic = diagnostic.with_expected(expected);
    }
    if code == DiagnosticCode::RUN_FAILURE {
        let mut failure = DiagnosticError::new(raw);
        if let Some(detail_key) = error_param(error, "detail_key") {
            failure = failure.with_detail_key(detail_key);
        }
        if let Some(domain_code) = error_param(error, "domain_code") {
            failure = failure.with_domain_code(domain_code);
        }
        if let Some(external_message) = error.external_message() {
            failure = failure.with_external_message(external_message.as_str());
        }
        diagnostic = diagnostic.with_error(failure);
    }
    diagnostic
}

fn error_param(error: &AppError, key: &str) -> Option<String> {
    match error.params().get(key)? {
        ParamValue::Text(text) => Some(text.clone()),
        ParamValue::Integer(value) => Some(value.to_string()),
        ParamValue::Bool(value) => Some(value.to_string()),
        _ => None,
    }
}

fn normalize_price(price: Option<ProviderPrice>) -> Option<ProviderPrice> {
    price.filter(|price| match price.total_amount {
        Some(total) => total.is_finite() && total >= 0.0,
        None => true,
    })
}

fn is_pending_upstream(diagnostics: &[Diagnostic]) -> bool {
    let mut pending = false;
    for diagnostic in diagnostics {
        match diagnostic.code().as_str() {
            "missing_output"
            | "project_model.missing_output"
            | "upstream_output_pending"
            | "project_model.upstream_output_pending" => pending = true,
            _ if diagnostic.has_error() => return false,
            _ => {}
        }
    }
    pending
}

fn quote_state(price: Option<ProviderPrice>) -> RunQuoteState {
    match price {
        Some(price) => RunQuoteState::Known(price),
        None => RunQuoteState::Unknown,
    }
}

fn semantic_price_cache_key(
    identity: &SemanticProviderIdentity,
    request: &PriceRequest,
) -> Result<String, AppError> {
    let kind = match request.kind {
        Some(media_type) => format!("{media_type:?}"),
        None => String::new(),
    };
    let mut key = format!(
        "semantic|{}|{}|{}|{}|{}|",
        identity.provider_id(),
        identity.adapter_identity(),
        request.model,
        kind,
        identity.connection_revision()
    );
    key.push_str(
        &serde_json::to_string(&request.parameters).map_err(|_| app_error("app.worker_failed"))?,
    );
    for (name, references) in &request.references {
        for reference in references {
            key.push_str(&format!(
                "|{name}:{}:{}:{:?}:{:?}:{:?}:{:?}",
                reference.mime_type,
                reference.size_bytes,
                reference.width,
                reference.height,
                reference.duration,
                reference.frame_rate
            ));
        }
    }
    Ok(key)
}

fn price_authorization() -> SemanticPriceAuthorization {
    let authorized_at = now_milliseconds();
    SemanticPriceAuthorization::new(Some(
        authorized_at.saturating_add(SEMANTIC_QUOTE_TTL_MILLIS),
    ))
}

fn requoted_quote(quote: &RunQuote, node: &NodeKey, state: RunQuoteState) -> RunQuote {
    let entries = quote
        .entries()
        .iter()
        .map(|entry| {
            if entry.node() == node {
                RunQuoteEntry::new(
                    entry.node().clone(),
                    entry.reason(),
                    entry.version(),
                    state.clone(),
                )
                .with_diagnostics(entry.diagnostics().to_vec())
            } else {
                entry.clone()
            }
        })
        .collect::<Vec<_>>();
    let authorization = price_authorization();
    let binding = quote.binding();
    let binding = RunQuoteBinding::new(
        binding.targets().to_vec(),
        binding.closure().to_vec(),
        binding.edges().clone(),
        binding.output_baselines().clone(),
        binding.schema_revisions().clone(),
        binding.connection_revisions().clone(),
        Some(authorization),
    )
    .with_recipe_fingerprints(binding.recipe_fingerprints().clone());
    RunQuote::new(
        quote.id().clone(),
        quote.epoch().clone(),
        quote.snapshot_version(),
        quote.layers().to_vec(),
        entries,
        binding,
    )
}

fn failed_outcome(node: &NodeKey, error: &AppError) -> SemanticRunOutcome {
    SemanticRunOutcome::new(node.clone(), RunDisposition::Failed)
        .with_diagnostics(vec![diagnostic_from_error(error)])
}

fn cancelled_outcome(node: &NodeKey) -> SemanticRunOutcome {
    SemanticRunOutcome::new(node.clone(), RunDisposition::Cancelled)
}

fn semantic_task_terminal_state<T>(outcome: &Result<T, AppError>) -> TaskState {
    match outcome {
        Ok(_) => TaskState::Succeeded,
        Err(error) if error.code().as_str() == "app.cancelled" => TaskState::Cancelled,
        Err(error) => TaskState::Failed(error.clone()),
    }
}

fn run_semantic_task_terminal_state(outcome: &Result<RunSummary, AppError>) -> TaskState {
    match outcome {
        Ok(summary) => {
            if summary
                .outcomes()
                .iter()
                .any(|outcome| outcome.disposition() == RunDisposition::ResultUnknown)
            {
                TaskState::Failed(app_error("providers.result_unknown"))
            } else if summary
                .outcomes()
                .iter()
                .any(|outcome| outcome.disposition() == RunDisposition::Cancelled)
            {
                TaskState::Cancelled
            } else {
                TaskState::Succeeded
            }
        }
        Err(_) => semantic_task_terminal_state(outcome),
    }
}

impl AppHandle {
    pub(crate) fn capture_semantic_scope(&self) -> Result<SemanticRunScope, AppError> {
        let semantic = self.semantic_project()?;
        let (workspace, _) = self.semantic_workspace()?;
        let snapshot = semantic.snapshot();
        let read_token = SemanticReadToken::new(snapshot.version(), semantic.watch_generation());
        Ok(SemanticRunScope::new(
            semantic.epoch().clone(),
            semantic.epoch().session(),
            workspace,
            read_token,
            snapshot,
        ))
    }

    fn spawn_semantic_task<T, F, Fut>(
        &self,
        task_type: TaskType,
        name: &'static str,
        work: F,
        classify: fn(&Result<T, AppError>) -> TaskState,
    ) -> Result<TaskHandle<T>, AppError>
    where
        T: Send + 'static,
        F: FnOnce(AppHandle, TaskId, u64, CancellationToken) -> Fut + Send + 'static,
        Fut: Future<Output = Result<T, AppError>> + Send + 'static,
    {
        self.state().available()?;
        let (project_id, project_name) = {
            let state = self.state();
            let project = state.project()?;
            (project.id, project.summary.name().to_owned())
        };
        let descriptor = TaskDescriptor::new(task_type)
            .named(name)
            .with_source(TaskSource::project(project_id, project_name));
        let registration = self.register_task_with(
            TaskId::new(),
            Some(project_id),
            TaskState::Queued,
            descriptor,
            None,
        );
        let (result_tx, result_rx) = tokio::sync::oneshot::channel();
        let handle = self.make_task_handle(&registration, result_rx);
        let app = self.clone();
        let task_id = registration.task_id.clone();
        let execution_id = registration.execution_id;
        let cancel = registration.cancel.clone();
        self.0.runtime.spawn(async move {
            let outcome = work(app.clone(), task_id.clone(), execution_id, cancel).await;
            let terminal = classify(&outcome);
            app.finish_task_execution(&task_id, execution_id, terminal);
            drop(result_tx.send(outcome));
        });
        Ok(handle)
    }

    async fn preview_compilation_inner(
        &self,
        node: NodeKey,
        cancel: CancellationToken,
    ) -> Result<CompileResult, AppError> {
        self.flush_project_edits().await?;
        let scope = self.capture_semantic_scope()?;
        let Some(row) = scope
            .snapshot()
            .core()
            .row_in_scope(node.scope(), node.id().as_str())
        else {
            return Ok(CompileResult::Invalid(vec![Diagnostic::new(
                DiagnosticCode::new("project_model.ref.root_missing"),
                Severity::Error,
                0..0,
                String::new(),
            )]));
        };
        if row.category() != SymbolCategory::GenerationNode {
            return Ok(CompileResult::Invalid(vec![Diagnostic::new(
                DiagnosticCode::INVALID_PARAMETER,
                Severity::Error,
                0..0,
                String::new(),
            )]));
        }
        match self
            .preview_semantic_generation(&scope, &node, &cancel)
            .await?
        {
            PreparedSemanticGeneration::Invalid(diagnostics) => {
                Ok(CompileResult::Invalid(diagnostics))
            }
            PreparedSemanticGeneration::Ready(prepared) => {
                Ok(CompileResult::Ready(prepared.plan().clone()))
            }
        }
    }

    pub(crate) async fn preview_compilation_for_prompt_inner(
        &self,
        node: NodeKey,
        prompt: String,
        cancel: CancellationToken,
    ) -> Result<CompileResult, AppError> {
        let scope = self.capture_semantic_scope()?;
        let Some(row) = scope
            .snapshot()
            .core()
            .row_in_scope(node.scope(), node.id().as_str())
        else {
            return Ok(CompileResult::Invalid(vec![Diagnostic::new(
                DiagnosticCode::new("project_model.ref.root_missing"),
                Severity::Error,
                0..0,
                String::new(),
            )]));
        };
        if row.category() != SymbolCategory::GenerationNode {
            return Ok(CompileResult::Invalid(vec![Diagnostic::new(
                DiagnosticCode::INVALID_PARAMETER,
                Severity::Error,
                0..0,
                String::new(),
            )]));
        }
        match self
            .preview_semantic_generation_with_prompt(&scope, &node, &cancel, Some(&prompt))
            .await?
        {
            PreparedSemanticGeneration::Invalid(diagnostics) => {
                Ok(CompileResult::Invalid(diagnostics))
            }
            PreparedSemanticGeneration::Ready(prepared) => {
                Ok(CompileResult::Ready(prepared.plan().clone()))
            }
        }
    }

    async fn semantic_quote_media_client(&self) -> Result<MediaClient, AppError> {
        let snapshot = self.media_snapshot().await?;
        MediaClient::from_registry(
            Arc::clone(&snapshot.registry),
            Arc::new(SemanticCheckpointSink) as Arc<dyn TaskCheckpointSink>,
        )
        .map(|client| self.apply_media_download_policy(client))
        .map_err(AppError::from)
    }

    async fn price_prepared_request(
        &self,
        client: &MediaClient,
        prepared: &PreparedSemanticRequest,
        fresh: bool,
        cancel: &CancellationToken,
    ) -> Result<Option<ProviderPrice>, AppError> {
        let Some(request) = prepared.price_request() else {
            return Ok(None);
        };
        let cache_key = semantic_price_cache_key(prepared.provider(), &request)?;
        match price_cached(self, client, request, cache_key, fresh, cancel.clone()).await {
            Ok(price) => Ok(normalize_price(price)),
            Err(error) if error.code().as_str() == "app.cancelled" => Err(error),
            Err(_) => Ok(None),
        }
    }

    async fn capture_output_baselines(
        &self,
        scope: &SemanticRunScope,
        closure: &[NodeKey],
        cancel: &CancellationToken,
    ) -> Result<BTreeMap<NodeKey, Vec<SemanticFileBaseline>>, AppError> {
        let mut baselines = BTreeMap::new();
        for node in closure {
            let path = crate::semantic_canvas::result_path_for_key(node)?;
            baselines.insert(
                node.clone(),
                vec![output_baseline(scope, &path, cancel).await?],
            );
        }
        Ok(baselines)
    }

    async fn build_semantic_quote(
        &self,
        targets: Vec<NodeKey>,
        single: bool,
        cancel: CancellationToken,
    ) -> Result<RunQuote, AppError> {
        self.flush_project_edits().await?;
        let Some(first) = targets.first() else {
            return Err(app_error("app.node_not_runnable"));
        };
        let target_scope = first.scope().clone();
        if targets.iter().any(|key| key.scope() != &target_scope) {
            return Err(app_error("app.invalid_parameter"));
        }
        let scope = self.capture_semantic_scope()?;
        validate_semantic_targets(&scope, &targets)?;
        let plan = if single {
            plan_single_node(&scope, &targets)
        } else {
            plan_layered_nodes(&scope, &target_scope, &targets)?
        };
        let client = self.semantic_quote_media_client().await?;
        let translator = self.configured_prompt_translator();
        let scheduled = plan.scheduled();
        let scheduled_set = scheduled.iter().cloned().collect::<BTreeSet<_>>();
        let mut recipe_fingerprints = BTreeMap::new();
        for node in &scheduled {
            if let Some(fingerprint) =
                semantic_recipe_fingerprint(self, &scope, node, &scheduled_set, &cancel).await?
            {
                recipe_fingerprints.insert(node.clone(), fingerprint);
            }
        }
        let target_set = targets.iter().cloned().collect::<HashSet<_>>();
        let snapshot_version = scope.snapshot().version();
        let mut entries = Vec::new();
        let mut schema_revisions = BTreeMap::new();
        let mut connection_revisions = BTreeMap::new();
        for node in &scheduled {
            if cancel.is_cancelled() {
                return Err(app_error("app.cancelled"));
            }
            let prerequisite = !target_set.contains(node);
            let has_scheduled_dependency = scope
                .snapshot()
                .core()
                .dependencies_in(node)
                .iter()
                .any(|dependency| scheduled_set.contains(*dependency));
            let reason = RunQuoteReason::Scheduled { prerequisite };
            let (_node_scope, prepared) = self.prepare_semantic_node(node, &cancel).await?;
            match prepared {
                PreparedSemanticGeneration::Invalid(diagnostics) => {
                    let quote = if has_scheduled_dependency && is_pending_upstream(&diagnostics) {
                        RunQuoteState::PendingUpstream
                    } else {
                        RunQuoteState::Unknown
                    };
                    entries.push(
                        RunQuoteEntry::new(node.clone(), reason, snapshot_version, quote)
                            .with_diagnostics(diagnostics),
                    );
                }
                PreparedSemanticGeneration::Ready(prepared) => {
                    schema_revisions.insert(
                        node.clone(),
                        prepared.provider().adapter_identity().to_owned(),
                    );
                    connection_revisions.insert(
                        prepared.provider().provider_id().to_owned(),
                        prepared.provider().connection_revision().to_owned(),
                    );
                    let price = self
                        .price_prepared_request(&client, &prepared, false, &cancel)
                        .await?;
                    entries.push(RunQuoteEntry::new(
                        node.clone(),
                        reason,
                        snapshot_version,
                        quote_state(price),
                    ));
                }
            }
        }
        for skipped in &plan.skipped {
            entries.push(RunQuoteEntry::new(
                plan.skipped_key(skipped),
                RunQuoteReason::Skipped {
                    reason: skipped.reason(),
                },
                snapshot_version,
                RunQuoteState::Unknown,
            ));
        }
        let closure = plan.closure();
        let closure_set = closure.iter().cloned().collect::<HashSet<_>>();
        let mut edges = BTreeMap::new();
        for node in &closure {
            let dependencies = scope
                .snapshot()
                .core()
                .dependencies_in(node)
                .into_iter()
                .filter(|dependency| closure_set.contains(*dependency))
                .cloned()
                .collect::<Vec<_>>();
            edges.insert(node.clone(), dependencies);
        }
        let output_baselines = self
            .capture_output_baselines(&scope, &closure, &cancel)
            .await?;
        if self.configured_prompt_translator() != translator {
            return Err(app_error("project_model.stale_plan"));
        }
        let authorization = price_authorization();
        let binding = RunQuoteBinding::new(
            targets.clone(),
            closure,
            edges,
            output_baselines,
            schema_revisions,
            connection_revisions,
            Some(authorization),
        )
        .with_recipe_fingerprints(recipe_fingerprints);
        Ok(RunQuote::new(
            TaskId::new(),
            scope.epoch().clone(),
            snapshot_version,
            plan.layers,
            entries,
            binding,
        ))
    }

    fn validate_quote_expiry(&self, quote: &RunQuote) -> Result<(), AppError> {
        let Some(authorization) = quote.binding().price_authorization() else {
            return Ok(());
        };
        let Some(expires) = authorization.expires_at_milliseconds() else {
            return Ok(());
        };
        if now_milliseconds() > expires {
            return Err(app_error("project_model.stale_plan"));
        }
        Ok(())
    }

    async fn request_semantic_approval(
        &self,
        project_id: u64,
        project_summary: &ProjectSummary,
        task_id: &TaskId,
        execution_id: u64,
        cancel: &CancellationToken,
        request: ApprovalRequest,
    ) -> Result<ApprovalDecision, AppError> {
        if cancel.is_cancelled() {
            return Err(app_error("app.cancelled"));
        }
        let (id, receiver) = self.register_agent_approval(
            Some(project_id),
            Some(project_summary.clone()),
            Some(task_id.clone()),
            Some(execution_id),
            None,
            request,
        );
        tokio::select! {
            biased;
            () = cancel.cancelled() => {
                self.remove_pending_agent_approval(&id);
                Err(app_error("app.cancelled"))
            }
            result = receiver => match result {
                Ok(Ok(decision)) => Ok(decision),
                Ok(Err(error)) => Err(error),
                Err(_) => Err(app_error("app.request_expired")),
            },
        }
    }

    fn apply_semantic_price(
        quote: &mut RunQuote,
        node: &NodeKey,
        actual: Option<ProviderPrice>,
    ) {
        let desired = quote_state(actual);
        let current = quote
            .entries()
            .iter()
            .find(|entry| entry.node() == node)
            .map(|entry| entry.quote().clone());
        if current.as_ref() == Some(&desired) {
            return;
        }
        *quote = requoted_quote(quote, node, desired);
    }

    async fn ensure_translation_current(
        &self,
        quote: &RunQuote,
        node: &NodeKey,
        translation: &PromptTranslation,
        cancel: &CancellationToken,
    ) -> Result<(), AppError> {
        if cancel.is_cancelled() {
            return Err(app_error("app.cancelled"));
        }
        let scope = self.capture_semantic_scope()?;
        if scope.epoch() != quote.epoch()
            || self.configured_prompt_translator().as_ref() != Some(&translation.translator)
        {
            return Err(app_error("project_model.stale_plan"));
        }
        let in_batch = quote.layers().iter().flatten().cloned().collect();
        ensure_recipe_current(self, quote, &scope, node, &in_batch, cancel).await?;
        if cancel.is_cancelled() {
            return Err(app_error("app.cancelled"));
        }
        Ok(())
    }

    async fn translate_prepared_request(
        &self,
        quote: &RunQuote,
        node: &NodeKey,
        prepared: &PreparedSemanticRequest,
        mut request: SemanticProviderRequest,
        cancel: &CancellationToken,
    ) -> Result<SemanticProviderRequest, AppError> {
        if let Some(translation) = prepared.translation()
            && let MediaRequest::Video(video) = &mut request.request
        {
            self.ensure_translation_current(quote, node, translation, cancel)
                .await?;
            video.prompt = self
                .translate_prompt(translation, &video.prompt, cancel)
                .await?;
            self.ensure_translation_current(quote, node, translation, cancel)
                .await?;
        }
        Ok(request)
    }

    async fn execute_semantic_node(
        &self,
        scope: &SemanticRunScope,
        quote: &RunQuote,
        node: &NodeKey,
        prepared: PreparedSemanticRequest,
        request: SemanticProviderRequest,
        cancel: CancellationToken,
    ) -> (SemanticRunOutcome, Vec<CandidateTake>) {
        let request = match self
            .translate_prepared_request(quote, node, &prepared, request, &cancel)
            .await
        {
            Ok(request) => request,
            Err(error) if error.code().as_str() == "app.cancelled" => {
                return (cancelled_outcome(node), Vec::new());
            }
            Err(error) => return (failed_outcome(node, &error), Vec::new()),
        };
        let binding = quote.binding();
        let output_baselines = binding
            .output_baselines()
            .get(node)
            .cloned()
            .unwrap_or_default();
        let mut source_baselines = Vec::new();
        for source in prepared.render_inputs().media_sources() {
            let Some(digest) = source.digest() else {
                continue;
            };
            source_baselines.push(SemanticFileBaseline::new(
                source.path().clone(),
                None,
                Some(digest.to_owned()),
            ));
        }
        let attempt = SemanticAttempt::new(
            RunId::new(),
            TaskId::new(),
            node.clone(),
            prepared.fingerprint().to_owned(),
            quote.clone(),
            source_baselines,
            output_baselines,
        )
        .with_legacy_fingerprint(prepared.legacy_fingerprint().to_owned());
        let candidates = match self
            .execute_semantic_generation(scope, attempt, request, cancel.clone())
            .await
        {
            Ok(candidates) => candidates,
            Err(error) if error.code().as_str() == "providers.result_unknown" => {
                return (
                    SemanticRunOutcome::new(node.clone(), RunDisposition::ResultUnknown)
                        .with_diagnostics(vec![diagnostic_from_error(&error)]),
                    Vec::new(),
                );
            }
            Err(error) if error.code().as_str() == "app.cancelled" => {
                return (cancelled_outcome(node), Vec::new());
            }
            Err(error) => return (failed_outcome(node, &error), Vec::new()),
        };
        let candidate_ids = candidates
            .iter()
            .map(|candidate| candidate.id().clone())
            .collect::<Vec<_>>();
        (
            SemanticRunOutcome::new(node.clone(), RunDisposition::Ready)
                .with_candidates(candidate_ids),
            candidates,
        )
    }

    async fn adopt_semantic_node(
        &self,
        node: &NodeKey,
        candidates: &[CandidateTake],
        cancel: &CancellationToken,
    ) -> Result<Option<CandidateTakeId>, AppError> {
        let Some(take) = candidates
            .iter()
            .min_by_key(|candidate| candidate.id().output_index())
            .cloned()
        else {
            return Ok(None);
        };
        let mut attempts = 0;
        loop {
            if cancel.is_cancelled() {
                return Err(app_error("app.cancelled"));
            }
            let scope = self.capture_semantic_scope()?;
            let adoption = AdoptSemanticTake::new(
                scope.epoch().clone(),
                node.clone(),
                take.id().clone(),
            );
            match self.adopt_semantic_take(adoption, cancel.clone()).await {
                Ok(_) => return Ok(Some(take.id().clone())),
                Err(error)
                    if error.code().as_str() == "project_model.stale_plan" && attempts < 8 =>
                {
                    attempts += 1;
                    tokio::task::yield_now().await;
                }
                Err(error) => return Err(error),
            }
        }
    }

    async fn node_output_is_adopted(
        &self,
        scope: &SemanticRunScope,
        quote: &RunQuote,
        node: &NodeKey,
        cancel: &CancellationToken,
    ) -> Result<bool, AppError> {
        let Some(baselines) = quote.binding().output_baselines().get(node) else {
            return Ok(false);
        };
        let path = crate::semantic_canvas::result_path_for_key(node)?;
        let Some(baseline) = baselines.iter().find(|baseline| baseline.path() == &path) else {
            return Ok(false);
        };
        let current = output_baseline(scope, &path, cancel).await?;
        if current.revision().is_none() && current.digest().is_none() {
            return Ok(false);
        }
        Ok(current.revision() != baseline.revision() || current.digest() != baseline.digest())
    }

    async fn execute_semantic_plan(
        &self,
        quote: RunQuote,
        mode: CascadeMode,
        task_id: TaskId,
        execution_id: u64,
        cancel: CancellationToken,
    ) -> Result<RunSummary, AppError> {
        let _generating = self
            .0
            .generating_nodes
            .register(quote.binding().closure().iter().cloned());
        let (project_id, project_summary) = {
            let state = self.state();
            let project = state.project()?;
            (project.id, project.summary.clone())
        };
        let (_, semantic) = self.semantic_workspace()?;
        let epoch = semantic.epoch().clone();
        if epoch.project() != quote.epoch().project() || epoch.session() != quote.epoch().session()
        {
            return Err(app_error("project_model.stale_plan"));
        }
        if !admit_semantic_quote(quote.id()) {
            return Err(app_error("project_model.stale_plan"));
        }
        self.validate_quote_expiry(&quote)?;
        self.update_task_state(&task_id, execution_id, TaskState::Running, None);
        if !quote.layers().is_empty() && !matches!(mode, CascadeMode::Single) {
            self.checkpoint_before_cascade(epoch.clone(), cancel.clone())
                .await?;
        }
        let scheduled_set = quote
            .layers()
            .iter()
            .flatten()
            .cloned()
            .collect::<BTreeSet<_>>();
        let mut current_quote = quote.clone();
        let mut outcomes: BTreeMap<NodeKey, SemanticRunOutcome> = BTreeMap::new();
        let mut available: HashSet<NodeKey> = HashSet::new();
        for entry in quote.entries() {
            match entry.reason() {
                RunQuoteReason::Skipped { reason } => {
                    let disposition = match reason {
                        SkipReason::Locked => RunDisposition::Locked,
                        _ => RunDisposition::Blocked,
                    };
                    outcomes.insert(
                        entry.node().clone(),
                        SemanticRunOutcome::new(entry.node().clone(), disposition),
                    );
                    if disposition != RunDisposition::Blocked {
                        available.insert(entry.node().clone());
                    }
                }
                RunQuoteReason::Scheduled { .. } => {}
            }
        }
        let mut blocked: HashSet<NodeKey> = HashSet::new();
        let mut cancelled = false;
        for (layer_index, layer) in quote.layers().iter().enumerate() {
            if cancel.is_cancelled() {
                cancelled = true;
                break;
            }
            let source_quote = current_quote.clone();
            let mut runnable = Vec::new();
            for node in layer {
                let dependencies = source_quote
                    .binding()
                    .edges()
                    .get(node)
                    .cloned()
                    .unwrap_or_default();
                let dependency_blocked = dependencies
                    .iter()
                    .any(|dependency| !available.contains(dependency));
                if dependency_blocked {
                    blocked.insert(node.clone());
                    outcomes.insert(
                        node.clone(),
                        SemanticRunOutcome::new(node.clone(), RunDisposition::Blocked),
                    );
                } else {
                    runnable.push(node.clone());
                }
            }
            if runnable.is_empty() {
                continue;
            }
            let scope = self.capture_semantic_scope()?;
            let mut prepared_nodes: Vec<(NodeKey, PreparedSemanticRequest)> = Vec::new();
            let mut executable: Vec<(NodeKey, PreparedSemanticRequest, SemanticProviderRequest)> =
                Vec::new();
            let client = self.semantic_quote_media_client().await?;
            for node in &runnable {
                if cancel.is_cancelled() {
                    cancelled = true;
                    break;
                }
                let prepared = match self.prepare_semantic_node(node, &cancel).await {
                    Ok((prepared_scope, generation)) => {
                        match ensure_recipe_current(
                            self,
                            &quote,
                            &prepared_scope,
                            node,
                            &scheduled_set,
                            &cancel,
                        )
                        .await
                        {
                            Ok(()) => {}
                            Err(error) if error.code().as_str() == "app.cancelled" => {
                                outcomes.insert(node.clone(), cancelled_outcome(node));
                                cancelled = true;
                                break;
                            }
                            Err(error) => return Err(error),
                        }
                        match generation {
                            PreparedSemanticGeneration::Ready(prepared) => prepared,
                            PreparedSemanticGeneration::Invalid(diagnostics) => {
                                outcomes.insert(
                                    node.clone(),
                                    SemanticRunOutcome::new(node.clone(), RunDisposition::Failed)
                                        .with_diagnostics(diagnostics),
                                );
                                blocked.insert(node.clone());
                                continue;
                            }
                        }
                    }
                    Err(error) if error.code().as_str() == "app.cancelled" => {
                        outcomes.insert(node.clone(), cancelled_outcome(node));
                        cancelled = true;
                        break;
                    }
                    Err(error) => {
                        outcomes.insert(node.clone(), failed_outcome(node, &error));
                        blocked.insert(node.clone());
                        continue;
                    }
                };
                let price = match self
                    .price_prepared_request(&client, &prepared, true, &cancel)
                    .await
                {
                    Ok(price) => price,
                    Err(error) if error.code().as_str() == "app.cancelled" => {
                        outcomes.insert(node.clone(), cancelled_outcome(node));
                        cancelled = true;
                        break;
                    }
                    Err(error) => return Err(error),
                };
                Self::apply_semantic_price(&mut current_quote, node, price);
                prepared_nodes.push((node.clone(), prepared));
            }
            if cancelled {
                break;
            }
            for (node, prepared) in prepared_nodes {
                if cancel.is_cancelled() {
                    outcomes.insert(node.clone(), cancelled_outcome(&node));
                    cancelled = true;
                    break;
                }
                match self.materialize_semantic_node(&prepared, &cancel).await {
                    Ok(request) => {
                        executable.push((node, prepared, request));
                    }
                    Err(error) if error.code().as_str() == "app.cancelled" => {
                        outcomes.insert(node.clone(), cancelled_outcome(&node));
                        cancelled = true;
                        break;
                    }
                    Err(error) => {
                        outcomes.insert(node.clone(), failed_outcome(&node, &error));
                        blocked.insert(node);
                    }
                }
            }
            if cancelled || cancel.is_cancelled() {
                cancelled = true;
                break;
            }
            let mut layer_candidates = Vec::new();
            let mut candidates_by_node: BTreeMap<NodeKey, Vec<CandidateTake>> = BTreeMap::new();
            for batch in executable.chunks(SEMANTIC_MAX_CONCURRENCY) {
                if cancel.is_cancelled() {
                    cancelled = true;
                    break;
                }
                let mut join = tokio::task::JoinSet::new();
                for (node, prepared, request) in batch {
                    let app = self.clone();
                    let scope = scope.clone();
                    let quote = current_quote.clone();
                    let cancel = cancel.clone();
                    let node = node.clone();
                    let prepared = prepared.clone();
                    let request = request.clone();
                    join.spawn(async move {
                        let outcome = app
                            .execute_semantic_node(&scope, &quote, &node, prepared, request, cancel)
                            .await;
                        (node, outcome)
                    });
                }
                while let Some(result) = join.join_next().await {
                    match result {
                        Ok((node, (outcome, candidates))) => {
                            let disposition = outcome.disposition();
                            if !matches!(
                                disposition,
                                RunDisposition::Adopted | RunDisposition::Ready
                            ) {
                                blocked.insert(node.clone());
                            }
                            layer_candidates.extend(candidates.iter().cloned());
                            candidates_by_node.insert(node.clone(), candidates);
                            outcomes.insert(node, outcome);
                        }
                        Err(error) => {
                            return Err(join_error(error));
                        }
                    }
                }
            }
            if cancelled || cancel.is_cancelled() {
                cancelled = true;
                break;
            }
            if matches!(mode, CascadeMode::Automatic) {
                for node in layer {
                    if cancel.is_cancelled() {
                        cancelled = true;
                        break;
                    }
                    let Some(outcome) = outcomes.get(node) else {
                        continue;
                    };
                    if outcome.disposition() != RunDisposition::Ready {
                        continue;
                    }
                    let candidates = candidates_by_node.remove(node).unwrap_or_default();
                    match self.adopt_semantic_node(node, &candidates, &cancel).await {
                        Ok(Some(take)) => {
                            let candidate_ids = candidates
                                .iter()
                                .map(|candidate| candidate.id().clone())
                                .collect::<Vec<_>>();
                            outcomes.insert(
                                node.clone(),
                                SemanticRunOutcome::new(node.clone(), RunDisposition::Adopted)
                                    .with_candidates(candidate_ids)
                                    .with_adopted(take),
                            );
                            available.insert(node.clone());
                        }
                        Ok(None) => {
                            blocked.insert(node.clone());
                            outcomes.insert(
                                node.clone(),
                                SemanticRunOutcome::new(node.clone(), RunDisposition::Failed),
                            );
                        }
                        Err(error) if error.code().as_str() == "app.cancelled" => {
                            outcomes.insert(node.clone(), cancelled_outcome(node));
                            cancelled = true;
                            break;
                        }
                        Err(error) => {
                            blocked.insert(node.clone());
                            outcomes.insert(node.clone(), failed_outcome(node, &error));
                        }
                    }
                }
                if cancelled {
                    break;
                }
            }
            if matches!(mode, CascadeMode::StepWithGate) {
                let candidates = layer_candidates;
                if !candidates.is_empty() {
                    let request = ApprovalRequest::SemanticGenerationGate {
                        quote: quote.id().clone(),
                        layer: layer_index,
                        candidates,
                    };
                    match self
                        .request_semantic_approval(
                            project_id,
                            &project_summary,
                            &task_id,
                            execution_id,
                            &cancel,
                            request,
                        )
                        .await
                    {
                        Ok(ApprovalDecision::Approve) => {}
                        Ok(_) | Err(_) => {
                            cancelled = true;
                            break;
                        }
                    }
                    if cancel.is_cancelled() {
                        cancelled = true;
                        break;
                    }
                    for node in layer {
                        if let Ok(true) = self
                            .node_output_is_adopted(&scope, &current_quote, node, &cancel)
                            .await
                        {
                            available.insert(node.clone());
                        }
                    }
                }
            } else {
                for node in layer {
                    if outcomes
                        .get(node)
                        .is_some_and(|outcome| outcome.disposition() == RunDisposition::Adopted)
                    {
                        available.insert(node.clone());
                    }
                }
            }
        }
        let final_quote = current_quote;
        for node in final_quote.layers().iter().flatten() {
            if outcomes.contains_key(node) {
                continue;
            }
            let disposition = if cancelled || cancel.is_cancelled() {
                RunDisposition::Cancelled
            } else {
                RunDisposition::Blocked
            };
            outcomes.insert(
                node.clone(),
                SemanticRunOutcome::new(node.clone(), disposition),
            );
        }
        let mut summary = Vec::new();
        for node in final_quote.layers().iter().flatten() {
            if let Some(outcome) = outcomes.remove(node) {
                summary.push(outcome);
            }
        }
        for entry in final_quote.entries() {
            if let Some(outcome) = outcomes.remove(entry.node()) {
                summary.push(outcome);
            }
        }
        Ok(RunSummary::new(summary))
    }
}

fn validate_semantic_targets(
    scope: &SemanticRunScope,
    targets: &[NodeKey],
) -> Result<(), AppError> {
    if targets.is_empty() {
        return Err(app_error("app.node_not_runnable"));
    }
    for target in targets {
        let row = scope
            .snapshot()
            .core()
            .row_in_scope(target.scope(), target.id().as_str())
            .ok_or_else(|| app_error("project_model.ref.root_missing"))?;
        if row.category() != SymbolCategory::GenerationNode {
            return Err(app_error("app.node_not_runnable"));
        }
    }
    Ok(())
}

fn plan_layered_nodes(
    scope: &SemanticRunScope,
    target_scope: &SymbolScope,
    targets: &[NodeKey],
) -> Result<SemanticLayers, AppError> {
    let ids = targets
        .iter()
        .map(|key| key.id().clone())
        .collect::<Vec<_>>();
    let layers =
        plan_run_in(scope.snapshot().core(), target_scope, &ids).map_err(plan_diagnostic_error)?;
    let key = |id: &SymbolId| NodeKey::new(target_scope.clone(), id.clone());
    Ok(SemanticLayers {
        scope: target_scope.clone(),
        layers: layers
            .layers()
            .iter()
            .map(|layer| layer.iter().map(key).collect())
            .collect(),
        skipped: layers.skipped().to_vec(),
    })
}

fn plan_single_node(scope: &SemanticRunScope, targets: &[NodeKey]) -> SemanticLayers {
    let mut layers = Vec::new();
    let mut skipped = Vec::new();
    let target_scope = targets
        .first()
        .map(|key| key.scope().clone())
        .unwrap_or(SymbolScope::Global);
    for node in targets {
        let Some(row) = scope
            .snapshot()
            .core()
            .row_in_scope(node.scope(), node.id().as_str())
        else {
            continue;
        };
        if row.generation_locked() {
            skipped.push(SkippedNode::new(node.id().clone(), SkipReason::Locked));
        } else {
            layers.push(vec![node.clone()]);
        }
    }
    SemanticLayers {
        scope: target_scope,
        layers,
        skipped,
    }
}

async fn output_baseline(
    scope: &SemanticRunScope,
    path: &WorkspacePath,
    cancel: &CancellationToken,
) -> Result<SemanticFileBaseline, AppError> {
    let digest = match scope
        .workspace()
        .digest_file_checked(path, None, cancel)
        .await
    {
        Ok(digest) => digest,
        Err(WorkspaceError::NotFound) => return Ok(SemanticFileBaseline::absent(path.clone())),
        Err(WorkspaceError::Cancelled) => return Err(app_error("app.cancelled")),
        Err(error) => return Err(error.into()),
    };
    let revision = digest
        .revision()
        .cloned()
        .ok_or_else(|| app_error("app.semantic_transaction_invalid"))?;
    Ok(SemanticFileBaseline::new(
        path.clone(),
        Some(revision),
        Some(digest.blake3().to_owned()),
    ))
}

impl AppHandle {
    async fn prepare_semantic_node(
        &self,
        node: &NodeKey,
        cancel: &CancellationToken,
    ) -> Result<(SemanticRunScope, PreparedSemanticGeneration), AppError> {
        let mut attempts = 0;
        loop {
            if cancel.is_cancelled() {
                return Err(app_error("app.cancelled"));
            }
            let scope = self.capture_semantic_scope()?;
            match self.prepare_semantic_generation(&scope, node, cancel).await {
                Ok(result) => return Ok((scope, result)),
                Err(error)
                    if error.code().as_str() == "project_model.stale_plan" && attempts < 32 =>
                {
                    attempts += 1;
                    tokio::task::yield_now().await;
                }
                Err(error) => return Err(error),
            }
        }
    }

    async fn materialize_semantic_node(
        &self,
        prepared: &PreparedSemanticRequest,
        cancel: &CancellationToken,
    ) -> Result<SemanticProviderRequest, AppError> {
        let mut attempts = 0;
        loop {
            if cancel.is_cancelled() {
                return Err(app_error("app.cancelled"));
            }
            let scope = self.capture_semantic_scope()?;
            match self
                .materialize_semantic_request(&scope, prepared, cancel)
                .await
            {
                Ok(request) => return Ok(request),
                Err(error)
                    if error.code().as_str() == "project_model.stale_plan" && attempts < 32 =>
                {
                    attempts += 1;
                    tokio::task::yield_now().await;
                }
                Err(error) => return Err(error),
            }
        }
    }
}

pub(crate) fn spawn_preview_compilation(
    app: &AppHandle,
    node: NodeKey,
) -> Result<TaskHandle<CompileResult>, AppError> {
    app.spawn_semantic_task(
        TaskType::Other,
        "Preview compilation",
        move |app, _task_id, _execution_id, cancel| async move {
            app.preview_compilation_inner(node, cancel).await
        },
        semantic_task_terminal_state,
    )
}

pub(crate) fn spawn_preview_compilation_for_prompt(
    app: &AppHandle,
    node: NodeKey,
    prompt: String,
) -> Result<TaskHandle<CompileResult>, AppError> {
    app.spawn_semantic_task(
        TaskType::Other,
        "Preview compilation",
        move |app, _task_id, _execution_id, cancel| async move {
            app.flush_project_edits().await?;
            app.preview_compilation_for_prompt_inner(node, prompt, cancel)
                .await
        },
        semantic_task_terminal_state,
    )
}

pub(crate) fn spawn_plan_semantic_run(
    app: &AppHandle,
    targets: Vec<NodeKey>,
    single: bool,
) -> Result<TaskHandle<RunQuote>, AppError> {
    app.spawn_semantic_task(
        TaskType::Quote,
        if single {
            "Plan semantic node"
        } else {
            "Plan semantic run"
        },
        move |app, _task_id, _execution_id, cancel| async move {
            app.build_semantic_quote(targets, single, cancel).await
        },
        semantic_task_terminal_state,
    )
}

pub(crate) fn spawn_run_semantic_plan(
    app: &AppHandle,
    quote: RunQuote,
    mode: CascadeMode,
) -> Result<TaskHandle<RunSummary>, AppError> {
    app.spawn_semantic_task(
        TaskType::Other,
        "Semantic run",
        move |app, task_id, execution_id, cancel| async move {
            app.execute_semantic_plan(quote, mode, task_id, execution_id, cancel)
                .await
        },
        run_semantic_task_terminal_state,
    )
}

#[cfg(test)]
mod tests {
    use super::{diagnostic_from_error, reject_automatic_cascade_for_agent};
    use crate::{AppError, CascadeMode, ErrorCode};
    use plugins::{PluginError, PluginErrorCode};
    use project_model::{DiagnosticCode, Severity};
    use providers::ProviderError;

    #[test]
    fn agent_runs_reject_the_automatic_cascade() {
        let error = reject_automatic_cascade_for_agent(CascadeMode::Automatic)
            .expect_err("automatic cascade is forbidden for agents");
        assert_eq!(error.code().as_str(), "app.invalid_parameter");
        for mode in [CascadeMode::Single, CascadeMode::StepWithGate] {
            assert_eq!(
                reject_automatic_cascade_for_agent(mode).expect("allowed mode"),
                mode
            );
        }
    }

    #[test]
    fn provider_bad_response_becomes_a_run_failure_diagnostic() {
        let error: AppError = ProviderError::bad_response("scripted failure").into();
        let diagnostic = diagnostic_from_error(&error);
        assert_eq!(diagnostic.code(), DiagnosticCode::RUN_FAILURE);
        assert_eq!(diagnostic.severity(), Severity::Error);
        let failure = diagnostic.error().expect("run failure");
        assert_eq!(failure.code(), "providers.bad_response");
        assert_eq!(failure.detail_key(), None);
        assert_eq!(failure.domain_code(), None);
        assert_eq!(failure.external_message(), Some("scripted failure"));
    }

    #[test]
    fn plugin_trap_with_provider_domain_code_keeps_localization_details() {
        let error: AppError = PluginError::new(PluginErrorCode::Trap)
            .with_domain_code("providers.bad_response")
            .with_detail_key("providers.colab.media_too_large")
            .into();
        let diagnostic = diagnostic_from_error(&error);
        assert_eq!(diagnostic.code(), DiagnosticCode::RUN_FAILURE);
        let failure = diagnostic.error().expect("run failure");
        assert_eq!(failure.code(), "plugins.trap");
        assert_eq!(failure.domain_code(), Some("providers.bad_response"));
        assert_eq!(failure.detail_key(), Some("providers.colab.media_too_large"));
    }

    #[test]
    fn result_unknown_becomes_a_run_failure_diagnostic() {
        let error: AppError = ProviderError::ResultUnknown { remote_id: None }.into();
        let diagnostic = diagnostic_from_error(&error);
        assert_eq!(diagnostic.code(), DiagnosticCode::RUN_FAILURE);
        let failure = diagnostic.error().expect("run failure");
        assert_eq!(failure.code(), "providers.result_unknown");
    }

    #[test]
    fn invalid_parameter_errors_stay_parameter_diagnostics() {
        let error = AppError::builder(ErrorCode::from_static("project_model.invalid_parameter"))
            .param("field", "resolution")
            .param("expected", "720p")
            .build();
        let diagnostic = diagnostic_from_error(&error);
        assert_eq!(diagnostic.code(), DiagnosticCode::INVALID_PARAMETER);
        assert_eq!(diagnostic.field(), Some("resolution"));
        assert_eq!(diagnostic.expected(), Some("720p"));
        assert!(diagnostic.error().is_none());

        let error = AppError::builder(ErrorCode::from_static("providers.parameter_invalid"))
            .param("parameter", "duration")
            .param("label", "Duration")
            .param("value", "99")
            .param("expected", "1–10")
            .param("allowed_values", "4, 8, 10")
            .build();
        let diagnostic = diagnostic_from_error(&error);
        assert_eq!(diagnostic.code().as_str(), "providers.parameter_invalid");
        assert_eq!(diagnostic.field(), Some("duration"));
        assert_eq!(diagnostic.label(), Some("Duration"));
        assert_eq!(diagnostic.value(), Some("99"));
        assert_eq!(diagnostic.expected(), Some("1–10"));
        assert_eq!(
            diagnostic.allowed_values(),
            &["4".to_owned(), "8".to_owned(), "10".to_owned()]
        );
        assert!(diagnostic.error().is_none());
    }
}

#[cfg(all(test, feature = "test-support"))]
mod generating_tests {
    use std::sync::Arc;
    use std::time::Duration;

    use super::*;
    use crate::test_support::{ProviderError, ScriptedMediaProvider, TestAppHarness};
    use crate::{NewSemanticProject, SemanticCanvasCreation};

    fn key_on(canvas: &str, node: &str) -> NodeKey {
        NodeKey::new(
            SymbolScope::Canvas(SymbolId::parse(canvas).expect("canvas")),
            SymbolId::parse(node).expect("node"),
        )
    }

    async fn wait_for(mut predicate: impl FnMut() -> bool) {
        for _ in 0..500 {
            if predicate() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(predicate(), "condition was not reached");
    }

    fn scripted_provider() -> Arc<ScriptedMediaProvider> {
        let mut descriptor = ProviderDescriptor::new("studio", "Studio", "1.0.0");
        descriptor.requires_secret = false;
        descriptor.models = vec![ProviderModel::new(
            "image-preview",
            "Image",
            ProviderModelType::Image,
        )];
        Arc::new(
            ScriptedMediaProvider::new(descriptor)
                .with_empty_schema("image-preview", MediaType::Image),
        )
    }

    fn generated_image() -> Result<Vec<GeneratedMedia>, ProviderError> {
        Ok(vec![GeneratedMedia::new(
            0,
            MediaType::Image,
            MediaSource::Bytes(b"image-bytes".to_vec()),
            "image/png",
        )])
    }

    async fn create_project(handle: &AppHandle, temp: &tempfile::TempDir) {
        let directory = temp.path().join("generating");
        std::fs::create_dir_all(&directory).expect("project directory");
        handle
            .create_semantic_project(NewSemanticProject::new(directory, "Generating"))
            .await
            .expect("create project");
        handle
            .create_semantic_canvas(
                SemanticCanvasCreation::new(
                    WorkspacePath::parse("canvases/other/canvas.json").expect("canvas path"),
                    "other",
                    "Other",
                ),
                CancellationToken::new(),
            )
            .await
            .expect("create other canvas");
        for (canvas, id, prompt) in [
            ("main", "a", "node a"),
            ("main", "b", "node b"),
            ("main", "c", "node c"),
            ("other", "a", "other a"),
        ] {
            let path = WorkspacePath::parse(&format!("canvases/{canvas}/nodes/{id}.xml"))
                .expect("node path");
            let body = format!(
                "<image-gen id=\"{id}\" name=\"{id}\">\n  <params provider=\"studio\" model=\"image-preview\" />\n  <prompt>{prompt}</prompt>\n</image-gen>\n"
            );
            handle
                .write_project_file(&path, &body, None)
                .await
                .expect("write node");
        }
        handle
            .refresh_semantic_snapshot()
            .await
            .expect("refresh snapshot");
    }

    #[tokio::test]
    async fn an_expired_quote_is_stale() {
        let harness = TestAppHarness::start().await.expect("harness");
        let handle = harness.handle();
        harness.install_media_provider(scripted_provider());
        let temp = tempfile::tempdir().expect("temp");
        create_project(&handle, &temp).await;
        let quote = handle
            .plan_semantic_node(key_on("main", "a"))
            .expect("plan handle")
            .result()
            .await
            .expect("quote");
        let mut binding = quote.binding().clone();
        binding.price_authorization = Some(SemanticPriceAuthorization::new(Some(1)));
        let expired = RunQuote::new(
            quote.id().clone(),
            quote.epoch().clone(),
            quote.snapshot_version(),
            quote.layers().to_vec(),
            quote.entries().to_vec(),
            binding,
        );
        let error = handle
            .run_semantic_plan(expired, CascadeMode::Single)
            .expect("run handle")
            .result()
            .await
            .expect_err("expired quote");
        assert_eq!(error.code().as_str(), "project_model.stale_plan");
        harness.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn semantic_run_registers_closure_and_releases_after_success_and_failure() {
        let provider = scripted_provider();
        let harness = TestAppHarness::start().await.expect("harness");
        let handle = harness.handle();
        harness.install_media_provider(provider.clone());
        let temp = tempfile::tempdir().expect("temp");
        create_project(&handle, &temp).await;
        let a = key_on("main", "a");
        let b = key_on("main", "b");
        let c = key_on("main", "c");
        let other_a = key_on("other", "a");

        let release_a = Arc::new(tokio::sync::Notify::new());
        let release_b = Arc::new(tokio::sync::Notify::new());
        provider.push_gated_generation(release_a.clone(), generated_image());
        provider.push_gated_generation(release_b.clone(), generated_image());
        let quote = handle
            .plan_semantic_run(vec![a.clone(), b.clone()])
            .expect("plan handle")
            .result()
            .await
            .expect("quote");
        assert!(!handle.is_node_generating(&a));
        assert!(!handle.is_node_generating(&b));
        let task = handle
            .run_semantic_plan(quote, CascadeMode::Single)
            .expect("run handle");
        wait_for(|| handle.is_node_generating(&a) && handle.is_node_generating(&b)).await;
        assert!(!handle.is_node_generating(&other_a));
        assert!(!handle.is_node_generating(&c));
        release_a.notify_one();
        release_b.notify_one();
        let summary = task.result().await.expect("run summary");
        assert!(
            summary
                .outcomes()
                .iter()
                .all(|outcome| outcome.disposition() == RunDisposition::Ready)
        );
        assert!(!handle.is_node_generating(&a));
        assert!(!handle.is_node_generating(&b));
        assert!(!handle.is_node_generating(&other_a));

        let release_c = Arc::new(tokio::sync::Notify::new());
        provider.push_gated_generation(
            release_c.clone(),
            Err(ProviderError::bad_response("boom")),
        );
        let quote = handle
            .plan_semantic_node(c.clone())
            .expect("plan handle")
            .result()
            .await
            .expect("quote c");
        let task = handle
            .run_semantic_plan(quote, CascadeMode::Single)
            .expect("run c");
        wait_for(|| handle.is_node_generating(&c)).await;
        assert!(!handle.is_node_generating(&other_a));
        release_c.notify_one();
        let summary = task.result().await.expect("failed run summary");
        let outcome = summary
            .outcomes()
            .iter()
            .find(|outcome| outcome.node() == &c)
            .expect("c outcome");
        assert_eq!(outcome.disposition(), RunDisposition::Failed);
        assert!(!handle.is_node_generating(&c));
        harness.shutdown().await.expect("shutdown");
    }
}
