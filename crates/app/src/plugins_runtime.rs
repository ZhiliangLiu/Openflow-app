use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::Read as _;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock, RwLock as StateRwLock, Weak};
use std::time::{Duration, Instant, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use tokio::sync::Mutex as AsyncMutex;
use uuid::Uuid;

use plugins::PluginStorage as _;

use project_model::{
    GenerationKind, MAX_PROMPT_CHARACTERS, MediaType as SemanticMediaType, parse_generation_node,
    parse_generation_recipe_source,
};
use workspace::WorkspaceError;

use crate::semantic_recipe::{apply_descending_edits, checked_diagnostics, prompt_edit};

use crate::adapters::plugin_host::{
    AppPluginHost, DataPluginStorage, cancelled_error, stale_error, unavailable_error,
};
use crate::plugin_assistant::{
    DEFAULT_MAX_SYSTEM_PROMPT_CHARS, MAX_MAX_SYSTEM_PROMPT_CHARS, MIN_MAX_SYSTEM_PROMPT_CHARS,
    RegistryAssistant, SurfaceCache, cleanup_unpacked_digests, emit_plugin_assistant_changed,
    ensure_unpacked_resources, is_assistant_manifest, remove_unpacked_digest,
    remove_unpacked_plugin, unpacked_digest_root,
};
use crate::*;

const REGISTRY_SCHEMA_VERSION: u32 = 1;
const INSTALL_TICKET_TTL: Duration = Duration::from_secs(300);
const MAX_PENDING_INSTALLS: usize = 4;
const MAX_STATUSES: usize = 256;
const UNLOAD_BUDGET: Duration = Duration::from_millis(500);
const CANCELLATION_BUDGET: Duration = Duration::from_millis(500);
const PACKAGE_SOURCE_LIMIT: u64 = 20 * 1024 * 1024;
const CONFIG_SIZE_LIMIT: usize = 64 * 1024;
const MAX_ATTACH_TOTAL_BYTES: u64 = 256 * 1024 * 1024;
const MAX_PENDING_CAPTURES: usize = 32;

const BINDING_PENDING: u8 = 0;
pub(crate) const BINDING_PUBLISHED: u8 = 1;
const BINDING_REVOKED: u8 = 2;

pub(crate) struct PluginCoordinator {
    shared: OnceLock<Weak<Shared>>,
    storage: StateMutex<Option<Arc<DataPluginStorage>>>,
    pub(crate) host: OnceLock<Arc<plugins::PluginHost>>,
    pub(crate) services: OnceLock<Arc<dyn plugins::HostServices>>,
    runtime: OnceLock<tokio::runtime::Handle>,
    startup_error: StateMutex<Option<AppError>>,
    state: StateRwLock<PluginState>,
    pub(crate) registry_lock: AsyncMutex<()>,
    next_generation: AtomicU64,
    shutting_down: AtomicBool,
    pending_cancelled: StateMutex<Vec<(plugins::PluginHandle, plugins::NodeLease)>>,
    browser_sessions: AsyncMutex<
        HashMap<(plugins::PluginId, plugins::PluginGeneration), Arc<PluginBrowserSessionState>>,
    >,
    pending_captures: StateMutex<HashMap<String, PendingCaptureAdoption>>,
    pub(crate) assistant_revision: AtomicU64,
    pub(crate) pending_assistant_confirmations:
        StateMutex<HashMap<String, crate::plugin_assistant::PendingAssistantConfirmation>>,
    pub(crate) pending_policy_confirmations:
        StateMutex<HashMap<String, crate::plugin_assistant::PendingAssistantConfirmation>>,
    pub(crate) surface_cache: StateMutex<SurfaceCache>,
    max_system_prompt_chars: AtomicUsize,
    pub(crate) assistant_hook_lock: AsyncMutex<()>,
    pub(crate) assistant_runtime_lock: AsyncMutex<()>,
}

struct PluginBrowserSessionState {
    session: Arc<connectors::ManagedBrowserSession>,
    staging_root: PathBuf,
    staging_uploads_dir: PathBuf,
    staged_uploads: StateMutex<Vec<PathBuf>>,
    staged_downloads: StateMutex<HashMap<String, connectors::ManagedDownloadRecord>>,
    listener: StateMutex<Option<tokio::task::JoinHandle<()>>>,
}

fn inspection_bundled_resources<'a>(
    files: impl Iterator<Item = (&'a plugins::PackagePath, &'a [u8])>,
    root: &str,
) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for (path, _) in files {
        let mut segments = path.as_str().split('/');
        if segments.next() != Some(root) {
            continue;
        }
        let Some(name) = segments.next() else {
            continue;
        };
        if name.is_empty() || names.iter().any(|existing| existing.as_str() == name) {
            continue;
        }
        names.push(name.to_owned());
    }
    names
}

fn abort_session_listener(state: &PluginBrowserSessionState) {
    if let Some(listener) = state
        .listener
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .take()
    {
        listener.abort();
    }
}

fn discard_staged_downloads(state: &PluginBrowserSessionState, capture_id: &str) {
    let discarded: Vec<PathBuf> = {
        let mut downloads = state
            .staged_downloads
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut paths = Vec::new();
        downloads.retain(|_, record| {
            if record.capture_id().as_str() == capture_id {
                paths.push(record.staged_path().to_path_buf());
                false
            } else {
                true
            }
        });
        paths
    };
    discard_staged_captures(&discarded);
}

fn discard_session_files(state: &PluginBrowserSessionState) {
    let upload_paths: Vec<PathBuf> = state
        .staged_uploads
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .drain(..)
        .collect();
    discard_staged_captures(&upload_paths);
    let download_paths: Vec<PathBuf> = state
        .staged_downloads
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .drain()
        .map(|(_, record)| record.staged_path().to_path_buf())
        .collect();
    discard_staged_captures(&download_paths);
    remove_staging_dir(&state.staging_root);
}

fn remove_staging_dir(path: &std::path::Path) {
    if path.exists() && std::fs::remove_dir_all(path).is_err() {
        logging::debug!("failed to remove browser plugin staging directory");
    }
}

#[derive(Clone)]
struct PendingCaptureAdoption {
    confirmation: PluginCaptureConfirmation,
    staged_path: PathBuf,
    mime_type: String,
    sha256_hex: String,
    provenance: crate::media_generation::ExternalOutputProvenance,
    expected_media_type: plugins::PluginMediaType,
}

#[derive(Clone)]
pub(crate) struct MediaProviderInstance {
    pub(crate) handle: plugins::PluginHandle,
    pub(crate) name: String,
    pub(crate) version: semver::Version,
    pub(crate) digest: plugins::PackageDigest,
    pub(crate) generation: PluginGeneration,
    pub(crate) provider_ids: Vec<String>,
    pub(crate) grants: plugins::PermissionGrants,
}

pub(crate) struct PluginState {
    generation: PluginGeneration,
    pub(crate) plugins: BTreeMap<plugins::PluginId, InstalledRecord>,
    bindings: HashMap<(plugins::PluginId, plugins::PackageDigest), Arc<ActivationBinding>>,
    actions: HashMap<PluginNodeLease, NodeActionEntry>,
    running_actions: HashMap<ActionReservation, RunningAction>,
    statuses: HashMap<PluginNodeLease, NodeStatusEntry>,
    pending_installs: HashMap<String, PendingInstall>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct ActionReservation(String);

impl ActionReservation {
    fn new() -> Self {
        Self(Uuid::new_v4().simple().to_string())
    }
}

#[derive(Clone)]
struct RunningAction {
    plugin: plugins::PluginId,
    runtime_generation: plugins::PluginGeneration,
    canvas: WorkspacePath,
    symbol: SymbolId,
}

struct RunningActionGuard<'a> {
    coordinator: &'a PluginCoordinator,
    reservation: ActionReservation,
}

impl Drop for RunningActionGuard<'_> {
    fn drop(&mut self) {
        self.coordinator.release_running_action(&self.reservation);
    }
}

pub(crate) struct InstalledRecord {
    pub(crate) plugin: plugins::PluginId,
    pub(crate) name: String,
    pub(crate) version: semver::Version,
    world: String,
    pub(crate) digest: plugins::PackageDigest,
    pub(crate) enabled: bool,
    generation: PluginGeneration,
    installed_at_ms: u64,
    pub(crate) permissions: Vec<String>,
    settings_page: bool,
    node_action_count: usize,
    pub(crate) status: PluginRuntimeStatus,
    pub(crate) handle: Option<plugins::PluginHandle>,
    pub(crate) hook_handle: Option<plugins::PluginHandle>,
    pub(crate) hook_status: PluginAssistantHookStatus,
    pub(crate) runtime_handle: Option<plugins::PluginHandle>,
    pub(crate) runtime_status: PluginAssistantHookStatus,
    pub(crate) binding: Option<Arc<ActivationBinding>>,
    settings: Option<Arc<AsyncMutex<SettingsPageState>>>,
    localization: Option<Arc<plugins::Localization>>,
    pub(crate) assistant: Option<RegistryAssistant>,
    pub(crate) assistant_contributions: Option<plugins::AssistantContributions>,
    pub(crate) assistant_revision: u64,
    pub(crate) sections_revision: u64,
    pub(crate) unpacked_dir: Option<PathBuf>,
    pub(crate) assistant_grants: plugins::PermissionGrants,
    pub(crate) content_selection: Option<plugins::ContentSelection>,
    pub(crate) policy_limits: Option<plugins::RuntimeLimits>,
}

impl InstalledRecord {
    fn summary(&self) -> InstalledPlugin {
        InstalledPlugin::new(
            self.plugin.clone(),
            self.name.clone(),
            self.version.clone(),
            self.world.clone(),
            self.digest.clone(),
            self.enabled,
            self.generation,
            self.installed_at_ms,
            self.permissions.clone(),
            self.settings_page,
            self.node_action_count,
            self.status.clone(),
        )
    }
}

struct PluginMetadata {
    name: String,
    version: semver::Version,
    world: String,
    permissions: Vec<String>,
    settings_page: bool,
    node_action_count: usize,
    assistant_contributions: Option<plugins::AssistantContributions>,
}

pub(crate) struct ActivationBinding {
    pub(crate) plugin: plugins::PluginId,
    pub(crate) digest: plugins::PackageDigest,
    pub(crate) generation: PluginGeneration,
    pub(crate) main_generation: OnceLock<plugins::PluginGeneration>,
    pub(crate) hook_generation: std::sync::Mutex<Option<plugins::PluginGeneration>>,
    pub(crate) runtime_generation: std::sync::Mutex<Option<plugins::PluginGeneration>>,
    pub(crate) manifest: Arc<plugins::PluginManifest>,
    pub(crate) grants: plugins::PermissionGrants,
    config: AsyncMutex<PluginConfigState>,
    pub(crate) status: AtomicU8,
}

struct PluginConfigState {
    revision: String,
    json: String,
    bound: bool,
}

impl ActivationBinding {
    pub(crate) fn effective_grants(&self) -> plugins::PermissionGrants {
        self.grants.intersect(self.manifest.permissions())
    }
}

#[derive(Default)]
struct SettingsPageState {
    revision: u64,
    locale: String,
    tree: Option<Arc<plugins::UiTree>>,
    loaded: bool,
    in_flight: Arc<AtomicBool>,
}

struct SettingsInFlightGuard {
    flag: Arc<AtomicBool>,
}

impl SettingsInFlightGuard {
    fn acquire(flag: &Arc<AtomicBool>) -> Option<Self> {
        flag.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()
            .map(|_| Self {
                flag: Arc::clone(flag),
            })
    }
}

impl Drop for SettingsInFlightGuard {
    fn drop(&mut self) {
        self.flag.store(false, Ordering::Release);
    }
}

struct PendingInstall {
    bytes: Arc<[u8]>,
    verified: Arc<plugins::VerifiedPackage>,
    locale: String,
    created_at: Instant,
    expires_at: Instant,
}

struct NodeActionEntry {
    lease: plugins::NodeLease,
    node: plugins::NodeBinding,
    plugin: plugins::PluginId,
    app_generation: PluginGeneration,
    runtime_generation: plugins::PluginGeneration,
    project: ProjectEpoch,
    project_id: u64,
    canvas: WorkspacePath,
    symbol: SymbolId,
    cancel: CancellationToken,
    handle: plugins::PluginHandle,
}

#[derive(Clone)]
struct NodeStatusEntry {
    project: ProjectEpoch,
    canvas: WorkspacePath,
    node: SymbolId,
    plugin: plugins::PluginId,
    generation: PluginGeneration,
    lease: PluginNodeLease,
    label_key: String,
    cancellable: bool,
    created_at: Instant,
}

struct StatusEvent {
    project: ProjectEpoch,
    canvas: WorkspacePath,
    node: SymbolId,
    plugin: plugins::PluginId,
    generation: PluginGeneration,
    lease: PluginNodeLease,
    present: bool,
}

struct LoadOutcome {
    handle: plugins::PluginHandle,
    binding: Arc<ActivationBinding>,
    settings: Arc<AsyncMutex<SettingsPageState>>,
    localization: Arc<plugins::Localization>,
}

struct SettingsTarget {
    handle: plugins::PluginHandle,
    generation: PluginGeneration,
    settings: Arc<AsyncMutex<SettingsPageState>>,
    localization: Arc<plugins::Localization>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct RegistryDocument {
    schema_version: u32,
    #[serde(default = "default_max_system_prompt_chars")]
    max_system_prompt_chars: usize,
    #[serde(default)]
    pub(crate) plugins: Vec<RegistryEntry>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

fn default_max_system_prompt_chars() -> usize {
    DEFAULT_MAX_SYSTEM_PROMPT_CHARS
}

impl RegistryDocument {
    pub(crate) fn empty() -> Self {
        Self {
            schema_version: REGISTRY_SCHEMA_VERSION,
            max_system_prompt_chars: default_max_system_prompt_chars(),
            plugins: Vec::new(),
            extra: Map::new(),
        }
    }

    pub(crate) fn find(&self, plugin: &plugins::PluginId) -> Option<&RegistryEntry> {
        self.plugins
            .iter()
            .find(|entry| entry.id == plugin.as_str())
    }

    pub(crate) fn find_mut(&mut self, plugin: &plugins::PluginId) -> Option<&mut RegistryEntry> {
        self.plugins
            .iter_mut()
            .find(|entry| entry.id == plugin.as_str())
    }

    pub(crate) fn upsert(&mut self, entry: RegistryEntry) {
        match self
            .plugins
            .iter_mut()
            .find(|existing| existing.id == entry.id)
        {
            Some(existing) => *existing = entry,
            None => self.plugins.push(entry),
        }
        self.plugins.sort_by(|left, right| left.id.cmp(&right.id));
    }

    pub(crate) fn remove(&mut self, plugin: &plugins::PluginId) -> Option<RegistryEntry> {
        let index = self
            .plugins
            .iter()
            .position(|entry| entry.id == plugin.as_str())?;
        Some(self.plugins.remove(index))
    }

    pub(crate) fn to_bytes(&self) -> Result<Vec<u8>, plugins::PluginError> {
        let mut bytes = serde_json::to_vec_pretty(self).map_err(|_| {
            plugins::PluginError::new(plugins::PluginErrorCode::CapabilityUnavailable)
        })?;
        bytes.push(b'\n');
        Ok(bytes)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct RegistryEntry {
    pub(crate) id: String,
    active_digest: String,
    version: String,
    pub(crate) enabled: bool,
    #[serde(default)]
    approved_permissions: RegistryPermissions,
    #[serde(default)]
    installed_at_ms: u64,
    #[serde(default = "default_config_bound")]
    config_bound: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) assistant: Option<RegistryAssistant>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) content_selection: Option<plugins::ContentSelection>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) policy_limits: Option<plugins::RuntimeLimits>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

impl RegistryEntry {
    #[expect(
        clippy::too_many_arguments,
        reason = "the registry entry mirrors the persisted schema"
    )]
    fn new(
        plugin: &plugins::PluginId,
        digest: &plugins::PackageDigest,
        version: &semver::Version,
        enabled: bool,
        grants: &plugins::PermissionGrants,
        installed_at_ms: u64,
        config_bound: bool,
        assistant: Option<RegistryAssistant>,
        content_selection: Option<plugins::ContentSelection>,
        policy_limits: Option<plugins::RuntimeLimits>,
        extra: Map<String, Value>,
    ) -> Self {
        Self {
            id: plugin.as_str().to_owned(),
            active_digest: digest.to_hex(),
            version: version.to_string(),
            enabled,
            approved_permissions: RegistryPermissions::from_grants(grants),
            installed_at_ms,
            config_bound,
            assistant,
            content_selection,
            policy_limits,
            extra,
        }
    }

    fn digest(&self) -> Result<plugins::PackageDigest, plugins::PluginError> {
        plugins::PackageDigest::parse_hex(&self.active_digest)
    }

    fn version(&self) -> Result<semver::Version, plugins::PluginError> {
        semver::Version::parse(&self.version)
            .map_err(|_| plugins::PluginError::new(plugins::PluginErrorCode::CapabilityUnavailable))
    }

    fn grants(&self) -> plugins::PermissionGrants {
        self.approved_permissions.to_grants()
    }
}

