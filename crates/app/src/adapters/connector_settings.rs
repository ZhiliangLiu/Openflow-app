use super::attachment_store::sha256_hex;
use crate::*;
use connectors::{
    A2aEndpoint, A2aTeamRecord, FetchOptions, McpBundleRecord, McpBundleState, McpServerDraft,
    McpServerRecord, McpTransport, SearchOptions,
};
use serde::Deserialize;
use serde_json::{Map, Value};
use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use workspace::SettingsStore;

pub(crate) const CONNECTORS_KEY: &str = "connectors";
const SETTINGS_VERSION: u64 = 1;
const MAX_MCP_SERVERS: usize = 128;
const MAX_MCP_BUNDLES: usize = 128;
const MAX_REMOTE_TEAMS: usize = 128;
const MAX_SECRET_CHARS: usize = 4096;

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

fn unavailable_operation() -> AppError {
    app_error("app.connector_operation_unavailable")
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
        let started = Instant::now();
        let file_revision = store.revision();
        let current = read_connectors(store)?;
        if connectors_revision(&current)? != expected {
            logging::warn!(code = "app.conflict", "connector settings conflict");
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
            "connector settings applied"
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
            let had_previous = previous
                .pointer(&format!("/web_search/{field}"))
                .and_then(Value::as_str)
                .is_some_and(|text| !text.trim().is_empty());
            let current_value = updated
                .get_mut("web_search")
                .and_then(Value::as_object_mut)
                .and_then(|search| search.get_mut(field));
            match current_value {
                Some(slot @ Value::String(_)) => {
                    let raw = slot.as_str().unwrap_or_default().to_owned();
                    if raw.trim().is_empty() {
                        if had_previous {
                            operations.push(ConnectorCredentialOp::Delete(key));
                        }
                    } else if CredentialKey::parse_reference(&raw).is_none() {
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
                        if CredentialKey::parse_reference(&raw).is_none() {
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
                                    if CredentialKey::parse_reference(raw).is_none() {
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
                                    if CredentialKey::parse_reference(raw).is_none() {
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
        match operation {
            ConnectorOperation::ImportLegacySettings => {
                let handle = self.clone();
                Ok(TaskHandle {
                    id: TaskId::new(),
                    cancel: None,
                    result: Some(Box::pin(async move {
                        handle
                            .import_legacy_connector_settings()
                            .await
                            .map(ConnectorOperationResult::LegacyImport)
                    })),
                })
            }
            ConnectorOperation::BundleInspect { .. }
            | ConnectorOperation::McpTest { .. }
            | ConnectorOperation::BundleInstall { .. }
            | ConnectorOperation::BundleRemove { .. }
            | ConnectorOperation::RuntimeProbe { .. }
            | ConnectorOperation::A2aCard { .. } => Err(unavailable_operation()),
        }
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

fn validate_secret(value: &Option<String>) -> Result<(), AppError> {
    let Some(value) = value else {
        return Ok(());
    };
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.encode_utf16().count() > MAX_SECRET_CHARS {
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

pub(crate) fn requires_non_loopback_approval(transport: &McpTransport) -> bool {
    match transport {
        McpTransport::Stdio { .. } => false,
        McpTransport::StreamableHttp { url, .. } => match url_host(url) {
            Some(host) => !is_loopback_host(host),
            None => true,
        },
        _ => true,
    }
}

fn url_host(url: &str) -> Option<&str> {
    let (_, rest) = url.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let authority = authority.rsplit('@').next()?;
    match authority.strip_prefix('[') {
        Some(stripped) => stripped.split_once(']').map(|(host, _)| host),
        None => authority.split(':').next(),
    }
}

fn is_loopback_host(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|address| address.is_loopback())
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
