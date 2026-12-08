use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::time::Duration;

use futures::future::BoxFuture;
use futures::stream::BoxStream;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use url::Url;

use types::{AppError, ErrorCode, TaskId};

pub use types::CancellationToken;

pub const PROGRESS_SUBMITTING: &str = "providers.submitting";
pub const PROGRESS_DOWNLOADING: &str = "providers.downloading";
pub const PROGRESS_CHECKPOINT_UNSAVED: &str = "providers.checkpoint_unsaved";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[non_exhaustive]
pub enum Protocol {
    OpenAiCompletions,
    OpenAiResponses,
    AnthropicMessages,
}

impl Protocol {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::OpenAiCompletions => "openai-completions",
            Self::OpenAiResponses => "openai-responses",
            Self::AnthropicMessages => "anthropic-messages",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum ThinkingLevel {
    Off,
    Minimal,
    Low,
    Medium,
    High,
    Xhigh,
    Max,
}

impl ThinkingLevel {
    pub const ALL: [Self; 7] = [
        Self::Off,
        Self::Minimal,
        Self::Low,
        Self::Medium,
        Self::High,
        Self::Xhigh,
        Self::Max,
    ];

    pub const DEFAULT_INHERITED: [Self; 3] = [Self::Low, Self::Medium, Self::High];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Minimal => "minimal",
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Xhigh => "xhigh",
            Self::Max => "max",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|level| level.as_str() == text)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub enum ReasoningEfforts {
    #[default]
    Inherit,
    Disabled,
    Explicit(BTreeMap<ThinkingLevel, Option<String>>),
}

impl ReasoningEfforts {
    pub fn explicit(levels: BTreeMap<ThinkingLevel, Option<String>>) -> Self {
        Self::Explicit(levels)
    }

