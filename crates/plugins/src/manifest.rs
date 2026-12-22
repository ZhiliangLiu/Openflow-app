use std::collections::{BTreeMap, BTreeSet};

use semver::Version;
use serde::Deserialize;
use serde::de::{self, Deserializer, MapAccess, Visitor};
use serde_json::Value as JsonValue;
use url::{Host, Url};

use crate::contracts::{
    AssistantAfterAssistantContribution, AssistantBeforeTurnContribution,
    AssistantCommandContribution, AssistantContributions, AssistantFailurePolicy,
    AssistantRequestContribution, AssistantSectionsContribution, AssistantStreamContribution,
    AssistantSurfaceContribution, AssistantSurfaceSlot, AssistantToolAccess,
    AssistantToolContribution, AssistantToolResultsContribution, ConfigField, ConfigFieldType,
    ConfigValue, Contributions, Localization, MediaProviderContribution, NodeActionContribution,
    PermissionSet, PluginError, PluginErrorCode, PluginId, PluginManifest, PluginMediaType,
    PluginWorld, RunScope,
};
use crate::package::PackagePath;

pub const MANIFEST_SCHEMA_VERSION: u32 = 1;
pub const MAX_MANIFEST_BYTES: u64 = 64 * 1024;
pub const MAX_CONFIG_OBJECT_BYTES: usize = 64 * 1024;
pub const MAX_CONFIG_STRING_BYTES: usize = 4096;
pub const MAX_LOCALE_BYTES: usize = 256 * 1024;
pub const MAX_LOCALE_KEY_CHARS: usize = 128;
pub const MAX_LOCALE_VALUE_CHARS: usize = 4096;

const MAX_NAME_CHARS: usize = 128;
const MAX_CONTRIBUTION_ID_BYTES: usize = 96;
const MAX_LABEL_KEY_BYTES: usize = 128;
const MAX_CONFIG_KEY_BYTES: usize = 64;
const MAX_LOCALE_NAME_BYTES: usize = 64;

pub fn parse_manifest(toml: &str) -> Result<PluginManifest, PluginError> {
    if toml.len() as u64 > MAX_MANIFEST_BYTES {
        return Err(invalid_package());
    }
    let document: ManifestDocument = toml::from_str(toml).map_err(|_| invalid_package())?;
    if document.schema_version != MANIFEST_SCHEMA_VERSION {
        return Err(invalid_package());
    }
    let id = PluginId::parse(&document.id)?;
    validate_name(&document.name)?;
    let version = Version::parse(&document.version).map_err(|_| invalid_package())?;
    let wit_version = Version::parse(&document.wit_version).map_err(|_| incompatible_version())?;
    let world = PluginWorld::parse(&document.world)?;
    let assistant_version = world == PluginWorld::Interactive
        && (wit_version == Version::new(1, 4, 0) || wit_version == Version::new(1, 5, 0));
    let assistant_v15 =
        world == PluginWorld::Interactive && wit_version == Version::new(1, 5, 0);
    let raw_assistant_permissions = document.permissions.assistant_prompt
        || document.permissions.assistant_prompt_replace
        || document.permissions.assistant_input
        || document.permissions.assistant_observe
        || document.permissions.assistant_tools
        || document.permissions.assistant_commands;
    let raw_assistant_v15_permissions = document.permissions.assistant_step
        || document.permissions.assistant_request_view
        || document.permissions.assistant_history
        || document.permissions.assistant_stream
        || document.permissions.assistant_retry
        || document.permissions.assistant_model_params
        || document.permissions.assistant_tool_results
        || document.permissions.assistant_policy
        || document.permissions.assistant_surface
        || document.permissions.workspace_read;
    if (raw_assistant_permissions
        || raw_assistant_v15_permissions
        || document.contributions.assistant.is_some())
        && !assistant_version
    {
        return Err(invalid_package());
    }
    if raw_assistant_v15_permissions && !assistant_v15 {
        return Err(invalid_package());
    }
    if !supports_wit_version(world, &wit_version) {
        return Err(incompatible_version());
    }
    let permissions = document.permissions.build()?;
    if (has_assistant_permissions(&permissions) || has_assistant_v15_permissions(&permissions))
        && !assistant_version
    {
        return Err(invalid_package());
    }
    if has_assistant_v15_permissions(&permissions) && !assistant_v15 {
        return Err(invalid_package());
    }
    if document.contributions.assistant.is_some() && !assistant_version {
        return Err(invalid_package());
    }
    if permissions.loopback()
        && (world != PluginWorld::MediaProvider || wit_version < Version::new(1, 2, 0))
    {
        return Err(incompatible_version());
    }
    if (permissions.node_write() || permissions.storage())
        && (world != PluginWorld::Interactive || wit_version < Version::new(1, 3, 0))
    {
        return Err(incompatible_version());
    }
    let contributions = document.contributions.build(world, &permissions, assistant_v15)?;
    let config_fields = build_config_fields(document.config.fields)?;
    Ok(PluginManifest::builder(
        document.schema_version,
        id,
        document.name,
        version,
        world,
        wit_version,
    )
    .with_permissions(permissions)
    .with_contributions(contributions)
    .with_config_fields(config_fields)
    .build())
}

pub fn supports_wit_version(world: PluginWorld, version: &Version) -> bool {
    match world {
        PluginWorld::Interactive => {
            *version == Version::new(1, 0, 0)
                || *version == Version::new(1, 3, 0)
                || *version == Version::new(1, 4, 0)
                || *version == Version::new(1, 5, 0)
        }
        PluginWorld::Browser => *version == Version::new(1, 0, 0),
        PluginWorld::MediaProvider => {
            *version == Version::new(1, 0, 0)
                || *version == Version::new(1, 1, 0)
                || *version == Version::new(1, 2, 0)
        }
    }
}

pub fn require_newer_version(current: &str, incoming: &str) -> Result<(), PluginError> {
    let current = Version::parse(current).map_err(|_| invalid_package())?;
    let incoming = Version::parse(incoming).map_err(|_| invalid_package())?;
    if incoming.cmp_precedence(&current) == std::cmp::Ordering::Greater {
        Ok(())
    } else {
        Err(PluginError::new(PluginErrorCode::NotNewer))
    }
}

pub fn validate_config_json(manifest: &PluginManifest, json: &str) -> Result<String, PluginError> {
    let incoming = parse_json_object(json)?;
    let fields = manifest.config_fields();
    for key in incoming.keys() {
        if !fields.contains_key(key) {
            return Err(invalid_package());
        }
    }
    let mut output: BTreeMap<String, JsonValue> = BTreeMap::new();
    for (key, field) in fields {
        match incoming.get(key) {
            Some(value) => {
                output.insert(key.clone(), validate_config_value(field, value)?);
            }
            None => match field.default_value() {
                Some(default) => {
                    output.insert(key.clone(), config_value_to_json(default));
                }
                None if field.is_required() => return Err(invalid_package()),
                None => {}
            },
        }
    }
    serialize_config_object(output)
}

