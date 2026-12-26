use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Cursor;
use std::sync::Arc;
use std::time::{Duration, Instant};

use connectors::{FetchOptions, HttpPolicy, HttpRequest, RequestContext, SearchOptions, WebClient};
use futures::future::BoxFuture;
use logging::Secret;
use plugins::{
    LegacyMapping, MediaBinding, MediaLease, MediaLeaseGuard, PluginError, PluginErrorCode,
    PluginId, PluginMediaType, PluginState, PluginWorld, ProviderArtifact, ProviderAuth,
    ProviderBinding, ProviderCancelOutcome, ProviderCatalog, ProviderDispatch,
    ProviderGenerateRequest, ProviderHandle, ProviderPoll, ProviderPriceRequest, ProviderReference,
    ProviderSubmission, ProviderTaskData as PluginTaskData, StagingFile,
};
use providers::{
    GeneratedMedia, MediaCancel, MediaInput, MediaInputSource, MediaPoll, MediaProviderConfig,
    MediaRequest, MediaSource, MediaSubmission, MediaTimeouts, MediaType, ModelParameterSchema,
    ParameterSpec, ParameterValueType, PriceReference, PriceRequest, PromptPolicy,
    PromptSlotSyntax, ProviderBalance, ProviderDescriptor, ProviderError, ProviderModel, ProviderModelType,
    ProviderPrice, ProviderRegistry, ProviderTaskData, RequestBudget, SlotNumbering, VideoMode,
    json_number_from_f64,
};
use semver::Version;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use types::{AppError, CancellationToken, ErrorCode};
use url::Url;
use uuid::Uuid;
use workspace::{Workspace, WorkspaceError, WorkspacePath, WriteMode, WriteOptions};

use crate::adapters::attachment_store::{sha256, sha256_hex};
use crate::plugins_runtime::MediaProviderInstance;
use crate::{AppHandle, MediaProviderSource, PluginGeneration, app_error};

const CONNECTION_KEY_DIRECTORY: &str = "media-connections";
const CONNECTION_KEY_PATH: &str = "media-connections/connection.key";
const LEGACY_CONNECTION_KEY_PATH: &str = "mediaTasks/v2/connection.key";
const PROVIDER_TEMPLATES_DIR: &str = "providerTemplates";

const MAX_CATALOG_JSON_BYTES: usize = 256 * 1024;
const MAX_CATALOG_RULES: usize = 1000;
const MAX_AUTH_PREFIXES: usize = 8;
const MAX_TASK_EXTRA_BYTES: usize = 16 * 1024;
const MAX_INLINE_ARTIFACT_BYTES: u64 = 2 * 1024 * 1024;
const MAX_STAGED_ARTIFACT_BYTES: u64 = 100 * 1024 * 1024;
const MAX_IMAGE_REFERENCE_BYTES: u64 = 30 * 1024 * 1024;
const MAX_REFERENCE_BYTES: u64 = 100 * 1024 * 1024;
const MAX_TOTAL_REFERENCE_BYTES: u64 = 512 * 1024 * 1024;
const MAX_PRICE: f64 = 1_000_000_000.0;
const STAGING_PREFIX: &str = ".openflow/tasks/staging/";
const BIND_TIMEOUT: Duration = Duration::from_secs(15);
const REFERENCE_DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(120);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ResolvedProviderIdentity {
    pub(crate) provider_id: String,
    pub(crate) adapter_identity: String,
    pub(crate) connection_revision: String,
}

pub(crate) struct MediaRegistryService {
    cache: tokio::sync::Mutex<Option<CachedMediaSnapshot>>,
}

impl MediaRegistryService {
    pub(crate) fn new() -> Self {
        Self {
            cache: tokio::sync::Mutex::new(None),
        }
    }

    pub(crate) async fn invalidate(&self) {
        *self.cache.lock().await = None;
    }
}

struct CachedMediaSnapshot {
    settings_revision: workspace::SettingsRevision,
    plugin_generation: PluginGeneration,
    snapshot: Arc<MediaSnapshot>,
}

pub(crate) struct MediaSnapshot {
    pub(crate) registry: Arc<ProviderRegistry>,
    pub(crate) identities: HashMap<String, ResolvedProviderIdentity>,
    pub(crate) failures: HashMap<String, AppError>,
    pub(crate) pending: HashMap<String, PendingWasmProvider>,
    pub(crate) sources: HashMap<String, MediaProviderSource>,
    schema_digests: HashMap<String, HashMap<String, String>>,
}

impl MediaSnapshot {
    pub(crate) fn descriptor(&self, provider_id: &str) -> Option<ProviderDescriptor> {
        if let Some(descriptor) = self
            .registry
            .list_providers()
            .into_iter()
            .find(|descriptor| descriptor.id == provider_id)
        {
            return Some(descriptor);
        }
        self.pending
            .get(provider_id)
            .map(|pending| pending.descriptor.clone())
    }

    pub(crate) fn schema(&self, provider_id: &str, model: &str) -> Option<ModelParameterSchema> {
        if let Some(schema) = self
            .pending
            .get(provider_id)
            .and_then(|pending| pending.schemas.get(model))
        {
            return Some(schema.clone());
        }
        self.registry.model_schema(provider_id, model).ok()
    }

    pub(crate) fn schema_digest(&self, provider_id: &str, model: &str) -> Option<String> {
        self.schema_digests
            .get(provider_id)
            .and_then(|models| models.get(model))
            .cloned()
    }
}

pub(crate) struct PendingWasmProvider {
    pub(crate) descriptor: ProviderDescriptor,
    pub(crate) schemas: HashMap<String, ModelParameterSchema>,
}

static CONNECTION_KEY_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub(crate) async fn load_or_create_connection_key(
    data_workspace: &Workspace,
) -> Result<[u8; 32], AppError> {
    let _guard = CONNECTION_KEY_LOCK.lock().await;
    load_or_create_connection_key_inner(data_workspace).await
}

async fn load_or_create_connection_key_inner(
    data_workspace: &Workspace,
) -> Result<[u8; 32], AppError> {
    let path = WorkspacePath::parse(CONNECTION_KEY_PATH)
        .map_err(|_| AppError::new(ErrorCode::from_static("app.worker_failed")))?;
    match data_workspace.read(&path, &CancellationToken::new()).await {
        Ok(content) => {
            let (bytes, _) = content.into_parts();
            return parse_key_bytes(&bytes);
        }
        Err(WorkspaceError::NotFound) => {}
        Err(error) => return Err(error.into()),
    }
    let legacy_path = WorkspacePath::parse(LEGACY_CONNECTION_KEY_PATH)
        .map_err(|_| AppError::new(ErrorCode::from_static("app.worker_failed")))?;
    match data_workspace
        .read(&legacy_path, &CancellationToken::new())
        .await
    {
        Ok(content) => {
            let (bytes, _) = content.into_parts();
            let key = parse_key_bytes(&bytes)?;
            persist_connection_key(data_workspace, &path, &key).await?;
            return read_connection_key_converged(data_workspace, &path).await;
        }
        Err(WorkspaceError::NotFound) => {}
        Err(error) => return Err(error.into()),
    }
    let mut generated = [0u8; 32];
    generated[..16].copy_from_slice(Uuid::new_v4().as_bytes());
    generated[16..].copy_from_slice(Uuid::new_v4().as_bytes());
    persist_connection_key(data_workspace, &path, &generated).await?;
    read_connection_key_converged(data_workspace, &path).await
}

async fn read_connection_key_converged(
    data_workspace: &Workspace,
    path: &WorkspacePath,
) -> Result<[u8; 32], AppError> {
    let mut last_busy = None;
    for _ in 0..100 {
        match read_connection_key(data_workspace, path).await {
            Ok(key) => return Ok(key),
            Err(error) if error.code().as_str() == "workspace.busy" => {
                last_busy = Some(error);
                tokio::task::yield_now().await;
            }
            Err(error) => return Err(error),
        }
    }
    match last_busy {
        Some(error) => Err(error),
        None => Err(AppError::new(ErrorCode::from_static("app.worker_failed"))),
    }
}

async fn persist_connection_key(
    data_workspace: &Workspace,
    path: &WorkspacePath,
    key: &[u8; 32],
) -> Result<(), AppError> {
    let directory = WorkspacePath::parse(CONNECTION_KEY_DIRECTORY)
        .map_err(|_| AppError::new(ErrorCode::from_static("app.worker_failed")))?;
    match data_workspace.create_directory(&directory).await {
        Ok(()) | Err(WorkspaceError::AlreadyExists) => {}
        Err(error) => return Err(error.into()),
    }
    match data_workspace
        .write_with_options(
            path,
            key,
            WriteMode::CreateNew,
            WriteOptions::default().owner_only(),
        )
        .await
    {
        Ok(_) => Ok(()),
        Err(WorkspaceError::AlreadyExists | WorkspaceError::Conflict) => Ok(()),
        Err(error) => Err(error.into()),
    }
}

async fn read_connection_key(
    data_workspace: &Workspace,
    path: &WorkspacePath,
) -> Result<[u8; 32], AppError> {
    let content = data_workspace.read(path, &CancellationToken::new()).await?;
    let (bytes, _) = content.into_parts();
    parse_key_bytes(&bytes)
}

fn parse_key_bytes(bytes: &[u8]) -> Result<[u8; 32], AppError> {
    if bytes.len() != 32 {
        return Err(AppError::new(ErrorCode::from_static("app.worker_failed")));
    }
    let mut key = [0u8; 32];
    key.copy_from_slice(bytes);
    Ok(key)
}

pub(crate) fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    let mut block_key = [0u8; 64];
    if key.len() > 64 {
        let hashed = sha256(key);
        block_key[..32].copy_from_slice(&hashed);
    } else {
        block_key[..key.len()].copy_from_slice(key);
    }
    let mut inner_input = Vec::with_capacity(64 + message.len());
    for byte in block_key {
        inner_input.push(byte ^ 0x36);
    }
    inner_input.extend_from_slice(message);
    let inner_digest = sha256(&inner_input);
    let mut outer_input = Vec::with_capacity(64 + 32);
    for byte in block_key {
        outer_input.push(byte ^ 0x5c);
    }
    outer_input.extend_from_slice(&inner_digest);
    sha256(&outer_input)
}

pub(crate) fn hmac_sha256_hex(key: &[u8], message: &[u8]) -> String {
    hmac_sha256(key, message)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub(crate) fn compute_connection_revision(
    key: &[u8; 32],
    provider_id: &str,
    adapter_kind: &str,
    config: &Map<String, Value>,
    secret: &str,
    template_digest: Option<&str>,
) -> String {
    let mut encoded = String::new();
    push_field(&mut encoded, "provider_id", provider_id);
    push_field(&mut encoded, "adapter_kind", adapter_kind);
    let protocol = first_string(config, &["protocol"]).unwrap_or("");
    push_field(&mut encoded, "protocol", protocol);
    let base_url =
        first_string(config, &["baseUrl", "base_url", "apiUrl", "api_url"]).unwrap_or("");
    push_field(&mut encoded, "base_url", base_url.trim());
    let account = first_string(
        config,
        &[
            "account",
            "accountId",
            "account_id",
            "organization",
            "projectId",
            "project_id",
        ],
    )
    .unwrap_or("");
    push_field(&mut encoded, "account", account.trim());
    let headers = extract_sorted_headers(config);
    push_field(&mut encoded, "header_count", &headers.len().to_string());
    for (name, value) in headers {
        push_field(&mut encoded, "header_name", &name);
        push_field(&mut encoded, "header_value", &value);
    }
    if let Some(digest) = template_digest {
        push_field(&mut encoded, "template_digest", digest);
    }
    push_field(&mut encoded, "secret", secret);
    hmac_sha256_hex(key, encoded.as_bytes())
}

fn push_field(target: &mut String, label: &str, value: &str) {
    target.push_str(&label.len().to_string());
    target.push(':');
    target.push_str(label);
    target.push('=');
    target.push_str(&value.len().to_string());
    target.push(':');
    target.push_str(value);
    target.push('\n');
}

fn first_string<'a>(config: &'a Map<String, Value>, keys: &[&str]) -> Option<&'a str> {
    for key in keys {
        if let Some(value) = config.get(*key).and_then(Value::as_str) {
            return Some(value);
        }
    }
    None
}

fn extract_sorted_headers(config: &Map<String, Value>) -> BTreeMap<String, String> {
    let mut sorted = BTreeMap::new();
    let Some(headers) = config.get("headers").and_then(Value::as_object) else {
        return sorted;
    };
    for (name, value) in headers {
        if let Some(text) = value.as_str() {
            sorted.insert(name.to_ascii_lowercase(), text.to_owned());
        }
    }
    sorted
}

impl AppHandle {
    pub(crate) async fn media_snapshot(&self) -> Result<Arc<MediaSnapshot>, AppError> {
        let Some(store) = self.0.settings.as_ref() else {
            return Err(self
                .0
                .settings_error
                .clone()
                .unwrap_or_else(|| app_error("app.settings_unavailable")));
        };
        let settings_revision = store.revision();
        let plugin_generation = self
            .0
            .plugins
            .inventory()
            .map(|inventory| inventory.generation())
            .unwrap_or(PluginGeneration::new(0));
        let mut cache = self.0.media_registry.cache.lock().await;
        if let Some(cached) = cache.as_ref()
            && cached.settings_revision == settings_revision
            && cached.plugin_generation == plugin_generation
        {
            return Ok(Arc::clone(&cached.snapshot));
        }
        let snapshot = Arc::new(build_media_snapshot(self, &store.snapshot()).await?);
        *cache = Some(CachedMediaSnapshot {
            settings_revision,
            plugin_generation,
            snapshot: Arc::clone(&snapshot),
        });
        Ok(snapshot)
    }
}

async fn build_media_snapshot(
    handle: &AppHandle,
    settings: &Map<String, Value>,
) -> Result<MediaSnapshot, AppError> {
    let root = handle.data_root().await?;
    let data_workspace = Workspace::new(root.clone());
    let key = load_or_create_connection_key(&data_workspace).await?;
    let hydrated = crate::provider_settings::hydrate_media_settings(handle, settings)?;
    let configured = extract_provider_configs(settings);
    let hydrated_configs = extract_provider_configs(&hydrated);
    let instances = handle.0.plugins.media_provider_instances();
    let mut registry = ProviderRegistry::new();
    let mut identities = HashMap::new();
    let mut failures = HashMap::new();
    let mut pending = HashMap::new();
    let mut sources = HashMap::new();

    for (provider_id, config_map) in &configured {
        let source = match plugin_source(config_map) {
            Ok(Some(source)) => source,
            Ok(None) => continue,
            Err(error) => {
                sources.insert(
                    provider_id.clone(),
                    MediaProviderSource::Unavailable {
                        reason: error.clone(),
                    },
                );
                failures.insert(provider_id.clone(), error);
                continue;
            }
        };
        let hydrated_map = hydrated_configs
            .get(provider_id)
            .cloned()
            .unwrap_or_else(|| config_map.clone());
        match register_wasm_provider(
            &mut registry,
            provider_id,
            &source,
            &instances,
            config_map,
            &hydrated_map,
            &key,
        )
        .await
        {
            Ok(RegisteredWasm::Ready(identity)) => {
                sources.insert(
                    provider_id.clone(),
                    plugin_media_source(&source, &instances),
                );
                identities.insert(provider_id.clone(), identity);
            }
            Ok(RegisteredWasm::Pending { provider }) => {
                sources.insert(
                    provider_id.clone(),
                    plugin_media_source(&source, &instances),
                );
                pending.insert(provider_id.clone(), *provider);
                failures.insert(provider_id.clone(), missing_plugin_secret());
            }
            Err(error) => {
                logging::warn!(
                    provider_id = %provider_id,
                    error.code = %error.code(),
                    "media plugin provider registration skipped"
                );
                sources.insert(
                    provider_id.clone(),
                    MediaProviderSource::Unavailable {
                        reason: error.clone(),
                    },
                );
                failures.insert(provider_id.clone(), error);
            }
        }
    }

    let mut test_plugins = handle.0.media.plugins_snapshot();
    if let Some(provider) = handle.0.ports.semantic_media_provider() {
        let provider_id = provider.descriptor().id;
        if !test_plugins
            .iter()
            .any(|plugin| plugin.descriptor().id == provider_id)
        {
            test_plugins.push(Arc::clone(provider));
        }
    }
    let local_provider: Arc<dyn providers::MediaProviderPlugin> = Arc::new(
        crate::local_compositor::LocalCompositorProvider::new(
            settings,
            root.path().to_path_buf(),
        ),
    );
    test_plugins.push(local_provider);
    for plugin in test_plugins {
        let provider_id = plugin.descriptor().id;
        if registry
            .list_providers()
            .iter()
            .any(|descriptor| descriptor.id == provider_id)
            || configured
                .get(&provider_id)
                .is_some_and(|config| matches!(plugin_source(config), Ok(Some(_)) | Err(_)))
        {
            continue;
        }
        let config_map = configured.get(&provider_id).cloned().unwrap_or_default();
        let hydrated_map = hydrated_configs
            .get(&provider_id)
            .cloned()
            .unwrap_or_else(|| config_map.clone());
        let secret = extract_secret(&hydrated_map, None);
        let connection_revision = compute_connection_revision(
            &key,
            &provider_id,
            "plugin",
            &config_map,
            &secret,
            Some(plugin.adapter_identity()),
        );
        let media_config =
            MediaProviderConfig::new(provider_id.clone(), connection_revision.clone())
                .with_settings(config_map.clone());
        match registry.register_plugin(media_config, Arc::clone(&plugin)) {
            Ok(()) => {
                sources.insert(provider_id.clone(), MediaProviderSource::Builtin);
                identities.insert(
                    provider_id.clone(),
                    ResolvedProviderIdentity {
                        provider_id,
                        adapter_identity: plugin.adapter_identity().to_owned(),
                        connection_revision,
                    },
                );
            }
            Err(error) => {
                logging::warn!(
                    provider_id = %provider_id,
                    error.code = %error.code(),
                    "app.media_plugin_registration_skipped"
                );
                failures.insert(provider_id, AppError::from(error));
            }
        }
    }

    for (provider_id, config_map) in &configured {
        if identities.contains_key(provider_id) {
            continue;
        }
        if matches!(plugin_source(config_map), Ok(Some(_)) | Err(_)) {
            continue;
        }
        let hydrated_map = hydrated_configs
            .get(provider_id)
            .cloned()
            .unwrap_or_else(|| config_map.clone());
        let secret = extract_secret(&hydrated_map, None);
        if let Some(template_bytes) =
            load_template_bytes(&data_workspace, provider_id, config_map).await
        {
            let template_digest = sha256_hex(&template_bytes);
            let adapter_identity = format!("template-{template_digest}");
            let connection_revision = compute_connection_revision(
                &key,
                provider_id,
                "template",
                config_map,
                &secret,
                Some(&template_digest),
            );
            let media_config =
                MediaProviderConfig::new(provider_id.clone(), connection_revision.clone())
                    .with_settings(config_map.clone());
            match registry.register_template(media_config, &template_bytes, Secret::new(secret)) {
                Ok(()) => {
                    sources.insert(
                        provider_id.clone(),
                        MediaProviderSource::Template {
                            digest: template_digest,
                        },
                    );
                    identities.insert(
                        provider_id.clone(),
                        ResolvedProviderIdentity {
                            provider_id: provider_id.clone(),
                            adapter_identity,
                            connection_revision,
                        },
                    );
                }
                Err(error) => {
                    let error = AppError::from(error);
                    logging::warn!(
                        provider_id = %provider_id,
                        error.code = %error.code(),
                        "app.media_template_provider_registration_skipped"
                    );
                    failures.insert(provider_id.clone(), error);
                }
            }
            continue;
        }

        let connection_revision =
            compute_connection_revision(&key, provider_id, "builtin", config_map, &secret, None);
        let media_config =
            MediaProviderConfig::new(provider_id.clone(), connection_revision.clone())
                .with_settings(config_map.clone());
        match registry.register_builtin(media_config, Secret::new(secret)) {
            Ok(()) => {
                sources.insert(provider_id.clone(), MediaProviderSource::Builtin);
                identities.insert(
                    provider_id.clone(),
                    ResolvedProviderIdentity {
                        adapter_identity: builtin_adapter_identity(provider_id),
                        provider_id: provider_id.clone(),
                        connection_revision,
                    },
                );
            }
            Err(error) => {
                let error = AppError::from(error);
                logging::debug!(
                    provider_id = %provider_id,
                    error.code = %error.code(),
                    "app.media_builtin_provider_registration_skipped"
                );
                sources.insert(
                    provider_id.clone(),
                    MediaProviderSource::Unavailable {
                        reason: error.clone(),
                    },
                );
                failures.insert(provider_id.clone(), error);
            }
        }
    }

    let mut schema_digests: HashMap<String, HashMap<String, String>> = HashMap::new();
    for descriptor in registry.list_providers() {
        let mut models = HashMap::new();
        for model in &descriptor.models {
            if let Ok(schema) = registry.model_schema(&descriptor.id, &model.id) {
                models.insert(
                    model.id.clone(),
                    crate::platform_entry::provider_schema_digest(&schema),
                );
            }
        }
        if !models.is_empty() {
            schema_digests.insert(descriptor.id, models);
        }
    }
    for (provider_id, pending) in &pending {
        let models = schema_digests.entry(provider_id.clone()).or_default();
        for (model, schema) in &pending.schemas {
            models.insert(
                model.clone(),
                crate::platform_entry::provider_schema_digest(schema),
            );
        }
    }
    Ok(MediaSnapshot {
        registry: Arc::new(registry),
        identities,
        failures,
        pending,
        sources,
        schema_digests,
    })
}