    pub fn validate(&self) -> Result<(), ProviderError> {
        let Self::Explicit(levels) = self else {
            return Ok(());
        };
        if levels.is_empty() {
            return Err(ProviderError::invalid_config(
                "reasoning efforts must declare at least one level",
            ));
        }
        if levels.keys().all(|level| *level == ThinkingLevel::Off) {
            return Err(ProviderError::invalid_config(
                "reasoning efforts must declare a level other than off",
            ));
        }
        for (level, wire) in levels {
            if *level != ThinkingLevel::Off && wire.is_none() {
                return Err(ProviderError::invalid_config(
                    "only the off reasoning level may omit its wire value",
                ));
            }
            if let Some(wire) = wire
                && (wire.is_empty() || wire.trim() != wire)
            {
                return Err(ProviderError::invalid_config(
                    "reasoning wire value must be non-empty without surrounding whitespace",
                ));
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct ProviderConfig {
    pub id: String,
    pub label: String,
    pub api_url: Url,
    pub protocol: Protocol,
    pub headers: Vec<(String, String)>,
    pub models: Vec<ModelConfig>,
    pub max_request_bytes: Option<u64>,
    pub max_request_image_bytes: Option<u64>,
    pub extra: Map<String, Value>,
}

impl ProviderConfig {
    pub fn new(id: impl Into<String>, api_url: Url, protocol: Protocol) -> Self {
        let id = id.into();
        Self {
            label: id.clone(),
            id,
            api_url,
            protocol,
            headers: Vec::new(),
            models: Vec::new(),
            max_request_bytes: None,
            max_request_image_bytes: None,
            extra: Map::new(),
        }
    }

    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    pub fn with_headers(mut self, headers: Vec<(String, String)>) -> Self {
        self.headers = headers;
        self
    }

    pub fn with_models(mut self, models: Vec<ModelConfig>) -> Self {
        self.models = models;
        self
    }

    pub fn with_request_limits(
        mut self,
        request_bytes: Option<u64>,
        image_bytes: Option<u64>,
    ) -> Self {
        self.max_request_bytes = request_bytes;
        self.max_request_image_bytes = image_bytes;
        self
    }

    pub fn with_extra(mut self, extra: Map<String, Value>) -> Self {
        self.extra = extra;
        self
    }

    pub fn model(&self, id: &str) -> Option<&ModelConfig> {
        self.models.iter().find(|model| model.id == id)
    }

    pub fn validate(&self) -> Result<(), ProviderError> {
        if self.id.trim().is_empty() {
            return Err(ProviderError::invalid_config("provider id is empty"));
        }
        if self.label.trim().is_empty() {
            return Err(ProviderError::invalid_config("provider label is empty"));
        }
        if !matches!(self.api_url.scheme(), "http" | "https") {
            return Err(ProviderError::invalid_config(
                "provider url must use http or https",
            ));
        }
        if !self.api_url.username().is_empty() || self.api_url.password().is_some() {
            return Err(ProviderError::invalid_config(
                "provider url must not contain credentials",
            ));
        }
        if self.api_url.fragment().is_some() {
            return Err(ProviderError::invalid_config(
                "provider url must not contain a fragment",
            ));
        }
        validate_headers(&self.headers)?;
        for model in &self.models {
            if model.id.trim().is_empty() {
                return Err(ProviderError::invalid_config("model id is empty"));
            }
            if model.label.trim().is_empty() {
                return Err(ProviderError::invalid_config("model label is empty"));
            }
            model.reasoning_efforts.validate()?;
        }
        for (name, limit) in [
            ("max_request_bytes", self.max_request_bytes),
            ("max_request_image_bytes", self.max_request_image_bytes),
        ] {
            if limit == Some(0) {
                return Err(ProviderError::invalid_config(format!(
                    "{name} must be positive"
                )));
            }
        }
        Ok(())
    }
}

fn validate_headers(headers: &[(String, String)]) -> Result<(), ProviderError> {
    let mut seen = std::collections::BTreeSet::new();
    for (name, value) in headers {
        let lower = name.to_ascii_lowercase();
        if !seen.insert(lower) {
            return Err(ProviderError::invalid_config(
                "duplicate header name ignoring case",
            ));
        }
        reqwest::header::HeaderName::from_bytes(name.as_bytes())
            .map_err(|_| ProviderError::invalid_config("invalid header name"))?;
        reqwest::header::HeaderValue::from_str(value)
            .map_err(|_| ProviderError::invalid_config("invalid header value"))?;
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct ModelConfig {
    pub id: String,
    pub label: String,
    pub context_window: Option<u64>,
    pub max_output_tokens: Option<u64>,
    pub reasoning_efforts: ReasoningEfforts,
    pub extra: Map<String, Value>,
}

impl ModelConfig {
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            context_window: None,
            max_output_tokens: None,
            reasoning_efforts: ReasoningEfforts::Inherit,
            extra: Map::new(),
        }
    }

    pub fn with_output_limits(
        mut self,
        context_window: Option<u64>,
        max_output_tokens: Option<u64>,
    ) -> Self {
        self.context_window = context_window;
        self.max_output_tokens = max_output_tokens;
        self
    }

    pub fn with_reasoning_efforts(mut self, reasoning_efforts: ReasoningEfforts) -> Self {
        self.reasoning_efforts = reasoning_efforts;
        self
    }

    pub fn with_extra(mut self, extra: Map<String, Value>) -> Self {
        self.extra = extra;
        self
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct TokenUsage {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
}

impl TokenUsage {
    pub fn new(input: u64, output: u64, cache_read: u64, cache_write: u64) -> Self {
        Self {
            input,
            output,
            cache_read,
            cache_write,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum FinishReason {
    Stop,
    ToolCalls,
    Length,
    ContentFilter,
    Other(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ModelLimits {
    pub context_window: u64,
    pub max_output_tokens: u64,
}

impl ModelLimits {
    pub fn new(context_window: u64, max_output_tokens: u64) -> Self {
        Self {
            context_window,
            max_output_tokens,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ModelReasoning {
    pub levels: Vec<ThinkingLevel>,
    pub wire_values: BTreeMap<ThinkingLevel, String>,
    pub force_adaptive_thinking: bool,
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

impl ToolDefinition {
    pub fn new(name: impl Into<String>, description: impl Into<String>, parameters: Value) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            parameters,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum MessageRole {
    User,
    Assistant,
    Tool,
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Message {
    pub role: MessageRole,
    pub blocks: Vec<MessageBlock>,
}

impl Message {
    pub fn new(role: MessageRole, blocks: Vec<MessageBlock>) -> Self {
        Self { role, blocks }
    }
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum MessageBlock {
    Text(String),
    Image {
        input: MediaInput,
    },
    Thinking {
        text: String,
        replay: Option<ReasoningReplay>,
    },
    ToolCall {
        id: String,
        name: String,
        arguments: Value,
    },
    ToolResult {
        id: String,
        text: String,
        images: Vec<MediaInput>,
        failed: bool,
    },
    Video {
        input: MediaInput,
    },
    Document {
        input: MediaInput,
    },
}

impl MessageBlock {
    pub fn text(text: impl Into<String>) -> Self {
        Self::Text(text.into())
    }

    pub fn image(input: MediaInput) -> Self {
        Self::Image { input }
    }

    pub fn video(input: MediaInput) -> Self {
        Self::Video { input }
    }

    pub fn document(input: MediaInput) -> Self {
        Self::Document { input }
    }

    pub fn thinking(text: impl Into<String>, replay: Option<ReasoningReplay>) -> Self {
        Self::Thinking {
            text: text.into(),
            replay,
        }
    }

    pub fn tool_call(id: impl Into<String>, name: impl Into<String>, arguments: Value) -> Self {
        Self::ToolCall {
            id: id.into(),
            name: name.into(),
            arguments,
        }
    }

    pub fn tool_result(
        id: impl Into<String>,
        text: impl Into<String>,
        images: Vec<MediaInput>,
        failed: bool,
    ) -> Self {
        Self::ToolResult {
            id: id.into(),
            text: text.into(),
            images,
            failed,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct ReasoningReplay {
    pub provider_id: String,
    pub protocol: Protocol,
    pub data: Value,
}

impl ReasoningReplay {
    pub fn new(provider_id: impl Into<String>, protocol: Protocol, data: Value) -> Self {
        Self {
            provider_id: provider_id.into(),
            protocol,
            data,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct TextRequest {
    pub model: String,
    pub system: Option<String>,
    pub messages: Vec<Message>,
    pub tools: Vec<ToolDefinition>,
    pub thinking: ThinkingLevel,
    pub max_output_tokens: Option<u64>,
}

impl TextRequest {
    pub fn new(model: impl Into<String>, messages: Vec<Message>) -> Self {
        Self {
            model: model.into(),
            system: None,
            messages,
            tools: Vec::new(),
            thinking: ThinkingLevel::Off,
            max_output_tokens: None,
        }
    }

    pub fn with_system(mut self, system: impl Into<String>) -> Self {
        self.system = Some(system.into());
        self
    }

    pub fn with_tools(mut self, tools: Vec<ToolDefinition>) -> Self {
        self.tools = tools;
        self
    }

    pub fn with_thinking(mut self, thinking: ThinkingLevel) -> Self {
        self.thinking = thinking;
        self
    }

    pub fn with_max_output_tokens(mut self, max_output_tokens: u64) -> Self {
        self.max_output_tokens = Some(max_output_tokens);
        self
    }

    pub fn validate_limits(&self, limits: &TextRequestLimits) -> Result<(), ProviderError> {
        crate::text::validate_limits(self, limits)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct TextRequestLimits {
    pub messages: usize,
    pub blocks_per_message: usize,
    pub tools: usize,
    pub tool_parameters_bytes: usize,
    pub system_characters: usize,
    pub total_bytes: u64,
}

impl TextRequestLimits {
    pub fn node_generation() -> Self {
        Self {
            messages: 2000,
            blocks_per_message: 1000,
            tools: 32,
            tool_parameters_bytes: 100 * 1024,
            system_characters: 100_000,
            total_bytes: 8 * 1024 * 1024,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum TextEvent {
    TextDelta {
        block_id: String,
        text: String,
    },
    ThinkingDelta {
        block_id: String,
        text: String,
    },
    ReasoningReplay {
        block_id: String,
        data: ReasoningReplay,
    },
    ToolCallStarted {
        block_id: String,
        call_id: String,
        name: String,
    },
    ToolCallArguments {
        block_id: String,
        delta: String,
    },
    ToolCallFinished {
        block_id: String,
        call_id: String,
        arguments: Value,
    },
    Usage(TokenUsage),
    Finished {
        reason: FinishReason,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum RequestBudget {
    Request,
    Images,
    Upload,
    Upstream,
}

impl RequestBudget {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Request => "request",
            Self::Images => "images",
            Self::Upload => "upload",
            Self::Upstream => "upstream",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ProviderError {
    InvalidConfig {
        message: String,
    },
    Unauthorized {
        status: u16,
    },
    RateLimited {
        retry_after_seconds: Option<u64>,
    },
    InsufficientBalance {
        status: u16,
    },
    Network {
        message: String,
    },
    Server {
        status: u16,
    },
    BadResponse {
        message: String,
    },
    Unsupported {
        message: String,
    },
    #[non_exhaustive]
    RequestTooLarge {
        budget: RequestBudget,
        limit: u64,
        size: Option<u64>,
        image_index: Option<usize>,
    },
    NotSubmitted,
    ResultUnknown {
        remote_id: Option<String>,
    },
    TaskFailed {
        message: String,
    },
    Cancelled,
}

impl ProviderError {
    pub fn invalid_config(message: impl Into<String>) -> Self {
        Self::InvalidConfig {
            message: message.into(),
        }
    }

    pub fn unsupported(message: impl Into<String>) -> Self {
        Self::Unsupported {
            message: message.into(),
        }
    }

    pub fn bad_response(message: impl Into<String>) -> Self {
        Self::BadResponse {
            message: message.into(),
        }
    }

    pub fn task_failed(message: impl Into<String>) -> Self {
        Self::TaskFailed {
            message: message.into(),
        }
    }

    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidConfig { .. } => "providers.invalid_config",
            Self::Unauthorized { .. } => "providers.unauthorized",
            Self::RateLimited { .. } => "providers.rate_limited",
            Self::InsufficientBalance { .. } => "providers.insufficient_balance",
            Self::Network { .. } => "providers.network",
            Self::Server { .. } => "providers.server_error",
            Self::BadResponse { .. } => "providers.bad_response",
            Self::Unsupported { .. } => "providers.unsupported",
            Self::RequestTooLarge { .. } => "providers.request_too_large",
            Self::NotSubmitted => "providers.not_submitted",
            Self::ResultUnknown { .. } => "providers.result_unknown",
            Self::TaskFailed { .. } => "providers.task_failed",
            Self::Cancelled => "providers.cancelled",
        }
    }

    pub fn retryable(&self) -> bool {
        match self {
            Self::RateLimited { .. }
            | Self::Network { .. }
            | Self::Server { .. }
            | Self::NotSubmitted => true,
            Self::InvalidConfig { .. }
            | Self::Unauthorized { .. }
            | Self::InsufficientBalance { .. }
            | Self::BadResponse { .. }
            | Self::Unsupported { .. }
            | Self::RequestTooLarge { .. }
            | Self::ResultUnknown { .. }
            | Self::TaskFailed { .. }
            | Self::Cancelled => false,
        }
    }

    pub fn is_local(&self) -> bool {
        matches!(
            self,
            Self::InvalidConfig { .. }
                | Self::Unauthorized { .. }
                | Self::InsufficientBalance { .. }
                | Self::Unsupported { .. }
                | Self::RequestTooLarge { .. }
                | Self::NotSubmitted
        )
    }

    pub fn message(&self) -> Option<&str> {
        match self {
            Self::InvalidConfig { message }
            | Self::Network { message }
            | Self::BadResponse { message }
            | Self::Unsupported { message }
            | Self::TaskFailed { message } => Some(message),
            Self::Unauthorized { .. }
            | Self::RateLimited { .. }
            | Self::InsufficientBalance { .. }
            | Self::Server { .. }
            | Self::RequestTooLarge { .. }
            | Self::NotSubmitted
            | Self::ResultUnknown { .. }
            | Self::Cancelled => None,
        }
    }
}

impl fmt::Display for ProviderError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.code())?;
        if let Some(message) = self.message() {
            write!(formatter, ": {message}")?;
        }
        Ok(())
    }
}

impl std::error::Error for ProviderError {}

impl From<ProviderError> for AppError {
    fn from(error: ProviderError) -> Self {
        let code = ErrorCode::from_static(error.code());
        let retryable = error.retryable();
        let mut builder = AppError::builder(code).retryable(retryable);
        match &error {
            ProviderError::Unauthorized { status }
            | ProviderError::InsufficientBalance { status }
            | ProviderError::Server { status } => {
                builder = builder.param("status", i64::from(*status));
            }
            ProviderError::RateLimited {
                retry_after_seconds,
            } => {
                if let Some(seconds) = retry_after_seconds {
                    builder = builder.param("retry_after_seconds", *seconds as i64);
                }
            }
            ProviderError::RequestTooLarge {
                budget,
                limit,
                size,
                image_index,
            } => {
                builder = builder
                    .param("budget", budget.as_str())
                    .param("limit", *limit as i64);
                if let Some(size) = size {
                    builder = builder.param("size", *size as i64);
                }
                if let Some(image_index) = image_index {
                    builder = builder.param("image_index", *image_index as i64);
                }
            }
            ProviderError::ResultUnknown { remote_id } => {
                if let Some(remote_id) = remote_id {
                    builder = builder.param("remote_id", remote_id.as_str());
                }
            }
            ProviderError::InvalidConfig { message }
            | ProviderError::Network { message }
            | ProviderError::BadResponse { message }
            | ProviderError::Unsupported { message }
            | ProviderError::TaskFailed { message } => {
                builder = builder.param("message", message.as_str());
            }
            ProviderError::NotSubmitted | ProviderError::Cancelled => {}
        }
        builder.source(error).build()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum MediaType {
    Image,
    Video,
    Audio,
}

impl MediaType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Image => "image",
            Self::Video => "video",
            Self::Audio => "audio",
        }
    }

    pub fn mime_prefix(self) -> &'static str {
        match self {
            Self::Image => "image/",
            Self::Video => "video/",
            Self::Audio => "audio/",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum MediaInputSource {
    Url(Url),
    Base64(String),
    Bytes(Vec<u8>),
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct MediaInput {
    pub mime_type: String,
    pub name: Option<String>,
    pub source: MediaInputSource,
}

impl MediaInput {
    pub fn new(mime_type: impl Into<String>, source: MediaInputSource) -> Self {
        Self {
            mime_type: mime_type.into(),
            name: None,
            source,
        }
    }

    pub fn url(mime_type: impl Into<String>, url: Url) -> Self {
        Self::new(mime_type, MediaInputSource::Url(url))
    }

    pub fn base64(mime_type: impl Into<String>, data: impl Into<String>) -> Self {
        Self::new(mime_type, MediaInputSource::Base64(data.into()))
    }

    pub fn bytes(mime_type: impl Into<String>, data: Vec<u8>) -> Self {
        Self::new(mime_type, MediaInputSource::Bytes(data))
    }

    pub fn with_name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    pub fn kind(&self) -> Option<MediaType> {
        let mime = self
            .mime_type
            .split(';')
            .next()?
            .trim()
            .to_ascii_lowercase();
        if mime.starts_with("image/") {
            Some(MediaType::Image)
        } else if mime.starts_with("video/") {
            Some(MediaType::Video)
        } else if mime.starts_with("audio/") {
            Some(MediaType::Audio)
        } else {
            None
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct MediaSelection {
    pub provider_id: String,
    pub model: String,
    pub other: Map<String, Value>,
}

impl MediaSelection {
    pub fn new(provider_id: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            provider_id: provider_id.into(),
            model: model.into(),
            other: Map::new(),
        }
    }

    pub fn with_other(mut self, other: Map<String, Value>) -> Self {
        self.other = other;
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct ImageRequest {
    pub selection: MediaSelection,
    pub prompt: String,
    pub images: Vec<MediaInput>,
    pub mask: Option<MediaInput>,
    pub n: Option<u32>,
    pub ratio: Option<String>,
    pub size: Option<String>,
    pub quality: Option<String>,
    pub output_format: Option<String>,
}

impl ImageRequest {
    pub fn new(selection: MediaSelection, prompt: impl Into<String>) -> Self {
        Self {
            selection,
            prompt: prompt.into(),
            images: Vec::new(),
            mask: None,
            n: None,
            ratio: None,
            size: None,
            quality: None,
            output_format: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum VideoMode {
    Named(String),
    References(Vec<ReferenceMode>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct ReferenceMode {
    pub media_type: MediaType,
    pub count: u16,
}

impl ReferenceMode {
    pub fn new(media_type: MediaType, count: u16) -> Self {
        Self { media_type, count }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum ReferenceSlot {
    Media { media_type: MediaType, index: usize },
    FirstFrame,
    LastFrame,
    Text,
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct VideoRequest {
    pub selection: MediaSelection,
    pub prompt: String,
    pub mode: Option<VideoMode>,
    pub reference_order: Vec<ReferenceSlot>,
    pub images: Vec<MediaInput>,
    pub videos: Vec<MediaInput>,
    pub audios: Vec<MediaInput>,
    pub first_frame: Option<MediaInput>,
    pub last_frame: Option<MediaInput>,
    pub duration: Option<f64>,
    pub ratio: Option<String>,
    pub resolution: Option<String>,
    pub generate_audio: Option<bool>,
    pub watermark: Option<bool>,
}

impl VideoRequest {
    pub fn new(selection: MediaSelection, prompt: impl Into<String>) -> Self {
        Self {
            selection,
            prompt: prompt.into(),
            mode: None,
            reference_order: Vec::new(),
            images: Vec::new(),
            videos: Vec::new(),
            audios: Vec::new(),
            first_frame: None,
            last_frame: None,
            duration: None,
            ratio: None,
            resolution: None,
            generate_audio: None,
            watermark: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct AudioRequest {
    pub selection: MediaSelection,
    pub text: Option<String>,
    pub prompt: Option<String>,
    pub audios: Vec<AudioReference>,
    pub images: Vec<MediaInput>,
    pub voice: Option<String>,
    pub speed: Option<f64>,
    pub volume: Option<f64>,
    pub pitch: Option<f64>,
    pub emotion: Option<String>,
    pub language: Option<String>,
    pub normalize_text: Option<bool>,
    pub format: Option<String>,
    pub sample_rate: Option<u32>,
    pub bitrate_kbps: Option<u32>,
}

impl AudioRequest {
    pub fn new(
        selection: MediaSelection,
        text: Option<String>,
        prompt: Option<String>,
    ) -> Result<Self, ProviderError> {
        if text.as_deref().is_none_or(str::is_empty) && prompt.as_deref().is_none_or(str::is_empty)
        {
            return Err(ProviderError::invalid_config(
                "audio request requires non-empty text or prompt",
            ));
        }
        Ok(Self {
            selection,
            text,
            prompt,
            audios: Vec::new(),
            images: Vec::new(),
            voice: None,
            speed: None,
            volume: None,
            pitch: None,
            emotion: None,
            language: None,
            normalize_text: None,
            format: None,
            sample_rate: None,
            bitrate_kbps: None,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct AudioReference {
    pub input: MediaInput,
    pub text: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
#[expect(
    clippy::large_enum_variant,
    reason = "the public contract keeps media request variants unboxed"
)]
#[non_exhaustive]
pub enum MediaRequest {
    Image(ImageRequest),
    Video(VideoRequest),
    Audio(AudioRequest),
}

impl MediaRequest {
    pub fn selection(&self) -> &MediaSelection {
        match self {
            Self::Image(request) => &request.selection,
            Self::Video(request) => &request.selection,
            Self::Audio(request) => &request.selection,
        }
    }

    pub fn media_type(&self) -> MediaType {
        match self {
            Self::Image(_) => MediaType::Image,
            Self::Video(_) => MediaType::Video,
            Self::Audio(_) => MediaType::Audio,
        }
    }

    pub fn prompt(&self) -> &str {
        match self {
            Self::Image(request) => &request.prompt,
            Self::Video(request) => &request.prompt,
            Self::Audio(request) => request
                .prompt
                .as_deref()
                .or(request.text.as_deref())
                .unwrap_or(""),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum MediaSource {
    Url(Url),
    Bytes(Vec<u8>),
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct GeneratedMedia {
    pub index: usize,
    pub kind: MediaType,
    pub source: MediaSource,
    pub mime_type: String,
    pub expires_at: Option<i64>,
}

impl GeneratedMedia {
    pub fn new(
        index: usize,
        kind: MediaType,
        source: MediaSource,
        mime_type: impl Into<String>,
    ) -> Self {
        Self {
            index,
            kind,
            source,
            mime_type: mime_type.into(),
            expires_at: None,
        }
    }

    pub fn with_expiry(mut self, expires_at: Option<i64>) -> Self {
        self.expires_at = expires_at;
        self
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct ProviderTaskData {
    #[serde(default, rename = "remoteId", skip_serializing_if = "Option::is_none")]
    pub remote_id: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl ProviderTaskData {
    pub fn new(remote_id: impl Into<String>) -> Self {
        Self {
            remote_id: Some(remote_id.into()),
            extra: Map::new(),
        }
    }

    pub fn with_extra(mut self, extra: Map<String, Value>) -> Self {
        self.extra = extra;
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum SubmissionStage {
    Prepared,
    Accepted,
    ResultsAvailable,
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct CheckpointAsset {
    pub index: usize,
    pub url: Url,
    pub mime_type: String,
    pub media_type: Option<MediaType>,
    pub expires_at: Option<i64>,
    pub extra: Map<String, Value>,
}

impl CheckpointAsset {
    pub fn new(index: usize, url: Url, mime_type: impl Into<String>) -> Self {
        Self {
            index,
            url,
            mime_type: mime_type.into(),
            media_type: None,
            expires_at: None,
            extra: Map::new(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct CheckpointFile {
    pub index: usize,
    pub path: String,
    #[serde(default)]
    pub bytes: u64,
    pub hash: String,
    #[serde(default)]
    pub mime_type: String,
    #[serde(default)]
    pub media_type: Option<MediaType>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl CheckpointFile {
    pub fn new(
        index: usize,
        path: impl Into<String>,
        bytes: u64,
        hash: impl Into<String>,
        mime_type: impl Into<String>,
        media_type: Option<MediaType>,
    ) -> Self {
        Self {
            index,
            path: path.into(),
            bytes,
            hash: hash.into(),
            mime_type: mime_type.into(),
            media_type,
            extra: Map::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct MediaCheckpoint {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub provider_id: String,
    #[serde(default)]
    pub adapter_identity: String,
    #[serde(default)]
    pub connection_revision: String,
    #[serde(default)]
    pub stage: Option<SubmissionStage>,
    #[serde(default)]
    pub provider_data: Option<ProviderTaskData>,
    #[serde(default)]
    pub assets: Vec<CheckpointAsset>,
    #[serde(default)]
    pub asset_count: Option<usize>,
    #[serde(default)]
    pub files: Vec<CheckpointFile>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl MediaCheckpoint {
    pub fn prepared(
        provider_id: impl Into<String>,
        adapter_identity: impl Into<String>,
        connection_revision: impl Into<String>,
    ) -> Self {
        Self {
            version: 1,
            provider_id: provider_id.into(),
            adapter_identity: adapter_identity.into(),
            connection_revision: connection_revision.into(),
            stage: Some(SubmissionStage::Prepared),
            provider_data: None,
            assets: Vec::new(),
            asset_count: None,
            files: Vec::new(),
            extra: Map::new(),
        }
    }

    pub fn effective_stage(&self) -> SubmissionStage {
        if let Some(stage) = self.stage {
            return stage;
        }
        if !self.files.is_empty() || !self.assets.is_empty() {
            SubmissionStage::ResultsAvailable
        } else if self.provider_data.is_some() {
            SubmissionStage::Accepted
        } else {
            SubmissionStage::Prepared
        }
    }
}

impl Serialize for CheckpointAsset {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut map = serializer.serialize_map(None)?;
        map.serialize_entry("index", &self.index)?;
        map.serialize_entry("url", self.url.as_str())?;
        map.serialize_entry("mimeType", &self.mime_type)?;
        if let Some(media_type) = self.media_type {
            map.serialize_entry("mediaType", &media_type)?;
        }
        if let Some(expires_at) = self.expires_at {
            map.serialize_entry("expiresAt", &expires_at)?;
        }
        for (key, value) in &self.extra {
            map.serialize_entry(key, value)?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for CheckpointAsset {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct RawAsset {
            #[serde(default)]
            index: usize,
            url: Url,
            #[serde(default)]
            mime_type: String,
            #[serde(default)]
            media_type: Option<MediaType>,
            #[serde(default)]
            expires_at: Option<i64>,
            #[serde(flatten)]
            extra: Map<String, Value>,
        }
        let raw = RawAsset::deserialize(deserializer)?;
        Ok(Self {
            index: raw.index,
            url: raw.url,
            mime_type: raw.mime_type,
            media_type: raw.media_type,
            expires_at: raw.expires_at,
            extra: raw.extra,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum MediaSubmission {
    Complete(Vec<GeneratedMedia>),
    Accepted(ProviderTaskData),
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum MediaPoll {
    Pending(Option<f32>),
    Complete(Vec<GeneratedMedia>),
    Failed(ProviderError),
    Cancelled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum MediaCancel {
    Confirmed,
    NotCancellable,
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct MediaProviderConfig {
    pub id: String,
    pub connection_revision: String,
    pub settings: Map<String, Value>,
}

impl MediaProviderConfig {
    pub fn new(id: impl Into<String>, connection_revision: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            connection_revision: connection_revision.into(),
            settings: Map::new(),
        }
    }

    pub fn with_settings(mut self, settings: Map<String, Value>) -> Self {
        self.settings = settings;
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct ProviderModel {
    pub id: String,
    pub label: String,
    pub model_type: ProviderModelType,
    pub context_window: Option<u64>,
    pub max_output_tokens: Option<u64>,
    pub extra: Map<String, Value>,
}

impl ProviderModel {
    pub fn new(
        id: impl Into<String>,
        label: impl Into<String>,
        model_type: ProviderModelType,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            model_type,
            context_window: None,
            max_output_tokens: None,
            extra: Map::new(),
        }
    }

    pub fn with_extra(mut self, extra: Map<String, Value>) -> Self {
        self.extra = extra;
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum ProviderModelType {
    Text,
    Image,
    Video,
    Audio,
}

impl ProviderModelType {
    pub fn media_type(self) -> Option<MediaType> {
        match self {
            Self::Text => None,
            Self::Image => Some(MediaType::Image),
            Self::Video => Some(MediaType::Video),
            Self::Audio => Some(MediaType::Audio),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct DiscoveredModel {
    pub id: String,
    pub label: String,
    pub context_window: Option<u64>,
    pub max_output_tokens: Option<u64>,
}

impl DiscoveredModel {
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            context_window: None,
            max_output_tokens: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct MediaTimeouts {
    pub submit: Duration,
    pub task: Duration,
    pub download: Duration,
}

impl MediaTimeouts {
    pub fn new(submit: Duration, task: Duration, download: Duration) -> Self {
        Self {
            submit,
            task,
            download,
        }
    }
}

impl Default for MediaTimeouts {
    fn default() -> Self {
        Self {
            submit: Duration::from_secs(120),
            task: Duration::from_secs(30 * 60),
            download: Duration::from_secs(120),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct ProviderDescriptor {
    pub id: String,
    pub label: String,
    pub icon: Option<String>,
    pub readme: Option<String>,
    pub version: String,
    pub models: Vec<ProviderModel>,
    pub rules: Vec<Value>,
    pub supports_price: bool,
    pub supports_balance: bool,
    pub timeouts: MediaTimeouts,
}

impl ProviderDescriptor {
    pub fn new(
        id: impl Into<String>,
        label: impl Into<String>,
        version: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: None,
            readme: None,
            version: version.into(),
            models: Vec::new(),
            rules: Vec::new(),
            supports_price: false,
            supports_balance: false,
            timeouts: MediaTimeouts::default(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct ProviderPrice {
    pub price: String,
    pub tips: String,
    pub total_amount: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum KeyBalance {
    Unavailable,
    Unlimited,
    Limited(f64),
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct ProviderBalance {
    pub balance: f64,
    pub unit: String,
    pub key_balance: KeyBalance,
    pub total_consumption: Option<f64>,
    pub total_recharge: Option<f64>,
}

impl ProviderBalance {
    pub fn new(balance: f64, unit: impl Into<String>, key_balance: KeyBalance) -> Self {
        Self {
            balance,
            unit: unit.into(),
            key_balance,
            total_consumption: None,
            total_recharge: None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct PriceReference {
    pub mime_type: String,
    pub size_bytes: u64,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub duration: Option<f64>,
    pub frame_rate: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct PriceRequest {
    pub provider_id: String,
    pub model: String,
    pub kind: Option<MediaType>,
    pub parameters: Map<String, Value>,
    pub references: BTreeMap<String, Vec<PriceReference>>,
}

impl PriceRequest {
    pub fn new(provider_id: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            provider_id: provider_id.into(),
            model: model.into(),
            kind: None,
            parameters: Map::new(),
            references: BTreeMap::new(),
        }
    }
}

pub trait MediaProviderPlugin: Send + Sync {
    fn descriptor(&self) -> ProviderDescriptor;

    fn adapter_identity(&self) -> &str;

    fn generate(
        &self,
        request: MediaRequest,
        context: PluginContext,
    ) -> BoxFuture<'_, Result<MediaSubmission, ProviderError>>;

    fn resume(
        &self,
        data: ProviderTaskData,
        context: PluginContext,
    ) -> BoxFuture<'_, Result<MediaPoll, ProviderError>>;

    fn cancel(
        &self,
        data: ProviderTaskData,
        context: PluginContext,
    ) -> BoxFuture<'_, Result<MediaCancel, ProviderError>>;

    fn price(
        &self,
        request: PriceRequest,
        context: PluginContext,
    ) -> BoxFuture<'_, Result<Option<ProviderPrice>, ProviderError>>;

    fn balance(
        &self,
        context: PluginContext,
    ) -> BoxFuture<'_, Result<ProviderBalance, ProviderError>>;

    fn legacy_task_data(&self, _data: &Map<String, Value>) -> Option<ProviderTaskData> {
        None
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct PluginContext {
    pub task_id: Option<TaskId>,
    pub cancel: CancellationToken,
}

impl PluginContext {
    pub fn new(task_id: Option<TaskId>, cancel: CancellationToken) -> Self {
        Self { task_id, cancel }
    }
}

pub trait TaskCheckpointSink: Send + Sync {
    fn save<'a>(
        &'a self,
        task_id: &'a TaskId,
        checkpoint: &'a MediaCheckpoint,
    ) -> BoxFuture<'a, Result<(), ProviderError>>;
}

pub trait FileCache: Send + Sync {
    fn get<'a>(&'a self, key: &'a FileCacheKey) -> BoxFuture<'a, Option<CachedFile>>;

    fn put<'a>(&'a self, key: &'a FileCacheKey, file: CachedFile) -> BoxFuture<'a, ()>;

    fn remove<'a>(&'a self, key: &'a FileCacheKey) -> BoxFuture<'a, ()>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct FileCacheKey {
    pub provider_id: String,
    pub content_sha256: String,
}

impl FileCacheKey {
    pub fn new(provider_id: impl Into<String>, content_sha256: impl Into<String>) -> Self {
        Self {
            provider_id: provider_id.into(),
            content_sha256: content_sha256.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct CachedFile {
    pub file_id: String,
    pub expires_at: i64,
}

impl CachedFile {
    pub fn new(file_id: impl Into<String>, expires_at: i64) -> Self {
        Self {
            file_id: file_id.into(),
            expires_at,
        }
    }
}

pub struct TextClient {
    pub(crate) config: ProviderConfig,
    pub(crate) secret: std::sync::Arc<logging::Secret<String>>,
    pub(crate) http: reqwest::Client,
    pub(crate) cache: Option<std::sync::Arc<dyn FileCache>>,
    pub(crate) allow_loopback_deepseek: bool,
}

impl Clone for TextClient {
    fn clone(&self) -> Self {
        Self {
            config: self.config.clone(),
            secret: self.secret.clone(),
            http: self.http.clone(),
            cache: self.cache.clone(),
            allow_loopback_deepseek: self.allow_loopback_deepseek,
        }
    }
}

impl TextClient {
    pub fn new(
        config: ProviderConfig,
        secret: logging::Secret<String>,
    ) -> Result<Self, ProviderError> {
        config.validate()?;
        let http = crate::media::http_client()?;
        Ok(Self {
            config,
            secret: std::sync::Arc::new(secret),
            http,
            cache: None,
            allow_loopback_deepseek: false,
        })
    }

    pub fn with_file_cache(mut self, cache: std::sync::Arc<dyn FileCache>) -> Self {
        self.cache = Some(cache);
        self
    }

    #[doc(hidden)]
    pub fn with_loopback_deepseek_for_tests(mut self) -> Self {
        self.allow_loopback_deepseek = true;
        self
    }

    pub fn config(&self) -> &ProviderConfig {
        &self.config
    }

    pub async fn stream(
        &self,
        request: TextRequest,
        cancel: CancellationToken,
    ) -> Result<BoxStream<'static, Result<TextEvent, ProviderError>>, ProviderError> {
        crate::text::stream(self, request, cancel).await
    }

    pub async fn list_models(
        &self,
        cancel: CancellationToken,
    ) -> Result<Vec<DiscoveredModel>, ProviderError> {
        crate::text::list_models(self, cancel).await
    }

    pub(crate) fn secret_value(&self) -> &str {
        self.secret.expose()
    }
}

pub struct MediaClient {
    pub(crate) registry: std::sync::Arc<ProviderRegistry>,
    pub(crate) checkpoints: std::sync::Arc<dyn TaskCheckpointSink>,
    pub(crate) http: reqwest::Client,
}

impl Clone for MediaClient {
    fn clone(&self) -> Self {
        Self {
            registry: self.registry.clone(),
            checkpoints: self.checkpoints.clone(),
            http: self.http.clone(),
        }
    }
}

impl MediaClient {
    pub fn new(
        registry: ProviderRegistry,
        checkpoints: std::sync::Arc<dyn TaskCheckpointSink>,
    ) -> Result<Self, ProviderError> {
        Ok(Self {
            registry: std::sync::Arc::new(registry),
            checkpoints,
            http: crate::media::http_client()?,
        })
    }

    pub fn generate(
        &self,
        task_id: TaskId,
        request: MediaRequest,
        cancel: CancellationToken,
    ) -> BoxStream<'static, types::TaskEvent<Vec<GeneratedMedia>>> {
        crate::media::generate(self.clone(), task_id, request, cancel)
    }

    pub fn resume(
        &self,
        task_id: TaskId,
        checkpoint: MediaCheckpoint,
        verified_indices: BTreeSet<usize>,
        cancel: CancellationToken,
    ) -> BoxStream<'static, types::TaskEvent<Vec<GeneratedMedia>>> {
        crate::media::resume(self.clone(), task_id, checkpoint, verified_indices, cancel)
    }

    pub async fn price(
        &self,
        request: PriceRequest,
        cancel: CancellationToken,
    ) -> Result<Option<ProviderPrice>, ProviderError> {
        crate::media::price(self, request, cancel).await
    }

    pub async fn balance(
        &self,
        provider_id: &str,
        cancel: CancellationToken,
    ) -> Result<ProviderBalance, ProviderError> {
        crate::media::balance(self, provider_id, cancel).await
    }
}

pub struct ProviderRegistry {
    providers: BTreeMap<String, RegisteredProvider>,
}

pub(crate) struct RegisteredProvider {
    pub(crate) adapter: std::sync::Arc<dyn MediaProviderPlugin>,
    pub(crate) config: MediaProviderConfig,
}

impl Default for ProviderRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl ProviderRegistry {
    pub fn new() -> Self {
        Self {
            providers: BTreeMap::new(),
        }
    }

    pub fn register_builtin(
        &mut self,
        config: MediaProviderConfig,
        secret: logging::Secret<String>,
    ) -> Result<(), ProviderError> {
        let adapter = crate::builtin::create_builtin(&config, secret)?.ok_or_else(|| {
            ProviderError::unsupported(format!(
                "no built-in media adapter for provider {}",
                config.id
            ))
        })?;
        self.insert(config, adapter)
    }

    pub fn register_template(
        &mut self,
        config: MediaProviderConfig,
        document: &[u8],
        secret: logging::Secret<String>,
    ) -> Result<(), ProviderError> {
        let adapter = crate::template::TemplateAdapter::parse(&config, document, secret)?;
        self.insert(config, adapter)
    }

    pub fn register_plugin(
        &mut self,
        config: MediaProviderConfig,
        plugin: std::sync::Arc<dyn MediaProviderPlugin>,
    ) -> Result<(), ProviderError> {
        let descriptor = plugin.descriptor();
        if descriptor.id.trim().is_empty() {
            return Err(ProviderError::invalid_config("provider id is empty"));
        }
        if config.id != descriptor.id {
            return Err(ProviderError::invalid_config(
                "plugin descriptor id does not match its registration id",
            ));
        }
        if descriptor.label.trim().is_empty() {
            return Err(ProviderError::invalid_config("provider label is empty"));
        }
        if descriptor.rules.len() > 1000
            || descriptor
                .readme
                .as_ref()
                .is_some_and(|readme| readme.len() > 100_000)
        {
            return Err(ProviderError::invalid_config(
                "provider metadata exceeds its size limit",
            ));
        }
        if descriptor.timeouts.submit.is_zero()
            || descriptor.timeouts.task.is_zero()
            || descriptor.timeouts.download.is_zero()
        {
            return Err(ProviderError::invalid_config(
                "media provider timeouts must be positive",
            ));
        }
        if descriptor.models.len() > 2000 {
            return Err(ProviderError::invalid_config(
                "media provider must not expose more than 2000 models",
            ));
        }
        let mut seen = std::collections::BTreeSet::new();
        for model in &descriptor.models {
            if model.id.trim().is_empty() || !seen.insert(model.id.clone()) {
                return Err(ProviderError::invalid_config(
                    "media model ids must be non-empty and unique",
                ));
            }
        }
        self.insert(config, plugin)
    }

    fn insert(
        &mut self,
        config: MediaProviderConfig,
        adapter: std::sync::Arc<dyn MediaProviderPlugin>,
    ) -> Result<(), ProviderError> {
        if config.id.trim().is_empty() {
            return Err(ProviderError::invalid_config("provider id is empty"));
        }
        if self.providers.contains_key(&config.id) {
            return Err(ProviderError::invalid_config(format!(
                "provider {} is already registered",
                config.id
            )));
        }
        self.providers
            .insert(config.id.clone(), RegisteredProvider { adapter, config });
        Ok(())
    }

    pub fn list_providers(&self) -> Vec<ProviderDescriptor> {
        self.providers
            .values()
            .map(|provider| provider.adapter.descriptor())
            .collect()
    }

    pub(crate) fn get(&self, id: &str) -> Option<&RegisteredProvider> {
        self.providers.get(id)
    }
}

impl fmt::Debug for ProviderRegistry {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ProviderRegistry")
            .field("providers", &self.providers.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl fmt::Debug for MediaClient {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("MediaClient")
            .field("providers", &self.registry.list_providers().len())
            .finish()
    }
}

pub fn provider_config_from_value(
    value: &Value,
) -> Result<(ProviderConfig, logging::Secret<String>), ProviderError> {
    crate::text_config::parse_provider_config(value)
}

pub fn model_limits(provider_id: &str, model: &ModelConfig) -> ModelLimits {
    crate::text_config::model_limits(provider_id, model)
}

pub fn model_reasoning(
    provider_id: &str,
    model: &ModelConfig,
    protocol: Protocol,
) -> ModelReasoning {
    crate::text_config::model_reasoning(provider_id, model, protocol)
}

#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct VideoRatioMapping {
    pub duration: Vec<f64>,
    pub resolution: Vec<String>,
    pub ratio: Option<Vec<String>>,
}

impl VideoRatioMapping {
    pub fn new(duration: Vec<f64>, resolution: Vec<String>, ratio: Option<Vec<String>>) -> Self {
        Self {
            duration,
            resolution,
            ratio,
        }
    }
}

pub fn video_ratios(
    mappings: &[VideoRatioMapping],
    duration: Option<f64>,
    resolution: Option<&str>,
) -> Vec<String> {
    const DEFAULTS: [&str; 5] = ["16:9", "9:16", "1:1", "4:3", "3:4"];
    if mappings.is_empty() {
        return DEFAULTS.iter().map(|value| (*value).to_owned()).collect();
    }
    let mut result = Vec::new();
    for mapping in mappings {
        if duration.is_some_and(|duration| !mapping.duration.contains(&duration)) {
            continue;
        }
        if resolution.is_some_and(|resolution| {
            !mapping
                .resolution
                .iter()
                .any(|value| value.eq_ignore_ascii_case(resolution))
        }) {
            continue;
        }
        let ratios = mapping
            .ratio
            .as_ref()
            .filter(|ratios| !ratios.is_empty())
            .map(|ratios| ratios.iter().map(String::as_str).collect::<Vec<_>>())
            .unwrap_or_else(|| DEFAULTS.to_vec());
        for ratio in ratios {
            if !result.iter().any(|value| value == ratio) {
                result.push(ratio.to_owned());
            }
        }
    }
    result
}

static QUOTE_UNIT: std::sync::LazyLock<Option<regex::Regex>> = std::sync::LazyLock::new(|| {
    regex::Regex::new(
        r"(?i)[/／每]|单价|起步价|起价|最低|起$|按(?:秒|分钟|时长|张|字符|字数|量|次|请求|token)|\bper\b",
    )
    .ok()
});

static QUOTE_DISPLAYED: std::sync::LazyLock<Option<regex::Regex>> = std::sync::LazyLock::new(
    || {
        regex::Regex::new(
        r"(?i)^(?:(约为?|大约|预计|预估|合计|总计|≈|~)\s*)?(?:(?:\p{Sc}|CNY|RMB|USD|EUR|GBP)\s*)?((?:\d{1,3}(?:,\d{3})+|\d+)(?:\.\d+)?)\s*(?:元|人民币|美元|美金|积分|点数|点券|点|金币|币|credits?|points?|CNY|RMB|USD|EUR|GBP)?$",
    )
    .ok()
    },
);

pub fn quote_total(price: &str, details: &str) -> Option<f64> {
    if price.len() > 128 {
        return None;
    }
    let unit_rate = QUOTE_UNIT.as_ref()?;
    let displayed = QUOTE_DISPLAYED.as_ref()?;
    let captures = displayed.captures(price.trim())?;
    if captures.get(1).is_none() && unit_rate.is_match(details) {
        return None;
    }
    let mut number = captures.get(2)?.as_str().replace(',', "");
    let normalized = if let Some((whole, fraction)) = number.split_once('.') {
        let whole = whole.trim_start_matches('0');
        let fraction = fraction.trim_end_matches('0');
        let mut normalized = if whole.is_empty() {
            "0".to_owned()
        } else {
            whole.to_owned()
        };
        if !fraction.is_empty() {
            normalized.push('.');
            normalized.push_str(fraction);
        }
        normalized
    } else {
        let whole = number.trim_start_matches('0');
        if whole.is_empty() {
            "0".to_owned()
        } else {
            whole.to_owned()
        }
    };
    number = normalized;
    let value = number.parse::<f64>().ok()?;
    if !value.is_finite() || value < 0.0 || value > 9_007_199_254_740_991.0 {
        return None;
    }
    if format!("{value}") != number {
        return None;
    }
    Some(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use types::ParamValue;

    #[test]
    fn provider_task_data_round_trips_with_and_without_remote_id() {
        let missing: ProviderTaskData =
            serde_json::from_value(serde_json::json!({ "job": "queued" })).unwrap();
        assert_eq!(missing.remote_id, None);
        assert_eq!(
            missing.extra.get("job"),
            Some(&Value::String("queued".to_owned()))
        );
        let encoded = serde_json::to_value(&missing).unwrap();
        assert!(encoded.get("remoteId").is_none());

        let present: ProviderTaskData =
            serde_json::from_value(serde_json::json!({ "remoteId": "job-1", "job": 1 })).unwrap();
        assert_eq!(present.remote_id.as_deref(), Some("job-1"));
        let encoded = serde_json::to_value(&present).unwrap();
        assert_eq!(
            encoded.get("remoteId"),
            Some(&Value::String("job-1".to_owned()))
        );
        assert_eq!(encoded.get("job"), Some(&Value::from(1)));
    }

    #[test]
    fn video_mode_round_trips_both_forms() {
        let named = VideoMode::Named("singleImage".to_owned());
        let encoded = serde_json::to_string(&named).unwrap();
        assert_eq!(serde_json::from_str::<VideoMode>(&encoded).unwrap(), named);

        let references = VideoMode::References(vec![
            ReferenceMode::new(MediaType::Image, 2),
            ReferenceMode::new(MediaType::Video, 1),
        ]);
        let encoded = serde_json::to_string(&references).unwrap();
        assert!(encoded.contains("\"mediaType\""));
        assert_eq!(
            serde_json::from_str::<VideoMode>(&encoded).unwrap(),
            references
        );
    }

    #[test]
    fn request_too_large_keeps_code_and_app_error_params() {
        let error = ProviderError::RequestTooLarge {
            budget: RequestBudget::Images,
            limit: 20,
            size: Some(24),
            image_index: Some(2),
        };
        assert_eq!(error.code(), "providers.request_too_large");
        let app: AppError = error.into();
        assert_eq!(app.code().as_str(), "providers.request_too_large");
        assert_eq!(
            app.params().get("budget"),
            Some(&ParamValue::Text("images".to_owned()))
        );
        assert_eq!(app.params().get("limit"), Some(&ParamValue::Integer(20)));
        assert_eq!(app.params().get("size"), Some(&ParamValue::Integer(24)));
        assert_eq!(
            app.params().get("image_index"),
            Some(&ParamValue::Integer(2))
        );

        let upstream: AppError = ProviderError::RequestTooLarge {
            budget: RequestBudget::Upstream,
            limit: 32,
            size: None,
            image_index: None,
        }
        .into();
        assert_eq!(
            upstream.params().get("budget"),
            Some(&ParamValue::Text("upstream".to_owned()))
        );
        assert!(upstream.params().get("size").is_none());
        assert!(upstream.params().get("image_index").is_none());
    }

    #[test]
    fn node_generation_limits_match_the_legacy_generation_path() {
        let limits = TextRequestLimits::node_generation();
        assert_eq!(limits.messages, 2000);
        assert_eq!(limits.blocks_per_message, 1000);
        assert_eq!(limits.tools, 32);
        assert_eq!(limits.tool_parameters_bytes, 100 * 1024);
        assert_eq!(limits.system_characters, 100_000);
        assert_eq!(limits.total_bytes, 8 * 1024 * 1024);
    }
}