fn default_config_bound() -> bool {
    true
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct RegistryPermissions {
    #[serde(default)]
    network_origins: Vec<String>,
    #[serde(default)]
    node_read: bool,
    #[serde(default)]
    node_status: bool,
    #[serde(default)]
    node_output: bool,
    #[serde(default)]
    node_write: bool,
    #[serde(default)]
    storage: bool,
    #[serde(default)]
    assistant_prompt: bool,
    #[serde(default)]
    assistant_prompt_replace: bool,
    #[serde(default)]
    assistant_input: bool,
    #[serde(default)]
    assistant_observe: bool,
    #[serde(default)]
    assistant_tools: bool,
    #[serde(default)]
    assistant_commands: bool,
    #[serde(default)]
    assistant_step: bool,
    #[serde(default)]
    assistant_request_view: bool,
    #[serde(default)]
    assistant_history: bool,
    #[serde(default)]
    assistant_stream: bool,
    #[serde(default)]
    assistant_retry: bool,
    #[serde(default)]
    assistant_model_params: bool,
    #[serde(default)]
    assistant_tool_results: bool,
    #[serde(default)]
    assistant_policy: bool,
    #[serde(default)]
    assistant_surface: bool,
    #[serde(default)]
    workspace_read: bool,
    #[serde(default)]
    browser_control_origins: Vec<String>,
    #[serde(default)]
    browser_external_origins: Vec<String>,
    #[serde(default)]
    browser_signin_origins: Vec<String>,
    #[serde(default)]
    browser_attach: bool,
    #[serde(default)]
    browser_capture: bool,
    #[serde(default)]
    loopback: bool,
}

impl RegistryPermissions {
    fn from_grants(grants: &plugins::PermissionGrants) -> Self {
        Self {
            network_origins: grants.network_origins().iter().cloned().collect(),
            node_read: grants.node_read(),
            node_status: grants.node_status(),
            node_output: grants.node_output(),
            node_write: grants.node_write(),
            storage: grants.storage(),
            assistant_prompt: grants.assistant_prompt(),
            assistant_prompt_replace: grants.assistant_prompt_replace(),
            assistant_input: grants.assistant_input(),
            assistant_observe: grants.assistant_observe(),
            assistant_tools: grants.assistant_tools(),
            assistant_commands: grants.assistant_commands(),
            assistant_step: grants.assistant_step(),
            assistant_request_view: grants.assistant_request_view(),
            assistant_history: grants.assistant_history(),
            assistant_stream: grants.assistant_stream(),
            assistant_retry: grants.assistant_retry(),
            assistant_model_params: grants.assistant_model_params(),
            assistant_tool_results: grants.assistant_tool_results(),
            assistant_policy: grants.assistant_policy(),
            assistant_surface: grants.assistant_surface(),
            workspace_read: grants.workspace_read(),
            browser_control_origins: grants.browser_control_origins().iter().cloned().collect(),
            browser_external_origins: grants.browser_external_origins().iter().cloned().collect(),
            browser_signin_origins: grants.browser_signin_origins().iter().cloned().collect(),
            browser_attach: grants.browser_attach(),
            browser_capture: grants.browser_capture(),
            loopback: grants.permits_loopback(),
        }
    }

    fn to_grants(&self) -> plugins::PermissionGrants {
        plugins::PermissionGrants::default()
            .with_network_origins(self.network_origins.iter().cloned())
            .with_node_read(self.node_read)
            .with_node_status(self.node_status)
            .with_node_output(self.node_output)
            .with_node_write(self.node_write)
            .with_storage(self.storage)
            .with_assistant_prompt(self.assistant_prompt)
            .with_assistant_prompt_replace(self.assistant_prompt_replace)
            .with_assistant_input(self.assistant_input)
            .with_assistant_observe(self.assistant_observe)
            .with_assistant_tools(self.assistant_tools)
            .with_assistant_commands(self.assistant_commands)
            .with_assistant_step(self.assistant_step)
            .with_assistant_request_view(self.assistant_request_view)
            .with_assistant_history(self.assistant_history)
            .with_assistant_stream(self.assistant_stream)
            .with_assistant_retry(self.assistant_retry)
            .with_assistant_model_params(self.assistant_model_params)
            .with_assistant_tool_results(self.assistant_tool_results)
            .with_assistant_policy(self.assistant_policy)
            .with_assistant_surface(self.assistant_surface)
            .with_workspace_read(self.workspace_read)
            .with_browser_control_origins(self.browser_control_origins.iter().cloned())
            .with_browser_external_origins(self.browser_external_origins.iter().cloned())
            .with_browser_signin_origins(self.browser_signin_origins.iter().cloned())
            .with_browser_attach(self.browser_attach)
            .with_browser_capture(self.browser_capture)
            .with_loopback(self.loopback)
    }
}

pub(crate) struct RegistryRead {
    pub(crate) document: RegistryDocument,
    pub(crate) revision: Option<String>,
}

impl PluginCoordinator {
    pub(crate) fn new() -> Self {
        Self {
            shared: OnceLock::new(),
            storage: StateMutex::new(None),
            host: OnceLock::new(),
            services: OnceLock::new(),
            runtime: OnceLock::new(),
            startup_error: StateMutex::new(None),
            state: StateRwLock::new(PluginState {
                generation: PluginGeneration::new(0),
                plugins: BTreeMap::new(),
                bindings: HashMap::new(),
                actions: HashMap::new(),
                running_actions: HashMap::new(),
                statuses: HashMap::new(),
                pending_installs: HashMap::new(),
            }),
            registry_lock: AsyncMutex::new(()),
            next_generation: AtomicU64::new(0),
            shutting_down: AtomicBool::new(false),
            pending_cancelled: StateMutex::new(Vec::new()),
            browser_sessions: AsyncMutex::new(HashMap::new()),
            pending_captures: StateMutex::new(HashMap::new()),
            assistant_revision: AtomicU64::new(0),
            pending_assistant_confirmations: StateMutex::new(HashMap::new()),
            pending_policy_confirmations: StateMutex::new(HashMap::new()),
            surface_cache: StateMutex::new(SurfaceCache::default()),
            max_system_prompt_chars: AtomicUsize::new(DEFAULT_MAX_SYSTEM_PROMPT_CHARS),
            assistant_hook_lock: AsyncMutex::new(()),
            assistant_runtime_lock: AsyncMutex::new(()),
        }
    }

    pub(crate) async fn start(
        &self,
        handle: &AppHandle,
        storage: Result<DataPluginStorage, AppError>,
    ) -> Result<(), AppError> {
        if self.shutting_down.load(Ordering::SeqCst) {
            return Ok(());
        }
        if self.shared.set(Arc::downgrade(&handle.0)).is_err() {
            logging::warn!("app.plugin_coordinator_shared_handle_already_initialized");
        }
        let storage = match storage {
            Ok(storage) => Arc::new(storage),
            Err(error) => {
                self.store_startup_error(error.clone());
                return Err(error);
            }
        };
        *self
            .storage
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(storage.clone());
        let runtime = handle.0.runtime.clone();
        if self.runtime.set(runtime.clone()).is_err() {
            logging::warn!("app.plugin_coordinator_runtime_already_initialized");
        }
        let host = match plugins::PluginHost::new(
            plugins::HostConfig::new(runtime)
                .with_cache_directory(handle.0.data_directory.join("plugins").join("compiled")),
        ) {
            Ok(host) => Arc::new(host),
            Err(error) => {
                let error: AppError = error.into();
                self.store_startup_error(error.clone());
                return Err(error);
            }
        };
        if self.host.set(host).is_err() {
            logging::warn!("app.plugin_host_already_initialized");
        }
        let services: Arc<dyn plugins::HostServices> =
            Arc::new(AppPluginHost::new(Arc::downgrade(&handle.0)));
        if self.services.set(services).is_err() {
            logging::warn!("app.plugin_host_services_already_initialized");
        }
        match self.load_enabled(handle, &storage).await {
            Ok(()) => Ok(()),
            Err(error) => {
                self.store_startup_error(error.clone());
                Err(error)
            }
        }
    }

    pub(crate) fn invalidate_project(&self, project_id: u64) {
        let (entries, statuses) = {
            let mut state = self.state_mut();
            let leases: Vec<PluginNodeLease> = state
                .actions
                .iter()
                .filter(|(_, entry)| entry.project_id == project_id)
                .map(|(lease, _)| lease.clone())
                .collect();
            let mut entries = Vec::new();
            let mut statuses = Vec::new();
            for lease in leases {
                if let Some(status) = state.statuses.remove(&lease) {
                    statuses.push(status_event(&status, false));
                }
                if let Some(entry) = state.actions.remove(&lease) {
                    entry.cancel.cancel();
                    entries.push((entry.handle.clone(), entry.lease.clone()));
                }
            }
            (entries, statuses)
        };
        self.push_pending(entries);
        if let Ok(handle) = self.handle() {
            emit_status_events(&handle, statuses);
        }
        let records: Vec<plugins::PluginHandle> = self
            .state()
            .plugins
            .values()
            .filter_map(|record| record.handle.clone())
            .collect();
        let mut browser_captures = Vec::new();
        for record in records {
            let captures = record.scope().take_captures();
            if !captures.is_empty() {
                browser_captures.push((record.id().clone(), record.generation(), captures));
            }
            record.scope().set_project(None);
        }
        if !browser_captures.is_empty()
            && let Some(runtime) = self.runtime.get()
            && let Ok(app) = self.handle()
        {
            runtime.spawn(async move {
                for (plugin, generation, captures) in browser_captures {
                    app.0
                        .plugins
                        .disarm_session_captures(&plugin, generation, &captures)
                        .await;
                }
            });
        }
    }

    pub(crate) async fn on_project_closed(&self, _project_id: u64) {
        let pending = {
            let mut values = self
                .pending_cancelled
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            std::mem::take(&mut *values)
        };
        let deadline = Instant::now() + CANCELLATION_BUDGET;
        for (handle, lease) in pending {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            match tokio::time::timeout(
                remaining,
                handle.notify_host_event(plugins::HostEvent::NodeCancelled(lease)),
            )
            .await
            {
                Ok(Ok(())) => {}
                Ok(Err(error)) => {
                    let dropped_store = plugin_call_dropped_store(error.code());
                    let error = plugin_error_to_app_error(&handle, error);
                    logging::warn!(
                        error.code = %error.code().as_str(),
                        "app.plugin_node_cancellation_failed"
                    );
                    if let Ok(app) = self.handle() {
                        self.mark_runtime_fault(&app, &handle, &error);
                    }
                    if dropped_store {
                        self.invalidate_settings_cache(handle.id()).await;
                    }
                }
                Err(_) => {}
            }
        }
        self.close_all_browser_sessions().await;
    }

    pub(crate) async fn on_shutdown(&self) {
        if self.shutting_down.swap(true, Ordering::SeqCst) {
            return;
        }
        {
            let mut state = self.state_mut();
            for (_, entry) in state.actions.drain() {
                entry.cancel.cancel();
            }
            state.statuses.clear();
            state.bindings.clear();
            state.pending_installs.clear();
        }
        self.pending_assistant_confirmations
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clear();
        self.pending_policy_confirmations
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clear();
        self.surface_cache
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clear();
        self.pending_cancelled
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clear();
        let records: Vec<(plugins::PluginId, plugins::PluginHandle)> = self
            .state()
            .plugins
            .values()
            .filter_map(|record| {
                record
                    .handle
                    .clone()
                    .map(|handle| (record.plugin.clone(), handle))
            })
            .collect();
        self.close_all_browser_sessions().await;
        if let Some(host) = self.host.get() {
            for (plugin, handle) in records {
                unload_bounded(host, &plugin, handle.generation()).await;
            }
        }
        self.storage
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take();
    }

    pub(crate) fn inventory(&self) -> Result<PluginInventory, AppError> {
        if let Some(error) = self.startup_error() {
            return Err(error);
        }
        let state = self.state();
        let mut plugins: Vec<InstalledPlugin> = state
            .plugins
            .values()
            .map(InstalledRecord::summary)
            .collect();
        plugins.sort_by(|left, right| left.plugin().cmp(right.plugin()));
        Ok(PluginInventory::new(state.generation, plugins))
    }

    pub(crate) fn plugin_installed(&self, plugin: &plugins::PluginId) -> bool {
        self.state().plugins.contains_key(plugin)
    }

    pub(crate) fn max_system_prompt_chars(&self) -> usize {
        self.max_system_prompt_chars.load(Ordering::SeqCst)
    }

    pub(crate) async fn set_max_system_prompt_chars(
        &self,
        handle: &AppHandle,
        chars: usize,
    ) -> Result<usize, AppError> {
        handle.state().available()?;
        if !(MIN_MAX_SYSTEM_PROMPT_CHARS..=MAX_MAX_SYSTEM_PROMPT_CHARS).contains(&chars) {
            return Err(plugins::PluginError::new(plugins::PluginErrorCode::InvalidInput).into());
        }
        let cancel = CancellationToken::new();
        let guard = self.registry_lock.lock().await;
        let storage = self.storage()?;
        let read = self.read_registry(&storage, &cancel).await?;
        let mut registry = read.document;
        if registry.max_system_prompt_chars != chars {
            registry.max_system_prompt_chars = chars;
            self.write_registry(&storage, &registry, read.revision.as_deref(), &cancel)
                .await
                .map_err(|error| {
                    if error.code() == plugins::PluginErrorCode::StaleHandle {
                        stale_error()
                    } else {
                        error
                    }
                })?;
        }
        drop(guard);
        self.max_system_prompt_chars.store(chars, Ordering::SeqCst);
        Ok(chars)
    }

    pub(crate) fn media_provider_instances(&self) -> Vec<MediaProviderInstance> {
        let state = self.state();
        let mut instances = Vec::new();
        for record in state.plugins.values() {
            if !record.enabled {
                continue;
            }
            let Some(handle) = &record.handle else {
                continue;
            };
            if handle.state() != plugins::PluginState::Active
                || handle.manifest().world() != plugins::PluginWorld::MediaProvider
            {
                continue;
            }
            let Some(binding) = &record.binding else {
                continue;
            };
            if binding.status.load(Ordering::SeqCst) != BINDING_PUBLISHED {
                continue;
            }
            let provider_ids: Vec<String> = handle
                .manifest()
                .contributions()
                .media_providers()
                .iter()
                .map(|provider| provider.id().to_owned())
                .collect();
            if provider_ids.is_empty() {
                continue;
            }
            instances.push(MediaProviderInstance {
                handle: handle.clone(),
                name: record.name.clone(),
                version: record.version.clone(),
                digest: record.digest.clone(),
                generation: record.generation,
                provider_ids,
                grants: binding.effective_grants(),
            });
        }
        instances.sort_by(|left, right| left.handle.id().cmp(right.handle.id()));
        instances
    }

    fn plugin_call_error(
        &self,
        handle: &AppHandle,
        plugin_handle: &plugins::PluginHandle,
        error: plugins::PluginError,
    ) -> AppError {
        let error = plugin_error_to_app_error(plugin_handle, error);
        self.mark_runtime_fault(handle, plugin_handle, &error);
        error
    }

    pub(crate) fn mark_runtime_fault(
        &self,
        handle: &AppHandle,
        plugin_handle: &plugins::PluginHandle,
        error: &AppError,
    ) {
        if plugin_handle.state() != plugins::PluginState::Faulted {
            return;
        }
        self.apply_runtime_fault(handle, plugin_handle, error);
    }

    pub(crate) fn spawn_release_runtime_instance(
        &self,
        plugin: &plugins::PluginId,
        generation: plugins::PluginGeneration,
    ) {
        let Some(host) = self.host.get().cloned() else {
            return;
        };
        let Some(runtime) = self.runtime.get().cloned() else {
            return;
        };
        let plugin = plugin.clone();
        runtime.spawn(async move {
            host.release_runtime_instance(&plugin, generation).await;
        });
    }

    pub(crate) fn apply_runtime_fault(
        &self,
        handle: &AppHandle,
        plugin_handle: &plugins::PluginHandle,
        error: &AppError,
    ) {
        let mut plugin_faulted = false;
        let mut assistant_changed = false;
        let mut release_generation = None;
        let mut release_hook = false;
        let mut release_runtime = false;
        {
            let mut state = self.state_mut();
            let Some(record) = state.plugins.get_mut(plugin_handle.id()) else {
                return;
            };
            match plugin_handle.role() {
                plugins::PluginInstanceRole::Hook => {
                    let matches_hook = record
                        .hook_handle
                        .as_ref()
                        .is_some_and(|hook| hook.generation() == plugin_handle.generation())
                        || record.binding.as_ref().is_some_and(|binding| {
                            *binding
                                .hook_generation
                                .lock()
                                .unwrap_or_else(|poisoned| poisoned.into_inner())
                                == Some(plugin_handle.generation())
                        });
                    if !matches_hook {
                        return;
                    }
                    if matches!(&record.hook_status, PluginAssistantHookStatus::Faulted { .. }) {
                        return;
                    }
                    record.hook_status = PluginAssistantHookStatus::Faulted {
                        at_ms: now_ms(),
                        reason: error.clone(),
                    };
                    assistant_changed = true;
                }
                plugins::PluginInstanceRole::Runtime => {
                    let matches_runtime = record
                        .runtime_handle
                        .as_ref()
                        .is_some_and(|runtime| runtime.generation() == plugin_handle.generation())
                        || record.binding.as_ref().is_some_and(|binding| {
                            *binding
                                .runtime_generation
                                .lock()
                                .unwrap_or_else(|poisoned| poisoned.into_inner())
                                == Some(plugin_handle.generation())
                        });
                    if !matches_runtime {
                        return;
                    }
                    if matches!(
                        &record.runtime_status,
                        PluginAssistantHookStatus::Faulted { .. }
                    ) {
                        return;
                    }
                    record.runtime_status = PluginAssistantHookStatus::Faulted {
                        at_ms: now_ms(),
                        reason: error.clone(),
                    };
                    assistant_changed = true;
                }
                plugins::PluginInstanceRole::Main => {
                    if record.handle.as_ref().map(|current| current.generation())
                        != Some(plugin_handle.generation())
                    {
                        return;
                    }
                    if matches!(&record.status, PluginRuntimeStatus::Faulted { .. }) {
                        return;
                    }
                    record.status = PluginRuntimeStatus::Faulted {
                        error: error.clone(),
                    };
                    plugin_faulted = true;
                    let had_hook = record.hook_handle.take().is_some();
                    let had_hook_generation = record
                        .binding
                        .as_ref()
                        .and_then(|binding| {
                            let mut generation = binding
                                .hook_generation
                                .lock()
                                .unwrap_or_else(|poisoned| poisoned.into_inner());
                            generation.take()
                        })
                        .is_some();
                    release_hook = had_hook || had_hook_generation;
                    if had_hook
                        || had_hook_generation
                        || !matches!(&record.hook_status, PluginAssistantHookStatus::Inactive)
                    {
                        record.hook_status = PluginAssistantHookStatus::Inactive;
                        assistant_changed = true;
                    }
                    let had_runtime = record.runtime_handle.take().is_some();
                    let had_runtime_generation = record
                        .binding
                        .as_ref()
                        .and_then(|binding| {
                            let mut generation = binding
                                .runtime_generation
                                .lock()
                                .unwrap_or_else(|poisoned| poisoned.into_inner());
                            generation.take()
                        })
                        .is_some();
                    release_runtime = had_runtime || had_runtime_generation;
                    if had_runtime
                        || had_runtime_generation
                        || !matches!(&record.runtime_status, PluginAssistantHookStatus::Inactive)
                    {
                        record.runtime_status = PluginAssistantHookStatus::Inactive;
                        assistant_changed = true;
                    }
                    release_generation = Some(plugin_handle.generation());
                }
            }
        }
        if plugin_faulted {
            let generation = self.bump_inventory();
            emit_plugins_changed(handle, generation);
        }
        if assistant_changed {
            self.bump_assistant_revision();
            emit_plugin_assistant_changed(handle, plugin_handle.id().clone());
        }
        if let Some(release_generation) = release_generation {
            if release_hook
                && let Some(host) = self.host.get()
                && let Some(runtime) = self.runtime.get()
            {
                let host = Arc::clone(host);
                let plugin = plugin_handle.id().clone();
                runtime.spawn(async move {
                    if let Err(error) = host
                        .release_hook_instance(&plugin, release_generation)
                        .await
                    {
                        logging::warn!(
                            error.code = %error.code().as_str(),
                            "app.plugin_generation_unload_failed"
                        );
                    }
                });
            }
            if release_runtime {
                self.spawn_release_runtime_instance(plugin_handle.id(), release_generation);
            }
        }
    }

    async fn invalidate_settings_cache(&self, plugin: &plugins::PluginId) {
        let settings = self
            .state()
            .plugins
            .get(plugin)
            .and_then(|record| record.settings.clone());
        if let Some(settings) = settings {
            let mut state = settings.lock().await;
            state.loaded = false;
            state.tree = None;
        }
    }

    pub(crate) fn plugin_action_running(
        &self,
        plugin: &plugins::PluginId,
        runtime_generation: plugins::PluginGeneration,
    ) -> bool {
        self.state().running_actions.values().any(|action| {
            &action.plugin == plugin && action.runtime_generation == runtime_generation
        })
    }

    fn release_running_action(&self, reservation: &ActionReservation) {
        let changed = {
            let mut state = self.state_mut();
            let Some(removed) = state.running_actions.remove(reservation) else {
                return;
            };
            let still_running = state.running_actions.values().any(|action| {
                &action.plugin == &removed.plugin
                    && action.runtime_generation == removed.runtime_generation
            });
            if still_running {
                None
            } else {
                Some(removed.plugin)
            }
        };
        if let Some(plugin) = changed
            && let Ok(handle) = self.handle()
        {
            emit_plugin_activity_changed(&handle, plugin);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    fn reserve_running_action(
        &self,
        plugin: &plugins::PluginId,
        runtime_generation: plugins::PluginGeneration,
        canvas: &WorkspacePath,
        symbol: &SymbolId,
        node_generating: bool,
    ) -> Result<(ActionReservation, bool), plugins::PluginError> {
        let mut state = self.state_mut();
        reserve_running_action(
            &mut state,
            plugin,
            runtime_generation,
            canvas,
            symbol,
            node_generating,
        )
    }

    pub(crate) fn node_actions(
        &self,
        handle: &AppHandle,
        node: &SymbolId,
        locale: &str,
    ) -> Result<Vec<PluginNodeAction>, AppError> {
        let Ok(scope) = handle.capture_semantic_scope() else {
            return Ok(Vec::new());
        };
        let Some(row) = scope.snapshot().resolve_row(node.as_str()) else {
            return Ok(Vec::new());
        };
        if row.category() != SymbolCategory::GenerationNode {
            return Ok(Vec::new());
        }
        let Some(media) = row_media_type(row).and_then(plugin_media_type) else {
            return Ok(Vec::new());
        };
        let node_key = NodeKey::new(row.scope().clone(), node.clone());
        let running: Vec<RunningAction> =
            self.state().running_actions.values().cloned().collect();
        let node_busy = handle.is_node_generating(&node_key)
            || running
                .iter()
                .any(|action| node_key_for_canvas(&action.canvas, &action.symbol) == node_key);
        let mut actions = Vec::new();
        let records: Vec<InstalledRecord> = self
            .state()
            .plugins
            .values()
            .filter(|record| record.enabled)
            .map(clone_record)
            .collect();
        for record in records {
            let Some(plugin_handle) = &record.handle else {
                continue;
            };
            if plugin_handle.state() != plugins::PluginState::Active {
                continue;
            }
            let Some(binding) = &record.binding else {
                continue;
            };
            if binding.status.load(Ordering::SeqCst) != BINDING_PUBLISHED {
                continue;
            }
            let effective_grants = binding.effective_grants();
            if !effective_grants.allows_node_read(media) {
                continue;
            }
            let destinations: Vec<String> =
                effective_grants.network_origins().iter().cloned().collect();
            let plugin_busy = running.iter().any(|action| {
                &action.plugin == &record.plugin
                    && action.runtime_generation == plugin_handle.generation()
            });
            let disabled = node_busy || plugin_busy;
            for contribution in binding.manifest.contributions().node_actions() {
                if !contribution.node_types().contains(&media) {
                    continue;
                }
                let label = plugin_handle
                    .translate(locale, contribution.label_key())
                    .unwrap_or_else(|| contribution.label_key().to_owned());
                actions.push(PluginNodeAction::new(
                    record.plugin.clone(),
                    record.generation,
                    contribution.id().to_owned(),
                    label.clone(),
                    label,
                    destinations.clone(),
                    disabled,
                ));
            }
        }
        actions.sort_by(|left, right| {
            left.plugin()
                .cmp(right.plugin())
                .then_with(|| left.action().cmp(right.action()))
        });
        Ok(actions)
    }

    pub(crate) fn node_statuses(
        &self,
        handle: &AppHandle,
        canvas: &WorkspacePath,
        locale: &str,
    ) -> Vec<PluginNodeStatus> {
        let Ok(scope) = handle.capture_semantic_scope() else {
            return Vec::new();
        };
        let current = scope.epoch();
        let state = self.state();
        let mut statuses = Vec::new();
        for status in state.statuses.values() {
            if &status.project != current || &status.canvas != canvas {
                continue;
            }
            let (label, plugin_name) = match state.plugins.get(&status.plugin) {
                Some(record) => (
                    record
                        .handle
                        .as_ref()
                        .and_then(|handle| handle.translate(locale, &status.label_key))
                        .unwrap_or_else(|| status.label_key.clone()),
                    record.name.clone(),
                ),
                None => (status.label_key.clone(), status.plugin.as_str().to_owned()),
            };
            statuses.push(PluginNodeStatus::new(
                status.plugin.clone(),
                plugin_name,
                status.generation,
                status.project.clone(),
                status.canvas.clone(),
                status.node.clone(),
                status.lease.clone(),
                label,
                status.cancellable,
            ));
        }
        statuses.sort_by(|left, right| {
            left.node()
                .as_str()
                .cmp(right.node().as_str())
                .then_with(|| left.plugin().cmp(right.plugin()))
        });
        statuses
    }

    pub(crate) fn binding_for_call(
        &self,
        call: &plugins::CallContext,
    ) -> Result<Arc<ActivationBinding>, plugins::PluginError> {
        let state = self.state();
        let binding = state
            .bindings
            .get(&(call.plugin().clone(), call.digest().clone()))
            .cloned()
            .ok_or_else(stale_error)?;
        let status = binding.status.load(Ordering::SeqCst);
        if status == BINDING_REVOKED {
            return Err(stale_error());
        }
        if call.purpose() != plugins::CallPurpose::Activate {
            if status != BINDING_PUBLISHED {
                return Err(stale_error());
            }
            let expected = match call.purpose() {
                plugins::CallPurpose::AssistantPromptLayout
                | plugins::CallPurpose::AssistantRuntime => *binding
                    .runtime_generation
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner()),
                plugins::CallPurpose::AssistantPrompt
                | plugins::CallPurpose::AssistantBeforeTurn
                | plugins::CallPurpose::AssistantAfterReply
                | plugins::CallPurpose::AssistantHook => *binding
                    .hook_generation
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner()),
                _ => binding.main_generation.get().copied(),
            };
            if expected != Some(call.generation()) {
                return Err(stale_error());
            }
        }
        Ok(binding)
    }

    pub(crate) fn http_grants_for_call(
        &self,
        call: &plugins::CallContext,
    ) -> Result<(plugins::PermissionGrants, plugins::PermissionSet), plugins::PluginError> {
        let binding = self.binding_for_call(call)?;
        Ok((
            binding.grants.clone(),
            binding.manifest.permissions().clone(),
        ))
    }

    pub(crate) async fn get_config_for_call(
        &self,
        handle: &AppHandle,
        call: &plugins::CallContext,
    ) -> Result<plugins::ConfigDocument, plugins::PluginError> {
        ensure_available(handle)?;
        call.check()?;
        let binding = self.binding_for_call(call)?;
        let config = binding.config.lock().await;
        Ok(plugins::ConfigDocument::new(
            config.revision.clone(),
            config.json.clone(),
        ))
    }

    pub(crate) async fn set_config_for_call(
        &self,
        handle: &AppHandle,
        call: &plugins::CallContext,
        expected_revision: &str,
        json: &str,
    ) -> Result<plugins::ConfigDocument, plugins::PluginError> {
        ensure_available(handle)?;
        call.check()?;
        if call.purpose() == plugins::CallPurpose::Activate {
            return Err(plugins::PluginError::new(
                plugins::PluginErrorCode::PermissionDenied,
            ));
        }
        let binding = self.binding_for_call(call)?;
        let storage = self.storage()?;
        let mut config = binding.config.lock().await;
        if expected_revision != config.revision.as_str() {
            return Err(plugins::PluginError::new(
                plugins::PluginErrorCode::ConfigConflict,
            ));
        }
        let merged = merge_config_json(&binding.manifest, Some(&config.json), json)?;
        let expected = if config.bound {
            Some(config.revision.clone())
        } else {
            storage
                .read_config(&binding.plugin, &binding.digest, call.cancellation())
                .await?
                .map(|document| document.revision().to_owned())
        };
        let document = storage
            .write_config(
                &binding.plugin,
                &binding.digest,
                expected.as_deref(),
                &merged,
                call.cancellation(),
            )
            .await?;
        config.revision = document.revision().to_owned();
        config.json = document.json().to_owned();
        if !config.bound {
            self.mark_config_bound(handle, &binding.plugin, call.cancellation())
                .await?;
            config.bound = true;
        }
        Ok(document)
    }

    async fn mark_config_bound(
        &self,
        _handle: &AppHandle,
        plugin: &plugins::PluginId,
        cancel: &CancellationToken,
    ) -> Result<(), plugins::PluginError> {
        let storage = self.storage()?;
        let _guard = self.registry_lock.lock().await;
        let read = self.read_registry(&storage, cancel).await?;
        let mut document = read.document;
        let Some(entry) = document.find_mut(plugin) else {
            return Ok(());
        };
        if entry.config_bound {
            return Ok(());
        }
        entry.config_bound = true;
        self.write_registry(&storage, &document, read.revision.as_deref(), cancel)
            .await?;
        Ok(())
    }

    pub(crate) async fn read_node_input(
        &self,
        handle: &AppHandle,
        call: &plugins::CallContext,
        node: &plugins::NodeBinding,
    ) -> Result<plugins::NodeInput, plugins::PluginError> {
        ensure_available(handle)?;
        let binding = self.binding_for_call(call)?;
        let identity_check = uses_node_identity_check(&binding);
        check_node_call(call, identity_check)?;
        if call.purpose() != plugins::CallPurpose::NodeAction {
            return Err(plugins::PluginError::new(
                plugins::PluginErrorCode::PermissionDenied,
            ));
        }
        self.ensure_node_lease(call, node, identity_check)?;
        let scope = if identity_check {
            validate_node_identity(handle, node).await?
        } else {
            validate_node_binding(handle, node)?
        };
        if !binding
            .effective_grants()
            .allows_node_read(node.media_type())
        {
            return Err(plugins::PluginError::new(
                plugins::PluginErrorCode::PermissionDenied,
            ));
        }
        let key = node_binding_key(node)?;
        let cancel = call.cancellation().clone();
        let prepared = match tokio::time::timeout(
            call.remaining(),
            handle.prepare_semantic_generation_neutral(&scope, &key, &cancel),
        )
        .await
        {
            Ok(Ok(prepared)) => prepared,
            Ok(Err(error)) if identity_check && error.code().as_str() == "app.cancelled" => {
                return Err(lease_error());
            }
            Ok(Err(_)) => return Err(unavailable_error()),
            Err(_) => {
                return Err(if identity_check {
                    lease_error()
                } else {
                    plugins::PluginError::new(plugins::PluginErrorCode::Timeout)
                });
            }
        };
        let current_session = handle.project_epoch().ok().map(|epoch| epoch.session());
        if current_session != Some(node.epoch()) {
            return Err(stale_error());
        }
        if cancel.is_cancelled() {
            return Err(if identity_check {
                lease_error()
            } else {
                stale_error()
            });
        }
        match prepared {
            PreparedSemanticGeneration::Ready(prepared) => {
                let prompt = compiled_prompt(prepared.plan()).text().to_owned();
                let mut references = Vec::new();
                for (index, source) in prepared.render_inputs().media_sources().iter().enumerate() {
                    let media_type = match source.media_type() {
                        providers::MediaType::Image => plugins::PluginMediaType::Image,
                        providers::MediaType::Video => plugins::PluginMediaType::Video,
                        providers::MediaType::Audio => plugins::PluginMediaType::Audio,
                        _ => continue,
                    };
                    let role = prepared
                        .plan()
                        .slots()
                        .get(index)
                        .map(|slot| slot_role_name(slot.role()))
                        .unwrap_or("reference");
                    let media = plugins::MediaBinding::new(source.path().as_str(), media_type);
                    references.push(plugins::NodeReference::new(role, media, media_type));
                }
                Ok(plugins::NodeInput::new(prompt, references))
            }
            PreparedSemanticGeneration::Invalid(_) => Err(stale_error()),
        }
    }

    pub(crate) async fn read_node_prompt_source(
        &self,
        handle: &AppHandle,
        call: &plugins::CallContext,
        node: &plugins::NodeBinding,
    ) -> Result<plugins::PromptSource, plugins::PluginError> {
        ensure_available(handle)?;
        let binding = self.binding_for_call(call)?;
        let identity_check = uses_node_identity_check(&binding);
        check_node_call(call, identity_check)?;
        if call.purpose() != plugins::CallPurpose::NodeAction {
            return Err(plugins::PluginError::new(
                plugins::PluginErrorCode::PermissionDenied,
            ));
        }
        self.ensure_node_lease(call, node, identity_check)?;
        let scope = if identity_check {
            validate_node_identity(handle, node).await?
        } else {
            validate_node_binding(handle, node)?
        };
        if !binding
            .effective_grants()
            .allows_node_read(node.media_type())
        {
            return Err(plugins::PluginError::new(
                plugins::PluginErrorCode::PermissionDenied,
            ));
        }
        let key = node_binding_key(node)?;
        let row = scope
            .snapshot()
            .core()
            .row_in_scope(key.scope(), key.id().as_str())
            .ok_or_else(stale_error)?;
        let path = WorkspacePath::parse(row.file()).map_err(|_| stale_error())?;
        let (_project_id, workspace, _semantic) = handle
            .transaction_target(Some(scope.epoch()))
            .map_err(|_| stale_error())?;
        let content = match workspace.read(&path, call.cancellation()).await {
            Ok(content) => content,
            Err(WorkspaceError::Cancelled) => {
                return Err(if identity_check {
                    lease_error()
                } else {
                    stale_error()
                });
            }
            Err(WorkspaceError::NotFound) => return Err(stale_error()),
            Err(WorkspaceError::Conflict | WorkspaceError::FileChanged) => {
                return Err(if identity_check {
                    node_conflict_error()
                } else {
                    stale_error()
                });
            }
            Err(_) => return Err(unavailable_error()),
        };
        let (bytes, revision) = content.into_parts();
        let source = std::str::from_utf8(&bytes).map_err(|_| stale_error())?;
        let parsed = parse_generation_recipe_source(path.as_str(), source, revision.as_str());
        if parsed.value().is_none() {
            return Err(stale_error());
        }
        let node_parsed = parse_generation_node(source, revision.as_str());
        let Some(node) = node_parsed.value() else {
            return Err(stale_error());
        };
        Ok(plugins::PromptSource::new(
            node.prompt().to_owned(),
            revision.as_str().to_owned(),
        ))
    }

    pub(crate) async fn write_node_prompt(
        &self,
        handle: &AppHandle,
        call: &plugins::CallContext,
        node: &plugins::NodeBinding,
        expected_revision: &str,
        prompt: &str,
    ) -> Result<String, plugins::PluginError> {
        ensure_available(handle)?;
        let binding = self.binding_for_call(call)?;
        let identity_check = uses_node_identity_check(&binding);
        check_node_call(call, identity_check)?;
        if call.purpose() != plugins::CallPurpose::NodeAction {
            return Err(plugins::PluginError::new(
                plugins::PluginErrorCode::PermissionDenied,
            ));
        }
        self.ensure_node_lease(call, node, identity_check)?;
        let key = node_binding_key(node)?;
        if identity_check {
            validate_node_identity(handle, node).await?;
        } else {
            validate_node_binding(handle, node)?;
            validate_node_canvas(handle, node).await?;
        }
        if !binding
            .effective_grants()
            .allows_node_write(node.media_type())
        {
            return Err(plugins::PluginError::new(
                plugins::PluginErrorCode::PermissionDenied,
            ));
        }
        if prompt.chars().count() > MAX_PROMPT_CHARACTERS {
            return Err(invalid_input_error());
        }
        if handle.is_node_generating(&key) {
            return Err(node_busy_error());
        }
        let epoch = handle.project_epoch().map_err(|_| stale_error())?;
        let (_project_id, workspace, semantic) = handle
            .transaction_target(Some(&epoch))
            .map_err(|_| stale_error())?;
        let lane = semantic.lane.lock().await;
        handle
            .validate_epoch(&semantic, Some(&epoch))
            .map_err(|_| stale_error())?;
        check_node_call(call, identity_check)?;
        if call.cancellation().is_cancelled() {
            return Err(if identity_check {
                lease_error()
            } else {
                cancelled_error()
            });
        }
        self.ensure_node_lease(call, node, identity_check)?;
        if identity_check {
            validate_node_identity(handle, node).await?;
        } else {
            validate_node_binding(handle, node)?;
        }
        if handle.is_node_generating(&key) {
            return Err(node_busy_error());
        }
        let snapshot = semantic.snapshot();
        let row = snapshot
            .core()
            .row_in_scope(key.scope(), key.id().as_str())
            .ok_or_else(stale_error)?;
        let path = WorkspacePath::parse(row.file()).map_err(|_| stale_error())?;
        let content = match workspace.read(&path, call.cancellation()).await {
            Ok(content) => content,
            Err(WorkspaceError::Cancelled) => {
                return Err(if identity_check {
                    lease_error()
                } else {
                    cancelled_error()
                });
            }
            Err(WorkspaceError::NotFound) => return Err(stale_error()),
            Err(WorkspaceError::Conflict | WorkspaceError::FileChanged) => {
                return Err(node_conflict_error());
            }
            Err(_) => return Err(unavailable_error()),
        };
        let (bytes, revision) = content.into_parts();
        if revision.as_str() != expected_revision {
            return Err(node_conflict_error());
        }
        let source = std::str::from_utf8(&bytes).map_err(|_| stale_error())?;
        let parsed = parse_generation_recipe_source(path.as_str(), source, revision.as_str());
        let Some(recipe) = parsed.value() else {
            return Err(stale_error());
        };
        let edit = prompt_edit(source, recipe, prompt).map_err(|_| invalid_input_error())?;
        if source.get(edit.range.clone()) != Some(edit.expected.as_str()) {
            return Err(node_conflict_error());
        }
        let updated = apply_descending_edits(source, std::slice::from_ref(&edit))
            .map_err(|_| node_conflict_error())?;
        checked_diagnostics(&path, &revision, source, &updated).map_err(|_| invalid_input_error())?;
        check_node_call(call, identity_check)?;
        if call.cancellation().is_cancelled() {
            return Err(if identity_check {
                lease_error()
            } else {
                cancelled_error()
            });
        }
        self.ensure_node_lease(call, node, identity_check)?;
        if handle.is_node_generating(&key) {
            return Err(node_busy_error());
        }
        let mut transaction = ProjectTransaction::new(epoch).with_patch(ProjectPatch::text(
            path.clone(),
            revision.clone(),
            edit.range.clone(),
            edit.expected.clone(),
            edit.replacement.clone(),
        ));
        if matches!(key.scope(), project_model::SymbolScope::Scratch(_)) {
            transaction = transaction.without_undo();
        }
        match handle
            .commit_locked(transaction, call.cancellation().clone())
            .await
        {
            Ok(_) => {}
            Err(error) => return Err(map_prompt_write_error(error, identity_check)),
        }
        let updated_revision = semantic
            .source_revision(&path)
            .unwrap_or_else(|| FileRevision::from_bytes(updated.as_bytes()));
        drop(lane);
        Ok(updated_revision.as_str().to_owned())
    }

    pub(crate) async fn set_node_status(
        &self,
        handle: &AppHandle,
        call: &plugins::CallContext,
        node: &plugins::NodeBinding,
        label_key: &str,
        cancellable: bool,
    ) -> Result<(), plugins::PluginError> {
        ensure_available(handle)?;
        let binding = self.binding_for_call(call)?;
        let identity_check = uses_node_identity_check(&binding);
        check_node_call(call, identity_check)?;
        if call.purpose() != plugins::CallPurpose::NodeAction {
            return Err(plugins::PluginError::new(
                plugins::PluginErrorCode::PermissionDenied,
            ));
        }
        self.ensure_node_lease(call, node, identity_check)?;
        if identity_check {
            validate_node_identity(handle, node).await?;
        } else {
            validate_node_binding(handle, node)?;
            validate_node_canvas(handle, node).await?;
        }
        if !binding
            .effective_grants()
            .allows_node_status(node.media_type())
        {
            return Err(plugins::PluginError::new(
                plugins::PluginErrorCode::PermissionDenied,
            ));
        }
        let action_handle = self
            .state()
            .plugins
            .get(call.plugin())
            .and_then(|record| record.handle.clone())
            .ok_or_else(stale_error)?;
        if action_handle.translate("en", label_key).is_none() {
            return Err(plugins::PluginError::new(
                plugins::PluginErrorCode::InvalidPackage,
            ));
        }
        let (lease, evicted) = {
            let mut state = self.state_mut();
            let Some(lease) = find_lease(&state, call, node) else {
                return Err(if identity_check {
                    lease_error()
                } else {
                    stale_error()
                });
            };
            let Some(action) = state.actions.get(&lease) else {
                return Err(if identity_check {
                    lease_error()
                } else {
                    stale_error()
                });
            };
            let status = NodeStatusEntry {
                project: action.project.clone(),
                canvas: action.canvas.clone(),
                node: action.symbol.clone(),
                plugin: action.plugin.clone(),
                generation: action.app_generation,
                lease: lease.clone(),
                label_key: label_key.to_owned(),
                cancellable,
                created_at: Instant::now(),
            };
            state.statuses.insert(lease.clone(), status);
            let evicted = evict_oldest_status(&mut state);
            (lease, evicted)
        };
        emit_status_events(handle, evicted);
        let status = self.state().statuses.get(&lease).cloned();
        if let Some(status) = status {
            emit_status_events(handle, vec![status_event(&status, true)]);
        }
        Ok(())
    }

    fn ensure_node_lease(
        &self,
        call: &plugins::CallContext,
        node: &plugins::NodeBinding,
        identity_check: bool,
    ) -> Result<(), plugins::PluginError> {
        if !identity_check {
            return Ok(());
        }
        let state = self.state();
        if find_lease(&state, call, node).is_none() {
            return Err(lease_error());
        }
        Ok(())
    }

    pub(crate) async fn browser_open_tab(
        &self,
        handle: &AppHandle,
        call: &plugins::CallContext,
        url: &str,
    ) -> Result<plugins::TabBinding, plugins::PluginError> {
        ensure_available(handle)?;
        call.check()?;
        let binding = self.binding_for_call(call)?;
        let grants = binding.effective_grants();
        let policy = build_origin_policy(&grants)?;
        if policy.classify_url(url) != connectors::ManagedOriginClass::Control {
            return Err(plugins::PluginError::new(
                plugins::PluginErrorCode::PermissionDenied,
            ));
        }
        let origin = connectors::canonical_origin(url, false)
            .map_err(|_| plugins::PluginError::new(plugins::PluginErrorCode::PermissionDenied))?;
        let session_state = self.ensure_browser_session(handle, call, policy).await?;
        let context = connectors::RequestContext::new(call.deadline(), call.cancellation().clone());
        let tab_id = session_state
            .session
            .open_tab(url, &context)
            .await
            .map_err(map_connector_error)?;
        Ok(plugins::TabBinding::new(tab_id.as_str().to_owned(), origin))
    }

    pub(crate) async fn browser_close_tab(
        &self,
        handle: &AppHandle,
        call: &plugins::CallContext,
        tab: &plugins::TabBinding,
    ) -> Result<(), plugins::PluginError> {
        ensure_available(handle)?;
        call.check()?;
        self.binding_for_call(call)?;
        let session_state = self.existing_browser_session(call).await?;
        let context = connectors::RequestContext::new(call.deadline(), call.cancellation().clone());
        session_state
            .session
            .close_tab(&connectors::ManagedTabId::new(tab.tab_id()), &context)
            .await
            .map_err(map_connector_error)
    }

    pub(crate) async fn browser_query_state(
        &self,
        handle: &AppHandle,
        call: &plugins::CallContext,
        tab: &plugins::TabBinding,
    ) -> Result<plugins::BrowserPageState, plugins::PluginError> {
        ensure_available(handle)?;
        call.check()?;
        self.binding_for_call(call)?;
        let session_state = self.existing_browser_session(call).await?;
        let context = connectors::RequestContext::new(call.deadline(), call.cancellation().clone());
        let state = session_state
            .session
            .query_state(&connectors::ManagedTabId::new(tab.tab_id()), &context)
            .await
            .map_err(map_connector_error)?;
        Ok(match state {
            connectors::ManagedPageState::Ready => plugins::BrowserPageState::Ready,
            connectors::ManagedPageState::SignIn => plugins::BrowserPageState::SignIn,
            connectors::ManagedPageState::Unavailable => plugins::BrowserPageState::Unavailable,
        })
    }

    pub(crate) async fn browser_element_present(
        &self,
        handle: &AppHandle,
        call: &plugins::CallContext,
        tab: &plugins::TabBinding,
        selector: &str,
    ) -> Result<bool, plugins::PluginError> {
        ensure_available(handle)?;
        call.check()?;
        self.binding_for_call(call)?;
        let session_state = self.existing_browser_session(call).await?;
        let context = connectors::RequestContext::new(call.deadline(), call.cancellation().clone());
        session_state
            .session
            .element_present(
                &connectors::ManagedTabId::new(tab.tab_id()),
                selector,
                &context,
            )
            .await
            .map_err(map_connector_error)
    }

    pub(crate) async fn browser_fill_text(
        &self,
        handle: &AppHandle,
        call: &plugins::CallContext,
        tab: &plugins::TabBinding,
        selector: &str,
        value: &str,
    ) -> Result<(), plugins::PluginError> {
        ensure_available(handle)?;
        call.check()?;
        self.binding_for_call(call)?;
        let session_state = self.existing_browser_session(call).await?;
        let context = connectors::RequestContext::new(call.deadline(), call.cancellation().clone());
        session_state
            .session
            .fill_text(
                &connectors::ManagedTabId::new(tab.tab_id()),
                selector,
                value,
                &context,
            )
            .await
            .map_err(map_connector_error)
    }

    pub(crate) async fn browser_attach_files(
        &self,
        handle: &AppHandle,
        call: &plugins::CallContext,
        tab: &plugins::TabBinding,
        selector: &str,
        files: &[plugins::MediaBinding],
    ) -> Result<(), plugins::PluginError> {
        ensure_available(handle)?;
        call.check()?;
        let binding = self.binding_for_call(call)?;
        if !binding.effective_grants().browser_attach() {
            return Err(plugins::PluginError::new(
                plugins::PluginErrorCode::PermissionDenied,
            ));
        }
        let session_state = self.existing_browser_session(call).await?;
        let (workspace, _) = handle
            .semantic_workspace()
            .map_err(|_| unavailable_error())?;
        let cancel = call.cancellation().clone();
        let mut snapshots: Vec<PathBuf> = Vec::with_capacity(files.len());
        let mut total_bytes = 0_u64;
        for media in files {
            let path = match WorkspacePath::parse(media.id()) {
                Ok(path) => path,
                Err(_) => {
                    discard_staged_captures(&snapshots);
                    return Err(stale_error());
                }
            };
            let content = match workspace
                .read_limited(&path, 100 * 1024 * 1024, &cancel)
                .await
            {
                Ok(content) => content,
                Err(WorkspaceError::FileTooLarge) => {
                    discard_staged_captures(&snapshots);
                    return Err(plugins::PluginError::new(
                        plugins::PluginErrorCode::ResourceLimit,
                    ));
                }
                Err(WorkspaceError::Cancelled) => {
                    discard_staged_captures(&snapshots);
                    return Err(plugins::PluginError::new(
                        plugins::PluginErrorCode::Cancelled,
                    ));
                }
                Err(_) => {
                    discard_staged_captures(&snapshots);
                    return Err(stale_error());
                }
            };
            let (bytes, _) = content.into_parts();
            total_bytes = total_bytes.saturating_add(bytes.len() as u64);
            if total_bytes > MAX_ATTACH_TOTAL_BYTES {
                discard_staged_captures(&snapshots);
                return Err(plugins::PluginError::new(
                    plugins::PluginErrorCode::ResourceLimit,
                ));
            }
            let extension = path
                .as_str()
                .rsplit_once('.')
                .map(|(_, ext)| ext)
                .filter(|ext| {
                    ext.len() <= 8 && ext.bytes().all(|byte| byte.is_ascii_alphanumeric())
                })
                .unwrap_or("bin");
            let snapshot_path = session_state
                .staging_uploads_dir
                .join(format!("{}.{extension}", Uuid::new_v4().as_simple()));
            if write_private_snapshot(&snapshot_path, &bytes).is_err() {
                discard_staged_captures(&snapshots);
                return Err(unavailable_error());
            }
            snapshots.push(snapshot_path);
        }
        let context = connectors::RequestContext::new(call.deadline(), cancel);
        let mut uploads = PendingUploads {
            paths: snapshots,
            committed: false,
        };
        if session_state.session.is_closed() {
            return Err(plugins::PluginError::new(
                plugins::PluginErrorCode::CapabilityUnavailable,
            ));
        }
        session_state
            .session
            .attach_files(
                &connectors::ManagedTabId::new(tab.tab_id()),
                selector,
                &uploads.paths,
                &context,
            )
            .await
            .map_err(map_connector_error)?;
        let mut staged_uploads = session_state
            .staged_uploads
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if session_state.session.is_closed() {
            drop(staged_uploads);
            return Err(plugins::PluginError::new(
                plugins::PluginErrorCode::CapabilityUnavailable,
            ));
        }
        uploads.committed = true;
        staged_uploads.extend(std::mem::take(&mut uploads.paths));
        Ok(())
    }

    pub(crate) async fn browser_arm_capture(
        &self,
        handle: &AppHandle,
        call: &plugins::CallContext,
        tab: &plugins::TabBinding,
        node: &plugins::NodeBinding,
    ) -> Result<plugins::CaptureBinding, plugins::PluginError> {
        ensure_available(handle)?;
        call.check()?;
        let binding = self.binding_for_call(call)?;
        let grants = binding.effective_grants();
        if !grants.browser_capture() || !grants.node_output() {
            return Err(plugins::PluginError::new(
                plugins::PluginErrorCode::PermissionDenied,
            ));
        }
        validate_node_binding(handle, node)?;
        let plugin_handle = self
            .state()
            .plugins
            .get(call.plugin())
            .and_then(|record| record.handle.clone())
            .ok_or_else(stale_error)?;
        let session_state = self.existing_browser_session(call).await?;
        let context = connectors::RequestContext::new(call.deadline(), call.cancellation().clone());
        let capture_id = session_state
            .session
            .arm_capture(&connectors::ManagedTabId::new(tab.tab_id()), &context)
            .await
            .map_err(map_connector_error)?;
        for (_, previous) in plugin_handle.scope().take_captures() {
            if previous.node() != node {
                self.clear_waiting_actions(
                    handle,
                    call.plugin(),
                    call.generation(),
                    Some(previous.node()),
                    true,
                );
            }
            // The new arm already superseded the previous active capture; disarming the
            // old ID here would drop begun downloads while the new capture is active.
            discard_staged_downloads(&session_state, previous.capture_id());
        }
        Ok(plugins::CaptureBinding::new(
            capture_id.as_str().to_owned(),
            tab.tab_id().to_owned(),
            node.clone(),
        ))
    }

    pub(crate) async fn browser_disarm_capture(
        &self,
        handle: &AppHandle,
        call: &plugins::CallContext,
        capture: &plugins::CaptureBinding,
    ) -> Result<(), plugins::PluginError> {
        ensure_available(handle)?;
        call.check()?;
        self.binding_for_call(call)?;
        let result = self.existing_browser_session(call).await;
        if let Ok(session_state) = &result {
            session_state
                .session
                .disarm_capture(&connectors::ManagedCaptureId::new(capture.capture_id()));
            discard_staged_downloads(session_state, capture.capture_id());
        }
        self.clear_waiting_actions(
            handle,
            call.plugin(),
            call.generation(),
            Some(capture.node()),
            call.purpose() != plugins::CallPurpose::NodeAction,
        );
        result.map(|_| ())
    }

    fn finish_adopted_capture(
        &self,
        handle: &AppHandle,
        call: &plugins::CallContext,
        session_state: &PluginBrowserSessionState,
        capture: &plugins::CaptureBinding,
        node: &plugins::NodeBinding,
    ) {
        session_state
            .session
            .disarm_capture(&connectors::ManagedCaptureId::new(capture.capture_id()));
        discard_staged_downloads(session_state, capture.capture_id());
        if let Some(plugin_handle) = self
            .state()
            .plugins
            .get(call.plugin())
            .and_then(|record| record.handle.clone())
        {
            plugin_handle.scope().take_captures_for_node(node);
        }
        self.clear_waiting_actions(
            handle,
            call.plugin(),
            call.generation(),
            Some(node),
            call.purpose() != plugins::CallPurpose::NodeAction,
        );
    }

    pub(crate) async fn browser_adopt_download(
        &self,
        handle: &AppHandle,
        call: &plugins::CallContext,
        capture: &plugins::CaptureBinding,
        download: &plugins::DownloadBinding,
    ) -> Result<(), plugins::PluginError> {
        ensure_available(handle)?;
        call.check()?;
        let binding = self.binding_for_call(call)?;
        let grants = binding.effective_grants();
        let node = capture.node();
        if !grants.browser_capture() || !grants.node_output() {
            return Err(plugins::PluginError::new(
                plugins::PluginErrorCode::PermissionDenied,
            ));
        }
        validate_node_binding(handle, node)?;
        let session_state = self.existing_browser_session(call).await?;
        let record = session_state
            .staged_downloads
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(download.download_id())
            .cloned()
            .ok_or_else(stale_error)?;
        if record.capture_id().as_str() != capture.capture_id()
            || record.capture_id().as_str() != download.capture_id()
            || record.size_bytes() != download.size_bytes()
            || record.sha256_hex() != download.sha256_hex()
            || record.ambiguous() != download.ambiguous()
            || download.media_type() != node.media_type()
            || media_type_from_mime(record.mime_type()) != Some(node.media_type())
        {
            return Err(stale_error());
        }
        let epoch = handle.project_epoch().map_err(|_| stale_error())?;
        if epoch.session() != node.epoch() {
            return Err(stale_error());
        }
        let symbol = SymbolId::parse(node.symbol()).map_err(|_| stale_error())?;
        let canvas = WorkspacePath::parse(node.canvas_path()).map_err(|_| stale_error())?;
        let node_key = node_key_for_canvas(&canvas, &symbol);
        let delivery_id = Uuid::new_v4().to_string();
        let now_ms = std::time::SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_millis() as u64)
            .unwrap_or(0);
        let provenance = crate::media_generation::ExternalOutputProvenance {
            source: "plugin.browser_bridge".to_owned(),
            plugin_id: call.plugin().as_str().to_owned(),
            delivery_id: delivery_id.clone(),
            origin: record.origin().to_owned(),
            digest_sha256: record.sha256_hex().to_owned(),
            mime_type: record.mime_type().to_owned(),
            adopted_at_unix_ms: now_ms,
        };
        if record.ambiguous() {
            let overwrite_existing = handle
                .external_semantic_output_exists(
                    epoch.clone(),
                    node_key.clone(),
                    call.cancellation(),
                )
                .await
                .map_err(|_| unavailable_error())?;
            let confirmation = PluginCaptureConfirmation::new(
                delivery_id.clone(),
                epoch.clone(),
                canvas,
                symbol,
                call.plugin().clone(),
                plugin_capture_media_type(node.media_type()),
                record.size_bytes(),
                true,
                overwrite_existing,
            );
            {
                let mut pending = self
                    .pending_captures
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                if pending.len() >= MAX_PENDING_CAPTURES {
                    drop(pending);
                    discard_staged_capture(record.staged_path());
                    session_state
                        .staged_downloads
                        .lock()
                        .unwrap_or_else(|error| error.into_inner())
                        .remove(download.download_id());
                    return Err(plugins::PluginError::new(
                        plugins::PluginErrorCode::ResourceLimit,
                    ));
                }
                pending.insert(
                    delivery_id,
                    PendingCaptureAdoption {
                        confirmation,
                        staged_path: record.staged_path().to_path_buf(),
                        mime_type: record.mime_type().to_owned(),
                        sha256_hex: record.sha256_hex().to_owned(),
                        provenance,
                        expected_media_type: node.media_type(),
                    },
                );
            }
            session_state
                .staged_downloads
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .remove(download.download_id());
            handle
                .state()
                .emit(AppEvent::PluginCaptureConfirmationChanged { project: epoch });
            self.finish_adopted_capture(handle, call, &session_state, capture, node);
            return Ok(());
        }
        match handle
            .adopt_external_semantic_output(
                epoch.clone(),
                node_key.clone(),
                node.media_type(),
                record.staged_path().to_path_buf(),
                record.mime_type().to_owned(),
                record.sha256_hex().to_owned(),
                provenance.clone(),
                false,
                call.cancellation().clone(),
            )
            .await
        {
            Ok(_) => {
                discard_staged_capture(record.staged_path());
                session_state
                    .staged_downloads
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .remove(download.download_id());
                self.finish_adopted_capture(handle, call, &session_state, capture, node);
                Ok(())
            }
            Err(error) if error.code().as_str() == "app.conflict" => {
                let confirmation = PluginCaptureConfirmation::new(
                    delivery_id.clone(),
                    epoch.clone(),
                    canvas,
                    symbol,
                    call.plugin().clone(),
                    plugin_capture_media_type(node.media_type()),
                    record.size_bytes(),
                    false,
                    true,
                );
                {
                    let mut pending = self
                        .pending_captures
                        .lock()
                        .unwrap_or_else(|error| error.into_inner());
                    if pending.len() >= MAX_PENDING_CAPTURES {
                        drop(pending);
                        discard_staged_capture(record.staged_path());
                        session_state
                            .staged_downloads
                            .lock()
                            .unwrap_or_else(|error| error.into_inner())
                            .remove(download.download_id());
                        return Err(plugins::PluginError::new(
                            plugins::PluginErrorCode::ResourceLimit,
                        ));
                    }
                    pending.insert(
                        delivery_id,
                        PendingCaptureAdoption {
                            confirmation,
                            staged_path: record.staged_path().to_path_buf(),
                            mime_type: record.mime_type().to_owned(),
                            sha256_hex: record.sha256_hex().to_owned(),
                            provenance,
                            expected_media_type: node.media_type(),
                        },
                    );
                }
                session_state
                    .staged_downloads
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .remove(download.download_id());
                handle
                    .state()
                    .emit(AppEvent::PluginCaptureConfirmationChanged { project: epoch });
                self.finish_adopted_capture(handle, call, &session_state, capture, node);
                Ok(())
            }
            Err(_) => Err(unavailable_error()),
        }
    }

    pub(crate) fn pending_capture_confirmations(
        &self,
        canvas: &WorkspacePath,
    ) -> Vec<PluginCaptureConfirmation> {
        let mut confirmations: Vec<PluginCaptureConfirmation> = self
            .pending_captures
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .values()
            .filter(|entry| entry.confirmation.canvas() == canvas)
            .map(|entry| entry.confirmation.clone())
            .collect();
        confirmations.sort_by(|left, right| left.id().cmp(right.id()));
        confirmations
    }

    pub(crate) async fn confirm_capture(
        &self,
        handle: &AppHandle,
        confirmation_id: &str,
        cancel: CancellationToken,
    ) -> Result<TransactionReceipt, AppError> {
        let entry = self
            .pending_captures
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(confirmation_id)
            .ok_or_else(|| app_error("app.not_found"))?;
        let epoch = entry.confirmation.project().clone();
        let staged_path = entry.staged_path.clone();
        let pending = entry.clone();
        let receipt = handle
            .adopt_external_semantic_output(
                epoch.clone(),
                node_key_for_canvas(
                    &entry.confirmation.canvas().clone(),
                    entry.confirmation.node(),
                ),
                entry.expected_media_type,
                entry.staged_path,
                entry.mime_type,
                entry.sha256_hex,
                entry.provenance,
                true,
                cancel,
            )
            .await;
        let receipt = match receipt {
            Ok(receipt) => receipt,
            Err(error) => {
                let mut pending = pending;
                if error.code().as_str() == "app.conflict"
                    && !pending.confirmation.overwrite_existing()
                {
                    pending.confirmation = pending.confirmation.clone().with_overwrite_existing();
                }
                if handle.project_epoch().is_ok_and(|current| current == epoch) {
                    self.pending_captures
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .insert(confirmation_id.to_owned(), pending);
                } else {
                    discard_staged_capture(&pending.staged_path);
                }
                handle
                    .state()
                    .emit(AppEvent::PluginCaptureConfirmationChanged { project: epoch });
                return Err(error);
            }
        };
        discard_staged_capture(&staged_path);
        handle
            .state()
            .emit(AppEvent::PluginCaptureConfirmationChanged { project: epoch });
        Ok(receipt)
    }

    pub(crate) fn dismiss_capture(
        &self,
        handle: &AppHandle,
        confirmation_id: &str,
    ) -> Result<(), AppError> {
        let entry = self
            .pending_captures
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(confirmation_id)
            .ok_or_else(|| app_error("app.not_found"))?;
        discard_staged_capture(&entry.staged_path);
        handle
            .state()
            .emit(AppEvent::PluginCaptureConfirmationChanged {
                project: entry.confirmation.project().clone(),
            });
        Ok(())
    }

    fn take_pending_captures(
        &self,
        plugin: Option<&plugins::PluginId>,
    ) -> (Vec<PathBuf>, Vec<ProjectEpoch>) {
        let mut pending = self
            .pending_captures
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut paths = Vec::new();
        let mut projects = Vec::new();
        pending.retain(|_, entry| {
            let remove = plugin.is_none_or(|plugin| entry.confirmation.plugin() == plugin);
            if remove {
                paths.push(entry.staged_path.clone());
                let project = entry.confirmation.project().clone();
                if !projects.contains(&project) {
                    projects.push(project);
                }
            }
            !remove
        });
        (paths, projects)
    }

    async fn close_browser_session(
        &self,
        plugin: &plugins::PluginId,
        generation: plugins::PluginGeneration,
    ) {
        let (discarded, affected_projects) = self.take_pending_captures(Some(plugin));
        for path in discarded {
            discard_staged_capture(&path);
        }
        let removed = {
            let mut sessions = self.browser_sessions.lock().await;
            sessions.remove(&(plugin.clone(), generation))
        };
        if let Some(state) = removed {
            abort_session_listener(&state);
            state.session.close().await;
            discard_session_files(&state);
        }
        if !affected_projects.is_empty()
            && let Ok(handle) = self.handle()
        {
            for project in affected_projects {
                handle
                    .state()
                    .emit(AppEvent::PluginCaptureConfirmationChanged { project });
            }
        }
    }

    async fn close_all_browser_sessions(&self) {
        let (discarded, affected_projects) = self.take_pending_captures(None);
        for path in discarded {
            discard_staged_capture(&path);
        }
        let sessions: Vec<Arc<PluginBrowserSessionState>> = {
            let mut map = self.browser_sessions.lock().await;
            map.drain().map(|(_, state)| state).collect()
        };
        for state in sessions {
            abort_session_listener(&state);
            state.session.close().await;
            discard_session_files(&state);
        }
        if !affected_projects.is_empty()
            && let Ok(handle) = self.handle()
        {
            for project in affected_projects {
                handle
                    .state()
                    .emit(AppEvent::PluginCaptureConfirmationChanged { project });
            }
        }
    }

    async fn existing_browser_session(
        &self,
        call: &plugins::CallContext,
    ) -> Result<Arc<PluginBrowserSessionState>, plugins::PluginError> {
        let key = (call.plugin().clone(), call.generation());
        let sessions = self.browser_sessions.lock().await;
        sessions.get(&key).cloned().ok_or_else(stale_error)
    }

    async fn ensure_browser_session(
        &self,
        handle: &AppHandle,
        call: &plugins::CallContext,
        policy: connectors::ManagedBrowserOriginPolicy,
    ) -> Result<Arc<PluginBrowserSessionState>, plugins::PluginError> {
        let key = (call.plugin().clone(), call.generation());
        {
            let sessions = self.browser_sessions.lock().await;
            if let Some(existing) = sessions.get(&key)
                && !existing.session.is_closed()
            {
                return Ok(Arc::clone(existing));
            }
        }
        let segment = crate::adapters::plugin_host::plugin_segment(call.plugin());
        let profile_dir = handle
            .0
            .data_directory
            .join("plugins")
            .join("browserProfiles")
            .join(&segment)
            .join("default");
        let session_id = Uuid::new_v4().as_simple().to_string();
        let staging_root = handle
            .0
            .data_directory
            .join("plugins")
            .join("staging")
            .join(&segment)
            .join(&session_id);
        let staging_downloads = staging_root.join("downloads");
        let staging_uploads = staging_root.join("uploads");
        let config = connectors::ManagedBrowserConfig::new(
            profile_dir,
            staging_downloads,
            staging_uploads.clone(),
            policy,
        );
        let context = connectors::RequestContext::new(call.deadline(), call.cancellation().clone());
        let session = match connectors::ManagedBrowserSession::launch(config, &context).await {
            Ok(session) => Arc::new(session),
            Err(error) => {
                remove_staging_dir(&staging_root);
                return Err(map_connector_error(error));
            }
        };
        if self.shutting_down.load(Ordering::SeqCst) {
            session.close().await;
            remove_staging_dir(&staging_root);
            return Err(plugins::PluginError::new(
                plugins::PluginErrorCode::Cancelled,
            ));
        }
        if let Err(error) = call.check() {
            session.close().await;
            remove_staging_dir(&staging_root);
            return Err(error);
        }
        if let Err(error) = self.binding_for_call(call) {
            session.close().await;
            remove_staging_dir(&staging_root);
            return Err(error);
        }
        let Some(plugin_handle) = self
            .state()
            .plugins
            .get(call.plugin())
            .and_then(|record| record.handle.clone())
        else {
            session.close().await;
            remove_staging_dir(&staging_root);
            return Err(stale_error());
        };
        let settings_call = matches!(
            call.purpose(),
            plugins::CallPurpose::RenderSettings | plugins::CallPurpose::SettingsEvent
        );
        if !settings_call {
            let Some(scope_project) = plugin_handle.scope().project() else {
                session.close().await;
                remove_staging_dir(&staging_root);
                return Err(stale_error());
            };
            let Ok(current_epoch) = handle.project_epoch() else {
                session.close().await;
                remove_staging_dir(&staging_root);
                return Err(stale_error());
            };
            if scope_project.epoch() != current_epoch.session() {
                session.close().await;
                remove_staging_dir(&staging_root);
                return Err(stale_error());
            }
        }
        let state = Arc::new(PluginBrowserSessionState {
            session: Arc::clone(&session),
            staging_root: staging_root.clone(),
            staging_uploads_dir: staging_uploads,
            staged_uploads: StateMutex::new(Vec::new()),
            staged_downloads: StateMutex::new(HashMap::new()),
            listener: StateMutex::new(None),
        });
        {
            let mut receiver = session.subscribe();
            let listener_state = Arc::clone(&state);
            let weak_shared = Arc::downgrade(&handle.0);
            let listener_plugin = call.plugin().clone();
            let listener_generation = plugin_handle.generation();
            let listener = handle.0.runtime.spawn(async move {
                let mut notified = HashSet::new();
                loop {
                    let event = match receiver.recv().await {
                        Ok(event) => event,
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(dropped)) => {
                            logging::warn!(dropped, "app.browser_plugin_events_lagged");
                            if listener_state.session.is_closed() {
                                clear_waiting_on_browser_close(
                                    weak_shared.upgrade(),
                                    &listener_plugin,
                                    listener_generation,
                                );
                                plugin_handle.scope().revoke_browser_handles();
                                if plugin_handle
                                    .notify_host_event(plugins::HostEvent::BrowserClosed)
                                    .await
                                    .is_err()
                                {
                                    logging::debug!("app.browser_plugin_close_notification_failed");
                                }
                                break;
                            }
                            continue;
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                            clear_waiting_on_browser_close(
                                weak_shared.upgrade(),
                                &listener_plugin,
                                listener_generation,
                            );
                            plugin_handle.scope().revoke_browser_handles();
                            if plugin_handle
                                .notify_host_event(plugins::HostEvent::BrowserClosed)
                                .await
                                .is_err()
                            {
                                logging::debug!("app.browser_plugin_close_notification_failed");
                            }
                            break;
                        }
                    };
                    match event {
                        connectors::ManagedBrowserEvent::DownloadCompleted(record) => {
                            if !notified.insert(record.download_id().as_str().to_owned()) {
                                continue;
                            }
                            let Some(media_type) = media_type_from_mime(record.mime_type()) else {
                                discard_staged_capture(record.staged_path());
                                continue;
                            };
                            let Some(capture_lease) = plugin_handle
                                .scope()
                                .find_capture_lease_by_id(record.capture_id().as_str())
                            else {
                                discard_staged_capture(record.staged_path());
                                continue;
                            };
                            let download_binding = plugins::DownloadBinding::new(
                                record.download_id().as_str().to_owned(),
                                record.capture_id().as_str().to_owned(),
                                media_type,
                                record.size_bytes(),
                                record.sha256_hex().to_owned(),
                                record.ambiguous(),
                            );
                            let Ok(download_handle) =
                                plugin_handle.scope().issue_download(download_binding)
                            else {
                                discard_staged_capture(record.staged_path());
                                continue;
                            };
                            listener_state
                                .staged_downloads
                                .lock()
                                .unwrap_or_else(|error| error.into_inner())
                                .insert(record.download_id().as_str().to_owned(), record.clone());
                            let ready = plugins::DownloadReady::new(
                                capture_lease,
                                download_handle,
                                media_type,
                                record.size_bytes(),
                            );
                            if plugin_handle
                                .notify_host_event(plugins::HostEvent::DownloadCompleted(ready))
                                .await
                                .is_err()
                            {
                                listener_state
                                    .staged_downloads
                                    .lock()
                                    .unwrap_or_else(|error| error.into_inner())
                                    .remove(record.download_id().as_str());
                                discard_staged_capture(record.staged_path());
                                logging::debug!("app.browser_plugin_download_notification_failed");
                            }
                        }
                        connectors::ManagedBrowserEvent::BrowserClosed => {
                            clear_waiting_on_browser_close(
                                weak_shared.upgrade(),
                                &listener_plugin,
                                listener_generation,
                            );
                            plugin_handle.scope().revoke_browser_handles();
                            if plugin_handle
                                .notify_host_event(plugins::HostEvent::BrowserClosed)
                                .await
                                .is_err()
                            {
                                logging::debug!("app.browser_plugin_close_notification_failed");
                            }
                            break;
                        }
                    }
                }
            });
            *state
                .listener
                .lock()
                .unwrap_or_else(|error| error.into_inner()) = Some(listener);
        }
        let previous = {
            let mut sessions = self.browser_sessions.lock().await;
            if let Some(existing) = sessions.get(&key)
                && !existing.session.is_closed()
            {
                let existing = Arc::clone(existing);
                drop(sessions);
                if let Some(listener) = state
                    .listener
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .take()
                {
                    listener.abort();
                }
                session.close().await;
                discard_session_files(&state);
                return Ok(existing);
            }
            sessions.insert(key, Arc::clone(&state))
        };
        if let Some(previous) = previous {
            abort_session_listener(&previous);
            previous.session.close().await;
            let (discarded, affected_projects) = self.take_pending_captures(Some(call.plugin()));
            for path in discarded {
                discard_staged_capture(&path);
            }
            discard_session_files(&previous);
            if !affected_projects.is_empty()
                && let Ok(handle) = self.handle()
            {
                for project in affected_projects {
                    handle
                        .state()
                        .emit(AppEvent::PluginCaptureConfirmationChanged { project });
                }
            }
        }
        Ok(state)
    }

    fn clear_waiting_actions(
        &self,
        handle: &AppHandle,
        plugin: &plugins::PluginId,
        runtime_generation: plugins::PluginGeneration,
        node: Option<&plugins::NodeBinding>,
        cancel_actions: bool,
    ) {
        let (removed, statuses) = {
            let mut state = self.state_mut();
            let leases: Vec<PluginNodeLease> = state
                .actions
                .iter()
                .filter(|(_, entry)| {
                    &entry.plugin == plugin
                        && entry.runtime_generation == runtime_generation
                        && node.is_none_or(|node| &entry.node == node)
                })
                .map(|(lease, _)| lease.clone())
                .collect();
            let mut removed = Vec::new();
            let mut statuses = Vec::new();
            for lease in leases {
                if let Some(status) = state.statuses.remove(&lease) {
                    statuses.push(status_event(&status, false));
                }
                // A NodeAction that disarms or adopts its own capture is still running;
                // its entry and lease are cleaned up when the invocation returns.
                if cancel_actions && let Some(entry) = state.actions.remove(&lease) {
                    entry.cancel.cancel();
                    removed.push(entry);
                }
            }
            (removed, statuses)
        };
        emit_status_events(handle, statuses);
        for entry in removed {
            entry.handle.scope().revoke_node(&entry.lease);
        }
    }

    async fn disarm_session_captures(
        &self,
        plugin: &plugins::PluginId,
        runtime_generation: plugins::PluginGeneration,
        captures: &[(plugins::CaptureLease, plugins::CaptureBinding)],
    ) {
        if captures.is_empty() {
            return;
        }
        let session_state = {
            let sessions = self.browser_sessions.lock().await;
            sessions.get(&(plugin.clone(), runtime_generation)).cloned()
        };
        let Some(session_state) = session_state else {
            return;
        };
        for (_, capture) in captures {
            session_state
                .session
                .disarm_capture(&connectors::ManagedCaptureId::new(capture.capture_id()));
            discard_staged_downloads(&session_state, capture.capture_id());
        }
    }

    pub(crate) async fn clear_node_status(
        &self,
        handle: &AppHandle,
        call: &plugins::CallContext,
        node: &plugins::NodeBinding,
    ) -> Result<(), plugins::PluginError> {
        ensure_available(handle)?;
        let binding = self.binding_for_call(call)?;
        let identity_check = uses_node_identity_check(&binding);
        check_node_call(call, identity_check)?;
        if call.purpose() != plugins::CallPurpose::NodeAction {
            return Err(plugins::PluginError::new(
                plugins::PluginErrorCode::PermissionDenied,
            ));
        }
        self.ensure_node_lease(call, node, identity_check)?;
        if identity_check {
            validate_node_identity(handle, node).await?;
        } else {
            validate_node_binding(handle, node)?;
            validate_node_canvas(handle, node).await?;
        }
        if !binding
            .effective_grants()
            .allows_node_status(node.media_type())
        {
            return Err(plugins::PluginError::new(
                plugins::PluginErrorCode::PermissionDenied,
            ));
        }
        let removed = {
            let mut state = self.state_mut();
            let Some(lease) = find_lease(&state, call, node) else {
                return Err(if identity_check {
                    lease_error()
                } else {
                    stale_error()
                });
            };
            state.statuses.remove(&lease)
        };
        if let Some(status) = removed {
            emit_status_events(handle, vec![status_event(&status, false)]);
        }
        Ok(())
    }

    async fn load_enabled(
        &self,
        handle: &AppHandle,
        storage: &Arc<DataPluginStorage>,
    ) -> Result<(), AppError> {
        let cancel = CancellationToken::new();
        let read = self
            .read_registry(storage, &cancel)
            .await
            .map_err(AppError::from)?;
        let mut document = read.document;
        let max_system_prompt_chars = if (MIN_MAX_SYSTEM_PROMPT_CHARS..=MAX_MAX_SYSTEM_PROMPT_CHARS)
            .contains(&document.max_system_prompt_chars)
        {
            document.max_system_prompt_chars
        } else {
            DEFAULT_MAX_SYSTEM_PROMPT_CHARS
        };
        self.max_system_prompt_chars
            .store(max_system_prompt_chars, Ordering::SeqCst);
        let mut records: BTreeMap<plugins::PluginId, InstalledRecord> = BTreeMap::new();
        let mut published = false;
        let mut next_assistant_order = document
            .plugins
            .iter()
            .filter_map(|entry| entry.assistant.as_ref().map(|assistant| assistant.order))
            .max()
            .map_or(0, |order| order.saturating_add(1));
        for entry in document.plugins.clone() {
            let plugin = plugins::PluginId::parse(&entry.id).map_err(AppError::from)?;
            let digest = entry.digest().map_err(AppError::from)?;
            let version = entry.version().map_err(AppError::from)?;
            let grants = entry.grants();
            let bytes = match storage.read_package(&plugin, &digest, &cancel).await {
                Ok(bytes) => bytes,
                Err(error) => {
                    if let Some(host) = self.host.get() {
                        for record in records.values() {
                            if let Some(handle) = record.handle.clone() {
                                unload_bounded(host, &record.plugin, handle.generation()).await;
                            }
                        }
                    }
                    return Err(error.into());
                }
            };
            let parsed_package = bytes
                .as_ref()
                .and_then(|bytes| plugins::VerifiedPackage::parse(bytes).ok());
            let metadata = parsed_package
                .as_ref()
                .map(|verified| metadata_from_manifest(verified.manifest()))
                .unwrap_or_else(|| PluginMetadata {
                    name: plugin.as_str().to_owned(),
                    version: version.clone(),
                    world: String::new(),
                    permissions: grants.canonical_permissions(),
                    settings_page: false,
                    node_action_count: 0,
                    assistant_contributions: None,
                });
            let record_grants = parsed_package
                .as_ref()
                .map(|verified| grants.intersect(verified.manifest().permissions()))
                .unwrap_or_else(|| grants.clone());
            let assistant = if let Some(verified) = parsed_package.as_ref() {
                let manifest = verified.manifest();
                if is_assistant_manifest(manifest) {
                    let mut assistant = match entry.assistant.clone() {
                        Some(existing) => existing,
                        None => {
                            let order = next_assistant_order;
                            next_assistant_order = next_assistant_order.saturating_add(1);
                            RegistryAssistant::install(
                                manifest.contributions().assistant(),
                                &record_grants,
                                order,
                            )
                        }
                    };
                    assistant.sanitize(manifest.contributions().assistant(), &record_grants);
                    Some(assistant)
                } else {
                    None
                }
            } else {
                entry.assistant.clone()
            };
            let mut record = InstalledRecord {
                plugin: plugin.clone(),
                name: metadata.name.clone(),
                version: metadata.version.clone(),
                world: metadata.world.clone(),
                digest: digest.clone(),
                enabled: entry.enabled,
                generation: PluginGeneration::new(0),
                installed_at_ms: entry.installed_at_ms,
                permissions: metadata.permissions.clone(),
                settings_page: metadata.settings_page,
                node_action_count: metadata.node_action_count,
                status: PluginRuntimeStatus::Inactive,
                handle: None,
                hook_handle: None,
                hook_status: PluginAssistantHookStatus::Inactive,
                runtime_handle: None,
                runtime_status: PluginAssistantHookStatus::Inactive,
                binding: None,
                settings: None,
                localization: None,
                assistant,
                assistant_contributions: metadata.assistant_contributions,
                assistant_revision: 0,
                sections_revision: 0,
                unpacked_dir: None,
                assistant_grants: record_grants,
                content_selection: entry.content_selection.clone(),
                policy_limits: entry.policy_limits,
            };
            if entry.enabled {
                let Some(bytes) = bytes else {
                    record.status = PluginRuntimeStatus::Faulted {
                        error: app_error("plugins.capability_unavailable"),
                    };
                    records.insert(plugin, record);
                    continue;
                };
                let verified = match plugins::VerifiedPackage::parse(&bytes) {
                    Ok(verified) => verified,
                    Err(error) => {
                        record.status = PluginRuntimeStatus::Faulted {
                            error: error.into(),
                        };
                        records.insert(plugin, record);
                        continue;
                    }
                };
                let manifest = Arc::new(verified.manifest().clone());
                let config = match self
                    .startup_config(storage, &plugin, &digest, &manifest, &entry, &cancel)
                    .await
                {
                    Ok(config) => config,
                    Err(error) => {
                        record.status = PluginRuntimeStatus::Faulted {
                            error: error.into(),
                        };
                        records.insert(plugin, record);
                        continue;
                    }
                };
                let unpacked_present = unpacked_digest_root(handle, &plugin, &digest).is_dir();
                let unpacked_dir = match ensure_unpacked_resources(handle, &verified) {
                    Ok(unpacked_dir) => unpacked_dir,
                    Err(error) => {
                        record.status = PluginRuntimeStatus::Faulted { error };
                        records.insert(plugin, record);
                        continue;
                    }
                };
                let created_unpacked = unpacked_dir.is_some() && !unpacked_present;
                let generation = self.allocate_generation();
                match self
                    .activate(
                        &manifest,
                        plugin.clone(),
                        digest.clone(),
                        bytes,
                        grants.clone(),
                        config,
                        generation,
                    )
                    .await
                {
                    Ok(outcome) => {
                        outcome
                            .binding
                            .status
                            .store(BINDING_PUBLISHED, Ordering::SeqCst);
                        record.generation = generation;
                        record.status = PluginRuntimeStatus::Active;
                        record.handle = Some(outcome.handle);
                        record.binding = Some(outcome.binding);
                        record.settings = Some(outcome.settings);
                        record.localization = Some(outcome.localization);
                        record.unpacked_dir = unpacked_dir;
                        published = true;
                    }
                    Err(error) => {
                        if created_unpacked {
                            remove_unpacked_digest(handle, &plugin, &digest);
                        }
                        record.status = PluginRuntimeStatus::Faulted { error };
                    }
                }
            }
            records.insert(plugin, record);
        }
        document
            .plugins
            .sort_by(|left, right| left.id.cmp(&right.id));
        let referenced: BTreeMap<plugins::PluginId, plugins::PackageDigest> = document
            .plugins
            .iter()
            .filter_map(|entry| {
                Some((
                    plugins::PluginId::parse(&entry.id).ok()?,
                    entry.digest().ok()?,
                ))
            })
            .collect();
        if let Err(error) = storage.sweep_candidates(&referenced, &cancel).await {
            logging::warn!(
                error.code = %error.code().as_str(),
                "app.plugin_package_sweep_failed"
            );
        }
        let active_digests = referenced
            .values()
            .cloned()
            .collect::<HashSet<plugins::PackageDigest>>();
        self.sweep_compiled_cache_digests(active_digests).await;
        self.state_mut().plugins = records;
        let active_plugins: Vec<plugins::PluginId> = {
            let state = self.state();
            state
                .plugins
                .values()
                .filter(|record| {
                    record.enabled && matches!(&record.status, PluginRuntimeStatus::Active)
                })
                .map(|record| record.plugin.clone())
                .collect()
        };
        for plugin in &active_plugins {
            let keep = {
                let state = self.state();
                state.plugins.get(plugin).and_then(|record| {
                    record
                        .unpacked_dir
                        .as_ref()
                        .map(|_| record.digest.clone())
                })
            };
            cleanup_unpacked_digests(handle, plugin, keep.as_ref());
        }
        if published {
            let generation = self.bump_inventory();
            emit_plugins_changed(handle, generation);
        }
        let active_assistant_plugins: Vec<plugins::PluginId> = {
            let state = self.state();
            active_plugins
                .into_iter()
                .filter(|plugin| {
                    state
                        .plugins
                        .get(plugin)
                        .is_some_and(|record| record.assistant.is_some())
                })
                .collect()
        };
        for plugin in &active_assistant_plugins {
            self.reconcile_assistant_hook(handle, plugin).await;
            self.reconcile_assistant_runtime(handle, plugin).await;
        }
        Ok(())
    }

    async fn startup_config(
        &self,
        storage: &Arc<DataPluginStorage>,
        plugin: &plugins::PluginId,
        digest: &plugins::PackageDigest,
        manifest: &Arc<plugins::PluginManifest>,
        entry: &RegistryEntry,
        cancel: &CancellationToken,
    ) -> Result<PluginConfigState, plugins::PluginError> {
        if entry.config_bound
            && let Some(document) = storage.read_config(plugin, digest, cancel).await?
        {
            let json = merge_config_json(manifest, Some(document.json()), "{}")?;
            return Ok(PluginConfigState {
                revision: document.revision().to_owned(),
                json,
                bound: true,
            });
        }
        let json = config_defaults(manifest)?;
        Ok(PluginConfigState {
            revision: String::new(),
            json,
            bound: false,
        })
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "activation threads registry data through one call"
    )]
    async fn activate(
        &self,
        manifest: &Arc<plugins::PluginManifest>,
        plugin: plugins::PluginId,
        digest: plugins::PackageDigest,
        bytes: Vec<u8>,
        grants: plugins::PermissionGrants,
        config: PluginConfigState,
        generation: PluginGeneration,
    ) -> Result<LoadOutcome, AppError> {
        let services = self.services()?;
        let host = self.host()?;
        let localization = Arc::new(
            plugins::VerifiedPackage::parse(&bytes)
                .map_err(AppError::from)?
                .localization()
                .map_err(AppError::from)?,
        );
        let binding = Arc::new(ActivationBinding {
            plugin: plugin.clone(),
            digest: digest.clone(),
            generation,
            manifest: Arc::clone(manifest),
            grants: grants.clone(),
            config: AsyncMutex::new(config),
            status: AtomicU8::new(BINDING_PENDING),
            main_generation: OnceLock::new(),
            hook_generation: std::sync::Mutex::new(None),
            runtime_generation: std::sync::Mutex::new(None),
        });
        self.state_mut()
            .bindings
            .insert((plugin.clone(), digest.clone()), Arc::clone(&binding));
        match host.load(bytes, grants, services).await {
            Ok(handle) => {
                if binding.main_generation.set(handle.generation()).is_err() {
                    logging::warn!("app.plugin_binding_runtime_generation_already_initialized");
                }
                Ok(LoadOutcome {
                    handle,
                    binding,
                    settings: Arc::new(AsyncMutex::new(SettingsPageState::default())),
                    localization,
                })
            }
            Err(error) => {
                self.state_mut().bindings.remove(&(plugin, digest));
                Err(error.into())
            }
        }
    }

    async fn inspect_package(
        &self,
        handle: &AppHandle,
        path: PathBuf,
        locale: String,
        cancel: CancellationToken,
    ) -> Result<PluginInspection, AppError> {
        handle.state().available()?;
        if cancel.is_cancelled() {
            return Err(app_error("plugins.cancelled"));
        }
        let metadata = std::fs::symlink_metadata(&path).map_err(|_| app_error("app.not_found"))?;
        if !metadata.file_type().is_file() {
            return Err(plugins::PluginError::new(plugins::PluginErrorCode::InvalidPackage).into());
        }
        if metadata.len() > PACKAGE_SOURCE_LIMIT {
            return Err(plugins::PluginError::new(plugins::PluginErrorCode::ResourceLimit).into());
        }
        let file = std::fs::File::open(&path).map_err(|_| app_error("app.not_found"))?;
        let mut bytes = Vec::new();
        file.take(PACKAGE_SOURCE_LIMIT + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| app_error("app.not_found"))?;
        if bytes.len() as u64 > PACKAGE_SOURCE_LIMIT {
            return Err(plugins::PluginError::new(plugins::PluginErrorCode::ResourceLimit).into());
        }
        let host = self.host()?;
        let inspected = host.inspect(&bytes)?;
        let verified = plugins::VerifiedPackage::parse(&bytes)?;
        let computed = crate::adapters::attachment_store::sha256_hex(&bytes);
        if verified.digest().to_hex() != computed || inspected.digest() != verified.digest() {
            return Err(plugins::PluginError::new(plugins::PluginErrorCode::InvalidPackage).into());
        }
        self.check_install_collisions(verified.manifest(), &locale)?;
        let storage = self.storage()?;
        let retained = storage
            .retained_data(verified.manifest().id(), &cancel)
            .await?;
        let manifest = verified.manifest();
        let node_actions = manifest
            .contributions()
            .node_actions()
            .iter()
            .map(|contribution| {
                let label = verified
                    .localization()
                    .ok()
                    .and_then(|localization| {
                        localization
                            .translate(&locale, contribution.label_key())
                            .map(str::to_owned)
                    })
                    .unwrap_or_else(|| contribution.label_key().to_owned());
                PluginNodeActionSummary::new(
                    contribution.id().to_owned(),
                    label,
                    contribution
                        .node_types()
                        .iter()
                        .filter_map(|media| plugin_node_media_type(*media))
                        .collect(),
                )
            })
            .collect();
        let now = Instant::now();
        let token = Uuid::new_v4().simple().to_string();
        let ticket = PluginInstallTicket {
            token: token.clone(),
            plugin: manifest.id().clone(),
            digest: verified.digest().clone(),
            version: manifest.version().clone(),
        };
        let (replaces, digest_changed) = {
            let state = self.state();
            match state.plugins.get(manifest.id()) {
                Some(record) => (
                    Some(record.version.clone()),
                    &record.digest != verified.digest(),
                ),
                None => (None, false),
            }
        };
        let bundled_skills = inspection_bundled_resources(verified.skills(), "skills");
        let bundled_teams = inspection_bundled_resources(verified.teams(), "teams");
        let inspection = PluginInspection::new(
            manifest.id().clone(),
            manifest.name().to_owned(),
            manifest.version().clone(),
            manifest.world().as_str().to_owned(),
            manifest.wit_version().to_string(),
            verified.digest().clone(),
            plugins::PermissionGrants::approve_all(manifest.permissions()).canonical_permissions(),
            bundled_skills,
            bundled_teams,
            manifest.contributions().settings_page(),
            node_actions,
            retained.config().is_some(),
            retained.packages().to_vec(),
            replaces,
            digest_changed,
            ticket,
        );
        {
            let mut state = self.state_mut();
            purge_expired_installs(&mut state, now);
            while state.pending_installs.len() >= MAX_PENDING_INSTALLS {
                let Some(oldest) = state
                    .pending_installs
                    .iter()
                    .min_by_key(|(_, pending)| pending.created_at)
                    .map(|(token, _)| token.clone())
                else {
                    break;
                };
                state.pending_installs.remove(&oldest);
            }
            state.pending_installs.insert(
                token,
                PendingInstall {
                    bytes: Arc::from(bytes),
                    verified: Arc::new(verified),
                    locale,
                    created_at: now,
                    expires_at: now + INSTALL_TICKET_TTL,
                },
            );
        }
        Ok(inspection)
    }

    async fn confirm_install(
        &self,
        handle: &AppHandle,
        request: &PluginInstallRequest,
        cancel: CancellationToken,
    ) -> Result<InstalledPlugin, AppError> {
        handle.state().available()?;
        let pending = self.take_pending(request.ticket().token(), Instant::now())?;
        if !request.permissions_approved() {
            return Err(
                plugins::PluginError::new(plugins::PluginErrorCode::PermissionDenied).into(),
            );
        }
        let storage = self.storage()?;
        let manifest = Arc::new(pending.verified.manifest().clone());
        let plugin = manifest.id().clone();
        let digest = pending.verified.digest().clone();
        let version = manifest.version().clone();
        self.check_install_collisions(&manifest, &pending.locale)?;
        let _guard = self.registry_lock.lock().await;
        let read = self.read_registry(&storage, &cancel).await?;
        let mut registry = read.document;
        let existing = registry.find(&plugin).cloned();
        let old_active_digest = existing
            .as_ref()
            .map(|entry| entry.digest())
            .transpose()?;
        let old_manifest = if let Some(digest) = old_active_digest.as_ref() {
            self.previous_manifest_for_install(&storage, &plugin, digest, &cancel)
                .await?
        } else {
            None
        };
        let mut enabled = true;
        let installed_at_ms = now_ms();
        let mut config_bound = false;
        let mut config_json = None;
        if let Some(existing) = &existing {
            let current_version = existing.version()?;
            let current_digest = existing.digest()?;
            let same_version = version == current_version;
            let newer =
                plugins::require_newer_version(&current_version.to_string(), &version.to_string())
                    .is_ok();
            if !same_version && !newer {
                return Err(plugins::PluginError::new(plugins::PluginErrorCode::NotNewer).into());
            }
            if same_version && digest != current_digest {
                return Err(plugins::PluginError::new(plugins::PluginErrorCode::NotNewer).into());
            }
            enabled = existing.enabled;
            if newer {
                if existing.config_bound
                    && let Some(previous) = self
                        .previous_config_json(&plugin, &current_digest, &cancel)
                        .await?
                {
                    let previous = self
                        .state()
                        .plugins
                        .get(&plugin)
                        .and_then(|record| record.binding.as_ref())
                        .map(|binding| {
                            strip_removed_fields(&previous, &binding.manifest, &manifest)
                        })
                        .unwrap_or(previous);
                    config_json = Some(merge_config_json(&manifest, Some(&previous), "{}")?);
                    config_bound = true;
                }
            } else {
                let retained = storage.retained_data(&plugin, &cancel).await?;
                if let Some(document) = retained.config()
                    && request.rebinds_retained_config()
                {
                    config_json = Some(merge_config_json(&manifest, Some(document.json()), "{}")?);
                    config_bound = true;
                }
            }
        } else {
            let retained = storage.retained_data(&plugin, &cancel).await?;
            if let Some(document) = retained.config()
                && request.rebinds_retained_config()
            {
                config_json = Some(merge_config_json(&manifest, Some(document.json()), "{}")?);
                config_bound = true;
            }
        }
        let config_json = match config_json {
            Some(config_json) => config_json,
            None => config_defaults(&manifest)?,
        };
        let package_was_present = storage
            .read_package(&plugin, &digest, &cancel)
            .await?
            .is_some();
        let config_was_present = storage
            .read_config(&plugin, &digest, &cancel)
            .await?
            .is_some();
        let grants = plugins::PermissionGrants::approve_all(manifest.permissions());
        let assistant = if is_assistant_manifest(&manifest) {
            let old_assistant = existing
                .as_ref()
                .and_then(|entry| entry.assistant.as_ref());
            let order = old_assistant
                .map(|current| current.order)
                .unwrap_or_else(|| next_assistant_order(&registry, &plugin));
            Some(RegistryAssistant::upgrade(
                old_assistant,
                old_manifest
                    .as_ref()
                    .map(|manifest| manifest.contributions().assistant()),
                manifest.contributions().assistant(),
                &grants,
                order,
            ))
        } else {
            None
        };
        let generation = self.allocate_generation();
        let previous_binding = self
            .state()
            .bindings
            .get(&(plugin.clone(), digest.clone()))
            .cloned();
        let activation = if enabled {
            match self
                .activate(
                    &manifest,
                    plugin.clone(),
                    digest.clone(),
                    pending.bytes.to_vec(),
                    grants.clone(),
                    PluginConfigState {
                        revision: String::new(),
                        json: config_json.clone(),
                        bound: config_bound,
                    },
                    generation,
                )
                .await
            {
                Ok(outcome) => Some(outcome),
                Err(error) => {
                    self.restore_binding(&plugin, &digest, &previous_binding);
                    return Err(error);
                }
            }
        } else {
            None
        };
        let unpacked_digest_present = unpacked_digest_root(handle, &plugin, &digest).is_dir();
        let unpacked_dir = if activation.is_some() {
            match ensure_unpacked_resources(handle, &pending.verified) {
                Ok(unpacked_dir) => unpacked_dir,
                Err(error) => {
                    if let Some(activation) = &activation {
                        if let Some(host) = self.host.get() {
                            unload_bounded(host, &plugin, activation.handle.generation()).await;
                        }
                        self.restore_binding(&plugin, &digest, &previous_binding);
                    }
                    return Err(error);
                }
            }
        } else {
            None
        };
        let created_unpacked = activation.is_some()
            && unpacked_dir.is_some()
            && !unpacked_digest_present
            && old_active_digest.as_ref() != Some(&digest);
        let persisted = self
            .persist_install(
                &storage,
                &plugin,
                &digest,
                &pending.bytes,
                config_bound,
                &config_json,
                &cancel,
            )
            .await;
        let (config_revision, config_bound) = match persisted {
            Ok(result) => result,
            Err(error) => {
                if let Some(activation) = &activation {
                    if let Some(host) = self.host.get() {
                        unload_bounded(host, &plugin, activation.handle.generation()).await;
                    }
                    self.restore_binding(&plugin, &digest, &previous_binding);
                }
                if let Err(cleanup_error) = cleanup_candidate(
                    &storage,
                    &plugin,
                    &digest,
                    package_was_present,
                    config_was_present,
                    &CancellationToken::new(),
                )
                .await
                {
                    logging::warn!(
                        plugin_id = %plugin,
                        error.code = %cleanup_error.code().as_str(),
                        error.id = %cleanup_error.id(),
                        "app.plugin_install_rollback_cleanup_failed"
                    );
                }
                if created_unpacked {
                    remove_unpacked_digest(handle, &plugin, &digest);
                }
                self.sweep_compiled_cache().await;
                return Err(error);
            }
        };
        let extra = existing
            .as_ref()
            .map(|entry| entry.extra.clone())
            .unwrap_or_default();
        let content_selection = existing
            .as_ref()
            .and_then(|entry| entry.content_selection.clone());
        let policy_limits = existing.as_ref().and_then(|entry| entry.policy_limits);
        let entry = RegistryEntry::new(
            &plugin,
            &digest,
            &version,
            enabled,
            &grants,
            installed_at_ms,
            config_bound,
            assistant.clone(),
            content_selection.clone(),
            policy_limits,
            extra,
        );
        registry.upsert(entry);
        if let Err(error) = self
            .write_registry(&storage, &registry, read.revision.as_deref(), &cancel)
            .await
        {
            if let Some(activation) = &activation {
                if let Some(host) = self.host.get() {
                    unload_bounded(host, &plugin, activation.handle.generation()).await;
                }
                self.restore_binding(&plugin, &digest, &previous_binding);
            }
            if let Err(cleanup_error) = cleanup_candidate(
                &storage,
                &plugin,
                &digest,
                package_was_present,
                config_was_present,
                &CancellationToken::new(),
            )
            .await
            {
                logging::warn!(
                    plugin_id = %plugin,
                    error.code = %cleanup_error.code().as_str(),
                    error.id = %cleanup_error.id(),
                    "app.plugin_install_rollback_cleanup_failed"
                );
            }
            if created_unpacked {
                remove_unpacked_digest(handle, &plugin, &digest);
            }
            self.sweep_compiled_cache().await;
            return Err(if error.code() == plugins::PluginErrorCode::StaleHandle {
                app_error("app.conflict")
            } else {
                error.into()
            });
        }
        if let Some(activation) = &activation {
            let mut config = activation.binding.config.lock().await;
            if config_bound {
                config.revision = config_revision;
            }
            config.json = config_json;
            config.bound = config_bound;
            drop(config);
            activation
                .binding
                .status
                .store(BINDING_PUBLISHED, Ordering::SeqCst);
        }
        let metadata = metadata_from_manifest(&manifest);
        let record = InstalledRecord {
            plugin: plugin.clone(),
            name: metadata.name,
            version: metadata.version,
            world: metadata.world,
            digest: digest.clone(),
            enabled,
            generation: if enabled {
                generation
            } else {
                PluginGeneration::new(0)
            },
            installed_at_ms,
            permissions: metadata.permissions,
            settings_page: metadata.settings_page,
            node_action_count: metadata.node_action_count,
            status: if enabled {
                PluginRuntimeStatus::Active
            } else {
                PluginRuntimeStatus::Inactive
            },
            handle: activation.as_ref().map(|outcome| outcome.handle.clone()),
            hook_handle: None,
            hook_status: PluginAssistantHookStatus::Inactive,
            runtime_handle: None,
            runtime_status: PluginAssistantHookStatus::Inactive,
            binding: activation
                .as_ref()
                .map(|outcome| Arc::clone(&outcome.binding)),
            settings: activation
                .as_ref()
                .map(|outcome| Arc::clone(&outcome.settings)),
            localization: activation
                .as_ref()
                .map(|outcome| Arc::clone(&outcome.localization)),
            assistant,
            assistant_contributions: metadata.assistant_contributions,
            assistant_revision: 0,
            sections_revision: 0,
            unpacked_dir,
            assistant_grants: grants.clone(),
            content_selection,
            policy_limits,
        };
        let summary = record.summary();
        self.finish_publish(handle, record).await;
        let installed_generation = {
            let state = self.state();
            state
                .plugins
                .contains_key(&plugin)
                .then_some(state.generation)
        };
        if let Some(generation) = installed_generation {
            logging::info!(
                target: "plugins",
                plugin_id = %plugin,
                generation = generation.value(),
                "plugins.installed"
            );
        }
        Ok(summary)
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "persistence mirrors the registry write inputs"
    )]
    async fn persist_install(
        &self,
        storage: &Arc<DataPluginStorage>,
        plugin: &plugins::PluginId,
        digest: &plugins::PackageDigest,
        bytes: &[u8],
        config_bound: bool,
        config_json: &str,
        cancel: &CancellationToken,
    ) -> Result<(String, bool), AppError> {
        storage
            .create_package(plugin, digest, bytes, cancel)
            .await?;
        let mut revision = String::new();
        if config_bound {
            let existing_config = storage.read_config(plugin, digest, cancel).await?;
            let expected = existing_config
                .as_ref()
                .map(|document| document.revision().to_owned());
            let document = storage
                .write_config(plugin, digest, expected.as_deref(), config_json, cancel)
                .await?;
            revision = document.revision().to_owned();
        }
        Ok((revision, config_bound))
    }

    async fn previous_manifest_for_install(
        &self,
        storage: &Arc<DataPluginStorage>,
        plugin: &plugins::PluginId,
        digest: &plugins::PackageDigest,
        cancel: &CancellationToken,
    ) -> Result<Option<Arc<plugins::PluginManifest>>, AppError> {
        let active = self
            .state()
            .plugins
            .get(plugin)
            .and_then(|record| record.binding.clone());
        if let Some(binding) = active
            && &binding.digest == digest
        {
            return Ok(Some(Arc::clone(&binding.manifest)));
        }
        let Some(bytes) = storage.read_package(plugin, digest, cancel).await? else {
            return Ok(None);
        };
        let verified = plugins::VerifiedPackage::parse(&bytes)?;
        Ok(Some(Arc::new(verified.manifest().clone())))
    }

    async fn previous_config_json(
        &self,
        plugin: &plugins::PluginId,
        digest: &plugins::PackageDigest,
        cancel: &CancellationToken,
    ) -> Result<Option<String>, AppError> {
        let active = self
            .state()
            .plugins
            .get(plugin)
            .and_then(|record| record.binding.as_ref().map(Arc::clone));
        if let Some(binding) = active {
            let config = binding.config.lock().await;
            if config.bound {
                return Ok(Some(config.json.clone()));
            }
        }
        let storage = self.storage()?;
        Ok(storage
            .read_config(plugin, digest, cancel)
            .await?
            .map(|document| document.json().to_owned()))
    }

    async fn set_enabled(
        &self,
        handle: &AppHandle,
        request: &PluginEnableRequest,
    ) -> Result<InstalledPlugin, AppError> {
        handle.state().available()?;
        let cancel = CancellationToken::new();
        let storage = self.storage()?;
        let _guard = self.registry_lock.lock().await;
        let read = self.read_registry(&storage, &cancel).await?;
        let mut registry = read.document;
        self.require_expected(request.expected())?;
        let entry = registry
            .find(request.plugin())
            .cloned()
            .ok_or_else(|| app_error("app.not_found"))?;
        if !request.enabled() {
            if !entry.enabled {
                let state = self.state();
                return state
                    .plugins
                    .get(request.plugin())
                    .map(InstalledRecord::summary)
                    .ok_or_else(|| app_error("app.not_found"));
            }
            self.persist_enabled(
                &storage,
                &mut registry,
                request.plugin(),
                false,
                false,
                read.revision.as_deref(),
                &cancel,
            )
            .await?;
            let record = self
                .deactivate_record(handle, request.plugin(), false, true)
                .await?;
            let generation = self.bump_inventory();
            emit_plugins_changed(handle, generation);
            return Ok(record);
        }
        if entry.enabled {
            let state = self.state();
            if let Some(record) = state.plugins.get(request.plugin())
                && record.handle.is_some()
            {
                return Ok(record.summary());
            }
        }
        let digest = entry.digest()?;
        let bytes = storage
            .read_package(request.plugin(), &digest, &cancel)
            .await?
            .ok_or_else(|| app_error("plugins.capability_unavailable"))?;
        let verified = plugins::VerifiedPackage::parse(&bytes)?;
        if verified.digest() != &digest {
            return Err(app_error("plugins.capability_unavailable"));
        }
        if entry.grants().is_empty() && !verified.manifest().permissions().is_empty() {
            return Err(
                plugins::PluginError::new(plugins::PluginErrorCode::PermissionDenied).into(),
            );
        }
        let manifest = Arc::new(verified.manifest().clone());
        let effective_grants = entry.grants().intersect(manifest.permissions());
        let assistant = if is_assistant_manifest(&manifest) {
            let contributions = manifest.contributions().assistant();
            let mut assistant = entry
                .assistant
                .clone()
                .unwrap_or_else(|| RegistryAssistant::install(contributions, &effective_grants, 0));
            assistant.sanitize(contributions, &effective_grants);
            Some(assistant)
        } else {
            None
        };
        let config = self
            .startup_config(
                &storage,
                request.plugin(),
                &digest,
                &manifest,
                &entry,
                &cancel,
            )
            .await?;
        let generation = self.allocate_generation();
        let outcome = self
            .activate(
                &manifest,
                request.plugin().clone(),
                digest.clone(),
                bytes,
                entry.grants(),
                config,
                generation,
            )
            .await?;
        let unpacked_present = unpacked_digest_root(handle, request.plugin(), &digest).is_dir();
        let unpacked_dir = match ensure_unpacked_resources(handle, &verified) {
            Ok(unpacked_dir) => unpacked_dir,
            Err(error) => {
                if let Some(host) = self.host.get() {
                    unload_bounded(host, request.plugin(), outcome.handle.generation()).await;
                }
                self.state_mut()
                    .bindings
                    .remove(&(request.plugin().clone(), digest));
                return Err(error);
            }
        };
        let created_unpacked = unpacked_dir.is_some() && !unpacked_present;
        if let Err(error) = self
            .persist_enabled(
                &storage,
                &mut registry,
                request.plugin(),
                true,
                false,
                read.revision.as_deref(),
                &cancel,
            )
            .await
        {
            if let Some(host) = self.host.get() {
                unload_bounded(host, request.plugin(), outcome.handle.generation()).await;
            }
            self.state_mut()
                .bindings
                .remove(&(request.plugin().clone(), digest.clone()));
            if created_unpacked {
                remove_unpacked_digest(handle, request.plugin(), &digest);
            }
            return Err(error);
        }
        let metadata = metadata_from_manifest(&manifest);
        outcome
            .binding
            .status
            .store(BINDING_PUBLISHED, Ordering::SeqCst);
        let record = InstalledRecord {
            plugin: request.plugin().clone(),
            name: metadata.name,
            version: metadata.version,
            world: metadata.world,
            digest: digest.clone(),
            enabled: true,
            generation,
            installed_at_ms: entry.installed_at_ms,
            permissions: metadata.permissions,
            settings_page: metadata.settings_page,
            node_action_count: metadata.node_action_count,
            status: PluginRuntimeStatus::Active,
            handle: Some(outcome.handle.clone()),
            hook_handle: None,
            hook_status: PluginAssistantHookStatus::Inactive,
            runtime_handle: None,
            runtime_status: PluginAssistantHookStatus::Inactive,
            binding: Some(Arc::clone(&outcome.binding)),
            settings: Some(Arc::clone(&outcome.settings)),
            localization: Some(Arc::clone(&outcome.localization)),
            assistant,
            assistant_contributions: metadata.assistant_contributions,
            assistant_revision: 0,
            sections_revision: 0,
            unpacked_dir,
            assistant_grants: effective_grants,
            content_selection: entry.content_selection.clone(),
            policy_limits: entry.policy_limits,
        };
        let summary = record.summary();
        self.finish_publish(handle, record).await;
        Ok(summary)
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "persistence mirrors the registry write inputs"
    )]
    async fn persist_enabled(
        &self,
        storage: &Arc<DataPluginStorage>,
        registry: &mut RegistryDocument,
        plugin: &plugins::PluginId,
        enabled: bool,
        clear_grants: bool,
        revision: Option<&str>,
        cancel: &CancellationToken,
    ) -> Result<(), AppError> {
        let Some(entry) = registry.find_mut(plugin) else {
            return Err(app_error("app.not_found"));
        };
        entry.enabled = enabled;
        if clear_grants {
            entry.approved_permissions = RegistryPermissions::default();
            entry.content_selection = None;
            entry.policy_limits = None;
            if let Some(assistant) = entry.assistant.as_mut() {
                assistant.revoke_permissions();
            }
        }
        self.write_registry(storage, registry, revision, cancel)
            .await?;
        Ok(())
    }

    async fn revoke(
        &self,
        handle: &AppHandle,
        request: &PluginRevokeRequest,
    ) -> Result<InstalledPlugin, AppError> {
        handle.state().available()?;
        let cancel = CancellationToken::new();
        let storage = self.storage()?;
        let _guard = self.registry_lock.lock().await;
        let read = self.read_registry(&storage, &cancel).await?;
        let mut registry = read.document;
        self.require_expected(request.expected())?;
        if registry.find(request.plugin()).is_none() {
            return Err(app_error("app.not_found"));
        }
        self.persist_enabled(
            &storage,
            &mut registry,
            request.plugin(),
            false,
            true,
            read.revision.as_deref(),
            &cancel,
        )
        .await?;
        let record = self
            .deactivate_record(handle, request.plugin(), true, true)
            .await?;
        let generation = self.bump_inventory();
        emit_plugins_changed(handle, generation);
        Ok(record)
    }

    async fn uninstall(
        &self,
        handle: &AppHandle,
        request: &PluginUninstallRequest,
    ) -> Result<PluginUninstallReport, AppError> {
        handle.state().available()?;
        let cancel = CancellationToken::new();
        let storage = self.storage()?;
        let _guard = self.registry_lock.lock().await;
        let read = self.read_registry(&storage, &cancel).await?;
        let mut registry = read.document;
        self.require_expected(request.expected())?;
        if registry.remove(request.plugin()).is_none() {
            return Err(app_error("app.not_found"));
        }
        self.write_registry(&storage, &registry, read.revision.as_deref(), &cancel)
            .await?;
        self.deactivate_record(handle, request.plugin(), false, false)
            .await?;
        remove_unpacked_plugin(handle, request.plugin())?;
        let retained = storage.retained_data(request.plugin(), &cancel).await?;
        let generation = self.bump_inventory();
        emit_plugins_changed(handle, generation);
        logging::info!(
            target: "plugins",
            plugin_id = %request.plugin(),
            generation = generation.value(),
            "plugins.uninstalled"
        );
        Ok(PluginUninstallReport::new(
            request.plugin().clone(),
            generation,
            retained.config().is_some(),
            retained.packages().to_vec(),
            true,
        ))
    }

    async fn deletion_target(
        &self,
        handle: &AppHandle,
        plugin: &plugins::PluginId,
    ) -> Result<PluginDeletionTarget, AppError> {
        handle.state().available()?;
        let cancel = CancellationToken::new();
        let storage = self.storage()?;
        let read = self.read_registry(&storage, &cancel).await?;
        if read.document.find(plugin).is_some() {
            return Err(app_error("app.not_found"));
        }
        let retained = storage.retained_data(plugin, &cancel).await?;
        Ok(PluginDeletionTarget::new(
            plugin.clone(),
            retained.packages().to_vec(),
            retained
                .config()
                .map(|document| document.revision().to_owned()),
        ))
    }

    async fn delete_data(
        &self,
        handle: &AppHandle,
        approval: PluginDeletionApproval,
    ) -> Result<(), AppError> {
        handle.state().available()?;
        let cancel = CancellationToken::new();
        let storage = self.storage()?;
        let _guard = self.registry_lock.lock().await;
        let read = self.read_registry(&storage, &cancel).await?;
        if read.document.find(&approval.plugin).is_some() {
            return Err(plugins::PluginError::new(plugins::PluginErrorCode::StaleHandle).into());
        }
        let retained = storage.retained_data(&approval.plugin, &cancel).await?;
        let packages: HashSet<plugins::PackageDigest> =
            retained.packages().iter().cloned().collect();
        let expected: HashSet<plugins::PackageDigest> = approval.packages.iter().cloned().collect();
        let config_revision = retained
            .config()
            .map(|document| document.revision().to_owned());
        if packages != expected || config_revision != approval.config_revision {
            return Err(plugins::PluginError::new(plugins::PluginErrorCode::StaleHandle).into());
        }
        for digest in &approval.packages {
            storage
                .delete_package(&approval.plugin, digest, &cancel)
                .await?;
            storage
                .delete_config(&approval.plugin, digest, &cancel)
                .await?;
        }
        storage.delete_kv(&approval.plugin, &cancel).await?;
        remove_unpacked_plugin(handle, &approval.plugin)?;
        self.sweep_compiled_cache().await;
        let generation = self.bump_inventory();
        emit_plugins_changed(handle, generation);
        Ok(())
    }

    async fn deactivate_record(
        &self,
        handle: &AppHandle,
        plugin: &plugins::PluginId,
        revoked: bool,
        keep_record: bool,
    ) -> Result<InstalledPlugin, AppError> {
        self.cancel_pending_contributions_for_plugin(plugin);
        self.cancel_pending_policy_confirmations_for_plugin(plugin);
        let old = self.state_mut().plugins.remove(plugin);
        let mut record = match old {
            Some(record) => record,
            None => return Err(app_error("app.not_found")),
        };
        let hook_handle = record.hook_handle.take();
        let runtime_handle = record.runtime_handle.take();
        let runtime_generation = record.binding.as_ref().and_then(|binding| {
            let mut generation = binding
                .runtime_generation
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            generation.take()
        });
        if let Some(binding) = record.binding.as_ref() {
            *binding
                .hook_generation
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
        }
        record.hook_status = PluginAssistantHookStatus::Inactive;
        record.runtime_status = PluginAssistantHookStatus::Inactive;
        let had_runtime = runtime_handle.is_some() || runtime_generation.is_some();
        let runtime_release_generation = runtime_handle
            .as_ref()
            .map(|runtime| runtime.generation())
            .or(runtime_generation);
        let old_handle = record.handle.take();
        let main_generation = old_handle.as_ref().map(|handle| handle.generation());
        if let Some(old_handle) = old_handle {
            let events = self.invalidate_generation(plugin, record.generation, Some(&old_handle));
            emit_status_events(handle, events);
            self.close_browser_session(plugin, old_handle.generation())
                .await;
            if let Some(host) = self.host.get() {
                unload_bounded(host, plugin, old_handle.generation()).await;
            }
        } else if let Some(hook_handle) = hook_handle
            && let Some(host) = self.host.get()
        {
            match host
                .release_hook_instance(plugin, hook_handle.generation())
                .await
            {
                Ok(()) => {}
                Err(error) => {
                    logging::warn!(
                        error.code = %error.code().as_str(),
                        "app.plugin_generation_unload_failed"
                    );
                }
            }
        }
        if had_runtime
            && let Some(release_generation) = main_generation.or(runtime_release_generation)
        {
            self.spawn_release_runtime_instance(plugin, release_generation);
        }
        record.enabled = false;
        record.status = PluginRuntimeStatus::Inactive;
        record.generation = PluginGeneration::new(0);
        record.binding = None;
        record.settings = None;
        record.localization = None;
        record.unpacked_dir = None;
        if revoked {
            record.permissions.clear();
            record.assistant_grants = plugins::PermissionGrants::default();
            record.content_selection = None;
            record.policy_limits = None;
            if let Some(assistant) = record.assistant.as_mut() {
                assistant.revoke_permissions();
            }
        }
        record.assistant_revision = record.assistant_revision.saturating_add(1);
        let assistant_plugin = record.assistant.is_some();
        let summary = record.summary();
        if keep_record {
            self.state_mut().plugins.insert(plugin.clone(), record);
        }
        if assistant_plugin {
            self.bump_assistant_revision();
            emit_plugin_assistant_changed(handle, plugin.clone());
        }
        Ok(summary)
    }

    async fn finish_publish(&self, handle: &AppHandle, record: InstalledRecord) {
        let plugin = record.plugin.clone();
        if self.shutting_down.load(Ordering::SeqCst) {
            self.state_mut()
                .bindings
                .remove(&(record.plugin.clone(), record.digest.clone()));
            if let Some(handle) = record.handle.clone()
                && let Some(host) = self.host.get()
            {
                unload_bounded(host, &plugin, handle.generation()).await;
            }
            if let Some(runtime) = record.runtime_handle.clone()
                && let Some(host) = self.host.get()
            {
                host.release_runtime_instance(&plugin, runtime.generation())
                    .await;
            }
            return;
        }
        self.cancel_pending_contributions_for_plugin(&plugin);
        self.cancel_pending_policy_confirmations_for_plugin(&plugin);
        let assistant_plugin = record.assistant.is_some();
        let active_plugin = record.enabled
            && matches!(&record.status, PluginRuntimeStatus::Active);
        let active_assistant = active_plugin && assistant_plugin;
        let active_digest = active_plugin.then(|| {
            record
                .unpacked_dir
                .as_ref()
                .map(|_| record.digest.clone())
        });
        let old = self.state_mut().plugins.remove(&plugin);
        if let Some(old) = old {
            let had_runtime = old.runtime_handle.is_some()
                || old.binding.as_ref().is_some_and(|binding| {
                    binding
                        .runtime_generation
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .is_some()
                });
            let old_handle = old.handle;
            let release_generation = old_handle
                .as_ref()
                .map(|handle| handle.generation())
                .or_else(|| old.runtime_handle.as_ref().map(|runtime| runtime.generation()));
            if let Some(old_handle) = old_handle {
                let events = self.invalidate_generation(&plugin, old.generation, Some(&old_handle));
                emit_status_events(handle, events);
                self.close_browser_session(&plugin, old_handle.generation())
                    .await;
                if let Some(host) = self.host.get() {
                    unload_bounded(host, &plugin, old_handle.generation()).await;
                }
            }
            if had_runtime
                && let Some(release_generation) = release_generation
            {
                self.spawn_release_runtime_instance(&plugin, release_generation);
            }
        }
        self.state_mut().plugins.insert(plugin.clone(), record);
        if let Some(keep) = active_digest {
            cleanup_unpacked_digests(handle, &plugin, keep.as_ref());
        }
        let generation = self.bump_inventory();
        emit_plugins_changed(handle, generation);
        if assistant_plugin {
            emit_plugin_assistant_changed(handle, plugin.clone());
        }
        if active_assistant {
            self.reconcile_assistant_hook(handle, &plugin).await;
            self.reconcile_assistant_runtime(handle, &plugin).await;
        }
    }

    fn invalidate_generation(
        &self,
        plugin: &plugins::PluginId,
        generation: PluginGeneration,
        handle: Option<&plugins::PluginHandle>,
    ) -> Vec<StatusEvent> {
        if let Some(handle) = handle {
            handle.scope().revoke_all();
        }
        let mut state = self.state_mut();
        for binding in state.bindings.values() {
            if &binding.plugin == plugin && binding.generation == generation {
                binding.status.store(BINDING_REVOKED, Ordering::SeqCst);
                *binding
                    .hook_generation
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
                *binding
                    .runtime_generation
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
            }
        }
        state.bindings.retain(|(binding_plugin, _), binding| {
            binding_plugin != plugin || binding.generation != generation
        });
        let leases: Vec<PluginNodeLease> = state
            .actions
            .iter()
            .filter(|(_, entry)| &entry.plugin == plugin && entry.app_generation == generation)
            .map(|(lease, _)| lease.clone())
            .collect();
        let mut events = Vec::new();
        for lease in leases {
            if let Some(status) = state.statuses.remove(&lease) {
                events.push(status_event(&status, false));
            }
            if let Some(entry) = state.actions.remove(&lease) {
                entry.cancel.cancel();
            }
        }
        events
    }

    async fn legacy_inventory(
        &self,
        handle: &AppHandle,
    ) -> Result<Vec<LegacyPluginEntry>, AppError> {
        handle.state().available()?;
        let root = match handle.data_root().await {
            Ok(root) => root,
            Err(error) if error.code().as_str() == "workspace.not_found" => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        let workspace = Workspace::new(root);
        let settings = handle.0.settings.as_ref().map(|store| store.snapshot());
        let installed = settings
            .as_ref()
            .and_then(|values| values.get("pluginInstalledAt"))
            .and_then(Value::as_object);
        let mut entries = Vec::new();
        collect_legacy(
            &workspace,
            installed,
            "nodes",
            LegacyScan::Nodes,
            &mut entries,
        )
        .await?;
        collect_legacy(
            &workspace,
            installed,
            "tools",
            LegacyScan::Tools,
            &mut entries,
        )
        .await?;
        collect_legacy(
            &workspace,
            installed,
            "ext",
            LegacyScan::Extensions,
            &mut entries,
        )
        .await?;
        entries.sort_by(|left, right| {
            legacy_type_rank(left.plugin_type())
                .cmp(&legacy_type_rank(right.plugin_type()))
                .then_with(|| left.name().cmp(right.name()))
        });
        Ok(entries)
    }

    async fn settings_view(
        &self,
        handle: &AppHandle,
        query: &PluginSettingsQuery,
        cancel: CancellationToken,
    ) -> Result<PluginSettingsView, AppError> {
        handle.state().available()?;
        let SettingsTarget {
            handle: plugin_handle,
            generation,
            settings,
            localization,
        } = self.settings_target(query.plugin(), query.generation())?;
        if self.plugin_action_running(query.plugin(), plugin_handle.generation()) {
            let state = settings.lock().await;
            let revision = state.revision;
            return Ok(PluginSettingsView::new(
                query.plugin().clone(),
                generation,
                revision,
                query.locale().to_owned(),
                Arc::clone(&localization),
                None,
                true,
            ));
        }
        let state = settings.lock().await;
        if state.in_flight.load(Ordering::Acquire) {
            return Err(plugins::PluginError::new(plugins::PluginErrorCode::StaleHandle).into());
        }
        if state.loaded
            && state.locale == query.locale()
            && let Some(tree) = &state.tree
        {
            return Ok(PluginSettingsView::new(
                query.plugin().clone(),
                generation,
                state.revision,
                state.locale.clone(),
                Arc::clone(&localization),
                Some(Arc::clone(tree)),
                false,
            ));
        }
        let Some(_in_flight) = SettingsInFlightGuard::acquire(&state.in_flight) else {
            return Err(plugins::PluginError::new(plugins::PluginErrorCode::StaleHandle).into());
        };
        drop(state);
        let snapshot = plugin_handle.render_settings(cancel).await;
        let mut state = settings.lock().await;
        let snapshot = match snapshot {
            Ok(snapshot) => snapshot,
            Err(error) => {
                let dropped_store = plugin_call_dropped_store(error.code());
                let error = plugin_error_to_app_error(&plugin_handle, error);
                if dropped_store {
                    state.loaded = false;
                    state.tree = None;
                }
                drop(state);
                self.mark_runtime_fault(handle, &plugin_handle, &error);
                return Err(error);
            }
        };
        let tree = Arc::new(snapshot.tree().clone());
        state.loaded = true;
        state.locale = query.locale().to_owned();
        state.revision = snapshot.revision();
        state.tree = Some(Arc::clone(&tree));
        Ok(PluginSettingsView::new(
            query.plugin().clone(),
            generation,
            state.revision,
            state.locale.clone(),
            Arc::clone(&localization),
            Some(tree),
            false,
        ))
    }

    async fn settings_event(
        &self,
        handle: &AppHandle,
        event: &PluginSettingsEvent,
        cancel: CancellationToken,
    ) -> Result<PluginSettingsView, AppError> {
        handle.state().available()?;
        let SettingsTarget {
            handle: plugin_handle,
            generation,
            settings,
            localization,
        } = self.settings_target(event.plugin(), event.generation())?;
        if self.plugin_action_running(event.plugin(), plugin_handle.generation()) {
            return Err(plugins::PluginError::new(plugins::PluginErrorCode::PluginBusy).into());
        }
        let state = settings.lock().await;
        if state.in_flight.load(Ordering::Acquire) {
            return Err(plugins::PluginError::new(plugins::PluginErrorCode::StaleHandle).into());
        }
        if !state.loaded || state.revision != event.revision() {
            return Err(plugins::PluginError::new(plugins::PluginErrorCode::StaleHandle).into());
        }
        let Some(_in_flight) = SettingsInFlightGuard::acquire(&state.in_flight) else {
            return Err(plugins::PluginError::new(plugins::PluginErrorCode::StaleHandle).into());
        };
        drop(state);
        let snapshot = plugin_handle
            .settings_event(event.event().clone(), cancel)
            .await;
        let mut state = settings.lock().await;
        let snapshot = match snapshot {
            Ok(snapshot) => snapshot,
            Err(error) => {
                let dropped_store = plugin_call_dropped_store(error.code());
                let error = plugin_error_to_app_error(&plugin_handle, error);
                if dropped_store {
                    state.loaded = false;
                    state.tree = None;
                }
                drop(state);
                self.mark_runtime_fault(handle, &plugin_handle, &error);
                return Err(error);
            }
        };
        let tree = Arc::new(snapshot.tree().clone());
        state.loaded = true;
        state.revision = snapshot.revision();
        state.tree = Some(Arc::clone(&tree));
        let view = PluginSettingsView::new(
            event.plugin().clone(),
            generation,
            state.revision,
            state.locale.clone(),
            Arc::clone(&localization),
            Some(tree),
            false,
        );
        drop(state);
        handle.state().emit(AppEvent::PluginSettingsChanged {
            plugin: event.plugin().clone(),
            generation,
            revision: view.revision(),
        });
        Ok(view)
    }

    fn settings_target(
        &self,
        plugin: &plugins::PluginId,
        generation: PluginGeneration,
    ) -> Result<SettingsTarget, AppError> {
        let state = self.state();
        let record = state
            .plugins
            .get(plugin)
            .ok_or_else(|| app_error("app.not_found"))?;
        if !record.enabled || record.generation != generation {
            return Err(plugins::PluginError::new(plugins::PluginErrorCode::StaleHandle).into());
        }
        if !record.settings_page {
            return Err(app_error("app.not_found"));
        }
        let handle = record
            .handle
            .clone()
            .ok_or_else(|| app_error("app.not_found"))?;
        let settings = record
            .settings
            .clone()
            .ok_or_else(|| app_error("app.not_found"))?;
        let localization = record
            .localization
            .clone()
            .ok_or_else(|| app_error("app.not_found"))?;
        Ok(SettingsTarget {
            handle,
            generation: record.generation,
            settings,
            localization,
        })
    }

    fn invoke_action(
        &self,
        handle: &AppHandle,
        request: PluginNodeActionRequest,
        cancel: CancellationToken,
        lease_cell: Arc<StateMutex<Option<PluginNodeLease>>>,
    ) -> Result<TaskHandle<()>, AppError> {
        handle.state().available()?;
        let handle = handle.clone();
        let result = async move {
            let action_handle = handle.clone();
            handle
                .on_runtime(async move {
                    action_handle
                        .0
                        .plugins
                        .run_plugin_node_action(&action_handle, request, cancel, lease_cell)
                        .await
                })
                .await
        };
        Ok(TaskHandle {
            id: TaskId::new(),
            cancel: None,
            result: Some(Box::pin(result)),
        })
    }

    async fn run_plugin_node_action(
        &self,
        handle: &AppHandle,
        request: PluginNodeActionRequest,
        cancel: CancellationToken,
        lease_cell: Arc<StateMutex<Option<PluginNodeLease>>>,
    ) -> Result<(), AppError> {
        handle.state().available()?;
        if cancel.is_cancelled() {
            return Err(app_error("plugins.cancelled"));
        }
        let before = handle.project_epoch()?;
        let scope = handle.capture_semantic_scope()?;
        if scope.epoch() != &before {
            return Err(plugins::PluginError::new(plugins::PluginErrorCode::StaleHandle).into());
        }
        let key = node_key_for_canvas(request.canvas(), request.node());
        let row = scope
            .snapshot()
            .core()
            .row_in_scope(key.scope(), key.id().as_str())
            .ok_or_else(|| plugins::PluginError::new(plugins::PluginErrorCode::StaleHandle))?;
        if row.category() != SymbolCategory::GenerationNode {
            return Err(plugins::PluginError::new(plugins::PluginErrorCode::StaleHandle).into());
        }
        let media = row_media_type(row)
            .and_then(plugin_media_type)
            .ok_or_else(stale_error)?;
        let node_revision = row.revision().to_owned();
        let view = handle.open_semantic_canvas(request.canvas()).await?;
        if view.revision() != request.canvas_revision() {
            return Err(plugins::PluginError::new(plugins::PluginErrorCode::StaleHandle).into());
        }
        if view.snapshot_version() != scope.read_token().snapshot_version() {
            return Err(plugins::PluginError::new(plugins::PluginErrorCode::StaleHandle).into());
        }
        let after = handle.project_epoch()?;
        if after != before || scope.epoch() != &after {
            return Err(plugins::PluginError::new(plugins::PluginErrorCode::StaleHandle).into());
        }
        if cancel.is_cancelled() {
            return Err(app_error("plugins.cancelled"));
        }
        let runtime_id = handle
            .state()
            .project
            .as_ref()
            .map(|project| project.id)
            .ok_or_else(|| app_error("app.no_project"))?;
        let (plugin_handle, app_generation, runtime_generation, binding, reservation, activity_changed) = {
            let mut state = self.state_mut();
            let record = state
                .plugins
                .get(request.plugin())
                .ok_or_else(|| plugins::PluginError::new(plugins::PluginErrorCode::StaleHandle))?;
            if !record.enabled || record.generation != request.generation() {
                return Err(
                    plugins::PluginError::new(plugins::PluginErrorCode::StaleHandle).into(),
                );
            }
            let app_generation = record.generation;
            let plugin_handle = record.handle.clone().ok_or_else(stale_error)?;
            let binding = record.binding.clone().ok_or_else(stale_error)?;
            let runtime_generation = plugin_handle.generation();
            if binding.status.load(Ordering::SeqCst) != BINDING_PUBLISHED {
                return Err(
                    plugins::PluginError::new(plugins::PluginErrorCode::StaleHandle).into(),
                );
            }
            let contribution = binding
                .manifest
                .contributions()
                .node_actions()
                .iter()
                .find(|contribution| contribution.id() == request.action())
                .ok_or_else(stale_error)?;
            if !contribution.node_types().contains(&media) {
                return Err(
                    plugins::PluginError::new(plugins::PluginErrorCode::StaleHandle).into(),
                );
            }
            if !binding.effective_grants().allows_node_read(media) {
                return Err(
                    plugins::PluginError::new(plugins::PluginErrorCode::PermissionDenied).into(),
                );
            }
            let (reservation, activity_changed) = reserve_running_action(
                &mut state,
                request.plugin(),
                runtime_generation,
                request.canvas(),
                request.node(),
                handle.is_node_generating(&key),
            )?;
            (
                plugin_handle,
                app_generation,
                runtime_generation,
                binding,
                reservation,
                activity_changed,
            )
        };
        let _running_guard = RunningActionGuard {
            coordinator: self,
            reservation,
        };
        if activity_changed {
            emit_plugin_activity_changed(handle, request.plugin().clone());
        }
        let project_scope = plugins::ProjectScope::new(
            runtime_id,
            before.session(),
            scope.read_token().snapshot_version(),
        );
        plugin_handle.scope().set_project(Some(project_scope));
        let node_binding = plugins::NodeBinding::new(
            project_scope,
            request.canvas().as_str(),
            revision_hash(request.canvas_revision()),
            view.snapshot_version(),
            request.node().as_str(),
            node_revision,
            media,
        )
        .with_action(request.action());
        let plugin_lease = match plugin_handle.scope().issue_node(node_binding.clone()) {
            Ok(lease) => lease,
            Err(error) => return Err(error.into()),
        };
        let app_lease = PluginNodeLease::new(plugin_lease.token().to_owned());
        {
            let mut state = self.state_mut();
            if state
                .plugins
                .get(request.plugin())
                .map(|record| record.generation)
                != Some(app_generation)
            {
                return Err(
                    plugins::PluginError::new(plugins::PluginErrorCode::StaleHandle).into(),
                );
            }
            state.actions.insert(
                app_lease.clone(),
                NodeActionEntry {
                    lease: plugin_lease.clone(),
                    node: node_binding.clone(),
                    plugin: request.plugin().clone(),
                    app_generation,
                    runtime_generation,
                    project: before.clone(),
                    project_id: runtime_id,
                    canvas: request.canvas().clone(),
                    symbol: request.node().clone(),
                    cancel: cancel.clone(),
                    handle: plugin_handle.clone(),
                },
            );
        }
        let still_current = handle
            .project_epoch()
            .map(|epoch| epoch == before)
            .unwrap_or(false);
        let still_published = binding.status.load(Ordering::SeqCst) == BINDING_PUBLISHED;
        if !still_current || !still_published {
            let statuses = {
                let mut state = self.state_mut();
                let status = state.statuses.remove(&app_lease);
                state.actions.remove(&app_lease);
                status
            }
            .map(|status| vec![status_event(&status, false)])
            .unwrap_or_default();
            emit_status_events(handle, statuses);
            plugin_handle.scope().revoke_node(&plugin_lease);
            return Err(plugins::PluginError::new(plugins::PluginErrorCode::StaleHandle).into());
        }
        *lease_cell.lock().unwrap_or_else(|error| error.into_inner()) = Some(app_lease.clone());
        let input = plugins::NodeActionInput::new(plugin_lease.clone(), media);
        let outcome = plugin_handle
            .invoke_node_action(request.action(), input, cancel.clone())
            .await;
        let has_status = self.state().statuses.contains_key(&app_lease);
        let keep_capture = match &outcome {
            Ok(()) => has_status || plugin_handle.scope().has_capture_for_node(&node_binding),
            Err(error) => {
                !cancel.is_cancelled()
                    && !plugin_call_dropped_store(error.code())
                    && (has_status || plugin_handle.scope().has_capture_for_node(&node_binding))
            }
        };
        *lease_cell.lock().unwrap_or_else(|error| error.into_inner()) = None;
        if keep_capture {
            return match outcome {
                Ok(()) => Ok(()),
                Err(error) => {
                    let dropped_store = plugin_call_dropped_store(error.code());
                    let error = self.plugin_call_error(handle, &plugin_handle, error);
                    if dropped_store {
                        self.invalidate_settings_cache(plugin_handle.id()).await;
                    }
                    Err(error)
                }
            };
        }
        let statuses = {
            let mut state = self.state_mut();
            let statuses: Vec<StatusEvent> = state
                .statuses
                .remove(&app_lease)
                .map(|status| vec![status_event(&status, false)])
                .unwrap_or_default();
            state.actions.remove(&app_lease);
            plugin_handle.scope().revoke_node(&plugin_lease);
            statuses
        };
        emit_status_events(handle, statuses);
        let captures = plugin_handle.scope().take_captures_for_node(&node_binding);
        self.disarm_session_captures(request.plugin(), runtime_generation, &captures)
            .await;
        match outcome {
            Ok(()) => Ok(()),
            Err(error) => {
                let dropped_store = plugin_call_dropped_store(error.code());
                let error = self.plugin_call_error(handle, &plugin_handle, error);
                if dropped_store {
                    self.invalidate_settings_cache(plugin_handle.id()).await;
                }
                Err(error)
            }
        }
    }

    fn cancel_action(&self, handle: &AppHandle, lease: &PluginNodeLease) -> Result<(), AppError> {
        handle.state().available()?;
        let removed = {
            let mut state = self.state_mut();
            let entry = state.actions.remove(lease);
            let status = state.statuses.remove(lease);
            (entry, status)
        };
        let (entry, status) = removed;
        if let Some(status) = status {
            emit_status_events(handle, vec![status_event(&status, false)]);
        }
        let Some(entry) = entry else {
            return Ok(());
        };
        entry.cancel.cancel();
        let captures = entry.handle.scope().take_captures_for_node(&entry.node);
        entry.handle.scope().revoke_node(&entry.lease);
        if let Some(runtime) = self.runtime.get() {
            let handle_clone = entry.handle.clone();
            let plugin_lease = entry.lease.clone();
            let plugin = entry.plugin.clone();
            let runtime_generation = entry.runtime_generation;
            let app_handle = self.handle().ok();
            runtime.spawn(async move {
                let deadline = Instant::now() + CANCELLATION_BUDGET;
                if let Some(app) = app_handle {
                    app.0
                        .plugins
                        .disarm_session_captures(&plugin, runtime_generation, &captures)
                        .await;
                }
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return;
                }
                match tokio::time::timeout(
                    remaining,
                    handle_clone.notify_host_event(plugins::HostEvent::NodeCancelled(plugin_lease)),
                )
                .await
                {
                    Ok(Ok(())) => {}
                    Ok(Err(error)) => {
                        logging::warn!(
                            error.code = %error.code().as_str(),
                            "app.plugin_node_cancellation_failed"
                        );
                    }
                    Err(_) => {}
                }
            });
        }
        Ok(())
    }

    fn require_expected(&self, expected: PluginGeneration) -> Result<(), AppError> {
        if self.state().generation != expected {
            return Err(plugins::PluginError::new(plugins::PluginErrorCode::StaleHandle).into());
        }
        Ok(())
    }

    fn take_pending(&self, token: &str, now: Instant) -> Result<PendingInstall, AppError> {
        let pending = self
            .state_mut()
            .pending_installs
            .remove(token)
            .ok_or_else(|| plugins::PluginError::new(plugins::PluginErrorCode::StaleHandle))?;
        if now >= pending.expires_at {
            return Err(plugins::PluginError::new(plugins::PluginErrorCode::StaleHandle).into());
        }
        Ok(pending)
    }

    pub(crate) async fn read_registry(
        &self,
        storage: &Arc<DataPluginStorage>,
        cancel: &CancellationToken,
    ) -> Result<RegistryRead, plugins::PluginError> {
        let Some(blob) = storage.read_registry(cancel).await? else {
            return Ok(RegistryRead {
                document: RegistryDocument::empty(),
                revision: None,
            });
        };
        let document: RegistryDocument = serde_json::from_slice(blob.bytes()).map_err(|_| {
            plugins::PluginError::new(plugins::PluginErrorCode::CapabilityUnavailable)
        })?;
        if document.schema_version != REGISTRY_SCHEMA_VERSION {
            return Err(plugins::PluginError::new(
                plugins::PluginErrorCode::CapabilityUnavailable,
            ));
        }
        let mut seen = BTreeSet::new();
        for entry in &document.plugins {
            if !seen.insert(entry.id.clone())
                || plugins::PluginId::parse(&entry.id).is_err()
                || entry.digest().is_err()
                || entry.version().is_err()
            {
                return Err(plugins::PluginError::new(
                    plugins::PluginErrorCode::CapabilityUnavailable,
                ));
            }
        }
        Ok(RegistryRead {
            document,
            revision: blob.revision().map(str::to_owned),
        })
    }

    pub(crate) async fn write_registry(
        &self,
        storage: &Arc<DataPluginStorage>,
        document: &RegistryDocument,
        expected: Option<&str>,
        cancel: &CancellationToken,
    ) -> Result<String, plugins::PluginError> {
        let bytes = document.to_bytes()?;
        storage.write_registry(&bytes, expected, cancel).await
    }

    fn restore_binding(
        &self,
        plugin: &plugins::PluginId,
        digest: &plugins::PackageDigest,
        previous: &Option<Arc<ActivationBinding>>,
    ) {
        let key = (plugin.clone(), digest.clone());
        let mut state = self.state_mut();
        match previous {
            Some(binding) => {
                state.bindings.insert(key, Arc::clone(binding));
            }
            None => {
                state.bindings.remove(&key);
            }
        }
    }

    fn allocate_generation(&self) -> PluginGeneration {
        PluginGeneration::new(self.next_generation.fetch_add(1, Ordering::SeqCst) + 1)
    }

    fn bump_inventory(&self) -> PluginGeneration {
        let generation = self.allocate_generation();
        self.state_mut().generation = generation;
        self.bump_assistant_revision();
        generation
    }

    pub(crate) fn state(&self) -> std::sync::RwLockReadGuard<'_, PluginState> {
        self.state.read().unwrap_or_else(|error| error.into_inner())
    }

    pub(crate) fn state_mut(&self) -> std::sync::RwLockWriteGuard<'_, PluginState> {
        self.state
            .write()
            .unwrap_or_else(|error| error.into_inner())
    }

    pub(crate) fn storage(&self) -> Result<Arc<DataPluginStorage>, plugins::PluginError> {
        self.storage
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
            .ok_or_else(unavailable_error)
    }

    async fn sweep_compiled_cache_digests(&self, active_digests: HashSet<plugins::PackageDigest>) {
        let Some(host) = self.host.get().cloned() else {
            return;
        };
        if tokio::task::spawn_blocking(move || host.sweep_disk_cache(&active_digests))
            .await
            .is_err()
        {
            logging::warn!("app.plugin_package_sweep_failed");
        }
    }

    async fn sweep_compiled_cache(&self) {
        let active_digests = {
            let state = self.state();
            state
                .plugins
                .values()
                .map(|record| record.digest.clone())
                .collect::<HashSet<plugins::PackageDigest>>()
        };
        self.sweep_compiled_cache_digests(active_digests).await;
    }

    pub(crate) fn host(&self) -> Result<Arc<plugins::PluginHost>, AppError> {
        self.host
            .get()
            .cloned()
            .ok_or_else(|| self.capability_error())
    }

    pub(crate) fn services(&self) -> Result<Arc<dyn plugins::HostServices>, AppError> {
        self.services
            .get()
            .cloned()
            .ok_or_else(|| self.capability_error())
    }

    pub(crate) fn handle(&self) -> Result<AppHandle, AppError> {
        self.shared
            .get()
            .and_then(Weak::upgrade)
            .map(AppHandle)
            .ok_or_else(|| self.capability_error())
    }

    fn capability_error(&self) -> AppError {
        self.startup_error()
            .unwrap_or_else(|| app_error("plugins.capability_unavailable"))
    }

    fn startup_error(&self) -> Option<AppError> {
        self.startup_error
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    fn store_startup_error(&self, error: AppError) {
        *self
            .startup_error
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(error);
    }

    fn push_pending(&self, entries: Vec<(plugins::PluginHandle, plugins::NodeLease)>) {
        self.pending_cancelled
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .extend(entries);
    }

    pub(crate) fn capability_error_for_ui(&self) -> Option<AppError> {
        self.startup_error()
    }
}

