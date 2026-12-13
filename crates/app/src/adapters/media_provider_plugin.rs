use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use logging::Secret;
use providers::{MediaProviderConfig, MediaProviderPlugin, ProviderRegistry};
use serde_json::{Map, Value};
use types::{AppError, CancellationToken, ErrorCode};
use uuid::Uuid;
use workspace::{Workspace, WorkspaceError, WorkspacePath, WorkspaceRoot, WriteMode, WriteOptions};

use crate::adapters::attachment_store::{sha256, sha256_hex};

const CONNECTION_KEY_DIRECTORY: &str = "media-connections";
const CONNECTION_KEY_PATH: &str = "media-connections/connection.key";
const LEGACY_CONNECTION_KEY_PATH: &str = "mediaTasks/v2/connection.key";
const PROVIDER_TEMPLATES_DIR: &str = "providerTemplates";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ResolvedProviderIdentity {
    pub(crate) provider_id: String,
    pub(crate) adapter_identity: String,
    pub(crate) connection_revision: String,
}

pub(crate) struct AssembledMediaProviders {
    pub(crate) registry: ProviderRegistry,
    pub(crate) identities: HashMap<String, ResolvedProviderIdentity>,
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

pub(crate) async fn assemble_media_registry(
    data_root: &WorkspaceRoot,
    settings: Option<&Map<String, Value>>,
    key: &[u8; 32],
    plugins: &[Arc<dyn MediaProviderPlugin>],
) -> Result<AssembledMediaProviders, AppError> {
    let configured = settings.map(extract_provider_configs).unwrap_or_default();
    let data_workspace = Workspace::new(data_root.clone());
    let mut registry = ProviderRegistry::new();
    let mut identities = HashMap::new();

    for plugin in plugins {
        let descriptor = plugin.descriptor();
        let provider_id = descriptor.id;
        let config_map = configured.get(&provider_id).cloned().unwrap_or_default();
        let secret = extract_secret(&config_map);
        let connection_revision = compute_connection_revision(
            key,
            &provider_id,
            "plugin",
            &config_map,
            &secret,
            Some(plugin.adapter_identity()),
        );
        let media_config =
            MediaProviderConfig::new(provider_id.clone(), connection_revision.clone())
                .with_settings(config_map);
        match registry.register_plugin(media_config, Arc::clone(plugin)) {
            Ok(()) => {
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
                    error.code = error.code(),
                    "app.media_plugin_registration_skipped"
                );
            }
        }
    }

    for (provider_id, config_map) in configured {
        if identities.contains_key(&provider_id) {
            continue;
        }
        let secret = extract_secret(&config_map);
        if let Some(template_bytes) =
            load_template_bytes(&data_workspace, &provider_id, &config_map).await
        {
            let template_digest = sha256_hex(&template_bytes);
            let adapter_identity = format!("template-{template_digest}");
            let connection_revision = compute_connection_revision(
                key,
                &provider_id,
                "template",
                &config_map,
                &secret,
                Some(&template_digest),
            );
            let media_config =
                MediaProviderConfig::new(provider_id.clone(), connection_revision.clone())
                    .with_settings(config_map);
            match registry.register_template(media_config, &template_bytes, Secret::new(secret)) {
                Ok(()) => {
                    identities.insert(
                        provider_id.clone(),
                        ResolvedProviderIdentity {
                            provider_id,
                            adapter_identity,
                            connection_revision,
                        },
                    );
                }
                Err(error) => {
                    logging::warn!(
                        provider_id = %provider_id,
                        error.code = error.code(),
                        "app.media_template_provider_registration_skipped"
                    );
                }
            }
            continue;
        }

        let connection_revision =
            compute_connection_revision(key, &provider_id, "builtin", &config_map, &secret, None);
        let media_config =
            MediaProviderConfig::new(provider_id.clone(), connection_revision.clone())
                .with_settings(config_map);
        match registry.register_builtin(media_config, Secret::new(secret)) {
            Ok(()) => {
                identities.insert(
                    provider_id.clone(),
                    ResolvedProviderIdentity {
                        adapter_identity: builtin_adapter_identity(&provider_id),
                        provider_id,
                        connection_revision,
                    },
                );
            }
            Err(error) => {
                logging::debug!(
                    provider_id = %provider_id,
                    error.code = error.code(),
                    "app.media_builtin_provider_registration_skipped"
                );
            }
        }
    }

    Ok(AssembledMediaProviders {
        registry,
        identities,
    })
}

fn builtin_adapter_identity(provider_id: &str) -> String {
    match provider_id {
        "volcengine" => "volcengine-1".to_owned(),
        other => format!("builtin-{other}"),
    }
}

fn extract_secret(config: &Map<String, Value>) -> String {
    first_string(config, &["apiKey", "api_key", "secret", "token"])
        .unwrap_or("")
        .to_owned()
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

fn extract_provider_configs(settings: &Map<String, Value>) -> BTreeMap<String, Map<String, Value>> {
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

#[cfg(test)]
mod tests {
    use super::{
        CONNECTION_KEY_PATH, LEGACY_CONNECTION_KEY_PATH, hmac_sha256_hex,
        load_or_create_connection_key, load_template_bytes,
    };
    use serde_json::Map;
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

        let canonical = workspace
            .read(
                &WorkspacePath::parse(CONNECTION_KEY_PATH).expect("canonical path"),
                &CancellationToken::new(),
            )
            .await
            .expect("canonical key");
        let (bytes, _) = canonical.into_parts();
        assert_eq!(bytes, first.to_vec());
    }
}
