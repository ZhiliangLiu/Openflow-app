use std::fmt;
use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

use futures::future::BoxFuture;
use futures::stream::BoxStream;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
pub use types::AppError;
use types::{CancellationToken, ErrorCode, RunId, SessionId};

pub const MAX_ATTACHMENTS: usize = 20;
pub const MAX_SYSTEM_PROMPT_LENGTH: usize = 50000;
pub const MAX_PLAN_LENGTH: usize = 64000;
pub const DEFAULT_MAX_GOAL_ROUNDS: u32 = 256;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct WorkspaceId(String);

impl WorkspaceId {
    pub fn new() -> Self {
        Self(uuid::Uuid::new_v4().to_string())
    }

    pub fn parse(text: &str) -> Result<Self, AgentError> {
        let valid = !text.is_empty() && text.len() <= 4096 && !text.chars().any(char::is_control);
        if valid {
            Ok(Self(text.to_owned()))
        } else {
            Err(AgentError::InvalidCommand("workspace_id".to_owned()))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Default for WorkspaceId {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for WorkspaceId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SessionFile(String);

impl SessionFile {
    pub fn new() -> Self {
        Self(format!("session-{}.jsonl", uuid::Uuid::new_v4()))
    }

    pub fn parse(text: &str) -> Result<Self, AgentError> {
        let Some(stem) = text.strip_suffix(".jsonl") else {
            return Err(AgentError::InvalidCommand("session_file".to_owned()));
        };
        let valid = !stem.is_empty()
            && text.len() <= 255
            && stem
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'));
        if valid {
            Ok(Self(text.to_owned()))
        } else {
            Err(AgentError::InvalidCommand("session_file".to_owned()))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Default for SessionFile {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for SessionFile {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl FromStr for SessionFile {
    type Err = AgentError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::parse(text)
    }
}

impl Serialize for SessionFile {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for SessionFile {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        Self::parse(&value).map_err(serde::de::Error::custom)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionRevision(String);

impl SessionRevision {
    pub fn from_host(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AutomationRevision(String);

impl AutomationRevision {
    pub fn from_host(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionHandle {
    workspace: WorkspaceId,
    file: SessionFile,
    session_id: SessionId,
}

impl SessionHandle {
    pub(crate) fn new(workspace: WorkspaceId, file: SessionFile, session_id: SessionId) -> Self {
        Self {
            workspace,
            file,
            session_id,
        }
    }

    pub fn workspace(&self) -> &WorkspaceId {
        &self.workspace
    }

    pub fn file(&self) -> &SessionFile {
        &self.file
    }

    pub fn session_id(&self) -> &SessionId {
        &self.session_id
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionSummary {
    pub file: SessionFile,
    pub session_id: SessionId,
    pub name: Option<String>,
    pub modified_ms: i64,
    pub message_count: usize,
    pub readonly: bool,
    pub parent_file: Option<SessionFile>,
    pub running: bool,
    pub run_id: Option<RunId>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredSession {
    pub bytes: Vec<u8>,
    pub revision: SessionRevision,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageInput {
    pub id: String,
    pub bytes: Vec<u8>,
    pub mime_type: String,
    pub max_send_bytes: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageReference {
    pub id: String,
    pub path: String,
    pub source_path: String,
    pub mime_type: String,
    pub bytes: u64,
    pub note: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkillEntry {
    pub name: String,
    pub description: String,
    pub location: String,
    pub disable_model_invocation: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct PromptResources {
    pub instructions: String,
    pub global_instructions: String,
    pub memory: Option<String>,
    pub skills: Vec<SkillEntry>,
    pub system_prompt: Option<String>,
    pub platform: String,
    pub time_zone: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TeamMember {
    pub file: String,
    pub name: String,
    pub task: String,
    pub provider_id: Option<String>,
    pub model_id: Option<String>,
    pub thinking_level: Option<providers::ThinkingLevel>,
    pub knowledge: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TeamDefinition {
    pub id: String,
    pub name: String,
    pub members: Vec<TeamMember>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostEnvironment {
    pub platform: String,
    pub time_zone: String,
    pub system_prompt: Option<String>,
}

impl Default for HostEnvironment {
    fn default() -> Self {
        Self {
            platform: "unknown".to_owned(),
            time_zone: "UTC".to_owned(),
            system_prompt: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Attachment {
    pub name: String,
    pub path: String,
    pub mime_type: String,
}

impl Attachment {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn mime_type(&self) -> &str {
        &self.mime_type
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum MentionSource {
    Canvas {
        canvas_id: String,
        canvas_name: String,
        node_id: String,
        node_name: String,
        output_id: Option<String>,
        output_name: Option<String>,
    },
    Asset {
        path: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentMention {
    pub id: String,
    pub label: String,
    pub source: MentionSource,
    pub data_type: String,
    pub value: Value,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutomationSource {
    pub task_id: String,
    pub run_id: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserMessage {
    pub content: String,
    pub attachments: Vec<Attachment>,
    pub mentions: Vec<AgentMention>,
    pub automation: Option<AutomationSource>,
}

impl UserMessage {
    pub fn new(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            attachments: Vec::new(),
            mentions: Vec::new(),
            automation: None,
        }
    }

    pub fn with_attachments(mut self, attachments: Vec<Attachment>) -> Self {
        self.attachments = attachments;
        self
    }

    pub fn with_mentions(mut self, mentions: Vec<AgentMention>) -> Self {
        self.mentions = mentions;
        self
    }

    pub fn with_automation(mut self, automation: AutomationSource) -> Self {
        self.automation = Some(automation);
        self
    }

    pub fn validate(&self) -> Result<(), AgentError> {
        if self.content.trim().is_empty()
            && self.attachments.is_empty()
            && self.mentions.is_empty()
            && self.automation.is_none()
        {
            return Err(AgentError::InvalidCommand("empty_message".to_owned()));
        }
        if self.attachments.len() > MAX_ATTACHMENTS {
            return Err(AgentError::InvalidCommand("attachment_limit".to_owned()));
        }
        for attachment in &self.attachments {
            let valid = !attachment.name().is_empty()
                && !attachment.path().is_empty()
                && attachment.path().len() <= 4096
                && !attachment.mime_type().is_empty();
            if !valid {
                return Err(AgentError::InvalidCommand("attachment".to_owned()));
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeliveryMode {
    Steer,
    FollowUp,
}

impl DeliveryMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Steer => "steer",
            Self::FollowUp => "followUp",
        }
    }
}

impl Serialize for DeliveryMode {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for DeliveryMode {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        match value.as_str() {
            "steer" => Ok(Self::Steer),
            "followUp" => Ok(Self::FollowUp),
            _ => Err(serde::de::Error::custom("delivery mode")),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelSelection {
    pub provider_id: String,
    pub protocol: providers::Protocol,
    pub model_id: String,
    pub thinking_level: providers::ThinkingLevel,
    pub connection_revision: String,
    pub context_window: u64,
    pub max_output_tokens: u64,
}

impl ModelSelection {
    pub fn new(
        provider_id: impl Into<String>,
        protocol: providers::Protocol,
        model_id: impl Into<String>,
        context_window: u64,
        max_output_tokens: u64,
    ) -> Self {
        Self {
            provider_id: provider_id.into(),
            protocol,
            model_id: model_id.into(),
            thinking_level: providers::ThinkingLevel::Off,
            connection_revision: String::new(),
            context_window,
            max_output_tokens,
        }
    }

    pub fn with_thinking(mut self, thinking_level: providers::ThinkingLevel) -> Self {
        self.thinking_level = thinking_level;
        self
    }

    pub fn with_connection_revision(mut self, revision: impl Into<String>) -> Self {
        self.connection_revision = revision.into();
        self
    }

    pub fn validate(&self) -> Result<(), AgentError> {
        let valid = !self.provider_id.is_empty()
            && !self.model_id.is_empty()
            && self.context_window > 0
            && self.max_output_tokens > 0
            && !self.connection_revision.is_empty();
        if valid {
            Ok(())
        } else {
            Err(AgentError::ModelUnavailable)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunOptions {
    pub delivery: Option<DeliveryMode>,
    pub selection: Option<ModelSelection>,
}

impl RunOptions {
    pub fn new(selection: ModelSelection) -> Self {
        Self {
            delivery: None,
            selection: Some(selection),
        }
    }

    pub fn queued(delivery: DeliveryMode) -> Self {
        Self {
            delivery: Some(delivery),
            selection: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueuedMessage {
    pub id: String,
    pub content: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct AgentQueue {
    pub run_id: Option<RunId>,
    pub revision: u64,
    pub steering: Vec<QueuedMessage>,
    pub follow_up: Vec<QueuedMessage>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QueueCommand {
    Edit {
        run_id: RunId,
        message_id: String,
        revision: u64,
        content: String,
    },
    Take {
        run_id: RunId,
        message_id: String,
        revision: u64,
    },
    Steer {
        run_id: RunId,
        message_id: String,
        revision: u64,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueueOutcome {
    pub queue: AgentQueue,
    pub message: Option<QueuedMessage>,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct PlanState {
    pub active: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GoalStatus {
    Active,
    Paused,
    Completed,
    Blocked,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoalState {
    pub id: String,
    pub revision: u64,
    pub objective: String,
    pub status: GoalStatus,
    pub rounds: u32,
    pub max_rounds: u32,
    pub reason: Option<String>,
    pub running: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GoalCommand {
    Create {
        objective: String,
    },
    Edit {
        id: String,
        revision: u64,
        objective: String,
    },
    Pause {
        id: String,
        revision: u64,
    },
    Resume {
        id: String,
        revision: u64,
    },
    Clear {
        id: String,
        revision: u64,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AgentCommand {
    Rename {
        name: String,
        expected: Option<SessionRevision>,
    },
    Branch {
        entry_id: Option<String>,
        reply_to: Option<String>,
    },
    Resend {
        message_id: String,
        options: RunOptions,
    },
    DeleteMessages {
        entry_ids: Vec<String>,
        reply_to: Option<String>,
    },
    Compact {
        instructions: Option<String>,
        options: RunOptions,
    },
    Plan {
        enabled: bool,
    },
    Goal(GoalCommand),
    StartGoal {
        id: String,
        revision: u64,
        options: RunOptions,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExecutionMode {
    Parallel,
    Sequential,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolAccess {
    ReadOnly,
    Mutating,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    pub prompt_snippet: Option<String>,
    pub prompt_guidelines: Vec<String>,
    pub parameters: Value,
    pub execution_mode: ExecutionMode,
    pub access: ToolAccess,
    pub timeout: Option<Duration>,
}

impl ToolDefinition {
    pub fn new(name: impl Into<String>, description: impl Into<String>, parameters: Value) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            prompt_snippet: None,
            prompt_guidelines: Vec::new(),
            parameters,
            execution_mode: ExecutionMode::Parallel,
            access: ToolAccess::Mutating,
            timeout: None,
        }
    }

    pub fn with_prompt_snippet(mut self, snippet: impl Into<String>) -> Self {
        self.prompt_snippet = Some(snippet.into());
        self
    }

    pub fn with_guideline(mut self, guideline: impl Into<String>) -> Self {
        self.prompt_guidelines.push(guideline.into());
        self
    }

    pub fn with_execution_mode(mut self, execution_mode: ExecutionMode) -> Self {
        self.execution_mode = execution_mode;
        self
    }

    pub fn with_access(mut self, access: ToolAccess) -> Self {
        self.access = access;
        self
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ToolInvocation {
    pub call_id: String,
    pub name: String,
    pub arguments: Value,
}

#[derive(Clone)]
pub struct ToolContext {
    pub run_id: RunId,
    pub session: SessionHandle,
    pub cancel: CancellationToken,
    pub questions: Arc<dyn QuestionSink>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolContent {
    Text(String),
    Image { mime_type: String, bytes: Vec<u8> },
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct ToolOutput {
    pub content: Vec<ToolContent>,
    pub failed: bool,
}

impl ToolOutput {
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            content: vec![ToolContent::Text(text.into())],
            failed: false,
        }
    }

    pub fn failure(text: impl Into<String>) -> Self {
        Self {
            content: vec![ToolContent::Text(text.into())],
            failed: true,
        }
    }

    pub fn text_content(&self) -> String {
        self.content
            .iter()
            .map(|content| match content {
                ToolContent::Text(text) => text.clone(),
                ToolContent::Image { .. } => "[image]".to_owned(),
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ToolError {
    #[error("tool failed: {0}")]
    Failed(String),
    #[error("tool arguments are invalid: {0}")]
    InvalidArguments(String),
    #[error("tool was denied: {0}")]
    Denied(String),
    #[error("tool was cancelled")]
    Cancelled,
    #[error("tool result is unknown: {0}")]
    ResultUnknown(String),
}

impl From<AgentError> for ToolError {
    fn from(error: AgentError) -> Self {
        match error {
            AgentError::Cancelled => Self::Cancelled,
            AgentError::ToolResultUnknown(message) => Self::ResultUnknown(message),
            other => Self::Failed(other.code().to_owned()),
        }
    }
}

pub trait Tool: Send + Sync {
    fn definition(&self) -> ToolDefinition;
    fn execute(
        &self,
        call: ToolInvocation,
        context: ToolContext,
    ) -> BoxFuture<'_, Result<ToolOutput, ToolError>>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuestionField {
    pub field: String,
    pub title: String,
    pub field_type: String,
    pub options: Vec<String>,
    pub required: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuestionRequest {
    pub id: String,
    pub run_id: RunId,
    pub session: SessionHandle,
    pub tool_call_id: Option<String>,
    pub title: String,
    pub question: String,
    pub fields: Vec<QuestionField>,
    pub timeout: Option<Duration>,
}

impl QuestionRequest {
    pub fn new(
        run_id: RunId,
        session: SessionHandle,
        title: impl Into<String>,
        question: impl Into<String>,
    ) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            run_id,
            session,
            tool_call_id: None,
            title: title.into(),
            question: question.into(),
            fields: Vec::new(),
            timeout: None,
        }
    }

    pub fn with_tool_call(mut self, tool_call_id: impl Into<String>) -> Self {
        self.tool_call_id = Some(tool_call_id.into());
        self
    }

    pub fn with_fields(mut self, fields: Vec<QuestionField>) -> Self {
        self.fields = fields;
        self
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct QuestionAnswer {
    pub values: serde_json::Map<String, Value>,
}

pub trait QuestionSink: Send + Sync {
    fn ask(
        &self,
        request: QuestionRequest,
        cancel: CancellationToken,
    ) -> BoxFuture<'_, Result<QuestionAnswer, AgentError>>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolStatus {
    Running,
    Success,
    Error,
    Interrupted,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ToolCallView {
    pub id: String,
    pub name: String,
    pub arguments: Value,
    pub status: ToolStatus,
    pub result: Option<String>,
    pub question: Option<QuestionRequest>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionMessageRole {
    User,
    Assistant,
}

#[derive(Clone, Debug, PartialEq)]
#[expect(
    clippy::large_enum_variant,
    reason = "part payloads are consumed directly by the UI projection"
)]
pub enum MessagePart {
    Text {
        id: String,
        content: String,
        collapsed: bool,
    },
    Thinking {
        id: String,
        content: String,
        collapsed: bool,
    },
    Tool {
        id: String,
        call: ToolCallView,
    },
}

#[derive(Clone, Debug)]
pub struct SessionMessage {
    pub id: String,
    pub entry_id: String,
    pub role: SessionMessageRole,
    pub content: String,
    pub parts: Vec<MessagePart>,
    pub reply_to: Option<String>,
    pub error: Option<AppError>,
    pub streaming: bool,
    pub attachments: Vec<Attachment>,
    pub mentions: Vec<AgentMention>,
    pub automation: Option<AutomationSource>,
    pub queue_id: Option<String>,
    pub delivery: Option<DeliveryMode>,
    pub report: Option<ReportView>,
    pub peer_message: Option<PeerMessageView>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserMessageView {
    pub id: String,
    pub queue_id: Option<String>,
    pub content: String,
    pub attachments: Vec<Attachment>,
    pub mentions: Vec<AgentMention>,
    pub delivery: Option<DeliveryMode>,
    pub automation: Option<AutomationSource>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubAgentStatus {
    Running,
    Completed,
    Error,
    Limited,
    Cancelled,
    InputRequired,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubAgentView {
    pub file: SessionFile,
    pub run_id: Option<RunId>,
    pub parent_file: SessionFile,
    pub name: String,
    pub task: String,
    pub status: SubAgentStatus,
    pub result: Option<String>,
    pub provider_id: Option<String>,
    pub model_id: Option<String>,
    pub thinking_level: Option<providers::ThinkingLevel>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReportView {
    pub id: String,
    pub parent_file: SessionFile,
    pub file: SessionFile,
    pub name: String,
    pub content: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeerMessageView {
    pub id: String,
    pub from_file: SessionFile,
    pub from_name: String,
    pub to_file: SessionFile,
    pub to_name: String,
    pub content: String,
    pub starts_turn: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct AgentStats {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub total: u64,
    pub tokens_per_second: Option<u64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ContextUsage {
    pub tokens: u64,
    pub context_window: u64,
    pub percent: f64,
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum AgentEvent {
    Plan(PlanState),
    Goal(Option<GoalState>),
    GoalRound {
        reply_to: String,
    },
    Text {
        block_id: String,
        delta: Option<String>,
        content: Option<String>,
        done: bool,
    },
    Thinking {
        block_id: String,
        delta: Option<String>,
        content: Option<String>,
        done: bool,
    },
    Retry {
        block_prefix: String,
        reply_to: Option<String>,
    },
    Compaction {
        active: bool,
    },
    Tool {
        block_id: String,
        call: ToolCallView,
    },
    Question(QuestionRequest),
    Error {
        error: AppError,
    },
    Session {
        file: SessionFile,
        run_id: RunId,
    },
    UserMessage(UserMessageView),
    SubAgent(SubAgentView),
    SubAgentEvent {
        file: SessionFile,
        run_id: RunId,
        event: Box<AgentEvent>,
    },
    Report(ReportView),
    PeerMessage(PeerMessageView),
    Accepted {
        run_id: RunId,
        message: QueuedMessage,
        mode: DeliveryMode,
    },
    Queue(AgentQueue),
    Stats {
        stats: AgentStats,
        context: Option<ContextUsage>,
    },
    Done {
        run_id: RunId,
        outcome: RunOutcome,
    },
}

#[derive(Clone, Debug)]
#[expect(
    clippy::large_enum_variant,
    reason = "delivery wraps the full public agent event"
)]
#[non_exhaustive]
pub enum SessionDelivery {
    Event { sequence: u64, event: AgentEvent },
    ResyncRequired,
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum RunOutcome {
    Completed,
    Failed(AgentError),
    Cancelled,
    Interrupted,
    Limited(AgentError),
    ResultUnknown(AgentError),
}

pub type RunCompletion = BoxFuture<'static, RunOutcome>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunSource {
    User,
    SubAgent { parent_run_id: RunId },
    Automation { task_id: String, run_id: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InternalRun {
    pub run_id: RunId,
    pub workspace: WorkspaceId,
    pub session: SessionHandle,
    pub source: RunSource,
}

pub trait RunAdmission: Send + Sync {
    fn bind(
        &self,
        run: InternalRun,
        completion: RunCompletion,
        cancel: CancellationToken,
    ) -> BoxFuture<'_, Result<(), AgentError>>;
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct SessionSnapshot {
    pub sequence: u64,
    pub file: SessionFile,
    pub session_id: SessionId,
    pub name: Option<String>,
    pub messages: Vec<SessionMessage>,
    pub plan: PlanState,
    pub goal: Option<GoalState>,
    pub sub_agents: Vec<SubAgentView>,
    pub provider_id: Option<String>,
    pub model_id: Option<String>,
    pub thinking_level: Option<providers::ThinkingLevel>,
    pub parent_file: Option<SessionFile>,
    pub running: bool,
    pub scheduled: bool,
    pub run_id: Option<RunId>,
    pub queue: AgentQueue,
    pub stats: AgentStats,
    pub context_usage: Option<ContextUsage>,
    pub readonly: bool,
    pub terminal: Option<RunOutcome>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum AutomationSchedule {
    Once {
        at: i64,
    },
    Interval {
        #[serde(rename = "everySeconds")]
        every_seconds: u64,
    },
    Daily {
        time: String,
        #[serde(rename = "timeZone")]
        time_zone: String,
    },
    Weekly {
        time: String,
        #[serde(rename = "timeZone")]
        time_zone: String,
        weekdays: Vec<u8>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AutomationRunStatus {
    Running,
    Completed,
    Failed,
    Interrupted,
    Cancelled,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutomationRun {
    pub id: String,
    pub started_at: i64,
    pub finished_at: Option<i64>,
    pub session_file: Option<SessionFile>,
    pub status: AutomationRunStatus,
    pub error: Option<String>,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, Value>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutomationInput {
    pub name: String,
    pub prompt: String,
    pub schedule: AutomationSchedule,
    pub session_file: Option<SessionFile>,
    pub provider_id: String,
    pub model_id: String,
    pub thinking_level: Option<providers::ThinkingLevel>,
    #[serde(default)]
    pub protocol: Option<providers::Protocol>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Automation {
    pub id: String,
    pub revision: u64,
    #[serde(flatten)]
    pub input: AutomationInput,
    pub enabled: bool,
    pub created_at: i64,
    pub next_run_at: Option<i64>,
    pub cancelled_at: Option<i64>,
    pub runs: Vec<AutomationRun>,
    #[serde(skip)]
    pub queued: bool,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, Value>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AutomationCommand {
    Save {
        id: Option<String>,
        revision: Option<u64>,
        input: AutomationInput,
    },
    Run {
        id: String,
        revision: u64,
        retry_run_id: Option<String>,
    },
    Pause {
        id: String,
        revision: u64,
    },
    Resume {
        id: String,
        revision: u64,
    },
    Cancel {
        id: String,
        revision: u64,
    },
    Delete {
        id: String,
        revision: u64,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AutomationSnapshot {
    pub bytes: Option<Vec<u8>>,
    pub revision: AutomationRevision,
}

pub trait AutomationStore: Send + Sync {
    fn claim_scheduler(&self) -> BoxFuture<'_, Result<Box<dyn AutomationLease>, AgentError>>;
    fn load(&self) -> BoxFuture<'_, Result<AutomationSnapshot, AgentError>>;
    fn workspace_for_directory(
        &self,
        directory: &str,
    ) -> BoxFuture<'_, Result<Option<WorkspaceId>, AgentError>>;
}

pub trait AutomationLease: Send + Sync {
    fn replace<'lease>(
        &'lease self,
        expected: &'lease AutomationRevision,
        bytes: &'lease [u8],
    ) -> BoxFuture<'lease, Result<AutomationRevision, AgentError>>;
}

pub trait Clock: Send + Sync {
    fn wall_time_ms(&self) -> i64;
    fn sleep(&self, duration: Duration, cancel: CancellationToken) -> BoxFuture<'_, ()>;
}

pub trait ModelStream: Send + Sync {
    fn stream(
        &self,
        selection: ModelSelection,
        request: providers::TextRequest,
        cancel: CancellationToken,
    ) -> BoxFuture<'_, Result<ModelEvents, providers::ProviderError>>;
}

pub type ModelEvents = BoxStream<'static, Result<providers::TextEvent, providers::ProviderError>>;

pub trait SessionStore: Send + Sync {
    fn list(&self, workspace: WorkspaceId) -> BoxFuture<'_, Result<Vec<SessionFile>, AgentError>>;
    fn load(
        &self,
        workspace: WorkspaceId,
        file: SessionFile,
    ) -> BoxFuture<'_, Result<StoredSession, AgentError>>;
    fn create(
        &self,
        workspace: WorkspaceId,
        file: SessionFile,
        bytes: Vec<u8>,
    ) -> BoxFuture<'_, Result<SessionRevision, AgentError>>;
    fn replace(
        &self,
        workspace: WorkspaceId,
        file: SessionFile,
        expected: SessionRevision,
        bytes: Vec<u8>,
    ) -> BoxFuture<'_, Result<SessionRevision, AgentError>>;
}

pub trait AttachmentStore: Send + Sync {
    fn read(
        &self,
        workspace: WorkspaceId,
        reference: ImageReference,
        cancel: CancellationToken,
    ) -> BoxFuture<'_, Result<Vec<u8>, AgentError>>;
    fn publish(
        &self,
        workspace: WorkspaceId,
        image: ImageInput,
        cancel: CancellationToken,
    ) -> BoxFuture<'_, Result<ImageReference, AgentError>>;
}

pub trait SkillCatalog: Send + Sync {
    fn load(
        &self,
        workspace: WorkspaceId,
        cancel: CancellationToken,
    ) -> BoxFuture<'_, Result<PromptResources, AgentError>>;
}

pub trait TeamCatalog: Send + Sync {
    fn load(
        &self,
        workspace: WorkspaceId,
        team_id: String,
        cancel: CancellationToken,
    ) -> BoxFuture<'_, Result<TeamDefinition, AgentError>>;
}

#[derive(Clone)]
pub struct AgentDependencies {
    pub model: Arc<dyn ModelStream>,
    pub sessions: Arc<dyn SessionStore>,
    pub attachments: Arc<dyn AttachmentStore>,
    pub questions: Arc<dyn QuestionSink>,
    pub skills: Arc<dyn SkillCatalog>,
    pub teams: Arc<dyn TeamCatalog>,
    pub admission: Arc<dyn RunAdmission>,
    pub automations: Arc<dyn AutomationStore>,
    pub clock: Arc<dyn Clock>,
    pub tools: Vec<Arc<dyn Tool>>,
    pub environment: HostEnvironment,
}

impl AgentDependencies {
    #[expect(
        clippy::too_many_arguments,
        reason = "dependency injection constructor"
    )]
    pub fn new(
        model: Arc<dyn ModelStream>,
        sessions: Arc<dyn SessionStore>,
        attachments: Arc<dyn AttachmentStore>,
        questions: Arc<dyn QuestionSink>,
        skills: Arc<dyn SkillCatalog>,
        teams: Arc<dyn TeamCatalog>,
        admission: Arc<dyn RunAdmission>,
        automations: Arc<dyn AutomationStore>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            model,
            sessions,
            attachments,
            questions,
            skills,
            teams,
            admission,
            automations,
            clock,
            tools: Vec::new(),
            environment: HostEnvironment::default(),
        }
    }

    pub fn with_tools(mut self, tools: Vec<Arc<dyn Tool>>) -> Self {
        self.tools = tools;
        self
    }

    pub fn with_environment(mut self, environment: HostEnvironment) -> Self {
        self.environment = environment;
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum AgentError {
    #[error("session not found")]
    SessionNotFound,
    #[error("session is invalid")]
    SessionInvalid,
    #[error("session store io failed")]
    SessionStoreIo,
    #[error("session write conflict")]
    SessionWriteConflict,
    #[error("run not found")]
    RunNotFound,
    #[error("another run is active")]
    RunActive,
    #[error("model is unavailable")]
    ModelUnavailable,
    #[error("provider request failed")]
    Provider(#[source] providers::ProviderError),
    #[error("tool failed")]
    ToolFailed,
    #[error("tool result is unknown: {0}")]
    ToolResultUnknown(String),
    #[error("context overflow")]
    ContextOverflow,
    #[error("queue revision conflict")]
    QueueConflict,
    #[error("invalid command: {0}")]
    InvalidCommand(String),
    #[error("cancelled")]
    Cancelled,
    #[error("automation is unavailable")]
    AutomationUnavailable,
    #[error("automation conflict")]
    AutomationConflict,
    #[error("automation store is invalid")]
    AutomationStoreInvalid,
    #[error("automation store io failed")]
    AutomationStoreIo,
    #[error("shutdown timeout")]
    ShutdownTimeout,
    #[error("attachment is invalid")]
    AttachmentInvalid,
    #[error("attachment read failed")]
    AttachmentReadFailed,
    #[error("attachment publish failed")]
    AttachmentPublishFailed,
    #[error("question is invalid")]
    QuestionInvalid,
    #[error("tool name is duplicated: {0}")]
    ToolDuplicate(String),
    #[error("goal conflict")]
    GoalConflict,
    #[error("plan is invalid")]
    PlanInvalid,
    #[error("run failed")]
    RunFailed,
    #[error("compaction failed")]
    CompactionFailed,
}

impl AgentError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::SessionNotFound => "agent.session_not_found",
            Self::SessionInvalid => "agent.session_invalid",
            Self::SessionStoreIo => "agent.session_store_io",
            Self::SessionWriteConflict => "agent.session_write_conflict",
            Self::RunNotFound => "agent.run_not_found",
            Self::RunActive => "agent.run_active",
            Self::ModelUnavailable => "agent.model_unavailable",
            Self::Provider(_) => "agent.provider_error",
            Self::ToolFailed => "agent.tool_failed",
            Self::ToolResultUnknown(_) => "agent.tool_result_unknown",
            Self::ContextOverflow => "agent.context_overflow",
            Self::QueueConflict => "agent.queue_conflict",
            Self::InvalidCommand(_) => "agent.invalid_command",
            Self::Cancelled => "agent.cancelled",
            Self::AutomationUnavailable => "agent.automation_unavailable",
            Self::AutomationConflict => "agent.automation_conflict",
            Self::AutomationStoreInvalid => "agent.automation_store_invalid",
            Self::AutomationStoreIo => "agent.automation_store_io",
            Self::ShutdownTimeout => "agent.shutdown_timeout",
            Self::AttachmentInvalid => "agent.attachment_invalid",
            Self::AttachmentReadFailed => "agent.attachment_read_failed",
            Self::AttachmentPublishFailed => "agent.attachment_publish_failed",
            Self::QuestionInvalid => "agent.question_invalid",
            Self::ToolDuplicate(_) => "agent.tool_duplicate",
            Self::GoalConflict => "agent.goal_conflict",
            Self::PlanInvalid => "agent.plan_invalid",
            Self::RunFailed => "agent.run_failed",
            Self::CompactionFailed => "agent.compaction_failed",
        }
    }

    pub fn retryable(&self) -> bool {
        matches!(self, Self::Provider(error) if error.retryable())
    }
}

impl From<providers::ProviderError> for AgentError {
    fn from(error: providers::ProviderError) -> Self {
        if error == providers::ProviderError::Cancelled {
            Self::Cancelled
        } else {
            Self::Provider(error)
        }
    }
}

impl From<AgentError> for AppError {
    fn from(error: AgentError) -> Self {
        let mut builder = AppError::builder(ErrorCode::from_static(error.code()))
            .retryable(error.retryable())
            .source(error.clone());
        if let AgentError::Provider(provider) = &error {
            builder = builder.cause(ErrorCode::from_static(provider.code()));
        }
        builder.build()
    }
}

pub(crate) fn usage_to_value(usage: &providers::TokenUsage) -> Value {
    json!({
        "input": usage.input,
        "output": usage.output,
        "cacheRead": usage.cache_read,
        "cacheWrite": usage.cache_write,
    })
}

pub(crate) fn usage_from_value(value: &Value) -> Option<providers::TokenUsage> {
    let object = value.as_object()?;
    Some(providers::TokenUsage::new(
        object.get("input")?.as_u64()?,
        object.get("output")?.as_u64()?,
        object.get("cacheRead").and_then(Value::as_u64).unwrap_or(0),
        object
            .get("cacheWrite")
            .and_then(Value::as_u64)
            .unwrap_or(0),
    ))
}

pub(crate) fn protocol_from_str(text: &str) -> Option<providers::Protocol> {
    [
        providers::Protocol::OpenAiCompletions,
        providers::Protocol::OpenAiResponses,
        providers::Protocol::AnthropicMessages,
    ]
    .into_iter()
    .find(|protocol| protocol.as_str() == text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_files_accept_old_names_and_reject_paths() {
        assert!(SessionFile::parse("chat_2025-01-01.jsonl").is_ok());
        assert!(SessionFile::parse("a-b.jsonl").is_ok());
        for value in [
            "chat.jsonl.bak",
            "chat",
            ".jsonl",
            "a/b.jsonl",
            "a\\b.jsonl",
            "会话.jsonl",
        ] {
            assert!(SessionFile::parse(value).is_err(), "{value}");
        }
    }

    #[test]
    fn workspace_ids_keep_host_paths_verbatim() {
        let workspace = WorkspaceId::parse("/tmp/project").unwrap();
        assert_eq!(workspace.as_str(), "/tmp/project");
        assert!(WorkspaceId::parse("").is_err());
    }

    #[test]
    fn all_stable_codes_parse_and_convert_to_app_error() {
        let errors = [
            AgentError::SessionNotFound,
            AgentError::SessionInvalid,
            AgentError::SessionStoreIo,
            AgentError::SessionWriteConflict,
            AgentError::RunNotFound,
            AgentError::RunActive,
            AgentError::ModelUnavailable,
            AgentError::Provider(providers::ProviderError::Network {
                message: "x".to_owned(),
            }),
            AgentError::ToolFailed,
            AgentError::ToolResultUnknown("x".to_owned()),
            AgentError::ContextOverflow,
            AgentError::QueueConflict,
            AgentError::InvalidCommand("x".to_owned()),
            AgentError::Cancelled,
            AgentError::AutomationUnavailable,
            AgentError::AutomationConflict,
            AgentError::AutomationStoreInvalid,
            AgentError::AutomationStoreIo,
            AgentError::ShutdownTimeout,
            AgentError::AttachmentInvalid,
            AgentError::AttachmentReadFailed,
            AgentError::AttachmentPublishFailed,
            AgentError::QuestionInvalid,
            AgentError::ToolDuplicate("x".to_owned()),
            AgentError::GoalConflict,
            AgentError::PlanInvalid,
            AgentError::RunFailed,
            AgentError::CompactionFailed,
        ];
        for error in errors {
            let code = error.code();
            assert!(types::ErrorCode::parse(code).is_ok(), "{error}");
            let app_error: AppError = error.into();
            assert_eq!(app_error.code().as_str(), code);
        }
    }

    #[test]
    fn runtime_and_event_stream_are_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<crate::AgentRuntime>();
        assert_send_sync::<crate::EventStream>();
    }

    #[test]
    fn user_messages_reject_oversized_attachments() {
        let mut message = UserMessage::new("hi");
        message.attachments = (0..=MAX_ATTACHMENTS)
            .map(|index| Attachment {
                name: format!("{index}"),
                path: format!("assets/{index}"),
                mime_type: "image/png".to_owned(),
            })
            .collect();
        assert!(message.validate().is_err());
    }
}