enum RegisteredWasm {
    Ready(ResolvedProviderIdentity),
    Pending { provider: Box<PendingWasmProvider> },
}

#[derive(Clone)]
struct PluginSource {
    plugin: PluginId,
    provider: String,
}

fn plugin_source(config: &Map<String, Value>) -> Result<Option<PluginSource>, AppError> {
    let Some(source) = config.get("source") else {
        return Ok(None);
    };
    let Some(source) = source.as_object() else {
        return Err(provider_error("providers.invalid_config"));
    };
    if source.get("kind").and_then(Value::as_str) != Some("plugin") {
        return Ok(None);
    }
    let plugin = source
        .get("plugin")
        .and_then(Value::as_str)
        .and_then(|plugin| PluginId::parse(plugin).ok())
        .ok_or_else(|| provider_error("providers.invalid_config"))?;
    let provider = source
        .get("provider")
        .and_then(Value::as_str)
        .ok_or_else(|| provider_error("providers.invalid_config"))?;
    Ok(Some(PluginSource {
        plugin,
        provider: provider.to_owned(),
    }))
}

fn plugin_media_source(
    source: &PluginSource,
    instances: &[MediaProviderInstance],
) -> MediaProviderSource {
    let Some(instance) = instances
        .iter()
        .find(|instance| instance.handle.id() == &source.plugin)
    else {
        return MediaProviderSource::Unavailable {
            reason: provider_error("providers.source_disabled"),
        };
    };
    MediaProviderSource::Plugin {
        plugin: instance.handle.id().clone(),
        name: instance.name.clone(),
        version: instance.version.clone(),
        digest: instance.digest.to_hex(),
    }
}

async fn register_wasm_provider(
    registry: &mut ProviderRegistry,
    provider_id: &str,
    source: &PluginSource,
    instances: &[MediaProviderInstance],
    config: &Map<String, Value>,
    hydrated: &Map<String, Value>,
    key: &[u8; 32],
) -> Result<RegisteredWasm, AppError> {
    if source.provider != provider_id {
        return Err(provider_error("providers.invalid_config"));
    }
    let Some(instance) = instances
        .iter()
        .find(|instance| instance.handle.id() == &source.plugin)
    else {
        return Err(provider_error("providers.source_disabled"));
    };
    if !instance
        .provider_ids
        .iter()
        .any(|contribution| contribution.as_str() == provider_id)
    {
        return Err(provider_error("providers.source_disabled"));
    }
    if instance.handle.state() != PluginState::Active
        || instance.handle.manifest().world() != PluginWorld::MediaProvider
    {
        return Err(provider_error("providers.source_disabled"));
    }
    let granted_origins = canonical_origins(instance.grants.network_origins().iter());
    let confirmed_origin = confirmed_loopback_origin(config);
    let loopback = LoopbackGrant {
        permitted: instance.grants.permits_loopback(),
        confirmed_origin: confirmed_origin.as_deref(),
    };
    let settings_json = serialize_bind_settings(config)?;
    let provider = instance
        .handle
        .provider(provider_id)
        .map_err(AppError::from)?;
    let catalog = tokio::time::timeout(
        BIND_TIMEOUT,
        provider.bind(
            ProviderBinding::new(provider_id.to_owned(), settings_json),
            CancellationToken::new(),
        ),
    )
    .await
    .map_err(|_| provider_error("providers.source_disabled"))?
    .map_err(AppError::from)?;
    let parsed = parse_provider_catalog(
        provider_id,
        instance.handle.manifest().wit_version(),
        &catalog,
        &granted_origins,
        loopback,
        config,
    )?;
    let secret = extract_secret(
        hydrated,
        parsed.auth.as_ref().and_then(|auth| auth.scheme.as_deref()),
    );
    let non_secret = strip_secret_fields(config);
    let connection_revision =
        compute_connection_revision(key, provider_id, "plugin", &non_secret, &secret, None);
    let adapter_identity = format!(
        "plugin:{}:{}:{}",
        instance.handle.id().as_str(),
        instance.version,
        instance.digest.to_hex()
    );
    let origin_pending = parsed
        .auth
        .as_ref()
        .is_some_and(|auth| auth.origin.is_none());
    if origin_pending || (parsed.auth.is_some() && secret.is_empty()) {
        return Ok(RegisteredWasm::Pending {
            provider: Box::new(PendingWasmProvider {
                descriptor: parsed.descriptor,
                schemas: parsed.schemas,
            }),
        });
    }
    let readiness = if instance.handle.manifest().wit_version() >= &Version::new(1, 2, 0) {
        parsed.descriptor.timeouts.readiness
    } else {
        Duration::ZERO
    };
    let generate_timeout = (instance.handle.manifest().wit_version() >= &Version::new(1, 2, 0))
        .then_some(parsed.descriptor.timeouts.generate);
    let download_budget = (instance.handle.manifest().wit_version() >= &Version::new(1, 2, 0))
        .then_some(parsed.descriptor.timeouts.download);
    let adapter = WasmMediaProvider::new(
        provider_id,
        provider,
        parsed,
        secret,
        adapter_identity.clone(),
        granted_origins,
        WasmProviderTiming {
            generate: generate_timeout,
            download: download_budget,
            readiness,
        },
    );
    registry
        .register_plugin(
            MediaProviderConfig::new(provider_id.to_owned(), connection_revision.clone())
                .with_settings(non_secret),
            Arc::new(adapter),
        )
        .map_err(AppError::from)?;
    logging::debug!(
        provider_id = %provider_id,
        plugin = %instance.handle.id().as_str(),
        generation = instance.generation.value(),
        "wasm media provider registered"
    );
    Ok(RegisteredWasm::Ready(ResolvedProviderIdentity {
        provider_id: provider_id.to_owned(),
        adapter_identity,
        connection_revision,
    }))
}

fn missing_plugin_secret() -> AppError {
    AppError::builder(ErrorCode::from_static("providers.invalid_config"))
        .param("missing_field", "apiKey")
        .build()
}

fn provider_error(code: &'static str) -> AppError {
    AppError::new(ErrorCode::from_static(code))
}

fn builtin_adapter_identity(provider_id: &str) -> String {
    match provider_id {
        "volcengine" => "volcengine-1".to_owned(),
        other => format!("builtin-{other}"),
    }
}

fn extract_secret(config: &Map<String, Value>, scheme: Option<&str>) -> String {
    let mut secret = first_string(config, &["apiKey", "api_key", "secret", "token"])
        .unwrap_or("")
        .trim();
    if scheme.is_some_and(|scheme| scheme.eq_ignore_ascii_case("Bearer"))
        && secret
            .get(..6)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("bearer"))
    {
        secret = secret.get(6..).unwrap_or("").trim_start();
    }
    secret.trim().to_owned()
}

fn is_secret_setting_key(key: &str) -> bool {
    let normalized = key
        .chars()
        .filter(|character| !matches!(character, '_' | '-'))
        .collect::<String>()
        .to_ascii_lowercase();
    matches!(
        normalized.as_str(),
        "apikey"
            | "secret"
            | "token"
            | "accesstoken"
            | "refreshtoken"
            | "authorization"
            | "cookie"
            | "credential"
            | "privatekey"
            | "source"
            | "headers"
            | "apikeyref"
    ) || normalized.contains("password")
        || normalized.contains("credential")
}

fn strip_secret_fields(config: &Map<String, Value>) -> Map<String, Value> {
    config
        .iter()
        .filter(|(key, _)| !is_secret_setting_key(key))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

fn serialize_bind_settings(config: &Map<String, Value>) -> Result<String, AppError> {
    serde_json::to_string(&Value::Object(strip_secret_fields(config)))
        .map_err(|_| provider_error("providers.invalid_config"))
}

fn canonical_origins<'a>(origins: impl Iterator<Item = &'a String>) -> BTreeSet<String> {
    origins
        .filter_map(|origin| {
            let url = Url::parse(origin).ok()?;
            if url.scheme() != "https" || url.host().is_none() {
                return None;
            }
            Some(url.origin().ascii_serialization())
        })
        .collect()
}

async fn load_template_bytes(
    data_workspace: &Workspace,
    provider_id: &str,
    config: &Map<String, Value>,
) -> Option<Vec<u8>> {
    if let Some(inline) = config.get("template") {
        match inline {
            Value::String(text) => return Some(text.as_bytes().to_vec()),
            Value::Object(_) => return serde_json::to_vec(inline).ok(),
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::Array(_) => {}
        }
    }
    if provider_id.is_empty()
        || provider_id.contains('/')
        || provider_id.contains('\\')
        || provider_id.contains("..")
    {
        return None;
    }
    let path =
        WorkspacePath::parse(&format!("{PROVIDER_TEMPLATES_DIR}/{provider_id}.json")).ok()?;
    let content = data_workspace
        .read(&path, &CancellationToken::new())
        .await
        .ok()?;
    let (bytes, _) = content.into_parts();
    Some(bytes)
}

pub(crate) fn extract_provider_configs(
    settings: &Map<String, Value>,
) -> BTreeMap<String, Map<String, Value>> {
    let mut configs = BTreeMap::new();
    let nested_settings = settings.get("settings").and_then(Value::as_object);
    let sources: [Option<&Value>; 8] = [
        nested_settings.and_then(|map| map.get("providerConfigs")),
        settings.get("providerConfigs"),
        nested_settings.and_then(|map| map.get("providers")),
        settings.get("providers"),
        nested_settings.and_then(|map| map.get("mediaProviders")),
        settings.get("mediaProviders"),
        settings.get("mediaProviderConfigs"),
        nested_settings.and_then(|map| map.get("mediaProviderConfigs")),
    ];
    for source in sources.into_iter().flatten() {
        collect_provider_configs(source, &mut configs);
    }
    configs
}

