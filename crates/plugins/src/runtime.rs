use std::collections::{BTreeMap, HashMap, HashSet};
use std::future::Future;
use std::hash::{Hash, Hasher};
use std::io::{Read as _, Write as _};
#[cfg(unix)]
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use logging::Instrument as _;
use semver::Version;
use sha2::{Digest, Sha256};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc, oneshot};
use tokio::task::JoinHandle;
use types::CancellationToken;
use uuid::Uuid;
use wasmtime::component::{Component, HasData, HasSelf, Linker};
use wasmtime::{Engine, ResourceLimiter, Store, Trap, UpdateDeadline};

use crate::asset_cache::PackageAssetCache;
use crate::contracts::{
    AnchorPosition, AssistantContribution, AssistantReply, AssistantSurfaceSlot, AssetChunk,
    AssetInfo, AssetPage, BlockAnchor, BrowserPageState, CallContext, CallPurpose, CaptureLease,
    CommandResult, ConfigSnapshot, ContentSelection, ContextBlock, ContextPosition,
    ContributionState, DeliveryKind, DownloadHandle, HostEvent, HostPromptBlock, HostServices,
    InsertPosition, InsertRole, InspectedPackage, Localization, MediaHandle, MediaLease,
    MediaLeaseBody, MessageAppend, MessageOrigin, MessageTextEdit, ModelParameterDescriptor,
    ModelParameterKind, ModelParameterValue, ModelRequest, NodeActionInput, NodeBinding, NodeLease,
    PackageDigest, ParameterValue, PermissionGrants, PluginAudioFormat, PluginError,
    PluginErrorCode, PluginGeneration, PluginHttpMethod, PluginHttpRequest, PluginHttpResponse,
    PluginId, PluginInstanceRole, PluginManifest, PluginMediaType, PluginStagedResponse,
    PluginState, PluginSummary, PluginWorld, PolicyChange, PolicyKey, PromptBudget,
    PromptLayoutResult, PromptRequest, PromptRequestV15, PromptSection, PromptSectionV15,
    PromptSource, ProviderAuth, ProviderDispatch, RebuildReason, ReplyDecision, ReplyOutcome,
    RequestEdit, RequestExtension, RequestInsert, RequestMessage, RequestOverlay, RequestRole,
    RequestToolSet, RequestTrigger, RetryDirective, RetryErrorFallback, RunScope, RunSource,
    RuntimeLimits, SectionPlacement, SectionPlacementV15, StagingFile, StreamChannel,
    StreamDecision, StreamEvent, StreamPart, SurfaceRequest, TabLease, ToolOutput,
    ToolResultDecision, ToolResultInput, TranscriptEntry, TranscriptPage, TranscriptQuery,
    TranscriptRole, TurnDecision, TurnInput, WorkspaceTextChunk,
};
use crate::package::{VerifiedPackage, inspect_package};
use crate::scope::{MediaLeaseGuard, PluginScope};
use crate::ui_schema::{UiEvent, UiEventKind, UiEventValue, UiSnapshot, UiTree};

fn call_purpose_label(purpose: CallPurpose) -> &'static str {
    match purpose {
        CallPurpose::Activate => "activate",
        CallPurpose::Deactivate => "deactivate",
        CallPurpose::RenderSettings => "render_settings",
        CallPurpose::SettingsEvent => "settings_event",
        CallPurpose::NodeAction => "node_action",
        CallPurpose::HostEvent => "host_event",
        CallPurpose::ProviderBind => "provider_bind",
        CallPurpose::ProviderGenerate => "provider_generate",
        CallPurpose::ProviderResume => "provider_resume",
        CallPurpose::ProviderCancel => "provider_cancel",
        CallPurpose::ProviderPrice => "provider_price",
        CallPurpose::ProviderBalance => "provider_balance",
        CallPurpose::AssistantPrompt => "assistant_prompt",
        CallPurpose::AssistantBeforeTurn => "assistant_before_turn",
        CallPurpose::AssistantAfterReply => "assistant_after_reply",
        CallPurpose::AssistantPromptLayout => "assistant_prompt_layout",
        CallPurpose::AssistantHook => "assistant_hook",
        CallPurpose::AssistantRuntime => "assistant_runtime",
        CallPurpose::AssistantTool => "assistant_tool",
        CallPurpose::AssistantCommand => "assistant_command",
    }
}

fn slow_call_threshold_ms(purpose: CallPurpose) -> u64 {
    match purpose {
        CallPurpose::ProviderGenerate
        | CallPurpose::ProviderResume
        | CallPurpose::AssistantTool => 30_000,
        CallPurpose::Activate
        | CallPurpose::Deactivate
        | CallPurpose::RenderSettings
        | CallPurpose::SettingsEvent
        | CallPurpose::NodeAction
        | CallPurpose::HostEvent
        | CallPurpose::ProviderBind
        | CallPurpose::ProviderCancel
        | CallPurpose::ProviderPrice
        | CallPurpose::ProviderBalance
        | CallPurpose::AssistantPrompt
        | CallPurpose::AssistantBeforeTurn
        | CallPurpose::AssistantAfterReply
        | CallPurpose::AssistantPromptLayout
        | CallPurpose::AssistantHook
        | CallPurpose::AssistantRuntime
        | CallPurpose::AssistantCommand => 1_000,
    }
}

fn deadline_reached_for(deadline: &Arc<crate::contracts::CallDeadline>) -> bool {
    deadline.is_expired()
}

fn call_deadline_reached(call: &CallContext) -> bool {
    deadline_reached_for(&call.deadline_handle())
}

fn active_duration_ms(elapsed: Duration, suspended: Duration) -> u64 {
    elapsed.saturating_sub(suspended).as_millis() as u64
}

async fn wait_for_deadline(deadline: Arc<crate::contracts::CallDeadline>) {
    loop {
        match deadline.effective() {
            Some(deadline_at) => {
                if Instant::now() >= deadline_at {
                    return;
                }
                tokio::time::sleep_until(deadline_at.into()).await;
                if deadline
                    .effective()
                    .is_some_and(|current| Instant::now() >= current)
                {
                    return;
                }
            }
            None => tokio::time::sleep(Duration::from_millis(5)).await,
        }
    }
}

const HOSTCALL_FUEL: usize = 262_144;
const MEDIA_HOSTCALL_FUEL: usize = MAX_CALL_STAGING_BYTES as usize + 1024 * 1024;
const MAX_COMPONENT_HANDLES: usize = 4_096;
const MAX_TABLE_ELEMENTS: usize = 10_000;
const FAULT_LIMIT: usize = 3;
const FAULT_WINDOW: Duration = Duration::from_secs(600);
const MAX_MEDIA_READ_BYTES: u32 = 4 * 1024 * 1024;
const MAX_AUDIO_CONVERSION_BYTES: u64 = 32 * 1024 * 1024;
const MAX_CALL_STAGING_FILES: usize = 8;
const MAX_CALL_STAGING_BYTES: u64 = 256 * 1024 * 1024;
const PROVIDER_DOMAIN_CODES: [&str; 12] = [
    "providers.unauthorized",
    "providers.rate_limited",
    "providers.server_error",
    "providers.network",
    "providers.bad_response",
    "providers.task_failed",
    "providers.result_unknown",
    "providers.unsupported",
    "providers.invalid_config",
    "providers.request_too_large",
    "providers.cancelled",
    "providers.audio_conversion_unavailable",
];
const COMPONENT_CACHE_FORMAT: &str = "openflow-wasmtime-component-cache-v1";
const COMPONENT_CACHE_MAGIC: &[u8] = b"openflow-cwasm01";
const COMPONENT_CACHE_DIGEST_BYTES: usize = 32;
const COMPONENT_CACHE_COMPAT_PREFIX_LEN: usize = 16;
const MAX_COMPONENT_CACHE_BYTES: u64 = 128 * 1024 * 1024;

mod interactive_abi {
    wasmtime::component::bindgen!({
        path: "wit",
        world: "interactive-plugin",
        imports: { default: async | trappable },
        exports: { default: async },
    });
}

mod interactive_abi_v1_3 {
    wasmtime::component::bindgen!({
        path: "wit/v1_3",
        world: "interactive-plugin",
        imports: { default: async | trappable },
        exports: { default: async },
    });
}

mod interactive_abi_v1_4 {
    wasmtime::component::bindgen!({
        path: "wit/v1_4",
        world: "interactive-plugin",
        imports: { default: async | trappable },
        exports: { default: async },
    });
}

mod interactive_abi_v1_5 {
    wasmtime::component::bindgen!({
        path: "wit/v1_5",
        world: "interactive-plugin",
        imports: { default: async | trappable },
        exports: { default: async },
    });
}

use interactive_abi_v1_4::exports::openflow::plugin::guest_assistant as assistant_guest_abi;
use interactive_abi_v1_5::openflow::plugin::types as interactive_v1_5_types;
use interactive_abi_v1_4::openflow::plugin::host_assistant as assistant_host_abi;
use interactive_abi_v1_4::openflow::plugin::types as assistant_types_abi;

mod media_abi {
    wasmtime::component::bindgen!({
        path: "wit",
        world: "media-provider-plugin",
        imports: { default: async | trappable },
        exports: { default: async },
    });
}

mod media_abi_v1_1 {
    wasmtime::component::bindgen!({
        path: "wit/v1_1",
        world: "media-provider-plugin",
        imports: { default: async | trappable },
        exports: { default: async },
    });
}

mod media_abi_v1_2 {
    wasmtime::component::bindgen!({
        path: "wit/v1_2",
        world: "media-provider-plugin",
        imports: { default: async | trappable },
        exports: { default: async },
    });
}

mod browser_abi {
    wasmtime::component::bindgen!({
        path: "wit",
        world: "browser-plugin",
        imports: { default: async | trappable },
        exports: { default: async },
    });
}

#[derive(Clone, Debug)]
pub struct HostConfig {
    runtime: tokio::runtime::Handle,
    max_call_fuel: u64,
    general_timeout: Duration,
    node_action_timeout: Duration,
    provider_bind_timeout: Duration,
    provider_generate_timeout: Duration,
    provider_generate_long_timeout: Duration,
    provider_resume_timeout: Duration,
    provider_cancel_timeout: Duration,
    provider_price_timeout: Duration,
    provider_balance_timeout: Duration,
    assistant_prompt_timeout: Duration,
    assistant_before_turn_timeout: Duration,
    assistant_after_reply_timeout: Duration,
    assistant_prompt_layout_timeout: Duration,
    assistant_hook_timeout: Duration,
    assistant_runtime_timeout: Duration,
    assistant_tool_timeout: Duration,
    assistant_command_timeout: Duration,
    activation_timeout: Duration,
    compile_timeout: Duration,
    deactivation_timeout: Duration,
    cache_directory: Option<PathBuf>,
    max_queued_calls: usize,
    max_inflight_calls: usize,
    max_long_inflight_calls: usize,
    max_live_stores: usize,
    max_memory_bytes: usize,
    media_max_memory_bytes: usize,
    media_call_fuel: u64,
    max_wasm_stack_bytes: usize,
    epoch_tick: Duration,
}

impl HostConfig {
    pub fn new(runtime: tokio::runtime::Handle) -> Self {
        Self {
            runtime,
            max_call_fuel: 10_000_000,
            general_timeout: Duration::from_secs(10),
            node_action_timeout: Duration::from_secs(120),
            provider_bind_timeout: Duration::from_secs(15),
            provider_generate_timeout: Duration::from_secs(60),
            provider_generate_long_timeout: Duration::from_secs(20 * 60),
            provider_resume_timeout: Duration::from_secs(60),
            provider_cancel_timeout: Duration::from_secs(30),
            provider_price_timeout: Duration::from_secs(8),
            provider_balance_timeout: Duration::from_secs(20),
            assistant_prompt_timeout: Duration::from_secs(5),
            assistant_before_turn_timeout: Duration::from_secs(5),
            assistant_after_reply_timeout: Duration::from_secs(5),
            assistant_prompt_layout_timeout: Duration::from_millis(500),
            assistant_hook_timeout: Duration::from_secs(5),
            assistant_runtime_timeout: Duration::from_millis(250),
            assistant_tool_timeout: Duration::from_secs(60),
            assistant_command_timeout: Duration::from_secs(10),
            activation_timeout: Duration::from_secs(5),
            compile_timeout: Duration::from_secs(60),
            deactivation_timeout: Duration::from_millis(500),
            cache_directory: None,
            max_queued_calls: 32,
            max_inflight_calls: 8,
            max_long_inflight_calls: 2,
            max_live_stores: 32,
            max_memory_bytes: 64 * 1024 * 1024,
            media_max_memory_bytes: 512 * 1024 * 1024,
            media_call_fuel: 1_000_000_000,
            max_wasm_stack_bytes: 1024 * 1024,
            epoch_tick: Duration::from_millis(20),
        }
    }

    pub fn with_max_call_fuel(mut self, fuel: u64) -> Self {
        self.max_call_fuel = fuel;
        self
    }

    pub fn with_general_timeout(mut self, timeout: Duration) -> Self {
        self.general_timeout = timeout;
        self
    }

    pub fn with_node_action_timeout(mut self, timeout: Duration) -> Self {
        self.node_action_timeout = timeout;
        self
    }

    pub fn with_provider_bind_timeout(mut self, timeout: Duration) -> Self {
        self.provider_bind_timeout = timeout;
        self
    }

    pub fn with_provider_generate_timeout(mut self, timeout: Duration) -> Self {
        self.provider_generate_timeout = timeout;
        self
    }

    pub fn with_provider_generate_long_timeout(mut self, timeout: Duration) -> Self {
        self.provider_generate_long_timeout = timeout;
        self
    }

    pub fn with_provider_resume_timeout(mut self, timeout: Duration) -> Self {
        self.provider_resume_timeout = timeout;
        self
    }

    pub fn with_provider_cancel_timeout(mut self, timeout: Duration) -> Self {
        self.provider_cancel_timeout = timeout;
        self
    }

    pub fn with_provider_price_timeout(mut self, timeout: Duration) -> Self {
        self.provider_price_timeout = timeout;
        self
    }

    pub fn with_provider_balance_timeout(mut self, timeout: Duration) -> Self {
        self.provider_balance_timeout = timeout;
        self
    }

    pub fn with_assistant_prompt_timeout(mut self, timeout: Duration) -> Self {
        self.assistant_prompt_timeout = timeout;
        self
    }

    pub fn with_assistant_before_turn_timeout(mut self, timeout: Duration) -> Self {
        self.assistant_before_turn_timeout = timeout;
        self
    }

    pub fn with_assistant_after_reply_timeout(mut self, timeout: Duration) -> Self {
        self.assistant_after_reply_timeout = timeout;
        self
    }

    pub fn with_assistant_prompt_layout_timeout(mut self, timeout: Duration) -> Self {
        self.assistant_prompt_layout_timeout = timeout;
        self
    }

    pub fn with_assistant_hook_timeout(mut self, timeout: Duration) -> Self {
        self.assistant_hook_timeout = timeout;
        self
    }

    pub fn with_assistant_runtime_timeout(mut self, timeout: Duration) -> Self {
        self.assistant_runtime_timeout = timeout;
        self
    }

    pub fn with_assistant_tool_timeout(mut self, timeout: Duration) -> Self {
        self.assistant_tool_timeout = timeout;
        self
    }

    pub fn with_assistant_command_timeout(mut self, timeout: Duration) -> Self {
        self.assistant_command_timeout = timeout;
        self
    }

    pub fn with_activation_timeout(mut self, timeout: Duration) -> Self {
        self.activation_timeout = timeout;
        self
    }

    pub fn with_compile_timeout(mut self, timeout: Duration) -> Self {
        self.compile_timeout = timeout;
        self
    }

    pub fn with_deactivation_timeout(mut self, timeout: Duration) -> Self {
        self.deactivation_timeout = timeout;
        self
    }

    pub fn with_cache_directory(mut self, directory: PathBuf) -> Self {
        self.cache_directory = Some(directory);
        self
    }

    pub fn with_max_queued_calls(mut self, calls: usize) -> Self {
        self.max_queued_calls = calls;
        self
    }

    pub fn with_max_inflight_calls(mut self, calls: usize) -> Self {
        self.max_inflight_calls = calls;
        self
    }

    pub fn with_max_long_inflight_calls(mut self, calls: usize) -> Self {
        self.max_long_inflight_calls = calls;
        self
    }

    pub fn with_max_live_stores(mut self, stores: usize) -> Self {
        self.max_live_stores = stores;
        self
    }

    pub fn with_max_memory_bytes(mut self, bytes: usize) -> Self {
        self.max_memory_bytes = bytes;
        self
    }

    pub fn with_media_max_memory_bytes(mut self, bytes: usize) -> Self {
        self.media_max_memory_bytes = bytes;
        self
    }

    pub fn with_media_call_fuel(mut self, fuel: u64) -> Self {
        self.media_call_fuel = fuel;
        self
    }

    pub fn with_max_wasm_stack_bytes(mut self, bytes: usize) -> Self {
        self.max_wasm_stack_bytes = bytes;
        self
    }

    pub fn with_epoch_tick(mut self, tick: Duration) -> Self {
        self.epoch_tick = tick;
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LegacyMapping {
    format_id: String,
    remote_id_key: Option<String>,
    model_key: Option<String>,
    media_type_key: String,
}

impl LegacyMapping {
    pub fn new(format_id: impl Into<String>, media_type_key: impl Into<String>) -> Self {
        Self {
            format_id: format_id.into(),
            remote_id_key: None,
            model_key: None,
            media_type_key: media_type_key.into(),
        }
    }

    pub fn with_remote_id_key(mut self, key: impl Into<String>) -> Self {
        self.remote_id_key = Some(key.into());
        self
    }

    pub fn with_model_key(mut self, key: impl Into<String>) -> Self {
        self.model_key = Some(key.into());
        self
    }

    pub fn format_id(&self) -> &str {
        &self.format_id
    }

    pub fn remote_id_key(&self) -> Option<&str> {
        self.remote_id_key.as_deref()
    }

    pub fn model_key(&self) -> Option<&str> {
        self.model_key.as_deref()
    }

    pub fn media_type_key(&self) -> &str {
        &self.media_type_key
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProviderCatalog {
    descriptor_json: String,
    model_schemas_json: String,
    legacy_mappings: Vec<LegacyMapping>,
}

impl ProviderCatalog {
    pub fn new(
        descriptor_json: impl Into<String>,
        model_schemas_json: impl Into<String>,
        legacy_mappings: Vec<LegacyMapping>,
    ) -> Self {
        Self {
            descriptor_json: descriptor_json.into(),
            model_schemas_json: model_schemas_json.into(),
            legacy_mappings,
        }
    }

    pub fn descriptor_json(&self) -> &str {
        &self.descriptor_json
    }

    pub fn model_schemas_json(&self) -> &str {
        &self.model_schemas_json
    }

    pub fn legacy_mappings(&self) -> &[LegacyMapping] {
        &self.legacy_mappings
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProviderBinding {
    provider_id: String,
    settings_json: String,
}

impl ProviderBinding {
    pub fn new(provider_id: impl Into<String>, settings_json: impl Into<String>) -> Self {
        Self {
            provider_id: provider_id.into(),
            settings_json: settings_json.into(),
        }
    }

    pub fn provider_id(&self) -> &str {
        &self.provider_id
    }

    pub fn settings_json(&self) -> &str {
        &self.settings_json
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProviderReference {
    role: String,
    media: MediaHandle,
    media_type: PluginMediaType,
}

impl ProviderReference {
    pub fn new(role: impl Into<String>, media: MediaHandle, media_type: PluginMediaType) -> Self {
        Self {
            role: role.into(),
            media,
            media_type,
        }
    }

    pub fn role(&self) -> &str {
        &self.role
    }

    pub fn media(&self) -> &MediaHandle {
        &self.media
    }

    pub fn media_type(&self) -> PluginMediaType {
        self.media_type
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProviderGenerateRequest {
    model_id: String,
    media_type: PluginMediaType,
    prompt: String,
    negative_prompt: Option<String>,
    mode: String,
    parameters_json: String,
    references: Vec<ProviderReference>,
    reference_order: Vec<u32>,
}

impl ProviderGenerateRequest {
    pub fn new(
        model_id: impl Into<String>,
        media_type: PluginMediaType,
        prompt: impl Into<String>,
        mode: impl Into<String>,
        parameters_json: impl Into<String>,
    ) -> Self {
        Self {
            model_id: model_id.into(),
            media_type,
            prompt: prompt.into(),
            negative_prompt: None,
            mode: mode.into(),
            parameters_json: parameters_json.into(),
            references: Vec::new(),
            reference_order: Vec::new(),
        }
    }

    pub fn with_negative_prompt(mut self, prompt: impl Into<String>) -> Self {
        self.negative_prompt = Some(prompt.into());
        self
    }

    pub fn with_references(mut self, references: Vec<ProviderReference>) -> Self {
        self.references = references;
        self
    }

    pub fn with_reference_order(mut self, order: Vec<u32>) -> Self {
        self.reference_order = order;
        self
    }

    pub fn model_id(&self) -> &str {
        &self.model_id
    }

    pub fn media_type(&self) -> PluginMediaType {
        self.media_type
    }

    pub fn prompt(&self) -> &str {
        &self.prompt
    }

    pub fn negative_prompt(&self) -> Option<&str> {
        self.negative_prompt.as_deref()
    }

    pub fn mode(&self) -> &str {
        &self.mode
    }

    pub fn parameters_json(&self) -> &str {
        &self.parameters_json
    }

    pub fn references(&self) -> &[ProviderReference] {
        &self.references
    }

    pub fn reference_order(&self) -> &[u32] {
        &self.reference_order
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProviderTaskData {
    remote_id: Option<String>,
    extra_json: String,
}

impl ProviderTaskData {
    pub fn new(remote_id: Option<String>, extra_json: impl Into<String>) -> Self {
        Self {
            remote_id,
            extra_json: extra_json.into(),
        }
    }

    pub fn remote_id(&self) -> Option<&str> {
        self.remote_id.as_deref()
    }

    pub fn extra_json(&self) -> &str {
        &self.extra_json
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ProviderArtifact {
    Remote {
        url: String,
        expires_at_unix_ms: Option<u64>,
    },
    Inline {
        media_type: PluginMediaType,
        bytes: Vec<u8>,
    },
    Staged {
        staging: StagingFile,
    },
}

enum MediaArtifact {
    Remote {
        url: String,
        expires_at_unix_ms: Option<u64>,
    },
    Inline {
        media_type: PluginMediaType,
        bytes: Vec<u8>,
    },
    Staged {
        token: String,
    },
}

enum MediaSubmission {
    Pending(ProviderTaskData),
    Deferred(Option<f32>),
    Completed(Vec<MediaArtifact>),
}

enum MediaPoll {
    Waiting(Option<f32>),
    Completed(Vec<MediaArtifact>),
    Failed,
    Cancelled,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ProviderSubmission {
    Pending(ProviderTaskData),
    Deferred(Option<f32>),
    Completed(Vec<ProviderArtifact>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum ProviderPoll {
    Waiting(Option<f32>),
    Completed(Vec<ProviderArtifact>),
    Failed,
    Cancelled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProviderCancelOutcome {
    Cancelled,
    AlreadyFinished,
    Unsupported,
    Unconfirmed,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProviderPriceRequest {
    model_id: String,
    media_type: Option<PluginMediaType>,
    parameters_json: String,
    reference_metadata_json: String,
}

impl ProviderPriceRequest {
    pub fn new(
        model_id: impl Into<String>,
        parameters_json: impl Into<String>,
        reference_metadata_json: impl Into<String>,
    ) -> Self {
        Self {
            model_id: model_id.into(),
            media_type: None,
            parameters_json: parameters_json.into(),
            reference_metadata_json: reference_metadata_json.into(),
        }
    }

    pub fn with_media_type(mut self, media_type: PluginMediaType) -> Self {
        self.media_type = Some(media_type);
        self
    }

    pub fn model_id(&self) -> &str {
        &self.model_id
    }

    pub fn media_type(&self) -> Option<PluginMediaType> {
        self.media_type
    }

    pub fn parameters_json(&self) -> &str {
        &self.parameters_json
    }

    pub fn reference_metadata_json(&self) -> &str {
        &self.reference_metadata_json
    }
}

pub struct PluginHost {
    engine: Engine,
    interactive_linker: Linker<StoreData>,
    interactive_linker_v1_3: Linker<StoreData>,
    interactive_linker_v1_4: Linker<StoreData>,
    interactive_linker_v1_5: Linker<StoreData>,
    interactive_linker_v1_5_restricted: Linker<StoreData>,
    media_linker: Linker<StoreData>,
    media_linker_v1_1: Linker<StoreData>,
    media_linker_v1_2: Linker<StoreData>,
    browser_linker: Linker<StoreData>,
    config: HostConfig,
    compile_semaphore: Arc<Semaphore>,
    inflight: Arc<Semaphore>,
    long_inflight: Arc<Semaphore>,
    live_stores: Arc<Semaphore>,
    compiled: Mutex<HashMap<PackageDigest, Arc<Component>>>,
    state: Mutex<HostState>,
    hooks: Arc<Mutex<BTreeMap<(PluginId, PluginGeneration), PluginHandle>>>,
    runtimes: Arc<Mutex<BTreeMap<(PluginId, PluginGeneration), PluginHandle>>>,
    asset_cache: Arc<PackageAssetCache>,
    _ticker: EpochTicker,
}

struct HostState {
    next_generation: u64,
    active: BTreeMap<PluginId, PluginGeneration>,
    generations: BTreeMap<(PluginId, PluginGeneration), PluginHandle>,
}

impl PluginHost {
    pub fn new(config: HostConfig) -> Result<Self, PluginError> {
        let mut engine_config = wasmtime::Config::new();
        engine_config.wasm_component_model(true);
        engine_config.epoch_interruption(true);
        engine_config.consume_fuel(true);
        engine_config.max_wasm_stack(config.max_wasm_stack_bytes);
        let engine = Engine::new(&engine_config).map_err(|_| capability_unavailable())?;

        let mut interactive_linker = Linker::<StoreData>::new(&engine);
        interactive_abi::InteractivePlugin::add_to_linker::<StoreData, HasSelf<StoreData>>(
            &mut interactive_linker,
            |data| data,
        )
        .map_err(|_| capability_unavailable())?;
        let mut interactive_linker_v1_3 = Linker::<StoreData>::new(&engine);
        interactive_abi_v1_3::InteractivePlugin::add_to_linker::<StoreData, HasSelf<StoreData>>(
            &mut interactive_linker_v1_3,
            |data| data,
        )
        .map_err(|_| capability_unavailable())?;
        let mut interactive_linker_v1_4 = Linker::<StoreData>::new(&engine);
        interactive_abi_v1_4::InteractivePlugin::add_to_linker::<StoreData, HasSelf<StoreData>>(
            &mut interactive_linker_v1_4,
            |data| data,
        )
        .map_err(|_| capability_unavailable())?;
        let mut interactive_linker_v1_5 = Linker::<StoreData>::new(&engine);
        interactive_abi_v1_5::InteractivePlugin::add_to_linker::<StoreData, HasSelf<StoreData>>(
            &mut interactive_linker_v1_5,
            |data| data,
        )
        .map_err(|_| capability_unavailable())?;
        let interactive_linker_v1_5_restricted = restricted_interactive_linker_v1_5(&engine)?;
        let mut media_linker = Linker::<StoreData>::new(&engine);
        media_abi::MediaProviderPlugin::add_to_linker::<StoreData, HasSelf<StoreData>>(
            &mut media_linker,
            |data| data,
        )
        .map_err(|_| capability_unavailable())?;
        let mut media_linker_v1_1 = Linker::<StoreData>::new(&engine);
        media_abi_v1_1::MediaProviderPlugin::add_to_linker::<StoreData, HasSelf<StoreData>>(
            &mut media_linker_v1_1,
            |data| data,
        )
        .map_err(|_| capability_unavailable())?;
        let mut media_linker_v1_2 = Linker::<StoreData>::new(&engine);
        media_abi_v1_2::MediaProviderPlugin::add_to_linker::<StoreData, HasSelf<StoreData>>(
            &mut media_linker_v1_2,
            |data| data,
        )
        .map_err(|_| capability_unavailable())?;
        let mut browser_linker = Linker::<StoreData>::new(&engine);
        browser_abi::BrowserPlugin::add_to_linker::<StoreData, HasSelf<StoreData>>(
            &mut browser_linker,
            |data| data,
        )
        .map_err(|_| capability_unavailable())?;

        let ticker = EpochTicker::spawn(&engine, &config.runtime, config.epoch_tick);
        let compile_semaphore = Arc::new(Semaphore::new(1));
        let inflight = Arc::new(Semaphore::new(config.max_inflight_calls.max(1)));
        let long_inflight = Arc::new(Semaphore::new(config.max_long_inflight_calls.max(1)));
        let live_stores = Arc::new(Semaphore::new(config.max_live_stores.max(1)));

        Ok(Self {
            engine,
            interactive_linker,
            interactive_linker_v1_3,
            interactive_linker_v1_4,
            interactive_linker_v1_5,
            interactive_linker_v1_5_restricted,
            media_linker,
            media_linker_v1_1,
            media_linker_v1_2,
            browser_linker,
            config,
            compile_semaphore,
            inflight,
            long_inflight,
            live_stores,
            compiled: Mutex::new(HashMap::new()),
            state: Mutex::new(HostState {
                next_generation: 0,
                active: BTreeMap::new(),
                generations: BTreeMap::new(),
            }),
            hooks: Arc::new(Mutex::new(BTreeMap::new())),
            runtimes: Arc::new(Mutex::new(BTreeMap::new())),
            asset_cache: Arc::new(PackageAssetCache::new()),
            _ticker: ticker,
        })
    }

    pub fn inspect(&self, package: &[u8]) -> Result<InspectedPackage, PluginError> {
        let inspected = inspect_package(package)?;
        let verified = VerifiedPackage::parse(package)?;
        let (component, from_memory, from_disk) = self.load_or_compile_component(&verified)?;
        let abi_checked = match inspected.manifest().world() {
            PluginWorld::Interactive => {
                self.check_interactive(&component, inspected.manifest().wit_version())?;
                true
            }
            PluginWorld::MediaProvider => {
                self.check_media(&component, inspected.manifest().wit_version())?;
                true
            }
            PluginWorld::Browser => {
                self.check_browser(&component)?;
                true
            }
        };
        if !from_memory {
            if !from_disk && let Some(target) = self.component_cache_target(verified.digest()) {
                write_component_cache_file(&target, &component);
            }
            self.cache_component(verified.digest(), &component);
        }
        Ok(InspectedPackage::new(
            inspected.manifest().clone(),
            inspected.digest().clone(),
            inspected.archive_bytes(),
            inspected.unpacked_bytes(),
            inspected.entry_count(),
            abi_checked,
        ))
    }

    pub async fn load(
        &self,
        package: Vec<u8>,
        grants: PermissionGrants,
        services: Arc<dyn HostServices>,
    ) -> Result<PluginHandle, PluginError> {
        let started = Instant::now();
        let verified = match VerifiedPackage::parse(&package) {
            Ok(verified) => verified,
            Err(error) => {
                logging::warn!(
                    error.code = error.code().as_str(),
                    duration_ms = started.elapsed().as_millis() as u64,
                    "plugins.load_failed"
                );
                return Err(error);
            }
        };
        self.asset_cache.get_or_insert_from_package(&verified);
        let manifest = verified.manifest().clone();
        let world = manifest.world();
        let digest = verified.digest().clone();
        let component = match self
            .component_async(&verified, self.config.compile_timeout)
            .await
        {
            Ok(component) => component,
            Err(error) => {
                logging::warn!(
                    plugin_id = %manifest.id(),
                    error.code = error.code().as_str(),
                    duration_ms = started.elapsed().as_millis() as u64,
                    "plugins.load_failed"
                );
                return Err(error);
            }
        };
        let store_permit = match self
            .live_stores
            .clone()
            .try_acquire_owned()
            .map_err(|_| resource_limit())
        {
            Ok(permit) => permit,
            Err(error) => {
                logging::warn!(
                    plugin_id = %manifest.id(),
                    error.code = error.code().as_str(),
                    duration_ms = started.elapsed().as_millis() as u64,
                    "plugins.load_failed"
                );
                return Err(error);
            }
        };
        let generation = self.next_generation();
        let localization = match verified.localization() {
            Ok(localization) => localization,
            Err(error) => {
                logging::warn!(
                    plugin_id = %manifest.id(),
                    generation = generation.get(),
                    error.code = error.code().as_str(),
                    duration_ms = started.elapsed().as_millis() as u64,
                    "plugins.load_failed"
                );
                return Err(error);
            }
        };
        let scope = PluginScope::new(manifest.id().clone(), digest.clone(), generation, grants);
        let meta = Arc::new(PluginMeta {
            manifest,
            digest,
            generation,
            localization,
            world,
            scope,
            services,
            role: PluginInstanceRole::Main,
            asset_cache: self.asset_cache.clone(),
        });
        let world_store = match activate_world(
            &self.engine,
            &self.interactive_linker,
            &self.interactive_linker_v1_3,
            &self.interactive_linker_v1_4,
            &self.interactive_linker_v1_5,
            &self.media_linker,
            &self.media_linker_v1_1,
            &self.media_linker_v1_2,
            &self.browser_linker,
            &self.config,
            &component,
            meta.clone(),
        )
        .await
        {
            Ok(world_store) => world_store,
            Err(error) => {
                logging::warn!(
                    plugin_id = %meta.manifest.id(),
                    generation = generation.get(),
                    error.code = error.code().as_str(),
                    duration_ms = started.elapsed().as_millis() as u64,
                    "plugins.load_failed"
                );
                return Err(error);
            }
        };
        let reactivator = Arc::new(Reactivator {
            engine: self.engine.clone(),
            interactive_linker: self.interactive_linker.clone(),
            interactive_linker_v1_3: self.interactive_linker_v1_3.clone(),
            interactive_linker_v1_4: self.interactive_linker_v1_4.clone(),
            interactive_linker_v1_5: self.interactive_linker_v1_5.clone(),
            interactive_linker_v1_5_restricted: self.interactive_linker_v1_5_restricted.clone(),
            media_linker: self.media_linker.clone(),
            media_linker_v1_1: self.media_linker_v1_1.clone(),
            media_linker_v1_2: self.media_linker_v1_2.clone(),
            browser_linker: self.browser_linker.clone(),
            component,
            config: self.config.clone(),
            live_stores: self.live_stores.clone(),
        });

        let (sender, receiver) = mpsc::channel(self.config.max_queued_calls.max(1));
        let shared = Arc::new(HandleShared {
            meta: meta.clone(),
            state: Mutex::new(PluginState::Active),
            cancel: CancellationToken::new(),
            draining: AtomicBool::new(false),
            faults: Mutex::new(Vec::new()),
            sender,
            inflight: self.inflight.clone(),
            long_inflight: self.long_inflight.clone(),
            general_timeout: self.config.general_timeout,
            node_action_timeout: self.config.node_action_timeout,
            provider_bind_timeout: self.config.provider_bind_timeout,
            provider_generate_timeout: self.config.provider_generate_timeout,
            provider_generate_long_timeout: self.config.provider_generate_long_timeout,
            provider_resume_timeout: self.config.provider_resume_timeout,
            provider_cancel_timeout: self.config.provider_cancel_timeout,
            provider_price_timeout: self.config.provider_price_timeout,
            provider_balance_timeout: self.config.provider_balance_timeout,
            assistant_prompt_timeout: self.config.assistant_prompt_timeout,
            assistant_before_turn_timeout: self.config.assistant_before_turn_timeout,
            assistant_after_reply_timeout: self.config.assistant_after_reply_timeout,
            assistant_prompt_layout_timeout: self.config.assistant_prompt_layout_timeout,
            assistant_hook_timeout: self.config.assistant_hook_timeout,
            assistant_runtime_timeout: self.config.assistant_runtime_timeout,
            assistant_tool_timeout: self.config.assistant_tool_timeout,
            assistant_command_timeout: self.config.assistant_command_timeout,
            deactivation_timeout: self.config.deactivation_timeout,
            max_call_fuel: call_fuel(&self.config, world),
            hooks: Some(self.hooks.clone()),
            runtimes: Some(self.runtimes.clone()),
        });
        let handle = PluginHandle {
            shared: shared.clone(),
            task: Arc::new(Mutex::new(None)),
        };
        let task = self.config.runtime.spawn(run_actor(
            Some(world_store),
            Some(store_permit),
            reactivator,
            shared,
            receiver,
        ));
        *handle.lock_task() = Some(task);
        {
            let mut state = self.lock_state();
            state
                .generations
                .insert((meta.manifest.id().clone(), generation), handle.clone());
            state.active.insert(meta.manifest.id().clone(), generation);
        }
        logging::info!(
            plugin_id = %meta.manifest.id(),
            generation = generation.get(),
            duration_ms = started.elapsed().as_millis() as u64,
            "plugins.loaded"
        );
        Ok(handle)
    }

    pub async fn unload(&self, id: &PluginId) -> Result<(), PluginError> {
        let generations = {
            let state = self.lock_state();
            state
                .generations
                .keys()
                .filter(|(plugin, _)| plugin == id)
                .map(|(_, generation)| *generation)
                .collect::<Vec<_>>()
        };
        for generation in generations {
            self.unload_generation(id, generation).await?;
        }
        Ok(())
    }

    pub async fn unload_generation(
        &self,
        id: &PluginId,
        generation: PluginGeneration,
    ) -> Result<(), PluginError> {
        let generation = {
            let mut resolved = generation;
            {
                let hooks = self.lock_hooks();
                if let Some(main_generation) = hooks
                    .iter()
                    .find(|((plugin, _), hook)| plugin == id && hook.generation() == generation)
                    .map(|((_, main_generation), _)| *main_generation)
                {
                    resolved = main_generation;
                }
            }
            {
                let runtimes = self.lock_runtimes();
                if let Some(main_generation) = runtimes
                    .iter()
                    .find(|((plugin, _), runtime)| {
                        plugin == id && runtime.generation() == generation
                    })
                    .map(|((_, main_generation), _)| *main_generation)
                {
                    resolved = main_generation;
                }
            }
            resolved
        };
        let hook = self.lock_hooks().remove(&(id.clone(), generation));
        if let Some(hook) = hook {
            self.stop_instance(hook).await;
        }
        let runtime = self.lock_runtimes().remove(&(id.clone(), generation));
        if let Some(runtime) = runtime {
            self.stop_instance(runtime).await;
        }
        let handle = {
            let state = self.lock_state();
            state.generations.get(&(id.clone(), generation)).cloned()
        };
        let Some(handle) = handle else {
            return Ok(());
        };
        self.stop_instance(handle).await;
        {
            let mut state = self.lock_state();
            state.generations.remove(&(id.clone(), generation));
            if state.active.get(id) == Some(&generation) {
                state.active.remove(id);
            }
        }
        Ok(())
    }

    async fn stop_instance(&self, handle: PluginHandle) {
        stop_handle(handle, self.config.deactivation_timeout).await;
    }

    fn lock_hooks(
        &self,
    ) -> MutexGuard<'_, BTreeMap<(PluginId, PluginGeneration), PluginHandle>> {
        lock_hooks_map(&self.hooks)
    }

    fn lock_runtimes(
        &self,
    ) -> MutexGuard<'_, BTreeMap<(PluginId, PluginGeneration), PluginHandle>> {
        lock_hooks_map(&self.runtimes)
    }

    pub async fn create_hook_instance(
        &self,
        id: &PluginId,
        generation: PluginGeneration,
    ) -> Result<PluginHandle, PluginError> {
        let main = {
            let state = self.lock_state();
            state.generations.get(&(id.clone(), generation)).cloned()
        };
        let main = main.ok_or_else(stale_handle)?;
        if main.role() != PluginInstanceRole::Main {
            return Err(capability_unavailable());
        }
        if main.state() != PluginState::Active {
            return Err(stale_handle());
        }
        if !main.supports_assistant_exports() {
            return Err(capability_unavailable());
        }
        let existing = self.lock_hooks().get(&(id.clone(), generation)).cloned();
        if let Some(existing) = existing {
            if existing.state() == PluginState::Active {
                return Ok(existing);
            }
            let stale = self.lock_hooks().remove(&(id.clone(), generation));
            if let Some(stale) = stale {
                self.stop_instance(stale).await;
            }
        }
        let store_permit = self
            .live_stores
            .clone()
            .try_acquire_owned()
            .map_err(|_| resource_limit())?;
        let hook_generation = self.next_generation();
        let components = match self.cached_component(main.digest()) {
            Some(component) => component,
            None => return Err(capability_unavailable()),
        };
        let grants = main.scope().grants().clone();
        let scope = PluginScope::new(id.clone(), main.digest().clone(), hook_generation, grants);
        let meta = Arc::new(PluginMeta {
            manifest: main.shared.meta.manifest.clone(),
            digest: main.shared.meta.digest.clone(),
            generation: hook_generation,
            localization: main.shared.meta.localization.clone(),
            world: main.shared.meta.world,
            scope,
            services: main.shared.meta.services.clone(),
            role: PluginInstanceRole::Hook,
            asset_cache: main.shared.meta.asset_cache.clone(),
        });
        let world_store = instantiate_hook_world(
            &self.engine,
            &self.interactive_linker_v1_4,
            &self.interactive_linker_v1_5_restricted,
            &self.config,
            &components,
            meta.clone(),
        )
        .await?;
        let reactivator = Arc::new(Reactivator {
            engine: self.engine.clone(),
            interactive_linker: self.interactive_linker.clone(),
            interactive_linker_v1_3: self.interactive_linker_v1_3.clone(),
            interactive_linker_v1_4: self.interactive_linker_v1_4.clone(),
            interactive_linker_v1_5: self.interactive_linker_v1_5.clone(),
            interactive_linker_v1_5_restricted: self.interactive_linker_v1_5_restricted.clone(),
            media_linker: self.media_linker.clone(),
            media_linker_v1_1: self.media_linker_v1_1.clone(),
            media_linker_v1_2: self.media_linker_v1_2.clone(),
            browser_linker: self.browser_linker.clone(),
            component: components,
            config: self.config.clone(),
            live_stores: self.live_stores.clone(),
        });
        let (sender, receiver) = mpsc::channel(self.config.max_queued_calls.max(1));
        let inflight = Arc::new(Semaphore::new(self.config.max_inflight_calls.max(1)));
        let long_inflight = Arc::new(Semaphore::new(self.config.max_long_inflight_calls.max(1)));
        let shared = Arc::new(HandleShared {
            meta: meta.clone(),
            state: Mutex::new(PluginState::Active),
            cancel: CancellationToken::new(),
            draining: AtomicBool::new(false),
            faults: Mutex::new(Vec::new()),
            sender,
            inflight,
            long_inflight,
            general_timeout: self.config.general_timeout,
            node_action_timeout: self.config.node_action_timeout,
            provider_bind_timeout: self.config.provider_bind_timeout,
            provider_generate_timeout: self.config.provider_generate_timeout,
            provider_generate_long_timeout: self.config.provider_generate_long_timeout,
            provider_resume_timeout: self.config.provider_resume_timeout,
            provider_cancel_timeout: self.config.provider_cancel_timeout,
            provider_price_timeout: self.config.provider_price_timeout,
            provider_balance_timeout: self.config.provider_balance_timeout,
            assistant_prompt_timeout: self.config.assistant_prompt_timeout,
            assistant_before_turn_timeout: self.config.assistant_before_turn_timeout,
            assistant_after_reply_timeout: self.config.assistant_after_reply_timeout,
            assistant_prompt_layout_timeout: self.config.assistant_prompt_layout_timeout,
            assistant_hook_timeout: self.config.assistant_hook_timeout,
            assistant_runtime_timeout: self.config.assistant_runtime_timeout,
            assistant_tool_timeout: self.config.assistant_tool_timeout,
            assistant_command_timeout: self.config.assistant_command_timeout,
            deactivation_timeout: self.config.deactivation_timeout,
            max_call_fuel: call_fuel(&self.config, meta.world),
            hooks: None,
            runtimes: None,
        });
        let handle = PluginHandle {
            shared: shared.clone(),
            task: Arc::new(Mutex::new(None)),
        };
        let state = self.lock_state();
        if main.state() != PluginState::Active {
            drop(state);
            drop(world_store);
            drop(store_permit);
            return Err(stale_handle());
        }
        if let Some(existing) = self.lock_hooks().get(&(id.clone(), generation)).cloned() {
            drop(state);
            drop(world_store);
            drop(store_permit);
            return Ok(existing);
        }
        let task = self.config.runtime.spawn(run_actor(
            Some(world_store),
            Some(store_permit),
            reactivator,
            shared,
            receiver,
        ));
        *handle.lock_task() = Some(task);
        self.lock_hooks().insert((id.clone(), generation), handle.clone());
        drop(state);
        Ok(handle)
    }

    pub async fn release_hook_instance(
        &self,
        id: &PluginId,
        generation: PluginGeneration,
    ) -> Result<(), PluginError> {
        let main_generation = {
            let hooks = self.lock_hooks();
            hooks
                .iter()
                .find(|((plugin, _), hook)| plugin == id && hook.generation() == generation)
                .map(|((_, main_generation), _)| *main_generation)
                .unwrap_or(generation)
        };
        let hook = self.lock_hooks().remove(&(id.clone(), main_generation));
        if let Some(hook) = hook {
            self.stop_instance(hook).await;
        }
        Ok(())
    }

    pub async fn create_runtime_instance(
        &self,
        id: &PluginId,
        generation: PluginGeneration,
    ) -> Result<PluginHandle, PluginError> {
        let main = {
            let state = self.lock_state();
            state.generations.get(&(id.clone(), generation)).cloned()
        };
        let main = main.ok_or_else(stale_handle)?;
        if main.role() != PluginInstanceRole::Main {
            return Err(capability_unavailable());
        }
        if main.state() != PluginState::Active {
            return Err(stale_handle());
        }
        if !main.supports_v1_5_assistant_exports() {
            return Err(capability_unavailable());
        }
        let existing = self.lock_runtimes().get(&(id.clone(), generation)).cloned();
        if let Some(existing) = existing {
            if existing.state() == PluginState::Active {
                return Ok(existing);
            }
            let stale = self.lock_runtimes().remove(&(id.clone(), generation));
            if let Some(stale) = stale {
                self.stop_instance(stale).await;
            }
        }
        let store_permit = self
            .live_stores
            .clone()
            .try_acquire_owned()
            .map_err(|_| resource_limit())?;
        let runtime_generation = self.next_generation();
        let components = match self.cached_component(main.digest()) {
            Some(component) => component,
            None => return Err(capability_unavailable()),
        };
        let grants = main.scope().grants().clone();
        let scope = PluginScope::new(id.clone(), main.digest().clone(), runtime_generation, grants);
        let meta = Arc::new(PluginMeta {
            manifest: main.shared.meta.manifest.clone(),
            digest: main.shared.meta.digest.clone(),
            generation: runtime_generation,
            localization: main.shared.meta.localization.clone(),
            world: main.shared.meta.world,
            scope,
            services: main.shared.meta.services.clone(),
            role: PluginInstanceRole::Runtime,
            asset_cache: main.shared.meta.asset_cache.clone(),
        });
        let world_store = instantiate_runtime_world(
            &self.engine,
            &self.interactive_linker_v1_5_restricted,
            &self.config,
            &components,
            meta.clone(),
        )
        .await?;
        let reactivator = Arc::new(Reactivator {
            engine: self.engine.clone(),
            interactive_linker: self.interactive_linker.clone(),
            interactive_linker_v1_3: self.interactive_linker_v1_3.clone(),
            interactive_linker_v1_4: self.interactive_linker_v1_4.clone(),
            interactive_linker_v1_5: self.interactive_linker_v1_5.clone(),
            interactive_linker_v1_5_restricted: self.interactive_linker_v1_5_restricted.clone(),
            media_linker: self.media_linker.clone(),
            media_linker_v1_1: self.media_linker_v1_1.clone(),
            media_linker_v1_2: self.media_linker_v1_2.clone(),
            browser_linker: self.browser_linker.clone(),
            component: components,
            config: self.config.clone(),
            live_stores: self.live_stores.clone(),
        });
        let (sender, receiver) = mpsc::channel(self.config.max_queued_calls.max(1));
        let inflight = Arc::new(Semaphore::new(self.config.max_inflight_calls.max(1)));
        let long_inflight = Arc::new(Semaphore::new(self.config.max_long_inflight_calls.max(1)));
        let shared = Arc::new(HandleShared {
            meta: meta.clone(),
            state: Mutex::new(PluginState::Active),
            cancel: CancellationToken::new(),
            draining: AtomicBool::new(false),
            faults: Mutex::new(Vec::new()),
            sender,
            inflight,
            long_inflight,
            general_timeout: self.config.general_timeout,
            node_action_timeout: self.config.node_action_timeout,
            provider_bind_timeout: self.config.provider_bind_timeout,
            provider_generate_timeout: self.config.provider_generate_timeout,
            provider_generate_long_timeout: self.config.provider_generate_long_timeout,
            provider_resume_timeout: self.config.provider_resume_timeout,
            provider_cancel_timeout: self.config.provider_cancel_timeout,
            provider_price_timeout: self.config.provider_price_timeout,
            provider_balance_timeout: self.config.provider_balance_timeout,
            assistant_prompt_timeout: self.config.assistant_prompt_timeout,
            assistant_before_turn_timeout: self.config.assistant_before_turn_timeout,
            assistant_after_reply_timeout: self.config.assistant_after_reply_timeout,
            assistant_prompt_layout_timeout: self.config.assistant_prompt_layout_timeout,
            assistant_hook_timeout: self.config.assistant_hook_timeout,
            assistant_runtime_timeout: self.config.assistant_runtime_timeout,
            assistant_tool_timeout: self.config.assistant_tool_timeout,
            assistant_command_timeout: self.config.assistant_command_timeout,
            deactivation_timeout: self.config.deactivation_timeout,
            max_call_fuel: call_fuel(&self.config, meta.world),
            hooks: None,
            runtimes: None,
        });
        let handle = PluginHandle {
            shared: shared.clone(),
            task: Arc::new(Mutex::new(None)),
        };
        let state = self.lock_state();
        if main.state() != PluginState::Active {
            drop(state);
            drop(world_store);
            drop(store_permit);
            return Err(stale_handle());
        }
        if let Some(existing) = self.lock_runtimes().get(&(id.clone(), generation)).cloned() {
            drop(state);
            drop(world_store);
            drop(store_permit);
            return Ok(existing);
        }
        let task = self.config.runtime.spawn(run_actor(
            Some(world_store),
            Some(store_permit),
            reactivator,
            shared,
            receiver,
        ));
        *handle.lock_task() = Some(task);
        self.lock_runtimes()
            .insert((id.clone(), generation), handle.clone());
        drop(state);
        Ok(handle)
    }

    pub async fn release_runtime_instance(&self, id: &PluginId, generation: PluginGeneration) {
        let main_generation = {
            let runtimes = self.lock_runtimes();
            runtimes
                .iter()
                .find(|((plugin, _), runtime)| plugin == id && runtime.generation() == generation)
                .map(|((_, main_generation), _)| *main_generation)
                .unwrap_or(generation)
        };
        let runtime = self.lock_runtimes().remove(&(id.clone(), main_generation));
        if let Some(runtime) = runtime {
            self.stop_instance(runtime).await;
        }
    }

    pub fn active(&self, id: &PluginId) -> Option<PluginHandle> {
        let state = self.lock_state();
        let generation = state.active.get(id)?;
        state.generations.get(&(id.clone(), *generation)).cloned()
    }

    pub fn list(&self) -> Vec<PluginSummary> {
        let state = self.lock_state();
        state
            .generations
            .values()
            .map(|handle| {
                PluginSummary::new(
                    handle.manifest().clone(),
                    handle.digest().clone(),
                    handle.generation(),
                    handle.state(),
                )
            })
            .collect()
    }

    fn next_generation(&self) -> PluginGeneration {
        let mut state = self.lock_state();
        state.next_generation += 1;
        PluginGeneration::new(state.next_generation)
    }

    fn load_or_compile_component(
        &self,
        verified: &VerifiedPackage,
    ) -> Result<(Arc<Component>, bool, bool), PluginError> {
        if let Some(component) = self.cached_component(verified.digest()) {
            return Ok((component, true, false));
        }
        if let Some(component) = self.load_disk_component(verified.digest()) {
            return Ok((component, false, true));
        }
        let component =
            Arc::new(Component::new(&self.engine, verified.wasm()).map_err(|_| invalid_package())?);
        Ok((component, false, false))
    }

    async fn component_async(
        &self,
        verified: &VerifiedPackage,
        budget: Duration,
    ) -> Result<Arc<Component>, PluginError> {
        if let Some(component) = self.cached_component(verified.digest()) {
            return Ok(component);
        }
        if let Some(component) = self.load_disk_component_async(verified.digest()).await? {
            self.cache_component(verified.digest(), &component);
            return Ok(component);
        }
        let deadline = tokio::time::Instant::now() + budget;
        let permit =
            match tokio::time::timeout_at(deadline, self.compile_semaphore.clone().acquire_owned())
                .await
            {
                Err(_) => return Err(timeout_error()),
                Ok(Err(_)) => return Err(capability_unavailable()),
                Ok(Ok(permit)) => permit,
            };
        if let Some(component) = self.cached_component(verified.digest()) {
            drop(permit);
            return Ok(component);
        }
        if let Some(component) = self.load_disk_component_async(verified.digest()).await? {
            self.cache_component(verified.digest(), &component);
            drop(permit);
            return Ok(component);
        }
        let engine = self.engine.clone();
        let wasm = verified.wasm().to_vec();
        let digest = verified.digest().clone();
        let target = self.component_cache_target(&digest);
        let compiled = tokio::time::timeout_at(
            deadline,
            tokio::task::spawn_blocking(move || {
                let result = Component::new(&engine, &wasm);
                if let Ok(component) = &result
                    && let Some(target) = target.as_ref()
                {
                    write_component_cache_file(target, component);
                }
                drop(permit);
                result
            }),
        )
        .await;
        let component = match compiled {
            Err(_) => return Err(timeout_error()),
            Ok(Err(_)) => return Err(trap_error()),
            Ok(Ok(Err(_))) => return Err(invalid_package()),
            Ok(Ok(Ok(component))) => Arc::new(component),
        };
        self.cache_component(&digest, &component);
        Ok(component)
    }

    fn check_interactive(
        &self,
        component: &Component,
        wit_version: &Version,
    ) -> Result<(), PluginError> {
        if *wit_version == Version::new(1, 5, 0) {
            let pre = self
                .interactive_linker_v1_5
                .instantiate_pre(component)
                .map_err(|_| incompatible_version())?;
            interactive_abi_v1_5::InteractivePluginPre::new(pre)
                .map_err(|_| incompatible_version())?;
        } else if *wit_version == Version::new(1, 4, 0) {
            let pre = self
                .interactive_linker_v1_4
                .instantiate_pre(component)
                .map_err(|_| incompatible_version())?;
            interactive_abi_v1_4::InteractivePluginPre::new(pre)
                .map_err(|_| incompatible_version())?;
        } else if *wit_version == Version::new(1, 3, 0) {
            let pre = self
                .interactive_linker_v1_3
                .instantiate_pre(component)
                .map_err(|_| incompatible_version())?;
            interactive_abi_v1_3::InteractivePluginPre::new(pre)
                .map_err(|_| incompatible_version())?;
        } else {
            let pre = self
                .interactive_linker
                .instantiate_pre(component)
                .map_err(|_| incompatible_version())?;
            interactive_abi::InteractivePluginPre::new(pre).map_err(|_| incompatible_version())?;
        }
        Ok(())
    }

    fn check_media(&self, component: &Component, wit_version: &Version) -> Result<(), PluginError> {
        let guest_export = if *wit_version == Version::new(1, 2, 0) {
            "openflow:plugin/guest-media-provider@1.2.0"
        } else if *wit_version == Version::new(1, 1, 0) {
            "openflow:plugin/guest-media-provider@1.1.0"
        } else {
            "openflow:plugin/guest-media-provider@1.0.0"
        };
        if !component
            .component_type()
            .exports(&self.engine)
            .any(|(name, _)| name == guest_export)
        {
            return Err(incompatible_version());
        }
        if *wit_version == Version::new(1, 2, 0) {
            let pre = self
                .media_linker_v1_2
                .instantiate_pre(component)
                .map_err(|_| incompatible_version())?;
            media_abi_v1_2::MediaProviderPluginPre::new(pre).map_err(|_| incompatible_version())?;
        } else if *wit_version == Version::new(1, 1, 0) {
            let pre = self
                .media_linker_v1_1
                .instantiate_pre(component)
                .map_err(|_| incompatible_version())?;
            media_abi_v1_1::MediaProviderPluginPre::new(pre).map_err(|_| incompatible_version())?;
        } else {
            let pre = self
                .media_linker
                .instantiate_pre(component)
                .map_err(|_| incompatible_version())?;
            media_abi::MediaProviderPluginPre::new(pre).map_err(|_| incompatible_version())?;
        }
        Ok(())
    }

    fn check_browser(&self, component: &Component) -> Result<(), PluginError> {
        let pre = self
            .browser_linker
            .instantiate_pre(component)
            .map_err(|_| incompatible_version())?;
        browser_abi::BrowserPluginPre::new(pre).map_err(|_| incompatible_version())?;
        Ok(())
    }

    fn cached_component(&self, digest: &PackageDigest) -> Option<Arc<Component>> {
        self.lock_compiled().get(digest).cloned()
    }

    fn cache_component(&self, digest: &PackageDigest, component: &Arc<Component>) {
        self.lock_compiled()
            .insert(digest.clone(), component.clone());
    }

    pub fn sweep_disk_cache(&self, active_digests: &HashSet<PackageDigest>) {
        self.lock_compiled()
            .retain(|digest, _| active_digests.contains(digest));
        let Some(directory) = self.prepared_cache_directory() else {
            return;
        };
        let entries = match std::fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(error) => {
                logging::warn!(reason = %error, "plugins.component_cache_directory_read_failed");
                return;
            }
        };
        let active = active_digests
            .iter()
            .map(PackageDigest::to_hex)
            .collect::<HashSet<_>>();
        for entry in entries {
            let Ok(entry) = entry else {
                logging::warn!("plugins.component_cache_entry_read_failed");
                continue;
            };
            let path = entry.path();
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if name.contains(".tmp.") {
                remove_component_cache_file(&path);
                continue;
            }
            let Some(stem) = name.strip_suffix(".cwasm") else {
                continue;
            };
            let Some((digest_hex, _)) = stem.split_once('-') else {
                remove_component_cache_file(&path);
                continue;
            };
            if !active.contains(digest_hex) {
                remove_component_cache_file(&path);
                continue;
            }
            let Ok(digest) = PackageDigest::parse_hex(digest_hex) else {
                remove_component_cache_file(&path);
                continue;
            };
            let matches_engine = self
                .component_cache_target(&digest)
                .is_some_and(|target| target.file_name == name);
            if !matches_engine {
                remove_component_cache_file(&path);
            }
        }
    }

    fn prepared_cache_directory(&self) -> Option<PathBuf> {
        let directory = self.config.cache_directory.as_deref()?;
        prepare_component_cache_directory(directory)?;
        Some(directory.to_path_buf())
    }

    fn component_cache_target(&self, digest: &PackageDigest) -> Option<ComponentCacheTarget> {
        let directory = self.prepared_cache_directory()?;
        let digest_hex = digest.to_hex();
        let mut compatibility = Sha256::new();
        compatibility.update(COMPONENT_CACHE_FORMAT.as_bytes());
        compatibility.update(std::env::consts::OS.as_bytes());
        compatibility.update(std::env::consts::ARCH.as_bytes());
        let mut engine_hasher = Sha256Hasher::new();
        self.engine
            .precompile_compatibility_hash()
            .hash(&mut engine_hasher);
        compatibility.update(engine_hasher.into_bytes());
        compatibility.update(digest_hex.as_bytes());
        let compatibility_hex = hex_lower(&compatibility.finalize());
        let compatibility_prefix = compatibility_hex
            .chars()
            .take(COMPONENT_CACHE_COMPAT_PREFIX_LEN)
            .collect::<String>();
        Some(ComponentCacheTarget {
            directory,
            file_name: format!("{digest_hex}-{compatibility_prefix}.cwasm"),
            key: format!("{digest_hex}-{compatibility_hex}").into_bytes(),
        })
    }

    fn load_disk_component(&self, digest: &PackageDigest) -> Option<Arc<Component>> {
        let target = self.component_cache_target(digest)?;
        load_disk_component_target(&self.engine, &target)
    }

    async fn load_disk_component_async(
        &self,
        digest: &PackageDigest,
    ) -> Result<Option<Arc<Component>>, PluginError> {
        let Some(target) = self.component_cache_target(digest) else {
            return Ok(None);
        };
        let engine = self.engine.clone();
        match tokio::task::spawn_blocking(move || load_disk_component_target(&engine, &target)).await
        {
            Err(_) => Err(capability_unavailable()),
            Ok(component) => Ok(component),
        }
    }

    fn lock_state(&self) -> MutexGuard<'_, HostState> {
        match self.state.lock() {
            Ok(state) => state,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    fn lock_compiled(&self) -> MutexGuard<'_, HashMap<PackageDigest, Arc<Component>>> {
        match self.compiled.lock() {
            Ok(compiled) => compiled,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

fn load_disk_component_target(
    engine: &Engine,
    target: &ComponentCacheTarget,
) -> Option<Arc<Component>> {
    let path = target.directory.join(&target.file_name);
    let link_metadata = match std::fs::symlink_metadata(&path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
        Err(error) => {
            logging::warn!(reason = %error, "plugins.component_cache_metadata_failed");
            return None;
        }
    };
    if link_metadata.file_type().is_symlink() || !component_cache_entry_is_trusted(&link_metadata) {
        remove_component_cache_file(&path);
        return None;
    }
    let file = match std::fs::File::open(&path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
        Err(error) => {
            logging::warn!(reason = %error, "plugins.component_cache_read_failed");
            remove_component_cache_file(&path);
            return None;
        }
    };
    let fd_metadata = match file.metadata() {
        Ok(metadata) => metadata,
        Err(error) => {
            logging::warn!(reason = %error, "plugins.component_cache_metadata_failed");
            remove_component_cache_file(&path);
            return None;
        }
    };
    if !component_cache_entry_is_trusted(&fd_metadata)
        || !component_cache_same_entry(&link_metadata, &fd_metadata)
        || fd_metadata.len() > MAX_COMPONENT_CACHE_BYTES
    {
        remove_component_cache_file(&path);
        return None;
    }
    let mut envelope = Vec::new();
    if let Err(error) = file
        .take(MAX_COMPONENT_CACHE_BYTES.saturating_add(1))
        .read_to_end(&mut envelope)
    {
        logging::warn!(reason = %error, "plugins.component_cache_read_failed");
        remove_component_cache_file(&path);
        return None;
    }
    if envelope.len() as u64 > MAX_COMPONENT_CACHE_BYTES {
        remove_component_cache_file(&path);
        return None;
    }
    let component = verify_component_cache_envelope(engine, &target.key, &envelope);
    if component.is_none() {
        remove_component_cache_file(&path);
    }
    component.map(Arc::new)
}

struct ComponentCacheTarget {
    directory: PathBuf,
    file_name: String,
    key: Vec<u8>,
}

struct Sha256Hasher(Sha256);

impl Sha256Hasher {
    fn new() -> Self {
        Self(Sha256::new())
    }

    fn into_bytes(self) -> [u8; COMPONENT_CACHE_DIGEST_BYTES] {
        self.0.finalize().into()
    }
}

impl Hasher for Sha256Hasher {
    fn finish(&self) -> u64 {
        let digest = self.0.clone().finalize();
        let mut prefix = [0_u8; 8];
        for (slot, byte) in prefix.iter_mut().zip(digest.as_slice()) {
            *slot = *byte;
        }
        u64::from_le_bytes(prefix)
    }

    fn write(&mut self, bytes: &[u8]) {
        self.0.update(bytes);
    }
}

fn hex_lower(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        text.push_str(&format!("{byte:02x}"));
    }
    text
}

fn prepare_component_cache_directory(directory: &Path) -> Option<()> {
    match std::fs::symlink_metadata(directory) {
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            if let Err(error) = std::fs::create_dir_all(directory) {
                logging::warn!(
                    reason = %error,
                    "plugins.component_cache_directory_create_failed"
                );
                return None;
            }
        }
        Err(error) => {
            logging::warn!(
                reason = %error,
                "plugins.component_cache_directory_metadata_failed"
            );
            return None;
        }
    }
    let metadata = match std::fs::symlink_metadata(directory) {
        Ok(metadata) => metadata,
        Err(error) => {
            logging::warn!(
                reason = %error,
                "plugins.component_cache_directory_metadata_failed"
            );
            return None;
        }
    };
    if metadata.file_type().is_symlink()
        || !metadata.is_dir()
        || !component_cache_directory_is_owned(&metadata)
    {
        logging::warn!("plugins.component_cache_directory_rejected");
        return None;
    }
    if let Err(error) = restrict_component_cache_permissions(directory) {
        logging::warn!(
            reason = %error,
            "plugins.component_cache_directory_permissions_failed"
        );
        return None;
    }
    Some(())
}

#[cfg(unix)]
fn restrict_component_cache_permissions(directory: &Path) -> std::io::Result<()> {
    std::fs::set_permissions(directory, std::fs::Permissions::from_mode(0o700))
}

#[cfg(not(unix))]
fn restrict_component_cache_permissions(_directory: &Path) -> std::io::Result<()> {
    Ok(())
}

#[cfg(unix)]
fn component_cache_directory_is_owned(metadata: &std::fs::Metadata) -> bool {
    metadata.uid() == rustix::process::geteuid().as_raw()
}

#[cfg(not(unix))]
fn component_cache_directory_is_owned(_metadata: &std::fs::Metadata) -> bool {
    false
}

#[cfg(unix)]
fn component_cache_entry_is_trusted(metadata: &std::fs::Metadata) -> bool {
    metadata.file_type().is_file()
        && metadata.uid() == rustix::process::geteuid().as_raw()
        && metadata.nlink() == 1
        && metadata.mode() & 0o077 == 0
}

#[cfg(not(unix))]
fn component_cache_entry_is_trusted(_metadata: &std::fs::Metadata) -> bool {
    false
}

#[cfg(unix)]
fn component_cache_same_entry(
    link_metadata: &std::fs::Metadata,
    fd_metadata: &std::fs::Metadata,
) -> bool {
    link_metadata.dev() == fd_metadata.dev() && link_metadata.ino() == fd_metadata.ino()
}

#[cfg(not(unix))]
fn component_cache_same_entry(
    _link_metadata: &std::fs::Metadata,
    _fd_metadata: &std::fs::Metadata,
) -> bool {
    false
}

fn write_component_cache_file(target: &ComponentCacheTarget, component: &Component) {
    let payload = match component.serialize() {
        Ok(payload) => payload,
        Err(_) => {
            logging::warn!("plugins.component_cache_serialize_failed");
            return;
        }
    };
    let mut hasher = Sha256::new();
    hasher.update(&target.key);
    hasher.update(&payload);
    let envelope_digest = hasher.finalize();
    let mut envelope = Vec::with_capacity(
        COMPONENT_CACHE_MAGIC.len() + COMPONENT_CACHE_DIGEST_BYTES + payload.len(),
    );
    envelope.extend_from_slice(COMPONENT_CACHE_MAGIC);
    envelope.extend_from_slice(envelope_digest.as_slice());
    envelope.extend_from_slice(&payload);
    let final_path = target.directory.join(&target.file_name);
    let temporary_path =
        target
            .directory
            .join(format!("{}.tmp.{}", target.file_name, Uuid::new_v4()));
    if let Err(error) = write_component_cache_temporary(&temporary_path, &envelope) {
        logging::warn!(reason = %error, "plugins.component_cache_write_failed");
        remove_component_cache_file(&temporary_path);
        return;
    }
    if let Err(error) = std::fs::rename(&temporary_path, &final_path) {
        logging::warn!(reason = %error, "plugins.component_cache_rename_failed");
        remove_component_cache_file(&temporary_path);
    }
}

fn write_component_cache_temporary(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    options.mode(0o600);
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

fn verify_component_cache_envelope(
    engine: &Engine,
    key: &[u8],
    envelope: &[u8],
) -> Option<Component> {
    let header = COMPONENT_CACHE_MAGIC.len() + COMPONENT_CACHE_DIGEST_BYTES;
    if envelope.len() < header {
        return None;
    }
    let (magic, remainder) = envelope.split_at(COMPONENT_CACHE_MAGIC.len());
    if magic != COMPONENT_CACHE_MAGIC {
        return None;
    }
    let (stored_digest, payload) = remainder.split_at(COMPONENT_CACHE_DIGEST_BYTES);
    let mut hasher = Sha256::new();
    hasher.update(key);
    hasher.update(payload);
    let expected_digest = hasher.finalize();
    if expected_digest.as_slice() != stored_digest {
        return None;
    }
    unsafe { Component::deserialize(engine, payload).ok() }
}

fn remove_component_cache_file(path: &Path) {
    match std::fs::remove_file(path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => logging::warn!(reason = %error, "plugins.component_cache_remove_failed"),
    }
}

#[derive(Clone)]
pub struct PluginHandle {
    shared: Arc<HandleShared>,
    task: Arc<Mutex<Option<JoinHandle<()>>>>,
}

struct HandleShared {
    meta: Arc<PluginMeta>,
    state: Mutex<PluginState>,
    cancel: CancellationToken,
    draining: AtomicBool,
    faults: Mutex<Vec<Instant>>,
    hooks: Option<Arc<Mutex<BTreeMap<(PluginId, PluginGeneration), PluginHandle>>>>,
    runtimes: Option<Arc<Mutex<BTreeMap<(PluginId, PluginGeneration), PluginHandle>>>>,
    sender: mpsc::Sender<Command>,
    inflight: Arc<Semaphore>,
    long_inflight: Arc<Semaphore>,
    general_timeout: Duration,
    node_action_timeout: Duration,
    provider_bind_timeout: Duration,
    provider_generate_timeout: Duration,
    provider_generate_long_timeout: Duration,
    provider_resume_timeout: Duration,
    provider_cancel_timeout: Duration,
    provider_price_timeout: Duration,
    provider_balance_timeout: Duration,
    assistant_prompt_timeout: Duration,
    assistant_before_turn_timeout: Duration,
    assistant_after_reply_timeout: Duration,
    assistant_prompt_layout_timeout: Duration,
    assistant_hook_timeout: Duration,
    assistant_runtime_timeout: Duration,
    assistant_tool_timeout: Duration,
    assistant_command_timeout: Duration,
    deactivation_timeout: Duration,
    max_call_fuel: u64,
}

struct PluginMeta {
    manifest: PluginManifest,
    digest: PackageDigest,
    generation: PluginGeneration,
    localization: Localization,
    world: PluginWorld,
    scope: PluginScope,
    services: Arc<dyn HostServices>,
    role: PluginInstanceRole,
    asset_cache: Arc<PackageAssetCache>,
}

struct WorldStore {
    world: WorldInstance,
    store: Store<StoreData>,
}

struct Reactivator {
    engine: Engine,
    interactive_linker: Linker<StoreData>,
    interactive_linker_v1_3: Linker<StoreData>,
    interactive_linker_v1_4: Linker<StoreData>,
    interactive_linker_v1_5: Linker<StoreData>,
    interactive_linker_v1_5_restricted: Linker<StoreData>,
    media_linker: Linker<StoreData>,
    media_linker_v1_1: Linker<StoreData>,
    media_linker_v1_2: Linker<StoreData>,
    browser_linker: Linker<StoreData>,
    component: Arc<Component>,
    config: HostConfig,
    live_stores: Arc<Semaphore>,
}

impl Reactivator {
    async fn activate(
        &self,
        meta: Arc<PluginMeta>,
    ) -> Result<(WorldStore, OwnedSemaphorePermit), PluginError> {
        let store_permit = match tokio::time::timeout(
            self.config.activation_timeout,
            self.live_stores.clone().acquire_owned(),
        )
        .await
        {
            Err(_) => return Err(timeout_error()),
            Ok(Err(_)) => return Err(capability_unavailable()),
            Ok(Ok(permit)) => permit,
        };
        let world_store = activate_world(
            &self.engine,
            &self.interactive_linker,
            &self.interactive_linker_v1_3,
            &self.interactive_linker_v1_4,
            &self.interactive_linker_v1_5,
            &self.media_linker,
            &self.media_linker_v1_1,
            &self.media_linker_v1_2,
            &self.browser_linker,
            &self.config,
            &self.component,
            meta,
        )
        .await?;
        Ok((world_store, store_permit))
    }

    async fn reactivate(
        &self,
        meta: Arc<PluginMeta>,
    ) -> Result<(WorldStore, OwnedSemaphorePermit), PluginError> {
        match meta.role {
            PluginInstanceRole::Main => self.activate(meta).await,
            PluginInstanceRole::Hook => self.instantiate_hook(meta).await,
            PluginInstanceRole::Runtime => self.instantiate_runtime(meta).await,
        }
    }

    async fn instantiate_hook(
        &self,
        meta: Arc<PluginMeta>,
    ) -> Result<(WorldStore, OwnedSemaphorePermit), PluginError> {
        let store_permit = match tokio::time::timeout(
            self.config.activation_timeout,
            self.live_stores.clone().acquire_owned(),
        )
        .await
        {
            Err(_) => return Err(timeout_error()),
            Ok(Err(_)) => return Err(capability_unavailable()),
            Ok(Ok(permit)) => permit,
        };
        let world_store = instantiate_hook_world(
            &self.engine,
            &self.interactive_linker_v1_4,
            &self.interactive_linker_v1_5_restricted,
            &self.config,
            &self.component,
            meta,
        )
        .await?;
        Ok((world_store, store_permit))
    }

    async fn instantiate_runtime(
        &self,
        meta: Arc<PluginMeta>,
    ) -> Result<(WorldStore, OwnedSemaphorePermit), PluginError> {
        let store_permit = match tokio::time::timeout(
            self.config.activation_timeout,
            self.live_stores.clone().acquire_owned(),
        )
        .await
        {
            Err(_) => return Err(timeout_error()),
            Ok(Err(_)) => return Err(capability_unavailable()),
            Ok(Ok(permit)) => permit,
        };
        let world_store = instantiate_runtime_world(
            &self.engine,
            &self.interactive_linker_v1_5_restricted,
            &self.config,
            &self.component,
            meta,
        )
        .await?;
        Ok((world_store, store_permit))
    }
}

fn call_fuel(config: &HostConfig, world: PluginWorld) -> u64 {
    match world {
        PluginWorld::Interactive | PluginWorld::Browser => config.max_call_fuel,
        PluginWorld::MediaProvider => config.media_call_fuel,
    }
}

fn memory_limit(config: &HostConfig, world: PluginWorld) -> usize {
    match world {
        PluginWorld::Interactive | PluginWorld::Browser => config.max_memory_bytes,
        PluginWorld::MediaProvider => config.media_max_memory_bytes,
    }
}

fn new_store(
    engine: &Engine,
    config: &HostConfig,
    meta: Arc<PluginMeta>,
) -> Result<Store<StoreData>, PluginError> {
    let world = meta.manifest.world();
    let data = StoreData {
        meta,
        call: None,
        call_staging: HashMap::new(),
        limits: MemoryLimiter::new(memory_limit(config, world)),
    };
    let mut store = Store::new(engine, data);
    store.limiter(|data| data.limiter());
    store
        .set_fuel(call_fuel(config, world))
        .map_err(|_| capability_unavailable())?;
    store.set_hostcall_fuel(match world {
        PluginWorld::MediaProvider => MEDIA_HOSTCALL_FUEL,
        PluginWorld::Interactive | PluginWorld::Browser => HOSTCALL_FUEL,
    });
    store.set_max_component_handles(MAX_COMPONENT_HANDLES);
    store
        .fuel_async_yield_interval(Some(1_000_000))
        .map_err(|_| capability_unavailable())?;
    store.set_epoch_deadline(u64::MAX / 2);
    store.epoch_deadline_callback(|mut context| {
        let data = context.data_mut();
        match data.call.as_ref() {
            Some(call)
                if call.cancellation().is_cancelled() || call_deadline_reached(call) =>
            {
                Ok(UpdateDeadline::Interrupt)
            }
            _ => Ok(UpdateDeadline::Continue(1)),
        }
    });
    Ok(store)
}

#[expect(
    clippy::too_many_arguments,
    reason = "the wasm store needs every linker, host capability and world input together"
)]
async fn activate_world(
    engine: &Engine,
    interactive_linker: &Linker<StoreData>,
    interactive_linker_v1_3: &Linker<StoreData>,
    interactive_linker_v1_4: &Linker<StoreData>,
    interactive_linker_v1_5: &Linker<StoreData>,
    media_linker: &Linker<StoreData>,
    media_linker_v1_1: &Linker<StoreData>,
    media_linker_v1_2: &Linker<StoreData>,
    browser_linker: &Linker<StoreData>,
    config: &HostConfig,
    component: &Component,
    meta: Arc<PluginMeta>,
) -> Result<WorldStore, PluginError> {
    let mut store = new_store(engine, config, meta.clone())?;
    let fuel = call_fuel(config, meta.manifest.world());
    let activation_deadline = Instant::now() + config.activation_timeout;
    let call = CallContext::new(
        meta.manifest.id().clone(),
        meta.digest.clone(),
        meta.generation,
        CallPurpose::Activate,
        activation_deadline,
        CancellationToken::new(),
    );
    store.data_mut().begin_call(call.clone());
    store.set_epoch_deadline(1);

    let world = match meta.world {
        PluginWorld::Interactive => {
            let bindings = if meta.manifest.wit_version() == &Version::new(1, 5, 0) {
                let pre = interactive_linker_v1_5
                    .instantiate_pre(component)
                    .map_err(|_| incompatible_version())?;
                let pre = interactive_abi_v1_5::InteractivePluginPre::new(pre)
                    .map_err(|_| incompatible_version())?;
                let remaining = activation_deadline.saturating_duration_since(Instant::now());
                match tokio::time::timeout(remaining, pre.instantiate_async(&mut store)).await {
                    Err(_) => return Err(timeout_error()),
                    Ok(Ok(bindings)) => InteractiveGuest::V1_5(bindings),
                    Ok(Err(error)) => {
                        let exceeded = store.data().limits.exceeded();
                        return Err(classify_call_error(&error, &call, exceeded));
                    }
                }
            } else if meta.manifest.wit_version() == &Version::new(1, 4, 0) {
                let pre = interactive_linker_v1_4
                    .instantiate_pre(component)
                    .map_err(|_| incompatible_version())?;
                let pre = interactive_abi_v1_4::InteractivePluginPre::new(pre)
                    .map_err(|_| incompatible_version())?;
                let remaining = activation_deadline.saturating_duration_since(Instant::now());
                match tokio::time::timeout(remaining, pre.instantiate_async(&mut store)).await {
                    Err(_) => return Err(timeout_error()),
                    Ok(Ok(bindings)) => InteractiveGuest::V1_4(bindings),
                    Ok(Err(error)) => {
                        let exceeded = store.data().limits.exceeded();
                        return Err(classify_call_error(&error, &call, exceeded));
                    }
                }
            } else if meta.manifest.wit_version() == &Version::new(1, 3, 0) {
                let pre = interactive_linker_v1_3
                    .instantiate_pre(component)
                    .map_err(|_| incompatible_version())?;
                let pre = interactive_abi_v1_3::InteractivePluginPre::new(pre)
                    .map_err(|_| incompatible_version())?;
                let remaining = activation_deadline.saturating_duration_since(Instant::now());
                match tokio::time::timeout(remaining, pre.instantiate_async(&mut store)).await {
                    Err(_) => return Err(timeout_error()),
                    Ok(Ok(bindings)) => InteractiveGuest::V1_3(bindings),
                    Ok(Err(error)) => {
                        let exceeded = store.data().limits.exceeded();
                        return Err(classify_call_error(&error, &call, exceeded));
                    }
                }
            } else {
                let pre = interactive_linker
                    .instantiate_pre(component)
                    .map_err(|_| incompatible_version())?;
                let pre = interactive_abi::InteractivePluginPre::new(pre)
                    .map_err(|_| incompatible_version())?;
                let remaining = activation_deadline.saturating_duration_since(Instant::now());
                match tokio::time::timeout(remaining, pre.instantiate_async(&mut store)).await {
                    Err(_) => return Err(timeout_error()),
                    Ok(Ok(bindings)) => InteractiveGuest::V1_0(bindings),
                    Ok(Err(error)) => {
                        let exceeded = store.data().limits.exceeded();
                        return Err(classify_call_error(&error, &call, exceeded));
                    }
                }
            };
            reset_fuel(&mut store, fuel);
            let remaining = activation_deadline.saturating_duration_since(Instant::now());
            let activated =
                tokio::time::timeout(remaining, bindings.activate(&mut store)).await;
            store.data_mut().call = None;
            match activated {
                Err(_) => return Err(timeout_error()),
                Ok(Ok(Ok(()))) => {}
                Ok(Ok(Err(failure))) => {
                    return Err(guest_failure(meta.as_ref(), failure));
                }
                Ok(Err(error)) => {
                    let exceeded = store.data().limits.exceeded();
                    return Err(classify_call_error(&error, &call, exceeded));
                }
            }
            WorldInstance::Interactive(bindings)
        }
        PluginWorld::MediaProvider => {
            let remaining = activation_deadline.saturating_duration_since(Instant::now());
            let bindings = if meta.manifest.wit_version() == &Version::new(1, 2, 0) {
                let pre = media_linker_v1_2
                    .instantiate_pre(component)
                    .map_err(|_| incompatible_version())?;
                let pre = media_abi_v1_2::MediaProviderPluginPre::new(pre)
                    .map_err(|_| incompatible_version())?;
                match tokio::time::timeout(remaining, pre.instantiate_async(&mut store)).await {
                    Err(_) => return Err(timeout_error()),
                    Ok(Ok(bindings)) => MediaGuest::V1_2(bindings),
                    Ok(Err(error)) => {
                        let exceeded = store.data().limits.exceeded();
                        return Err(classify_call_error(&error, &call, exceeded));
                    }
                }
            } else if meta.manifest.wit_version() == &Version::new(1, 1, 0) {
                let pre = media_linker_v1_1
                    .instantiate_pre(component)
                    .map_err(|_| incompatible_version())?;
                let pre = media_abi_v1_1::MediaProviderPluginPre::new(pre)
                    .map_err(|_| incompatible_version())?;
                match tokio::time::timeout(remaining, pre.instantiate_async(&mut store)).await {
                    Err(_) => return Err(timeout_error()),
                    Ok(Ok(bindings)) => MediaGuest::V1_1(bindings),
                    Ok(Err(error)) => {
                        let exceeded = store.data().limits.exceeded();
                        return Err(classify_call_error(&error, &call, exceeded));
                    }
                }
            } else {
                let pre = media_linker
                    .instantiate_pre(component)
                    .map_err(|_| incompatible_version())?;
                let pre = media_abi::MediaProviderPluginPre::new(pre)
                    .map_err(|_| incompatible_version())?;
                match tokio::time::timeout(remaining, pre.instantiate_async(&mut store)).await {
                    Err(_) => return Err(timeout_error()),
                    Ok(Ok(bindings)) => MediaGuest::V1_0(bindings),
                    Ok(Err(error)) => {
                        let exceeded = store.data().limits.exceeded();
                        return Err(classify_call_error(&error, &call, exceeded));
                    }
                }
            };
            reset_fuel(&mut store, fuel);
            let remaining = activation_deadline.saturating_duration_since(Instant::now());
            let activated = tokio::time::timeout(remaining, bindings.activate(&mut store)).await;
            store.data_mut().call = None;
            match activated {
                Err(_) => return Err(timeout_error()),
                Ok(Ok(Ok(()))) => {}
                Ok(Ok(Err(failure))) => {
                    return Err(guest_failure(meta.as_ref(), failure));
                }
                Ok(Err(error)) => {
                    let exceeded = store.data().limits.exceeded();
                    return Err(classify_call_error(&error, &call, exceeded));
                }
            }
            WorldInstance::Media(bindings)
        }
        PluginWorld::Browser => {
            let pre = browser_linker
                .instantiate_pre(component)
                .map_err(|_| incompatible_version())?;
            let pre =
                browser_abi::BrowserPluginPre::new(pre).map_err(|_| incompatible_version())?;
            let remaining = activation_deadline.saturating_duration_since(Instant::now());
            let bindings =
                match tokio::time::timeout(remaining, pre.instantiate_async(&mut store)).await {
                    Err(_) => return Err(timeout_error()),
                    Ok(Ok(bindings)) => bindings,
                    Ok(Err(error)) => {
                        let exceeded = store.data().limits.exceeded();
                        return Err(classify_call_error(&error, &call, exceeded));
                    }
                };
            reset_fuel(&mut store, fuel);
            let remaining = activation_deadline.saturating_duration_since(Instant::now());
            let activated = tokio::time::timeout(
                remaining,
                bindings
                    .openflow_plugin_guest_lifecycle()
                    .call_activate(&mut store),
            )
            .await;
            store.data_mut().call = None;
            match activated {
                Err(_) => return Err(timeout_error()),
                Ok(Ok(Ok(()))) => {}
                Ok(Ok(Err(failure))) => {
                    return Err(guest_failure(meta.as_ref(), browser_failure(failure)));
                }
                Ok(Err(error)) => {
                    let exceeded = store.data().limits.exceeded();
                    return Err(classify_call_error(&error, &call, exceeded));
                }
            }
            WorldInstance::Browser(bindings)
        }
    };
    Ok(WorldStore { store, world })
}

async fn instantiate_hook_world(
    engine: &Engine,
    interactive_linker_v1_4: &Linker<StoreData>,
    interactive_linker_v1_5_restricted: &Linker<StoreData>,
    config: &HostConfig,
    component: &Component,
    meta: Arc<PluginMeta>,
) -> Result<WorldStore, PluginError> {
    if meta.manifest.wit_version() == &Version::new(1, 5, 0) {
        return instantiate_v1_5_restricted_world(
            engine,
            interactive_linker_v1_5_restricted,
            config,
            component,
            meta,
        )
        .await;
    }
    let mut store = new_store(engine, config, meta.clone())?;
    let deadline = Instant::now() + config.activation_timeout;
    let call = CallContext::new(
        meta.manifest.id().clone(),
        meta.digest.clone(),
        meta.generation,
        CallPurpose::Activate,
        deadline,
        CancellationToken::new(),
    );
    store.data_mut().begin_call(call.clone());
    store.set_epoch_deadline(1);
    let pre = interactive_linker_v1_4
        .instantiate_pre(component)
        .map_err(|_| incompatible_version())?;
    let pre = interactive_abi_v1_4::InteractivePluginPre::new(pre)
        .map_err(|_| incompatible_version())?;
    let remaining = deadline.saturating_duration_since(Instant::now());
    let bindings = match tokio::time::timeout(remaining, pre.instantiate_async(&mut store)).await {
        Err(_) => return Err(timeout_error()),
        Ok(Ok(bindings)) => InteractiveGuest::V1_4(bindings),
        Ok(Err(error)) => {
            let exceeded = store.data().limits.exceeded();
            return Err(classify_call_error(&error, &call, exceeded));
        }
    };
    store.data_mut().call = None;
    Ok(WorldStore {
        store,
        world: WorldInstance::Interactive(bindings),
    })
}

async fn instantiate_runtime_world(
    engine: &Engine,
    interactive_linker_v1_5_restricted: &Linker<StoreData>,
    config: &HostConfig,
    component: &Component,
    meta: Arc<PluginMeta>,
) -> Result<WorldStore, PluginError> {
    instantiate_v1_5_restricted_world(
        engine,
        interactive_linker_v1_5_restricted,
        config,
        component,
        meta,
    )
    .await
}

async fn instantiate_v1_5_restricted_world(
    engine: &Engine,
    interactive_linker_v1_5_restricted: &Linker<StoreData>,
    config: &HostConfig,
    component: &Component,
    meta: Arc<PluginMeta>,
) -> Result<WorldStore, PluginError> {
    let mut store = new_store(engine, config, meta.clone())?;
    let deadline = Instant::now() + config.activation_timeout;
    let call = CallContext::new(
        meta.manifest.id().clone(),
        meta.digest.clone(),
        meta.generation,
        CallPurpose::Activate,
        deadline,
        CancellationToken::new(),
    );
    store.data_mut().begin_call(call.clone());
    store.set_epoch_deadline(1);
    let pre = interactive_linker_v1_5_restricted
        .instantiate_pre(component)
        .map_err(|_| incompatible_version())?;
    let pre = interactive_abi_v1_5::InteractivePluginPre::new(pre)
        .map_err(|_| incompatible_version())?;
    let remaining = deadline.saturating_duration_since(Instant::now());
    let bindings = match tokio::time::timeout(remaining, pre.instantiate_async(&mut store)).await {
        Err(_) => return Err(timeout_error()),
        Ok(Ok(bindings)) => InteractiveGuest::V1_5(bindings),
        Ok(Err(error)) => {
            let exceeded = store.data().limits.exceeded();
            return Err(classify_call_error(&error, &call, exceeded));
        }
    };
    store.data_mut().call = None;
    Ok(WorldStore {
        store,
        world: WorldInstance::Interactive(bindings),
    })
}

impl PluginHandle {
    pub fn id(&self) -> &PluginId {
        self.shared.meta.manifest.id()
    }

    pub fn manifest(&self) -> &PluginManifest {
        &self.shared.meta.manifest
    }

    pub fn digest(&self) -> &PackageDigest {
        &self.shared.meta.digest
    }

    pub fn generation(&self) -> PluginGeneration {
        self.shared.meta.generation
    }

    pub fn state(&self) -> PluginState {
        self.shared.state()
    }

    pub fn scope(&self) -> &PluginScope {
        &self.shared.meta.scope
    }

    pub fn role(&self) -> PluginInstanceRole {
        self.shared.meta.role
    }

    pub fn supports_assistant_exports(&self) -> bool {
        self.shared.meta.world == PluginWorld::Interactive
            && (self.shared.meta.manifest.wit_version() == &Version::new(1, 4, 0)
                || self.shared.meta.manifest.wit_version() == &Version::new(1, 5, 0))
    }

    pub fn supports_v1_5_assistant_exports(&self) -> bool {
        self.shared.meta.world == PluginWorld::Interactive
            && self.shared.meta.manifest.wit_version() == &Version::new(1, 5, 0)
    }

    pub fn timeout_for(&self, purpose: CallPurpose) -> Duration {
        self.shared.effective_timeout(purpose, None)
    }

    pub fn timeout_for_with_override(
        &self,
        purpose: CallPurpose,
        timeout_override: Option<Duration>,
    ) -> Duration {
        self.shared.effective_timeout(purpose, timeout_override)
    }

    pub fn translate(&self, locale: &str, key: &str) -> Option<String> {
        self.shared
            .meta
            .localization
            .translate(locale, key)
            .map(ToOwned::to_owned)
    }

    pub async fn render_settings(
        &self,
        cancel: CancellationToken,
    ) -> Result<UiSnapshot, PluginError> {
        if !self.manifest().contributions().settings_page() {
            return Err(capability_unavailable());
        }
        self.request(
            CallPurpose::RenderSettings,
            cancel,
            ProviderCall::default(),
            None,
            |context, reply| Command::RenderSettings { context, reply },
        )
        .await
    }

    pub async fn settings_event(
        &self,
        event: UiEvent,
        cancel: CancellationToken,
    ) -> Result<UiSnapshot, PluginError> {
        if !self.manifest().contributions().settings_page() {
            return Err(capability_unavailable());
        }
        self.request(
            CallPurpose::SettingsEvent,
            cancel,
            ProviderCall::default(),
            None,
            move |context, reply| Command::SettingsEvent {
                context,
                event,
                reply,
            },
        )
        .await
    }

    pub async fn invoke_node_action(
        &self,
        action_id: &str,
        input: NodeActionInput,
        cancel: CancellationToken,
    ) -> Result<(), PluginError> {
        let action_id = action_id.to_owned();
        self.request(
            CallPurpose::NodeAction,
            cancel,
            ProviderCall::default(),
            None,
            move |context, reply| Command::InvokeNodeAction {
                context,
                action_id,
                input,
                reply,
            },
        )
        .await
    }

    pub async fn notify_host_event(&self, event: HostEvent) -> Result<(), PluginError> {
        let cancel = CancellationToken::new();
        self.request(
            CallPurpose::HostEvent,
            cancel,
            ProviderCall::default(),
            None,
            move |context, reply| Command::NotifyHostEvent {
                context,
                event,
                reply,
            },
        )
        .await
    }

    pub async fn prompt_sections(
        &self,
        request: PromptRequest,
        cancel: CancellationToken,
        timeout_override: Option<Duration>,
    ) -> Result<Vec<PromptSection>, PluginError> {
        if !self.supports_assistant_exports() {
            return Err(capability_unavailable());
        }
        self.request(
            CallPurpose::AssistantPrompt,
            cancel,
            ProviderCall::default(),
            timeout_override,
            move |context, reply| Command::AssistantPromptSections {
                context,
                request,
                reply,
            },
        )
        .await
    }

    pub async fn before_turn(
        &self,
        input: TurnInput,
        cancel: CancellationToken,
        timeout_override: Option<Duration>,
    ) -> Result<TurnDecision, PluginError> {
        if !self.supports_assistant_exports() {
            return Err(capability_unavailable());
        }
        let purpose = if self.supports_v1_5_assistant_exports() {
            CallPurpose::AssistantHook
        } else {
            CallPurpose::AssistantBeforeTurn
        };
        self.request(
            purpose,
            cancel,
            ProviderCall::default(),
            timeout_override,
            move |context, reply| Command::AssistantBeforeTurn {
                context,
                input,
                reply,
            },
        )
        .await
    }

    pub async fn after_assistant(
        &self,
        reply: AssistantReply,
        cancel: CancellationToken,
        timeout_override: Option<Duration>,
    ) -> Result<ReplyDecision, PluginError> {
        if !self.supports_assistant_exports() {
            return Err(capability_unavailable());
        }
        let purpose = if self.supports_v1_5_assistant_exports() {
            CallPurpose::AssistantHook
        } else {
            CallPurpose::AssistantAfterReply
        };
        self.request(
            purpose,
            cancel,
            ProviderCall::default(),
            timeout_override,
            move |context, result| Command::AssistantAfterReply {
                context,
                reply,
                result,
            },
        )
        .await
    }

    pub async fn invoke_tool(
        &self,
        name: &str,
        arguments_json: &str,
        cancel: CancellationToken,
        timeout_override: Option<Duration>,
    ) -> Result<ToolOutput, PluginError> {
        if !self.supports_assistant_exports() {
            return Err(capability_unavailable());
        }
        let name = name.to_owned();
        let arguments_json = arguments_json.to_owned();
        self.request(
            CallPurpose::AssistantTool,
            cancel,
            ProviderCall::default(),
            timeout_override,
            move |context, reply| Command::AssistantTool {
                context,
                name,
                arguments_json,
                reply,
            },
        )
        .await
    }

    pub async fn run_command(
        &self,
        name: &str,
        args: &str,
        session_id: &str,
        cancel: CancellationToken,
        timeout_override: Option<Duration>,
    ) -> Result<CommandResult, PluginError> {
        if !self.supports_assistant_exports() {
            return Err(capability_unavailable());
        }
        let name = name.to_owned();
        let args = args.to_owned();
        let session_id = session_id.to_owned();
        self.request(
            CallPurpose::AssistantCommand,
            cancel,
            ProviderCall::default(),
            timeout_override,
            move |context, reply| Command::AssistantCommand {
                context,
                name,
                args,
                session_id,
                reply,
            },
        )
        .await
    }

    pub async fn prompt_layout(
        &self,
        request: PromptRequestV15,
        cancel: CancellationToken,
        timeout_override: Option<Duration>,
    ) -> Result<PromptLayoutResult, PluginError> {
        if !self.supports_v1_5_assistant_exports() {
            return Err(capability_unavailable());
        }
        self.request(
            CallPurpose::AssistantPromptLayout,
            cancel,
            ProviderCall::default(),
            timeout_override,
            move |context, reply| Command::AssistantPromptLayout {
                context,
                request,
                reply,
            },
        )
        .await
    }

    pub async fn before_model_request(
        &self,
        request: ModelRequest,
        cancel: CancellationToken,
        timeout_override: Option<Duration>,
    ) -> Result<RequestExtension, PluginError> {
        if !self.supports_v1_5_assistant_exports() {
            return Err(capability_unavailable());
        }
        self.request(
            CallPurpose::AssistantRuntime,
            cancel,
            ProviderCall::default(),
            timeout_override,
            move |context, reply| Command::AssistantBeforeModelRequest {
                context,
                request,
                reply,
            },
        )
        .await
    }

    pub async fn stream_gate(
        &self,
        event: StreamEvent,
        cancel: CancellationToken,
        timeout_override: Option<Duration>,
    ) -> Result<StreamDecision, PluginError> {
        if !self.supports_v1_5_assistant_exports() {
            return Err(capability_unavailable());
        }
        let timeout_override = timeout_override
            .map(|timeout| timeout.clamp(Duration::from_millis(50), Duration::from_millis(1_000)));
        self.request(
            CallPurpose::AssistantRuntime,
            cancel,
            ProviderCall::default(),
            timeout_override,
            move |context, reply| Command::AssistantStreamGate {
                context,
                event,
                reply,
            },
        )
        .await
    }

    pub async fn after_tool_result(
        &self,
        value: ToolResultInput,
        cancel: CancellationToken,
        timeout_override: Option<Duration>,
    ) -> Result<ToolResultDecision, PluginError> {
        if !self.supports_v1_5_assistant_exports() {
            return Err(capability_unavailable());
        }
        self.request(
            CallPurpose::AssistantRuntime,
            cancel,
            ProviderCall::default(),
            timeout_override,
            move |context, reply| Command::AssistantAfterToolResult {
                context,
                value,
                reply,
            },
        )
        .await
    }

    pub async fn render_assistant_surface(
        &self,
        request: SurfaceRequest,
        cancel: CancellationToken,
    ) -> Result<String, PluginError> {
        if !self.supports_v1_5_assistant_exports() {
            return Err(capability_unavailable());
        }
        self.request(
            CallPurpose::RenderSettings,
            cancel,
            ProviderCall::default(),
            Some(Duration::from_millis(200)),
            move |context, reply| Command::AssistantRenderSurface {
                context,
                request,
                reply,
            },
        )
        .await
    }

    pub async fn on_assistant_surface_event(
        &self,
        surface_id: String,
        event_json: String,
        cancel: CancellationToken,
    ) -> Result<String, PluginError> {
        if !self.supports_v1_5_assistant_exports() {
            return Err(capability_unavailable());
        }
        self.request(
            CallPurpose::SettingsEvent,
            cancel,
            ProviderCall::default(),
            Some(Duration::from_millis(2_000)),
            move |context, reply| Command::AssistantSurfaceEvent {
                context,
                surface_id,
                event_json,
                reply,
            },
        )
        .await
    }

    pub fn provider(&self, provider_id: &str) -> Result<ProviderHandle, PluginError> {
        if self.state() != PluginState::Active {
            return Err(stale_handle());
        }
        if self.shared.meta.world != PluginWorld::MediaProvider {
            return Err(capability_unavailable());
        }
        let declared = self
            .manifest()
            .contributions()
            .media_providers()
            .iter()
            .any(|provider| provider.id() == provider_id);
        if !declared {
            return Err(PluginError::new(PluginErrorCode::PermissionDenied));
        }
        Ok(ProviderHandle {
            handle: self.clone(),
            provider_id: provider_id.to_owned(),
            auth: None,
            dispatch: None,
            generate_timeout: None,
            download_budget: None,
        })
    }

    async fn request<T>(
        &self,
        purpose: CallPurpose,
        cancel: CancellationToken,
        provider: ProviderCall,
        timeout_override: Option<Duration>,
        build: impl FnOnce(CallContext, oneshot::Sender<Result<T, PluginError>>) -> Command,
    ) -> Result<T, PluginError> {
        let operation = call_purpose_label(purpose);
        let span = logging::info_span!("plugin", plugin_id = %self.id(), operation);
        let started = Instant::now();
        let mut suspended = Duration::ZERO;
        let result = async {
            if self.state() != PluginState::Active {
                return Err(stale_handle());
            }
            if !role_allows_purpose(self.role(), purpose) {
                return Err(permission_denied());
            }
            let timeout = self.shared.effective_timeout(purpose, timeout_override);
            let pool = if timeout > self.shared.provider_generate_timeout {
                self.shared.long_inflight.clone()
            } else {
                self.shared.inflight.clone()
            };
            let deadline = Instant::now() + timeout;
            let context = CallContext::new(
                self.id().clone(),
                self.digest().clone(),
                self.generation(),
                purpose,
                deadline,
                cancel.clone(),
            )
            .with_provider_context(
                provider.auth,
                provider.dispatch,
                provider.download_budget,
            );
            let deadline_handle = context.deadline_handle();
            let permit = tokio::select! {
                biased;
                () = self.shared.cancel.cancelled() => return Err(stale_handle()),
                () = cancel.cancelled() => return Err(cancelled_error()),
                acquired = tokio::time::timeout_at(deadline.into(), pool.acquire_owned()) => match acquired {
                    Err(_) => return Err(timeout_error()),
                    Ok(Err(_)) => return Err(stale_handle()),
                    Ok(Ok(permit)) => permit,
                },
            };
            let (sender, receiver) = oneshot::channel();
            match self.shared.sender.try_send(build(context, sender)) {
                Ok(()) => {}
                Err(mpsc::error::TrySendError::Full(_)) => return Err(resource_limit()),
                Err(mpsc::error::TrySendError::Closed(_)) => return Err(stale_handle()),
            }
            let result = tokio::select! {
                biased;
                reply = receiver => match reply {
                    Ok(result) => result,
                    Err(_) => Err(stale_handle()),
                },
                () = cancel.cancelled() => Err(cancelled_error()),
                () = wait_for_deadline(deadline_handle.clone()) => Err(timeout_error()),
            };
            suspended = deadline_handle.suspended_duration();
            drop(permit);
            result
        }
        .instrument(span)
        .await;
        let duration_ms = active_duration_ms(started.elapsed(), suspended);
        match &result {
            Err(error) if error.code() != PluginErrorCode::Cancelled => {
                logging::warn!(
                    plugin_id = %self.id(),
                    operation,
                    generation = self.generation().get(),
                    error.code = error.code().as_str(),
                    reason = error.domain_code().unwrap_or(""),
                    duration_ms,
                    "plugins.call_failed"
                );
            }
            Ok(_) if duration_ms >= slow_call_threshold_ms(purpose) => {
                logging::warn!(
                    plugin_id = %self.id(),
                    operation,
                    generation = self.generation().get(),
                    duration_ms,
                    "plugins.call_slow"
                );
            }
            Ok(_) | Err(_) => {}
        }
        result
    }

    fn begin_shutdown(&self) {
        {
            let mut state = self.shared.lock_state();
            if matches!(*state, PluginState::Active | PluginState::Pending) {
                *state = PluginState::Draining;
            }
        }
        self.shared.draining.store(true, Ordering::Relaxed);
        self.shared.cancel.cancel();
    }

    fn finish_shutdown(&self) {
        let mut state = self.shared.lock_state();
        if *state != PluginState::Faulted {
            *state = PluginState::Disabled;
        }
    }

    fn take_task(&self) -> Option<JoinHandle<()>> {
        self.lock_task().take()
    }

    fn lock_task(&self) -> MutexGuard<'_, Option<JoinHandle<()>>> {
        match self.task.lock() {
            Ok(task) => task,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

impl HandleShared {
    fn state(&self) -> PluginState {
        *self.lock_state()
    }

    fn timeout_for(&self, purpose: CallPurpose) -> Duration {
        match purpose {
            CallPurpose::ProviderBind => self.provider_bind_timeout,
            CallPurpose::ProviderGenerate => self.provider_generate_timeout,
            CallPurpose::ProviderResume => self.provider_resume_timeout,
            CallPurpose::ProviderCancel => self.provider_cancel_timeout,
            CallPurpose::ProviderPrice => self.provider_price_timeout,
            CallPurpose::ProviderBalance => self.provider_balance_timeout,
            CallPurpose::NodeAction => self.node_action_timeout,
            CallPurpose::AssistantPrompt => self.assistant_prompt_timeout,
            CallPurpose::AssistantBeforeTurn => self.assistant_before_turn_timeout,
            CallPurpose::AssistantAfterReply => self.assistant_after_reply_timeout,
            CallPurpose::AssistantPromptLayout => self.assistant_prompt_layout_timeout,
            CallPurpose::AssistantHook => self.assistant_hook_timeout,
            CallPurpose::AssistantRuntime => self.assistant_runtime_timeout,
            CallPurpose::AssistantTool => self.assistant_tool_timeout,
            CallPurpose::AssistantCommand => self.assistant_command_timeout,
            CallPurpose::Activate
            | CallPurpose::Deactivate
            | CallPurpose::RenderSettings
            | CallPurpose::SettingsEvent
            | CallPurpose::HostEvent => self.general_timeout,
        }
    }

    fn effective_timeout(
        &self,
        purpose: CallPurpose,
        timeout_override: Option<Duration>,
    ) -> Duration {
        let base = self.timeout_for(purpose);
        match purpose {
            CallPurpose::ProviderGenerate => timeout_override
                .map(|timeout| timeout.min(self.provider_generate_long_timeout))
                .unwrap_or(base),
            CallPurpose::AssistantPrompt
            | CallPurpose::AssistantBeforeTurn
            | CallPurpose::AssistantAfterReply
            | CallPurpose::AssistantPromptLayout
            | CallPurpose::AssistantHook
            | CallPurpose::AssistantRuntime
            | CallPurpose::AssistantTool => timeout_override
                .and_then(|timeout| purpose.clamp_timeout_override(timeout))
                .unwrap_or(base),
            CallPurpose::RenderSettings | CallPurpose::SettingsEvent => {
                timeout_override.unwrap_or(base)
            }
            CallPurpose::Activate
            | CallPurpose::Deactivate
            | CallPurpose::NodeAction
            | CallPurpose::HostEvent
            | CallPurpose::ProviderBind
            | CallPurpose::ProviderResume
            | CallPurpose::ProviderCancel
            | CallPurpose::ProviderPrice
            | CallPurpose::ProviderBalance
            | CallPurpose::AssistantCommand => base,
        }
    }

    fn lock_state(&self) -> MutexGuard<'_, PluginState> {
        match self.state.lock() {
            Ok(state) => state,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    fn mark_faulted(&self) {
        let mut state = self.lock_state();
        if *state == PluginState::Active || *state == PluginState::Pending {
            *state = PluginState::Draining;
        }
        if *state == PluginState::Draining {
            *state = PluginState::Faulted;
        }
    }

    fn lock_faults(&self) -> MutexGuard<'_, Vec<Instant>> {
        match self.faults.lock() {
            Ok(faults) => faults,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    fn record_fault(&self) -> bool {
        let now = Instant::now();
        let latched = {
            let mut faults = self.lock_faults();
            faults.retain(|recorded| now.saturating_duration_since(*recorded) < FAULT_WINDOW);
            faults.push(now);
            faults.len() >= FAULT_LIMIT
        };
        if latched && !self.draining.load(Ordering::Relaxed) {
            self.mark_faulted();
            if let Some(hook_map) = self.hooks.as_ref() {
                let hooks = lock_hooks_map(hook_map);
                for ((plugin, main_generation), hook) in hooks.iter() {
                    if plugin == self.meta.manifest.id()
                        && *main_generation == self.meta.generation
                    {
                        hook.begin_shutdown();
                        hook.finish_shutdown();
                        hook.scope().revoke_all();
                    }
                }
            }
            if let Some(runtime_map) = self.runtimes.as_ref() {
                let runtimes = lock_hooks_map(runtime_map);
                for ((plugin, main_generation), runtime) in runtimes.iter() {
                    if plugin == self.meta.manifest.id()
                        && *main_generation == self.meta.generation
                    {
                        runtime.begin_shutdown();
                        runtime.finish_shutdown();
                        runtime.scope().revoke_all();
                    }
                }
            }
        }
        latched
    }

    fn mark_disabled(&self) {
        let mut state = self.lock_state();
        if *state != PluginState::Faulted {
            *state = PluginState::Disabled;
        }
    }
}

#[derive(Clone, Default)]
struct ProviderCall {
    auth: Option<Arc<ProviderAuth>>,
    dispatch: Option<ProviderDispatch>,
    download_budget: Option<Duration>,
}

#[derive(Clone)]
pub struct ProviderHandle {
    handle: PluginHandle,
    provider_id: String,
    auth: Option<Arc<ProviderAuth>>,
    dispatch: Option<ProviderDispatch>,
    generate_timeout: Option<Duration>,
    download_budget: Option<Duration>,
}

impl ProviderHandle {
    pub fn provider_id(&self) -> &str {
        &self.provider_id
    }

    pub fn with_auth(mut self, auth: ProviderAuth) -> Self {
        self.auth = Some(Arc::new(auth));
        self
    }

    pub fn with_dispatch(mut self, dispatch: ProviderDispatch) -> Self {
        self.dispatch = Some(dispatch);
        self
    }

    pub fn with_generate_timeout(mut self, timeout: Duration) -> Self {
        self.generate_timeout = Some(timeout);
        self
    }

    pub fn with_download_budget(mut self, budget: Duration) -> Self {
        self.download_budget = Some(budget);
        self
    }

    pub fn lease_media(&self, leases: Vec<MediaLease>) -> Result<MediaLeaseGuard, PluginError> {
        self.handle.scope().lease_media(leases)
    }

    fn provider_call(&self) -> ProviderCall {
        ProviderCall {
            auth: self.auth.clone(),
            dispatch: self.dispatch.clone(),
            download_budget: self.download_budget,
        }
    }

    pub async fn bind(
        &self,
        binding: ProviderBinding,
        cancel: CancellationToken,
    ) -> Result<ProviderCatalog, PluginError> {
        if binding.provider_id() != self.provider_id.as_str() {
            return Err(PluginError::new(PluginErrorCode::PermissionDenied));
        }
        let provider_id = self.provider_id.clone();
        self.handle
            .request(
                CallPurpose::ProviderBind,
                cancel,
                self.provider_call(),
                None,
                move |context, reply| Command::ProviderBind {
                    context,
                    provider_id,
                    binding,
                    reply,
                },
            )
            .await
    }

    pub async fn generate(
        &self,
        request: ProviderGenerateRequest,
        cancel: CancellationToken,
    ) -> Result<ProviderSubmission, PluginError> {
        self.handle
            .request(
                CallPurpose::ProviderGenerate,
                cancel,
                self.provider_call(),
                self.generate_timeout,
                move |context, reply| Command::ProviderGenerate {
                    context,
                    request,
                    reply,
                },
            )
            .await
    }

    pub async fn resume(
        &self,
        task: ProviderTaskData,
        cancel: CancellationToken,
    ) -> Result<ProviderPoll, PluginError> {
        self.handle
            .request(
                CallPurpose::ProviderResume,
                cancel,
                self.provider_call(),
                None,
                move |context, reply| Command::ProviderResume {
                    context,
                    task,
                    reply,
                },
            )
            .await
    }

    pub async fn cancel(
        &self,
        task: ProviderTaskData,
        cancel: CancellationToken,
    ) -> Result<ProviderCancelOutcome, PluginError> {
        self.handle
            .request(
                CallPurpose::ProviderCancel,
                cancel,
                self.provider_call(),
                None,
                move |context, reply| Command::ProviderCancel {
                    context,
                    task,
                    reply,
                },
            )
            .await
    }

    pub async fn price(
        &self,
        request: ProviderPriceRequest,
        cancel: CancellationToken,
    ) -> Result<Option<String>, PluginError> {
        self.handle
            .request(
                CallPurpose::ProviderPrice,
                cancel,
                self.provider_call(),
                None,
                move |context, reply| Command::ProviderPrice {
                    context,
                    request,
                    reply,
                },
            )
            .await
    }

    pub async fn balance(&self, cancel: CancellationToken) -> Result<Option<String>, PluginError> {
        self.handle
            .request(
                CallPurpose::ProviderBalance,
                cancel,
                self.provider_call(),
                None,
                |context, reply| Command::ProviderBalance { context, reply },
            )
            .await
    }
}

enum Command {
    RenderSettings {
        context: CallContext,
        reply: oneshot::Sender<Result<UiSnapshot, PluginError>>,
    },
    SettingsEvent {
        context: CallContext,
        event: UiEvent,
        reply: oneshot::Sender<Result<UiSnapshot, PluginError>>,
    },
    InvokeNodeAction {
        context: CallContext,
        action_id: String,
        input: NodeActionInput,
        reply: oneshot::Sender<Result<(), PluginError>>,
    },
    NotifyHostEvent {
        context: CallContext,
        event: HostEvent,
        reply: oneshot::Sender<Result<(), PluginError>>,
    },
    ProviderBind {
        context: CallContext,
        provider_id: String,
        binding: ProviderBinding,
        reply: oneshot::Sender<Result<ProviderCatalog, PluginError>>,
    },
    ProviderGenerate {
        context: CallContext,
        request: ProviderGenerateRequest,
        reply: oneshot::Sender<Result<ProviderSubmission, PluginError>>,
    },
    ProviderResume {
        context: CallContext,
        task: ProviderTaskData,
        reply: oneshot::Sender<Result<ProviderPoll, PluginError>>,
    },
    ProviderCancel {
        context: CallContext,
        task: ProviderTaskData,
        reply: oneshot::Sender<Result<ProviderCancelOutcome, PluginError>>,
    },
    ProviderPrice {
        context: CallContext,
        request: ProviderPriceRequest,
        reply: oneshot::Sender<Result<Option<String>, PluginError>>,
    },
    ProviderBalance {
        context: CallContext,
        reply: oneshot::Sender<Result<Option<String>, PluginError>>,
    },
    AssistantPromptSections {
        context: CallContext,
        request: PromptRequest,
        reply: oneshot::Sender<Result<Vec<PromptSection>, PluginError>>,
    },
    AssistantBeforeTurn {
        context: CallContext,
        input: TurnInput,
        reply: oneshot::Sender<Result<TurnDecision, PluginError>>,
    },
    AssistantAfterReply {
        context: CallContext,
        reply: AssistantReply,
        result: oneshot::Sender<Result<ReplyDecision, PluginError>>,
    },
    AssistantTool {
        context: CallContext,
        name: String,
        arguments_json: String,
        reply: oneshot::Sender<Result<ToolOutput, PluginError>>,
    },
    AssistantCommand {
        context: CallContext,
        name: String,
        args: String,
        session_id: String,
        reply: oneshot::Sender<Result<CommandResult, PluginError>>,
    },
    AssistantPromptLayout {
        context: CallContext,
        request: PromptRequestV15,
        reply: oneshot::Sender<Result<PromptLayoutResult, PluginError>>,
    },
    AssistantBeforeModelRequest {
        context: CallContext,
        request: ModelRequest,
        reply: oneshot::Sender<Result<RequestExtension, PluginError>>,
    },
    AssistantStreamGate {
        context: CallContext,
        event: StreamEvent,
        reply: oneshot::Sender<Result<StreamDecision, PluginError>>,
    },
    AssistantAfterToolResult {
        context: CallContext,
        value: ToolResultInput,
        reply: oneshot::Sender<Result<ToolResultDecision, PluginError>>,
    },
    AssistantRenderSurface {
        context: CallContext,
        request: SurfaceRequest,
        reply: oneshot::Sender<Result<String, PluginError>>,
    },
    AssistantSurfaceEvent {
        context: CallContext,
        surface_id: String,
        event_json: String,
        reply: oneshot::Sender<Result<String, PluginError>>,
    },
}

impl Command {
    fn context(&self) -> &CallContext {
        match self {
            Command::RenderSettings { context, .. }
            | Command::SettingsEvent { context, .. }
            | Command::InvokeNodeAction { context, .. }
            | Command::NotifyHostEvent { context, .. }
            | Command::ProviderBind { context, .. }
            | Command::ProviderGenerate { context, .. }
            | Command::ProviderResume { context, .. }
            | Command::ProviderCancel { context, .. }
            | Command::ProviderPrice { context, .. }
            | Command::ProviderBalance { context, .. }
            | Command::AssistantPromptSections { context, .. }
            | Command::AssistantBeforeTurn { context, .. }
            | Command::AssistantAfterReply { context, .. }
            | Command::AssistantTool { context, .. }
            | Command::AssistantCommand { context, .. }
            | Command::AssistantPromptLayout { context, .. }
            | Command::AssistantBeforeModelRequest { context, .. }
            | Command::AssistantStreamGate { context, .. }
            | Command::AssistantAfterToolResult { context, .. }
            | Command::AssistantRenderSurface { context, .. }
            | Command::AssistantSurfaceEvent { context, .. } => context,
        }
    }

    fn reject(self, error: PluginError) {
        match self {
            Command::RenderSettings { reply, .. } => send_reply(reply, Err(error)),
            Command::SettingsEvent { reply, .. } => send_reply(reply, Err(error)),
            Command::InvokeNodeAction { reply, .. } => send_reply(reply, Err(error)),
            Command::NotifyHostEvent { reply, .. } => send_reply(reply, Err(error)),
            Command::ProviderBind { reply, .. } => send_reply(reply, Err(error)),
            Command::ProviderGenerate { reply, .. } => send_reply(reply, Err(error)),
            Command::ProviderResume { reply, .. } => send_reply(reply, Err(error)),
            Command::ProviderCancel { reply, .. } => send_reply(reply, Err(error)),
            Command::ProviderPrice { reply, .. } => send_reply(reply, Err(error)),
            Command::ProviderBalance { reply, .. } => send_reply(reply, Err(error)),
            Command::AssistantPromptSections { reply, .. } => send_reply(reply, Err(error)),
            Command::AssistantBeforeTurn { reply, .. } => send_reply(reply, Err(error)),
            Command::AssistantAfterReply { result, .. } => send_reply(result, Err(error)),
            Command::AssistantTool { reply, .. } => send_reply(reply, Err(error)),
            Command::AssistantCommand { reply, .. } => send_reply(reply, Err(error)),
            Command::AssistantPromptLayout { reply, .. } => send_reply(reply, Err(error)),
            Command::AssistantBeforeModelRequest { reply, .. } => send_reply(reply, Err(error)),
            Command::AssistantStreamGate { reply, .. } => send_reply(reply, Err(error)),
            Command::AssistantAfterToolResult { reply, .. } => send_reply(reply, Err(error)),
            Command::AssistantRenderSurface { reply, .. } => send_reply(reply, Err(error)),
            Command::AssistantSurfaceEvent { reply, .. } => send_reply(reply, Err(error)),
        }
    }
}

enum WorldInstance {
    Interactive(InteractiveGuest),
    Media(MediaGuest),
    Browser(browser_abi::BrowserPlugin),
}

enum InteractiveGuest {
    V1_0(interactive_abi::InteractivePlugin),
    V1_3(interactive_abi_v1_3::InteractivePlugin),
    V1_4(interactive_abi_v1_4::InteractivePlugin),
    V1_5(interactive_abi_v1_5::InteractivePlugin),
}

impl InteractiveGuest {
    async fn activate(
        &self,
        store: &mut Store<StoreData>,
    ) -> wasmtime::Result<Result<(), GuestFailure>> {
        match self {
            Self::V1_0(bindings) => bindings
                .openflow_plugin_guest_lifecycle()
                .call_activate(store)
                .await
                .map(|result| result.map_err(interactive_failure)),
            Self::V1_3(bindings) => bindings
                .openflow_plugin_guest_lifecycle()
                .call_activate(store)
                .await
                .map(|result| result.map_err(interactive_v1_3_failure)),
            Self::V1_4(bindings) => bindings
                .openflow_plugin_guest_lifecycle()
                .call_activate(store)
                .await
                .map(|result| result.map_err(interactive_v1_4_failure)),
            Self::V1_5(bindings) => bindings
                .openflow_plugin_guest_lifecycle()
                .call_activate(store)
                .await
                .map(|result| result.map_err(interactive_v1_5_failure)),
        }
    }

    async fn deactivate(&self, store: &mut Store<StoreData>) -> wasmtime::Result<()> {
        match self {
            Self::V1_0(bindings) => {
                bindings
                    .openflow_plugin_guest_lifecycle()
                    .call_deactivate(store)
                    .await
            }
            Self::V1_3(bindings) => {
                bindings
                    .openflow_plugin_guest_lifecycle()
                    .call_deactivate(store)
                    .await
            }
            Self::V1_4(bindings) => {
                bindings
                    .openflow_plugin_guest_lifecycle()
                    .call_deactivate(store)
                    .await
            }
            Self::V1_5(bindings) => {
                bindings
                    .openflow_plugin_guest_lifecycle()
                    .call_deactivate(store)
                    .await
            }
        }
    }

    async fn render_settings(
        &self,
        store: &mut Store<StoreData>,
    ) -> wasmtime::Result<Result<String, GuestFailure>> {
        match self {
            Self::V1_0(bindings) => bindings
                .openflow_plugin_guest_ui()
                .call_render_settings(store)
                .await
                .map(|result| result.map_err(interactive_failure)),
            Self::V1_3(bindings) => bindings
                .openflow_plugin_guest_ui()
                .call_render_settings(store)
                .await
                .map(|result| result.map_err(interactive_v1_3_failure)),
            Self::V1_4(bindings) => bindings
                .openflow_plugin_guest_ui()
                .call_render_settings(store)
                .await
                .map(|result| result.map_err(interactive_v1_4_failure)),
            Self::V1_5(bindings) => bindings
                .openflow_plugin_guest_ui()
                .call_render_settings(store)
                .await
                .map(|result| result.map_err(interactive_v1_5_failure)),
        }
    }

    async fn on_settings_event(
        &self,
        store: &mut Store<StoreData>,
        event_json: &str,
    ) -> wasmtime::Result<Result<String, GuestFailure>> {
        match self {
            Self::V1_0(bindings) => bindings
                .openflow_plugin_guest_ui()
                .call_on_settings_event(store, event_json)
                .await
                .map(|result| result.map_err(interactive_failure)),
            Self::V1_3(bindings) => bindings
                .openflow_plugin_guest_ui()
                .call_on_settings_event(store, event_json)
                .await
                .map(|result| result.map_err(interactive_v1_3_failure)),
            Self::V1_4(bindings) => bindings
                .openflow_plugin_guest_ui()
                .call_on_settings_event(store, event_json)
                .await
                .map(|result| result.map_err(interactive_v1_4_failure)),
            Self::V1_5(bindings) => bindings
                .openflow_plugin_guest_ui()
                .call_on_settings_event(store, event_json)
                .await
                .map(|result| result.map_err(interactive_v1_5_failure)),
        }
    }

    async fn invoke_node_action(
        &self,
        store: &mut Store<StoreData>,
        action_id: &str,
        input: &NodeActionInput,
    ) -> wasmtime::Result<Result<(), GuestFailure>> {
        match self {
            Self::V1_0(bindings) => {
                let action_input = interactive_abi::openflow::plugin::types::ActionInput {
                    node: interactive_abi::openflow::plugin::types::NodeLease {
                        token: input.node().token().to_owned(),
                    },
                    media_type: interactive_media_type(input.media_type()),
                };
                bindings
                    .openflow_plugin_guest_node_actions()
                    .call_invoke(store, action_id, &action_input)
                    .await
                    .map(|result| result.map_err(interactive_failure))
            }
            Self::V1_3(bindings) => {
                let action_input = interactive_abi_v1_3::openflow::plugin::types::ActionInput {
                    node: interactive_abi_v1_3::openflow::plugin::types::NodeLease {
                        token: input.node().token().to_owned(),
                    },
                    media_type: interactive_v1_3_media_type(input.media_type()),
                };
                bindings
                    .openflow_plugin_guest_node_actions()
                    .call_invoke(store, action_id, &action_input)
                    .await
                    .map(|result| result.map_err(interactive_v1_3_failure))
            }
            Self::V1_4(bindings) => {
                let action_input = interactive_abi_v1_4::openflow::plugin::types::ActionInput {
                    node: interactive_abi_v1_4::openflow::plugin::types::NodeLease {
                        token: input.node().token().to_owned(),
                    },
                    media_type: interactive_v1_4_media_type(input.media_type()),
                };
                bindings
                    .openflow_plugin_guest_node_actions()
                    .call_invoke(store, action_id, &action_input)
                    .await
                    .map(|result| result.map_err(interactive_v1_4_failure))
            }
            Self::V1_5(bindings) => {
                let action_input = interactive_v1_5_types::ActionInput {
                    node: interactive_v1_5_types::NodeLease {
                        token: input.node().token().to_owned(),
                    },
                    media_type: interactive_v1_5_media_type(input.media_type()),
                };
                bindings
                    .openflow_plugin_guest_node_actions()
                    .call_invoke(store, action_id, &action_input)
                    .await
                    .map(|result| result.map_err(interactive_v1_5_failure))
            }
        }
    }

    async fn on_host_event(
        &self,
        store: &mut Store<StoreData>,
        event: HostEvent,
    ) -> wasmtime::Result<Result<(), GuestFailure>> {
        match self {
            Self::V1_0(bindings) => {
                let event = interactive_host_event(event);
                bindings
                    .openflow_plugin_guest_lifecycle()
                    .call_on_host_event(store, &event)
                    .await
                    .map(|result| result.map_err(interactive_failure))
            }
            Self::V1_3(bindings) => {
                let event = interactive_host_event_v1_3(event);
                bindings
                    .openflow_plugin_guest_lifecycle()
                    .call_on_host_event(store, &event)
                    .await
                    .map(|result| result.map_err(interactive_v1_3_failure))
            }
            Self::V1_4(bindings) => {
                let event = interactive_host_event_v1_4(event);
                bindings
                    .openflow_plugin_guest_lifecycle()
                    .call_on_host_event(store, &event)
                    .await
                    .map(|result| result.map_err(interactive_v1_4_failure))
            }
            Self::V1_5(bindings) => {
                let event = interactive_host_event_v1_5(event);
                bindings
                    .openflow_plugin_guest_lifecycle()
                    .call_on_host_event(store, &event)
                    .await
                    .map(|result| result.map_err(interactive_v1_5_failure))
            }
        }
    }

    async fn prompt_sections(
        &self,
        store: &mut Store<StoreData>,
        request: &PromptRequest,
    ) -> wasmtime::Result<Result<Vec<PromptSection>, GuestFailure>> {
        match self {
            Self::V1_4(bindings) => {
                let request = assistant_guest_abi::PromptRequest {
                    session_id: request.session_id().to_owned(),
                    scope: interactive_v1_4_run_scope(request.scope()),
                    source: interactive_v1_4_run_source(request.source()),
                    model_id: request.model_id().to_owned(),
                    sections_revision: request.sections_revision(),
                    locale: request.locale().to_owned(),
                    section_budget: request.section_budget(),
                    replace_budget: request.replace_budget(),
                };
                bindings
                    .openflow_plugin_guest_assistant()
                    .call_prompt_sections(store, &request)
                    .await
                    .map(|result| {
                        result
                            .map(prompt_sections_from_v1_4)
                            .map_err(interactive_v1_4_failure)
                    })
            }
            Self::V1_0(_) | Self::V1_3(_) | Self::V1_5(_) => {
                Ok(Err(guest_failure_capability_unavailable()))
            }
        }
    }

    async fn before_turn(
        &self,
        store: &mut Store<StoreData>,
        input: &TurnInput,
    ) -> wasmtime::Result<Result<TurnDecision, GuestFailure>> {
        match self {
            Self::V1_4(bindings) => {
                let input = assistant_guest_abi::TurnInput {
                    session_id: input.session_id().to_owned(),
                    scope: interactive_v1_4_run_scope(input.scope()),
                    source: interactive_v1_4_run_source(input.source()),
                    delivery: interactive_v1_4_delivery(input.delivery()),
                    text: input.text().to_owned(),
                    attachment_count: input.attachment_count(),
                    locale: input.locale().to_owned(),
                };
                bindings
                    .openflow_plugin_guest_assistant()
                    .call_before_turn(store, &input)
                    .await
                    .map(|result| {
                        result
                            .map(turn_decision_from_v1_4)
                            .map_err(interactive_v1_4_failure)
                    })
            }
            Self::V1_5(bindings) => {
                let input = turn_input_to_v1_5(input);
                bindings
                    .openflow_plugin_guest_assistant()
                    .call_before_turn(store, &input)
                    .await
                    .map(|result| {
                        result
                            .map(turn_decision_from_v1_5)
                            .map_err(interactive_v1_5_failure)
                    })
            }
            Self::V1_0(_) | Self::V1_3(_) => Ok(Err(guest_failure_capability_unavailable())),
        }
    }

    async fn after_assistant(
        &self,
        store: &mut Store<StoreData>,
        reply: &AssistantReply,
    ) -> wasmtime::Result<Result<ReplyDecision, GuestFailure>> {
        match self {
            Self::V1_4(bindings) => {
                let reply = assistant_guest_abi::AssistantReply {
                    session_id: reply.session_id().to_owned(),
                    scope: interactive_v1_4_run_scope(reply.scope()),
                    source: interactive_v1_4_run_source(reply.source()),
                    outcome: interactive_v1_4_reply_outcome(reply.outcome()),
                    text: reply.text().to_owned(),
                    tool_names: reply.tool_names().to_vec(),
                    locale: reply.locale().to_owned(),
                };
                bindings
                    .openflow_plugin_guest_assistant()
                    .call_after_assistant(store, &reply)
                    .await
                    .map(|result| {
                        result
                            .map(reply_decision_from_v1_4)
                            .map_err(interactive_v1_4_failure)
                    })
            }
            Self::V1_5(bindings) => {
                let reply = assistant_reply_to_v1_5(reply);
                bindings
                    .openflow_plugin_guest_assistant()
                    .call_after_assistant(store, &reply)
                    .await
                    .map(|result| {
                        result
                            .map(reply_decision_from_v1_5)
                            .map_err(interactive_v1_5_failure)
                    })
            }
            Self::V1_0(_) | Self::V1_3(_) => Ok(Err(guest_failure_capability_unavailable())),
        }
    }

    async fn invoke_tool(
        &self,
        store: &mut Store<StoreData>,
        name: &str,
        arguments_json: &str,
    ) -> wasmtime::Result<Result<ToolOutput, GuestFailure>> {
        match self {
            Self::V1_4(bindings) => bindings
                .openflow_plugin_guest_assistant()
                .call_invoke_tool(store, name, arguments_json)
                .await
                .map(|result| {
                    result
                        .map(tool_output_from_v1_4)
                        .map_err(interactive_v1_4_failure)
                }),
            Self::V1_5(bindings) => bindings
                .openflow_plugin_guest_assistant()
                .call_invoke_tool(store, name, arguments_json)
                .await
                .map(|result| {
                    result
                        .map(tool_output_from_v1_5)
                        .map_err(interactive_v1_5_failure)
                }),
            Self::V1_0(_) | Self::V1_3(_) => Ok(Err(guest_failure_capability_unavailable())),
        }
    }

    async fn run_command(
        &self,
        store: &mut Store<StoreData>,
        name: &str,
        args: &str,
        session_id: &str,
    ) -> wasmtime::Result<Result<CommandResult, GuestFailure>> {
        match self {
            Self::V1_4(bindings) => bindings
                .openflow_plugin_guest_assistant()
                .call_run_command(store, name, args, session_id)
                .await
                .map(|result| {
                    result
                        .map(command_result_from_v1_4)
                        .map_err(interactive_v1_4_failure)
                }),
            Self::V1_5(bindings) => bindings
                .openflow_plugin_guest_assistant()
                .call_run_command(store, name, args, session_id)
                .await
                .map(|result| {
                    result
                        .map(command_result_from_v1_5)
                        .map_err(interactive_v1_5_failure)
                }),
            Self::V1_0(_) | Self::V1_3(_) => Ok(Err(guest_failure_capability_unavailable())),
        }
    }

    async fn prompt_layout(
        &self,
        store: &mut Store<StoreData>,
        request: &PromptRequestV15,
    ) -> wasmtime::Result<Result<PromptLayoutResult, GuestFailure>> {
        match self {
            Self::V1_5(bindings) => {
                let request = prompt_request_to_v1_5(request);
                bindings
                    .openflow_plugin_guest_assistant()
                    .call_prompt_layout(store, &request)
                    .await
                    .map(|result| {
                        result
                            .map(prompt_layout_result_from_v1_5)
                            .map_err(interactive_v1_5_failure)
                    })
            }
            Self::V1_0(_) | Self::V1_3(_) | Self::V1_4(_) => {
                Ok(Err(guest_failure_capability_unavailable()))
            }
        }
    }

    async fn before_model_request(
        &self,
        store: &mut Store<StoreData>,
        request: &ModelRequest,
    ) -> wasmtime::Result<Result<RequestExtension, GuestFailure>> {
        match self {
            Self::V1_5(bindings) => {
                let request = model_request_to_v1_5(request);
                bindings
                    .openflow_plugin_guest_assistant()
                    .call_before_model_request(store, &request)
                    .await
                    .map(|result| {
                        result
                            .map(request_extension_from_v1_5)
                            .map_err(interactive_v1_5_failure)
                    })
            }
            Self::V1_0(_) | Self::V1_3(_) | Self::V1_4(_) => {
                Ok(Err(guest_failure_capability_unavailable()))
            }
        }
    }

    async fn stream_gate(
        &self,
        store: &mut Store<StoreData>,
        event: &StreamEvent,
    ) -> wasmtime::Result<Result<StreamDecision, GuestFailure>> {
        match self {
            Self::V1_5(bindings) => {
                let event = stream_event_to_v1_5(event);
                bindings
                    .openflow_plugin_guest_assistant()
                    .call_stream_gate(store, &event)
                    .await
                    .map(|result| {
                        result
                            .map(stream_decision_from_v1_5)
                            .map_err(interactive_v1_5_failure)
                    })
            }
            Self::V1_0(_) | Self::V1_3(_) | Self::V1_4(_) => {
                Ok(Err(guest_failure_capability_unavailable()))
            }
        }
    }

    async fn after_tool_result(
        &self,
        store: &mut Store<StoreData>,
        value: &ToolResultInput,
    ) -> wasmtime::Result<Result<ToolResultDecision, GuestFailure>> {
        match self {
            Self::V1_5(bindings) => {
                let value = tool_result_input_to_v1_5(value);
                bindings
                    .openflow_plugin_guest_assistant()
                    .call_after_tool_result(store, &value)
                    .await
                    .map(|result| {
                        result
                            .map(tool_result_decision_from_v1_5)
                            .map_err(interactive_v1_5_failure)
                    })
            }
            Self::V1_0(_) | Self::V1_3(_) | Self::V1_4(_) => {
                Ok(Err(guest_failure_capability_unavailable()))
            }
        }
    }

    async fn render_assistant_surface(
        &self,
        store: &mut Store<StoreData>,
        request: &SurfaceRequest,
    ) -> wasmtime::Result<Result<String, GuestFailure>> {
        match self {
            Self::V1_5(bindings) => {
                let request = surface_request_to_v1_5(request);
                bindings
                    .openflow_plugin_guest_assistant()
                    .call_render_assistant_surface(store, &request)
                    .await
                    .map(|result| result.map_err(interactive_v1_5_failure))
            }
            Self::V1_0(_) | Self::V1_3(_) | Self::V1_4(_) => {
                Ok(Err(guest_failure_capability_unavailable()))
            }
        }
    }

    async fn on_assistant_surface_event(
        &self,
        store: &mut Store<StoreData>,
        surface_id: &str,
        event_json: &str,
    ) -> wasmtime::Result<Result<String, GuestFailure>> {
        match self {
            Self::V1_5(bindings) => bindings
                .openflow_plugin_guest_assistant()
                .call_on_assistant_surface_event(store, surface_id, event_json)
                .await
                .map(|result| result.map_err(interactive_v1_5_failure)),
            Self::V1_0(_) | Self::V1_3(_) | Self::V1_4(_) => {
                Ok(Err(guest_failure_capability_unavailable()))
            }
        }
    }
}

enum MediaGuest {
    V1_0(media_abi::MediaProviderPlugin),
    V1_1(media_abi_v1_1::MediaProviderPlugin),
    V1_2(media_abi_v1_2::MediaProviderPlugin),
}

impl MediaGuest {
    async fn activate(
        &self,
        store: &mut Store<StoreData>,
    ) -> wasmtime::Result<Result<(), GuestFailure>> {
        match self {
            Self::V1_0(bindings) => bindings
                .openflow_plugin_guest_lifecycle()
                .call_activate(store)
                .await
                .map(|result| result.map_err(media_failure)),
            Self::V1_1(bindings) => bindings
                .openflow_plugin_guest_lifecycle()
                .call_activate(store)
                .await
                .map(|result| result.map_err(media_v1_1_failure)),
            Self::V1_2(bindings) => bindings
                .openflow_plugin_guest_lifecycle()
                .call_activate(store)
                .await
                .map(|result| result.map_err(media_v1_2_failure)),
        }
    }

    async fn deactivate(&self, store: &mut Store<StoreData>) -> wasmtime::Result<()> {
        match self {
            Self::V1_0(bindings) => {
                bindings
                    .openflow_plugin_guest_lifecycle()
                    .call_deactivate(store)
                    .await
            }
            Self::V1_1(bindings) => {
                bindings
                    .openflow_plugin_guest_lifecycle()
                    .call_deactivate(store)
                    .await
            }
            Self::V1_2(bindings) => {
                bindings
                    .openflow_plugin_guest_lifecycle()
                    .call_deactivate(store)
                    .await
            }
        }
    }

    async fn on_host_event(
        &self,
        store: &mut Store<StoreData>,
        event: &HostEvent,
    ) -> wasmtime::Result<Result<(), GuestFailure>> {
        match self {
            Self::V1_0(bindings) => bindings
                .openflow_plugin_guest_lifecycle()
                .call_on_host_event(store, &media_host_event(event))
                .await
                .map(|result| result.map_err(media_failure)),
            Self::V1_1(bindings) => bindings
                .openflow_plugin_guest_lifecycle()
                .call_on_host_event(store, &media_host_event_v1_1(event))
                .await
                .map(|result| result.map_err(media_v1_1_failure)),
            Self::V1_2(bindings) => bindings
                .openflow_plugin_guest_lifecycle()
                .call_on_host_event(store, &media_host_event_v1_2(event))
                .await
                .map(|result| result.map_err(media_v1_2_failure)),
        }
    }

    async fn bind(
        &self,
        store: &mut Store<StoreData>,
        provider_id: &str,
        settings_json: &str,
    ) -> wasmtime::Result<Result<ProviderCatalog, GuestFailure>> {
        match self {
            Self::V1_0(bindings) => bindings
                .openflow_plugin_guest_media_provider()
                .call_bind(
                    store,
                    &media_abi::exports::openflow::plugin::guest_media_provider::Binding {
                        provider_id: provider_id.to_owned(),
                        settings_json: settings_json.to_owned(),
                    },
                )
                .await
                .map(|result| result.map(provider_catalog).map_err(media_failure)),
            Self::V1_1(bindings) => bindings
                .openflow_plugin_guest_media_provider()
                .call_bind(
                    store,
                    &media_abi_v1_1::exports::openflow::plugin::guest_media_provider::Binding {
                        provider_id: provider_id.to_owned(),
                        settings_json: settings_json.to_owned(),
                    },
                )
                .await
                .map(|result| {
                    result
                        .map(provider_catalog_v1_1)
                        .map_err(media_v1_1_failure)
                }),
            Self::V1_2(bindings) => bindings
                .openflow_plugin_guest_media_provider()
                .call_bind(
                    store,
                    &media_abi_v1_2::exports::openflow::plugin::guest_media_provider::Binding {
                        provider_id: provider_id.to_owned(),
                        settings_json: settings_json.to_owned(),
                    },
                )
                .await
                .map(|result| {
                    result
                        .map(provider_catalog_v1_2)
                        .map_err(media_v1_2_failure)
                }),
        }
    }

    async fn generate(
        &self,
        store: &mut Store<StoreData>,
        request: &ProviderGenerateRequest,
    ) -> wasmtime::Result<Result<MediaSubmission, GuestFailure>> {
        match self {
            Self::V1_0(bindings) => bindings
                .openflow_plugin_guest_media_provider()
                .call_generate(store, &media_generate_request(request))
                .await
                .map(|result| result.map(media_submission).map_err(media_failure)),
            Self::V1_1(bindings) => bindings
                .openflow_plugin_guest_media_provider()
                .call_generate(store, &media_generate_request_v1_1(request))
                .await
                .map(|result| {
                    result
                        .map(media_submission_v1_1)
                        .map_err(media_v1_1_failure)
                }),
            Self::V1_2(bindings) => bindings
                .openflow_plugin_guest_media_provider()
                .call_generate(store, &media_generate_request_v1_2(request))
                .await
                .map(|result| {
                    result
                        .map(media_submission_v1_2)
                        .map_err(media_v1_2_failure)
                }),
        }
    }

    async fn resume(
        &self,
        store: &mut Store<StoreData>,
        task: &ProviderTaskData,
    ) -> wasmtime::Result<Result<MediaPoll, GuestFailure>> {
        match self {
            Self::V1_0(bindings) => bindings
                .openflow_plugin_guest_media_provider()
                .call_resume(store, &media_task_data(task))
                .await
                .map(|result| result.map(media_poll).map_err(media_failure)),
            Self::V1_1(bindings) => bindings
                .openflow_plugin_guest_media_provider()
                .call_resume(store, &media_task_data_v1_1(task))
                .await
                .map(|result| result.map(media_poll_v1_1).map_err(media_v1_1_failure)),
            Self::V1_2(bindings) => bindings
                .openflow_plugin_guest_media_provider()
                .call_resume(store, &media_task_data_v1_2(task))
                .await
                .map(|result| result.map(media_poll_v1_2).map_err(media_v1_2_failure)),
        }
    }

    async fn cancel(
        &self,
        store: &mut Store<StoreData>,
        task: &ProviderTaskData,
    ) -> wasmtime::Result<Result<ProviderCancelOutcome, GuestFailure>> {
        match self {
            Self::V1_0(bindings) => bindings
                .openflow_plugin_guest_media_provider()
                .call_cancel(store, &media_task_data(task))
                .await
                .map(|result| result.map(media_cancel_outcome).map_err(media_failure)),
            Self::V1_1(bindings) => bindings
                .openflow_plugin_guest_media_provider()
                .call_cancel(store, &media_task_data_v1_1(task))
                .await
                .map(|result| {
                    result
                        .map(media_cancel_outcome_v1_1)
                        .map_err(media_v1_1_failure)
                }),
            Self::V1_2(bindings) => bindings
                .openflow_plugin_guest_media_provider()
                .call_cancel(store, &media_task_data_v1_2(task))
                .await
                .map(|result| {
                    result
                        .map(media_cancel_outcome_v1_2)
                        .map_err(media_v1_2_failure)
                }),
        }
    }

    async fn price(
        &self,
        store: &mut Store<StoreData>,
        request: &ProviderPriceRequest,
    ) -> wasmtime::Result<Result<Option<String>, GuestFailure>> {
        match self {
            Self::V1_0(bindings) => bindings
                .openflow_plugin_guest_media_provider()
                .call_price(store, &media_price_request(request))
                .await
                .map(|result| result.map_err(media_failure)),
            Self::V1_1(bindings) => bindings
                .openflow_plugin_guest_media_provider()
                .call_price(store, &media_price_request_v1_1(request))
                .await
                .map(|result| result.map_err(media_v1_1_failure)),
            Self::V1_2(bindings) => bindings
                .openflow_plugin_guest_media_provider()
                .call_price(store, &media_price_request_v1_2(request))
                .await
                .map(|result| result.map_err(media_v1_2_failure)),
        }
    }

    async fn balance(
        &self,
        store: &mut Store<StoreData>,
    ) -> wasmtime::Result<Result<Option<String>, GuestFailure>> {
        match self {
            Self::V1_0(bindings) => bindings
                .openflow_plugin_guest_media_provider()
                .call_balance(store)
                .await
                .map(|result| result.map_err(media_failure)),
            Self::V1_1(bindings) => bindings
                .openflow_plugin_guest_media_provider()
                .call_balance(store)
                .await
                .map(|result| result.map_err(media_v1_1_failure)),
            Self::V1_2(bindings) => bindings
                .openflow_plugin_guest_media_provider()
                .call_balance(store)
                .await
                .map(|result| result.map_err(media_v1_2_failure)),
        }
    }
}

enum CallOutcome<T> {
    Guest(wasmtime::Result<Result<T, GuestFailure>>),
    Cancelled,
    TimedOut,
    Stopped,
}

struct GuestFailure {
    code: String,
    detail_key: Option<String>,
}

fn lock_hooks_map(
    hooks: &Arc<Mutex<BTreeMap<(PluginId, PluginGeneration), PluginHandle>>>,
) -> MutexGuard<'_, BTreeMap<(PluginId, PluginGeneration), PluginHandle>> {
    match hooks.lock() {
        Ok(hooks) => hooks,
        Err(poisoned) => poisoned.into_inner(),
    }
}

async fn stop_handle(handle: PluginHandle, deactivation_timeout: Duration) {
    handle.begin_shutdown();
    let mut task = handle.take_task();
    if let Some(join) = task.as_mut() {
        let timed_out = tokio::time::timeout(deactivation_timeout, &mut *join)
            .await
            .is_err();
        if timed_out {
            join.abort();
            if join.await.is_err() {
                logging::warn!("plugins.actor_abort_timeout");
            }
        }
    }
    handle.finish_shutdown();
    handle.scope().revoke_all();
}

async fn release_hooks(shared: &HandleShared) {
    release_child_instances(shared.hooks.as_ref(), shared).await;
}

async fn release_runtimes(shared: &HandleShared) {
    release_child_instances(shared.runtimes.as_ref(), shared).await;
}

async fn release_child_instances(
    instances: Option<&Arc<Mutex<BTreeMap<(PluginId, PluginGeneration), PluginHandle>>>>,
    shared: &HandleShared,
) {
    let Some(instance_map) = instances else {
        return;
    };
    let keys = {
        let instances = lock_hooks_map(instance_map);
        instances
            .keys()
            .filter(|(plugin, main_generation)| {
                plugin == shared.meta.manifest.id()
                    && *main_generation == shared.meta.generation
            })
            .cloned()
            .collect::<Vec<_>>()
    };
    for key in keys {
        let instance = lock_hooks_map(instance_map).remove(&key);
        if let Some(instance) = instance {
            stop_handle(instance, shared.deactivation_timeout).await;
        }
    }
}

async fn run_actor(
    mut active: Option<WorldStore>,
    mut store_permit: Option<OwnedSemaphorePermit>,
    reactivator: Arc<Reactivator>,
    shared: Arc<HandleShared>,
    mut receiver: mpsc::Receiver<Command>,
) {
    let mut revision: u64 = 0;
    let mut last_tree: Option<UiTree> = None;
    'actor: loop {
        let command = tokio::select! {
            biased;
            () = shared.cancel.cancelled() => {
                drain_queue(&mut receiver);
                match active.as_mut() {
                    Some(world_store) => {
                        shutdown_actor(&mut world_store.store, &world_store.world, &shared).await;
                    }
                    None => shared.mark_disabled(),
                }
                break 'actor;
            }
            command = receiver.recv() => match command {
                Some(command) => command,
                None => break 'actor,
            },
        };
        if shared.draining.load(Ordering::Relaxed) {
            command.reject(cancelled_error());
            continue;
        }
        if let Err(error) = command.context().check() {
            command.reject(error);
            continue;
        }
        if active.is_none() {
            let activated = tokio::select! {
                biased;
                () = shared.cancel.cancelled() => Err(cancelled_error()),
                activated = reactivator.reactivate(shared.meta.clone()) => activated,
            };
            match activated {
                Ok((world_store, permit)) => {
                    active = Some(world_store);
                    store_permit = Some(permit);
                }
                Err(error) => {
                    let draining =
                        shared.draining.load(Ordering::Relaxed) || shared.cancel.is_cancelled();
                    let latched = !draining && shared.record_fault();
                    drain_queue(&mut receiver);
                    command.reject(error);
                    if draining {
                        shared.mark_disabled();
                        break 'actor;
                    }
                    if latched {
                        break 'actor;
                    }
                    continue;
                }
            }
            if shared.draining.load(Ordering::Relaxed) {
                command.reject(cancelled_error());
                continue;
            }
            if let Err(error) = command.context().check() {
                command.reject(error);
                continue;
            }
        }
        let mut drop_store = false;
        let mut stop = false;
        let Some(world_store) = active.as_mut() else {
            continue;
        };
        let store = &mut world_store.store;
        let world = &world_store.world;
        match command {
            Command::RenderSettings { context, reply } => {
                if matches!(world, WorldInstance::Media(_)) {
                    send_reply(reply, Err(capability_unavailable()));
                    continue;
                }
                start_call(store, &shared, context.clone());
                let outcome = race_call(
                    &shared,
                    &context,
                    async {
                        match world {
                            WorldInstance::Interactive(guest) => {
                                guest.render_settings(&mut *store).await
                            }
                            WorldInstance::Browser(bindings) => bindings
                                .openflow_plugin_guest_ui()
                                .call_render_settings(&mut *store)
                                .await
                                .map(|result| result.map_err(browser_failure)),
                            WorldInstance::Media(_) => Ok(Err(GuestFailure {
                                code: PluginErrorCode::CapabilityUnavailable.as_str().to_owned(),
                                detail_key: None,
                            })),
                        }
                    },
                    std::convert::identity,
                )
                .await;
                store.data_mut().call = None;
                match outcome {
                    CallOutcome::Guest(Ok(Ok(json))) => match UiTree::parse(&json) {
                        Ok(tree) => {
                            revision = revision.saturating_add(1);
                            last_tree = Some(tree.clone());
                            send_reply(reply, Ok(UiSnapshot::new(revision, tree)));
                        }
                        Err(error) => send_reply(reply, Err(error)),
                    },
                    CallOutcome::Guest(Ok(Err(failure))) => {
                        send_reply(reply, Err(guest_failure(shared.meta.as_ref(), failure)));
                    }
                    CallOutcome::Guest(Err(error)) => {
                        let exceeded = store.data().limits.exceeded();
                        let error = classify_call_error(&error, &context, exceeded);
                        if error.code() != PluginErrorCode::Cancelled {
                            stop = shared.record_fault();
                        }
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(error));
                    }
                    CallOutcome::Cancelled => {
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                    CallOutcome::TimedOut => {
                        drop_store = true;
                        stop = shared.record_fault();
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(timeout_error()));
                    }
                    CallOutcome::Stopped => {
                        stop = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                }
            }
            Command::SettingsEvent {
                context,
                event,
                reply,
            } => {
                if matches!(world, WorldInstance::Media(_)) {
                    send_reply(reply, Err(capability_unavailable()));
                    continue;
                }
                if event.revision() != revision {
                    send_reply(reply, Err(stale_handle()));
                    continue;
                }
                let Some(tree) = last_tree.as_ref() else {
                    send_reply(reply, Err(stale_handle()));
                    continue;
                };
                if let Err(error) = event.validate(tree) {
                    send_reply(reply, Err(error));
                    continue;
                }
                let event_json = match serialize_ui_event(&event) {
                    Ok(json) => json,
                    Err(error) => {
                        send_reply(reply, Err(error));
                        continue;
                    }
                };
                start_call(store, &shared, context.clone());
                let outcome = race_call(
                    &shared,
                    &context,
                    async {
                        match world {
                            WorldInstance::Interactive(guest) => {
                                guest
                                    .on_settings_event(&mut *store, &event_json)
                                    .await
                            }
                            WorldInstance::Browser(bindings) => bindings
                                .openflow_plugin_guest_ui()
                                .call_on_settings_event(&mut *store, &event_json)
                                .await
                                .map(|result| result.map_err(browser_failure)),
                            WorldInstance::Media(_) => Ok(Err(GuestFailure {
                                code: PluginErrorCode::CapabilityUnavailable.as_str().to_owned(),
                                detail_key: None,
                            })),
                        }
                    },
                    std::convert::identity,
                )
                .await;
                store.data_mut().call = None;
                match outcome {
                    CallOutcome::Guest(Ok(Ok(json))) => match UiTree::parse(&json) {
                        Ok(tree) => {
                            revision = revision.saturating_add(1);
                            last_tree = Some(tree.clone());
                            send_reply(reply, Ok(UiSnapshot::new(revision, tree)));
                        }
                        Err(error) => send_reply(reply, Err(error)),
                    },
                    CallOutcome::Guest(Ok(Err(failure))) => {
                        send_reply(reply, Err(guest_failure(shared.meta.as_ref(), failure)));
                    }
                    CallOutcome::Guest(Err(error)) => {
                        let exceeded = store.data().limits.exceeded();
                        let error = classify_call_error(&error, &context, exceeded);
                        if error.code() != PluginErrorCode::Cancelled {
                            stop = shared.record_fault();
                        }
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(error));
                    }
                    CallOutcome::Cancelled => {
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                    CallOutcome::TimedOut => {
                        drop_store = true;
                        stop = shared.record_fault();
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(timeout_error()));
                    }
                    CallOutcome::Stopped => {
                        stop = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                }
            }
            Command::InvokeNodeAction {
                context,
                action_id,
                input,
                reply,
            } => {
                if matches!(world, WorldInstance::Media(_)) {
                    send_reply(reply, Err(capability_unavailable()));
                    continue;
                }
                let binding = match shared.meta.scope.resolve_node(input.node()) {
                    Ok(binding) => binding,
                    Err(error) => {
                        send_reply(reply, Err(error));
                        continue;
                    }
                };
                if binding.action_id() != Some(action_id.as_str())
                    || binding.media_type() != input.media_type()
                {
                    send_reply(reply, Err(permission_denied()));
                    continue;
                }
                let contribution = shared
                    .meta
                    .manifest
                    .contributions()
                    .node_actions()
                    .iter()
                    .find(|contribution| contribution.id() == action_id);
                let Some(contribution) = contribution else {
                    send_reply(reply, Err(permission_denied()));
                    continue;
                };
                if !contribution.node_types().contains(&input.media_type()) {
                    send_reply(reply, Err(permission_denied()));
                    continue;
                }
                start_call(store, &shared, context.clone());
                let outcome = race_call(
                    &shared,
                    &context,
                    async {
                        match world {
                            WorldInstance::Interactive(guest) => {
                                guest
                                    .invoke_node_action(&mut *store, &action_id, &input)
                                    .await
                            }
                            WorldInstance::Browser(bindings) => {
                                let action_input =
                                    browser_abi::openflow::plugin::types::ActionInput {
                                        node: browser_abi::openflow::plugin::types::NodeLease {
                                            token: input.node().token().to_owned(),
                                        },
                                        media_type: browser_media_type(input.media_type()),
                                    };
                                bindings
                                    .openflow_plugin_guest_node_actions()
                                    .call_invoke(&mut *store, &action_id, &action_input)
                                    .await
                                    .map(|result| result.map_err(browser_failure))
                            }
                            WorldInstance::Media(_) => Ok(Err(GuestFailure {
                                code: PluginErrorCode::CapabilityUnavailable.as_str().to_owned(),
                                detail_key: None,
                            })),
                        }
                    },
                    std::convert::identity,
                )
                .await;
                store.data_mut().call = None;
                match outcome {
                    CallOutcome::Guest(Ok(Ok(()))) => send_reply(reply, Ok(())),
                    CallOutcome::Guest(Ok(Err(failure))) => {
                        send_reply(reply, Err(guest_failure(shared.meta.as_ref(), failure)));
                    }
                    CallOutcome::Guest(Err(error)) => {
                        let exceeded = store.data().limits.exceeded();
                        let error = classify_call_error(&error, &context, exceeded);
                        if error.code() != PluginErrorCode::Cancelled {
                            stop = shared.record_fault();
                        }
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(error));
                    }
                    CallOutcome::Cancelled => {
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                    CallOutcome::TimedOut => {
                        drop_store = true;
                        stop = shared.record_fault();
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(timeout_error()));
                    }
                    CallOutcome::Stopped => {
                        stop = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                }
            }
            Command::NotifyHostEvent {
                context,
                event,
                reply,
            } => {
                start_call(store, &shared, context.clone());
                let outcome = race_call(
                    &shared,
                    &context,
                    async {
                        match world {
                            WorldInstance::Interactive(guest) => {
                                guest.on_host_event(&mut *store, event).await
                            }
                            WorldInstance::Media(guest) => {
                                guest.on_host_event(&mut *store, &event).await
                            }
                            WorldInstance::Browser(bindings) => {
                                let event = browser_host_event(event);
                                bindings
                                    .openflow_plugin_guest_lifecycle()
                                    .call_on_host_event(&mut *store, &event)
                                    .await
                                    .map(|result| result.map_err(browser_failure))
                            }
                        }
                    },
                    std::convert::identity,
                )
                .await;
                store.data_mut().call = None;
                match outcome {
                    CallOutcome::Guest(Ok(Ok(()))) => send_reply(reply, Ok(())),
                    CallOutcome::Guest(Ok(Err(failure))) => {
                        send_reply(reply, Err(guest_failure(shared.meta.as_ref(), failure)));
                    }
                    CallOutcome::Guest(Err(error)) => {
                        let exceeded = store.data().limits.exceeded();
                        let error = classify_call_error(&error, &context, exceeded);
                        if error.code() != PluginErrorCode::Cancelled {
                            stop = shared.record_fault();
                        }
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(error));
                    }
                    CallOutcome::Cancelled => {
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                    CallOutcome::TimedOut => {
                        drop_store = true;
                        stop = shared.record_fault();
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(timeout_error()));
                    }
                    CallOutcome::Stopped => {
                        stop = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                }
            }
            Command::ProviderBind {
                context,
                provider_id,
                binding,
                reply,
            } => {
                let WorldInstance::Media(guest) = world else {
                    send_reply(reply, Err(capability_unavailable()));
                    continue;
                };
                if binding.provider_id() != provider_id.as_str() {
                    send_reply(reply, Err(permission_denied()));
                    continue;
                }
                start_call(store, &shared, context.clone());
                let outcome = race_call(
                    &shared,
                    &context,
                    guest.bind(&mut *store, &provider_id, binding.settings_json()),
                    std::convert::identity,
                )
                .await;
                store.data_mut().call = None;
                match outcome {
                    CallOutcome::Guest(Ok(Ok(catalog))) => {
                        send_reply(reply, Ok(catalog));
                    }
                    CallOutcome::Guest(Ok(Err(failure))) => {
                        send_reply(reply, Err(guest_failure(shared.meta.as_ref(), failure)));
                    }
                    CallOutcome::Guest(Err(error)) => {
                        let exceeded = store.data().limits.exceeded();
                        let error = classify_call_error(&error, &context, exceeded);
                        if error.code() != PluginErrorCode::Cancelled {
                            stop = shared.record_fault();
                        }
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(error));
                    }
                    CallOutcome::Cancelled => {
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                    CallOutcome::TimedOut => {
                        drop_store = true;
                        stop = shared.record_fault();
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(timeout_error()));
                    }
                    CallOutcome::Stopped => {
                        stop = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                }
            }
            Command::ProviderGenerate {
                context,
                request,
                reply,
            } => {
                let WorldInstance::Media(guest) = world else {
                    send_reply(reply, Err(capability_unavailable()));
                    continue;
                };
                let mut reference_error = None;
                for reference in request.references() {
                    let binding =
                        shared
                            .meta
                            .scope
                            .resolve_media(reference.media())
                            .or_else(|_| {
                                shared
                                    .meta
                                    .scope
                                    .resolve_leased_media(reference.media())
                                    .map(|lease| lease.binding().clone())
                            });
                    match binding {
                        Ok(binding) if binding.media_type() == reference.media_type() => {}
                        Ok(_) => {
                            reference_error = Some(permission_denied());
                            break;
                        }
                        Err(error) => {
                            reference_error = Some(error);
                            break;
                        }
                    }
                }
                if let Some(error) = reference_error {
                    send_reply(reply, Err(error));
                    continue;
                }
                start_call(store, &shared, context.clone());
                let outcome = race_call(
                    &shared,
                    &context,
                    guest.generate(&mut *store, &request),
                    std::convert::identity,
                )
                .await;
                store.data_mut().call = None;
                match outcome {
                    CallOutcome::Guest(Ok(Ok(submission))) => {
                        send_reply(
                            reply,
                            resolve_media_submission(submission, &store.data().call_staging),
                        );
                    }
                    CallOutcome::Guest(Ok(Err(failure))) => {
                        send_reply(reply, Err(guest_failure(shared.meta.as_ref(), failure)));
                    }
                    CallOutcome::Guest(Err(error)) => {
                        let exceeded = store.data().limits.exceeded();
                        let error = classify_call_error(&error, &context, exceeded);
                        if error.code() != PluginErrorCode::Cancelled {
                            stop = shared.record_fault();
                        }
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(error));
                    }
                    CallOutcome::Cancelled => {
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                    CallOutcome::TimedOut => {
                        drop_store = true;
                        stop = shared.record_fault();
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(timeout_error()));
                    }
                    CallOutcome::Stopped => {
                        stop = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                }
            }
            Command::ProviderResume {
                context,
                task,
                reply,
            } => {
                let WorldInstance::Media(guest) = world else {
                    send_reply(reply, Err(capability_unavailable()));
                    continue;
                };
                start_call(store, &shared, context.clone());
                let outcome = race_call(
                    &shared,
                    &context,
                    guest.resume(&mut *store, &task),
                    std::convert::identity,
                )
                .await;
                store.data_mut().call = None;
                match outcome {
                    CallOutcome::Guest(Ok(Ok(poll))) => {
                        send_reply(reply, resolve_media_poll(poll, &store.data().call_staging));
                    }
                    CallOutcome::Guest(Ok(Err(failure))) => {
                        send_reply(reply, Err(guest_failure(shared.meta.as_ref(), failure)));
                    }
                    CallOutcome::Guest(Err(error)) => {
                        let exceeded = store.data().limits.exceeded();
                        let error = classify_call_error(&error, &context, exceeded);
                        if error.code() != PluginErrorCode::Cancelled {
                            stop = shared.record_fault();
                        }
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(error));
                    }
                    CallOutcome::Cancelled => {
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                    CallOutcome::TimedOut => {
                        drop_store = true;
                        stop = shared.record_fault();
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(timeout_error()));
                    }
                    CallOutcome::Stopped => {
                        stop = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                }
            }
            Command::ProviderCancel {
                context,
                task,
                reply,
            } => {
                let WorldInstance::Media(guest) = world else {
                    send_reply(reply, Err(capability_unavailable()));
                    continue;
                };
                start_call(store, &shared, context.clone());
                let outcome = race_call(
                    &shared,
                    &context,
                    guest.cancel(&mut *store, &task),
                    std::convert::identity,
                )
                .await;
                store.data_mut().call = None;
                match outcome {
                    CallOutcome::Guest(Ok(Ok(cancel_outcome))) => {
                        send_reply(reply, Ok(cancel_outcome));
                    }
                    CallOutcome::Guest(Ok(Err(failure))) => {
                        send_reply(reply, Err(guest_failure(shared.meta.as_ref(), failure)));
                    }
                    CallOutcome::Guest(Err(error)) => {
                        let exceeded = store.data().limits.exceeded();
                        let error = classify_call_error(&error, &context, exceeded);
                        if error.code() != PluginErrorCode::Cancelled {
                            stop = shared.record_fault();
                        }
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(error));
                    }
                    CallOutcome::Cancelled => {
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                    CallOutcome::TimedOut => {
                        drop_store = true;
                        stop = shared.record_fault();
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(timeout_error()));
                    }
                    CallOutcome::Stopped => {
                        stop = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                }
            }
            Command::ProviderPrice {
                context,
                request,
                reply,
            } => {
                let WorldInstance::Media(guest) = world else {
                    send_reply(reply, Err(capability_unavailable()));
                    continue;
                };
                start_call(store, &shared, context.clone());
                let outcome = race_call(
                    &shared,
                    &context,
                    guest.price(&mut *store, &request),
                    std::convert::identity,
                )
                .await;
                store.data_mut().call = None;
                match outcome {
                    CallOutcome::Guest(Ok(Ok(price))) => send_reply(reply, Ok(price)),
                    CallOutcome::Guest(Ok(Err(failure))) => {
                        send_reply(reply, Err(guest_failure(shared.meta.as_ref(), failure)));
                    }
                    CallOutcome::Guest(Err(error)) => {
                        let exceeded = store.data().limits.exceeded();
                        let error = classify_call_error(&error, &context, exceeded);
                        if error.code() != PluginErrorCode::Cancelled {
                            stop = shared.record_fault();
                        }
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(error));
                    }
                    CallOutcome::Cancelled => {
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                    CallOutcome::TimedOut => {
                        drop_store = true;
                        stop = shared.record_fault();
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(timeout_error()));
                    }
                    CallOutcome::Stopped => {
                        stop = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                }
            }
            Command::ProviderBalance { context, reply } => {
                let WorldInstance::Media(guest) = world else {
                    send_reply(reply, Err(capability_unavailable()));
                    continue;
                };
                start_call(store, &shared, context.clone());
                let outcome = race_call(
                    &shared,
                    &context,
                    guest.balance(&mut *store),
                    std::convert::identity,
                )
                .await;
                store.data_mut().call = None;
                match outcome {
                    CallOutcome::Guest(Ok(Ok(balance))) => send_reply(reply, Ok(balance)),
                    CallOutcome::Guest(Ok(Err(failure))) => {
                        send_reply(reply, Err(guest_failure(shared.meta.as_ref(), failure)));
                    }
                    CallOutcome::Guest(Err(error)) => {
                        let exceeded = store.data().limits.exceeded();
                        let error = classify_call_error(&error, &context, exceeded);
                        if error.code() != PluginErrorCode::Cancelled {
                            stop = shared.record_fault();
                        }
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(error));
                    }
                    CallOutcome::Cancelled => {
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                    CallOutcome::TimedOut => {
                        drop_store = true;
                        stop = shared.record_fault();
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(timeout_error()));
                    }
                    CallOutcome::Stopped => {
                        stop = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                }
            }
            Command::AssistantPromptSections {
                context,
                request,
                reply,
            } => {
                let WorldInstance::Interactive(guest) = world else {
                    send_reply(reply, Err(capability_unavailable()));
                    continue;
                };
                start_call(store, &shared, context.clone());
                let outcome = race_call(
                    &shared,
                    &context,
                    guest.prompt_sections(&mut *store, &request),
                    std::convert::identity,
                )
                .await;
                store.data_mut().call = None;
                match outcome {
                    CallOutcome::Guest(Ok(Ok(sections))) => {
                        match validate_prompt_sections(sections) {
                            Ok(sections) => send_reply(reply, Ok(sections)),
                            Err(error) => send_reply(reply, Err(error)),
                        }
                    }
                    CallOutcome::Guest(Ok(Err(failure))) => {
                        send_reply(reply, Err(guest_failure(shared.meta.as_ref(), failure)));
                    }
                    CallOutcome::Guest(Err(error)) => {
                        let exceeded = store.data().limits.exceeded();
                        let error = classify_call_error(&error, &context, exceeded);
                        if error.code() != PluginErrorCode::Cancelled {
                            stop = shared.record_fault();
                        }
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(error));
                    }
                    CallOutcome::Cancelled => {
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                    CallOutcome::TimedOut => {
                        drop_store = true;
                        stop = shared.record_fault();
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(timeout_error()));
                    }
                    CallOutcome::Stopped => {
                        stop = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                }
            }
            Command::AssistantBeforeTurn {
                context,
                input,
                reply,
            } => {
                let WorldInstance::Interactive(guest) = world else {
                    send_reply(reply, Err(capability_unavailable()));
                    continue;
                };
                start_call(store, &shared, context.clone());
                let outcome = race_call(
                    &shared,
                    &context,
                    guest.before_turn(&mut *store, &input),
                    std::convert::identity,
                )
                .await;
                store.data_mut().call = None;
                match outcome {
                    CallOutcome::Guest(Ok(Ok(decision))) => {
                        match validate_turn_decision(decision) {
                            Ok(decision) => send_reply(reply, Ok(decision)),
                            Err(error) => send_reply(reply, Err(error)),
                        }
                    }
                    CallOutcome::Guest(Ok(Err(failure))) => {
                        send_reply(reply, Err(guest_failure(shared.meta.as_ref(), failure)));
                    }
                    CallOutcome::Guest(Err(error)) => {
                        let exceeded = store.data().limits.exceeded();
                        let error = classify_call_error(&error, &context, exceeded);
                        if error.code() != PluginErrorCode::Cancelled {
                            stop = shared.record_fault();
                        }
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(error));
                    }
                    CallOutcome::Cancelled => {
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                    CallOutcome::TimedOut => {
                        drop_store = true;
                        stop = shared.record_fault();
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(timeout_error()));
                    }
                    CallOutcome::Stopped => {
                        stop = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                }
            }
            Command::AssistantAfterReply {
                context,
                reply: assistant_reply,
                result,
            } => {
                let WorldInstance::Interactive(guest) = world else {
                    send_reply(result, Err(capability_unavailable()));
                    continue;
                };
                start_call(store, &shared, context.clone());
                let outcome = race_call(
                    &shared,
                    &context,
                    guest.after_assistant(&mut *store, &assistant_reply),
                    std::convert::identity,
                )
                .await;
                store.data_mut().call = None;
                match outcome {
                    CallOutcome::Guest(Ok(Ok(decision))) => {
                        match validate_reply_decision(decision) {
                            Ok(decision) => send_reply(result, Ok(decision)),
                            Err(error) => send_reply(result, Err(error)),
                        }
                    }
                    CallOutcome::Guest(Ok(Err(failure))) => {
                        send_reply(result, Err(guest_failure(shared.meta.as_ref(), failure)));
                    }
                    CallOutcome::Guest(Err(error)) => {
                        let exceeded = store.data().limits.exceeded();
                        let error = classify_call_error(&error, &context, exceeded);
                        if error.code() != PluginErrorCode::Cancelled {
                            stop = shared.record_fault();
                        }
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(result, Err(error));
                    }
                    CallOutcome::Cancelled => {
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(result, Err(cancelled_error()));
                    }
                    CallOutcome::TimedOut => {
                        drop_store = true;
                        stop = shared.record_fault();
                        drain_queue(&mut receiver);
                        send_reply(result, Err(timeout_error()));
                    }
                    CallOutcome::Stopped => {
                        stop = true;
                        drain_queue(&mut receiver);
                        send_reply(result, Err(cancelled_error()));
                    }
                }
            }
            Command::AssistantTool {
                context,
                name,
                arguments_json,
                reply,
            } => {
                let WorldInstance::Interactive(guest) = world else {
                    send_reply(reply, Err(capability_unavailable()));
                    continue;
                };
                start_call(store, &shared, context.clone());
                let outcome = race_call(
                    &shared,
                    &context,
                    guest.invoke_tool(&mut *store, &name, &arguments_json),
                    std::convert::identity,
                )
                .await;
                store.data_mut().call = None;
                match outcome {
                    CallOutcome::Guest(Ok(Ok(output))) => {
                        send_reply(reply, Ok(truncate_tool_output(output)));
                    }
                    CallOutcome::Guest(Ok(Err(failure))) => {
                        send_reply(reply, Err(guest_failure(shared.meta.as_ref(), failure)));
                    }
                    CallOutcome::Guest(Err(error)) => {
                        let exceeded = store.data().limits.exceeded();
                        let error = classify_call_error(&error, &context, exceeded);
                        if error.code() != PluginErrorCode::Cancelled {
                            stop = shared.record_fault();
                        }
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(error));
                    }
                    CallOutcome::Cancelled => {
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                    CallOutcome::TimedOut => {
                        drop_store = true;
                        stop = shared.record_fault();
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(timeout_error()));
                    }
                    CallOutcome::Stopped => {
                        stop = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                }
            }
            Command::AssistantCommand {
                context,
                name,
                args,
                session_id,
                reply,
            } => {
                let WorldInstance::Interactive(guest) = world else {
                    send_reply(reply, Err(capability_unavailable()));
                    continue;
                };
                start_call(store, &shared, context.clone());
                let outcome = race_call(
                    &shared,
                    &context,
                    guest.run_command(&mut *store, &name, &args, &session_id),
                    std::convert::identity,
                )
                .await;
                store.data_mut().call = None;
                match outcome {
                    CallOutcome::Guest(Ok(Ok(result))) => match validate_command_result(result) {
                        Ok(result) => send_reply(reply, Ok(result)),
                        Err(error) => send_reply(reply, Err(error)),
                    },
                    CallOutcome::Guest(Ok(Err(failure))) => {
                        send_reply(reply, Err(guest_failure(shared.meta.as_ref(), failure)));
                    }
                    CallOutcome::Guest(Err(error)) => {
                        let exceeded = store.data().limits.exceeded();
                        let error = classify_call_error(&error, &context, exceeded);
                        if error.code() != PluginErrorCode::Cancelled {
                            stop = shared.record_fault();
                        }
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(error));
                    }
                    CallOutcome::Cancelled => {
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                    CallOutcome::TimedOut => {
                        drop_store = true;
                        stop = shared.record_fault();
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(timeout_error()));
                    }
                    CallOutcome::Stopped => {
                        stop = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                }
            }
            Command::AssistantPromptLayout {
                context,
                request,
                reply,
            } => {
                let WorldInstance::Interactive(guest) = world else {
                    send_reply(reply, Err(capability_unavailable()));
                    continue;
                };
                start_call(store, &shared, context.clone());
                let outcome = race_call(
                    &shared,
                    &context,
                    guest.prompt_layout(&mut *store, &request),
                    std::convert::identity,
                )
                .await;
                store.data_mut().call = None;
                match outcome {
                    CallOutcome::Guest(Ok(Ok(result))) => send_reply(reply, Ok(result)),
                    CallOutcome::Guest(Ok(Err(failure))) => {
                        send_reply(reply, Err(guest_failure(shared.meta.as_ref(), failure)));
                    }
                    CallOutcome::Guest(Err(error)) => {
                        let exceeded = store.data().limits.exceeded();
                        let error = classify_call_error(&error, &context, exceeded);
                        if error.code() != PluginErrorCode::Cancelled {
                            stop = shared.record_fault();
                        }
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(error));
                    }
                    CallOutcome::Cancelled => {
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                    CallOutcome::TimedOut => {
                        drop_store = true;
                        stop = shared.record_fault();
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(timeout_error()));
                    }
                    CallOutcome::Stopped => {
                        stop = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                }
            }
            Command::AssistantBeforeModelRequest {
                context,
                request,
                reply,
            } => {
                let WorldInstance::Interactive(guest) = world else {
                    send_reply(reply, Err(capability_unavailable()));
                    continue;
                };
                start_call(store, &shared, context.clone());
                let outcome = race_call(
                    &shared,
                    &context,
                    guest.before_model_request(&mut *store, &request),
                    std::convert::identity,
                )
                .await;
                store.data_mut().call = None;
                match outcome {
                    CallOutcome::Guest(Ok(Ok(result))) => send_reply(reply, Ok(result)),
                    CallOutcome::Guest(Ok(Err(failure))) => {
                        send_reply(reply, Err(guest_failure(shared.meta.as_ref(), failure)));
                    }
                    CallOutcome::Guest(Err(error)) => {
                        let exceeded = store.data().limits.exceeded();
                        let error = classify_call_error(&error, &context, exceeded);
                        if error.code() != PluginErrorCode::Cancelled {
                            stop = shared.record_fault();
                        }
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(error));
                    }
                    CallOutcome::Cancelled => {
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                    CallOutcome::TimedOut => {
                        drop_store = true;
                        stop = shared.record_fault();
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(timeout_error()));
                    }
                    CallOutcome::Stopped => {
                        stop = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                }
            }
            Command::AssistantStreamGate {
                context,
                event,
                reply,
            } => {
                let WorldInstance::Interactive(guest) = world else {
                    send_reply(reply, Err(capability_unavailable()));
                    continue;
                };
                start_call(store, &shared, context.clone());
                let outcome = race_call(
                    &shared,
                    &context,
                    guest.stream_gate(&mut *store, &event),
                    std::convert::identity,
                )
                .await;
                store.data_mut().call = None;
                match outcome {
                    CallOutcome::Guest(Ok(Ok(decision))) => send_reply(reply, Ok(decision)),
                    CallOutcome::Guest(Ok(Err(failure))) => {
                        send_reply(reply, Err(guest_failure(shared.meta.as_ref(), failure)));
                    }
                    CallOutcome::Guest(Err(error)) => {
                        let exceeded = store.data().limits.exceeded();
                        let error = classify_call_error(&error, &context, exceeded);
                        if error.code() != PluginErrorCode::Cancelled {
                            stop = shared.record_fault();
                        }
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(error));
                    }
                    CallOutcome::Cancelled => {
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                    CallOutcome::TimedOut => {
                        drop_store = true;
                        stop = shared.record_fault();
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(timeout_error()));
                    }
                    CallOutcome::Stopped => {
                        stop = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                }
            }
            Command::AssistantAfterToolResult {
                context,
                value,
                reply,
            } => {
                let WorldInstance::Interactive(guest) = world else {
                    send_reply(reply, Err(capability_unavailable()));
                    continue;
                };
                start_call(store, &shared, context.clone());
                let outcome = race_call(
                    &shared,
                    &context,
                    guest.after_tool_result(&mut *store, &value),
                    std::convert::identity,
                )
                .await;
                store.data_mut().call = None;
                match outcome {
                    CallOutcome::Guest(Ok(Ok(decision))) => send_reply(reply, Ok(decision)),
                    CallOutcome::Guest(Ok(Err(failure))) => {
                        send_reply(reply, Err(guest_failure(shared.meta.as_ref(), failure)));
                    }
                    CallOutcome::Guest(Err(error)) => {
                        let exceeded = store.data().limits.exceeded();
                        let error = classify_call_error(&error, &context, exceeded);
                        if error.code() != PluginErrorCode::Cancelled {
                            stop = shared.record_fault();
                        }
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(error));
                    }
                    CallOutcome::Cancelled => {
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                    CallOutcome::TimedOut => {
                        drop_store = true;
                        stop = shared.record_fault();
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(timeout_error()));
                    }
                    CallOutcome::Stopped => {
                        stop = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                }
            }
            Command::AssistantRenderSurface {
                context,
                request,
                reply,
            } => {
                let WorldInstance::Interactive(guest) = world else {
                    send_reply(reply, Err(capability_unavailable()));
                    continue;
                };
                start_call(store, &shared, context.clone());
                let outcome = race_call(
                    &shared,
                    &context,
                    guest.render_assistant_surface(&mut *store, &request),
                    std::convert::identity,
                )
                .await;
                store.data_mut().call = None;
                match outcome {
                    CallOutcome::Guest(Ok(Ok(result))) => send_reply(reply, Ok(result)),
                    CallOutcome::Guest(Ok(Err(failure))) => {
                        send_reply(reply, Err(guest_failure(shared.meta.as_ref(), failure)));
                    }
                    CallOutcome::Guest(Err(error)) => {
                        let exceeded = store.data().limits.exceeded();
                        let error = classify_call_error(&error, &context, exceeded);
                        if error.code() != PluginErrorCode::Cancelled {
                            stop = shared.record_fault();
                        }
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(error));
                    }
                    CallOutcome::Cancelled => {
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                    CallOutcome::TimedOut => {
                        drop_store = true;
                        stop = shared.record_fault();
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(timeout_error()));
                    }
                    CallOutcome::Stopped => {
                        stop = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                }
            }
            Command::AssistantSurfaceEvent {
                context,
                surface_id,
                event_json,
                reply,
            } => {
                let WorldInstance::Interactive(guest) = world else {
                    send_reply(reply, Err(capability_unavailable()));
                    continue;
                };
                start_call(store, &shared, context.clone());
                let outcome = race_call(
                    &shared,
                    &context,
                    guest.on_assistant_surface_event(&mut *store, &surface_id, &event_json),
                    std::convert::identity,
                )
                .await;
                store.data_mut().call = None;
                match outcome {
                    CallOutcome::Guest(Ok(Ok(result))) => send_reply(reply, Ok(result)),
                    CallOutcome::Guest(Ok(Err(failure))) => {
                        send_reply(reply, Err(guest_failure(shared.meta.as_ref(), failure)));
                    }
                    CallOutcome::Guest(Err(error)) => {
                        let exceeded = store.data().limits.exceeded();
                        let error = classify_call_error(&error, &context, exceeded);
                        if error.code() != PluginErrorCode::Cancelled {
                            stop = shared.record_fault();
                        }
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(error));
                    }
                    CallOutcome::Cancelled => {
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                    CallOutcome::TimedOut => {
                        drop_store = true;
                        stop = shared.record_fault();
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(timeout_error()));
                    }
                    CallOutcome::Stopped => {
                        stop = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                }
            }
        }
        if drop_store {
            active = None;
            store_permit = None;
            last_tree = None;
        }
        if stop {
            break 'actor;
        }
    }
    if shared.meta.role == PluginInstanceRole::Main {
        release_hooks(shared.as_ref()).await;
        release_runtimes(shared.as_ref()).await;
    }
    drop(store_permit);
}

async fn shutdown_actor(
    store: &mut Store<StoreData>,
    world: &WorldInstance,
    shared: &Arc<HandleShared>,
) {
    if matches!(
        shared.meta.role,
        PluginInstanceRole::Hook | PluginInstanceRole::Runtime
    ) {
        shared.mark_disabled();
        return;
    }
    let call = CallContext::new(
        shared.meta.manifest.id().clone(),
        shared.meta.digest.clone(),
        shared.meta.generation,
        CallPurpose::Deactivate,
        Instant::now() + shared.deactivation_timeout,
        CancellationToken::new(),
    );
    store.data_mut().begin_call(call.clone());
    reset_fuel(store, shared.max_call_fuel);
    store.set_epoch_deadline(1);
    let result = match world {
        WorldInstance::Interactive(guest) => {
            tokio::time::timeout(shared.deactivation_timeout, guest.deactivate(&mut *store)).await
        }
        WorldInstance::Media(guest) => {
            tokio::time::timeout(shared.deactivation_timeout, guest.deactivate(&mut *store)).await
        }
        WorldInstance::Browser(bindings) => {
            tokio::time::timeout(
                shared.deactivation_timeout,
                bindings
                    .openflow_plugin_guest_lifecycle()
                    .call_deactivate(&mut *store),
            )
            .await
        }
    };
    store.data_mut().call = None;
    if result.is_err() {
        logging::warn!(
            plugin_id = %shared.meta.manifest.id(),
            generation = shared.meta.generation.get(),
            "plugins.deactivation_budget_exceeded"
        );
    }
    shared.mark_disabled();
}

async fn race_call<T, E, F>(
    shared: &HandleShared,
    call: &CallContext,
    future: F,
    map_failure: impl FnOnce(E) -> GuestFailure,
) -> CallOutcome<T>
where
    F: Future<Output = wasmtime::Result<Result<T, E>>>,
{
    let deadline = call.deadline_handle();
    tokio::select! {
        biased;
        () = shared.cancel.cancelled() => CallOutcome::Stopped,
        () = call.cancellation().cancelled() => CallOutcome::Cancelled,
        () = wait_for_deadline(deadline) => CallOutcome::TimedOut,
        result = future => CallOutcome::Guest(result.map(|result| result.map_err(map_failure))),
    }
}

fn start_call(store: &mut Store<StoreData>, shared: &HandleShared, context: CallContext) {
    reset_fuel(store, shared.max_call_fuel);
    store.data_mut().begin_call(context);
    store.set_epoch_deadline(1);
}

fn reset_fuel(store: &mut Store<StoreData>, fuel: u64) {
    if store.set_fuel(fuel).is_err() {
        logging::warn!(
            error.code = "plugins.fuel_reset_failed",
            "plugins.fuel_reset_failed"
        );
    }
}

fn drain_queue(receiver: &mut mpsc::Receiver<Command>) {
    while let Ok(command) = receiver.try_recv() {
        command.reject(cancelled_error());
    }
}

fn send_reply<T>(reply: oneshot::Sender<Result<T, PluginError>>, result: Result<T, PluginError>) {
    if reply.send(result).is_err() {
        logging::debug!("plugin call reply receiver dropped");
    }
}

fn staging_fits(existing: &HashMap<String, StagingFile>, bytes: u64) -> bool {
    if existing.len() >= MAX_CALL_STAGING_FILES {
        return false;
    }
    let total = existing
        .values()
        .fold(0_u64, |total, file| total.saturating_add(file.bytes()));
    total.saturating_add(bytes) <= MAX_CALL_STAGING_BYTES
}

struct StoreData {
    meta: Arc<PluginMeta>,
    call: Option<CallContext>,
    call_staging: HashMap<String, StagingFile>,
    limits: MemoryLimiter,
}

impl StoreData {
    fn limiter(&mut self) -> &mut dyn ResourceLimiter {
        &mut self.limits
    }

    fn begin_call(&mut self, context: CallContext) {
        self.limits.exceeded.store(false, Ordering::Relaxed);
        self.call_staging.clear();
        self.call = Some(context);
    }

    fn insert_staging(&mut self, staging: StagingFile) -> Result<(), PluginError> {
        if !staging_fits(&self.call_staging, staging.bytes()) {
            return Err(PluginError::new(PluginErrorCode::ResourceLimit));
        }
        self.call_staging
            .insert(staging.token().to_owned(), staging);
        Ok(())
    }

    fn require_call(&self) -> wasmtime::Result<CallContext> {
        self.call
            .clone()
            .ok_or_else(|| wasmtime::Error::msg("host call outside guest invocation"))
    }

    fn require_browser_call(&self) -> wasmtime::Result<Result<CallContext, PluginError>> {
        let call = self.require_call()?;
        if !matches!(
            call.purpose(),
            CallPurpose::NodeAction
                | CallPurpose::HostEvent
                | CallPurpose::RenderSettings
                | CallPurpose::SettingsEvent
        ) {
            return Ok(Err(permission_denied()));
        }
        Ok(Ok(call))
    }

    fn require_browser_write_call(&self) -> wasmtime::Result<Result<CallContext, PluginError>> {
        let call = self.require_call()?;
        if !matches!(
            call.purpose(),
            CallPurpose::NodeAction | CallPurpose::HostEvent
        ) {
            return Ok(Err(permission_denied()));
        }
        Ok(Ok(call))
    }

    async fn host_get_config(&mut self) -> wasmtime::Result<Result<ConfigSnapshot, PluginError>> {
        let call = self.require_call()?;
        let services = self.meta.services.clone();
        Ok(services.get_config(&call).await)
    }

    async fn host_set_config(
        &mut self,
        expected_revision: String,
        json: String,
    ) -> wasmtime::Result<Result<ConfigSnapshot, PluginError>> {
        let call = self.require_call()?;
        if self.meta.role != PluginInstanceRole::Main
            || matches!(
                call.purpose(),
                CallPurpose::Activate
                    | CallPurpose::ProviderBind
                    | CallPurpose::AssistantPrompt
                    | CallPurpose::AssistantBeforeTurn
                    | CallPurpose::AssistantAfterReply
                    | CallPurpose::AssistantHook
                    | CallPurpose::AssistantPromptLayout
                    | CallPurpose::AssistantRuntime
            )
        {
            return Ok(Err(permission_denied()));
        }
        let services = self.meta.services.clone();
        Ok(services.set_config(&call, expected_revision, json).await)
    }

    async fn host_assistant_sections_changed(
        &mut self,
    ) -> wasmtime::Result<Result<(), PluginError>> {
        let call = self.require_call()?;
        let services = self.meta.services.clone();
        Ok(services.assistant_sections_changed(&call).await)
    }

    async fn host_assistant_contribution_states(
        &mut self,
    ) -> wasmtime::Result<Result<Vec<ContributionState>, PluginError>> {
        let call = self.require_call()?;
        let services = self.meta.services.clone();
        Ok(services.assistant_contribution_states(&call).await)
    }

    async fn host_assistant_set_contributions(
        &mut self,
        kinds: Vec<AssistantContribution>,
        enabled: bool,
    ) -> wasmtime::Result<Result<Vec<ContributionState>, PluginError>> {
        let call = self.require_call()?;
        if self.meta.role != PluginInstanceRole::Main
            || !matches!(
                call.purpose(),
                CallPurpose::SettingsEvent | CallPurpose::AssistantCommand
            )
        {
            return Ok(Err(permission_denied()));
        }
        let services = self.meta.services.clone();
        Ok(services.assistant_set_contributions(&call, kinds, enabled).await)
    }

    fn resolve_node_lease(
        &self,
        node: &NodeLease,
        expire_lease: bool,
    ) -> Result<NodeBinding, PluginError> {
        self.meta.scope.resolve_node(node).map_err(|error| {
            if expire_lease && error.code() == PluginErrorCode::StaleHandle {
                lease_expired()
            } else {
                error
            }
        })
    }

    async fn host_read_input(
        &mut self,
        node: NodeLease,
        expire_lease: bool,
    ) -> wasmtime::Result<Result<GuestNodeInput, PluginError>> {
        let call = self.require_call()?;
        if self.meta.role != PluginInstanceRole::Main
            || call.purpose() != CallPurpose::NodeAction
        {
            return Ok(Err(permission_denied()));
        }
        let binding = match self.resolve_node_lease(&node, expire_lease) {
            Ok(binding) => binding,
            Err(error) => return Ok(Err(error)),
        };
        if !self
            .meta
            .scope
            .grants()
            .allows_node_read(binding.media_type())
        {
            return Ok(Err(permission_denied()));
        }
        let services = self.meta.services.clone();
        let input = match services.read_node_input(&call, &binding).await {
            Ok(input) => input,
            Err(error) => return Ok(Err(error)),
        };
        let mut references = Vec::with_capacity(input.references().len());
        for reference in input.references() {
            match self.meta.scope.issue_media(reference.media().clone()) {
                Ok(handle) => references.push(GuestReference {
                    role: reference.role().to_owned(),
                    token: handle.token().to_owned(),
                    media_type: reference.media_type(),
                }),
                Err(error) => return Ok(Err(error)),
            }
        }
        Ok(Ok(GuestNodeInput {
            prompt: input.prompt().to_owned(),
            references,
        }))
    }

    async fn host_set_status(
        &mut self,
        node: NodeLease,
        label_key: String,
        cancellable: bool,
        expire_lease: bool,
    ) -> wasmtime::Result<Result<(), PluginError>> {
        let call = self.require_call()?;
        if self.meta.role != PluginInstanceRole::Main
            || call.purpose() != CallPurpose::NodeAction
        {
            return Ok(Err(permission_denied()));
        }
        let binding = match self.resolve_node_lease(&node, expire_lease) {
            Ok(binding) => binding,
            Err(error) => return Ok(Err(error)),
        };
        if !self.status_allowed(&binding) {
            return Ok(Err(permission_denied()));
        }
        if self.meta.localization.translate("en", &label_key).is_none() {
            return Ok(Err(permission_denied()));
        }
        let services = self.meta.services.clone();
        Ok(services
            .set_node_status(&call, &binding, label_key, cancellable)
            .await)
    }

    async fn host_clear_status(
        &mut self,
        node: NodeLease,
        expire_lease: bool,
    ) -> wasmtime::Result<Result<(), PluginError>> {
        let call = self.require_call()?;
        if self.meta.role != PluginInstanceRole::Main
            || call.purpose() != CallPurpose::NodeAction
        {
            return Ok(Err(permission_denied()));
        }
        let binding = match self.resolve_node_lease(&node, expire_lease) {
            Ok(binding) => binding,
            Err(error) => return Ok(Err(error)),
        };
        if !self.status_allowed(&binding) {
            return Ok(Err(permission_denied()));
        }
        let services = self.meta.services.clone();
        Ok(services.clear_node_status(&call, &binding).await)
    }

    async fn host_read_prompt_source(
        &mut self,
        node: NodeLease,
    ) -> wasmtime::Result<Result<PromptSource, PluginError>> {
        let call = self.require_call()?;
        if self.meta.role != PluginInstanceRole::Main
            || call.purpose() != CallPurpose::NodeAction
        {
            return Ok(Err(permission_denied()));
        }
        let binding = match self.resolve_node_lease(&node, true) {
            Ok(binding) => binding,
            Err(error) => return Ok(Err(error)),
        };
        if !self
            .meta
            .scope
            .grants()
            .allows_node_read(binding.media_type())
        {
            return Ok(Err(permission_denied()));
        }
        let services = self.meta.services.clone();
        Ok(services.read_node_prompt_source(&call, &binding).await)
    }

    async fn host_write_prompt(
        &mut self,
        node: NodeLease,
        expected_revision: String,
        prompt: String,
    ) -> wasmtime::Result<Result<String, PluginError>> {
        let call = self.require_call()?;
        if self.meta.role != PluginInstanceRole::Main
            || call.purpose() != CallPurpose::NodeAction
        {
            return Ok(Err(permission_denied()));
        }
        let binding = match self.resolve_node_lease(&node, true) {
            Ok(binding) => binding,
            Err(error) => return Ok(Err(error)),
        };
        if !self
            .meta
            .scope
            .grants()
            .allows_node_write(binding.media_type())
        {
            return Ok(Err(permission_denied()));
        }
        let services = self.meta.services.clone();
        Ok(services
            .write_node_prompt(&call, &binding, expected_revision, prompt)
            .await)
    }

    async fn host_kv_get(
        &mut self,
        key: String,
    ) -> wasmtime::Result<Result<Option<String>, PluginError>> {
        let call = self.require_call()?;
        if !self.meta.scope.grants().storage() {
            return Ok(Err(permission_denied()));
        }
        let services = self.meta.services.clone();
        Ok(services.kv_get(&call, key).await)
    }

    async fn host_kv_set(
        &mut self,
        key: String,
        value: String,
    ) -> wasmtime::Result<Result<(), PluginError>> {
        let call = self.require_call()?;
        if !self.meta.scope.grants().storage() {
            return Ok(Err(permission_denied()));
        }
        let services = self.meta.services.clone();
        Ok(services.kv_set(&call, key, value).await)
    }

    async fn host_kv_delete(&mut self, key: String) -> wasmtime::Result<Result<(), PluginError>> {
        let call = self.require_call()?;
        if !self.meta.scope.grants().storage() {
            return Ok(Err(permission_denied()));
        }
        let services = self.meta.services.clone();
        Ok(services.kv_delete(&call, key).await)
    }

    async fn host_kv_list(
        &mut self,
        prefix: String,
    ) -> wasmtime::Result<Result<Vec<String>, PluginError>> {
        let call = self.require_call()?;
        if !self.meta.scope.grants().storage() {
            return Ok(Err(permission_denied()));
        }
        let services = self.meta.services.clone();
        Ok(services.kv_list(&call, prefix).await)
    }

    async fn host_http_send(
        &mut self,
        request: PluginHttpRequest,
    ) -> wasmtime::Result<Result<PluginHttpResponse, PluginError>> {
        let call = self.require_call()?;
        if matches!(
            call.purpose(),
            CallPurpose::Activate | CallPurpose::ProviderBind
        ) {
            return Ok(Err(permission_denied()));
        }
        let services = self.meta.services.clone();
        Ok(services.http_send(&call, request).await)
    }

    async fn host_http_send_staged(
        &mut self,
        request: PluginHttpRequest,
    ) -> wasmtime::Result<Result<PluginStagedResponse, PluginError>> {
        let call = self.require_call()?;
        if matches!(
            call.purpose(),
            CallPurpose::Activate | CallPurpose::ProviderBind
        ) {
            return Ok(Err(permission_denied()));
        }
        if !staging_fits(&self.call_staging, 0) {
            return Ok(Err(resource_limit()));
        }
        call.extend_for_staged_download();
        let services = self.meta.services.clone();
        let response = match services.http_send_staged(&call, request).await {
            Ok(response) => response,
            Err(error) => return Ok(Err(error)),
        };
        if let Err(error) = self.insert_staging(response.staging().clone()) {
            return Ok(Err(error));
        }
        Ok(Ok(response))
    }

    async fn host_stage_media(
        &mut self,
        media_type: PluginMediaType,
        mime_type: String,
        bytes: Vec<u8>,
    ) -> wasmtime::Result<Result<StagingFile, PluginError>> {
        let call = self.require_call()?;
        if !matches!(
            call.purpose(),
            CallPurpose::ProviderGenerate | CallPurpose::ProviderResume
        ) {
            return Ok(Err(permission_denied()));
        }
        if !staging_fits(&self.call_staging, bytes.len() as u64) {
            return Ok(Err(resource_limit()));
        }
        let services = self.meta.services.clone();
        let staging = match services
            .stage_media(&call, media_type, mime_type, bytes)
            .await
        {
            Ok(staging) => staging,
            Err(error) => return Ok(Err(error)),
        };
        if let Err(error) = self.insert_staging(staging.clone()) {
            return Ok(Err(error));
        }
        Ok(Ok(staging))
    }

    async fn host_convert_audio(
        &mut self,
        bytes: Vec<u8>,
        format: PluginAudioFormat,
        sample_rate: Option<u32>,
        bitrate_kbps: Option<u16>,
    ) -> wasmtime::Result<Result<Vec<u8>, PluginError>> {
        let call = self.require_call()?;
        if !matches!(
            call.purpose(),
            CallPurpose::ProviderGenerate | CallPurpose::ProviderResume
        ) {
            return Ok(Err(permission_denied()));
        }
        if bytes.is_empty() || bytes.len() as u64 > MAX_AUDIO_CONVERSION_BYTES {
            return Ok(Err(resource_limit()));
        }
        if sample_rate.is_some_and(|rate| !(8_000..=48_000).contains(&rate))
            || bitrate_kbps.is_some_and(|rate| !matches!(rate, 64 | 96 | 128 | 192))
        {
            return Ok(Err(permission_denied()));
        }
        let services = self.meta.services.clone();
        Ok(services
            .convert_audio(&call, bytes, format, sample_rate, bitrate_kbps)
            .await)
    }

    fn leased_media_for_call(&self, token: &str) -> Result<MediaLease, PluginError> {
        let call = self.call.as_ref().ok_or_else(permission_denied)?;
        if !matches!(
            call.purpose(),
            CallPurpose::ProviderGenerate | CallPurpose::ProviderResume
        ) {
            return Err(permission_denied());
        }
        self.meta
            .scope
            .resolve_leased_media(&MediaHandle::new(token))
            .map_err(|_| permission_denied())
    }

    async fn host_browser_open_tab(
        &mut self,
        url: String,
    ) -> wasmtime::Result<Result<TabLease, PluginError>> {
        let call = match self.require_browser_call()? {
            Ok(call) => call,
            Err(error) => return Ok(Err(error)),
        };
        let services = self.meta.services.clone();
        let binding = match services.browser_open_tab(&call, url).await {
            Ok(binding) => binding,
            Err(error) => return Ok(Err(error)),
        };
        match self.meta.scope.issue_tab(binding.clone()) {
            Ok(lease) => Ok(Ok(lease)),
            Err(error) => {
                if services.browser_close_tab(&call, &binding).await.is_err() {
                    logging::debug!("failed to close an untracked browser tab");
                }
                Ok(Err(error))
            }
        }
    }

    async fn host_browser_close_tab(
        &mut self,
        tab: TabLease,
    ) -> wasmtime::Result<Result<(), PluginError>> {
        let call = match self.require_browser_call()? {
            Ok(call) => call,
            Err(error) => return Ok(Err(error)),
        };
        let binding = match self.meta.scope.resolve_tab(&tab) {
            Ok(binding) => binding,
            Err(error) => return Ok(Err(error)),
        };
        let services = self.meta.services.clone();
        let result = services.browser_close_tab(&call, &binding).await;
        if result.is_ok() {
            self.meta.scope.revoke_tab(&tab);
        }
        Ok(result)
    }

    async fn host_browser_query_state(
        &mut self,
        tab: TabLease,
    ) -> wasmtime::Result<Result<BrowserPageState, PluginError>> {
        let call = match self.require_browser_call()? {
            Ok(call) => call,
            Err(error) => return Ok(Err(error)),
        };
        let binding = match self.meta.scope.resolve_tab(&tab) {
            Ok(binding) => binding,
            Err(error) => return Ok(Err(error)),
        };
        let services = self.meta.services.clone();
        Ok(services.browser_query_state(&call, &binding).await)
    }

    async fn host_browser_element_present(
        &mut self,
        tab: TabLease,
        selector: String,
    ) -> wasmtime::Result<Result<bool, PluginError>> {
        let call = match self.require_browser_call()? {
            Ok(call) => call,
            Err(error) => return Ok(Err(error)),
        };
        let binding = match self.meta.scope.resolve_tab(&tab) {
            Ok(binding) => binding,
            Err(error) => return Ok(Err(error)),
        };
        let services = self.meta.services.clone();
        Ok(services
            .browser_element_present(&call, &binding, selector)
            .await)
    }

    async fn host_browser_fill_text(
        &mut self,
        tab: TabLease,
        selector: String,
        value: String,
    ) -> wasmtime::Result<Result<(), PluginError>> {
        let call = match self.require_browser_write_call()? {
            Ok(call) => call,
            Err(error) => return Ok(Err(error)),
        };
        let binding = match self.meta.scope.resolve_tab(&tab) {
            Ok(binding) => binding,
            Err(error) => return Ok(Err(error)),
        };
        let services = self.meta.services.clone();
        Ok(services
            .browser_fill_text(&call, &binding, selector, value)
            .await)
    }

    async fn host_browser_attach_files(
        &mut self,
        tab: TabLease,
        selector: String,
        files: Vec<MediaHandle>,
    ) -> wasmtime::Result<Result<(), PluginError>> {
        let call = match self.require_browser_write_call()? {
            Ok(call) => call,
            Err(error) => return Ok(Err(error)),
        };
        if !self.meta.scope.grants().browser_attach() {
            return Ok(Err(permission_denied()));
        }
        let tab_binding = match self.meta.scope.resolve_tab(&tab) {
            Ok(binding) => binding,
            Err(error) => return Ok(Err(error)),
        };
        let mut resolved_files = Vec::with_capacity(files.len());
        for handle in files {
            match self.meta.scope.resolve_media(&handle) {
                Ok(binding) => resolved_files.push(binding),
                Err(error) => return Ok(Err(error)),
            }
        }
        let services = self.meta.services.clone();
        Ok(services
            .browser_attach_files(&call, &tab_binding, selector, resolved_files)
            .await)
    }

    async fn host_browser_arm_capture(
        &mut self,
        tab: TabLease,
        node: NodeLease,
    ) -> wasmtime::Result<Result<CaptureLease, PluginError>> {
        let call = match self.require_browser_call()? {
            Ok(call) => call,
            Err(error) => return Ok(Err(error)),
        };
        if call.purpose() != CallPurpose::NodeAction {
            return Ok(Err(permission_denied()));
        }
        if !self.meta.scope.grants().browser_capture() {
            return Ok(Err(permission_denied()));
        }
        let tab_binding = match self.meta.scope.resolve_tab(&tab) {
            Ok(binding) => binding,
            Err(error) => return Ok(Err(error)),
        };
        let node_binding = match self.meta.scope.resolve_node(&node) {
            Ok(binding) => binding,
            Err(error) => return Ok(Err(error)),
        };
        let services = self.meta.services.clone();
        let capture = match services
            .browser_arm_capture(&call, &tab_binding, &node_binding)
            .await
        {
            Ok(capture) => capture,
            Err(error) => return Ok(Err(error)),
        };
        match self.meta.scope.issue_capture(capture.clone()) {
            Ok(lease) => Ok(Ok(lease)),
            Err(error) => {
                if services
                    .browser_disarm_capture(&call, &capture)
                    .await
                    .is_err()
                {
                    logging::debug!("failed to disarm an untracked browser capture");
                }
                Ok(Err(error))
            }
        }
    }

    async fn host_browser_disarm_capture(
        &mut self,
        capture: CaptureLease,
    ) -> wasmtime::Result<Result<(), PluginError>> {
        let call = match self.require_browser_write_call()? {
            Ok(call) => call,
            Err(error) => return Ok(Err(error)),
        };
        let binding = match self.meta.scope.resolve_capture(&capture) {
            Ok(binding) => binding,
            Err(error) => return Ok(Err(error)),
        };
        let services = self.meta.services.clone();
        let result = services.browser_disarm_capture(&call, &binding).await;
        if result.is_ok() {
            self.meta.scope.revoke_capture(&capture);
        }
        Ok(result)
    }

    async fn host_browser_adopt_download(
        &mut self,
        capture: CaptureLease,
        download: DownloadHandle,
    ) -> wasmtime::Result<Result<(), PluginError>> {
        let call = match self.require_browser_write_call()? {
            Ok(call) => call,
            Err(error) => return Ok(Err(error)),
        };
        if !self.meta.scope.grants().browser_capture() {
            return Ok(Err(permission_denied()));
        }
        let capture_binding = match self.meta.scope.resolve_capture(&capture) {
            Ok(binding) => binding,
            Err(error) => return Ok(Err(error)),
        };
        let download_binding = match self.meta.scope.resolve_download(&download) {
            Ok(binding) => binding,
            Err(error) => return Ok(Err(error)),
        };
        if download_binding.capture_id() != capture_binding.capture_id() {
            return Ok(Err(stale_handle()));
        }
        let services = self.meta.services.clone();
        let result = services
            .browser_adopt_download(&call, &capture_binding, &download_binding)
            .await;
        if result.is_ok() {
            self.meta.scope.revoke_capture(&capture);
            self.meta.scope.revoke_download(&download);
        }
        Ok(result)
    }

    fn status_allowed(&self, binding: &NodeBinding) -> bool {
        let Some(action_id) = binding.action_id() else {
            return false;
        };
        let Some(contribution) = self
            .meta
            .manifest
            .contributions()
            .node_actions()
            .iter()
            .find(|contribution| contribution.id() == action_id)
        else {
            return false;
        };
        contribution.node_types().contains(&binding.media_type())
            && self
                .meta
                .scope
                .grants()
                .allows_node_status(binding.media_type())
    }
}

struct GuestNodeInput {
    prompt: String,
    references: Vec<GuestReference>,
}

struct GuestReference {
    role: String,
    token: String,
    media_type: PluginMediaType,
}

trait HostFailure: Sized {
    fn from_plugin(meta: &PluginMeta, error: PluginError) -> Self;
}

impl HostFailure for interactive_abi::openflow::plugin::types::Failure {
    fn from_plugin(meta: &PluginMeta, error: PluginError) -> Self {
        Self {
            code: error.code().as_str().to_owned(),
            detail_key: permitted_detail(meta, &error),
        }
    }
}

impl HostFailure for interactive_abi_v1_3::openflow::plugin::types::Failure {
    fn from_plugin(meta: &PluginMeta, error: PluginError) -> Self {
        Self {
            code: error.code().as_str().to_owned(),
            detail_key: permitted_detail(meta, &error),
        }
    }
}

impl HostFailure for assistant_types_abi::Failure {
    fn from_plugin(meta: &PluginMeta, error: PluginError) -> Self {
        Self {
            code: error.code().as_str().to_owned(),
            detail_key: permitted_detail(meta, &error),
        }
    }
}

impl HostFailure for interactive_v1_5_types::Failure {
    fn from_plugin(meta: &PluginMeta, error: PluginError) -> Self {
        Self {
            code: error.code().as_str().to_owned(),
            detail_key: permitted_detail(meta, &error),
        }
    }
}

fn failure_v1_5(meta: &PluginMeta, error: PluginError) -> interactive_v1_5_types::Failure {
    <interactive_v1_5_types::Failure as HostFailure>::from_plugin(meta, error)
}

impl HostFailure for media_abi::openflow::plugin::types::Failure {
    fn from_plugin(meta: &PluginMeta, error: PluginError) -> Self {
        Self {
            code: error.code().as_str().to_owned(),
            detail_key: permitted_detail(meta, &error),
        }
    }
}

impl HostFailure for media_abi_v1_1::openflow::plugin::types::Failure {
    fn from_plugin(meta: &PluginMeta, error: PluginError) -> Self {
        Self {
            code: error.code().as_str().to_owned(),
            detail_key: permitted_detail(meta, &error),
        }
    }
}

impl HostFailure for media_abi_v1_2::openflow::plugin::types::Failure {
    fn from_plugin(meta: &PluginMeta, error: PluginError) -> Self {
        Self {
            code: error.code().as_str().to_owned(),
            detail_key: permitted_detail(meta, &error),
        }
    }
}

impl HostFailure for browser_abi::openflow::plugin::types::Failure {
    fn from_plugin(meta: &PluginMeta, error: PluginError) -> Self {
        Self {
            code: error.code().as_str().to_owned(),
            detail_key: permitted_detail(meta, &error),
        }
    }
}

fn permitted_detail(meta: &PluginMeta, error: &PluginError) -> Option<String> {
    let detail_key = error.detail_key()?;
    if meta.localization.translate("en", detail_key).is_some() {
        Some(detail_key.to_owned())
    } else {
        None
    }
}

macro_rules! impl_host_core {
    ($abi:ident) => {
        impl $abi::openflow::plugin::host_core::Host for StoreData {
            async fn get_config(
                &mut self,
            ) -> wasmtime::Result<
                Result<
                    $abi::openflow::plugin::types::Config,
                    $abi::openflow::plugin::types::Failure,
                >,
            > {
                match self.host_get_config().await {
                    Ok(Ok(config)) => Ok(Ok($abi::openflow::plugin::types::Config {
                        revision: config.revision().to_owned(),
                        json: config.json().to_owned(),
                    })),
                    Ok(Err(error)) => Ok(Err(
                        <$abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                            self.meta.as_ref(),
                            error,
                        ),
                    )),
                    Err(error) => Err(error),
                }
            }

            async fn set_config(
                &mut self,
                expected_revision: String,
                json: String,
            ) -> wasmtime::Result<
                Result<
                    $abi::openflow::plugin::types::Config,
                    $abi::openflow::plugin::types::Failure,
                >,
            > {
                match self.host_set_config(expected_revision, json).await {
                    Ok(Ok(config)) => Ok(Ok($abi::openflow::plugin::types::Config {
                        revision: config.revision().to_owned(),
                        json: config.json().to_owned(),
                    })),
                    Ok(Err(error)) => Ok(Err(
                        <$abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                            self.meta.as_ref(),
                            error,
                        ),
                    )),
                    Err(error) => Err(error),
                }
            }
        }

        impl $abi::openflow::plugin::types::Host for StoreData {}
    };
}

impl_host_core!(interactive_abi);
impl_host_core!(interactive_abi_v1_3);
impl_host_core!(interactive_abi_v1_4);
impl_host_core!(interactive_abi_v1_5);
impl_host_core!(media_abi);
impl_host_core!(media_abi_v1_1);
impl_host_core!(media_abi_v1_2);
impl_host_core!(browser_abi);

macro_rules! impl_host_http {
    ($abi:ident) => {
        impl $abi::openflow::plugin::host_http::Host for StoreData {
            async fn send(
                &mut self,
                value: $abi::openflow::plugin::host_http::Request,
            ) -> wasmtime::Result<
                Result<
                    $abi::openflow::plugin::host_http::Response,
                    $abi::openflow::plugin::types::Failure,
                >,
            > {
                let method = match value.method {
                    $abi::openflow::plugin::host_http::Method::Get => PluginHttpMethod::Get,
                    $abi::openflow::plugin::host_http::Method::Post => PluginHttpMethod::Post,
                    $abi::openflow::plugin::host_http::Method::Put => PluginHttpMethod::Put,
                    $abi::openflow::plugin::host_http::Method::Patch => PluginHttpMethod::Patch,
                    $abi::openflow::plugin::host_http::Method::Delete => PluginHttpMethod::Delete,
                };
                let mut request = PluginHttpRequest::new(method, value.url);
                for header in value.headers {
                    match request.with_header(&header.name, &header.value) {
                        Ok(next) => request = next,
                        Err(error) => {
                            return Ok(Err(
                                <$abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                                    self.meta.as_ref(),
                                    error,
                                ),
                            ));
                        }
                    }
                }
                match value.body {
                    $abi::openflow::plugin::host_http::Body::Empty => {}
                    $abi::openflow::plugin::host_http::Body::Bytes(bytes) => {
                        request = request.with_body(bytes);
                    }
                    $abi::openflow::plugin::host_http::Body::Multipart(_) => {
                        return Ok(Err(
                            <$abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                                self.meta.as_ref(),
                                capability_unavailable(),
                            ),
                        ));
                    }
                }
                request = request.with_bound_auth(value.use_bound_auth);
                match self.host_http_send(request).await {
                    Ok(Ok(response)) => Ok(Ok($abi::openflow::plugin::host_http::Response {
                        status: response.status(),
                        headers: response
                            .headers()
                            .iter()
                            .map(|(name, value)| {
                                $abi::openflow::plugin::host_http::Header {
                                    name: name.clone(),
                                    value: value.clone(),
                                }
                            })
                            .collect(),
                        body: response.body().to_vec(),
                    })),
                    Ok(Err(error)) => Ok(Err(
                        <$abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                            self.meta.as_ref(),
                            error,
                        ),
                    )),
                    Err(error) => Err(error),
                }
            }
        }
    };
}

impl_host_http!(interactive_abi);
impl_host_http!(interactive_abi_v1_3);
impl_host_http!(interactive_abi_v1_4);
impl_host_http!(interactive_abi_v1_5);
impl_host_http!(media_abi);
impl_host_http!(browser_abi);

fn media_http_request_v1_1(
    data: &StoreData,
    value: media_abi_v1_1::openflow::plugin::host_http::Request,
) -> Result<PluginHttpRequest, PluginError> {
    let method = match value.method {
        media_abi_v1_1::openflow::plugin::host_http::Method::Get => PluginHttpMethod::Get,
        media_abi_v1_1::openflow::plugin::host_http::Method::Post => PluginHttpMethod::Post,
        media_abi_v1_1::openflow::plugin::host_http::Method::Put => PluginHttpMethod::Put,
        media_abi_v1_1::openflow::plugin::host_http::Method::Patch => PluginHttpMethod::Patch,
        media_abi_v1_1::openflow::plugin::host_http::Method::Delete => PluginHttpMethod::Delete,
    };
    let mut request = PluginHttpRequest::new(method, value.url);
    for header in value.headers {
        request = request.with_header(&header.name, &header.value)?;
    }
    match value.body {
        media_abi_v1_1::openflow::plugin::host_http::Body::Empty => {}
        media_abi_v1_1::openflow::plugin::host_http::Body::Bytes(bytes) => {
            request = request.with_body(bytes);
        }
        media_abi_v1_1::openflow::plugin::host_http::Body::Multipart(_) => {
            return Err(capability_unavailable());
        }
        media_abi_v1_1::openflow::plugin::host_http::Body::Media(media) => {
            let lease = data
                .leased_media_for_call(&media.token)
                .map_err(|_| permission_denied())?;
            request = request
                .with_media_body(MediaLeaseBody::new(lease.mime_type(), lease.bytes_shared()));
        }
    }
    Ok(request.with_bound_auth(value.use_bound_auth))
}

fn media_http_request_v1_2(
    data: &StoreData,
    value: media_abi_v1_2::openflow::plugin::host_http::Request,
) -> Result<PluginHttpRequest, PluginError> {
    let method = match value.method {
        media_abi_v1_2::openflow::plugin::host_http::Method::Get => PluginHttpMethod::Get,
        media_abi_v1_2::openflow::plugin::host_http::Method::Post => PluginHttpMethod::Post,
        media_abi_v1_2::openflow::plugin::host_http::Method::Put => PluginHttpMethod::Put,
        media_abi_v1_2::openflow::plugin::host_http::Method::Patch => PluginHttpMethod::Patch,
        media_abi_v1_2::openflow::plugin::host_http::Method::Delete => PluginHttpMethod::Delete,
    };
    let mut request = PluginHttpRequest::new(method, value.url);
    for header in value.headers {
        request = request.with_header(&header.name, &header.value)?;
    }
    match value.body {
        media_abi_v1_2::openflow::plugin::host_http::Body::Empty => {}
        media_abi_v1_2::openflow::plugin::host_http::Body::Bytes(bytes) => {
            request = request.with_body(bytes);
        }
        media_abi_v1_2::openflow::plugin::host_http::Body::Multipart(_) => {
            return Err(capability_unavailable());
        }
        media_abi_v1_2::openflow::plugin::host_http::Body::Media(media) => {
            let lease = data
                .leased_media_for_call(&media.token)
                .map_err(|_| permission_denied())?;
            request = request
                .with_media_body(MediaLeaseBody::new(lease.mime_type(), lease.bytes_shared()));
        }
    }
    Ok(request.with_bound_auth(value.use_bound_auth))
}

macro_rules! impl_host_http_media {
    ($abi:ident, $request_fn:ident) => {
        impl $abi::openflow::plugin::host_http::Host for StoreData {
            async fn send(
                &mut self,
                value: $abi::openflow::plugin::host_http::Request,
            ) -> wasmtime::Result<
                Result<
                    $abi::openflow::plugin::host_http::Response,
                    $abi::openflow::plugin::types::Failure,
                >,
            > {
                let request = match $request_fn(self, value) {
                    Ok(request) => request,
                    Err(error) => {
                        return Ok(Err(
                            <$abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                                self.meta.as_ref(),
                                error,
                            ),
                        ));
                    }
                };
                match self.host_http_send(request).await {
                    Ok(Ok(response)) => Ok(Ok($abi::openflow::plugin::host_http::Response {
                        status: response.status(),
                        headers: response
                            .headers()
                            .iter()
                            .map(|(name, value)| $abi::openflow::plugin::host_http::Header {
                                name: name.clone(),
                                value: value.clone(),
                            })
                            .collect(),
                        body: response.body().to_vec(),
                    })),
                    Ok(Err(error)) => Ok(Err(
                        <$abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                            self.meta.as_ref(),
                            error,
                        ),
                    )),
                    Err(error) => Err(error),
                }
            }

            async fn send_staged(
                &mut self,
                value: $abi::openflow::plugin::host_http::Request,
            ) -> wasmtime::Result<
                Result<
                    $abi::openflow::plugin::host_http::StagedResponse,
                    $abi::openflow::plugin::types::Failure,
                >,
            > {
                let request = match $request_fn(self, value) {
                    Ok(request) => request,
                    Err(error) => {
                        return Ok(Err(
                            <$abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                                self.meta.as_ref(),
                                error,
                            ),
                        ));
                    }
                };
                match self.host_http_send_staged(request).await {
                    Ok(Ok(response)) => Ok(Ok($abi::openflow::plugin::host_http::StagedResponse {
                        status: response.status(),
                        headers: response
                            .headers()
                            .iter()
                            .map(|(name, value)| $abi::openflow::plugin::host_http::Header {
                                name: name.clone(),
                                value: value.clone(),
                            })
                            .collect(),
                        staging: $abi::openflow::plugin::types::StagingHandle {
                            token: response.staging().token().to_owned(),
                        },
                        size_bytes: response.staging().bytes(),
                    })),
                    Ok(Err(error)) => Ok(Err(
                        <$abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                            self.meta.as_ref(),
                            error,
                        ),
                    )),
                    Err(error) => Err(error),
                }
            }
        }
    };
}

impl_host_http_media!(media_abi_v1_1, media_http_request_v1_1);
impl_host_http_media!(media_abi_v1_2, media_http_request_v1_2);

macro_rules! impl_host_media {
    ($abi:ident, $to_wit:ident, $from_wit:ident) => {
        impl $abi::openflow::plugin::host_media::Host for StoreData {
            async fn info(
                &mut self,
                media: $abi::openflow::plugin::types::MediaHandle,
            ) -> wasmtime::Result<
                Result<
                    $abi::openflow::plugin::types::MediaInfo,
                    $abi::openflow::plugin::types::Failure,
                >,
            > {
                let lease = match self.leased_media_for_call(&media.token) {
                    Ok(lease) => lease,
                    Err(error) => {
                        return Ok(Err(
                            <$abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                                self.meta.as_ref(),
                                error,
                            ),
                        ));
                    }
                };
                Ok(Ok($abi::openflow::plugin::types::MediaInfo {
                    media_type: $to_wit(lease.binding().media_type()),
                    mime_type: lease.mime_type().to_owned(),
                    size_bytes: lease.bytes().len() as u64,
                }))
            }

            async fn read(
                &mut self,
                media: $abi::openflow::plugin::types::MediaHandle,
                offset: u64,
                length: u32,
            ) -> wasmtime::Result<Result<Vec<u8>, $abi::openflow::plugin::types::Failure>> {
                let lease = match self.leased_media_for_call(&media.token) {
                    Ok(lease) => lease,
                    Err(error) => {
                        return Ok(Err(
                            <$abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                                self.meta.as_ref(),
                                error,
                            ),
                        ));
                    }
                };
                let bytes = lease.bytes();
                let length = length.min(MAX_MEDIA_READ_BYTES);
                let end = match offset.checked_add(u64::from(length)) {
                    Some(end) if end <= bytes.len() as u64 => end,
                    Some(_) | None => {
                        return Ok(Err(
                            <$abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                                self.meta.as_ref(),
                                permission_denied(),
                            ),
                        ));
                    }
                };
                let (Ok(start), Ok(end)) = (usize::try_from(offset), usize::try_from(end)) else {
                    return Ok(Err(
                        <$abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                            self.meta.as_ref(),
                            permission_denied(),
                        ),
                    ));
                };
                Ok(Ok(bytes[start..end].to_vec()))
            }

            async fn stage(
                &mut self,
                media_type: $abi::openflow::plugin::types::MediaType,
                mime_type: String,
                bytes: Vec<u8>,
            ) -> wasmtime::Result<
                Result<
                    $abi::openflow::plugin::types::StagingHandle,
                    $abi::openflow::plugin::types::Failure,
                >,
            > {
                match self
                    .host_stage_media($from_wit(media_type), mime_type, bytes)
                    .await
                {
                    Ok(Ok(staging)) => Ok(Ok($abi::openflow::plugin::types::StagingHandle {
                        token: staging.token().to_owned(),
                    })),
                    Ok(Err(error)) => Ok(Err(
                        <$abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                            self.meta.as_ref(),
                            error,
                        ),
                    )),
                    Err(error) => Err(error),
                }
            }
        }
    };
}

impl_host_media!(
    media_abi_v1_1,
    media_v1_1_media_type,
    media_v1_1_media_type_from_wit
);

macro_rules! impl_host_media_v1_2 {
    ($abi:ident, $to_wit:ident, $from_wit:ident) => {
        impl $abi::openflow::plugin::host_media::Host for StoreData {
            async fn info(
                &mut self,
                media: $abi::openflow::plugin::types::MediaHandle,
            ) -> wasmtime::Result<
                Result<
                    $abi::openflow::plugin::types::MediaInfo,
                    $abi::openflow::plugin::types::Failure,
                >,
            > {
                let lease = match self.leased_media_for_call(&media.token) {
                    Ok(lease) => lease,
                    Err(error) => {
                        return Ok(Err(
                            <$abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                                self.meta.as_ref(),
                                error,
                            ),
                        ));
                    }
                };
                Ok(Ok($abi::openflow::plugin::types::MediaInfo {
                    media_type: $to_wit(lease.binding().media_type()),
                    mime_type: lease.mime_type().to_owned(),
                    size_bytes: lease.bytes().len() as u64,
                }))
            }

            async fn read(
                &mut self,
                media: $abi::openflow::plugin::types::MediaHandle,
                offset: u64,
                length: u32,
            ) -> wasmtime::Result<Result<Vec<u8>, $abi::openflow::plugin::types::Failure>> {
                let lease = match self.leased_media_for_call(&media.token) {
                    Ok(lease) => lease,
                    Err(error) => {
                        return Ok(Err(
                            <$abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                                self.meta.as_ref(),
                                error,
                            ),
                        ));
                    }
                };
                let bytes = lease.bytes();
                let length = length.min(MAX_MEDIA_READ_BYTES);
                let end = match offset.checked_add(u64::from(length)) {
                    Some(end) if end <= bytes.len() as u64 => end,
                    Some(_) | None => {
                        return Ok(Err(
                            <$abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                                self.meta.as_ref(),
                                permission_denied(),
                            ),
                        ));
                    }
                };
                let (Ok(start), Ok(end)) = (usize::try_from(offset), usize::try_from(end)) else {
                    return Ok(Err(
                        <$abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                            self.meta.as_ref(),
                            permission_denied(),
                        ),
                    ));
                };
                Ok(Ok(bytes[start..end].to_vec()))
            }

            async fn stage(
                &mut self,
                media_type: $abi::openflow::plugin::types::MediaType,
                mime_type: String,
                bytes: Vec<u8>,
            ) -> wasmtime::Result<
                Result<
                    $abi::openflow::plugin::types::StagingHandle,
                    $abi::openflow::plugin::types::Failure,
                >,
            > {
                match self
                    .host_stage_media($from_wit(media_type), mime_type, bytes)
                    .await
                {
                    Ok(Ok(staging)) => Ok(Ok($abi::openflow::plugin::types::StagingHandle {
                        token: staging.token().to_owned(),
                    })),
                    Ok(Err(error)) => Ok(Err(
                        <$abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                            self.meta.as_ref(),
                            error,
                        ),
                    )),
                    Err(error) => Err(error),
                }
            }

            async fn convert_audio(
                &mut self,
                bytes: Vec<u8>,
                options: $abi::openflow::plugin::host_media::AudioConversion,
            ) -> wasmtime::Result<Result<Vec<u8>, $abi::openflow::plugin::types::Failure>> {
                let format = match options.format {
                    $abi::openflow::plugin::host_media::AudioFormat::Mp3 => PluginAudioFormat::Mp3,
                };
                match self
                    .host_convert_audio(bytes, format, options.sample_rate, options.bitrate_kbps)
                    .await
                {
                    Ok(Ok(bytes)) => Ok(Ok(bytes)),
                    Ok(Err(error)) => Ok(Err(
                        <$abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                            self.meta.as_ref(),
                            error,
                        ),
                    )),
                    Err(error) => Err(error),
                }
            }
        }
    };
}

impl_host_media_v1_2!(
    media_abi_v1_2,
    media_v1_2_media_type,
    media_v1_2_media_type_from_wit
);

impl browser_abi::openflow::plugin::host_node::Host for StoreData {
    async fn read_input(
        &mut self,
        node: browser_abi::openflow::plugin::types::NodeLease,
    ) -> wasmtime::Result<
        Result<
            browser_abi::openflow::plugin::types::NodeInput,
            browser_abi::openflow::plugin::types::Failure,
        >,
    > {
        match self.host_read_input(NodeLease::new(node.token), false).await {
            Ok(Ok(input)) => Ok(Ok(browser_abi::openflow::plugin::types::NodeInput {
                prompt: input.prompt,
                references: input
                    .references
                    .into_iter()
                    .map(
                        |reference| browser_abi::openflow::plugin::types::Reference {
                            role: reference.role,
                            media: browser_abi::openflow::plugin::types::MediaHandle {
                                token: reference.token,
                            },
                            media_type: browser_media_type(reference.media_type),
                        },
                    )
                    .collect(),
            })),
            Ok(Err(error)) => Ok(Err(
                <browser_abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }

    async fn set_status(
        &mut self,
        node: browser_abi::openflow::plugin::types::NodeLease,
        label_key: String,
        cancellable: bool,
    ) -> wasmtime::Result<Result<(), browser_abi::openflow::plugin::types::Failure>> {
        match self
            .host_set_status(NodeLease::new(node.token), label_key, cancellable, false)
            .await
        {
            Ok(Ok(())) => Ok(Ok(())),
            Ok(Err(error)) => Ok(Err(
                <browser_abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }

    async fn clear_status(
        &mut self,
        node: browser_abi::openflow::plugin::types::NodeLease,
    ) -> wasmtime::Result<Result<(), browser_abi::openflow::plugin::types::Failure>> {
        match self.host_clear_status(NodeLease::new(node.token), false).await {
            Ok(Ok(())) => Ok(Ok(())),
            Ok(Err(error)) => Ok(Err(
                <browser_abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }
}

impl browser_abi::openflow::plugin::host_browser::Host for StoreData {
    async fn open_tab(
        &mut self,
        url: String,
    ) -> wasmtime::Result<
        Result<
            browser_abi::openflow::plugin::types::TabLease,
            browser_abi::openflow::plugin::types::Failure,
        >,
    > {
        match self.host_browser_open_tab(url).await {
            Ok(Ok(lease)) => Ok(Ok(browser_abi::openflow::plugin::types::TabLease {
                token: lease.token().to_owned(),
            })),
            Ok(Err(error)) => Ok(Err(
                <browser_abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }

    async fn close_tab(
        &mut self,
        tab: browser_abi::openflow::plugin::types::TabLease,
    ) -> wasmtime::Result<Result<(), browser_abi::openflow::plugin::types::Failure>> {
        match self.host_browser_close_tab(TabLease::new(tab.token)).await {
            Ok(Ok(())) => Ok(Ok(())),
            Ok(Err(error)) => Ok(Err(
                <browser_abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }

    async fn query_state(
        &mut self,
        tab: browser_abi::openflow::plugin::types::TabLease,
    ) -> wasmtime::Result<
        Result<
            browser_abi::openflow::plugin::host_browser::PageState,
            browser_abi::openflow::plugin::types::Failure,
        >,
    > {
        match self
            .host_browser_query_state(TabLease::new(tab.token))
            .await
        {
            Ok(Ok(state)) => {
                let mapped = match state {
                    BrowserPageState::Ready => {
                        browser_abi::openflow::plugin::host_browser::PageState::Ready
                    }
                    BrowserPageState::SignIn => {
                        browser_abi::openflow::plugin::host_browser::PageState::SignIn
                    }
                    BrowserPageState::Unavailable => {
                        browser_abi::openflow::plugin::host_browser::PageState::Unavailable
                    }
                };
                Ok(Ok(mapped))
            }
            Ok(Err(error)) => Ok(Err(
                <browser_abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }

    async fn element_present(
        &mut self,
        tab: browser_abi::openflow::plugin::types::TabLease,
        selector: String,
    ) -> wasmtime::Result<Result<bool, browser_abi::openflow::plugin::types::Failure>> {
        match self
            .host_browser_element_present(TabLease::new(tab.token), selector)
            .await
        {
            Ok(Ok(present)) => Ok(Ok(present)),
            Ok(Err(error)) => Ok(Err(
                <browser_abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }

    async fn fill_text(
        &mut self,
        tab: browser_abi::openflow::plugin::types::TabLease,
        selector: String,
        value: String,
    ) -> wasmtime::Result<Result<(), browser_abi::openflow::plugin::types::Failure>> {
        match self
            .host_browser_fill_text(TabLease::new(tab.token), selector, value)
            .await
        {
            Ok(Ok(())) => Ok(Ok(())),
            Ok(Err(error)) => Ok(Err(
                <browser_abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }

    async fn attach_files(
        &mut self,
        tab: browser_abi::openflow::plugin::types::TabLease,
        selector: String,
        files: Vec<browser_abi::openflow::plugin::types::MediaHandle>,
    ) -> wasmtime::Result<Result<(), browser_abi::openflow::plugin::types::Failure>> {
        let handles = files
            .into_iter()
            .map(|handle| MediaHandle::new(handle.token))
            .collect();
        match self
            .host_browser_attach_files(TabLease::new(tab.token), selector, handles)
            .await
        {
            Ok(Ok(())) => Ok(Ok(())),
            Ok(Err(error)) => Ok(Err(
                <browser_abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }

    async fn arm_capture(
        &mut self,
        tab: browser_abi::openflow::plugin::types::TabLease,
        node: browser_abi::openflow::plugin::types::NodeLease,
    ) -> wasmtime::Result<
        Result<
            browser_abi::openflow::plugin::types::CaptureLease,
            browser_abi::openflow::plugin::types::Failure,
        >,
    > {
        match self
            .host_browser_arm_capture(TabLease::new(tab.token), NodeLease::new(node.token))
            .await
        {
            Ok(Ok(lease)) => Ok(Ok(browser_abi::openflow::plugin::types::CaptureLease {
                token: lease.token().to_owned(),
            })),
            Ok(Err(error)) => Ok(Err(
                <browser_abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }

    async fn disarm_capture(
        &mut self,
        capture: browser_abi::openflow::plugin::types::CaptureLease,
    ) -> wasmtime::Result<Result<(), browser_abi::openflow::plugin::types::Failure>> {
        match self
            .host_browser_disarm_capture(CaptureLease::new(capture.token))
            .await
        {
            Ok(Ok(())) => Ok(Ok(())),
            Ok(Err(error)) => Ok(Err(
                <browser_abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }

    async fn adopt_download(
        &mut self,
        capture: browser_abi::openflow::plugin::types::CaptureLease,
        download: browser_abi::openflow::plugin::types::DownloadHandle,
    ) -> wasmtime::Result<Result<(), browser_abi::openflow::plugin::types::Failure>> {
        match self
            .host_browser_adopt_download(
                CaptureLease::new(capture.token),
                DownloadHandle::new(download.token),
            )
            .await
        {
            Ok(Ok(())) => Ok(Ok(())),
            Ok(Err(error)) => Ok(Err(
                <browser_abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }
}

impl interactive_abi::openflow::plugin::host_node::Host for StoreData {
    async fn read_input(
        &mut self,
        node: interactive_abi::openflow::plugin::types::NodeLease,
    ) -> wasmtime::Result<
        Result<
            interactive_abi::openflow::plugin::types::NodeInput,
            interactive_abi::openflow::plugin::types::Failure,
        >,
    > {
        match self.host_read_input(NodeLease::new(node.token), false).await {
            Ok(Ok(input)) => Ok(Ok(interactive_abi::openflow::plugin::types::NodeInput {
                prompt: input.prompt,
                references: input
                    .references
                    .into_iter()
                    .map(
                        |reference| interactive_abi::openflow::plugin::types::Reference {
                            role: reference.role,
                            media: interactive_abi::openflow::plugin::types::MediaHandle {
                                token: reference.token,
                            },
                            media_type: interactive_media_type(reference.media_type),
                        },
                    )
                    .collect(),
            })),
            Ok(Err(error)) => Ok(Err(
                <interactive_abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }

    async fn set_status(
        &mut self,
        node: interactive_abi::openflow::plugin::types::NodeLease,
        label_key: String,
        cancellable: bool,
    ) -> wasmtime::Result<Result<(), interactive_abi::openflow::plugin::types::Failure>> {
        match self
            .host_set_status(NodeLease::new(node.token), label_key, cancellable, false)
            .await
        {
            Ok(Ok(())) => Ok(Ok(())),
            Ok(Err(error)) => Ok(Err(
                <interactive_abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }

    async fn clear_status(
        &mut self,
        node: interactive_abi::openflow::plugin::types::NodeLease,
    ) -> wasmtime::Result<Result<(), interactive_abi::openflow::plugin::types::Failure>> {
        match self.host_clear_status(NodeLease::new(node.token), false).await {
            Ok(Ok(())) => Ok(Ok(())),
            Ok(Err(error)) => Ok(Err(
                <interactive_abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }
}

impl interactive_abi_v1_3::openflow::plugin::host_node::Host for StoreData {
    async fn read_input(
        &mut self,
        node: interactive_abi_v1_3::openflow::plugin::types::NodeLease,
    ) -> wasmtime::Result<
        Result<
            interactive_abi_v1_3::openflow::plugin::types::NodeInput,
            interactive_abi_v1_3::openflow::plugin::types::Failure,
        >,
    > {
        match self
            .host_read_input(NodeLease::new(node.token), true)
            .await
        {
            Ok(Ok(input)) => {
                Ok(Ok(interactive_abi_v1_3::openflow::plugin::types::NodeInput {
                    prompt: input.prompt,
                    references: input
                        .references
                        .into_iter()
                        .map(
                            |reference| interactive_abi_v1_3::openflow::plugin::types::Reference {
                                role: reference.role,
                                media: interactive_abi_v1_3::openflow::plugin::types::MediaHandle {
                                    token: reference.token,
                                },
                                media_type: interactive_v1_3_media_type(reference.media_type),
                            },
                        )
                        .collect(),
                }))
            }
            Ok(Err(error)) => Ok(Err(
                <interactive_abi_v1_3::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }

    async fn read_prompt_source(
        &mut self,
        node: interactive_abi_v1_3::openflow::plugin::types::NodeLease,
    ) -> wasmtime::Result<
        Result<
            interactive_abi_v1_3::openflow::plugin::types::PromptSource,
            interactive_abi_v1_3::openflow::plugin::types::Failure,
        >,
    > {
        match self
            .host_read_prompt_source(NodeLease::new(node.token))
            .await
        {
            Ok(Ok(source)) => Ok(Ok(
                interactive_abi_v1_3::openflow::plugin::types::PromptSource {
                    text: source.text().to_owned(),
                    revision: source.revision().to_owned(),
                },
            )),
            Ok(Err(error)) => Ok(Err(
                <interactive_abi_v1_3::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }

    async fn write_prompt(
        &mut self,
        node: interactive_abi_v1_3::openflow::plugin::types::NodeLease,
        expected_revision: String,
        prompt: String,
    ) -> wasmtime::Result<
        Result<
            String,
            interactive_abi_v1_3::openflow::plugin::types::Failure,
        >,
    > {
        match self
            .host_write_prompt(
                NodeLease::new(node.token),
                expected_revision,
                prompt,
            )
            .await
        {
            Ok(Ok(revision)) => Ok(Ok(revision)),
            Ok(Err(error)) => Ok(Err(
                <interactive_abi_v1_3::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }

    async fn set_status(
        &mut self,
        node: interactive_abi_v1_3::openflow::plugin::types::NodeLease,
        label_key: String,
        cancellable: bool,
    ) -> wasmtime::Result<
        Result<(), interactive_abi_v1_3::openflow::plugin::types::Failure>,
    > {
        match self
            .host_set_status(NodeLease::new(node.token), label_key, cancellable, true)
            .await
        {
            Ok(Ok(())) => Ok(Ok(())),
            Ok(Err(error)) => Ok(Err(
                <interactive_abi_v1_3::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }

    async fn clear_status(
        &mut self,
        node: interactive_abi_v1_3::openflow::plugin::types::NodeLease,
    ) -> wasmtime::Result<
        Result<(), interactive_abi_v1_3::openflow::plugin::types::Failure>,
    > {
        match self
            .host_clear_status(NodeLease::new(node.token), true)
            .await
        {
            Ok(Ok(())) => Ok(Ok(())),
            Ok(Err(error)) => Ok(Err(
                <interactive_abi_v1_3::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }
}

impl interactive_abi_v1_3::openflow::plugin::host_kv::Host for StoreData {
    async fn get(
        &mut self,
        key: String,
    ) -> wasmtime::Result<
        Result<Option<String>, interactive_abi_v1_3::openflow::plugin::types::Failure>,
    > {
        match self.host_kv_get(key).await {
            Ok(Ok(value)) => Ok(Ok(value)),
            Ok(Err(error)) => Ok(Err(
                <interactive_abi_v1_3::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }

    async fn set(
        &mut self,
        key: String,
        value: String,
    ) -> wasmtime::Result<
        Result<(), interactive_abi_v1_3::openflow::plugin::types::Failure>,
    > {
        match self.host_kv_set(key, value).await {
            Ok(Ok(())) => Ok(Ok(())),
            Ok(Err(error)) => Ok(Err(
                <interactive_abi_v1_3::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }

    async fn delete(
        &mut self,
        key: String,
    ) -> wasmtime::Result<
        Result<(), interactive_abi_v1_3::openflow::plugin::types::Failure>,
    > {
        match self.host_kv_delete(key).await {
            Ok(Ok(())) => Ok(Ok(())),
            Ok(Err(error)) => Ok(Err(
                <interactive_abi_v1_3::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }

    async fn list(
        &mut self,
        prefix: String,
    ) -> wasmtime::Result<
        Result<Vec<String>, interactive_abi_v1_3::openflow::plugin::types::Failure>,
    > {
        match self.host_kv_list(prefix).await {
            Ok(Ok(keys)) => Ok(Ok(keys)),
            Ok(Err(error)) => Ok(Err(
                <interactive_abi_v1_3::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }
}

impl interactive_abi_v1_4::openflow::plugin::host_node::Host for StoreData {
    async fn read_input(
        &mut self,
        node: interactive_abi_v1_4::openflow::plugin::types::NodeLease,
    ) -> wasmtime::Result<
        Result<
            interactive_abi_v1_4::openflow::plugin::types::NodeInput,
            interactive_abi_v1_4::openflow::plugin::types::Failure,
        >,
    > {
        match self
            .host_read_input(NodeLease::new(node.token), true)
            .await
        {
            Ok(Ok(input)) => {
                Ok(Ok(interactive_abi_v1_4::openflow::plugin::types::NodeInput {
                    prompt: input.prompt,
                    references: input
                        .references
                        .into_iter()
                        .map(
                            |reference| interactive_abi_v1_4::openflow::plugin::types::Reference {
                                role: reference.role,
                                media: interactive_abi_v1_4::openflow::plugin::types::MediaHandle {
                                    token: reference.token,
                                },
                                media_type: interactive_v1_4_media_type(reference.media_type),
                            },
                        )
                        .collect(),
                }))
            }
            Ok(Err(error)) => Ok(Err(
                <interactive_abi_v1_4::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }

    async fn read_prompt_source(
        &mut self,
        node: interactive_abi_v1_4::openflow::plugin::types::NodeLease,
    ) -> wasmtime::Result<
        Result<
            interactive_abi_v1_4::openflow::plugin::types::PromptSource,
            interactive_abi_v1_4::openflow::plugin::types::Failure,
        >,
    > {
        match self
            .host_read_prompt_source(NodeLease::new(node.token))
            .await
        {
            Ok(Ok(source)) => Ok(Ok(
                interactive_abi_v1_4::openflow::plugin::types::PromptSource {
                    text: source.text().to_owned(),
                    revision: source.revision().to_owned(),
                },
            )),
            Ok(Err(error)) => Ok(Err(
                <interactive_abi_v1_4::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }

    async fn write_prompt(
        &mut self,
        node: interactive_abi_v1_4::openflow::plugin::types::NodeLease,
        expected_revision: String,
        prompt: String,
    ) -> wasmtime::Result<
        Result<String, interactive_abi_v1_4::openflow::plugin::types::Failure>,
    > {
        match self
            .host_write_prompt(NodeLease::new(node.token), expected_revision, prompt)
            .await
        {
            Ok(Ok(revision)) => Ok(Ok(revision)),
            Ok(Err(error)) => Ok(Err(
                <interactive_abi_v1_4::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }

    async fn set_status(
        &mut self,
        node: interactive_abi_v1_4::openflow::plugin::types::NodeLease,
        label_key: String,
        cancellable: bool,
    ) -> wasmtime::Result<
        Result<(), interactive_abi_v1_4::openflow::plugin::types::Failure>,
    > {
        match self
            .host_set_status(NodeLease::new(node.token), label_key, cancellable, true)
            .await
        {
            Ok(Ok(())) => Ok(Ok(())),
            Ok(Err(error)) => Ok(Err(
                <interactive_abi_v1_4::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }

    async fn clear_status(
        &mut self,
        node: interactive_abi_v1_4::openflow::plugin::types::NodeLease,
    ) -> wasmtime::Result<
        Result<(), interactive_abi_v1_4::openflow::plugin::types::Failure>,
    > {
        match self
            .host_clear_status(NodeLease::new(node.token), true)
            .await
        {
            Ok(Ok(())) => Ok(Ok(())),
            Ok(Err(error)) => Ok(Err(
                <interactive_abi_v1_4::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }
}

impl interactive_abi_v1_4::openflow::plugin::host_kv::Host for StoreData {
    async fn get(
        &mut self,
        key: String,
    ) -> wasmtime::Result<
        Result<Option<String>, interactive_abi_v1_4::openflow::plugin::types::Failure>,
    > {
        match self.host_kv_get(key).await {
            Ok(Ok(value)) => Ok(Ok(value)),
            Ok(Err(error)) => Ok(Err(
                <interactive_abi_v1_4::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }

    async fn set(
        &mut self,
        key: String,
        value: String,
    ) -> wasmtime::Result<
        Result<(), interactive_abi_v1_4::openflow::plugin::types::Failure>,
    > {
        match self.host_kv_set(key, value).await {
            Ok(Ok(())) => Ok(Ok(())),
            Ok(Err(error)) => Ok(Err(
                <interactive_abi_v1_4::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }

    async fn delete(
        &mut self,
        key: String,
    ) -> wasmtime::Result<
        Result<(), interactive_abi_v1_4::openflow::plugin::types::Failure>,
    > {
        match self.host_kv_delete(key).await {
            Ok(Ok(())) => Ok(Ok(())),
            Ok(Err(error)) => Ok(Err(
                <interactive_abi_v1_4::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }

    async fn list(
        &mut self,
        prefix: String,
    ) -> wasmtime::Result<
        Result<Vec<String>, interactive_abi_v1_4::openflow::plugin::types::Failure>,
    > {
        match self.host_kv_list(prefix).await {
            Ok(Ok(keys)) => Ok(Ok(keys)),
            Ok(Err(error)) => Ok(Err(
                <interactive_abi_v1_4::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }
}

impl assistant_host_abi::Host for StoreData {
    async fn sections_changed(
        &mut self,
    ) -> wasmtime::Result<Result<(), assistant_types_abi::Failure>> {
        match self.host_assistant_sections_changed().await {
            Ok(Ok(())) => Ok(Ok(())),
            Ok(Err(error)) => Ok(Err(
                <assistant_types_abi::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }

    async fn contribution_states(
        &mut self,
    ) -> wasmtime::Result<
        Result<Vec<assistant_types_abi::ContributionState>, assistant_types_abi::Failure>,
    > {
        match self.host_assistant_contribution_states().await {
            Ok(Ok(states)) => Ok(Ok(states
                .into_iter()
                .filter_map(|state| {
                    Some(assistant_types_abi::ContributionState {
                        kind: assistant_contribution_to_v1_4(state.kind())?,
                        authorized: state.authorized(),
                        enabled: state.enabled(),
                    })
                })
                .collect())),
            Ok(Err(error)) => Ok(Err(
                <assistant_types_abi::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }

    async fn set_contributions(
        &mut self,
        kinds: Vec<assistant_types_abi::AssistantContribution>,
        enabled: bool,
    ) -> wasmtime::Result<
        Result<Vec<assistant_types_abi::ContributionState>, assistant_types_abi::Failure>,
    > {
        let kinds = kinds
            .into_iter()
            .map(assistant_contribution_from_v1_4)
            .collect();
        match self.host_assistant_set_contributions(kinds, enabled).await {
            Ok(Ok(states)) => Ok(Ok(states
                .into_iter()
                .filter_map(|state| {
                    Some(assistant_types_abi::ContributionState {
                        kind: assistant_contribution_to_v1_4(state.kind())?,
                        authorized: state.authorized(),
                        enabled: state.enabled(),
                    })
                })
                .collect())),
            Ok(Err(error)) => Ok(Err(
                <assistant_types_abi::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }
}

impl interactive_abi_v1_5::openflow::plugin::host_node::Host for StoreData {
    async fn read_input(
        &mut self,
        node: interactive_v1_5_types::NodeLease,
    ) -> wasmtime::Result<
        Result<interactive_v1_5_types::NodeInput, interactive_v1_5_types::Failure>,
    > {
        if self.meta.role != PluginInstanceRole::Main {
            return Ok(Err(failure_v1_5(self.meta.as_ref(), permission_denied())));
        }
        match self.host_read_input(NodeLease::new(node.token), true).await {
            Ok(Ok(input)) => Ok(Ok(interactive_v1_5_types::NodeInput {
                prompt: input.prompt,
                references: input
                    .references
                    .into_iter()
                    .map(|reference| interactive_v1_5_types::Reference {
                        role: reference.role,
                        media: interactive_v1_5_types::MediaHandle {
                            token: reference.token,
                        },
                        media_type: interactive_v1_5_media_type(reference.media_type),
                    })
                    .collect(),
            })),
            Ok(Err(error)) => Ok(Err(failure_v1_5(self.meta.as_ref(), error))),
            Err(error) => Err(error),
        }
    }

    async fn read_prompt_source(
        &mut self,
        node: interactive_v1_5_types::NodeLease,
    ) -> wasmtime::Result<
        Result<interactive_v1_5_types::PromptSource, interactive_v1_5_types::Failure>,
    > {
        if self.meta.role != PluginInstanceRole::Main {
            return Ok(Err(failure_v1_5(self.meta.as_ref(), permission_denied())));
        }
        match self.host_read_prompt_source(NodeLease::new(node.token)).await {
            Ok(Ok(source)) => Ok(Ok(interactive_v1_5_types::PromptSource {
                text: source.text().to_owned(),
                revision: source.revision().to_owned(),
            })),
            Ok(Err(error)) => Ok(Err(failure_v1_5(self.meta.as_ref(), error))),
            Err(error) => Err(error),
        }
    }

    async fn write_prompt(
        &mut self,
        node: interactive_v1_5_types::NodeLease,
        expected_revision: String,
        prompt: String,
    ) -> wasmtime::Result<Result<String, interactive_v1_5_types::Failure>> {
        if self.meta.role != PluginInstanceRole::Main {
            return Ok(Err(failure_v1_5(self.meta.as_ref(), permission_denied())));
        }
        match self
            .host_write_prompt(NodeLease::new(node.token), expected_revision, prompt)
            .await
        {
            Ok(Ok(revision)) => Ok(Ok(revision)),
            Ok(Err(error)) => Ok(Err(failure_v1_5(self.meta.as_ref(), error))),
            Err(error) => Err(error),
        }
    }

    async fn set_status(
        &mut self,
        node: interactive_v1_5_types::NodeLease,
        label_key: String,
        cancellable: bool,
    ) -> wasmtime::Result<Result<(), interactive_v1_5_types::Failure>> {
        if self.meta.role != PluginInstanceRole::Main {
            return Ok(Err(failure_v1_5(self.meta.as_ref(), permission_denied())));
        }
        match self
            .host_set_status(NodeLease::new(node.token), label_key, cancellable, true)
            .await
        {
            Ok(Ok(())) => Ok(Ok(())),
            Ok(Err(error)) => Ok(Err(failure_v1_5(self.meta.as_ref(), error))),
            Err(error) => Err(error),
        }
    }

    async fn clear_status(
        &mut self,
        node: interactive_v1_5_types::NodeLease,
    ) -> wasmtime::Result<Result<(), interactive_v1_5_types::Failure>> {
        if self.meta.role != PluginInstanceRole::Main {
            return Ok(Err(failure_v1_5(self.meta.as_ref(), permission_denied())));
        }
        match self.host_clear_status(NodeLease::new(node.token), true).await {
            Ok(Ok(())) => Ok(Ok(())),
            Ok(Err(error)) => Ok(Err(failure_v1_5(self.meta.as_ref(), error))),
            Err(error) => Err(error),
        }
    }
}

impl interactive_abi_v1_5::openflow::plugin::host_kv::Host for StoreData {
    async fn get(
        &mut self,
        key: String,
    ) -> wasmtime::Result<Result<Option<String>, interactive_v1_5_types::Failure>> {
        match self.host_kv_get(key).await {
            Ok(Ok(value)) => Ok(Ok(value)),
            Ok(Err(error)) => Ok(Err(failure_v1_5(self.meta.as_ref(), error))),
            Err(error) => Err(error),
        }
    }

    async fn set(
        &mut self,
        key: String,
        value: String,
    ) -> wasmtime::Result<Result<(), interactive_v1_5_types::Failure>> {
        match self.host_kv_set(key, value).await {
            Ok(Ok(())) => Ok(Ok(())),
            Ok(Err(error)) => Ok(Err(failure_v1_5(self.meta.as_ref(), error))),
            Err(error) => Err(error),
        }
    }

    async fn delete(
        &mut self,
        key: String,
    ) -> wasmtime::Result<Result<(), interactive_v1_5_types::Failure>> {
        match self.host_kv_delete(key).await {
            Ok(Ok(())) => Ok(Ok(())),
            Ok(Err(error)) => Ok(Err(failure_v1_5(self.meta.as_ref(), error))),
            Err(error) => Err(error),
        }
    }

    async fn list(
        &mut self,
        prefix: String,
    ) -> wasmtime::Result<Result<Vec<String>, interactive_v1_5_types::Failure>> {
        match self.host_kv_list(prefix).await {
            Ok(Ok(keys)) => Ok(Ok(keys)),
            Ok(Err(error)) => Ok(Err(failure_v1_5(self.meta.as_ref(), error))),
            Err(error) => Err(error),
        }
    }
}

impl interactive_abi_v1_5::openflow::plugin::host_assistant::Host for StoreData {
    async fn sections_changed(
        &mut self,
    ) -> wasmtime::Result<Result<(), interactive_v1_5_types::Failure>> {
        if self.meta.role != PluginInstanceRole::Main {
            return Ok(Err(failure_v1_5(self.meta.as_ref(), permission_denied())));
        }
        match self.host_assistant_sections_changed().await {
            Ok(Ok(())) => Ok(Ok(())),
            Ok(Err(error)) => Ok(Err(failure_v1_5(self.meta.as_ref(), error))),
            Err(error) => Err(error),
        }
    }

    async fn contribution_states(
        &mut self,
    ) -> wasmtime::Result<
        Result<Vec<interactive_v1_5_types::ContributionState>, interactive_v1_5_types::Failure>,
    > {
        match self.host_assistant_contribution_states().await {
            Ok(Ok(states)) => Ok(Ok(contribution_states_to_v1_5(states))),
            Ok(Err(error)) => Ok(Err(failure_v1_5(self.meta.as_ref(), error))),
            Err(error) => Err(error),
        }
    }

    async fn set_contributions(
        &mut self,
        kinds: Vec<interactive_v1_5_types::AssistantContribution>,
        enabled: bool,
    ) -> wasmtime::Result<
        Result<Vec<interactive_v1_5_types::ContributionState>, interactive_v1_5_types::Failure>,
    > {
        if self.meta.role != PluginInstanceRole::Main {
            return Ok(Err(failure_v1_5(self.meta.as_ref(), permission_denied())));
        }
        let kinds = kinds
            .into_iter()
            .map(assistant_contribution_from_v1_5)
            .collect();
        match self.host_assistant_set_contributions(kinds, enabled).await {
            Ok(Ok(states)) => Ok(Ok(contribution_states_to_v1_5(states))),
            Ok(Err(error)) => Ok(Err(failure_v1_5(self.meta.as_ref(), error))),
            Err(error) => Err(error),
        }
    }

    async fn read_transcript(
        &mut self,
        query: interactive_v1_5_types::TranscriptQuery,
    ) -> wasmtime::Result<
        Result<interactive_v1_5_types::TranscriptPage, interactive_v1_5_types::Failure>,
    > {
        let call = self.require_call()?;
        if !self.meta.scope.grants().assistant_history() {
            return Ok(Err(failure_v1_5(self.meta.as_ref(), permission_denied())));
        }
        let query = transcript_query_from_v1_5(query);
        let services = self.meta.services.clone();
        match services.assistant_read_transcript(&call, query).await {
            Ok(page) => Ok(Ok(transcript_page_to_v1_5(page))),
            Err(error) => Ok(Err(failure_v1_5(self.meta.as_ref(), error))),
        }
    }

    async fn request_policy(
        &mut self,
        changes: Vec<interactive_v1_5_types::PolicyChange>,
    ) -> wasmtime::Result<
        Result<interactive_v1_5_types::RuntimeLimits, interactive_v1_5_types::Failure>,
    > {
        if self.meta.role != PluginInstanceRole::Main
            || !self.meta.scope.grants().assistant_policy()
        {
            return Ok(Err(failure_v1_5(self.meta.as_ref(), permission_denied())));
        }
        let call = self.require_call()?;
        let changes = changes.into_iter().map(policy_change_from_v1_5).collect();
        let services = self.meta.services.clone();
        match services.assistant_request_policy(&call, changes).await {
            Ok(limits) => Ok(Ok(runtime_limits_to_v1_5(limits))),
            Err(error) => Ok(Err(failure_v1_5(self.meta.as_ref(), error))),
        }
    }

    async fn set_content_selection(
        &mut self,
        selection: interactive_v1_5_types::ContentSelection,
    ) -> wasmtime::Result<
        Result<interactive_v1_5_types::ContentSelection, interactive_v1_5_types::Failure>,
    > {
        if self.meta.role != PluginInstanceRole::Main {
            return Ok(Err(failure_v1_5(self.meta.as_ref(), permission_denied())));
        }
        let call = self.require_call()?;
        let selection = content_selection_from_v1_5(selection);
        let services = self.meta.services.clone();
        match services.assistant_set_content_selection(&call, selection).await {
            Ok(selection) => Ok(Ok(content_selection_to_v1_5(selection))),
            Err(error) => Ok(Err(failure_v1_5(self.meta.as_ref(), error))),
        }
    }

    async fn surfaces_changed(
        &mut self,
    ) -> wasmtime::Result<Result<(), interactive_v1_5_types::Failure>> {
        if self.meta.role != PluginInstanceRole::Main {
            return Ok(Err(failure_v1_5(self.meta.as_ref(), permission_denied())));
        }
        let call = self.require_call()?;
        let services = self.meta.services.clone();
        match services.assistant_surfaces_changed(&call).await {
            Ok(()) => Ok(Ok(())),
            Err(error) => Ok(Err(failure_v1_5(self.meta.as_ref(), error))),
        }
    }
}

impl interactive_abi_v1_5::openflow::plugin::host_model::Host for StoreData {
    async fn model_parameters(
        &mut self,
        model_id: String,
    ) -> wasmtime::Result<
        Result<
            Vec<interactive_v1_5_types::ModelParameterDescriptor>,
            interactive_v1_5_types::Failure,
        >,
    > {
        let call = self.require_call()?;
        if !self.meta.scope.grants().assistant_model_params() {
            return Ok(Err(failure_v1_5(self.meta.as_ref(), permission_denied())));
        }
        let services = self.meta.services.clone();
        match services.model_parameters(&call, model_id).await {
            Ok(descriptors) => Ok(Ok(descriptors
                .into_iter()
                .map(model_parameter_descriptor_to_v1_5)
                .collect())),
            Err(error) => Ok(Err(failure_v1_5(self.meta.as_ref(), error))),
        }
    }
}

impl interactive_abi_v1_5::openflow::plugin::host_asset::Host for StoreData {
    async fn read(
        &mut self,
        path: String,
        offset: u64,
        max_bytes: u32,
    ) -> wasmtime::Result<Result<interactive_v1_5_types::AssetChunk, interactive_v1_5_types::Failure>>
    {
        match self
            .meta
            .asset_cache
            .read_asset(&self.meta.digest, &path, offset, max_bytes)
        {
            Ok(chunk) => Ok(Ok(asset_chunk_to_v1_5(chunk))),
            Err(error) => Ok(Err(failure_v1_5(self.meta.as_ref(), error))),
        }
    }

    async fn info(
        &mut self,
        path: String,
    ) -> wasmtime::Result<Result<interactive_v1_5_types::AssetInfo, interactive_v1_5_types::Failure>>
    {
        match self.meta.asset_cache.asset_info(&self.meta.digest, &path) {
            Ok(info) => Ok(Ok(asset_info_to_v1_5(info))),
            Err(error) => Ok(Err(failure_v1_5(self.meta.as_ref(), error))),
        }
    }

    async fn list(
        &mut self,
        prefix: String,
        offset: u32,
        limit: u32,
    ) -> wasmtime::Result<Result<interactive_v1_5_types::AssetPage, interactive_v1_5_types::Failure>>
    {
        match self
            .meta
            .asset_cache
            .list_assets(&self.meta.digest, &prefix, offset, limit)
        {
            Ok(page) => Ok(Ok(asset_page_to_v1_5(page))),
            Err(error) => Ok(Err(failure_v1_5(self.meta.as_ref(), error))),
        }
    }
}

impl interactive_abi_v1_5::openflow::plugin::host_workspace::Host for StoreData {
    async fn read_text(
        &mut self,
        path: String,
        offset: u64,
        max_bytes: u32,
    ) -> wasmtime::Result<
        Result<interactive_v1_5_types::WorkspaceTextChunk, interactive_v1_5_types::Failure>,
    > {
        let call = self.require_call()?;
        if !self.meta.scope.grants().workspace_read() {
            return Ok(Err(failure_v1_5(self.meta.as_ref(), permission_denied())));
        }
        let services = self.meta.services.clone();
        match services
            .workspace_read_text(&call, path, offset, max_bytes)
            .await
        {
            Ok(chunk) => Ok(Ok(workspace_text_chunk_to_v1_5(chunk))),
            Err(error) => Ok(Err(failure_v1_5(self.meta.as_ref(), error))),
        }
    }
}

struct RestrictedHostData;

impl HasData for RestrictedHostData {
    type Data<'a> = RestrictedStoreData<'a>;
}

struct RestrictedStoreData<'a> {
    inner: &'a mut StoreData,
}

fn restricted_store_data(data: &mut StoreData) -> RestrictedStoreData<'_> {
    RestrictedStoreData { inner: data }
}

impl RestrictedStoreData<'_> {
    fn denied(&self) -> interactive_v1_5_types::Failure {
        failure_v1_5(self.inner.meta.as_ref(), permission_denied())
    }
}

impl interactive_abi_v1_5::openflow::plugin::host_core::Host for RestrictedStoreData<'_> {
    async fn get_config(
        &mut self,
    ) -> wasmtime::Result<Result<interactive_v1_5_types::Config, interactive_v1_5_types::Failure>>
    {
        <StoreData as interactive_abi_v1_5::openflow::plugin::host_core::Host>::get_config(
            &mut *self.inner,
        )
        .await
    }

    async fn set_config(
        &mut self,
        _expected_revision: String,
        _json: String,
    ) -> wasmtime::Result<Result<interactive_v1_5_types::Config, interactive_v1_5_types::Failure>>
    {
        Ok(Err(self.denied()))
    }
}

impl interactive_abi_v1_5::openflow::plugin::host_node::Host for RestrictedStoreData<'_> {
    async fn read_input(
        &mut self,
        _node: interactive_v1_5_types::NodeLease,
    ) -> wasmtime::Result<
        Result<interactive_v1_5_types::NodeInput, interactive_v1_5_types::Failure>,
    > {
        Ok(Err(self.denied()))
    }

    async fn read_prompt_source(
        &mut self,
        _node: interactive_v1_5_types::NodeLease,
    ) -> wasmtime::Result<
        Result<interactive_v1_5_types::PromptSource, interactive_v1_5_types::Failure>,
    > {
        Ok(Err(self.denied()))
    }

    async fn write_prompt(
        &mut self,
        _node: interactive_v1_5_types::NodeLease,
        _expected_revision: String,
        _prompt: String,
    ) -> wasmtime::Result<Result<String, interactive_v1_5_types::Failure>> {
        Ok(Err(self.denied()))
    }

    async fn set_status(
        &mut self,
        _node: interactive_v1_5_types::NodeLease,
        _label_key: String,
        _cancellable: bool,
    ) -> wasmtime::Result<Result<(), interactive_v1_5_types::Failure>> {
        Ok(Err(self.denied()))
    }

    async fn clear_status(
        &mut self,
        _node: interactive_v1_5_types::NodeLease,
    ) -> wasmtime::Result<Result<(), interactive_v1_5_types::Failure>> {
        Ok(Err(self.denied()))
    }
}

impl interactive_abi_v1_5::openflow::plugin::host_assistant::Host for RestrictedStoreData<'_> {
    async fn sections_changed(
        &mut self,
    ) -> wasmtime::Result<Result<(), interactive_v1_5_types::Failure>> {
        Ok(Err(self.denied()))
    }

    async fn contribution_states(
        &mut self,
    ) -> wasmtime::Result<
        Result<Vec<interactive_v1_5_types::ContributionState>, interactive_v1_5_types::Failure>,
    > {
        <StoreData as interactive_abi_v1_5::openflow::plugin::host_assistant::Host>::contribution_states(
            &mut *self.inner,
        )
        .await
    }

    async fn set_contributions(
        &mut self,
        _kinds: Vec<interactive_v1_5_types::AssistantContribution>,
        _enabled: bool,
    ) -> wasmtime::Result<
        Result<Vec<interactive_v1_5_types::ContributionState>, interactive_v1_5_types::Failure>,
    > {
        Ok(Err(self.denied()))
    }

    async fn read_transcript(
        &mut self,
        query: interactive_v1_5_types::TranscriptQuery,
    ) -> wasmtime::Result<
        Result<interactive_v1_5_types::TranscriptPage, interactive_v1_5_types::Failure>,
    > {
        <StoreData as interactive_abi_v1_5::openflow::plugin::host_assistant::Host>::read_transcript(
            &mut *self.inner,
            query,
        )
        .await
    }

    async fn request_policy(
        &mut self,
        _changes: Vec<interactive_v1_5_types::PolicyChange>,
    ) -> wasmtime::Result<
        Result<interactive_v1_5_types::RuntimeLimits, interactive_v1_5_types::Failure>,
    > {
        Ok(Err(self.denied()))
    }

    async fn set_content_selection(
        &mut self,
        _selection: interactive_v1_5_types::ContentSelection,
    ) -> wasmtime::Result<
        Result<interactive_v1_5_types::ContentSelection, interactive_v1_5_types::Failure>,
    > {
        Ok(Err(self.denied()))
    }

    async fn surfaces_changed(
        &mut self,
    ) -> wasmtime::Result<Result<(), interactive_v1_5_types::Failure>> {
        Ok(Err(self.denied()))
    }
}

fn restricted_interactive_linker_v1_5(
    engine: &Engine,
) -> Result<Linker<StoreData>, PluginError> {
    let mut linker = Linker::<StoreData>::new(engine);
    interactive_abi_v1_5::openflow::plugin::host_kv::add_to_linker::<
        StoreData,
        HasSelf<StoreData>,
    >(&mut linker, |data| data)
    .map_err(|_| capability_unavailable())?;
    interactive_abi_v1_5::openflow::plugin::host_http::add_to_linker::<
        StoreData,
        HasSelf<StoreData>,
    >(&mut linker, |data| data)
    .map_err(|_| capability_unavailable())?;
    interactive_abi_v1_5::openflow::plugin::host_model::add_to_linker::<
        StoreData,
        HasSelf<StoreData>,
    >(&mut linker, |data| data)
    .map_err(|_| capability_unavailable())?;
    interactive_abi_v1_5::openflow::plugin::host_asset::add_to_linker::<
        StoreData,
        HasSelf<StoreData>,
    >(&mut linker, |data| data)
    .map_err(|_| capability_unavailable())?;
    interactive_abi_v1_5::openflow::plugin::host_workspace::add_to_linker::<
        StoreData,
        HasSelf<StoreData>,
    >(&mut linker, |data| data)
    .map_err(|_| capability_unavailable())?;
    interactive_abi_v1_5::openflow::plugin::host_core::add_to_linker::<
        StoreData,
        RestrictedHostData,
    >(&mut linker, restricted_store_data)
    .map_err(|_| capability_unavailable())?;
    interactive_abi_v1_5::openflow::plugin::host_assistant::add_to_linker::<
        StoreData,
        RestrictedHostData,
    >(&mut linker, restricted_store_data)
    .map_err(|_| capability_unavailable())?;
    interactive_abi_v1_5::openflow::plugin::host_node::add_to_linker::<
        StoreData,
        RestrictedHostData,
    >(&mut linker, restricted_store_data)
    .map_err(|_| capability_unavailable())?;
    Ok(linker)
}

const MAX_INSTANCES: usize = 64;
const MAX_TABLES: usize = 32;
const MAX_MEMORIES: usize = 16;

struct MemoryLimiter {
    max_memory_bytes: usize,
    total_bytes: usize,
    previous_bytes: usize,
    total_table_elements: usize,
    previous_table_elements: usize,
    exceeded: Arc<AtomicBool>,
}

impl MemoryLimiter {
    fn new(max_memory_bytes: usize) -> Self {
        Self {
            max_memory_bytes,
            total_bytes: 0,
            previous_bytes: 0,
            total_table_elements: 0,
            previous_table_elements: 0,
            exceeded: Arc::new(AtomicBool::new(false)),
        }
    }

    fn exceeded(&self) -> bool {
        self.exceeded.load(Ordering::Relaxed)
    }
}

impl ResourceLimiter for MemoryLimiter {
    fn memory_growing(
        &mut self,
        current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        let total = self
            .total_bytes
            .saturating_sub(current)
            .saturating_add(desired);
        if desired > self.max_memory_bytes || total > self.max_memory_bytes {
            self.exceeded.store(true, Ordering::Relaxed);
            return Ok(false);
        }
        self.previous_bytes = self.total_bytes;
        self.total_bytes = total;
        Ok(true)
    }

    fn memory_grow_failed(&mut self, _error: wasmtime::Error) -> wasmtime::Result<()> {
        self.total_bytes = self.previous_bytes;
        self.exceeded.store(true, Ordering::Relaxed);
        Ok(())
    }

    fn table_growing(
        &mut self,
        current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        let total = self
            .total_table_elements
            .saturating_sub(current)
            .saturating_add(desired);
        if desired > MAX_TABLE_ELEMENTS || total > MAX_TABLE_ELEMENTS {
            self.exceeded.store(true, Ordering::Relaxed);
            return Ok(false);
        }
        self.previous_table_elements = self.total_table_elements;
        self.total_table_elements = total;
        Ok(true)
    }

    fn table_grow_failed(&mut self, _error: wasmtime::Error) -> wasmtime::Result<()> {
        self.total_table_elements = self.previous_table_elements;
        self.exceeded.store(true, Ordering::Relaxed);
        Ok(())
    }

    fn instances(&self) -> usize {
        MAX_INSTANCES
    }

    fn tables(&self) -> usize {
        MAX_TABLES
    }

    fn memories(&self) -> usize {
        MAX_MEMORIES
    }
}

struct EpochTicker {
    cancel: CancellationToken,
    task: JoinHandle<()>,
}

impl EpochTicker {
    fn spawn(engine: &Engine, runtime: &tokio::runtime::Handle, tick: Duration) -> Self {
        let cancel = CancellationToken::new();
        let token = cancel.clone();
        let engine = engine.clone();
        let task = runtime.spawn(async move {
            let mut interval = tokio::time::interval(tick);
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tokio::select! {
                    () = token.cancelled() => break,
                    _ = interval.tick() => engine.increment_epoch(),
                }
            }
        });
        Self { cancel, task }
    }
}

impl Drop for EpochTicker {
    fn drop(&mut self) {
        self.cancel.cancel();
        self.task.abort();
    }
}

fn interactive_failure(failure: interactive_abi::openflow::plugin::types::Failure) -> GuestFailure {
    GuestFailure {
        code: failure.code,
        detail_key: failure.detail_key,
    }
}

fn interactive_v1_3_failure(
    failure: interactive_abi_v1_3::openflow::plugin::types::Failure,
) -> GuestFailure {
    GuestFailure {
        code: failure.code,
        detail_key: failure.detail_key,
    }
}

fn media_failure(failure: media_abi::openflow::plugin::types::Failure) -> GuestFailure {
    GuestFailure {
        code: failure.code,
        detail_key: failure.detail_key,
    }
}

fn media_v1_1_failure(failure: media_abi_v1_1::openflow::plugin::types::Failure) -> GuestFailure {
    GuestFailure {
        code: failure.code,
        detail_key: failure.detail_key,
    }
}

fn media_v1_2_failure(failure: media_abi_v1_2::openflow::plugin::types::Failure) -> GuestFailure {
    GuestFailure {
        code: failure.code,
        detail_key: failure.detail_key,
    }
}

fn provider_domain_code(code: &str) -> Option<String> {
    PROVIDER_DOMAIN_CODES
        .contains(&code)
        .then(|| code.to_owned())
}

fn guest_failure(meta: &PluginMeta, failure: GuestFailure) -> PluginError {
    if meta.manifest.world() == PluginWorld::MediaProvider
        && meta.manifest.wit_version() >= &Version::new(1, 1, 0)
        && let Some(domain) = provider_domain_code(&failure.code)
    {
        let mut error = PluginError::new(PluginErrorCode::Trap).with_domain_code(domain);
        if let Some(detail_key) = failure.detail_key {
            let permitted = meta.localization.translate("en", &detail_key).is_some();
            if permitted {
                error = error.with_detail_key(detail_key);
            }
        }
        return error;
    }
    let code = PluginErrorCode::from_stable_str(&failure.code)
        .or_else(|| PluginErrorCode::from_stable_str(&format!("plugins.{}", failure.code)))
        .unwrap_or(PluginErrorCode::Trap);
    let mut error = PluginError::new(code);
    if let Some(detail_key) = failure.detail_key {
        let permitted = meta.localization.translate("en", &detail_key).is_some();
        if permitted {
            error = error.with_detail_key(detail_key);
        }
    }
    error
}

fn classify_call_error(error: &wasmtime::Error, call: &CallContext, exceeded: bool) -> PluginError {
    if exceeded {
        return resource_limit();
    }
    if let Some(trap) = error.downcast_ref::<Trap>() {
        return match trap {
            Trap::OutOfFuel => resource_limit(),
            Trap::Interrupt => {
                if call.cancellation().is_cancelled() {
                    cancelled_error()
                } else if call_deadline_reached(call) {
                    timeout_error()
                } else {
                    trap_error()
                }
            }
            _ => trap_error(),
        };
    }
    trap_error()
}

fn serialize_ui_event(event: &UiEvent) -> Result<String, PluginError> {
    let value = match event.value() {
        UiEventValue::Null => serde_json::Value::Null,
        UiEventValue::Bool(value) => serde_json::Value::Bool(*value),
        UiEventValue::Text(value) => serde_json::Value::String(value.clone()),
    };
    let kind = match event.kind() {
        UiEventKind::Click => "click",
        UiEventKind::Commit => "commit",
    };
    serde_json::to_string(&serde_json::json!({
        "revision": event.revision(),
        "id": event.id().as_str(),
        "kind": kind,
        "value": value,
    }))
    .map_err(|_| PluginError::new(PluginErrorCode::InvalidUi))
}

fn interactive_media_type(
    media_type: PluginMediaType,
) -> interactive_abi::openflow::plugin::types::MediaType {
    match media_type {
        PluginMediaType::Image => interactive_abi::openflow::plugin::types::MediaType::Image,
        PluginMediaType::Video => interactive_abi::openflow::plugin::types::MediaType::Video,
        PluginMediaType::Audio => interactive_abi::openflow::plugin::types::MediaType::Audio,
    }
}

fn interactive_v1_3_media_type(
    media_type: PluginMediaType,
) -> interactive_abi_v1_3::openflow::plugin::types::MediaType {
    match media_type {
        PluginMediaType::Image => interactive_abi_v1_3::openflow::plugin::types::MediaType::Image,
        PluginMediaType::Video => interactive_abi_v1_3::openflow::plugin::types::MediaType::Video,
        PluginMediaType::Audio => interactive_abi_v1_3::openflow::plugin::types::MediaType::Audio,
    }
}

fn media_media_type(media_type: PluginMediaType) -> media_abi::openflow::plugin::types::MediaType {
    match media_type {
        PluginMediaType::Image => media_abi::openflow::plugin::types::MediaType::Image,
        PluginMediaType::Video => media_abi::openflow::plugin::types::MediaType::Video,
        PluginMediaType::Audio => media_abi::openflow::plugin::types::MediaType::Audio,
    }
}

fn media_media_type_from_wit(
    media_type: media_abi::openflow::plugin::types::MediaType,
) -> PluginMediaType {
    match media_type {
        media_abi::openflow::plugin::types::MediaType::Image => PluginMediaType::Image,
        media_abi::openflow::plugin::types::MediaType::Video => PluginMediaType::Video,
        media_abi::openflow::plugin::types::MediaType::Audio => PluginMediaType::Audio,
    }
}

fn media_v1_1_media_type(
    media_type: PluginMediaType,
) -> media_abi_v1_1::openflow::plugin::types::MediaType {
    match media_type {
        PluginMediaType::Image => media_abi_v1_1::openflow::plugin::types::MediaType::Image,
        PluginMediaType::Video => media_abi_v1_1::openflow::plugin::types::MediaType::Video,
        PluginMediaType::Audio => media_abi_v1_1::openflow::plugin::types::MediaType::Audio,
    }
}

fn media_v1_1_media_type_from_wit(
    media_type: media_abi_v1_1::openflow::plugin::types::MediaType,
) -> PluginMediaType {
    match media_type {
        media_abi_v1_1::openflow::plugin::types::MediaType::Image => PluginMediaType::Image,
        media_abi_v1_1::openflow::plugin::types::MediaType::Video => PluginMediaType::Video,
        media_abi_v1_1::openflow::plugin::types::MediaType::Audio => PluginMediaType::Audio,
    }
}

fn media_v1_2_media_type(
    media_type: PluginMediaType,
) -> media_abi_v1_2::openflow::plugin::types::MediaType {
    match media_type {
        PluginMediaType::Image => media_abi_v1_2::openflow::plugin::types::MediaType::Image,
        PluginMediaType::Video => media_abi_v1_2::openflow::plugin::types::MediaType::Video,
        PluginMediaType::Audio => media_abi_v1_2::openflow::plugin::types::MediaType::Audio,
    }
}

fn media_v1_2_media_type_from_wit(
    media_type: media_abi_v1_2::openflow::plugin::types::MediaType,
) -> PluginMediaType {
    match media_type {
        media_abi_v1_2::openflow::plugin::types::MediaType::Image => PluginMediaType::Image,
        media_abi_v1_2::openflow::plugin::types::MediaType::Video => PluginMediaType::Video,
        media_abi_v1_2::openflow::plugin::types::MediaType::Audio => PluginMediaType::Audio,
    }
}

fn interactive_host_event(event: HostEvent) -> interactive_abi::openflow::plugin::types::HostEvent {
    match event {
        HostEvent::NodeCancelled(lease) => {
            interactive_abi::openflow::plugin::types::HostEvent::NodeCancelled(
                interactive_abi::openflow::plugin::types::NodeLease {
                    token: lease.token().to_owned(),
                },
            )
        }
        HostEvent::DownloadCompleted(download) => {
            interactive_abi::openflow::plugin::types::HostEvent::DownloadCompleted(
                interactive_abi::openflow::plugin::types::DownloadReady {
                    capture: interactive_abi::openflow::plugin::types::CaptureLease {
                        token: download.capture().token().to_owned(),
                    },
                    download: interactive_abi::openflow::plugin::types::DownloadHandle {
                        token: download.download().token().to_owned(),
                    },
                    media_type: interactive_media_type(download.media_type()),
                    size_bytes: download.size_bytes(),
                },
            )
        }
        HostEvent::BrowserClosed => {
            interactive_abi::openflow::plugin::types::HostEvent::BrowserClosed
        }
    }
}

fn interactive_host_event_v1_3(
    event: HostEvent,
) -> interactive_abi_v1_3::openflow::plugin::types::HostEvent {
    match event {
        HostEvent::NodeCancelled(lease) => {
            interactive_abi_v1_3::openflow::plugin::types::HostEvent::NodeCancelled(
                interactive_abi_v1_3::openflow::plugin::types::NodeLease {
                    token: lease.token().to_owned(),
                },
            )
        }
        HostEvent::DownloadCompleted(download) => {
            interactive_abi_v1_3::openflow::plugin::types::HostEvent::DownloadCompleted(
                interactive_abi_v1_3::openflow::plugin::types::DownloadReady {
                    capture: interactive_abi_v1_3::openflow::plugin::types::CaptureLease {
                        token: download.capture().token().to_owned(),
                    },
                    download: interactive_abi_v1_3::openflow::plugin::types::DownloadHandle {
                        token: download.download().token().to_owned(),
                    },
                    media_type: interactive_v1_3_media_type(download.media_type()),
                    size_bytes: download.size_bytes(),
                },
            )
        }
        HostEvent::BrowserClosed => {
            interactive_abi_v1_3::openflow::plugin::types::HostEvent::BrowserClosed
        }
    }
}

fn media_host_event(event: &HostEvent) -> media_abi::openflow::plugin::types::HostEvent {
    match event {
        HostEvent::NodeCancelled(lease) => {
            media_abi::openflow::plugin::types::HostEvent::NodeCancelled(
                media_abi::openflow::plugin::types::NodeLease {
                    token: lease.token().to_owned(),
                },
            )
        }
        HostEvent::DownloadCompleted(download) => {
            media_abi::openflow::plugin::types::HostEvent::DownloadCompleted(
                media_abi::openflow::plugin::types::DownloadReady {
                    capture: media_abi::openflow::plugin::types::CaptureLease {
                        token: download.capture().token().to_owned(),
                    },
                    download: media_abi::openflow::plugin::types::DownloadHandle {
                        token: download.download().token().to_owned(),
                    },
                    media_type: media_media_type(download.media_type()),
                    size_bytes: download.size_bytes(),
                },
            )
        }
        HostEvent::BrowserClosed => media_abi::openflow::plugin::types::HostEvent::BrowserClosed,
    }
}

fn media_host_event_v1_1(event: &HostEvent) -> media_abi_v1_1::openflow::plugin::types::HostEvent {
    match event {
        HostEvent::NodeCancelled(lease) => {
            media_abi_v1_1::openflow::plugin::types::HostEvent::NodeCancelled(
                media_abi_v1_1::openflow::plugin::types::NodeLease {
                    token: lease.token().to_owned(),
                },
            )
        }
        HostEvent::DownloadCompleted(download) => {
            media_abi_v1_1::openflow::plugin::types::HostEvent::DownloadCompleted(
                media_abi_v1_1::openflow::plugin::types::DownloadReady {
                    capture: media_abi_v1_1::openflow::plugin::types::CaptureLease {
                        token: download.capture().token().to_owned(),
                    },
                    download: media_abi_v1_1::openflow::plugin::types::DownloadHandle {
                        token: download.download().token().to_owned(),
                    },
                    media_type: media_v1_1_media_type(download.media_type()),
                    size_bytes: download.size_bytes(),
                },
            )
        }
        HostEvent::BrowserClosed => {
            media_abi_v1_1::openflow::plugin::types::HostEvent::BrowserClosed
        }
    }
}

fn media_host_event_v1_2(event: &HostEvent) -> media_abi_v1_2::openflow::plugin::types::HostEvent {
    match event {
        HostEvent::NodeCancelled(lease) => {
            media_abi_v1_2::openflow::plugin::types::HostEvent::NodeCancelled(
                media_abi_v1_2::openflow::plugin::types::NodeLease {
                    token: lease.token().to_owned(),
                },
            )
        }
        HostEvent::DownloadCompleted(download) => {
            media_abi_v1_2::openflow::plugin::types::HostEvent::DownloadCompleted(
                media_abi_v1_2::openflow::plugin::types::DownloadReady {
                    capture: media_abi_v1_2::openflow::plugin::types::CaptureLease {
                        token: download.capture().token().to_owned(),
                    },
                    download: media_abi_v1_2::openflow::plugin::types::DownloadHandle {
                        token: download.download().token().to_owned(),
                    },
                    media_type: media_v1_2_media_type(download.media_type()),
                    size_bytes: download.size_bytes(),
                },
            )
        }
        HostEvent::BrowserClosed => {
            media_abi_v1_2::openflow::plugin::types::HostEvent::BrowserClosed
        }
    }
}

fn browser_failure(failure: browser_abi::openflow::plugin::types::Failure) -> GuestFailure {
    GuestFailure {
        code: failure.code,
        detail_key: failure.detail_key,
    }
}

fn browser_media_type(
    media_type: PluginMediaType,
) -> browser_abi::openflow::plugin::types::MediaType {
    match media_type {
        PluginMediaType::Image => browser_abi::openflow::plugin::types::MediaType::Image,
        PluginMediaType::Video => browser_abi::openflow::plugin::types::MediaType::Video,
        PluginMediaType::Audio => browser_abi::openflow::plugin::types::MediaType::Audio,
    }
}

fn browser_host_event(event: HostEvent) -> browser_abi::openflow::plugin::types::HostEvent {
    match event {
        HostEvent::NodeCancelled(lease) => {
            browser_abi::openflow::plugin::types::HostEvent::NodeCancelled(
                browser_abi::openflow::plugin::types::NodeLease {
                    token: lease.token().to_owned(),
                },
            )
        }
        HostEvent::DownloadCompleted(download) => {
            browser_abi::openflow::plugin::types::HostEvent::DownloadCompleted(
                browser_abi::openflow::plugin::types::DownloadReady {
                    capture: browser_abi::openflow::plugin::types::CaptureLease {
                        token: download.capture().token().to_owned(),
                    },
                    download: browser_abi::openflow::plugin::types::DownloadHandle {
                        token: download.download().token().to_owned(),
                    },
                    media_type: browser_media_type(download.media_type()),
                    size_bytes: download.size_bytes(),
                },
            )
        }
        HostEvent::BrowserClosed => browser_abi::openflow::plugin::types::HostEvent::BrowserClosed,
    }
}

fn provider_catalog(
    catalog: media_abi::exports::openflow::plugin::guest_media_provider::Catalog,
) -> ProviderCatalog {
    let mappings = catalog
        .legacy_mappings
        .into_iter()
        .map(|mapping| {
            let mut mapped = LegacyMapping::new(mapping.format_id, mapping.media_type_key);
            if let Some(key) = mapping.remote_id_key {
                mapped = mapped.with_remote_id_key(key);
            }
            if let Some(key) = mapping.model_key {
                mapped = mapped.with_model_key(key);
            }
            mapped
        })
        .collect();
    ProviderCatalog::new(
        catalog.descriptor_json,
        catalog.model_schemas_json,
        mappings,
    )
}

fn provider_catalog_v1_1(
    catalog: media_abi_v1_1::exports::openflow::plugin::guest_media_provider::Catalog,
) -> ProviderCatalog {
    let mappings = catalog
        .legacy_mappings
        .into_iter()
        .map(|mapping| {
            let mut mapped = LegacyMapping::new(mapping.format_id, mapping.media_type_key);
            if let Some(key) = mapping.remote_id_key {
                mapped = mapped.with_remote_id_key(key);
            }
            if let Some(key) = mapping.model_key {
                mapped = mapped.with_model_key(key);
            }
            mapped
        })
        .collect();
    ProviderCatalog::new(
        catalog.descriptor_json,
        catalog.model_schemas_json,
        mappings,
    )
}

fn provider_catalog_v1_2(
    catalog: media_abi_v1_2::exports::openflow::plugin::guest_media_provider::Catalog,
) -> ProviderCatalog {
    let mappings = catalog
        .legacy_mappings
        .into_iter()
        .map(|mapping| {
            let mut mapped = LegacyMapping::new(mapping.format_id, mapping.media_type_key);
            if let Some(key) = mapping.remote_id_key {
                mapped = mapped.with_remote_id_key(key);
            }
            if let Some(key) = mapping.model_key {
                mapped = mapped.with_model_key(key);
            }
            mapped
        })
        .collect();
    ProviderCatalog::new(
        catalog.descriptor_json,
        catalog.model_schemas_json,
        mappings,
    )
}

fn media_generate_request(
    request: &ProviderGenerateRequest,
) -> media_abi::exports::openflow::plugin::guest_media_provider::GenerateRequest {
    media_abi::exports::openflow::plugin::guest_media_provider::GenerateRequest {
        model_id: request.model_id.clone(),
        media_type: media_media_type(request.media_type),
        prompt: request.prompt.clone(),
        negative_prompt: request.negative_prompt.clone(),
        mode: request.mode.clone(),
        parameters_json: request.parameters_json.clone(),
        references: request
            .references
            .iter()
            .map(|reference| media_abi::openflow::plugin::types::Reference {
                role: reference.role.clone(),
                media: media_abi::openflow::plugin::types::MediaHandle {
                    token: reference.media.token().to_owned(),
                },
                media_type: media_media_type(reference.media_type),
            })
            .collect(),
        reference_order: request.reference_order.clone(),
    }
}

fn media_generate_request_v1_1(
    request: &ProviderGenerateRequest,
) -> media_abi_v1_1::exports::openflow::plugin::guest_media_provider::GenerateRequest {
    media_abi_v1_1::exports::openflow::plugin::guest_media_provider::GenerateRequest {
        model_id: request.model_id.clone(),
        media_type: media_v1_1_media_type(request.media_type),
        prompt: request.prompt.clone(),
        negative_prompt: request.negative_prompt.clone(),
        mode: request.mode.clone(),
        parameters_json: request.parameters_json.clone(),
        references: request
            .references
            .iter()
            .map(
                |reference| media_abi_v1_1::openflow::plugin::types::Reference {
                    role: reference.role.clone(),
                    media: media_abi_v1_1::openflow::plugin::types::MediaHandle {
                        token: reference.media.token().to_owned(),
                    },
                    media_type: media_v1_1_media_type(reference.media_type),
                },
            )
            .collect(),
        reference_order: request.reference_order.clone(),
    }
}

fn media_generate_request_v1_2(
    request: &ProviderGenerateRequest,
) -> media_abi_v1_2::exports::openflow::plugin::guest_media_provider::GenerateRequest {
    media_abi_v1_2::exports::openflow::plugin::guest_media_provider::GenerateRequest {
        model_id: request.model_id.clone(),
        media_type: media_v1_2_media_type(request.media_type),
        prompt: request.prompt.clone(),
        negative_prompt: request.negative_prompt.clone(),
        mode: request.mode.clone(),
        parameters_json: request.parameters_json.clone(),
        references: request
            .references
            .iter()
            .map(
                |reference| media_abi_v1_2::openflow::plugin::types::Reference {
                    role: reference.role.clone(),
                    media: media_abi_v1_2::openflow::plugin::types::MediaHandle {
                        token: reference.media.token().to_owned(),
                    },
                    media_type: media_v1_2_media_type(reference.media_type),
                },
            )
            .collect(),
        reference_order: request.reference_order.clone(),
    }
}

fn media_task_data(
    task: &ProviderTaskData,
) -> media_abi::exports::openflow::plugin::guest_media_provider::TaskData {
    media_abi::exports::openflow::plugin::guest_media_provider::TaskData {
        remote_id: task.remote_id.clone(),
        extra_json: task.extra_json.clone(),
    }
}

fn media_task_data_v1_1(
    task: &ProviderTaskData,
) -> media_abi_v1_1::exports::openflow::plugin::guest_media_provider::TaskData {
    media_abi_v1_1::exports::openflow::plugin::guest_media_provider::TaskData {
        remote_id: task.remote_id.clone(),
        extra_json: task.extra_json.clone(),
    }
}

fn media_task_data_v1_2(
    task: &ProviderTaskData,
) -> media_abi_v1_2::exports::openflow::plugin::guest_media_provider::TaskData {
    media_abi_v1_2::exports::openflow::plugin::guest_media_provider::TaskData {
        remote_id: task.remote_id.clone(),
        extra_json: task.extra_json.clone(),
    }
}

fn media_price_request(
    request: &ProviderPriceRequest,
) -> media_abi::exports::openflow::plugin::guest_media_provider::PriceRequest {
    media_abi::exports::openflow::plugin::guest_media_provider::PriceRequest {
        model_id: request.model_id.clone(),
        media_type: request.media_type.map(media_media_type),
        parameters_json: request.parameters_json.clone(),
        reference_metadata_json: request.reference_metadata_json.clone(),
    }
}

fn media_price_request_v1_1(
    request: &ProviderPriceRequest,
) -> media_abi_v1_1::exports::openflow::plugin::guest_media_provider::PriceRequest {
    media_abi_v1_1::exports::openflow::plugin::guest_media_provider::PriceRequest {
        model_id: request.model_id.clone(),
        media_type: request.media_type.map(media_v1_1_media_type),
        parameters_json: request.parameters_json.clone(),
        reference_metadata_json: request.reference_metadata_json.clone(),
    }
}

fn media_price_request_v1_2(
    request: &ProviderPriceRequest,
) -> media_abi_v1_2::exports::openflow::plugin::guest_media_provider::PriceRequest {
    media_abi_v1_2::exports::openflow::plugin::guest_media_provider::PriceRequest {
        model_id: request.model_id.clone(),
        media_type: request.media_type.map(media_v1_2_media_type),
        parameters_json: request.parameters_json.clone(),
        reference_metadata_json: request.reference_metadata_json.clone(),
    }
}

fn media_submission(
    submission: media_abi::exports::openflow::plugin::guest_media_provider::Submission,
) -> MediaSubmission {
    match submission {
        media_abi::exports::openflow::plugin::guest_media_provider::Submission::Pending(task) => {
            MediaSubmission::Pending(ProviderTaskData::new(task.remote_id, task.extra_json))
        }
        media_abi::exports::openflow::plugin::guest_media_provider::Submission::Completed(
            artifacts,
        ) => MediaSubmission::Completed(artifacts.into_iter().map(media_artifact).collect()),
    }
}

fn media_submission_v1_1(
    submission: media_abi_v1_1::exports::openflow::plugin::guest_media_provider::Submission,
) -> MediaSubmission {
    match submission {
        media_abi_v1_1::exports::openflow::plugin::guest_media_provider::Submission::Pending(
            task,
        ) => MediaSubmission::Pending(ProviderTaskData::new(task.remote_id, task.extra_json)),
        media_abi_v1_1::exports::openflow::plugin::guest_media_provider::Submission::Completed(
            artifacts,
        ) => MediaSubmission::Completed(artifacts.into_iter().map(media_artifact_v1_1).collect()),
    }
}

fn media_submission_v1_2(
    submission: media_abi_v1_2::exports::openflow::plugin::guest_media_provider::Submission,
) -> MediaSubmission {
    match submission {
        media_abi_v1_2::exports::openflow::plugin::guest_media_provider::Submission::Pending(
            task,
        ) => MediaSubmission::Pending(ProviderTaskData::new(task.remote_id, task.extra_json)),
        media_abi_v1_2::exports::openflow::plugin::guest_media_provider::Submission::Deferred(
            after,
        ) => MediaSubmission::Deferred(after),
        media_abi_v1_2::exports::openflow::plugin::guest_media_provider::Submission::Completed(
            artifacts,
        ) => MediaSubmission::Completed(artifacts.into_iter().map(media_artifact_v1_2).collect()),
    }
}

fn media_artifact(
    artifact: media_abi::exports::openflow::plugin::guest_media_provider::Artifact,
) -> MediaArtifact {
    match artifact {
        media_abi::exports::openflow::plugin::guest_media_provider::Artifact::Remote(remote) => {
            MediaArtifact::Remote {
                url: remote.url,
                expires_at_unix_ms: remote.expires_at_unix_ms,
            }
        }
        media_abi::exports::openflow::plugin::guest_media_provider::Artifact::Inline(inline) => {
            MediaArtifact::Inline {
                media_type: media_media_type_from_wit(inline.media_type),
                bytes: inline.bytes,
            }
        }
    }
}

fn media_artifact_v1_1(
    artifact: media_abi_v1_1::exports::openflow::plugin::guest_media_provider::Artifact,
) -> MediaArtifact {
    match artifact {
        media_abi_v1_1::exports::openflow::plugin::guest_media_provider::Artifact::Remote(
            remote,
        ) => MediaArtifact::Remote {
            url: remote.url,
            expires_at_unix_ms: remote.expires_at_unix_ms,
        },
        media_abi_v1_1::exports::openflow::plugin::guest_media_provider::Artifact::Inline(
            inline,
        ) => MediaArtifact::Inline {
            media_type: media_v1_1_media_type_from_wit(inline.media_type),
            bytes: inline.bytes,
        },
        media_abi_v1_1::exports::openflow::plugin::guest_media_provider::Artifact::Staged(
            staged,
        ) => MediaArtifact::Staged {
            token: staged.staging.token,
        },
    }
}

fn media_artifact_v1_2(
    artifact: media_abi_v1_2::exports::openflow::plugin::guest_media_provider::Artifact,
) -> MediaArtifact {
    match artifact {
        media_abi_v1_2::exports::openflow::plugin::guest_media_provider::Artifact::Remote(
            remote,
        ) => MediaArtifact::Remote {
            url: remote.url,
            expires_at_unix_ms: remote.expires_at_unix_ms,
        },
        media_abi_v1_2::exports::openflow::plugin::guest_media_provider::Artifact::Inline(
            inline,
        ) => MediaArtifact::Inline {
            media_type: media_v1_2_media_type_from_wit(inline.media_type),
            bytes: inline.bytes,
        },
        media_abi_v1_2::exports::openflow::plugin::guest_media_provider::Artifact::Staged(
            staged,
        ) => MediaArtifact::Staged {
            token: staged.staging.token,
        },
    }
}

fn media_poll(poll: media_abi::exports::openflow::plugin::guest_media_provider::Poll) -> MediaPoll {
    match poll {
        media_abi::exports::openflow::plugin::guest_media_provider::Poll::Waiting(progress) => {
            MediaPoll::Waiting(progress)
        }
        media_abi::exports::openflow::plugin::guest_media_provider::Poll::Completed(artifacts) => {
            MediaPoll::Completed(artifacts.into_iter().map(media_artifact).collect())
        }
        media_abi::exports::openflow::plugin::guest_media_provider::Poll::Failed => {
            MediaPoll::Failed
        }
        media_abi::exports::openflow::plugin::guest_media_provider::Poll::Cancelled => {
            MediaPoll::Cancelled
        }
    }
}

fn media_poll_v1_1(
    poll: media_abi_v1_1::exports::openflow::plugin::guest_media_provider::Poll,
) -> MediaPoll {
    match poll {
        media_abi_v1_1::exports::openflow::plugin::guest_media_provider::Poll::Waiting(
            progress,
        ) => MediaPoll::Waiting(progress),
        media_abi_v1_1::exports::openflow::plugin::guest_media_provider::Poll::Completed(
            artifacts,
        ) => MediaPoll::Completed(artifacts.into_iter().map(media_artifact_v1_1).collect()),
        media_abi_v1_1::exports::openflow::plugin::guest_media_provider::Poll::Failed => {
            MediaPoll::Failed
        }
        media_abi_v1_1::exports::openflow::plugin::guest_media_provider::Poll::Cancelled => {
            MediaPoll::Cancelled
        }
    }
}

fn media_poll_v1_2(
    poll: media_abi_v1_2::exports::openflow::plugin::guest_media_provider::Poll,
) -> MediaPoll {
    match poll {
        media_abi_v1_2::exports::openflow::plugin::guest_media_provider::Poll::Waiting(
            progress,
        ) => MediaPoll::Waiting(progress),
        media_abi_v1_2::exports::openflow::plugin::guest_media_provider::Poll::Completed(
            artifacts,
        ) => MediaPoll::Completed(artifacts.into_iter().map(media_artifact_v1_2).collect()),
        media_abi_v1_2::exports::openflow::plugin::guest_media_provider::Poll::Failed => {
            MediaPoll::Failed
        }
        media_abi_v1_2::exports::openflow::plugin::guest_media_provider::Poll::Cancelled => {
            MediaPoll::Cancelled
        }
    }
}

fn media_cancel_outcome(
    outcome: media_abi::exports::openflow::plugin::guest_media_provider::CancelOutcome,
) -> ProviderCancelOutcome {
    match outcome {
        media_abi::exports::openflow::plugin::guest_media_provider::CancelOutcome::Cancelled => {
            ProviderCancelOutcome::Cancelled
        }
        media_abi::exports::openflow::plugin::guest_media_provider::CancelOutcome::AlreadyFinished => {
            ProviderCancelOutcome::AlreadyFinished
        }
        media_abi::exports::openflow::plugin::guest_media_provider::CancelOutcome::Unsupported => {
            ProviderCancelOutcome::Unsupported
        }
        media_abi::exports::openflow::plugin::guest_media_provider::CancelOutcome::Unconfirmed => {
            ProviderCancelOutcome::Unconfirmed
        }
    }
}

fn media_cancel_outcome_v1_1(
    outcome: media_abi_v1_1::exports::openflow::plugin::guest_media_provider::CancelOutcome,
) -> ProviderCancelOutcome {
    match outcome {
        media_abi_v1_1::exports::openflow::plugin::guest_media_provider::CancelOutcome::Cancelled => {
            ProviderCancelOutcome::Cancelled
        }
        media_abi_v1_1::exports::openflow::plugin::guest_media_provider::CancelOutcome::AlreadyFinished => {
            ProviderCancelOutcome::AlreadyFinished
        }
        media_abi_v1_1::exports::openflow::plugin::guest_media_provider::CancelOutcome::Unsupported => {
            ProviderCancelOutcome::Unsupported
        }
        media_abi_v1_1::exports::openflow::plugin::guest_media_provider::CancelOutcome::Unconfirmed => {
            ProviderCancelOutcome::Unconfirmed
        }
    }
}

fn media_cancel_outcome_v1_2(
    outcome: media_abi_v1_2::exports::openflow::plugin::guest_media_provider::CancelOutcome,
) -> ProviderCancelOutcome {
    match outcome {
        media_abi_v1_2::exports::openflow::plugin::guest_media_provider::CancelOutcome::Cancelled => {
            ProviderCancelOutcome::Cancelled
        }
        media_abi_v1_2::exports::openflow::plugin::guest_media_provider::CancelOutcome::AlreadyFinished => {
            ProviderCancelOutcome::AlreadyFinished
        }
        media_abi_v1_2::exports::openflow::plugin::guest_media_provider::CancelOutcome::Unsupported => {
            ProviderCancelOutcome::Unsupported
        }
        media_abi_v1_2::exports::openflow::plugin::guest_media_provider::CancelOutcome::Unconfirmed => {
            ProviderCancelOutcome::Unconfirmed
        }
    }
}

fn resolve_media_artifact(
    artifact: MediaArtifact,
    staging: &HashMap<String, StagingFile>,
) -> Result<ProviderArtifact, PluginError> {
    match artifact {
        MediaArtifact::Remote {
            url,
            expires_at_unix_ms,
        } => Ok(ProviderArtifact::Remote {
            url,
            expires_at_unix_ms,
        }),
        MediaArtifact::Inline { media_type, bytes } => {
            Ok(ProviderArtifact::Inline { media_type, bytes })
        }
        MediaArtifact::Staged { token } => match staging.get(&token) {
            Some(file) => Ok(ProviderArtifact::Staged {
                staging: file.clone(),
            }),
            None => Err(stale_handle().with_domain_code("providers.task_failed")),
        },
    }
}

fn resolve_media_submission(
    submission: MediaSubmission,
    staging: &HashMap<String, StagingFile>,
) -> Result<ProviderSubmission, PluginError> {
    match submission {
        MediaSubmission::Pending(task) => Ok(ProviderSubmission::Pending(task)),
        MediaSubmission::Deferred(after) => Ok(ProviderSubmission::Deferred(after)),
        MediaSubmission::Completed(artifacts) => Ok(ProviderSubmission::Completed(
            artifacts
                .into_iter()
                .map(|artifact| resolve_media_artifact(artifact, staging))
                .collect::<Result<Vec<_>, _>>()?,
        )),
    }
}

fn resolve_media_poll(
    poll: MediaPoll,
    staging: &HashMap<String, StagingFile>,
) -> Result<ProviderPoll, PluginError> {
    match poll {
        MediaPoll::Waiting(progress) => Ok(ProviderPoll::Waiting(progress)),
        MediaPoll::Completed(artifacts) => Ok(ProviderPoll::Completed(
            artifacts
                .into_iter()
                .map(|artifact| resolve_media_artifact(artifact, staging))
                .collect::<Result<Vec<_>, _>>()?,
        )),
        MediaPoll::Failed => Ok(ProviderPoll::Failed),
        MediaPoll::Cancelled => Ok(ProviderPoll::Cancelled),
    }
}

const MAX_SECTION_NAME_CHARS: usize = 64;
const MAX_REWRITE_CHARS: usize = 100_000;
const MAX_REJECT_REASON_CHARS: usize = 500;
const MAX_ADD_CONTEXT_BYTES: usize = 8 * 1024;
const MAX_INSERT_TEXT_CHARS: usize = 100_000;
const MAX_TOAST_CHARS: usize = 200;
const MAX_TOOL_OUTPUT_BYTES: usize = 64 * 1024;
const TOOL_OUTPUT_TRUNCATED_MARKER: &str = "已截断";

fn role_allows_purpose(role: PluginInstanceRole, purpose: CallPurpose) -> bool {
    match role {
        PluginInstanceRole::Main => !matches!(
            purpose,
            CallPurpose::AssistantPrompt
                | CallPurpose::AssistantBeforeTurn
                | CallPurpose::AssistantAfterReply
                | CallPurpose::AssistantPromptLayout
                | CallPurpose::AssistantHook
                | CallPurpose::AssistantRuntime
        ),
        PluginInstanceRole::Hook => matches!(
            purpose,
            CallPurpose::AssistantPrompt
                | CallPurpose::AssistantBeforeTurn
                | CallPurpose::AssistantAfterReply
                | CallPurpose::AssistantHook
        ),
        PluginInstanceRole::Runtime => matches!(
            purpose,
            CallPurpose::AssistantPromptLayout | CallPurpose::AssistantRuntime
        ),
    }
}

fn guest_failure_capability_unavailable() -> GuestFailure {
    GuestFailure {
        code: PluginErrorCode::CapabilityUnavailable.as_str().to_owned(),
        detail_key: None,
    }
}

fn interactive_v1_4_failure(failure: assistant_types_abi::Failure) -> GuestFailure {
    GuestFailure {
        code: failure.code,
        detail_key: failure.detail_key,
    }
}

fn interactive_v1_4_media_type(
    media_type: PluginMediaType,
) -> interactive_abi_v1_4::openflow::plugin::types::MediaType {
    match media_type {
        PluginMediaType::Image => interactive_abi_v1_4::openflow::plugin::types::MediaType::Image,
        PluginMediaType::Video => interactive_abi_v1_4::openflow::plugin::types::MediaType::Video,
        PluginMediaType::Audio => interactive_abi_v1_4::openflow::plugin::types::MediaType::Audio,
    }
}

fn interactive_host_event_v1_4(
    event: HostEvent,
) -> interactive_abi_v1_4::openflow::plugin::types::HostEvent {
    match event {
        HostEvent::NodeCancelled(lease) => {
            interactive_abi_v1_4::openflow::plugin::types::HostEvent::NodeCancelled(
                interactive_abi_v1_4::openflow::plugin::types::NodeLease {
                    token: lease.token().to_owned(),
                },
            )
        }
        HostEvent::DownloadCompleted(download) => {
            interactive_abi_v1_4::openflow::plugin::types::HostEvent::DownloadCompleted(
                interactive_abi_v1_4::openflow::plugin::types::DownloadReady {
                    capture: interactive_abi_v1_4::openflow::plugin::types::CaptureLease {
                        token: download.capture().token().to_owned(),
                    },
                    download: interactive_abi_v1_4::openflow::plugin::types::DownloadHandle {
                        token: download.download().token().to_owned(),
                    },
                    media_type: interactive_v1_4_media_type(download.media_type()),
                    size_bytes: download.size_bytes(),
                },
            )
        }
        HostEvent::BrowserClosed => {
            interactive_abi_v1_4::openflow::plugin::types::HostEvent::BrowserClosed
        }
    }
}

fn interactive_v1_4_run_scope(scope: RunScope) -> assistant_types_abi::RunScope {
    match scope {
        RunScope::Main => assistant_types_abi::RunScope::Main,
        RunScope::Child => assistant_types_abi::RunScope::Child,
        RunScope::Scheduled => assistant_types_abi::RunScope::Scheduled,
        RunScope::PromptHelp => assistant_types_abi::RunScope::PromptHelp,
    }
}

fn interactive_v1_4_run_source(source: RunSource) -> assistant_types_abi::RunSource {
    match source {
        RunSource::User => assistant_types_abi::RunSource::User,
        RunSource::SubAgent => assistant_types_abi::RunSource::SubAgent,
        RunSource::Automation => assistant_types_abi::RunSource::Automation,
    }
}

fn interactive_v1_4_delivery(delivery: DeliveryKind) -> assistant_guest_abi::DeliveryKind {
    match delivery {
        DeliveryKind::Immediate => assistant_guest_abi::DeliveryKind::Immediate,
        DeliveryKind::Steer => assistant_guest_abi::DeliveryKind::Steer,
        DeliveryKind::FollowUp => assistant_guest_abi::DeliveryKind::FollowUp,
    }
}

fn interactive_v1_4_reply_outcome(outcome: ReplyOutcome) -> assistant_guest_abi::ReplyOutcome {
    match outcome {
        ReplyOutcome::Completed => assistant_guest_abi::ReplyOutcome::Completed,
        ReplyOutcome::Failed => assistant_guest_abi::ReplyOutcome::Failed,
    }
}

fn assistant_contribution_to_v1_4(
    kind: AssistantContribution,
) -> Option<assistant_types_abi::AssistantContribution> {
    match kind {
        AssistantContribution::Skills => Some(assistant_types_abi::AssistantContribution::Skills),
        AssistantContribution::Teams => Some(assistant_types_abi::AssistantContribution::Teams),
        AssistantContribution::Sections => {
            Some(assistant_types_abi::AssistantContribution::Sections)
        }
        AssistantContribution::ReplaceAll => {
            Some(assistant_types_abi::AssistantContribution::ReplaceAll)
        }
        AssistantContribution::Tools => Some(assistant_types_abi::AssistantContribution::Tools),
        AssistantContribution::Commands => {
            Some(assistant_types_abi::AssistantContribution::Commands)
        }
        AssistantContribution::BeforeTurn => {
            Some(assistant_types_abi::AssistantContribution::BeforeTurn)
        }
        AssistantContribution::AfterAssistant => {
            Some(assistant_types_abi::AssistantContribution::AfterAssistant)
        }
        AssistantContribution::Request
        | AssistantContribution::StreamGate
        | AssistantContribution::ToolResults
        | AssistantContribution::Surfaces => None,
    }
}

fn assistant_contribution_from_v1_4(
    kind: assistant_types_abi::AssistantContribution,
) -> AssistantContribution {
    match kind {
        assistant_types_abi::AssistantContribution::Skills => AssistantContribution::Skills,
        assistant_types_abi::AssistantContribution::Teams => AssistantContribution::Teams,
        assistant_types_abi::AssistantContribution::Sections => AssistantContribution::Sections,
        assistant_types_abi::AssistantContribution::ReplaceAll => {
            AssistantContribution::ReplaceAll
        }
        assistant_types_abi::AssistantContribution::Tools => AssistantContribution::Tools,
        assistant_types_abi::AssistantContribution::Commands => AssistantContribution::Commands,
        assistant_types_abi::AssistantContribution::BeforeTurn => {
            AssistantContribution::BeforeTurn
        }
        assistant_types_abi::AssistantContribution::AfterAssistant => {
            AssistantContribution::AfterAssistant
        }
    }
}

fn prompt_sections_from_v1_4(
    sections: Vec<assistant_guest_abi::PromptSection>,
) -> Vec<PromptSection> {
    sections
        .into_iter()
        .map(|section| {
            let placement = match section.placement {
                assistant_guest_abi::SectionPlacement::Prefix => SectionPlacement::Prefix,
                assistant_guest_abi::SectionPlacement::Suffix => SectionPlacement::Suffix,
                assistant_guest_abi::SectionPlacement::ReplaceAll => SectionPlacement::ReplaceAll,
            };
            PromptSection::new(
                section.name,
                placement,
                section.order,
                section.text,
                section.interpolate,
                section.dynamic,
            )
        })
        .collect()
}

fn turn_decision_from_v1_4(decision: assistant_guest_abi::TurnDecision) -> TurnDecision {
    match decision {
        assistant_guest_abi::TurnDecision::Continue => TurnDecision::Continue,
        assistant_guest_abi::TurnDecision::Rewrite(text) => TurnDecision::Rewrite(text),
        assistant_guest_abi::TurnDecision::Reject(reason) => TurnDecision::Reject(reason),
    }
}

fn reply_decision_from_v1_4(decision: assistant_guest_abi::ReplyDecision) -> ReplyDecision {
    match decision {
        assistant_guest_abi::ReplyDecision::Continue => ReplyDecision::Continue,
        assistant_guest_abi::ReplyDecision::AddContext(text) => ReplyDecision::AddContext(text),
    }
}

fn tool_output_from_v1_4(output: assistant_guest_abi::ToolOutput) -> ToolOutput {
    ToolOutput::new(output.text, output.is_error)
}

fn command_result_from_v1_4(result: assistant_guest_abi::CommandResult) -> CommandResult {
    match result {
        assistant_guest_abi::CommandResult::None => CommandResult::None,
        assistant_guest_abi::CommandResult::InsertText(text) => CommandResult::InsertText(text),
        assistant_guest_abi::CommandResult::Toast(text) => CommandResult::Toast(text),
    }
}

fn interactive_v1_5_failure(failure: interactive_v1_5_types::Failure) -> GuestFailure {
    GuestFailure {
        code: failure.code,
        detail_key: failure.detail_key,
    }
}

fn interactive_v1_5_media_type(
    media_type: PluginMediaType,
) -> interactive_v1_5_types::MediaType {
    match media_type {
        PluginMediaType::Image => interactive_v1_5_types::MediaType::Image,
        PluginMediaType::Video => interactive_v1_5_types::MediaType::Video,
        PluginMediaType::Audio => interactive_v1_5_types::MediaType::Audio,
    }
}

fn interactive_host_event_v1_5(
    event: HostEvent,
) -> interactive_v1_5_types::HostEvent {
    match event {
        HostEvent::NodeCancelled(lease) => {
            interactive_v1_5_types::HostEvent::NodeCancelled(
                interactive_v1_5_types::NodeLease {
                    token: lease.token().to_owned(),
                },
            )
        }
        HostEvent::DownloadCompleted(download) => {
            interactive_v1_5_types::HostEvent::DownloadCompleted(
                interactive_v1_5_types::DownloadReady {
                    capture: interactive_v1_5_types::CaptureLease {
                        token: download.capture().token().to_owned(),
                    },
                    download: interactive_v1_5_types::DownloadHandle {
                        token: download.download().token().to_owned(),
                    },
                    media_type: interactive_v1_5_media_type(download.media_type()),
                    size_bytes: download.size_bytes(),
                },
            )
        }
        HostEvent::BrowserClosed => {
            interactive_v1_5_types::HostEvent::BrowserClosed
        }
    }
}

fn interactive_v1_5_run_scope(scope: RunScope) -> interactive_v1_5_types::RunScope {
    match scope {
        RunScope::Main => interactive_v1_5_types::RunScope::Main,
        RunScope::Child => interactive_v1_5_types::RunScope::Child,
        RunScope::Scheduled => interactive_v1_5_types::RunScope::Scheduled,
        RunScope::PromptHelp => interactive_v1_5_types::RunScope::PromptHelp,
    }
}

fn interactive_v1_5_run_source(source: RunSource) -> interactive_v1_5_types::RunSource {
    match source {
        RunSource::User => interactive_v1_5_types::RunSource::User,
        RunSource::SubAgent => interactive_v1_5_types::RunSource::SubAgent,
        RunSource::Automation => interactive_v1_5_types::RunSource::Automation,
    }
}

fn interactive_v1_5_delivery(delivery: DeliveryKind) -> interactive_v1_5_types::DeliveryKind {
    match delivery {
        DeliveryKind::Immediate => interactive_v1_5_types::DeliveryKind::Immediate,
        DeliveryKind::Steer => interactive_v1_5_types::DeliveryKind::Steer,
        DeliveryKind::FollowUp => interactive_v1_5_types::DeliveryKind::FollowUp,
    }
}

fn interactive_v1_5_reply_outcome(
    outcome: ReplyOutcome,
) -> interactive_v1_5_types::ReplyOutcome {
    match outcome {
        ReplyOutcome::Completed => interactive_v1_5_types::ReplyOutcome::Completed,
        ReplyOutcome::Failed => interactive_v1_5_types::ReplyOutcome::Failed,
    }
}

fn interactive_v1_5_prompt_budget(
    budget: &PromptBudget,
) -> interactive_v1_5_types::PromptBudget {
    interactive_v1_5_types::PromptBudget {
        total_chars: budget.total_chars,
        fixed_chars: budget.fixed_chars,
        available_chars: budget.available_chars,
        plugin_cap_chars: budget.plugin_cap_chars,
        replace_cap_chars: budget.replace_cap_chars,
        model_context_tokens: budget.model_context_tokens,
        output_reserve_tokens: budget.output_reserve_tokens,
        conversation_tokens: budget.conversation_tokens,
        system_token_budget: budget.system_token_budget,
    }
}

fn interactive_v1_5_prompt_block(
    block: HostPromptBlock,
) -> interactive_v1_5_types::HostPromptBlock {
    match block {
        HostPromptBlock::Base => interactive_v1_5_types::HostPromptBlock::Base,
        HostPromptBlock::ReplyLanguage => {
            interactive_v1_5_types::HostPromptBlock::ReplyLanguage
        }
        HostPromptBlock::PromptHelp => interactive_v1_5_types::HostPromptBlock::PromptHelp,
        HostPromptBlock::GlobalInstructions => {
            interactive_v1_5_types::HostPromptBlock::GlobalInstructions
        }
        HostPromptBlock::ProjectInstructions => {
            interactive_v1_5_types::HostPromptBlock::ProjectInstructions
        }
        HostPromptBlock::Skills => interactive_v1_5_types::HostPromptBlock::Skills,
        HostPromptBlock::MemoryIndex => interactive_v1_5_types::HostPromptBlock::MemoryIndex,
        HostPromptBlock::GlobalMemory => interactive_v1_5_types::HostPromptBlock::GlobalMemory,
        HostPromptBlock::CheatSheet => interactive_v1_5_types::HostPromptBlock::CheatSheet,
        HostPromptBlock::Plan => interactive_v1_5_types::HostPromptBlock::Plan,
        HostPromptBlock::Scheduled => interactive_v1_5_types::HostPromptBlock::Scheduled,
        HostPromptBlock::SubAgent => interactive_v1_5_types::HostPromptBlock::SubAgent,
    }
}

fn host_prompt_block_from_v1_5(
    block: interactive_v1_5_types::HostPromptBlock,
) -> HostPromptBlock {
    match block {
        interactive_v1_5_types::HostPromptBlock::Base => HostPromptBlock::Base,
        interactive_v1_5_types::HostPromptBlock::ReplyLanguage => {
            HostPromptBlock::ReplyLanguage
        }
        interactive_v1_5_types::HostPromptBlock::PromptHelp => HostPromptBlock::PromptHelp,
        interactive_v1_5_types::HostPromptBlock::GlobalInstructions => {
            HostPromptBlock::GlobalInstructions
        }
        interactive_v1_5_types::HostPromptBlock::ProjectInstructions => {
            HostPromptBlock::ProjectInstructions
        }
        interactive_v1_5_types::HostPromptBlock::Skills => HostPromptBlock::Skills,
        interactive_v1_5_types::HostPromptBlock::MemoryIndex => HostPromptBlock::MemoryIndex,
        interactive_v1_5_types::HostPromptBlock::GlobalMemory => HostPromptBlock::GlobalMemory,
        interactive_v1_5_types::HostPromptBlock::CheatSheet => HostPromptBlock::CheatSheet,
        interactive_v1_5_types::HostPromptBlock::Plan => HostPromptBlock::Plan,
        interactive_v1_5_types::HostPromptBlock::Scheduled => HostPromptBlock::Scheduled,
        interactive_v1_5_types::HostPromptBlock::SubAgent => HostPromptBlock::SubAgent,
    }
}

fn prompt_request_to_v1_5(
    request: &PromptRequestV15,
) -> interactive_v1_5_types::PromptRequest {
    interactive_v1_5_types::PromptRequest {
        session_id: request.session_id.clone(),
        scope: interactive_v1_5_run_scope(request.scope),
        source: interactive_v1_5_run_source(request.source),
        model_id: request.model_id.clone(),
        sections_revision: request.sections_revision,
        locale: request.locale.clone(),
        budget: interactive_v1_5_prompt_budget(&request.budget),
        blocks: request
            .blocks
            .iter()
            .map(|block| interactive_v1_5_types::PromptBlockInfo {
                block: interactive_v1_5_prompt_block(block.block),
                chars: block.chars,
                optional: block.optional,
            })
            .collect(),
    }
}

fn anchor_position_from_v1_5(
    position: interactive_v1_5_types::AnchorPosition,
) -> AnchorPosition {
    match position {
        interactive_v1_5_types::AnchorPosition::Before => AnchorPosition::Before,
        interactive_v1_5_types::AnchorPosition::After => AnchorPosition::After,
    }
}

fn block_anchor_from_v1_5(anchor: interactive_v1_5_types::BlockAnchor) -> BlockAnchor {
    BlockAnchor {
        block: host_prompt_block_from_v1_5(anchor.block),
        position: anchor_position_from_v1_5(anchor.position),
    }
}

fn section_placement_from_v1_5(
    placement: interactive_v1_5_types::SectionPlacement,
) -> SectionPlacementV15 {
    match placement {
        interactive_v1_5_types::SectionPlacement::ReplaceAll => SectionPlacementV15::ReplaceAll,
        interactive_v1_5_types::SectionPlacement::At(anchor) => {
            SectionPlacementV15::At(block_anchor_from_v1_5(anchor))
        }
        interactive_v1_5_types::SectionPlacement::End => SectionPlacementV15::End,
    }
}

fn prompt_layout_result_from_v1_5(
    result: interactive_v1_5_types::PromptLayoutResult,
) -> PromptLayoutResult {
    PromptLayoutResult {
        sections: result
            .sections
            .into_iter()
            .map(|section| PromptSectionV15 {
                name: section.name,
                placement: section_placement_from_v1_5(section.placement),
                order: section.order,
                text: section.text,
                interpolate: section.interpolate,
            })
            .collect(),
        suppress_blocks: result
            .suppress_blocks
            .into_iter()
            .map(host_prompt_block_from_v1_5)
            .collect(),
    }
}

fn request_trigger_to_v1_5(
    trigger: RequestTrigger,
) -> interactive_v1_5_types::RequestTrigger {
    match trigger {
        RequestTrigger::Initial => interactive_v1_5_types::RequestTrigger::Initial,
        RequestTrigger::AfterTool => interactive_v1_5_types::RequestTrigger::AfterTool,
        RequestTrigger::Retry => interactive_v1_5_types::RequestTrigger::Retry,
        RequestTrigger::Rebuilt => interactive_v1_5_types::RequestTrigger::Rebuilt,
    }
}

fn rebuild_reason_to_v1_5(
    reason: RebuildReason,
) -> interactive_v1_5_types::RebuildReason {
    match reason {
        RebuildReason::Prune => interactive_v1_5_types::RebuildReason::Prune,
        RebuildReason::Compaction => interactive_v1_5_types::RebuildReason::Compaction,
        RebuildReason::ImageOffload => interactive_v1_5_types::RebuildReason::ImageOffload,
        RebuildReason::ContextOverflow => interactive_v1_5_types::RebuildReason::ContextOverflow,
        RebuildReason::ProviderRetry => interactive_v1_5_types::RebuildReason::ProviderRetry,
        RebuildReason::Steer => interactive_v1_5_types::RebuildReason::Steer,
    }
}

fn request_role_to_v1_5(role: RequestRole) -> interactive_v1_5_types::RequestRole {
    match role {
        RequestRole::User => interactive_v1_5_types::RequestRole::User,
        RequestRole::Assistant => interactive_v1_5_types::RequestRole::Assistant,
        RequestRole::Tool => interactive_v1_5_types::RequestRole::Tool,
        RequestRole::Context => interactive_v1_5_types::RequestRole::Context,
    }
}

fn message_origin_to_v1_5(origin: MessageOrigin) -> interactive_v1_5_types::MessageOrigin {
    match origin {
        MessageOrigin::Conversation => interactive_v1_5_types::MessageOrigin::Conversation,
        MessageOrigin::HostGenerated => interactive_v1_5_types::MessageOrigin::HostGenerated,
        MessageOrigin::PluginContext => interactive_v1_5_types::MessageOrigin::PluginContext,
        MessageOrigin::PluginInserted => interactive_v1_5_types::MessageOrigin::PluginInserted,
    }
}

fn model_request_to_v1_5(request: &ModelRequest) -> interactive_v1_5_types::ModelRequest {
    interactive_v1_5_types::ModelRequest {
        session_id: request.session_id.clone(),
        run_id: request.run_id.clone(),
        request_id: request.request_id.clone(),
        turn: request.turn,
        build: request.build,
        attempt: request.attempt,
        provider_attempt: request.provider_attempt,
        trigger: request_trigger_to_v1_5(request.trigger),
        rebuild_reason: request.rebuild_reason.map(rebuild_reason_to_v1_5),
        scope: interactive_v1_5_run_scope(request.scope),
        source: interactive_v1_5_run_source(request.source),
        model_id: request.model_id.clone(),
        budget: interactive_v1_5_prompt_budget(&request.budget),
        locale: request.locale.clone(),
        messages: request
            .messages
            .iter()
            .map(|message| interactive_v1_5_types::RequestMessageInfo {
                id: message.id.clone(),
                role: request_role_to_v1_5(message.role),
                origin: message_origin_to_v1_5(message.origin),
                source_plugin: message.source_plugin.clone(),
                text_chars: message.text_chars,
                tool_names: message.tool_names.clone(),
                plugin_context: message.plugin_context.clone(),
            })
            .collect(),
        tools: request
            .tools
            .iter()
            .map(|tool| interactive_v1_5_types::RequestToolInfo {
                name: tool.name.clone(),
                description_chars: tool.description_chars,
            })
            .collect(),
    }
}

fn context_position_from_v1_5(
    position: interactive_v1_5_types::ContextPosition,
) -> ContextPosition {
    match position {
        interactive_v1_5_types::ContextPosition::SystemSuffix => ContextPosition::SystemSuffix,
        interactive_v1_5_types::ContextPosition::PreMessages => ContextPosition::PreMessages,
        interactive_v1_5_types::ContextPosition::PostMessages => ContextPosition::PostMessages,
    }
}

fn context_block_from_v1_5(block: interactive_v1_5_types::ContextBlock) -> ContextBlock {
    ContextBlock {
        id: block.id,
        position: context_position_from_v1_5(block.position),
        label: block.label,
        text: block.text,
    }
}

fn parameter_value_from_v1_5(
    value: interactive_v1_5_types::ParameterValue,
) -> ParameterValue {
    match value {
        interactive_v1_5_types::ParameterValue::Boolean(value) => ParameterValue::Boolean(value),
        interactive_v1_5_types::ParameterValue::Choice(value) => ParameterValue::Choice(value),
        interactive_v1_5_types::ParameterValue::Integer(value) => ParameterValue::Integer(value),
        interactive_v1_5_types::ParameterValue::Number(value) => ParameterValue::Number(value),
        interactive_v1_5_types::ParameterValue::Text(value) => ParameterValue::Text(value),
    }
}

fn parameter_value_to_v1_5(
    value: ParameterValue,
) -> interactive_v1_5_types::ParameterValue {
    match value {
        ParameterValue::Boolean(value) => interactive_v1_5_types::ParameterValue::Boolean(value),
        ParameterValue::Choice(value) => interactive_v1_5_types::ParameterValue::Choice(value),
        ParameterValue::Integer(value) => interactive_v1_5_types::ParameterValue::Integer(value),
        ParameterValue::Number(value) => interactive_v1_5_types::ParameterValue::Number(value),
        ParameterValue::Text(value) => interactive_v1_5_types::ParameterValue::Text(value),
    }
}

fn model_parameter_value_from_v1_5(
    value: interactive_v1_5_types::ModelParameterValue,
) -> ModelParameterValue {
    ModelParameterValue {
        id: value.id,
        value: parameter_value_from_v1_5(value.value),
    }
}

fn insert_role_from_v1_5(role: interactive_v1_5_types::InsertRole) -> InsertRole {
    match role {
        interactive_v1_5_types::InsertRole::User => InsertRole::User,
        interactive_v1_5_types::InsertRole::Assistant => InsertRole::Assistant,
        interactive_v1_5_types::InsertRole::Context => InsertRole::Context,
    }
}

fn request_message_from_v1_5(
    message: interactive_v1_5_types::RequestMessage,
) -> RequestMessage {
    RequestMessage {
        role: insert_role_from_v1_5(message.role),
        text: message.text,
    }
}

fn insert_position_from_v1_5(
    position: interactive_v1_5_types::InsertPosition,
) -> InsertPosition {
    match position {
        interactive_v1_5_types::InsertPosition::Before(id) => InsertPosition::Before(id),
        interactive_v1_5_types::InsertPosition::After(id) => InsertPosition::After(id),
        interactive_v1_5_types::InsertPosition::End => InsertPosition::End,
    }
}

fn request_insert_from_v1_5(insert: interactive_v1_5_types::RequestInsert) -> RequestInsert {
    RequestInsert {
        position: insert_position_from_v1_5(insert.position),
        messages: insert
            .messages
            .into_iter()
            .map(request_message_from_v1_5)
            .collect(),
    }
}

fn request_tool_set_from_v1_5(
    tools: interactive_v1_5_types::RequestToolSet,
) -> RequestToolSet {
    match tools {
        interactive_v1_5_types::RequestToolSet::Keep => RequestToolSet::Keep,
        interactive_v1_5_types::RequestToolSet::None => RequestToolSet::None,
        interactive_v1_5_types::RequestToolSet::Only(names) => RequestToolSet::Only(names),
    }
}

fn request_edit_from_v1_5(edit: interactive_v1_5_types::RequestEdit) -> RequestEdit {
    match edit {
        interactive_v1_5_types::RequestEdit::RemoveMessage(id) => RequestEdit::RemoveMessage(id),
        interactive_v1_5_types::RequestEdit::ReplaceText(value) => {
            RequestEdit::ReplaceText(MessageTextEdit {
                id: value.id,
                text: value.text,
            })
        }
        interactive_v1_5_types::RequestEdit::AppendText(value) => {
            RequestEdit::AppendText(MessageAppend {
                id: value.id,
                text: value.text,
            })
        }
        interactive_v1_5_types::RequestEdit::AppendLastUser(text) => {
            RequestEdit::AppendLastUser(text)
        }
        interactive_v1_5_types::RequestEdit::InsertMessages(insert) => {
            RequestEdit::InsertMessages(request_insert_from_v1_5(insert))
        }
    }
}

fn request_overlay_from_v1_5(
    overlay: interactive_v1_5_types::RequestOverlay,
) -> RequestOverlay {
    RequestOverlay {
        edits: overlay
            .edits
            .into_iter()
            .map(request_edit_from_v1_5)
            .collect(),
        tools: overlay.tools.map(request_tool_set_from_v1_5),
        drop_tool_messages: overlay.drop_tool_messages,
    }
}

fn request_extension_from_v1_5(
    extension: interactive_v1_5_types::RequestExtension,
) -> RequestExtension {
    RequestExtension {
        contexts: extension
            .contexts
            .into_iter()
            .map(context_block_from_v1_5)
            .collect(),
        parameters: extension
            .parameters
            .into_iter()
            .map(model_parameter_value_from_v1_5)
            .collect(),
        overlay: extension.overlay.map(request_overlay_from_v1_5),
    }
}

fn stream_channel_to_v1_5(
    channel: StreamChannel,
) -> interactive_v1_5_types::StreamChannel {
    match channel {
        StreamChannel::Thinking => interactive_v1_5_types::StreamChannel::Thinking,
        StreamChannel::Answer => interactive_v1_5_types::StreamChannel::Answer,
    }
}

fn stream_part_to_v1_5(part: &StreamPart) -> interactive_v1_5_types::StreamPart {
    interactive_v1_5_types::StreamPart {
        block_id: part.block_id.clone(),
        channel: stream_channel_to_v1_5(part.channel),
        text: part.text.clone(),
    }
}

fn stream_event_to_v1_5(event: &StreamEvent) -> interactive_v1_5_types::StreamEvent {
    interactive_v1_5_types::StreamEvent {
        session_id: event.session_id.clone(),
        run_id: event.run_id.clone(),
        request_id: event.request_id.clone(),
        turn: event.turn,
        build: event.build,
        attempt: event.attempt,
        provider_attempt: event.provider_attempt,
        held_parts: event.held_parts.iter().map(stream_part_to_v1_5).collect(),
        new_parts: event.new_parts.iter().map(stream_part_to_v1_5).collect(),
        hold_limit: event.hold_limit,
        contains_tool_call: event.contains_tool_call,
        is_final: event.is_final,
    }
}

fn retry_error_fallback_from_v1_5(
    fallback: interactive_v1_5_types::RetryErrorFallback,
) -> RetryErrorFallback {
    match fallback {
        interactive_v1_5_types::RetryErrorFallback::ReplayBuffered => {
            RetryErrorFallback::ReplayBuffered
        }
        interactive_v1_5_types::RetryErrorFallback::Abort => RetryErrorFallback::Abort,
    }
}

fn retry_directive_from_v1_5(
    directive: interactive_v1_5_types::RetryDirective,
) -> RetryDirective {
    RetryDirective {
        reason: directive.reason,
        contexts: directive
            .contexts
            .into_iter()
            .map(context_block_from_v1_5)
            .collect(),
        parameters: directive
            .parameters
            .into_iter()
            .map(model_parameter_value_from_v1_5)
            .collect(),
        overlay: directive.overlay.map(request_overlay_from_v1_5),
        fallback_on_error: retry_error_fallback_from_v1_5(directive.fallback_on_error),
    }
}

fn stream_decision_from_v1_5(
    decision: interactive_v1_5_types::StreamDecision,
) -> StreamDecision {
    match decision {
        interactive_v1_5_types::StreamDecision::Allow => StreamDecision::Allow,
        interactive_v1_5_types::StreamDecision::Hold => StreamDecision::Hold,
        interactive_v1_5_types::StreamDecision::Abort(reason) => StreamDecision::Abort(reason),
        interactive_v1_5_types::StreamDecision::Retry(directive) => {
            StreamDecision::Retry(retry_directive_from_v1_5(directive))
        }
    }
}

fn tool_result_input_to_v1_5(
    value: &ToolResultInput,
) -> interactive_v1_5_types::ToolResult {
    interactive_v1_5_types::ToolResult {
        session_id: value.session_id.clone(),
        run_id: value.run_id.clone(),
        turn: value.turn,
        call_id: value.call_id.clone(),
        tool_name: value.tool_name.clone(),
        arguments_json: value.arguments_json.clone(),
        arguments_truncated: value.arguments_truncated,
        output_text: value.output_text.clone(),
        output_truncated: value.output_truncated,
        is_error: value.is_error,
    }
}

fn tool_result_decision_from_v1_5(
    decision: interactive_v1_5_types::ToolResultDecision,
) -> ToolResultDecision {
    match decision {
        interactive_v1_5_types::ToolResultDecision::Keep => ToolResultDecision::Keep,
        interactive_v1_5_types::ToolResultDecision::Replace(text) => {
            ToolResultDecision::Replace(text)
        }
    }
}

fn turn_input_to_v1_5(input: &TurnInput) -> interactive_v1_5_types::TurnInput {
    interactive_v1_5_types::TurnInput {
        session_id: input.session_id().to_owned(),
        scope: interactive_v1_5_run_scope(input.scope()),
        source: interactive_v1_5_run_source(input.source()),
        delivery: interactive_v1_5_delivery(input.delivery()),
        text: input.text().to_owned(),
        attachment_count: input.attachment_count(),
        locale: input.locale().to_owned(),
    }
}

fn assistant_reply_to_v1_5(reply: &AssistantReply) -> interactive_v1_5_types::AssistantReply {
    interactive_v1_5_types::AssistantReply {
        session_id: reply.session_id().to_owned(),
        scope: interactive_v1_5_run_scope(reply.scope()),
        source: interactive_v1_5_run_source(reply.source()),
        outcome: interactive_v1_5_reply_outcome(reply.outcome()),
        text: reply.text().to_owned(),
        tool_names: reply.tool_names().to_vec(),
        locale: reply.locale().to_owned(),
    }
}

fn turn_decision_from_v1_5(
    decision: interactive_v1_5_types::TurnDecision,
) -> TurnDecision {
    match decision {
        interactive_v1_5_types::TurnDecision::Continue => TurnDecision::Continue,
        interactive_v1_5_types::TurnDecision::Rewrite(text) => TurnDecision::Rewrite(text),
        interactive_v1_5_types::TurnDecision::Reject(reason) => TurnDecision::Reject(reason),
    }
}

fn reply_decision_from_v1_5(
    decision: interactive_v1_5_types::ReplyDecision,
) -> ReplyDecision {
    match decision {
        interactive_v1_5_types::ReplyDecision::Continue => ReplyDecision::Continue,
        interactive_v1_5_types::ReplyDecision::AddContext(text) => ReplyDecision::AddContext(text),
    }
}

fn tool_output_from_v1_5(output: interactive_v1_5_types::ToolOutput) -> ToolOutput {
    ToolOutput::new(output.text, output.is_error)
}

fn command_result_from_v1_5(
    result: interactive_v1_5_types::CommandResult,
) -> CommandResult {
    match result {
        interactive_v1_5_types::CommandResult::None => CommandResult::None,
        interactive_v1_5_types::CommandResult::InsertText(text) => CommandResult::InsertText(text),
        interactive_v1_5_types::CommandResult::Toast(text) => CommandResult::Toast(text),
    }
}

fn assistant_surface_slot_to_v1_5(
    slot: AssistantSurfaceSlot,
) -> interactive_v1_5_types::SurfaceSlot {
    match slot {
        AssistantSurfaceSlot::SidebarPage => interactive_v1_5_types::SurfaceSlot::SidebarPage,
        AssistantSurfaceSlot::ComposerAccessory => {
            interactive_v1_5_types::SurfaceSlot::ComposerAccessory
        }
        AssistantSurfaceSlot::MessageAction => interactive_v1_5_types::SurfaceSlot::MessageAction,
    }
}

fn surface_request_to_v1_5(
    request: &SurfaceRequest,
) -> interactive_v1_5_types::SurfaceRequest {
    interactive_v1_5_types::SurfaceRequest {
        surface_id: request.surface_id.clone(),
        slot: assistant_surface_slot_to_v1_5(request.slot),
        session_id: request.session_id.clone(),
        message_id: request.message_id.clone(),
        scope: request.scope.map(interactive_v1_5_run_scope),
        locale: request.locale.clone(),
    }
}

fn assistant_contribution_to_v1_5(
    kind: AssistantContribution,
) -> interactive_v1_5_types::AssistantContribution {
    match kind {
        AssistantContribution::Skills => interactive_v1_5_types::AssistantContribution::Skills,
        AssistantContribution::Teams => interactive_v1_5_types::AssistantContribution::Teams,
        AssistantContribution::Sections => {
            interactive_v1_5_types::AssistantContribution::Sections
        }
        AssistantContribution::ReplaceAll => {
            interactive_v1_5_types::AssistantContribution::ReplaceAll
        }
        AssistantContribution::Tools => interactive_v1_5_types::AssistantContribution::Tools,
        AssistantContribution::Commands => {
            interactive_v1_5_types::AssistantContribution::Commands
        }
        AssistantContribution::BeforeTurn => {
            interactive_v1_5_types::AssistantContribution::BeforeTurn
        }
        AssistantContribution::AfterAssistant => {
            interactive_v1_5_types::AssistantContribution::AfterAssistant
        }
        AssistantContribution::Request => interactive_v1_5_types::AssistantContribution::Request,
        AssistantContribution::StreamGate => {
            interactive_v1_5_types::AssistantContribution::StreamGate
        }
        AssistantContribution::ToolResults => {
            interactive_v1_5_types::AssistantContribution::ToolResults
        }
        AssistantContribution::Surfaces => {
            interactive_v1_5_types::AssistantContribution::Surfaces
        }
    }
}

fn assistant_contribution_from_v1_5(
    kind: interactive_v1_5_types::AssistantContribution,
) -> AssistantContribution {
    match kind {
        interactive_v1_5_types::AssistantContribution::Skills => AssistantContribution::Skills,
        interactive_v1_5_types::AssistantContribution::Teams => AssistantContribution::Teams,
        interactive_v1_5_types::AssistantContribution::Sections => {
            AssistantContribution::Sections
        }
        interactive_v1_5_types::AssistantContribution::ReplaceAll => {
            AssistantContribution::ReplaceAll
        }
        interactive_v1_5_types::AssistantContribution::Tools => AssistantContribution::Tools,
        interactive_v1_5_types::AssistantContribution::Commands => {
            AssistantContribution::Commands
        }
        interactive_v1_5_types::AssistantContribution::BeforeTurn => {
            AssistantContribution::BeforeTurn
        }
        interactive_v1_5_types::AssistantContribution::AfterAssistant => {
            AssistantContribution::AfterAssistant
        }
        interactive_v1_5_types::AssistantContribution::Request => AssistantContribution::Request,
        interactive_v1_5_types::AssistantContribution::StreamGate => {
            AssistantContribution::StreamGate
        }
        interactive_v1_5_types::AssistantContribution::ToolResults => {
            AssistantContribution::ToolResults
        }
        interactive_v1_5_types::AssistantContribution::Surfaces => AssistantContribution::Surfaces,
    }
}

fn contribution_state_to_v1_5(
    state: ContributionState,
) -> interactive_v1_5_types::ContributionState {
    interactive_v1_5_types::ContributionState {
        kind: assistant_contribution_to_v1_5(state.kind()),
        authorized: state.authorized(),
        enabled: state.enabled(),
    }
}

fn contribution_states_to_v1_5(
    states: Vec<ContributionState>,
) -> Vec<interactive_v1_5_types::ContributionState> {
    states.into_iter().map(contribution_state_to_v1_5).collect()
}

fn transcript_query_from_v1_5(
    query: interactive_v1_5_types::TranscriptQuery,
) -> TranscriptQuery {
    TranscriptQuery {
        session_id: query.session_id,
        limit: query.limit,
        before_entry_id: query.before_entry_id,
        include_tool_results: query.include_tool_results,
        include_plugin_context: query.include_plugin_context,
    }
}

fn transcript_role_to_v1_5(
    role: TranscriptRole,
) -> interactive_v1_5_types::TranscriptRole {
    match role {
        TranscriptRole::User => interactive_v1_5_types::TranscriptRole::User,
        TranscriptRole::Assistant => interactive_v1_5_types::TranscriptRole::Assistant,
        TranscriptRole::Tool => interactive_v1_5_types::TranscriptRole::Tool,
        TranscriptRole::PluginContext => interactive_v1_5_types::TranscriptRole::PluginContext,
    }
}

fn transcript_entry_to_v1_5(
    entry: TranscriptEntry,
) -> interactive_v1_5_types::TranscriptEntry {
    interactive_v1_5_types::TranscriptEntry {
        id: entry.id,
        role: transcript_role_to_v1_5(entry.role),
        plugin_id: entry.plugin_id,
        text: entry.text,
        truncated: entry.truncated,
        tool_names: entry.tool_names,
        created_at_ms: entry.created_at_ms,
    }
}

fn transcript_page_to_v1_5(
    page: TranscriptPage,
) -> interactive_v1_5_types::TranscriptPage {
    interactive_v1_5_types::TranscriptPage {
        entries: page
            .entries
            .into_iter()
            .map(transcript_entry_to_v1_5)
            .collect(),
        next_before_id: page.next_before_id,
        truncated: page.truncated,
    }
}

fn policy_key_from_v1_5(key: interactive_v1_5_types::PolicyKey) -> PolicyKey {
    match key {
        interactive_v1_5_types::PolicyKey::ToolOutputBytes => PolicyKey::ToolOutputBytes,
        interactive_v1_5_types::PolicyKey::FileReadBytes => PolicyKey::FileReadBytes,
        interactive_v1_5_types::PolicyKey::RequestContextChars => PolicyKey::RequestContextChars,
    }
}

fn policy_change_from_v1_5(change: interactive_v1_5_types::PolicyChange) -> PolicyChange {
    PolicyChange {
        key: policy_key_from_v1_5(change.key),
        value: change.value,
    }
}

fn runtime_limits_to_v1_5(limits: RuntimeLimits) -> interactive_v1_5_types::RuntimeLimits {
    interactive_v1_5_types::RuntimeLimits {
        tool_output_bytes: limits.tool_output_bytes,
        file_read_bytes: limits.file_read_bytes,
        request_context_chars: limits.request_context_chars,
        hard_tool_output_bytes: limits.hard_tool_output_bytes,
        hard_file_read_bytes: limits.hard_file_read_bytes,
        hard_request_context_chars: limits.hard_request_context_chars,
    }
}

fn content_selection_from_v1_5(
    selection: interactive_v1_5_types::ContentSelection,
) -> ContentSelection {
    ContentSelection {
        skills: selection.skills,
        teams: selection.teams,
        tools: selection.tools,
        commands: selection.commands,
    }
}

fn content_selection_to_v1_5(
    selection: ContentSelection,
) -> interactive_v1_5_types::ContentSelection {
    interactive_v1_5_types::ContentSelection {
        skills: selection.skills,
        teams: selection.teams,
        tools: selection.tools,
        commands: selection.commands,
    }
}

fn model_parameter_kind_to_v1_5(
    kind: ModelParameterKind,
) -> interactive_v1_5_types::ModelParameterKind {
    match kind {
        ModelParameterKind::Boolean => interactive_v1_5_types::ModelParameterKind::Boolean,
        ModelParameterKind::Choice => interactive_v1_5_types::ModelParameterKind::Choice,
        ModelParameterKind::Integer => interactive_v1_5_types::ModelParameterKind::Integer,
        ModelParameterKind::Number => interactive_v1_5_types::ModelParameterKind::Number,
        ModelParameterKind::Text => interactive_v1_5_types::ModelParameterKind::Text,
    }
}

fn model_parameter_descriptor_to_v1_5(
    descriptor: ModelParameterDescriptor,
) -> interactive_v1_5_types::ModelParameterDescriptor {
    interactive_v1_5_types::ModelParameterDescriptor {
        id: descriptor.id,
        kind: model_parameter_kind_to_v1_5(descriptor.kind),
        choices: descriptor.choices,
        minimum: descriptor.minimum,
        maximum: descriptor.maximum,
        default: descriptor.default.map(parameter_value_to_v1_5),
        description_key: descriptor.description_key,
    }
}

fn asset_chunk_to_v1_5(chunk: AssetChunk) -> interactive_v1_5_types::AssetChunk {
    interactive_v1_5_types::AssetChunk {
        data: chunk.data,
        next_offset: chunk.next_offset,
        total_bytes: chunk.total_bytes,
    }
}

fn asset_info_to_v1_5(info: AssetInfo) -> interactive_v1_5_types::AssetInfo {
    interactive_v1_5_types::AssetInfo {
        path: info.path,
        size_bytes: info.size_bytes,
    }
}

fn asset_page_to_v1_5(page: AssetPage) -> interactive_v1_5_types::AssetPage {
    interactive_v1_5_types::AssetPage {
        entries: page.entries.into_iter().map(asset_info_to_v1_5).collect(),
        next_offset: page.next_offset,
    }
}

fn workspace_text_chunk_to_v1_5(
    chunk: WorkspaceTextChunk,
) -> interactive_v1_5_types::WorkspaceTextChunk {
    interactive_v1_5_types::WorkspaceTextChunk {
        text: chunk.text,
        next_offset: chunk.next_offset,
        truncated: chunk.truncated,
    }
}

fn validate_prompt_sections(
    sections: Vec<PromptSection>,
) -> Result<Vec<PromptSection>, PluginError> {
    let mut names = HashSet::new();
    for section in &sections {
        let name_length = section.name().chars().count();
        if !(1..=MAX_SECTION_NAME_CHARS).contains(&name_length)
            || !names.insert(section.name().to_owned())
        {
            return Err(invalid_input());
        }
    }
    Ok(sections)
}

fn validate_turn_decision(decision: TurnDecision) -> Result<TurnDecision, PluginError> {
    match &decision {
        TurnDecision::Continue => {}
        TurnDecision::Rewrite(text) => {
            if text.chars().count() > MAX_REWRITE_CHARS {
                return Err(invalid_input());
            }
        }
        TurnDecision::Reject(reason) => {
            if reason.chars().count() > MAX_REJECT_REASON_CHARS {
                return Err(invalid_input());
            }
        }
    }
    Ok(decision)
}

fn validate_reply_decision(decision: ReplyDecision) -> Result<ReplyDecision, PluginError> {
    if let ReplyDecision::AddContext(text) = &decision
        && text.len() > MAX_ADD_CONTEXT_BYTES
    {
        return Err(invalid_input());
    }
    Ok(decision)
}

fn truncate_tool_output(output: ToolOutput) -> ToolOutput {
    if output.text().len() <= MAX_TOOL_OUTPUT_BYTES {
        return output;
    }
    let marker = TOOL_OUTPUT_TRUNCATED_MARKER;
    let mut end = MAX_TOOL_OUTPUT_BYTES.saturating_sub(marker.len());
    while end > 0 && !output.text().is_char_boundary(end) {
        end -= 1;
    }
    let mut text = String::with_capacity(end + marker.len());
    text.push_str(&output.text()[..end]);
    text.push_str(marker);
    ToolOutput::new(text, output.is_error())
}

fn validate_command_result(result: CommandResult) -> Result<CommandResult, PluginError> {
    match &result {
        CommandResult::None => {}
        CommandResult::InsertText(text) => {
            if text.chars().count() > MAX_INSERT_TEXT_CHARS {
                return Err(invalid_input());
            }
        }
        CommandResult::Toast(text) => {
            if text.chars().count() > MAX_TOAST_CHARS {
                return Err(invalid_input());
            }
        }
    }
    Ok(result)
}

fn invalid_input() -> PluginError {
    PluginError::new(PluginErrorCode::InvalidInput)
}

fn capability_unavailable() -> PluginError {
    PluginError::new(PluginErrorCode::CapabilityUnavailable)
}

fn incompatible_version() -> PluginError {
    PluginError::new(PluginErrorCode::IncompatibleVersion)
}

fn invalid_package() -> PluginError {
    PluginError::new(PluginErrorCode::InvalidPackage)
}

fn permission_denied() -> PluginError {
    PluginError::new(PluginErrorCode::PermissionDenied)
}

fn resource_limit() -> PluginError {
    PluginError::new(PluginErrorCode::ResourceLimit)
}

fn trap_error() -> PluginError {
    PluginError::new(PluginErrorCode::Trap)
}

fn timeout_error() -> PluginError {
    PluginError::new(PluginErrorCode::Timeout)
}

fn cancelled_error() -> PluginError {
    PluginError::new(PluginErrorCode::Cancelled)
}

fn stale_handle() -> PluginError {
    PluginError::new(PluginErrorCode::StaleHandle)
}

fn lease_expired() -> PluginError {
    PluginError::new(PluginErrorCode::LeaseExpired)
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use zip::write::SimpleFileOptions;
    use zip::{CompressionMethod, DateTime, ZipWriter};

    use super::*;

    fn staging(token: &str, bytes: u64) -> StagingFile {
        StagingFile::new(token, "", "", bytes, PluginMediaType::Image, "image/png")
    }

    #[tokio::test]
    async fn suspending_a_call_deadline_excludes_confirmation_wait() {
        let context = CallContext::new(
            PluginId::parse("example.wait").expect("id"),
            PackageDigest::from_bytes(b"package"),
            PluginGeneration::new(1),
            CallPurpose::AssistantCommand,
            Instant::now() + Duration::from_millis(80),
            CancellationToken::new(),
        );
        let deadline = context.deadline_handle();
        let waiter = tokio::spawn(wait_for_deadline(deadline.clone()));
        let guard = context.suspend_deadline();
        tokio::time::sleep(Duration::from_millis(120)).await;
        assert!(!waiter.is_finished());
        assert!(!call_deadline_reached(&context));
        assert!(context.check().is_ok());
        drop(guard);
        assert!(!call_deadline_reached(&context));
        assert!(context.check().is_ok());
        let resumed = Instant::now();
        waiter.await.expect("deadline waiter");
        assert!(resumed.elapsed() >= Duration::from_millis(40));
        assert_eq!(
            context.check().expect_err("expired").code(),
            PluginErrorCode::Timeout
        );
    }

    #[tokio::test]
    async fn confirmation_wait_does_not_count_towards_the_slow_call_threshold() {
        let purpose = CallPurpose::SettingsEvent;
        let threshold = slow_call_threshold_ms(purpose);
        let started = Instant::now();
        let context = CallContext::new(
            PluginId::parse("example.wait").expect("id"),
            PackageDigest::from_bytes(b"package"),
            PluginGeneration::new(1),
            purpose,
            started + Duration::from_secs(60),
            CancellationToken::new(),
        );
        let deadline = context.deadline_handle();
        assert_eq!(deadline.suspended_duration(), Duration::ZERO);
        let outer_guard = context.suspend_deadline();
        let inner_guard = context.suspend_deadline();
        tokio::time::sleep(Duration::from_millis(threshold + 100)).await;

        let still_suspended = deadline.suspended_duration();
        let elapsed = started.elapsed();
        assert!(still_suspended >= Duration::from_millis(threshold + 100));
        assert!(still_suspended <= elapsed);
        assert!(active_duration_ms(elapsed, still_suspended) < threshold);

        drop(inner_guard);
        drop(outer_guard);
        let suspended = deadline.suspended_duration();
        let elapsed = started.elapsed();
        assert!(suspended >= still_suspended);
        assert!(suspended <= elapsed);
        assert!(elapsed.as_millis() as u64 >= threshold);
        assert!(active_duration_ms(elapsed, suspended) < threshold);

        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(deadline.suspended_duration(), suspended);
        assert!(active_duration_ms(started.elapsed(), suspended) >= 20);
    }

    #[tokio::test]
    async fn a_staged_download_extension_is_not_counted_as_suspended_time() {
        let started = Instant::now();
        let original_deadline = started + Duration::from_secs(60);
        let context = CallContext::new(
            PluginId::parse("example.wait").expect("id"),
            PackageDigest::from_bytes(b"package"),
            PluginGeneration::new(1),
            CallPurpose::ProviderResume,
            original_deadline,
            CancellationToken::new(),
        )
        .with_provider_context(None, None, Some(Duration::from_secs(120)));
        let deadline = context.deadline_handle();
        context.extend_for_staged_download();
        assert!(deadline.current() > original_deadline);
        assert_eq!(deadline.suspended_duration(), Duration::ZERO);

        let guard = context.suspend_deadline();
        tokio::time::sleep(Duration::from_millis(20)).await;
        drop(guard);
        let suspended = deadline.suspended_duration();
        assert!(suspended >= Duration::from_millis(20));
        assert!(suspended <= started.elapsed());
    }

    #[test]
    fn a_staged_download_deadline_stops_at_the_call_budget() {
        let started = Instant::now();
        let deadline = crate::contracts::CallDeadline::new(started + Duration::from_secs(60));
        deadline.extend_to_budget(Duration::from_secs(120));
        let extended = deadline.current();
        assert!(extended >= started + Duration::from_secs(60));
        assert!(extended <= started + Duration::from_secs(120) + Duration::from_millis(500));
        deadline.extend_to_budget(Duration::from_secs(120));
        assert_eq!(deadline.current(), extended);
        deadline.extend_to_budget(Duration::from_secs(30));
        assert_eq!(deadline.current(), extended);
    }

    #[test]
    fn staging_totals_stop_at_eight_files_and_256_mib() {
        let mut files = HashMap::new();
        for index in 0..MAX_CALL_STAGING_FILES {
            let file = staging(&index.to_string(), 1);
            assert!(staging_fits(&files, 1));
            files.insert(index.to_string(), file);
        }
        assert!(!staging_fits(&files, 1));

        let chunk = MAX_CALL_STAGING_BYTES / 3;
        let mut files = HashMap::new();
        for index in 0..3 {
            files.insert(index.to_string(), staging(&index.to_string(), chunk));
        }
        assert!(!staging_fits(&files, chunk));
    }

    fn sample_cache_component(engine: &Engine) -> Component {
        let wasm = wat::parse_str("(component)").expect("component wat");
        Component::new(engine, &wasm).expect("component")
    }

    fn sample_package() -> Vec<u8> {
        let manifest = r#"schema_version = 1
id = "example.cache"
name = "Example Cache"
version = "1.0.0"
world = "media-provider-plugin"
wit_version = "1.0.0"

[permissions]

[contributions]
[[contributions.media_providers]]
id = "example-cache"
"#;
        let component = wat::parse_str("(component)").expect("component wat");
        let locale = br#"{"media.catalog":"Example models"}"#;
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Stored)
            .last_modified_time(DateTime::default())
            .unix_permissions(0o644);
        for (name, bytes) in [
            ("plugin.toml", manifest.as_bytes()),
            ("plugin.wasm", component.as_slice()),
            ("i18n/en.json", locale.as_slice()),
        ] {
            writer.start_file(name, options).expect("zip entry");
            writer.write_all(bytes).expect("zip bytes");
        }
        writer.finish().expect("zip finish").into_inner()
    }

    fn test_host(cache_directory: &Path) -> PluginHost {
        PluginHost::new(
            HostConfig::new(tokio::runtime::Handle::current())
                .with_cache_directory(cache_directory.to_path_buf()),
        )
        .expect("plugin host")
    }

    #[tokio::test]
    async fn host_config_keeps_activation_and_compile_budgets_separate() {
        let config = HostConfig::new(tokio::runtime::Handle::current());
        assert_eq!(config.activation_timeout, Duration::from_secs(5));
        assert_eq!(config.compile_timeout, Duration::from_secs(60));
        assert!(config.cache_directory.is_none());
    }

    #[tokio::test]
    async fn host_config_has_a_120_second_node_action_timeout() {
        let config = HostConfig::new(tokio::runtime::Handle::current());
        assert_eq!(config.node_action_timeout, Duration::from_secs(120));
        let config = config.with_node_action_timeout(Duration::from_millis(250));
        assert_eq!(config.node_action_timeout, Duration::from_millis(250));
    }

    #[tokio::test]
    async fn a_cold_component_compile_writes_a_cache_file_that_a_second_host_reuses() {
        let directory = tempfile::tempdir().expect("cache root");
        let cache_directory = directory.path().join("compiled");
        let package = sample_package();
        let verified = VerifiedPackage::parse(&package).expect("verified package");
        let first = test_host(&cache_directory);
        first
            .component_async(&verified, Duration::from_secs(60))
            .await
            .expect("cold compile");
        let target = first
            .component_cache_target(verified.digest())
            .expect("cache target");
        let cached_path = cache_directory.join(&target.file_name);
        assert!(cached_path.is_file());
        assert!(
            target
                .file_name
                .starts_with(verified.digest().to_hex().as_str())
        );
        assert!(target.file_name.ends_with(".cwasm"));

        let second = test_host(&cache_directory);
        let cached = second
            .component_async(&verified, Duration::ZERO)
            .await
            .expect("disk cache load");
        assert!(second.cached_component(verified.digest()).is_some());
        drop(cached);
        assert!(cached_path.is_file());
    }

    #[tokio::test]
    async fn a_tampered_component_cache_file_is_evicted_and_recompiled() {
        let directory = tempfile::tempdir().expect("cache root");
        let cache_directory = directory.path().join("compiled");
        let package = sample_package();
        let verified = VerifiedPackage::parse(&package).expect("verified package");
        let first = test_host(&cache_directory);
        first
            .component_async(&verified, Duration::from_secs(60))
            .await
            .expect("cold compile");
        let target = first
            .component_cache_target(verified.digest())
            .expect("cache target");
        let cached_path = cache_directory.join(&target.file_name);
        let mut bytes = std::fs::read(&cached_path).expect("cached bytes");
        let last = bytes.last_mut().expect("payload byte");
        *last ^= 0xff;
        std::fs::write(&cached_path, &bytes).expect("tampered cache");

        let second = test_host(&cache_directory);
        second
            .component_async(&verified, Duration::from_secs(60))
            .await
            .expect("fallback compile");
        let refreshed = std::fs::read(&cached_path).expect("recompiled cache");
        assert_ne!(refreshed, bytes);
        assert!(second.cached_component(verified.digest()).is_some());
    }

    #[tokio::test]
    async fn sweep_disk_cache_prunes_unreferenced_and_keeps_active_entries() {
        let directory = tempfile::tempdir().expect("cache root");
        let cache_directory = directory.path().join("compiled");
        let host = test_host(&cache_directory);
        let active_digest = PackageDigest::from_bytes(b"active fixture");
        let stale_digest = PackageDigest::from_bytes(b"stale fixture");
        let component = sample_cache_component(&host.engine);
        let active_target = host
            .component_cache_target(&active_digest)
            .expect("active target");
        let stale_target = host
            .component_cache_target(&stale_digest)
            .expect("stale target");
        write_component_cache_file(&active_target, &component);
        write_component_cache_file(&stale_target, &component);
        let leftover = cache_directory.join("leftover.cwasm.tmp.0000");
        std::fs::write(&leftover, b"partial").expect("leftover");

        host.sweep_disk_cache(&HashSet::from([active_digest]));

        assert!(cache_directory.join(&active_target.file_name).is_file());
        assert!(!cache_directory.join(&stale_target.file_name).exists());
        assert!(!leftover.exists());
    }

    #[test]
    fn memory_limiter_caps_cumulative_table_elements_and_resource_counts() {
        let mut limiter = MemoryLimiter::new(1024 * 1024);
        assert_eq!(limiter.instances(), MAX_INSTANCES);
        assert_eq!(limiter.tables(), MAX_TABLES);
        assert_eq!(limiter.memories(), MAX_MEMORIES);
        assert!(limiter.table_growing(0, 6_000, None).expect("first table"));
        assert!(
            !limiter
                .table_growing(0, 5_000, None)
                .expect("second table exceeds cumulative cap")
        );
        assert!(limiter.exceeded());
    }

    #[test]
    fn memory_limiter_rolls_back_accounting_on_grow_failure() {
        let mut limiter = MemoryLimiter::new(1024 * 1024);
        assert!(limiter.memory_growing(0, 768 * 1024, None).expect("grow"));
        limiter
            .memory_grow_failed(wasmtime::Error::msg("oom"))
            .expect("rollback");
        assert!(limiter.exceeded());
        assert!(
            limiter
                .memory_growing(0, 768 * 1024, None)
                .expect("subsequent grow after rollback")
        );

        assert!(limiter.table_growing(0, 6_000, None).expect("table grow"));
        limiter
            .table_grow_failed(wasmtime::Error::msg("table oom"))
            .expect("table rollback");
        assert!(
            limiter
                .table_growing(0, 6_000, None)
                .expect("subsequent table grow after rollback")
        );
    }
}