impl Default for PluginCoordinator {
    fn default() -> Self {
        Self::new()
    }
}

fn reserve_running_action(
    state: &mut PluginState,
    plugin: &plugins::PluginId,
    runtime_generation: plugins::PluginGeneration,
    canvas: &WorkspacePath,
    symbol: &SymbolId,
    node_generating: bool,
) -> Result<(ActionReservation, bool), plugins::PluginError> {
    if state
        .running_actions
        .values()
        .any(|action| &action.canvas == canvas && &action.symbol == symbol)
    {
        return Err(plugins::PluginError::new(
            plugins::PluginErrorCode::NodeBusy,
        ));
    }
    if state.running_actions.values().any(|action| {
        &action.plugin == plugin && action.runtime_generation == runtime_generation
    }) {
        return Err(plugins::PluginError::new(
            plugins::PluginErrorCode::PluginBusy,
        ));
    }
    if node_generating {
        return Err(plugins::PluginError::new(
            plugins::PluginErrorCode::NodeBusy,
        ));
    }
    let reservation = ActionReservation::new();
    state.running_actions.insert(
        reservation.clone(),
        RunningAction {
            plugin: plugin.clone(),
            runtime_generation,
            canvas: canvas.clone(),
            symbol: symbol.clone(),
        },
    );
    Ok((reservation, true))
}

