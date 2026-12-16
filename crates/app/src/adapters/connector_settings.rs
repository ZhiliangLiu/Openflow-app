use super::attachment_store::sha256_hex;
use super::connector_tools::{connect_config, revision_number};
use super::remote_team::{endpoint_for, record_for};
use crate::*;
use connectors::{
    A2aClient, A2aEndpoint, A2aTeamRecord, ConnectorError, ConnectorErrorCode, FetchOptions,
    McpBundle, McpBundleDestination, McpBundleDigest, McpBundleEnvironment, McpBundlePlatform,
    McpBundleRecord, McpBundleRuntime, McpBundleRuntimeKind, McpBundleState, McpBundleTreeDigest,
    McpBundleTreeEntry, McpBundleValues, McpClient, McpServerDraft, McpServerRecord, McpTransport,
    RequestContext, SearchOptions,
};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, HashSet};
use std::future::Future;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};
use types::CancellationToken;
use workspace::{ArchiveLimits, SettingsStore, Workspace, WorkspaceError, WorkspacePath};

pub(crate) const CONNECTORS_KEY: &str = "connectors";
const SETTINGS_VERSION: u64 = 1;
const MAX_MCP_SERVERS: usize = 128;
const MAX_MCP_BUNDLES: usize = 128;
const MAX_REMOTE_TEAMS: usize = 128;
const MAX_SECRET_CHARS: usize = 4096;
const MAX_BUNDLE_ARCHIVE_BYTES: u64 = 100 * 1024 * 1024;
const MAX_INSPECTED_BUNDLES: usize = 16;
const CONNECTOR_OPERATION_TIMEOUT: Duration = Duration::from_secs(60);
const MCPB_DIRECTORY: &str = "connector-mcpb";

#[derive(Clone)]
struct InspectedBundle {
    path: PathBuf,
    file_name: String,
    digest: McpBundleDigest,
}

struct ConnectorOperationOwnerState {
    owner: Weak<Shared>,
    inspected_bundles: Vec<InspectedBundle>,
    probed_runtimes: Vec<McpBundleRuntime>,
}

static CONNECTOR_OPERATION_STATES: OnceLock<Mutex<Vec<ConnectorOperationOwnerState>>> =
    OnceLock::new();

fn connector_operation_states() -> &'static Mutex<Vec<ConnectorOperationOwnerState>> {
    CONNECTOR_OPERATION_STATES.get_or_init(|| Mutex::new(Vec::new()))
}

#[derive(Deserialize)]
struct McpSection {
    #[serde(default)]
    servers: Vec<McpServerRecord>,
    #[serde(default)]
    bundles: Vec<McpBundleRecord>,
}

#[derive(Deserialize)]
struct A2aSection {
    #[serde(default)]
    remote_teams: BTreeMap<String, A2aTeamRecord>,
}

#[derive(Deserialize)]
struct BrowserSection {
    #[serde(default)]
    executable_path: Option<PathBuf>,
}

#[derive(Deserialize)]
struct WebSearchSection {
    #[serde(default = "default_search_provider")]
    provider: String,
    #[serde(default = "default_search_results")]
    max_results: u8,
    #[serde(default = "default_search_timeout")]
    timeout_ms: u64,
    #[serde(default)]
    deepseek_api_key: Option<String>,
    #[serde(default)]
    tavily_api_key: Option<String>,
}

#[derive(Deserialize)]
struct WebFetchSection {
    #[serde(default = "default_fetch_chars")]
    max_chars: usize,
    #[serde(default = "default_fetch_timeout")]
    timeout_ms: u64,
    #[serde(default = "default_fetch_network")]
    network: String,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
enum ConnectorSettingsAction {
    UpsertMcpServer { server: Value },
    RemoveMcpServer { server: Value },
    SetMcpServerEnabled { server: Value, enabled: bool },
    ImportMcpServers { source: Value },
    UpsertRemoteTeam { name: String, team: Value },
    RemoveRemoteTeam { name: String },
    SetRemoteTeamEnabled { name: String, enabled: bool },
    ReplaceMcpBundles { bundles: Value },
    ReplaceBrowser { browser: Value },
    ReplaceWebSearch { web_search: Value },
    ReplaceWebFetch { web_fetch: Value },
}

fn default_search_provider() -> String {
    "duckduckgo".to_owned()
}

fn default_search_results() -> u8 {
    8
}

fn default_search_timeout() -> u64 {
    30_000
}

fn default_fetch_chars() -> usize {
    40_000
}

fn default_fetch_timeout() -> u64 {
    20_000
}

fn default_fetch_network() -> String {
    "direct".to_owned()
}

fn invalid_settings() -> AppError {
    app_error("app.connectors_invalid_settings")
}

fn conflict() -> AppError {
    app_error("app.conflict")
}

pub(crate) fn default_connectors() -> Value {
    Value::Object(Map::from_iter([
        ("version".to_owned(), Value::Number(SETTINGS_VERSION.into())),
        (
            "mcp".to_owned(),
            serde_json::json!({"servers": [], "bundles": []}),
        ),
        ("a2a".to_owned(), serde_json::json!({"remote_teams": {}})),
        ("browser".to_owned(), serde_json::json!({})),
        (
            "web_search".to_owned(),
            serde_json::json!({
                "provider": "duckduckgo",
                "max_results": 8,
                "timeout_ms": 30_000
            }),
        ),
        (
            "web_fetch".to_owned(),
            serde_json::json!({
                "max_chars": 40_000,
                "timeout_ms": 20_000,
                "network": "direct"
            }),
        ),
        ("grants".to_owned(), Value::Array(Vec::new())),
    ]))
}

enum ConnectorCredentialOp {
    Set(CredentialKey, logging::Secret<String>),
    Delete(CredentialKey),
}

impl AppHandle {
    pub(crate) fn connector_settings_value(
        &self,
    ) -> Result<(Value, ConnectorSettingsRevision), AppError> {
        let store = self
            .0
            .settings
            .as_ref()
            .ok_or_else(|| app_error("app.settings_unavailable"))?;
        let value = read_connectors(store)?;
        let revision = connectors_revision(&value)?;
        Ok((value, revision))
    }

