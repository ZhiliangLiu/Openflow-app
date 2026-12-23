use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::fmt;
use std::future::Future;
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use futures::future::join_all;
use http::header::{HeaderName, HeaderValue};
use logging::Secret;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, ClientCapabilities, ClientConfig, ContentBlock,
    ErrorData, GetPromptRequestParams, GetPromptResult, Implementation, JsonObject,
    PaginatedRequestParams, Prompt, ProtocolVersion, ReadResourceRequestParams, ResourceContents,
    ServerCapabilities, ServerNotification, SubscriptionFilter, Tool,
};
use rmcp::service::{
    ClientLifecycleMode, NotificationContext, Peer, RunningService, ServiceError,
    serve_client_with_lifecycle_and_ct,
};
use rmcp::transport::async_rw::AsyncRwTransport;
use rmcp::transport::streamable_http_client::{
    StreamableHttpClientTransport, StreamableHttpClientTransportConfig,
};
use rmcp::{ClientHandler, RoleClient};
use serde::de::Error as DeError;
use serde::ser::Error as SerError;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::process::Stdio;
use tokio::io::AsyncReadExt;

use tokio::process::{ChildStderr, ChildStdin, ChildStdout};
use tokio::sync::{broadcast, watch};
use url::Url;
use uuid::Uuid;

use crate::contracts::{ConnectorError, ConnectorErrorCode, RequestContext};
use crate::mcp_bundle::McpBundleTreeDigest;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const CATALOG_TIMEOUT: Duration = Duration::from_secs(15);
const TOOL_TIMEOUT: Duration = Duration::from_secs(30 * 60);
const STREAM_LIMIT: usize = 8 * 1024 * 1024;
const CATALOG_MAX_PAGES: usize = 32;
const CATALOG_MAX_ITEMS: usize = 10_000;
const TOOL_TEXT_LIMIT: usize = 50 * 1024;
const IMPORT_LIMIT: usize = 1024 * 1024;
const IMPORT_MAX_SERVERS: usize = 128;
const ARGUMENT_MAX: usize = 8192;
const ARGUMENT_LIMIT: usize = 256;
const NAME_LIMIT: usize = 100;
const HEADER_NAME_LIMIT: usize = 256;
const EVENT_CAPACITY: usize = 32;
const STDERR_LIMIT: usize = 8 * 1024;
const CLEANUP_TIMEOUT: Duration = Duration::from_secs(1);
const CLOSE_TIMEOUT: Duration = Duration::from_secs(5);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn duration_millis(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

fn count_u32(value: usize) -> [u8; 4] {
    u32::try_from(value).unwrap_or(u32::MAX).to_be_bytes()
}

fn digest_text(hasher: &mut Sha256, value: &str) {
    hasher.update(count_u32(value.len()));
    hasher.update(value.as_bytes());
}

fn check_context(context: &RequestContext) -> Result<(), ConnectorError> {
    if context.cancellation().is_cancelled() {
        return Err(ConnectorError::cancelled());
    }
    if context.deadline() <= Instant::now() {
        return Err(ConnectorError::timeout());
    }
    Ok(())
}

fn effective_deadline(context: &RequestContext, cap: Duration) -> Instant {
    let capped = Instant::now() + cap;
    context.deadline().min(capped)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct McpServerId(Uuid);

impl McpServerId {
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }

    pub fn from_uuid(value: Uuid) -> Self {
        Self(value)
    }

    pub fn as_uuid(&self) -> &Uuid {
        &self.0
    }
}

impl Default for McpServerId {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for McpServerId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "transport", rename_all = "snake_case")]
#[non_exhaustive]
pub enum McpTransport {
    Stdio {
        command: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        args: Vec<String>,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        env: BTreeMap<String, String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cwd: Option<PathBuf>,
    },
    StreamableHttp {
        url: String,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        headers: BTreeMap<String, String>,
    },
}

impl fmt::Debug for McpTransport {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Stdio { args, env, cwd, .. } => formatter
                .debug_struct("Stdio")
                .field("command", &"[redacted]")
                .field("args", &args.len())
                .field("env", &env.len())
                .field("cwd", &cwd.is_some())
                .finish(),
            Self::StreamableHttp { headers, .. } => formatter
                .debug_struct("StreamableHttp")
                .field("url", &"[redacted]")
                .field("headers", &headers.len())
                .finish(),
        }
    }
}

impl McpTransport {
    pub fn stdio(command: impl Into<String>) -> Self {
        Self::Stdio {
            command: command.into(),
            args: Vec::new(),
            env: BTreeMap::new(),
            cwd: None,
        }
    }

    pub fn streamable_http(url: impl Into<String>) -> Self {
        Self::StreamableHttp {
            url: url.into(),
            headers: BTreeMap::new(),
        }
    }

    pub fn with_args(mut self, args: impl IntoIterator<Item = impl Into<String>>) -> Self {
        if let Self::Stdio { args: value, .. } = &mut self {
            *value = args.into_iter().map(Into::into).collect();
        }
        self
    }

    pub fn with_env(mut self, env: BTreeMap<String, String>) -> Self {
        if let Self::Stdio { env: value, .. } = &mut self {
            *value = env;
        }
        self
    }

    pub fn with_cwd(mut self, cwd: PathBuf) -> Self {
        if let Self::Stdio { cwd: value, .. } = &mut self {
            *value = Some(cwd);
        }
        self
    }

    pub fn with_headers(mut self, headers: BTreeMap<String, String>) -> Self {
        if let Self::StreamableHttp { headers: value, .. } = &mut self {
            *value = headers;
        }
        self
    }

    pub fn command(&self) -> Option<&str> {
        match self {
            Self::Stdio { command, .. } => Some(command),
            Self::StreamableHttp { .. } => None,
        }
    }

    pub fn args(&self) -> &[String] {
        match self {
            Self::Stdio { args, .. } => args,
            Self::StreamableHttp { .. } => &[],
        }
    }

    pub fn env(&self) -> Option<&BTreeMap<String, String>> {
        match self {
            Self::Stdio { env, .. } => Some(env),
            Self::StreamableHttp { .. } => None,
        }
    }

    pub fn cwd(&self) -> Option<&PathBuf> {
        match self {
            Self::Stdio { cwd, .. } => cwd.as_ref(),
            Self::StreamableHttp { .. } => None,
        }
    }

    pub fn url(&self) -> Option<&str> {
        match self {
            Self::Stdio { .. } => None,
            Self::StreamableHttp { url, .. } => Some(url),
        }
    }

    pub fn headers(&self) -> Option<&BTreeMap<String, String>> {
        match self {
            Self::Stdio { .. } => None,
            Self::StreamableHttp { headers, .. } => Some(headers),
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct McpServerDraft {
    name: String,
    enabled: bool,
    transport: McpTransport,
}

impl McpServerDraft {
    pub fn new(name: impl Into<String>, transport: McpTransport) -> Self {
        Self {
            name: name.into(),
            enabled: true,
            transport,
        }
    }

    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn transport(&self) -> &McpTransport {
        &self.transport
    }

    pub fn parse_import(source: &[u8]) -> Result<McpImportOutcome, ConnectorError> {
        if source.len() > IMPORT_LIMIT {
            return Err(ConnectorError::too_large());
        }
        let value: Value =
            serde_json::from_slice(source).map_err(|_| ConnectorError::invalid_request())?;
        let entries = import_entries(value)?;
        if entries.is_empty() || entries.len() > IMPORT_MAX_SERVERS {
            return Err(ConnectorError::invalid_request());
        }
        let mut drafts = Vec::with_capacity(entries.len());
        let mut skipped = Vec::new();
        for (index, (outer_name, value)) in entries.into_iter().enumerate() {
            let object = value
                .as_object()
                .ok_or_else(ConnectorError::invalid_request)?;
            if import_transport_tag(object)?.is_none() {
                skipped.push(McpImportSkipped {
                    index,
                    name: import_skip_name(object, outer_name.as_deref()),
                    reason: McpImportSkipReason::UnsupportedTransport,
                });
                continue;
            }
            let (draft, _) = draft_from_object(object, outer_name.as_deref(), true)?;
            drafts.push(draft);
        }
        Ok(McpImportOutcome { drafts, skipped })
    }

    fn to_value(&self) -> Result<Value, serde_json::Error> {
        let mut map = match serde_json::to_value(&self.transport)? {
            Value::Object(map) => map,
            _ => {
                return Err(serde_json::Error::io(std::io::Error::other(
                    "MCP transport does not serialize to an object",
                )));
            }
        };
        map.insert("name".to_owned(), Value::String(self.name.clone()));
        map.insert("enabled".to_owned(), Value::Bool(self.enabled));
        Ok(Value::Object(map))
    }
}

impl fmt::Debug for McpServerDraft {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("McpServerDraft")
            .field("name", &self.name)
            .field("enabled", &self.enabled)
            .field("transport", &self.transport)
            .finish()
    }
}

impl Serialize for McpServerDraft {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        self.to_value()
            .map_err(S::Error::custom)?
            .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for McpServerDraft {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = Value::deserialize(deserializer)?;
        let object = value
            .as_object()
            .ok_or_else(|| D::Error::custom("MCP server draft must be an object"))?;
        draft_from_object(object, None, true)
            .map(|(draft, _)| draft)
            .map_err(D::Error::custom)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum McpImportSkipReason {
    UnsupportedTransport,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct McpImportSkipped {
    index: usize,
    name: Option<String>,
    reason: McpImportSkipReason,
}

impl McpImportSkipped {
    pub fn index(&self) -> usize {
        self.index
    }

    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    pub fn reason(&self) -> McpImportSkipReason {
        self.reason
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct McpImportOutcome {
    drafts: Vec<McpServerDraft>,
    skipped: Vec<McpImportSkipped>,
}

impl McpImportOutcome {
    pub fn drafts(&self) -> &[McpServerDraft] {
        &self.drafts
    }

    pub fn skipped(&self) -> &[McpImportSkipped] {
        &self.skipped
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub struct ApprovalDigest([u8; 32]);

impl ApprovalDigest {
    pub fn from_sha256(value: [u8; 32]) -> Self {
        Self(value)
    }

    pub fn from_hex(value: &str) -> Result<Self, ConnectorError> {
        let decoded = hex::decode(value).map_err(|_| ConnectorError::invalid_request())?;
        let bytes: [u8; 32] = decoded
            .as_slice()
            .try_into()
            .map_err(|_| ConnectorError::invalid_request())?;
        Ok(Self(bytes))
    }

    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    pub fn to_hex(&self) -> String {
        hex::encode(self.0)
    }
}

impl fmt::Display for ApprovalDigest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.to_hex())
    }
}

impl fmt::Debug for ApprovalDigest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("ApprovalDigest")
            .field(&self.to_hex())
            .finish()
    }
}

impl Serialize for ApprovalDigest {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.to_hex())
    }
}

impl<'de> Deserialize<'de> for ApprovalDigest {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        Self::from_hex(&value).map_err(|_| D::Error::custom("invalid approval digest"))
    }
}

#[derive(Clone, PartialEq)]
pub struct McpServerRecord {
    id: McpServerId,
    draft: McpServerDraft,
    bundle_id: Option<Uuid>,
    unknown: Map<String, Value>,
}

impl McpServerRecord {
    pub fn new(id: McpServerId, draft: McpServerDraft, bundle_id: Option<Uuid>) -> Self {
        Self {
            id,
            draft,
            bundle_id,
            unknown: Map::new(),
        }
    }

    pub fn id(&self) -> McpServerId {
        self.id
    }

    pub fn draft(&self) -> &McpServerDraft {
        &self.draft
    }

    pub fn bundle_id(&self) -> Option<Uuid> {
        self.bundle_id
    }

    pub fn with_draft(mut self, draft: McpServerDraft) -> Self {
        self.draft = draft;
        self
    }

    pub fn with_bundle_id(mut self, bundle_id: Option<Uuid>) -> Self {
        self.bundle_id = bundle_id;
        self
    }

    pub fn unknown(&self) -> &Map<String, Value> {
        &self.unknown
    }

    pub fn name(&self) -> &str {
        self.draft.name()
    }

    pub fn enabled(&self) -> bool {
        self.draft.enabled()
    }

    pub fn transport(&self) -> &McpTransport {
        self.draft.transport()
    }

    pub fn approval_digest(&self, bundle_tree: Option<&McpBundleTreeDigest>) -> ApprovalDigest {
        let mut hasher = Sha256::new();
        match self.transport() {
            McpTransport::Stdio {
                command,
                args,
                env,
                cwd,
            } => {
                hasher.update([0u8]);
                digest_text(&mut hasher, command);
                hasher.update(count_u32(args.len()));
                for argument in args {
                    digest_text(&mut hasher, argument);
                }
                hasher.update(count_u32(env.len()));
                for (name, value) in env {
                    digest_text(&mut hasher, name);
                    hasher.update(Sha256::digest(value.as_bytes()));
                }
                match cwd {
                    Some(path) => {
                        hasher.update([1u8]);
                        digest_text(&mut hasher, &path.to_string_lossy());
                    }
                    None => hasher.update([0u8]),
                }
            }
            McpTransport::StreamableHttp { url, headers } => {
                hasher.update([1u8]);
                digest_text(&mut hasher, url);
                let names: BTreeSet<String> = headers
                    .keys()
                    .map(|name| name.to_ascii_lowercase())
                    .collect();
                for name in names {
                    digest_text(&mut hasher, &name);
                }
            }
        }
        match bundle_tree {
            Some(tree) => {
                hasher.update([1u8]);
                hasher.update(tree.as_bytes());
            }
            None => hasher.update([0u8]),
        }
        let mut value = [0u8; 32];
        value.copy_from_slice(&hasher.finalize());
        ApprovalDigest::from_sha256(value)
    }