fn clone_record(record: &InstalledRecord) -> InstalledRecord {
    InstalledRecord {
        plugin: record.plugin.clone(),
        name: record.name.clone(),
        version: record.version.clone(),
        world: record.world.clone(),
        digest: record.digest.clone(),
        enabled: record.enabled,
        generation: record.generation,
        installed_at_ms: record.installed_at_ms,
        permissions: record.permissions.clone(),
        settings_page: record.settings_page,
        node_action_count: record.node_action_count,
        status: record.status.clone(),
        handle: record.handle.clone(),
        hook_handle: record.hook_handle.clone(),
        hook_status: record.hook_status.clone(),
        runtime_handle: record.runtime_handle.clone(),
        runtime_status: record.runtime_status.clone(),
        binding: record.binding.clone(),
        settings: record.settings.clone(),
        localization: record.localization.clone(),
        assistant: record.assistant.clone(),
        assistant_contributions: record.assistant_contributions.clone(),
        assistant_revision: record.assistant_revision,
        sections_revision: record.sections_revision,
        unpacked_dir: record.unpacked_dir.clone(),
        assistant_grants: record.assistant_grants.clone(),
        content_selection: record.content_selection.clone(),
        policy_limits: record.policy_limits,
    }
}

fn ensure_available(handle: &AppHandle) -> Result<(), plugins::PluginError> {
    handle
        .state()
        .available()
        .map_err(|_| plugins::PluginError::new(plugins::PluginErrorCode::Cancelled))
}