pub fn merge_config_json(
    manifest: &PluginManifest,
    stored: Option<&str>,
    incoming: &str,
) -> Result<String, PluginError> {
    let stored = match stored {
        Some(text) if !text.is_empty() => parse_json_object(text)?,
        Some(_) | None => BTreeMap::new(),
    };
    let incoming = parse_json_object(incoming)?;
    let fields = manifest.config_fields();
    for key in incoming.keys() {
        if !fields.contains_key(key) {
            return Err(invalid_package());
        }
    }
    let mut output: BTreeMap<String, JsonValue> = BTreeMap::new();
    for (key, value) in stored {
        if !fields.contains_key(&key) {
            output.insert(key, value);
        }
    }
    for (key, value) in &incoming {
        let field = fields.get(key).ok_or_else(invalid_package)?;
        output.insert(key.clone(), validate_config_value(field, value)?);
    }
    for (key, field) in fields {
        if incoming.contains_key(key) {
            continue;
        }
        match field.default_value() {
            Some(default) => {
                output.insert(key.clone(), config_value_to_json(default));
            }
            None if field.is_required() => return Err(invalid_package()),
            None => {}
        }
    }
    serialize_config_object(output)
}

pub fn validate_localization(
    manifest: &PluginManifest,
    localization: &Localization,
) -> Result<(), PluginError> {
    for action in manifest.contributions().node_actions() {
        if !localization.contains_key("en", action.label_key()) {
            return Err(invalid_package());
        }
    }
    for tool in manifest.contributions().assistant().tools() {
        if !localization.contains_key("en", tool.description_key()) {
            return Err(invalid_package());
        }
    }
    for command in manifest.contributions().assistant().commands() {
        if !localization.contains_key("en", command.label_key())
            || !localization.contains_key("en", command.description_key())
        {
            return Err(invalid_package());
        }
    }
    for surface in manifest.contributions().assistant().surfaces() {
        if !localization.contains_key("en", surface.title_key()) {
            return Err(invalid_package());
        }
    }
    Ok(())
}

pub fn parse_localization(
    locale: &str,
    bytes: &[u8],
) -> Result<BTreeMap<String, String>, PluginError> {
    validate_locale_name(locale)?;
    if bytes.len() > MAX_LOCALE_BYTES {
        return Err(invalid_package());
    }
    let text = std::str::from_utf8(bytes).map_err(|_| invalid_package())?;
    let entries = parse_json_string_object(text)?;
    for (key, value) in &entries {
        if key.chars().count() > MAX_LOCALE_KEY_CHARS {
            return Err(invalid_package());
        }
        if value.chars().count() > MAX_LOCALE_VALUE_CHARS {
            return Err(invalid_package());
        }
    }
    Ok(entries)
}

fn build_config_fields(
    fields: BTreeMap<String, ConfigFieldDocument>,
) -> Result<BTreeMap<String, ConfigField>, PluginError> {
    let mut config_fields = BTreeMap::new();
    for (key, document) in fields {
        if !valid_config_key(&key) {
            return Err(invalid_package());
        }
        let field_type = match document.field_type.as_str() {
            "string" => ConfigFieldType::String,
            "boolean" => ConfigFieldType::Boolean,
            "integer" => ConfigFieldType::Integer,
            _ => return Err(invalid_package()),
        };
        let mut field = ConfigField::new(field_type);
        if let Some(default) = document.default {
            field = field.with_default(config_value_from_toml(field_type, default)?);
        }
        if document.required {
            field = field.required(true);
        }
        field.validate_default()?;
        config_fields.insert(key, field);
    }
    Ok(config_fields)
}

fn config_value_from_toml(
    field_type: ConfigFieldType,
    value: toml::Value,
) -> Result<ConfigValue, PluginError> {
    match (field_type, value) {
        (ConfigFieldType::String, toml::Value::String(text))
            if text.len() <= MAX_CONFIG_STRING_BYTES =>
        {
            Ok(ConfigValue::String(text))
        }
        (ConfigFieldType::Boolean, toml::Value::Boolean(value)) => Ok(ConfigValue::Boolean(value)),
        (ConfigFieldType::Integer, toml::Value::Integer(value)) => Ok(ConfigValue::Integer(value)),
        (ConfigFieldType::String | ConfigFieldType::Boolean | ConfigFieldType::Integer, _) => {
            Err(invalid_package())
        }
    }
}

fn validate_config_value(field: &ConfigField, value: &JsonValue) -> Result<JsonValue, PluginError> {
    let typed = match (field.field_type(), value) {
        (ConfigFieldType::String, JsonValue::String(text)) => ConfigValue::String(text.clone()),
        (ConfigFieldType::Boolean, JsonValue::Bool(value)) => ConfigValue::Boolean(*value),
        (ConfigFieldType::Integer, JsonValue::Number(number)) => {
            ConfigValue::Integer(number.as_i64().ok_or_else(invalid_package)?)
        }
        (ConfigFieldType::String | ConfigFieldType::Boolean | ConfigFieldType::Integer, _) => {
            return Err(invalid_package());
        }
    };
    field.validate_value(&typed)?;
    Ok(config_value_to_json(&typed))
}

fn config_value_to_json(value: &ConfigValue) -> JsonValue {
    match value {
        ConfigValue::String(text) => JsonValue::String(text.clone()),
        ConfigValue::Boolean(value) => JsonValue::Bool(*value),
        ConfigValue::Integer(value) => JsonValue::Number((*value).into()),
    }
}

fn serialize_config_object(output: BTreeMap<String, JsonValue>) -> Result<String, PluginError> {
    let text = serde_json::to_string(&output).map_err(|_| invalid_package())?;
    if text.len() > MAX_CONFIG_OBJECT_BYTES {
        return Err(invalid_package());
    }
    Ok(text)
}

pub(crate) fn parse_json_object(text: &str) -> Result<BTreeMap<String, JsonValue>, PluginError> {
    let mut deserializer = serde_json::Deserializer::from_str(text);
    let object = Deserializer::deserialize_map(&mut deserializer, JsonObjectVisitor)
        .map_err(|_| invalid_package())?;
    deserializer.end().map_err(|_| invalid_package())?;
    Ok(object)
}

fn parse_json_string_object(text: &str) -> Result<BTreeMap<String, String>, PluginError> {
    let mut deserializer = serde_json::Deserializer::from_str(text);
    let object = Deserializer::deserialize_map(&mut deserializer, JsonStringObjectVisitor)
        .map_err(|_| invalid_package())?;
    deserializer.end().map_err(|_| invalid_package())?;
    Ok(object)
}

struct JsonObjectVisitor;

impl<'de> Visitor<'de> for JsonObjectVisitor {
    type Value = BTreeMap<String, JsonValue>;

    fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("a JSON object")
    }

    fn visit_map<A>(self, mut access: A) -> Result<Self::Value, A::Error>
    where
        A: MapAccess<'de>,
    {
        let mut object = BTreeMap::new();
        while let Some((key, value)) = access.next_entry::<String, JsonValue>()? {
            if object.insert(key, value).is_some() {
                return Err(de::Error::custom("duplicate key"));
            }
        }
        Ok(object)
    }
}

struct JsonStringObjectVisitor;

impl<'de> Visitor<'de> for JsonStringObjectVisitor {
    type Value = BTreeMap<String, String>;

    fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("a JSON object of strings")
    }

    fn visit_map<A>(self, mut access: A) -> Result<Self::Value, A::Error>
    where
        A: MapAccess<'de>,
    {
        let mut object = BTreeMap::new();
        while let Some((key, value)) = access.next_entry::<String, String>()? {
            if object.insert(key, value).is_some() {
                return Err(de::Error::custom("duplicate key"));
            }
        }
        Ok(object)
    }
}

fn validate_name(name: &str) -> Result<(), PluginError> {
    let count = name.chars().count();
    if !(1..=MAX_NAME_CHARS).contains(&count) || name.chars().any(char::is_control) {
        return Err(invalid_package());
    }
    Ok(())
}

fn validate_locale_name(locale: &str) -> Result<(), PluginError> {
    let bytes = locale.as_bytes();
    if bytes.is_empty() || bytes.len() > MAX_LOCALE_NAME_BYTES {
        return Err(invalid_package());
    }
    let Some(first) = bytes.first() else {
        return Err(invalid_package());
    };
    if !first.is_ascii_alphabetic() {
        return Err(invalid_package());
    }
    if !bytes
        .iter()
        .skip(1)
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(*byte, b'-' | b'_'))
    {
        return Err(invalid_package());
    }
    Ok(())
}

fn valid_contribution_id(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.is_empty() || bytes.len() > MAX_CONTRIBUTION_ID_BYTES {
        return false;
    }
    let Some(first) = bytes.first() else {
        return false;
    };
    let Some(last) = bytes.last() else {
        return false;
    };
    if !first.is_ascii_alphanumeric() || !last.is_ascii_alphanumeric() {
        return false;
    }
    bytes.iter().all(|byte| {
        byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(*byte, b'.' | b'-' | b'_')
    })
}

fn valid_label_key(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.is_empty() || bytes.len() > MAX_LABEL_KEY_BYTES {
        return false;
    }
    bytes
        .iter()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(*byte, b'.' | b'-' | b'_'))
}

fn valid_config_key(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.is_empty() || bytes.len() > MAX_CONFIG_KEY_BYTES {
        return false;
    }
    bytes
        .iter()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(*byte, b'.' | b'-' | b'_'))
}

fn canonical_origin(raw: &str) -> Result<String, PluginError> {
    let url = Url::parse(raw).map_err(|_| invalid_package())?;
    if url.scheme() != "https" {
        return Err(invalid_package());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(invalid_package());
    }
    if url.path() != "/" || url.query().is_some() || url.fragment().is_some() {
        return Err(invalid_package());
    }
    if url.port().is_some() {
        return Err(invalid_package());
    }
    let Some(host) = url.host() else {
        return Err(invalid_package());
    };
    let Host::Domain(domain) = host else {
        return Err(invalid_package());
    };
    let lower = domain.to_ascii_lowercase();
    if lower.is_empty()
        || lower == "localhost"
        || lower.ends_with(".localhost")
        || lower.ends_with(".local")
        || lower.ends_with('.')
        || lower.starts_with('.')
        || !lower.contains('.')
    {
        return Err(invalid_package());
    }
    if domain.parse::<std::net::IpAddr>().is_ok() {
        return Err(invalid_package());
    }
    Ok(url.origin().ascii_serialization())
}