    fn to_value(&self) -> Result<Value, serde_json::Error> {
        let mut map = match self.draft.to_value()? {
            Value::Object(map) => map,
            _ => {
                return Err(serde_json::Error::io(std::io::Error::other(
                    "MCP server draft does not serialize to an object",
                )));
            }
        };
        map.insert(
            "id".to_owned(),
            Value::String(self.id.as_uuid().to_string()),
        );
        if let Some(bundle_id) = self.bundle_id {
            map.insert("bundle_id".to_owned(), Value::String(bundle_id.to_string()));
        }
        for (key, value) in &self.unknown {
            if !map.contains_key(key) {
                map.insert(key.clone(), value.clone());
            }
        }
        Ok(Value::Object(map))
    }

    fn from_value(value: Value) -> Result<Self, ConnectorError> {
        let Value::Object(mut object) = value else {
            return Err(ConnectorError::invalid_request());
        };
        let id = object
            .remove("id")
            .and_then(|value| value.as_str().map(str::to_owned))
            .and_then(|value| Uuid::parse_str(&value).ok())
            .ok_or_else(ConnectorError::invalid_request)?;
        let bundle_id = match object.remove("bundle_id") {
            Some(Value::String(value)) => {
                Some(Uuid::parse_str(&value).map_err(|_| ConnectorError::invalid_request())?)
            }
            Some(Value::Null) | None => None,
            Some(_) => return Err(ConnectorError::invalid_request()),
        };
        let (draft, unknown) = draft_from_object(&object, None, false)?;
        Ok(Self {
            id: McpServerId::from_uuid(id),
            draft,
            bundle_id,
            unknown,
        })
    }
}

impl fmt::Debug for McpServerRecord {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("McpServerRecord")
            .field("id", &self.id)
            .field("draft", &self.draft)
            .field("bundle_id", &self.bundle_id)
            .field("unknown", &self.unknown.len())
            .finish()
    }
}

impl Serialize for McpServerRecord {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        self.to_value()
            .map_err(S::Error::custom)?
            .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for McpServerRecord {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = Value::deserialize(deserializer)?;
        Self::from_value(value).map_err(D::Error::custom)
    }
}

#[derive(Clone)]
pub struct McpConnectConfig {
    server: McpServerId,
    revision: u64,
    transport: McpTransport,
    executable: Option<PathBuf>,
    allow_non_loopback_http: bool,
    secret_headers: BTreeMap<String, Arc<Secret<String>>>,
}

impl McpConnectConfig {
    pub fn new(server: McpServerId, revision: u64, transport: McpTransport) -> Self {
        let transport = match transport {
            McpTransport::StreamableHttp { url, headers } => McpTransport::StreamableHttp {
                url,
                headers: headers
                    .into_keys()
                    .map(|name| (name, String::new()))
                    .collect(),
            },
            other => other,
        };
        Self {
            server,
            revision,
            transport,
            executable: None,
            allow_non_loopback_http: false,
            secret_headers: BTreeMap::new(),
        }
    }

    pub fn with_executable(mut self, executable: PathBuf) -> Self {
        self.executable = Some(executable);
        self
    }

    pub fn with_non_loopback_http_authorized(mut self, authorized: bool) -> Self {
        self.allow_non_loopback_http = authorized;
        self
    }

    pub fn with_secret_header(
        mut self,
        name: &str,
        value: Secret<String>,
    ) -> Result<Self, ConnectorError> {
        if !matches!(self.transport, McpTransport::StreamableHttp { .. }) {
            return Err(ConnectorError::invalid_request());
        }
        validate_header_value(value.expose())?;
        let header = validate_header_name(name)?;
        self.secret_headers
            .insert(header.as_str().to_owned(), Arc::new(value));
        Ok(self)
    }

    pub fn server(&self) -> McpServerId {
        self.server
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn transport(&self) -> &McpTransport {
        &self.transport
    }
}

impl fmt::Debug for McpConnectConfig {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("McpConnectConfig")
            .field("server", &self.server)
            .field("revision", &self.revision)
            .field("transport", &self.transport)
            .field("executable", &self.executable.is_some())
            .field("allow_non_loopback_http", &self.allow_non_loopback_http)
            .field("secret_headers", &self.secret_headers.len())
            .finish()
    }
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct McpTestReport {
    server_name: Option<String>,
    tools: Vec<McpTool>,
}

impl McpTestReport {
    fn new(server_name: Option<String>, tools: Vec<McpTool>) -> Self {
        Self { server_name, tools }
    }

    pub fn server_name(&self) -> Option<&str> {
        self.server_name.as_deref()
    }