fn plugin_call_dropped_store(error: plugins::PluginErrorCode) -> bool {
    matches!(
        error,
        plugins::PluginErrorCode::Trap
            | plugins::PluginErrorCode::Timeout
            | plugins::PluginErrorCode::ResourceLimit
            | plugins::PluginErrorCode::Cancelled
            | plugins::PluginErrorCode::StaleHandle
    )
}

pub(crate) fn plugin_error_to_app_error(
    plugin_handle: &plugins::PluginHandle,
    error: plugins::PluginError,
) -> AppError {
    let detail = error
        .detail_key()
        .and_then(|key| plugin_handle.translate(rust_i18n::locale().as_ref(), key));
    error.into_app_error(detail.as_deref())
}

fn node_key_for_canvas(canvas: &WorkspacePath, symbol: &SymbolId) -> NodeKey {
    let scope = crate::semantic_canvas::canvas_scope(canvas).unwrap_or(SymbolScope::Global);
    NodeKey::new(scope, symbol.clone())
}

fn node_binding_key(node: &plugins::NodeBinding) -> Result<NodeKey, plugins::PluginError> {
    let symbol = SymbolId::parse(node.symbol()).map_err(|_| stale_error())?;
    let canvas = WorkspacePath::parse(node.canvas_path()).ok();
    let key = match canvas.as_ref() {
        Some(canvas) => node_key_for_canvas(canvas, &symbol),
        None => NodeKey::global(symbol),
    };
    Ok(key)
}