    pub async fn connector_settings(&self) -> Result<ConnectorSettingsSnapshot, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            let (value, revision) = handle.connector_settings_value()?;
            let settings = project_settings(&value);
            let view = connector_settings_view(&settings);
            Ok(ConnectorSettingsSnapshot {
                revision,
                settings,
                view,
            })
        })
        .await
    }

    pub async fn apply_connector_command(
        &self,
        expected: ConnectorSettingsRevision,
        command: ConnectorSettingsCommand,
    ) -> Result<ConnectorSettingsSnapshot, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            handle
                .apply_connector_settings_with(expected, |current| {
                    connector_command_value(command, current)
                })
                .await
        })
        .await
    }

    pub async fn apply_connector_settings(
        &self,
        expected: ConnectorSettingsRevision,
        change: ConnectorSettingsChange,
    ) -> Result<ConnectorSettingsSnapshot, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            handle
                .apply_connector_settings_inner(expected, change)
                .await
        })
        .await
    }

    pub(crate) async fn apply_connector_settings_inner(
        &self,
        expected: ConnectorSettingsRevision,
        change: ConnectorSettingsChange,
    ) -> Result<ConnectorSettingsSnapshot, AppError> {
        self.apply_connector_settings_with(expected, |_| Ok(change.value().clone()))
            .await
    }

    async fn apply_connector_settings_with<F>(
        &self,
        expected: ConnectorSettingsRevision,
        build_change: F,
    ) -> Result<ConnectorSettingsSnapshot, AppError>
    where
        F: FnOnce(&Value) -> Result<Value, AppError>,
    {
        let store = self
            .0
            .settings
            .as_ref()
            .ok_or_else(|| app_error("app.settings_unavailable"))?;
        let _settings_guard = self.0.connector_settings_lock.lock().await;
        let started = Instant::now();
        let file_revision = store.revision();
        let current = read_connectors(store)?;
        if connectors_revision(&current)? != expected {
            logging::warn!(
                error.code = "app.conflict",
                "app.connector_settings_conflict"
            );
            return Err(conflict());
        }
        let change_value = build_change(&current)?;
        let mut updated = current.clone();
        apply_change(&mut updated, &change_value)?;
        validate_connectors(&updated)?;
        remove_grants_for_missing_servers(&current, &mut updated)?;
        let credential_ops = self.prepare_connector_credentials(&current, &mut updated)?;
        let mut staged = Vec::new();
        for operation in &credential_ops {
            if let ConnectorCredentialOp::Set(key, secret) = operation {
                match self.stage_credential(key, secret) {
                    Ok(credential) => staged.push(credential),
                    Err(error) => {
                        self.rollback_credentials(staged);
                        return Err(error);
                    }
                }
            }
        }
        if let Err(error) = store
            .set_if(&file_revision, &[CONNECTORS_KEY], updated.clone())
            .await
            .map_err(write_error)
        {
            self.rollback_credentials(staged);
            return Err(error);
        }
        self.apply_credential_deletes(credential_ops.iter().filter_map(
            |operation| match operation {
                ConnectorCredentialOp::Delete(key) => Some(key),
                ConnectorCredentialOp::Set(_, _) => None,
            },
        ));
        self.refresh_connector_approvals();
        self.register_connector_approvals(&updated)?;
        let revision = connectors_revision(&updated)?;
        let servers = servers_from(&updated)?.len();
        logging::info!(
            servers,
            duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
            "app.connector_settings_applied"
        );
        let settings = project_settings(&updated);
        let view = connector_settings_view(&settings);
        Ok(ConnectorSettingsSnapshot {
            revision,
            settings,
            view,
        })
    }

    pub(crate) fn resolve_connector_secret(&self, stored: &str) -> Result<String, AppError> {
        let trimmed = stored.trim();
        if trimmed.is_empty() {
            return Err(invalid_settings());
        }
        if let Some(key) = CredentialKey::parse_reference(trimmed) {
            return self
                .credential(&key)?
                .map(logging::Secret::into_inner)
                .filter(|value| !value.trim().is_empty())
                .ok_or_else(invalid_settings);
        }
        Ok(trimmed.to_owned())
    }

    pub(crate) fn resolve_connector_secret_raw(&self, stored: &str) -> Result<String, AppError> {
        if let Some(key) = CredentialKey::parse_reference(stored) {
            return self
                .credential(&key)?
                .map(logging::Secret::into_inner)
                .ok_or_else(invalid_settings);
        }
        Ok(stored.to_owned())
    }

    fn prepare_connector_credentials(
        &self,
        previous: &Value,
        updated: &mut Value,
    ) -> Result<Vec<ConnectorCredentialOp>, AppError> {
        let mut operations = Vec::new();
        for field in ["deepseek_api_key", "tavily_api_key"] {
            let key = web_search_credential_key(field)?;
            let previous_ref = previous
                .pointer(&format!("/web_search/{field}"))
                .and_then(Value::as_str);
            let had_previous = previous_ref.is_some_and(|text| !text.trim().is_empty());
            let mut clear_slot = false;
            let current_value = updated
                .get_mut("web_search")
                .and_then(Value::as_object_mut)
                .and_then(|search| search.get_mut(field));
            match current_value {
                Some(slot @ Value::String(_)) => {
                    let raw = slot.as_str().unwrap_or_default().to_owned();
                    if raw.trim().is_empty() {
                        clear_slot = true;
                        if had_previous {
                            operations.push(ConnectorCredentialOp::Delete(key));
                        }
                    } else if let Some(parsed) = CredentialKey::parse_reference(&raw) {
                        if parsed != key || previous_ref != Some(raw.as_str()) {
                            return Err(invalid_settings());
                        }
                    } else {
                        operations.push(ConnectorCredentialOp::Set(
                            key.clone(),
                            logging::Secret::new(raw),
                        ));
                        *slot = Value::String(key.reference());
                    }
                }
                _ => {
                    if had_previous {
                        operations.push(ConnectorCredentialOp::Delete(key));
                    }
                }
            }
            if clear_slot
                && let Some(search) = updated.get_mut("web_search").and_then(Value::as_object_mut)
            {
                search.remove(field);
            }
        }

        let previous_a2a_tokens: HashSet<String> = previous
            .pointer("/a2a/remote_teams")
            .and_then(Value::as_object)
            .map(|teams| {
                teams
                    .iter()
                    .filter(|(_, team)| {
                        team.get("token")
                            .and_then(Value::as_str)
                            .is_some_and(|text| !text.is_empty())
                    })
                    .map(|(name, _)| name.clone())
                    .collect()
            })
            .unwrap_or_default();
        let mut active_a2a_tokens = HashSet::new();
        if let Some(teams) = updated
            .pointer_mut("/a2a/remote_teams")
            .and_then(Value::as_object_mut)
        {
            for (name, team) in teams.iter_mut() {
                let Some(object) = team.as_object_mut() else {
                    continue;
                };
                if let Some(slot @ Value::String(_)) = object.get_mut("token") {
                    let raw = slot.as_str().unwrap_or_default().to_owned();
                    if !raw.is_empty() {
                        let key = a2a_token_credential_key(name)?;
                        let previous_token = previous
                            .pointer("/a2a/remote_teams")
                            .and_then(Value::as_object)
                            .and_then(|teams| teams.get(name))
                            .and_then(|team| team.get("token"))
                            .and_then(Value::as_str);
                        if let Some(parsed) = CredentialKey::parse_reference(&raw) {
                            if parsed != key || previous_token != Some(raw.as_str()) {
                                return Err(invalid_settings());
                            }
                        } else {
                            operations.push(ConnectorCredentialOp::Set(
                                key.clone(),
                                logging::Secret::new(raw),
                            ));
                            *slot = Value::String(key.reference());
                        }
                        active_a2a_tokens.insert(name.clone());
                    }
                }
            }
        }
        for removed in previous_a2a_tokens.difference(&active_a2a_tokens) {
            let key = a2a_token_credential_key(removed)?;
            operations.push(ConnectorCredentialOp::Delete(key));
        }

        let previous_mcp_secrets = collect_mcp_secret_keys(previous);
        let mut active_mcp_secrets = HashSet::new();
        if let Some(servers) = updated
            .pointer_mut("/mcp/servers")
            .and_then(Value::as_array_mut)
        {
            for server in servers {
                let Some(object) = server.as_object_mut() else {
                    continue;
                };
                let Some(server_id) = object.get("id").and_then(Value::as_str).map(str::to_owned)
                else {
                    continue;
                };
                let transport = object
                    .get("transport")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                match transport.as_deref() {
                    Some("stdio") => {
                        if let Some(env) = object.get_mut("env").and_then(Value::as_object_mut) {
                            for (name, slot) in env.iter_mut() {
                                if let Value::String(raw) = slot {
                                    let key = mcp_env_credential_key(&server_id, name)?;
                                    let previous_secret =
                                        previous_mcp_secret_value(previous, &server_id, true, name);
                                    if let Some(parsed) = CredentialKey::parse_reference(raw) {
                                        if parsed != key || previous_secret != Some(raw.as_str()) {
                                            return Err(invalid_settings());
                                        }
                                    } else {
                                        operations.push(ConnectorCredentialOp::Set(
                                            key.clone(),
                                            logging::Secret::new(raw.clone()),
                                        ));
                                        *raw = key.reference();
                                    }
                                    active_mcp_secrets.insert((
                                        server_id.clone(),
                                        true,
                                        name.clone(),
                                    ));
                                }
                            }
                        }
                    }
                    Some("streamable_http") => {
                        if let Some(headers) =
                            object.get_mut("headers").and_then(Value::as_object_mut)
                        {
                            for (name, slot) in headers.iter_mut() {
                                if let Value::String(raw) = slot {
                                    let key = mcp_header_credential_key(&server_id, name)?;
                                    let previous_secret = previous_mcp_secret_value(
                                        previous, &server_id, false, name,
                                    );
                                    if let Some(parsed) = CredentialKey::parse_reference(raw) {
                                        if parsed != key || previous_secret != Some(raw.as_str()) {
                                            return Err(invalid_settings());
                                        }
                                    } else {
                                        operations.push(ConnectorCredentialOp::Set(
                                            key.clone(),
                                            logging::Secret::new(raw.clone()),
                                        ));
                                        *raw = key.reference();
                                    }
                                    active_mcp_secrets.insert((
                                        server_id.clone(),
                                        false,
                                        name.clone(),
                                    ));
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        for (server_id, is_env, name) in previous_mcp_secrets.difference(&active_mcp_secrets) {
            let key = if *is_env {
                mcp_env_credential_key(server_id, name)?
            } else {
                mcp_header_credential_key(server_id, name)?
            };
            operations.push(ConnectorCredentialOp::Delete(key));
        }
        Ok(operations)
    }

    pub fn start_connector_operation(
        &self,
        operation: ConnectorOperation,
    ) -> Result<TaskHandle<ConnectorOperationResult>, AppError> {
        let handle = self.clone();
        let cancel = CancellationToken::new();
        let cancel_trigger = cancel.clone();
        let id = TaskId::new();
        let result: Pin<
            Box<dyn Future<Output = Result<ConnectorOperationResult, AppError>> + Send>,
        > = match operation {
            ConnectorOperation::ImportLegacySettings => Box::pin(async move {
                handle
                    .import_legacy_connector_settings()
                    .await
                    .map(ConnectorOperationResult::LegacyImport)
            }),
            ConnectorOperation::McpTest { server } => Box::pin(async move {
                let runner = handle.clone();
                handle
                    .on_runtime(async move {
                        runner
                            .run_mcp_test(server, cancel)
                            .await
                            .map(ConnectorOperationResult::McpTest)
                    })
                    .await
            }),
            ConnectorOperation::BundleInspect { path } => Box::pin(async move {
                let runner = handle.clone();
                handle
                    .on_runtime(async move {
                        runner
                            .run_bundle_inspect(path, cancel)
                            .await
                            .map(ConnectorOperationResult::McpBundlePreview)
                    })
                    .await
            }),
            ConnectorOperation::BundleInstall { plan } => Box::pin(async move {
                let runner = handle.clone();
                handle
                    .on_runtime(async move {
                        runner
                            .run_bundle_install(plan, cancel)
                            .await
                            .map(ConnectorOperationResult::Settings)
                    })
                    .await
            }),
            ConnectorOperation::BundleRemove { bundle } => Box::pin(async move {
                let runner = handle.clone();
                handle
                    .on_runtime(async move {
                        runner
                            .run_bundle_remove(bundle, cancel)
                            .await
                            .map(ConnectorOperationResult::Settings)
                    })
                    .await
            }),
            ConnectorOperation::RuntimeProbe { kind, path } => Box::pin(async move {
                let runner = handle.clone();
                handle
                    .on_runtime(async move {
                        runner
                            .run_runtime_probe(kind, path, cancel)
                            .await
                            .map(ConnectorOperationResult::McpRuntime)
                    })
                    .await
            }),
            ConnectorOperation::A2aCard { team } => Box::pin(async move {
                let runner = handle.clone();
                handle
                    .on_runtime(async move {
                        runner
                            .run_a2a_card(team, cancel)
                            .await
                            .map(ConnectorOperationResult::A2aCard)
                    })
                    .await
            }),
        };
        Ok(TaskHandle {
            id,
            cancel: Some(Arc::new(move || cancel_trigger.cancel())),
            result: Some(result),
        })
    }

    fn bundle_environment(&self) -> McpBundleEnvironment {
        let mut environment = McpBundleEnvironment::new(McpBundlePlatform::current());
        let owner = Arc::downgrade(&self.0);
        let states = connector_operation_states()
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Some(entry) = states
            .iter()
            .find(|entry| Weak::ptr_eq(&entry.owner, &owner))
        {
            for runtime in &entry.probed_runtimes {
                environment = environment.with_runtime(runtime.clone());
            }
        }
        environment
    }

    fn remember_probed_runtime(&self, runtime: McpBundleRuntime) {
        let owner = Arc::downgrade(&self.0);
        let mut states = connector_operation_states()
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        states.retain(|entry| entry.owner.strong_count() > 0);
        if let Some(entry) = states
            .iter_mut()
            .find(|entry| Weak::ptr_eq(&entry.owner, &owner))
        {
            entry
                .probed_runtimes
                .retain(|existing| existing.kind() != runtime.kind());
            entry.probed_runtimes.push(runtime);
        } else {
            states.push(ConnectorOperationOwnerState {
                owner,
                inspected_bundles: Vec::new(),
                probed_runtimes: vec![runtime],
            });
        }
    }

    fn remember_inspected_bundle(&self, inspected: InspectedBundle) {
        let owner = Arc::downgrade(&self.0);
        let mut states = connector_operation_states()
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        states.retain(|entry| entry.owner.strong_count() > 0);
        if let Some(entry) = states
            .iter_mut()
            .find(|entry| Weak::ptr_eq(&entry.owner, &owner))
        {
            entry
                .inspected_bundles
                .retain(|existing| existing.digest != inspected.digest);
            entry.inspected_bundles.push(inspected);
            if entry.inspected_bundles.len() > MAX_INSPECTED_BUNDLES {
                let excess = entry.inspected_bundles.len() - MAX_INSPECTED_BUNDLES;
                entry.inspected_bundles.drain(0..excess);
            }
        } else {
            states.push(ConnectorOperationOwnerState {
                owner,
                inspected_bundles: vec![inspected],
                probed_runtimes: Vec::new(),
            });
        }
    }

    fn lookup_inspected_bundle(&self, digest: McpBundleDigest) -> Option<InspectedBundle> {
        let owner = Arc::downgrade(&self.0);
        let states = connector_operation_states()
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        states
            .iter()
            .find(|entry| Weak::ptr_eq(&entry.owner, &owner))
            .and_then(|entry| {
                entry
                    .inspected_bundles
                    .iter()
                    .find(|bundle| bundle.digest == digest)
                    .cloned()
            })
    }

    async fn run_mcp_test(
        &self,
        server: McpServerId,
        cancel: CancellationToken,
    ) -> Result<connectors::McpTestReport, AppError> {
        if cancel.is_cancelled() {
            return Err(app_error("connectors.cancelled"));
        }
        let (value, revision) = self.connector_settings_value()?;
        let record = server_record(&value, &server)?.ok_or_else(|| app_error("app.not_found"))?;
        let authorized = match record.transport() {
            McpTransport::Stdio { .. } => {
                self.connector_server_authorized(&server, ConnectorGrantScope::ProcessLaunch)?
            }
            McpTransport::StreamableHttp { .. } => {
                if requires_non_loopback_approval(record.transport()) {
                    self.connector_server_authorized(&server, ConnectorGrantScope::NonLoopbackHttp)?
                } else {
                    true
                }
            }
            _ => false,
        };
        if !authorized {
            return Err(app_error("connectors.permission_denied"));
        }
        let config = connect_config(self, &record, revision_number(&revision))?;
        let client = McpClient::new().map_err(AppError::from)?;
        let context = RequestContext::new(Instant::now() + CONNECTOR_OPERATION_TIMEOUT, cancel);
        client.test(config, &context).await.map_err(AppError::from)
    }

    async fn run_runtime_probe(
        &self,
        kind: McpBundleRuntimeKind,
        path: PathBuf,
        cancel: CancellationToken,
    ) -> Result<McpBundleRuntime, AppError> {
        if cancel.is_cancelled() {
            return Err(app_error("connectors.cancelled"));
        }
        let runtime = McpBundleRuntime::probe(kind, &path)
            .await
            .map_err(AppError::from)?;
        self.remember_probed_runtime(runtime.clone());
        Ok(runtime)
    }

    async fn run_bundle_inspect(
        &self,
        path: PathBuf,
        cancel: CancellationToken,
    ) -> Result<connectors::McpBundlePreview, AppError> {
        if cancel.is_cancelled() {
            return Err(app_error("connectors.cancelled"));
        }
        let bytes = read_bundle_archive_bytes(&path).await?;
        let file_name = bundle_file_name(&path);
        let environment = self.bundle_environment();
        let context = RequestContext::new(Instant::now() + CONNECTOR_OPERATION_TIMEOUT, cancel);
        let preview = McpBundle::inspect(&file_name, &bytes, &environment, &context)
            .map_err(AppError::from)?;
        self.remember_inspected_bundle(InspectedBundle {
            path,
            file_name,
            digest: *preview.digest(),
        });
        Ok(preview)
    }

    async fn run_bundle_install(
        &self,
        plan: McpBundleDigest,
        cancel: CancellationToken,
    ) -> Result<ConnectorSettingsSnapshot, AppError> {
        if cancel.is_cancelled() {
            return Err(app_error("connectors.cancelled"));
        }
        let inspected = self.lookup_inspected_bundle(plan).ok_or_else(|| {
            AppError::from(ConnectorError::new(
                ConnectorErrorCode::McpBundleDigestChanged,
            ))
        })?;
        let bytes = read_bundle_archive_bytes(&inspected.path).await?;
        if McpBundleDigest::from_bytes(&bytes) != plan {
            return Err(ConnectorError::new(ConnectorErrorCode::McpBundleDigestChanged).into());
        }
        let bundle_id = uuid::Uuid::new_v4();
        let server_id = McpServerId::new();
        let relative_directory = format!("{MCPB_DIRECTORY}/{bundle_id}");
        let target_path = WorkspacePath::parse(&relative_directory)?;
        let destination_path = self
            .0
            .data_directory
            .join(MCPB_DIRECTORY)
            .join(bundle_id.to_string());
        let destination =
            McpBundleDestination::new(bundle_id, &destination_path).map_err(AppError::from)?;
        let environment = self.bundle_environment();
        let context =
            RequestContext::new(Instant::now() + CONNECTOR_OPERATION_TIMEOUT, cancel.clone());
        let install_plan = McpBundle::plan_install(
            &inspected.file_name,
            &bytes,
            &plan,
            &destination,
            &McpBundleValues::new(),
            &environment,
            &context,
        )
        .map_err(AppError::from)?;
        let mut executable_entries = Vec::with_capacity(install_plan.executable_entries().len());
        for entry in install_plan.executable_entries() {
            executable_entries.push(WorkspacePath::parse(entry)?);
        }
        let data_root = self.0.data_root().await?;
        let data_workspace = Workspace::new(data_root);
        data_workspace
            .create_directory(&WorkspacePath::parse(MCPB_DIRECTORY)?)
            .await?;
        let staged = data_workspace
            .stage_executable_archive(
                &bytes,
                &target_path,
                ArchiveLimits::default(),
                &executable_entries,
                &cancel,
            )
            .await?;
        staged.publish(&cancel).await?;
        let inspection = match data_workspace
            .inspect_executable_archive(
                &target_path,
                ArchiveLimits::default(),
                &executable_entries,
                &cancel,
            )
            .await
        {
            Ok(inspection) => inspection,
            Err(error) => {
                cleanup_bundle_directory(&data_workspace, &target_path).await;
                return Err(error.into());
            }
        };
        let mut tree_entries = Vec::with_capacity(inspection.entries().len());
        for entry in inspection.entries() {
            match McpBundleTreeEntry::new(
                entry.path().as_str(),
                McpBundleDigest::from_sha256(*entry.sha256()),
                entry.executable(),
            ) {
                Ok(tree_entry) => tree_entries.push(tree_entry),
                Err(error) => {
                    cleanup_bundle_directory(&data_workspace, &target_path).await;
                    return Err(error.into());
                }
            }
        }
        let verified_tree = match McpBundleTreeDigest::from_entries(&tree_entries) {
            Ok(digest) => digest,
            Err(error) => {
                cleanup_bundle_directory(&data_workspace, &target_path).await;
                return Err(error.into());
            }
        };
        if verified_tree != *install_plan.tree_digest() {
            cleanup_bundle_directory(&data_workspace, &target_path).await;
            return Err(ConnectorError::new(ConnectorErrorCode::McpBundleDigestChanged).into());
        }
        let bundle_record = match McpBundleRecord::new(&install_plan, server_id, relative_directory)
            .and_then(|record| record.mark_available(inspection.identity().as_str()))
        {
            Ok(record) => record,
            Err(error) => {
                cleanup_bundle_directory(&data_workspace, &target_path).await;
                return Err(error.into());
            }
        };
        let transport = McpTransport::stdio(install_plan.command())
            .with_args(install_plan.args().to_vec())
            .with_env(install_plan.env().clone())
            .with_cwd(install_plan.cwd().to_path_buf());
        let draft = McpServerDraft::new(install_plan.display_name(), transport);
        let server_record = McpServerRecord::new(server_id, draft, Some(bundle_id));
        let (current, revision) = match self.connector_settings_value() {
            Ok(pair) => pair,
            Err(error) => {
                cleanup_bundle_directory(&data_workspace, &target_path).await;
                return Err(error);
            }
        };
        let mut bundles = match bundles_from(&current) {
            Ok(bundles) => bundles,
            Err(error) => {
                cleanup_bundle_directory(&data_workspace, &target_path).await;
                return Err(error);
            }
        };
        bundles.push(bundle_record);
        let server_value = match serde_json::to_value(&server_record) {
            Ok(value) => value,
            Err(_) => {
                cleanup_bundle_directory(&data_workspace, &target_path).await;
                return Err(invalid_settings());
            }
        };
        let bundles_value = match serde_json::to_value(&bundles) {
            Ok(value) => value,
            Err(_) => {
                cleanup_bundle_directory(&data_workspace, &target_path).await;
                return Err(invalid_settings());
            }
        };
        let change = ConnectorSettingsChange::new(Value::Array(vec![
            json!({"action": "upsert_mcp_server", "server": server_value}),
            json!({"action": "replace_mcp_bundles", "bundles": bundles_value}),
        ]));
        match self.apply_connector_settings_inner(revision, change).await {
            Ok(snapshot) => Ok(snapshot),
            Err(error) => {
                cleanup_bundle_directory(&data_workspace, &target_path).await;
                Err(error)
            }
        }
    }

    async fn run_bundle_remove(
        &self,
        bundle: String,
        cancel: CancellationToken,
    ) -> Result<ConnectorSettingsSnapshot, AppError> {
        if cancel.is_cancelled() {
            return Err(app_error("connectors.cancelled"));
        }
        let (current, revision) = self.connector_settings_value()?;
        let bundles = bundles_from(&current)?;
        let removed = bundles
            .iter()
            .find(|entry| entry.bundle_id().to_string() == bundle)
            .cloned()
            .ok_or_else(|| app_error("app.not_found"))?;
        let remaining_bundles: Vec<McpBundleRecord> = bundles
            .into_iter()
            .filter(|entry| entry.bundle_id() != removed.bundle_id())
            .collect();
        let bundles_value =
            serde_json::to_value(&remaining_bundles).map_err(|_| invalid_settings())?;
        let change = ConnectorSettingsChange::new(Value::Array(vec![
            json!({"action": "replace_mcp_bundles", "bundles": bundles_value}),
            json!({
                "action": "remove_mcp_server",
                "server": removed.server_id().as_uuid().to_string(),
            }),
        ]));
        let snapshot = self
            .apply_connector_settings_inner(revision, change)
            .await?;
        if let Ok(data_root) = self.0.data_root().await {
            let data_workspace = Workspace::new(data_root);
            let expected_directory = expected_bundle_directory(removed.bundle_id());
            if removed.directory() != expected_directory {
                logging::warn!("app.refused_unexpected_bundle_directory_removal");
            } else if let Ok(target_path) = WorkspacePath::parse(&expected_directory) {
                match data_workspace.prepare_deletion(&target_path, true).await {
                    Ok(target) => {
                        if let Err(error) = data_workspace.remove(target.confirmed_by_user()).await
                            && !matches!(error, WorkspaceError::NotFound)
                        {
                            logging::warn!(
                                error.code = %error.code(),
                                "app.failed_to_remove_bundle_directory"
                            );
                        }
                    }
                    Err(WorkspaceError::NotFound) => {}
                    Err(error) => logging::warn!(
                        error.code = %error.code(),
                        "app.failed_to_remove_bundle_directory"
                    ),
                }
            }
        }
        Ok(snapshot)
    }

    async fn run_a2a_card(
        &self,
        team: String,
        cancel: CancellationToken,
    ) -> Result<connectors::A2aCardSummary, AppError> {
        if cancel.is_cancelled() {
            return Err(app_error("connectors.cancelled"));
        }
        let (value, _) = self.connector_settings_value()?;
        let record = record_for(&value, &team)?;
        let endpoint = endpoint_for(self, &record)?;
        let client = A2aClient::new().map_err(AppError::from)?;
        let context = RequestContext::new(Instant::now() + CONNECTOR_OPERATION_TIMEOUT, cancel);
        let connection = client
            .connect(&endpoint, context)
            .await
            .map_err(AppError::from)?;
        Ok(connection.card().clone())
    }

    pub fn connector_operation_result(
        &self,
        _task: &TaskId,
    ) -> Result<Option<ConnectorOperationResult>, AppError> {
        Err(app_error("app.not_found"))
    }

    pub fn connector_grants(&self) -> Result<Vec<ConnectorGrant>, AppError> {
        let (value, _) = self.connector_settings_value()?;
        grants_from(&value)
    }

    pub fn connector_server_authorized(
        &self,
        server: &McpServerId,
        scope: ConnectorGrantScope,
    ) -> Result<bool, AppError> {
        let (value, _) = self.connector_settings_value()?;
        let Some(record) = server_record(&value, server)? else {
            return Ok(false);
        };
        if !record.enabled() || !server_available(&value, &record)? {
            return Ok(false);
        }
        let scope_matches = match record.transport() {
            McpTransport::Stdio { .. } => scope == ConnectorGrantScope::ProcessLaunch,
            McpTransport::StreamableHttp { .. } => {
                scope == ConnectorGrantScope::NonLoopbackHttp
                    && requires_non_loopback_approval(record.transport())
            }
            _ => false,
        };
        if !scope_matches {
            return Ok(false);
        }
        let digest = server_digest(&value, &record)?;
        Ok(grant_for(&value, server, scope)?.is_some_and(|grant| grant.digest() == &digest))
    }
}

fn write_error(error: WorkspaceError) -> AppError {
    match error {
        WorkspaceError::Conflict => conflict(),
        other => other.into(),
    }
}

fn read_connectors(store: &SettingsStore) -> Result<Value, AppError> {
    let mut value = default_connectors();
    match store.get(CONNECTORS_KEY) {
        None => {}
        Some(Value::Object(raw)) => {
            match raw.get("version") {
                Some(Value::Number(version)) if version.as_u64() == Some(SETTINGS_VERSION) => {}
                _ => return Err(invalid_settings()),
            }
            merge_value(&mut value, &Value::Object(raw));
        }
        Some(_) => return Err(invalid_settings()),
    }
    validate_connectors(&value)?;
    Ok(value)
}

fn merge_value(base: &mut Value, overlay: &Value) {
    match (base, overlay) {
        (Value::Object(base_map), Value::Object(overlay_map)) => {
            for (key, value) in overlay_map {
                match base_map.get_mut(key) {
                    Some(existing) => merge_value(existing, value),
                    None => {
                        base_map.insert(key.clone(), value.clone());
                    }
                }
            }
        }
        (base, overlay) => *base = overlay.clone(),
    }
}

fn connectors_revision(value: &Value) -> Result<ConnectorSettingsRevision, AppError> {
    let text = serde_json::to_string(value).map_err(|error| {
        AppError::builder(invalid_settings().code().clone())
            .source(error)
            .build()
    })?;
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    Ok(ConnectorSettingsRevision::from_host(format!(
        "{:016x}",
        hasher.finish()
    )))
}

fn section_object<'a>(value: &'a Value, key: &str) -> Result<&'a Map<String, Value>, AppError> {
    value
        .get(key)
        .and_then(Value::as_object)
        .ok_or_else(invalid_settings)
}

fn validate_connectors(value: &Value) -> Result<(), AppError> {
    let root = value.as_object().ok_or_else(invalid_settings)?;
    match root.get("version") {
        Some(Value::Number(version)) if version.as_u64() == Some(SETTINGS_VERSION) => {}
        _ => return Err(invalid_settings()),
    }
    let mcp: McpSection =
        serde_json::from_value(Value::Object(section_object(value, "mcp")?.clone()))
            .map_err(|_| invalid_settings())?;
    validate_mcp(&mcp)?;
    let a2a: A2aSection =
        serde_json::from_value(Value::Object(section_object(value, "a2a")?.clone()))
            .map_err(|_| invalid_settings())?;
    validate_remote_teams(&a2a)?;
    let browser: BrowserSection =
        serde_json::from_value(Value::Object(section_object(value, "browser")?.clone()))
            .map_err(|_| invalid_settings())?;
    if browser
        .executable_path
        .as_ref()
        .is_some_and(|path| !path.is_absolute())
    {
        return Err(invalid_settings());
    }
    let search: WebSearchSection =
        serde_json::from_value(Value::Object(section_object(value, "web_search")?.clone()))
            .map_err(|_| invalid_settings())?;
    validate_web_search(&search)?;
    let fetch: WebFetchSection =
        serde_json::from_value(Value::Object(section_object(value, "web_fetch")?.clone()))
            .map_err(|_| invalid_settings())?;
    validate_web_fetch(&fetch)?;
    grants_from(value)?;
    Ok(())
}

fn validate_mcp(section: &McpSection) -> Result<(), AppError> {
    if section.servers.len() > MAX_MCP_SERVERS || section.bundles.len() > MAX_MCP_BUNDLES {
        return Err(invalid_settings());
    }
    let mut server_ids = HashSet::new();
    for server in &section.servers {
        if !server_ids.insert(server.id()) {
            return Err(invalid_settings());
        }
    }
    let mut bundle_ids = HashSet::new();
    let mut bundle_servers = HashSet::new();
    for bundle in &section.bundles {
        if !bundle_ids.insert(bundle.bundle_id()) {
            return Err(invalid_settings());
        }
        if !bundle_servers.insert(bundle.server_id()) {
            return Err(invalid_settings());
        }
        if bundle.directory() != expected_bundle_directory(bundle.bundle_id()) {
            return Err(invalid_settings());
        }
        if bundle.state() != McpBundleState::PendingPublication
            && !server_ids.contains(&bundle.server_id())
        {
            return Err(invalid_settings());
        }
        if let Some(server) = section
            .servers
            .iter()
            .find(|server| server.id() == bundle.server_id())
            && server.bundle_id() != Some(bundle.bundle_id())
        {
            return Err(invalid_settings());
        }
    }
    for server in &section.servers {
        if let Some(bundle_id) = server.bundle_id()
            && !section
                .bundles
                .iter()
                .any(|bundle| bundle.bundle_id() == bundle_id && bundle.server_id() == server.id())
        {
            return Err(invalid_settings());
        }
    }
    Ok(())
}

fn validate_remote_teams(section: &A2aSection) -> Result<(), AppError> {
    if section.remote_teams.len() > MAX_REMOTE_TEAMS {
        return Err(invalid_settings());
    }
    let mut names = Vec::new();
    for (name, record) in &section.remote_teams {
        validate_team_name(name)?;
        if names
            .iter()
            .any(|existing: &String| existing.eq_ignore_ascii_case(name))
        {
            return Err(invalid_settings());
        }
        names.push(name.clone());
        let endpoint = A2aEndpoint::new(record.card_url()).map_err(AppError::from)?;
        let endpoint = match record.approved_service_origin() {
            Some(origin) => endpoint
                .with_approved_service_origin(origin)
                .map_err(AppError::from)?,
            None => endpoint,
        };
        if let Some(token) = record.token() {
            endpoint.with_token(token).map_err(AppError::from)?;
        }
    }
    Ok(())
}

fn validate_team_name(name: &str) -> Result<(), AppError> {
    let bytes = name.as_bytes();
    let Some(first) = bytes.first() else {
        return Err(invalid_settings());
    };
    if !first.is_ascii_lowercase()
        || bytes.len() > 96
        || !bytes[1..].iter().all(u8::is_ascii_alphanumeric)
    {
        return Err(invalid_settings());
    }
    Ok(())
}

fn validate_web_search(section: &WebSearchSection) -> Result<(), AppError> {
    match section.provider.as_str() {
        "duckduckgo" | "deepseek" | "tavily" => {}
        _ => return Err(invalid_settings()),
    }
    SearchOptions::default()
        .with_max_results(section.max_results)
        .map_err(AppError::from)?
        .with_timeout(Duration::from_millis(section.timeout_ms))
        .map_err(AppError::from)?;
    validate_secret(&section.deepseek_api_key)?;
    validate_secret(&section.tavily_api_key)
}

fn previous_mcp_secret_value<'a>(
    previous: &'a Value,
    server_id: &str,
    is_env: bool,
    name: &str,
) -> Option<&'a str> {
    let field = if is_env { "env" } else { "headers" };
    previous
        .pointer("/mcp/servers")
        .and_then(Value::as_array)?
        .iter()
        .find(|server| server.get("id").and_then(Value::as_str) == Some(server_id))
        .and_then(|server| server.get(field))
        .and_then(Value::as_object)
        .and_then(|map| map.get(name))
        .and_then(Value::as_str)
}

fn validate_secret(value: &Option<String>) -> Result<(), AppError> {
    let Some(value) = value else {
        return Ok(());
    };
    let trimmed = value.trim();
    if trimmed.encode_utf16().count() > MAX_SECRET_CHARS {
        return Err(invalid_settings());
    }
    Ok(())
}

fn validate_web_fetch(section: &WebFetchSection) -> Result<(), AppError> {
    FetchOptions::default()
        .with_max_chars(section.max_chars)
        .map_err(AppError::from)?
        .with_timeout(Duration::from_millis(section.timeout_ms))
        .map_err(AppError::from)?;
    match section.network.as_str() {
        "direct" | "system_proxy" => Ok(()),
        _ => Err(invalid_settings()),
    }
}

fn apply_change(value: &mut Value, change: &Value) -> Result<(), AppError> {
    if let Value::Array(items) = change {
        for item in items {
            apply_change(value, item)?;
        }
        return Ok(());
    }
    let Value::Object(change_map) = change else {
        return Err(invalid_settings());
    };
    if let Some(Value::Object(inner)) = change_map.get(CONNECTORS_KEY) {
        return apply_change(value, &Value::Object(inner.clone()));
    }
    if let Some(version) = change_map.get("version")
        && version.as_u64() != Some(SETTINGS_VERSION)
    {
        return Err(invalid_settings());
    }
    if change_map.contains_key("action") {
        let action: ConnectorSettingsAction =
            serde_json::from_value(change.clone()).map_err(|_| invalid_settings())?;
        return apply_action(value, action);
    }
    let Some(target) = value.as_object_mut() else {
        return Err(invalid_settings());
    };
    for (key, entry) in change_map {
        if key == "version" || key == "action" {
            continue;
        }
        if key == "grants" {
            if target.get(key) != Some(entry) {
                return Err(invalid_settings());
            }
            continue;
        }
        match target.get_mut(key) {
            Some(existing) => merge_value(existing, entry),
            None => {
                target.insert(key.clone(), entry.clone());
            }
        }
    }
    Ok(())
}

fn apply_action(value: &mut Value, action: ConnectorSettingsAction) -> Result<(), AppError> {
    match action {
        ConnectorSettingsAction::UpsertMcpServer { server } => upsert_server(value, &server),
        ConnectorSettingsAction::RemoveMcpServer { server } => {
            let id = parse_server_id(&server)?;
            let servers = servers_mut(value)?;
            servers.retain(|entry| {
                entry
                    .get("id")
                    .and_then(Value::as_str)
                    .and_then(|text| uuid::Uuid::parse_str(text).ok())
                    != Some(*id.as_uuid())
            });
            remove_grants_for_server(value, &id)
        }
        ConnectorSettingsAction::SetMcpServerEnabled { server, enabled } => {
            let id = parse_server_id(&server)?;
            let servers = servers_mut(value)?;
            let Some(entry) = servers.iter_mut().find(|entry| {
                entry
                    .get("id")
                    .and_then(Value::as_str)
                    .and_then(|text| uuid::Uuid::parse_str(text).ok())
                    == Some(*id.as_uuid())
            }) else {
                return Err(invalid_settings());
            };
            let Some(object) = entry.as_object_mut() else {
                return Err(invalid_settings());
            };
            object.insert("enabled".to_owned(), Value::Bool(enabled));
            Ok(())
        }
        ConnectorSettingsAction::ImportMcpServers { source } => import_servers(value, &source),
        ConnectorSettingsAction::UpsertRemoteTeam { name, team } => {
            validate_team_name(&name)?;
            let record: A2aTeamRecord =
                serde_json::from_value(team).map_err(|_| invalid_settings())?;
            let teams = remote_teams_mut(value)?;
            let collision = teams
                .keys()
                .any(|existing| existing != &name && existing.eq_ignore_ascii_case(&name));
            if collision {
                return Err(invalid_settings());
            }
            teams.insert(
                name,
                serde_json::to_value(record).map_err(|_| invalid_settings())?,
            );
            Ok(())
        }
        ConnectorSettingsAction::RemoveRemoteTeam { name } => {
            remote_teams_mut(value)?.remove(&name);
            Ok(())
        }
        ConnectorSettingsAction::SetRemoteTeamEnabled { name, enabled } => {
            let teams = remote_teams_mut(value)?;
            let Some(team) = teams.get_mut(&name) else {
                return Err(invalid_settings());
            };
            let Some(object) = team.as_object_mut() else {
                return Err(invalid_settings());
            };
            object.insert("enabled".to_owned(), Value::Bool(enabled));
            Ok(())
        }
        ConnectorSettingsAction::ReplaceMcpBundles { bundles } => {
            let mcp = section_object_mut(value, "mcp")?;
            mcp.insert("bundles".to_owned(), bundles);
            Ok(())
        }
        ConnectorSettingsAction::ReplaceBrowser { browser } => {
            merge_section(value, "browser", &browser)
        }
        ConnectorSettingsAction::ReplaceWebSearch { web_search } => {
            merge_section(value, "web_search", &web_search)
        }
        ConnectorSettingsAction::ReplaceWebFetch { web_fetch } => {
            merge_section(value, "web_fetch", &web_fetch)
        }
    }
}

fn parse_server_id(value: &Value) -> Result<McpServerId, AppError> {
    let text = value.as_str().ok_or_else(invalid_settings)?;
    let uuid = uuid::Uuid::parse_str(text).map_err(|_| invalid_settings())?;
    Ok(McpServerId::from_uuid(uuid))
}

fn parse_server(value: &Value) -> Result<McpServerRecord, AppError> {
    let object = value.as_object().ok_or_else(invalid_settings)?;
    if object.contains_key("id") {
        serde_json::from_value(value.clone()).map_err(|_| invalid_settings())
    } else {
        let draft: McpServerDraft =
            serde_json::from_value(value.clone()).map_err(|_| invalid_settings())?;
        Ok(McpServerRecord::new(McpServerId::new(), draft, None))
    }
}

fn upsert_server(value: &mut Value, server: &Value) -> Result<(), AppError> {
    let mut record = parse_server(server)?;
    let servers = servers_mut(value)?;
    if let Some(existing) = servers.iter_mut().find(|entry| {
        entry
            .get("id")
            .and_then(Value::as_str)
            .and_then(|text| uuid::Uuid::parse_str(text).ok())
            == Some(*record.id().as_uuid())
    }) {
        if record.bundle_id().is_none()
            && let Some(bundle_id) = existing
                .get("bundle_id")
                .and_then(Value::as_str)
                .and_then(|text| uuid::Uuid::parse_str(text).ok())
        {
            record = record.with_bundle_id(Some(bundle_id));
        }
        let serialized = serde_json::to_value(&record).map_err(|_| invalid_settings())?;
        *existing = serialized;
        return Ok(());
    }
    if servers.len() >= MAX_MCP_SERVERS {
        return Err(invalid_settings());
    }
    let serialized = serde_json::to_value(&record).map_err(|_| invalid_settings())?;
    servers.push(serialized);
    Ok(())
}

fn import_servers(value: &mut Value, source: &Value) -> Result<(), AppError> {
    let bytes = match source {
        Value::String(text) => text.as_bytes().to_vec(),
        other => serde_json::to_vec(other).map_err(|_| invalid_settings())?,
    };
    let outcome = McpServerDraft::parse_import(&bytes).map_err(AppError::from)?;
    let servers = servers_mut(value)?;
    for draft in outcome.drafts() {
        if servers.len() >= MAX_MCP_SERVERS {
            return Err(invalid_settings());
        }
        let record = McpServerRecord::new(McpServerId::new(), draft.clone(), None);
        servers.push(serde_json::to_value(&record).map_err(|_| invalid_settings())?);
    }
    Ok(())
}

fn merge_section(value: &mut Value, key: &str, overlay: &Value) -> Result<(), AppError> {
    let object = overlay.as_object().ok_or_else(invalid_settings)?;
    let section = section_object_mut(value, key)?;
    for (name, entry) in object {
        section.insert(name.clone(), entry.clone());
    }
    Ok(())
}

fn section_object_mut<'a>(
    value: &'a mut Value,
    key: &str,
) -> Result<&'a mut Map<String, Value>, AppError> {
    let Some(root) = value.as_object_mut() else {
        return Err(invalid_settings());
    };
    let entry = root
        .entry(key.to_owned())
        .or_insert_with(|| Value::Object(Map::new()));
    entry.as_object_mut().ok_or_else(invalid_settings)
}