fn collect_provider_configs(value: &Value, target: &mut BTreeMap<String, Map<String, Value>>) {
    match value {
        Value::Object(map) => {
            for (provider_id, entry) in map {
                if let Some(object) = entry.as_object() {
                    target.insert(provider_id.clone(), object.clone());
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                if let Some(object) = item.as_object()
                    && let Some(provider_id) = object.get("id").and_then(Value::as_str)
                    && !provider_id.trim().is_empty()
                {
                    target.insert(provider_id.to_owned(), object.clone());
                }
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ParsedCatalog {
    pub(crate) descriptor: ProviderDescriptor,
    pub(crate) schemas: HashMap<String, ModelParameterSchema>,
    pub(crate) legacy_mappings: Vec<LegacyMapping>,
    pub(crate) auth: Option<ProviderAuthDeclaration>,
}

#[derive(Clone, Debug)]
pub(crate) struct ProviderAuthDeclaration {
    pub(crate) origin: Option<String>,
    pub(crate) path_prefixes: Vec<String>,
    pub(crate) header: String,
    pub(crate) scheme: Option<String>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct LoopbackGrant<'a> {
    pub(crate) permitted: bool,
    pub(crate) confirmed_origin: Option<&'a str>,
}

pub(crate) fn parse_provider_catalog(
    provider_id: &str,
    wit_version: &Version,
    catalog: &ProviderCatalog,
    granted_origins: &BTreeSet<String>,
    loopback: LoopbackGrant<'_>,
    settings: &Map<String, Value>,
) -> Result<ParsedCatalog, AppError> {
    if catalog.descriptor_json().len() > MAX_CATALOG_JSON_BYTES
        || catalog.model_schemas_json().len() > MAX_CATALOG_JSON_BYTES
    {
        return Err(provider_error("providers.invalid_config"));
    }
    let legacy = *wit_version == Version::new(1, 0, 0);
    if legacy {
        parse_legacy_catalog(provider_id, catalog)
    } else {
        parse_current_catalog(
            provider_id,
            wit_version,
            catalog,
            granted_origins,
            loopback,
            settings,
        )
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CatalogDocument {
    id: String,
    label: String,
    version: String,
    #[serde(default)]
    readme: Option<String>,
    supports_price: bool,
    supports_balance: bool,
    timeouts: TimeoutDocument,
    #[serde(default)]
    auth: Option<AuthDocument>,
    #[serde(default)]
    rules: Vec<Value>,
    models: Vec<ModelDocument>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TimeoutDocument {
    submit_ms: u64,
    task_ms: u64,
    download_ms: u64,
    #[serde(default)]
    generate_ms: Option<u64>,
    #[serde(default)]
    readiness_ms: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AuthDocument {
    header: String,
    #[serde(default)]
    origin: Option<String>,
    #[serde(default)]
    origin_from_setting: Option<String>,
    #[serde(default)]
    scheme: Option<String>,
    path_prefixes: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ModelDocument {
    id: String,
    label: String,
    #[serde(rename = "type")]
    media_type: ProviderModelType,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ModelSchemaDocument {
    family: String,
    media_type: MediaType,
    #[serde(default)]
    parameters: Vec<ParameterDocument>,
    #[serde(default)]
    input_roles: Vec<InputRoleDocument>,
    #[serde(default)]
    supports_negative_prompt: bool,
    #[serde(default)]
    requires_prompt: bool,
    #[serde(default)]
    prompt_slot_syntax: Option<PromptSlotSyntaxDocument>,
    #[serde(default)]
    prompt_policy: Option<PromptPolicy>,
    #[serde(default)]
    exclusive_role_groups: Option<Vec<ExclusiveRolePairDocument>>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum PromptSlotSyntaxDocument {
    Preset(String),
    SingleTemplate(SingleSlotTemplateDocument),
    Structured(StructuredSlotSyntaxDocument),
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SingleSlotTemplateDocument {
    template: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StructuredSlotSyntaxDocument {
    #[serde(default)]
    numbering: Option<String>,
    #[serde(default)]
    audio_offset_by_video_count: bool,
    #[serde(default)]
    image: Option<String>,
    #[serde(default)]
    video: Option<String>,
    #[serde(default)]
    audio: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ExclusiveRolePairDocument {
    left: Vec<String>,
    right: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ParameterDocument {
    key: String,
    #[serde(default)]
    label: Option<String>,
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    required: bool,
    #[serde(default)]
    default: Option<Value>,
    #[serde(default)]
    minimum: Option<f64>,
    #[serde(default)]
    maximum: Option<f64>,
    #[serde(default)]
    maximum_characters: Option<usize>,
    #[serde(default)]
    values: Vec<Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct InputRoleDocument {
    role: String,
    #[serde(default)]
    media_type: Option<MediaType>,
    #[serde(default)]
    minimum: u16,
    maximum: u16,
    #[serde(default)]
    max_bytes: Option<u64>,
}

fn parse_current_catalog(
    provider_id: &str,
    wit_version: &Version,
    catalog: &ProviderCatalog,
    granted_origins: &BTreeSet<String>,
    loopback: LoopbackGrant<'_>,
    settings: &Map<String, Value>,
) -> Result<ParsedCatalog, AppError> {
    let document: CatalogDocument = serde_json::from_str(catalog.descriptor_json())
        .map_err(|_| provider_error("providers.invalid_config"))?;
    if document.id != provider_id {
        return Err(provider_error("providers.invalid_config"));
    }
    let supports_new_fields = *wit_version >= Version::new(1, 2, 0);
    if !supports_new_fields
        && (document
            .auth
            .as_ref()
            .is_some_and(|auth| auth.scheme.is_some() || auth.origin_from_setting.is_some())
            || document.timeouts.generate_ms.is_some()
            || document.timeouts.readiness_ms.is_some())
    {
        return Err(provider_error("providers.invalid_config"));
    }
    let rules = parse_provider_rules(&document.rules)?;
    if rules.len() > MAX_CATALOG_RULES {
        return Err(provider_error("providers.invalid_config"));
    }
    let auth = match &document.auth {
        Some(auth) => Some(parse_auth_document(
            auth,
            granted_origins,
            loopback,
            settings,
        )?),
        None => None,
    };
    let timeouts = parse_timeouts(wit_version, &document.timeouts)?;
    let schemas_document: BTreeMap<String, ModelSchemaDocument> =
        serde_json::from_str(catalog.model_schemas_json())
            .map_err(|_| provider_error("providers.invalid_config"))?;
    let mut models = Vec::with_capacity(document.models.len());
    let mut schemas = HashMap::with_capacity(document.models.len());
    let mut seen = BTreeSet::new();
    for model in document.models {
        if model.id.trim().is_empty() || !seen.insert(model.id.clone()) {
            return Err(provider_error("providers.invalid_config"));
        }
        let media_type = model
            .media_type
            .media_type()
            .ok_or_else(|| provider_error("providers.invalid_config"))?;
        if model.label.trim().is_empty() {
            return Err(provider_error("providers.invalid_config"));
        }
        let schema_document = schemas_document
            .get(&model.id)
            .ok_or_else(|| provider_error("providers.invalid_config"))?;
        if schema_document.media_type != media_type {
            return Err(provider_error("providers.invalid_config"));
        }
        let schema = build_model_schema(provider_id, &model.id, schema_document)?;
        models.push(ProviderModel::new(
            model.id.clone(),
            model.label.clone(),
            model.media_type,
        ));
        schemas.insert(model.id, schema);
    }
    if schemas_document.len() != models.len() {
        return Err(provider_error("providers.invalid_config"));
    }
    let legacy_mappings = parse_legacy_mappings(catalog.legacy_mappings())?;
    let mut descriptor = ProviderDescriptor::new(provider_id, document.label, document.version);
    descriptor.readme = document.readme;
    descriptor.models = models;
    descriptor.rules = document.rules;
    descriptor.supports_price = document.supports_price;
    descriptor.supports_balance = document.supports_balance;
    descriptor.requires_secret = auth.is_some();
    descriptor.auth_scheme = auth.as_ref().and_then(|auth| auth.scheme.clone());
    descriptor.requires_loopback_confirmation = document
        .auth
        .as_ref()
        .is_some_and(|auth| auth.origin_from_setting.is_some());
    descriptor.timeouts = timeouts;
    Ok(ParsedCatalog {
        descriptor,
        schemas,
        legacy_mappings,
        auth,
    })
}

fn build_model_schema(
    provider_id: &str,
    model_id: &str,
    document: &ModelSchemaDocument,
) -> Result<ModelParameterSchema, AppError> {
    if document.family.trim().is_empty() {
        return Err(provider_error("providers.invalid_config"));
    }
    let mut schema = ModelParameterSchema::new(
        provider_id,
        model_id,
        document.family.clone(),
        document.media_type,
    );
    schema.supports_negative_prompt = document.supports_negative_prompt;
    schema.requires_prompt = document.requires_prompt;
    let mut seen = BTreeSet::new();
    for parameter in &document.parameters {
        if parameter.key.trim().is_empty() || !seen.insert(parameter.key.clone()) {
            return Err(provider_error("providers.invalid_config"));
        }
        let value_type = parameter_value_type(parameter)?;
        let mut spec = ParameterSpec::new(parameter.key.clone(), value_type);
        if let Some(label) = parameter
            .label
            .as_deref()
            .map(str::trim)
            .filter(|label| !label.is_empty())
        {
            spec = spec.with_label(label);
        }
        if let Some(default) = &parameter.default {
            spec = spec.with_default(default.clone());
        }
        if parameter.required {
            spec = spec.with_required();
        }
        schema = schema.with_parameter(spec);
    }
    let mut roles = BTreeSet::new();
    for input in &document.input_roles {
        let role = parse_reference_role(&input.role)?;
        if !roles.insert(role) {
            return Err(provider_error("providers.invalid_config"));
        }
        if input.maximum == 0 {
            return Err(provider_error("providers.invalid_config"));
        }
        let expected = input.media_type.or_else(|| role.expected_media_type());
        if input
            .media_type
            .zip(role.expected_media_type())
            .is_some_and(|(declared, expected)| declared != expected)
        {
            return Err(provider_error("providers.invalid_config"));
        }
        let mut spec = providers::InputRoleSpec::new(role, input.maximum)
            .with_media_type(expected)
            .with_minimum(input.minimum);
        if let Some(max_bytes) = input.max_bytes {
            if max_bytes == 0 {
                return Err(provider_error("providers.invalid_config"));
            }
            spec = spec.with_max_bytes(max_bytes);
        }
        schema = schema.with_input_role(spec);
    }
    if let Some(document) = &document.prompt_slot_syntax {
        schema = schema.with_prompt_slot_syntax(build_prompt_slot_syntax(document)?);
    }
    if let Some(policy) = document.prompt_policy {
        if document.media_type != MediaType::Video {
            return Err(provider_error("providers.invalid_config"));
        }
        schema = schema.with_prompt_policy(policy);
    }
    if let Some(groups) = &document.exclusive_role_groups {
        let mut parsed = Vec::with_capacity(groups.len());
        for group in groups {
            if group.left.is_empty() || group.right.is_empty() {
                return Err(provider_error("providers.invalid_config"));
            }
            let left = group
                .left
                .iter()
                .map(|role| parse_reference_role(role))
                .collect::<Result<Vec<_>, _>>()?;
            let right = group
                .right
                .iter()
                .map(|role| parse_reference_role(role))
                .collect::<Result<Vec<_>, _>>()?;
            parsed.push(providers::ExclusiveRolePair::new(left, right));
        }
        schema = schema.with_exclusive_role_groups(parsed);
    }
    Ok(schema)
}

fn build_prompt_slot_syntax(
    document: &PromptSlotSyntaxDocument,
) -> Result<PromptSlotSyntax, AppError> {
    let syntax = match document {
        PromptSlotSyntaxDocument::Preset(preset) => {
            match preset
                .chars()
                .filter(|character| *character != '-' && *character != '_')
                .collect::<String>()
                .to_ascii_lowercase()
                .as_str()
            {
                "refbrace" => PromptSlotSyntax::ref_brace(),
                "picturetag" => PromptSlotSyntax::picture_tag(),
                "klingtag" => PromptSlotSyntax::kling_tag(),
                "imageindex" => PromptSlotSyntax::image_index(),
                "qwenimagetag" => PromptSlotSyntax::qwen_image_tag(),
                "semanticomit" => PromptSlotSyntax::semantic_omit(),
                _ => return Err(provider_error("providers.invalid_config")),
            }
        }
        PromptSlotSyntaxDocument::SingleTemplate(document) => {
            if !document.template.contains("{n}") {
                return Err(provider_error("providers.invalid_config"));
            }
            PromptSlotSyntax::single_template(document.template.clone())
        }
        PromptSlotSyntaxDocument::Structured(document) => {
            let numbering = match document.numbering.as_deref() {
                None => SlotNumbering::PerMediaType,
                Some(numbering) => match numbering
                    .chars()
                    .filter(|character| *character != '-' && *character != '_')
                    .collect::<String>()
                    .to_ascii_lowercase()
                    .as_str()
                {
                    "permediatype" => SlotNumbering::PerMediaType,
                    "global" => SlotNumbering::Global,
                    _ => return Err(provider_error("providers.invalid_config")),
                },
            };
            for template in [&document.image, &document.video, &document.audio]
                .into_iter()
                .flatten()
            {
                if !template.contains("{n}") {
                    return Err(provider_error("providers.invalid_config"));
                }
            }
            PromptSlotSyntax::new(
                numbering,
                document.audio_offset_by_video_count,
                document.image.clone(),
                document.video.clone(),
                document.audio.clone(),
            )
        }
    };
    Ok(syntax)
}

fn parameter_value_type(parameter: &ParameterDocument) -> Result<ParameterValueType, AppError> {
    match parameter.kind.as_str() {
        "text" | "string" | "input" => Ok(ParameterValueType::Text {
            maximum_characters: parameter.maximum_characters,
        }),
        "integer" => Ok(ParameterValueType::Integer {
            minimum: parameter.minimum.map(|value| value as i64),
            maximum: parameter.maximum.map(|value| value as i64),
        }),
        "number" => {
            let minimum = parameter.minimum.filter(|value| value.is_finite());
            let maximum = parameter.maximum.filter(|value| value.is_finite());
            if minimum.zip(maximum).is_some_and(|(min, max)| min > max) {
                return Err(provider_error("providers.invalid_config"));
            }
            Ok(ParameterValueType::Number { minimum, maximum })
        }
        "boolean" => Ok(ParameterValueType::Boolean),
        "enumeration" | "enum" | "select" => {
            if parameter.values.is_empty() {
                return Err(provider_error("providers.invalid_config"));
            }
            Ok(ParameterValueType::Enumeration {
                values: parameter.values.clone(),
            })
        }
        _ => Err(provider_error("providers.invalid_config")),
    }
}

fn parse_reference_role(role: &str) -> Result<providers::ReferenceRole, AppError> {
    let role = match role {
        "first-frame" => providers::ReferenceRole::FirstFrame,
        "last-frame" => providers::ReferenceRole::LastFrame,
        "reference-image" => providers::ReferenceRole::ReferenceImage,
        "style-reference" => providers::ReferenceRole::StyleReference,
        "inpaint-mask" => providers::ReferenceRole::InpaintMask,
        "control-depth" => providers::ReferenceRole::ControlDepth,
        "control-pose" => providers::ReferenceRole::ControlPose,
        "reference-video" => providers::ReferenceRole::ReferenceVideo,
        "voice-reference" => providers::ReferenceRole::VoiceReference,
        "audio-reference" => providers::ReferenceRole::AudioReference,
        "background-audio" => providers::ReferenceRole::BackgroundAudio,
        "lip-sync-audio" => providers::ReferenceRole::LipSyncAudio,
        "attachment" => providers::ReferenceRole::Attachment,
        _ => return Err(provider_error("providers.invalid_config")),
    };
    Ok(role)
}

fn parse_legacy_mappings(mappings: &[LegacyMapping]) -> Result<Vec<LegacyMapping>, AppError> {
    let mut parsed = Vec::with_capacity(mappings.len());
    for mapping in mappings {
        if mapping.format_id().trim().is_empty() || mapping.media_type_key().trim().is_empty() {
            return Err(provider_error("providers.invalid_config"));
        }
        let mut entry = LegacyMapping::new(mapping.format_id(), mapping.media_type_key());
        if let Some(key) = mapping.remote_id_key() {
            entry = entry.with_remote_id_key(key);
        }
        if let Some(key) = mapping.model_key() {
            entry = entry.with_model_key(key);
        }
        parsed.push(entry);
    }
    Ok(parsed)
}

fn parse_timeouts(
    wit_version: &Version,
    document: &TimeoutDocument,
) -> Result<MediaTimeouts, AppError> {
    let submit = clamp_timeout(document.submit_ms, 120_000)?;
    let task = if *wit_version >= Version::new(1, 2, 0) {
        clamp_timeout(document.task_ms, 2 * 60 * 60 * 1000)?
    } else {
        clamp_timeout(document.task_ms, 30 * 60 * 1000)?
    };
    let download = clamp_timeout(document.download_ms, 5 * 60 * 1000)?;
    if *wit_version < Version::new(1, 2, 0) {
        return Ok(MediaTimeouts::new(submit, task, download));
    }
    let generate = clamp_timeout(document.generate_ms.unwrap_or(60_000), 20 * 60 * 1000)?;
    let readiness = Duration::from_millis(document.readiness_ms.unwrap_or(0).min(60 * 60 * 1000));
    Ok(MediaTimeouts::new(submit, task, download)
        .with_generate(generate)
        .with_readiness(readiness))
}

fn clamp_timeout(value: u64, maximum: u64) -> Result<Duration, AppError> {
    if value == 0 {
        return Err(provider_error("providers.invalid_config"));
    }
    Ok(Duration::from_millis(value.min(maximum)))
}

fn parse_auth_document(
    document: &AuthDocument,
    granted_origins: &BTreeSet<String>,
    loopback: LoopbackGrant<'_>,
    settings: &Map<String, Value>,
) -> Result<ProviderAuthDeclaration, AppError> {
    let origin = match (&document.origin, &document.origin_from_setting) {
        (Some(origin), None) => {
            let origin = canonical_auth_origin(origin)?;
            if !granted_origins.contains(&origin) {
                return Err(provider_error("providers.invalid_config"));
            }
            Some(origin)
        }
        (None, Some(field)) => {
            if field != "baseUrl" {
                return Err(provider_error("providers.invalid_config"));
            }
            match settings.get(field) {
                None | Some(Value::Null) => None,
                Some(Value::String(value)) => {
                    let origin = canonical_loopback_origin(value)
                        .ok_or_else(|| provider_error("providers.invalid_config"))?;
                    if !loopback.permitted || loopback.confirmed_origin != Some(origin.as_str()) {
                        return Err(provider_error("providers.invalid_config"));
                    }
                    Some(origin)
                }
                Some(Value::Bool(_))
                | Some(Value::Number(_))
                | Some(Value::Object(_))
                | Some(Value::Array(_)) => {
                    return Err(provider_error("providers.invalid_config"));
                }
            }
        }
        (Some(_), Some(_)) | (None, None) => {
            return Err(provider_error("providers.invalid_config"));
        }
    };
    let scheme = match &document.scheme {
        Some(scheme) => Some(auth_scheme_token(scheme)?),
        None => None,
    };
    if document.path_prefixes.is_empty() || document.path_prefixes.len() > MAX_AUTH_PREFIXES {
        return Err(provider_error("providers.invalid_config"));
    }
    let mut prefixes = Vec::with_capacity(document.path_prefixes.len());
    for prefix in &document.path_prefixes {
        if !valid_auth_path_prefix(prefix) {
            return Err(provider_error("providers.invalid_config"));
        }
        if prefixes.contains(prefix) {
            return Err(provider_error("providers.invalid_config"));
        }
        prefixes.push(prefix.clone());
    }
    let header = header_token(&document.header)?;
    if !valid_auth_header(&header) {
        return Err(provider_error("providers.invalid_config"));
    }
    Ok(ProviderAuthDeclaration {
        origin,
        path_prefixes: prefixes,
        header,
        scheme,
    })
}

fn auth_scheme_token(value: &str) -> Result<String, AppError> {
    if value.is_empty() || value.len() > 32 {
        return Err(provider_error("providers.invalid_config"));
    }
    if !value.bytes().all(|byte| {
        byte.is_ascii_graphic()
            && !matches!(
                byte,
                b'(' | b')'
                    | b'<'
                    | b'>'
                    | b'@'
                    | b','
                    | b';'
                    | b':'
                    | b'\\'
                    | b'"'
                    | b'/'
                    | b'['
                    | b']'
                    | b'?'
                    | b'='
                    | b'{'
                    | b'}'
            )
    }) {
        return Err(provider_error("providers.invalid_config"));
    }
    Ok(value.to_owned())
}

pub(crate) fn canonical_loopback_origin(value: &str) -> Option<String> {
    let mut url = Url::parse(value).ok()?;
    if url.scheme() != "http"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    let host = match url.host()? {
        url::Host::Ipv4(address) if address == std::net::Ipv4Addr::LOCALHOST => "127.0.0.1",
        url::Host::Domain(domain) if domain.eq_ignore_ascii_case("localhost") => "127.0.0.1",
        url::Host::Ipv4(_) | url::Host::Ipv6(_) | url::Host::Domain(_) => return None,
    };
    let port = url.port()?;
    if port == 0 || (url.path() != "" && url.path() != "/") {
        return None;
    }
    url.set_host(Some(host)).ok()?;
    url.set_path("/");
    Some(url.origin().ascii_serialization())
}

pub(crate) fn confirmed_loopback_origin(config: &Map<String, Value>) -> Option<String> {
    let base = config
        .get("baseUrl")
        .and_then(Value::as_str)
        .and_then(canonical_loopback_origin)?;
    let confirmed = config
        .get("loopbackOrigin")
        .and_then(Value::as_str)
        .and_then(canonical_loopback_origin)?;
    (confirmed == base).then_some(confirmed)
}

fn canonical_auth_origin(value: &str) -> Result<String, AppError> {
    let mut url = Url::parse(value).map_err(|_| provider_error("providers.invalid_config"))?;
    if url.scheme() != "https"
        || url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(provider_error("providers.invalid_config"));
    }
    if url.path() != "/" && !url.path().is_empty() {
        return Err(provider_error("providers.invalid_config"));
    }
    url.set_path("/");
    Ok(url.origin().ascii_serialization())
}

fn valid_auth_path_prefix(prefix: &str) -> bool {
    prefix.starts_with('/')
        && prefix.ends_with('/')
        && prefix.len() <= 512
        && !prefix.contains("..")
        && !prefix.contains("//")
        && prefix
            .chars()
            .all(|character| !character.is_control() && !character.is_whitespace())
        && !prefix.contains('?')
        && !prefix.contains('#')
}

fn header_token(value: &str) -> Result<String, AppError> {
    let header = value.trim();
    if header.is_empty() || header.len() > 128 {
        return Err(provider_error("providers.invalid_config"));
    }
    let mut characters = header.chars();
    let Some(first) = characters.next() else {
        return Err(provider_error("providers.invalid_config"));
    };
    if !first.is_ascii_alphabetic() {
        return Err(provider_error("providers.invalid_config"));
    }
    if !characters.all(|character| {
        character.is_ascii_alphanumeric()
            || matches!(
                character,
                '!' | '#'
                    | '$'
                    | '%'
                    | '&'
                    | '\''
                    | '*'
                    | '+'
                    | '-'
                    | '.'
                    | '^'
                    | '_'
                    | '`'
                    | '|'
                    | '~'
            )
    }) {
        return Err(provider_error("providers.invalid_config"));
    }
    Ok(header.to_ascii_lowercase())
}

fn valid_auth_header(header: &str) -> bool {
    !matches!(
        header,
        "cookie"
            | "cookie2"
            | "set-cookie"
            | "host"
            | "content-length"
            | "transfer-encoding"
            | "connection"
            | "keep-alive"
            | "te"
            | "trailer"
            | "upgrade"
            | "proxy-authorization"
            | "proxy-authenticate"
            | "www-authenticate"
    ) && !header.starts_with("proxy-")
}

#[derive(Clone, Debug)]
pub(crate) struct ProviderRule {
    pub(crate) field: String,
    pub(crate) kind: ProviderRuleType,
    pub(crate) required: bool,
}

#[derive(Clone, Debug)]
pub(crate) enum ProviderRuleType {
    Input,
    Number {
        minimum: Option<f64>,
        maximum: Option<f64>,
    },
    Boolean,
    Select {
        options: Vec<Value>,
    },
}

pub(crate) fn parse_provider_rules(rules: &[Value]) -> Result<Vec<ProviderRule>, AppError> {
    let mut parsed = Vec::with_capacity(rules.len());
    let mut fields = BTreeSet::new();
    for rule in rules {
        let object = rule
            .as_object()
            .ok_or_else(|| provider_error("providers.invalid_config"))?;
        for key in object.keys() {
            if !matches!(
                key.as_str(),
                "field"
                    | "type"
                    | "label"
                    | "titleKey"
                    | "value"
                    | "options"
                    | "minimum"
                    | "maximum"
                    | "required"
            ) {
                return Err(provider_error("providers.invalid_config"));
            }
        }
        let field = object
            .get("field")
            .and_then(Value::as_str)
            .ok_or_else(|| provider_error("providers.invalid_config"))?;
        if reserved_rule_field(field) || !fields.insert(field.to_owned()) {
            return Err(provider_error("providers.invalid_config"));
        }
        if object
            .get("label")
            .and_then(Value::as_str)
            .is_none_or(|label| label.trim().is_empty())
        {
            return Err(provider_error("providers.invalid_config"));
        }
        let kind = match object.get("type").and_then(Value::as_str) {
            Some("input") => ProviderRuleType::Input,
            Some("number") => {
                let minimum = object.get("minimum").and_then(Value::as_f64);
                let maximum = object.get("maximum").and_then(Value::as_f64);
                if minimum.is_some_and(|value| !value.is_finite())
                    || maximum.is_some_and(|value| !value.is_finite())
                    || minimum.zip(maximum).is_some_and(|(min, max)| min > max)
                {
                    return Err(provider_error("providers.invalid_config"));
                }
                ProviderRuleType::Number { minimum, maximum }
            }
            Some("boolean") => ProviderRuleType::Boolean,
            Some("select") => {
                let options = object
                    .get("options")
                    .and_then(Value::as_array)
                    .filter(|options| !options.is_empty())
                    .ok_or_else(|| provider_error("providers.invalid_config"))?;
                let mut values = BTreeSet::new();
                let mut parsed_options = Vec::with_capacity(options.len());
                for option in options {
                    let option = option
                        .as_object()
                        .ok_or_else(|| provider_error("providers.invalid_config"))?;
                    let value = option
                        .get("value")
                        .ok_or_else(|| provider_error("providers.invalid_config"))?;
                    if !value.is_string() && !value.is_number() && !value.is_boolean() {
                        return Err(provider_error("providers.invalid_config"));
                    }
                    if option
                        .get("label")
                        .and_then(Value::as_str)
                        .is_none_or(|label| label.trim().is_empty())
                    {
                        return Err(provider_error("providers.invalid_config"));
                    }
                    let encoded = value.to_string();
                    if !values.insert(encoded) {
                        return Err(provider_error("providers.invalid_config"));
                    }
                    parsed_options.push(value.clone());
                }
                ProviderRuleType::Select {
                    options: parsed_options,
                }
            }
            Some(_) | None => {
                return Err(provider_error("providers.invalid_config"));
            }
        };
        let required = match object.get("required") {
            Some(value) => value
                .as_bool()
                .ok_or_else(|| provider_error("providers.invalid_config"))?,
            None => false,
        };
        parsed.push(ProviderRule {
            field: field.to_owned(),
            kind,
            required,
        });
    }
    Ok(parsed)
}

fn reserved_rule_field(field: &str) -> bool {
    let normalized = field
        .chars()
        .filter(|character| !matches!(character, '_' | '-'))
        .collect::<String>()
        .to_ascii_lowercase();
    field.trim().is_empty()
        || matches!(
            normalized.as_str(),
            "apikey" | "secret" | "token" | "authorization" | "source" | "apikeyref"
        )
        || normalized.contains("password")
        || normalized.contains("credential")
}

pub(crate) fn validate_provider_settings(
    rules: &[Value],
    settings: &Map<String, Value>,
) -> Result<(), AppError> {
    match parse_provider_rules(rules) {
        Ok(parsed) => validate_parsed_provider_settings(&parsed, settings),
        Err(_) => validate_loose_provider_settings(rules, settings),
    }
}

fn validate_parsed_provider_settings(
    rules: &[ProviderRule],
    settings: &Map<String, Value>,
) -> Result<(), AppError> {
    for key in settings.keys() {
        if !rules.iter().any(|rule| &rule.field == key) {
            return Err(provider_error("providers.invalid_config"));
        }
    }
    for rule in rules {
        let Some(value) = settings.get(&rule.field) else {
            if rule.required {
                return Err(provider_error("providers.invalid_config"));
            }
            continue;
        };
        let valid = match &rule.kind {
            ProviderRuleType::Input => value.is_string(),
            ProviderRuleType::Number { minimum, maximum } => value.as_f64().is_some_and(|number| {
                number.is_finite()
                    && minimum.is_none_or(|limit| number >= limit)
                    && maximum.is_none_or(|limit| number <= limit)
            }),
            ProviderRuleType::Boolean => value.is_boolean(),
            ProviderRuleType::Select { options } => options.iter().any(|option| option == value),
        };
        if !valid {
            return Err(provider_error("providers.invalid_config"));
        }
    }
    Ok(())
}

fn validate_loose_provider_settings(
    rules: &[Value],
    settings: &Map<String, Value>,
) -> Result<(), AppError> {
    for (key, value) in settings {
        let Some(rule) = rules.iter().find_map(|rule| {
            let object = rule.as_object()?;
            (object.get("field").and_then(Value::as_str) == Some(key.as_str())).then_some(object)
        }) else {
            return Err(provider_error("providers.invalid_config"));
        };
        let props_type = rule
            .get("props")
            .and_then(Value::as_object)
            .and_then(|props| props.get("type"))
            .and_then(Value::as_str);
        let valid = match rule.get("type").and_then(Value::as_str) {
            Some("input") => value.is_string(),
            Some("number") => value.as_f64().is_some_and(|number| number.is_finite()),
            Some("boolean") => value.is_boolean(),
            Some("select") => rule
                .get("options")
                .and_then(Value::as_array)
                .is_none_or(|options| {
                    options.iter().any(|option| {
                        option
                            .as_object()
                            .and_then(|option| option.get("value"))
                            .is_some_and(|candidate| candidate == value)
                    })
                }),
            Some(_) | None => props_type != Some("password") || value.is_string(),
        };
        if !valid {
            return Err(provider_error("providers.invalid_config"));
        }
    }
    Ok(())
}

#[derive(Deserialize)]
struct LegacyCatalogDocument {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    provider: Option<String>,
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    readme: Option<String>,
    #[serde(default)]
    supports_price: Option<bool>,
    #[serde(default)]
    supports_balance: Option<bool>,
    #[serde(default)]
    timeouts: Option<TimeoutDocument>,
    #[serde(default)]
    rules: Vec<Value>,
    #[serde(default)]
    models: Vec<LegacyModelDocument>,
}

#[derive(Deserialize)]
struct LegacyModelDocument {
    id: String,
    #[serde(default)]
    label: Option<String>,
    #[serde(default, rename = "mediaType")]
    media_type: Option<ProviderModelType>,
    #[serde(default, rename = "type")]
    kind: Option<ProviderModelType>,
}

fn parse_legacy_catalog(
    provider_id: &str,
    catalog: &ProviderCatalog,
) -> Result<ParsedCatalog, AppError> {
    let document: LegacyCatalogDocument = serde_json::from_str(catalog.descriptor_json())
        .map_err(|_| provider_error("providers.invalid_config"))?;
    let declared_id = document
        .id
        .as_deref()
        .or(document.provider.as_deref())
        .ok_or_else(|| provider_error("providers.invalid_config"))?;
    if declared_id != provider_id {
        return Err(provider_error("providers.invalid_config"));
    }
    if document.rules.len() > MAX_CATALOG_RULES {
        return Err(provider_error("providers.invalid_config"));
    }
    let timeouts = match &document.timeouts {
        Some(timeouts) => parse_timeouts(&Version::new(1, 0, 0), timeouts)?,
        None => MediaTimeouts::default(),
    };
    let schemas_document: BTreeMap<String, Map<String, Value>> =
        serde_json::from_str(catalog.model_schemas_json())
            .map_err(|_| provider_error("providers.invalid_config"))?;
    let mut models = Vec::with_capacity(document.models.len());
    let mut schemas = HashMap::with_capacity(document.models.len());
    let mut seen = BTreeSet::new();
    for model in document.models {
        if model.id.trim().is_empty() || !seen.insert(model.id.clone()) {
            return Err(provider_error("providers.invalid_config"));
        }
        let model_type = model
            .media_type
            .or(model.kind)
            .ok_or_else(|| provider_error("providers.invalid_config"))?;
        let media_type = model_type
            .media_type()
            .ok_or_else(|| provider_error("providers.invalid_config"))?;
        let schema = match schemas_document.get(&model.id) {
            Some(document) => {
                build_legacy_model_schema(provider_id, &model.id, media_type, document)?
            }
            None => {
                let mut schema =
                    ModelParameterSchema::new(provider_id, &model.id, &model.id, media_type);
                schema.requires_prompt = true;
                schema
            }
        };
        models.push(ProviderModel::new(
            model.id.clone(),
            model.label.unwrap_or_else(|| model.id.clone()),
            model_type,
        ));
        schemas.insert(model.id, schema);
    }
    let legacy_mappings = parse_legacy_mappings(catalog.legacy_mappings())?;
    let mut descriptor = ProviderDescriptor::new(
        provider_id,
        document.label.unwrap_or_else(|| provider_id.to_owned()),
        document.version.unwrap_or_else(|| "1.0.0".to_owned()),
    );
    descriptor.readme = document.readme;
    descriptor.models = models;
    descriptor.rules = document.rules;
    descriptor.supports_price = document.supports_price.unwrap_or(false);
    descriptor.supports_balance = document.supports_balance.unwrap_or(false);
    descriptor.requires_secret = false;
    descriptor.timeouts = timeouts;
    Ok(ParsedCatalog {
        descriptor,
        schemas,
        legacy_mappings,
        auth: None,
    })
}

fn build_legacy_model_schema(
    provider_id: &str,
    model_id: &str,
    media_type: MediaType,
    document: &Map<String, Value>,
) -> Result<ModelParameterSchema, AppError> {
    let mut schema = ModelParameterSchema::new(provider_id, model_id, model_id, media_type);
    schema.requires_prompt = true;
    for (key, value) in document {
        let Some(parameter) = value.as_object() else {
            return Err(provider_error("providers.invalid_config"));
        };
        let kind = parameter
            .get("type")
            .and_then(Value::as_str)
            .ok_or_else(|| provider_error("providers.invalid_config"))?;
        let value_type = match kind {
            "string" | "text" => ParameterValueType::Text {
                maximum_characters: None,
            },
            "integer" => ParameterValueType::Integer {
                minimum: None,
                maximum: None,
            },
            "number" => ParameterValueType::Number {
                minimum: None,
                maximum: None,
            },
            "boolean" => ParameterValueType::Boolean,
            _ => return Err(provider_error("providers.invalid_config")),
        };
        schema = schema.with_parameter(ParameterSpec::new(key.clone(), value_type));
    }
    Ok(schema)
}

struct PreparedGenerate {
    request: ProviderGenerateRequest,
    leases: Option<MediaLeaseGuard>,
}

pub(crate) struct WasmMediaProvider {
    provider: ProviderHandle,
    provider_id: String,
    descriptor: ProviderDescriptor,
    schemas: HashMap<String, ModelParameterSchema>,
    identity: String,
    granted_origins: BTreeSet<String>,
    legacy_mappings: Vec<LegacyMapping>,
    limits: WasmLimits,
    readiness: Duration,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct WasmLimits {
    pub(crate) inline_bytes: u64,
    pub(crate) staged_bytes: u64,
    pub(crate) image_reference_bytes: u64,
    pub(crate) reference_bytes: u64,
    pub(crate) total_reference_bytes: u64,
}

impl Default for WasmLimits {
    fn default() -> Self {
        Self {
            inline_bytes: MAX_INLINE_ARTIFACT_BYTES,
            staged_bytes: MAX_STAGED_ARTIFACT_BYTES,
            image_reference_bytes: MAX_IMAGE_REFERENCE_BYTES,
            reference_bytes: MAX_REFERENCE_BYTES,
            total_reference_bytes: MAX_TOTAL_REFERENCE_BYTES,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct WasmProviderTiming {
    generate: Option<Duration>,
    download: Option<Duration>,
    readiness: Duration,
}

impl WasmMediaProvider {
    fn new(
        provider_id: &str,
        mut provider: ProviderHandle,
        catalog: ParsedCatalog,
        secret: String,
        identity: String,
        granted_origins: BTreeSet<String>,
        timing: WasmProviderTiming,
    ) -> Self {
        if let Some(auth) = &catalog.auth
            && let Some(origin) = &auth.origin
        {
            let mut binding = ProviderAuth::new(
                origin.clone(),
                auth.path_prefixes.clone(),
                auth.header.clone(),
                Secret::new(secret),
            );
            if let Some(scheme) = &auth.scheme {
                binding = binding.with_scheme(scheme.clone());
            }
            provider = provider.with_auth(binding);
        }
        if let Some(timeout) = timing.generate {
            provider = provider.with_generate_timeout(timeout);
        }
        if let Some(budget) = timing.download {
            provider = provider.with_download_budget(budget);
        }
        Self {
            provider,
            provider_id: provider_id.to_owned(),
            descriptor: catalog.descriptor,
            schemas: catalog.schemas,
            identity,
            granted_origins,
            legacy_mappings: catalog.legacy_mappings,
            limits: WasmLimits::default(),
            readiness: timing.readiness,
        }
    }

    fn convert_artifacts(
        &self,
        artifacts: Vec<ProviderArtifact>,
        expected: Option<MediaType>,
    ) -> Result<Vec<GeneratedMedia>, ProviderError> {
        if artifacts.is_empty() {
            return Err(ProviderError::bad_response(
                "media provider returned no results",
            ));
        }
        let mut inline_total = 0u64;
        let mut output = Vec::with_capacity(artifacts.len());
        for (index, artifact) in artifacts.into_iter().enumerate() {
            let media_type = match &artifact {
                ProviderArtifact::Remote { url, .. } => expected
                    .or_else(|| {
                        Url::parse(url)
                            .ok()
                            .and_then(|url| media_type_from_url(&url))
                    })
                    .ok_or_else(|| {
                        ProviderError::bad_response("media artifact has an unknown media type")
                    })?,
                ProviderArtifact::Inline { media_type, .. } => provider_media_type(*media_type),
                ProviderArtifact::Staged { staging } => provider_media_type(staging.media_type()),
            };
            if expected.is_some_and(|expected| expected != media_type) {
                return Err(ProviderError::bad_response(
                    "media provider returned an unexpected media type",
                ));
            }
            let generated = match artifact {
                ProviderArtifact::Remote {
                    url,
                    expires_at_unix_ms,
                } => {
                    let url = Url::parse(&url)
                        .map_err(|_| ProviderError::bad_response("media url is invalid"))?;
                    if url.scheme() != "https"
                        || !self
                            .granted_origins
                            .contains(&url.origin().ascii_serialization())
                    {
                        return Err(ProviderError::bad_response(
                            "media url origin is not granted",
                        ));
                    }
                    let mime_type = infer_mime(&url, media_type);
                    GeneratedMedia::new(index, media_type, MediaSource::Url(url), mime_type)
                        .with_expiry(expires_at_unix_ms.and_then(|value| i64::try_from(value).ok()))
                }
                ProviderArtifact::Inline { bytes, .. } => {
                    let size = bytes.len() as u64;
                    if size == 0 || size > self.limits.inline_bytes {
                        return Err(ProviderError::invalid_config(
                            "inline media result exceeds the host limit",
                        ));
                    }
                    inline_total = inline_total.saturating_add(size);
                    if inline_total > self.limits.inline_bytes {
                        return Err(ProviderError::invalid_config(
                            "inline media results exceed the host limit",
                        ));
                    }
                    let mime_type = connectors::sniff_media_mime(&bytes)
                        .unwrap_or_else(|| default_mime(media_type))
                        .to_owned();
                    GeneratedMedia::new(index, media_type, MediaSource::Bytes(bytes), mime_type)
                }
                ProviderArtifact::Staged { staging } => {
                    validate_staging_file(&staging, media_type, &self.limits)?;
                    GeneratedMedia::new(
                        index,
                        media_type,
                        MediaSource::Staged {
                            path: staging.path().to_owned(),
                            hash: staging.hash().to_owned(),
                            size: staging.bytes(),
                        },
                        staging.mime_type().to_owned(),
                    )
                }
            };
            output.push(generated);
        }
        Ok(output)
    }

    fn convert_task_data(data: PluginTaskData) -> Result<ProviderTaskData, ProviderError> {
        let extra: Map<String, Value> = serde_json::from_str(data.extra_json())
            .map_err(|_| ProviderError::bad_response("media task data is not a JSON object"))?;
        let encoded = serde_json::to_vec(&extra)
            .map_err(|_| ProviderError::bad_response("media task data is not serializable"))?;
        if encoded.len() > MAX_TASK_EXTRA_BYTES {
            return Err(ProviderError::bad_response(
                "media task data exceeds its size limit",
            ));
        }
        let mut task = ProviderTaskData::default();
        task.remote_id = data
            .remote_id()
            .map(str::to_owned)
            .filter(|remote_id| !remote_id.is_empty());
        task.extra = extra;
        Ok(task)
    }

    async fn prepare_generate(
        &self,
        request: &MediaRequest,
        cancel: &CancellationToken,
    ) -> Result<PreparedGenerate, ProviderError> {
        let (parameters_json, mode) = generate_parameters(request)?;
        let references = collect_references(request);
        let schema = self.schemas.get(&request.selection().model);
        let mut unique: Vec<(&MediaInput, String, MediaType, Vec<u8>, String)> = Vec::new();
        let mut order: Vec<u32> = Vec::with_capacity(references.len());
        let mut total = 0u64;
        for (input, role, media_type) in &references {
            if input.kind() != Some(*media_type) {
                return Err(ProviderError::invalid_config(
                    "media reference does not match its role",
                ));
            }
            if parse_reference_role(role)
                .ok()
                .and_then(providers::ReferenceRole::expected_media_type)
                .is_some_and(|expected| expected != *media_type)
            {
                return Err(ProviderError::invalid_config(
                    "media reference does not match its role",
                ));
            }
            let existing =
                unique
                    .iter()
                    .position(|(candidate, existing_role, existing_type, _, _)| {
                        *candidate == *input
                            && existing_role == role
                            && *existing_type == *media_type
                    });
            let index = match existing {
                Some(index) => index,
                None => {
                    let mut bytes = load_reference_bytes(input, *media_type, cancel).await?;
                    let mut mime_type = input.mime_type.clone();
                    if *media_type == MediaType::Image
                        && let Some(max_bytes) =
                            schema.and_then(|schema| role_max_bytes(schema, role))
                        && bytes.len() as u64 > max_bytes
                    {
                        let compressed =
                            compress_image_to_fit(&bytes, max_bytes).ok_or_else(|| {
                                ProviderError::request_too_large(
                                    RequestBudget::Images,
                                    max_bytes,
                                    Some(bytes.len() as u64),
                                    None,
                                )
                            })?;
                        bytes = compressed;
                        mime_type = "image/jpeg".to_owned();
                    }
                    total = total.saturating_add(bytes.len() as u64);
                    if total > self.limits.total_reference_bytes {
                        return Err(ProviderError::request_too_large(
                            RequestBudget::Images,
                            self.limits.total_reference_bytes,
                            Some(total),
                            None,
                        ));
                    }
                    unique.push((*input, role.clone(), *media_type, bytes, mime_type));
                    unique.len() - 1
                }
            };
            order.push(
                u32::try_from(index)
                    .map_err(|_| ProviderError::invalid_config("too many media references"))?,
            );
        }
        let mut leases = Vec::with_capacity(unique.len());
        let mut lease_meta = Vec::with_capacity(unique.len());
        for (_, role, media_type, bytes, mime_type) in unique {
            let limit = match media_type {
                MediaType::Image => self.limits.image_reference_bytes,
                MediaType::Video | MediaType::Audio => self.limits.reference_bytes,
                _ => self.limits.reference_bytes,
            };
            if bytes.len() as u64 > limit {
                return Err(ProviderError::request_too_large(
                    RequestBudget::Images,
                    limit,
                    Some(bytes.len() as u64),
                    None,
                ));
            }
            leases.push(MediaLease::new(
                MediaBinding::new(
                    format!("reference-{}", leases.len()),
                    plugin_media_type(media_type),
                ),
                mime_type,
                bytes,
            ));
            lease_meta.push((role, media_type));
        }
        let guard = if leases.is_empty() {
            None
        } else {
            Some(
                self.provider
                    .lease_media(leases)
                    .map_err(classify_plugin_error)?,
            )
        };
        let mut plugin_references = Vec::with_capacity(lease_meta.len());
        if let Some(guard) = &guard {
            for ((role, media_type), handle) in lease_meta.iter().zip(guard.iter()) {
                plugin_references.push(ProviderReference::new(
                    role.clone(),
                    handle.clone(),
                    plugin_media_type(*media_type),
                ));
            }
        }
        let prompt = match request {
            MediaRequest::Audio(audio) => audio
                .text
                .clone()
                .or_else(|| audio.prompt.clone())
                .unwrap_or_default(),
            _ => request.prompt().to_owned(),
        };
        let mut plugin_request = ProviderGenerateRequest::new(
            request.selection().model.clone(),
            plugin_media_type(request.media_type()),
            prompt,
            mode,
            parameters_json,
        )
        .with_references(plugin_references)
        .with_reference_order(order);
        if let Some(negative) = request.negative_prompt() {
            plugin_request = plugin_request.with_negative_prompt(negative);
        }
        Ok(PreparedGenerate {
            request: plugin_request,
            leases: guard,
        })
    }

    async fn price_inner(
        &self,
        request: PriceRequest,
        cancel: CancellationToken,
    ) -> Result<Option<ProviderPrice>, ProviderError> {
        let reference_metadata = reference_metadata_json(&request.references);
        let mut plugin_request = ProviderPriceRequest::new(
            request.model,
            serde_json::to_string(&request.parameters)
                .map_err(|_| ProviderError::invalid_config("price parameters are invalid"))?,
            reference_metadata,
        );
        if let Some(kind) = request.kind {
            plugin_request = plugin_request.with_media_type(plugin_media_type(kind));
        }
        let dispatch = ProviderDispatch::new();
        let provider = self.provider.clone().with_dispatch(dispatch.clone());
        let response = provider
            .price(plugin_request, cancel.clone())
            .await
            .map_err(|error| classify_query_error(error, &dispatch, cancel.is_cancelled()))?;
        let Some(response) = response else {
            return Ok(None);
        };
        Ok(Some(parse_price(&response)?))
    }
}

impl providers::MediaProviderPlugin for WasmMediaProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        self.descriptor.clone()
    }

    fn parameter_schema(&self, model_id: &str) -> Option<ModelParameterSchema> {
        self.schemas.get(model_id).cloned()
    }

    fn adapter_identity(&self) -> &str {
        &self.identity
    }

    fn generate(
        &self,
        request: MediaRequest,
        context: providers::PluginContext,
    ) -> BoxFuture<'_, Result<MediaSubmission, ProviderError>> {
        Box::pin(async move {
            let mut prepared = self.prepare_generate(&request, &context.cancel).await?;
            let mut prepared_at = Instant::now();
            let readiness_deadline = prepared_at + self.readiness;
            loop {
                let dispatch = ProviderDispatch::new();
                let provider = self.provider.clone().with_dispatch(dispatch.clone());
                let output = provider
                    .generate(prepared.request.clone(), context.cancel.clone())
                    .await;
                let output = output.map_err(|error| {
                    classify_generate_error(error, &dispatch, context.cancel.is_cancelled())
                })?;
                match output {
                    ProviderSubmission::Deferred(after) => {
                        if self.readiness.is_zero() || Instant::now() >= readiness_deadline {
                            return Err(ProviderError::NotSubmitted);
                        }
                        if prepared_at.elapsed() > Duration::from_secs(600) {
                            prepared.leases.take();
                            prepared = self.prepare_generate(&request, &context.cancel).await?;
                            prepared_at = Instant::now();
                        }
                        let delay = deferred_retry_delay(after);
                        tokio::select! {
                            () = context.cancel.cancelled() => {
                                return Err(ProviderError::NotSubmitted);
                            }
                            () = tokio::time::sleep(delay) => {}
                        }
                    }
                    ProviderSubmission::Pending(data) => {
                        let _leases = prepared.leases;
                        return Ok(MediaSubmission::Accepted(
                            WasmMediaProvider::convert_task_data(data)?,
                        ));
                    }
                    ProviderSubmission::Completed(artifacts) => {
                        let _leases = prepared.leases;
                        return Ok(MediaSubmission::Complete(
                            self.convert_artifacts(artifacts, Some(request.media_type()))?,
                        ));
                    }
                }
            }
        })
    }

    fn resume(
        &self,
        data: ProviderTaskData,
        context: providers::PluginContext,
    ) -> BoxFuture<'_, Result<MediaPoll, ProviderError>> {
        Box::pin(async move {
            let remote_id = data.remote_id.clone();
            let plugin_data = PluginTaskData::new(
                data.remote_id.clone(),
                serde_json::to_string(&data.extra)
                    .map_err(|_| ProviderError::bad_response("task data is invalid"))?,
            );
            let dispatch = ProviderDispatch::new();
            let provider = self.provider.clone().with_dispatch(dispatch.clone());
            let output = provider.resume(plugin_data, context.cancel.clone()).await;
            let dispatched = dispatch.started() != 0 || dispatch.network_failed();
            let output = output.map_err(|error| {
                classify_resume_error(
                    error,
                    remote_id.clone(),
                    dispatched,
                    context.cancel.is_cancelled(),
                )
            })?;
            match output {
                ProviderPoll::Waiting(fraction) => Ok(MediaPoll::Pending(fraction)),
                ProviderPoll::Completed(artifacts) => Ok(MediaPoll::Complete(
                    self.convert_artifacts(artifacts, None)?,
                )),
                ProviderPoll::Failed => Ok(MediaPoll::Failed(ProviderError::task_failed(
                    "media task failed",
                ))),
                ProviderPoll::Cancelled => Ok(MediaPoll::Cancelled),
            }
        })
    }

    fn cancel(
        &self,
        data: ProviderTaskData,
        context: providers::PluginContext,
    ) -> BoxFuture<'_, Result<MediaCancel, ProviderError>> {
        Box::pin(async move {
            let plugin_data = PluginTaskData::new(
                data.remote_id.clone(),
                serde_json::to_string(&data.extra)
                    .map_err(|_| ProviderError::bad_response("task data is invalid"))?,
            );
            let dispatch = ProviderDispatch::new();
            let provider = self.provider.clone().with_dispatch(dispatch.clone());
            let outcome = provider.cancel(plugin_data, context.cancel.clone()).await;
            let outcome = outcome.map_err(|error| {
                classify_query_error(error, &dispatch, context.cancel.is_cancelled())
            })?;
            Ok(match outcome {
                ProviderCancelOutcome::Cancelled => MediaCancel::Confirmed,
                ProviderCancelOutcome::AlreadyFinished
                | ProviderCancelOutcome::Unsupported
                | ProviderCancelOutcome::Unconfirmed => MediaCancel::NotCancellable,
            })
        })
    }

    fn price(
        &self,
        request: PriceRequest,
        context: providers::PluginContext,
    ) -> BoxFuture<'_, Result<Option<ProviderPrice>, ProviderError>> {
        Box::pin(async move { self.price_inner(request, context.cancel).await })
    }

    fn balance(
        &self,
        context: providers::PluginContext,
    ) -> BoxFuture<'_, Result<ProviderBalance, ProviderError>> {
        Box::pin(async move {
            let dispatch = ProviderDispatch::new();
            let provider = self.provider.clone().with_dispatch(dispatch.clone());
            let response = provider
                .balance(context.cancel.clone())
                .await
                .map_err(|error| {
                    classify_query_error(error, &dispatch, context.cancel.is_cancelled())
                })?;
            let Some(response) = response else {
                return Err(ProviderError::unsupported(
                    "media provider does not expose a balance",
                ));
            };
            parse_balance(&response)
        })
    }

    fn legacy_task_data(&self, data: &Map<String, Value>) -> Option<ProviderTaskData> {
        for mapping in &self.legacy_mappings {
            let Some(format) = data
                .get("format")
                .or_else(|| data.get("formatId"))
                .and_then(Value::as_str)
            else {
                continue;
            };
            if format != mapping.format_id() {
                continue;
            }
            let provider = data
                .get("provider")
                .or_else(|| data.get("providerId"))
                .and_then(Value::as_str);
            if provider != Some(self.provider_id.as_str()) {
                continue;
            }
            let remote_key = mapping.remote_id_key().unwrap_or("remoteId");
            let Some(remote_id) = data
                .get(remote_key)
                .or_else(|| data.get("remoteId"))
                .or_else(|| data.get("id"))
                .and_then(Value::as_str)
                .filter(|remote_id| !remote_id.is_empty())
            else {
                continue;
            };
            let mut extra = Map::new();
            for (key, value) in data {
                if matches!(
                    key.as_str(),
                    "format" | "formatId" | "provider" | "providerId"
                ) {
                    continue;
                }
                if matches!(
                    key.as_str(),
                    "remoteId" | "id" | "model" | "mediaType" | "modelId"
                ) {
                    continue;
                }
                if key == remote_key {
                    continue;
                }
                if is_secret_setting_key(key) {
                    continue;
                }
                extra.insert(key.clone(), value.clone());
            }
            let mut task = ProviderTaskData::default();
            task.remote_id = Some(remote_id.to_owned());
            task.extra = extra;
            return Some(task);
        }
        None
    }
}

fn deferred_retry_delay(after: Option<f32>) -> Duration {
    let seconds = after
        .filter(|value| value.is_finite())
        .unwrap_or(5.0)
        .clamp(1.0, 30.0);
    Duration::try_from_secs_f32(seconds).unwrap_or(Duration::from_secs(5))
}

fn role_max_bytes(schema: &ModelParameterSchema, role: &str) -> Option<u64> {
    parse_reference_role(role)
        .ok()
        .and_then(|role| schema.input_role(role))
        .and_then(|input| input.max_bytes)
}

fn compress_image_to_fit(bytes: &[u8], max_bytes: u64) -> Option<Vec<u8>> {
    let mut decoded = image::load_from_memory(bytes).ok()?;
    for edge in [None, Some(2048u32), Some(1536u32)] {
        if let Some(edge) = edge {
            if decoded.width().max(decoded.height()) <= edge {
                continue;
            }
            decoded = decoded.resize(edge, edge, image::imageops::FilterType::Lanczos3);
        }
        for quality in [92u8, 85, 75] {
            let mut cursor = Cursor::new(Vec::new());
            let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut cursor, quality);
            if decoded.write_with_encoder(encoder).is_err() {
                continue;
            }
            let encoded = cursor.into_inner();
            if encoded.len() as u64 <= max_bytes {
                return Some(encoded);
            }
        }
    }
    None
}

fn collect_references(request: &MediaRequest) -> Vec<(&MediaInput, String, MediaType)> {
    let mut references: Vec<(&MediaInput, String, MediaType)> = Vec::new();
    match request {
        MediaRequest::Image(image) => {
            let mut used = BTreeSet::new();
            for slot in &image.slots {
                match slot {
                    providers::InputSlot::Media {
                        role,
                        media_type,
                        index,
                    } => {
                        if *media_type == MediaType::Image
                            && let Some(input) = image.images.get(*index)
                        {
                            used.insert(*index);
                            references.push((input, role.as_str().to_owned(), MediaType::Image));
                        }
                    }
                    providers::InputSlot::Mask => {
                        if let Some(mask) = &image.mask {
                            references.push((
                                mask,
                                providers::ReferenceRole::InpaintMask.as_str().to_owned(),
                                MediaType::Image,
                            ));
                        }
                    }
                    _ => {}
                }
            }
            for (index, input) in image.images.iter().enumerate() {
                if !used.contains(&index) {
                    references.push((
                        input,
                        providers::ReferenceRole::ReferenceImage.as_str().to_owned(),
                        MediaType::Image,
                    ));
                }
            }
            if image.slots.is_empty()
                && let Some(mask) = &image.mask
            {
                references.push((
                    mask,
                    providers::ReferenceRole::InpaintMask.as_str().to_owned(),
                    MediaType::Image,
                ));
            }
        }
        MediaRequest::Video(video) => {
            let mut pushed = BTreeSet::new();
            for slot in &video.reference_order {
                match slot {
                    providers::ReferenceSlot::Text => {}
                    providers::ReferenceSlot::FirstFrame => {
                        if let Some(input) = &video.first_frame {
                            references.push((
                                input,
                                providers::ReferenceRole::FirstFrame.as_str().to_owned(),
                                MediaType::Image,
                            ));
                        }
                    }
                    providers::ReferenceSlot::LastFrame => {
                        if let Some(input) = &video.last_frame {
                            references.push((
                                input,
                                providers::ReferenceRole::LastFrame.as_str().to_owned(),
                                MediaType::Image,
                            ));
                        }
                    }
                    providers::ReferenceSlot::Media { media_type, index } => {
                        push_video_reference(
                            &mut references,
                            &mut pushed,
                            &video.images,
                            &video.videos,
                            &video.audios,
                            *media_type,
                            *index,
                            None,
                        );
                    }
                    providers::ReferenceSlot::Role {
                        role,
                        media_type,
                        index,
                    } => {
                        push_video_reference(
                            &mut references,
                            &mut pushed,
                            &video.images,
                            &video.videos,
                            &video.audios,
                            *media_type,
                            *index,
                            Some(role.as_str()),
                        );
                    }
                    _ => {}
                }
            }
            if video.reference_order.is_empty() {
                if let Some(input) = &video.first_frame {
                    references.push((
                        input,
                        providers::ReferenceRole::FirstFrame.as_str().to_owned(),
                        MediaType::Image,
                    ));
                }
                if let Some(input) = &video.last_frame {
                    references.push((
                        input,
                        providers::ReferenceRole::LastFrame.as_str().to_owned(),
                        MediaType::Image,
                    ));
                }
                for input in &video.images {
                    references.push((
                        input,
                        providers::ReferenceRole::ReferenceImage.as_str().to_owned(),
                        MediaType::Image,
                    ));
                }
                for input in &video.videos {
                    references.push((
                        input,
                        providers::ReferenceRole::ReferenceVideo.as_str().to_owned(),
                        MediaType::Video,
                    ));
                }
                for input in &video.audios {
                    references.push((
                        input,
                        providers::ReferenceRole::AudioReference.as_str().to_owned(),
                        MediaType::Audio,
                    ));
                }
            }
        }
        MediaRequest::Audio(audio) => {
            let mut used_audio = BTreeSet::new();
            let mut used_image = BTreeSet::new();
            for slot in &audio.slots {
                if let providers::InputSlot::Media {
                    role,
                    media_type,
                    index,
                } = slot
                {
                    match media_type {
                        MediaType::Audio => {
                            if let Some(reference) = audio.audios.get(*index) {
                                used_audio.insert(*index);
                                references.push((
                                    &reference.input,
                                    role.as_str().to_owned(),
                                    MediaType::Audio,
                                ));
                            }
                        }
                        MediaType::Image => {
                            if let Some(input) = audio.images.get(*index) {
                                used_image.insert(*index);
                                references.push((
                                    input,
                                    role.as_str().to_owned(),
                                    MediaType::Image,
                                ));
                            }
                        }
                        _ => {}
                    }
                }
            }
            for (index, reference) in audio.audios.iter().enumerate() {
                if !used_audio.contains(&index) {
                    references.push((
                        &reference.input,
                        providers::ReferenceRole::AudioReference.as_str().to_owned(),
                        MediaType::Audio,
                    ));
                }
            }
            for (index, input) in audio.images.iter().enumerate() {
                if !used_image.contains(&index) {
                    references.push((
                        input,
                        providers::ReferenceRole::ReferenceImage.as_str().to_owned(),
                        MediaType::Image,
                    ));
                }
            }
        }
        _ => {}
    }
    references
}

#[expect(
    clippy::too_many_arguments,
    reason = "the collections mirror the request shape"
)]
fn push_video_reference<'a>(
    references: &mut Vec<(&'a MediaInput, String, MediaType)>,
    pushed: &mut BTreeSet<(MediaType, usize)>,
    images: &'a [MediaInput],
    videos: &'a [MediaInput],
    audios: &'a [MediaInput],
    media_type: MediaType,
    index: usize,
    role: Option<&str>,
) {
    if !pushed.insert((media_type, index)) {
        return;
    }
    let input = match media_type {
        MediaType::Image => images.get(index),
        MediaType::Video => videos.get(index),
        MediaType::Audio => audios.get(index),
        _ => None,
    };
    let Some(input) = input else {
        return;
    };
    let default_role = match media_type {
        MediaType::Image => providers::ReferenceRole::ReferenceImage,
        MediaType::Video => providers::ReferenceRole::ReferenceVideo,
        MediaType::Audio => providers::ReferenceRole::AudioReference,
        _ => providers::ReferenceRole::Attachment,
    };
    references.push((
        input,
        role.unwrap_or(default_role.as_str()).to_owned(),
        media_type,
    ));
}

async fn load_reference_bytes(
    input: &MediaInput,
    media_type: MediaType,
    cancel: &CancellationToken,
) -> Result<Vec<u8>, ProviderError> {
    let max = match media_type {
        MediaType::Image => MAX_IMAGE_REFERENCE_BYTES,
        MediaType::Video | MediaType::Audio => MAX_REFERENCE_BYTES,
        _ => MAX_REFERENCE_BYTES,
    };
    match &input.source {
        MediaInputSource::Bytes(bytes) => {
            if bytes.is_empty() || bytes.len() as u64 > max {
                return Err(ProviderError::request_too_large(
                    RequestBudget::Images,
                    max,
                    Some(bytes.len() as u64),
                    None,
                ));
            }
            Ok(bytes.clone())
        }
        MediaInputSource::Base64(encoded) => {
            if encoded.len() as u64 > max.saturating_mul(4) / 3 + 4 {
                return Err(ProviderError::request_too_large(
                    RequestBudget::Images,
                    max,
                    None,
                    None,
                ));
            }
            let bytes = decode_base64(encoded.trim()).ok_or_else(|| {
                ProviderError::invalid_config("media reference is not valid base64")
            })?;
            if bytes.is_empty() || bytes.len() as u64 > max {
                return Err(ProviderError::request_too_large(
                    RequestBudget::Images,
                    max,
                    Some(bytes.len() as u64),
                    None,
                ));
            }
            Ok(bytes)
        }
        MediaInputSource::Url(url) => {
            if url.scheme() != "https" || url.host().is_none() {
                return Err(ProviderError::invalid_config(
                    "media reference url must be https",
                ));
            }
            download_reference(url, max, cancel).await
        }
        _ => Err(ProviderError::unsupported(
            "media reference source is unsupported",
        )),
    }
}

pub(crate) fn decode_base64(encoded: &str) -> Option<Vec<u8>> {
    let mut output = Vec::with_capacity(encoded.len() * 3 / 4);
    let mut buffer = 0u32;
    let mut bits = 0u32;
    let mut padding = false;
    for byte in encoded.bytes() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => {
                padding = true;
                continue;
            }
            b' ' | b'\n' | b'\r' | b'\t' => continue,
            _ => return None,
        };
        if padding {
            return None;
        }
        buffer = (buffer << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            output.push((buffer >> bits) as u8);
            buffer &= (1 << bits) - 1;
        }
    }
    Some(output)
}

async fn download_reference(
    url: &Url,
    max: u64,
    cancel: &CancellationToken,
) -> Result<Vec<u8>, ProviderError> {
    if cancel.is_cancelled() {
        return Err(ProviderError::Cancelled);
    }
    let origin = connectors::AllowedOrigin::parse(&url.origin().ascii_serialization())
        .map_err(|_| ProviderError::invalid_config("media reference url has no host"))?;
    let client =
        WebClient::new(SearchOptions::default(), FetchOptions::default()).map_err(|_| {
            ProviderError::Network {
                message: "media reference client unavailable".to_owned(),
            }
        })?;
    let policy = HttpPolicy::new_origins(vec![origin])
        .with_response_limit(max as usize)
        .map_err(|_| ProviderError::invalid_config("media reference url is invalid"))?
        .with_follow_redirects(false);
    let request = HttpRequest::new(
        "GET"
            .parse()
            .map_err(|_| ProviderError::invalid_config("media reference method"))?,
        url.as_str(),
    );
    let response = client
        .request(
            request,
            policy,
            RequestContext::new(Instant::now() + REFERENCE_DOWNLOAD_TIMEOUT, cancel.clone()),
        )
        .await
        .map_err(|error| {
            if cancel.is_cancelled() || error.kind() == connectors::ConnectorErrorCode::Cancelled {
                ProviderError::Cancelled
            } else {
                ProviderError::Network {
                    message: error.to_string(),
                }
            }
        })?;
    let (status, _, body) = response.into_parts();
    if !(200..300).contains(&status) {
        return Err(ProviderError::Network {
            message: format!("media reference download failed with status {status}"),
        });
    }
    if body.is_empty() || body.len() as u64 > max {
        return Err(ProviderError::request_too_large(
            RequestBudget::Images,
            max,
            Some(body.len() as u64),
            None,
        ));
    }
    Ok(body)
}

fn validate_staging_file(
    staging: &StagingFile,
    media_type: MediaType,
    limits: &WasmLimits,
) -> Result<(), ProviderError> {
    if provider_media_type(staging.media_type()) != media_type {
        return Err(ProviderError::bad_response(
            "staged media result has an unexpected media type",
        ));
    }
    if staging.bytes() == 0 || staging.bytes() > limits.staged_bytes {
        return Err(ProviderError::bad_response(
            "staged media result exceeds the host limit",
        ));
    }
    if !staging.path().starts_with(STAGING_PREFIX)
        || staging.hash().is_empty()
        || staging.mime_type().is_empty()
    {
        return Err(ProviderError::bad_response(
            "staged media result has an invalid path",
        ));
    }
    Ok(())
}

fn infer_mime(url: &Url, media_type: MediaType) -> String {
    let extension = url
        .path()
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let mime = match extension.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        "tiff" => "image/tiff",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "ogv" => "video/ogg",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "weba" => "audio/webm",
        "flac" => "audio/flac",
        "aac" => "audio/aac",
        "m4a" => "audio/mp4",
        "opus" => "audio/opus",
        "pcm" => "audio/pcm",
        _ => default_mime(media_type),
    };
    if mime.starts_with(media_type.mime_prefix()) {
        mime.to_owned()
    } else {
        default_mime(media_type).to_owned()
    }
}

fn default_mime(media_type: MediaType) -> &'static str {
    match media_type {
        MediaType::Image => "image/png",
        MediaType::Video => "video/mp4",
        MediaType::Audio => "audio/wav",
        _ => "application/octet-stream",
    }
}

fn media_type_from_url(url: &Url) -> Option<MediaType> {
    let extension = url
        .path()
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    match extension.as_str() {
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "avif" | "bmp" | "tiff" => Some(MediaType::Image),
        "mp4" | "webm" | "mov" | "ogv" => Some(MediaType::Video),
        "mp3" | "wav" | "ogg" | "weba" | "flac" | "aac" | "m4a" | "opus" | "pcm" => {
            Some(MediaType::Audio)
        }
        _ => None,
    }
}

fn plugin_media_type(media_type: MediaType) -> PluginMediaType {
    match media_type {
        MediaType::Image => PluginMediaType::Image,
        MediaType::Video => PluginMediaType::Video,
        MediaType::Audio => PluginMediaType::Audio,
        _ => PluginMediaType::Image,
    }
}

fn provider_media_type(media_type: PluginMediaType) -> MediaType {
    match media_type {
        PluginMediaType::Image => MediaType::Image,
        PluginMediaType::Video => MediaType::Video,
        PluginMediaType::Audio => MediaType::Audio,
    }
}

fn generate_parameters(request: &MediaRequest) -> Result<(String, String), ProviderError> {
    let mut values = request.selection().other.clone();
    let mode = match request {
        MediaRequest::Image(image) => {
            insert_optional(&mut values, "size", image.size.as_deref().map(Value::from));
            insert_optional(
                &mut values,
                "ratio",
                image.ratio.as_deref().map(Value::from),
            );
            insert_optional(&mut values, "n", image.n.map(Value::from));
            insert_optional(
                &mut values,
                "quality",
                image.quality.as_deref().map(Value::from),
            );
            insert_optional(
                &mut values,
                "output_format",
                image.output_format.as_deref().map(Value::from),
            );
            String::new()
        }
        MediaRequest::Video(video) => {
            insert_optional(
                &mut values,
                "duration",
                video.duration.map(json_number_from_f64),
            );
            insert_optional(
                &mut values,
                "resolution",
                video.resolution.as_deref().map(Value::from),
            );
            insert_optional(
                &mut values,
                "ratio",
                video.ratio.as_deref().map(Value::from),
            );
            insert_optional(
                &mut values,
                "fps",
                video.frame_rate.map(json_number_from_f64),
            );
            insert_optional(
                &mut values,
                "generate_audio",
                video.generate_audio.map(Value::from),
            );
            insert_optional(&mut values, "watermark", video.watermark.map(Value::from));
            match &video.mode {
                Some(VideoMode::Named(name)) => name.clone(),
                Some(VideoMode::References(references)) => {
                    let counts = |media_type: MediaType| {
                        references
                            .iter()
                            .find(|reference| reference.media_type == media_type)
                            .map(|reference| reference.count)
                            .unwrap_or(0)
                    };
                    format!(
                        "image={},video={},audio={}",
                        counts(MediaType::Image),
                        counts(MediaType::Video),
                        counts(MediaType::Audio)
                    )
                }
                Some(_) | None => String::new(),
            }
        }
        MediaRequest::Audio(audio) => {
            insert_optional(
                &mut values,
                "voice",
                audio.voice.as_deref().map(Value::from),
            );
            insert_optional(
                &mut values,
                "format",
                audio.format.as_deref().map(Value::from),
            );
            insert_optional(
                &mut values,
                "sample_rate",
                audio.sample_rate.map(Value::from),
            );
            insert_optional(&mut values, "speed", audio.speed.map(json_number_from_f64));
            insert_optional(
                &mut values,
                "volume",
                audio.volume.map(json_number_from_f64),
            );
            insert_optional(&mut values, "pitch", audio.pitch.map(json_number_from_f64));
            insert_optional(
                &mut values,
                "emotion",
                audio.emotion.as_deref().map(Value::from),
            );
            insert_optional(
                &mut values,
                "language",
                audio.language.as_deref().map(Value::from),
            );
            insert_optional(
                &mut values,
                "normalize_text",
                audio.normalize_text.map(Value::from),
            );
            String::new()
        }
        _ => String::new(),
    };
    let encoded = serde_json::to_string(&Value::Object(values))
        .map_err(|_| ProviderError::invalid_config("media parameters are invalid"))?;
    Ok((encoded, mode))
}

fn insert_optional(values: &mut Map<String, Value>, key: &str, value: Option<Value>) {
    if let Some(value) = value {
        values.insert(key.to_owned(), value);
    }
}

fn reference_metadata_json(references: &BTreeMap<String, Vec<PriceReference>>) -> String {
    let mut encoded = Map::new();
    for (role, entries) in references {
        let values = entries
            .iter()
            .map(|reference| {
                json!({
                    "mimeType": reference.mime_type,
                    "sizeBytes": reference.size_bytes,
                    "width": reference.width,
                    "height": reference.height,
                    "duration": reference.duration,
                    "frameRate": reference.frame_rate,
                })
            })
            .collect::<Vec<_>>();
        encoded.insert(role.clone(), Value::Array(values));
    }
    Value::Object(encoded).to_string()
}

fn parse_price(response: &str) -> Result<ProviderPrice, ProviderError> {
    let value: Value = serde_json::from_str(response)
        .map_err(|_| ProviderError::bad_response("media price is not valid JSON"))?;
    let object = value
        .as_object()
        .ok_or_else(|| ProviderError::bad_response("media price is not an object"))?;
    if let Some(amount) = object.get("amount") {
        let amount = finite_non_negative(amount)
            .ok_or_else(|| ProviderError::bad_response("media price amount is invalid"))?;
        let currency = object
            .get("currency")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let price = if currency.is_empty() {
            amount.to_string()
        } else {
            format!("{amount} {currency}")
        };
        let mut price_value = ProviderPrice::default();
        price_value.price = price;
        price_value.total_amount = Some(amount);
        return Ok(price_value);
    }
    let price = object
        .get("price")
        .and_then(Value::as_str)
        .ok_or_else(|| ProviderError::bad_response("media price is missing"))?;
    let tips = object.get("tips").and_then(Value::as_str).unwrap_or("");
    let total_amount = object
        .get("totalAmount")
        .map(|value| {
            finite_non_negative(value)
                .ok_or_else(|| ProviderError::bad_response("media price total is invalid"))
        })
        .transpose()?;
    let mut result = ProviderPrice::default();
    result.price = price.to_owned();
    result.tips = tips.to_owned();
    result.total_amount = total_amount;
    Ok(result)
}

fn parse_balance(response: &str) -> Result<ProviderBalance, ProviderError> {
    let value: Value = serde_json::from_str(response)
        .map_err(|_| ProviderError::bad_response("media balance is not valid JSON"))?;
    let object = value
        .as_object()
        .ok_or_else(|| ProviderError::bad_response("media balance is not an object"))?;
    if object.contains_key("amount") {
        let amount = object
            .get("amount")
            .and_then(finite_non_negative)
            .ok_or_else(|| ProviderError::bad_response("media balance amount is invalid"))?;
        let unit = object
            .get("currency")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let mut balance = ProviderBalance::new(amount, unit, providers::KeyBalance::Unlimited);
        balance.total_consumption = None;
        balance.total_recharge = None;
        return Ok(balance);
    }
    let balance = object
        .get("balance")
        .and_then(finite_non_negative)
        .ok_or_else(|| ProviderError::bad_response("media balance is invalid"))?;
    let unit = object
        .get("unit")
        .and_then(Value::as_str)
        .ok_or_else(|| ProviderError::bad_response("media balance unit is missing"))?;
    let key_balance = match object.get("keyBalance") {
        None | Some(Value::Null) => providers::KeyBalance::Unavailable,
        Some(Value::String(state)) => match state.as_str() {
            "unavailable" => providers::KeyBalance::Unavailable,
            "unlimited" => providers::KeyBalance::Unlimited,
            "limited" => providers::KeyBalance::Limited(
                object
                    .get("keyBalanceValue")
                    .and_then(finite_non_negative)
                    .unwrap_or(0.0),
            ),
            _ => {
                return Err(ProviderError::bad_response(
                    "media key balance state is invalid",
                ));
            }
        },
        Some(value) => {
            let Some(value) = value.as_object() else {
                return Err(ProviderError::bad_response("media key balance is invalid"));
            };
            let state = value
                .get("state")
                .and_then(Value::as_str)
                .ok_or_else(|| ProviderError::bad_response("media key balance state is missing"))?;
            match state {
                "unavailable" => providers::KeyBalance::Unavailable,
                "unlimited" => providers::KeyBalance::Unlimited,
                "limited" => providers::KeyBalance::Limited(
                    value
                        .get("value")
                        .and_then(finite_non_negative)
                        .unwrap_or(0.0),
                ),
                _ => {
                    return Err(ProviderError::bad_response(
                        "media key balance state is invalid",
                    ));
                }
            }
        }
    };
    let total_consumption = object
        .get("totalConsumption")
        .map(|value| {
            finite_non_negative(value)
                .ok_or_else(|| ProviderError::bad_response("media balance consumption is invalid"))
        })
        .transpose()?;
    let total_recharge = object
        .get("totalRecharge")
        .map(|value| {
            finite_non_negative(value)
                .ok_or_else(|| ProviderError::bad_response("media balance recharge is invalid"))
        })
        .transpose()?;
    let mut result = ProviderBalance::new(balance, unit, key_balance);
    result.total_consumption = total_consumption;
    result.total_recharge = total_recharge;
    Ok(result)
}

fn finite_non_negative(value: &Value) -> Option<f64> {
    let number = match value {
        Value::Number(number) => number.as_f64()?,
        Value::String(text) => text.trim().parse::<f64>().ok()?,
        Value::Bool(_) | Value::Null | Value::Array(_) | Value::Object(_) => return None,
    };
    (number.is_finite() && (0.0..=MAX_PRICE).contains(&number)).then_some(number)
}

fn ambiguous_after_accept(error: &PluginError) -> bool {
    matches!(
        error.code(),
        PluginErrorCode::Timeout | PluginErrorCode::Trap | PluginErrorCode::Cancelled
    ) && error.domain_code().is_none()
}

fn attach_detail_key(error: ProviderError, detail_key: Option<String>) -> ProviderError {
    match detail_key {
        Some(detail_key) if !detail_key.trim().is_empty() => error.with_detail_key(detail_key),
        _ => error,
    }
}

fn is_network_failure(error: &PluginError, dispatch: &ProviderDispatch) -> bool {
    error.code() == PluginErrorCode::CapabilityUnavailable
        && error.domain_code().is_none()
        && dispatch.network_failed()
}

fn classify_generate_error(
    error: PluginError,
    dispatch: &ProviderDispatch,
    outer_cancelled: bool,
) -> ProviderError {
    let dispatched = dispatch.started() != 0;
    if outer_cancelled || !is_network_failure(&error, dispatch) {
        return classify_call_error(error, dispatched, outer_cancelled);
    }
    if dispatched {
        ProviderError::ResultUnknown { remote_id: None }
            .with_detail_key("providers.connection_interrupted")
    } else {
        ProviderError::NotSubmitted
    }
}

fn classify_query_error(
    error: PluginError,
    dispatch: &ProviderDispatch,
    outer_cancelled: bool,
) -> ProviderError {
    if outer_cancelled || !is_network_failure(&error, dispatch) {
        return classify_call_error(error, dispatch.started() != 0, outer_cancelled);
    }
    ProviderError::Network {
        message: "media plugin reported a network failure".to_owned(),
    }
}

fn classify_call_error(
    error: PluginError,
    dispatched: bool,
    outer_cancelled: bool,
) -> ProviderError {
    let detail_key = error.detail_key().map(ToOwned::to_owned);
    if let Some(domain) = error.domain_code().and_then(domain_error) {
        return attach_detail_key(domain, detail_key);
    }
    if outer_cancelled {
        return ProviderError::Cancelled;
    }
    match error.code() {
        PluginErrorCode::Timeout | PluginErrorCode::Trap | PluginErrorCode::Cancelled => {
            let classified = if dispatched {
                ProviderError::ResultUnknown { remote_id: None }
            } else {
                ProviderError::NotSubmitted
            };
            attach_detail_key(classified, detail_key)
        }
        _ => classify_plugin_error(error),
    }
}

fn classify_resume_error(
    error: PluginError,
    remote_id: Option<String>,
    dispatched: bool,
    outer_cancelled: bool,
) -> ProviderError {
    let detail_key = error.detail_key().map(ToOwned::to_owned);
    if let Some(domain) = error.domain_code().and_then(domain_error) {
        let classified = match domain {
            ProviderError::ResultUnknown { .. } => ProviderError::ResultUnknown {
                remote_id: remote_id.clone(),
            },
            domain => domain,
        };
        return attach_detail_key(classified, detail_key);
    }
    if outer_cancelled {
        return ProviderError::Cancelled;
    }
    if ambiguous_after_accept(&error) || dispatched {
        return ProviderError::ResultUnknown { remote_id };
    }
    classify_call_error(error, false, outer_cancelled)
}

fn classify_plugin_error(error: PluginError) -> ProviderError {
    let detail_key = error.detail_key().map(ToOwned::to_owned);
    if let Some(domain) = error.domain_code().and_then(domain_error) {
        return attach_detail_key(domain, detail_key);
    }
    let classified = match error.code() {
        PluginErrorCode::PermissionDenied => {
            ProviderError::invalid_config("media plugin permission denied")
        }
        PluginErrorCode::ResourceLimit => ProviderError::request_too_large(
            RequestBudget::Upstream,
            MAX_STAGED_ARTIFACT_BYTES,
            None,
            None,
        ),
        PluginErrorCode::Timeout | PluginErrorCode::Trap => {
            ProviderError::bad_response("media plugin call failed")
        }
        PluginErrorCode::Cancelled => ProviderError::Cancelled,
        PluginErrorCode::StaleHandle | PluginErrorCode::CapabilityUnavailable => {
            ProviderError::unsupported("media plugin capability is unavailable")
        }
        PluginErrorCode::ConfigConflict
        | PluginErrorCode::InvalidPackage
        | PluginErrorCode::IncompatibleVersion
        | PluginErrorCode::NotNewer
        | PluginErrorCode::LegacyUnsupported
        | PluginErrorCode::InvalidUi
        | PluginErrorCode::NodeConflict
        | PluginErrorCode::NodeBusy
        | PluginErrorCode::PluginBusy
        | PluginErrorCode::LeaseExpired
        | PluginErrorCode::InvalidInput
        | PluginErrorCode::KvLimitExceeded
        | PluginErrorCode::ReadOnly => {
            ProviderError::invalid_config("media plugin returned an invalid catalog")
        }
    };
    attach_detail_key(classified, detail_key)
}

fn domain_error(code: &str) -> Option<ProviderError> {
    match code {
        "providers.unauthorized" => Some(ProviderError::Unauthorized { status: 401 }),
        "providers.rate_limited" => Some(ProviderError::RateLimited {
            retry_after_seconds: None,
        }),
        "providers.server_error" => Some(ProviderError::Server { status: 500 }),
        "providers.network" => Some(ProviderError::Network {
            message: "media plugin reported a network failure".to_owned(),
        }),
        "providers.bad_response" => Some(ProviderError::bad_response(
            "media plugin reported an invalid response",
        )),
        "providers.task_failed" => Some(ProviderError::task_failed("media task failed")),
        "providers.result_unknown" => Some(ProviderError::ResultUnknown { remote_id: None }),
        "providers.unsupported" => Some(ProviderError::unsupported(
            "media plugin does not support this call",
        )),
        "providers.invalid_config" => Some(ProviderError::invalid_config(
            "media plugin reported an invalid configuration",
        )),
        "providers.request_too_large" => Some(ProviderError::request_too_large(
            RequestBudget::Upstream,
            MAX_STAGED_ARTIFACT_BYTES,
            None,
            None,
        )),
        "providers.cancelled" => Some(ProviderError::Cancelled),
        "providers.audio_conversion_unavailable" => Some(ProviderError::ConversionUnavailable {
            tool: "ffmpeg".to_owned(),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CONNECTION_KEY_PATH, LEGACY_CONNECTION_KEY_PATH, LoopbackGrant, WasmLimits,
        canonical_auth_origin, classify_call_error, classify_generate_error, classify_query_error,
        classify_resume_error, compress_image_to_fit,
        decode_base64, deferred_retry_delay, extract_provider_configs, extract_secret,
        generate_parameters, hmac_sha256_hex, infer_mime, load_or_create_connection_key,
        load_template_bytes, media_type_from_url, parse_balance, parse_price,
        parse_provider_catalog, parse_provider_rules, valid_auth_header,
        validate_provider_settings, validate_staging_file,
    };
    use plugins::{
        PluginError, PluginErrorCode, PluginMediaType, ProviderCatalog, ProviderDispatch,
        StagingFile,
    };
    use providers::{
        AudioRequest, MediaRequest, MediaSelection, PromptLanguage, PromptPolicy, PromptSlotSyntax,
        ProviderError, ReferenceExpansion, RequestBudget, ServerRewrite, SlotNumbering,
        VideoPromptFormat, VideoRequest,
    };
    use semver::Version;
    use serde_json::{Map, Value, json};
    use std::collections::BTreeSet;
    use types::CancellationToken;
    use workspace::{Workspace, WorkspacePath, WorkspaceRoot, WriteMode};

    #[test]
    fn hmac_sha256_matches_rfc_4231_vectors() {
        assert_eq!(
            hmac_sha256_hex(&[0x0b; 20], b"Hi There"),
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
        );
        assert_eq!(
            hmac_sha256_hex(b"Jefe", b"what do ya want for nothing?"),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        assert_eq!(
            hmac_sha256_hex(
                &[0xaa; 131],
                b"Test Using Larger Than Block-Size Key - Hash Key First"
            ),
            "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"
        );
        assert_eq!(
            hmac_sha256_hex(
                &[0xaa; 131],
                b"This is a test using a larger than block-size key and a larger than block-size data. The key needs to be hashed before being used by the HMAC algorithm."
            ),
            "9b09ffa71b942fcb27635fbcd5b0e944bfdc63644f0713938a7f51535c3a35e2"
        );
    }

    fn catalog(descriptor: Value, schemas: Value) -> ProviderCatalog {
        ProviderCatalog::new(descriptor.to_string(), schemas.to_string(), Vec::new())
    }

    fn current_descriptor() -> Value {
        json!({
            "id": "google",
            "label": "Google Gemini",
            "version": "1.0.0",
            "supportsPrice": true,
            "supportsBalance": false,
            "timeouts": { "submitMs": 30000, "taskMs": 900000, "downloadMs": 120000 },
            "auth": {
                "header": "X-Goog-Api-Key",
                "origin": "HTTPS://GenerativeLanguage.Googleapis.com/",
                "pathPrefixes": ["/v1beta/", "/upload/v1beta/"]
            },
            "rules": [
                { "field": "region", "type": "select", "label": "Region", "value": "global",
                  "options": [{ "value": "global", "label": "Global" }] }
            ],
            "models": [
                { "id": "gemini-nano-banana-3", "label": "Nano Banana 3", "type": "image" }
            ]
        })
    }

    fn current_schemas() -> Value {
        json!({
            "gemini-nano-banana-3": {
                "family": "gemini-image",
                "mediaType": "image",
                "parameters": [
                    { "key": "size", "label": "Size", "type": "text", "default": "1K" },
                    { "key": "n", "type": "integer", "minimum": 1, "maximum": 4 }
                ],
                "inputRoles": [
                    { "role": "reference-image", "mediaType": "image", "minimum": 0, "maximum": 14 }
                ],
                "supportsNegativePrompt": true,
                "requiresPrompt": true
            }
        })
    }

    fn grants(origin: &str) -> BTreeSet<String> {
        BTreeSet::from([origin.to_owned()])
    }

    fn no_loopback() -> LoopbackGrant<'static> {
        LoopbackGrant {
            permitted: false,
            confirmed_origin: None,
        }
    }

    #[test]
    fn current_catalog_parses_and_canonicalises_auth() {
        let parsed = parse_provider_catalog(
            "google",
            &Version::new(1, 1, 0),
            &catalog(current_descriptor(), current_schemas()),
            &grants("https://generativelanguage.googleapis.com"),
            no_loopback(),
            &Map::new(),
        )
        .expect("catalog");
        assert_eq!(parsed.descriptor.id, "google");
        assert!(parsed.descriptor.requires_secret);
        assert_eq!(parsed.descriptor.models.len(), 1);
        let auth = parsed.auth.expect("auth");
        assert_eq!(
            auth.origin.as_deref(),
            Some("https://generativelanguage.googleapis.com")
        );
        assert_eq!(auth.header, "x-goog-api-key");
        assert_eq!(auth.path_prefixes.len(), 2);
        let schema = parsed.schemas.get("gemini-nano-banana-3").expect("schema");
        assert_eq!(schema.family, "gemini-image");
        assert_eq!(schema.parameters.len(), 2);
        assert_eq!(schema.parameters[0].label(), Some("Size"));
        assert_eq!(schema.input_roles.len(), 1);
        assert!(schema.supports_negative_prompt);
    }

    #[test]
    fn current_catalog_rejects_unknown_fields_and_reserved_rules() {
        let mut descriptor = current_descriptor();
        descriptor["extra"] = Value::Bool(true);
        let error = parse_provider_catalog(
            "google",
            &Version::new(1, 1, 0),
            &catalog(descriptor, current_schemas()),
            &grants("https://generativelanguage.googleapis.com"),
            no_loopback(),
            &Map::new(),
        )
        .expect_err("unknown field");
        assert_eq!(error.code().as_str(), "providers.invalid_config");

        let mut descriptor = current_descriptor();
        descriptor["rules"] = json!([
            { "field": "apiKey", "type": "input", "label": "Key" }
        ]);
        let error = parse_provider_catalog(
            "google",
            &Version::new(1, 1, 0),
            &catalog(descriptor, current_schemas()),
            &grants("https://generativelanguage.googleapis.com"),
            no_loopback(),
            &Map::new(),
        )
        .expect_err("reserved rule");
        assert_eq!(error.code().as_str(), "providers.invalid_config");
    }

    #[test]
    fn current_catalog_requires_a_granted_auth_origin() {
        let error = parse_provider_catalog(
            "google",
            &Version::new(1, 1, 0),
            &catalog(current_descriptor(), current_schemas()),
            &grants("https://example.com"),
            no_loopback(),
            &Map::new(),
        )
        .expect_err("ungranted origin");
        assert_eq!(error.code().as_str(), "providers.invalid_config");
    }

    #[test]
    fn authorization_is_a_valid_auth_header_but_cookies_are_not() {
        assert!(valid_auth_header("authorization"));
        for blocked in ["cookie", "host", "content-length", "proxy-authorization"] {
            assert!(!valid_auth_header(blocked), "{blocked}");
        }
    }

    #[test]
    fn bearer_prefixes_are_stripped_once() {
        let mut config = Map::new();
        config.insert("apiKey".to_owned(), json!("Bearer sk-live"));
        assert_eq!(extract_secret(&config, Some("Bearer")), "sk-live");
        config.insert("apiKey".to_owned(), json!("bEaReR   sk-live"));
        assert_eq!(extract_secret(&config, Some("Bearer")), "sk-live");
        config.insert("apiKey".to_owned(), json!("sk-live"));
        assert_eq!(extract_secret(&config, Some("Bearer")), "sk-live");
        config.insert("apiKey".to_owned(), json!("Bearer sk-live"));
        assert_eq!(extract_secret(&config, None), "Bearer sk-live");
    }

    #[test]
    fn auth_origins_reject_paths_ports_and_credentials() {
        assert_eq!(
            canonical_auth_origin("HTTPS://Example.COM:443/").expect("origin"),
            "https://example.com"
        );
        for invalid in [
            "https://example.com/v1/",
            "https://example.com:8443/",
            "https://user@example.com/",
            "http://example.com/",
            "https://example.com/?key=1",
        ] {
            assert!(
                canonical_auth_origin(invalid).is_err(),
                "accepted {invalid}"
            );
        }
    }

    #[test]
    fn legacy_catalog_uses_compatibility_defaults() {
        let catalog = catalog(
            json!({
                "provider": "fake-media",
                "models": [
                    { "id": "fake-image", "mediaType": "image" },
                    { "id": "fake-video", "type": "video" }
                ]
            }),
            json!({
                "fake-image": { "prompt": { "type": "string" } },
                "fake-video": { "prompt": { "type": "string" } }
            }),
        );
        let parsed = parse_provider_catalog(
            "fake-media",
            &Version::new(1, 0, 0),
            &catalog,
            &BTreeSet::new(),
            no_loopback(),
            &Map::new(),
        )
        .expect("legacy catalog");
        assert_eq!(parsed.descriptor.label, "fake-media");
        assert!(!parsed.descriptor.requires_secret);
        assert!(!parsed.descriptor.supports_price);
        assert!(parsed.auth.is_none());
        assert_eq!(parsed.descriptor.models.len(), 2);
        assert_eq!(parsed.descriptor.models[0].label, "fake-image");
        let schema = parsed.schemas.get("fake-image").expect("schema");
        assert_eq!(schema.family, "fake-image");
        assert_eq!(schema.parameters.len(), 1);
        assert!(schema.requires_prompt);
        assert!(schema.input_roles.is_empty());
    }

    #[test]
    fn rules_validate_types_ranges_and_select_values() {
        let rules = vec![
            json!({ "field": "region", "type": "select", "label": "Region",
                    "options": [{ "value": "global", "label": "Global" }] }),
            json!({ "field": "retries", "type": "number", "label": "Retries",
                    "minimum": 0.0, "maximum": 5.0 }),
            json!({ "field": "name", "type": "input", "label": "Name" }),
            json!({ "field": "enabled", "type": "boolean", "label": "Enabled" }),
        ];
        assert_eq!(parse_provider_rules(&rules).expect("rules").len(), 4);
        let mut settings = Map::new();
        settings.insert("region".into(), json!("global"));
        settings.insert("retries".into(), json!(2));
        settings.insert("name".into(), json!("x"));
        settings.insert("enabled".into(), json!(true));
        validate_provider_settings(&rules, &settings).expect("settings");
        settings.insert("unknown".into(), json!(true));
        assert!(validate_provider_settings(&rules, &settings).is_err());
        settings.remove("unknown");
        settings.insert("retries".into(), json!(9));
        assert!(validate_provider_settings(&rules, &settings).is_err());
        settings.insert("retries".into(), json!(2));
        settings.insert("region".into(), json!("other"));
        assert!(validate_provider_settings(&rules, &settings).is_err());
    }

    #[test]
    fn rule_title_keys_are_accepted_for_display_localization() {
        let rules = vec![
            json!({
                "field": "region",
                "type": "select",
                "label": "Region",
                "titleKey": "providers.rules.example.region",
                "options": [{ "value": "global", "label": "Global" }]
            }),
            json!({
                "field": "note",
                "type": "input",
                "label": "Note",
                "titleKey": "providers.rules.example.note"
            }),
        ];
        assert_eq!(parse_provider_rules(&rules).expect("rules").len(), 2);
    }

    #[test]
    fn required_rule_values_must_be_present() {
        let rules = vec![
            json!({ "field": "name", "type": "input", "label": "Name", "required": true }),
            json!({ "field": "note", "type": "input", "label": "Note" }),
        ];
        let error = validate_provider_settings(&rules, &Map::new()).expect_err("missing required");
        assert_eq!(error.code().as_str(), "providers.invalid_config");
        let mut settings = Map::new();
        settings.insert("name".into(), json!("x"));
        validate_provider_settings(&rules, &settings).expect("required value");
        assert!(
            parse_provider_rules(&[json!({
                "field": "name", "type": "input", "label": "Name", "required": "yes"
            })])
            .is_err()
        );
    }

    #[test]
    fn price_and_balance_accept_both_catalog_shapes() {
        let price =
            parse_price(r#"{"price":"$0.01","tips":"offline","totalAmount":0.01}"#).expect("price");
        assert_eq!(price.price, "$0.01");
        assert_eq!(price.total_amount, Some(0.01));
        let legacy = parse_price(r#"{"amount":"1.00","currency":"USD"}"#).expect("legacy price");
        assert_eq!(legacy.price, "1 USD");
        assert_eq!(legacy.total_amount, Some(1.0));
        assert!(parse_price(r#"{"price":"x","totalAmount":-1}"#).is_err());

        let balance = parse_balance(r#"{"balance":1.5,"unit":"USD","keyBalance":"unlimited"}"#)
            .expect("balance");
        assert_eq!(balance.balance, 1.5);
        let legacy = parse_balance(r#"{"amount":"10.00","currency":"USD"}"#).expect("legacy");
        assert_eq!(legacy.balance, 10.0);
        assert!(parse_balance(r#"{"balance":-1,"unit":"USD"}"#).is_err());
    }

    #[test]
    fn staging_validation_checks_type_size_path_and_hash() {
        let limits = WasmLimits::default();
        let valid = StagingFile::new(
            "token",
            ".openflow/tasks/staging/abc/0.png",
            "hash",
            3,
            PluginMediaType::Image,
            "image/png",
        );
        validate_staging_file(&valid, providers::MediaType::Image, &limits).expect("valid");
        let wrong_type = StagingFile::new(
            "token",
            ".openflow/tasks/staging/abc/0.png",
            "hash",
            3,
            PluginMediaType::Video,
            "image/png",
        );
        assert!(validate_staging_file(&wrong_type, providers::MediaType::Image, &limits).is_err());
        let wrong_path = StagingFile::new(
            "token",
            "media/out.png",
            "hash",
            3,
            PluginMediaType::Image,
            "image/png",
        );
        assert!(validate_staging_file(&wrong_path, providers::MediaType::Image, &limits).is_err());
        let empty = StagingFile::new(
            "token",
            ".openflow/tasks/staging/abc/0.png",
            "",
            0,
            PluginMediaType::Image,
            "image/png",
        );
        assert!(validate_staging_file(&empty, providers::MediaType::Image, &limits).is_err());
    }

    #[test]
    fn base64_references_decode_strictly() {
        assert_eq!(decode_base64("aGVsbG8=").expect("base64"), b"hello");
        assert_eq!(
            decode_base64("aGVsbG8").expect("base64 without padding"),
            b"hello"
        );
        assert!(decode_base64("not base64!").is_none());
        assert!(decode_base64("aGVsbG8=garbage").is_none());
    }

    #[test]
    fn plugin_failures_are_classified() {
        let timeout = PluginError::new(PluginErrorCode::Timeout);
        assert!(matches!(
            classify_call_error(timeout.clone(), false, false),
            ProviderError::NotSubmitted
        ));
        assert!(matches!(
            classify_call_error(timeout, true, false),
            ProviderError::ResultUnknown { .. }
        ));
        let cancelled = PluginError::new(PluginErrorCode::Cancelled);
        assert!(matches!(
            classify_call_error(cancelled.clone(), false, false),
            ProviderError::NotSubmitted
        ));
        assert!(matches!(
            classify_call_error(cancelled, true, false),
            ProviderError::ResultUnknown { .. }
        ));
        let rate_limited =
            PluginError::new(PluginErrorCode::Trap).with_domain_code("providers.rate_limited");
        assert!(matches!(
            classify_call_error(rate_limited, true, false),
            ProviderError::RateLimited { .. }
        ));
        let permission = PluginError::new(PluginErrorCode::PermissionDenied);
        assert!(matches!(
            classify_call_error(permission, false, false),
            ProviderError::InvalidConfig { .. }
        ));
        let too_large = PluginError::new(PluginErrorCode::ResourceLimit);
        assert!(matches!(
            classify_call_error(too_large, false, false),
            ProviderError::RequestTooLarge {
                budget: RequestBudget::Upstream,
                ..
            }
        ));
    }

    #[test]
    fn network_failures_depend_on_whether_the_request_was_sent() {
        let unavailable = PluginError::new(PluginErrorCode::CapabilityUnavailable);
        let dispatch = ProviderDispatch::new();
        assert_eq!(
            classify_generate_error(unavailable.clone(), &dispatch, false).code(),
            "providers.unsupported"
        );

        dispatch.record_network_failure();
        assert_eq!(
            classify_generate_error(unavailable.clone(), &dispatch, false).code(),
            "providers.not_submitted"
        );
        assert_eq!(
            classify_query_error(unavailable.clone(), &dispatch, false).code(),
            "providers.network"
        );

        dispatch.begin();
        assert_eq!(
            classify_generate_error(unavailable.clone(), &dispatch, false).code(),
            "providers.unsupported"
        );
        dispatch.record_network_failure();
        let interrupted = classify_generate_error(unavailable.clone(), &dispatch, false);
        assert_eq!(interrupted.code(), "providers.result_unknown");
        assert_eq!(
            interrupted.detail_key(),
            Some("providers.connection_interrupted")
        );
        assert!(!interrupted.retryable());
        assert!(matches!(
            classify_generate_error(unavailable, &dispatch, true),
            ProviderError::Cancelled
        ));
    }

    #[test]
    fn resume_failures_keep_retryable_domain_errors() {
        let server = classify_resume_error(
            PluginError::new(PluginErrorCode::Trap).with_domain_code("providers.server_error"),
            Some("r1".to_owned()),
            true,
            false,
        );
        assert!(matches!(server, ProviderError::Server { .. }));
        assert!(server.retryable());
        let rate_limited = classify_resume_error(
            PluginError::new(PluginErrorCode::Trap).with_domain_code("providers.rate_limited"),
            Some("r1".to_owned()),
            true,
            false,
        );
        assert!(matches!(rate_limited, ProviderError::RateLimited { .. }));
        assert!(rate_limited.retryable());
        let network = classify_resume_error(
            PluginError::new(PluginErrorCode::Trap).with_domain_code("providers.network"),
            Some("r1".to_owned()),
            true,
            false,
        );
        assert!(matches!(network, ProviderError::Network { .. }));
        assert!(network.retryable());
        let task_failed = classify_resume_error(
            PluginError::new(PluginErrorCode::Trap).with_domain_code("providers.task_failed"),
            Some("r1".to_owned()),
            true,
            false,
        );
        assert!(task_failed.is_task_failed());
        assert!(matches!(
            classify_resume_error(
                PluginError::new(PluginErrorCode::Trap)
                    .with_domain_code("providers.result_unknown"),
                Some("r1".to_owned()),
                true,
                false,
            ),
            ProviderError::ResultUnknown { remote_id: Some(remote_id) } if remote_id == "r1"
        ));
        assert!(matches!(
            classify_resume_error(
                PluginError::new(PluginErrorCode::Trap),
                Some("r1".to_owned()),
                true,
                false,
            ),
            ProviderError::ResultUnknown { remote_id: Some(remote_id) } if remote_id == "r1"
        ));
        assert!(matches!(
            classify_resume_error(
                PluginError::new(PluginErrorCode::Timeout),
                Some("r1".to_owned()),
                false,
                false,
            ),
            ProviderError::ResultUnknown { remote_id: Some(remote_id) } if remote_id == "r1"
        ));
        assert!(matches!(
            classify_resume_error(
                PluginError::new(PluginErrorCode::PermissionDenied),
                Some("r1".to_owned()),
                false,
                false,
            ),
            ProviderError::InvalidConfig { .. }
        ));
        assert!(matches!(
            classify_resume_error(
                PluginError::new(PluginErrorCode::PermissionDenied),
                Some("r1".to_owned()),
                true,
                false,
            ),
            ProviderError::ResultUnknown { remote_id: Some(remote_id) } if remote_id == "r1"
        ));
        assert!(matches!(
            classify_resume_error(
                PluginError::new(PluginErrorCode::Trap),
                Some("r1".to_owned()),
                false,
                true,
            ),
            ProviderError::Cancelled
        ));
    }

    #[test]
    fn provider_configs_are_discovered_from_media_settings() {
        let settings = json!({
            "settings": {
                "mediaProviderConfigs": {
                    "google": { "source": { "kind": "plugin", "plugin": "example.google",
                                            "provider": "google", "digest": "abc" } }
                }
            }
        });
        let configs = extract_provider_configs(settings.as_object().expect("settings"));
        assert!(configs.contains_key("google"));
    }

    #[tokio::test]
    async fn load_template_bytes_rejects_path_separators_and_traversal() {
        let temp = tempfile::tempdir().expect("tempdir");
        let root = WorkspaceRoot::open_or_create(temp.path())
            .await
            .expect("workspace root");
        let workspace = Workspace::new(root);
        let config = Map::new();

        assert!(
            load_template_bytes(&workspace, "../settings", &config)
                .await
                .is_none()
        );
        assert!(
            load_template_bytes(&workspace, "nested/provider", &config)
                .await
                .is_none()
        );
        assert!(
            load_template_bytes(&workspace, "nested\\provider", &config)
                .await
                .is_none()
        );
        assert!(load_template_bytes(&workspace, "", &config).await.is_none());
    }

    #[tokio::test]
    async fn connection_key_relocates_the_legacy_key_and_preserves_it() {
        let temp = tempfile::tempdir().expect("temp");
        let root = WorkspaceRoot::open_or_create(temp.path())
            .await
            .expect("root");
        let workspace = Workspace::new(root);
        workspace
            .create_directory(&WorkspacePath::parse("mediaTasks/v2").expect("directory"))
            .await
            .expect("legacy directory");
        let legacy_path = WorkspacePath::parse(LEGACY_CONNECTION_KEY_PATH).expect("legacy path");
        let key = [7u8; 32];
        workspace
            .write_with_options(
                &legacy_path,
                &key,
                WriteMode::CreateNew,
                workspace::WriteOptions::default().owner_only(),
            )
            .await
            .expect("legacy key");

        let loaded = load_or_create_connection_key(&workspace)
            .await
            .expect("connection key");
        assert_eq!(loaded, key);

        let canonical = workspace
            .read(
                &WorkspacePath::parse(CONNECTION_KEY_PATH).expect("canonical path"),
                &CancellationToken::new(),
            )
            .await
            .expect("canonical key");
        let (bytes, _) = canonical.into_parts();
        assert_eq!(bytes, key.to_vec());

        let preserved = workspace
            .read(&legacy_path, &CancellationToken::new())
            .await
            .expect("legacy preserved");
        let (bytes, _) = preserved.into_parts();
        assert_eq!(bytes, key.to_vec());
    }

    #[tokio::test]
    async fn concurrent_connection_key_creation_converges_on_one_key() {
        let temp = tempfile::tempdir().expect("temp");
        let root = WorkspaceRoot::open_or_create(temp.path())
            .await
            .expect("root");
        let workspace = Workspace::new(root);
        let first = {
            let workspace = workspace.clone();
            tokio::spawn(async move { load_or_create_connection_key(&workspace).await })
        };
        let second = {
            let workspace = workspace.clone();
            tokio::spawn(async move { load_or_create_connection_key(&workspace).await })
        };
        let first = first.await.expect("first task").expect("first key");
        let second = second.await.expect("second task").expect("second key");
        assert_eq!(first, second);
    }

    fn parse_single_schema(schema: Value) -> providers::ModelParameterSchema {
        let mut schemas = current_schemas();
        schemas["gemini-nano-banana-3"] = schema;
        parse_provider_catalog(
            "google",
            &Version::new(1, 2, 0),
            &catalog(current_descriptor(), schemas),
            &grants("https://generativelanguage.googleapis.com"),
            no_loopback(),
            &Map::new(),
        )
        .expect("catalog")
        .schemas
        .remove("gemini-nano-banana-3")
        .expect("schema")
    }

    fn schema_with_syntax(syntax: Value) -> Value {
        json!({
            "family": "gemini-image",
            "mediaType": "image",
            "inputRoles": [
                { "role": "reference-image", "mediaType": "image", "maximum": 4, "maxBytes": 6291456 }
            ],
            "supportsNegativePrompt": false,
            "requiresPrompt": true,
            "promptSlotSyntax": syntax,
            "exclusiveRoleGroups": [
                { "left": ["first-frame", "last-frame"], "right": ["reference-image", "audio-reference"] }
            ]
        })
    }

    #[test]
    fn model_schema_parses_prompt_slot_syntax_presets_templates_and_structured_forms() {
        let preset = parse_single_schema(schema_with_syntax(json!("picture-tag")));
        assert_eq!(
            preset.prompt_slot_syntax,
            Some(PromptSlotSyntax::picture_tag())
        );
        assert_eq!(preset.input_roles[0].max_bytes, Some(6_291_456));
        let groups = preset.exclusive_role_groups.expect("groups");
        assert_eq!(groups.len(), 1);
        assert_eq!(
            groups[0].left,
            vec![
                providers::ReferenceRole::FirstFrame,
                providers::ReferenceRole::LastFrame,
            ]
        );
        assert_eq!(
            groups[0].right,
            vec![
                providers::ReferenceRole::ReferenceImage,
                providers::ReferenceRole::AudioReference,
            ]
        );

        let snake = parse_single_schema(schema_with_syntax(json!("semantic_omit")));
        assert_eq!(
            snake.prompt_slot_syntax,
            Some(PromptSlotSyntax::semantic_omit())
        );

        let template = parse_single_schema(schema_with_syntax(json!({ "template": "<image{n}>" })));
        assert_eq!(
            template.prompt_slot_syntax,
            Some(PromptSlotSyntax::single_template("<image{n}>".to_owned()))
        );

        let structured = parse_single_schema(schema_with_syntax(json!({
            "numbering": "global",
            "audioOffsetByVideoCount": true,
            "image": "<Img {n}>",
            "video": "<Vid {n}>",
            "audio": "<Aud {n}>"
        })));
        assert_eq!(
            structured.prompt_slot_syntax,
            Some(PromptSlotSyntax::new(
                SlotNumbering::Global,
                true,
                Some("<Img {n}>".to_owned()),
                Some("<Vid {n}>".to_owned()),
                Some("<Aud {n}>".to_owned()),
            ))
        );

        let mut empty_groups = schema_with_syntax(json!("ref-brace"));
        empty_groups["exclusiveRoleGroups"] = json!([]);
        let opt_out = parse_single_schema(empty_groups);
        assert_eq!(opt_out.exclusive_role_groups, Some(Vec::new()));
        assert!(opt_out.effective_exclusive_role_groups().is_empty());
    }

    fn parse_video_schema(
        policy: Option<Value>,
    ) -> Result<providers::ModelParameterSchema, types::AppError> {
        let mut descriptor = current_descriptor();
        descriptor["models"] =
            json!([{ "id": "night-shift", "label": "Night shift", "type": "video" }]);
        let mut schema = json!({
            "family": "studio-video",
            "mediaType": "video",
            "requiresPrompt": true,
            "promptSlotSyntax": "ref-brace"
        });
        if let Some(policy) = policy {
            schema["promptPolicy"] = policy;
        }
        parse_provider_catalog(
            "google",
            &Version::new(1, 2, 0),
            &catalog(descriptor, json!({ "night-shift": schema })),
            &grants("https://generativelanguage.googleapis.com"),
            no_loopback(),
            &Map::new(),
        )
        .map(|mut parsed| parsed.schemas.remove("night-shift").expect("schema"))
    }

    #[test]
    fn video_schemas_declare_a_typed_prompt_policy_under_any_model_name() {
        let declared = json!({
            "format": "minimax-h3",
            "language": "en",
            "referenceExpansion": "english-anchor",
            "serverRewrite": "none"
        });
        let schema = parse_video_schema(Some(declared.clone())).expect("declared policy");
        assert_eq!(
            schema.prompt_policy,
            Some(PromptPolicy::new(
                VideoPromptFormat::MinimaxH3,
                PromptLanguage::English,
                ReferenceExpansion::EnglishAnchor,
                ServerRewrite::None,
            ))
        );
        let legacy = parse_video_schema(None).expect("legacy schema");
        assert_eq!(legacy.prompt_policy, None);
        assert!(
            legacy
                .effective_prompt_policy()
                .is_some_and(|effective| !effective.declared)
        );
        let mut extra = declared.clone();
        extra["promptLimit"] = json!(4000);
        let mut missing = declared.clone();
        missing
            .as_object_mut()
            .expect("policy object")
            .remove("serverRewrite");
        let mut unknown = declared.clone();
        unknown["language"] = json!("zh");
        for invalid in [extra, missing, unknown, json!("minimax-h3")] {
            let error = parse_video_schema(Some(invalid.clone())).expect_err("invalid policy");
            assert_eq!(error.code().as_str(), "providers.invalid_config", "{invalid}");
        }
        let mut image = schema_with_syntax(json!("ref-brace"));
        image["promptPolicy"] = declared;
        let mut schemas = current_schemas();
        schemas["gemini-nano-banana-3"] = image;
        let error = parse_provider_catalog(
            "google",
            &Version::new(1, 2, 0),
            &catalog(current_descriptor(), schemas),
            &grants("https://generativelanguage.googleapis.com"),
            no_loopback(),
            &Map::new(),
        )
        .err()
        .expect("image policy");
        assert_eq!(error.code().as_str(), "providers.invalid_config");
    }

    #[test]
    fn exact_plugin_v1_2_schema_documents_deserialize() {
        for (preset, expected) in [
            ("ref-brace", PromptSlotSyntax::ref_brace()),
            ("picture-tag", PromptSlotSyntax::picture_tag()),
            ("kling-tag", PromptSlotSyntax::kling_tag()),
            ("image-index", PromptSlotSyntax::image_index()),
            ("qwen-image-tag", PromptSlotSyntax::qwen_image_tag()),
            ("semantic-omit", PromptSlotSyntax::semantic_omit()),
        ] {
            let schema = parse_single_schema(schema_with_syntax(json!(preset)));
            assert_eq!(schema.prompt_slot_syntax, Some(expected));
            assert_eq!(schema.input_roles[0].max_bytes, Some(6_291_456));
        }

        let structured = parse_single_schema(schema_with_syntax(json!({
            "numbering": "per-media-type",
            "audioOffsetByVideoCount": true,
            "image": "<Picture {n}>",
            "video": "<Video {n}>",
            "audio": "<Audio {n}>"
        })));
        assert_eq!(
            structured.prompt_slot_syntax,
            Some(PromptSlotSyntax::picture_tag())
        );

        let sparse = parse_single_schema(schema_with_syntax(json!({
            "numbering": "per-media-type",
            "audioOffsetByVideoCount": false,
            "image": "<image{n}>"
        })));
        let sparse_syntax = sparse.prompt_slot_syntax.expect("sparse syntax");
        assert_eq!(sparse_syntax.numbering, SlotNumbering::PerMediaType);
        assert!(!sparse_syntax.audio_offset_by_video_count);
        assert_eq!(sparse_syntax.image.as_deref(), Some("<image{n}>"));
        assert_eq!(sparse_syntax.video, None);
        assert_eq!(sparse_syntax.audio, None);

        let single_template = parse_single_schema(schema_with_syntax(json!({
            "template": "<image{n}>"
        })));
        assert_eq!(
            single_template.prompt_slot_syntax,
            Some(PromptSlotSyntax::single_template("<image{n}>".to_owned()))
        );

        let mut empty_groups = schema_with_syntax(json!("ref-brace"));
        empty_groups["exclusiveRoleGroups"] = json!([]);
        let opt_out = parse_single_schema(empty_groups);
        assert_eq!(opt_out.exclusive_role_groups, Some(Vec::new()));
        assert!(opt_out.effective_exclusive_role_groups().is_empty());

        for (groups, expected_left, expected_right) in [
            (
                json!([{ "left": ["first-frame"], "right": ["reference-image", "reference-video", "audio-reference"] }]),
                vec![providers::ReferenceRole::FirstFrame],
                vec![
                    providers::ReferenceRole::ReferenceImage,
                    providers::ReferenceRole::ReferenceVideo,
                    providers::ReferenceRole::AudioReference,
                ],
            ),
            (
                json!([{ "left": ["first-frame", "last-frame"], "right": ["reference-image"] }]),
                vec![
                    providers::ReferenceRole::FirstFrame,
                    providers::ReferenceRole::LastFrame,
                ],
                vec![providers::ReferenceRole::ReferenceImage],
            ),
            (
                json!([{ "left": ["audio-reference"], "right": ["reference-image"] }]),
                vec![providers::ReferenceRole::AudioReference],
                vec![providers::ReferenceRole::ReferenceImage],
            ),
        ] {
            let mut schema_document = schema_with_syntax(json!("ref-brace"));
            schema_document["exclusiveRoleGroups"] = groups;
            let schema = parse_single_schema(schema_document);
            let parsed = schema.exclusive_role_groups.as_ref().expect("groups");
            assert_eq!(parsed.len(), 1);
            assert_eq!(parsed[0].left, expected_left);
            assert_eq!(parsed[0].right, expected_right);
            assert_eq!(schema.effective_exclusive_role_groups().len(), 1);
        }
    }

    #[test]
    fn oversized_images_are_reencoded_to_fit_max_bytes() {
        let mut state = 0x1234_5678u32;
        let mut pixels = Vec::with_capacity(256 * 256 * 3);
        for _ in 0..256 * 256 {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            pixels.push((state >> 24) as u8);
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            pixels.push((state >> 24) as u8);
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            pixels.push((state >> 24) as u8);
        }
        let source = image::RgbImage::from_raw(256, 256, pixels).expect("image");
        let mut png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(source)
            .write_to(&mut png, image::ImageFormat::Png)
            .expect("png");
        let bytes = png.into_inner();
        let max_bytes = (bytes.len() as u64).saturating_sub(1).max(1);
        let compressed = compress_image_to_fit(&bytes, max_bytes).expect("compressed");
        assert!(compressed.len() as u64 <= max_bytes);
        assert_eq!(
            image::guess_format(&compressed).expect("format"),
            image::ImageFormat::Jpeg
        );
    }

    #[test]
    fn plugin_detail_keys_are_preserved_on_provider_errors() {
        for key in [
            "providers.example.service_unavailable",
            "providers.example.first_frame_conflict",
            "providers.example.media_too_large",
            "providers.example.out_of_memory",
            "providers.example.workflow_error",
        ] {
            let detailed = PluginError::new(PluginErrorCode::Trap)
                .with_domain_code("providers.task_failed")
                .with_detail_key(key);
            let classified = classify_call_error(detailed, true, false);
            assert_eq!(classified.code(), "providers.task_failed");
            assert_eq!(classified.detail_key(), Some(key));
            let error: types::AppError = classified.into();
            assert_eq!(
                error.params().get("detail_key"),
                Some(&types::ParamValue::Text(key.to_owned()))
            );
        }
    }

    #[test]
    fn deferred_retry_delay_handles_non_finite_and_out_of_range_values() {
        assert_eq!(
            deferred_retry_delay(Some(f32::NAN)),
            std::time::Duration::from_secs(5)
        );
        assert_eq!(
            deferred_retry_delay(Some(f32::INFINITY)),
            std::time::Duration::from_secs(5)
        );
        assert_eq!(
            deferred_retry_delay(Some(f32::NEG_INFINITY)),
            std::time::Duration::from_secs(5)
        );
        assert_eq!(
            deferred_retry_delay(Some(-10.0)),
            std::time::Duration::from_secs(1)
        );
        assert_eq!(
            deferred_retry_delay(Some(120.0)),
            std::time::Duration::from_secs(30)
        );
        assert_eq!(
            deferred_retry_delay(None),
            std::time::Duration::from_secs(5)
        );
    }

    #[test]
    fn weba_urls_infer_audio_webm() {
        let url = url::Url::parse("https://cdn.example.com/clip.weba").expect("url");
        assert_eq!(media_type_from_url(&url), Some(providers::MediaType::Audio));
        assert_eq!(infer_mime(&url, providers::MediaType::Audio), "audio/webm");
    }

    #[test]
    fn generate_parameters_serializes_whole_numbers_as_integers() {
        let selection = MediaSelection::new("google", "gemini-omni-1.2-flash");
        let mut video = VideoRequest::new(selection.clone(), "waves at sunset");
        video.duration = Some(8.0);
        video.frame_rate = Some(24.0);
        let (parameters, _) = generate_parameters(&MediaRequest::Video(video)).expect("parameters");
        assert_eq!(parameters, r#"{"duration":8,"fps":24}"#);

        let mut video = VideoRequest::new(selection.clone(), "waves at sunset");
        video.duration = Some(8.5);
        let (parameters, _) = generate_parameters(&MediaRequest::Video(video)).expect("parameters");
        assert_eq!(parameters, r#"{"duration":8.5}"#);

        let mut audio =
            AudioRequest::new(selection, Some("hello".to_owned()), None).expect("audio request");
        audio.speed = Some(1.0);
        audio.volume = Some(2.0);
        audio.pitch = Some(-3.0);
        let (parameters, _) = generate_parameters(&MediaRequest::Audio(audio)).expect("parameters");
        let parameters: Value = serde_json::from_str(&parameters).expect("parameters json");
        assert_eq!(parameters.get("speed"), Some(&Value::from(1)));
        assert_eq!(parameters.get("volume"), Some(&Value::from(2)));
        assert_eq!(parameters.get("pitch"), Some(&Value::from(-3)));
    }
}

#[cfg(all(test, feature = "test-support"))]
mod app_tests {
    use std::sync::Arc;

    use serde_json::{Map, Value};

    use crate::test_support::TestAppHarness;

    #[tokio::test]
    async fn media_snapshot_cache_follows_settings_and_plugin_generation() {
        let harness = TestAppHarness::start().await.expect("harness");
        let handle = harness.handle();
        let first = handle.media_snapshot().await.expect("snapshot");
        let second = handle.media_snapshot().await.expect("snapshot");
        assert!(Arc::ptr_eq(&first, &second));

        let settings = handle.settings().await.expect("settings");
        let patch = crate::SettingsPatch::new(Map::new())
            .with_value("snapshotCacheProbe", Value::Bool(true));
        handle
            .update_settings(settings.revision().clone(), patch)
            .await
            .expect("settings write");
        let third = handle.media_snapshot().await.expect("snapshot");
        assert!(!Arc::ptr_eq(&first, &third));

        let installed = harness
            .install_plugin_fixture("example.media")
            .await
            .expect("plugin");
        let before_disable = handle.media_snapshot().await.expect("snapshot");
        let generation = handle.plugin_inventory().expect("inventory").generation();
        handle
            .set_plugin_enabled(crate::PluginEnableRequest::new(
                installed.plugin().clone(),
                generation,
                false,
            ))
            .await
            .expect("disable plugin");
        let after_disable = handle.media_snapshot().await.expect("snapshot");
        assert!(!Arc::ptr_eq(&before_disable, &after_disable));
    }
}