fn uses_node_identity_check(binding: &ActivationBinding) -> bool {
    binding.manifest.wit_version() >= &semver::Version::new(1, 3, 0)
}

fn lease_error() -> plugins::PluginError {
    plugins::PluginError::new(plugins::PluginErrorCode::LeaseExpired)
}

fn node_conflict_error() -> plugins::PluginError {
    plugins::PluginError::new(plugins::PluginErrorCode::NodeConflict)
}

fn node_busy_error() -> plugins::PluginError {
    plugins::PluginError::new(plugins::PluginErrorCode::NodeBusy)
}

fn invalid_input_error() -> plugins::PluginError {
    plugins::PluginError::new(plugins::PluginErrorCode::InvalidInput)
}

fn check_node_call(
    call: &plugins::CallContext,
    identity_check: bool,
) -> Result<(), plugins::PluginError> {
    if let Err(error) = call.check() {
        return Err(if identity_check {
            lease_error()
        } else {
            error
        });
    }
    Ok(())
}

fn map_prompt_write_error(error: AppError, identity_check: bool) -> plugins::PluginError {
    match error.code().as_str() {
        "project_model.revision_conflict"
        | "workspace.revision_conflict"
        | "workspace.file_changed" => node_conflict_error(),
        "app.cancelled" | "workspace.cancelled" => {
            if identity_check {
                lease_error()
            } else {
                cancelled_error()
            }
        }
        "project_model.stale_plan" | "project_model.manifest.identity_changed" => stale_error(),
        "workspace.not_found" => stale_error(),
        _ => unavailable_error(),
    }
}

fn validate_node_identity_snapshot(
    handle: &AppHandle,
    node: &plugins::NodeBinding,
) -> Result<SemanticRunScope, plugins::PluginError> {
    let state = handle.state();
    state
        .available()
        .map_err(|_| plugins::PluginError::new(plugins::PluginErrorCode::Cancelled))?;
    let project = state.project.as_ref().ok_or_else(stale_error)?;
    let project_id = project.id;
    let epoch = project.semantic.epoch().clone();
    drop(state);
    if node.project_id() != project_id || node.epoch() != epoch.session() {
        return Err(stale_error());
    }
    let scope = handle.capture_semantic_scope().map_err(|_| stale_error())?;
    if scope.epoch() != &epoch {
        return Err(stale_error());
    }
    let key = node_binding_key(node).map_err(|_| stale_error())?;
    let row = scope
        .snapshot()
        .core()
        .row_in_scope(key.scope(), key.id().as_str())
        .ok_or_else(stale_error)?;
    if row.category() != SymbolCategory::GenerationNode {
        return Err(stale_error());
    }
    let media = row_media_type(row)
        .and_then(plugin_media_type)
        .ok_or_else(stale_error)?;
    if media != node.media_type() {
        return Err(stale_error());
    }
    Ok(scope)
}

async fn validate_node_identity(
    handle: &AppHandle,
    node: &plugins::NodeBinding,
) -> Result<SemanticRunScope, plugins::PluginError> {
    let scope = validate_node_identity_snapshot(handle, node)?;
    let canvas = WorkspacePath::parse(node.canvas_path()).map_err(|_| stale_error())?;
    handle
        .open_semantic_canvas(&canvas)
        .await
        .map_err(|_| stale_error())?;
    let epoch = handle.project_epoch().map_err(|_| stale_error())?;
    if epoch.session() != node.epoch() {
        return Err(stale_error());
    }
    Ok(scope)
}

fn validate_node_binding(
    handle: &AppHandle,
    node: &plugins::NodeBinding,
) -> Result<SemanticRunScope, plugins::PluginError> {
    let state = handle.state();
    state
        .available()
        .map_err(|_| plugins::PluginError::new(plugins::PluginErrorCode::Cancelled))?;
    let project = state.project.as_ref().ok_or_else(stale_error)?;
    let project_id = project.id;
    let epoch = project.semantic.epoch().clone();
    drop(state);
    if node.project_id() != project_id || node.epoch() != epoch.session() {
        return Err(stale_error());
    }
    let scope = handle.capture_semantic_scope().map_err(|_| stale_error())?;
    if scope.epoch() != &epoch {
        return Err(stale_error());
    }
    if scope.read_token().snapshot_version() != node.read_revision() {
        return Err(stale_error());
    }
    let key = node_binding_key(node).map_err(|_| stale_error())?;
    let row = scope
        .snapshot()
        .core()
        .row_in_scope(key.scope(), key.id().as_str())
        .ok_or_else(stale_error)?;
    if row.category() != SymbolCategory::GenerationNode || row.revision() != node.node_revision() {
        return Err(stale_error());
    }
    let media = row_media_type(row)
        .and_then(plugin_media_type)
        .ok_or_else(stale_error)?;
    if media != node.media_type() {
        return Err(stale_error());
    }
    Ok(scope)
}

async fn validate_node_canvas(
    handle: &AppHandle,
    node: &plugins::NodeBinding,
) -> Result<(), plugins::PluginError> {
    let canvas = WorkspacePath::parse(node.canvas_path()).map_err(|_| stale_error())?;
    let view = handle
        .open_semantic_canvas(&canvas)
        .await
        .map_err(|_| stale_error())?;
    if revision_hash(view.revision()) != node.canvas_revision()
        || view.snapshot_version() != node.canvas_snapshot_version()
    {
        return Err(stale_error());
    }
    let epoch = handle.project_epoch().map_err(|_| stale_error())?;
    if epoch.session() != node.epoch() {
        return Err(stale_error());
    }
    Ok(())
}