fn servers_mut(value: &mut Value) -> Result<&mut Vec<Value>, AppError> {
    let mcp = section_object_mut(value, "mcp")?;
    let entry = mcp
        .entry("servers".to_owned())
        .or_insert_with(|| Value::Array(Vec::new()));
    entry.as_array_mut().ok_or_else(invalid_settings)
}

fn remote_teams_mut(value: &mut Value) -> Result<&mut Map<String, Value>, AppError> {
    let a2a = section_object_mut(value, "a2a")?;
    let teams = a2a
        .entry("remote_teams".to_owned())
        .or_insert_with(|| Value::Object(Map::new()));
    teams.as_object_mut().ok_or_else(invalid_settings)
}

pub(crate) fn servers_from(value: &Value) -> Result<Vec<McpServerRecord>, AppError> {
    let mcp = section_object(value, "mcp")?;
    serde_json::from_value(
        mcp.get("servers")
            .cloned()
            .unwrap_or(Value::Array(Vec::new())),
    )
    .map_err(|_| invalid_settings())
}

pub(crate) fn bundles_from(value: &Value) -> Result<Vec<McpBundleRecord>, AppError> {
    let mcp = section_object(value, "mcp")?;
    serde_json::from_value(
        mcp.get("bundles")
            .cloned()
            .unwrap_or(Value::Array(Vec::new())),
    )
    .map_err(|_| invalid_settings())
}

