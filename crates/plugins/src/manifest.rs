use std::collections::{BTreeMap, BTreeSet};

use semver::Version;
use serde::Deserialize;
use serde::de::{self, Deserializer, MapAccess, Visitor};
use serde_json::Value as JsonValue;
use url::{Host, Url};

use crate::contracts::{
    AssistantAfterAssistantContribution, AssistantBeforeTurnContribution,
    AssistantCommandContribution, AssistantContributions, AssistantFailurePolicy,
    AssistantSectionsContribution, AssistantToolAccess, AssistantToolContribution, ConfigField,
    ConfigFieldType, ConfigValue, Contributions, Localization, MediaProviderContribution,
    NodeActionContribution, PermissionSet, PluginError, PluginErrorCode, PluginId, PluginManifest,
    PluginMediaType, PluginWorld, RunScope,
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
    let assistant_version = world == PluginWorld::Interactive && wit_version == Version::new(1, 4, 0);
    let raw_assistant_permissions = document.permissions.assistant_prompt
        || document.permissions.assistant_prompt_replace
        || document.permissions.assistant_input
        || document.permissions.assistant_observe
        || document.permissions.assistant_tools
        || document.permissions.assistant_commands;
    if (raw_assistant_permissions || document.contributions.assistant.is_some()) && !assistant_version {
        return Err(invalid_package());
    }
    if !supports_wit_version(world, &wit_version) {
        return Err(incompatible_version());
    }
    let permissions = document.permissions.build()?;
    if has_assistant_permissions(&permissions) && !assistant_version {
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
    let contributions = document.contributions.build(world, &permissions)?;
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
    fn build(self, world: PluginWorld, permissions: &PermissionSet) -> Result<Contributions, PluginError> {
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
            Some(document) => build_assistant(document, permissions)?,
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
    replace_all: bool,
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
            let timeout_secs = build_timeout_secs(sections.timeout_secs, 1, 15, 5)?;
            Some(AssistantSectionsContribution::new(
                scopes,
                on_failure,
                timeout_secs,
                sections.replace_all,
            ))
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
            let timeout_secs = build_timeout_secs(before_turn.timeout_secs, 1, 15, 5)?;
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
            let timeout_secs = build_timeout_secs(after_assistant.timeout_secs, 1, 15, 5)?;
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
            let timeout_secs = build_timeout_secs(tool.timeout_secs, 10, 120, 60)?;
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
    let mut assistant = AssistantContributions::default()
        .with_skills(document.skills)
        .with_teams(document.teams)
        .with_tools(tools)
        .with_commands(commands);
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

fn build_timeout_secs(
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