fn find_lease(
    state: &PluginState,
    call: &plugins::CallContext,
    node: &plugins::NodeBinding,
) -> Option<PluginNodeLease> {
    state
        .actions
        .iter()
        .find(|(_, entry)| {
            &entry.plugin == call.plugin()
                && entry.runtime_generation == call.generation()
                && entry.canvas.as_str() == node.canvas_path()
                && entry.symbol.as_str() == node.symbol()
        })
        .map(|(lease, _)| lease.clone())
}

fn evict_oldest_status(state: &mut PluginState) -> Vec<StatusEvent> {
    if state.statuses.len() <= MAX_STATUSES {
        return Vec::new();
    }
    let oldest = state
        .statuses
        .iter()
        .min_by_key(|(_, status)| status.created_at)
        .map(|(lease, _)| lease.clone());
    oldest
        .and_then(|lease| state.statuses.remove(&lease))
        .map(|status| vec![status_event(&status, false)])
        .unwrap_or_default()
}

fn status_event(status: &NodeStatusEntry, present: bool) -> StatusEvent {
    StatusEvent {
        project: status.project.clone(),
        canvas: status.canvas.clone(),
        node: status.node.clone(),
        plugin: status.plugin.clone(),
        generation: status.generation,
        lease: status.lease.clone(),
        present,
    }
}

fn emit_status_events(handle: &AppHandle, events: Vec<StatusEvent>) {
    if events.is_empty() {
        return;
    }
    let mut state = handle.state();
    for event in events {
        state.emit(AppEvent::PluginNodeStatusChanged {
            project: event.project,
            canvas: event.canvas,
            node: event.node,
            plugin: event.plugin,
            generation: event.generation,
            lease: event.lease,
            present: event.present,
        });
    }
}

fn emit_plugins_changed(handle: &AppHandle, generation: PluginGeneration) {
    handle.state().emit(AppEvent::PluginsChanged { generation });
}

fn emit_plugin_activity_changed(handle: &AppHandle, plugin: plugins::PluginId) {
    handle
        .state()
        .emit(AppEvent::PluginActivityChanged { plugin });
}

async fn unload_bounded(
    host: &plugins::PluginHost,
    plugin: &plugins::PluginId,
    generation: plugins::PluginGeneration,
) {
    match tokio::time::timeout(UNLOAD_BUDGET, host.unload_generation(plugin, generation)).await {
        Ok(Ok(())) => {}
        Ok(Err(error)) => {
            logging::warn!(
                error.code = %error.code().as_str(),
                "app.plugin_generation_unload_failed"
            );
        }
        Err(_) => {
            logging::warn!("app.plugin_generation_unload_timed_out");
        }
    }
}

async fn cleanup_candidate(
    storage: &Arc<DataPluginStorage>,
    plugin: &plugins::PluginId,
    digest: &plugins::PackageDigest,
    package_was_present: bool,
    config_was_present: bool,
    cancel: &CancellationToken,
) -> Result<(), AppError> {
    if !package_was_present {
        storage.delete_package(plugin, digest, cancel).await?;
    }
    if !config_was_present {
        storage.delete_config(plugin, digest, cancel).await?;
    }
    Ok(())
}

fn purge_expired_installs(state: &mut PluginState, now: Instant) {
    state
        .pending_installs
        .retain(|_, pending| now < pending.expires_at);
}

fn row_media_type(row: &SymbolRow) -> Option<SemanticMediaType> {
    row.media_type().or_else(|| match row.generation_kind() {
        Some(GenerationKind::Image) => Some(SemanticMediaType::Image),
        Some(GenerationKind::Video) => Some(SemanticMediaType::Video),
        Some(GenerationKind::Audio) => Some(SemanticMediaType::Audio),
        Some(GenerationKind::Text) | Some(_) | None => None,
    })
}

fn plugin_media_type(media: SemanticMediaType) -> Option<plugins::PluginMediaType> {
    match media {
        SemanticMediaType::Image => Some(plugins::PluginMediaType::Image),
        SemanticMediaType::Video => Some(plugins::PluginMediaType::Video),
        SemanticMediaType::Audio => Some(plugins::PluginMediaType::Audio),
        _ => None,
    }
}

fn plugin_node_media_type(media: plugins::PluginMediaType) -> Option<PluginNodeMediaType> {
    match media {
        plugins::PluginMediaType::Image => Some(PluginNodeMediaType::Image),
        plugins::PluginMediaType::Video => Some(PluginNodeMediaType::Video),
        plugins::PluginMediaType::Audio => Some(PluginNodeMediaType::Audio),
    }
}

fn revision_hash(revision: &FileRevision) -> u64 {
    let digest = blake3::hash(revision.to_string().as_bytes());
    let mut bytes = [0_u8; 8];
    bytes.copy_from_slice(&digest.as_bytes()[..8]);
    u64::from_be_bytes(bytes)
}

fn metadata_from_manifest(manifest: &plugins::PluginManifest) -> PluginMetadata {
    PluginMetadata {
        name: manifest.name().to_owned(),
        version: manifest.version().clone(),
        world: manifest.world().as_str().to_owned(),
        permissions: plugins::PermissionGrants::approve_all(manifest.permissions())
            .canonical_permissions(),
        settings_page: manifest.contributions().settings_page(),
        node_action_count: manifest.contributions().node_actions().len(),
        assistant_contributions: is_assistant_manifest(manifest)
            .then(|| manifest.contributions().assistant().clone()),
    }
}

fn next_assistant_order(registry: &RegistryDocument, plugin: &plugins::PluginId) -> u32 {
    registry
        .plugins
        .iter()
        .filter(|entry| entry.id != plugin.as_str())
        .filter_map(|entry| entry.assistant.as_ref().map(|assistant| assistant.order))
        .max()
        .map_or(0, |order| order.saturating_add(1))
}

fn strip_removed_fields(
    stored_json: &str,
    previous: &plugins::PluginManifest,
    next: &plugins::PluginManifest,
) -> String {
    let Ok(Value::Object(mut stored)) = serde_json::from_str::<Value>(stored_json) else {
        return stored_json.to_owned();
    };
    let declared = next.config_fields();
    for key in previous.config_fields().keys() {
        if !declared.contains_key(key) {
            stored.remove(key);
        }
    }
    serde_json::to_string(&stored).unwrap_or_else(|_| stored_json.to_owned())
}

fn config_defaults(manifest: &plugins::PluginManifest) -> Result<String, plugins::PluginError> {
    plugins::validate_config_json(manifest, "{}")
}

fn merge_config_json(
    manifest: &plugins::PluginManifest,
    stored_json: Option<&str>,
    incoming_json: &str,
) -> Result<String, plugins::PluginError> {
    let incoming: Value = serde_json::from_str(incoming_json)
        .map_err(|_| plugins::PluginError::new(plugins::PluginErrorCode::InvalidPackage))?;
    let Some(incoming) = incoming.as_object() else {
        return Err(plugins::PluginError::new(
            plugins::PluginErrorCode::InvalidPackage,
        ));
    };
    let declared = manifest.config_fields();
    for key in incoming.keys() {
        if !declared.contains_key(key) {
            return Err(plugins::PluginError::new(
                plugins::PluginErrorCode::InvalidPackage,
            ));
        }
    }
    let stored: Map<String, Value> = stored_json
        .and_then(|text| serde_json::from_str::<Value>(text).ok())
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default();
    let mut merged = Map::new();
    for (key, field) in declared {
        if let Some(value) = incoming.get(key) {
            let parsed = config_value(value)?;
            field.validate_value(&parsed)?;
            merged.insert(key.clone(), value.clone());
        } else if let Some(value) = stored.get(key) {
            if config_value(value)
                .ok()
                .is_some_and(|parsed| field.validate_value(&parsed).is_ok())
            {
                merged.insert(key.clone(), value.clone());
            } else if let Some(default) = field.default_value() {
                merged.insert(key.clone(), config_value_json(default));
            } else if field.is_required() {
                return Err(plugins::PluginError::new(
                    plugins::PluginErrorCode::InvalidPackage,
                ));
            }
        } else if let Some(default) = field.default_value() {
            merged.insert(key.clone(), config_value_json(default));
        } else if field.is_required() {
            return Err(plugins::PluginError::new(
                plugins::PluginErrorCode::InvalidPackage,
            ));
        }
    }
    for (key, value) in &stored {
        if !declared.contains_key(key) {
            merged.insert(key.clone(), value.clone());
        }
    }
    let text = serde_json::to_string(&merged)
        .map_err(|_| plugins::PluginError::new(plugins::PluginErrorCode::InvalidPackage))?;
    if text.len() > CONFIG_SIZE_LIMIT {
        return Err(plugins::PluginError::new(
            plugins::PluginErrorCode::InvalidPackage,
        ));
    }
    Ok(text)
}

fn config_value(value: &Value) -> Result<plugins::ConfigValue, plugins::PluginError> {
    match value {
        Value::String(text) => Ok(plugins::ConfigValue::String(text.clone())),
        Value::Bool(value) => Ok(plugins::ConfigValue::Boolean(*value)),
        Value::Number(number) => number
            .as_i64()
            .map(plugins::ConfigValue::Integer)
            .ok_or_else(|| plugins::PluginError::new(plugins::PluginErrorCode::InvalidPackage)),
        _ => Err(plugins::PluginError::new(
            plugins::PluginErrorCode::InvalidPackage,
        )),
    }
}

fn config_value_json(value: &plugins::ConfigValue) -> Value {
    match value {
        plugins::ConfigValue::String(text) => Value::String(text.clone()),
        plugins::ConfigValue::Boolean(value) => Value::Bool(*value),
        plugins::ConfigValue::Integer(value) => Value::Number((*value).into()),
    }
}

fn now_ms() -> u64 {
    let millis = chrono::Utc::now().timestamp_millis();
    u64::try_from(millis).unwrap_or(0)
}

#[derive(Clone, Copy)]
enum LegacyScan {
    Nodes,
    Tools,
    Extensions,
}

async fn collect_legacy(
    workspace: &Workspace,
    installed: Option<&Map<String, Value>>,
    directory: &str,
    scan: LegacyScan,
    entries: &mut Vec<LegacyPluginEntry>,
) -> Result<(), AppError> {
    let Ok(path) = WorkspacePath::parse(directory) else {
        return Ok(());
    };
    let listing = match workspace.list(&path).await {
        Ok(listing) => listing,
        Err(WorkspaceError::NotFound) => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    for entry in listing {
        if entry.entry_type() != workspace::EntryType::File {
            continue;
        }
        let Some(file_name) = entry.path().as_str().rsplit('/').next() else {
            continue;
        };
        let Some((name, plugin_type, prefix)) = legacy_name(file_name, scan) else {
            continue;
        };
        let marker = format!("{directory}/{name}.disabled");
        let enabled = match WorkspacePath::parse(&marker) {
            Ok(marker) => match workspace.stat(&marker).await {
                Ok(Some(_)) => false,
                Ok(None) | Err(_) => true,
            },
            Err(_) => true,
        };
        let installed_at_ms = match installed
            .and_then(|values| values.get(&format!("{prefix}:{name}")))
            .and_then(Value::as_u64)
        {
            Some(value) => Some(value),
            None => match workspace.stat(entry.path()).await {
                Ok(Some(info)) => info
                    .modified()
                    .duration_since(UNIX_EPOCH)
                    .ok()
                    .map(|duration| u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)),
                Ok(None) | Err(_) => None,
            },
        };
        entries.push(LegacyPluginEntry::new(
            name.to_owned(),
            plugin_type,
            enabled,
            installed_at_ms,
        ));
    }
    Ok(())
}

fn legacy_name(
    file_name: &str,
    scan: LegacyScan,
) -> Option<(&str, LegacyPluginType, &'static str)> {
    match scan {
        LegacyScan::Nodes => file_name
            .strip_suffix(".umd.js")
            .map(|name| (name, LegacyPluginType::Node, "node")),
        LegacyScan::Tools => file_name
            .strip_suffix(".tool.js")
            .map(|name| (name, LegacyPluginType::Tool, "tool")),
        LegacyScan::Extensions => {
            if let Some(name) = file_name.strip_suffix(".ext.js") {
                return Some((name, LegacyPluginType::Extension, "ext"));
            }
            file_name
                .strip_prefix("ext-")
                .and_then(|rest| rest.strip_suffix(".umd.js"))
                .map(|name| (name, LegacyPluginType::Extension, "ext"))
        }
    }
}

fn legacy_type_rank(plugin_type: LegacyPluginType) -> u8 {
    match plugin_type {
        LegacyPluginType::Node => 0,
        LegacyPluginType::Tool => 1,
        LegacyPluginType::Extension => 2,
    }
}

impl AppHandle {
    pub fn plugin_capability_error(&self) -> Option<AppError> {
        self.0.plugins.capability_error_for_ui()
    }

    pub fn plugin_inventory(&self) -> Result<PluginInventory, AppError> {
        self.0.plugins.inventory()
    }

    pub async fn inspect_plugin_package(
        &self,
        path: PathBuf,
        locale: String,
        cancel: CancellationToken,
    ) -> Result<PluginInspection, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            handle
                .0
                .plugins
                .inspect_package(&handle, path, locale, cancel)
                .await
        })
        .await
    }

    pub async fn confirm_plugin_install(
        &self,
        request: PluginInstallRequest,
        cancel: CancellationToken,
    ) -> Result<InstalledPlugin, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            handle
                .0
                .plugins
                .confirm_install(&handle, &request, cancel)
                .await
        })
        .await
    }

    pub async fn set_plugin_enabled(
        &self,
        request: PluginEnableRequest,
    ) -> Result<InstalledPlugin, AppError> {
        let handle = self.clone();
        self.on_runtime(async move { handle.0.plugins.set_enabled(&handle, &request).await })
            .await
    }

    pub async fn revoke_plugin_grants(
        &self,
        request: PluginRevokeRequest,
    ) -> Result<InstalledPlugin, AppError> {
        let handle = self.clone();
        self.on_runtime(async move { handle.0.plugins.revoke(&handle, &request).await })
            .await
    }

    pub async fn uninstall_plugin(
        &self,
        request: PluginUninstallRequest,
    ) -> Result<PluginUninstallReport, AppError> {
        let handle = self.clone();
        self.on_runtime(async move { handle.0.plugins.uninstall(&handle, &request).await })
            .await
    }

    pub async fn plugin_deletion_target(
        &self,
        plugin: &plugins::PluginId,
    ) -> Result<PluginDeletionTarget, AppError> {
        let handle = self.clone();
        let plugin = plugin.clone();
        self.on_runtime(async move { handle.0.plugins.deletion_target(&handle, &plugin).await })
            .await
    }

    pub async fn delete_plugin_data(
        &self,
        approval: PluginDeletionApproval,
    ) -> Result<(), AppError> {
        let handle = self.clone();
        self.on_runtime(async move { handle.0.plugins.delete_data(&handle, approval).await })
            .await
    }

    pub async fn legacy_plugin_inventory(&self) -> Result<Vec<LegacyPluginEntry>, AppError> {
        let handle = self.clone();
        self.on_runtime(async move { handle.0.plugins.legacy_inventory(&handle).await })
            .await
    }

    pub async fn plugin_settings_view(
        &self,
        query: PluginSettingsQuery,
        cancel: CancellationToken,
    ) -> Result<PluginSettingsView, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            handle
                .0
                .plugins
                .settings_view(&handle, &query, cancel)
                .await
        })
        .await
    }

    pub async fn plugin_settings_event(
        &self,
        event: PluginSettingsEvent,
        cancel: CancellationToken,
    ) -> Result<PluginSettingsView, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            handle
                .0
                .plugins
                .settings_event(&handle, &event, cancel)
                .await
        })
        .await
    }

    pub fn plugin_node_actions(
        &self,
        node: &SymbolId,
        locale: &str,
    ) -> Result<Vec<PluginNodeAction>, AppError> {
        self.0.plugins.node_actions(self, node, locale)
    }

    #[cfg(feature = "test-support")]
    #[doc(hidden)]
    pub fn test_reserve_running_action(
        &self,
        plugin: &plugins::PluginId,
        generation: PluginGeneration,
        canvas: &WorkspacePath,
        symbol: &SymbolId,
    ) -> Result<(), AppError> {
        let runtime_generation = {
            let state = self.0.plugins.state();
            let record = state.plugins.get(plugin).ok_or_else(stale_error)?;
            if !record.enabled || record.generation != generation {
                return Err(plugins::PluginError::new(plugins::PluginErrorCode::StaleHandle).into());
            }
            record
                .handle
                .as_ref()
                .ok_or_else(stale_error)
                .map(plugins::PluginHandle::generation)?
        };
        let (_reservation, changed) = self
            .0
            .plugins
            .reserve_running_action(plugin, runtime_generation, canvas, symbol, false)
            .map_err(AppError::from)?;
        if changed {
            emit_plugin_activity_changed(self, plugin.clone());
        }
        Ok(())
    }

    #[cfg(feature = "test-support")]
    #[doc(hidden)]
    pub fn test_release_running_action(
        &self,
        plugin: &plugins::PluginId,
        canvas: &WorkspacePath,
        symbol: &SymbolId,
    ) -> Result<(), AppError> {
        let reservation = {
            let state = self.0.plugins.state();
            state
                .running_actions
                .iter()
                .find(|(_, action)| {
                    &action.plugin == plugin && &action.canvas == canvas && &action.symbol == symbol
                })
                .map(|(reservation, _)| reservation.clone())
        };
        if let Some(reservation) = reservation {
            self.0.plugins.release_running_action(&reservation);
        }
        Ok(())
    }

    pub fn plugin_node_statuses(
        &self,
        canvas: &WorkspacePath,
        locale: &str,
    ) -> Vec<PluginNodeStatus> {
        self.0.plugins.node_statuses(self, canvas, locale)
    }

    pub fn invoke_plugin_node_action(
        &self,
        request: PluginNodeActionRequest,
        cancel: CancellationToken,
    ) -> Result<TaskHandle<()>, AppError> {
        let lease_cell = Arc::new(StateMutex::new(None));
        let cancel_handle = self.clone();
        let cancel_cell = Arc::clone(&lease_cell);
        let cancel_token = cancel.clone();
        let handle = self
            .0
            .plugins
            .invoke_action(self, request, cancel, lease_cell)?;
        Ok(TaskHandle {
            cancel: Some(Arc::new(move || {
                if let Some(lease) = cancel_cell
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .clone()
                    && let Err(error) = cancel_handle.cancel_plugin_node_action(&lease)
                {
                    logging::warn!(
                        error.code = %error.code(),
                        "app.plugin_node_action_cancel_failed"
                    );
                }
                cancel_token.cancel();
            })),
            ..handle
        })
    }

    pub fn cancel_plugin_node_action(&self, lease: &PluginNodeLease) -> Result<(), AppError> {
        self.0.plugins.cancel_action(self, lease)
    }

    pub fn cancel_plugin_node_status(&self, lease: &PluginNodeLease) -> Result<(), AppError> {
        self.0.plugins.cancel_action(self, lease)
    }

    pub fn pending_plugin_capture_confirmations(
        &self,
        canvas: &WorkspacePath,
    ) -> Vec<PluginCaptureConfirmation> {
        self.0.plugins.pending_capture_confirmations(canvas)
    }

    pub async fn confirm_plugin_capture(
        &self,
        confirmation_id: &str,
        cancel: CancellationToken,
    ) -> Result<TransactionReceipt, AppError> {
        let app = self.clone();
        let confirmation_id = confirmation_id.to_owned();
        self.on_runtime(async move {
            app.0
                .plugins
                .confirm_capture(&app, &confirmation_id, cancel)
                .await
        })
        .await
    }

    pub fn dismiss_plugin_capture(&self, confirmation_id: &str) -> Result<(), AppError> {
        self.0.plugins.dismiss_capture(self, confirmation_id)
    }
}

fn slot_role_name(role: project_model::InputRole) -> &'static str {
    match role {
        project_model::InputRole::FirstFrame => "first-frame",
        project_model::InputRole::LastFrame => "last-frame",
        project_model::InputRole::StyleReference => "style-reference",
        project_model::InputRole::ReferenceImage => "reference",
        project_model::InputRole::ReferenceVideo => "reference-video",
        project_model::InputRole::AudioReference => "reference-audio",
        project_model::InputRole::VoiceReference => "voice-reference",
        project_model::InputRole::BackgroundAudio => "background-audio",
        project_model::InputRole::LipSyncAudio => "lip-sync-audio",
        _ => "reference",
    }
}

fn clear_waiting_on_browser_close(
    shared: Option<Arc<Shared>>,
    plugin: &plugins::PluginId,
    runtime_generation: plugins::PluginGeneration,
) {
    let Some(shared) = shared else {
        return;
    };
    let app = AppHandle(shared);
    app.0
        .plugins
        .clear_waiting_actions(&app, plugin, runtime_generation, None, true);
}

fn build_origin_policy(
    grants: &plugins::PermissionGrants,
) -> Result<connectors::ManagedBrowserOriginPolicy, plugins::PluginError> {
    connectors::ManagedBrowserOriginPolicy::new(
        grants.browser_control_origins().iter().cloned(),
        grants.browser_external_origins().iter().cloned(),
        grants.browser_signin_origins().iter().cloned(),
    )
    .map_err(|_| plugins::PluginError::new(plugins::PluginErrorCode::PermissionDenied))
}

fn discard_staged_capture(path: &std::path::Path) {
    if std::fs::remove_file(path).is_err() {
        logging::debug!("app.failed_to_remove_an_adopted_browser_capture");
    }
}

fn discard_staged_captures(paths: &[PathBuf]) {
    for path in paths {
        discard_staged_capture(path);
    }
}

struct PendingUploads {
    paths: Vec<PathBuf>,
    committed: bool,
}

impl Drop for PendingUploads {
    fn drop(&mut self) {
        if !self.committed {
            discard_staged_captures(&self.paths);
        }
    }
}

fn write_private_snapshot(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write as _;
    #[cfg(unix)]
    let mut file = {
        use std::os::unix::fs::OpenOptionsExt as _;
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)?
    };
    #[cfg(not(unix))]
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    if let Err(error) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        drop(file);
        if std::fs::remove_file(path).is_err() {
            logging::debug!("app.failed_to_remove_a_partially_written_upload_snapshot");
        }
        return Err(error);
    }
    Ok(())
}

fn map_connector_error(error: connectors::ConnectorError) -> plugins::PluginError {
    let code = match error.kind() {
        connectors::ConnectorErrorCode::PermissionDenied => {
            plugins::PluginErrorCode::PermissionDenied
        }
        connectors::ConnectorErrorCode::Cancelled => plugins::PluginErrorCode::Cancelled,
        connectors::ConnectorErrorCode::Timeout => plugins::PluginErrorCode::Timeout,
        connectors::ConnectorErrorCode::TooLarge => plugins::PluginErrorCode::ResourceLimit,
        connectors::ConnectorErrorCode::BrowserTabUnavailable
        | connectors::ConnectorErrorCode::BrowserInputStale
        | connectors::ConnectorErrorCode::BrowserReferenceStale => {
            plugins::PluginErrorCode::StaleHandle
        }
        _ => plugins::PluginErrorCode::CapabilityUnavailable,
    };
    plugins::PluginError::new(code)
}

fn media_type_from_mime(mime: &str) -> Option<plugins::PluginMediaType> {
    if mime.starts_with("image/") {
        return Some(plugins::PluginMediaType::Image);
    }
    if mime.starts_with("video/") {
        return Some(plugins::PluginMediaType::Video);
    }
    if mime.starts_with("audio/") {
        return Some(plugins::PluginMediaType::Audio);
    }
    None
}

