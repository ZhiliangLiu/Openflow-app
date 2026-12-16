use crate::*;
use connectors::{
    A2aCardSummary, A2aClient, A2aEndpoint, A2aTeamRecord, FetchOptions, McpServerDraft,
    McpServerId, McpServerRecord, McpTransport, RequestContext, SearchOptions,
};
use serde_json::{Map, Value, json};
use std::collections::HashSet;
use std::path::Path;
use std::time::{Duration, Instant};
use types::CancellationToken;
use workspace::SettingsStore;

use super::connector_settings::servers_from;

const LEGACY_IMPORT_MARKER: &str = "legacy_import";
const TEAM_CARD_DEADLINE: Duration = Duration::from_secs(5);
const MAX_SECRET_CHARS: usize = 4096;

struct LegacySettings {
    mcp_servers: Option<Value>,
    mcp_bundles: Option<Value>,
    remote_connections: Option<Value>,
    tool_configs: Option<Value>,
    inbound_a2a: bool,
}

impl LegacySettings {
    fn read(store: &SettingsStore) -> Self {
        Self {
            mcp_servers: store.get("mcpServers"),
            mcp_bundles: store.get("mcpBundles"),
            remote_connections: store.get("remoteConnections"),
            tool_configs: store.get("toolConfigs"),
            inbound_a2a: store.get("a2a").is_some(),
        }
    }
}

impl AppHandle {
    pub async fn import_legacy_connector_settings(&self) -> Result<LegacyImportReport, AppError> {
        let handle = self.clone();
        self.on_runtime(async move { handle.import_legacy_connector_settings_inner().await })
            .await
    }

    async fn import_legacy_connector_settings_inner(&self) -> Result<LegacyImportReport, AppError> {
        let store = self.0.settings.as_ref().ok_or_else(settings_unavailable)?;
        let (current, revision) = self.connector_settings_value()?;
        let legacy = LegacySettings::read(store);
        let mut updated = current.clone();
        let mut report = LegacyImportReport::default();
        import_mcp_servers(&legacy, &mut updated, &mut report)?;
        import_remote_teams(&legacy, &mut updated, &mut report).await?;
        import_tool_configs(self, &legacy, &mut updated, &mut report)?;
        if legacy.inbound_a2a {
            skip(&mut report, "a2a", "legacy.inbound_not_imported");
        }
        let marked = updated.get(LEGACY_IMPORT_MARKER).is_some();
        let changed = updated != current;
        if changed || !report.imported().is_empty() || !marked {
            mark_completed(&mut updated)?;
            self.apply_connector_settings_inner(revision, ConnectorSettingsChange::new(updated))
                .await?;
        }
        logging::info!(
            imported = report.imported().len(),
            skipped = report.skipped().len(),
            "app.legacy_connector_settings_imported"
        );
        Ok(report)
    }
}

fn settings_unavailable() -> AppError {
    app_error("app.settings_unavailable")
}

fn invalid_settings() -> AppError {
    app_error("app.connectors_invalid_settings")
}

fn skip(report: &mut LegacyImportReport, name: impl Into<String>, code: &str) {
    report.skipped.push(LegacyImportSkip {
        name: name.into(),
        code: code.to_owned(),
    });
}

fn mark_completed(value: &mut Value) -> Result<(), AppError> {
    let Some(root) = value.as_object_mut() else {
        return Err(invalid_settings());
    };
    root.insert(
        LEGACY_IMPORT_MARKER.to_owned(),
        json!({"completed_at_ms": now_ms()}),
    );
    Ok(())
}

