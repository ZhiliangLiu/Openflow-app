use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::time::Duration;

use futures::future::BoxFuture;
use futures::stream::BoxStream;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use url::Url;

use types::{AppError, AppErrorBuilder, ErrorCode, TaskId};

pub use types::CancellationToken;

pub const PROGRESS_SUBMITTING: &str = "providers.submitting";
pub const PROGRESS_DOWNLOADING: &str = "providers.downloading";
pub const PROGRESS_RECONNECTING: &str = "providers.reconnecting";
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

    pub const DEFAULT_INHERITED: [Self; 4] = [Self::Off, Self::Low, Self::Medium, Self::High];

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
    pub thinking: Option<ThinkingLevel>,
    pub max_output_tokens: Option<u64>,
    pub session_id: Option<String>,
}

impl TextRequest {
    pub fn new(model: impl Into<String>, messages: Vec<Message>) -> Self {
        Self {
            model: model.into(),
            system: None,
            messages,
            tools: Vec::new(),
            thinking: None,
            max_output_tokens: None,
            session_id: None,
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
        self.thinking = Some(thinking);
        self
    }

    pub fn with_thinking_level(mut self, thinking: Option<ThinkingLevel>) -> Self {
        self.thinking = thinking;
        self
    }

    pub fn with_max_output_tokens(mut self, max_output_tokens: u64) -> Self {
        self.max_output_tokens = Some(max_output_tokens);
        self
    }

    pub fn with_session_id(mut self, session_id: impl Into<String>) -> Self {
        self.session_id = Some(session_id.into());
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
    ConversionUnavailable {
        tool: String,
    },
    #[non_exhaustive]
    Detailed {
        error: Box<ProviderError>,
        detail_key: String,
    },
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

    pub fn request_too_large(
        budget: RequestBudget,
        limit: u64,
        size: Option<u64>,
        image_index: Option<usize>,
    ) -> Self {
        Self::RequestTooLarge {
            budget,
            limit,
            size,
            image_index,
        }
    }

    pub fn with_detail_key(self, detail_key: impl Into<String>) -> Self {
        Self::Detailed {
            error: Box::new(self),
            detail_key: detail_key.into(),
        }
    }

    pub fn detail_key(&self) -> Option<&str> {
        match self {
            Self::Detailed { detail_key, .. } => Some(detail_key.as_str()),
            Self::InvalidConfig { .. }
            | Self::Unauthorized { .. }
            | Self::RateLimited { .. }
            | Self::InsufficientBalance { .. }
            | Self::Network { .. }
            | Self::Server { .. }
            | Self::BadResponse { .. }
            | Self::Unsupported { .. }
            | Self::RequestTooLarge { .. }
            | Self::NotSubmitted
            | Self::ResultUnknown { .. }
            | Self::TaskFailed { .. }
            | Self::Cancelled
            | Self::ConversionUnavailable { .. } => None,
        }
    }

    pub fn is_task_failed(&self) -> bool {
        match self {
            Self::TaskFailed { .. } => true,
            Self::Detailed { error, .. } => error.is_task_failed(),
            Self::InvalidConfig { .. }
            | Self::Unauthorized { .. }
            | Self::RateLimited { .. }
            | Self::InsufficientBalance { .. }
            | Self::Network { .. }
            | Self::Server { .. }
            | Self::BadResponse { .. }
            | Self::Unsupported { .. }
            | Self::RequestTooLarge { .. }
            | Self::NotSubmitted
            | Self::ResultUnknown { .. }
            | Self::Cancelled
            | Self::ConversionUnavailable { .. } => false,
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
            Self::ConversionUnavailable { .. } => "providers.audio_conversion_unavailable",
            Self::Detailed { error, .. } => error.code(),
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
            | Self::Cancelled
            | Self::ConversionUnavailable { .. } => false,
            Self::Detailed { error, .. } => error.retryable(),
        }
    }

    pub fn is_local(&self) -> bool {
        match self {
            Self::InvalidConfig { .. }
            | Self::Unauthorized { .. }
            | Self::InsufficientBalance { .. }
            | Self::Unsupported { .. }
            | Self::RequestTooLarge { .. }
            | Self::NotSubmitted
            | Self::ConversionUnavailable { .. } => true,
            Self::RateLimited { .. }
            | Self::Network { .. }
            | Self::Server { .. }
            | Self::BadResponse { .. }
            | Self::ResultUnknown { .. }
            | Self::TaskFailed { .. }
            | Self::Cancelled => false,
            Self::Detailed { error, .. } => error.is_local(),
        }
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
            | Self::Cancelled
            | Self::ConversionUnavailable { .. } => None,
            Self::Detailed { error, .. } => error.message(),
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
        let builder = AppError::builder(code).retryable(retryable);
        let builder = apply_provider_error_params(builder, &error);
        let builder = match error.detail_key() {
            Some(detail_key) => builder.param("detail_key", detail_key),
            None => builder,
        };
        builder.source(error).build()
    }
}

fn apply_provider_error_params(builder: AppErrorBuilder, error: &ProviderError) -> AppErrorBuilder {
    match error {
        ProviderError::Detailed { error, .. } => apply_provider_error_params(builder, error),
        ProviderError::Unauthorized { status }
        | ProviderError::InsufficientBalance { status }
        | ProviderError::Server { status } => builder.param("status", i64::from(*status)),
        ProviderError::RateLimited {
            retry_after_seconds,
        } => match retry_after_seconds {
            Some(seconds) => builder.param(
                "retry_after_seconds",
                i64::try_from(*seconds).unwrap_or(i64::MAX),
            ),
            None => builder,
        },
        ProviderError::RequestTooLarge {
            budget,
            limit,
            size,
            image_index,
        } => {
            let builder = builder
                .param("budget", budget.as_str())
                .param("limit", i64::try_from(*limit).unwrap_or(i64::MAX));
            let builder = match size {
                Some(size) => builder.param("size", i64::try_from(*size).unwrap_or(i64::MAX)),
                None => builder,
            };
            match image_index {
                Some(image_index) => builder.param(
                    "image_index",
                    i64::try_from(*image_index).unwrap_or(i64::MAX),
                ),
                None => builder,
            }
        }
        ProviderError::ResultUnknown { remote_id } => match remote_id {
            Some(remote_id) => builder.param("remote_id", remote_id.as_str()),
            None => builder,
        },
        ProviderError::InvalidConfig { message }
        | ProviderError::Network { message }
        | ProviderError::BadResponse { message }
        | ProviderError::Unsupported { message }
        | ProviderError::TaskFailed { message } => {
            let builder = builder.param("message", message.as_str());
            if message.trim().is_empty() {
                builder
            } else {
                builder.external_message(message)
            }
        }
        ProviderError::ConversionUnavailable { tool } => builder.param("tool", tool.as_str()),
        ProviderError::NotSubmitted | ProviderError::Cancelled => builder,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SlotNumbering {
    Global,
    PerMediaType,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct PromptSlotSyntax {
    pub numbering: SlotNumbering,
    pub audio_offset_by_video_count: bool,
    pub image: Option<String>,
    pub video: Option<String>,
    pub audio: Option<String>,
}

impl PromptSlotSyntax {
    pub fn new(
        numbering: SlotNumbering,
        audio_offset_by_video_count: bool,
        image: Option<String>,
        video: Option<String>,
        audio: Option<String>,
    ) -> Self {
        Self {
            numbering,
            audio_offset_by_video_count,
            image,
            video,
            audio,
        }
    }

    pub fn ref_brace() -> Self {
        Self {
            numbering: SlotNumbering::Global,
            audio_offset_by_video_count: false,
            image: Some("{{ref {n}}}".to_owned()),
            video: Some("{{ref {n}}}".to_owned()),
            audio: Some("{{ref {n}}}".to_owned()),
        }
    }

    pub fn picture_tag() -> Self {
        Self {
            numbering: SlotNumbering::PerMediaType,
            audio_offset_by_video_count: true,
            image: Some("<Picture {n}>".to_owned()),
            video: Some("<Video {n}>".to_owned()),
            audio: Some("<Audio {n}>".to_owned()),
        }
    }

    pub fn kling_tag() -> Self {
        Self {
            numbering: SlotNumbering::PerMediaType,
            audio_offset_by_video_count: false,
            image: Some("<<<image_{n}>>>".to_owned()),
            video: None,
            audio: None,
        }
    }

    pub fn image_index() -> Self {
        Self {
            numbering: SlotNumbering::PerMediaType,
            audio_offset_by_video_count: false,
            image: Some("Image {n}".to_owned()),
            video: None,
            audio: None,
        }
    }

    pub fn qwen_image_tag() -> Self {
        Self {
            numbering: SlotNumbering::PerMediaType,
            audio_offset_by_video_count: false,
            image: Some("<image{n}>".to_owned()),
            video: None,
            audio: None,
        }
    }

    pub fn semantic_omit() -> Self {
        Self {
            numbering: SlotNumbering::Global,
            audio_offset_by_video_count: false,
            image: None,
            video: None,
            audio: None,
        }
    }

    pub fn single_template(template: String) -> Self {
        Self {
            numbering: SlotNumbering::PerMediaType,
            audio_offset_by_video_count: false,
            image: Some(template),
            video: None,
            audio: None,
        }
    }

    pub fn render_slot(
        &self,
        media_type: Option<MediaType>,
        global_position: usize,
        modality_index_0_based: usize,
        video_count: usize,
    ) -> Option<String> {
        let template = match media_type {
            Some(MediaType::Image) => self.image.as_deref()?,
            Some(MediaType::Video) => self.video.as_deref()?,
            Some(MediaType::Audio) => self.audio.as_deref()?,
            None => return None,
        };
        let number = match self.numbering {
            SlotNumbering::Global => global_position,
            SlotNumbering::PerMediaType => {
                if media_type == Some(MediaType::Audio) && self.audio_offset_by_video_count {
                    video_count
                        .saturating_add(modality_index_0_based)
                        .saturating_add(1)
                } else {
                    modality_index_0_based.saturating_add(1)
                }
            }
        };
        Some(template.replace("{n}", &number.to_string()))
    }
}

impl Default for PromptSlotSyntax {
    fn default() -> Self {
        Self::semantic_omit()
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
    pub negative_prompt: Option<String>,
    pub images: Vec<MediaInput>,
    pub mask: Option<MediaInput>,
    pub slots: Vec<InputSlot>,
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
            negative_prompt: None,
            images: Vec::new(),
            mask: None,
            slots: Vec::new(),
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
    Media {
        media_type: MediaType,
        index: usize,
    },
    Role {
        role: ReferenceRole,
        media_type: MediaType,
        index: usize,
    },
    FirstFrame,
    LastFrame,
    Text,
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct VideoRequest {
    pub selection: MediaSelection,
    pub prompt: String,
    pub negative_prompt: Option<String>,
    pub mode: Option<VideoMode>,
    pub reference_order: Vec<ReferenceSlot>,
    pub images: Vec<MediaInput>,
    pub videos: Vec<MediaInput>,
    pub audios: Vec<MediaInput>,
    pub first_frame: Option<MediaInput>,
    pub last_frame: Option<MediaInput>,
    pub duration: Option<f64>,
    pub frame_rate: Option<f64>,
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
            negative_prompt: None,
            mode: None,
            reference_order: Vec::new(),
            images: Vec::new(),
            videos: Vec::new(),
            audios: Vec::new(),
            first_frame: None,
            last_frame: None,
            duration: None,
            frame_rate: None,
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
    pub slots: Vec<InputSlot>,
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
            slots: Vec::new(),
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[non_exhaustive]
pub enum ReferenceRole {
    FirstFrame,
    LastFrame,
    ReferenceImage,
    StyleReference,
    InpaintMask,
    ControlDepth,
    ControlPose,
    ReferenceVideo,
    VoiceReference,
    AudioReference,
    BackgroundAudio,
    LipSyncAudio,
    SystemContext,
    Attachment,
}

impl ReferenceRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::FirstFrame => "first-frame",
            Self::LastFrame => "last-frame",
            Self::ReferenceImage => "reference-image",
            Self::StyleReference => "style-reference",
            Self::InpaintMask => "inpaint-mask",
            Self::ControlDepth => "control-depth",
            Self::ControlPose => "control-pose",
            Self::ReferenceVideo => "reference-video",
            Self::VoiceReference => "voice-reference",
            Self::AudioReference => "audio-reference",
            Self::BackgroundAudio => "background-audio",
            Self::LipSyncAudio => "lip-sync-audio",
            Self::SystemContext => "system-context",
            Self::Attachment => "attachment",
        }
    }

    pub fn expected_media_type(self) -> Option<MediaType> {
        match self {
            Self::FirstFrame
            | Self::LastFrame
            | Self::ReferenceImage
            | Self::StyleReference
            | Self::InpaintMask
            | Self::ControlDepth
            | Self::ControlPose => Some(MediaType::Image),
            Self::ReferenceVideo => Some(MediaType::Video),
            Self::VoiceReference
            | Self::AudioReference
            | Self::BackgroundAudio
            | Self::LipSyncAudio => Some(MediaType::Audio),
            Self::SystemContext | Self::Attachment => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[non_exhaustive]
pub enum InputSlot {
    Media {
        role: ReferenceRole,
        media_type: MediaType,
        index: usize,
    },
    Mask,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CreativeField {
    AspectRatio,
    Resolution,
    FramesPerSecond,
    Language,
}

impl CreativeField {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AspectRatio => "aspect-ratio",
            Self::Resolution => "resolution",
            Self::FramesPerSecond => "fps",
            Self::Language => "language",
        }
    }

    pub fn manifest_key(self) -> &'static str {
        match self {
            Self::AspectRatio => "aspect_ratio",
            Self::Resolution => "resolution",
            Self::FramesPerSecond => "fps",
            Self::Language => "language",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum ParameterValueType {
    Integer {
        minimum: Option<i64>,
        maximum: Option<i64>,
    },
    Number {
        minimum: Option<f64>,
        maximum: Option<f64>,
    },
    Boolean,
    Text {
        maximum_characters: Option<usize>,
    },
    Enumeration {
        values: Vec<Value>,
    },
}

impl ParameterValueType {
    pub fn normalize(&self, value: &Value) -> Option<Value> {
        match self {
            Self::Integer { minimum, maximum } => {
                let parsed = match value {
                    Value::Number(number) => integral_number_as_i64(number),
                    Value::String(text) => text.trim().parse::<i64>().ok(),
                    Value::Bool(_) | Value::Null | Value::Array(_) | Value::Object(_) => None,
                }?;
                if minimum.is_some_and(|limit| parsed < limit)
                    || maximum.is_some_and(|limit| parsed > limit)
                {
                    return None;
                }
                Some(Value::from(parsed))
            }
            Self::Number { minimum, maximum } => {
                let parsed = match value {
                    Value::Number(number) => number.as_f64(),
                    Value::String(text) => text.trim().parse::<f64>().ok(),
                    Value::Bool(_) | Value::Null | Value::Array(_) | Value::Object(_) => None,
                }?;
                if !parsed.is_finite()
                    || minimum.is_some_and(|limit| parsed < limit)
                    || maximum.is_some_and(|limit| parsed > limit)
                {
                    return None;
                }
                if let Value::Number(number) = value
                    && number.as_f64() == Some(parsed)
                {
                    return Some(Value::Number(number.clone()));
                }
                serde_json::Number::from_f64(parsed).map(Value::Number)
            }
            Self::Boolean => match value {
                Value::Bool(value) => Some(Value::Bool(*value)),
                Value::String(text) => match text.trim() {
                    "true" => Some(Value::Bool(true)),
                    "false" => Some(Value::Bool(false)),
                    _ => None,
                },
                Value::Number(_) | Value::Null | Value::Array(_) | Value::Object(_) => None,
            },
            Self::Text { maximum_characters } => {
                let Value::String(text) = value else {
                    return None;
                };
                if maximum_characters.is_some_and(|limit| text.chars().count() > limit) {
                    return None;
                }
                Some(Value::String(text.clone()))
            }
            Self::Enumeration { values } => values
                .iter()
                .find(|candidate| enumeration_matches(candidate, value))
                .cloned(),
        }
    }
}

fn enumeration_matches(candidate: &Value, value: &Value) -> bool {
    if candidate == value {
        return true;
    }
    let Some(candidate_text) = scalar_text(candidate) else {
        return false;
    };
    let Some(value_text) = scalar_text(value) else {
        return false;
    };
    candidate_text == value_text
}

fn integral_number_as_i64(number: &serde_json::Number) -> Option<i64> {
    if let Some(integer) = number.as_i64() {
        return Some(integer);
    }
    let value = number.as_f64()?;
    if !value.is_finite()
        || value.fract() != 0.0
        || value < i64::MIN as f64
        || value >= i64::MAX as f64
    {
        return None;
    }
    Some(value as i64)
}

pub fn json_number_from_f64(value: f64) -> Value {
    if value.is_finite()
        && value.fract() == 0.0
        && value >= i64::MIN as f64
        && value < i64::MAX as f64
        && value as i64 as f64 == value
    {
        Value::from(value as i64)
    } else {
        Value::from(value)
    }
}

fn scalar_text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(
            integral_number_as_i64(number)
                .map_or_else(|| number.to_string(), |value| value.to_string()),
        ),
        Value::Bool(value) => Some(value.to_string()),
        Value::Null | Value::Array(_) | Value::Object(_) => None,
    }
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct ParameterSpec {
    pub key: String,
    pub label: Option<String>,
    pub value_type: ParameterValueType,
    pub default: Option<Value>,
    pub required: bool,
    pub creative: Option<CreativeField>,
    pub value_map: BTreeMap<String, String>,
}

impl ParameterSpec {
    pub fn new(key: impl Into<String>, value_type: ParameterValueType) -> Self {
        Self {
            key: key.into(),
            label: None,
            value_type,
            default: None,
            required: false,
            creative: None,
            value_map: BTreeMap::new(),
        }
    }

    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn label(&self) -> Option<&str> {
        self.label.as_deref()
    }

    pub fn with_default(mut self, value: Value) -> Self {
        self.default = Some(value);
        self
    }

    pub fn with_required(mut self) -> Self {
        self.required = true;
        self
    }

    pub fn with_creative(mut self, field: CreativeField) -> Self {
        self.creative = Some(field);
        self
    }

    pub fn with_value_map(mut self, value_map: BTreeMap<String, String>) -> Self {
        self.value_map = value_map;
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ExclusiveRolePair {
    pub left: Vec<ReferenceRole>,
    pub right: Vec<ReferenceRole>,
}

impl ExclusiveRolePair {
    pub fn new(left: impl Into<Vec<ReferenceRole>>, right: impl Into<Vec<ReferenceRole>>) -> Self {
        Self {
            left: left.into(),
            right: right.into(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct InputRoleSpec {
    pub role: ReferenceRole,
    pub media_type: Option<MediaType>,
    pub minimum: u16,
    pub maximum: u16,
    pub max_bytes: Option<u64>,
}

impl InputRoleSpec {
    pub fn new(role: ReferenceRole, maximum: u16) -> Self {
        Self {
            role,
            media_type: role.expected_media_type(),
            minimum: 0,
            maximum,
            max_bytes: None,
        }
    }

    pub fn single(role: ReferenceRole) -> Self {
        Self::new(role, 1)
    }

    pub fn with_media_type(mut self, media_type: Option<MediaType>) -> Self {
        self.media_type = media_type;
        self
    }

    pub fn with_minimum(mut self, minimum: u16) -> Self {
        self.minimum = minimum;
        self
    }

    pub fn with_max_bytes(mut self, max_bytes: u64) -> Self {
        self.max_bytes = Some(max_bytes);
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct ModelParameterSchema {
    pub provider_id: String,
    pub model: String,
    pub family: String,
    pub media_type: Option<MediaType>,
    pub supports_vision: bool,
    pub parameters: Vec<ParameterSpec>,
    pub input_roles: Vec<InputRoleSpec>,
    pub supports_negative_prompt: bool,
    pub requires_prompt: bool,
    pub allow_unknown_parameters: bool,
    pub prompt_slot_syntax: Option<PromptSlotSyntax>,
    pub exclusive_role_groups: Option<Vec<ExclusiveRolePair>>,
}

impl Default for ModelParameterSchema {
    fn default() -> Self {
        Self {
            provider_id: String::new(),
            model: String::new(),
            family: String::new(),
            media_type: Some(MediaType::Image),
            supports_vision: false,
            parameters: Vec::new(),
            input_roles: Vec::new(),
            supports_negative_prompt: false,
            requires_prompt: true,
            allow_unknown_parameters: false,
            prompt_slot_syntax: None,
            exclusive_role_groups: None,
        }
    }
}

impl ModelParameterSchema {
    pub fn new(
        provider_id: impl Into<String>,
        model: impl Into<String>,
        family: impl Into<String>,
        media_type: MediaType,
    ) -> Self {
        Self {
            provider_id: provider_id.into(),
            model: model.into(),
            family: family.into(),
            media_type: Some(media_type),
            ..Self::default()
        }
    }

    pub fn text(
        provider_id: impl Into<String>,
        model: impl Into<String>,
        family: impl Into<String>,
    ) -> Self {
        Self {
            provider_id: provider_id.into(),
            model: model.into(),
            family: family.into(),
            media_type: None,
            ..Self::default()
        }
    }

    pub fn is_text(&self) -> bool {
        self.media_type.is_none()
    }

    pub fn with_vision(mut self) -> Self {
        self.supports_vision = true;
        self
    }

    pub fn with_parameter(mut self, parameter: ParameterSpec) -> Self {
        self.parameters.push(parameter);
        self
    }

    pub fn with_input_role(mut self, role: InputRoleSpec) -> Self {
        self.input_roles.push(role);
        self
    }

    pub fn with_negative_prompt(mut self) -> Self {
        self.supports_negative_prompt = true;
        self
    }

    pub fn allow_unknown_parameters(mut self, allow: bool) -> Self {
        self.allow_unknown_parameters = allow;
        self
    }

    pub fn with_prompt_slot_syntax(mut self, syntax: PromptSlotSyntax) -> Self {
        self.prompt_slot_syntax = Some(syntax);
        self
    }

    pub fn with_exclusive_role_groups(mut self, groups: Vec<ExclusiveRolePair>) -> Self {
        self.exclusive_role_groups = Some(groups);
        self
    }

    pub fn allow_mixed_frame_and_reference(mut self) -> Self {
        self.exclusive_role_groups = Some(Vec::new());
        self
    }

    pub fn effective_prompt_slot_syntax(&self) -> PromptSlotSyntax {
        if let Some(syntax) = &self.prompt_slot_syntax {
            return syntax.clone();
        }
        let haystack = format!(
            "{} {} {} {}",
            self.provider_id,
            self.model,
            self.family,
            self.media_type.map(MediaType::as_str).unwrap_or("")
        )
        .to_lowercase();
        match self.media_type {
            Some(MediaType::Image) => {
                if haystack.contains("qwen-image") || haystack.contains("qwen_image") {
                    PromptSlotSyntax::qwen_image_tag()
                } else {
                    PromptSlotSyntax::image_index()
                }
            }
            Some(MediaType::Video) => {
                if haystack.contains("veo")
                    || haystack.contains("gemini-omni")
                    || haystack.contains("gemini_omni")
                {
                    PromptSlotSyntax::semantic_omit()
                } else if haystack.contains("minimax")
                    || haystack.contains("hailuo")
                    || haystack.contains("h3")
                {
                    PromptSlotSyntax::picture_tag()
                } else if haystack.contains("kling") {
                    PromptSlotSyntax::kling_tag()
                } else {
                    PromptSlotSyntax::ref_brace()
                }
            }
            Some(MediaType::Audio) | None => PromptSlotSyntax::semantic_omit(),
        }
    }

    pub fn effective_exclusive_role_groups(&self) -> Vec<ExclusiveRolePair> {
        if let Some(groups) = &self.exclusive_role_groups {
            return groups.clone();
        }
        if self.media_type == Some(MediaType::Video)
            && self.input_roles.iter().any(|role| {
                matches!(
                    role.role,
                    ReferenceRole::FirstFrame | ReferenceRole::LastFrame
                )
            })
            && self
                .input_roles
                .iter()
                .any(|role| role.role == ReferenceRole::ReferenceImage)
        {
            return vec![ExclusiveRolePair::new(
                vec![ReferenceRole::FirstFrame, ReferenceRole::LastFrame],
                vec![ReferenceRole::ReferenceImage],
            )];
        }
        Vec::new()
    }

    pub fn parameter(&self, key: &str) -> Option<&ParameterSpec> {
        self.parameters
            .iter()
            .find(|parameter| parameter.key == key)
    }

    pub fn input_role(&self, role: ReferenceRole) -> Option<&InputRoleSpec> {
        self.input_roles.iter().find(|input| input.role == role)
    }

    fn diagnostic(
        &self,
        code: SchemaDiagnosticCode,
        parameter: impl Into<String>,
        location: impl Into<String>,
        value: Option<&Value>,
    ) -> SchemaDiagnostic {
        let parameter = parameter.into();
        let spec = self.parameter(&parameter);
        let label = spec
            .and_then(|spec| spec.label())
            .map(str::trim)
            .filter(|label| !label.is_empty())
            .map(|label| bounded_schema_detail_text(label, MAX_SCHEMA_DIAGNOSTIC_LABEL_CHARS));
        let value = value
            .map(schema_detail_value)
            .filter(|text| !text.is_empty())
            .map(|text| bounded_schema_detail_text(&text, MAX_SCHEMA_DIAGNOSTIC_VALUE_CHARS));
        let mut allowed_values = Vec::new();
        let mut minimum = None;
        let mut maximum = None;
        if let Some(spec) = spec {
            match &spec.value_type {
                ParameterValueType::Enumeration { values } => {
                    for value in values.iter().take(MAX_SCHEMA_DIAGNOSTIC_ALLOWED_VALUES) {
                        let text = schema_detail_value(value);
                        if !text.is_empty() {
                            allowed_values.push(bounded_schema_detail_text(
                                &text,
                                MAX_SCHEMA_DIAGNOSTIC_ALLOWED_VALUE_CHARS,
                            ));
                        }
                    }
                }
                ParameterValueType::Integer {
                    minimum: minimum_value,
                    maximum: maximum_value,
                } => {
                    minimum = minimum_value.map(|value| value.to_string());
                    maximum = maximum_value.map(|value| value.to_string());
                }
                ParameterValueType::Number {
                    minimum: minimum_value,
                    maximum: maximum_value,
                } => {
                    minimum = minimum_value
                        .filter(|value| value.is_finite())
                        .map(format_schema_detail_number);
                    maximum = maximum_value
                        .filter(|value| value.is_finite())
                        .map(format_schema_detail_number);
                }
                ParameterValueType::Boolean => {
                    allowed_values.push("true".to_owned());
                    allowed_values.push("false".to_owned());
                }
                ParameterValueType::Text { maximum_characters } => {
                    maximum = maximum_characters.map(|limit| limit.to_string());
                }
            }
        }
        SchemaDiagnostic {
            code,
            parameter,
            location: location.into(),
            label,
            value,
            allowed_values,
            minimum,
            maximum,
        }
    }

    pub fn resolve(
        &self,
        creative: &CreativeValues,
        overrides: &Map<String, Value>,
    ) -> ResolvedParameters {
        let mut resolved = ResolvedParameters::default();
        for parameter in &self.parameters {
            let Some(default) = &parameter.default else {
                continue;
            };
            match parameter.value_type.normalize(default) {
                Some(value) => {
                    resolved
                        .origins
                        .insert(parameter.key.clone(), ParameterOrigin::SchemaDefault);
                    resolved.values.insert(parameter.key.clone(), value);
                }
                None => resolved.diagnostics.push(self.diagnostic(
                    SchemaDiagnosticCode::InvalidDefault,
                    parameter.key.clone(),
                    format!("schema.default.{}", parameter.key),
                    Some(default),
                )),
            }
        }
        for parameter in &self.parameters {
            let Some(field) = parameter.creative else {
                continue;
            };
            if overrides.contains_key(&parameter.key) {
                continue;
            }
            let Some(value) = creative.value(field) else {
                continue;
            };
            let converted = if parameter.value_map.is_empty() {
                parameter.value_type.normalize(&value)
            } else {
                let mapped = match &value {
                    Value::String(text) => parameter.value_map.get(text),
                    Value::Number(_)
                    | Value::Bool(_)
                    | Value::Null
                    | Value::Array(_)
                    | Value::Object(_) => None,
                };
                mapped.and_then(|mapped| {
                    parameter
                        .value_type
                        .normalize(&Value::String(mapped.clone()))
                })
            };
            match converted {
                Some(value) => {
                    resolved
                        .origins
                        .insert(parameter.key.clone(), ParameterOrigin::CreativeDefault);
                    resolved.values.insert(parameter.key.clone(), value);
                }
                None => {
                    resolved.values.remove(&parameter.key);
                    resolved.origins.remove(&parameter.key);
                    resolved.diagnostics.push(self.diagnostic(
                        SchemaDiagnosticCode::InvalidValue,
                        parameter.key.clone(),
                        format!("creative_defaults.{}", field.manifest_key()),
                        Some(&value),
                    ));
                }
            }
        }
        for (key, value) in overrides {
            match self.parameter(key) {
                Some(parameter) => match parameter.value_type.normalize(value) {
                    Some(value) => {
                        resolved
                            .origins
                            .insert(key.clone(), ParameterOrigin::ExplicitOverride);
                        resolved.values.insert(key.clone(), value);
                    }
                    None => {
                        resolved.values.remove(key);
                        resolved.origins.remove(key);
                        resolved.diagnostics.push(self.diagnostic(
                            SchemaDiagnosticCode::InvalidValue,
                            key.clone(),
                            format!("params.{key}"),
                            Some(value),
                        ));
                    }
                },
                None if self.allow_unknown_parameters => {
                    resolved
                        .origins
                        .insert(key.clone(), ParameterOrigin::ExplicitOverride);
                    resolved.values.insert(key.clone(), value.clone());
                }
                None => resolved.diagnostics.push(self.diagnostic(
                    SchemaDiagnosticCode::UnknownParameter,
                    key.clone(),
                    format!("params.{key}"),
                    Some(value),
                )),
            }
        }
        for parameter in &self.parameters {
            if parameter.required && !resolved.values.contains_key(&parameter.key) {
                resolved.diagnostics.push(self.diagnostic(
                    SchemaDiagnosticCode::MissingParameter,
                    parameter.key.clone(),
                    format!("params.{}", parameter.key),
                    None,
                ));
            }
        }
        resolved
    }

    pub fn validate_generation_request(&self, request: &MediaRequest) -> Vec<SchemaDiagnostic> {
        let mut diagnostics = Vec::new();
        validate_slot_references(request, &mut diagnostics);
        let provided = request_parameter_values(request);
        for (key, value) in &provided {
            match self.parameter(key) {
                Some(parameter) => {
                    if parameter.value_type.normalize(value).is_none() {
                        diagnostics.push(self.diagnostic(
                            SchemaDiagnosticCode::InvalidValue,
                            key.clone(),
                            format!("params.{key}"),
                            Some(value),
                        ));
                    }
                }
                None if self.allow_unknown_parameters => {}
                None => diagnostics.push(self.diagnostic(
                    SchemaDiagnosticCode::UnknownParameter,
                    key.clone(),
                    format!("params.{key}"),
                    Some(value),
                )),
            }
        }
        for parameter in &self.parameters {
            if parameter.required && !provided.contains_key(&parameter.key) {
                diagnostics.push(self.diagnostic(
                    SchemaDiagnosticCode::MissingParameter,
                    parameter.key.clone(),
                    format!("params.{}", parameter.key),
                    None,
                ));
            }
        }
        if request
            .negative_prompt()
            .is_some_and(|text| !text.trim().is_empty())
            && !self.supports_negative_prompt
        {
            diagnostics.push(SchemaDiagnostic::new(
                SchemaDiagnosticCode::NegativePromptUnsupported,
                "negative-prompt",
                "prompt.negative",
            ));
        }
        let mut counts: BTreeMap<ReferenceRole, u16> = BTreeMap::new();
        for (role, media_type) in request_slot_media_types(request) {
            let Some(specification) = self.input_role(role) else {
                diagnostics.push(SchemaDiagnostic::new(
                    SchemaDiagnosticCode::SlotUnavailable,
                    role.as_str(),
                    "prompt.slots",
                ));
                continue;
            };
            if let Some(expected) = specification.media_type
                && media_type != Some(expected)
            {
                diagnostics.push(SchemaDiagnostic::new(
                    SchemaDiagnosticCode::MediaTypeMismatch,
                    role.as_str(),
                    "prompt.slots",
                ));
            }
            let count = counts.entry(role).or_insert(0);
            *count = count.saturating_add(1);
        }
        for specification in &self.input_roles {
            let count = counts.get(&specification.role).copied().unwrap_or(0);
            if count < specification.minimum || count > specification.maximum {
                diagnostics.push(SchemaDiagnostic::new(
                    SchemaDiagnosticCode::SlotCount,
                    specification.role.as_str(),
                    "prompt.slots",
                ));
            }
        }
        push_exclusive_role_diagnostics(self, &counts, &mut diagnostics);
        diagnostics
    }
}

fn push_exclusive_role_diagnostics(
    schema: &ModelParameterSchema,
    counts: &BTreeMap<ReferenceRole, u16>,
    diagnostics: &mut Vec<SchemaDiagnostic>,
) {
    for pair in schema.effective_exclusive_role_groups() {
        let left = pair
            .left
            .iter()
            .find(|role| counts.get(role).copied().unwrap_or(0) > 0);
        let right = pair
            .right
            .iter()
            .find(|role| counts.get(role).copied().unwrap_or(0) > 0);
        if let (Some(left), Some(right)) = (left, right) {
            diagnostics.push(SchemaDiagnostic::new(
                SchemaDiagnosticCode::MutuallyExclusiveRoles,
                left.as_str(),
                right.as_str(),
            ));
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct CreativeValues {
    pub aspect_ratio: Option<String>,
    pub resolution: Option<String>,
    pub frames_per_second: Option<u32>,
    pub language: Option<String>,
}

impl CreativeValues {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_aspect_ratio(mut self, aspect_ratio: impl Into<String>) -> Self {
        self.aspect_ratio = Some(aspect_ratio.into());
        self
    }

    pub fn with_resolution(mut self, resolution: impl Into<String>) -> Self {
        self.resolution = Some(resolution.into());
        self
    }

    pub fn with_frames_per_second(mut self, frames_per_second: u32) -> Self {
        self.frames_per_second = Some(frames_per_second);
        self
    }

    pub fn with_language(mut self, language: impl Into<String>) -> Self {
        self.language = Some(language.into());
        self
    }

    fn value(&self, field: CreativeField) -> Option<Value> {
        match field {
            CreativeField::AspectRatio => self
                .aspect_ratio
                .as_ref()
                .map(|value| Value::String(value.clone())),
            CreativeField::Resolution => self
                .resolution
                .as_ref()
                .map(|value| Value::String(value.clone())),
            CreativeField::FramesPerSecond => self.frames_per_second.map(Value::from),
            CreativeField::Language => self
                .language
                .as_ref()
                .map(|value| Value::String(value.clone())),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SchemaDiagnosticCode {
    UnknownParameter,
    InvalidValue,
    MissingParameter,
    InvalidCombination,
    InvalidDefault,
    SchemaUnavailable,
    SlotUnavailable,
    SlotCount,
    MediaTypeMismatch,
    NegativePromptUnsupported,
    UnsupportedRequest,
    MutuallyExclusiveRoles,
}

impl SchemaDiagnosticCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::UnknownParameter => "providers.parameter_unknown",
            Self::InvalidValue => "providers.parameter_invalid",
            Self::MissingParameter => "providers.parameter_missing",
            Self::InvalidCombination => "providers.parameter_combination",
            Self::InvalidDefault => "providers.parameter_invalid_default",
            Self::SchemaUnavailable => "providers.schema_unavailable",
            Self::SlotUnavailable => "providers.slot_unavailable",
            Self::SlotCount => "providers.slot_count",
            Self::MediaTypeMismatch => "providers.slot_media_type",
            Self::NegativePromptUnsupported => "providers.negative_prompt_unsupported",
            Self::UnsupportedRequest => "providers.unsupported_request",
            Self::MutuallyExclusiveRoles => "providers.mutually_exclusive_roles",
        }
    }
}

const MAX_SCHEMA_DIAGNOSTIC_LABEL_CHARS: usize = 128;
const MAX_SCHEMA_DIAGNOSTIC_VALUE_CHARS: usize = 128;
const MAX_SCHEMA_DIAGNOSTIC_ALLOWED_VALUES: usize = 24;
const MAX_SCHEMA_DIAGNOSTIC_ALLOWED_VALUE_CHARS: usize = 64;

fn bounded_schema_detail_text(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    let mut truncated: String = text
        .chars()
        .take(max_chars.saturating_sub(1))
        .collect();
    truncated.push('…');
    truncated
}

fn schema_detail_value(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(_) | Value::Bool(_) => scalar_text(value).unwrap_or_else(|| value.to_string()),
        Value::Null | Value::Array(_) | Value::Object(_) => value.to_string(),
    }
}

fn format_schema_detail_number(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{value:.0}")
    } else {
        value.to_string()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct SchemaDiagnostic {
    pub code: SchemaDiagnosticCode,
    pub parameter: String,
    pub location: String,
    pub label: Option<String>,
    pub value: Option<String>,
    pub allowed_values: Vec<String>,
    pub minimum: Option<String>,
    pub maximum: Option<String>,
}

impl SchemaDiagnostic {
    pub fn new(
        code: SchemaDiagnosticCode,
        parameter: impl Into<String>,
        location: impl Into<String>,
    ) -> Self {
        Self {
            code,
            parameter: parameter.into(),
            location: location.into(),
            label: None,
            value: None,
            allowed_values: Vec::new(),
            minimum: None,
            maximum: None,
        }
    }

    pub fn expected_text(&self) -> Option<String> {
        let expected = if !self.allowed_values.is_empty() {
            self.allowed_values.join(", ")
        } else {
            match (&self.minimum, &self.maximum) {
                (Some(minimum), Some(maximum)) => format!("{minimum}–{maximum}"),
                (Some(minimum), None) => format!("≥{minimum}"),
                (None, Some(maximum)) => format!("≤{maximum}"),
                (None, None) => return None,
            }
        };
        Some(bounded_schema_detail_text(
            &expected,
            MAX_SCHEMA_DIAGNOSTIC_VALUE_CHARS,
        ))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ParameterOrigin {
    SchemaDefault,
    CreativeDefault,
    ExplicitOverride,
}

impl ParameterOrigin {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SchemaDefault => "schema-default",
            Self::CreativeDefault => "creative-default",
            Self::ExplicitOverride => "explicit-override",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct ResolvedParameters {
    pub values: Map<String, Value>,
    pub origins: BTreeMap<String, ParameterOrigin>,
    pub diagnostics: Vec<SchemaDiagnostic>,
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct PromptAttachment {
    pub role: ReferenceRole,
    pub input: MediaInput,
}

impl PromptAttachment {
    pub fn new(role: ReferenceRole, input: MediaInput) -> Self {
        Self { role, input }
    }
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum PromptPart {
    Text(String),
    Media {
        role: ReferenceRole,
        input: MediaInput,
    },
    Slot {
        index: usize,
    },
}

impl PromptPart {
    pub fn text(text: impl Into<String>) -> Self {
        Self::Text(text.into())
    }

    pub fn media(role: ReferenceRole, input: MediaInput) -> Self {
        Self::Media { role, input }
    }

    pub fn slot(index: usize) -> Self {
        Self::Slot { index }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct NeutralRequest {
    pub parts: Vec<PromptPart>,
    pub attachments: Vec<PromptAttachment>,
    pub negative_prompt: Option<String>,
    pub creative: CreativeValues,
    pub overrides: Map<String, Value>,
}

impl NeutralRequest {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_part(mut self, part: PromptPart) -> Self {
        self.parts.push(part);
        self
    }

    pub fn with_attachment(mut self, attachment: PromptAttachment) -> Self {
        self.attachments.push(attachment);
        self
    }

    pub fn with_negative_prompt(mut self, negative_prompt: impl Into<String>) -> Self {
        self.negative_prompt = Some(negative_prompt.into());
        self
    }

    pub fn with_creative(mut self, creative: CreativeValues) -> Self {
        self.creative = creative;
        self
    }

    pub fn with_override(mut self, key: impl Into<String>, value: Value) -> Self {
        self.overrides.insert(key.into(), value);
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct LoweredSlot {
    pub attachment: usize,
    pub role: ReferenceRole,
    pub media_type: Option<MediaType>,
    pub index: usize,
    pub mask: bool,
    pub occurrences: usize,
    pub reference_position: Option<usize>,
}

#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct LoweredGeneration {
    pub prompt: String,
    pub negative_prompt: Option<String>,
    pub parameters: Map<String, Value>,
    pub origins: BTreeMap<String, ParameterOrigin>,
    pub slots: Vec<LoweredSlot>,
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct RenderedGeneration {
    pub request: MediaRequest,
    pub parameters: Map<String, Value>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct RenderFailure {
    pub diagnostics: Vec<SchemaDiagnostic>,
}

impl RenderFailure {
    pub fn new(diagnostics: Vec<SchemaDiagnostic>) -> Self {
        Self { diagnostics }
    }

    pub fn diagnostics(&self) -> &[SchemaDiagnostic] {
        &self.diagnostics
    }
}

struct PlannedSlot {
    attachment: usize,
    role: ReferenceRole,
    media_type: Option<MediaType>,
    index: usize,
    mask: bool,
    occurrences: usize,
    reference_position: Option<usize>,
}

#[derive(Clone, Copy)]
enum SlotPlacement {
    Plain,
    Mask,
    Reference(usize),
}

#[derive(Default)]
struct AttachmentPlan {
    images: Vec<usize>,
    videos: Vec<usize>,
    audios: Vec<usize>,
    documents: Vec<usize>,
    first_frame: Option<usize>,
    last_frame: Option<usize>,
    mask: Option<usize>,
    slots: Vec<PlannedSlot>,
    reference_count: usize,
    diagnostics: Vec<SchemaDiagnostic>,
}

impl AttachmentPlan {
    fn push_slot(
        &mut self,
        attachment: usize,
        role: ReferenceRole,
        media_type: Option<MediaType>,
        index: usize,
        occurrences: usize,
        placement: SlotPlacement,
    ) {
        self.slots.push(PlannedSlot {
            attachment,
            role,
            media_type,
            index,
            mask: matches!(placement, SlotPlacement::Mask),
            occurrences,
            reference_position: match placement {
                SlotPlacement::Plain | SlotPlacement::Mask => None,
                SlotPlacement::Reference(position) => Some(position),
            },
        });
    }

    fn next_reference_position(&mut self) -> usize {
        self.reference_count = self.reference_count.saturating_add(1);
        self.reference_count
    }
}

struct PreparedGeneration {
    prompt: String,
    negative_prompt: Option<String>,
    parameters: Map<String, Value>,
    origins: BTreeMap<String, ParameterOrigin>,
    slots: Vec<LoweredSlot>,
    is_speech: bool,
}

pub fn lower_generation(
    schema: &ModelParameterSchema,
    neutral: &NeutralRequest,
) -> Result<LoweredGeneration, RenderFailure> {
    let (prepared, _) = prepare_generation(schema, neutral)?;
    Ok(LoweredGeneration {
        prompt: prepared.prompt,
        negative_prompt: prepared.negative_prompt,
        parameters: prepared.parameters,
        origins: prepared.origins,
        slots: prepared.slots,
    })
}

pub fn render_generation(
    schema: &ModelParameterSchema,
    selection: MediaSelection,
    neutral: NeutralRequest,
) -> Result<RenderedGeneration, RenderFailure> {
    let Some(media_type) = schema.media_type else {
        return Err(RenderFailure::new(vec![SchemaDiagnostic::new(
            SchemaDiagnosticCode::UnsupportedRequest,
            "media-type",
            "model.media_type",
        )]));
    };
    let (prepared, plan) = prepare_generation(schema, &neutral)?;
    let NeutralRequest {
        parts, attachments, ..
    } = neutral;
    let mut owned: Vec<Option<(ReferenceRole, MediaInput)>> = attachments
        .into_iter()
        .map(|attachment| Some((attachment.role, attachment.input)))
        .collect();
    for part in parts {
        if let PromptPart::Media { role, input } = part {
            owned.push(Some((role, input)));
        }
    }
    let PreparedGeneration {
        prompt,
        negative_prompt,
        parameters,
        is_speech,
        ..
    } = prepared;
    let mut values = parameters.clone();
    let request = match media_type {
        MediaType::Image => MediaRequest::Image(render_image_request(
            selection,
            prompt,
            negative_prompt,
            &plan,
            &mut owned,
            &mut values,
        )),
        MediaType::Video => MediaRequest::Video(render_video_request(
            selection,
            prompt,
            negative_prompt,
            &plan,
            &mut owned,
            &mut values,
        )),
        MediaType::Audio => MediaRequest::Audio(render_audio_request(
            selection,
            prompt,
            is_speech,
            &plan,
            &mut owned,
            &mut values,
        )),
    };
    Ok(RenderedGeneration {
        request,
        parameters,
    })
}

fn prepare_generation(
    schema: &ModelParameterSchema,
    neutral: &NeutralRequest,
) -> Result<(PreparedGeneration, AttachmentPlan), RenderFailure> {
    let ResolvedParameters {
        values: parameters,
        origins,
        diagnostics: resolve_diagnostics,
    } = schema.resolve(&neutral.creative, &neutral.overrides);
    let mut diagnostics = resolve_diagnostics;
    let mut effective: Vec<(ReferenceRole, &MediaInput)> = neutral
        .attachments
        .iter()
        .map(|attachment| (attachment.role, &attachment.input))
        .collect();
    for part in &neutral.parts {
        if let PromptPart::Media { role, input } = part {
            effective.push((*role, input));
        }
    }
    let mut occurrences: BTreeMap<usize, usize> = BTreeMap::new();
    let mut invalid_slots = BTreeSet::new();
    for part in &neutral.parts {
        let PromptPart::Slot { index } = part else {
            continue;
        };
        if *index >= effective.len() {
            invalid_slots.insert(*index);
        } else {
            let count = occurrences.entry(*index).or_insert(0);
            *count = count.saturating_add(1);
        }
    }
    let plan = plan_attachments(schema, &effective, &occurrences);
    let syntax = schema.effective_prompt_slot_syntax();
    let mut modality_indexes: BTreeMap<usize, usize> = BTreeMap::new();
    let mut modality_counts: BTreeMap<Option<MediaType>, usize> = BTreeMap::new();
    for slot in &plan.slots {
        let next = modality_counts.entry(slot.media_type).or_insert(0);
        modality_indexes.insert(slot.attachment, *next);
        *next = next.saturating_add(1);
    }
    let mut prompt = String::new();
    let mut after_slot = false;
    let mut omitted_slot = false;
    for part in &neutral.parts {
        match part {
            PromptPart::Text(text) => {
                if text.is_empty() {
                    continue;
                }
                if after_slot
                    && !prompt.chars().last().is_some_and(char::is_whitespace)
                    && text.chars().next().is_some_and(is_word_character)
                {
                    prompt.push(' ');
                }
                prompt.push_str(text);
                after_slot = false;
            }
            PromptPart::Media { .. } => {}
            PromptPart::Slot { index } => {
                let Some(slot) = plan.slots.iter().find(|slot| slot.attachment == *index) else {
                    continue;
                };
                let position = slot
                    .reference_position
                    .unwrap_or_else(|| slot.index.saturating_add(1));
                let modality_index = modality_indexes
                    .get(&slot.attachment)
                    .copied()
                    .unwrap_or(slot.index);
                let Some(marker) = syntax.render_slot(
                    slot.media_type,
                    position,
                    modality_index,
                    plan.videos.len(),
                ) else {
                    omitted_slot = true;
                    after_slot = true;
                    continue;
                };
                if prompt.chars().last().is_some_and(|character| {
                    !character.is_whitespace() && !is_opening_delimiter(character)
                }) {
                    prompt.push(' ');
                }
                prompt.push_str(&marker);
                after_slot = true;
            }
        }
    }
    if omitted_slot {
        prompt = normalize_omitted_slot_spacing(&prompt);
    }
    let prompt_missing = match schema.media_type {
        Some(MediaType::Audio) => prompt.trim().is_empty(),
        Some(MediaType::Image) | Some(MediaType::Video) | None => {
            schema.requires_prompt && prompt.trim().is_empty()
        }
    };
    if prompt_missing {
        diagnostics.push(SchemaDiagnostic::new(
            SchemaDiagnosticCode::MissingParameter,
            "prompt",
            "prompt",
        ));
    }
    let negative_prompt = neutral
        .negative_prompt
        .clone()
        .filter(|text| !text.trim().is_empty());
    if negative_prompt.is_some() && !schema.supports_negative_prompt {
        diagnostics.push(SchemaDiagnostic::new(
            SchemaDiagnosticCode::NegativePromptUnsupported,
            "negative-prompt",
            "prompt.negative",
        ));
    }
    for index in invalid_slots {
        diagnostics.push(SchemaDiagnostic::new(
            SchemaDiagnosticCode::SlotUnavailable,
            format!("slot-{index}"),
            "prompt.slots",
        ));
    }
    diagnostics.extend(plan.diagnostics.iter().cloned());
    if !diagnostics.is_empty() {
        return Err(RenderFailure::new(diagnostics));
    }
    let is_speech = schema.media_type == Some(MediaType::Audio)
        && parameters.get("mode").and_then(Value::as_str) == Some("tts");
    let slots = plan
        .slots
        .iter()
        .map(|slot| LoweredSlot {
            attachment: slot.attachment,
            role: slot.role,
            media_type: slot.media_type,
            index: slot.index,
            mask: slot.mask,
            occurrences: slot.occurrences,
            reference_position: slot.reference_position,
        })
        .collect();
    Ok((
        PreparedGeneration {
            prompt,
            negative_prompt,
            parameters,
            origins,
            slots,
            is_speech,
        },
        plan,
    ))
}

fn is_word_character(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

fn is_opening_delimiter(character: char) -> bool {
    matches!(
        character,
        '(' | '（' | '[' | '【' | '{' | '“' | '"' | '\'' | '‘' | '《' | '<'
    )
}

fn normalize_omitted_slot_spacing(prompt: &str) -> String {
    let mut output = String::with_capacity(prompt.len());
    let mut previous_space = false;
    for character in prompt.chars() {
        if character == ' ' {
            if previous_space {
                continue;
            }
            previous_space = true;
        } else {
            previous_space = false;
        }
        output.push(character);
    }
    output.trim_matches(' ').to_owned()
}

fn plan_attachments(
    schema: &ModelParameterSchema,
    attachments: &[(ReferenceRole, &MediaInput)],
    occurrences: &BTreeMap<usize, usize>,
) -> AttachmentPlan {
    let mut plan = AttachmentPlan::default();
    let mut counts: BTreeMap<ReferenceRole, u16> = BTreeMap::new();
    for (attachment, (role, input)) in attachments.iter().enumerate() {
        let Some(specification) = schema.input_role(*role) else {
            plan.diagnostics.push(SchemaDiagnostic::new(
                SchemaDiagnosticCode::SlotUnavailable,
                role.as_str(),
                "prompt.slots",
            ));
            continue;
        };
        if let Some(expected) = specification.media_type
            && input.kind() != Some(expected)
        {
            plan.diagnostics.push(SchemaDiagnostic::new(
                SchemaDiagnosticCode::MediaTypeMismatch,
                role.as_str(),
                "prompt.slots",
            ));
        }
        let count = counts.entry(*role).or_insert(0);
        *count = count.saturating_add(1);
        let occurrences = occurrences.get(&attachment).copied().unwrap_or(0);
        match schema.media_type {
            Some(MediaType::Image) => {
                plan_image_attachment(&mut plan, attachment, *role, input, occurrences);
            }
            Some(MediaType::Video) => {
                plan_video_attachment(&mut plan, attachment, *role, input, occurrences);
            }
            Some(MediaType::Audio) => {
                plan_audio_attachment(&mut plan, attachment, *role, input, occurrences);
            }
            None => {
                plan_text_attachment(
                    &mut plan,
                    attachment,
                    *role,
                    input,
                    occurrences,
                    schema.supports_vision,
                );
            }
        }
    }
    for specification in &schema.input_roles {
        let count = counts.get(&specification.role).copied().unwrap_or(0);
        if count < specification.minimum || count > specification.maximum {
            plan.diagnostics.push(SchemaDiagnostic::new(
                SchemaDiagnosticCode::SlotCount,
                specification.role.as_str(),
                "prompt.slots",
            ));
        }
    }
    push_exclusive_role_diagnostics(schema, &counts, &mut plan.diagnostics);
    plan
}

fn plan_image_attachment(
    plan: &mut AttachmentPlan,
    attachment: usize,
    role: ReferenceRole,
    input: &MediaInput,
    occurrences: usize,
) {
    match role {
        ReferenceRole::ReferenceImage
        | ReferenceRole::StyleReference
        | ReferenceRole::ControlDepth
        | ReferenceRole::ControlPose => {
            let index = plan.images.len();
            plan.images.push(attachment);
            let position = plan.next_reference_position();
            plan.push_slot(
                attachment,
                role,
                Some(MediaType::Image),
                index,
                occurrences,
                SlotPlacement::Reference(position),
            );
        }
        ReferenceRole::Attachment => match input.kind() {
            Some(MediaType::Image) => {
                let index = plan.images.len();
                plan.images.push(attachment);
                let position = plan.next_reference_position();
                plan.push_slot(
                    attachment,
                    role,
                    Some(MediaType::Image),
                    index,
                    occurrences,
                    SlotPlacement::Reference(position),
                );
            }
            Some(MediaType::Video) | Some(MediaType::Audio) | None => {
                plan.diagnostics.push(SchemaDiagnostic::new(
                    SchemaDiagnosticCode::MediaTypeMismatch,
                    role.as_str(),
                    "prompt.slots",
                ));
            }
        },
        ReferenceRole::InpaintMask => {
            plan.mask = Some(attachment);
            plan.push_slot(
                attachment,
                role,
                Some(MediaType::Image),
                0,
                occurrences,
                SlotPlacement::Mask,
            );
        }
        ReferenceRole::FirstFrame
        | ReferenceRole::LastFrame
        | ReferenceRole::ReferenceVideo
        | ReferenceRole::VoiceReference
        | ReferenceRole::AudioReference
        | ReferenceRole::BackgroundAudio
        | ReferenceRole::LipSyncAudio
        | ReferenceRole::SystemContext => plan.diagnostics.push(SchemaDiagnostic::new(
            SchemaDiagnosticCode::SlotUnavailable,
            role.as_str(),
            "prompt.slots",
        )),
    }
}

fn plan_video_attachment(
    plan: &mut AttachmentPlan,
    attachment: usize,
    role: ReferenceRole,
    input: &MediaInput,
    occurrences: usize,
) {
    match role {
        ReferenceRole::ReferenceImage => {
            let index = plan.images.len();
            plan.images.push(attachment);
            let position = plan.next_reference_position();
            plan.push_slot(
                attachment,
                role,
                Some(MediaType::Image),
                index,
                occurrences,
                SlotPlacement::Reference(position),
            );
        }
        ReferenceRole::StyleReference => {
            let index = plan.images.len();
            plan.images.push(attachment);
            let position = plan.next_reference_position();
            plan.push_slot(
                attachment,
                role,
                Some(MediaType::Image),
                index,
                occurrences,
                SlotPlacement::Reference(position),
            );
        }
        ReferenceRole::Attachment => match input.kind() {
            Some(MediaType::Image) => {
                let index = plan.images.len();
                plan.images.push(attachment);
                let position = plan.next_reference_position();
                plan.push_slot(
                    attachment,
                    role,
                    Some(MediaType::Image),
                    index,
                    occurrences,
                    SlotPlacement::Reference(position),
                );
            }
            Some(MediaType::Video) => {
                let index = plan.videos.len();
                plan.videos.push(attachment);
                let position = plan.next_reference_position();
                plan.push_slot(
                    attachment,
                    role,
                    Some(MediaType::Video),
                    index,
                    occurrences,
                    SlotPlacement::Reference(position),
                );
            }
            Some(MediaType::Audio) => {
                let index = plan.audios.len();
                plan.audios.push(attachment);
                let position = plan.next_reference_position();
                plan.push_slot(
                    attachment,
                    role,
                    Some(MediaType::Audio),
                    index,
                    occurrences,
                    SlotPlacement::Reference(position),
                );
            }
            None => plan.diagnostics.push(SchemaDiagnostic::new(
                SchemaDiagnosticCode::MediaTypeMismatch,
                role.as_str(),
                "prompt.slots",
            )),
        },
        ReferenceRole::ReferenceVideo => {
            let index = plan.videos.len();
            plan.videos.push(attachment);
            let position = plan.next_reference_position();
            plan.push_slot(
                attachment,
                role,
                Some(MediaType::Video),
                index,
                occurrences,
                SlotPlacement::Reference(position),
            );
        }
        ReferenceRole::AudioReference => {
            let index = plan.audios.len();
            plan.audios.push(attachment);
            let position = plan.next_reference_position();
            plan.push_slot(
                attachment,
                role,
                Some(MediaType::Audio),
                index,
                occurrences,
                SlotPlacement::Reference(position),
            );
        }
        ReferenceRole::VoiceReference
        | ReferenceRole::BackgroundAudio
        | ReferenceRole::LipSyncAudio => {
            let index = plan.audios.len();
            plan.audios.push(attachment);
            let position = plan.next_reference_position();
            plan.push_slot(
                attachment,
                role,
                Some(MediaType::Audio),
                index,
                occurrences,
                SlotPlacement::Reference(position),
            );
        }
        ReferenceRole::FirstFrame => {
            plan.first_frame = Some(attachment);
            let position = plan.next_reference_position();
            plan.push_slot(
                attachment,
                role,
                Some(MediaType::Image),
                0,
                occurrences,
                SlotPlacement::Reference(position),
            );
        }
        ReferenceRole::LastFrame => {
            plan.last_frame = Some(attachment);
            let position = plan.next_reference_position();
            plan.push_slot(
                attachment,
                role,
                Some(MediaType::Image),
                0,
                occurrences,
                SlotPlacement::Reference(position),
            );
        }
        ReferenceRole::InpaintMask
        | ReferenceRole::ControlDepth
        | ReferenceRole::ControlPose
        | ReferenceRole::SystemContext => plan.diagnostics.push(SchemaDiagnostic::new(
            SchemaDiagnosticCode::SlotUnavailable,
            role.as_str(),
            "prompt.slots",
        )),
    }
}

fn plan_audio_attachment(
    plan: &mut AttachmentPlan,
    attachment: usize,
    role: ReferenceRole,
    input: &MediaInput,
    occurrences: usize,
) {
    match role {
        ReferenceRole::VoiceReference
        | ReferenceRole::AudioReference
        | ReferenceRole::BackgroundAudio
        | ReferenceRole::LipSyncAudio => {
            let index = plan.audios.len();
            plan.audios.push(attachment);
            plan.push_slot(
                attachment,
                role,
                Some(MediaType::Audio),
                index,
                occurrences,
                SlotPlacement::Plain,
            );
        }
        ReferenceRole::Attachment => match input.kind() {
            Some(MediaType::Audio) => {
                let index = plan.audios.len();
                plan.audios.push(attachment);
                plan.push_slot(
                    attachment,
                    role,
                    Some(MediaType::Audio),
                    index,
                    occurrences,
                    SlotPlacement::Plain,
                );
            }
            Some(MediaType::Image) => {
                let index = plan.images.len();
                plan.images.push(attachment);
                plan.push_slot(
                    attachment,
                    role,
                    Some(MediaType::Image),
                    index,
                    occurrences,
                    SlotPlacement::Plain,
                );
            }
            Some(MediaType::Video) | None => plan.diagnostics.push(SchemaDiagnostic::new(
                SchemaDiagnosticCode::MediaTypeMismatch,
                role.as_str(),
                "prompt.slots",
            )),
        },
        ReferenceRole::FirstFrame
        | ReferenceRole::LastFrame
        | ReferenceRole::ReferenceImage
        | ReferenceRole::StyleReference
        | ReferenceRole::InpaintMask
        | ReferenceRole::ControlDepth
        | ReferenceRole::ControlPose
        | ReferenceRole::ReferenceVideo
        | ReferenceRole::SystemContext => plan.diagnostics.push(SchemaDiagnostic::new(
            SchemaDiagnosticCode::SlotUnavailable,
            role.as_str(),
            "prompt.slots",
        )),
    }
}

fn plan_text_attachment(
    plan: &mut AttachmentPlan,
    attachment: usize,
    role: ReferenceRole,
    input: &MediaInput,
    occurrences: usize,
    supports_vision: bool,
) {
    match role {
        ReferenceRole::ReferenceImage => {
            let index = plan.images.len();
            plan.images.push(attachment);
            plan.push_slot(
                attachment,
                role,
                Some(MediaType::Image),
                index,
                occurrences,
                SlotPlacement::Plain,
            );
        }
        ReferenceRole::Attachment => match input.kind() {
            Some(MediaType::Image) if supports_vision => {
                let index = plan.images.len();
                plan.images.push(attachment);
                plan.push_slot(
                    attachment,
                    role,
                    Some(MediaType::Image),
                    index,
                    occurrences,
                    SlotPlacement::Plain,
                );
            }
            Some(MediaType::Image) => plan.diagnostics.push(SchemaDiagnostic::new(
                SchemaDiagnosticCode::SlotUnavailable,
                role.as_str(),
                "prompt.slots",
            )),
            Some(MediaType::Video) | Some(MediaType::Audio) => {
                plan.diagnostics.push(SchemaDiagnostic::new(
                    SchemaDiagnosticCode::MediaTypeMismatch,
                    role.as_str(),
                    "prompt.slots",
                ));
            }
            None => {
                let index = plan.documents.len();
                plan.documents.push(attachment);
                plan.push_slot(
                    attachment,
                    role,
                    None,
                    index,
                    occurrences,
                    SlotPlacement::Plain,
                );
            }
        },
        ReferenceRole::FirstFrame
        | ReferenceRole::LastFrame
        | ReferenceRole::StyleReference
        | ReferenceRole::InpaintMask
        | ReferenceRole::ControlDepth
        | ReferenceRole::ControlPose
        | ReferenceRole::ReferenceVideo
        | ReferenceRole::VoiceReference
        | ReferenceRole::AudioReference
        | ReferenceRole::BackgroundAudio
        | ReferenceRole::LipSyncAudio
        | ReferenceRole::SystemContext => plan.diagnostics.push(SchemaDiagnostic::new(
            SchemaDiagnosticCode::SlotUnavailable,
            role.as_str(),
            "prompt.slots",
        )),
    }
}

fn take_planned(
    owned: &mut [Option<(ReferenceRole, MediaInput)>],
    indices: &[usize],
) -> Vec<MediaInput> {
    indices
        .iter()
        .filter_map(|index| owned.get_mut(*index).and_then(Option::take))
        .map(|(_, input)| input)
        .collect()
}

fn take_planned_one(
    owned: &mut [Option<(ReferenceRole, MediaInput)>],
    index: Option<usize>,
) -> Option<MediaInput> {
    let index = index?;
    owned
        .get_mut(index)
        .and_then(Option::take)
        .map(|(_, input)| input)
}

fn render_image_request(
    selection: MediaSelection,
    prompt: String,
    negative_prompt: Option<String>,
    plan: &AttachmentPlan,
    owned: &mut [Option<(ReferenceRole, MediaInput)>],
    values: &mut Map<String, Value>,
) -> ImageRequest {
    let mut request = ImageRequest::new(selection, prompt);
    request.images = take_planned(owned, &plan.images);
    request.mask = take_planned_one(owned, plan.mask);
    request.slots = plan
        .slots
        .iter()
        .map(|slot| {
            if slot.mask {
                InputSlot::Mask
            } else {
                InputSlot::Media {
                    role: slot.role,
                    media_type: slot.media_type.unwrap_or(MediaType::Image),
                    index: slot.index,
                }
            }
        })
        .collect();
    request.negative_prompt = negative_prompt;
    request.ratio = take_string(values, "aspect-ratio");
    request.size = take_string(values, "resolution");
    request.quality = take_string(values, "quality");
    request.output_format = take_string(values, "output-format");
    request.n = take_u32(values, "image-count");
    request.selection.other.extend(std::mem::take(values));
    request
}

fn render_video_request(
    selection: MediaSelection,
    prompt: String,
    negative_prompt: Option<String>,
    plan: &AttachmentPlan,
    owned: &mut [Option<(ReferenceRole, MediaInput)>],
    values: &mut Map<String, Value>,
) -> VideoRequest {
    let mut references = plan
        .slots
        .iter()
        .filter_map(|slot| {
            let position = slot.reference_position?;
            let media_type = slot.media_type?;
            let reference = match slot.role {
                ReferenceRole::FirstFrame => ReferenceSlot::FirstFrame,
                ReferenceRole::LastFrame => ReferenceSlot::LastFrame,
                ReferenceRole::ReferenceImage
                | ReferenceRole::ReferenceVideo
                | ReferenceRole::AudioReference => ReferenceSlot::Media {
                    media_type,
                    index: slot.index,
                },
                ReferenceRole::StyleReference
                | ReferenceRole::Attachment
                | ReferenceRole::VoiceReference
                | ReferenceRole::BackgroundAudio
                | ReferenceRole::LipSyncAudio
                | ReferenceRole::InpaintMask
                | ReferenceRole::ControlDepth
                | ReferenceRole::ControlPose
                | ReferenceRole::SystemContext => ReferenceSlot::Role {
                    role: slot.role,
                    media_type,
                    index: slot.index,
                },
            };
            Some((position, reference))
        })
        .collect::<Vec<_>>();
    references.sort_by_key(|(position, _)| *position);
    let mut request = VideoRequest::new(selection, prompt);
    request.mode = if !plan.images.is_empty() || !plan.videos.is_empty() || !plan.audios.is_empty()
    {
        let mut modes = Vec::new();
        if !plan.images.is_empty() {
            modes.push(ReferenceMode::new(
                MediaType::Image,
                plan.images.len() as u16,
            ));
        }
        if !plan.videos.is_empty() {
            modes.push(ReferenceMode::new(
                MediaType::Video,
                plan.videos.len() as u16,
            ));
        }
        if !plan.audios.is_empty() {
            modes.push(ReferenceMode::new(
                MediaType::Audio,
                plan.audios.len() as u16,
            ));
        }
        Some(VideoMode::References(modes))
    } else {
        None
    };
    request.reference_order = references
        .into_iter()
        .map(|(_, reference)| reference)
        .collect();
    request.images = take_planned(owned, &plan.images);
    request.videos = take_planned(owned, &plan.videos);
    request.audios = take_planned(owned, &plan.audios);
    request.first_frame = take_planned_one(owned, plan.first_frame);
    request.last_frame = take_planned_one(owned, plan.last_frame);
    request.negative_prompt = negative_prompt;
    request.duration = take_f64(values, "duration");
    request.frame_rate = take_f64(values, "fps");
    let ratio = take_string(values, "aspect-ratio");
    let has_frames = plan.first_frame.is_some() || plan.last_frame.is_some();
    request.ratio = if has_frames { None } else { ratio };
    request.resolution = take_string(values, "resolution");
    request.generate_audio = take_bool(values, "generate-audio");
    request.watermark = take_bool(values, "watermark");
    request.selection.other.extend(std::mem::take(values));
    request
}

fn render_audio_request(
    selection: MediaSelection,
    prompt: String,
    is_speech: bool,
    plan: &AttachmentPlan,
    owned: &mut [Option<(ReferenceRole, MediaInput)>],
    values: &mut Map<String, Value>,
) -> AudioRequest {
    let audios = take_planned(owned, &plan.audios)
        .into_iter()
        .map(|input| AudioReference { input, text: None })
        .collect();
    let images = take_planned(owned, &plan.images);
    let mode = take_string(values, "mode");
    let (text, prompt) = if is_speech {
        (Some(prompt), None)
    } else {
        (None, Some(prompt))
    };
    let mut request = AudioRequest {
        selection,
        text,
        prompt,
        audios,
        images,
        slots: plan
            .slots
            .iter()
            .filter(|slot| !slot.mask)
            .map(|slot| InputSlot::Media {
                role: slot.role,
                media_type: slot.media_type.unwrap_or(MediaType::Audio),
                index: slot.index,
            })
            .collect(),
        voice: take_string(values, "voice"),
        speed: take_f64(values, "speed"),
        volume: take_f64(values, "volume"),
        pitch: take_f64(values, "pitch"),
        emotion: take_string(values, "emotion"),
        language: take_string(values, "language"),
        normalize_text: take_bool(values, "normalize-text"),
        format: take_string(values, "format"),
        sample_rate: take_u32(values, "sample-rate"),
        bitrate_kbps: take_u32(values, "bitrate-kbps"),
    };
    if let Some(mode) = mode {
        request
            .selection
            .other
            .insert("mode".to_owned(), Value::String(mode));
    }
    request.selection.other.extend(std::mem::take(values));
    request
}

fn take_string(values: &mut Map<String, Value>, key: &str) -> Option<String> {
    match values.remove(key) {
        Some(Value::String(value)) => Some(value),
        Some(Value::Number(value)) => Some(value.to_string()),
        Some(Value::Bool(value)) => Some(value.to_string()),
        Some(Value::Null) | Some(Value::Array(_)) | Some(Value::Object(_)) | None => None,
    }
}

fn take_f64(values: &mut Map<String, Value>, key: &str) -> Option<f64> {
    match values.remove(key) {
        Some(Value::Number(value)) => value.as_f64(),
        Some(Value::String(value)) => value.trim().parse::<f64>().ok(),
        Some(Value::Bool(_))
        | Some(Value::Null)
        | Some(Value::Array(_))
        | Some(Value::Object(_))
        | None => None,
    }
}

fn take_bool(values: &mut Map<String, Value>, key: &str) -> Option<bool> {
    match values.remove(key) {
        Some(Value::Bool(value)) => Some(value),
        Some(Value::String(value)) => match value.trim() {
            "true" => Some(true),
            "false" => Some(false),
            _ => None,
        },
        Some(Value::Number(_))
        | Some(Value::Null)
        | Some(Value::Array(_))
        | Some(Value::Object(_))
        | None => None,
    }
}

fn take_u32(values: &mut Map<String, Value>, key: &str) -> Option<u32> {
    match values.remove(key) {
        Some(Value::Number(value)) => value.as_u64().and_then(|value| u32::try_from(value).ok()),
        Some(Value::String(value)) => value.trim().parse::<u32>().ok(),
        Some(Value::Bool(_))
        | Some(Value::Null)
        | Some(Value::Array(_))
        | Some(Value::Object(_))
        | None => None,
    }
}

#[derive(Clone, Debug, PartialEq)]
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

    pub fn negative_prompt(&self) -> Option<&str> {
        match self {
            Self::Image(request) => request.negative_prompt.as_deref(),
            Self::Video(request) => request.negative_prompt.as_deref(),
            Self::Audio(_) => None,
        }
    }
}

fn request_parameter_values(request: &MediaRequest) -> Map<String, Value> {
    let mut values = request.selection().other.clone();
    match request {
        MediaRequest::Image(image) => {
            if let Some(ratio) = &image.ratio {
                values.insert("aspect-ratio".to_owned(), Value::String(ratio.clone()));
            }
            if let Some(size) = &image.size {
                values.insert("resolution".to_owned(), Value::String(size.clone()));
            }
            if let Some(quality) = &image.quality {
                values.insert("quality".to_owned(), Value::String(quality.clone()));
            }
            if let Some(output_format) = &image.output_format {
                values.insert(
                    "output-format".to_owned(),
                    Value::String(output_format.clone()),
                );
            }
            if let Some(n) = image.n {
                values.insert("image-count".to_owned(), Value::from(n));
            }
        }
        MediaRequest::Video(video) => {
            if let Some(ratio) = &video.ratio {
                values.insert("aspect-ratio".to_owned(), Value::String(ratio.clone()));
            }
            if let Some(resolution) = &video.resolution {
                values.insert("resolution".to_owned(), Value::String(resolution.clone()));
            }
            if let Some(duration) = video.duration {
                values.insert("duration".to_owned(), json_number_from_f64(duration));
            }
            if let Some(frame_rate) = video.frame_rate {
                values.insert("fps".to_owned(), json_number_from_f64(frame_rate));
            }
            if let Some(generate_audio) = video.generate_audio {
                values.insert("generate-audio".to_owned(), Value::Bool(generate_audio));
            }
            if let Some(watermark) = video.watermark {
                values.insert("watermark".to_owned(), Value::Bool(watermark));
            }
        }
        MediaRequest::Audio(audio) => {
            if let Some(voice) = &audio.voice {
                values.insert("voice".to_owned(), Value::String(voice.clone()));
            }
            if let Some(speed) = audio.speed {
                values.insert("speed".to_owned(), json_number_from_f64(speed));
            }
            if let Some(volume) = audio.volume {
                values.insert("volume".to_owned(), json_number_from_f64(volume));
            }
            if let Some(pitch) = audio.pitch {
                values.insert("pitch".to_owned(), json_number_from_f64(pitch));
            }
            if let Some(emotion) = &audio.emotion {
                values.insert("emotion".to_owned(), Value::String(emotion.clone()));
            }
            if let Some(language) = &audio.language {
                values.insert("language".to_owned(), Value::String(language.clone()));
            }
            if let Some(normalize_text) = audio.normalize_text {
                values.insert("normalize-text".to_owned(), Value::Bool(normalize_text));
            }
            if let Some(format) = &audio.format {
                values.insert("format".to_owned(), Value::String(format.clone()));
            }
            if let Some(sample_rate) = audio.sample_rate {
                values.insert("sample-rate".to_owned(), Value::from(sample_rate));
            }
            if let Some(bitrate_kbps) = audio.bitrate_kbps {
                values.insert("bitrate-kbps".to_owned(), Value::from(bitrate_kbps));
            }
        }
    }
    values
}

fn request_slot_media_types(request: &MediaRequest) -> Vec<(ReferenceRole, Option<MediaType>)> {
    match request {
        MediaRequest::Image(image) => {
            if image.slots.is_empty() {
                let mut slots = image
                    .images
                    .iter()
                    .map(|input| (ReferenceRole::ReferenceImage, input.kind()))
                    .collect::<Vec<_>>();
                if let Some(mask) = &image.mask {
                    slots.push((ReferenceRole::InpaintMask, mask.kind()));
                }
                return slots;
            }
            image
                .slots
                .iter()
                .filter_map(|slot| match slot {
                    InputSlot::Media {
                        role,
                        media_type,
                        index,
                    } => {
                        let input = match media_type {
                            MediaType::Image => image.images.get(*index),
                            MediaType::Video | MediaType::Audio => return None,
                        }?;
                        Some((*role, input.kind()))
                    }
                    InputSlot::Mask => image
                        .mask
                        .as_ref()
                        .map(|input| (ReferenceRole::InpaintMask, input.kind())),
                })
                .collect()
        }
        MediaRequest::Video(video) => {
            if !video.reference_order.is_empty() {
                return video
                    .reference_order
                    .iter()
                    .filter_map(|slot| match slot {
                        ReferenceSlot::Media { media_type, index } => {
                            let input = match media_type {
                                MediaType::Image => video.images.get(*index),
                                MediaType::Video => video.videos.get(*index),
                                MediaType::Audio => video.audios.get(*index),
                            }?;
                            let role = match media_type {
                                MediaType::Image => ReferenceRole::ReferenceImage,
                                MediaType::Video => ReferenceRole::ReferenceVideo,
                                MediaType::Audio => ReferenceRole::AudioReference,
                            };
                            Some((role, input.kind()))
                        }
                        ReferenceSlot::Role {
                            role,
                            media_type,
                            index,
                        } => {
                            let input = match media_type {
                                MediaType::Image => video.images.get(*index),
                                MediaType::Video => video.videos.get(*index),
                                MediaType::Audio => video.audios.get(*index),
                            }?;
                            Some((*role, input.kind()))
                        }
                        ReferenceSlot::FirstFrame => video
                            .first_frame
                            .as_ref()
                            .map(|frame| (ReferenceRole::FirstFrame, frame.kind())),
                        ReferenceSlot::LastFrame => video
                            .last_frame
                            .as_ref()
                            .map(|frame| (ReferenceRole::LastFrame, frame.kind())),
                        ReferenceSlot::Text => None,
                    })
                    .collect();
            }
            let mut slots = Vec::new();
            for input in &video.images {
                slots.push((ReferenceRole::ReferenceImage, input.kind()));
            }
            for input in &video.videos {
                slots.push((ReferenceRole::ReferenceVideo, input.kind()));
            }
            for input in &video.audios {
                slots.push((ReferenceRole::AudioReference, input.kind()));
            }
            if let Some(frame) = &video.first_frame {
                slots.push((ReferenceRole::FirstFrame, frame.kind()));
            }
            if let Some(frame) = &video.last_frame {
                slots.push((ReferenceRole::LastFrame, frame.kind()));
            }
            slots
        }
        MediaRequest::Audio(audio) => {
            if audio.slots.is_empty() {
                let mut slots = audio
                    .audios
                    .iter()
                    .map(|reference| (ReferenceRole::AudioReference, reference.input.kind()))
                    .collect::<Vec<_>>();
                for input in &audio.images {
                    slots.push((ReferenceRole::Attachment, input.kind()));
                }
                return slots;
            }
            audio
                .slots
                .iter()
                .filter_map(|slot| match slot {
                    InputSlot::Media {
                        role,
                        media_type,
                        index,
                    } => {
                        let input = match media_type {
                            MediaType::Audio => {
                                audio.audios.get(*index).map(|reference| &reference.input)
                            }
                            MediaType::Image => audio.images.get(*index),
                            MediaType::Video => return None,
                        }?;
                        Some((*role, input.kind()))
                    }
                    InputSlot::Mask => None,
                })
                .collect()
        }
    }
}

fn validate_slot_references(request: &MediaRequest, diagnostics: &mut Vec<SchemaDiagnostic>) {
    match request {
        MediaRequest::Image(image) => {
            for slot in &image.slots {
                match slot {
                    InputSlot::Media {
                        role,
                        media_type,
                        index,
                    } if *media_type == MediaType::Image => {
                        if *index >= image.images.len() {
                            diagnostics.push(SchemaDiagnostic::new(
                                SchemaDiagnosticCode::SlotUnavailable,
                                role.as_str(),
                                "prompt.slots",
                            ));
                        }
                    }
                    InputSlot::Media { role, .. } => diagnostics.push(SchemaDiagnostic::new(
                        SchemaDiagnosticCode::SlotUnavailable,
                        role.as_str(),
                        "prompt.slots",
                    )),
                    InputSlot::Mask => {
                        if image.mask.is_none() {
                            diagnostics.push(SchemaDiagnostic::new(
                                SchemaDiagnosticCode::SlotUnavailable,
                                ReferenceRole::InpaintMask.as_str(),
                                "prompt.slots",
                            ));
                        }
                    }
                }
            }
        }
        MediaRequest::Video(video) => {
            for slot in &video.reference_order {
                match slot {
                    ReferenceSlot::Media { media_type, index } => {
                        let missing = match media_type {
                            MediaType::Image => *index >= video.images.len(),
                            MediaType::Video => *index >= video.videos.len(),
                            MediaType::Audio => *index >= video.audios.len(),
                        };
                        if missing {
                            diagnostics.push(SchemaDiagnostic::new(
                                SchemaDiagnosticCode::SlotUnavailable,
                                media_type.as_str(),
                                "prompt.slots",
                            ));
                        }
                    }
                    ReferenceSlot::Role {
                        role,
                        media_type,
                        index,
                    } => {
                        let missing = match media_type {
                            MediaType::Image => *index >= video.images.len(),
                            MediaType::Video => *index >= video.videos.len(),
                            MediaType::Audio => *index >= video.audios.len(),
                        };
                        if missing {
                            diagnostics.push(SchemaDiagnostic::new(
                                SchemaDiagnosticCode::SlotUnavailable,
                                role.as_str(),
                                "prompt.slots",
                            ));
                        }
                    }
                    ReferenceSlot::FirstFrame => {
                        if video.first_frame.is_none() {
                            diagnostics.push(SchemaDiagnostic::new(
                                SchemaDiagnosticCode::SlotUnavailable,
                                ReferenceRole::FirstFrame.as_str(),
                                "prompt.slots",
                            ));
                        }
                    }
                    ReferenceSlot::LastFrame => {
                        if video.last_frame.is_none() {
                            diagnostics.push(SchemaDiagnostic::new(
                                SchemaDiagnosticCode::SlotUnavailable,
                                ReferenceRole::LastFrame.as_str(),
                                "prompt.slots",
                            ));
                        }
                    }
                    ReferenceSlot::Text => {}
                }
            }
        }
        MediaRequest::Audio(audio) => {
            for slot in &audio.slots {
                match slot {
                    InputSlot::Media {
                        role,
                        media_type,
                        index,
                    } => {
                        let missing = match media_type {
                            MediaType::Audio => *index >= audio.audios.len(),
                            MediaType::Image => *index >= audio.images.len(),
                            MediaType::Video => true,
                        };
                        if missing {
                            diagnostics.push(SchemaDiagnostic::new(
                                SchemaDiagnosticCode::SlotUnavailable,
                                role.as_str(),
                                "prompt.slots",
                            ));
                        }
                    }
                    InputSlot::Mask => diagnostics.push(SchemaDiagnostic::new(
                        SchemaDiagnosticCode::SlotUnavailable,
                        ReferenceRole::InpaintMask.as_str(),
                        "prompt.slots",
                    )),
                }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum MediaSource {
    Url(Url),
    Bytes(Vec<u8>),
    Staged {
        path: String,
        hash: String,
        size: u64,
    },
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
    pub generate: Duration,
    pub readiness: Duration,
    pub task: Duration,
    pub download: Duration,
}

impl MediaTimeouts {
    pub fn new(submit: Duration, task: Duration, download: Duration) -> Self {
        Self {
            submit,
            generate: submit,
            readiness: Duration::ZERO,
            task,
            download,
        }
    }

    pub fn with_generate(mut self, generate: Duration) -> Self {
        self.generate = generate;
        self
    }

    pub fn with_readiness(mut self, readiness: Duration) -> Self {
        self.readiness = readiness;
        self
    }

    pub fn generate_budget(&self) -> Duration {
        self.generate.saturating_add(self.readiness)
    }
}

impl Default for MediaTimeouts {
    fn default() -> Self {
        Self {
            submit: Duration::from_secs(120),
            generate: Duration::from_secs(120),
            readiness: Duration::ZERO,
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
    pub requires_secret: bool,
    pub auth_scheme: Option<String>,
    pub requires_loopback_confirmation: bool,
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
            requires_secret: true,
            auth_scheme: None,
            requires_loopback_confirmation: false,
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

    fn parameter_schema(&self, _model_id: &str) -> Option<ModelParameterSchema> {
        None
    }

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

pub trait InlineAssetDelivery: Send + Sync {
    fn stage<'a>(
        &'a self,
        task_id: &'a TaskId,
        assets: &'a [GeneratedMedia],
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

    pub fn model_schema(&self, model: &str) -> Result<ModelParameterSchema, SchemaDiagnostic> {
        let Some(config) = self.config.model(model) else {
            return Err(SchemaDiagnostic::new(
                SchemaDiagnosticCode::SchemaUnavailable,
                model,
                "model_defaults.model",
            ));
        };
        Ok(text_model_schema(&self.config.id, config))
    }

    pub(crate) fn secret_value(&self) -> &str {
        self.secret.expose()
    }
}

pub struct MediaClient {
    pub(crate) registry: std::sync::Arc<ProviderRegistry>,
    pub(crate) checkpoints: std::sync::Arc<dyn TaskCheckpointSink>,
    pub(crate) inline_assets: Option<std::sync::Arc<dyn InlineAssetDelivery>>,
    pub(crate) http: reqwest::Client,
    pub(crate) allow_loopback_downloads: bool,
}

impl Clone for MediaClient {
    fn clone(&self) -> Self {
        Self {
            registry: self.registry.clone(),
            checkpoints: self.checkpoints.clone(),
            inline_assets: self.inline_assets.clone(),
            http: self.http.clone(),
            allow_loopback_downloads: self.allow_loopback_downloads,
        }
    }
}

impl MediaClient {
    pub fn new(
        registry: ProviderRegistry,
        checkpoints: std::sync::Arc<dyn TaskCheckpointSink>,
    ) -> Result<Self, ProviderError> {
        Self::from_registry(std::sync::Arc::new(registry), checkpoints)
    }

    pub fn from_registry(
        registry: std::sync::Arc<ProviderRegistry>,
        checkpoints: std::sync::Arc<dyn TaskCheckpointSink>,
    ) -> Result<Self, ProviderError> {
        Ok(Self {
            registry,
            checkpoints,
            inline_assets: None,
            http: crate::media::http_client()?,
            allow_loopback_downloads: false,
        })
    }

    #[doc(hidden)]
    pub fn with_loopback_downloads_for_tests(mut self) -> Self {
        self.allow_loopback_downloads = true;
        self
    }

    pub fn generate(
        &self,
        task_id: TaskId,
        request: MediaRequest,
        cancel: CancellationToken,
    ) -> BoxStream<'static, types::TaskEvent<Vec<GeneratedMedia>>> {
        crate::media::generate(self.clone(), task_id, request, cancel)
    }

    pub fn model_schema(
        &self,
        provider_id: &str,
        model: &str,
    ) -> Result<ModelParameterSchema, SchemaDiagnostic> {
        self.registry.model_schema(provider_id, model)
    }

    pub fn semantic_model_schema(
        &self,
        provider_id: &str,
        model: &str,
    ) -> Result<ModelParameterSchema, SchemaDiagnostic> {
        self.registry.semantic_model_schema(provider_id, model)
    }

    pub fn with_inline_asset_delivery(
        mut self,
        delivery: std::sync::Arc<dyn InlineAssetDelivery>,
    ) -> Self {
        self.inline_assets = Some(delivery);
        self
    }

    pub fn render_generation(
        &self,
        selection: MediaSelection,
        neutral: NeutralRequest,
    ) -> Result<RenderedGeneration, RenderFailure> {
        let schema = self
            .semantic_model_schema(&selection.provider_id, &selection.model)
            .map_err(|diagnostic| RenderFailure::new(vec![diagnostic]))?;
        render_generation(&schema, selection, neutral)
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

    pub fn model_schema(
        &self,
        provider_id: &str,
        model: &str,
    ) -> Result<ModelParameterSchema, SchemaDiagnostic> {
        self.semantic_model_schema(provider_id, model)
    }

    pub fn semantic_model_schema(
        &self,
        provider_id: &str,
        model: &str,
    ) -> Result<ModelParameterSchema, SchemaDiagnostic> {
        let Some(provider) = self.providers.get(provider_id) else {
            return Err(SchemaDiagnostic::new(
                SchemaDiagnosticCode::SchemaUnavailable,
                model,
                "model_defaults.provider",
            ));
        };
        let descriptor = provider.adapter.descriptor();
        if !descriptor.models.iter().any(|entry| entry.id == model) {
            return Err(SchemaDiagnostic::new(
                SchemaDiagnosticCode::SchemaUnavailable,
                model,
                "model_defaults.model",
            ));
        }
        provider.adapter.parameter_schema(model).ok_or_else(|| {
            SchemaDiagnostic::new(
                SchemaDiagnosticCode::SchemaUnavailable,
                model,
                "model_defaults.model",
            )
        })
    }

    pub fn render_generation(
        &self,
        selection: MediaSelection,
        neutral: NeutralRequest,
    ) -> Result<RenderedGeneration, RenderFailure> {
        let schema = self
            .semantic_model_schema(&selection.provider_id, &selection.model)
            .map_err(|diagnostic| RenderFailure::new(vec![diagnostic]))?;
        render_generation(&schema, selection, neutral)
    }

    pub(crate) fn get(&self, id: &str) -> Option<&RegisteredProvider> {
        self.providers.get(id)
    }
}

pub fn text_model_schema(provider_id: &str, model: &ModelConfig) -> ModelParameterSchema {
    let supports_vision = model
        .extra
        .get("vision")
        .or_else(|| model.extra.get("supportsVision"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let mut schema = ModelParameterSchema::text(provider_id, &model.id, "text");
    schema.supports_vision = supports_vision;
    schema.requires_prompt = true;
    schema.supports_negative_prompt = false;
    schema = schema.with_parameter(
        ParameterSpec::new("doc-glossary", ParameterValueType::Boolean)
            .with_default(Value::Bool(false)),
    );
    if supports_vision {
        schema = schema
            .with_parameter(
                ParameterSpec::new("vision", ParameterValueType::Boolean)
                    .with_default(Value::Bool(false)),
            )
            .with_input_role(InputRoleSpec::new(ReferenceRole::ReferenceImage, 32))
            .with_input_role(InputRoleSpec::new(ReferenceRole::Attachment, 32));
    } else {
        schema = schema.with_parameter(
            ParameterSpec::new(
                "vision",
                ParameterValueType::Enumeration {
                    values: vec![Value::Bool(false)],
                },
            )
            .with_default(Value::Bool(false)),
        );
        schema = schema.with_input_role(InputRoleSpec::new(ReferenceRole::Attachment, 32));
    }
    schema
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

/// Like [`model_reasoning`], but also recognizes official API hosts behind custom provider ids.
pub fn model_reasoning_for_config(
    config: &ProviderConfig,
    model: &ModelConfig,
    protocol: Protocol,
) -> ModelReasoning {
    crate::text_config::model_reasoning_for_config(config, model, protocol)
}

pub use crate::text_config::{ModelCompat, model_compat};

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

    #[test]
    fn header_validation_accepts_session_id_placeholders() {
        let config = ProviderConfig::new(
            "test",
            Url::parse("https://example.com/v1").unwrap(),
            Protocol::OpenAiCompletions,
        )
        .with_headers(vec![("x-session".to_owned(), "{{session_id}}".to_owned())]);
        assert!(config.validate().is_ok());
    }

    #[test]
    fn sanitized_provider_messages_become_external_messages() {
        let app: AppError = ProviderError::bad_response("invalid model: gpt-5").into();
        assert_eq!(
            app.external_message().map(|message| message.as_str()),
            Some("invalid model: gpt-5")
        );
        let app: AppError = ProviderError::bad_response("   ").into();
        assert!(app.external_message().is_none());
        let app: AppError = ProviderError::Server { status: 503 }.into();
        assert!(app.external_message().is_none());
    }

    #[test]
    fn default_inherited_reasoning_includes_off() {
        assert_eq!(
            ThinkingLevel::DEFAULT_INHERITED,
            [
                ThinkingLevel::Off,
                ThinkingLevel::Low,
                ThinkingLevel::Medium,
                ThinkingLevel::High
            ]
        );
    }

    #[test]
    fn integer_normalization_accepts_integral_floats_and_enforces_bounds() {
        let value_type = ParameterValueType::Integer {
            minimum: Some(1),
            maximum: Some(30),
        };
        assert_eq!(
            value_type.normalize(&Value::from(8.0_f64)),
            Some(Value::from(8))
        );
        assert_eq!(value_type.normalize(&Value::from(8)), Some(Value::from(8)));
        assert_eq!(value_type.normalize(&Value::from(8.5_f64)), None);
        assert_eq!(value_type.normalize(&Value::from(0.0_f64)), None);
        assert_eq!(value_type.normalize(&Value::from(31.0_f64)), None);
        assert_eq!(value_type.normalize(&Value::from("8.0")), None);

        let unbounded = ParameterValueType::Integer {
            minimum: None,
            maximum: None,
        };
        assert_eq!(
            unbounded.normalize(&Value::from(-8.0_f64)),
            Some(Value::from(-8))
        );
        assert_eq!(unbounded.normalize(&Value::from(-8)), Some(Value::from(-8)));
        assert_eq!(
            unbounded.normalize(&Value::from(-0.0_f64)),
            Some(Value::from(0))
        );
        assert_eq!(unbounded.normalize(&Value::from(-8.5_f64)), None);
        assert_eq!(
            unbounded.normalize(&Value::from(i64::MIN)),
            Some(Value::from(i64::MIN))
        );
        assert_eq!(
            unbounded.normalize(&Value::from(i64::MIN as f64)),
            Some(Value::from(i64::MIN))
        );
        assert_eq!(
            unbounded.normalize(&Value::from(i64::MAX as f64)),
            None
        );
    }

    #[test]
    fn json_number_from_f64_serializes_whole_numbers_as_integers() {
        assert_eq!(json_number_from_f64(8.0), Value::from(8));
        assert_eq!(json_number_from_f64(-8.0), Value::from(-8));
        assert_eq!(json_number_from_f64(-0.0), Value::from(0));
        assert_eq!(json_number_from_f64(8.5), Value::from(8.5_f64));
        assert_eq!(json_number_from_f64(-8.5), Value::from(-8.5_f64));
        assert_eq!(json_number_from_f64(f64::NAN), Value::Null);
        assert_eq!(json_number_from_f64(f64::INFINITY), Value::Null);
        assert_eq!(json_number_from_f64(f64::NEG_INFINITY), Value::Null);
        assert_eq!(json_number_from_f64(i64::MIN as f64), Value::from(i64::MIN));
        assert_eq!(
            json_number_from_f64(i64::MAX as f64),
            Value::from(i64::MAX as f64)
        );
    }

    #[test]
    fn request_parameters_emit_whole_numbers_as_integers() {
        let selection = MediaSelection::new("google", "gemini-omni-1.2-flash");
        let mut video = VideoRequest::new(selection.clone(), "waves at sunset");
        video.duration = Some(8.0);
        video.frame_rate = Some(24.0);
        let parameters = request_parameter_values(&MediaRequest::Video(video));
        assert_eq!(parameters.get("duration"), Some(&Value::from(8)));
        assert_eq!(parameters.get("fps"), Some(&Value::from(24)));

        let mut audio =
            AudioRequest::new(selection, Some("hello".to_owned()), None).expect("audio request");
        audio.speed = Some(1.0);
        audio.volume = Some(2.0);
        audio.pitch = Some(-3.0);
        let parameters = request_parameter_values(&MediaRequest::Audio(audio));
        assert_eq!(parameters.get("speed"), Some(&Value::from(1)));
        assert_eq!(parameters.get("volume"), Some(&Value::from(2)));
        assert_eq!(parameters.get("pitch"), Some(&Value::from(-3)));
    }

    #[test]
    fn video_integer_duration_round_trips_through_render_and_validation() {
        let schema = ModelParameterSchema::new(
            "google",
            "gemini-omni-1.2-flash",
            "gemini",
            MediaType::Video,
        )
        .with_parameter(ParameterSpec::new(
            "duration",
            ParameterValueType::Integer {
                minimum: Some(1),
                maximum: Some(30),
            },
        ));
        let rendered = render_generation(
            &schema,
            MediaSelection::new("google", "gemini-omni-1.2-flash"),
            NeutralRequest::new()
                .with_part(PromptPart::text("waves at sunset"))
                .with_override("duration", Value::from(8.0_f64)),
        )
        .expect("rendered generation");
        let MediaRequest::Video(video) = &rendered.request else {
            panic!("expected a video request");
        };
        assert_eq!(video.duration, Some(8.0));
        assert!(schema.validate_generation_request(&rendered.request).is_empty());
    }
}