    pub fn tools(&self) -> &[McpTool] {
        &self.tools
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct McpTool {
    name: String,
    title: Option<String>,
    description: Option<String>,
    input_schema: Value,
    output_schema: Option<Value>,
    annotations: Option<Value>,
}

impl McpTool {
    fn from_remote(tool: Tool) -> Self {
        let annotations = tool
            .annotations
            .as_ref()
            .and_then(|annotations| serde_json::to_value(annotations).ok());
        Self {
            name: tool.name.to_string(),
            title: tool.title.clone(),
            description: tool.description.as_ref().map(ToString::to_string),
            input_schema: Value::Object((*tool.input_schema).clone()),
            output_schema: tool
                .output_schema
                .as_ref()
                .map(|schema| Value::Object((**schema).clone())),
            annotations,
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }

    pub fn input_schema(&self) -> &Value {
        &self.input_schema
    }

    pub fn output_schema(&self) -> Option<&Value> {
        self.output_schema.as_ref()
    }

    pub fn annotations(&self) -> Option<&Value> {
        self.annotations.as_ref()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[non_exhaustive]
pub enum McpContent {
    Text {
        text: String,
    },
    Image {
        mime_type: String,
        data: String,
    },
    Audio {
        mime_type: String,
        data: String,
    },
    Resource {
        uri: String,
        mime_type: Option<String>,
        text: Option<String>,
        blob_base64: Option<String>,
    },
    ResourceLink {
        uri: String,
        name: String,
        mime_type: Option<String>,
        description: Option<String>,
    },
    Other {
        value: Value,
    },
}

impl McpContent {
    fn to_serialized_value(&self) -> Value {
        match self {
            Self::Text { text } => {
                let mut map = Map::new();
                map.insert("type".to_owned(), Value::String("text".to_owned()));
                map.insert("text".to_owned(), Value::String(text.clone()));
                Value::Object(map)
            }
            Self::Image { mime_type, data } => {
                let mut map = Map::new();
                map.insert("type".to_owned(), Value::String("image".to_owned()));
                map.insert("mimeType".to_owned(), Value::String(mime_type.clone()));
                map.insert("data".to_owned(), Value::String(data.clone()));
                Value::Object(map)
            }
            Self::Audio { mime_type, data } => {
                let mut map = Map::new();
                map.insert("type".to_owned(), Value::String("audio".to_owned()));
                map.insert("mimeType".to_owned(), Value::String(mime_type.clone()));
                map.insert("data".to_owned(), Value::String(data.clone()));
                Value::Object(map)
            }
            Self::Resource {
                uri,
                mime_type,
                text,
                blob_base64,
            } => {
                let mut resource = Map::new();
                resource.insert("uri".to_owned(), Value::String(uri.clone()));
                if let Some(mime_type) = mime_type {
                    resource.insert("mimeType".to_owned(), Value::String(mime_type.clone()));
                }
                if let Some(text) = text {
                    resource.insert("text".to_owned(), Value::String(text.clone()));
                }
                if let Some(blob_base64) = blob_base64 {
                    resource.insert("blob".to_owned(), Value::String(blob_base64.clone()));
                }
                let mut map = Map::new();
                map.insert("type".to_owned(), Value::String("resource".to_owned()));
                map.insert("resource".to_owned(), Value::Object(resource));
                Value::Object(map)
            }
            Self::ResourceLink {
                uri,
                name,
                mime_type,
                description,
            } => {
                let mut map = Map::new();
                map.insert("type".to_owned(), Value::String("resource_link".to_owned()));
                map.insert("uri".to_owned(), Value::String(uri.clone()));
                map.insert("name".to_owned(), Value::String(name.clone()));
                if let Some(mime_type) = mime_type {
                    map.insert("mimeType".to_owned(), Value::String(mime_type.clone()));
                }
                if let Some(description) = description {
                    map.insert("description".to_owned(), Value::String(description.clone()));
                }
                Value::Object(map)
            }
            Self::Other { value } => value.clone(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct McpToolResult {
    content: Vec<McpContent>,
    structured_content: Option<Value>,
    is_error: bool,
    text: String,
    omitted_bytes: u64,
    error: Option<ConnectorError>,
}

impl PartialEq for McpToolResult {
    fn eq(&self, other: &Self) -> bool {
        self.content == other.content
            && self.structured_content == other.structured_content
            && self.is_error == other.is_error
            && self.text == other.text
            && self.omitted_bytes == other.omitted_bytes
            && self.error.as_ref().map(ConnectorError::kind)
                == other.error.as_ref().map(ConnectorError::kind)
    }
}

impl McpToolResult {
    pub fn content(&self) -> &[McpContent] {
        &self.content
    }

    pub fn structured_content(&self) -> Option<&Value> {
        self.structured_content.as_ref()
    }

    pub fn is_error(&self) -> bool {
        self.is_error
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn omitted_bytes(&self) -> u64 {
        self.omitted_bytes
    }

    pub fn error(&self) -> Option<&ConnectorError> {
        self.error.as_ref()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct McpResource {
    uri: String,
    name: String,
    title: Option<String>,
    description: Option<String>,
    mime_type: Option<String>,
    size: Option<u64>,
}

impl McpResource {
    pub fn uri(&self) -> &str {
        &self.uri
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }

    pub fn mime_type(&self) -> Option<&str> {
        self.mime_type.as_deref()
    }

    pub fn size(&self) -> Option<u64> {
        self.size
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct McpResourceTemplate {
    uri_template: String,
    name: String,
    title: Option<String>,
    description: Option<String>,
    mime_type: Option<String>,
}

impl McpResourceTemplate {
    pub fn uri_template(&self) -> &str {
        &self.uri_template
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }

    pub fn mime_type(&self) -> Option<&str> {
        self.mime_type.as_deref()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct McpResourceContent {
    uri: String,
    mime_type: Option<String>,
    text: Option<String>,
    blob_base64: Option<String>,
}

impl McpResourceContent {
    pub fn uri(&self) -> &str {
        &self.uri
    }

    pub fn mime_type(&self) -> Option<&str> {
        self.mime_type.as_deref()
    }

    pub fn text(&self) -> Option<&str> {
        self.text.as_deref()
    }

    pub fn blob_base64(&self) -> Option<&str> {
        self.blob_base64.as_deref()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct McpPromptArgument {
    name: String,
    title: Option<String>,
    description: Option<String>,
    required: bool,
}

impl McpPromptArgument {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }

    pub fn required(&self) -> bool {
        self.required
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct McpPrompt {
    name: String,
    title: Option<String>,
    description: Option<String>,
    arguments: Vec<McpPromptArgument>,
}

impl McpPrompt {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }

    pub fn arguments(&self) -> &[McpPromptArgument] {
        &self.arguments
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum McpRole {
    User,
    Assistant,
}

#[derive(Clone, Debug, PartialEq)]
pub struct McpPromptMessage {
    role: McpRole,
    content: McpContent,
}

impl McpPromptMessage {
    pub fn role(&self) -> McpRole {
        self.role
    }

    pub fn content(&self) -> &McpContent {
        &self.content
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct McpPromptResult {
    description: Option<String>,
    messages: Vec<McpPromptMessage>,
}

impl McpPromptResult {
    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }

    pub fn messages(&self) -> &[McpPromptMessage] {
        &self.messages
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum McpStatus {
    Disabled,
    Idle,
    Connecting,
    Connected,
    Failed { code: types::ErrorCode },
}

impl McpStatus {
    pub fn code(&self) -> Option<&types::ErrorCode> {
        match self {
            Self::Failed { code } => Some(code),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum McpCatalogCategory {
    Tools,
    Resources,
    ResourceTemplates,
    Prompts,
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum McpEvent {
    StatusChanged(McpStatus),
    CatalogInvalidated {
        category: McpCatalogCategory,
        revision: u64,
    },
    ResyncRequired,
}

pub struct McpObservation {
    status: McpStatus,
    revision: u64,
    receiver: broadcast::Receiver<McpEvent>,
}

impl McpObservation {
    pub fn status(&self) -> &McpStatus {
        &self.status
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub async fn next(
        &mut self,
        context: &RequestContext,
    ) -> Result<Option<McpEvent>, ConnectorError> {
        check_context(context)?;
        let deadline = tokio::time::Instant::from_std(context.deadline());
        tokio::select! {
            biased;
            _ = context.cancellation().cancelled() => Err(ConnectorError::cancelled()),
            _ = tokio::time::sleep_until(deadline) => Err(ConnectorError::timeout()),
            event = self.receiver.recv() => match event {
                Ok(event) => Ok(Some(event)),
                Err(broadcast::error::RecvError::Lagged(_)) => Ok(Some(McpEvent::ResyncRequired)),
                Err(broadcast::error::RecvError::Closed) => Ok(None),
            },
        }
    }
}

#[derive(Clone)]
struct EventBus {
    revision: u64,
    status: Arc<Mutex<McpStatus>>,
    sender: broadcast::Sender<McpEvent>,
}

impl EventBus {
    fn new(revision: u64) -> Self {
        let (sender, _) = broadcast::channel(EVENT_CAPACITY);
        Self {
            revision,
            status: Arc::new(Mutex::new(McpStatus::Connecting)),
            sender,
        }
    }

    fn set_status(&self, status: McpStatus) {
        let mut current = lock(&self.status);
        if *current != status {
            *current = status.clone();
            let receivers = self.sender.send(McpEvent::StatusChanged(status));
            drop(receivers);
        }
    }

    fn status(&self) -> McpStatus {
        lock(&self.status).clone()
    }

    fn invalidate(&self, category: McpCatalogCategory) {
        let guard = lock(&self.status);
        let receivers = self.sender.send(McpEvent::CatalogInvalidated {
            category,
            revision: self.revision,
        });
        drop(receivers);
        drop(guard);
    }

    fn apply_notification(&self, notification: &ServerNotification) {
        match notification {
            ServerNotification::ToolListChangedNotification(_) => {
                self.invalidate(McpCatalogCategory::Tools);
            }
            ServerNotification::ResourceListChangedNotification(_)
            | ServerNotification::ResourceUpdatedNotification(_) => {
                self.invalidate(McpCatalogCategory::Resources);
                self.invalidate(McpCatalogCategory::ResourceTemplates);
            }
            ServerNotification::PromptListChangedNotification(_) => {
                self.invalidate(McpCatalogCategory::Prompts);
            }
            ServerNotification::CancelledNotification(_)
            | ServerNotification::ProgressNotification(_)
            | ServerNotification::LoggingMessageNotification(_)
            | ServerNotification::SubscriptionsAcknowledgedNotification(_)
            | ServerNotification::TaskStatusNotification(_)
            | ServerNotification::CustomNotification(_) => {}
            _ => {}
        }
    }

    fn observe(&self) -> McpObservation {
        let guard = lock(&self.status);
        let status = guard.clone();
        let receiver = self.sender.subscribe();
        drop(guard);
        McpObservation {
            status,
            revision: self.revision,
            receiver,
        }
    }
}

#[derive(Clone)]
struct McpHandler {
    events: EventBus,
}

impl ClientHandler for McpHandler {
    fn get_info(&self) -> ClientConfig {
        ClientConfig::new(
            ClientCapabilities::default(),
            Implementation::new("openflow", env!("CARGO_PKG_VERSION")),
        )
    }

    #[expect(deprecated, reason = "sampling is rejected explicitly")]
    fn create_message(
        &self,
        _params: rmcp::model::CreateMessageRequestParams,
        _context: rmcp::service::RequestContext<RoleClient>,
    ) -> impl Future<Output = Result<rmcp::model::CreateMessageResult, ErrorData>> + Send + '_ {
        std::future::ready(Err(ErrorData::method_not_found::<
            rmcp::model::CreateMessageRequestMethod,
        >()))
    }

    #[expect(deprecated, reason = "roots are rejected explicitly")]
    fn list_roots(
        &self,
        _context: rmcp::service::RequestContext<RoleClient>,
    ) -> impl Future<Output = Result<rmcp::model::ListRootsResult, ErrorData>> + Send + '_ {
        std::future::ready(Err(ErrorData::method_not_found::<
            rmcp::model::ListRootsRequestMethod,
        >()))
    }

    fn create_elicitation(
        &self,
        _params: rmcp::model::ElicitRequestParams,
        _context: rmcp::service::RequestContext<RoleClient>,
    ) -> impl Future<Output = Result<rmcp::model::ElicitResult, ErrorData>> + Send + '_ {
        std::future::ready(Err(ErrorData::method_not_found::<
            rmcp::model::ElicitationCreateRequestMethod,
        >()))
    }

    fn on_tool_list_changed(
        &self,
        _context: NotificationContext<RoleClient>,
    ) -> impl Future<Output = ()> + Send + '_ {
        self.events.invalidate(McpCatalogCategory::Tools);
        std::future::ready(())
    }

    fn on_resource_updated(
        &self,
        _params: rmcp::model::ResourceUpdatedNotificationParam,
        _context: NotificationContext<RoleClient>,
    ) -> impl Future<Output = ()> + Send + '_ {
        self.events.invalidate(McpCatalogCategory::Resources);
        self.events
            .invalidate(McpCatalogCategory::ResourceTemplates);
        std::future::ready(())
    }

    fn on_resource_list_changed(
        &self,
        _context: NotificationContext<RoleClient>,
    ) -> impl Future<Output = ()> + Send + '_ {
        self.events.invalidate(McpCatalogCategory::Resources);
        self.events
            .invalidate(McpCatalogCategory::ResourceTemplates);
        std::future::ready(())
    }

    fn on_prompt_list_changed(
        &self,
        _context: NotificationContext<RoleClient>,
    ) -> impl Future<Output = ()> + Send + '_ {
        self.events.invalidate(McpCatalogCategory::Prompts);
        std::future::ready(())
    }
}

#[derive(Default)]
struct StderrRing {
    bytes: VecDeque<u8>,
    total: u64,
}

impl StderrRing {
    fn push(&mut self, chunk: &[u8]) {
        self.total = self.total.saturating_add(chunk.len() as u64);
        for byte in chunk {
            if self.bytes.len() == STDERR_LIMIT {
                self.bytes.pop_front();
            }
            self.bytes.push_back(*byte);
        }
    }

    fn total(&self) -> u64 {
        self.total
    }

    fn retained(&self) -> usize {
        self.bytes.len()
    }
}

struct StdioProcess {
    child: Box<dyn process_wrap::tokio::ChildWrapper>,
}

impl StdioProcess {
    async fn terminate(self) {
        if self
            .terminate_until(Instant::now() + Duration::from_secs(2))
            .await
        {
            logging::debug!(status = "timeout", "connectors.request_finished");
        }
    }

    async fn terminate_until(self, deadline: Instant) -> bool {
        let mut child = self.child;
        if let Err(_error) = child.start_kill() {
            logging::debug!(status = "failed", "connectors.request_finished");
        }
        let remaining = deadline
            .saturating_duration_since(Instant::now())
            .min(Duration::from_secs(2));
        if remaining.is_zero() {
            logging::debug!(status = "failed", "connectors.request_finished");
            return true;
        }
        match tokio::time::timeout(remaining, child.wait()).await {
            Ok(Ok(status)) => {
                let status_code = status
                    .code()
                    .and_then(|code| u64::try_from(code).ok())
                    .unwrap_or(u64::MAX);
                logging::debug!(
                    status = "stopped",
                    status_code = status_code,
                    "connectors.request_finished"
                );
                false
            }
            Ok(Err(_)) => {
                logging::debug!(status = "failed", "connectors.request_finished");
                false
            }
            Err(_) => {
                logging::debug!(status = "failed", "connectors.request_finished");
                true
            }
        }
    }
}

struct ConnectionInner {
    server: McpServerId,
    revision: u64,
    peer: Peer<RoleClient>,
    service: Mutex<Option<RunningService<RoleClient, McpHandler>>>,
    events: EventBus,
    closed: AtomicBool,
    degraded_logged: AtomicBool,
    stdio: Mutex<Option<StdioProcess>>,
    stderr: Option<Arc<Mutex<StderrRing>>>,
    subscription: Mutex<Option<tokio::task::JoinHandle<()>>>,
    cancel: types::CancellationToken,
}

impl Drop for ConnectionInner {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Release);
        self.cancel.cancel();
        if let Some(handle) = lock(&self.subscription).take() {
            handle.abort();
        }
    }
}

impl ConnectionInner {
    fn is_alive(&self) -> bool {
        if self.closed.load(Ordering::Acquire) {
            return false;
        }
        let service = lock(&self.service);
        service.as_ref().is_some_and(|service| !service.is_closed())
    }

    fn ensure_current(&self) -> Result<(), ConnectorError> {
        if self.closed.load(Ordering::Acquire) {
            return Err(ConnectorError::conflict());
        }
        if !self.is_alive() {
            let error = ConnectorError::connection_failed();
            self.note_failure(&error);
            return Err(error);
        }
        Ok(())
    }

    fn capabilities(&self) -> Result<ServerCapabilities, ConnectorError> {
        self.peer
            .peer_info()
            .map(|info| info.capabilities.clone())
            .ok_or_else(ConnectorError::connection_failed)
    }

    fn server_name(&self) -> Option<String> {
        self.peer
            .peer_info()
            .and_then(|info| info.server_info.as_ref().map(|server| server.name.clone()))
    }

    fn note_failure(&self, error: &ConnectorError) {
        let degradable = matches!(
            error.kind(),
            ConnectorErrorCode::ConnectionFailed
                | ConnectorErrorCode::ProtocolError
                | ConnectorErrorCode::McpAuthRequired
                | ConnectorErrorCode::McpResultUnknown
        );
        if !degradable {
            return;
        }
        if !self.degraded_logged.swap(true, Ordering::AcqRel) {
            logging::warn!(
                error.code = %error.code(),
                status = "failed",
                "connectors.connection_state_degraded"
            );
        }
        self.events
            .set_status(McpStatus::Failed { code: error.code() });
    }

    fn start_subscription(&self) {
        let capabilities = match self.peer.peer_info() {
            Some(info) => info.capabilities.clone(),
            None => return,
        };
        let modern = self
            .peer
            .peer_info()
            .is_some_and(|info| info.protocol_version >= ProtocolVersion::V_2026_07_28);
        if !modern {
            return;
        }
        let mut builder = SubscriptionFilter::builder();
        let mut any = false;
        if capabilities
            .tools
            .as_ref()
            .and_then(|capability| capability.list_changed)
            == Some(true)
        {
            builder = builder.tools_list_changed();
            any = true;
        }
        if capabilities
            .resources
            .as_ref()
            .and_then(|capability| capability.list_changed)
            == Some(true)
        {
            builder = builder.resources_list_changed();
            any = true;
        }
        if capabilities
            .prompts
            .as_ref()
            .and_then(|capability| capability.list_changed)
            == Some(true)
        {
            builder = builder.prompts_list_changed();
            any = true;
        }
        if !any {
            return;
        }
        let filter = builder.build();
        let peer = self.peer.clone();
        let events = self.events.clone();
        let cancel = self.cancel.clone();
        let handle = tokio::spawn(async move {
            let mut subscription = match peer.listen(filter).await {
                Ok(subscription) => subscription,
                Err(_error) => return,
            };
            loop {
                tokio::select! {
                    biased;
                    _ = cancel.cancelled() => {
                        if let Err(_error) = subscription.cancel().await {
                            logging::debug!(status = "failed", "connectors.request_finished");
                        }
                        break;
                    }
                    notification = subscription.next() => match notification {
                        Ok(Some(notification)) => events.apply_notification(&notification),
                        Ok(None) => break,
                        Err(_error) => break,
                    },
                }
            }
        });
        *lock(&self.subscription) = Some(handle);
    }

    fn start_watchdog(self: &Arc<Self>) {
        let weak = Arc::downgrade(self);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_millis(250)).await;
                let Some(inner) = weak.upgrade() else {
                    break;
                };
                if inner.closed.load(Ordering::Acquire) {
                    break;
                }
                let alive = {
                    let service = lock(&inner.service);
                    service.as_ref().is_some_and(|service| !service.is_closed())
                };
                if !alive {
                    if !inner.closed.load(Ordering::Acquire) {
                        inner.note_failure(&ConnectorError::connection_failed());
                    }
                    break;
                }
            }
        });
    }

    async fn shutdown(&self, status: McpStatus) {
        self.shutdown_until(status, Instant::now() + CLEANUP_TIMEOUT)
            .await;
    }

    async fn shutdown_until(&self, status: McpStatus, deadline: Instant) -> bool {
        if self.closed.swap(true, Ordering::AcqRel) {
            return false;
        }
        self.events.set_status(status);
        self.cancel.cancel();
        let handle = lock(&self.subscription).take();
        if let Some(handle) = handle {
            handle.abort();
        }
        let mut forced = false;
        let service = lock(&self.service).take();
        if let Some(mut service) = service {
            let deadline = tokio::time::Instant::from_std(deadline);
            match tokio::time::timeout_at(deadline, service.close()).await {
                Ok(Ok(_)) => {}
                Ok(Err(_)) => {
                    logging::debug!(status = "failed", "connectors.request_finished");
                }
                Err(_) => forced = true,
            }
        }
        let process = lock(&self.stdio).take();
        if let Some(process) = process
            && process.terminate_until(deadline).await
        {
            forced = true;
        }
        if let Some(stderr) = &self.stderr {
            let ring = lock(stderr);
            logging::debug!(
                bytes = ring.total(),
                size_bytes = ring.retained(),
                status = "stopped",
                "connectors.request_finished"
            );
        }
        logging::info!(
            server_id = %self.server,
            revision = self.revision,
            status = "stopped",
            "connectors.connection_closed"
        );
        forced
    }

    async fn list_tools_for_test(
        &self,
        context: &RequestContext,
    ) -> Result<Vec<McpTool>, ConnectorError> {
        let capabilities = self.capabilities()?;
        if capabilities.tools.is_none() {
            return Ok(Vec::new());
        }
        let deadline = effective_deadline(context, CATALOG_TIMEOUT);
        let mut budget = PageBudget::new();
        let mut cursor = None;
        let mut tools = Vec::new();
        loop {
            let params = cursor
                .clone()
                .map(|value| PaginatedRequestParams::default().with_cursor(Some(value)));
            let page = self
                .read_request(context, deadline, self.peer.list_tools(params))
                .await?;
            let keep = budget.visit(
                cursor.as_deref(),
                &page.tools,
                page.next_cursor.as_deref(),
                |tool| tool.name.to_string(),
            )?;
            for index in keep {
                tools.push(McpTool::from_remote(
                    (*page
                        .tools
                        .get(index)
                        .ok_or_else(ConnectorError::protocol_error)?)
                    .clone(),
                ));
            }
            match page.next_cursor {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        Ok(tools)
    }

    async fn read_request<T, F>(
        &self,
        context: &RequestContext,
        deadline: Instant,
        request: F,
    ) -> Result<T, ConnectorError>
    where
        F: Future<Output = Result<T, ServiceError>>,
    {
        self.ensure_current()?;
        check_context(context)?;
        let deadline = tokio::time::Instant::from_std(deadline.min(context.deadline()));
        let result = tokio::select! {
            biased;
            _ = context.cancellation().cancelled() => Err(ConnectorError::cancelled()),
            _ = tokio::time::sleep_until(deadline) => Err(ConnectorError::timeout()),
            result = request => result.map_err(map_service_error),
        };
        match result {
            Ok(value) => {
                self.ensure_current()?;
                Ok(value)
            }
            Err(error) => {
                self.note_failure(&error);
                Err(error)
            }
        }
    }
}

#[derive(Clone)]
pub struct McpConnection {
    inner: Arc<ConnectionInner>,
}

impl McpConnection {
    pub fn server(&self) -> McpServerId {
        self.inner.server
    }

    pub fn revision(&self) -> u64 {
        self.inner.revision
    }

    pub fn status(&self) -> McpStatus {
        self.inner.events.status()
    }

    pub fn observe(&self) -> McpObservation {
        self.inner.events.observe()
    }

    pub async fn list_tools(
        &self,
        context: &RequestContext,
    ) -> Result<Vec<McpTool>, ConnectorError> {
        let started = Instant::now();
        self.inner.ensure_current()?;
        let capabilities = self.inner.capabilities()?;
        if capabilities.tools.is_none() {
            return Err(ConnectorError::unsupported());
        }
        let deadline = effective_deadline(context, CATALOG_TIMEOUT);
        let mut budget = PageBudget::new();
        let mut cursor = None;
        let mut tools = Vec::new();
        loop {
            let params = cursor
                .clone()
                .map(|value| PaginatedRequestParams::default().with_cursor(Some(value)));
            let page = match self
                .inner
                .read_request(context, deadline, self.inner.peer.list_tools(params))
                .await
            {
                Ok(page) => page,
                Err(error) => {
                    logging::debug!(
                        server_id = %self.inner.server,
                        revision = self.inner.revision,
                        request = "list_tools",
                        status = "failed",
                        error.code = %error.code(),
                        duration_ms = duration_millis(started),
                        "connectors.request_finished"
                    );
                    return Err(error);
                }
            };
            let keep = budget.visit(
                cursor.as_deref(),
                &page.tools,
                page.next_cursor.as_deref(),
                |tool| tool.name.to_string(),
            )?;
            for index in keep {
                tools.push(McpTool::from_remote(
                    (*page
                        .tools
                        .get(index)
                        .ok_or_else(ConnectorError::protocol_error)?)
                    .clone(),
                ));
            }
            match page.next_cursor {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        self.inner.ensure_current()?;
        logging::debug!(
            server_id = %self.inner.server,
            revision = self.inner.revision,
            request = "list_tools",
            status = "success",
            count = tools.len(),
            duration_ms = duration_millis(started),
            "connectors.request_finished"
        );
        Ok(tools)
    }

    pub async fn call_tool(
        &self,
        name: &str,
        arguments: Value,
        context: &RequestContext,
    ) -> Result<McpToolResult, ConnectorError> {
        let started = Instant::now();
        self.inner.ensure_current()?;
        check_context(context)?;
        let arguments = arguments
            .as_object()
            .cloned()
            .ok_or_else(ConnectorError::invalid_request)?;
        if name.is_empty() || name.len() > ARGUMENT_MAX || name.contains('\0') {
            return Err(ConnectorError::invalid_request());
        }
        let params = CallToolRequestParams::new(name.to_owned()).with_arguments(arguments);
        let deadline = tokio::time::Instant::from_std(effective_deadline(context, TOOL_TIMEOUT));
        let mut request = Box::pin(self.inner.peer.call_tool_once(params));
        let polled = Arc::new(AtomicBool::new(false));
        let poll_mark = polled.clone();
        let request = std::future::poll_fn(move |waker| {
            poll_mark.store(true, Ordering::Relaxed);
            request.as_mut().poll(waker)
        });
        let response = tokio::select! {
            biased;
            _ = context.cancellation().cancelled() => {
                let error = if polled.load(Ordering::Relaxed) {
                    ConnectorError::new(ConnectorErrorCode::McpResultUnknown)
                } else {
                    ConnectorError::cancelled()
                };
                logging::debug!(
                    server_id = %self.inner.server,
                    revision = self.inner.revision,
                    request = "call_tool",
                    status = if error.kind() == ConnectorErrorCode::Cancelled { "cancelled" } else { "failed" },
                    error.code = %error.code(),
                    duration_ms = duration_millis(started),
                    "connectors.request_finished"
                );
                return Err(error);
            }
            _ = tokio::time::sleep_until(deadline) => {
                let error = if polled.load(Ordering::Relaxed) {
                    ConnectorError::new(ConnectorErrorCode::McpResultUnknown)
                } else {
                    ConnectorError::timeout()
                };
                logging::debug!(
                    server_id = %self.inner.server,
                    revision = self.inner.revision,
                    request = "call_tool",
                    status = "failed",
                    error.code = %error.code(),
                    duration_ms = duration_millis(started),
                    "connectors.request_finished"
                );
                return Err(error);
            }
            response = request => response,
        };
        match response {
            Ok(CallToolResponse::Complete(result)) => {
                let result = project_tool_result(result)?;
                logging::debug!(
                    server_id = %self.inner.server,
                    revision = self.inner.revision,
                    request = "call_tool",
                    status = if result.is_error { "failed" } else { "success" },
                    count = result.content.len(),
                    duration_ms = duration_millis(started),
                    "connectors.request_finished"
                );
                Ok(result)
            }
            Ok(CallToolResponse::InputRequired(_)) | Ok(CallToolResponse::Task(_)) => {
                Err(ConnectorError::unsupported())
            }
            Ok(_) => Err(ConnectorError::unsupported()),
            Err(ServiceError::McpError(_error)) => {
                logging::debug!(
                    server_id = %self.inner.server,
                    revision = self.inner.revision,
                    request = "call_tool",
                    status = "failed",
                    error.code = %ConnectorErrorCode::RemoteError.code(),
                    duration_ms = duration_millis(started),
                    "connectors.request_finished"
                );
                Err(ConnectorError::new(ConnectorErrorCode::RemoteError))
            }
            Err(ServiceError::UnexpectedResponse) => {
                Err(ConnectorError::new(ConnectorErrorCode::ProtocolError))
            }
            Err(source) => {
                let error = ConnectorError::new(ConnectorErrorCode::McpResultUnknown);
                if matches!(
                    source,
                    ServiceError::TransportClosed | ServiceError::TransportSend(_)
                ) {
                    self.inner.note_failure(&error);
                }
                logging::debug!(
                    server_id = %self.inner.server,
                    revision = self.inner.revision,
                    request = "call_tool",
                    status = "failed",
                    error.code = %error.code(),
                    duration_ms = duration_millis(started),
                    "connectors.request_finished"
                );
                Err(error)
            }
        }
    }

    pub async fn list_resources(
        &self,
        context: &RequestContext,
    ) -> Result<Vec<McpResource>, ConnectorError> {
        let started = Instant::now();
        self.inner.ensure_current()?;
        let capabilities = self.inner.capabilities()?;
        if capabilities.resources.is_none() {
            return Err(ConnectorError::unsupported());
        }
        let result = self
            .collect_resources(context, effective_deadline(context, CATALOG_TIMEOUT))
            .await
            .inspect_err(|error| {
                logging::debug!(
                    server_id = %self.inner.server,
                    revision = self.inner.revision,
                    request = "list_resources",
                    status = "failed",
                    error.code = %error.code(),
                    duration_ms = duration_millis(started),
                    "connectors.request_finished"
                );
            })?;
        self.inner.ensure_current()?;
        logging::debug!(
            server_id = %self.inner.server,
            revision = self.inner.revision,
            request = "list_resources",
            status = "success",
            count = result.len(),
            duration_ms = duration_millis(started),
            "connectors.request_finished"
        );
        Ok(result)
    }

    async fn collect_resources(
        &self,
        context: &RequestContext,
        deadline: Instant,
    ) -> Result<Vec<McpResource>, ConnectorError> {
        let mut budget = PageBudget::new();
        let mut cursor = None;
        let mut resources = Vec::new();
        loop {
            let params = cursor
                .clone()
                .map(|value| PaginatedRequestParams::default().with_cursor(Some(value)));
            let page = self
                .inner
                .read_request(context, deadline, self.inner.peer.list_resources(params))
                .await?;
            let keep = budget.visit(
                cursor.as_deref(),
                &page.resources,
                page.next_cursor.as_deref(),
                |resource| resource.uri.clone(),
            )?;
            for index in keep {
                let resource = &page.resources[index];
                resources.push(McpResource {
                    uri: resource.uri.clone(),
                    name: resource.name.clone(),
                    title: resource.title.clone(),
                    description: resource.description.clone(),
                    mime_type: resource.mime_type.clone(),
                    size: resource.size,
                });
            }
            match page.next_cursor {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        Ok(resources)
    }

    pub async fn list_resource_templates(
        &self,
        context: &RequestContext,
    ) -> Result<Vec<McpResourceTemplate>, ConnectorError> {
        let started = Instant::now();
        self.inner.ensure_current()?;
        let capabilities = self.inner.capabilities()?;
        if capabilities.resources.is_none() {
            return Err(ConnectorError::unsupported());
        }
        let deadline = effective_deadline(context, CATALOG_TIMEOUT);
        let mut budget = PageBudget::new();
        let mut cursor = None;
        let mut templates = Vec::new();
        loop {
            let params = cursor
                .clone()
                .map(|value| PaginatedRequestParams::default().with_cursor(Some(value)));
            let page = match self
                .inner
                .read_request(
                    context,
                    deadline,
                    self.inner.peer.list_resource_templates(params),
                )
                .await
            {
                Ok(page) => page,
                Err(error) => {
                    logging::debug!(
                        server_id = %self.inner.server,
                        revision = self.inner.revision,
                        request = "list_resource_templates",
                        status = "failed",
                        error.code = %error.code(),
                        duration_ms = duration_millis(started),
                        "connectors.request_finished"
                    );
                    return Err(error);
                }
            };
            let keep = budget.visit(
                cursor.as_deref(),
                &page.resource_templates,
                page.next_cursor.as_deref(),
                |template| template.uri_template.clone(),
            )?;
            for index in keep {
                let template = &page.resource_templates[index];
                templates.push(McpResourceTemplate {
                    uri_template: template.uri_template.clone(),
                    name: template.name.clone(),
                    title: template.title.clone(),
                    description: template.description.clone(),
                    mime_type: template.mime_type.clone(),
                });
            }
            match page.next_cursor {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        self.inner.ensure_current()?;
        logging::debug!(
            server_id = %self.inner.server,
            revision = self.inner.revision,
            request = "list_resource_templates",
            status = "success",
            count = templates.len(),
            duration_ms = duration_millis(started),
            "connectors.request_finished"
        );
        Ok(templates)
    }

    pub async fn read_resource(
        &self,
        uri: &str,
        context: &RequestContext,
    ) -> Result<Vec<McpResourceContent>, ConnectorError> {
        let started = Instant::now();
        self.inner.ensure_current()?;
        let capabilities = self.inner.capabilities()?;
        if capabilities.resources.is_none() {
            return Err(ConnectorError::unsupported());
        }
        if uri.is_empty() || uri.len() > ARGUMENT_MAX || uri.contains('\0') {
            return Err(ConnectorError::invalid_request());
        }
        let params = ReadResourceRequestParams::new(uri.to_owned());
        let result = self
            .inner
            .read_request(
                context,
                effective_deadline(context, CATALOG_TIMEOUT),
                self.inner.peer.read_resource(params),
            )
            .await;
        let result = match result {
            Ok(result) => result,
            Err(error) => {
                logging::debug!(
                    server_id = %self.inner.server,
                    revision = self.inner.revision,
                    request = "read_resource",
                    status = "failed",
                    error.code = %error.code(),
                    duration_ms = duration_millis(started),
                    "connectors.request_finished"
                );
                return Err(error);
            }
        };
        let mut contents = Vec::with_capacity(result.contents.len());
        for content in result.contents {
            contents.push(resource_content(content)?);
        }
        logging::debug!(
            server_id = %self.inner.server,
            revision = self.inner.revision,
            request = "read_resource",
            status = "success",
            count = contents.len(),
            duration_ms = duration_millis(started),
            "connectors.request_finished"
        );
        Ok(contents)
    }

    pub async fn list_prompts(
        &self,
        context: &RequestContext,
    ) -> Result<Vec<McpPrompt>, ConnectorError> {
        let started = Instant::now();
        self.inner.ensure_current()?;
        let capabilities = self.inner.capabilities()?;
        if capabilities.prompts.is_none() {
            return Err(ConnectorError::unsupported());
        }
        let deadline = effective_deadline(context, CATALOG_TIMEOUT);
        let mut budget = PageBudget::new();
        let mut cursor = None;
        let mut prompts = Vec::new();
        loop {
            let params = cursor
                .clone()
                .map(|value| PaginatedRequestParams::default().with_cursor(Some(value)));
            let page = match self
                .inner
                .read_request(context, deadline, self.inner.peer.list_prompts(params))
                .await
            {
                Ok(page) => page,
                Err(error) => {
                    logging::debug!(
                        server_id = %self.inner.server,
                        revision = self.inner.revision,
                        request = "list_prompts",
                        status = "failed",
                        error.code = %error.code(),
                        duration_ms = duration_millis(started),
                        "connectors.request_finished"
                    );
                    return Err(error);
                }
            };
            let keep = budget.visit(
                cursor.as_deref(),
                &page.prompts,
                page.next_cursor.as_deref(),
                |prompt| prompt.name.clone(),
            )?;
            for index in keep {
                prompts.push(prompt_from_remote(&page.prompts[index]));
            }
            match page.next_cursor {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        self.inner.ensure_current()?;
        logging::debug!(
            server_id = %self.inner.server,
            revision = self.inner.revision,
            request = "list_prompts",
            status = "success",
            count = prompts.len(),
            duration_ms = duration_millis(started),
            "connectors.request_finished"
        );
        Ok(prompts)
    }

    pub async fn get_prompt(
        &self,
        name: &str,
        arguments: BTreeMap<String, String>,
        context: &RequestContext,
    ) -> Result<McpPromptResult, ConnectorError> {
        let started = Instant::now();
        self.inner.ensure_current()?;
        let capabilities = self.inner.capabilities()?;
        if capabilities.prompts.is_none() {
            return Err(ConnectorError::unsupported());
        }
        if name.is_empty() || name.len() > ARGUMENT_MAX || name.contains('\0') {
            return Err(ConnectorError::invalid_request());
        }
        let mut values = JsonObject::new();
        for (key, value) in arguments {
            if key.is_empty()
                || key.chars().count() > ARGUMENT_MAX
                || key.contains('\0')
                || value.chars().count() > ARGUMENT_MAX
                || value.contains('\0')
            {
                return Err(ConnectorError::invalid_request());
            }
            values.insert(key, Value::String(value));
        }
        let params = GetPromptRequestParams::new(name.to_owned()).with_arguments(values);
        let result = self
            .inner
            .read_request(
                context,
                effective_deadline(context, CATALOG_TIMEOUT),
                self.inner.peer.get_prompt(params),
            )
            .await;
        let result = match result {
            Ok(result) => result,
            Err(error) => {
                logging::debug!(
                    server_id = %self.inner.server,
                    revision = self.inner.revision,
                    request = "get_prompt",
                    status = "failed",
                    error.code = %error.code(),
                    duration_ms = duration_millis(started),
                    "connectors.request_finished"
                );
                return Err(error);
            }
        };
        let messages = prompt_messages(result)?;
        logging::debug!(
            server_id = %self.inner.server,
            revision = self.inner.revision,
            request = "get_prompt",
            status = "success",
            count = messages.messages.len(),
            duration_ms = duration_millis(started),
            "connectors.request_finished"
        );
        Ok(messages)
    }
}

struct PageBudget {
    pages: usize,
    items: usize,
    bytes: usize,
    cursors: HashSet<String>,
    identifiers: HashSet<String>,
}

impl PageBudget {
    fn new() -> Self {
        Self {
            pages: 0,
            items: 0,
            bytes: 0,
            cursors: HashSet::new(),
            identifiers: HashSet::new(),
        }
    }

    fn visit<T: Serialize>(
        &mut self,
        cursor: Option<&str>,
        items: &[T],
        next_cursor: Option<&str>,
        identifier: impl Fn(&T) -> String,
    ) -> Result<Vec<usize>, ConnectorError> {
        if self.pages >= CATALOG_MAX_PAGES {
            return Err(ConnectorError::too_large());
        }
        self.pages += 1;
        let serialized = serde_json::to_vec(items).map_err(|_| ConnectorError::protocol_error())?;
        let cursor_bytes = next_cursor.map_or(0, str::len);
        self.bytes = self
            .bytes
            .saturating_add(serialized.len())
            .saturating_add(cursor_bytes);
        if self.bytes > STREAM_LIMIT {
            return Err(ConnectorError::too_large());
        }
        if let Some(next) = next_cursor
            && !self.cursors.insert(next.to_owned())
        {
            return Err(ConnectorError::protocol_error());
        }
        if let Some(current) = cursor {
            self.cursors.insert(current.to_owned());
        }
        let mut keep = Vec::new();
        for (index, item) in items.iter().enumerate() {
            if !self.identifiers.insert(identifier(item)) {
                continue;
            }
            self.items = self.items.saturating_add(1);
            if self.items > CATALOG_MAX_ITEMS {
                return Err(ConnectorError::too_large());
            }
            keep.push(index);
        }
        Ok(keep)
    }
}

#[derive(Clone)]
struct ServerSlot {
    state: Arc<Mutex<SlotState>>,
    version: watch::Sender<u64>,
    closed: Arc<AtomicBool>,
    degraded_logged: Arc<AtomicBool>,
}

fn bump_version(slot: &ServerSlot) {
    let next = slot.version.borrow().wrapping_add(1);
    slot.version.send_replace(next);
}

enum SlotState {
    Empty,
    Connecting {
        revision: u64,
        cancel: types::CancellationToken,
    },
    Ready {
        revision: u64,
        connection: Arc<ConnectionInner>,
    },
    Failed {
        revision: u64,
        error: ConnectorError,
    },
}

pub struct McpClient {
    registry: Arc<Mutex<HashMap<McpServerId, ServerSlot>>>,
    http: reqwest::Client,
    closed: AtomicBool,
}

impl McpClient {
    pub fn new() -> Result<Self, ConnectorError> {
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .no_proxy()
            .build()
            .map_err(|_| ConnectorError::connection_failed())?;
        Ok(Self {
            registry: Arc::new(Mutex::new(HashMap::new())),
            http,
            closed: AtomicBool::new(false),
        })
    }

    fn ensure_open(&self) -> Result<(), ConnectorError> {
        if self.closed.load(Ordering::Acquire) {
            return Err(ConnectorError::conflict());
        }
        Ok(())
    }

    pub async fn connect(
        &self,
        config: McpConnectConfig,
        context: &RequestContext,
    ) -> Result<McpConnection, ConnectorError> {
        self.ensure_open()?;
        validate_connect_config(&config)?;
        let slot = {
            let mut registry = lock(&self.registry);
            if self.closed.load(Ordering::Acquire) {
                return Err(ConnectorError::conflict());
            }
            registry
                .entry(config.server)
                .or_insert_with(|| {
                    let (version, _) = watch::channel(0);
                    ServerSlot {
                        state: Arc::new(Mutex::new(SlotState::Empty)),
                        version,
                        closed: Arc::new(AtomicBool::new(false)),
                        degraded_logged: Arc::new(AtomicBool::new(false)),
                    }
                })
                .clone()
        };
        if slot.closed.load(Ordering::Acquire) {
            return Err(ConnectorError::conflict());
        }
        let mut receiver = slot.version.subscribe();
        let started = Instant::now();
        let connect_deadline = context.deadline().min(started + CONNECT_TIMEOUT);
        let mut waited = false;
        loop {
            check_context(context)?;
            if slot.closed.load(Ordering::Acquire) {
                return Err(ConnectorError::conflict());
            }
            let mut shutdown = None;
            enum Step {
                Return(McpConnection),
                Wait,
                Start(types::CancellationToken),
                Restart,
                Failed(ConnectorError),
                Closed,
            }
            let step = {
                let mut state = lock(&slot.state);
                if slot.closed.load(Ordering::Acquire) {
                    Step::Closed
                } else {
                    match &*state {
                        SlotState::Ready {
                            revision,
                            connection,
                        } if *revision == config.revision && connection.is_alive() => {
                            Step::Return(McpConnection {
                                inner: connection.clone(),
                            })
                        }
                        SlotState::Ready { .. } => {
                            if let SlotState::Ready { connection, .. } =
                                std::mem::replace(&mut *state, SlotState::Empty)
                            {
                                shutdown = Some(connection);
                            }
                            Step::Restart
                        }
                        SlotState::Connecting { revision, .. } if *revision == config.revision => {
                            Step::Wait
                        }
                        SlotState::Connecting { cancel, .. } => {
                            cancel.cancel();
                            Step::Wait
                        }
                        SlotState::Failed { revision, error }
                            if *revision == config.revision && waited =>
                        {
                            Step::Failed(error.clone())
                        }
                        SlotState::Failed { .. } | SlotState::Empty => {
                            let cancel = types::CancellationToken::new();
                            *state = SlotState::Connecting {
                                revision: config.revision,
                                cancel: cancel.clone(),
                            };
                            Step::Start(cancel)
                        }
                    }
                }
            };
            if let Some(connection) = shutdown {
                let shutdown_deadline = connect_deadline.min(Instant::now() + CLEANUP_TIMEOUT);
                connection
                    .shutdown_until(McpStatus::Disabled, shutdown_deadline)
                    .await;
            }
            match step {
                Step::Closed => return Err(ConnectorError::conflict()),
                Step::Return(connection) => {
                    logging::info!(
                        server_id = %config.server,
                        revision = config.revision,
                        status = "success",
                        duration_ms = duration_millis(started),
                        "connectors.connection_established"
                    );
                    return Ok(connection);
                }
                Step::Start(cancel) => {
                    slot.degraded_logged.store(false, Ordering::Release);
                    spawn_connect(self.http.clone(), slot.clone(), config.clone(), cancel);
                    waited = true;
                }
                Step::Failed(error) => return Err(error),
                Step::Restart => continue,
                Step::Wait => {
                    waited = true;
                    let deadline = tokio::time::Instant::from_std(connect_deadline);
                    tokio::select! {
                        biased;
                        _ = context.cancellation().cancelled() => return Err(ConnectorError::cancelled()),
                        _ = tokio::time::sleep_until(deadline) => return Err(ConnectorError::timeout()),
                        result = receiver.changed() => {
                            if result.is_err() {
                                return Err(ConnectorError::conflict());
                            }
                        }
                    }
                }
            }
        }
    }

    pub async fn test(
        &self,
        config: McpConnectConfig,
        context: &RequestContext,
    ) -> Result<McpTestReport, ConnectorError> {
        self.ensure_open()?;
        validate_connect_config(&config)?;
        let inner = open_connection(&self.http, &config, Some(context)).await?;
        let result = inner.list_tools_for_test(context).await;
        let report = match result {
            Ok(tools) => Ok(McpTestReport::new(inner.server_name(), tools)),
            Err(error) => Err(error),
        };
        inner.shutdown(McpStatus::Disabled).await;
        report
    }

    pub async fn disconnect(
        &self,
        server: McpServerId,
        context: &RequestContext,
    ) -> Result<(), ConnectorError> {
        let started = Instant::now();
        let deadline = effective_deadline(context, CLOSE_TIMEOUT);
        let slot = lock(&self.registry).remove(&server);
        if let Some(slot) = slot {
            let (connection, cancel, mut receiver) = {
                let mut state = lock(&slot.state);
                slot.closed.store(true, Ordering::Release);
                let (connection, cancel) = match std::mem::replace(&mut *state, SlotState::Empty) {
                    SlotState::Ready { connection, .. } => (Some(connection), None),
                    SlotState::Connecting { cancel, .. } => (None, Some(cancel)),
                    SlotState::Failed { .. } | SlotState::Empty => (None, None),
                };
                bump_version(&slot);
                let receiver = slot.version.subscribe();
                (connection, cancel, receiver)
            };
            let connecting = if let Some(cancel) = cancel {
                cancel.cancel();
                true
            } else {
                false
            };
            if let Some(connection) = connection
                && connection
                    .shutdown_until(McpStatus::Disabled, deadline)
                    .await
            {
                logging::warn!(
                    connections = 1,
                    duration_ms = duration_millis(started),
                    status = "forced",
                    "connectors.connections_force_terminated"
                );
            }
            if connecting {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if !remaining.is_zero() {
                    match tokio::time::timeout(remaining, receiver.changed()).await {
                        Ok(Ok(())) | Ok(Err(_)) | Err(_) => {}
                    }
                }
            }
        }
        Ok(())
    }

    pub async fn close(&self, context: &RequestContext) -> Result<(), ConnectorError> {
        let started = Instant::now();
        let deadline = effective_deadline(context, CLOSE_TIMEOUT);
        let slots: Vec<ServerSlot> = {
            let mut registry = lock(&self.registry);
            if self.closed.swap(true, Ordering::AcqRel) {
                return Ok(());
            }
            registry.drain().map(|(_, slot)| slot).collect()
        };
        let mut connections = Vec::new();
        let mut connecting = Vec::new();
        for slot in slots {
            let (connection, cancel, receiver) = {
                let mut state = lock(&slot.state);
                slot.closed.store(true, Ordering::Release);
                let (connection, cancel) = match std::mem::replace(&mut *state, SlotState::Empty) {
                    SlotState::Ready { connection, .. } => (Some(connection), None),
                    SlotState::Connecting { cancel, .. } => (None, Some(cancel)),
                    SlotState::Failed { .. } | SlotState::Empty => (None, None),
                };
                bump_version(&slot);
                let receiver = slot.version.subscribe();
                (connection, cancel, receiver)
            };
            if let Some(connection) = connection {
                connections.push(connection);
            }
            if let Some(cancel) = cancel {
                cancel.cancel();
                connecting.push(receiver);
            }
        }
        let shutdowns = connections
            .iter()
            .map(|connection| connection.shutdown_until(McpStatus::Disabled, deadline));
        let timeout_deadline = tokio::time::Instant::from_std(deadline);
        let connect_waits = connecting.into_iter().map(|mut receiver| async move {
            match tokio::time::timeout_at(timeout_deadline, receiver.changed()).await {
                Ok(Ok(())) | Ok(Err(_)) | Err(_) => {}
            }
        });
        let (forced, _) = tokio::join!(join_all(shutdowns), join_all(connect_waits));
        let forced = forced.iter().filter(|forced| **forced).count();
        if forced > 0 {
            logging::warn!(
                connections = forced,
                duration_ms = duration_millis(started),
                status = "forced",
                "connectors.connections_force_terminated"
            );
        }
        Ok(())
    }
}

fn spawn_connect(
    http: reqwest::Client,
    slot: ServerSlot,
    config: McpConnectConfig,
    cancel: types::CancellationToken,
) {
    tokio::spawn(async move {
        let inner = open_connection_with_timeout(&http, &config, CONNECT_TIMEOUT, cancel).await;
        let stale = {
            let mut state = lock(&slot.state);
            let still_current = !slot.closed.load(Ordering::Acquire)
                && matches!(
                    &*state,
                    SlotState::Connecting { revision, .. } if *revision == config.revision
                );
            if !still_current {
                Some(inner)
            } else {
                match inner {
                    Ok(connection) => {
                        let connection = Arc::new(connection);
                        connection.start_watchdog();
                        *state = SlotState::Ready {
                            revision: config.revision,
                            connection,
                        };
                    }
                    Err(error) => {
                        if !matches!(error.kind(), ConnectorErrorCode::Cancelled)
                            && !slot.degraded_logged.swap(true, Ordering::AcqRel)
                        {
                            logging::warn!(
                                error.code = %error.code(),
                                status = "failed",
                                "connectors.connection_state_degraded"
                            );
                        }
                        *state = SlotState::Failed {
                            revision: config.revision,
                            error,
                        };
                    }
                }
                None
            }
        };
        if let Some(Ok(connection)) = stale {
            Arc::new(connection).shutdown(McpStatus::Disabled).await;
        }
        bump_version(&slot);
    });
}

async fn open_connection_with_timeout(
    http: &reqwest::Client,
    config: &McpConnectConfig,
    timeout: Duration,
    cancel: types::CancellationToken,
) -> Result<ConnectionInner, ConnectorError> {
    let context = RequestContext::new(Instant::now() + timeout, cancel);
    open_connection(http, config, Some(&context)).await
}

async fn open_connection(
    http: &reqwest::Client,
    config: &McpConnectConfig,
    context: Option<&RequestContext>,
) -> Result<ConnectionInner, ConnectorError> {
    if let Some(context) = context {
        check_context(context)?;
    }
    let events = EventBus::new(config.revision);
    let handler = McpHandler {
        events: events.clone(),
    };
    let lifecycle = ClientLifecycleMode::Auto {
        preferred_versions: vec![ProtocolVersion::V_2026_07_28, ProtocolVersion::V_2025_11_25],
        legacy_version: Some(ProtocolVersion::V_2025_11_25),
    };
    let cancel = types::CancellationToken::new();
    match &config.transport {
        McpTransport::Stdio {
            command,
            args,
            env,
            cwd,
        } => {
            let program = config
                .executable
                .clone()
                .unwrap_or_else(|| PathBuf::from(command));
            if !program.is_absolute() {
                return Err(ConnectorError::invalid_request());
            }
            let (process, stdin, stdout, stderr) =
                spawn_stdio(&program, args, env, cwd.as_deref()).await?;
            let stderr_ring = Arc::new(Mutex::new(StderrRing::default()));
            let ring = Arc::clone(&stderr_ring);
            tokio::spawn(async move {
                let mut stderr = stderr;
                let mut buffer = [0_u8; 4096];
                loop {
                    match stderr.read(&mut buffer).await {
                        Ok(0) => break,
                        Ok(read) => lock(&ring).push(&buffer[..read]),
                        Err(_error) => break,
                    }
                }
            });
            let transport =
                AsyncRwTransport::new_client(stdout, stdin).with_max_line_length(STREAM_LIMIT);
            let serve =
                serve_client_with_lifecycle_and_ct(handler, transport, lifecycle, cancel.clone());
            tokio::pin!(serve);
            let result = match context {
                Some(context) => {
                    let deadline = tokio::time::Instant::from_std(effective_deadline(
                        context,
                        CONNECT_TIMEOUT,
                    ));
                    tokio::select! {
                        biased;
                        _ = context.cancellation().cancelled() => Err(ConnectorError::cancelled()),
                        _ = tokio::time::sleep_until(deadline) => Err(ConnectorError::timeout()),
                        result = &mut serve => result.map_err(map_connect_error),
                    }
                }
                None => (&mut serve).await.map_err(map_connect_error),
            };
            let service = match result {
                Ok(service) => service,
                Err(error) => {
                    process.terminate().await;
                    return Err(error);
                }
            };
            let inner = ConnectionInner {
                server: config.server,
                revision: config.revision,
                peer: service.peer().clone(),
                service: Mutex::new(Some(service)),
                events,
                closed: AtomicBool::new(false),
                degraded_logged: AtomicBool::new(false),
                stdio: Mutex::new(Some(process)),
                stderr: Some(stderr_ring),
                subscription: Mutex::new(None),
                cancel,
            };
            inner.start_subscription();
            inner.events.set_status(McpStatus::Connected);
            Ok(inner)
        }
        McpTransport::StreamableHttp { url, headers } => {
            let transport_config = http_transport_config(config, url, headers)?;
            let transport =
                StreamableHttpClientTransport::with_client(http.clone(), transport_config);
            let serve =
                serve_client_with_lifecycle_and_ct(handler, transport, lifecycle, cancel.clone());
            tokio::pin!(serve);
            let service = match context {
                Some(context) => {
                    let deadline = tokio::time::Instant::from_std(effective_deadline(
                        context,
                        CONNECT_TIMEOUT,
                    ));
                    tokio::select! {
                        biased;
                        _ = context.cancellation().cancelled() => return Err(ConnectorError::cancelled()),
                        _ = tokio::time::sleep_until(deadline) => return Err(ConnectorError::timeout()),
                        result = &mut serve => result.map_err(map_connect_error)?,
                    }
                }
                None => (&mut serve).await.map_err(map_connect_error)?,
            };
            let inner = ConnectionInner {
                server: config.server,
                revision: config.revision,
                peer: service.peer().clone(),
                service: Mutex::new(Some(service)),
                events,
                closed: AtomicBool::new(false),
                degraded_logged: AtomicBool::new(false),
                stdio: Mutex::new(None),
                stderr: None,
                subscription: Mutex::new(None),
                cancel,
            };
            inner.start_subscription();
            inner.events.set_status(McpStatus::Connected);
            Ok(inner)
        }
    }
}

fn http_transport_config(
    config: &McpConnectConfig,
    url: &str,
    headers: &BTreeMap<String, String>,
) -> Result<StreamableHttpClientTransportConfig, ConnectorError> {
    let parsed = validate_http_url(url)?;
    let loopback = parsed.host_str().is_some_and(is_loopback_host);
    if parsed.scheme() == "http" && !loopback {
        if !config.allow_non_loopback_http {
            return Err(ConnectorError::permission_denied());
        }
        let sensitive = headers
            .keys()
            .map(String::as_str)
            .chain(config.secret_headers.keys().map(String::as_str))
            .any(is_sensitive_header);
        if sensitive {
            return Err(ConnectorError::invalid_request());
        }
    }
    let mut custom_headers = HashMap::new();
    for (name, value) in &config.secret_headers {
        let header_name = validate_header_name(name)?;
        let mut header_value =
            HeaderValue::from_str(value.expose()).map_err(|_| ConnectorError::invalid_request())?;
        header_value.set_sensitive(true);
        custom_headers.insert(header_name, header_value);
    }
    Ok(
        StreamableHttpClientTransportConfig::with_uri(url.to_owned())
            .reinit_on_expired_session(false)
            .max_sse_event_size(STREAM_LIMIT)
            .max_json_response_size(STREAM_LIMIT)
            .custom_headers(custom_headers),
    )
}

fn map_service_error(error: ServiceError) -> ConnectorError {
    if error.is_authorization_required() {
        return ConnectorError::new(ConnectorErrorCode::McpAuthRequired);
    }
    match error {
        ServiceError::McpError(_) => ConnectorError::new(ConnectorErrorCode::RemoteError),
        ServiceError::UnexpectedResponse => ConnectorError::new(ConnectorErrorCode::ProtocolError),
        ServiceError::Cancelled { .. } => ConnectorError::cancelled(),
        ServiceError::Timeout { .. } => ConnectorError::timeout(),
        ServiceError::InputRequiredRoundsExceeded { .. } => ConnectorError::unsupported(),
        ServiceError::ListPaginationExceeded { .. } => ConnectorError::too_large(),
        ServiceError::SubscriptionLagged { .. } => ConnectorError::protocol_error(),
        ServiceError::TransportClosed => ConnectorError::connection_failed(),
        ServiceError::TransportSend(_) => ConnectorError::connection_failed(),
        _ => ConnectorError::connection_failed(),
    }
}

fn map_connect_error(error: rmcp::service::ClientInitializeError) -> ConnectorError {
    if error.auth_challenge().is_some() {
        return ConnectorError::new(ConnectorErrorCode::McpAuthRequired);
    }
    match error {
        rmcp::service::ClientInitializeError::Cancelled => ConnectorError::cancelled(),
        rmcp::service::ClientInitializeError::NoCompatibleProtocolVersion { .. } => {
            ConnectorError::unsupported()
        }
        rmcp::service::ClientInitializeError::NoPreferredProtocolVersion => {
            ConnectorError::invalid_request()
        }
        rmcp::service::ClientInitializeError::JsonRpcError(_) => {
            ConnectorError::new(ConnectorErrorCode::RemoteError)
        }
        rmcp::service::ClientInitializeError::TransportError { .. }
        | rmcp::service::ClientInitializeError::ConnectionClosed(_) => {
            ConnectorError::connection_failed()
        }
        rmcp::service::ClientInitializeError::LegacyFallbackFailed { fallback, .. } => {
            map_connect_error(*fallback)
        }
        rmcp::service::ClientInitializeError::ExpectedInitResponse(_)
        | rmcp::service::ClientInitializeError::ExpectedInitResult(_)
        | rmcp::service::ClientInitializeError::ConflictInitResponseId(_, _)
        | rmcp::service::ClientInitializeError::UncorrelatedErrorResponse { .. } => {
            ConnectorError::protocol_error()
        }
        _ => ConnectorError::connection_failed(),
    }
}

fn validate_connect_config(config: &McpConnectConfig) -> Result<(), ConnectorError> {
    match &config.transport {
        McpTransport::Stdio {
            command,
            args,
            env,
            cwd,
        } => {
            validate_name(command, ARGUMENT_MAX)?;
            if command.trim().is_empty() {
                return Err(ConnectorError::invalid_request());
            }
            if args.len() > ARGUMENT_LIMIT {
                return Err(ConnectorError::invalid_request());
            }
            for argument in args {
                validate_text(argument, ARGUMENT_MAX)?;
            }
            validate_env(env)?;
            if let Some(cwd) = cwd {
                let cwd = cwd.to_str().ok_or_else(ConnectorError::invalid_request)?;
                validate_text(cwd, ARGUMENT_MAX)?;
                if !PathBuf::from(cwd).is_absolute() {
                    return Err(ConnectorError::invalid_request());
                }
            }
            if let Some(executable) = &config.executable {
                if !executable.is_absolute() {
                    return Err(ConnectorError::invalid_request());
                }
            } else if !PathBuf::from(command).is_absolute() {
                return Err(ConnectorError::invalid_request());
            }
        }
        McpTransport::StreamableHttp { url, headers } => {
            validate_http_url(url)?;
            validate_headers(headers)?;
            for value in config.secret_headers.values() {
                validate_header_value(value.expose())?;
            }
        }
    }
    Ok(())
}

fn validate_name(value: &str, limit: usize) -> Result<(), ConnectorError> {
    validate_text(value, limit)
}

fn validate_text(value: &str, limit: usize) -> Result<(), ConnectorError> {
    if value.contains('\0') || value.chars().count() > limit {
        return Err(ConnectorError::invalid_request());
    }
    Ok(())
}

fn validate_header_value(value: &str) -> Result<(), ConnectorError> {
    if value.chars().count() > ARGUMENT_MAX || HeaderValue::from_str(value).is_err() {
        return Err(ConnectorError::invalid_request());
    }
    Ok(())
}

fn validate_env(env: &BTreeMap<String, String>) -> Result<(), ConnectorError> {
    for (name, value) in env {
        validate_env_name(name)?;
        validate_text(value, ARGUMENT_MAX)?;
    }
    Ok(())
}

fn validate_env_name(name: &str) -> Result<(), ConnectorError> {
    if name.is_empty()
        || name.chars().count() > HEADER_NAME_LIMIT
        || !name.bytes().enumerate().all(|(index, byte)| {
            byte == b'_' || byte.is_ascii_alphanumeric() && !(index == 0 && byte.is_ascii_digit())
        })
    {
        return Err(ConnectorError::invalid_request());
    }
    Ok(())
}

fn validate_headers(headers: &BTreeMap<String, String>) -> Result<(), ConnectorError> {
    for (name, value) in headers {
        validate_header_name(name)?;
        if value.contains('\0') || value.chars().count() > ARGUMENT_MAX {
            return Err(ConnectorError::invalid_request());
        }
    }
    Ok(())
}

fn validate_header_name(name: &str) -> Result<HeaderName, ConnectorError> {
    if name.is_empty() || name.chars().count() > HEADER_NAME_LIMIT {
        return Err(ConnectorError::invalid_request());
    }
    let header =
        HeaderName::from_bytes(name.as_bytes()).map_err(|_| ConnectorError::invalid_request())?;
    if forbidden_header(&header) {
        return Err(ConnectorError::invalid_request());
    }
    Ok(header)
}

fn forbidden_header(header: &HeaderName) -> bool {
    let name = header.as_str();
    matches!(
        name,
        "mcp-method"
            | "mcp-name"
            | "mcp-protocol-version"
            | "mcp-session-id"
            | "last-event-id"
            | "host"
            | "content-length"
            | "content-type"
            | "accept"
            | "connection"
            | "transfer-encoding"
            | "te"
            | "trailer"
            | "upgrade"
            | "keep-alive"
            | "proxy-connection"
            | "proxy-authorization"
            | "location"
            | "referer"
            | "refresh"
    ) || name.starts_with("mcp-param-")
}

fn is_sensitive_header(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    matches!(
        name.as_str(),
        "authorization" | "proxy-authorization" | "cookie" | "set-cookie" | "x-api-key" | "api-key"
    ) || name.contains("token")
        || name.contains("secret")
        || name.contains("password")
        || name.contains("credential")
        || name.contains("auth")
        || name.contains("apikey")
}

fn validate_http_url(value: &str) -> Result<Url, ConnectorError> {
    validate_text(value, ARGUMENT_MAX)?;
    let parsed = Url::parse(value).map_err(|_| ConnectorError::invalid_request())?;
    if !matches!(parsed.scheme(), "http" | "https")
        || parsed.host_str().is_none()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.fragment().is_some()
    {
        return Err(ConnectorError::invalid_request());
    }
    Ok(parsed)
}

pub fn is_loopback_host(host: &str) -> bool {
    let host = host.strip_suffix('.').unwrap_or(host);
    let address = host
        .strip_prefix('[')
        .and_then(|inner| inner.strip_suffix(']'))
        .unwrap_or(host);
    match address.parse::<IpAddr>() {
        Ok(address) => address.is_loopback(),
        Err(_) => {
            let mut labels = host.rsplit('.');
            labels
                .next()
                .is_some_and(|label| label.eq_ignore_ascii_case("localhost"))
                && labels.all(|label| !label.is_empty())
        }
    }
}

fn import_entries(value: Value) -> Result<Vec<(Option<String>, Value)>, ConnectorError> {
    match value {
        Value::Object(mut map) => {
            if let Some(servers) = map.remove("mcpServers") {
                let servers = servers
                    .as_object()
                    .cloned()
                    .ok_or_else(ConnectorError::invalid_request)?;
                Ok(servers
                    .into_iter()
                    .map(|(name, value)| (Some(name), value))
                    .collect())
            } else {
                Ok(vec![(None, Value::Object(map))])
            }
        }
        Value::Array(items) => Ok(items.into_iter().map(|value| (None, value)).collect()),
        _ => Err(ConnectorError::invalid_request()),
    }
}

fn draft_from_object(
    object: &Map<String, Value>,
    outer_name: Option<&str>,
    import: bool,
) -> Result<(McpServerDraft, Map<String, Value>), ConnectorError> {
    let mut known: BTreeSet<&str> = [
        "name",
        "enabled",
        "transport",
        "command",
        "args",
        "env",
        "cwd",
        "url",
        "headers",
    ]
    .into_iter()
    .collect();
    if import {
        known.extend(["type", "disabled", "id"]);
    }
    let mut unknown = Map::new();
    for key in object.keys() {
        if !known.contains(key.as_str()) {
            if import {
                return Err(ConnectorError::invalid_request());
            }
            if let Some(value) = object.get(key) {
                unknown.insert(key.clone(), value.clone());
            }
        }
    }
    let name = match outer_name {
        Some(name) => name.to_owned(),
        None => object
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(ConnectorError::invalid_request)?
            .to_owned(),
    };
    let name = name.trim();
    if name.is_empty() || name.chars().count() > NAME_LIMIT || name.contains('\0') {
        return Err(ConnectorError::invalid_request());
    }
    let enabled = resolve_enabled(object, import)?;
    let transport = if import {
        import_transport(object)?
    } else {
        record_transport(object)?
    };
    Ok((
        McpServerDraft {
            name: name.to_owned(),
            enabled,
            transport,
        },
        unknown,
    ))
}

fn resolve_enabled(object: &Map<String, Value>, import: bool) -> Result<bool, ConnectorError> {
    let enabled = match object.get("enabled") {
        Some(Value::Bool(value)) => Some(*value),
        Some(_) => return Err(ConnectorError::invalid_request()),
        None => None,
    };
    if !import {
        return Ok(enabled.unwrap_or(true));
    }
    let disabled = match object.get("disabled") {
        Some(Value::Bool(value)) => Some(*value),
        Some(_) => return Err(ConnectorError::invalid_request()),
        None => None,
    };
    match (enabled, disabled) {
        (Some(enabled), Some(disabled)) if enabled == disabled => {
            Err(ConnectorError::invalid_request())
        }
        (Some(enabled), _) => Ok(enabled),
        (None, Some(disabled)) => Ok(!disabled),
        (None, None) => Ok(true),
    }
}

fn normalize_import_transport(value: &str) -> Result<Option<&'static str>, ConnectorError> {
    match value {
        "stdio" => Ok(Some("stdio")),
        "http" | "streamable-http" | "streamable_http" => Ok(Some("streamable_http")),
        "sse" => Ok(None),
        _ => Err(ConnectorError::invalid_request()),
    }
}

fn import_transport_tag(
    object: &Map<String, Value>,
) -> Result<Option<&'static str>, ConnectorError> {
    let from_type = match object.get("type") {
        Some(Value::String(value)) => Some(normalize_import_transport(value)?),
        Some(_) => return Err(ConnectorError::invalid_request()),
        None => None,
    };
    let from_transport = match object.get("transport") {
        Some(Value::String(value)) => Some(normalize_import_transport(value)?),
        Some(_) => return Err(ConnectorError::invalid_request()),
        None => None,
    };
    let tag = match (from_type, from_transport) {
        (Some(left), Some(right)) if left != right => {
            return Err(ConnectorError::invalid_request());
        }
        (Some(tag), _) | (_, Some(tag)) => tag,
        (None, None) => {
            if object.contains_key("url") {
                Some("streamable_http")
            } else {
                Some("stdio")
            }
        }
    };
    Ok(tag)
}

fn import_transport(object: &Map<String, Value>) -> Result<McpTransport, ConnectorError> {
    match import_transport_tag(object)? {
        Some(tag) => transport_from_object(object, tag),
        None => Err(ConnectorError::unsupported()),
    }
}

fn import_skip_name(object: &Map<String, Value>, outer_name: Option<&str>) -> Option<String> {
    let name = outer_name.or_else(|| object.get("name").and_then(Value::as_str))?;
    let name = name.trim();
    if name.is_empty() || name.chars().count() > NAME_LIMIT || name.contains('\0') {
        return None;
    }
    Some(name.to_owned())
}

fn record_transport(object: &Map<String, Value>) -> Result<McpTransport, ConnectorError> {
    let tag = object
        .get("transport")
        .and_then(Value::as_str)
        .ok_or_else(ConnectorError::invalid_request)?;
    let tag = match tag {
        "stdio" => "stdio",
        "streamable_http" | "streamable-http" | "http" => "streamable_http",
        _ => return Err(ConnectorError::invalid_request()),
    };
    transport_from_object(object, tag)
}

fn transport_from_object(
    object: &Map<String, Value>,
    tag: &'static str,
) -> Result<McpTransport, ConnectorError> {
    let has_http = object.contains_key("url") || object.contains_key("headers");
    let has_stdio = object.contains_key("command")
        || object.contains_key("args")
        || object.contains_key("env")
        || object.contains_key("cwd");
    match tag {
        "stdio" => {
            if has_http {
                return Err(ConnectorError::invalid_request());
            }
            let command = object
                .get("command")
                .and_then(Value::as_str)
                .ok_or_else(ConnectorError::invalid_request)?;
            validate_text(command, ARGUMENT_MAX)?;
            if command.trim().is_empty() {
                return Err(ConnectorError::invalid_request());
            }
            let args = match object.get("args") {
                Some(Value::Array(values)) => {
                    if values.len() > ARGUMENT_LIMIT {
                        return Err(ConnectorError::invalid_request());
                    }
                    let mut args = Vec::with_capacity(values.len());
                    for value in values {
                        let value = value.as_str().ok_or_else(ConnectorError::invalid_request)?;
                        validate_text(value, ARGUMENT_MAX)?;
                        args.push(value.to_owned());
                    }
                    args
                }
                Some(_) => return Err(ConnectorError::invalid_request()),
                None => Vec::new(),
            };
            let env = match object.get("env") {
                Some(Value::Object(values)) => {
                    let mut env = BTreeMap::new();
                    for (name, value) in values {
                        validate_env_name(name)?;
                        let value = value.as_str().ok_or_else(ConnectorError::invalid_request)?;
                        validate_text(value, ARGUMENT_MAX)?;
                        env.insert(name.clone(), value.to_owned());
                    }
                    env
                }
                Some(_) => return Err(ConnectorError::invalid_request()),
                None => BTreeMap::new(),
            };
            let cwd = match object.get("cwd") {
                Some(Value::String(value)) => {
                    validate_text(value, ARGUMENT_MAX)?;
                    let path = PathBuf::from(value);
                    if !path.is_absolute() {
                        return Err(ConnectorError::invalid_request());
                    }
                    Some(path)
                }
                Some(Value::Null) => None,
                Some(_) => return Err(ConnectorError::invalid_request()),
                None => None,
            };
            Ok(McpTransport::Stdio {
                command: command.to_owned(),
                args,
                env,
                cwd,
            })
        }
        "streamable_http" => {
            if has_stdio {
                return Err(ConnectorError::invalid_request());
            }
            let url = object
                .get("url")
                .and_then(Value::as_str)
                .ok_or_else(ConnectorError::invalid_request)?;
            validate_http_url(url)?;
            let headers = match object.get("headers") {
                Some(Value::Object(values)) => {
                    let mut headers = BTreeMap::new();
                    for (name, value) in values {
                        validate_header_name(name)?;
                        let value = value.as_str().ok_or_else(ConnectorError::invalid_request)?;
                        if value.contains('\0') || value.chars().count() > ARGUMENT_MAX {
                            return Err(ConnectorError::invalid_request());
                        }
                        headers.insert(name.clone(), value.to_owned());
                    }
                    headers
                }
                Some(_) => return Err(ConnectorError::invalid_request()),
                None => BTreeMap::new(),
            };
            Ok(McpTransport::StreamableHttp {
                url: url.to_owned(),
                headers,
            })
        }
        _ => Err(ConnectorError::invalid_request()),
    }
}

async fn spawn_stdio(
    program: &std::path::Path,
    args: &[String],
    env: &BTreeMap<String, String>,
    cwd: Option<&std::path::Path>,
) -> Result<(StdioProcess, ChildStdin, ChildStdout, ChildStderr), ConnectorError> {
    let minimal_env = minimal_environment();
    let mut command = process_wrap::tokio::CommandWrap::with_new(program, |command| {
        command.args(args);
        command.env_clear();
        command.envs(minimal_env);
        command.envs(env);
        if let Some(cwd) = cwd {
            command.current_dir(cwd);
        }
        command.stdin(Stdio::piped());
        command.stdout(Stdio::piped());
        command.stderr(Stdio::piped());
    });
    command.wrap(process_wrap::tokio::KillOnDrop);
    #[cfg(unix)]
    command.wrap(process_wrap::tokio::ProcessGroup::leader());
    #[cfg(windows)]
    command.wrap(process_wrap::tokio::JobObject);
    let mut child = command
        .spawn()
        .map_err(|_| ConnectorError::connection_failed())?;
    let stdin = child.stdin().take();
    let stdout = child.stdout().take();
    let stderr = child.stderr().take();
    match (stdin, stdout, stderr) {
        (Some(stdin), Some(stdout), Some(stderr)) => {
            Ok((StdioProcess { child }, stdin, stdout, stderr))
        }
        _ => {
            let process = StdioProcess { child };
            process.terminate().await;
            Err(ConnectorError::connection_failed())
        }
    }
}

pub(crate) fn minimal_environment() -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
    #[cfg(unix)]
    const KEYS: &[&str] = &[
        "PATH", "HOME", "TMPDIR", "LANG", "LC_ALL", "LC_CTYPE", "TERM",
    ];
    #[cfg(windows)]
    const KEYS: &[&str] = &[
        "PATH",
        "PATHEXT",
        "SYSTEMROOT",
        "SYSTEMDRIVE",
        "WINDIR",
        "TEMP",
        "TMP",
        "USERPROFILE",
        "HOMEDRIVE",
        "HOMEPATH",
        "COMSPEC",
        "APPDATA",
        "LOCALAPPDATA",
        "PROGRAMDATA",
        "PROGRAMFILES",
        "NUMBER_OF_PROCESSORS",
        "PROCESSOR_ARCHITECTURE",
    ];
    std::env::vars_os()
        .filter(|(name, _)| {
            name.to_str().is_some_and(|name| {
                KEYS.iter().any(|key| {
                    if cfg!(windows) {
                        name.eq_ignore_ascii_case(key)
                    } else {
                        name == *key
                    }
                })
            })
        })
        .collect()
}

fn project_tool_result(
    result: rmcp::model::CallToolResult,
) -> Result<McpToolResult, ConnectorError> {
    let content: Vec<McpContent> = result
        .content
        .into_iter()
        .map(content_from_remote)
        .collect::<Result<_, _>>()?;
    let structured_content = result.structured_content;
    let total = content_size(&content).saturating_add(
        structured_content
            .as_ref()
            .and_then(|value| serde_json::to_vec(value).ok())
            .map_or(0, |value| value.len()),
    );
    if total > STREAM_LIMIT {
        return Err(ConnectorError::too_large());
    }
    let is_error = result.is_error.unwrap_or(false);
    let mut text = String::new();
    let mut remaining = TOOL_TEXT_LIMIT;
    let mut omitted = 0_usize;
    for item in &content {
        match item {
            McpContent::Text { text: value } => {
                append_limited(&mut text, &mut remaining, &mut omitted, value);
            }
            McpContent::Image { .. } => {}
            other => {
                let value = other.to_serialized_value();
                let serialized =
                    serde_json::to_string(&value).unwrap_or_else(|_| "null".to_owned());
                append_limited(&mut text, &mut remaining, &mut omitted, &serialized);
            }
        }
    }
    if content.is_empty()
        && let Some(structured) = &structured_content
    {
        let serialized = serde_json::to_string(structured).unwrap_or_else(|_| "null".to_owned());
        append_limited(&mut text, &mut remaining, &mut omitted, &serialized);
    }
    let error = is_error.then(|| ConnectorError::new(ConnectorErrorCode::RemoteError));
    Ok(McpToolResult {
        content,
        structured_content,
        is_error,
        text,
        omitted_bytes: u64::try_from(omitted).unwrap_or(u64::MAX),
        error,
    })
}

fn append_limited(output: &mut String, remaining: &mut usize, omitted: &mut usize, value: &str) {
    let length = value.len();
    if length <= *remaining {
        output.push_str(value);
        *remaining -= length;
        return;
    }
    let mut cut = (*remaining).min(length);
    while cut > 0 && !value.is_char_boundary(cut) {
        cut -= 1;
    }
    output.push_str(&value[..cut]);
    *omitted = omitted.saturating_add(length - cut);
    *remaining = 0;
}

fn content_size(content: &[McpContent]) -> usize {
    content
        .iter()
        .map(|item| match item {
            McpContent::Text { text } => text.len(),
            McpContent::Image { mime_type, data } | McpContent::Audio { mime_type, data } => {
                mime_type.len().saturating_add(data.len())
            }
            McpContent::Resource {
                uri,
                mime_type,
                text,
                blob_base64,
            } => uri
                .len()
                .saturating_add(mime_type.as_ref().map_or(0, String::len))
                .saturating_add(text.as_ref().map_or(0, String::len))
                .saturating_add(blob_base64.as_ref().map_or(0, String::len)),
            McpContent::ResourceLink {
                uri,
                name,
                mime_type,
                description,
            } => uri
                .len()
                .saturating_add(name.len())
                .saturating_add(mime_type.as_ref().map_or(0, String::len))
                .saturating_add(description.as_ref().map_or(0, String::len)),
            McpContent::Other { value } => serde_json::to_vec(value).map_or(0, |value| value.len()),
        })
        .sum()
}

fn content_from_remote(content: ContentBlock) -> Result<McpContent, ConnectorError> {
    match content {
        ContentBlock::Text(text) => Ok(McpContent::Text { text: text.text }),
        ContentBlock::Image(image) => Ok(McpContent::Image {
            mime_type: image.mime_type,
            data: image.data,
        }),
        ContentBlock::Audio(audio) => Ok(McpContent::Audio {
            mime_type: audio.mime_type,
            data: audio.data,
        }),
        ContentBlock::Resource(resource) => match resource.resource {
            ResourceContents::TextResourceContents {
                uri,
                mime_type,
                text,
                ..
            } => Ok(McpContent::Resource {
                uri,
                mime_type,
                text: Some(text),
                blob_base64: None,
            }),
            ResourceContents::BlobResourceContents {
                uri,
                mime_type,
                blob,
                ..
            } => Ok(McpContent::Resource {
                uri,
                mime_type,
                text: None,
                blob_base64: Some(blob),
            }),
            _ => Err(ConnectorError::protocol_error()),
        },
        ContentBlock::ResourceLink(resource) => Ok(McpContent::ResourceLink {
            uri: resource.uri,
            name: resource.name,
            mime_type: resource.mime_type,
            description: resource.description,
        }),
        other => serde_json::to_value(other)
            .map(|value| McpContent::Other { value })
            .map_err(|_| ConnectorError::protocol_error()),
    }
}

fn resource_content(content: ResourceContents) -> Result<McpResourceContent, ConnectorError> {
    match content {
        ResourceContents::TextResourceContents {
            uri,
            mime_type,
            text,
            ..
        } => Ok(McpResourceContent {
            uri,
            mime_type,
            text: Some(text),
            blob_base64: None,
        }),
        ResourceContents::BlobResourceContents {
            uri,
            mime_type,
            blob,
            ..
        } => Ok(McpResourceContent {
            uri,
            mime_type,
            text: None,
            blob_base64: Some(blob),
        }),
        _ => Err(ConnectorError::protocol_error()),
    }
}

fn prompt_from_remote(prompt: &Prompt) -> McpPrompt {
    McpPrompt {
        name: prompt.name.clone(),
        title: prompt.title.clone(),
        description: prompt.description.clone(),
        arguments: prompt
            .arguments
            .as_ref()
            .map(|arguments| {
                arguments
                    .iter()
                    .map(|argument| McpPromptArgument {
                        name: argument.name.clone(),
                        title: argument.title.clone(),
                        description: argument.description.clone(),
                        required: argument.required.unwrap_or(false),
                    })
                    .collect()
            })
            .unwrap_or_default(),
    }
}

fn prompt_messages(result: GetPromptResult) -> Result<McpPromptResult, ConnectorError> {
    let mut messages = Vec::with_capacity(result.messages.len());
    for message in result.messages {
        messages.push(McpPromptMessage {
            role: role_from_remote(message.role),
            content: content_from_remote(message.content)?,
        });
    }
    Ok(McpPromptResult {
        description: result.description,
        messages,
    })
}

fn role_from_remote(role: rmcp::model::Role) -> McpRole {
    match role {
        rmcp::model::Role::User => McpRole::User,
        rmcp::model::Role::Assistant => McpRole::Assistant,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_result_content_limit_is_enforced() {
        let mut result = rmcp::model::CallToolResult::default();
        result.content = vec![ContentBlock::text("x".repeat(STREAM_LIMIT + 1))];
        let error = project_tool_result(result).expect_err("content over limit");
        assert_eq!(error.kind(), ConnectorErrorCode::TooLarge);
    }

    #[test]
    fn public_handles_are_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<McpClient>();
        assert_send_sync::<McpConnection>();
        assert_send_sync::<McpObservation>();
        assert_send_sync::<McpServerRecord>();
    }

    #[test]
    fn http_transport_requires_authorization_only_for_non_loopback_hosts() {
        for (host, loopback) in [
            ("localhost", true),
            ("sub.localhost", true),
            ("SUB.LOCALHOST.", true),
            ("127.0.0.1", true),
            ("[::1]", true),
            ("example.com", false),
            ("localhost.example.com", false),
            ("notlocalhost", false),
        ] {
            assert_eq!(is_loopback_host(host), loopback, "{host}");
            let url = format!("http://{host}/mcp");
            let config =
                McpConnectConfig::new(McpServerId::new(), 1, McpTransport::streamable_http(&url));
            assert_eq!(
                http_transport_config(&config, &url, &BTreeMap::new()).is_ok(),
                loopback,
                "{host}"
            );
        }
    }

    #[test]
    fn loopback_host_accepts_bare_addresses_and_rejects_malformed_names() {
        for (host, loopback) in [
            ("LocalHost.", true),
            ("127.255.255.254", true),
            ("::1", true),
            ("128.0.0.1", false),
            ("::2", false),
            ("[2001:db8::1]", false),
            ("", false),
            (".", false),
            (".localhost", false),
            ("a..localhost", false),
            ("localhost..", false),
        ] {
            assert_eq!(is_loopback_host(host), loopback, "{host}");
        }
    }

    #[test]
    fn fixed_auth_headers_remain_available() {
        let transport = McpTransport::streamable_http("https://example.test/mcp");
        let config = McpConnectConfig::new(McpServerId::new(), 1, transport)
            .with_secret_header("Authorization", Secret::new("Bearer legacy".to_owned()))
            .expect("authorization header");
        assert!(format!("{config:?}").contains("secret_headers"));
        assert!(!format!("{config:?}").contains("Bearer legacy"));
        let rejected = McpConnectConfig::new(
            McpServerId::new(),
            1,
            McpTransport::streamable_http("https://example.test/mcp"),
        )
        .with_secret_header("Host", Secret::new("example.test".to_owned()));
        assert!(rejected.is_err());
        assert!(is_sensitive_header("Authorization"));
        assert!(is_sensitive_header("Cookie"));
        assert!(is_sensitive_header("X-Api-Key"));
        assert!(!is_sensitive_header("X-Trace"));
    }
}