fn import_mcp_servers(
    legacy: &LegacySettings,
    updated: &mut Value,
    report: &mut LegacyImportReport,
) -> Result<(), AppError> {
    let Some(servers) = &legacy.mcp_servers else {
        report_bundles(legacy, report);
        return Ok(());
    };
    let source = match servers {
        Value::Array(items) => Value::Array(items.clone()),
        Value::Object(map) => json!({"mcpServers": map}),
        _ => {
            skip(report, "mcpServers", "legacy.invalid_config");
            report_bundles(legacy, report);
            return Ok(());
        }
    };
    let Ok(bytes) = serde_json::to_vec(&source) else {
        skip(report, "mcpServers", "legacy.invalid_config");
        report_bundles(legacy, report);
        return Ok(());
    };
    let outcome = match McpServerDraft::parse_import(&bytes) {
        Ok(outcome) => outcome,
        Err(_) => {
            skip(report, "mcpServers", "legacy.invalid_config");
            report_bundles(legacy, report);
            return Ok(());
        }
    };
    for skipped in outcome.skipped() {
        let name = skipped
            .name()
            .map(str::to_owned)
            .unwrap_or_else(|| format!("mcpServers[{}]", skipped.index()));
        skip(report, name, "legacy.unsupported_transport");
    }
    let mut records = servers_from(updated)?;
    for draft in outcome.drafts() {
        let duplicate = records.iter().any(|record| {
            record.name() == draft.name()
                && same_transport_endpoint(record.transport(), draft.transport())
        });
        if duplicate {
            skip(report, draft.name().to_owned(), "legacy.duplicate");
            continue;
        }
        records.push(McpServerRecord::new(
            McpServerId::new(),
            draft.clone().with_enabled(false),
            None,
        ));
        report.imported.push(draft.name().to_owned());
    }
    write_servers(updated, &records)?;
    report_bundles(legacy, report);
    Ok(())
}

fn same_transport_endpoint(left: &McpTransport, right: &McpTransport) -> bool {
    match (left, right) {
        (
            McpTransport::Stdio {
                command: left_command,
                args: left_args,
                cwd: left_cwd,
                ..
            },
            McpTransport::Stdio {
                command: right_command,
                args: right_args,
                cwd: right_cwd,
                ..
            },
        ) => left_command == right_command && left_args == right_args && left_cwd == right_cwd,
        (
            McpTransport::StreamableHttp { url: left_url, .. },
            McpTransport::StreamableHttp { url: right_url, .. },
        ) => left_url == right_url,
        _ => false,
    }
}

fn report_bundles(legacy: &LegacySettings, report: &mut LegacyImportReport) {
    let Some(bundles) = &legacy.mcp_bundles else {
        return;
    };
    let Value::Object(bundles) = bundles else {
        skip(report, "mcpBundles", "legacy.invalid_config");
        return;
    };
    let known: HashSet<&str> = match &legacy.mcp_servers {
        Some(Value::Array(servers)) => servers
            .iter()
            .filter_map(|server| server.get("id").and_then(Value::as_str))
            .collect(),
        Some(Value::Object(servers)) => servers.keys().map(String::as_str).collect(),
        _ => HashSet::new(),
    };
    for server in bundles.keys() {
        if !known.contains(server.as_str()) {
            skip(report, server.clone(), "legacy.bundle_unavailable");
        }
    }
}

fn write_servers(value: &mut Value, records: &[McpServerRecord]) -> Result<(), AppError> {
    let serialized = records
        .iter()
        .map(serde_json::to_value)
        .collect::<Result<Vec<_>, _>>()
        .map_err(serialization_error)?;
    let mcp = object_mut(value, &["mcp"])?;
    mcp.insert("servers".to_owned(), Value::Array(serialized));
    Ok(())
}