fn build_origin_set(origins: Vec<String>) -> Result<BTreeSet<String>, PluginError> {
    let mut set = BTreeSet::new();
    for origin in origins {
        set.insert(canonical_origin(&origin)?);
    }
    Ok(set)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ManifestDocument {
    schema_version: u32,
    id: String,
    name: String,
    version: String,
    world: String,
    wit_version: String,
    #[serde(default)]
    permissions: PermissionsDocument,
    #[serde(default)]
    contributions: ContributionsDocument,
    #[serde(default)]
    config: ConfigDocument,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct PermissionsDocument {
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

impl PermissionsDocument {
    fn build(self) -> Result<PermissionSet, PluginError> {
        Ok(PermissionSet::default()
            .with_network_origins(build_origin_set(self.network_origins)?)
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
            .with_browser_control_origins(build_origin_set(self.browser_control_origins)?)
            .with_browser_external_origins(build_origin_set(self.browser_external_origins)?)
            .with_browser_signin_origins(build_origin_set(self.browser_signin_origins)?)
            .with_browser_attach(self.browser_attach)
            .with_browser_capture(self.browser_capture)
            .with_loopback(self.loopback))
    }
}

fn has_assistant_permissions(permissions: &PermissionSet) -> bool {
    permissions.assistant_prompt()
        || permissions.assistant_prompt_replace()
        || permissions.assistant_input()
        || permissions.assistant_observe()
        || permissions.assistant_tools()
        || permissions.assistant_commands()
}

fn has_assistant_v15_permissions(permissions: &PermissionSet) -> bool {
    permissions.assistant_step()
        || permissions.assistant_request_view()
        || permissions.assistant_history()
        || permissions.assistant_stream()
        || permissions.assistant_retry()
        || permissions.assistant_model_params()
        || permissions.assistant_tool_results()
        || permissions.assistant_policy()
        || permissions.assistant_surface()
        || permissions.workspace_read()
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ContributionsDocument {
    #[serde(default)]
    settings_page: bool,
    #[serde(default)]
    node_actions: Vec<NodeActionDocument>,
    #[serde(default)]
    media_providers: Vec<MediaProviderDocument>,
    #[serde(default)]
    assistant: Option<AssistantDocument>,
}

impl ContributionsDocument {
    fn build(
        self,
        world: PluginWorld,
        permissions: &PermissionSet,
        assistant_v15: bool,
    ) -> Result<Contributions, PluginError> {
        let mut action_ids = BTreeSet::new();
        let mut node_actions = Vec::with_capacity(self.node_actions.len());
        for document in self.node_actions {
            if !valid_contribution_id(&document.id) || !action_ids.insert(document.id.clone()) {
                return Err(invalid_package());
            }
            if !valid_label_key(&document.label_key) {
                return Err(invalid_package());
            }
            if document.node_types.is_empty() {
                return Err(invalid_package());
            }
            let mut node_types = BTreeSet::new();
            for node_type in &document.node_types {
                node_types.insert(PluginMediaType::parse(node_type)?);
            }
            if node_types.len() != document.node_types.len() {
                return Err(invalid_package());
            }
            node_actions.push(NodeActionContribution::new(
                document.id,
                document.label_key,
                node_types,
            ));
        }
        let mut provider_ids = BTreeSet::new();
        let mut media_providers = Vec::with_capacity(self.media_providers.len());
        for document in self.media_providers {
            if !valid_contribution_id(&document.id) || !provider_ids.insert(document.id.clone()) {
                return Err(invalid_package());
            }
            media_providers.push(MediaProviderContribution::new(document.id));
        }
        match world {
            PluginWorld::Interactive | PluginWorld::Browser => {
                if !media_providers.is_empty() {
                    return Err(invalid_package());
                }
            }
            PluginWorld::MediaProvider => {
                if self.settings_page || !node_actions.is_empty() || media_providers.is_empty() {
                    return Err(invalid_package());
                }
            }
        }
        let assistant = match self.assistant {
            Some(document) => build_assistant(document, permissions, assistant_v15)?,
            None => AssistantContributions::default(),
        };
        Ok(Contributions::default()
            .with_settings_page(self.settings_page)
            .with_node_actions(node_actions)
            .with_media_providers(media_providers)
            .with_assistant(assistant))
    }
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct AssistantDocument {
    #[serde(default)]
    short_name: Option<String>,
    #[serde(default)]
    skills: bool,
    #[serde(default)]
    teams: bool,
    #[serde(default)]
    sections: Option<AssistantSectionsDocument>,
    #[serde(default)]
    before_turn: Option<AssistantBeforeTurnDocument>,
    #[serde(default)]
    after_assistant: Option<AssistantAfterAssistantDocument>,
    #[serde(default)]
    tools: Vec<AssistantToolDocument>,
    #[serde(default)]
    commands: Vec<AssistantCommandDocument>,
    #[serde(default)]
    request: Option<AssistantRequestDocument>,
    #[serde(default)]
    stream: Option<AssistantStreamDocument>,
    #[serde(default)]
    tool_results: Option<AssistantToolResultsDocument>,
    #[serde(default)]
    surfaces: Vec<AssistantSurfaceDocument>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AssistantSectionsDocument {
    #[serde(default)]
    scopes: Option<Vec<String>>,
    #[serde(default)]
    on_failure: Option<String>,
    #[serde(default)]
    timeout_secs: Option<u32>,
    #[serde(default)]
    timeout_ms: Option<u32>,
    #[serde(default)]
    replace_all: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AssistantRequestDocument {
    #[serde(default)]
    scopes: Option<Vec<String>>,
    #[serde(default)]
    on_failure: Option<String>,
    #[serde(default)]
    timeout_ms: Option<u32>,
    #[serde(default)]
    max_context_chars: Option<u32>,
    #[serde(default)]
    overlay: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AssistantStreamDocument {
    #[serde(default)]
    scopes: Option<Vec<String>>,
    #[serde(default)]
    on_failure: Option<String>,
    #[serde(default)]
    hold_chars: Option<u32>,
    #[serde(default)]
    batch_chars: Option<u32>,
    #[serde(default)]
    call_timeout_ms: Option<u32>,
    #[serde(default)]
    max_hold_ms: Option<u32>,
    #[serde(default)]
    max_retries: Option<u32>,
    #[serde(default)]
    max_retries_per_turn: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AssistantToolResultsDocument {
    #[serde(default)]
    scopes: Option<Vec<String>>,
    #[serde(default)]
    on_failure: Option<String>,
    #[serde(default)]
    timeout_ms: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AssistantSurfaceDocument {
    id: String,
    slot: String,
    title_key: String,
    #[serde(default)]
    scopes: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AssistantBeforeTurnDocument {
    #[serde(default)]
    scopes: Option<Vec<String>>,
    #[serde(default)]
    on_failure: Option<String>,
    #[serde(default)]
    timeout_secs: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AssistantAfterAssistantDocument {
    #[serde(default)]
    scopes: Option<Vec<String>>,
    #[serde(default)]
    on_failure: Option<String>,
    #[serde(default)]
    timeout_secs: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AssistantToolDocument {
    name: String,
    description_key: String,
    parameters_schema: String,
    access: String,
    #[serde(default)]
    scopes: Option<Vec<String>>,
    #[serde(default)]
    timeout_secs: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AssistantCommandDocument {
    name: String,
    label_key: String,
    description_key: String,
}

fn build_assistant(
    document: AssistantDocument,
    permissions: &PermissionSet,
    allow_v15: bool,
) -> Result<AssistantContributions, PluginError> {
    let short_name = match document.short_name {
        Some(name) => {
            if !valid_assistant_short_name(&name) {
                return Err(invalid_package());
            }
            Some(name)
        }
        None => None,
    };
    let sections = match document.sections {
        Some(sections) => {
            if !allow_v15 && sections.timeout_ms.is_some() {
                return Err(invalid_package());
            }
            if allow_v15 && sections.timeout_secs.is_some() {
                return Err(invalid_package());
            }
            if sections.replace_all && !permissions.assistant_prompt_replace() {
                return Err(invalid_package());
            }
            if !permissions.assistant_prompt()
                && !(sections.replace_all && permissions.assistant_prompt_replace())
            {
                return Err(invalid_package());
            }
            let scopes = build_scopes(sections.scopes, true)?;
            let on_failure = build_on_failure(sections.on_failure.as_deref())?;
            if allow_v15 {
                let timeout_ms = build_bounded_u32(sections.timeout_ms, 50, 2000, 500)?;
                let timeout_secs = timeout_ms.div_ceil(1000).clamp(1, 15);
                Some(
                    AssistantSectionsContribution::new(
                        scopes,
                        on_failure,
                        timeout_secs,
                        sections.replace_all,
                    )
                    .with_timeout_ms(timeout_ms),
                )
            } else {
                let timeout_secs = build_bounded_u32(sections.timeout_secs, 1, 15, 5)?;
                Some(AssistantSectionsContribution::new(
                    scopes,
                    on_failure,
                    timeout_secs,
                    sections.replace_all,
                ))
            }
        }
        None => None,
    };
    let before_turn = match document.before_turn {
        Some(before_turn) => {
            if !permissions.assistant_input() {
                return Err(invalid_package());
            }
            let scopes = build_scopes(before_turn.scopes, false)?;
            let on_failure = build_on_failure(before_turn.on_failure.as_deref())?;
            let timeout_secs = build_bounded_u32(before_turn.timeout_secs, 1, 15, 5)?;
            Some(AssistantBeforeTurnContribution::new(
                scopes,
                on_failure,
                timeout_secs,
            ))
        }
        None => None,
    };
    let after_assistant = match document.after_assistant {
        Some(after_assistant) => {
            if !permissions.assistant_observe() {
                return Err(invalid_package());
            }
            let scopes = build_scopes(after_assistant.scopes, false)?;
            build_on_failure(after_assistant.on_failure.as_deref())?;
            let timeout_secs = build_bounded_u32(after_assistant.timeout_secs, 1, 15, 5)?;
            Some(AssistantAfterAssistantContribution::new(
                scopes,
                AssistantFailurePolicy::Skip,
                timeout_secs,
            ))
        }
        None => None,
    };
    let tools = if document.tools.is_empty() {
        Vec::new()
    } else {
        if !permissions.assistant_tools() {
            return Err(invalid_package());
        }
        let mut names = BTreeSet::new();
        let mut tools = Vec::with_capacity(document.tools.len());
        for tool in document.tools {
            if !valid_tool_name(&tool.name) || !names.insert(tool.name.clone()) {
                return Err(invalid_package());
            }
            if !valid_label_key(&tool.description_key) {
                return Err(invalid_package());
            }
            let schema_path = PackagePath::parse(&tool.parameters_schema)?;
            if !schema_path.as_str().starts_with("tools/") {
                return Err(invalid_package());
            }
            let access = AssistantToolAccess::parse(&tool.access)?;
            let scopes = build_scopes(tool.scopes, false)?;
            let timeout_secs = build_bounded_u32(tool.timeout_secs, 10, 120, 60)?;
            tools.push(AssistantToolContribution::new(
                tool.name,
                tool.description_key,
                schema_path.as_str(),
                access,
                scopes,
                timeout_secs,
            ));
        }
        tools
    };
    let commands = if document.commands.is_empty() {
        Vec::new()
    } else {
        if !permissions.assistant_commands() {
            return Err(invalid_package());
        }
        if short_name.is_none() {
            return Err(invalid_package());
        }
        let mut names = BTreeSet::new();
        let mut commands = Vec::with_capacity(document.commands.len());
        for command in document.commands {
            if !valid_command_name(&command.name) || !names.insert(command.name.clone()) {
                return Err(invalid_package());
            }
            if !valid_label_key(&command.label_key)
                || !valid_label_key(&command.description_key)
            {
                return Err(invalid_package());
            }
            commands.push(AssistantCommandContribution::new(
                command.name,
                command.label_key,
                command.description_key,
            ));
        }
        commands
    };
    let request = match document.request {
        Some(request) => {
            if !allow_v15 || !permissions.assistant_step() {
                return Err(invalid_package());
            }
            if request.overlay && !permissions.assistant_request_view() {
                return Err(invalid_package());
            }
            let scopes = build_scopes(request.scopes, false)?;
            let timeout_ms = build_bounded_u32(request.timeout_ms, 50, 2000, 250)?;
            let on_failure = build_on_failure(request.on_failure.as_deref())?;
            let max_context_chars =
                build_bounded_u32(request.max_context_chars, 0, 8192, 8192)?;
            Some(AssistantRequestContribution::new(
                scopes,
                timeout_ms,
                on_failure,
                max_context_chars,
                request.overlay,
            ))
        }
        None => None,
    };
    let stream = match document.stream {
        Some(stream) => {
            if !allow_v15 || !permissions.assistant_stream() {
                return Err(invalid_package());
            }
            let scopes = build_scopes(stream.scopes, false)?;
            let hold_chars = build_bounded_u32(stream.hold_chars, 0, 16384, 1024)?;
            let batch_chars = build_bounded_u32(stream.batch_chars, 1, 1024, 64)?;
            let call_timeout_ms = build_bounded_u32(stream.call_timeout_ms, 50, 1000, 200)?;
            let max_hold_ms = build_bounded_u32(stream.max_hold_ms, 100, 5000, 3000)?;
            let on_failure = build_on_failure(stream.on_failure.as_deref())?;
            let max_retries = build_bounded_u32(stream.max_retries, 0, 4, 0)?;
            let max_retries_per_turn =
                build_bounded_u32(stream.max_retries_per_turn, 0, 8, 0)?;
            if (max_retries > 0 || max_retries_per_turn > 0) && !permissions.assistant_retry() {
                return Err(invalid_package());
            }
            Some(AssistantStreamContribution::new(
                scopes,
                hold_chars,
                batch_chars,
                call_timeout_ms,
                max_hold_ms,
                on_failure,
                max_retries,
                max_retries_per_turn,
            ))
        }
        None => None,
    };
    let tool_results = match document.tool_results {
        Some(tool_results) => {
            if !allow_v15 || !permissions.assistant_tool_results() {
                return Err(invalid_package());
            }
            let scopes = build_scopes(tool_results.scopes, false)?;
            let timeout_ms = build_bounded_u32(tool_results.timeout_ms, 50, 2000, 500)?;
            let on_failure = build_on_failure(tool_results.on_failure.as_deref())?;
            Some(AssistantToolResultsContribution::new(
                scopes,
                timeout_ms,
                on_failure,
            ))
        }
        None => None,
    };
    let surfaces = if document.surfaces.is_empty() {
        Vec::new()
    } else {
        if !allow_v15 || !permissions.assistant_surface() {
            return Err(invalid_package());
        }
        let mut ids = BTreeSet::new();
        let mut surfaces = Vec::with_capacity(document.surfaces.len());
        for surface in document.surfaces {
            if !valid_command_name(&surface.id) || !ids.insert(surface.id.clone()) {
                return Err(invalid_package());
            }
            if !valid_label_key(&surface.title_key) {
                return Err(invalid_package());
            }
            let slot = AssistantSurfaceSlot::parse(&surface.slot)?;
            let scopes = build_scopes(surface.scopes, false)?;
            surfaces.push(AssistantSurfaceContribution::new(
                surface.id,
                slot,
                surface.title_key,
                scopes,
            ));
        }
        surfaces
    };
    let mut assistant = AssistantContributions::default()
        .with_skills(document.skills)
        .with_teams(document.teams)
        .with_tools(tools)
        .with_commands(commands)
        .with_surfaces(surfaces);
    if let Some(short_name) = short_name {
        assistant = assistant.with_short_name(short_name);
    }
    if let Some(sections) = sections {
        assistant = assistant.with_sections(sections);
    }
    if let Some(before_turn) = before_turn {
        assistant = assistant.with_before_turn(before_turn);
    }
    if let Some(after_assistant) = after_assistant {
        assistant = assistant.with_after_assistant(after_assistant);
    }
    if let Some(request) = request {
        assistant = assistant.with_request(request);
    }
    if let Some(stream) = stream {
        assistant = assistant.with_stream(stream);
    }
    if let Some(tool_results) = tool_results {
        assistant = assistant.with_tool_results(tool_results);
    }
    Ok(assistant)
}

fn build_scopes(
    scopes: Option<Vec<String>>,
    allow_prompt_help: bool,
) -> Result<BTreeSet<RunScope>, PluginError> {
    let Some(scopes) = scopes else {
        return Ok(BTreeSet::from([RunScope::Main]));
    };
    if scopes.is_empty() {
        return Err(invalid_package());
    }
    let mut set = BTreeSet::new();
    for scope in scopes {
        let scope = RunScope::parse(&scope)?;
        if !allow_prompt_help && scope == RunScope::PromptHelp {
            return Err(invalid_package());
        }
        if !set.insert(scope) {
            return Err(invalid_package());
        }
    }
    Ok(set)
}

fn build_on_failure(value: Option<&str>) -> Result<AssistantFailurePolicy, PluginError> {
    match value {
        Some(value) => AssistantFailurePolicy::parse(value),
        None => Ok(AssistantFailurePolicy::Skip),
    }
}

fn build_bounded_u32(
    value: Option<u32>,
    minimum: u32,
    maximum: u32,
    default: u32,
) -> Result<u32, PluginError> {
    let value = value.unwrap_or(default);
    if !(minimum..=maximum).contains(&value) {
        return Err(invalid_package());
    }
    Ok(value)
}

fn valid_assistant_short_name(value: &str) -> bool {
    let bytes = value.as_bytes();
    (1..=16).contains(&bytes.len())
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'-')
}

fn valid_tool_name(value: &str) -> bool {
    let bytes = value.as_bytes();
    (1..=40).contains(&bytes.len())
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'_')
}

fn valid_command_name(value: &str) -> bool {
    let bytes = value.as_bytes();
    (1..=32).contains(&bytes.len())
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'-')
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NodeActionDocument {
    id: String,
    label_key: String,
    node_types: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MediaProviderDocument {
    id: String,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfigDocument {
    #[serde(default)]
    fields: BTreeMap<String, ConfigFieldDocument>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfigFieldDocument {
    #[serde(rename = "type")]
    field_type: String,
    #[serde(default)]
    default: Option<toml::Value>,
    #[serde(default)]
    required: bool,
}

fn invalid_package() -> PluginError {
    PluginError::new(PluginErrorCode::InvalidPackage)
}

fn incompatible_version() -> PluginError {
    PluginError::new(PluginErrorCode::IncompatibleVersion)
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use super::*;
    use crate::contracts::{AssistantSurfaceSlot, Localization, PermissionGrants, RunScope};

    const ALL_V15_PERMISSIONS: &str = "assistant_prompt = true
assistant_prompt_replace = true
assistant_step = true
assistant_request_view = true
assistant_history = true
assistant_stream = true
assistant_retry = true
assistant_model_params = true
assistant_tool_results = true
assistant_policy = true
assistant_surface = true
workspace_read = true
";

    fn assistant_manifest(wit_version: &str, permissions: &str, assistant: &str) -> String {
        format!(
            r#"schema_version = 1
id = "example.assistant"
name = "Example Assistant"
version = "1.0.0"
world = "interactive-plugin"
wit_version = "{wit_version}"

[permissions]
{permissions}

[contributions]
settings_page = true

{assistant}
"#
        )
    }

    fn assert_invalid(result: Result<impl std::fmt::Debug, PluginError>) {
        assert_eq!(result.unwrap_err().code(), PluginErrorCode::InvalidPackage);
    }

    #[test]
    fn wit_1_5_manifest_parses_assistant_extensions_and_defaults() {
        let manifest = parse_manifest(&assistant_manifest(
            "1.5.0",
            ALL_V15_PERMISSIONS,
            r#"[contributions.assistant.request]
scopes = ["main", "child"]
timeout_ms = 1000
on_failure = "block"
max_context_chars = 4096
overlay = true

[contributions.assistant.stream]
scopes = ["main"]
hold_chars = 2048
batch_chars = 128
call_timeout_ms = 500
max_hold_ms = 4000
on_failure = "block"
max_retries = 2
max_retries_per_turn = 4

[contributions.assistant.tool_results]
scopes = ["main", "scheduled"]
timeout_ms = 700
on_failure = "block"

[contributions.assistant.sections]
timeout_ms = 750
replace_all = true

[[contributions.assistant.surfaces]]
id = "glossary-card"
slot = "assistant.sidebar-page"
title_key = "surfaces.glossary"

[[contributions.assistant.surfaces]]
id = "composer-hint"
slot = "assistant.composer-accessory"
title_key = "surfaces.hint"
scopes = ["child"]
"#,
        ))
        .expect("1.5 manifest");
        assert_eq!(manifest.wit_version().to_string(), "1.5.0");
        let permissions = manifest.permissions();
        assert!(permissions.assistant_step());
        assert!(permissions.assistant_request_view());
        assert!(permissions.assistant_history());
        assert!(permissions.assistant_stream());
        assert!(permissions.assistant_retry());
        assert!(permissions.assistant_model_params());
        assert!(permissions.assistant_tool_results());
        assert!(permissions.assistant_policy());
        assert!(permissions.assistant_surface());
        assert!(permissions.workspace_read());
        assert_eq!(permissions.lines().len(), 12);
        let canonical = PermissionGrants::approve_all(permissions).canonical_permissions();
        for permission in [
            "assistant_step",
            "assistant_request_view",
            "assistant_history",
            "assistant_stream",
            "assistant_retry",
            "assistant_model_params",
            "assistant_tool_results",
            "assistant_policy",
            "assistant_surface",
            "workspace_read",
        ] {
            assert!(canonical.contains(&permission.to_owned()));
        }
        let assistant = manifest.contributions().assistant();
        let request = assistant.request().expect("request contribution");
        assert_eq!(
            request.scopes(),
            &BTreeSet::from([RunScope::Main, RunScope::Child])
        );
        assert_eq!(request.timeout_ms(), 1000);
        assert_eq!(request.on_failure(), AssistantFailurePolicy::Block);
        assert_eq!(request.max_context_chars(), 4096);
        assert!(request.overlay());
        let stream = assistant.stream().expect("stream contribution");
        assert_eq!(stream.scopes(), &BTreeSet::from([RunScope::Main]));
        assert_eq!(stream.hold_chars(), 2048);
        assert_eq!(stream.batch_chars(), 128);
        assert_eq!(stream.call_timeout_ms(), 500);
        assert_eq!(stream.max_hold_ms(), 4000);
        assert_eq!(stream.on_failure(), AssistantFailurePolicy::Block);
        assert_eq!(stream.max_retries(), 2);
        assert_eq!(stream.max_retries_per_turn(), 4);
        let tool_results = assistant.tool_results().expect("tool results contribution");
        assert_eq!(
            tool_results.scopes(),
            &BTreeSet::from([RunScope::Main, RunScope::Scheduled])
        );
        assert_eq!(tool_results.timeout_ms(), 700);
        assert_eq!(tool_results.on_failure(), AssistantFailurePolicy::Block);
        let surfaces = assistant.surfaces();
        assert_eq!(surfaces.len(), 2);
        assert_eq!(surfaces[0].id(), "glossary-card");
        assert_eq!(surfaces[0].slot(), AssistantSurfaceSlot::SidebarPage);
        assert_eq!(surfaces[0].title_key(), "surfaces.glossary");
        assert_eq!(surfaces[0].scopes(), &BTreeSet::from([RunScope::Main]));
        assert_eq!(surfaces[1].id(), "composer-hint");
        assert_eq!(
            surfaces[1].slot(),
            AssistantSurfaceSlot::ComposerAccessory
        );
        assert_eq!(surfaces[1].scopes(), &BTreeSet::from([RunScope::Child]));
        let sections = assistant.sections().expect("sections contribution");
        assert_eq!(sections.timeout_ms(), Some(750));
        assert!(sections.replace_all());

        let defaults = parse_manifest(&assistant_manifest(
            "1.5.0",
            "assistant_prompt = true
assistant_step = true
assistant_stream = true
assistant_tool_results = true
assistant_surface = true
",
            r#"[contributions.assistant.request]

[contributions.assistant.stream]

[contributions.assistant.tool_results]

[contributions.assistant.sections]

[[contributions.assistant.surfaces]]
id = "card"
slot = "assistant.message-action"
title_key = "surfaces.card"
"#,
        ))
        .expect("1.5 defaults");
        let assistant = defaults.contributions().assistant();
        let request = assistant.request().expect("request defaults");
        assert_eq!(request.scopes(), &BTreeSet::from([RunScope::Main]));
        assert_eq!(request.timeout_ms(), 250);
        assert_eq!(request.on_failure(), AssistantFailurePolicy::Skip);
        assert_eq!(request.max_context_chars(), 8192);
        assert!(!request.overlay());
        let stream = assistant.stream().expect("stream defaults");
        assert_eq!(stream.scopes(), &BTreeSet::from([RunScope::Main]));
        assert_eq!(stream.hold_chars(), 1024);
        assert_eq!(stream.batch_chars(), 64);
        assert_eq!(stream.call_timeout_ms(), 200);
        assert_eq!(stream.max_hold_ms(), 3000);
        assert_eq!(stream.on_failure(), AssistantFailurePolicy::Skip);
        assert_eq!(stream.max_retries(), 0);
        assert_eq!(stream.max_retries_per_turn(), 0);
        let tool_results = assistant.tool_results().expect("tool results defaults");
        assert_eq!(tool_results.scopes(), &BTreeSet::from([RunScope::Main]));
        assert_eq!(tool_results.timeout_ms(), 500);
        assert_eq!(tool_results.on_failure(), AssistantFailurePolicy::Skip);
        let surfaces = assistant.surfaces();
        assert_eq!(surfaces.len(), 1);
        assert_eq!(surfaces[0].id(), "card");
        assert_eq!(surfaces[0].slot(), AssistantSurfaceSlot::MessageAction);
        assert_eq!(surfaces[0].scopes(), &BTreeSet::from([RunScope::Main]));
        let sections = assistant.sections().expect("sections defaults");
        assert_eq!(sections.timeout_ms(), Some(500));
    }

    #[test]
    fn wit_1_4_rejects_1_5_permissions_and_contributions() {
        for permission in [
            "assistant_step",
            "assistant_request_view",
            "assistant_history",
            "assistant_stream",
            "assistant_retry",
            "assistant_model_params",
            "assistant_tool_results",
            "assistant_policy",
            "assistant_surface",
            "workspace_read",
        ] {
            assert_invalid(parse_manifest(&assistant_manifest(
                "1.4.0",
                &format!("{permission} = true\n"),
                "",
            )));
        }
        for assistant in [
            "[contributions.assistant.request]\n",
            "[contributions.assistant.stream]\n",
            "[contributions.assistant.tool_results]\n",
            "[[contributions.assistant.surfaces]]\nid = \"card\"\nslot = \"assistant.message-action\"\ntitle_key = \"surfaces.card\"\n",
            "[contributions.assistant.sections]\ntimeout_ms = 500\n",
        ] {
            assert_invalid(parse_manifest(&assistant_manifest(
                "1.4.0",
                "assistant_prompt = true\n",
                assistant,
            )));
        }
        assert_invalid(parse_manifest(&assistant_manifest(
            "1.5.0",
            "assistant_prompt = true\n",
            "[contributions.assistant.sections]\ntimeout_secs = 5\n",
        )));
    }

    #[test]
    fn request_overlay_and_ranges_require_permissions_and_bounds() {
        let overlay = "[contributions.assistant.request]\noverlay = true\n";
        assert_invalid(parse_manifest(&assistant_manifest(
            "1.5.0",
            "assistant_request_view = true\n",
            overlay,
        )));
        assert_invalid(parse_manifest(&assistant_manifest(
            "1.5.0",
            "assistant_step = true\n",
            overlay,
        )));
        let valid = parse_manifest(&assistant_manifest(
            "1.5.0",
            "assistant_step = true\nassistant_request_view = true\n",
            overlay,
        ))
        .expect("overlay request");
        assert!(valid
            .contributions()
            .assistant()
            .request()
            .expect("request")
            .overlay());
        let without_overlay = parse_manifest(&assistant_manifest(
            "1.5.0",
            "assistant_step = true\n",
            "[contributions.assistant.request]\n",
        ))
        .expect("request without overlay");
        assert!(!without_overlay
            .contributions()
            .assistant()
            .request()
            .expect("request")
            .overlay());
        assert_invalid(parse_manifest(&assistant_manifest(
            "1.5.0",
            "",
            "[contributions.assistant.request]\n",
        )));
        for field in [
            "timeout_ms = 49",
            "timeout_ms = 2001",
            "max_context_chars = 8193",
            "scopes = [\"prompt-help\"]",
            "on_failure = \"ignore\"",
        ] {
            assert_invalid(parse_manifest(&assistant_manifest(
                "1.5.0",
                "assistant_step = true\n",
                &format!("[contributions.assistant.request]\n{field}\n"),
            )));
        }
        for field in [
            "timeout_ms = 49",
            "timeout_ms = 2001",
            "scopes = [\"prompt-help\"]",
            "on_failure = \"ignore\"",
        ] {
            assert_invalid(parse_manifest(&assistant_manifest(
                "1.5.0",
                "assistant_tool_results = true\n",
                &format!("[contributions.assistant.tool_results]\n{field}\n"),
            )));
        }
    }

    #[test]
    fn stream_retries_require_retry_permission_and_bounds() {
        assert_invalid(parse_manifest(&assistant_manifest(
            "1.5.0",
            "assistant_stream = true\n",
            "[contributions.assistant.stream]\nmax_retries = 1\n",
        )));
        assert_invalid(parse_manifest(&assistant_manifest(
            "1.5.0",
            "assistant_stream = true\n",
            "[contributions.assistant.stream]\nmax_retries_per_turn = 1\n",
        )));
        let valid = parse_manifest(&assistant_manifest(
            "1.5.0",
            "assistant_stream = true\nassistant_retry = true\n",
            "[contributions.assistant.stream]\nmax_retries = 4\nmax_retries_per_turn = 8\n",
        ))
        .expect("stream retries");
        let stream = valid
            .contributions()
            .assistant()
            .stream()
            .expect("stream");
        assert_eq!(stream.max_retries(), 4);
        assert_eq!(stream.max_retries_per_turn(), 8);
        for field in [
            "max_retries = 5",
            "max_retries_per_turn = 9",
            "hold_chars = 16385",
            "batch_chars = 0",
            "batch_chars = 1025",
            "call_timeout_ms = 49",
            "call_timeout_ms = 1001",
            "max_hold_ms = 99",
            "max_hold_ms = 5001",
            "scopes = [\"prompt-help\"]",
            "on_failure = \"ignore\"",
        ] {
            assert_invalid(parse_manifest(&assistant_manifest(
                "1.5.0",
                "assistant_stream = true\nassistant_retry = true\n",
                &format!("[contributions.assistant.stream]\n{field}\n"),
            )));
        }
        assert_invalid(parse_manifest(&assistant_manifest(
            "1.5.0",
            "",
            "[contributions.assistant.stream]\n",
        )));
    }

    #[test]
    fn surfaces_validate_ids_slots_and_localization() {
        for slot in [
            "assistant.sidebar-page",
            "assistant.composer-accessory",
            "assistant.message-action",
        ] {
            let manifest = parse_manifest(&assistant_manifest(
                "1.5.0",
                "assistant_surface = true\n",
                &format!(
                    "[[contributions.assistant.surfaces]]\nid = \"card\"\nslot = \"{slot}\"\ntitle_key = \"surfaces.card\"\n"
                ),
            ))
            .expect("surface slot");
            let surfaces = manifest.contributions().assistant().surfaces();
            assert_eq!(surfaces.len(), 1);
            assert_eq!(
                surfaces[0].slot(),
                AssistantSurfaceSlot::parse(slot).expect("slot parse")
            );
            assert_eq!(surfaces[0].slot().as_str(), slot);
        }
        for slot in ["assistant.invalid", "sidebar-page", ""] {
            assert_invalid(parse_manifest(&assistant_manifest(
                "1.5.0",
                "assistant_surface = true\n",
                &format!(
                    "[[contributions.assistant.surfaces]]\nid = \"card\"\nslot = \"{slot}\"\ntitle_key = \"surfaces.card\"\n"
                ),
            )));
        }
        let long_id = "a".repeat(33);
        for id in ["", "Card", "card_1", "card name", long_id.as_str()] {
            assert_invalid(parse_manifest(&assistant_manifest(
                "1.5.0",
                "assistant_surface = true\n",
                &format!(
                    "[[contributions.assistant.surfaces]]\nid = \"{id}\"\nslot = \"assistant.message-action\"\ntitle_key = \"surfaces.card\"\n"
                ),
            )));
        }
        assert_invalid(parse_manifest(&assistant_manifest(
            "1.5.0",
            "assistant_surface = true\n",
            r#"[[contributions.assistant.surfaces]]
id = "card"
slot = "assistant.message-action"
title_key = "surfaces.card"

[[contributions.assistant.surfaces]]
id = "card"
slot = "assistant.sidebar-page"
title_key = "surfaces.other"
"#,
        )));
        assert_invalid(parse_manifest(&assistant_manifest(
            "1.5.0",
            "assistant_surface = true\n",
            "[[contributions.assistant.surfaces]]\nid = \"card\"\nslot = \"assistant.message-action\"\ntitle_key = \"bad key!\"\n",
        )));
        assert_invalid(parse_manifest(&assistant_manifest(
            "1.5.0",
            "",
            "[[contributions.assistant.surfaces]]\nid = \"card\"\nslot = \"assistant.message-action\"\ntitle_key = \"surfaces.card\"\n",
        )));
        let manifest = parse_manifest(&assistant_manifest(
            "1.5.0",
            "assistant_surface = true\n",
            "[[contributions.assistant.surfaces]]\nid = \"card\"\nslot = \"assistant.message-action\"\ntitle_key = \"surfaces.help\"\n",
        ))
        .expect("surface localization manifest");
        let mut missing = Localization::default();
        missing.insert(
            "en".to_owned(),
            BTreeMap::from([("surfaces.other".to_owned(), "Other".to_owned())]),
        );
        assert_invalid(validate_localization(&manifest, &missing));
        let mut present = Localization::default();
        present.insert(
            "en".to_owned(),
            BTreeMap::from([("surfaces.help".to_owned(), "Help".to_owned())]),
        );
        validate_localization(&manifest, &present).expect("surface localization");
    }

    #[test]
    fn sections_timeout_fields_are_version_specific() {
        for timeout in [49, 2001] {
            assert_invalid(parse_manifest(&assistant_manifest(
                "1.5.0",
                "assistant_prompt = true\n",
                &format!("[contributions.assistant.sections]\ntimeout_ms = {timeout}\n"),
            )));
        }
        let minimum = parse_manifest(&assistant_manifest(
            "1.5.0",
            "assistant_prompt = true\n",
            "[contributions.assistant.sections]\ntimeout_ms = 50\n",
        ))
        .expect("minimum 1.5 section timeout");
        assert_eq!(
            minimum
                .contributions()
                .assistant()
                .sections()
                .expect("sections")
                .timeout_ms(),
            Some(50)
        );
        let maximum = parse_manifest(&assistant_manifest(
            "1.5.0",
            "assistant_prompt = true\n",
            "[contributions.assistant.sections]\ntimeout_ms = 2000\n",
        ))
        .expect("maximum 1.5 section timeout");
        assert_eq!(
            maximum
                .contributions()
                .assistant()
                .sections()
                .expect("sections")
                .timeout_ms(),
            Some(2000)
        );
        for timeout in [0, 16] {
            assert_invalid(parse_manifest(&assistant_manifest(
                "1.4.0",
                "assistant_prompt = true\n",
                &format!("[contributions.assistant.sections]\ntimeout_secs = {timeout}\n"),
            )));
        }
        assert_invalid(parse_manifest(&assistant_manifest(
            "1.4.0",
            "assistant_prompt = true\n",
            "[contributions.assistant.sections]\ntimeout_ms = 500\n",
        )));
        let legacy = parse_manifest(&assistant_manifest(
            "1.4.0",
            "assistant_prompt = true\n",
            "[contributions.assistant.sections]\n",
        ))
        .expect("1.4 section defaults");
        let sections = legacy
            .contributions()
            .assistant()
            .sections()
            .expect("sections");
        assert_eq!(sections.timeout_secs(), 5);
        assert_eq!(sections.timeout_ms(), None);
    }
}
