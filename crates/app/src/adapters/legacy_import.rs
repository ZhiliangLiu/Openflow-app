use crate::*;
use connectors::{
    FetchOptions, McpServerDraft, McpServerId, McpServerRecord, McpTransport, SearchOptions,
};
use serde_json::{Map, Value, json};
use std::collections::HashSet;
use std::path::Path;
use std::time::Duration;
use workspace::SettingsStore;

use super::connector_settings::servers_from;

const LEGACY_IMPORT_MARKER: &str = "legacy_import";
const MAX_SECRET_CHARS: usize = 4096;

struct LegacySettings {
    mcp_servers: Option<Value>,
    mcp_bundles: Option<Value>,
    tool_configs: Option<Value>,
}

impl LegacySettings {
    fn read(store: &SettingsStore) -> Self {
        Self {
            mcp_servers: store.get("mcpServers"),
            mcp_bundles: store.get("mcpBundles"),
            tool_configs: store.get("toolConfigs"),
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
        import_tool_configs(self, &legacy, &mut updated, &mut report)?;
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
            tool_configs: None,
        };
        let mut report = LegacyImportReport::default();
        report_bundles(&legacy, &mut report);
        assert_eq!(report.skipped.len(), 1);
        assert_eq!(report.skipped[0].name, "orphaned-bundle");
        assert_eq!(report.skipped[0].code, "legacy.bundle_unavailable");
    }
}