async fn import_remote_teams(
    legacy: &LegacySettings,
    updated: &mut Value,
    report: &mut LegacyImportReport,
) -> Result<(), AppError> {
    let Some(value) = &legacy.remote_connections else {
        return Ok(());
    };
    let Some(connections) = value.as_object() else {
        skip(report, "remoteConnections", "legacy.invalid_config");
        return Ok(());
    };
    let client = A2aClient::new().ok();
    for (key, entry) in connections {
        let Some(object) = entry.as_object() else {
            skip(report, key.clone(), "legacy.invalid_config");
            continue;
        };
        let name = object
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or(key)
            .trim();
        if !valid_team_name(name) {
            skip(report, key.clone(), "legacy.invalid_name");
            continue;
        }
        let Some(card_url) = object.get("cardUrl").and_then(Value::as_str) else {
            skip(report, name.to_owned(), "legacy.invalid_config");
            continue;
        };
        if let Some(existing) = remote_teams(updated)?.get(name) {
            let code = match existing.get("card_url").and_then(Value::as_str) {
                Some(url) if url == card_url => "legacy.duplicate",
                _ => "legacy.conflict",
            };
            skip(report, name.to_owned(), code);
            continue;
        }
        let collides = remote_teams(updated)?
            .keys()
            .any(|existing| existing != name && existing.eq_ignore_ascii_case(name));
        if collides {
            skip(report, name.to_owned(), "legacy.conflict");
            continue;
        }
        let token = match object.get("token") {
            None | Some(Value::Null) => None,
            Some(Value::String(text)) if text.is_empty() => None,
            Some(Value::String(text)) => Some(text.as_str()),
            Some(_) => {
                skip(report, name.to_owned(), "legacy.invalid_config");
                continue;
            }
        };
        let enabled = match object.get("enabled") {
            None => true,
            Some(Value::Bool(enabled)) => *enabled,
            Some(_) => {
                skip(report, name.to_owned(), "legacy.invalid_config");
                continue;
            }
        };
        let endpoint = match A2aEndpoint::new(card_url) {
            Ok(endpoint) => endpoint,
            Err(_) => {
                skip(report, name.to_owned(), "legacy.invalid_config");
                continue;
            }
        };
        let endpoint = match token {
            Some(token) => match endpoint.with_token(token) {
                Ok(endpoint) => endpoint,
                Err(_) => {
                    skip(report, name.to_owned(), "legacy.invalid_config");
                    continue;
                }
            },
            None => endpoint,
        };
        let fallback = legacy_card(object.get("card"), name);
        let fetched = fetch_team_card(client.as_ref(), &endpoint).await;
        let (card, enabled, skipped_code) = match fetched {
            Some(card) => (card, enabled, None),
            None => (fallback, false, Some("legacy.card_unavailable")),
        };
        let record = A2aTeamRecord::new(card_url, card, now_ms());
        let record = match token {
            Some(token) => record.with_token(token),
            None => record,
        }
        .with_enabled(enabled);
        let serialized = serde_json::to_value(&record).map_err(serialization_error)?;
        remote_teams(updated)?.insert(name.to_owned(), serialized);
        match skipped_code {
            Some(code) => skip(report, name.to_owned(), code),
            None => report.imported.push(name.to_owned()),
        }
    }
    Ok(())
}

async fn fetch_team_card(
    client: Option<&A2aClient>,
    endpoint: &A2aEndpoint,
) -> Option<A2aCardSummary> {
    let client = client?;
    let request = RequestContext::new(
        Instant::now() + TEAM_CARD_DEADLINE,
        CancellationToken::new(),
    );
    client
        .connect(endpoint, request)
        .await
        .ok()
        .map(|connection| connection.card().clone())
}

