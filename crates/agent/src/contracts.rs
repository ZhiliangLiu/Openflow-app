use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt;
use futures::future::BoxFuture;
use futures::stream::BoxStream;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
pub use types::AppError;
use types::{CancellationToken, ErrorCode, RunId, SessionId};

pub const MAX_ATTACHMENTS: usize = 20;
pub const MAX_TEXT_ATTACHMENT_BYTES: usize = 400_000;
pub const MAX_TEXT_ATTACHMENT_CHARS: usize = 100_000;
pub const DEFAULT_EVENT_CAPACITY: usize = 256;
pub const DEFAULT_MAX_REQUEST_IMAGE_BYTES: u64 = 20 * 1024 * 1024;
pub const MAX_SYSTEM_PROMPT_LENGTH: usize = 50000;
pub const DEFAULT_MAX_SYSTEM_PROMPT_CHARS_V15: usize = 100_000;
pub const MIN_SYSTEM_PROMPT_CHARS_V15: usize = 8_000;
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

    pub fn prompt_help(node_id: &str) -> Result<Self, AgentError> {
        let valid = !node_id.is_empty()
            && node_id.len() <= 64
            && node_id.bytes().all(|byte| {
                byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'-')
            });
        if !valid {
            return Err(AgentError::InvalidCommand("session_file".to_owned()));
        }
        Self::parse(&format!("prompt-help-{node_id}.jsonl"))
    }

    pub fn prompt_help_node(&self) -> Option<&str> {
        let node = self
            .0
            .strip_prefix("prompt-help-")?
            .strip_suffix(".jsonl")?;
        let valid = !node.is_empty()
            && node.len() <= 64
            && node.bytes().all(|byte| {
                byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'-')
            });
        valid.then_some(node)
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

    #[doc(hidden)]
    pub fn for_snapshot() -> Self {
        Self::new(WorkspaceId::new(), SessionFile::new(), SessionId::new())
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
#[non_exhaustive]
pub struct SessionListing {
    pub file: SessionFile,
    pub revision: SessionRevision,
    pub modified_ms: i64,
    pub bytes: u64,
}

impl SessionListing {
    pub fn new(file: SessionFile, revision: SessionRevision, modified_ms: i64, bytes: u64) -> Self {
        Self {
            file,
            revision,
            modified_ms,
            bytes,
        }
    }
}

impl Default for SessionListing {
    fn default() -> Self {
        Self {
            file: SessionFile::default(),
            revision: SessionRevision::from_host(String::new()),
            modified_ms: 0,
            bytes: 0,
        }
    }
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

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct FrozenProjectContext {
    #[serde(default)]
    cheat_sheet: String,
    #[serde(default)]
    overview: Value,
    #[serde(default)]
    cards: Vec<Value>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    epoch: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    images: Vec<ImageReference>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    prompt_help_context: Option<String>,
}

impl FrozenProjectContext {
    pub fn new(cheat_sheet: String, overview: Value, cards: Vec<Value>) -> Self {
        Self {
            cheat_sheet,
            overview,
            cards,
            epoch: String::new(),
            images: Vec::new(),
            prompt_help_context: None,
        }
    }

    pub fn cheat_sheet(&self) -> &str {
        &self.cheat_sheet
    }

    pub fn overview(&self) -> &Value {
        &self.overview
    }

    pub fn cards(&self) -> &[Value] {
        &self.cards
    }

    pub fn epoch(&self) -> &str {
        &self.epoch
    }

    pub fn images(&self) -> &[ImageReference] {
        &self.images
    }

    pub fn prompt_help_context(&self) -> Option<&str> {
        self.prompt_help_context.as_deref()
    }

    pub fn with_epoch(mut self, epoch: impl Into<String>) -> Self {
        self.epoch = epoch.into();
        self
    }

    pub fn with_images(mut self, images: Vec<ImageReference>) -> Self {
        self.images = images;
        self
    }

    pub fn with_prompt_help_context(mut self, text: impl Into<String>) -> Self {
        self.prompt_help_context = Some(text.into());
        self
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct MentionMedia {
    pub path: String,
    pub mime_type: String,
}

impl MentionMedia {
    pub fn new(path: impl Into<String>, mime_type: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            mime_type: mime_type.into(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ResourceSource {
    #[default]
    Builtin,
    User,
    Project,
    Plugin {
        id: String,
        name: String,
        #[serde(default)]
        version: String,
        #[serde(default)]
        package_digest: String,
        #[serde(default)]
        sha256: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkillEntry {
    pub name: String,
    pub display_name: String,
    pub description: String,
    pub location: String,
    pub disable_model_invocation: bool,
    pub source: ResourceSource,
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

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct TeamMember {
    pub description: String,
    pub instructions: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub instructions_content: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub delegates: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skills: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub knowledge: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thinking_level: Option<providers::ThinkingLevel>,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, Value>,
}

impl TeamMember {
    pub fn new(description: impl Into<String>, instructions: impl Into<String>) -> Self {
        Self {
            description: description.into(),
            instructions: instructions.into(),
            ..Self::default()
        }
    }

    pub fn with_instructions_content(mut self, content: impl Into<String>) -> Self {
        self.instructions_content = content.into();
        self
    }

    pub fn with_delegates(mut self, delegates: Vec<String>) -> Self {
        self.delegates = delegates;
        self
    }

    pub fn with_tools(mut self, tools: Vec<String>) -> Self {
        self.tools = Some(tools);
        self
    }

    pub fn with_skills(mut self, skills: Vec<String>) -> Self {
        self.skills = skills;
        self
    }

    pub fn with_knowledge(mut self, knowledge: Vec<String>) -> Self {
        self.knowledge = knowledge;
        self
    }

    pub fn with_model(
        mut self,
        provider_id: impl Into<String>,
        model_id: impl Into<String>,
        thinking_level: Option<providers::ThinkingLevel>,
    ) -> Self {
        self.provider_id = Some(provider_id.into());
        self.model_id = Some(model_id.into());
        self.thinking_level = thinking_level;
        self
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct TeamDefinition {
    pub name: String,
    pub display_name: String,
    pub description: String,
    pub version: String,
    pub entry: String,
    pub members: BTreeMap<String, TeamMember>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub tools: BTreeMap<String, Value>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub resources: BTreeMap<String, Vec<String>>,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, Value>,
}

impl TeamDefinition {
    pub fn new(name: impl Into<String>, entry: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            entry: entry.into(),
            ..Self::default()
        }
    }

    pub fn with_display_name(mut self, display_name: impl Into<String>) -> Self {
        self.display_name = display_name.into();
        self
    }

    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = description.into();
        self
    }

    pub fn with_version(mut self, version: impl Into<String>) -> Self {
        self.version = version.into();
        self
    }

    pub fn with_members(mut self, members: BTreeMap<String, TeamMember>) -> Self {
        self.members = members;
        self
    }

    pub fn with_tools(mut self, tools: BTreeMap<String, Value>) -> Self {
        self.tools = tools;
        self
    }

    pub fn with_resources(mut self, resources: BTreeMap<String, Vec<String>>) -> Self {
        self.resources = resources;
        self
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct TeamSummary {
    pub name: String,
    pub display_name: String,
    pub description: String,
    pub remote: bool,
    pub enabled: bool,
    pub source: ResourceSource,
}

impl TeamSummary {
    pub fn new(
        name: impl Into<String>,
        display_name: impl Into<String>,
        description: impl Into<String>,
    ) -> Self {
        Self {
            name: name.into(),
            display_name: display_name.into(),
            description: description.into(),
            remote: false,
            enabled: true,
            source: ResourceSource::Builtin,
        }
    }

    pub fn with_remote(mut self, remote: bool) -> Self {
        self.remote = remote;
        self
    }

    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn with_source(mut self, source: ResourceSource) -> Self {
        self.source = source;
        self
    }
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
    pub fn new(
        name: impl Into<String>,
        path: impl Into<String>,
        mime_type: impl Into<String>,
    ) -> Self {
        Self {
            name: name.into(),
            path: path.into(),
            mime_type: mime_type.into(),
        }
    }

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
    Template {
        id: String,
        template_kind: String,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ForkPoint {
    Through,
    Before,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserMessageDraft {
    pub text: String,
    pub mentions: Vec<AgentMention>,
    pub attachments: Vec<Attachment>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForkedSession {
    pub session: SessionHandle,
    pub draft: Option<UserMessageDraft>,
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
    pub thinking_level: Option<providers::ThinkingLevel>,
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
            thinking_level: None,
            connection_revision: String::new(),
            context_window,
            max_output_tokens,
        }
    }

    pub fn with_thinking(mut self, thinking_level: providers::ThinkingLevel) -> Self {
        self.thinking_level = Some(thinking_level);
        self
    }

    pub fn with_thinking_option(
        mut self,
        thinking_level: Option<providers::ThinkingLevel>,
    ) -> Self {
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

pub const MIN_SESSION_CONTEXT_LIMIT: u64 = 8_000;

pub const AUTO_CONTEXT_LIMIT: u64 = 400_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ContextLimit {
    #[default]
    Auto,
    ModelMax,
    Custom(u64),
}

impl ContextLimit {
    pub fn effective_window(self, model_context_window: u64) -> u64 {
        match self {
            Self::Auto => {
                if model_context_window == 0 {
                    AUTO_CONTEXT_LIMIT
                } else {
                    model_context_window.min(AUTO_CONTEXT_LIMIT)
                }
            }
            Self::ModelMax => {
                if model_context_window == 0 {
                    AUTO_CONTEXT_LIMIT
                } else {
                    model_context_window
                }
            }
            Self::Custom(limit) => {
                let limit = limit.max(MIN_SESSION_CONTEXT_LIMIT);
                if model_context_window == 0 {
                    limit
                } else {
                    model_context_window.min(limit)
                }
            }
        }
    }
}

/// Token budget derived from one model selection.
///
/// `context_window` is the effective session window after the session limit,
/// `max_output_tokens` the configured output cap, `output_floor` the smallest
/// output allowance reserved for a reply, and `buffer` the safety margin kept
/// below the window. The two thresholds drive pruning and compaction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ContextBudget {
    pub context_window: u64,
    pub max_output_tokens: u64,
    pub output_floor: u64,
    pub buffer: u64,
    pub input_budget: u64,
    pub compact_at: u64,
    pub prune_at: u64,
}

impl ContextBudget {
    pub fn for_session(
        model_context_window: u64,
        max_output_tokens: u64,
        limit: ContextLimit,
    ) -> Self {
        Self::new(
            limit.effective_window(model_context_window),
            max_output_tokens,
        )
    }

    pub fn new(context_window: u64, max_output_tokens: u64) -> Self {
        if context_window == 0 {
            return Self {
                context_window: 0,
                max_output_tokens: 0,
                output_floor: 0,
                buffer: 0,
                input_budget: 0,
                compact_at: 0,
                prune_at: 0,
            };
        }
        let output = if max_output_tokens == 0 {
            context_window / 4
        } else {
            max_output_tokens.min(context_window)
        };
        let output_floor = output.min(32_000).min(context_window / 4).max(1);
        let buffer = 16_000.min(context_window / 10);
        let input_budget = context_window.saturating_sub(output_floor);
        let compact_at = context_window
            .saturating_sub(output_floor)
            .saturating_sub(buffer);
        Self {
            context_window,
            max_output_tokens: output,
            output_floor,
            buffer,
            input_budget,
            compact_at,
            prune_at: compact_at.saturating_mul(70) / 100,
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.context_window > 0 && self.input_budget > 0
    }

    pub fn with_max_output_tokens(mut self, max_output_tokens: u64) -> Self {
        self.max_output_tokens = max_output_tokens
            .max(1)
            .min(self.max_output_tokens.max(1));
        self
    }

    pub fn tail_tokens(&self, transcript_tokens: u64) -> u64 {
        (self.input_budget / 4)
            .min(32_000)
            .max(1_024)
            .min(transcript_tokens / 2)
    }

    pub fn protect_tokens(&self, _transcript_tokens: u64) -> u64 {
        (self.input_budget / 10).clamp(2_048, 40_000)
    }

    pub fn min_reclaim_tokens(&self) -> u64 {
        (self.input_budget.saturating_mul(5) / 100).clamp(2_048, 20_000)
    }

    pub fn summary_output_tokens(&self) -> u64 {
        (self.context_window / 25)
            .clamp(2_000, 16_000)
            .min(self.output_floor)
    }

    pub fn request_output_tokens(&self, estimated_input: u64, model_context_window: u64) -> u64 {
        let room = self
            .context_window
            .saturating_sub(estimated_input)
            .saturating_sub(self.buffer);
        let mut output = self.max_output_tokens.min(self.output_floor.max(room));
        if model_context_window > 0 {
            output = output.min(
                model_context_window
                    .saturating_sub(estimated_input)
                    .saturating_sub(1_024),
            );
        }
        output.max(1)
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PromptDecision {
    Accepted,
    Discarded,
}

impl PromptDecision {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Accepted => "accepted",
            Self::Discarded => "discarded",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PromptDecisionView {
    pub call_id: String,
    pub node: String,
    pub decision: PromptDecision,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AgentCommand {
    PromptDecision {
        call_id: String,
        node: String,
        decision: PromptDecision,
    },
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
    Rewind {
        message_id: String,
        message: UserMessage,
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
    SetContextLimit {
        limit: ContextLimit,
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentApprovalPolicy {
    #[default]
    AskForApproval,
    ApproveForMe,
    FullAccess,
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
    pub plugin: Option<crate::extensions::PluginRef>,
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
            plugin: None,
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

    pub fn with_plugin(mut self, plugin: crate::extensions::PluginRef) -> Self {
        self.plugin = Some(plugin);
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ToolInvocation {
    pub call_id: String,
    pub name: String,
    pub arguments: Value,
}

pub type ToolProgress = Arc<dyn Fn(ToolUpdate) + Send + Sync>;

#[derive(Clone)]
pub struct ToolContext {
    pub run_id: RunId,
    pub session: SessionHandle,
    pub cancel: CancellationToken,
    pub questions: Arc<dyn QuestionSink>,
    plan_active: bool,
    progress: Option<ToolProgress>,
    turn_id: Option<String>,
}

impl ToolContext {
    pub fn new(
        run_id: RunId,
        session: SessionHandle,
        cancel: CancellationToken,
        questions: Arc<dyn QuestionSink>,
    ) -> Self {
        Self {
            run_id,
            session,
            cancel,
            questions,
            plan_active: false,
            progress: None,
            turn_id: None,
        }
    }

    pub fn with_plan_active(mut self, plan_active: bool) -> Self {
        self.plan_active = plan_active;
        self
    }

    pub fn with_progress(mut self, progress: ToolProgress) -> Self {
        self.progress = Some(progress);
        self
    }

    pub fn with_turn_id(mut self, message_id: impl Into<String>) -> Self {
        self.turn_id = Some(message_id.into());
        self
    }

    pub fn plan_active(&self) -> bool {
        self.plan_active
    }

    pub fn turn_id(&self) -> Option<&str> {
        self.turn_id.as_deref()
    }

    pub fn progress(&self, update: ToolUpdate) {
        if let Some(progress) = &self.progress {
            progress(update);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolContent {
    Text(String),
    Image { mime_type: String, bytes: Vec<u8> },
}

#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct ToolUpdate {
    pub content: Vec<ToolContent>,
    pub details: Option<Value>,
}

impl ToolUpdate {
    pub fn new(content: Vec<ToolContent>) -> Self {
        Self {
            content,
            details: None,
        }
    }

    pub fn with_details(mut self, details: Value) -> Self {
        self.details = Some(details);
        self
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct ToolOutput {
    pub content: Vec<ToolContent>,
    pub failed: bool,
    pub details: Option<Value>,
    pub usage: Option<providers::TokenUsage>,
}

impl ToolOutput {
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            content: vec![ToolContent::Text(text.into())],
            failed: false,
            details: None,
            usage: None,
        }
    }

    pub fn failure(text: impl Into<String>) -> Self {
        Self {
            content: vec![ToolContent::Text(text.into())],
            failed: true,
            details: None,
            usage: None,
        }
    }

    pub fn with_details(mut self, details: Value) -> Self {
        self.details = Some(details);
        self
    }

    pub fn with_usage(mut self, usage: providers::TokenUsage) -> Self {
        self.usage = Some(usage);
        self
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ToolTiming {
    elapsed_ms: u64,
    approval_wait_ms: Option<u64>,
}

impl ToolTiming {
    pub fn new(elapsed_ms: u64, approval_wait_ms: Option<u64>) -> Self {
        Self {
            elapsed_ms,
            approval_wait_ms,
        }
    }

    pub fn elapsed_ms(&self) -> u64 {
        self.elapsed_ms
    }

    pub fn approval_wait_ms(&self) -> Option<u64> {
        self.approval_wait_ms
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
    fn argument_error(&self, _arguments: &Value) -> Option<String> {
        None
    }
    fn execute(
        &self,
        call: ToolInvocation,
        context: ToolContext,
    ) -> BoxFuture<'_, Result<ToolOutput, ToolError>>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ToolScope {
    Main,
    Child,
    Scheduled,
    Temporary,
    PromptHelp,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ToolRequest {
    pub workspace: WorkspaceId,
    pub session: Option<SessionFile>,
    pub run_id: RunId,
    pub scope: ToolScope,
    pub team_member: Option<String>,
}

impl ToolRequest {
    pub fn new(workspace: WorkspaceId, run_id: RunId, scope: ToolScope) -> Self {
        Self {
            workspace,
            session: None,
            run_id,
            scope,
            team_member: None,
        }
    }

    pub fn with_session(mut self, session: SessionFile) -> Self {
        self.session = Some(session);
        self
    }

    pub fn with_team_member(mut self, team_member: impl Into<String>) -> Self {
        self.team_member = Some(team_member.into());
        self
    }
}

pub trait ToolProvider: Send + Sync {
    fn tools<'a>(
        &'a self,
        request: ToolRequest,
        cancel: CancellationToken,
    ) -> BoxFuture<'a, Result<Vec<Arc<dyn Tool>>, AgentError>>;
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct QuestionOption {
    pub value: String,
    pub label: String,
    pub description: Option<String>,
    pub recommended: bool,
    pub preview: Option<String>,
    pub media: Option<String>,
    pub media_path: Option<String>,
    pub media_missing: bool,
}

impl QuestionOption {
    pub fn new(value: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            description: None,
            recommended: false,
            preview: None,
            media: None,
            media_path: None,
            media_missing: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuestionField {
    pub field: String,
    pub title: String,
    pub field_type: String,
    pub options: Vec<QuestionOption>,
    pub required: bool,
    pub prompt: Option<String>,
    pub allow_custom: bool,
    pub placeholder: Option<String>,
}

impl QuestionField {
    pub fn new(
        field: impl Into<String>,
        title: impl Into<String>,
        field_type: impl Into<String>,
    ) -> Self {
        Self {
            field: field.into(),
            title: title.into(),
            field_type: field_type.into(),
            options: Vec::new(),
            required: false,
            prompt: None,
            allow_custom: false,
            placeholder: None,
        }
    }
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

    fn approve<'a>(
        &'a self,
        _request: ApprovalRequest,
        _cancel: CancellationToken,
    ) -> BoxFuture<'a, Result<ApprovalDecision, AgentError>> {
        Box::pin(async { Ok(ApprovalDecision::Denied) })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ApprovalRequest {
    Command(CommandApproval),
    Patch(PatchApproval),
    PluginTool(PluginToolApproval),
}

impl ApprovalRequest {
    pub fn call_id(&self) -> &str {
        match self {
            Self::Command(request) => &request.call_id,
            Self::Patch(request) => &request.call_id,
            Self::PluginTool(request) => &request.call_id,
        }
    }

    pub fn run_id(&self) -> Option<&RunId> {
        match self {
            Self::Command(request) => request.run_id.as_ref(),
            Self::Patch(request) => request.run_id.as_ref(),
            Self::PluginTool(request) => request.run_id.as_ref(),
        }
    }

    pub fn with_run_id(self, run_id: RunId) -> Self {
        match self {
            Self::Command(request) => Self::Command(request.with_run_id(run_id)),
            Self::Patch(request) => Self::Patch(request.with_run_id(run_id)),
            Self::PluginTool(request) => Self::PluginTool(request.with_run_id(run_id)),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct CommandApproval {
    pub call_id: String,
    pub command: Vec<String>,
    pub working_directory: String,
    pub reason: Option<String>,
    pub unsandboxed: bool,
    pub run_id: Option<RunId>,
}

impl CommandApproval {
    pub fn new(
        call_id: impl Into<String>,
        command: Vec<String>,
        working_directory: impl Into<String>,
    ) -> Self {
        Self {
            call_id: call_id.into(),
            command,
            working_directory: working_directory.into(),
            reason: None,
            unsandboxed: false,
            run_id: None,
        }
    }

    pub fn with_reason(mut self, reason: impl Into<String>) -> Self {
        self.reason = Some(reason.into());
        self
    }

    pub fn with_unsandboxed(mut self, unsandboxed: bool) -> Self {
        self.unsandboxed = unsandboxed;
        self
    }

    pub fn with_run_id(mut self, run_id: RunId) -> Self {
        self.run_id = Some(run_id);
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct PatchApproval {
    pub call_id: String,
    pub files: Vec<PatchFileView>,
    pub reason: Option<String>,
    pub run_id: Option<RunId>,
}

impl PatchApproval {
    pub fn new(call_id: impl Into<String>, files: Vec<PatchFileView>) -> Self {
        Self {
            call_id: call_id.into(),
            files,
            reason: None,
            run_id: None,
        }
    }

    pub fn with_reason(mut self, reason: impl Into<String>) -> Self {
        self.reason = Some(reason.into());
        self
    }

    pub fn with_run_id(mut self, run_id: RunId) -> Self {
        self.run_id = Some(run_id);
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginToolApproval {
    pub call_id: String,
    pub plugin_id: String,
    pub plugin_name: String,
    pub tool: String,
    pub arguments_preview: String,
    pub access: ToolAccess,
    pub run_id: Option<RunId>,
}

impl PluginToolApproval {
    pub fn new(
        call_id: impl Into<String>,
        plugin_id: impl Into<String>,
        plugin_name: impl Into<String>,
        tool: impl Into<String>,
        arguments_preview: impl Into<String>,
        access: ToolAccess,
    ) -> Self {
        Self {
            call_id: call_id.into(),
            plugin_id: plugin_id.into(),
            plugin_name: plugin_name.into(),
            tool: tool.into(),
            arguments_preview: arguments_preview.into(),
            access,
            run_id: None,
        }
    }

    pub fn with_run_id(mut self, run_id: RunId) -> Self {
        self.run_id = Some(run_id);
        self
    }
}

pub(crate) const MAX_PLUGIN_TOOL_ARGUMENTS_PREVIEW_BYTES: usize = 4 * 1024;

pub(crate) fn plugin_tool_arguments_preview(arguments: &Value) -> String {
    let text = match serde_json::to_string_pretty(arguments) {
        Ok(text) => text,
        Err(_) => String::new(),
    };
    if text.len() <= MAX_PLUGIN_TOOL_ARGUMENTS_PREVIEW_BYTES {
        return text;
    }
    let mut end = MAX_PLUGIN_TOOL_ARGUMENTS_PREVIEW_BYTES;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_owned()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PatchFileChange {
    Added,
    #[default]
    Updated,
    Deleted,
    Moved,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PatchDiffLineKind {
    Context,
    Added,
    Removed,
    Gap,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PatchDiffLine {
    pub kind: PatchDiffLineKind,
    pub line: Option<u32>,
    pub text: String,
    pub skipped: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PatchFileView {
    pub path: String,
    pub additions: usize,
    pub deletions: usize,
    #[serde(default)]
    pub change: PatchFileChange,
    #[serde(default)]
    pub moved_from: Option<String>,
    #[serde(default)]
    pub diff: Vec<PatchDiffLine>,
    #[serde(default)]
    pub omitted_lines: usize,
    #[serde(default)]
    pub binary: bool,
}

impl PatchFileView {
    pub fn new(path: impl Into<String>, additions: usize, deletions: usize) -> Self {
        Self {
            path: path.into(),
            additions,
            deletions,
            change: PatchFileChange::default(),
            moved_from: None,
            diff: Vec::new(),
            omitted_lines: 0,
            binary: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ApprovalDecision {
    Approved,
    Denied,
    Abort,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CommandStream {
    Stdout,
    Stderr,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PatchPhase {
    Before,
    After,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ChecklistStatus {
    Pending,
    InProgress,
    Completed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChecklistItem {
    pub step: String,
    pub status: ChecklistStatus,
}

impl ChecklistItem {
    pub fn new(step: impl Into<String>, status: ChecklistStatus) -> Self {
        Self {
            step: step.into(),
            status,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Checklist {
    pub explanation: Option<String>,
    pub items: Vec<ChecklistItem>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceFileMetadata {
    pub is_directory: bool,
    pub is_file: bool,
    pub is_symlink: bool,
    pub size: u64,
    pub modified_at_ms: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceDirectoryEntry {
    pub name: String,
    pub is_directory: bool,
    pub is_file: bool,
}

pub trait WorkspaceFiles: Send + Sync {
    fn read(&self, path: PathBuf) -> BoxFuture<'_, Result<Vec<u8>, AgentError>>;
    fn write(&self, path: PathBuf, bytes: Vec<u8>) -> BoxFuture<'_, Result<(), AgentError>>;
    fn metadata(&self, path: PathBuf) -> BoxFuture<'_, Result<WorkspaceFileMetadata, AgentError>>;
    fn create_directory(&self, path: PathBuf) -> BoxFuture<'_, Result<(), AgentError>>;
    fn remove_file(&self, path: PathBuf) -> BoxFuture<'_, Result<(), AgentError>>;
    fn remove_directory(&self, path: PathBuf) -> BoxFuture<'_, Result<(), AgentError>>;
    fn copy(&self, from: PathBuf, to: PathBuf) -> BoxFuture<'_, Result<(), AgentError>>;
    fn list(
        &self,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<Vec<WorkspaceDirectoryEntry>, AgentError>>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ExecutionRequest {
    pub workspace: WorkspaceId,
    pub run_id: RunId,
    pub scope: ToolScope,
}

impl ExecutionRequest {
    pub fn new(workspace: WorkspaceId, run_id: RunId, scope: ToolScope) -> Self {
        Self {
            workspace,
            run_id,
            scope,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ExecutionEnvironment {
    pub root: PathBuf,
    pub protected_paths: Vec<PathBuf>,
    pub temporary_directory: PathBuf,
}

impl ExecutionEnvironment {
    pub fn new(root: PathBuf, protected_paths: Vec<PathBuf>, temporary_directory: PathBuf) -> Self {
        Self {
            root,
            protected_paths,
            temporary_directory,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ManagedFileSnapshot {
    path: String,
    bytes: Vec<u8>,
    revision: String,
}

impl ManagedFileSnapshot {
    pub fn new(path: impl Into<String>, bytes: Vec<u8>, revision: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            bytes,
            revision: revision.into(),
        }
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn revision(&self) -> &str {
        &self.revision
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum WorkspaceFileEdit {
    Create {
        path: String,
        bytes: Vec<u8>,
    },
    Replace {
        path: String,
        base: Vec<u8>,
        observed_revision: String,
        bytes: Vec<u8>,
    },
    Delete {
        path: String,
        base: Vec<u8>,
        observed_revision: String,
    },
    Move {
        from: String,
        to: String,
        base: Vec<u8>,
        observed_revision: String,
        bytes: Vec<u8>,
    },
}

impl WorkspaceFileEdit {
    pub fn path(&self) -> &str {
        match self {
            Self::Create { path, .. } | Self::Replace { path, .. } | Self::Delete { path, .. } => {
                path
            }
            Self::Move { to, .. } => to,
        }
    }

    pub fn source_path(&self) -> Option<&str> {
        match self {
            Self::Move { from, .. } => Some(from),
            Self::Create { .. } | Self::Replace { .. } | Self::Delete { .. } => None,
        }
    }
}

pub trait ExecutionHost: Send + Sync {
    fn environment<'a>(
        &'a self,
        request: ExecutionRequest,
        cancel: CancellationToken,
    ) -> BoxFuture<'a, Result<ExecutionEnvironment, AgentError>>;

    fn files<'a>(
        &'a self,
        workspace: WorkspaceId,
        cancel: CancellationToken,
    ) -> BoxFuture<'a, Result<Arc<dyn WorkspaceFiles>, AgentError>>;

    fn supports_managed_patch(&self) -> bool {
        false
    }

    fn check_managed_paths<'a>(
        &'a self,
        _request: ExecutionRequest,
        _paths: Vec<String>,
        _cancel: CancellationToken,
    ) -> BoxFuture<'a, Result<(), AgentError>> {
        Box::pin(async { Ok(()) })
    }

    fn read_managed<'a>(
        &'a self,
        _request: ExecutionRequest,
        _paths: Vec<String>,
        _cancel: CancellationToken,
    ) -> BoxFuture<'a, Result<Option<Vec<ManagedFileSnapshot>>, AgentError>> {
        Box::pin(async { Ok(None) })
    }

    fn read_managed_checked<'a>(
        &'a self,
        request: ExecutionRequest,
        checked_paths: Vec<String>,
        read_paths: Vec<String>,
        cancel: CancellationToken,
    ) -> BoxFuture<'a, Result<Option<Vec<ManagedFileSnapshot>>, AgentError>> {
        Box::pin(async move {
            self.check_managed_paths(request.clone(), checked_paths, cancel.clone())
                .await?;
            self.read_managed(request, read_paths, cancel).await
        })
    }

    fn apply_managed_patch<'a>(
        &'a self,
        _request: ExecutionRequest,
        _context: ToolContext,
        _call_id: String,
        _changes: Vec<WorkspaceFileEdit>,
    ) -> BoxFuture<'a, Result<Option<ToolOutput>, ToolError>> {
        Box::pin(async { Ok(None) })
    }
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
    PluginContext,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginContextView {
    pub id: String,
    pub plugin_id: String,
    pub plugin_name: String,
    pub plugin_version: String,
    pub text: String,
    pub consumed_by: Option<String>,
}

impl PluginContextView {
    pub fn consumed(&self) -> bool {
        self.consumed_by.is_some()
    }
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
        duration_ms: Option<u64>,
    },
    Tool {
        id: String,
        call: ToolCallView,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct PersistedThinking {
    #[serde(default)]
    pub thinking: String,
    #[serde(
        rename = "durationMs",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub duration_ms: Option<u64>,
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
    pub plugin_context: Option<PluginContextView>,
    pub rewritten_by: Vec<RewriteInfo>,
    pub original: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RewriteInfo {
    pub plugin_name: String,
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
    pub rewritten_by: Vec<RewriteInfo>,
    pub original: Option<String>,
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
    pub base_estimated: u64,
    pub plugin_injected: u64,
    pub context_window: u64,
    pub model_context_window: u64,
    pub session_context_limit: ContextLimit,
    pub input_budget: u64,
    pub compact_at: u64,
    pub percent: f64,
}

impl ContextUsage {
    pub fn recalculated(
        &self,
        model_context_window: u64,
        max_output_tokens: u64,
        session_context_limit: ContextLimit,
    ) -> Self {
        let budget = ContextBudget::for_session(
            model_context_window,
            max_output_tokens,
            session_context_limit,
        );
        let percent = if budget.context_window > 0 {
            ((self.tokens as f64 / budget.context_window as f64) * 100.0).clamp(0.0, 100.0)
        } else {
            0.0
        };
        Self {
            tokens: self.tokens,
            base_estimated: self.base_estimated,
            plugin_injected: self.plugin_injected,
            context_window: budget.context_window,
            model_context_window,
            session_context_limit,
            input_budget: budget.input_budget,
            compact_at: budget.compact_at,
            percent,
        }
    }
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
        duration_ms: Option<u64>,
    },
    Retry {
        block_prefix: String,
        reply_to: Option<String>,
    },
    RetryScheduled {
        attempt: u32,
        attempts: u32,
        wait_ms: u64,
        error_code: String,
    },
    Rewound {
        entry_id: String,
    },
    Compaction {
        active: bool,
    },
    Tool {
        block_id: String,
        call: ToolCallView,
    },
    Question(QuestionRequest),
    Approval {
        request_id: String,
        request: ApprovalRequest,
    },
    ApprovalResolved {
        request_id: String,
        decision: ApprovalDecision,
    },
    CommandOutput {
        call_id: String,
        stream: CommandStream,
        text: String,
    },
    Patch {
        call_id: String,
        files: Vec<PatchFileView>,
        phase: PatchPhase,
        result: Option<String>,
    },
    Checklist {
        checklist: Checklist,
    },
    Error {
        error: AppError,
    },
    Session {
        file: SessionFile,
        run_id: RunId,
    },
    SessionInfoUpdated {
        name: String,
    },
    PromptDecision(PromptDecisionView),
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
    PluginContextsChanged,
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
    pub thinking_level: Option<Option<providers::ThinkingLevel>>,
    pub session_context_limit: ContextLimit,
    pub parent_file: Option<SessionFile>,
    pub running: bool,
    pub scheduled: bool,
    pub run_id: Option<RunId>,
    pub queue: AgentQueue,
    pub stats: AgentStats,
    pub context_usage: Option<ContextUsage>,
    pub checklist: Option<Checklist>,
    pub readonly: bool,
    pub terminal: Option<RunOutcome>,
    pub prompt_decisions: Vec<PromptDecisionView>,
    pub plugin_session: PluginSessionView,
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

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ModelResolveRequest {
    pub provider_id: String,
    pub model_id: String,
    pub thinking_level: Option<providers::ThinkingLevel>,
    pub protocol: Option<providers::Protocol>,
}

impl ModelResolveRequest {
    pub fn new(provider_id: impl Into<String>, model_id: impl Into<String>) -> Self {
        Self {
            provider_id: provider_id.into(),
            model_id: model_id.into(),
            ..Self::default()
        }
    }

    pub fn with_thinking_level(mut self, thinking_level: providers::ThinkingLevel) -> Self {
        self.thinking_level = Some(thinking_level);
        self
    }

    pub fn with_protocol(mut self, protocol: providers::Protocol) -> Self {
        self.protocol = Some(protocol);
        self
    }
}

pub trait ModelResolver: Send + Sync {
    fn resolve<'a>(
        &'a self,
        request: ModelResolveRequest,
        cancel: CancellationToken,
    ) -> BoxFuture<'a, Result<ModelSelection, AgentError>>;
}

pub trait SessionStore: Send + Sync {
    fn list(
        &self,
        workspace: WorkspaceId,
    ) -> BoxFuture<'_, Result<Vec<SessionListing>, AgentError>>;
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

pub trait ProjectAgentContext: Send + Sync {
    fn freeze<'a>(
        &'a self,
        _session: SessionHandle,
        _message: UserMessage,
        _cancel: CancellationToken,
    ) -> BoxFuture<'a, Result<Option<FrozenProjectContext>, AgentError>> {
        Box::pin(async { Ok(None) })
    }

    fn finish_turn<'a>(
        &'a self,
        _session: SessionHandle,
        _run: RunId,
        _message_id: String,
    ) -> BoxFuture<'a, Result<(), AgentError>> {
        Box::pin(async { Ok(()) })
    }

    fn diagnose_reply<'a>(
        &'a self,
        _session: SessionHandle,
        _text: String,
        _cancel: CancellationToken,
    ) -> BoxFuture<'a, Result<Option<Value>, AgentError>> {
        Box::pin(async { Ok(None) })
    }
}

pub trait AttachmentStore: Send + Sync {
    fn snapshot_media(
        &self,
        workspace: WorkspaceId,
        source: MentionMedia,
        cancel: CancellationToken,
    ) -> BoxFuture<'_, Result<MentionMedia, AgentError>>;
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

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "camelCase")]
pub enum MemoryScope {
    Global,
    #[default]
    Project,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct MemorySummary {
    pub scope: MemoryScope,
    pub id: String,
    pub title: String,
    pub summary: String,
    #[serde(default)]
    pub updated_at: String,
}

impl MemorySummary {
    pub fn new(
        scope: MemoryScope,
        id: impl Into<String>,
        title: impl Into<String>,
        summary: impl Into<String>,
    ) -> Self {
        Self {
            scope,
            id: id.into(),
            title: title.into(),
            summary: summary.into(),
            updated_at: String::new(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct MemoryEntry {
    pub scope: MemoryScope,
    pub id: String,
    pub title: String,
    pub summary: String,
    pub content: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub location: String,
}

impl MemoryEntry {
    pub fn new(
        scope: MemoryScope,
        id: impl Into<String>,
        title: impl Into<String>,
        summary: impl Into<String>,
        content: impl Into<String>,
    ) -> Self {
        Self {
            scope,
            id: id.into(),
            title: title.into(),
            summary: summary.into(),
            content: content.into(),
            tags: Vec::new(),
            updated_at: String::new(),
            version: String::new(),
            location: String::new(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct MemoryWrite {
    pub scope: MemoryScope,
    pub id: String,
    pub title: String,
    pub summary: String,
    pub content: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub expected_version: Option<String>,
}

impl MemoryWrite {
    pub fn new(
        scope: MemoryScope,
        id: impl Into<String>,
        title: impl Into<String>,
        summary: impl Into<String>,
        content: impl Into<String>,
    ) -> Self {
        Self {
            scope,
            id: id.into(),
            title: title.into(),
            summary: summary.into(),
            content: content.into(),
            tags: Vec::new(),
            expected_version: None,
        }
    }

    pub fn with_expected_version(mut self, version: impl Into<String>) -> Self {
        self.expected_version = Some(version.into());
        self
    }
}

pub trait MemoryStore: Send + Sync {
    fn list(
        &self,
        workspace: WorkspaceId,
        scope: Option<MemoryScope>,
        cancel: CancellationToken,
    ) -> BoxFuture<'_, Result<Vec<MemorySummary>, AgentError>>;

    fn get(
        &self,
        workspace: WorkspaceId,
        scope: MemoryScope,
        id: String,
        cancel: CancellationToken,
    ) -> BoxFuture<'_, Result<Option<MemoryEntry>, AgentError>>;

    fn save(
        &self,
        workspace: WorkspaceId,
        write: MemoryWrite,
        cancel: CancellationToken,
    ) -> BoxFuture<'_, Result<MemoryEntry, AgentError>>;

    fn delete(
        &self,
        workspace: WorkspaceId,
        scope: MemoryScope,
        id: String,
        expected_version: String,
        cancel: CancellationToken,
    ) -> BoxFuture<'_, Result<bool, AgentError>>;

    fn search(
        &self,
        workspace: WorkspaceId,
        query: String,
        scope: Option<MemoryScope>,
        limit: usize,
        cancel: CancellationToken,
    ) -> BoxFuture<'_, Result<Vec<MemorySummary>, AgentError>>;
}

pub trait SkillCatalog: Send + Sync {
    fn load(
        &self,
        workspace: WorkspaceId,
        cancel: CancellationToken,
    ) -> BoxFuture<'_, Result<PromptResources, AgentError>>;

    fn read(
        &self,
        _workspace: WorkspaceId,
        _name: String,
        _cancel: CancellationToken,
    ) -> BoxFuture<'_, Result<Option<String>, AgentError>> {
        Box::pin(async { Ok(None) })
    }
}

pub trait TeamCatalog: Send + Sync {
    fn list(
        &self,
        workspace: WorkspaceId,
        cancel: CancellationToken,
    ) -> BoxFuture<'_, Result<Vec<TeamSummary>, AgentError>>;
    fn load(
        &self,
        workspace: WorkspaceId,
        team_id: String,
        cancel: CancellationToken,
    ) -> BoxFuture<'_, Result<TeamDefinition, AgentError>>;
    fn write_resource(
        &self,
        workspace: WorkspaceId,
        team_id: String,
        path: String,
        content: String,
        cancel: CancellationToken,
    ) -> BoxFuture<'_, Result<(), AgentError>>;
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct RemoteTeamRequest {
    pub team: String,
    pub message: String,
    pub task_id: Option<String>,
    pub context_id: Option<String>,
}

impl RemoteTeamRequest {
    pub fn new(team: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            team: team.into(),
            message: message.into(),
            ..Self::default()
        }
    }

    pub fn with_task_id(mut self, task_id: impl Into<String>) -> Self {
        self.task_id = Some(task_id.into());
        self
    }

    pub fn with_context_id(mut self, context_id: impl Into<String>) -> Self {
        self.context_id = Some(context_id.into());
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum RemoteTeamReply {
    Completed {
        text: String,
        usage: Option<providers::TokenUsage>,
    },
    InputRequired {
        task_id: String,
        context_id: Option<String>,
        question: String,
    },
    Failed {
        code: String,
    },
}

pub trait RemoteTeamPort: Send + Sync {
    fn send<'a>(
        &'a self,
        request: RemoteTeamRequest,
        cancel: CancellationToken,
    ) -> BoxFuture<'a, Result<RemoteTeamReply, AgentError>>;
}

#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct TemporaryOptions {
    pub workspace: Option<WorkspaceId>,
    pub system_prompt: Option<String>,
    pub tools: Vec<String>,
    pub client_tools: Vec<ToolDefinition>,
}

impl TemporaryOptions {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_workspace(mut self, workspace: WorkspaceId) -> Self {
        self.workspace = Some(workspace);
        self
    }

    pub fn with_system_prompt(mut self, system_prompt: impl Into<String>) -> Self {
        self.system_prompt = Some(system_prompt.into());
        self
    }

    pub fn with_tools(mut self, tools: Vec<String>) -> Self {
        self.tools = tools;
        self
    }

    pub fn with_client_tools(mut self, client_tools: Vec<ToolDefinition>) -> Self {
        self.client_tools = client_tools;
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct TemporaryHandle {
    id: String,
}

impl TemporaryHandle {
    pub(crate) fn from_id(id: impl Into<String>) -> Self {
        Self { id: id.into() }
    }

    pub fn id(&self) -> &str {
        &self.id
    }
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct TemporaryRun {
    pub prompt: String,
    pub images: Vec<providers::MediaInput>,
    pub provider_id: String,
    pub model_id: String,
    pub thinking_level: Option<providers::ThinkingLevel>,
    pub include_tool_results: bool,
    pub compaction: bool,
}

impl TemporaryRun {
    pub fn new(
        prompt: impl Into<String>,
        provider_id: impl Into<String>,
        model_id: impl Into<String>,
    ) -> Self {
        Self {
            prompt: prompt.into(),
            provider_id: provider_id.into(),
            model_id: model_id.into(),
            ..Self::default()
        }
    }

    pub fn with_images(mut self, images: Vec<providers::MediaInput>) -> Self {
        self.images = images;
        self
    }

    pub fn with_thinking_level(mut self, thinking_level: providers::ThinkingLevel) -> Self {
        self.thinking_level = Some(thinking_level);
        self
    }

    pub fn with_include_tool_results(mut self, include_tool_results: bool) -> Self {
        self.include_tool_results = include_tool_results;
        self
    }

    pub fn with_compaction(mut self, compaction: bool) -> Self {
        self.compaction = compaction;
        self
    }
}

impl Default for TemporaryRun {
    fn default() -> Self {
        Self {
            prompt: String::new(),
            images: Vec::new(),
            provider_id: String::new(),
            model_id: String::new(),
            thinking_level: None,
            include_tool_results: true,
            compaction: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TemporaryControl {
    Pause,
    Resume,
    Stop,
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TemporaryStatus {
    Idle,
    Running,
    Pausing,
    Paused,
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum ClientToolResult {
    Completed(ToolOutput),
    Partial(ToolOutput),
    Failed(String),
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct TemporaryToolResult {
    pub id: String,
    pub name: String,
    pub output: ToolOutput,
}

impl TemporaryToolResult {
    pub fn new(id: impl Into<String>, name: impl Into<String>, output: ToolOutput) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            output,
        }
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum TemporaryEvent {
    ClientTool {
        call_id: String,
        tool_call_id: String,
        name: String,
        arguments: Value,
    },
    ToolResult(TemporaryToolResult),
    Status(TemporaryStatus),
    Completed {
        text: String,
        tool_results: Vec<TemporaryToolResult>,
    },
    Error {
        error: AppError,
    },
}

#[non_exhaustive]
pub struct TemporaryEvents {
    pub(crate) events: BoxStream<'static, TemporaryEvent>,
}

impl TemporaryEvents {
    pub async fn next(&mut self) -> Option<TemporaryEvent> {
        self.events.next().await
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginPromptSnapshotRecord {
    pub sha256: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginContributionRecord {
    pub plugin_id: String,
    #[serde(default)]
    pub plugin_name: String,
    pub plugin_version: String,
    pub package_digest: String,
    pub kind: String,
    pub name: String,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginPromptDropRecord {
    pub plugin_id: String,
    pub plugin_name: String,
    pub reason: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PluginSessionView {
    pub participants: Vec<PluginSessionParticipant>,
    pub replace_all: Option<PluginSessionParticipant>,
    pub dropped: Vec<PluginPromptDropView>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginSessionParticipant {
    pub plugin_id: String,
    pub plugin_name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginPromptDropView {
    pub plugin_id: String,
    pub plugin_name: String,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuditRoot(PathBuf);

impl AuditRoot {
    pub fn new(path: PathBuf) -> Self {
        Self(path)
    }

    pub fn as_path(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for AuditRoot {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

#[derive(Clone)]
pub struct AgentDependencies {
    pub model: Arc<dyn ModelStream>,
    pub model_resolver: Arc<dyn ModelResolver>,
    pub sessions: Arc<dyn SessionStore>,
    pub attachments: Arc<dyn AttachmentStore>,
    pub questions: Arc<dyn QuestionSink>,
    pub skills: Arc<dyn SkillCatalog>,
    pub teams: Arc<dyn TeamCatalog>,
    pub remote_teams: Arc<dyn RemoteTeamPort>,
    pub admission: Arc<dyn RunAdmission>,
    pub automations: Arc<dyn AutomationStore>,
    pub clock: Arc<dyn Clock>,
    pub tool_provider: Arc<dyn ToolProvider>,
    pub environment: HostEnvironment,
    execution_host: Option<Arc<dyn ExecutionHost>>,
    project_context: Option<Arc<dyn ProjectAgentContext>>,
    memory_store: Option<Arc<dyn MemoryStore>>,
    audit_root: Option<AuditRoot>,
    extensions: Arc<dyn crate::extensions::AgentExtensions>,
    event_capacity: usize,
    max_request_image_bytes: u64,
    max_system_prompt_chars: usize,
}

impl AgentDependencies {
    #[expect(
        clippy::too_many_arguments,
        reason = "dependency injection constructor"
    )]
    pub fn new(
        model: Arc<dyn ModelStream>,
        model_resolver: Arc<dyn ModelResolver>,
        sessions: Arc<dyn SessionStore>,
        attachments: Arc<dyn AttachmentStore>,
        questions: Arc<dyn QuestionSink>,
        skills: Arc<dyn SkillCatalog>,
        teams: Arc<dyn TeamCatalog>,
        remote_teams: Arc<dyn RemoteTeamPort>,
        admission: Arc<dyn RunAdmission>,
        automations: Arc<dyn AutomationStore>,
        clock: Arc<dyn Clock>,
        tool_provider: Arc<dyn ToolProvider>,
    ) -> Self {
        Self {
            model,
            model_resolver,
            sessions,
            attachments,
            questions,
            skills,
            teams,
            remote_teams,
            admission,
            automations,
            clock,
            tool_provider,
            environment: HostEnvironment::default(),
            execution_host: None,
            project_context: None,
            memory_store: None,
            audit_root: None,
            extensions: Arc::new(crate::extensions::NoExtensions),
            event_capacity: DEFAULT_EVENT_CAPACITY,
            max_request_image_bytes: DEFAULT_MAX_REQUEST_IMAGE_BYTES,
            max_system_prompt_chars: DEFAULT_MAX_SYSTEM_PROMPT_CHARS_V15,
        }
    }

    pub fn with_environment(mut self, environment: HostEnvironment) -> Self {
        self.environment = environment;
        self
    }

    pub fn with_execution_host(mut self, execution_host: Arc<dyn ExecutionHost>) -> Self {
        self.execution_host = Some(execution_host);
        self
    }

    pub fn execution_host(&self) -> Option<&Arc<dyn ExecutionHost>> {
        self.execution_host.as_ref()
    }

    pub fn with_project_context(mut self, project_context: Arc<dyn ProjectAgentContext>) -> Self {
        self.project_context = Some(project_context);
        self
    }

    pub fn project_context(&self) -> Option<&Arc<dyn ProjectAgentContext>> {
        self.project_context.as_ref()
    }

    pub fn with_memory_store(mut self, memory_store: Arc<dyn MemoryStore>) -> Self {
        self.memory_store = Some(memory_store);
        self
    }

    pub fn memory_store(&self) -> Option<&Arc<dyn MemoryStore>> {
        self.memory_store.as_ref()
    }

    pub fn with_audit_root(mut self, root: impl Into<PathBuf>) -> Self {
        self.audit_root = Some(AuditRoot::new(root.into()));
        self
    }

    pub fn audit_root(&self) -> Option<&AuditRoot> {
        self.audit_root.as_ref()
    }

    pub fn with_extensions(
        mut self,
        extensions: Arc<dyn crate::extensions::AgentExtensions>,
    ) -> Self {
        self.extensions = extensions;
        self
    }

    pub(crate) fn extensions(&self) -> &Arc<dyn crate::extensions::AgentExtensions> {
        &self.extensions
    }

    pub fn with_event_capacity(mut self, capacity: usize) -> Self {
        self.event_capacity = capacity.max(1);
        self
    }

    pub fn event_capacity(&self) -> usize {
        self.event_capacity
    }

    pub fn with_max_request_image_bytes(mut self, bytes: u64) -> Self {
        self.max_request_image_bytes = bytes.max(1);
        self
    }

    pub fn max_request_image_bytes(&self) -> u64 {
        self.max_request_image_bytes
    }

    pub fn with_max_system_prompt_chars(mut self, chars: usize) -> Self {
        self.max_system_prompt_chars = chars.max(MIN_SYSTEM_PROMPT_CHARS_V15);
        self
    }

    pub fn max_system_prompt_chars(&self) -> usize {
        self.max_system_prompt_chars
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
    #[error("maximum turn limit reached")]
    TurnLimitReached,
    #[error("repeated failing tool loop detected")]
    ToolLoopDetected,
    #[error("compaction failed")]
    CompactionFailed,
    #[error("reasoning effort is not supported")]
    UnsupportedReasoningEffort,
    #[error("mention is invalid")]
    MentionInvalid,
    #[error("nothing to compact")]
    NothingToCompact,
    #[error("sandbox is unavailable")]
    SandboxUnavailable,
    #[error("approval request is invalid")]
    ApprovalInvalid,
    #[error("fork point is invalid")]
    ForkPointInvalid,
    #[error("plugin {plugin_name} rejected the message: {reason}")]
    PluginRejected {
        plugin_id: String,
        plugin_name: String,
        reason: String,
    },
    #[error("plugin {plugin_name} blocked the request")]
    PluginBlocked {
        plugin_id: String,
        plugin_name: String,
    },
    #[error("assistant stream aborted by plugin {plugin_name}: {reason}")]
    AssistantAborted {
        plugin_id: String,
        plugin_name: String,
        reason: String,
    },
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
            Self::TurnLimitReached => "agent.turn_limit_reached",
            Self::ToolLoopDetected => "agent.tool_loop_detected",
            Self::CompactionFailed => "agent.compaction_failed",
            Self::UnsupportedReasoningEffort => "agent.unsupported_reasoning_effort",
            Self::MentionInvalid => "agent.mention_invalid",
            Self::NothingToCompact => "agent.nothing_to_compact",
            Self::SandboxUnavailable => "agent.sandbox_unavailable",
            Self::ApprovalInvalid => "agent.approval_invalid",
            Self::ForkPointInvalid => "agent.fork_point_invalid",
            Self::PluginRejected { .. } => "agent.plugin_rejected",
            Self::PluginBlocked { .. } => "agent.plugin_blocked",
            Self::AssistantAborted { .. } => "agent.assistant_aborted",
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
            if let Some(message) = AppError::from(provider.clone()).external_message() {
                builder = builder.external_message(message.as_str());
            }
        }
        if let AgentError::PluginRejected {
            plugin_name, reason, ..
        } = &error
        {
            builder = builder
                .param("plugin_name", plugin_name.as_str())
                .param("reason", reason.as_str());
        }
        if let AgentError::PluginBlocked { plugin_name, .. } = &error {
            builder = builder.param("plugin_name", plugin_name.as_str());
        }
        if let AgentError::AssistantAborted {
            plugin_name, reason, ..
        } = &error
        {
            builder = builder
                .param("plugin_name", plugin_name.as_str())
                .param("reason", reason.as_str());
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
            AgentError::TurnLimitReached,
            AgentError::ToolLoopDetected,
            AgentError::CompactionFailed,
            AgentError::UnsupportedReasoningEffort,
            AgentError::MentionInvalid,
            AgentError::NothingToCompact,
            AgentError::ForkPointInvalid,
            AgentError::PluginRejected {
                plugin_id: "acme".to_owned(),
                plugin_name: "Acme".to_owned(),
                reason: "x".to_owned(),
            },
            AgentError::PluginBlocked {
                plugin_id: "acme".to_owned(),
                plugin_name: "Acme".to_owned(),
            },
            AgentError::AssistantAborted {
                plugin_id: "acme".to_owned(),
                plugin_name: "Acme".to_owned(),
                reason: "x".to_owned(),
            },
        ];
        for error in errors {
            let code = error.code();
            assert!(types::ErrorCode::parse(code).is_ok(), "{error}");
            let app_error: AppError = error.into();
            assert_eq!(app_error.code().as_str(), code);
        }
    }

    #[test]
    fn plugin_rejected_reason_survives_app_error_param_limit() {
        let reason = "r".repeat(500);
        let error: AppError = AgentError::PluginRejected {
            plugin_id: "acme".to_owned(),
            plugin_name: "Acme".to_owned(),
            reason: reason.clone(),
        }
        .into();
        assert_eq!(
            error.params().get("reason"),
            Some(&types::ParamValue::Text(reason))
        );
    }

    #[test]
    fn assistant_aborted_maps_plugin_and_reason_params() {
        let error: AppError = AgentError::AssistantAborted {
            plugin_id: "acme".to_owned(),
            plugin_name: "Acme".to_owned(),
            reason: "policy".to_owned(),
        }
        .into();
        assert_eq!(error.code().as_str(), "agent.assistant_aborted");
        assert_eq!(
            error.params().get("plugin_name"),
            Some(&types::ParamValue::Text("Acme".to_owned()))
        );
        assert_eq!(
            error.params().get("reason"),
            Some(&types::ParamValue::Text("policy".to_owned()))
        );
    }

    #[test]
    fn provider_errors_keep_sanitized_external_messages_through_agent_errors() {
        let error = AgentError::Provider(providers::ProviderError::bad_response(
            "invalid model: gpt-5",
        ));
        let app: AppError = error.into();
        assert!(
            app.causes()
                .iter()
                .any(|cause| cause.as_str() == "providers.bad_response")
        );
        assert_eq!(
            app.external_message().map(|message| message.as_str()),
            Some("invalid model: gpt-5")
        );

        let control = AgentError::Provider(providers::ProviderError::bad_response(
            "rejected\u{0007} request",
        ));
        let app: AppError = control.into();
        assert_eq!(
            app.external_message().map(|message| message.as_str()),
            Some("rejected request")
        );

        let blank = AgentError::Provider(providers::ProviderError::bad_response("   "));
        let app: AppError = blank.into();
        assert!(app.external_message().is_none());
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

    #[test]
    fn new_error_codes_match_the_contract() {
        assert_eq!(
            AgentError::UnsupportedReasoningEffort.code(),
            "agent.unsupported_reasoning_effort"
        );
        assert_eq!(AgentError::MentionInvalid.code(), "agent.mention_invalid");
        assert_eq!(
            AgentError::NothingToCompact.code(),
            "agent.nothing_to_compact"
        );
        assert_eq!(
            AgentError::PluginRejected {
                plugin_id: "acme".to_owned(),
                plugin_name: "Acme".to_owned(),
                reason: "x".to_owned(),
            }
            .code(),
            "agent.plugin_rejected"
        );
        assert_eq!(
            AgentError::PluginBlocked {
                plugin_id: "acme".to_owned(),
                plugin_name: "Acme".to_owned(),
            }
            .code(),
            "agent.plugin_blocked"
        );
        assert_eq!(
            AgentError::AssistantAborted {
                plugin_id: "acme".to_owned(),
                plugin_name: "Acme".to_owned(),
                reason: "x".to_owned(),
            }
            .code(),
            "agent.assistant_aborted"
        );
    }

    #[test]
    fn plugin_tool_arguments_preview_is_pretty_and_capped_at_four_kib() {
        let pretty = plugin_tool_arguments_preview(&json!({"b": 1, "a": [true, null]}));
        assert!(pretty.contains('\n'));
        assert!(pretty.contains("\"a\""));
        let large = plugin_tool_arguments_preview(&json!({"text": "中".repeat(5_000)}));
        assert!(large.len() <= 4096);
        assert!(large.is_char_boundary(large.len()));
    }

    #[test]
    fn tool_requests_carry_scope_and_identity() {
        let workspace = WorkspaceId::parse("/tmp/project").unwrap();
        let run_id = RunId::new();
        let file = SessionFile::parse("session.jsonl").unwrap();
        let request = ToolRequest::new(workspace.clone(), run_id.clone(), ToolScope::Child)
            .with_session(file.clone())
            .with_team_member("director");
        assert_eq!(request.workspace, workspace);
        assert_eq!(request.run_id, run_id);
        assert_eq!(request.session, Some(file));
        assert_eq!(request.scope, ToolScope::Child);
        assert_eq!(request.team_member.as_deref(), Some("director"));
        for scope in [
            ToolScope::Main,
            ToolScope::Child,
            ToolScope::Scheduled,
            ToolScope::Temporary,
            ToolScope::PromptHelp,
        ] {
            assert_eq!(
                ToolRequest::new(workspace.clone(), run_id.clone(), scope).scope,
                scope
            );
        }
    }

    #[test]
    fn prompt_help_session_files_validate_node_ids() {
        let file = SessionFile::prompt_help("shot_02-a").expect("valid prompt help file");
        assert_eq!(file.as_str(), "prompt-help-shot_02-a.jsonl");
        assert_eq!(file.prompt_help_node(), Some("shot_02-a"));

        let longest = "a".repeat(64);
        let file = SessionFile::prompt_help(&longest).expect("64 node id characters");
        assert_eq!(file.prompt_help_node(), Some(longest.as_str()));

        assert!(SessionFile::prompt_help("").is_err());
        assert!(SessionFile::prompt_help(&"a".repeat(65)).is_err());
        assert!(SessionFile::prompt_help("Shot").is_err());
        assert!(SessionFile::prompt_help("shot/02").is_err());
        assert!(SessionFile::prompt_help("shot.02").is_err());
        assert_eq!(SessionFile::new().prompt_help_node(), None);
        assert_eq!(
            SessionFile::parse("prompt-help-.jsonl")
                .expect("parse accepts generic stems")
                .prompt_help_node(),
            None
        );
    }

    #[test]
    fn team_definitions_round_trip_team_json_shape() {
        let source = json!({
            "name": "storyboardTeam",
            "displayName": "Storyboard Team",
            "description": "Plans storyboards",
            "version": "2.0.0",
            "author": "Openflow",
            "entry": "director",
            "members": {
                "director": {
                    "description": "Leads the team",
                    "instructions": "members/director.md",
                    "delegates": ["writer", "reviewer"],
                    "tools": ["read", "ls"],
                    "skills": ["storyboard"],
                    "knowledge": ["continuity.md"]
                }
            }
        });
        let definition: TeamDefinition = serde_json::from_value(source.clone()).unwrap();
        assert_eq!(definition.entry, "director");
        assert_eq!(definition.display_name, "Storyboard Team");
        assert_eq!(definition.extra.get("author"), Some(&json!("Openflow")));
        let director = definition.members.get("director").unwrap();
        assert_eq!(director.instructions, "members/director.md");
        assert_eq!(director.delegates, vec!["writer", "reviewer"]);
        assert_eq!(
            director.tools,
            Some(vec!["read".to_owned(), "ls".to_owned()])
        );
        assert_eq!(director.skills, vec!["storyboard"]);
        assert_eq!(director.knowledge, vec!["continuity.md"]);
        let encoded = serde_json::to_value(&definition).unwrap();
        let decoded: TeamDefinition = serde_json::from_value(encoded).unwrap();
        assert_eq!(decoded, definition);
    }
    #[test]
    fn approval_errors_have_stable_codes() {
        assert_eq!(
            AgentError::SandboxUnavailable.code(),
            "agent.sandbox_unavailable"
        );
        assert_eq!(AgentError::ApprovalInvalid.code(), "agent.approval_invalid");
    }

    #[test]
    fn question_sink_defaults_to_denied() {
        struct DeniedSink;

        impl QuestionSink for DeniedSink {
            fn ask(
                &self,
                _request: QuestionRequest,
                _cancel: CancellationToken,
            ) -> BoxFuture<'_, Result<QuestionAnswer, AgentError>> {
                Box::pin(async { Ok(QuestionAnswer::default()) })
            }
        }

        let decision = futures::executor::block_on(DeniedSink.approve(
            ApprovalRequest::Command(CommandApproval::new("call", vec!["cat".to_owned()], "/tmp")),
            CancellationToken::new(),
        ))
        .unwrap();
        assert_eq!(decision, ApprovalDecision::Denied);
    }

    #[test]
    fn checklist_round_trips() {
        let checklist = Checklist {
            explanation: Some("working".to_owned()),
            items: vec![
                ChecklistItem::new("read", ChecklistStatus::Completed),
                ChecklistItem::new("write", ChecklistStatus::InProgress),
            ],
        };
        let encoded = serde_json::to_value(&checklist).unwrap();
        let decoded: Checklist = serde_json::from_value(encoded).unwrap();
        assert_eq!(decoded, checklist);
    }

    #[test]
    fn context_limits_resolve_against_the_model_window() {
        assert_eq!(ContextLimit::Auto.effective_window(0), AUTO_CONTEXT_LIMIT);
        assert_eq!(ContextLimit::Auto.effective_window(1_000_000), 400_000);
        assert_eq!(ContextLimit::Auto.effective_window(200_000), 200_000);
        assert_eq!(
            ContextLimit::ModelMax.effective_window(0),
            AUTO_CONTEXT_LIMIT
        );
        assert_eq!(
            ContextLimit::ModelMax.effective_window(1_000_000),
            1_000_000
        );
        assert_eq!(
            ContextLimit::Custom(4_000).effective_window(0),
            MIN_SESSION_CONTEXT_LIMIT
        );
        assert_eq!(ContextLimit::Custom(64_000).effective_window(0), 64_000);
        assert_eq!(
            ContextLimit::Custom(64_000).effective_window(100_000),
            64_000
        );
        assert_eq!(
            ContextLimit::Custom(200_000).effective_window(100_000),
            100_000
        );
        assert_eq!(ContextLimit::default(), ContextLimit::Auto);
    }

    #[test]
    fn budget_output_cap_and_usage_recalculation_preserve_base_fields() {
        let budget = ContextBudget::new(100_000, 4_096);
        let reduced = budget.with_max_output_tokens(2_048);
        assert_eq!(reduced.max_output_tokens, 2_048);
        assert_eq!(reduced.context_window, budget.context_window);
        assert_eq!(reduced.output_floor, budget.output_floor);
        assert_eq!(reduced.buffer, budget.buffer);
        assert_eq!(reduced.input_budget, budget.input_budget);
        assert_eq!(reduced.compact_at, budget.compact_at);
        assert_eq!(reduced.prune_at, budget.prune_at);
        assert_eq!(budget.with_max_output_tokens(8_000).max_output_tokens, 4_096);
        assert_eq!(budget.with_max_output_tokens(0).max_output_tokens, 1);
        let usage = ContextUsage {
            tokens: 10_000,
            base_estimated: 8_000,
            plugin_injected: 2_000,
            context_window: 100_000,
            model_context_window: 100_000,
            session_context_limit: ContextLimit::Auto,
            input_budget: 75_000,
            compact_at: 65_000,
            percent: 10.0,
        };
        let recalculated = usage.recalculated(100_000, 8_000, ContextLimit::Auto);
        assert_eq!(recalculated.base_estimated, 8_000);
        assert_eq!(recalculated.plugin_injected, 2_000);
        assert_eq!(recalculated.percent, 10.0);
    }
}