fn plugin_capture_media_type(media_type: plugins::PluginMediaType) -> PluginNodeMediaType {
    match media_type {
        plugins::PluginMediaType::Image => PluginNodeMediaType::Image,
        plugins::PluginMediaType::Video => PluginNodeMediaType::Video,
        plugins::PluginMediaType::Audio => PluginNodeMediaType::Audio,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    fn manifest() -> plugins::PluginManifest {
        let mut fields = BTreeMap::new();
        fields.insert(
            "compact".to_owned(),
            plugins::ConfigField::new(plugins::ConfigFieldType::Boolean)
                .with_default(plugins::ConfigValue::Boolean(true)),
        );
        plugins::PluginManifest::builder(
            1,
            plugins::PluginId::parse("example.preferences").expect("id"),
            "Example Preferences",
            semver::Version::parse("1.0.0").expect("version"),
            plugins::PluginWorld::Interactive,
            semver::Version::parse("1.0.0").expect("wit version"),
        )
        .with_config_fields(fields)
        .build()
    }

    #[test]
    fn config_merge_preserves_unknown_keys_and_rejects_undeclared_fields() {
        let manifest = manifest();
        let merged = merge_config_json(
            &manifest,
            Some(r#"{"compact":true,"future":"x"}"#),
            r#"{"compact":false}"#,
        )
        .expect("merge");
        assert_eq!(merged, r#"{"compact":false,"future":"x"}"#);
        let rejected = merge_config_json(&manifest, Some(r#"{"compact":true}"#), r#"{"nope":1}"#)
            .expect_err("undeclared");
        assert_eq!(rejected.code(), plugins::PluginErrorCode::InvalidPackage);
    }

    #[test]
    fn pending_uploads_delete_files_only_until_committed() {
        let directory = tempfile::tempdir().expect("tempdir");
        let discarded = directory.path().join("discarded.bin");
        let kept = directory.path().join("kept.bin");
        std::fs::write(&discarded, b"discard").expect("discarded");
        std::fs::write(&kept, b"keep").expect("kept");
        {
            let _uploads = PendingUploads {
                paths: vec![discarded.clone()],
                committed: false,
            };
        }
        assert!(!discarded.exists());
        {
            let mut uploads = PendingUploads {
                paths: vec![kept.clone()],
                committed: false,
            };
            uploads.committed = true;
        }
        assert!(kept.exists());
    }

    #[cfg(unix)]
    #[test]
    fn private_snapshots_are_owner_only_and_not_overwritten() {
        use std::os::unix::fs::PermissionsExt as _;

        let directory = tempfile::tempdir().expect("tempdir");
        let path = directory.path().join("snapshot.bin");
        write_private_snapshot(&path, b"first").expect("snapshot");
        let mode = std::fs::metadata(&path)
            .expect("metadata")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
        assert!(write_private_snapshot(&path, b"second").is_err());
        assert_eq!(std::fs::read(&path).expect("read"), b"first");
    }

    #[test]
    fn registry_round_trip_preserves_unknown_fields() {
        let bytes = br#"{
            "schema_version": 1,
            "future_root": {"enabled": true},
            "plugins": [
                {
                    "id": "example.preferences",
                    "active_digest": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
                    "version": "1.0.0",
                    "enabled": true,
                    "approved_permissions": {"node_read": true},
                    "installed_at_ms": 1760000000000,
                    "config_bound": false,
                    "future_entry": "kept"
                }
            ]
        }"#;
        let document: RegistryDocument = serde_json::from_slice(bytes).expect("registry");
        let entry = &document.plugins[0];
        assert_eq!(
            entry.extra.get("future_entry"),
            Some(&Value::String("kept".to_owned()))
        );
        assert!(!entry.config_bound);
        assert!(entry.grants().node_read());
        let written = document.to_bytes().expect("bytes");
        let again: RegistryDocument = serde_json::from_slice(&written).expect("again");
        assert!(again.extra.contains_key("future_root"));
        assert_eq!(
            again.plugins[0].extra.get("future_entry"),
            Some(&Value::String("kept".to_owned()))
        );
    }

    #[test]
    fn running_action_admission_enforces_node_and_plugin_mutual_exclusion() {
        let coordinator = PluginCoordinator::new();
        let canvas = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas");
        let node_a = SymbolId::parse("node_a").expect("node");
        let node_b = SymbolId::parse("node_b").expect("node");
        let plugin_a = plugins::PluginId::parse("example.actions-a").expect("plugin");
        let plugin_b = plugins::PluginId::parse("example.actions-b").expect("plugin");
        let generation = plugins::PluginGeneration::new(1);
        let (reservation, changed) = coordinator
            .reserve_running_action(&plugin_a, generation, &canvas, &node_a, false)
            .expect("first admission");
        assert!(changed);
        let same_node = coordinator
            .reserve_running_action(&plugin_b, generation, &canvas, &node_a, false)
            .expect_err("same node is busy across plugins");
        assert_eq!(same_node.code(), plugins::PluginErrorCode::NodeBusy);
        let same_plugin = coordinator
            .reserve_running_action(&plugin_a, generation, &canvas, &node_b, false)
            .expect_err("plugin runs one node action at a time");
        assert_eq!(same_plugin.code(), plugins::PluginErrorCode::PluginBusy);
        let generating = coordinator
            .reserve_running_action(&plugin_b, generation, &canvas, &node_b, true)
            .expect_err("generating node is busy");
        assert_eq!(generating.code(), plugins::PluginErrorCode::NodeBusy);
        drop(RunningActionGuard {
            coordinator: &coordinator,
            reservation,
        });
        let (other_node_reservation, _) = coordinator
            .reserve_running_action(&plugin_b, generation, &canvas, &node_a, false)
            .expect("node released after guard drop");
        drop(RunningActionGuard {
            coordinator: &coordinator,
            reservation: other_node_reservation,
        });
    }

    #[test]
    fn running_action_guard_releases_on_unwind() {
        let coordinator = std::sync::Arc::new(PluginCoordinator::new());
        let canvas = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas");
        let symbol = SymbolId::parse("node_a").expect("node");
        let plugin = plugins::PluginId::parse("example.actions").expect("plugin");
        let generation = plugins::PluginGeneration::new(1);
        let (reservation, _) = coordinator
            .reserve_running_action(&plugin, generation, &canvas, &symbol, false)
            .expect("admission");
        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = RunningActionGuard {
                coordinator: coordinator.as_ref(),
                reservation,
            };
            panic!("simulated failure");
        }));
        assert!(unwound.is_err());
        assert!(
            coordinator
                .reserve_running_action(&plugin, generation, &canvas, &symbol, false)
                .is_ok()
        );
    }

    #[tokio::test]
    async fn running_action_guard_releases_on_timeout() {
        let coordinator = PluginCoordinator::new();
        let canvas = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas");
        let symbol = SymbolId::parse("node_a").expect("node");
        let plugin = plugins::PluginId::parse("example.actions").expect("plugin");
        let generation = plugins::PluginGeneration::new(1);
        let (reservation, _) = coordinator
            .reserve_running_action(&plugin, generation, &canvas, &symbol, false)
            .expect("admission");
        let timed_out = tokio::time::timeout(std::time::Duration::from_millis(5), async {
            let _guard = RunningActionGuard {
                coordinator: &coordinator,
                reservation,
            };
            std::future::pending::<()>().await;
        })
        .await;
        assert!(timed_out.is_err());
        assert!(
            coordinator
                .reserve_running_action(&plugin, generation, &canvas, &symbol, false)
                .is_ok()
        );
    }

    #[test]
    fn concurrent_running_action_admission_accepts_exactly_one() {
        let coordinator = std::sync::Arc::new(PluginCoordinator::new());
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(8));
        let canvas = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas");
        let symbol = SymbolId::parse("node_a").expect("node");
        let generation = plugins::PluginGeneration::new(1);
        let handles: Vec<_> = (0..8)
            .map(|index| {
                let coordinator = std::sync::Arc::clone(&coordinator);
                let barrier = std::sync::Arc::clone(&barrier);
                let canvas = canvas.clone();
                let symbol = symbol.clone();
                std::thread::spawn(move || {
                    let plugin =
                        plugins::PluginId::parse(&format!("example.actions-{index}")).expect("id");
                    barrier.wait();
                    coordinator
                        .reserve_running_action(&plugin, generation, &canvas, &symbol, false)
                        .map(|(reservation, _)| (plugin, reservation))
                })
            })
            .collect();
        let results: Vec<_> = handles
            .into_iter()
            .map(|handle| handle.join().expect("thread"))
            .collect();
        assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
        assert!(results.iter().filter_map(|result| result.as_ref().err()).all(
            |error| error.code() == plugins::PluginErrorCode::NodeBusy
        ));
        for result in &results {
            if let Ok((_, reservation)) = result {
                coordinator.release_running_action(reservation);
            }
        }
        let plugin = plugins::PluginId::parse("example.same-plugin").expect("id");
        let node_a = SymbolId::parse("node_a").expect("node");
        let node_b = SymbolId::parse("node_b").expect("node");
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
        let handles: Vec<_> = [node_a, node_b]
            .into_iter()
            .map(|symbol| {
                let coordinator = std::sync::Arc::clone(&coordinator);
                let barrier = std::sync::Arc::clone(&barrier);
                let canvas = canvas.clone();
                let plugin = plugin.clone();
                std::thread::spawn(move || {
                    barrier.wait();
                    coordinator
                        .reserve_running_action(&plugin, generation, &canvas, &symbol, false)
                        .map(|(reservation, _)| (symbol, reservation))
                })
            })
            .collect();
        let results: Vec<_> = handles
            .into_iter()
            .map(|handle| handle.join().expect("thread"))
            .collect();
        assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
        assert!(
            results
                .iter()
                .filter_map(|result| result.as_ref().err())
                .all(|error| error.code() == plugins::PluginErrorCode::PluginBusy)
        );
    }

    #[test]
    fn registry_round_trip_preserves_1_3_grants() {
        let permissions = RegistryPermissions::from_grants(
            &plugins::PermissionGrants::default()
                .with_node_write(true)
                .with_storage(true)
                .with_assistant_prompt(true)
                .with_assistant_prompt_replace(true)
                .with_assistant_input(true)
                .with_assistant_observe(true)
                .with_assistant_tools(true)
                .with_assistant_commands(true),
        );
        let written = serde_json::to_vec(&permissions).expect("serialize");
        let read: RegistryPermissions = serde_json::from_slice(&written).expect("deserialize");
        let grants = read.to_grants();
        assert!(grants.node_write());
        assert!(grants.storage());
        assert!(grants.assistant_prompt());
        assert!(grants.assistant_prompt_replace());
        assert!(grants.assistant_input());
        assert!(grants.assistant_observe());
        assert!(grants.assistant_tools());
        assert!(grants.assistant_commands());

        let legacy: RegistryPermissions =
            serde_json::from_slice(br#"{"node_read":true}"#).expect("legacy");
        let legacy_grants = legacy.to_grants();
        assert!(!legacy_grants.node_write());
        assert!(!legacy_grants.storage());
        assert!(!legacy_grants.assistant_prompt());
        assert!(!legacy_grants.assistant_prompt_replace());
        assert!(!legacy_grants.assistant_input());
        assert!(!legacy_grants.assistant_observe());
        assert!(!legacy_grants.assistant_tools());
        assert!(!legacy_grants.assistant_commands());
    }
}

#[cfg(all(test, feature = "test-support"))]
mod prompt_tests {
    use std::time::{Duration, Instant};

    use super::*;
    use crate::test_support::TestAppHarness;
    use crate::{NewSemanticProject, ProjectTransaction};

    const NODE_PATH_TEXT: &str = "canvases/main/nodes/shot.xml";
    const OTHER_PATH_TEXT: &str = "canvases/main/nodes/other.xml";
    const CANVAS_PATH_TEXT: &str = "canvases/main/canvas.json";
    const NODE_ID: &str = "shot";

    fn path(text: &str) -> WorkspacePath {
        WorkspacePath::parse(text).expect("path")
    }

    fn node_source(prompt: &str) -> String {
        format!(
            "<image-gen id=\"shot\" name=\"Shot\">\n  <params provider=\"studio\" model=\"image-preview\" />\n  <prompt>{prompt}</prompt>\n</image-gen>\n"
        )
    }

    fn other_node_source() -> &'static str {
        "<image-gen id=\"other\" name=\"Other\">\n  <params provider=\"studio\" model=\"image-preview\" />\n  <prompt>other prompt</prompt>\n</image-gen>\n"
    }

    async fn setup(harness: &TestAppHarness, temp: &tempfile::TempDir) -> AppHandle {
        let handle = harness.handle();
        let directory = temp.path().join("prompt-project");
        std::fs::create_dir_all(&directory).expect("project directory");
        handle
            .create_semantic_project(NewSemanticProject::new(directory, "Prompt Project"))
            .await
            .expect("create project");
        handle
            .write_project_file(&path(NODE_PATH_TEXT), &node_source("paint a doorway"), None)
            .await
            .expect("write node");
        handle
            .write_project_file(&path(OTHER_PATH_TEXT), other_node_source(), None)
            .await
            .expect("write other node");
        handle
            .refresh_semantic_snapshot()
            .await
            .expect("refresh snapshot");
        handle
    }

    fn v1_3_manifest(id: &str, node_read: bool, node_write: bool) -> String {
        let mut permissions = String::new();
        if node_read {
            permissions.push_str("node_read = true\n");
        }
        permissions.push_str("node_status = true\n");
        if node_write {
            permissions.push_str("node_write = true\n");
        }
        format!(
            "schema_version = 1\nid = \"{id}\"\nname = \"Example Enhance\"\nversion = \"1.3.0\"\nworld = \"interactive-plugin\"\nwit_version = \"1.3.0\"\n\n[permissions]\n{permissions}\n[contributions]\n[[contributions.node_actions]]\nid = \"enhance-image\"\nlabel_key = \"actions.enhance\"\nnode_types = [\"image\"]\n"
        )
    }

    async fn install_v1_3(
        harness: &TestAppHarness,
        id: &str,
        node_read: bool,
        node_write: bool,
    ) -> plugins::PluginId {
        let manifest = v1_3_manifest(id, node_read, node_write);
        let bytes = plugins::test_support::package(
            &manifest,
            &plugins::test_support::interactive_v1_3_minimal(),
            &[("en", plugins::test_support::INTERACTIVE_V1_3_LOCALE_EN)],
        );
        let installed = harness
            .install_plugin_package(bytes)
            .await
            .expect("install 1.3 plugin");
        installed.plugin().clone()
    }

    async fn install_v1_0(harness: &TestAppHarness) -> plugins::PluginId {
        let bytes = plugins::test_support::package(
            plugins::test_support::NODE_ACTION_MANIFEST,
            &plugins::test_support::interactive_minimal(),
            &[("en", plugins::test_support::NODE_ACTION_LOCALE_EN)],
        );
        let installed = harness
            .install_plugin_package(bytes)
            .await
            .expect("install 1.0 plugin");
        installed.plugin().clone()
    }

    struct PromptCall {
        call: plugins::CallContext,
        lease: PluginNodeLease,
        cancel: CancellationToken,
        binding: plugins::NodeBinding,
    }

    async fn prompt_call(
        handle: &AppHandle,
        plugin: &plugins::PluginId,
        canvas_text: &str,
        node_id: &str,
        action: &str,
    ) -> PromptCall {
        let canvas = path(canvas_text);
        let symbol = SymbolId::parse(node_id).expect("symbol");
        let epoch = handle.project_epoch().expect("epoch");
        let project_id = {
            let state = handle.state();
            state.project().expect("project").id
        };
        let scope = handle.capture_semantic_scope().expect("scope");
        let key = node_key_for_canvas(&canvas, &symbol);
        let row = scope
            .snapshot()
            .core()
            .row_in_scope(key.scope(), key.id().as_str())
            .expect("row");
        let media = row_media_type(row)
            .and_then(plugin_media_type)
            .expect("media");
        let node_revision = row.revision().to_owned();
        let view = handle
            .open_semantic_canvas(&canvas)
            .await
            .expect("canvas view");
        let (plugin_handle, runtime_generation, app_generation, digest) = {
            let state = handle.0.plugins.state();
            let record = state.plugins.get(plugin).expect("plugin record");
            let plugin_handle = record.handle.clone().expect("plugin handle");
            let runtime_generation = plugin_handle.generation();
            let binding = record.binding.clone().expect("activation binding");
            (
                plugin_handle,
                runtime_generation,
                record.generation,
                binding.digest.clone(),
            )
        };
        let project_scope = plugins::ProjectScope::new(
            project_id,
            epoch.session(),
            scope.read_token().snapshot_version(),
        );
        let binding = plugins::NodeBinding::new(
            project_scope,
            canvas.as_str(),
            revision_hash(view.revision()),
            view.snapshot_version(),
            symbol.as_str(),
            node_revision,
            media,
        )
        .with_action(action);
        let cancel = CancellationToken::new();
        let call = plugins::CallContext::new(
            plugin.clone(),
            digest,
            runtime_generation,
            plugins::CallPurpose::NodeAction,
            Instant::now() + Duration::from_secs(60),
            cancel.clone(),
        );
        let lease = PluginNodeLease::new(format!("test-lease-{}", uuid::Uuid::new_v4()));
        handle.0.plugins.state_mut().actions.insert(
            lease.clone(),
            NodeActionEntry {
                lease: plugins::NodeLease::new(lease.as_str()),
                node: binding.clone(),
                plugin: plugin.clone(),
                app_generation,
                runtime_generation,
                project: epoch,
                project_id,
                canvas,
                symbol,
                cancel: cancel.clone(),
                handle: plugin_handle,
            },
        );
        PromptCall {
            call,
            lease,
            cancel,
            binding,
        }
    }

    async fn file_text(handle: &AppHandle, path_text: &str) -> String {
        let bytes = handle
            .read_project_file(&path(path_text))
            .await
            .expect("read file");
        String::from_utf8(bytes).expect("utf8")
    }

    async fn replace_file(handle: &AppHandle, path_text: &str, text: &str) {
        let path = path(path_text);
        let revision = handle
            .semantic_source_revision(&path)
            .expect("source revision")
            .expect("tracked revision");
        let epoch = handle.project_epoch().expect("epoch");
        handle
            .commit_project_edit(
                ProjectTransaction::new(epoch).with_patch(ProjectPatch::write(
                    path,
                    text.as_bytes().to_vec(),
                    Some(revision),
                )),
                CancellationToken::new(),
            )
            .await
            .expect("replace file");
    }

    fn revision(handle: &AppHandle, path_text: &str) -> FileRevision {
        handle
            .semantic_source_revision(&path(path_text))
            .expect("source revision")
            .expect("tracked revision")
    }

    #[tokio::test]
    async fn read_prompt_source_works_when_the_node_has_compile_errors() {
        let harness = TestAppHarness::start().await.expect("harness");
        let temp = tempfile::tempdir().expect("temp");
        let handle = setup(&harness, &temp).await;
        let source = node_source("paint @{missing}");
        replace_file(&handle, NODE_PATH_TEXT, &source).await;
        let plugin = install_v1_3(&harness, "example.enhance", true, true).await;
        let context = prompt_call(&handle, &plugin, CANVAS_PATH_TEXT, NODE_ID, "enhance-image").await;
        let input_error = handle
            .0
            .plugins
            .read_node_input(&handle, &context.call, &context.binding)
            .await
            .expect_err("compiled read-input refuses a node with compile errors");
        assert_eq!(input_error.code(), plugins::PluginErrorCode::StaleHandle);
        let prompt = handle
            .0
            .plugins
            .read_node_prompt_source(&handle, &context.call, &context.binding)
            .await
            .expect("source prompt read");
        assert_eq!(prompt.text(), "paint @{missing}");
        assert_eq!(prompt.revision(), revision(&handle, NODE_PATH_TEXT).as_str());
        harness.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn write_prompt_commits_once_with_cas_escaping_and_one_undo_step() {
        let harness = TestAppHarness::start().await.expect("harness");
        let temp = tempfile::tempdir().expect("temp");
        let handle = setup(&harness, &temp).await;
        let plugin = install_v1_3(&harness, "example.enhance", true, true).await;
        let context = prompt_call(&handle, &plugin, CANVAS_PATH_TEXT, NODE_ID, "enhance-image").await;
        let original = file_text(&handle, NODE_PATH_TEXT).await;
        let original_revision = revision(&handle, NODE_PATH_TEXT);
        let source = handle
            .0
            .plugins
            .read_node_prompt_source(&handle, &context.call, &context.binding)
            .await
            .expect("source");
        assert_eq!(source.text(), "paint a doorway");
        assert_eq!(source.revision(), original_revision.as_str());

        let conflict = handle
            .0
            .plugins
            .write_node_prompt(
                &handle,
                &context.call,
                &context.binding,
                "stale-revision",
                "new prompt",
            )
            .await
            .expect_err("stale revision conflicts");
        assert_eq!(conflict.code(), plugins::PluginErrorCode::NodeConflict);
        assert_eq!(file_text(&handle, NODE_PATH_TEXT).await, original);

        let new_prompt = "paint @{other} & <more>";
        let updated_revision = handle
            .0
            .plugins
            .write_node_prompt(
                &handle,
                &context.call,
                &context.binding,
                original_revision.as_str(),
                new_prompt,
            )
            .await
            .expect("write prompt");
        assert_eq!(
            updated_revision,
            revision(&handle, NODE_PATH_TEXT).as_str()
        );
        assert_ne!(updated_revision, original_revision.as_str());
        let updated = file_text(&handle, NODE_PATH_TEXT).await;
        assert!(updated.contains("<prompt>paint @{other} &amp; &lt;more&gt;</prompt>"));
        assert_eq!(
            updated.replace(
                "<prompt>paint @{other} &amp; &lt;more&gt;</prompt>",
                "<prompt>paint a doorway</prompt>"
            ),
            original
        );

        handle
            .undo_project()
            .await
            .expect("undo")
            .expect("undo step");
        assert_eq!(file_text(&handle, NODE_PATH_TEXT).await, original);

        let changed_source = node_source("user edited prompt");
        replace_file(&handle, NODE_PATH_TEXT, &changed_source).await;
        let stale = handle
            .0
            .plugins
            .write_node_prompt(
                &handle,
                &context.call,
                &context.binding,
                original_revision.as_str(),
                "plugin prompt",
            )
            .await
            .expect_err("changed source conflicts");
        assert_eq!(stale.code(), plugins::PluginErrorCode::NodeConflict);
        assert_eq!(
            file_text(&handle, NODE_PATH_TEXT).await,
            changed_source
        );
        harness.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn write_prompt_reports_busy_expired_and_invalid_inputs_without_writing() {
        let harness = TestAppHarness::start().await.expect("harness");
        let temp = tempfile::tempdir().expect("temp");
        let handle = setup(&harness, &temp).await;
        let plugin = install_v1_3(&harness, "example.enhance", true, true).await;
        let context = prompt_call(&handle, &plugin, CANVAS_PATH_TEXT, NODE_ID, "enhance-image").await;
        let original = file_text(&handle, NODE_PATH_TEXT).await;
        let current_revision = revision(&handle, NODE_PATH_TEXT);

        let key = NodeKey::new(
            SymbolScope::Canvas(SymbolId::parse("main").expect("canvas")),
            SymbolId::parse(NODE_ID).expect("node"),
        );
        let guard = handle
            .0
            .generating_nodes
            .register(std::iter::once(key.clone()));
        assert!(handle.is_node_generating(&key));
        let busy = handle
            .0
            .plugins
            .write_node_prompt(
                &handle,
                &context.call,
                &context.binding,
                current_revision.as_str(),
                "new prompt",
            )
            .await
            .expect_err("generating node is busy");
        assert_eq!(busy.code(), plugins::PluginErrorCode::NodeBusy);
        drop(guard);
        assert!(!handle.is_node_generating(&key));
        assert_eq!(file_text(&handle, NODE_PATH_TEXT).await, original);

        let too_long = "a".repeat(MAX_PROMPT_CHARACTERS + 1);
        let invalid_length = handle
            .0
            .plugins
            .write_node_prompt(
                &handle,
                &context.call,
                &context.binding,
                current_revision.as_str(),
                &too_long,
            )
            .await
            .expect_err("over-length prompt rejected");
        assert_eq!(
            invalid_length.code(),
            plugins::PluginErrorCode::InvalidInput
        );
        assert_eq!(file_text(&handle, NODE_PATH_TEXT).await, original);

        let invalid_prompt = handle
            .0
            .plugins
            .write_node_prompt(
                &handle,
                &context.call,
                &context.binding,
                current_revision.as_str(),
                "bad \u{0} prompt",
            )
            .await
            .expect_err("diagnostic prompt rejected");
        assert_eq!(
            invalid_prompt.code(),
            plugins::PluginErrorCode::InvalidInput
        );
        assert_eq!(file_text(&handle, NODE_PATH_TEXT).await, original);

        context.cancel.cancel();
        let cancelled = handle
            .0
            .plugins
            .write_node_prompt(
                &handle,
                &context.call,
                &context.binding,
                current_revision.as_str(),
                "new prompt",
            )
            .await
            .expect_err("cancelled lease expired");
        assert_eq!(cancelled.code(), plugins::PluginErrorCode::LeaseExpired);
        assert_eq!(file_text(&handle, NODE_PATH_TEXT).await, original);

        let revoked =
            prompt_call(&handle, &plugin, CANVAS_PATH_TEXT, NODE_ID, "enhance-image").await;
        {
            let mut state = handle.0.plugins.state_mut();
            state.actions.remove(&context.lease);
            state.actions.remove(&revoked.lease);
        }
        let expired = handle
            .0
            .plugins
            .write_node_prompt(
                &handle,
                &revoked.call,
                &revoked.binding,
                current_revision.as_str(),
                "new prompt",
            )
            .await
            .expect_err("revoked lease expired");
        assert_eq!(expired.code(), plugins::PluginErrorCode::LeaseExpired);
        assert_eq!(file_text(&handle, NODE_PATH_TEXT).await, original);
        revoked.cancel.cancel();
        harness.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn prompt_permissions_are_enforced_for_read_and_write() {
        let harness = TestAppHarness::start().await.expect("harness");
        let temp = tempfile::tempdir().expect("temp");
        let handle = setup(&harness, &temp).await;
        let read_only = install_v1_3(&harness, "example.readonly", true, false).await;
        let readable = prompt_call(
            &handle,
            &read_only,
            CANVAS_PATH_TEXT,
            NODE_ID,
            "enhance-image",
        )
        .await;
        handle
            .0
            .plugins
            .read_node_prompt_source(&handle, &readable.call, &readable.binding)
            .await
            .expect("node read permission allows source read");
        let denied = handle
            .0
            .plugins
            .write_node_prompt(
                &handle,
                &readable.call,
                &readable.binding,
                revision(&handle, NODE_PATH_TEXT).as_str(),
                "new prompt",
            )
            .await
            .expect_err("missing node_write permission");
        assert_eq!(
            denied.code(),
            plugins::PluginErrorCode::PermissionDenied
        );

        let no_read = install_v1_3(&harness, "example.noread", false, true).await;
        let unreadable = prompt_call(
            &handle,
            &no_read,
            CANVAS_PATH_TEXT,
            NODE_ID,
            "enhance-image",
        )
        .await;
        let read_denied = handle
            .0
            .plugins
            .read_node_prompt_source(&handle, &unreadable.call, &unreadable.binding)
            .await
            .expect_err("missing node_read permission");
        assert_eq!(
            read_denied.code(),
            plugins::PluginErrorCode::PermissionDenied
        );
        harness.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn v1_3_identity_survives_other_edits_and_write_backs_while_v1_0_uses_snapshot() {
        let harness = TestAppHarness::start().await.expect("harness");
        let temp = tempfile::tempdir().expect("temp");
        let handle = setup(&harness, &temp).await;
        let v1_3 = install_v1_3(&harness, "example.enhance", true, true).await;
        let context = prompt_call(
            &handle,
            &v1_3,
            CANVAS_PATH_TEXT,
            NODE_ID,
            "enhance-image",
        )
        .await;
        let before_version = handle
            .capture_semantic_scope()
            .expect("scope")
            .read_token()
            .snapshot_version();
        assert_eq!(
            handle
                .0
                .plugins
                .read_node_input(&handle, &context.call, &context.binding)
                .await
                .expect("read input")
                .prompt(),
            "paint a doorway"
        );
        let changed_other = other_node_source().replace("other prompt", "changed");
        replace_file(&handle, OTHER_PATH_TEXT, &changed_other).await;
        let after_other = handle
            .capture_semantic_scope()
            .expect("scope")
            .read_token()
            .snapshot_version();
        assert_ne!(after_other, before_version);

        handle
            .0
            .plugins
            .set_node_status(&handle, &context.call, &context.binding, "example.running", true)
            .await
            .expect("status after other edit");
        handle
            .0
            .plugins
            .clear_node_status(&handle, &context.call, &context.binding)
            .await
            .expect("clear status after other edit");
        assert_eq!(
            handle
                .0
                .plugins
                .read_node_input(&handle, &context.call, &context.binding)
                .await
                .expect("read input after other edit")
                .prompt(),
            "paint a doorway"
        );
        let source = handle
            .0
            .plugins
            .read_node_prompt_source(&handle, &context.call, &context.binding)
            .await
            .expect("source after other edit");
        assert_eq!(source.text(), "paint a doorway");
        let source_revision = source.revision().to_owned();

        let new_prompt = "paint again & <ok>";
        let new_revision = handle
            .0
            .plugins
            .write_node_prompt(
                &handle,
                &context.call,
                &context.binding,
                &source_revision,
                new_prompt,
            )
            .await
            .expect("write after other edit");
        assert_ne!(new_revision, source_revision);
        let after_write = handle
            .capture_semantic_scope()
            .expect("scope")
            .read_token()
            .snapshot_version();
        assert_ne!(after_write, after_other);

        handle
            .0
            .plugins
            .set_node_status(&handle, &context.call, &context.binding, "example.running", true)
            .await
            .expect("status after write-back");
        handle
            .0
            .plugins
            .clear_node_status(&handle, &context.call, &context.binding)
            .await
            .expect("clear status after write-back");
        assert_eq!(
            handle
                .0
                .plugins
                .read_node_input(&handle, &context.call, &context.binding)
                .await
                .expect("read input after write-back")
                .prompt(),
            new_prompt
        );
        let after_write_source = handle
            .0
            .plugins
            .read_node_prompt_source(&handle, &context.call, &context.binding)
            .await
            .expect("source after write-back");
        assert_eq!(after_write_source.text(), new_prompt);
        assert_eq!(after_write_source.revision(), new_revision.as_str());
        let second_revision = handle
            .0
            .plugins
            .write_node_prompt(
                &handle,
                &context.call,
                &context.binding,
                &new_revision,
                "second write",
            )
            .await
            .expect("second write after write-back");
        assert_ne!(second_revision, new_revision);

        let changed_type = "<video-gen id=\"shot\" name=\"Shot\">\n  <params provider=\"studio\" model=\"video-preview\" />\n  <prompt>paint a doorway</prompt>\n</video-gen>\n";
        replace_file(&handle, NODE_PATH_TEXT, changed_type).await;
        let stale = handle
            .0
            .plugins
            .read_node_prompt_source(&handle, &context.call, &context.binding)
            .await
            .expect_err("media type change is stale");
        assert_eq!(stale.code(), plugins::PluginErrorCode::StaleHandle);

        let node_path = path(NODE_PATH_TEXT);
        let node_revision = revision(&handle, NODE_PATH_TEXT);
        let epoch = handle.project_epoch().expect("epoch");
        handle
            .commit_project_edit(
                ProjectTransaction::new(epoch)
                    .with_patch(ProjectPatch::delete(node_path, node_revision)),
                CancellationToken::new(),
            )
            .await
            .expect("delete node");
        let deleted = handle
            .0
            .plugins
            .write_node_prompt(
                &handle,
                &context.call,
                &context.binding,
                &second_revision,
                "deleted",
            )
            .await
            .expect_err("deleted node is stale");
        assert_eq!(deleted.code(), plugins::PluginErrorCode::StaleHandle);

        let v1_0 = install_v1_0(&harness).await;
        handle
            .write_project_file(&path(NODE_PATH_TEXT), &node_source("paint a doorway"), None)
            .await
            .expect("recreate node");
        handle
            .refresh_semantic_snapshot()
            .await
            .expect("refresh recreated node");
        let legacy = prompt_call(
            &handle,
            &v1_0,
            CANVAS_PATH_TEXT,
            NODE_ID,
            "caption-image",
        )
        .await;
        handle
            .0
            .plugins
            .read_node_input(&handle, &legacy.call, &legacy.binding)
            .await
            .expect("1.0 read input");
        replace_file(&handle, OTHER_PATH_TEXT, other_node_source()).await;
        let legacy_stale = handle
            .0
            .plugins
            .read_node_input(&handle, &legacy.call, &legacy.binding)
            .await
            .expect_err("1.0 snapshot version check");
        assert_eq!(
            legacy_stale.code(),
            plugins::PluginErrorCode::StaleHandle
        );
        harness.shutdown().await.expect("shutdown");
    }
}