pub(crate) fn server_record(
    value: &Value,
    server: &McpServerId,
) -> Result<Option<McpServerRecord>, AppError> {
    Ok(servers_from(value)?
        .into_iter()
        .find(|record| record.id() == *server))
}

pub(crate) fn server_digest(
    value: &Value,
    server: &McpServerRecord,
) -> Result<ApprovalDigest, AppError> {
    let tree = match server.bundle_id() {
        Some(bundle_id) => {
            let bundle = bundles_from(value)?
                .into_iter()
                .find(|bundle| bundle.bundle_id() == bundle_id)
                .ok_or_else(invalid_settings)?;
            Some(*bundle.tree_digest())
        }
        None => None,
    };
    Ok(server.approval_digest(tree.as_ref()))
}

pub(crate) fn server_available(value: &Value, server: &McpServerRecord) -> Result<bool, AppError> {
    match server.bundle_id() {
        Some(bundle_id) => Ok(bundles_from(value)?.into_iter().any(|bundle| {
            bundle.bundle_id() == bundle_id && bundle.state() == McpBundleState::Available
        })),
        None => Ok(true),
    }
}

fn expected_bundle_directory(bundle_id: uuid::Uuid) -> String {
    format!("{MCPB_DIRECTORY}/{bundle_id}")
}

