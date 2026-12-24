use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use logging::Secret;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use types::{AppError, CancellationToken, ErrorCode};

const MIN_PLUGIN_ID_BYTES: usize = 3;
const MAX_PLUGIN_ID_BYTES: usize = 96;
const MAX_CONFIG_STRING_BYTES: usize = 4096;
const HEX_DIGITS: [u8; 16] = *b"0123456789abcdef";

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
pub type PluginFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, PluginError>> + Send + 'a>>;
pub type HostFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, PluginError>> + Send + 'a>>;

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PluginId(String);

impl PluginId {
    pub fn parse(value: &str) -> Result<Self, PluginError> {
        if !(MIN_PLUGIN_ID_BYTES..=MAX_PLUGIN_ID_BYTES).contains(&value.len()) {
            return Err(invalid_package());
        }
        let mut segments = value.split('.');
        let Some(first) = segments.next() else {
            return Err(invalid_package());
        };
        let Some(second) = segments.next() else {
            return Err(invalid_package());
        };
        if !valid_plugin_id_segment(first) || !valid_plugin_id_segment(second) {
            return Err(invalid_package());
        }
        for segment in segments {
            if !valid_plugin_id_segment(segment) {
                return Err(invalid_package());
            }
        }
        Ok(Self(value.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for PluginId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl AsRef<str> for PluginId {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PluginGeneration(u64);

impl PluginGeneration {
    pub fn new(value: u64) -> Self {
        Self(value)
    }

    pub fn get(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PackageDigest([u8; 32]);

impl PackageDigest {
    pub fn from_bytes(bytes: &[u8]) -> Self {
        Self(Sha256::digest(bytes).into())
    }

    pub fn parse_hex(value: &str) -> Result<Self, PluginError> {
        if value.len() != 64 {
            return Err(invalid_package());
        }
        let mut bytes = [0_u8; 32];
        for (index, [high, low]) in value.as_bytes().as_chunks::<2>().0.iter().enumerate() {
            let Some(high) = hex_value(*high) else {
                return Err(invalid_package());
            };
            let Some(low) = hex_value(*low) else {
                return Err(invalid_package());
            };
            bytes[index] = (high << 4) | low;
        }
        Ok(Self(bytes))
    }

    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    pub fn to_hex(&self) -> String {
        let mut text = String::with_capacity(64);
        for byte in self.0 {
            text.push(HEX_DIGITS[usize::from(byte >> 4)] as char);
            text.push(HEX_DIGITS[usize::from(byte & 0x0f)] as char);
        }
        text
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluginWorld {
    Interactive,
    MediaProvider,
    Browser,
}

impl PluginWorld {
    pub fn parse(value: &str) -> Result<Self, PluginError> {
        match value {
            "interactive-plugin" => Ok(Self::Interactive),
            "media-provider-plugin" => Ok(Self::MediaProvider),
            "browser-plugin" => Ok(Self::Browser),
            _ => Err(invalid_package()),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Interactive => "interactive-plugin",
            Self::MediaProvider => "media-provider-plugin",
            Self::Browser => "browser-plugin",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PluginMediaType {
    Image,
    Video,
    Audio,
}

impl PluginMediaType {
    pub fn parse(value: &str) -> Result<Self, PluginError> {
        match value {
            "image" => Ok(Self::Image),
            "video" => Ok(Self::Video),
            "audio" => Ok(Self::Audio),
            _ => Err(invalid_package()),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Image => "image",
            Self::Video => "video",
            Self::Audio => "audio",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluginAudioFormat {
    Mp3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluginState {
    Pending,
    Active,
    Draining,
    Disabled,
    Faulted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluginErrorCode {
    InvalidPackage,
    IncompatibleVersion,
    NotNewer,
    PermissionDenied,
    CapabilityUnavailable,
    ResourceLimit,
    Trap,
    Timeout,
    Cancelled,
    LegacyUnsupported,
    InvalidUi,
    StaleHandle,
    ConfigConflict,
    NodeConflict,
    NodeBusy,
    PluginBusy,
    LeaseExpired,
    InvalidInput,
    KvLimitExceeded,
    ReadOnly,
}

impl PluginErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::InvalidPackage => "plugins.invalid_package",
            Self::IncompatibleVersion => "plugins.incompatible_version",
            Self::NotNewer => "plugins.not_newer",
            Self::PermissionDenied => "plugins.permission_denied",
            Self::CapabilityUnavailable => "plugins.capability_unavailable",
            Self::ResourceLimit => "plugins.resource_limit",
            Self::Trap => "plugins.trap",
            Self::Timeout => "plugins.timeout",
            Self::Cancelled => "plugins.cancelled",
            Self::LegacyUnsupported => "plugins.legacy_unsupported",
            Self::InvalidUi => "plugins.invalid_ui",
            Self::StaleHandle => "plugins.stale_handle",
            Self::ConfigConflict => "plugins.config_conflict",
            Self::NodeConflict => "plugins.node_conflict",
            Self::NodeBusy => "plugins.node_busy",
            Self::PluginBusy => "plugins.plugin_busy",
            Self::LeaseExpired => "plugins.lease_expired",
            Self::InvalidInput => "plugins.invalid_input",
            Self::KvLimitExceeded => "plugins.kv_limit_exceeded",
            Self::ReadOnly => "plugins.read_only",
        }
    }

    pub fn error_code(self) -> ErrorCode {
        ErrorCode::from_static(self.as_str())
    }

    pub fn from_stable_str(value: &str) -> Option<Self> {
        match value {
            "plugins.invalid_package" => Some(Self::InvalidPackage),
            "plugins.incompatible_version" => Some(Self::IncompatibleVersion),
            "plugins.not_newer" => Some(Self::NotNewer),
            "plugins.permission_denied" => Some(Self::PermissionDenied),
            "plugins.capability_unavailable" => Some(Self::CapabilityUnavailable),
            "plugins.resource_limit" => Some(Self::ResourceLimit),
            "plugins.trap" => Some(Self::Trap),
            "plugins.timeout" => Some(Self::Timeout),
            "plugins.cancelled" => Some(Self::Cancelled),
            "plugins.legacy_unsupported" => Some(Self::LegacyUnsupported),
            "plugins.invalid_ui" => Some(Self::InvalidUi),
            "plugins.stale_handle" => Some(Self::StaleHandle),
            "plugins.config_conflict" => Some(Self::ConfigConflict),
            "plugins.node_conflict" => Some(Self::NodeConflict),
            "plugins.node_busy" => Some(Self::NodeBusy),
            "plugins.plugin_busy" => Some(Self::PluginBusy),
            "plugins.lease_expired" => Some(Self::LeaseExpired),
            "plugins.invalid_input" => Some(Self::InvalidInput),
            "plugins.kv_limit_exceeded" => Some(Self::KvLimitExceeded),
            "plugins.read_only" => Some(Self::ReadOnly),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginError {
    code: PluginErrorCode,
    retryable: bool,
    detail_key: Option<String>,
    domain_code: Option<String>,
}

impl PluginError {
    pub fn new(code: PluginErrorCode) -> Self {
        Self {
            code,
            retryable: false,
            detail_key: None,
            domain_code: None,
        }
    }

    pub fn retryable(mut self, retryable: bool) -> Self {
        self.retryable = retryable;
        self
    }

    pub fn with_detail_key(mut self, key: impl Into<String>) -> Self {
        self.detail_key = Some(key.into());
        self
    }

    pub fn with_domain_code(mut self, code: impl Into<String>) -> Self {
        self.domain_code = Some(code.into());
        self
    }

    pub fn code(&self) -> PluginErrorCode {
        self.code
    }

    pub fn is_retryable(&self) -> bool {
        self.retryable
    }

    pub fn detail_key(&self) -> Option<&str> {
        self.detail_key.as_deref()
    }

    pub fn domain_code(&self) -> Option<&str> {
        self.domain_code.as_deref()
    }

    pub fn into_app_error(self, detail_message: Option<&str>) -> AppError {
        let code = self.code.error_code();
        let retryable = self.retryable;
        let detail_key = self.detail_key.clone();
        let domain_code = self.domain_code.clone();
        let mut builder = AppError::builder(code).retryable(retryable);
        if let Some(detail_key) = detail_key {
            builder = builder.param("detail_key", detail_key);
        }
        if let Some(domain_code) = domain_code {
            builder = builder.param("domain_code", domain_code);
        }
        if let Some(message) = detail_message {
            builder = builder.external_message(message);
        }
        builder.source(self).build()
    }
}

impl fmt::Display for PluginError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.code.as_str())
    }
}

impl std::error::Error for PluginError {}

impl From<PluginError> for AppError {
    fn from(error: PluginError) -> Self {
        error.into_app_error(None)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfigFieldType {
    String,
    Boolean,
    Integer,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ConfigValue {
    String(String),
    Boolean(bool),
    Integer(i64),
}

#[derive(Clone, Debug, PartialEq)]
pub struct ConfigField {
    field_type: ConfigFieldType,
    default: Option<ConfigValue>,
    required: bool,
}

impl ConfigField {
    pub fn new(field_type: ConfigFieldType) -> Self {
        Self {
            field_type,
            default: None,
            required: false,
        }
    }

    pub fn with_default(mut self, value: ConfigValue) -> Self {
        self.default = Some(value);
        self
    }

    pub fn required(mut self, required: bool) -> Self {
        self.required = required;
        self
    }

    pub fn field_type(&self) -> ConfigFieldType {
        self.field_type
    }

    pub fn default_value(&self) -> Option<&ConfigValue> {
        self.default.as_ref()
    }

    pub fn is_required(&self) -> bool {
        self.required
    }

    pub fn validate_value(&self, value: &ConfigValue) -> Result<(), PluginError> {
        let valid = match (self.field_type, value) {
            (ConfigFieldType::String, ConfigValue::String(text)) => {
                text.len() <= MAX_CONFIG_STRING_BYTES
            }
            (ConfigFieldType::Boolean, ConfigValue::Boolean(_)) => true,
            (ConfigFieldType::Integer, ConfigValue::Integer(_)) => true,
            (ConfigFieldType::String, ConfigValue::Boolean(_) | ConfigValue::Integer(_))
            | (ConfigFieldType::Boolean, ConfigValue::String(_) | ConfigValue::Integer(_))
            | (ConfigFieldType::Integer, ConfigValue::String(_) | ConfigValue::Boolean(_)) => false,
        };
        if valid {
            Ok(())
        } else {
            Err(invalid_package())
        }
    }

    pub fn validate_default(&self) -> Result<(), PluginError> {
        match &self.default {
            Some(value) => self.validate_value(value),
            None => Ok(()),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PermissionSet {
    network_origins: BTreeSet<String>,
    node_read: bool,
    node_status: bool,
    node_output: bool,
    node_write: bool,
    storage: bool,
    assistant_prompt: bool,
    assistant_prompt_replace: bool,
    assistant_input: bool,
    assistant_observe: bool,
    assistant_tools: bool,
    assistant_commands: bool,
    assistant_step: bool,
    assistant_request_view: bool,
    assistant_history: bool,
    assistant_stream: bool,
    assistant_retry: bool,
    assistant_model_params: bool,
    assistant_tool_results: bool,
    assistant_policy: bool,
    assistant_surface: bool,
    workspace_read: bool,
    browser_control_origins: BTreeSet<String>,
    browser_external_origins: BTreeSet<String>,
    browser_signin_origins: BTreeSet<String>,
    browser_attach: bool,
    browser_capture: bool,
    loopback: bool,
}

impl PermissionSet {
    pub fn with_network_origins(mut self, origins: impl IntoIterator<Item = String>) -> Self {
        self.network_origins = origins.into_iter().collect();
        self
    }

    pub fn with_node_read(mut self, enabled: bool) -> Self {
        self.node_read = enabled;
        self
    }

    pub fn with_node_status(mut self, enabled: bool) -> Self {
        self.node_status = enabled;
        self
    }

    pub fn with_node_output(mut self, enabled: bool) -> Self {
        self.node_output = enabled;
        self
    }

    pub fn with_node_write(mut self, enabled: bool) -> Self {
        self.node_write = enabled;
        self
    }

    pub fn with_storage(mut self, enabled: bool) -> Self {
        self.storage = enabled;
        self
    }

    pub fn with_assistant_prompt(mut self, enabled: bool) -> Self {
        self.assistant_prompt = enabled;
        self
    }

    pub fn with_assistant_prompt_replace(mut self, enabled: bool) -> Self {
        self.assistant_prompt_replace = enabled;
        self
    }

    pub fn with_assistant_input(mut self, enabled: bool) -> Self {
        self.assistant_input = enabled;
        self
    }

    pub fn with_assistant_observe(mut self, enabled: bool) -> Self {
        self.assistant_observe = enabled;
        self
    }

    pub fn with_assistant_tools(mut self, enabled: bool) -> Self {
        self.assistant_tools = enabled;
        self
    }

    pub fn with_assistant_commands(mut self, enabled: bool) -> Self {
        self.assistant_commands = enabled;
        self
    }

    pub fn with_assistant_step(mut self, enabled: bool) -> Self {
        self.assistant_step = enabled;
        self
    }

    pub fn with_assistant_request_view(mut self, enabled: bool) -> Self {
        self.assistant_request_view = enabled;
        self
    }

    pub fn with_assistant_history(mut self, enabled: bool) -> Self {
        self.assistant_history = enabled;
        self
    }

    pub fn with_assistant_stream(mut self, enabled: bool) -> Self {
        self.assistant_stream = enabled;
        self
    }

    pub fn with_assistant_retry(mut self, enabled: bool) -> Self {
        self.assistant_retry = enabled;
        self
    }

    pub fn with_assistant_model_params(mut self, enabled: bool) -> Self {
        self.assistant_model_params = enabled;
        self
    }

    pub fn with_assistant_tool_results(mut self, enabled: bool) -> Self {
        self.assistant_tool_results = enabled;
        self
    }

    pub fn with_assistant_policy(mut self, enabled: bool) -> Self {
        self.assistant_policy = enabled;
        self
    }

    pub fn with_assistant_surface(mut self, enabled: bool) -> Self {
        self.assistant_surface = enabled;
        self
    }

    pub fn with_workspace_read(mut self, enabled: bool) -> Self {
        self.workspace_read = enabled;
        self
    }

    pub fn with_browser_control_origins(
        mut self,
        origins: impl IntoIterator<Item = String>,
    ) -> Self {
        self.browser_control_origins = origins.into_iter().collect();
        self
    }

    pub fn with_browser_external_origins(
        mut self,
        origins: impl IntoIterator<Item = String>,
    ) -> Self {
        self.browser_external_origins = origins.into_iter().collect();
        self
    }

    pub fn with_browser_signin_origins(
        mut self,
        origins: impl IntoIterator<Item = String>,
    ) -> Self {
        self.browser_signin_origins = origins.into_iter().collect();
        self
    }

    pub fn with_browser_attach(mut self, enabled: bool) -> Self {
        self.browser_attach = enabled;
        self
    }

    pub fn with_browser_capture(mut self, enabled: bool) -> Self {
        self.browser_capture = enabled;
        self
    }

    pub fn with_loopback(mut self, enabled: bool) -> Self {
        self.loopback = enabled;
        self
    }

    pub fn network_origins(&self) -> &BTreeSet<String> {
        &self.network_origins
    }

    pub fn loopback(&self) -> bool {
        self.loopback
    }

    pub fn node_read(&self) -> bool {
        self.node_read
    }

    pub fn node_status(&self) -> bool {
        self.node_status
    }

    pub fn node_output(&self) -> bool {
        self.node_output
    }

    pub fn node_write(&self) -> bool {
        self.node_write
    }

    pub fn storage(&self) -> bool {
        self.storage
    }

    pub fn assistant_prompt(&self) -> bool {
        self.assistant_prompt
    }

    pub fn assistant_prompt_replace(&self) -> bool {
        self.assistant_prompt_replace
    }

    pub fn assistant_input(&self) -> bool {
        self.assistant_input
    }

    pub fn assistant_observe(&self) -> bool {
        self.assistant_observe
    }

    pub fn assistant_tools(&self) -> bool {
        self.assistant_tools
    }

    pub fn assistant_commands(&self) -> bool {
        self.assistant_commands
    }

    pub fn assistant_step(&self) -> bool {
        self.assistant_step
    }

    pub fn assistant_request_view(&self) -> bool {
        self.assistant_request_view
    }

    pub fn assistant_history(&self) -> bool {
        self.assistant_history
    }

    pub fn assistant_stream(&self) -> bool {
        self.assistant_stream
    }

    pub fn assistant_retry(&self) -> bool {
        self.assistant_retry
    }

    pub fn assistant_model_params(&self) -> bool {
        self.assistant_model_params
    }

    pub fn assistant_tool_results(&self) -> bool {
        self.assistant_tool_results
    }

    pub fn assistant_policy(&self) -> bool {
        self.assistant_policy
    }

    pub fn assistant_surface(&self) -> bool {
        self.assistant_surface
    }

    pub fn workspace_read(&self) -> bool {
        self.workspace_read
    }

    pub fn browser_control_origins(&self) -> &BTreeSet<String> {
        &self.browser_control_origins
    }

    pub fn browser_external_origins(&self) -> &BTreeSet<String> {
        &self.browser_external_origins
    }

    pub fn browser_signin_origins(&self) -> &BTreeSet<String> {
        &self.browser_signin_origins
    }

    pub fn browser_attach(&self) -> bool {
        self.browser_attach
    }

    pub fn browser_capture(&self) -> bool {
        self.browser_capture
    }

    pub fn lines(&self) -> Vec<PermissionLine> {
        let mut lines: Vec<PermissionLine> = self
            .network_origins
            .iter()
            .cloned()
            .map(PermissionLine::NetworkOrigin)
            .collect();
        if self.node_read {
            lines.push(PermissionLine::NodeRead);
        }
        if self.node_status {
            lines.push(PermissionLine::NodeStatus);
        }
        if self.node_output {
            lines.push(PermissionLine::NodeOutput);
        }
        if self.node_write {
            lines.push(PermissionLine::NodeWrite);
        }
        if self.storage {
            lines.push(PermissionLine::Storage);
        }
        if self.assistant_prompt {
            lines.push(PermissionLine::AssistantPrompt);
        }
        if self.assistant_prompt_replace {
            lines.push(PermissionLine::AssistantPromptReplace);
        }
        if self.assistant_input {
            lines.push(PermissionLine::AssistantInput);
        }
        if self.assistant_observe {
            lines.push(PermissionLine::AssistantObserve);
        }
        if self.assistant_tools {
            lines.push(PermissionLine::AssistantTools);
        }
        if self.assistant_commands {
            lines.push(PermissionLine::AssistantCommands);
        }
        if self.assistant_step {
            lines.push(PermissionLine::AssistantStep);
        }
        if self.assistant_request_view {
            lines.push(PermissionLine::AssistantRequestView);
        }
        if self.assistant_history {
            lines.push(PermissionLine::AssistantHistory);
        }
        if self.assistant_stream {
            lines.push(PermissionLine::AssistantStream);
        }
        if self.assistant_retry {
            lines.push(PermissionLine::AssistantRetry);
        }
        if self.assistant_model_params {
            lines.push(PermissionLine::AssistantModelParams);
        }
        if self.assistant_tool_results {
            lines.push(PermissionLine::AssistantToolResults);
        }
        if self.assistant_policy {
            lines.push(PermissionLine::AssistantPolicy);
        }
        if self.assistant_surface {
            lines.push(PermissionLine::AssistantSurface);
        }
        if self.workspace_read {
            lines.push(PermissionLine::WorkspaceRead);
        }
        lines.extend(
            self.browser_control_origins
                .iter()
                .cloned()
                .map(PermissionLine::BrowserControlOrigin),
        );
        lines.extend(
            self.browser_external_origins
                .iter()
                .cloned()
                .map(PermissionLine::BrowserExternalOrigin),
        );
        lines.extend(
            self.browser_signin_origins
                .iter()
                .cloned()
                .map(PermissionLine::BrowserSigninOrigin),
        );
        if self.browser_attach {
            lines.push(PermissionLine::BrowserAttach);
        }
        if self.browser_capture {
            lines.push(PermissionLine::BrowserCapture);
        }
        if self.loopback {
            lines.push(PermissionLine::Loopback);
        }
        lines
    }

    pub fn is_empty(&self) -> bool {
        self.network_origins.is_empty()
            && !self.node_read
            && !self.node_status
            && !self.node_output
            && !self.node_write
            && !self.storage
            && !self.assistant_prompt
            && !self.assistant_prompt_replace
            && !self.assistant_input
            && !self.assistant_observe
            && !self.assistant_tools
            && !self.assistant_commands
            && !self.assistant_step
            && !self.assistant_request_view
            && !self.assistant_history
            && !self.assistant_stream
            && !self.assistant_retry
            && !self.assistant_model_params
            && !self.assistant_tool_results
            && !self.assistant_policy
            && !self.assistant_surface
            && !self.workspace_read
            && self.browser_control_origins.is_empty()
            && self.browser_external_origins.is_empty()
            && self.browser_signin_origins.is_empty()
            && !self.browser_attach
            && !self.browser_capture
            && !self.loopback
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PermissionGrants {
    network_origins: BTreeSet<String>,
    node_read: bool,
    node_status: bool,
    node_output: bool,
    node_write: bool,
    storage: bool,
    assistant_prompt: bool,
    assistant_prompt_replace: bool,
    assistant_input: bool,
    assistant_observe: bool,
    assistant_tools: bool,
    assistant_commands: bool,
    assistant_step: bool,
    assistant_request_view: bool,
    assistant_history: bool,
    assistant_stream: bool,
    assistant_retry: bool,
    assistant_model_params: bool,
    assistant_tool_results: bool,
    assistant_policy: bool,
    assistant_surface: bool,
    workspace_read: bool,
    browser_control_origins: BTreeSet<String>,
    browser_external_origins: BTreeSet<String>,
    browser_signin_origins: BTreeSet<String>,
    browser_attach: bool,
    browser_capture: bool,
    loopback: bool,
}

impl PermissionGrants {
    pub fn approve_all(declared: &PermissionSet) -> Self {
        Self {
            network_origins: declared.network_origins.clone(),
            node_read: declared.node_read,
            node_status: declared.node_status,
            node_output: declared.node_output,
            node_write: declared.node_write,
            storage: declared.storage,
            assistant_prompt: declared.assistant_prompt,
            assistant_prompt_replace: declared.assistant_prompt_replace,
            assistant_input: declared.assistant_input,
            assistant_observe: declared.assistant_observe,
            assistant_tools: declared.assistant_tools,
            assistant_commands: declared.assistant_commands,
            assistant_step: declared.assistant_step,
            assistant_request_view: declared.assistant_request_view,
            assistant_history: declared.assistant_history,
            assistant_stream: declared.assistant_stream,
            assistant_retry: declared.assistant_retry,
            assistant_model_params: declared.assistant_model_params,
            assistant_tool_results: declared.assistant_tool_results,
            assistant_policy: declared.assistant_policy,
            assistant_surface: declared.assistant_surface,
            workspace_read: declared.workspace_read,
            browser_control_origins: declared.browser_control_origins.clone(),
            browser_external_origins: declared.browser_external_origins.clone(),
            browser_signin_origins: declared.browser_signin_origins.clone(),
            browser_attach: declared.browser_attach,
            browser_capture: declared.browser_capture,
            loopback: declared.loopback,
        }
    }

    pub fn intersect(&self, declared: &PermissionSet) -> Self {
        Self {
            network_origins: self
                .network_origins
                .intersection(&declared.network_origins)
                .cloned()
                .collect(),
            node_read: self.node_read && declared.node_read,
            node_status: self.node_status && declared.node_status,
            node_output: self.node_output && declared.node_output,
            node_write: self.node_write && declared.node_write,
            storage: self.storage && declared.storage,
            assistant_prompt: self.assistant_prompt && declared.assistant_prompt,
            assistant_prompt_replace: self.assistant_prompt_replace && declared.assistant_prompt_replace,
            assistant_input: self.assistant_input && declared.assistant_input,
            assistant_observe: self.assistant_observe && declared.assistant_observe,
            assistant_tools: self.assistant_tools && declared.assistant_tools,
            assistant_commands: self.assistant_commands && declared.assistant_commands,
            assistant_step: self.assistant_step && declared.assistant_step,
            assistant_request_view: self.assistant_request_view
                && declared.assistant_request_view,
            assistant_history: self.assistant_history && declared.assistant_history,
            assistant_stream: self.assistant_stream && declared.assistant_stream,
            assistant_retry: self.assistant_retry && declared.assistant_retry,
            assistant_model_params: self.assistant_model_params && declared.assistant_model_params,
            assistant_tool_results: self.assistant_tool_results && declared.assistant_tool_results,
            assistant_policy: self.assistant_policy && declared.assistant_policy,
            assistant_surface: self.assistant_surface && declared.assistant_surface,
            workspace_read: self.workspace_read && declared.workspace_read,
            browser_control_origins: self
                .browser_control_origins
                .intersection(&declared.browser_control_origins)
                .cloned()
                .collect(),
            browser_external_origins: self
                .browser_external_origins
                .intersection(&declared.browser_external_origins)
                .cloned()
                .collect(),
            browser_signin_origins: self
                .browser_signin_origins
                .intersection(&declared.browser_signin_origins)
                .cloned()
                .collect(),
            browser_attach: self.browser_attach && declared.browser_attach,
            browser_capture: self.browser_capture && declared.browser_capture,
            loopback: self.loopback && declared.loopback,
        }
    }

    pub fn with_network_origins(mut self, origins: impl IntoIterator<Item = String>) -> Self {
        self.network_origins = origins.into_iter().collect();
        self
    }

    pub fn with_node_read(mut self, enabled: bool) -> Self {
        self.node_read = enabled;
        self
    }

    pub fn with_node_status(mut self, enabled: bool) -> Self {
        self.node_status = enabled;
        self
    }

    pub fn with_node_output(mut self, enabled: bool) -> Self {
        self.node_output = enabled;
        self
    }

    pub fn with_node_write(mut self, enabled: bool) -> Self {
        self.node_write = enabled;
        self
    }

    pub fn with_storage(mut self, enabled: bool) -> Self {
        self.storage = enabled;
        self
    }

    pub fn with_assistant_prompt(mut self, enabled: bool) -> Self {
        self.assistant_prompt = enabled;
        self
    }

    pub fn with_assistant_prompt_replace(mut self, enabled: bool) -> Self {
        self.assistant_prompt_replace = enabled;
        self
    }

    pub fn with_assistant_input(mut self, enabled: bool) -> Self {
        self.assistant_input = enabled;
        self
    }

    pub fn with_assistant_observe(mut self, enabled: bool) -> Self {
        self.assistant_observe = enabled;
        self
    }

    pub fn with_assistant_tools(mut self, enabled: bool) -> Self {
        self.assistant_tools = enabled;
        self
    }

    pub fn with_assistant_commands(mut self, enabled: bool) -> Self {
        self.assistant_commands = enabled;
        self
    }

    pub fn with_assistant_step(mut self, enabled: bool) -> Self {
        self.assistant_step = enabled;
        self
    }

    pub fn with_assistant_request_view(mut self, enabled: bool) -> Self {
        self.assistant_request_view = enabled;
        self
    }

    pub fn with_assistant_history(mut self, enabled: bool) -> Self {
        self.assistant_history = enabled;
        self
    }

    pub fn with_assistant_stream(mut self, enabled: bool) -> Self {
        self.assistant_stream = enabled;
        self
    }

    pub fn with_assistant_retry(mut self, enabled: bool) -> Self {
        self.assistant_retry = enabled;
        self
    }

    pub fn with_assistant_model_params(mut self, enabled: bool) -> Self {
        self.assistant_model_params = enabled;
        self
    }

    pub fn with_assistant_tool_results(mut self, enabled: bool) -> Self {
        self.assistant_tool_results = enabled;
        self
    }

    pub fn with_assistant_policy(mut self, enabled: bool) -> Self {
        self.assistant_policy = enabled;
        self
    }

    pub fn with_assistant_surface(mut self, enabled: bool) -> Self {
        self.assistant_surface = enabled;
        self
    }

    pub fn with_workspace_read(mut self, enabled: bool) -> Self {
        self.workspace_read = enabled;
        self
    }

    pub fn with_browser_control_origins(
        mut self,
        origins: impl IntoIterator<Item = String>,
    ) -> Self {
        self.browser_control_origins = origins.into_iter().collect();
        self
    }

    pub fn with_browser_external_origins(
        mut self,
        origins: impl IntoIterator<Item = String>,
    ) -> Self {
        self.browser_external_origins = origins.into_iter().collect();
        self
    }

    pub fn with_browser_signin_origins(
        mut self,
        origins: impl IntoIterator<Item = String>,
    ) -> Self {
        self.browser_signin_origins = origins.into_iter().collect();
        self
    }

    pub fn with_browser_attach(mut self, enabled: bool) -> Self {
        self.browser_attach = enabled;
        self
    }

    pub fn with_browser_capture(mut self, enabled: bool) -> Self {
        self.browser_capture = enabled;
        self
    }

    pub fn with_loopback(mut self, enabled: bool) -> Self {
        self.loopback = enabled;
        self
    }

    pub fn permits_origin(&self, canonical_origin: &str) -> bool {
        self.network_origins.contains(canonical_origin)
    }

    pub fn permits_loopback(&self) -> bool {
        self.loopback
    }

    pub fn network_origins(&self) -> &BTreeSet<String> {
        &self.network_origins
    }

    pub fn browser_control_origins(&self) -> &BTreeSet<String> {
        &self.browser_control_origins
    }

    pub fn browser_external_origins(&self) -> &BTreeSet<String> {
        &self.browser_external_origins
    }

    pub fn browser_signin_origins(&self) -> &BTreeSet<String> {
        &self.browser_signin_origins
    }

    pub fn allows_node_read(&self, _media_type: PluginMediaType) -> bool {
        self.node_read
    }

    pub fn allows_node_status(&self, _media_type: PluginMediaType) -> bool {
        self.node_status
    }

    pub fn allows_node_write(&self, _media_type: PluginMediaType) -> bool {
        self.node_write
    }

    pub fn node_read(&self) -> bool {
        self.node_read
    }

    pub fn node_status(&self) -> bool {
        self.node_status
    }

    pub fn node_output(&self) -> bool {
        self.node_output
    }

    pub fn node_write(&self) -> bool {
        self.node_write
    }

    pub fn storage(&self) -> bool {
        self.storage
    }

    pub fn assistant_prompt(&self) -> bool {
        self.assistant_prompt
    }

    pub fn assistant_prompt_replace(&self) -> bool {
        self.assistant_prompt_replace
    }

    pub fn assistant_input(&self) -> bool {
        self.assistant_input
    }

    pub fn assistant_observe(&self) -> bool {
        self.assistant_observe
    }

    pub fn assistant_tools(&self) -> bool {
        self.assistant_tools
    }

    pub fn assistant_commands(&self) -> bool {
        self.assistant_commands
    }

    pub fn assistant_step(&self) -> bool {
        self.assistant_step
    }

    pub fn assistant_request_view(&self) -> bool {
        self.assistant_request_view
    }

    pub fn assistant_history(&self) -> bool {
        self.assistant_history
    }

    pub fn assistant_stream(&self) -> bool {
        self.assistant_stream
    }

    pub fn assistant_retry(&self) -> bool {
        self.assistant_retry
    }

    pub fn assistant_model_params(&self) -> bool {
        self.assistant_model_params
    }

    pub fn assistant_tool_results(&self) -> bool {
        self.assistant_tool_results
    }

    pub fn assistant_policy(&self) -> bool {
        self.assistant_policy
    }

    pub fn assistant_surface(&self) -> bool {
        self.assistant_surface
    }

    pub fn workspace_read(&self) -> bool {
        self.workspace_read
    }

    pub fn browser_attach(&self) -> bool {
        self.browser_attach
    }

    pub fn browser_capture(&self) -> bool {
        self.browser_capture
    }

    pub fn lines(&self) -> Vec<PermissionLine> {
        let mut lines: Vec<PermissionLine> = self
            .network_origins
            .iter()
            .cloned()
            .map(PermissionLine::NetworkOrigin)
            .collect();
        if self.node_read {
            lines.push(PermissionLine::NodeRead);
        }
        if self.node_status {
            lines.push(PermissionLine::NodeStatus);
        }
        if self.node_output {
            lines.push(PermissionLine::NodeOutput);
        }
        if self.node_write {
            lines.push(PermissionLine::NodeWrite);
        }
        if self.storage {
            lines.push(PermissionLine::Storage);
        }
        if self.assistant_prompt {
            lines.push(PermissionLine::AssistantPrompt);
        }
        if self.assistant_prompt_replace {
            lines.push(PermissionLine::AssistantPromptReplace);
        }
        if self.assistant_input {
            lines.push(PermissionLine::AssistantInput);
        }
        if self.assistant_observe {
            lines.push(PermissionLine::AssistantObserve);
        }
        if self.assistant_tools {
            lines.push(PermissionLine::AssistantTools);
        }
        if self.assistant_commands {
            lines.push(PermissionLine::AssistantCommands);
        }
        if self.assistant_step {
            lines.push(PermissionLine::AssistantStep);
        }
        if self.assistant_request_view {
            lines.push(PermissionLine::AssistantRequestView);
        }
        if self.assistant_history {
            lines.push(PermissionLine::AssistantHistory);
        }
        if self.assistant_stream {
            lines.push(PermissionLine::AssistantStream);
        }
        if self.assistant_retry {
            lines.push(PermissionLine::AssistantRetry);
        }
        if self.assistant_model_params {
            lines.push(PermissionLine::AssistantModelParams);
        }
        if self.assistant_tool_results {
            lines.push(PermissionLine::AssistantToolResults);
        }
        if self.assistant_policy {
            lines.push(PermissionLine::AssistantPolicy);
        }
        if self.assistant_surface {
            lines.push(PermissionLine::AssistantSurface);
        }
        if self.workspace_read {
            lines.push(PermissionLine::WorkspaceRead);
        }
        lines.extend(
            self.browser_control_origins
                .iter()
                .cloned()
                .map(PermissionLine::BrowserControlOrigin),
        );
        lines.extend(
            self.browser_external_origins
                .iter()
                .cloned()
                .map(PermissionLine::BrowserExternalOrigin),
        );
        lines.extend(
            self.browser_signin_origins
                .iter()
                .cloned()
                .map(PermissionLine::BrowserSigninOrigin),
        );
        if self.browser_attach {
            lines.push(PermissionLine::BrowserAttach);
        }
        if self.browser_capture {
            lines.push(PermissionLine::BrowserCapture);
        }
        if self.loopback {
            lines.push(PermissionLine::Loopback);
        }
        lines
    }

    pub fn is_empty(&self) -> bool {
        self.network_origins.is_empty()
            && !self.node_read
            && !self.node_status
            && !self.node_output
            && !self.node_write
            && !self.storage
            && !self.assistant_prompt
            && !self.assistant_prompt_replace
            && !self.assistant_input
            && !self.assistant_observe
            && !self.assistant_tools
            && !self.assistant_commands
            && !self.assistant_step
            && !self.assistant_request_view
            && !self.assistant_history
            && !self.assistant_stream
            && !self.assistant_retry
            && !self.assistant_model_params
            && !self.assistant_tool_results
            && !self.assistant_policy
            && !self.assistant_surface
            && !self.workspace_read
            && self.browser_control_origins.is_empty()
            && self.browser_external_origins.is_empty()
            && self.browser_signin_origins.is_empty()
            && !self.browser_attach
            && !self.browser_capture
            && !self.loopback
    }

    pub fn canonical_permissions(&self) -> Vec<String> {
        self.lines()
            .into_iter()
            .map(|line| match line {
                PermissionLine::NetworkOrigin(origin) => format!("network_origin:{origin}"),
                PermissionLine::NodeRead => "node_read".to_owned(),
                PermissionLine::NodeStatus => "node_status".to_owned(),
                PermissionLine::NodeOutput => "node_output".to_owned(),
                PermissionLine::NodeWrite => "node_write".to_owned(),
                PermissionLine::Storage => "storage".to_owned(),
                PermissionLine::AssistantPrompt => "assistant_prompt".to_owned(),
                PermissionLine::AssistantPromptReplace => "assistant_prompt_replace".to_owned(),
                PermissionLine::AssistantInput => "assistant_input".to_owned(),
                PermissionLine::AssistantObserve => "assistant_observe".to_owned(),
                PermissionLine::AssistantTools => "assistant_tools".to_owned(),
                PermissionLine::AssistantCommands => "assistant_commands".to_owned(),
                PermissionLine::AssistantStep => "assistant_step".to_owned(),
                PermissionLine::AssistantRequestView => "assistant_request_view".to_owned(),
                PermissionLine::AssistantHistory => "assistant_history".to_owned(),
                PermissionLine::AssistantStream => "assistant_stream".to_owned(),
                PermissionLine::AssistantRetry => "assistant_retry".to_owned(),
                PermissionLine::AssistantModelParams => "assistant_model_params".to_owned(),
                PermissionLine::AssistantToolResults => "assistant_tool_results".to_owned(),
                PermissionLine::AssistantPolicy => "assistant_policy".to_owned(),
                PermissionLine::AssistantSurface => "assistant_surface".to_owned(),
                PermissionLine::WorkspaceRead => "workspace_read".to_owned(),
                PermissionLine::BrowserControlOrigin(origin) => {
                    format!("browser_control_origin:{origin}")
                }
                PermissionLine::BrowserExternalOrigin(origin) => {
                    format!("browser_external_origin:{origin}")
                }
                PermissionLine::BrowserSigninOrigin(origin) => {
                    format!("browser_signin_origin:{origin}")
                }
                PermissionLine::BrowserAttach => "browser_attach".to_owned(),
                PermissionLine::BrowserCapture => "browser_capture".to_owned(),
                PermissionLine::Loopback => "loopback".to_owned(),
            })
            .collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PermissionLine {
    NetworkOrigin(String),
    NodeRead,
    NodeStatus,
    NodeOutput,
    NodeWrite,
    Storage,
    AssistantPrompt,
    AssistantPromptReplace,
    AssistantInput,
    AssistantObserve,
    AssistantTools,
    AssistantCommands,
    AssistantStep,
    AssistantRequestView,
    AssistantHistory,
    AssistantStream,
    AssistantRetry,
    AssistantModelParams,
    AssistantToolResults,
    AssistantPolicy,
    AssistantSurface,
    WorkspaceRead,
    BrowserControlOrigin(String),
    BrowserExternalOrigin(String),
    BrowserSigninOrigin(String),
    BrowserAttach,
    BrowserCapture,
    Loopback,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum RunScope {
    Main,
    Child,
    Scheduled,
    PromptHelp,
}

impl RunScope {
    pub fn parse(value: &str) -> Result<Self, PluginError> {
        match value {
            "main" => Ok(Self::Main),
            "child" => Ok(Self::Child),
            "scheduled" => Ok(Self::Scheduled),
            "prompt-help" => Ok(Self::PromptHelp),
            _ => Err(invalid_package()),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Main => "main",
            Self::Child => "child",
            Self::Scheduled => "scheduled",
            Self::PromptHelp => "prompt-help",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum RunSource {
    User,
    SubAgent,
    Automation,
}

impl RunSource {
    pub fn parse(value: &str) -> Result<Self, PluginError> {
        match value {
            "user" => Ok(Self::User),
            "sub-agent" => Ok(Self::SubAgent),
            "automation" => Ok(Self::Automation),
            _ => Err(invalid_package()),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::SubAgent => "sub-agent",
            Self::Automation => "automation",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum AssistantContribution {
    Skills,
    Teams,
    Sections,
    ReplaceAll,
    Tools,
    Commands,
    BeforeTurn,
    AfterAssistant,
    Request,
    StreamGate,
    ToolResults,
    Surfaces,
}

impl AssistantContribution {
    pub fn parse(value: &str) -> Result<Self, PluginError> {
        match value {
            "skills" => Ok(Self::Skills),
            "teams" => Ok(Self::Teams),
            "sections" => Ok(Self::Sections),
            "replace-all" => Ok(Self::ReplaceAll),
            "tools" => Ok(Self::Tools),
            "commands" => Ok(Self::Commands),
            "before-turn" => Ok(Self::BeforeTurn),
            "after-assistant" => Ok(Self::AfterAssistant),
            "request" => Ok(Self::Request),
            "stream-gate" => Ok(Self::StreamGate),
            "tool-results" => Ok(Self::ToolResults),
            "surfaces" => Ok(Self::Surfaces),
            _ => Err(invalid_package()),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Skills => "skills",
            Self::Teams => "teams",
            Self::Sections => "sections",
            Self::ReplaceAll => "replace-all",
            Self::Tools => "tools",
            Self::Commands => "commands",
            Self::BeforeTurn => "before-turn",
            Self::AfterAssistant => "after-assistant",
            Self::Request => "request",
            Self::StreamGate => "stream-gate",
            Self::ToolResults => "tool-results",
            Self::Surfaces => "surfaces",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContributionState {
    kind: AssistantContribution,
    authorized: bool,
    enabled: bool,
}

impl ContributionState {
    pub fn new(kind: AssistantContribution, authorized: bool, enabled: bool) -> Self {
        Self {
            kind,
            authorized,
            enabled,
        }
    }

    pub fn kind(&self) -> AssistantContribution {
        self.kind
    }

    pub fn authorized(&self) -> bool {
        self.authorized
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SectionPlacement {
    Prefix,
    Suffix,
    ReplaceAll,
}

impl SectionPlacement {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Prefix => "prefix",
            Self::Suffix => "suffix",
            Self::ReplaceAll => "replace-all",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PromptSection {
    name: String,
    placement: SectionPlacement,
    order: i32,
    text: String,
    interpolate: bool,
    dynamic: bool,
}

impl PromptSection {
    pub fn new(
        name: impl Into<String>,
        placement: SectionPlacement,
        order: i32,
        text: impl Into<String>,
        interpolate: bool,
        dynamic: bool,
    ) -> Self {
        Self {
            name: name.into(),
            placement,
            order,
            text: text.into(),
            interpolate,
            dynamic,
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn placement(&self) -> SectionPlacement {
        self.placement
    }

    pub fn order(&self) -> i32 {
        self.order
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn interpolate(&self) -> bool {
        self.interpolate
    }

    pub fn dynamic(&self) -> bool {
        self.dynamic
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PromptRequest {
    session_id: String,
    scope: RunScope,
    source: RunSource,
    model_id: String,
    sections_revision: u64,
    locale: String,
    section_budget: u32,
    replace_budget: u32,
}

impl PromptRequest {
    #[expect(
        clippy::too_many_arguments,
        reason = "mirrors the WIT prompt-request record"
    )]
    pub fn new(
        session_id: impl Into<String>,
        scope: RunScope,
        source: RunSource,
        model_id: impl Into<String>,
        sections_revision: u64,
        locale: impl Into<String>,
        section_budget: u32,
        replace_budget: u32,
    ) -> Self {
        Self {
            session_id: session_id.into(),
            scope,
            source,
            model_id: model_id.into(),
            sections_revision,
            locale: locale.into(),
            section_budget,
            replace_budget,
        }
    }

    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    pub fn scope(&self) -> RunScope {
        self.scope
    }

    pub fn source(&self) -> RunSource {
        self.source
    }

    pub fn model_id(&self) -> &str {
        &self.model_id
    }

    pub fn sections_revision(&self) -> u64 {
        self.sections_revision
    }

    pub fn locale(&self) -> &str {
        &self.locale
    }

    pub fn section_budget(&self) -> u32 {
        self.section_budget
    }

    pub fn replace_budget(&self) -> u32 {
        self.replace_budget
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeliveryKind {
    Immediate,
    Steer,
    FollowUp,
}

impl DeliveryKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Immediate => "immediate",
            Self::Steer => "steer",
            Self::FollowUp => "follow-up",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TurnInput {
    session_id: String,
    scope: RunScope,
    source: RunSource,
    delivery: DeliveryKind,
    text: String,
    attachment_count: u32,
    locale: String,
}

impl TurnInput {
    pub fn new(
        session_id: impl Into<String>,
        scope: RunScope,
        source: RunSource,
        delivery: DeliveryKind,
        text: impl Into<String>,
        attachment_count: u32,
        locale: impl Into<String>,
    ) -> Self {
        Self {
            session_id: session_id.into(),
            scope,
            source,
            delivery,
            text: text.into(),
            attachment_count,
            locale: locale.into(),
        }
    }

    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    pub fn scope(&self) -> RunScope {
        self.scope
    }

    pub fn source(&self) -> RunSource {
        self.source
    }

    pub fn delivery(&self) -> DeliveryKind {
        self.delivery
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn attachment_count(&self) -> u32 {
        self.attachment_count
    }

    pub fn locale(&self) -> &str {
        &self.locale
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TurnDecision {
    Continue,
    Rewrite(String),
    Reject(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplyOutcome {
    Completed,
    Failed,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AssistantReply {
    session_id: String,
    scope: RunScope,
    source: RunSource,
    outcome: ReplyOutcome,
    text: String,
    tool_names: Vec<String>,
    locale: String,
}

impl AssistantReply {
    #[expect(
        clippy::too_many_arguments,
        reason = "mirrors the WIT assistant-reply record"
    )]
    pub fn new(
        session_id: impl Into<String>,
        scope: RunScope,
        source: RunSource,
        outcome: ReplyOutcome,
        text: impl Into<String>,
        tool_names: Vec<String>,
        locale: impl Into<String>,
    ) -> Self {
        Self {
            session_id: session_id.into(),
            scope,
            source,
            outcome,
            text: text.into(),
            tool_names,
            locale: locale.into(),
        }
    }

    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    pub fn scope(&self) -> RunScope {
        self.scope
    }

    pub fn source(&self) -> RunSource {
        self.source
    }

    pub fn outcome(&self) -> ReplyOutcome {
        self.outcome
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn tool_names(&self) -> &[String] {
        &self.tool_names
    }

    pub fn locale(&self) -> &str {
        &self.locale
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReplyDecision {
    Continue,
    AddContext(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolOutput {
    text: String,
    is_error: bool,
}

impl ToolOutput {
    pub fn new(text: impl Into<String>, is_error: bool) -> Self {
        Self {
            text: text.into(),
            is_error,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn is_error(&self) -> bool {
        self.is_error
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandResult {
    None,
    InsertText(String),
    Toast(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssistantFailurePolicy {
    Skip,
    Block,
}

impl AssistantFailurePolicy {
    pub fn parse(value: &str) -> Result<Self, PluginError> {
        match value {
            "skip" => Ok(Self::Skip),
            "block" => Ok(Self::Block),
            _ => Err(invalid_package()),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Skip => "skip",
            Self::Block => "block",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssistantToolAccess {
    Read,
    Write,
}

impl AssistantToolAccess {
    pub fn parse(value: &str) -> Result<Self, PluginError> {
        match value {
            "read" => Ok(Self::Read),
            "write" => Ok(Self::Write),
            _ => Err(invalid_package()),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Write => "write",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AssistantSurfaceSlot {
    SidebarPage,
    ComposerAccessory,
    MessageAction,
}

impl Default for AssistantSurfaceSlot {
    fn default() -> Self {
        Self::SidebarPage
    }
}

impl AssistantSurfaceSlot {
    pub fn parse(value: &str) -> Result<Self, PluginError> {
        match value {
            "assistant.sidebar-page" => Ok(Self::SidebarPage),
            "assistant.composer-accessory" => Ok(Self::ComposerAccessory),
            "assistant.message-action" => Ok(Self::MessageAction),
            _ => Err(invalid_package()),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::SidebarPage => "assistant.sidebar-page",
            Self::ComposerAccessory => "assistant.composer-accessory",
            Self::MessageAction => "assistant.message-action",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AssistantRequestContribution {
    scopes: BTreeSet<RunScope>,
    timeout_ms: u32,
    on_failure: AssistantFailurePolicy,
    max_context_chars: u32,
    overlay: bool,
}

impl Default for AssistantRequestContribution {
    fn default() -> Self {
        Self {
            scopes: BTreeSet::from([RunScope::Main]),
            timeout_ms: 250,
            on_failure: AssistantFailurePolicy::Skip,
            max_context_chars: 8192,
            overlay: false,
        }
    }
}

impl AssistantRequestContribution {
    pub fn new(
        scopes: BTreeSet<RunScope>,
        timeout_ms: u32,
        on_failure: AssistantFailurePolicy,
        max_context_chars: u32,
        overlay: bool,
    ) -> Self {
        Self {
            scopes,
            timeout_ms,
            on_failure,
            max_context_chars,
            overlay,
        }
    }

    pub fn scopes(&self) -> &BTreeSet<RunScope> {
        &self.scopes
    }

    pub fn timeout_ms(&self) -> u32 {
        self.timeout_ms
    }

    pub fn on_failure(&self) -> AssistantFailurePolicy {
        self.on_failure
    }

    pub fn max_context_chars(&self) -> u32 {
        self.max_context_chars
    }

    pub fn overlay(&self) -> bool {
        self.overlay
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AssistantStreamContribution {
    scopes: BTreeSet<RunScope>,
    hold_chars: u32,
    batch_chars: u32,
    call_timeout_ms: u32,
    max_hold_ms: u32,
    on_failure: AssistantFailurePolicy,
    max_retries: u32,
    max_retries_per_turn: u32,
}

impl Default for AssistantStreamContribution {
    fn default() -> Self {
        Self {
            scopes: BTreeSet::from([RunScope::Main]),
            hold_chars: 1024,
            batch_chars: 64,
            call_timeout_ms: 200,
            max_hold_ms: 3000,
            on_failure: AssistantFailurePolicy::Skip,
            max_retries: 0,
            max_retries_per_turn: 0,
        }
    }
}

impl AssistantStreamContribution {
    #[expect(
        clippy::too_many_arguments,
        reason = "mirrors the WIT 1.5 stream contribution fields"
    )]
    pub fn new(
        scopes: BTreeSet<RunScope>,
        hold_chars: u32,
        batch_chars: u32,
        call_timeout_ms: u32,
        max_hold_ms: u32,
        on_failure: AssistantFailurePolicy,
        max_retries: u32,
        max_retries_per_turn: u32,
    ) -> Self {
        Self {
            scopes,
            hold_chars,
            batch_chars,
            call_timeout_ms,
            max_hold_ms,
            on_failure,
            max_retries,
            max_retries_per_turn,
        }
    }

    pub fn scopes(&self) -> &BTreeSet<RunScope> {
        &self.scopes
    }

    pub fn hold_chars(&self) -> u32 {
        self.hold_chars
    }

    pub fn batch_chars(&self) -> u32 {
        self.batch_chars
    }

    pub fn call_timeout_ms(&self) -> u32 {
        self.call_timeout_ms
    }

    pub fn max_hold_ms(&self) -> u32 {
        self.max_hold_ms
    }

    pub fn on_failure(&self) -> AssistantFailurePolicy {
        self.on_failure
    }

    pub fn max_retries(&self) -> u32 {
        self.max_retries
    }

    pub fn max_retries_per_turn(&self) -> u32 {
        self.max_retries_per_turn
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AssistantToolResultsContribution {
    scopes: BTreeSet<RunScope>,
    timeout_ms: u32,
    on_failure: AssistantFailurePolicy,
}

impl Default for AssistantToolResultsContribution {
    fn default() -> Self {
        Self {
            scopes: BTreeSet::from([RunScope::Main]),
            timeout_ms: 500,
            on_failure: AssistantFailurePolicy::Skip,
        }
    }
}

impl AssistantToolResultsContribution {
    pub fn new(
        scopes: BTreeSet<RunScope>,
        timeout_ms: u32,
        on_failure: AssistantFailurePolicy,
    ) -> Self {
        Self {
            scopes,
            timeout_ms,
            on_failure,
        }
    }

    pub fn scopes(&self) -> &BTreeSet<RunScope> {
        &self.scopes
    }

    pub fn timeout_ms(&self) -> u32 {
        self.timeout_ms
    }

    pub fn on_failure(&self) -> AssistantFailurePolicy {
        self.on_failure
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AssistantSurfaceContribution {
    id: String,
    slot: AssistantSurfaceSlot,
    title_key: String,
    scopes: BTreeSet<RunScope>,
}

impl AssistantSurfaceContribution {
    pub fn new(
        id: impl Into<String>,
        slot: AssistantSurfaceSlot,
        title_key: impl Into<String>,
        scopes: BTreeSet<RunScope>,
    ) -> Self {
        Self {
            id: id.into(),
            slot,
            title_key: title_key.into(),
            scopes,
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn slot(&self) -> AssistantSurfaceSlot {
        self.slot
    }

    pub fn title_key(&self) -> &str {
        &self.title_key
    }

    pub fn scopes(&self) -> &BTreeSet<RunScope> {
        &self.scopes
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AssistantSectionsContribution {
    scopes: BTreeSet<RunScope>,
    on_failure: AssistantFailurePolicy,
    timeout_secs: u32,
    timeout_ms: Option<u32>,
    replace_all: bool,
}

impl AssistantSectionsContribution {
    pub fn new(
        scopes: BTreeSet<RunScope>,
        on_failure: AssistantFailurePolicy,
        timeout_secs: u32,
        replace_all: bool,
    ) -> Self {
        Self {
            scopes,
            on_failure,
            timeout_secs,
            timeout_ms: None,
            replace_all,
        }
    }

    pub fn with_timeout_ms(mut self, timeout_ms: u32) -> Self {
        self.timeout_ms = Some(timeout_ms);
        self
    }

    pub fn scopes(&self) -> &BTreeSet<RunScope> {
        &self.scopes
    }

    pub fn on_failure(&self) -> AssistantFailurePolicy {
        self.on_failure
    }

    pub fn timeout_secs(&self) -> u32 {
        self.timeout_secs
    }

    pub fn timeout_ms(&self) -> Option<u32> {
        self.timeout_ms
    }

    pub fn replace_all(&self) -> bool {
        self.replace_all
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AssistantBeforeTurnContribution {
    scopes: BTreeSet<RunScope>,
    on_failure: AssistantFailurePolicy,
    timeout_secs: u32,
}

impl AssistantBeforeTurnContribution {
    pub fn new(
        scopes: BTreeSet<RunScope>,
        on_failure: AssistantFailurePolicy,
        timeout_secs: u32,
    ) -> Self {
        Self {
            scopes,
            on_failure,
            timeout_secs,
        }
    }

    pub fn scopes(&self) -> &BTreeSet<RunScope> {
        &self.scopes
    }

    pub fn on_failure(&self) -> AssistantFailurePolicy {
        self.on_failure
    }

    pub fn timeout_secs(&self) -> u32 {
        self.timeout_secs
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AssistantAfterAssistantContribution {
    scopes: BTreeSet<RunScope>,
    on_failure: AssistantFailurePolicy,
    timeout_secs: u32,
}

impl AssistantAfterAssistantContribution {
    pub fn new(
        scopes: BTreeSet<RunScope>,
        on_failure: AssistantFailurePolicy,
        timeout_secs: u32,
    ) -> Self {
        Self {
            scopes,
            on_failure,
            timeout_secs,
        }
    }

    pub fn scopes(&self) -> &BTreeSet<RunScope> {
        &self.scopes
    }

    pub fn on_failure(&self) -> AssistantFailurePolicy {
        self.on_failure
    }

    pub fn timeout_secs(&self) -> u32 {
        self.timeout_secs
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AssistantToolContribution {
    name: String,
    description_key: String,
    parameters_schema: String,
    access: AssistantToolAccess,
    scopes: BTreeSet<RunScope>,
    timeout_secs: u32,
}

impl AssistantToolContribution {
    pub fn new(
        name: impl Into<String>,
        description_key: impl Into<String>,
        parameters_schema: impl Into<String>,
        access: AssistantToolAccess,
        scopes: BTreeSet<RunScope>,
        timeout_secs: u32,
    ) -> Self {
        Self {
            name: name.into(),
            description_key: description_key.into(),
            parameters_schema: parameters_schema.into(),
            access,
            scopes,
            timeout_secs,
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn description_key(&self) -> &str {
        &self.description_key
    }

    pub fn parameters_schema(&self) -> &str {
        &self.parameters_schema
    }

    pub fn access(&self) -> AssistantToolAccess {
        self.access
    }

    pub fn scopes(&self) -> &BTreeSet<RunScope> {
        &self.scopes
    }

    pub fn timeout_secs(&self) -> u32 {
        self.timeout_secs
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AssistantCommandContribution {
    name: String,
    label_key: String,
    description_key: String,
}

impl AssistantCommandContribution {
    pub fn new(
        name: impl Into<String>,
        label_key: impl Into<String>,
        description_key: impl Into<String>,
    ) -> Self {
        Self {
            name: name.into(),
            label_key: label_key.into(),
            description_key: description_key.into(),
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn label_key(&self) -> &str {
        &self.label_key
    }

    pub fn description_key(&self) -> &str {
        &self.description_key
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AssistantContributions {
    short_name: Option<String>,
    skills: bool,
    teams: bool,
    sections: Option<AssistantSectionsContribution>,
    before_turn: Option<AssistantBeforeTurnContribution>,
    after_assistant: Option<AssistantAfterAssistantContribution>,
    tools: Vec<AssistantToolContribution>,
    commands: Vec<AssistantCommandContribution>,
    request: Option<AssistantRequestContribution>,
    stream: Option<AssistantStreamContribution>,
    tool_results: Option<AssistantToolResultsContribution>,
    surfaces: Vec<AssistantSurfaceContribution>,
}

impl AssistantContributions {
    pub fn with_short_name(mut self, short_name: impl Into<String>) -> Self {
        self.short_name = Some(short_name.into());
        self
    }

    pub fn with_skills(mut self, enabled: bool) -> Self {
        self.skills = enabled;
        self
    }

    pub fn with_teams(mut self, enabled: bool) -> Self {
        self.teams = enabled;
        self
    }

    pub fn with_sections(mut self, sections: AssistantSectionsContribution) -> Self {
        self.sections = Some(sections);
        self
    }

    pub fn with_before_turn(mut self, before_turn: AssistantBeforeTurnContribution) -> Self {
        self.before_turn = Some(before_turn);
        self
    }

    pub fn with_after_assistant(
        mut self,
        after_assistant: AssistantAfterAssistantContribution,
    ) -> Self {
        self.after_assistant = Some(after_assistant);
        self
    }

    pub fn with_tools(mut self, tools: Vec<AssistantToolContribution>) -> Self {
        self.tools = tools;
        self
    }

    pub fn with_commands(mut self, commands: Vec<AssistantCommandContribution>) -> Self {
        self.commands = commands;
        self
    }

    pub fn with_request(mut self, request: AssistantRequestContribution) -> Self {
        self.request = Some(request);
        self
    }

    pub fn with_stream(mut self, stream: AssistantStreamContribution) -> Self {
        self.stream = Some(stream);
        self
    }

    pub fn with_tool_results(mut self, tool_results: AssistantToolResultsContribution) -> Self {
        self.tool_results = Some(tool_results);
        self
    }

    pub fn with_surfaces(mut self, surfaces: Vec<AssistantSurfaceContribution>) -> Self {
        self.surfaces = surfaces;
        self
    }

    pub fn short_name(&self) -> Option<&str> {
        self.short_name.as_deref()
    }

    pub fn skills(&self) -> bool {
        self.skills
    }

    pub fn teams(&self) -> bool {
        self.teams
    }

    pub fn sections(&self) -> Option<&AssistantSectionsContribution> {
        self.sections.as_ref()
    }

    pub fn before_turn(&self) -> Option<&AssistantBeforeTurnContribution> {
        self.before_turn.as_ref()
    }

    pub fn after_assistant(&self) -> Option<&AssistantAfterAssistantContribution> {
        self.after_assistant.as_ref()
    }

    pub fn tools(&self) -> &[AssistantToolContribution] {
        &self.tools
    }

    pub fn commands(&self) -> &[AssistantCommandContribution] {
        &self.commands
    }

    pub fn request(&self) -> Option<&AssistantRequestContribution> {
        self.request.as_ref()
    }

    pub fn stream(&self) -> Option<&AssistantStreamContribution> {
        self.stream.as_ref()
    }

    pub fn tool_results(&self) -> Option<&AssistantToolResultsContribution> {
        self.tool_results.as_ref()
    }

    pub fn surfaces(&self) -> &[AssistantSurfaceContribution] {
        &self.surfaces
    }

    pub fn is_empty(&self) -> bool {
        self.short_name.is_none()
            && !self.skills
            && !self.teams
            && self.sections.is_none()
            && self.before_turn.is_none()
            && self.after_assistant.is_none()
            && self.tools.is_empty()
            && self.commands.is_empty()
            && self.request.is_none()
            && self.stream.is_none()
            && self.tool_results.is_none()
            && self.surfaces.is_empty()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Contributions {
    settings_page: bool,
    node_actions: Vec<NodeActionContribution>,
    media_providers: Vec<MediaProviderContribution>,
    assistant: AssistantContributions,
}

impl Contributions {
    pub fn with_settings_page(mut self, enabled: bool) -> Self {
        self.settings_page = enabled;
        self
    }

    pub fn with_node_actions(mut self, node_actions: Vec<NodeActionContribution>) -> Self {
        self.node_actions = node_actions;
        self
    }

    pub fn with_media_providers(mut self, media_providers: Vec<MediaProviderContribution>) -> Self {
        self.media_providers = media_providers;
        self
    }

    pub fn with_assistant(mut self, assistant: AssistantContributions) -> Self {
        self.assistant = assistant;
        self
    }

    pub fn settings_page(&self) -> bool {
        self.settings_page
    }

    pub fn node_actions(&self) -> &[NodeActionContribution] {
        &self.node_actions
    }

    pub fn media_providers(&self) -> &[MediaProviderContribution] {
        &self.media_providers
    }

    pub fn assistant(&self) -> &AssistantContributions {
        &self.assistant
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct NodeActionContribution {
    id: String,
    label_key: String,
    node_types: BTreeSet<PluginMediaType>,
}

impl NodeActionContribution {
    pub fn new(
        id: impl Into<String>,
        label_key: impl Into<String>,
        node_types: BTreeSet<PluginMediaType>,
    ) -> Self {
        Self {
            id: id.into(),
            label_key: label_key.into(),
            node_types,
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn label_key(&self) -> &str {
        &self.label_key
    }

    pub fn node_types(&self) -> &BTreeSet<PluginMediaType> {
        &self.node_types
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MediaProviderContribution {
    id: String,
}

impl MediaProviderContribution {
    pub fn new(id: impl Into<String>) -> Self {
        Self { id: id.into() }
    }

    pub fn id(&self) -> &str {
        &self.id
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PluginManifest {
    schema_version: u32,
    id: PluginId,
    name: String,
    version: semver::Version,
    world: PluginWorld,
    wit_version: semver::Version,
    permissions: PermissionSet,
    contributions: Contributions,
    config_fields: BTreeMap<String, ConfigField>,
}

impl PluginManifest {
    pub fn builder(
        schema_version: u32,
        id: PluginId,
        name: impl Into<String>,
        version: semver::Version,
        world: PluginWorld,
        wit_version: semver::Version,
    ) -> PluginManifestBuilder {
        PluginManifestBuilder {
            schema_version,
            id,
            name: name.into(),
            version,
            world,
            wit_version,
            permissions: PermissionSet::default(),
            contributions: Contributions::default(),
            config_fields: BTreeMap::new(),
        }
    }

    pub fn schema_version(&self) -> u32 {
        self.schema_version
    }

    pub fn id(&self) -> &PluginId {
        &self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn version(&self) -> &semver::Version {
        &self.version
    }

    pub fn world(&self) -> PluginWorld {
        self.world
    }

    pub fn wit_version(&self) -> &semver::Version {
        &self.wit_version
    }

    pub fn permissions(&self) -> &PermissionSet {
        &self.permissions
    }

    pub fn contributions(&self) -> &Contributions {
        &self.contributions
    }

    pub fn config_fields(&self) -> &BTreeMap<String, ConfigField> {
        &self.config_fields
    }
}

#[derive(Clone, Debug)]
pub struct PluginManifestBuilder {
    schema_version: u32,
    id: PluginId,
    name: String,
    version: semver::Version,
    world: PluginWorld,
    wit_version: semver::Version,
    permissions: PermissionSet,
    contributions: Contributions,
    config_fields: BTreeMap<String, ConfigField>,
}

impl PluginManifestBuilder {
    pub fn with_permissions(mut self, permissions: PermissionSet) -> Self {
        self.permissions = permissions;
        self
    }

    pub fn with_contributions(mut self, contributions: Contributions) -> Self {
        self.contributions = contributions;
        self
    }

    pub fn with_config_fields(mut self, config_fields: BTreeMap<String, ConfigField>) -> Self {
        self.config_fields = config_fields;
        self
    }

    pub fn build(self) -> PluginManifest {
        PluginManifest {
            schema_version: self.schema_version,
            id: self.id,
            name: self.name,
            version: self.version,
            world: self.world,
            wit_version: self.wit_version,
            permissions: self.permissions,
            contributions: self.contributions,
            config_fields: self.config_fields,
        }
    }
}

#[derive(Clone, Debug)]
pub struct InspectedPackage {
    manifest: PluginManifest,
    digest: PackageDigest,
    archive_bytes: u64,
    unpacked_bytes: u64,
    entry_count: usize,
    abi_checked: bool,
}

impl InspectedPackage {
    pub fn new(
        manifest: PluginManifest,
        digest: PackageDigest,
        archive_bytes: u64,
        unpacked_bytes: u64,
        entry_count: usize,
        abi_checked: bool,
    ) -> Self {
        Self {
            manifest,
            digest,
            archive_bytes,
            unpacked_bytes,
            entry_count,
            abi_checked,
        }
    }

    pub fn manifest(&self) -> &PluginManifest {
        &self.manifest
    }

    pub fn digest(&self) -> &PackageDigest {
        &self.digest
    }

    pub fn archive_bytes(&self) -> u64 {
        self.archive_bytes
    }

    pub fn unpacked_bytes(&self) -> u64 {
        self.unpacked_bytes
    }

    pub fn entry_count(&self) -> usize {
        self.entry_count
    }

    pub fn abi_checked(&self) -> bool {
        self.abi_checked
    }
}

#[derive(Clone, Debug, Default)]
pub struct Localization {
    dictionaries: BTreeMap<String, BTreeMap<String, String>>,
}

impl Localization {
    pub fn insert(&mut self, locale: impl Into<String>, entries: BTreeMap<String, String>) {
        self.dictionaries.insert(locale.into(), entries);
    }

    pub fn translate(&self, locale: &str, key: &str) -> Option<&str> {
        if let Some(value) = self.dictionary_value(locale, key) {
            return Some(value);
        }
        if let Some(base) = locale.split(['-', '_']).next()
            && base != locale
            && let Some(value) = self.dictionary_value(base, key)
        {
            return Some(value);
        }
        self.dictionary_value("en", key)
    }

    pub fn contains_key(&self, locale: &str, key: &str) -> bool {
        self.dictionaries
            .get(locale)
            .is_some_and(|entries| entries.contains_key(key))
    }

    fn dictionary_value(&self, locale: &str, key: &str) -> Option<&str> {
        self.dictionaries
            .get(locale)
            .and_then(|entries| entries.get(key))
            .map(String::as_str)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PluginSummary {
    manifest: PluginManifest,
    digest: PackageDigest,
    generation: PluginGeneration,
    state: PluginState,
}

impl PluginSummary {
    pub fn new(
        manifest: PluginManifest,
        digest: PackageDigest,
        generation: PluginGeneration,
        state: PluginState,
    ) -> Self {
        Self {
            manifest,
            digest,
            generation,
            state,
        }
    }

    pub fn manifest(&self) -> &PluginManifest {
        &self.manifest
    }

    pub fn digest(&self) -> &PackageDigest {
        &self.digest
    }

    pub fn generation(&self) -> PluginGeneration {
        self.generation
    }

    pub fn state(&self) -> PluginState {
        self.state
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProjectScope {
    project_id: u64,
    epoch: u64,
    read_revision: u64,
}

impl ProjectScope {
    pub fn new(project_id: u64, epoch: u64, read_revision: u64) -> Self {
        Self {
            project_id,
            epoch,
            read_revision,
        }
    }

    pub fn project_id(self) -> u64 {
        self.project_id
    }

    pub fn epoch(self) -> u64 {
        self.epoch
    }

    pub fn read_revision(self) -> u64 {
        self.read_revision
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NodeBinding {
    project_id: u64,
    epoch: u64,
    read_revision: u64,
    canvas_path: String,
    canvas_revision: u64,
    canvas_snapshot_version: u64,
    symbol: String,
    node_revision: String,
    media_type: PluginMediaType,
    action_id: Option<String>,
}

impl NodeBinding {
    pub fn new(
        project: ProjectScope,
        canvas_path: impl Into<String>,
        canvas_revision: u64,
        canvas_snapshot_version: u64,
        symbol: impl Into<String>,
        node_revision: impl Into<String>,
        media_type: PluginMediaType,
    ) -> Self {
        Self {
            project_id: project.project_id(),
            epoch: project.epoch(),
            read_revision: project.read_revision(),
            canvas_path: canvas_path.into(),
            canvas_revision,
            canvas_snapshot_version,
            symbol: symbol.into(),
            node_revision: node_revision.into(),
            media_type,
            action_id: None,
        }
    }

    pub fn with_action(mut self, action_id: impl Into<String>) -> Self {
        self.action_id = Some(action_id.into());
        self
    }

    pub fn project_id(&self) -> u64 {
        self.project_id
    }

    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    pub fn read_revision(&self) -> u64 {
        self.read_revision
    }

    pub fn canvas_path(&self) -> &str {
        &self.canvas_path
    }

    pub fn canvas_revision(&self) -> u64 {
        self.canvas_revision
    }

    pub fn canvas_snapshot_version(&self) -> u64 {
        self.canvas_snapshot_version
    }

    pub fn symbol(&self) -> &str {
        &self.symbol
    }

    pub fn node_revision(&self) -> &str {
        &self.node_revision
    }

    pub fn media_type(&self) -> PluginMediaType {
        self.media_type
    }

    pub fn action_id(&self) -> Option<&str> {
        self.action_id.as_deref()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaBinding {
    id: String,
    media_type: PluginMediaType,
}

impl MediaBinding {
    pub fn new(id: impl Into<String>, media_type: PluginMediaType) -> Self {
        Self {
            id: id.into(),
            media_type,
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn media_type(&self) -> PluginMediaType {
        self.media_type
    }
}

#[derive(Debug)]
pub struct ProviderAuth {
    origin: String,
    path_prefixes: Vec<String>,
    header: String,
    scheme: Option<String>,
    secret: Secret<String>,
}

impl Clone for ProviderAuth {
    fn clone(&self) -> Self {
        Self {
            origin: self.origin.clone(),
            path_prefixes: self.path_prefixes.clone(),
            header: self.header.clone(),
            scheme: self.scheme.clone(),
            secret: Secret::new(self.secret.expose().clone()),
        }
    }
}

impl ProviderAuth {
    pub fn new(
        origin: impl Into<String>,
        path_prefixes: Vec<String>,
        header: impl Into<String>,
        secret: Secret<String>,
    ) -> Self {
        Self {
            origin: origin.into(),
            path_prefixes,
            header: header.into(),
            scheme: None,
            secret,
        }
    }

    pub fn with_scheme(mut self, scheme: impl Into<String>) -> Self {
        self.scheme = Some(scheme.into());
        self
    }

    pub fn origin(&self) -> &str {
        &self.origin
    }

    pub fn path_prefixes(&self) -> &[String] {
        &self.path_prefixes
    }

    pub fn header(&self) -> &str {
        &self.header
    }

    pub fn scheme(&self) -> Option<&str> {
        self.scheme.as_deref()
    }

    pub fn secret(&self) -> &Secret<String> {
        &self.secret
    }
}

#[derive(Clone, Debug, Default)]
pub struct ProviderDispatch {
    started: Arc<AtomicU64>,
    network_failed: Arc<AtomicBool>,
}

impl ProviderDispatch {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn begin(&self) {
        self.started.fetch_add(1, Ordering::Relaxed);
        self.network_failed.store(false, Ordering::Relaxed);
    }

    pub fn retract(&self) {
        self.started.fetch_sub(1, Ordering::Relaxed);
    }

    pub fn record_network_failure(&self) {
        self.network_failed.store(true, Ordering::Relaxed);
    }

    pub fn network_failed(&self) -> bool {
        self.network_failed.load(Ordering::Relaxed)
    }

    pub fn started(&self) -> u64 {
        self.started.load(Ordering::Relaxed)
    }
}

#[derive(Clone)]
pub struct MediaLease {
    binding: MediaBinding,
    mime_type: String,
    bytes: Arc<[u8]>,
}

impl MediaLease {
    pub fn new(
        binding: MediaBinding,
        mime_type: impl Into<String>,
        bytes: impl Into<Arc<[u8]>>,
    ) -> Self {
        Self {
            binding,
            mime_type: mime_type.into(),
            bytes: bytes.into(),
        }
    }

    pub fn binding(&self) -> &MediaBinding {
        &self.binding
    }

    pub fn mime_type(&self) -> &str {
        &self.mime_type
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn bytes_shared(&self) -> Arc<[u8]> {
        Arc::clone(&self.bytes)
    }
}

impl fmt::Debug for MediaLease {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("MediaLease")
            .field("binding", &self.binding)
            .field("mime_type", &self.mime_type)
            .field("bytes", &self.bytes.len())
            .finish()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct MediaLeaseBody {
    mime_type: String,
    bytes: Arc<[u8]>,
}

impl MediaLeaseBody {
    pub fn new(mime_type: impl Into<String>, bytes: impl Into<Arc<[u8]>>) -> Self {
        Self {
            mime_type: mime_type.into(),
            bytes: bytes.into(),
        }
    }

    pub fn mime_type(&self) -> &str {
        &self.mime_type
    }

    pub fn bytes(&self) -> &Arc<[u8]> {
        &self.bytes
    }
}

impl fmt::Debug for MediaLeaseBody {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("MediaLeaseBody")
            .field("mime_type", &self.mime_type)
            .field("bytes", &self.bytes.len())
            .finish()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct StagingFile {
    token: String,
    path: String,
    hash: String,
    bytes: u64,
    media_type: PluginMediaType,
    mime_type: String,
}

impl StagingFile {
    pub fn new(
        token: impl Into<String>,
        path: impl Into<String>,
        hash: impl Into<String>,
        bytes: u64,
        media_type: PluginMediaType,
        mime_type: impl Into<String>,
    ) -> Self {
        Self {
            token: token.into(),
            path: path.into(),
            hash: hash.into(),
            bytes,
            media_type,
            mime_type: mime_type.into(),
        }
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn hash(&self) -> &str {
        &self.hash
    }

    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    pub fn media_type(&self) -> PluginMediaType {
        self.media_type
    }

    pub fn mime_type(&self) -> &str {
        &self.mime_type
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct PluginStagedResponse {
    status: u16,
    headers: Vec<(String, String)>,
    staging: StagingFile,
}

impl PluginStagedResponse {
    pub fn new(status: u16, headers: Vec<(String, String)>, staging: StagingFile) -> Self {
        Self {
            status,
            headers,
            staging,
        }
    }

    pub fn status(&self) -> u16 {
        self.status
    }

    pub fn headers(&self) -> &[(String, String)] {
        &self.headers
    }

    pub fn staging(&self) -> &StagingFile {
        &self.staging
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct NodeReference {
    role: String,
    media: MediaBinding,
    media_type: PluginMediaType,
}

impl NodeReference {
    pub fn new(role: impl Into<String>, media: MediaBinding, media_type: PluginMediaType) -> Self {
        Self {
            role: role.into(),
            media,
            media_type,
        }
    }

    pub fn role(&self) -> &str {
        &self.role
    }

    pub fn media(&self) -> &MediaBinding {
        &self.media
    }

    pub fn media_type(&self) -> PluginMediaType {
        self.media_type
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct NodeInput {
    prompt: String,
    references: Vec<NodeReference>,
}

impl NodeInput {
    pub fn new(prompt: impl Into<String>, references: Vec<NodeReference>) -> Self {
        Self {
            prompt: prompt.into(),
            references,
        }
    }

    pub fn prompt(&self) -> &str {
        &self.prompt
    }

    pub fn references(&self) -> &[NodeReference] {
        &self.references
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PromptSource {
    text: String,
    revision: String,
}

impl PromptSource {
    pub fn new(text: impl Into<String>, revision: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            revision: revision.into(),
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn revision(&self) -> &str {
        &self.revision
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ConfigSnapshot {
    revision: String,
    json: String,
}

impl ConfigSnapshot {
    pub fn new(revision: impl Into<String>, json: impl Into<String>) -> Self {
        Self {
            revision: revision.into(),
            json: json.into(),
        }
    }

    pub fn revision(&self) -> &str {
        &self.revision
    }

    pub fn json(&self) -> &str {
        &self.json
    }
}

pub type ConfigDocument = ConfigSnapshot;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluginHttpMethod {
    Get,
    Post,
    Put,
    Patch,
    Delete,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginHttpRequest {
    method: PluginHttpMethod,
    url: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    media_body: Option<MediaLeaseBody>,
    use_bound_auth: bool,
}

impl PluginHttpRequest {
    pub fn new(method: PluginHttpMethod, url: impl Into<String>) -> Self {
        Self {
            method,
            url: url.into(),
            headers: Vec::new(),
            body: Vec::new(),
            media_body: None,
            use_bound_auth: false,
        }
    }

    pub fn with_header(mut self, name: &str, value: &str) -> Result<Self, PluginError> {
        if !valid_header_name(name) || !valid_header_value(value) {
            return Err(PluginError::new(PluginErrorCode::PermissionDenied));
        }
        self.headers.push((name.to_owned(), value.to_owned()));
        Ok(self)
    }

    pub fn with_body(mut self, body: Vec<u8>) -> Self {
        self.body = body;
        self
    }

    pub fn with_media_body(mut self, body: MediaLeaseBody) -> Self {
        self.media_body = Some(body);
        self
    }

    pub fn with_bound_auth(mut self, enabled: bool) -> Self {
        self.use_bound_auth = enabled;
        self
    }

    pub fn method(&self) -> PluginHttpMethod {
        self.method
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn headers(&self) -> &[(String, String)] {
        &self.headers
    }

    pub fn body(&self) -> &[u8] {
        &self.body
    }

    pub fn media_body(&self) -> Option<&MediaLeaseBody> {
        self.media_body.as_ref()
    }

    pub fn uses_bound_auth(&self) -> bool {
        self.use_bound_auth
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginHttpResponse {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl PluginHttpResponse {
    pub fn new(status: u16, headers: Vec<(String, String)>, body: Vec<u8>) -> Self {
        Self {
            status,
            headers,
            body,
        }
    }

    pub fn status(&self) -> u16 {
        self.status
    }

    pub fn headers(&self) -> &[(String, String)] {
        &self.headers
    }

    pub fn body(&self) -> &[u8] {
        &self.body
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluginInstanceRole {
    Main,
    Hook,
    Runtime,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallPurpose {
    Activate,
    Deactivate,
    RenderSettings,
    SettingsEvent,
    NodeAction,
    HostEvent,
    ProviderBind,
    ProviderGenerate,
    ProviderResume,
    ProviderCancel,
    ProviderPrice,
    ProviderBalance,
    AssistantPrompt,
    AssistantBeforeTurn,
    AssistantAfterReply,
    AssistantPromptLayout,
    AssistantHook,
    AssistantRuntime,
    AssistantTool,
    AssistantCommand,
}

impl CallPurpose {
    pub fn assistant_timeout_bounds(self) -> Option<(Duration, Duration)> {
        match self {
            Self::AssistantPrompt
            | Self::AssistantBeforeTurn
            | Self::AssistantAfterReply
            | Self::AssistantHook => Some((Duration::from_secs(1), Duration::from_secs(15))),
            Self::AssistantPromptLayout | Self::AssistantRuntime => {
                Some((Duration::from_millis(50), Duration::from_millis(2_000)))
            }
            Self::AssistantTool => Some((Duration::from_secs(10), Duration::from_secs(120))),
            Self::Activate
            | Self::Deactivate
            | Self::RenderSettings
            | Self::SettingsEvent
            | Self::NodeAction
            | Self::HostEvent
            | Self::ProviderBind
            | Self::ProviderGenerate
            | Self::ProviderResume
            | Self::ProviderCancel
            | Self::ProviderPrice
            | Self::ProviderBalance
            | Self::AssistantCommand => None,
        }
    }

    pub fn clamp_timeout_override(self, timeout: Duration) -> Option<Duration> {
        let (minimum, maximum) = self.assistant_timeout_bounds()?;
        Some(timeout.clamp(minimum, maximum))
    }
}

#[derive(Debug)]
struct CallDeadlineState {
    deadline: Instant,
    paused: usize,
    paused_at: Option<Instant>,
    extra: Duration,
}

impl CallDeadlineState {
    fn suspended_duration(&self) -> Duration {
        let ongoing = self
            .paused_at
            .map_or(Duration::ZERO, |paused_at| paused_at.elapsed());
        self.extra.saturating_add(ongoing)
    }
}

#[derive(Debug)]
pub(crate) struct CallDeadline {
    started: Instant,
    state: Mutex<CallDeadlineState>,
}

impl CallDeadline {
    pub(crate) fn new(deadline: Instant) -> Self {
        Self {
            started: Instant::now(),
            state: Mutex::new(CallDeadlineState {
                deadline,
                paused: 0,
                paused_at: None,
                extra: Duration::ZERO,
            }),
        }
    }

    fn lock_state(&self) -> std::sync::MutexGuard<'_, CallDeadlineState> {
        match self.state.lock() {
            Ok(state) => state,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    pub(crate) fn current(&self) -> Instant {
        let state = self.lock_state();
        state
            .deadline
            .checked_add(state.suspended_duration())
            .unwrap_or(state.deadline)
    }

    pub(crate) fn suspended_duration(&self) -> Duration {
        self.lock_state().suspended_duration()
    }

    pub(crate) fn effective(&self) -> Option<Instant> {
        let state = self.lock_state();
        if state.paused > 0 {
            return None;
        }
        Some(state.deadline.checked_add(state.extra).unwrap_or(state.deadline))
    }

    pub(crate) fn is_expired(&self) -> bool {
        let state = self.lock_state();
        if state.paused > 0 {
            return false;
        }
        let deadline = state.deadline.checked_add(state.extra).unwrap_or(state.deadline);
        Instant::now() >= deadline
    }

    fn extend_to(&self, deadline: Instant) {
        let mut state = self.lock_state();
        if deadline > state.deadline {
            state.deadline = deadline;
        }
    }

    pub(crate) fn extend_to_budget(&self, budget: Duration) {
        let Some(deadline) = self.started.checked_add(budget) else {
            return;
        };
        self.extend_to(deadline);
    }

    fn suspend(deadline: &Arc<Self>) -> DeadlineSuspensionGuard {
        {
            let mut state = deadline.lock_state();
            if state.paused == 0 {
                state.paused_at = Some(Instant::now());
            }
            state.paused = state.paused.saturating_add(1);
        }
        DeadlineSuspensionGuard {
            deadline: Arc::clone(deadline),
        }
    }

    fn resume(&self) {
        let mut state = self.lock_state();
        if state.paused == 0 {
            return;
        }
        state.paused -= 1;
        if state.paused == 0 {
            let now = Instant::now();
            let started = state.paused_at.take().unwrap_or(now);
            state.extra = state
                .extra
                .saturating_add(now.saturating_duration_since(started));
        }
    }
}

pub struct DeadlineSuspensionGuard {
    deadline: Arc<CallDeadline>,
}

impl Drop for DeadlineSuspensionGuard {
    fn drop(&mut self) {
        self.deadline.resume();
    }
}

#[derive(Clone, Debug)]
pub struct CallContext {
    plugin: PluginId,
    digest: PackageDigest,
    generation: PluginGeneration,
    purpose: CallPurpose,
    deadline: Arc<CallDeadline>,
    cancel: CancellationToken,
    provider_auth: Option<Arc<ProviderAuth>>,
    dispatch: Option<ProviderDispatch>,
    download_budget: Option<Duration>,
}

impl CallContext {
    pub fn new(
        plugin: PluginId,
        digest: PackageDigest,
        generation: PluginGeneration,
        purpose: CallPurpose,
        deadline: Instant,
        cancel: CancellationToken,
    ) -> Self {
        Self {
            plugin,
            digest,
            generation,
            purpose,
            deadline: Arc::new(CallDeadline::new(deadline)),
            cancel,
            provider_auth: None,
            dispatch: None,
            download_budget: None,
        }
    }

    pub(crate) fn with_provider_context(
        mut self,
        provider_auth: Option<Arc<ProviderAuth>>,
        dispatch: Option<ProviderDispatch>,
        download_budget: Option<Duration>,
    ) -> Self {
        self.provider_auth = provider_auth;
        self.dispatch = dispatch;
        self.download_budget = download_budget;
        self
    }

    pub(crate) fn deadline_handle(&self) -> Arc<CallDeadline> {
        self.deadline.clone()
    }

    pub fn suspend_deadline(&self) -> DeadlineSuspensionGuard {
        CallDeadline::suspend(&self.deadline)
    }

    pub(crate) fn extend_for_staged_download(&self) {
        if self.purpose != CallPurpose::ProviderResume {
            return;
        }
        let Some(budget) = self.download_budget else {
            return;
        };
        self.deadline.extend_to_budget(budget);
    }

    pub fn provider_auth(&self) -> Option<&Arc<ProviderAuth>> {
        self.provider_auth.as_ref()
    }

    pub fn dispatch(&self) -> Option<&ProviderDispatch> {
        self.dispatch.as_ref()
    }

    pub fn plugin(&self) -> &PluginId {
        &self.plugin
    }

    pub fn digest(&self) -> &PackageDigest {
        &self.digest
    }

    pub fn generation(&self) -> PluginGeneration {
        self.generation
    }

    pub fn purpose(&self) -> CallPurpose {
        self.purpose
    }

    pub fn deadline(&self) -> Instant {
        self.deadline.current()
    }

    pub fn cancellation(&self) -> &CancellationToken {
        &self.cancel
    }

    pub fn remaining(&self) -> Duration {
        self.deadline().saturating_duration_since(Instant::now())
    }

    pub fn check(&self) -> Result<(), PluginError> {
        if self.cancel.is_cancelled() {
            return Err(PluginError::new(PluginErrorCode::Cancelled));
        }
        if self.deadline.is_expired() {
            return Err(PluginError::new(PluginErrorCode::Timeout));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct NodeActionInput {
    node: NodeLease,
    media_type: PluginMediaType,
}

impl NodeActionInput {
    pub fn new(node: NodeLease, media_type: PluginMediaType) -> Self {
        Self { node, media_type }
    }

    pub fn node(&self) -> &NodeLease {
        &self.node
    }

    pub fn media_type(&self) -> PluginMediaType {
        self.media_type
    }
}

macro_rules! opaque_token {
    ($name:ident) => {
        #[derive(Clone, Debug, PartialEq, Eq, Hash)]
        pub struct $name(String);

        impl $name {
            pub fn new(token: impl Into<String>) -> Self {
                Self(token.into())
            }

            pub fn token(&self) -> &str {
                &self.0
            }
        }
    };
}

opaque_token!(NodeLease);
opaque_token!(MediaHandle);
opaque_token!(TabLease);
opaque_token!(CaptureLease);
opaque_token!(DownloadHandle);

#[derive(Clone, Debug, PartialEq)]
pub enum HostEvent {
    NodeCancelled(NodeLease),
    DownloadCompleted(DownloadReady),
    BrowserClosed,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DownloadReady {
    capture: CaptureLease,
    download: DownloadHandle,
    media_type: PluginMediaType,
    size_bytes: u64,
}

impl DownloadReady {
    pub fn new(
        capture: CaptureLease,
        download: DownloadHandle,
        media_type: PluginMediaType,
        size_bytes: u64,
    ) -> Self {
        Self {
            capture,
            download,
            media_type,
            size_bytes,
        }
    }

    pub fn capture(&self) -> &CaptureLease {
        &self.capture
    }

    pub fn download(&self) -> &DownloadHandle {
        &self.download
    }

    pub fn media_type(&self) -> PluginMediaType {
        self.media_type
    }

    pub fn size_bytes(&self) -> u64 {
        self.size_bytes
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrowserPageState {
    Ready,
    SignIn,
    Unavailable,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabBinding {
    tab_id: String,
    origin: String,
}

impl TabBinding {
    pub fn new(tab_id: String, origin: String) -> Self {
        Self { tab_id, origin }
    }

    pub fn tab_id(&self) -> &str {
        &self.tab_id
    }

    pub fn origin(&self) -> &str {
        &self.origin
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CaptureBinding {
    capture_id: String,
    tab_id: String,
    node: NodeBinding,
}

impl CaptureBinding {
    pub fn new(capture_id: String, tab_id: String, node: NodeBinding) -> Self {
        Self {
            capture_id,
            tab_id,
            node,
        }
    }

    pub fn capture_id(&self) -> &str {
        &self.capture_id
    }

    pub fn tab_id(&self) -> &str {
        &self.tab_id
    }

    pub fn node(&self) -> &NodeBinding {
        &self.node
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DownloadBinding {
    download_id: String,
    capture_id: String,
    media_type: PluginMediaType,
    size_bytes: u64,
    sha256_hex: String,
    ambiguous: bool,
}

impl DownloadBinding {
    pub fn new(
        download_id: String,
        capture_id: String,
        media_type: PluginMediaType,
        size_bytes: u64,
        sha256_hex: String,
        ambiguous: bool,
    ) -> Self {
        Self {
            download_id,
            capture_id,
            media_type,
            size_bytes,
            sha256_hex,
            ambiguous,
        }
    }

    pub fn download_id(&self) -> &str {
        &self.download_id
    }

    pub fn capture_id(&self) -> &str {
        &self.capture_id
    }

    pub fn media_type(&self) -> PluginMediaType {
        self.media_type
    }

    pub fn size_bytes(&self) -> u64 {
        self.size_bytes
    }

    pub fn sha256_hex(&self) -> &str {
        &self.sha256_hex
    }

    pub fn ambiguous(&self) -> bool {
        self.ambiguous
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptBudget {
    pub total_chars: u32,
    pub fixed_chars: u32,
    pub available_chars: u32,
    pub plugin_cap_chars: u32,
    pub replace_cap_chars: u32,
    pub model_context_tokens: u64,
    pub output_reserve_tokens: u64,
    pub conversation_tokens: u64,
    pub system_token_budget: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum HostPromptBlock {
    Base,
    ReplyLanguage,
    PromptHelp,
    GlobalInstructions,
    ProjectInstructions,
    Skills,
    MemoryIndex,
    GlobalMemory,
    CheatSheet,
    Plan,
    Scheduled,
    SubAgent,
}

impl Default for HostPromptBlock {
    fn default() -> Self {
        Self::Base
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptBlockInfo {
    pub block: HostPromptBlock,
    pub chars: u32,
    pub optional: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum AnchorPosition {
    Before,
    After,
}

impl Default for AnchorPosition {
    fn default() -> Self {
        Self::Before
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockAnchor {
    pub block: HostPromptBlock,
    pub position: AnchorPosition,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SectionPlacementV15 {
    ReplaceAll,
    At(BlockAnchor),
    End,
}

impl Default for SectionPlacementV15 {
    fn default() -> Self {
        Self::End
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptSectionV15 {
    pub name: String,
    pub placement: SectionPlacementV15,
    pub order: i32,
    pub text: String,
    pub interpolate: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptRequestV15 {
    pub session_id: String,
    pub scope: RunScope,
    pub source: RunSource,
    pub model_id: String,
    pub sections_revision: u64,
    pub locale: String,
    pub budget: PromptBudget,
    pub blocks: Vec<PromptBlockInfo>,
}

impl Default for PromptRequestV15 {
    fn default() -> Self {
        Self {
            session_id: String::new(),
            scope: RunScope::Main,
            source: RunSource::User,
            model_id: String::new(),
            sections_revision: 0,
            locale: String::new(),
            budget: PromptBudget::default(),
            blocks: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptLayoutResult {
    pub sections: Vec<PromptSectionV15>,
    pub suppress_blocks: Vec<HostPromptBlock>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RequestTrigger {
    Initial,
    AfterTool,
    Retry,
    Rebuilt,
}

impl Default for RequestTrigger {
    fn default() -> Self {
        Self::Initial
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RebuildReason {
    Prune,
    Compaction,
    ImageOffload,
    ContextOverflow,
    ProviderRetry,
    Steer,
}

impl Default for RebuildReason {
    fn default() -> Self {
        Self::Prune
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RequestRole {
    User,
    Assistant,
    Tool,
    Context,
}

impl Default for RequestRole {
    fn default() -> Self {
        Self::User
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MessageOrigin {
    Conversation,
    HostGenerated,
    PluginContext,
    PluginInserted,
}

impl Default for MessageOrigin {
    fn default() -> Self {
        Self::Conversation
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestMessageInfo {
    pub id: String,
    pub role: RequestRole,
    pub origin: MessageOrigin,
    pub source_plugin: Option<String>,
    pub text_chars: u32,
    pub tool_names: Vec<String>,
    pub plugin_context: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestToolInfo {
    pub name: String,
    pub description_chars: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelRequest {
    pub session_id: String,
    pub run_id: String,
    pub request_id: String,
    pub turn: u32,
    pub build: u32,
    pub attempt: u32,
    pub provider_attempt: u32,
    pub trigger: RequestTrigger,
    pub rebuild_reason: Option<RebuildReason>,
    pub scope: RunScope,
    pub source: RunSource,
    pub model_id: String,
    pub budget: PromptBudget,
    pub locale: String,
    pub messages: Vec<RequestMessageInfo>,
    pub tools: Vec<RequestToolInfo>,
}

impl Default for ModelRequest {
    fn default() -> Self {
        Self {
            session_id: String::new(),
            run_id: String::new(),
            request_id: String::new(),
            turn: 0,
            build: 0,
            attempt: 0,
            provider_attempt: 0,
            trigger: RequestTrigger::Initial,
            rebuild_reason: None,
            scope: RunScope::Main,
            source: RunSource::User,
            model_id: String::new(),
            budget: PromptBudget::default(),
            locale: String::new(),
            messages: Vec::new(),
            tools: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ContextPosition {
    SystemSuffix,
    PreMessages,
    PostMessages,
}

impl Default for ContextPosition {
    fn default() -> Self {
        Self::SystemSuffix
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextBlock {
    pub id: String,
    pub position: ContextPosition,
    pub label: String,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum InsertRole {
    User,
    Assistant,
    Context,
}

impl Default for InsertRole {
    fn default() -> Self {
        Self::User
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestMessage {
    pub role: InsertRole,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum InsertPosition {
    Before(String),
    After(String),
    End,
}

impl Default for InsertPosition {
    fn default() -> Self {
        Self::End
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestInsert {
    pub position: InsertPosition,
    pub messages: Vec<RequestMessage>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageTextEdit {
    pub id: String,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageAppend {
    pub id: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RequestEdit {
    RemoveMessage(String),
    ReplaceText(MessageTextEdit),
    AppendText(MessageAppend),
    AppendLastUser(String),
    InsertMessages(RequestInsert),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RequestToolSet {
    Keep,
    None,
    Only(Vec<String>),
}

impl Default for RequestToolSet {
    fn default() -> Self {
        Self::Keep
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestOverlay {
    pub edits: Vec<RequestEdit>,
    pub tools: Option<RequestToolSet>,
    pub drop_tool_messages: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RequestExtension {
    pub contexts: Vec<ContextBlock>,
    pub parameters: Vec<ModelParameterValue>,
    pub overlay: Option<RequestOverlay>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TranscriptQuery {
    pub session_id: String,
    pub limit: u32,
    pub before_entry_id: Option<String>,
    pub include_tool_results: bool,
    pub include_plugin_context: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TranscriptRole {
    User,
    Assistant,
    Tool,
    PluginContext,
}

impl Default for TranscriptRole {
    fn default() -> Self {
        Self::User
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TranscriptEntry {
    pub id: String,
    pub role: TranscriptRole,
    pub plugin_id: Option<String>,
    pub text: String,
    pub truncated: bool,
    pub tool_names: Vec<String>,
    pub created_at_ms: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TranscriptPage {
    pub entries: Vec<TranscriptEntry>,
    pub next_before_id: Option<String>,
    pub truncated: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StreamChannel {
    Thinking,
    Answer,
}

impl Default for StreamChannel {
    fn default() -> Self {
        Self::Answer
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamPart {
    pub block_id: String,
    pub channel: StreamChannel,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamEvent {
    pub session_id: String,
    pub run_id: String,
    pub request_id: String,
    pub turn: u32,
    pub build: u32,
    pub attempt: u32,
    pub provider_attempt: u32,
    pub held_parts: Vec<StreamPart>,
    pub new_parts: Vec<StreamPart>,
    pub hold_limit: u32,
    pub contains_tool_call: bool,
    pub is_final: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RetryErrorFallback {
    ReplayBuffered,
    Abort,
}

impl Default for RetryErrorFallback {
    fn default() -> Self {
        Self::ReplayBuffered
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RetryDirective {
    pub reason: String,
    pub contexts: Vec<ContextBlock>,
    pub parameters: Vec<ModelParameterValue>,
    pub overlay: Option<RequestOverlay>,
    pub fallback_on_error: RetryErrorFallback,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum StreamDecision {
    Allow,
    Hold,
    Abort(String),
    Retry(RetryDirective),
}

impl Default for StreamDecision {
    fn default() -> Self {
        Self::Allow
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ModelParameterKind {
    Boolean,
    Choice,
    Integer,
    Number,
    Text,
}

impl Default for ModelParameterKind {
    fn default() -> Self {
        Self::Text
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ParameterValue {
    Boolean(bool),
    Choice(String),
    Integer(i64),
    Number(f64),
    Text(String),
}

impl Default for ParameterValue {
    fn default() -> Self {
        Self::Text(String::new())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ModelParameterDescriptor {
    pub id: String,
    pub kind: ModelParameterKind,
    pub choices: Vec<String>,
    pub minimum: Option<f64>,
    pub maximum: Option<f64>,
    pub default: Option<ParameterValue>,
    pub description_key: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ModelParameterValue {
    pub id: String,
    pub value: ParameterValue,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolResultInput {
    pub session_id: String,
    pub run_id: String,
    pub turn: u32,
    pub call_id: String,
    pub tool_name: String,
    pub arguments_json: String,
    pub arguments_truncated: bool,
    pub output_text: String,
    pub output_truncated: bool,
    pub is_error: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToolResultDecision {
    Keep,
    Replace(String),
}

impl Default for ToolResultDecision {
    fn default() -> Self {
        Self::Keep
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PolicyKey {
    ToolOutputBytes,
    FileReadBytes,
    RequestContextChars,
}

impl Default for PolicyKey {
    fn default() -> Self {
        Self::ToolOutputBytes
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeLimits {
    pub tool_output_bytes: u64,
    pub file_read_bytes: u64,
    pub request_context_chars: u32,
    pub hard_tool_output_bytes: u64,
    pub hard_file_read_bytes: u64,
    pub hard_request_context_chars: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyChange {
    pub key: PolicyKey,
    pub value: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContentSelection {
    pub skills: Vec<String>,
    pub teams: Vec<String>,
    pub tools: Vec<String>,
    pub commands: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SurfaceRequest {
    pub surface_id: String,
    pub slot: AssistantSurfaceSlot,
    pub session_id: Option<String>,
    pub message_id: Option<String>,
    pub scope: Option<RunScope>,
    pub locale: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetInfo {
    pub path: String,
    pub size_bytes: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetChunk {
    pub data: Vec<u8>,
    pub next_offset: Option<u64>,
    pub total_bytes: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetPage {
    pub entries: Vec<AssetInfo>,
    pub next_offset: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceTextChunk {
    pub text: String,
    pub next_offset: Option<u64>,
    pub truncated: bool,
}

pub trait WorkspaceReadPort: Send + Sync {
    fn read_text(
        &self,
        call: &CallContext,
        path: &str,
        offset: u64,
        max_bytes: u32,
    ) -> HostFuture<'_, WorkspaceTextChunk>;
}

pub trait ModelCatalogPort: Send + Sync {
    fn model_parameters(
        &self,
        call: &CallContext,
        model_id: &str,
    ) -> HostFuture<'_, Vec<ModelParameterDescriptor>>;
}

pub trait HostServices: Send + Sync {
    fn get_config(&self, call: &CallContext) -> HostFuture<'_, ConfigSnapshot>;
    fn set_config(
        &self,
        call: &CallContext,
        expected_revision: String,
        json: String,
    ) -> HostFuture<'_, ConfigSnapshot>;
    fn read_node_input(&self, call: &CallContext, node: &NodeBinding) -> HostFuture<'_, NodeInput>;
    fn set_node_status(
        &self,
        call: &CallContext,
        node: &NodeBinding,
        label_key: String,
        cancellable: bool,
    ) -> HostFuture<'_, ()>;
    fn clear_node_status(&self, call: &CallContext, node: &NodeBinding) -> HostFuture<'_, ()>;

    fn read_node_prompt_source(
        &self,
        _call: &CallContext,
        _node: &NodeBinding,
    ) -> HostFuture<'_, PromptSource> {
        Box::pin(async { Err(PluginError::new(PluginErrorCode::CapabilityUnavailable)) })
    }

    fn write_node_prompt(
        &self,
        _call: &CallContext,
        _node: &NodeBinding,
        _expected_revision: String,
        _prompt: String,
    ) -> HostFuture<'_, String> {
        Box::pin(async { Err(PluginError::new(PluginErrorCode::CapabilityUnavailable)) })
    }

    fn kv_get(&self, _call: &CallContext, _key: String) -> HostFuture<'_, Option<String>> {
        Box::pin(async { Err(PluginError::new(PluginErrorCode::CapabilityUnavailable)) })
    }

    fn kv_set(&self, _call: &CallContext, _key: String, _value: String) -> HostFuture<'_, ()> {
        Box::pin(async { Err(PluginError::new(PluginErrorCode::CapabilityUnavailable)) })
    }

    fn kv_delete(&self, _call: &CallContext, _key: String) -> HostFuture<'_, ()> {
        Box::pin(async { Err(PluginError::new(PluginErrorCode::CapabilityUnavailable)) })
    }

    fn kv_list(&self, _call: &CallContext, _prefix: String) -> HostFuture<'_, Vec<String>> {
        Box::pin(async { Err(PluginError::new(PluginErrorCode::CapabilityUnavailable)) })
    }

    fn http_send(
        &self,
        call: &CallContext,
        request: PluginHttpRequest,
    ) -> HostFuture<'_, PluginHttpResponse>;

    fn http_send_staged(
        &self,
        _call: &CallContext,
        _request: PluginHttpRequest,
    ) -> HostFuture<'_, PluginStagedResponse> {
        Box::pin(async { Err(PluginError::new(PluginErrorCode::CapabilityUnavailable)) })
    }

    fn stage_media(
        &self,
        _call: &CallContext,
        _media_type: PluginMediaType,
        _mime_type: String,
        _bytes: Vec<u8>,
    ) -> HostFuture<'_, StagingFile> {
        Box::pin(async { Err(PluginError::new(PluginErrorCode::CapabilityUnavailable)) })
    }

    fn convert_audio(
        &self,
        _call: &CallContext,
        _bytes: Vec<u8>,
        _format: PluginAudioFormat,
        _sample_rate: Option<u32>,
        _bitrate_kbps: Option<u16>,
    ) -> HostFuture<'_, Vec<u8>> {
        Box::pin(async { Err(PluginError::new(PluginErrorCode::CapabilityUnavailable)) })
    }

    fn browser_open_tab(&self, _call: &CallContext, _url: String) -> HostFuture<'_, TabBinding> {
        Box::pin(async { Err(PluginError::new(PluginErrorCode::CapabilityUnavailable)) })
    }

    fn browser_close_tab(&self, _call: &CallContext, _tab: &TabBinding) -> HostFuture<'_, ()> {
        Box::pin(async { Err(PluginError::new(PluginErrorCode::CapabilityUnavailable)) })
    }

    fn browser_query_state(
        &self,
        _call: &CallContext,
        _tab: &TabBinding,
    ) -> HostFuture<'_, BrowserPageState> {
        Box::pin(async { Err(PluginError::new(PluginErrorCode::CapabilityUnavailable)) })
    }

    fn browser_element_present(
        &self,
        _call: &CallContext,
        _tab: &TabBinding,
        _selector: String,
    ) -> HostFuture<'_, bool> {
        Box::pin(async { Err(PluginError::new(PluginErrorCode::CapabilityUnavailable)) })
    }

    fn browser_fill_text(
        &self,
        _call: &CallContext,
        _tab: &TabBinding,
        _selector: String,
        _value: String,
    ) -> HostFuture<'_, ()> {
        Box::pin(async { Err(PluginError::new(PluginErrorCode::CapabilityUnavailable)) })
    }

    fn browser_attach_files(
        &self,
        _call: &CallContext,
        _tab: &TabBinding,
        _selector: String,
        _files: Vec<MediaBinding>,
    ) -> HostFuture<'_, ()> {
        Box::pin(async { Err(PluginError::new(PluginErrorCode::CapabilityUnavailable)) })
    }

    fn browser_arm_capture(
        &self,
        _call: &CallContext,
        _tab: &TabBinding,
        _node: &NodeBinding,
    ) -> HostFuture<'_, CaptureBinding> {
        Box::pin(async { Err(PluginError::new(PluginErrorCode::CapabilityUnavailable)) })
    }

    fn browser_disarm_capture(
        &self,
        _call: &CallContext,
        _capture: &CaptureBinding,
    ) -> HostFuture<'_, ()> {
        Box::pin(async { Err(PluginError::new(PluginErrorCode::CapabilityUnavailable)) })
    }

    fn browser_adopt_download(
        &self,
        _call: &CallContext,
        _capture: &CaptureBinding,
        _download: &DownloadBinding,
    ) -> HostFuture<'_, ()> {
        Box::pin(async { Err(PluginError::new(PluginErrorCode::CapabilityUnavailable)) })
    }

    fn assistant_sections_changed(&self, _call: &CallContext) -> HostFuture<'_, ()> {
        Box::pin(async { Err(PluginError::new(PluginErrorCode::CapabilityUnavailable)) })
    }

    fn assistant_contribution_states(
        &self,
        _call: &CallContext,
    ) -> HostFuture<'_, Vec<ContributionState>> {
        Box::pin(async { Err(PluginError::new(PluginErrorCode::CapabilityUnavailable)) })
    }

    fn assistant_set_contributions(
        &self,
        _call: &CallContext,
        _kinds: Vec<AssistantContribution>,
        _enabled: bool,
    ) -> HostFuture<'_, Vec<ContributionState>> {
        Box::pin(async { Err(PluginError::new(PluginErrorCode::CapabilityUnavailable)) })
    }

    fn assistant_read_transcript(
        &self,
        _call: &CallContext,
        _query: TranscriptQuery,
    ) -> HostFuture<'_, TranscriptPage> {
        Box::pin(async { Err(PluginError::new(PluginErrorCode::CapabilityUnavailable)) })
    }

    fn assistant_request_policy(
        &self,
        _call: &CallContext,
        _changes: Vec<PolicyChange>,
    ) -> HostFuture<'_, RuntimeLimits> {
        Box::pin(async { Err(PluginError::new(PluginErrorCode::CapabilityUnavailable)) })
    }

    fn assistant_set_content_selection(
        &self,
        _call: &CallContext,
        _selection: ContentSelection,
    ) -> HostFuture<'_, ContentSelection> {
        Box::pin(async { Err(PluginError::new(PluginErrorCode::CapabilityUnavailable)) })
    }

    fn assistant_surfaces_changed(&self, _call: &CallContext) -> HostFuture<'_, ()> {
        Box::pin(async { Err(PluginError::new(PluginErrorCode::CapabilityUnavailable)) })
    }

    fn model_parameters(
        &self,
        _call: &CallContext,
        _model_id: String,
    ) -> HostFuture<'_, Vec<ModelParameterDescriptor>> {
        Box::pin(async { Err(PluginError::new(PluginErrorCode::CapabilityUnavailable)) })
    }

    fn workspace_read_text(
        &self,
        _call: &CallContext,
        _path: String,
        _offset: u64,
        _max_bytes: u32,
    ) -> HostFuture<'_, WorkspaceTextChunk> {
        Box::pin(async { Err(PluginError::new(PluginErrorCode::CapabilityUnavailable)) })
    }
}

#[derive(Clone, Debug)]
pub struct PluginRegistryBlob {
    bytes: Vec<u8>,
    revision: Option<String>,
}

impl PluginRegistryBlob {
    pub fn new(bytes: Vec<u8>, revision: Option<String>) -> Self {
        Self { bytes, revision }
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn revision(&self) -> Option<&str> {
        self.revision.as_deref()
    }
}

#[derive(Clone, Debug, Default)]
pub struct RetainedPluginData {
    packages: Vec<PackageDigest>,
    config: Option<ConfigDocument>,
}

impl RetainedPluginData {
    pub fn new(packages: Vec<PackageDigest>, config: Option<ConfigDocument>) -> Self {
        Self { packages, config }
    }

    pub fn packages(&self) -> &[PackageDigest] {
        &self.packages
    }

    pub fn config(&self) -> Option<&ConfigDocument> {
        self.config.as_ref()
    }
}

pub trait PluginStorage: Send + Sync {
    fn read_registry<'a>(
        &'a self,
        cancel: &'a CancellationToken,
    ) -> PluginFuture<'a, Option<PluginRegistryBlob>>;

    fn write_registry<'a>(
        &'a self,
        bytes: &'a [u8],
        expected: Option<&'a str>,
        cancel: &'a CancellationToken,
    ) -> PluginFuture<'a, String>;

    fn read_package<'a>(
        &'a self,
        plugin: &'a PluginId,
        digest: &'a PackageDigest,
        cancel: &'a CancellationToken,
    ) -> PluginFuture<'a, Option<Vec<u8>>>;

    fn create_package<'a>(
        &'a self,
        plugin: &'a PluginId,
        digest: &'a PackageDigest,
        bytes: &'a [u8],
        cancel: &'a CancellationToken,
    ) -> PluginFuture<'a, ()>;

    fn delete_package<'a>(
        &'a self,
        plugin: &'a PluginId,
        digest: &'a PackageDigest,
        cancel: &'a CancellationToken,
    ) -> PluginFuture<'a, ()>;

    fn retained_data<'a>(
        &'a self,
        plugin: &'a PluginId,
        cancel: &'a CancellationToken,
    ) -> PluginFuture<'a, RetainedPluginData>;

    fn read_config<'a>(
        &'a self,
        plugin: &'a PluginId,
        digest: &'a PackageDigest,
        cancel: &'a CancellationToken,
    ) -> PluginFuture<'a, Option<ConfigDocument>>;

    fn write_config<'a>(
        &'a self,
        plugin: &'a PluginId,
        digest: &'a PackageDigest,
        expected: Option<&'a str>,
        json: &'a str,
        cancel: &'a CancellationToken,
    ) -> PluginFuture<'a, ConfigDocument>;

    fn delete_config<'a>(
        &'a self,
        plugin: &'a PluginId,
        digest: &'a PackageDigest,
        cancel: &'a CancellationToken,
    ) -> PluginFuture<'a, ()>;
}

fn invalid_package() -> PluginError {
    PluginError::new(PluginErrorCode::InvalidPackage)
}

fn valid_plugin_id_segment(segment: &str) -> bool {
    let mut bytes = segment.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    if !first.is_ascii_lowercase() {
        return false;
    }
    let mut previous = first;
    for byte in bytes {
        if !(byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-') {
            return false;
        }
        previous = byte;
    }
    previous != b'-'
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn valid_header_name(name: &str) -> bool {
    !name.is_empty()
        && name.bytes().all(|byte| {
            byte.is_ascii_alphanumeric()
                || matches!(
                    byte,
                    b'!' | b'#'
                        | b'$'
                        | b'%'
                        | b'&'
                        | b'\''
                        | b'*'
                        | b'+'
                        | b'-'
                        | b'.'
                        | b'^'
                        | b'_'
                        | b'`'
                        | b'|'
                        | b'~'
                )
        })
}

fn valid_header_value(value: &str) -> bool {
    !value
        .bytes()
        .any(|byte| matches!(byte, b'\r' | b'\n' | b'\0'))
}