fn legacy_card(value: Option<&Value>, fallback_name: &str) -> A2aCardSummary {
    let object = value.and_then(Value::as_object);
    let name = object
        .and_then(|card| card.get("name"))
        .and_then(Value::as_str)
        .unwrap_or(fallback_name);
    let description = object
        .and_then(|card| card.get("description"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let version = object
        .and_then(|card| card.get("version"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    A2aCardSummary::new(name, description, version)
}

fn import_tool_configs(
    handle: &AppHandle,
    legacy: &LegacySettings,
    updated: &mut Value,
    report: &mut LegacyImportReport,
) -> Result<(), AppError> {
    let Some(value) = &legacy.tool_configs else {
        return Ok(());
    };
    let Some(configs) = value.as_object() else {
        skip(report, "toolConfigs", "legacy.invalid_config");
        return Ok(());
    };
    if let Some(search) = configs.get("webSearch") {
        import_web_search(handle, search, updated, report)?;
    }
    if let Some(fetch) = configs.get("webFetch") {
        import_web_fetch(fetch, updated, report)?;
    }
    if let Some(browser) = configs.get("browser") {
        import_browser(browser, updated, report)?;
    }
    Ok(())
}

fn import_web_search(
    handle: &AppHandle,
    source: &Value,
    updated: &mut Value,
    report: &mut LegacyImportReport,
) -> Result<(), AppError> {
    let Some(object) = source.as_object() else {
        skip(report, "webSearch", "legacy.invalid_config");
        return Ok(());
    };
    let provider = match object.get("provider") {
        None => "duckduckgo",
        Some(Value::String(provider))
            if matches!(provider.as_str(), "duckduckgo" | "deepseek" | "tavily") =>
        {
            provider.as_str()
        }
        Some(_) => {
            skip(report, "webSearch", "legacy.invalid_config");
            return Ok(());
        }
    };
    let Some(max_results) =
        legacy_u64(object.get("maxResults"), 8).and_then(|value| u8::try_from(value).ok())
    else {
        skip(report, "webSearch", "legacy.invalid_config");
        return Ok(());
    };
    let Some(timeout_ms) = legacy_u64(object.get("timeoutMs"), 30_000) else {
        skip(report, "webSearch", "legacy.invalid_config");
        return Ok(());
    };
    let valid = SearchOptions::default()
        .with_max_results(max_results)
        .and_then(|options| options.with_timeout(Duration::from_millis(timeout_ms)));
    if valid.is_err() {
        skip(report, "webSearch", "legacy.invalid_config");
        return Ok(());
    }
    let deepseek = match legacy_secret(object.get("apiKey")) {
        Ok(secret) => secret,
        Err(()) => {
            skip(report, "webSearch", "legacy.invalid_config");
            return Ok(());
        }
    };
    let tavily = match legacy_secret(object.get("tavilyApiKey")) {
        Ok(secret) => secret,
        Err(()) => {
            skip(report, "webSearch", "legacy.invalid_config");
            return Ok(());
        }
    };
    let section = object_mut(updated, &["web_search"])?;
    let mut changed = assign(section, "provider", Value::String(provider.to_owned()));
    changed |= assign(section, "max_results", Value::from(max_results));
    changed |= assign(section, "timeout_ms", Value::from(timeout_ms));
    if let Some(secret) = deepseek
        && !has_stored_credential(handle, section.get("deepseek_api_key"))?
    {
        section.insert("deepseek_api_key".to_owned(), Value::String(secret));
        changed = true;
    }
    if let Some(secret) = tavily
        && !has_stored_credential(handle, section.get("tavily_api_key"))?
    {
        section.insert("tavily_api_key".to_owned(), Value::String(secret));
        changed = true;
    }
    if changed {
        report.imported.push("web_search".to_owned());
    } else {
        skip(report, "web_search", "legacy.duplicate");
    }
    Ok(())
}

fn has_stored_credential(handle: &AppHandle, value: Option<&Value>) -> Result<bool, AppError> {
    let Some(reference) = value.and_then(Value::as_str) else {
        return Ok(false);
    };
    let Some(key) = CredentialKey::parse_reference(reference) else {
        return Ok(false);
    };
    Ok(handle.credential(&key)?.is_some())
}

fn import_web_fetch(
    source: &Value,
    updated: &mut Value,
    report: &mut LegacyImportReport,
) -> Result<(), AppError> {
    let Some(object) = source.as_object() else {
        skip(report, "webFetch", "legacy.invalid_config");
        return Ok(());
    };
    let Some(timeout_ms) = legacy_u64(object.get("timeoutMs"), 20_000) else {
        skip(report, "webFetch", "legacy.invalid_config");
        return Ok(());
    };
    let Some(max_chars) =
        legacy_u64(object.get("maxChars"), 40_000).and_then(|value| usize::try_from(value).ok())
    else {
        skip(report, "webFetch", "legacy.invalid_config");
        return Ok(());
    };
    let valid = FetchOptions::default()
        .with_max_chars(max_chars)
        .and_then(|options| options.with_timeout(Duration::from_millis(timeout_ms)));
    if valid.is_err() {
        skip(report, "webFetch", "legacy.invalid_config");
        return Ok(());
    }
    let section = object_mut(updated, &["web_fetch"])?;
    let mut changed = assign(section, "max_chars", Value::from(max_chars));
    changed |= assign(section, "timeout_ms", Value::from(timeout_ms));
    changed |= assign(section, "network", Value::String("direct".to_owned()));
    if changed {
        report.imported.push("web_fetch".to_owned());
    } else {
        skip(report, "web_fetch", "legacy.duplicate");
    }
    Ok(())
}

fn import_browser(
    source: &Value,
    updated: &mut Value,
    report: &mut LegacyImportReport,
) -> Result<(), AppError> {
    let Some(object) = source.as_object() else {
        skip(report, "browser", "legacy.invalid_config");
        return Ok(());
    };
    let path = match object.get("executablePath") {
        None | Some(Value::Null) => return Ok(()),
        Some(Value::String(path)) if path.trim().is_empty() => return Ok(()),
        Some(Value::String(path)) => path,
        Some(_) => {
            skip(report, "browser", "legacy.invalid_config");
            return Ok(());
        }
    };
    if !Path::new(path).is_absolute() {
        skip(report, "browser", "legacy.invalid_path");
        return Ok(());
    }
    let section = object_mut(updated, &["browser"])?;
    if assign(section, "executable_path", Value::String(path.to_owned())) {
        report.imported.push("browser".to_owned());
    } else {
        skip(report, "browser", "legacy.duplicate");
    }
    Ok(())
}

fn legacy_u64(value: Option<&Value>, default: u64) -> Option<u64> {
    match value {
        None => Some(default),
        Some(Value::Number(number)) => number.as_u64(),
        Some(_) => None,
    }
}

fn legacy_secret(value: Option<&Value>) -> Result<Option<String>, ()> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) if text.trim().is_empty() => Ok(None),
        Some(Value::String(text)) if text.encode_utf16().count() <= MAX_SECRET_CHARS => {
            Ok(Some(text.clone()))
        }
        Some(_) => Err(()),
    }
}

fn assign(section: &mut Map<String, Value>, key: &str, value: Value) -> bool {
    if section.get(key) == Some(&value) {
        return false;
    }
    section.insert(key.to_owned(), value);
    true
}

fn object_mut<'a>(
    value: &'a mut Value,
    path: &[&str],
) -> Result<&'a mut Map<String, Value>, AppError> {
    let mut current = value;
    for key in path {
        let Some(object) = current.as_object_mut() else {
            return Err(invalid_settings());
        };
        current = object
            .entry((*key).to_owned())
            .or_insert_with(|| Value::Object(Map::new()));
    }
    current.as_object_mut().ok_or_else(invalid_settings)
}