pub(crate) fn requires_non_loopback_approval(transport: &McpTransport) -> bool {
    match transport {
        McpTransport::Stdio { .. } => false,
        McpTransport::StreamableHttp { url, .. } => match url::Url::parse(url) {
            Ok(parsed) if matches!(parsed.scheme(), "http" | "https") => !is_loopback_url(&parsed),
            _ => true,
        },
        _ => true,
    }
}

fn is_loopback_url(parsed: &url::Url) -> bool {
    match parsed.host() {
        Some(url::Host::Domain(domain)) => {
            let normalized = domain.trim_end_matches('.');
            normalized.eq_ignore_ascii_case("localhost")
                || normalized.to_ascii_lowercase().ends_with(".localhost")
        }
        Some(url::Host::Ipv4(address)) => address.is_loopback(),
        Some(url::Host::Ipv6(address)) => address.is_loopback(),
        None => false,
    }
}

pub(crate) fn grant_scope_name(scope: ConnectorGrantScope) -> &'static str {
    match scope {
        ConnectorGrantScope::ProcessLaunch => "process_launch",
        ConnectorGrantScope::NonLoopbackHttp => "non_loopback_http",
    }
}

pub(crate) fn approval_subject(scope: ConnectorGrantScope, server: &McpServerId) -> String {
    format!("{}:{}", grant_scope_name(scope), server.as_uuid())
}

