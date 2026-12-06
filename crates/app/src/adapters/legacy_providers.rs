#![allow(dead_code, reason = "host ports are wired by the app assembly")]

use serde_json::{Map, Value};
use types::{AppError, ErrorCode};
use workspace::{EntryType, Workspace, WorkspacePath, WorkspaceRoot};

use crate::adapters::attachment_store::sha256_hex;

const PROVIDERS_ROOT: &str = "providers";
const RESERVED_NAMES: [&str; 25] = [
    "con", "prn", "aux", "nul", "clock$", "conin$", "conout$", "com1", "com2", "com3", "com4",
    "com5", "com6", "com7", "com8", "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7",
    "lpt8", "lpt9",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LegacyProviderEntry {
    pub file_name: String,
    pub provider_id: String,
    pub sha256: String,
    pub config_keys: Vec<String>,
    pub size: u64,
}

pub(crate) async fn scan_providers(
    root: &WorkspaceRoot,
    configs: &Map<String, Value>,
) -> Result<Vec<LegacyProviderEntry>, AppError> {
    let workspace = Workspace::new(root.clone());
    let providers = WorkspacePath::parse(PROVIDERS_ROOT)
        .map_err(|_| legacy_error("app.legacy_provider_invalid"))?;
    let entries = match workspace.list(&providers).await {
        Ok(entries) => entries,
        Err(workspace::WorkspaceError::NotFound) => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    let mut result = Vec::new();
    for entry in entries {
        if entry.entry_type() != EntryType::File {
            continue;
        }
        let file_name = entry
            .path()
            .as_str()
            .rsplit('/')
            .next()
            .unwrap_or_default()
            .to_owned();
        let Some(provider_id) = provider_id(&file_name) else {
            continue;
        };
        let content = workspace
            .read(entry.path(), &types::CancellationToken::new())
            .await?;
        let (bytes, _) = content.into_parts();
        let config_keys = configs
            .get(&provider_id)
            .and_then(Value::as_object)
            .map(|config| config.keys().cloned().collect())
            .unwrap_or_default();
        result.push(LegacyProviderEntry {
            file_name,
            provider_id,
            sha256: sha256_hex(&bytes),
            config_keys,
            size: bytes.len() as u64,
        });
    }
    result.sort_by(|left, right| left.file_name.cmp(&right.file_name));
    Ok(result)
}

pub(crate) async fn delete_provider(
    root: &WorkspaceRoot,
    entry: &LegacyProviderEntry,
    confirmation: &str,
) -> Result<(), AppError> {
    if confirmation != entry.file_name || provider_id(&entry.file_name).is_none() {
        return Err(legacy_error("app.legacy_provider_confirmation_required"));
    }
    let path = WorkspacePath::parse(&format!("{PROVIDERS_ROOT}/{}", entry.file_name))
        .map_err(|_| legacy_error("app.legacy_provider_invalid"))?;
    let workspace = Workspace::new(root.clone());
    let target = workspace.prepare_deletion(&path, false).await?;
    workspace.remove(target.confirmed_by_user()).await?;
    Ok(())
}

fn provider_id(file_name: &str) -> Option<String> {
    let stem = file_name.strip_suffix(".ts")?;
    if stem.is_empty() || stem.len() > 96 {
        return None;
    }
    let mut characters = stem.chars();
    if !characters
        .next()
        .is_some_and(|character| character.is_ascii_lowercase())
        || !characters.all(|character| character.is_ascii_alphanumeric())
    {
        return None;
    }
    if RESERVED_NAMES
        .iter()
        .any(|reserved| stem.eq_ignore_ascii_case(reserved))
    {
        return None;
    }
    Some(stem.to_owned())
}

fn legacy_error(code: &'static str) -> AppError {
    AppError::new(ErrorCode::from_static(code))
}