fn remote_teams(value: &mut Value) -> Result<&mut Map<String, Value>, AppError> {
    object_mut(value, &["a2a", "remote_teams"])
}

fn valid_team_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    bytes.first().is_some_and(u8::is_ascii_lowercase)
        && bytes.len() <= 96
        && bytes
            .get(1..)
            .is_some_and(|rest| rest.iter().all(u8::is_ascii_alphanumeric))
}

fn serialization_error(error: serde_json::Error) -> AppError {
    AppError::builder(invalid_settings().code().clone())
        .source(error)
        .build()
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|duration| i64::try_from(duration.as_millis()).ok())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_bundles_handles_object_format_mcp_servers() {
        let legacy = LegacySettings {
            mcp_servers: Some(json!({
                "known-server": { "command": "node" }
            })),
            mcp_bundles: Some(json!({
                "known-server": {},
                "orphaned-bundle": {}
            })),
            remote_connections: None,
            inbound_a2a: false,
            tool_configs: None,
        };
        let mut report = LegacyImportReport::default();
        report_bundles(&legacy, &mut report);
        assert_eq!(report.skipped.len(), 1);
        assert_eq!(report.skipped[0].name, "orphaned-bundle");
        assert_eq!(report.skipped[0].code, "legacy.bundle_unavailable");
    }
}