fn grant_scope_from_name(name: &str) -> Option<ConnectorGrantScope> {
    match name {
        "process_launch" => Some(ConnectorGrantScope::ProcessLaunch),
        "non_loopback_http" => Some(ConnectorGrantScope::NonLoopbackHttp),
        _ => None,
    }
}

pub(crate) fn grants_from(value: &Value) -> Result<Vec<ConnectorGrant>, AppError> {
    let Some(grants) = value.get("grants") else {
        return Ok(Vec::new());
    };
    let Value::Array(items) = grants else {
        return Err(invalid_settings());
    };
    items.iter().map(parse_grant).collect()
}

fn parse_grant(value: &Value) -> Result<ConnectorGrant, AppError> {
    let object = value.as_object().ok_or_else(invalid_settings)?;
    let server = object
        .get("server")
        .and_then(Value::as_str)
        .ok_or_else(invalid_settings)
        .and_then(parse_server_id_text)?;
    let scope = object
        .get("scope")
        .and_then(Value::as_str)
        .and_then(grant_scope_from_name)
        .ok_or_else(invalid_settings)?;
    let digest = object
        .get("digest")
        .and_then(Value::as_str)
        .ok_or_else(invalid_settings)
        .and_then(|text| ApprovalDigest::from_hex(text).map_err(AppError::from))?;
    let granted_at_ms = object
        .get("granted_at_ms")
        .and_then(Value::as_u64)
        .ok_or_else(invalid_settings)?;
    Ok(ConnectorGrant {
        server,
        scope,
        digest,
        granted_at_ms,
    })
}

fn parse_server_id_text(text: &str) -> Result<McpServerId, AppError> {
    uuid::Uuid::parse_str(text)
        .map(McpServerId::from_uuid)
        .map_err(|_| invalid_settings())
}

pub(crate) fn grant_for(
    value: &Value,
    server: &McpServerId,
    scope: ConnectorGrantScope,
) -> Result<Option<ConnectorGrant>, AppError> {
    Ok(grants_from(value)?
        .into_iter()
        .find(|grant| grant.server() == server && grant.scope() == scope))
}

pub(crate) fn upsert_grant(value: &mut Value, grant: ConnectorGrant) -> Result<(), AppError> {
    let Some(root) = value.as_object_mut() else {
        return Err(invalid_settings());
    };
    let entry = root
        .entry("grants".to_owned())
        .or_insert_with(|| Value::Array(Vec::new()));
    let grants = entry.as_array_mut().ok_or_else(invalid_settings)?;
    let serialized = serde_json::json!({
        "server": grant.server().as_uuid().to_string(),
        "scope": grant_scope_name(grant.scope()),
        "digest": grant.digest().to_hex(),
        "granted_at_ms": grant.granted_at_ms(),
    });
    let existing = grants.iter_mut().find(|entry| {
        entry
            .get("server")
            .and_then(Value::as_str)
            .and_then(|text| uuid::Uuid::parse_str(text).ok())
            == Some(*grant.server().as_uuid())
            && entry.get("scope").and_then(Value::as_str) == Some(grant_scope_name(grant.scope()))
    });
    match existing {
        Some(entry) => {
            let Some(object) = entry.as_object_mut() else {
                return Err(invalid_settings());
            };
            if let Value::Object(values) = serialized {
                for (key, field) in values {
                    object.insert(key, field);
                }
            }
        }
        None => grants.push(serialized),
    }
    Ok(())
}

pub(crate) fn remove_grants_for_server(
    value: &mut Value,
    server: &McpServerId,
) -> Result<(), AppError> {
    let Some(root) = value.as_object_mut() else {
        return Err(invalid_settings());
    };
    let Some(grants) = root.get_mut("grants").and_then(Value::as_array_mut) else {
        return Ok(());
    };
    grants.retain(|entry| {
        entry
            .get("server")
            .and_then(Value::as_str)
            .and_then(|text| uuid::Uuid::parse_str(text).ok())
            != Some(*server.as_uuid())
    });
    Ok(())
}

fn remove_grants_for_missing_servers(
    previous: &Value,
    updated: &mut Value,
) -> Result<(), AppError> {
    let remaining: HashSet<McpServerId> =
        servers_from(updated)?.into_iter().map(|s| s.id()).collect();
    for server in servers_from(previous)? {
        if !remaining.contains(&server.id()) {
            remove_grants_for_server(updated, &server.id())?;
        }
    }
    Ok(())
}

fn connector_settings_view(value: &Value) -> ConnectorSettingsView {
    let mcp_servers = value
        .pointer("/mcp/servers")
        .and_then(Value::as_array)
        .map(|servers| {
            servers
                .iter()
                .filter_map(|server| serde_json::from_value(server.clone()).ok())
                .collect()
        })
        .unwrap_or_default();
    let mcp_bundles = value
        .pointer("/mcp/bundles")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let remote_teams = value
        .pointer("/a2a/remote_teams")
        .and_then(Value::as_object)
        .map(|teams| {
            teams
                .iter()
                .filter_map(|(name, team)| {
                    serde_json::from_value(team.clone())
                        .ok()
                        .map(|team| (name.clone(), team))
                })
                .collect()
        })
        .unwrap_or_default();
    ConnectorSettingsView {
        mcp_servers,
        mcp_bundles,
        remote_teams,
        browser: value
            .get("browser")
            .cloned()
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_default(),
        web_search: value
            .get("web_search")
            .cloned()
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_default(),
        web_fetch: value
            .get("web_fetch")
            .cloned()
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_default(),
    }
}

fn connector_command_value(
    command: ConnectorSettingsCommand,
    current: &Value,
) -> Result<Value, AppError> {
    match command {
        ConnectorSettingsCommand::UpsertMcpServer { server } => {
            let mut object = Map::new();
            if let Some(id) = server.id {
                object.insert("id".to_owned(), Value::String(id.as_uuid().to_string()));
            }
            object.insert("name".to_owned(), Value::String(server.name));
            object.insert("enabled".to_owned(), Value::Bool(server.enabled));
            let existing = server
                .id
                .and_then(|id| server_record(current, &id).ok().flatten());
            if let Some(bundle_id) = existing.as_ref().and_then(McpServerRecord::bundle_id) {
                object.insert("bundle_id".to_owned(), Value::String(bundle_id.to_string()));
            }
            match server.transport {
                McpTransportInput::Stdio {
                    command,
                    args,
                    env,
                    cwd,
                } => {
                    object.insert("transport".to_owned(), Value::String("stdio".to_owned()));
                    object.insert("command".to_owned(), Value::String(command));
                    if !args.is_empty() {
                        object.insert(
                            "args".to_owned(),
                            Value::Array(args.into_iter().map(Value::String).collect()),
                        );
                    }
                    let mut values = existing
                        .as_ref()
                        .and_then(|server| match server.transport() {
                            McpTransport::Stdio { env, .. } => Some(env.clone()),
                            McpTransport::StreamableHttp { .. } => None,
                            _ => None,
                        })
                        .unwrap_or_default();
                    for (name, value) in env {
                        match value {
                            Some(value) if value.is_empty() => {
                                values.remove(&name);
                            }
                            Some(value) => {
                                values.insert(name, value);
                            }
                            None => {}
                        }
                    }
                    if !values.is_empty() {
                        object.insert(
                            "env".to_owned(),
                            Value::Object(
                                values
                                    .into_iter()
                                    .map(|(name, value)| (name, Value::String(value)))
                                    .collect(),
                            ),
                        );
                    }
                    if let Some(cwd) = cwd {
                        object.insert(
                            "cwd".to_owned(),
                            Value::String(cwd.to_string_lossy().into_owned()),
                        );
                    }
                }
                McpTransportInput::StreamableHttp { url, headers } => {
                    object.insert(
                        "transport".to_owned(),
                        Value::String("streamable_http".to_owned()),
                    );
                    object.insert("url".to_owned(), Value::String(url));
                    let mut values = existing
                        .as_ref()
                        .and_then(|server| match server.transport() {
                            McpTransport::StreamableHttp { headers, .. } => Some(headers.clone()),
                            McpTransport::Stdio { .. } => None,
                            _ => None,
                        })
                        .unwrap_or_default();
                    for (name, value) in headers {
                        match value {
                            Some(value) if value.is_empty() => {
                                values.remove(&name);
                            }
                            Some(value) => {
                                values.insert(name, value);
                            }
                            None => {}
                        }
                    }
                    if !values.is_empty() {
                        object.insert(
                            "headers".to_owned(),
                            Value::Object(
                                values
                                    .into_iter()
                                    .map(|(name, value)| (name, Value::String(value)))
                                    .collect(),
                            ),
                        );
                    }
                }
            }
            Ok(serde_json::json!({
                "action": "upsert_mcp_server",
                "server": Value::Object(object),
            }))
        }
        ConnectorSettingsCommand::RemoveMcpServer { server } => Ok(serde_json::json!({
            "action": "remove_mcp_server",
            "server": server.as_uuid().to_string(),
        })),
        ConnectorSettingsCommand::SetMcpServerEnabled { server, enabled } => {
            Ok(serde_json::json!({
                "action": "set_mcp_server_enabled",
                "server": server.as_uuid().to_string(),
                "enabled": enabled,
            }))
        }
        ConnectorSettingsCommand::ImportMcpServers { source } => Ok(serde_json::json!({
            "action": "import_mcp_servers",
            "source": source,
        })),
        ConnectorSettingsCommand::RemoveRemoteTeam { name } => Ok(serde_json::json!({
            "action": "remove_remote_team",
            "name": name,
        })),
        ConnectorSettingsCommand::SetRemoteTeamEnabled { name, enabled } => Ok(serde_json::json!({
            "action": "set_remote_team_enabled",
            "name": name,
            "enabled": enabled,
        })),
        ConnectorSettingsCommand::ReplaceBrowser { executable_path } => {
            let mut browser = Map::new();
            browser.insert(
                "executable_path".to_owned(),
                executable_path
                    .map(|path| Value::String(path.to_string_lossy().into_owned()))
                    .unwrap_or(Value::Null),
            );
            Ok(serde_json::json!({
                "action": "replace_browser",
                "browser": Value::Object(browser),
            }))
        }
        ConnectorSettingsCommand::ReplaceWebSearch {
            provider,
            max_results,
            timeout_ms,
            deepseek_api_key,
            tavily_api_key,
        } => {
            let mut search = Map::from_iter([
                ("provider".to_owned(), Value::String(provider)),
                ("max_results".to_owned(), Value::from(max_results)),
                ("timeout_ms".to_owned(), Value::from(timeout_ms)),
            ]);
            for (key, value) in [
                ("deepseek_api_key", deepseek_api_key),
                ("tavily_api_key", tavily_api_key),
            ] {
                if let Some(value) = value {
                    search.insert(key.to_owned(), Value::String(value));
                }
            }
            Ok(serde_json::json!({
                "action": "replace_web_search",
                "web_search": Value::Object(search),
            }))
        }
        ConnectorSettingsCommand::ReplaceWebFetch {
            max_chars,
            timeout_ms,
            network,
        } => Ok(serde_json::json!({
            "action": "replace_web_fetch",
            "web_fetch": {
                "max_chars": max_chars,
                "timeout_ms": timeout_ms,
                "network": network,
            },
        })),
    }
}

fn project_settings(value: &Value) -> Value {
    let mut projected = value.clone();
    if let Some(servers) = projected
        .pointer_mut("/mcp/servers")
        .and_then(Value::as_array_mut)
    {
        for server in servers {
            redact_server(server);
        }
    }
    if let Some(teams) = projected
        .pointer_mut("/a2a/remote_teams")
        .and_then(Value::as_object_mut)
    {
        for team in teams.values_mut() {
            if let Some(object) = team.as_object_mut() {
                let configured = object
                    .remove("token")
                    .is_some_and(|value| value.as_str().is_some_and(|text| !text.is_empty()));
                object.insert("token_configured".to_owned(), Value::Bool(configured));
            }
        }
    }
    if let Some(search) = projected
        .get_mut("web_search")
        .and_then(Value::as_object_mut)
    {
        for (key, configured_key) in [
            ("deepseek_api_key", "deepseek_configured"),
            ("tavily_api_key", "tavily_configured"),
        ] {
            let configured = search
                .remove(key)
                .is_some_and(|value| value.as_str().is_some_and(|text| !text.is_empty()));
            search.insert(configured_key.to_owned(), Value::Bool(configured));
        }
    }
    projected
}

fn redact_server(value: &mut Value) {
    let Some(object) = value.as_object_mut() else {
        return;
    };
    let transport = object
        .get("transport")
        .and_then(Value::as_str)
        .map(str::to_owned);
    match transport.as_deref() {
        Some("stdio") => {
            if let Some(env) = object.get_mut("env").and_then(Value::as_object_mut) {
                for value in env.values_mut() {
                    *value = Value::Bool(true);
                }
            }
        }
        Some("streamable_http") => {
            if let Some(headers) = object.get_mut("headers").and_then(Value::as_object_mut) {
                for value in headers.values_mut() {
                    *value = Value::Bool(true);
                }
            }
        }
        _ => {}
    }
}

pub(crate) fn web_search_credential_key(field: &str) -> Result<CredentialKey, AppError> {
    let suffix = match field {
        "deepseek_api_key" => "connector-web-search-deepseek",
        "tavily_api_key" => "connector-web-search-tavily",
        _ => return Err(invalid_settings()),
    };
    CredentialKey::text_provider(suffix)
}

pub(crate) fn a2a_token_credential_key(team_name: &str) -> Result<CredentialKey, AppError> {
    let hash = sha256_hex(team_name.as_bytes());
    CredentialKey::text_provider(&format!("connector-a2a-{hash}"))
}

fn mcp_env_credential_key(server_id: &str, name: &str) -> Result<CredentialKey, AppError> {
    let hash = sha256_hex(name.as_bytes());
    CredentialKey::text_provider(&format!("connector-mcp-env-{server_id}-{}", &hash[..32]))
}

fn mcp_header_credential_key(server_id: &str, name: &str) -> Result<CredentialKey, AppError> {
    let hash = sha256_hex(name.as_bytes());
    CredentialKey::text_provider(&format!("connector-mcp-hdr-{server_id}-{}", &hash[..32]))
}

fn collect_mcp_secret_keys(value: &Value) -> HashSet<(String, bool, String)> {
    let mut keys = HashSet::new();
    let Some(servers) = value.pointer("/mcp/servers").and_then(Value::as_array) else {
        return keys;
    };
    for server in servers {
        let Some(object) = server.as_object() else {
            continue;
        };
        let Some(server_id) = object.get("id").and_then(Value::as_str) else {
            continue;
        };
        match object.get("transport").and_then(Value::as_str) {
            Some("stdio") => {
                if let Some(env) = object.get("env").and_then(Value::as_object) {
                    for (name, val) in env {
                        if val.is_string() {
                            keys.insert((server_id.to_owned(), true, name.clone()));
                        }
                    }
                }
            }
            Some("streamable_http") => {
                if let Some(headers) = object.get("headers").and_then(Value::as_object) {
                    for (name, val) in headers {
                        if val.is_string() {
                            keys.insert((server_id.to_owned(), false, name.clone()));
                        }
                    }
                }
            }
            _ => {}
        }
    }
    keys
}

pub(crate) fn grant_now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| u64::try_from(duration.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

async fn read_bundle_archive_bytes(path: &Path) -> Result<Vec<u8>, AppError> {
    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || {
        read_bundle_archive_bytes_blocking(&path, MAX_BUNDLE_ARCHIVE_BYTES)
    })
    .await
    .map_err(|error| {
        ConnectorError::new(ConnectorErrorCode::McpBundleStorageFailed).with_source(error)
    })?
}

fn read_bundle_archive_bytes_blocking(path: &Path, limit: u64) -> Result<Vec<u8>, AppError> {
    use std::io::Read;

    let file = std::fs::File::open(path).map_err(|error| {
        ConnectorError::new(ConnectorErrorCode::McpBundleStorageFailed).with_source(error)
    })?;
    let metadata = file.metadata().map_err(|error| {
        ConnectorError::new(ConnectorErrorCode::McpBundleStorageFailed).with_source(error)
    })?;
    if !metadata.is_file() {
        return Err(ConnectorError::new(ConnectorErrorCode::McpBundleInvalidBundle).into());
    }
    if metadata.len() > limit {
        return Err(ConnectorError::too_large().into());
    }
    let capacity = usize::try_from(metadata.len()).unwrap_or(0);
    let mut bytes = Vec::with_capacity(capacity);
    let mut limited = file.take(limit.saturating_add(1));
    limited.read_to_end(&mut bytes).map_err(|error| {
        ConnectorError::new(ConnectorErrorCode::McpBundleStorageFailed).with_source(error)
    })?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > limit {
        return Err(ConnectorError::too_large().into());
    }
    Ok(bytes)
}

fn bundle_file_name(path: &Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .unwrap_or("bundle.mcpb")
        .to_owned()
}

async fn cleanup_bundle_directory(workspace: &Workspace, path: &WorkspacePath) {
    match workspace.prepare_deletion(path, true).await {
        Ok(target) => {
            if let Err(error) = workspace.remove(target.confirmed_by_user()).await {
                logging::warn!(
                    error.code = %error.code(),
                    "app.failed_to_remove_staged_bundle_directory_after_error"
                );
            }
        }
        Err(WorkspaceError::NotFound) => {}
        Err(error) => {
            logging::warn!(
                error.code = %error.code(),
                "app.failed_to_prepare_staged_bundle_cleanup"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_loopback_approval_rejects_backslash_authority_bypass() {
        let bypass = McpTransport::streamable_http("https://remote.example\\@127.0.0.1/");
        assert!(requires_non_loopback_approval(&bypass));

        let loopback = McpTransport::streamable_http("http://127.0.0.1:8080/mcp");
        assert!(!requires_non_loopback_approval(&loopback));

        let ipv6_loopback = McpTransport::streamable_http("http://[::1]:8080/mcp");
        assert!(!requires_non_loopback_approval(&ipv6_loopback));

        let localhost = McpTransport::streamable_http("https://localhost/mcp");
        assert!(!requires_non_loopback_approval(&localhost));

        let remote = McpTransport::streamable_http("https://remote.example/mcp");
        assert!(requires_non_loopback_approval(&remote));
    }

    #[test]
    fn read_bundle_archive_bytes_enforces_limit_on_single_handle() {
        let temp = tempfile::tempdir().expect("tempdir");
        let path = temp.path().join("bundle.mcpb");
        std::fs::write(&path, b"abcdef").expect("write");
        let ok = read_bundle_archive_bytes_blocking(&path, 6).expect("within limit");
        assert_eq!(ok, b"abcdef");
        let err = read_bundle_archive_bytes_blocking(&path, 5).expect_err("over limit");
        assert_eq!(err.code().as_str(), "connectors.too_large");
    }

    #[test]
    fn expected_bundle_directory_matches_mcpb_prefix() {
        let id = uuid::Uuid::new_v4();
        assert_eq!(
            expected_bundle_directory(id),
            format!("connector-mcpb/{id}")
        );
    }
}
