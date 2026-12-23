use std::collections::{HashMap, HashSet};
use std::fmt;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::contracts::ContextBudget;
use crate::extensions::{
    ContextPositionV15, InsertPositionV15, InsertRoleV15, MessageOriginV15,
    ModelParameterDescriptorV15, ModelParameterKindV15, ModelParameterValueV15,
    ParameterValueV15, PluginRequestHookMeta, RequestEditV15, RequestExtensionV15,
    RequestMessageInfoV15, RequestOverlayV15, RequestRoleV15, RequestToolInfoV15,
    RequestToolSetV15,
};
use crate::plugin_audit::{AuditInsertedMessage, AuditOverlayEdit};

pub(crate) const MAX_PLUGIN_CONTEXT_BYTES: usize = 8 * 1024;
pub(crate) const MAX_TOTAL_CONTEXT_BYTES: usize = 32 * 1024;
pub(crate) const MAX_CONTEXT_ID_CHARS: usize = 64;
pub(crate) const MAX_CONTEXT_LABEL_CHARS: usize = 200;

pub(crate) const MAX_OVERLAY_EDITS: usize = 64;
pub(crate) const MAX_OVERLAY_INSERTS: usize = 16;
pub(crate) const MAX_OVERLAY_REPLACE_OR_INSERT_BYTES: usize = 32 * 1024;
pub(crate) const MAX_OVERLAY_APPEND_BYTES: usize = 8 * 1024;
pub(crate) const MAX_OVERLAY_ADDED_BYTES: usize = 64 * 1024;
pub(crate) const MAX_OVERLAY_ONLY_TOOLS: usize = 32;

pub(crate) const MISSING_TOOL_RESULT_TEXT: &str = "The tool call result was not saved: the execution outcome is unknown (it may have been interrupted). Do not assume the call succeeded, and do not retry automatically.";

pub(crate) const REPAIR_RELOCATED_INSERT: &str = "relocated_insert_after_tool_results";
pub(crate) const REPAIR_MISSING_TOOL_RESULT: &str = "missing_tool_result_synthesized";
pub(crate) const REPAIR_ORPHAN_TOOL_RESULT: &str = "orphan_tool_result_removed";

pub(crate) const PARAM_THINKING: &str = "thinking";
pub(crate) const PARAM_MAX_OUTPUT_TOKENS: &str = "max_output_tokens";

const PLUGIN_CONTEXT_OPEN: &str = "<plugin_context ";
const PLUGIN_CONTEXT_CLOSE: &str = "\n</plugin_context>";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum BlockOrigin {
    UserBody,
    HostAttachment,
    HostMention,
    ProjectData,
    PluginContext { plugin_id: String },
    HostNote,
    AssistantText,
    AssistantThinking,
    AssistantToolCall,
    ToolResult,
    InsertedText,
}

fn block_origin_name(origin: &BlockOrigin) -> String {
    match origin {
        BlockOrigin::UserBody => "user_body".to_owned(),
        BlockOrigin::HostAttachment => "host_attachment".to_owned(),
        BlockOrigin::HostMention => "host_mention".to_owned(),
        BlockOrigin::ProjectData => "project_data".to_owned(),
        BlockOrigin::PluginContext { plugin_id } => format!("plugin_context:{plugin_id}"),
        BlockOrigin::HostNote => "host_note".to_owned(),
        BlockOrigin::AssistantText => "assistant_text".to_owned(),
        BlockOrigin::AssistantThinking => "assistant_thinking".to_owned(),
        BlockOrigin::AssistantToolCall => "assistant_tool_call".to_owned(),
        BlockOrigin::ToolResult => "tool_result".to_owned(),
        BlockOrigin::InsertedText => "inserted_text".to_owned(),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ViewBlock {
    pub origin: BlockOrigin,
    pub merge_with_prev_text: bool,
    pub content: providers::MessageBlock,
}

impl ViewBlock {
    pub(crate) fn text(origin: BlockOrigin, text: impl Into<String>) -> Self {
        Self {
            origin,
            merge_with_prev_text: false,
            content: providers::MessageBlock::text(text),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ViewMessage {
    pub id: String,
    pub role: RequestRoleV15,
    pub origin: MessageOriginV15,
    pub source_plugin: Option<String>,
    pub plugin_context_sources: Vec<String>,
    pub blocks: Vec<ViewBlock>,
}

impl ViewMessage {
    pub(crate) fn new(
        id: impl Into<String>,
        role: RequestRoleV15,
        origin: MessageOriginV15,
    ) -> Self {
        Self {
            id: id.into(),
            role,
            origin,
            source_plugin: None,
            plugin_context_sources: Vec::new(),
            blocks: Vec::new(),
        }
    }

    pub(crate) fn with_block(mut self, block: ViewBlock) -> Self {
        self.blocks.push(block);
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AppliedContextBlock {
    pub id: String,
    pub plugin_id: String,
    pub position: ContextPositionV15,
    pub label: String,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RequestView {
    pub messages: Vec<ViewMessage>,
    pub tools: Vec<providers::ToolDefinition>,
    pub system_suffixes: Vec<AppliedContextBlock>,
    pub pre_messages: Vec<ViewMessage>,
    pub post_messages: Vec<ViewMessage>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum OverlayError {
    Invalid(String),
}

impl OverlayError {
    fn invalid(message: impl Into<String>) -> Self {
        Self::Invalid(message.into())
    }
}

impl fmt::Display for OverlayError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for OverlayError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ParamError {
    Invalid(String),
}

impl ParamError {
    fn invalid(message: impl Into<String>) -> Self {
        Self::Invalid(message.into())
    }
}

impl fmt::Display for ParamError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for ParamError {}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct OverlayAuditOutcome {
    pub submitted: bool,
    pub applied: bool,
    pub reason: Option<String>,
    pub edits: Vec<AuditOverlayEdit>,
    pub inserted_ids: Vec<AuditInsertedMessage>,
    pub tools_before: Vec<String>,
    pub tools_after: Vec<String>,
    pub drop_tool_messages: bool,
    pub repairs: Vec<String>,
    pub base_sha256: Option<String>,
    pub effective_sha256: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ParamAuditOutcome {
    pub submitted: bool,
    pub applied: bool,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ParameterAuditRecord {
    pub id: String,
    pub requested_value: Value,
    pub effective_value: Value,
    pub clamped: bool,
    pub applied: bool,
    pub reason: Option<String>,
}

pub(crate) type ParamAuditRecord = ParameterAuditRecord;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ModelParameterResult {
    pub thinking: Option<providers::ThinkingLevel>,
    pub max_output_tokens: Option<u64>,
    pub audits: Vec<ParameterAuditRecord>,
}

impl ModelParameterResult {
    pub(crate) fn effective(&self) -> (Option<providers::ThinkingLevel>, Option<u64>) {
        (self.thinking, self.max_output_tokens)
    }

    pub(crate) fn snapshot_value(&self) -> Value {
        parameters_snapshot_value(self.thinking, self.max_output_tokens)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct PluginExtensionOutcome {
    pub contexts: Vec<AppliedContextBlock>,
    pub authorized_parameters: Vec<ModelParameterValueV15>,
    pub parameter_audit: ParamAuditOutcome,
    pub overlay_audit: OverlayAuditOutcome,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RequestSnapshot {
    pub body: Value,
    pub sha256: String,
}

pub(crate) trait SnapshotParameters {
    fn snapshot_parameters(&self) -> Value;
}

impl SnapshotParameters for Value {
    fn snapshot_parameters(&self) -> Value {
        self.clone()
    }
}

impl SnapshotParameters for ModelParameterResult {
    fn snapshot_parameters(&self) -> Value {
        self.snapshot_value()
    }
}

impl SnapshotParameters for (Option<providers::ThinkingLevel>, Option<u64>) {
    fn snapshot_parameters(&self) -> Value {
        parameters_snapshot_value(self.0, self.1)
    }
}

fn parameters_snapshot_value(
    thinking: Option<providers::ThinkingLevel>,
    max_output_tokens: Option<u64>,
) -> Value {
    json!({
        "thinking": thinking.map(|level| level.as_str()),
        "max_output_tokens": max_output_tokens,
    })
}

fn role_name(role: RequestRoleV15) -> &'static str {
    match role {
        RequestRoleV15::User => "user",
        RequestRoleV15::Assistant => "assistant",
        RequestRoleV15::Tool => "tool",
        RequestRoleV15::Context => "context",
    }
}

fn origin_name(origin: MessageOriginV15) -> &'static str {
    match origin {
        MessageOriginV15::Conversation => "conversation",
        MessageOriginV15::HostGenerated => "host_generated",
        MessageOriginV15::PluginContext => "plugin_context",
        MessageOriginV15::PluginInserted => "plugin_inserted",
    }
}

fn insert_role_name(role: InsertRoleV15) -> &'static str {
    match role {
        InsertRoleV15::User => "user",
        InsertRoleV15::Assistant => "assistant",
        InsertRoleV15::Context => "context",
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn escape_xml_attr(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            _ => escaped.push(character),
        }
    }
    escaped
}

fn render_plugin_context(plugin_id: &str, label: &str, text: &str) -> String {
    format!(
        "<plugin_context plugin=\"{}\" label=\"{}\">\n{}\n</plugin_context>",
        escape_xml_attr(plugin_id),
        escape_xml_attr(label),
        text
    )
}

fn unwrap_plugin_context(text: &str) -> Option<&str> {
    if !text.starts_with(PLUGIN_CONTEXT_OPEN) || !text.ends_with(PLUGIN_CONTEXT_CLOSE) {
        return None;
    }
    let rest = &text[PLUGIN_CONTEXT_OPEN.len()..];
    let header_end = rest.find(">\n")?;
    let start = PLUGIN_CONTEXT_OPEN.len() + header_end + 2;
    let end = text.len().saturating_sub(PLUGIN_CONTEXT_CLOSE.len());
    if start > end {
        return None;
    }
    Some(&text[start..end])
}

fn message_visible_text(message: &ViewMessage) -> String {
    let mut text = String::new();
    for block in &message.blocks {
        match &block.content {
            providers::MessageBlock::Text(value) => {
                if message.role == RequestRoleV15::Context {
                    text.push_str(unwrap_plugin_context(value).unwrap_or(value));
                } else {
                    text.push_str(value);
                }
            }
            providers::MessageBlock::ToolResult { text: value, .. } => text.push_str(value),
            _ => {}
        }
    }
    text
}

fn context_message_raw_bytes(message: &ViewMessage) -> usize {
    message
        .blocks
        .iter()
        .map(|block| match &block.content {
            providers::MessageBlock::Text(text) => {
                unwrap_plugin_context(text).unwrap_or(text).len()
            }
            providers::MessageBlock::ToolResult { text, .. } => text.len(),
            _ => 0,
        })
        .sum()
}

fn push_unique(values: &mut Vec<String>, value: String) {
    if !values.contains(&value) {
        values.push(value);
    }
}

fn default_block_origin(role: RequestRoleV15, block: &providers::MessageBlock) -> BlockOrigin {
    match block {
        providers::MessageBlock::Text(_) => match role {
            RequestRoleV15::User => BlockOrigin::UserBody,
            RequestRoleV15::Assistant => BlockOrigin::AssistantText,
            RequestRoleV15::Context => BlockOrigin::InsertedText,
            RequestRoleV15::Tool => BlockOrigin::HostNote,
        },
        providers::MessageBlock::ToolCall { .. } => BlockOrigin::AssistantToolCall,
        providers::MessageBlock::ToolResult { .. } => BlockOrigin::ToolResult,
        providers::MessageBlock::Thinking { .. } => BlockOrigin::AssistantThinking,
        providers::MessageBlock::Image { .. }
        | providers::MessageBlock::Video { .. }
        | providers::MessageBlock::Document { .. } => BlockOrigin::HostAttachment,
        _ => BlockOrigin::HostNote,
    }
}

impl RequestView {
    pub(crate) fn new(
        messages: Vec<ViewMessage>,
        tools: Vec<providers::ToolDefinition>,
    ) -> Self {
        Self {
            messages,
            tools,
            system_suffixes: Vec::new(),
            pre_messages: Vec::new(),
            post_messages: Vec::new(),
        }
    }

    pub(crate) fn from_messages(messages: Vec<providers::Message>) -> Self {
        let view_messages = messages
            .into_iter()
            .enumerate()
            .map(|(index, message)| {
                let role = match message.role {
                    providers::MessageRole::User => RequestRoleV15::User,
                    providers::MessageRole::Assistant => RequestRoleV15::Assistant,
                    providers::MessageRole::Tool => RequestRoleV15::Tool,
                    _ => RequestRoleV15::User,
                };
                let blocks = message
                    .blocks
                    .into_iter()
                    .map(|content| ViewBlock {
                        origin: default_block_origin(role, &content),
                        merge_with_prev_text: false,
                        content,
                    })
                    .collect();
                ViewMessage {
                    id: format!("host:message:{index}"),
                    role,
                    origin: MessageOriginV15::Conversation,
                    source_plugin: None,
                    plugin_context_sources: Vec::new(),
                    blocks,
                }
            })
            .collect();
        Self::new(view_messages, Vec::new())
    }

    pub(crate) fn with_tools(mut self, tools: Vec<providers::ToolDefinition>) -> Self {
        self.tools = tools;
        self
    }

    pub(crate) fn project_messages(&self) -> Vec<providers::Message> {
        let mut projected = Vec::with_capacity(
            self.pre_messages.len() + self.messages.len() + self.post_messages.len(),
        );
        for message in self
            .pre_messages
            .iter()
            .chain(self.messages.iter())
            .chain(self.post_messages.iter())
        {
            projected.push(project_view_message(message));
        }
        projected
    }

    pub(crate) fn project_to_text_request(
        &self,
        model: &str,
        system: Option<String>,
        thinking: Option<providers::ThinkingLevel>,
        max_output_tokens: Option<u64>,
        session_id: Option<&str>,
    ) -> providers::TextRequest {
        let effective_system = append_system_suffixes(system, &self.system_suffixes);
        let mut request = providers::TextRequest::new(model, self.project_messages())
            .with_tools(self.tools.clone())
            .with_thinking_level(thinking);
        if let Some(system) = effective_system {
            request = request.with_system(system);
        }
        if let Some(max_output_tokens) = max_output_tokens {
            request = request.with_max_output_tokens(max_output_tokens);
        }
        if let Some(session_id) = session_id {
            request = request.with_session_id(session_id);
        }
        request
    }

    pub(crate) fn metadata(&self) -> (Vec<RequestMessageInfoV15>, Vec<RequestToolInfoV15>) {
        let mut tool_names_by_call = HashMap::new();
        for message in self
            .pre_messages
            .iter()
            .chain(self.messages.iter())
            .chain(self.post_messages.iter())
        {
            for block in &message.blocks {
                if let providers::MessageBlock::ToolCall { id, name, .. } = &block.content {
                    tool_names_by_call
                        .entry(id.clone())
                        .or_insert_with(|| name.clone());
                }
            }
        }
        let mut messages = Vec::new();
        for message in self
            .pre_messages
            .iter()
            .chain(self.messages.iter())
            .chain(self.post_messages.iter())
        {
            let mut text_chars = 0usize;
            let mut tool_names = Vec::new();
            for block in &message.blocks {
                match &block.content {
                    providers::MessageBlock::Text(text) => {
                        let visible = if message.role == RequestRoleV15::Context {
                            unwrap_plugin_context(text).unwrap_or(text)
                        } else {
                            text.as_str()
                        };
                        text_chars = text_chars.saturating_add(visible.chars().count());
                    }
                    providers::MessageBlock::ToolResult { id, text, .. } => {
                        text_chars = text_chars.saturating_add(text.chars().count());
                        if let Some(name) = tool_names_by_call.get(id) {
                            push_unique(&mut tool_names, name.clone());
                        }
                    }
                    providers::MessageBlock::ToolCall { name, .. } => {
                        push_unique(&mut tool_names, name.clone());
                    }
                    _ => {}
                }
            }
            messages.push(RequestMessageInfoV15 {
                id: message.id.clone(),
                role: message.role,
                origin: message.origin,
                source_plugin: message.source_plugin.clone(),
                text_chars: text_chars.min(u32::MAX as usize) as u32,
                tool_names,
                plugin_context: message.plugin_context_sources.clone(),
            });
        }
        let tools = self
            .tools
            .iter()
            .map(|tool| RequestToolInfoV15 {
                name: tool.name.clone(),
                description_chars: tool.description.chars().count().min(u32::MAX as usize) as u32,
            })
            .collect();
        (messages, tools)
    }
}

impl From<Vec<providers::Message>> for RequestView {
    fn from(messages: Vec<providers::Message>) -> Self {
        Self::from_messages(messages)
    }
}

fn append_system_suffixes(
    system: Option<String>,
    suffixes: &[AppliedContextBlock],
) -> Option<String> {
    let mut result = system;
    for suffix in suffixes {
        let rendered = render_plugin_context(&suffix.plugin_id, &suffix.label, &suffix.text);
        match &mut result {
            Some(text) => {
                if !text.is_empty() {
                    text.push_str("\n\n");
                }
                text.push_str(&rendered);
            }
            None => result = Some(rendered),
        }
    }
    result
}

fn merge_blocks(message: &ViewMessage) -> Vec<providers::MessageBlock> {
    let mut blocks: Vec<providers::MessageBlock> = Vec::with_capacity(message.blocks.len());
    for block in &message.blocks {
        if block.merge_with_prev_text
            && let providers::MessageBlock::Text(text) = &block.content
            && let Some(providers::MessageBlock::Text(previous)) = blocks.last_mut()
        {
            previous.push_str(text);
            continue;
        }
        blocks.push(block.content.clone());
    }
    blocks
}

fn project_view_message(message: &ViewMessage) -> providers::Message {
    match message.role {
        RequestRoleV15::Context => {
            let merged = merge_blocks(message);
            let already_wrapped = merged.iter().any(|block| {
                matches!(block, providers::MessageBlock::Text(text) if text.starts_with(PLUGIN_CONTEXT_OPEN))
            });
            if already_wrapped {
                return providers::Message::new(providers::MessageRole::User, merged);
            }
            let mut combined_text = String::new();
            let mut non_text = Vec::new();
            for block in merged {
                match block {
                    providers::MessageBlock::Text(text) => combined_text.push_str(&text),
                    other => non_text.push(other),
                }
            }
            let plugin_id = message.source_plugin.as_deref().unwrap_or("host");
            let wrapped = render_plugin_context(plugin_id, "context", &combined_text);
            let mut blocks = vec![providers::MessageBlock::Text(wrapped)];
            blocks.extend(non_text);
            providers::Message::new(providers::MessageRole::User, blocks)
        }
        RequestRoleV15::User => {
            providers::Message::new(providers::MessageRole::User, merge_blocks(message))
        }
        RequestRoleV15::Assistant => {
            providers::Message::new(providers::MessageRole::Assistant, merge_blocks(message))
        }
        RequestRoleV15::Tool => {
            providers::Message::new(providers::MessageRole::Tool, merge_blocks(message))
        }
    }
}


fn find_message_index(messages: &[ViewMessage], id: &str) -> Option<usize> {
    messages.iter().position(|message| message.id == id)
}

fn check_cross_plugin(message: &ViewMessage, plugin_id: &str) -> Result<(), OverlayError> {
    let protected = matches!(
        &message.origin,
        MessageOriginV15::PluginInserted | MessageOriginV15::PluginContext
    );
    if protected && message.source_plugin.as_deref() != Some(plugin_id) {
        return Err(OverlayError::invalid("cross_plugin_message"));
    }
    Ok(())
}

fn check_text_bytes(text: &str, limit: usize, code: &str) -> Result<(), OverlayError> {
    if text.len() > limit {
        return Err(OverlayError::invalid(code));
    }
    Ok(())
}

fn validate_overlay_limits(overlay: &RequestOverlayV15) -> Result<(), OverlayError> {
    if overlay.edits.len() > MAX_OVERLAY_EDITS {
        return Err(OverlayError::invalid("overlay_edits_limit_exceeded"));
    }
    let mut inserted_total = 0usize;
    let mut added_bytes = 0usize;
    for edit in &overlay.edits {
        match edit {
            RequestEditV15::RemoveMessage(_) => {}
            RequestEditV15::ReplaceText(edit) => {
                check_text_bytes(
                    &edit.text,
                    MAX_OVERLAY_REPLACE_OR_INSERT_BYTES,
                    "replace_text_too_large",
                )?;
                added_bytes = added_bytes.saturating_add(edit.text.len());
            }
            RequestEditV15::AppendText(append) => {
                check_text_bytes(
                    &append.text,
                    MAX_OVERLAY_APPEND_BYTES,
                    "append_text_too_large",
                )?;
                added_bytes = added_bytes.saturating_add(append.text.len());
            }
            RequestEditV15::AppendLastUser(text) => {
                check_text_bytes(text, MAX_OVERLAY_APPEND_BYTES, "append_text_too_large")?;
                added_bytes = added_bytes.saturating_add(text.len());
            }
            RequestEditV15::InsertMessages(insert) => {
                if insert.messages.is_empty() || insert.messages.len() > 8 {
                    return Err(OverlayError::invalid("insert_message_count_invalid"));
                }
                inserted_total = inserted_total.saturating_add(insert.messages.len());
                for message in &insert.messages {
                    check_text_bytes(
                        &message.text,
                        MAX_OVERLAY_REPLACE_OR_INSERT_BYTES,
                        "insert_text_too_large",
                    )?;
                    added_bytes = added_bytes.saturating_add(message.text.len());
                }
            }
        }
    }
    if inserted_total > MAX_OVERLAY_INSERTS {
        return Err(OverlayError::invalid("overlay_insert_limit_exceeded"));
    }
    if added_bytes > MAX_OVERLAY_ADDED_BYTES {
        return Err(OverlayError::invalid("overlay_added_bytes_limit_exceeded"));
    }
    if let Some(RequestToolSetV15::Only(names)) = &overlay.tools
        && names.len() > MAX_OVERLAY_ONLY_TOOLS
    {
        return Err(OverlayError::invalid("overlay_tool_set_limit_exceeded"));
    }
    Ok(())
}

fn apply_replace_text(
    message: &mut ViewMessage,
    plugin_id: &str,
    text: &str,
) -> Result<(), OverlayError> {
    match message.role {
        RequestRoleV15::User => {
            let first = message
                .blocks
                .iter()
                .position(|block| matches!(&block.origin, BlockOrigin::UserBody));
            message
                .blocks
                .retain(|block| !matches!(&block.origin, BlockOrigin::UserBody));
            let index = first.unwrap_or(0).min(message.blocks.len());
            message.blocks.insert(
                index,
                ViewBlock {
                    origin: BlockOrigin::UserBody,
                    merge_with_prev_text: false,
                    content: providers::MessageBlock::Text(text.to_owned()),
                },
            );
        }
        RequestRoleV15::Assistant => {
            let first = message
                .blocks
                .iter()
                .position(|block| matches!(&block.origin, BlockOrigin::AssistantText));
            message
                .blocks
                .retain(|block| !matches!(&block.origin, BlockOrigin::AssistantText));
            let index = first.unwrap_or(message.blocks.len()).min(message.blocks.len());
            message.blocks.insert(
                index,
                ViewBlock {
                    origin: BlockOrigin::AssistantText,
                    merge_with_prev_text: false,
                    content: providers::MessageBlock::Text(text.to_owned()),
                },
            );
        }
        RequestRoleV15::Tool => {
            for block in &mut message.blocks {
                if let providers::MessageBlock::ToolResult {
                    text: existing, ..
                } = &mut block.content
                {
                    *existing = text.to_owned();
                }
            }
        }
        RequestRoleV15::Context => {
            if message.source_plugin.as_deref() != Some(plugin_id) {
                return Err(OverlayError::invalid("context_not_owned"));
            }
            let first = message
                .blocks
                .iter()
                .position(|block| matches!(&block.content, providers::MessageBlock::Text(_)));
            let origin = match first {
                Some(index) => match &message.blocks[index].origin {
                    BlockOrigin::PluginContext { .. } => BlockOrigin::PluginContext {
                        plugin_id: plugin_id.to_owned(),
                    },
                    _ => BlockOrigin::InsertedText,
                },
                None => BlockOrigin::PluginContext {
                    plugin_id: plugin_id.to_owned(),
                },
            };
            message
                .blocks
                .retain(|block| !matches!(&block.content, providers::MessageBlock::Text(_)));
            let index = first.unwrap_or(0).min(message.blocks.len());
            message.blocks.insert(
                index,
                ViewBlock {
                    origin,
                    merge_with_prev_text: false,
                    content: providers::MessageBlock::Text(text.to_owned()),
                },
            );
        }
    }
    Ok(())
}

fn apply_append_text(
    message: &mut ViewMessage,
    plugin_id: &str,
    text: &str,
) -> Result<(), OverlayError> {
    match message.role {
        RequestRoleV15::User => {
            if let Some(index) = message
                .blocks
                .iter()
                .rposition(|block| matches!(&block.origin, BlockOrigin::UserBody))
            {
                if let providers::MessageBlock::Text(existing) = &mut message.blocks[index].content
                {
                    existing.push_str(text);
                } else {
                    message
                        .blocks
                        .push(ViewBlock::text(BlockOrigin::UserBody, text.to_owned()));
                }
            } else {
                message
                    .blocks
                    .insert(0, ViewBlock::text(BlockOrigin::UserBody, text.to_owned()));
            }
        }
        RequestRoleV15::Assistant => {
            message.blocks.push(ViewBlock {
                origin: BlockOrigin::AssistantText,
                merge_with_prev_text: false,
                content: providers::MessageBlock::Text(text.to_owned()),
            });
        }
        RequestRoleV15::Tool => {
            for block in &mut message.blocks {
                if let providers::MessageBlock::ToolResult {
                    text: existing, ..
                } = &mut block.content
                {
                    existing.push('\n');
                    existing.push_str(text);
                }
            }
        }
        RequestRoleV15::Context => {
            if message.source_plugin.as_deref() != Some(plugin_id) {
                return Err(OverlayError::invalid("context_not_owned"));
            }
            if let Some(block) = message
                .blocks
                .iter_mut()
                .find(|block| matches!(&block.content, providers::MessageBlock::Text(_)))
            {
                if let providers::MessageBlock::Text(existing) = &mut block.content {
                    if existing.starts_with(PLUGIN_CONTEXT_OPEN)
                        && existing.ends_with(PLUGIN_CONTEXT_CLOSE)
                    {
                        let index = existing.len() - PLUGIN_CONTEXT_CLOSE.len();
                        existing.insert_str(index, text);
                    } else {
                        existing.push_str(text);
                    }
                }
            } else {
                message.blocks.push(ViewBlock {
                    origin: BlockOrigin::InsertedText,
                    merge_with_prev_text: false,
                    content: providers::MessageBlock::Text(text.to_owned()),
                });
            }
        }
    }
    Ok(())
}

fn message_has_tool_call(message: &ViewMessage) -> bool {
    message
        .blocks
        .iter()
        .any(|block| matches!(&block.content, providers::MessageBlock::ToolCall { .. }))
}

fn tool_call_ids(message: &ViewMessage) -> Vec<String> {
    let mut ids = Vec::new();
    for block in &message.blocks {
        if let providers::MessageBlock::ToolCall { id, .. } = &block.content
            && !ids.contains(id)
        {
            ids.push(id.clone());
        }
    }
    ids
}

fn execute_overlay(
    working: &mut RequestView,
    meta: &PluginRequestHookMeta,
    overlay: &RequestOverlayV15,
    build: u32,
    repairs: &mut Vec<String>,
) -> Result<(Vec<AuditOverlayEdit>, Vec<AuditInsertedMessage>), OverlayError> {
    validate_overlay_limits(overlay)?;
    let plugin_id = meta.plugin.id.as_str();
    let mut audit_edits = Vec::new();
    let mut inserted_audit = Vec::new();
    let insert_prefix = format!("plugin:{plugin_id}:{build}:");
    let mut next_insert_index = working
        .messages
        .iter()
        .filter_map(|message| message.id.strip_prefix(insert_prefix.as_str()))
        .filter_map(|suffix| suffix.parse::<usize>().ok())
        .max()
        .map_or(0, |index| index.saturating_add(1));

    for edit in &overlay.edits {
        match edit {
            RequestEditV15::RemoveMessage(id) => {
                let index = find_message_index(&working.messages, id)
                    .ok_or_else(|| OverlayError::invalid("message_not_found"))?;
                {
                    let message = &working.messages[index];
                    check_cross_plugin(message, plugin_id)?;
                    if !message.plugin_context_sources.is_empty() {
                        return Err(OverlayError::invalid("plugin_context_protected"));
                    }
                }
                let original = message_visible_text(&working.messages[index]);
                working.messages.remove(index);
                audit_edits.push(AuditOverlayEdit {
                    message_id: id.clone(),
                    field: "remove_message".to_owned(),
                    original_sha256: Some(sha256_hex(original.as_bytes())),
                    rewritten_sha256: None,
                    chars: 0,
                    truncated: false,
                });
            }
            RequestEditV15::ReplaceText(edit) => {
                let index = find_message_index(&working.messages, &edit.id)
                    .ok_or_else(|| OverlayError::invalid("message_not_found"))?;
                check_cross_plugin(&working.messages[index], plugin_id)?;
                let original = message_visible_text(&working.messages[index]);
                apply_replace_text(&mut working.messages[index], plugin_id, &edit.text)?;
                let rewritten = message_visible_text(&working.messages[index]);
                audit_edits.push(AuditOverlayEdit {
                    message_id: edit.id.clone(),
                    field: "replace_text".to_owned(),
                    original_sha256: Some(sha256_hex(original.as_bytes())),
                    rewritten_sha256: Some(sha256_hex(rewritten.as_bytes())),
                    chars: edit.text.chars().count(),
                    truncated: false,
                });
            }
            RequestEditV15::AppendText(append) => {
                let index = find_message_index(&working.messages, &append.id)
                    .ok_or_else(|| OverlayError::invalid("message_not_found"))?;
                check_cross_plugin(&working.messages[index], plugin_id)?;
                let original = message_visible_text(&working.messages[index]);
                apply_append_text(&mut working.messages[index], plugin_id, &append.text)?;
                let rewritten = message_visible_text(&working.messages[index]);
                audit_edits.push(AuditOverlayEdit {
                    message_id: append.id.clone(),
                    field: "append_text".to_owned(),
                    original_sha256: Some(sha256_hex(original.as_bytes())),
                    rewritten_sha256: Some(sha256_hex(rewritten.as_bytes())),
                    chars: append.text.chars().count(),
                    truncated: false,
                });
            }
            RequestEditV15::AppendLastUser(text) => {
                let index = working
                    .messages
                    .iter()
                    .rposition(|message| {
                        message.role == RequestRoleV15::User
                            && message.origin == MessageOriginV15::Conversation
                    })
                    .ok_or_else(|| OverlayError::invalid("no_last_user"))?;
                let original = message_visible_text(&working.messages[index]);
                apply_append_text(&mut working.messages[index], plugin_id, text)?;
                let rewritten = message_visible_text(&working.messages[index]);
                audit_edits.push(AuditOverlayEdit {
                    message_id: working.messages[index].id.clone(),
                    field: "append_last_user".to_owned(),
                    original_sha256: Some(sha256_hex(original.as_bytes())),
                    rewritten_sha256: Some(sha256_hex(rewritten.as_bytes())),
                    chars: text.chars().count(),
                    truncated: false,
                });
            }
            RequestEditV15::InsertMessages(insert) => {
                if insert.messages.is_empty() || insert.messages.len() > 8 {
                    return Err(OverlayError::invalid("insert_message_count_invalid"));
                }
                let mut target = match &insert.position {
                    InsertPositionV15::Before(id) => {
                        let index = find_message_index(&working.messages, id)
                            .ok_or_else(|| OverlayError::invalid("insert_target_not_found"))?;
                        check_cross_plugin(&working.messages[index], plugin_id)?;
                        index
                    }
                    InsertPositionV15::After(id) => {
                        let index = find_message_index(&working.messages, id)
                            .ok_or_else(|| OverlayError::invalid("insert_target_not_found"))?;
                        check_cross_plugin(&working.messages[index], plugin_id)?;
                        index + 1
                    }
                    InsertPositionV15::End => working.messages.len(),
                };
                let mut relocated = false;
                let len = working.messages.len();
                for assistant_index in 0..len {
                    if working.messages[assistant_index].role == RequestRoleV15::Assistant
                        && message_has_tool_call(&working.messages[assistant_index])
                    {
                        let mut end = assistant_index + 1;
                        while end < len && working.messages[end].role == RequestRoleV15::Tool {
                            end += 1;
                        }
                        if assistant_index < target && target < end {
                            target = end;
                            relocated = true;
                            break;
                        }
                    }
                }
                if relocated {
                    repairs.push(REPAIR_RELOCATED_INSERT.to_owned());
                }
                let mut new_messages = Vec::with_capacity(insert.messages.len());
                for message in &insert.messages {
                    let role = match message.role {
                        InsertRoleV15::User => RequestRoleV15::User,
                        InsertRoleV15::Assistant => RequestRoleV15::Assistant,
                        InsertRoleV15::Context => RequestRoleV15::Context,
                    };
                    let id = format!("{insert_prefix}{next_insert_index}");
                    next_insert_index = next_insert_index.saturating_add(1);
                    inserted_audit.push(AuditInsertedMessage {
                        id: id.clone(),
                        role: insert_role_name(message.role).to_owned(),
                        sha256: sha256_hex(message.text.as_bytes()),
                        chars: message.text.chars().count(),
                        truncated: false,
                    });
                    new_messages.push(ViewMessage {
                        id,
                        role,
                        origin: MessageOriginV15::PluginInserted,
                        source_plugin: Some(plugin_id.to_owned()),
                        plugin_context_sources: Vec::new(),
                        blocks: vec![ViewBlock {
                            origin: BlockOrigin::InsertedText,
                            merge_with_prev_text: false,
                            content: providers::MessageBlock::Text(message.text.clone()),
                        }],
                    });
                }
                let target = target.min(working.messages.len());
                let tail = working.messages.split_off(target);
                working.messages.extend(new_messages);
                working.messages.extend(tail);
            }
        }
    }

    if overlay.drop_tool_messages {
        working
            .messages
            .retain(|message| message.role != RequestRoleV15::Tool);
        working.messages.retain_mut(|message| {
            if message.role != RequestRoleV15::Assistant {
                return true;
            }
            message.blocks.retain(|block| {
                !(matches!(&block.origin, BlockOrigin::AssistantToolCall)
                    || matches!(&block.content, providers::MessageBlock::ToolCall { .. }))
            });
            message.blocks.iter().any(|block| {
                matches!(
                    &block.content,
                    providers::MessageBlock::Text(_)
                        | providers::MessageBlock::Image { .. }
                        | providers::MessageBlock::Video { .. }
                        | providers::MessageBlock::Document { .. }
                        | providers::MessageBlock::ToolCall { .. }
                )
            })
        });
    }

    if let Some(tool_set) = &overlay.tools {
        match tool_set {
            RequestToolSetV15::Keep => {}
            RequestToolSetV15::None => working.tools.clear(),
            RequestToolSetV15::Only(names) => {
                if names.len() > MAX_OVERLAY_ONLY_TOOLS {
                    return Err(OverlayError::invalid("overlay_tool_set_limit_exceeded"));
                }
                let mut requested: HashSet<String> = HashSet::new();
                for name in names {
                    if !requested.insert(name.clone()) {
                        return Err(OverlayError::invalid("duplicate_tool_name"));
                    }
                    if !working.tools.iter().any(|tool| tool.name == *name) {
                        return Err(OverlayError::invalid("unknown_tool_name"));
                    }
                }
                working
                    .tools
                    .retain(|tool| requested.contains(&tool.name));
            }
        }
    }

    Ok((audit_edits, inserted_audit))
}


fn flush_missing_results(
    output: &mut Vec<ViewMessage>,
    pending: &mut Vec<String>,
    repairs: &mut Vec<String>,
) {
    for call_id in pending.drain(..) {
        let message_id = format!("host:missing-result:{call_id}");
        output.push(ViewMessage {
            id: message_id,
            role: RequestRoleV15::Tool,
            origin: MessageOriginV15::HostGenerated,
            source_plugin: None,
            plugin_context_sources: Vec::new(),
            blocks: vec![ViewBlock {
                origin: BlockOrigin::ToolResult,
                merge_with_prev_text: false,
                content: providers::MessageBlock::tool_result(
                    call_id,
                    MISSING_TOOL_RESULT_TEXT,
                    Vec::new(),
                    true,
                ),
            }],
        });
        repairs.push(REPAIR_MISSING_TOOL_RESULT.to_owned());
    }
}

pub(crate) fn repair_tool_pairing(messages: &mut Vec<ViewMessage>, repairs: &mut Vec<String>) {
    let len = messages.len();
    let mut allowed: Vec<HashSet<String>> = (0..len).map(|_| HashSet::new()).collect();
    let mut has_allowed = vec![false; len];
    for assistant_index in 0..len {
        if messages[assistant_index].role != RequestRoleV15::Assistant {
            continue;
        }
        let call_ids = tool_call_ids(&messages[assistant_index]);
        if call_ids.is_empty() {
            continue;
        }
        let mut end = assistant_index + 1;
        while end < len && messages[end].role == RequestRoleV15::Tool {
            end += 1;
        }
        for index in assistant_index + 1..end {
            has_allowed[index] = true;
            allowed[index].extend(call_ids.iter().cloned());
        }
    }

    let mut used = HashSet::new();
    let mut removed_orphan = false;
    let mut retained_messages = Vec::with_capacity(len);
    for (index, mut message) in messages.drain(..).enumerate() {
        let before_len = message.blocks.len();
        let mut kept_blocks = Vec::with_capacity(before_len);
        for block in message.blocks.drain(..) {
            if let providers::MessageBlock::ToolResult { id, .. } = &block.content {
                let valid =
                    has_allowed[index] && allowed[index].contains(id) && used.insert(id.clone());
                if valid {
                    kept_blocks.push(block);
                } else {
                    removed_orphan = true;
                }
            } else {
                kept_blocks.push(block);
            }
        }
        message.blocks = kept_blocks;
        if message.role == RequestRoleV15::Tool
            && !message
                .blocks
                .iter()
                .any(|block| matches!(&block.content, providers::MessageBlock::ToolResult { .. }))
        {
            removed_orphan = true;
            continue;
        }
        if message.blocks.is_empty() && before_len > 0 {
            removed_orphan = true;
            continue;
        }
        retained_messages.push(message);
    }
    *messages = retained_messages;
    if removed_orphan {
        repairs.push(REPAIR_ORPHAN_TOOL_RESULT.to_owned());
    }

    let len = messages.len();
    let mut output = Vec::with_capacity(len);
    let mut pending_missing = Vec::new();
    for index in 0..len {
        let message = messages[index].clone();
        if !pending_missing.is_empty() && message.role != RequestRoleV15::Tool {
            flush_missing_results(&mut output, &mut pending_missing, repairs);
        }
        if message.role == RequestRoleV15::Assistant {
            let call_ids = tool_call_ids(&message);
            if !call_ids.is_empty() {
                let mut present = HashSet::new();
                let mut end = index + 1;
                while end < len && messages[end].role == RequestRoleV15::Tool {
                    for block in &messages[end].blocks {
                        if let providers::MessageBlock::ToolResult { id, .. } = &block.content {
                            present.insert(id.clone());
                        }
                    }
                    end += 1;
                }
                for call_id in call_ids {
                    if !present.contains(&call_id) {
                        pending_missing.push(call_id);
                    }
                }
            }
        }
        output.push(message);
    }
    if !pending_missing.is_empty() {
        flush_missing_results(&mut output, &mut pending_missing, repairs);
    }
    *messages = output;
}

fn message_has_non_empty_user_content(message: &ViewMessage) -> bool {
    message.blocks.iter().any(|block| match &block.content {
        providers::MessageBlock::Text(text) => !text.is_empty(),
        providers::MessageBlock::Image { .. }
        | providers::MessageBlock::Video { .. }
        | providers::MessageBlock::Document { .. } => true,
        _ => false,
    })
}

fn validate_tool_adjacency(messages: &[ViewMessage]) -> Result<(), OverlayError> {
    let mut index = 0;
    while index < messages.len() {
        let message = &messages[index];
        if message.role == RequestRoleV15::Tool {
            return Err(OverlayError::invalid("orphan_tool_result"));
        }
        if message.role == RequestRoleV15::Assistant {
            let call_ids = tool_call_ids(message);
            if !call_ids.is_empty() {
                let mut next = index + 1;
                let mut matched = HashSet::new();
                while next < messages.len() && messages[next].role == RequestRoleV15::Tool {
                    let mut saw_result = false;
                    for block in &messages[next].blocks {
                        match &block.content {
                            providers::MessageBlock::ToolResult { id, .. } => {
                                saw_result = true;
                                if !call_ids.contains(id) || !matched.insert(id.clone()) {
                                    return Err(OverlayError::invalid("unexpected_tool_result"));
                                }
                            }
                            _ => {
                                return Err(OverlayError::invalid(
                                    "invalid_tool_message_block",
                                ));
                            }
                        }
                    }
                    if !saw_result {
                        return Err(OverlayError::invalid("empty_tool_message"));
                    }
                    next += 1;
                }
                if next == index + 1 || call_ids.iter().any(|id| !matched.contains(id)) {
                    return Err(OverlayError::invalid("missing_tool_result"));
                }
                index = next;
                continue;
            }
        }
        if message.role != RequestRoleV15::Tool
            && message
                .blocks
                .iter()
                .any(|block| matches!(&block.content, providers::MessageBlock::ToolResult { .. }))
        {
            return Err(OverlayError::invalid("unexpected_tool_result"));
        }
        index += 1;
    }
    Ok(())
}

fn validate_view_invariants(view: &RequestView) -> Result<(), OverlayError> {
    let first_non_context = view
        .messages
        .iter()
        .find(|message| message.role != RequestRoleV15::Context);
    match first_non_context {
        Some(message) if message.role == RequestRoleV15::User => {}
        Some(_) => return Err(OverlayError::invalid("first_message_not_user")),
        None => return Err(OverlayError::invalid("no_user_message")),
    }
    if !view
        .messages
        .iter()
        .any(|message| message.role == RequestRoleV15::User && message_has_non_empty_user_content(message))
    {
        return Err(OverlayError::invalid("no_user_message"));
    }
    validate_tool_adjacency(&view.messages)
}

pub(crate) fn validate_request_view(
    base: &RequestView,
    view: &RequestView,
    compat: &providers::ModelCompat,
) -> Result<(), OverlayError> {
    validate_view_invariants(view)?;

    let mut base_replay_owners = HashSet::new();
    let mut base_requirements: Vec<(String, bool, bool)> = Vec::new();
    for message in &base.messages {
        if message.role != RequestRoleV15::Assistant {
            continue;
        }
        let mut had_thinking = false;
        let mut had_replay = false;
        for block in &message.blocks {
            if let providers::MessageBlock::Thinking { replay, .. } = &block.content {
                had_thinking = true;
                if replay.is_some() {
                    had_replay = true;
                }
            }
        }
        if had_replay {
            base_replay_owners.insert(message.id.clone());
        }
        if message_has_tool_call(message) && (had_thinking || had_replay) {
            base_requirements.push((message.id.clone(), had_thinking, had_replay));
        }
    }

    if compat.requires_reasoning_content_on_assistant_messages {
        for (id, had_thinking, had_replay) in &base_requirements {
            let Some(effective) = view
                .messages
                .iter()
                .find(|message| &message.id == id && message.role == RequestRoleV15::Assistant)
            else {
                continue;
            };
            if !message_has_tool_call(effective) {
                continue;
            }
            let mut effective_thinking = false;
            let mut effective_replay = false;
            for block in &effective.blocks {
                if let providers::MessageBlock::Thinking { replay, .. } = &block.content {
                    effective_thinking = true;
                    if replay.is_some() {
                        effective_replay = true;
                    }
                }
            }
            if *had_thinking && !effective_thinking {
                return Err(OverlayError::invalid("reasoning_content_lost"));
            }
            if *had_replay && !effective_replay {
                return Err(OverlayError::invalid("reasoning_replay_lost"));
            }
        }
    }

    for message in view
        .messages
        .iter()
        .chain(view.pre_messages.iter())
        .chain(view.post_messages.iter())
    {
        let has_replay = message.blocks.iter().any(|block| {
            matches!(
                &block.content,
                providers::MessageBlock::Thinking {
                    replay: Some(_),
                    ..
                }
            )
        });
        if has_replay
            && (message.role != RequestRoleV15::Assistant
                || !base_replay_owners.contains(&message.id))
        {
            return Err(OverlayError::invalid("reasoning_replay_invalid_context"));
        }
    }
    Ok(())
}

fn validate_provider_request(
    view: &RequestView,
    model: &str,
    system: Option<&str>,
) -> Result<(), OverlayError> {
    let request = view.project_to_text_request(
        model,
        system.map(ToOwned::to_owned),
        None,
        None,
        None,
    );
    request
        .validate_limits(&providers::TextRequestLimits::node_generation())
        .map_err(|error| OverlayError::invalid(format!("provider_validation_failed:{error}")))
}

pub(crate) fn repair_and_validate_request_view(
    base: &RequestView,
    view: &mut RequestView,
    model: &str,
    system: Option<&str>,
    compat: &providers::ModelCompat,
) -> Result<Vec<String>, OverlayError> {
    let mut repairs = Vec::new();
    repair_tool_pairing(&mut view.messages, &mut repairs);
    validate_request_view(base, view, compat)?;
    validate_provider_request(view, model, system)?;
    Ok(repairs)
}


fn validate_and_apply_contexts(
    working: &mut RequestView,
    meta: &PluginRequestHookMeta,
    extension: &RequestExtensionV15,
    build: u32,
    applied: &mut Vec<AppliedContextBlock>,
) -> Result<(), OverlayError> {
    let max_per_plugin = meta.max_context_chars as usize;
    let mut existing_ids: HashSet<String> = working
        .system_suffixes
        .iter()
        .map(|context| context.id.clone())
        .collect();
    let mut seen_in_extension = HashSet::new();
    let mut per_plugin_existing: HashMap<String, usize> = HashMap::new();
    let mut total_existing = 0usize;
    for suffix in &working.system_suffixes {
        let bytes = suffix.text.len();
        *per_plugin_existing
            .entry(suffix.plugin_id.clone())
            .or_insert(0usize) += bytes;
        total_existing = total_existing.saturating_add(bytes);
    }
    for message in working
        .pre_messages
        .iter()
        .chain(working.post_messages.iter())
    {
        let plugin_id = message.source_plugin.clone().unwrap_or_default();
        let bytes = context_message_raw_bytes(message);
        *per_plugin_existing.entry(plugin_id).or_insert(0usize) += bytes;
        total_existing = total_existing.saturating_add(bytes);
    }
    for message in &working.messages {
        for block in &message.blocks {
            if let BlockOrigin::PluginContext { plugin_id } = &block.origin {
                let bytes = match &block.content {
                    providers::MessageBlock::Text(text) => {
                        unwrap_plugin_context(text).unwrap_or(text).len()
                    }
                    _ => 0,
                };
                *per_plugin_existing
                    .entry(plugin_id.clone())
                    .or_insert(0usize) += bytes;
                total_existing = total_existing.saturating_add(bytes);
            }
        }
    }

    let mut added_plugin_bytes = 0usize;
    let mut added_total_bytes = 0usize;
    let limit = max_per_plugin.min(MAX_PLUGIN_CONTEXT_BYTES);
    for (index, context) in extension.contexts.iter().enumerate() {
        let id_chars = context.id.chars().count();
        if id_chars == 0 || id_chars > MAX_CONTEXT_ID_CHARS {
            return Err(OverlayError::invalid("invalid_context_id"));
        }
        if !seen_in_extension.insert(context.id.clone()) || existing_ids.contains(&context.id) {
            return Err(OverlayError::invalid("duplicate_context_id"));
        }
        existing_ids.insert(context.id.clone());
        if context.label.chars().count() > MAX_CONTEXT_LABEL_CHARS {
            return Err(OverlayError::invalid("context_label_too_long"));
        }
        if context.text.len() > limit {
            return Err(OverlayError::invalid("context_text_too_large"));
        }
        added_plugin_bytes = added_plugin_bytes.saturating_add(context.text.len());
        added_total_bytes = added_total_bytes.saturating_add(context.text.len());
        let existing_plugin_bytes = per_plugin_existing
            .get(&meta.plugin.id)
            .copied()
            .unwrap_or(0);
        if existing_plugin_bytes.saturating_add(added_plugin_bytes) > limit {
            return Err(OverlayError::invalid("plugin_context_limit_exceeded"));
        }
        if total_existing.saturating_add(added_total_bytes) > MAX_TOTAL_CONTEXT_BYTES {
            return Err(OverlayError::invalid("total_context_limit_exceeded"));
        }
        let record = AppliedContextBlock {
            id: context.id.clone(),
            plugin_id: meta.plugin.id.clone(),
            position: context.position,
            label: context.label.clone(),
            text: context.text.clone(),
        };
        match context.position {
            ContextPositionV15::SystemSuffix => {
                working.system_suffixes.push(record.clone());
                applied.push(record);
            }
            ContextPositionV15::PreMessages | ContextPositionV15::PostMessages => {
                let view_id = format!("ctx:{}:{}:{}", meta.plugin.id, build, index);
                let wrapped = render_plugin_context(
                    &meta.plugin.id,
                    &context.label,
                    &context.text,
                );
                let message = ViewMessage {
                    id: view_id,
                    role: RequestRoleV15::Context,
                    origin: MessageOriginV15::PluginContext,
                    source_plugin: Some(meta.plugin.id.clone()),
                    plugin_context_sources: Vec::new(),
                    blocks: vec![ViewBlock {
                        origin: BlockOrigin::PluginContext {
                            plugin_id: meta.plugin.id.clone(),
                        },
                        merge_with_prev_text: false,
                        content: providers::MessageBlock::Text(wrapped),
                    }],
                };
                if context.position == ContextPositionV15::PreMessages {
                    working.pre_messages.push(message);
                } else {
                    working.post_messages.push(message);
                }
                applied.push(record);
            }
        }
    }
    Ok(())
}

pub(crate) fn apply_plugin_extension(
    view: &mut RequestView,
    meta: &PluginRequestHookMeta,
    extension: &RequestExtensionV15,
    build: u32,
    model: &str,
    system: Option<&str>,
    compat: &providers::ModelCompat,
) -> Result<PluginExtensionOutcome, OverlayError> {
    let base_sha256 = serialize_request_snapshot(view, system, &Value::Null).sha256;
    let tools_before: Vec<String> = view.tools.iter().map(|tool| tool.name.clone()).collect();
    let mut working = view.clone();
    let mut applied_contexts = Vec::new();
    validate_and_apply_contexts(&mut working, meta, extension, build, &mut applied_contexts)?;

    let mut authorized_parameters = Vec::new();
    let parameter_audit = if extension.parameters.is_empty() {
        ParamAuditOutcome::default()
    } else if !meta.params_authorized {
        ParamAuditOutcome {
            submitted: true,
            applied: false,
            reason: Some("unauthorized".to_owned()),
        }
    } else {
        authorized_parameters = extension.parameters.clone();
        ParamAuditOutcome {
            submitted: true,
            applied: true,
            reason: None,
        }
    };

    let mut overlay_audit = OverlayAuditOutcome {
        submitted: false,
        applied: false,
        reason: None,
        edits: Vec::new(),
        inserted_ids: Vec::new(),
        tools_before: tools_before.clone(),
        tools_after: tools_before.clone(),
        drop_tool_messages: false,
        repairs: Vec::new(),
        base_sha256: None,
        effective_sha256: None,
    };

    if let Some(overlay) = &extension.overlay {
        overlay_audit.submitted = true;
        overlay_audit.base_sha256 = Some(base_sha256);
        if !meta.overlay_authorized || !meta.overlay_enabled {
            overlay_audit.reason = Some(
                if !meta.overlay_authorized {
                    "unauthorized"
                } else {
                    "not_enabled"
                }
                .to_owned(),
            );
            validate_provider_request(&working, model, system)?;
        } else {
            let mut repairs = Vec::new();
            let (edits, inserted_ids) =
                execute_overlay(&mut working, meta, overlay, build, &mut repairs)?;
            let structural_repairs =
                repair_and_validate_request_view(view, &mut working, model, system, compat)?;
            repairs.extend(structural_repairs);
            overlay_audit.applied = true;
            overlay_audit.edits = edits;
            overlay_audit.inserted_ids = inserted_ids;
            overlay_audit.drop_tool_messages = overlay.drop_tool_messages;
            overlay_audit.repairs = repairs;
            overlay_audit.tools_after = working
                .tools
                .iter()
                .map(|tool| tool.name.clone())
                .collect();
            overlay_audit.effective_sha256 =
                Some(serialize_request_snapshot(&working, system, &Value::Null).sha256);
        }
    } else {
        validate_provider_request(&working, model, system)?;
    }

    *view = working;
    Ok(PluginExtensionOutcome {
        contexts: applied_contexts,
        authorized_parameters,
        parameter_audit,
        overlay_audit,
    })
}


pub(crate) fn parameter_value_to_json(value: &ParameterValueV15) -> Value {
    match value {
        ParameterValueV15::Boolean(value) => Value::Bool(*value),
        ParameterValueV15::Choice(value) | ParameterValueV15::Text(value) => {
            Value::String(value.clone())
        }
        ParameterValueV15::Integer(value) => Value::from(*value),
        ParameterValueV15::Number(value) => serde_json::Number::from_f64(*value)
            .map(Value::Number)
            .unwrap_or(Value::Null),
    }
}

fn validate_parameter_value(
    descriptor: &ModelParameterDescriptorV15,
    value: &ParameterValueV15,
) -> Result<(), ParamError> {
    match (&descriptor.kind, value) {
        (ModelParameterKindV15::Boolean, ParameterValueV15::Boolean(_)) => {}
        (ModelParameterKindV15::Choice, ParameterValueV15::Choice(choice)) => {
            if descriptor.choices.is_empty() || !descriptor.choices.contains(choice) {
                return Err(ParamError::invalid(format!(
                    "parameter_choice_invalid:{}",
                    descriptor.id
                )));
            }
        }
        (ModelParameterKindV15::Integer, ParameterValueV15::Integer(number)) => {
            if let Some(minimum) = descriptor.minimum
                && (*number as f64) < minimum
            {
                return Err(ParamError::invalid(format!(
                    "parameter_below_minimum:{}",
                    descriptor.id
                )));
            }
            if let Some(maximum) = descriptor.maximum
                && (*number as f64) > maximum
            {
                return Err(ParamError::invalid(format!(
                    "parameter_above_maximum:{}",
                    descriptor.id
                )));
            }
        }
        (ModelParameterKindV15::Number, ParameterValueV15::Number(number)) => {
            if !number.is_finite() {
                return Err(ParamError::invalid(format!(
                    "parameter_not_finite:{}",
                    descriptor.id
                )));
            }
            if let Some(minimum) = descriptor.minimum
                && *number < minimum
            {
                return Err(ParamError::invalid(format!(
                    "parameter_below_minimum:{}",
                    descriptor.id
                )));
            }
            if let Some(maximum) = descriptor.maximum
                && *number > maximum
            {
                return Err(ParamError::invalid(format!(
                    "parameter_above_maximum:{}",
                    descriptor.id
                )));
            }
        }
        (ModelParameterKindV15::Text, ParameterValueV15::Text(_)) => {}
        _ => {
            return Err(ParamError::invalid(format!(
                "parameter_kind_mismatch:{}",
                descriptor.id
            )));
        }
    }
    if descriptor.id == PARAM_THINKING
        && let ParameterValueV15::Choice(choice) = value
        && providers::ThinkingLevel::parse(choice).is_none()
    {
        return Err(ParamError::invalid("parameter_thinking_invalid"));
    }
    Ok(())
}

pub(crate) fn validate_plugin_parameters(
    descriptors: &[ModelParameterDescriptorV15],
    parameters: &[ModelParameterValueV15],
) -> Result<(), ParamError> {
    for parameter in parameters {
        let descriptor = descriptors
            .iter()
            .find(|descriptor| descriptor.id == parameter.id)
            .ok_or_else(|| {
                ParamError::invalid(format!("unknown_parameter:{}", parameter.id))
            })?;
        validate_parameter_value(descriptor, &parameter.value)?;
    }
    Ok(())
}

struct ParameterSubmission {
    id: String,
    value: ParameterValueV15,
    requested_json: Value,
}

fn descriptor_default_value(
    descriptor: &ModelParameterDescriptorV15,
) -> Option<ParameterValueV15> {
    let value = descriptor.default.as_ref()?;
    validate_parameter_value(descriptor, value).ok()?;
    Some(value.clone())
}

pub(crate) fn apply_model_parameters(
    descriptors: &[ModelParameterDescriptorV15],
    user_explicit_thinking: Option<providers::ThinkingLevel>,
    user_explicit_max_output: Option<u64>,
    plugin_parameters: &[Vec<ModelParameterValueV15>],
    context_budget: ContextBudget,
    model_context_window: u64,
    model_max_output: u64,
    effective_estimated_input: u64,
) -> Result<ModelParameterResult, ParamError> {
    let mut submissions = Vec::new();
    for parameters in plugin_parameters {
        for parameter in parameters {
            let descriptor = descriptors
                .iter()
                .find(|descriptor| descriptor.id == parameter.id)
                .ok_or_else(|| {
                    ParamError::invalid(format!("unknown_parameter:{}", parameter.id))
                })?;
            validate_parameter_value(descriptor, &parameter.value)?;
            submissions.push(ParameterSubmission {
                id: parameter.id.clone(),
                value: parameter.value.clone(),
                requested_json: parameter_value_to_json(&parameter.value),
            });
        }
    }

    let mut effective_values: HashMap<String, ParameterValueV15> = HashMap::new();
    for descriptor in descriptors {
        if let Some(value) = descriptor_default_value(descriptor) {
            effective_values.insert(descriptor.id.clone(), value);
        }
    }
    for submission in &submissions {
        effective_values.insert(submission.id.clone(), submission.value.clone());
    }

    let default_thinking = effective_values
        .get(PARAM_THINKING)
        .and_then(|value| match value {
            ParameterValueV15::Choice(choice) => providers::ThinkingLevel::parse(choice),
            _ => None,
        });
    let thinking = user_explicit_thinking.or(default_thinking);

    let default_max_output = effective_values
        .get(PARAM_MAX_OUTPUT_TOKENS)
        .and_then(|value| match value {
            ParameterValueV15::Integer(number) => u64::try_from(*number).ok(),
            _ => None,
        });
    let requested_max_output = user_explicit_max_output.or(default_max_output);
    let mut effective_max_output = None;
    let mut max_output_clamped = false;
    let mut max_output_reason = None;
    if let Some(requested) = requested_max_output {
        let mut upper = model_max_output.max(1);
        if context_budget.max_output_tokens > 0 {
            upper = upper.min(context_budget.max_output_tokens.max(1));
        }
        let upper = upper.max(1);
        let clamped_to_cap = requested.clamp(1, upper);
        let mut is_clamped = clamped_to_cap != requested;
        let mut reason = if is_clamped {
            Some("clamped_to_limit".to_owned())
        } else {
            None
        };
        let mut effective = clamped_to_cap;
        if context_budget.is_enabled() {
            let derived = context_budget.with_max_output_tokens(clamped_to_cap);
            let result =
                derived.request_output_tokens(effective_estimated_input, model_context_window);
            if result < clamped_to_cap {
                is_clamped = true;
                if result < context_budget.output_floor {
                    reason = Some("window_exhausted".to_owned());
                } else if reason.is_none() {
                    reason = Some("window_limited".to_owned());
                }
            }
            effective = result;
        }
        max_output_clamped = is_clamped;
        max_output_reason = reason;
        effective_max_output = Some(effective);
    }

    let mut last_submission: HashMap<&str, usize> = HashMap::new();
    for (index, submission) in submissions.iter().enumerate() {
        last_submission.insert(submission.id.as_str(), index);
    }

    let mut audits = Vec::with_capacity(submissions.len());
    for (index, submission) in submissions.iter().enumerate() {
        let winning = last_submission.get(submission.id.as_str()) == Some(&index);
        let user_overridden = match submission.id.as_str() {
            PARAM_THINKING => user_explicit_thinking.is_some(),
            PARAM_MAX_OUTPUT_TOKENS => user_explicit_max_output.is_some(),
            _ => false,
        };
        let applied = winning && !user_overridden;
        let override_reason = if !applied {
            Some(if user_overridden {
                "overridden_by_user".to_owned()
            } else {
                "overridden_by_later_plugin".to_owned()
            })
        } else {
            None
        };
        let (effective_value, clamped, reason) = if submission.id == PARAM_THINKING {
            let value = thinking
                .map(|level| Value::String(level.as_str().to_owned()))
                .unwrap_or(Value::Null);
            (value, false, override_reason)
        } else if submission.id == PARAM_MAX_OUTPUT_TOKENS {
            let value = effective_max_output
                .map(Value::from)
                .unwrap_or(Value::Null);
            let clamped = applied && max_output_clamped;
            let reason = if applied {
                if clamped {
                    max_output_reason.clone()
                } else {
                    None
                }
            } else {
                override_reason
            };
            (value, clamped, reason)
        } else {
            let value = effective_values
                .get(&submission.id)
                .map(parameter_value_to_json)
                .unwrap_or(Value::Null);
            (value, false, override_reason)
        };
        audits.push(ParameterAuditRecord {
            id: submission.id.clone(),
            requested_value: submission.requested_json.clone(),
            effective_value,
            clamped,
            applied,
            reason,
        });
    }

    Ok(ModelParameterResult {
        thinking,
        max_output_tokens: effective_max_output,
        audits,
    })
}


fn media_reference(input: &providers::MediaInput) -> Value {
    let source = match &input.source {
        providers::MediaInputSource::Url(url) => json!({
            "kind": "url",
            "url": url.as_str(),
        }),
        providers::MediaInputSource::Base64(data) => json!({
            "kind": "base64",
            "bytes": data.len(),
            "sha256": sha256_hex(data.as_bytes()),
        }),
        providers::MediaInputSource::Bytes(bytes) => json!({
            "kind": "bytes",
            "bytes": bytes.len(),
            "sha256": sha256_hex(bytes),
        }),
        _ => json!({"kind": "unknown"}),
    };
    json!({
        "mime_type": input.mime_type.clone(),
        "name": input.name.clone(),
        "source": source,
    })
}

fn replay_reference(replay: &providers::ReasoningReplay) -> Value {
    let bytes = serde_json::to_vec(&replay.data).unwrap_or_default();
    json!({
        "provider_id": replay.provider_id.clone(),
        "protocol": replay.protocol.as_str(),
        "sha256": sha256_hex(&bytes),
        "bytes": bytes.len(),
    })
}

fn snapshot_block(block: &ViewBlock) -> Value {
    let origin = block_origin_name(&block.origin);
    match &block.content {
        providers::MessageBlock::Text(text) => json!({
            "type": "text",
            "origin": origin,
            "merge_with_prev_text": block.merge_with_prev_text,
            "text": text.clone(),
        }),
        providers::MessageBlock::Thinking { text, replay } => json!({
            "type": "thinking",
            "origin": origin,
            "text": text.clone(),
            "replay": replay.as_ref().map(replay_reference),
        }),
        providers::MessageBlock::ToolCall {
            id,
            name,
            arguments,
        } => json!({
            "type": "tool_call",
            "origin": origin,
            "id": id.clone(),
            "name": name.clone(),
            "arguments": arguments.clone(),
        }),
        providers::MessageBlock::ToolResult {
            id,
            text,
            images,
            failed,
        } => json!({
            "type": "tool_result",
            "origin": origin,
            "id": id.clone(),
            "text": text.clone(),
            "failed": *failed,
            "images": images.iter().map(media_reference).collect::<Vec<_>>(),
        }),
        providers::MessageBlock::Image { input } => json!({
            "type": "image",
            "origin": origin,
            "media": media_reference(input),
        }),
        providers::MessageBlock::Video { input } => json!({
            "type": "video",
            "origin": origin,
            "media": media_reference(input),
        }),
        providers::MessageBlock::Document { input } => json!({
            "type": "document",
            "origin": origin,
            "media": media_reference(input),
        }),
        _ => json!({
            "type": "unknown",
            "origin": origin,
        }),
    }
}

fn snapshot_message(message: &ViewMessage) -> Value {
    let blocks = message
        .blocks
        .iter()
        .map(snapshot_block)
        .collect::<Vec<_>>();
    json!({
        "id": message.id.clone(),
        "role": role_name(message.role),
        "origin": origin_name(message.origin),
        "source_plugin": message.source_plugin.clone(),
        "plugin_context": message.plugin_context_sources.clone(),
        "text": message_visible_text(message),
        "blocks": blocks,
    })
}

pub(crate) fn serialize_request_snapshot<P: SnapshotParameters + ?Sized>(
    view: &RequestView,
    system: Option<&str>,
    parameters: &P,
) -> RequestSnapshot {
    let effective_system = append_system_suffixes(
        system.map(ToOwned::to_owned),
        &view.system_suffixes,
    );
    let messages = view
        .pre_messages
        .iter()
        .chain(view.messages.iter())
        .chain(view.post_messages.iter())
        .map(snapshot_message)
        .collect::<Vec<_>>();
    let tools = view
        .tools
        .iter()
        .map(|tool| {
            json!({
                "name": tool.name.clone(),
                "description": tool.description.clone(),
                "parameters": tool.parameters.clone(),
            })
        })
        .collect::<Vec<_>>();
    let body = json!({
        "system": effective_system,
        "messages": messages,
        "tools": tools,
        "parameters": parameters.snapshot_parameters(),
    });
    let bytes = serde_json::to_vec(&body).unwrap_or_default();
    RequestSnapshot {
        body,
        sha256: sha256_hex(&bytes),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contracts::ContextBudget;
    use crate::extensions::{
        ContextBlockV15, FailurePolicyV15, MessageAppendV15, MessageTextEditV15, PluginRef,
        RequestInsertV15, RequestMessageV15,
    };
    use serde_json::json;

    fn text_block(origin: BlockOrigin, text: &str) -> ViewBlock {
        ViewBlock::text(origin, text)
    }

    fn user_message(id: &str, blocks: Vec<ViewBlock>) -> ViewMessage {
        ViewMessage {
            id: id.to_owned(),
            role: RequestRoleV15::User,
            origin: MessageOriginV15::Conversation,
            source_plugin: None,
            plugin_context_sources: Vec::new(),
            blocks,
        }
    }

    fn assistant_message(id: &str, blocks: Vec<ViewBlock>) -> ViewMessage {
        ViewMessage {
            id: id.to_owned(),
            role: RequestRoleV15::Assistant,
            origin: MessageOriginV15::Conversation,
            source_plugin: None,
            plugin_context_sources: Vec::new(),
            blocks,
        }
    }

    fn tool_message(id: &str, call_id: &str, text: &str) -> ViewMessage {
        ViewMessage {
            id: id.to_owned(),
            role: RequestRoleV15::Tool,
            origin: MessageOriginV15::Conversation,
            source_plugin: None,
            plugin_context_sources: Vec::new(),
            blocks: vec![ViewBlock {
                origin: BlockOrigin::ToolResult,
                merge_with_prev_text: false,
                content: providers::MessageBlock::tool_result(call_id, text, Vec::new(), false),
            }],
        }
    }

    fn plugin_ref(id: &str) -> PluginRef {
        PluginRef {
            id: id.to_owned(),
            name: id.to_owned(),
            version: "1.0.0".to_owned(),
            package_digest: "digest".to_owned(),
        }
    }

    fn plugin_meta(id: &str) -> PluginRequestHookMeta {
        PluginRequestHookMeta {
            plugin: plugin_ref(id),
            overlay_enabled: true,
            overlay_authorized: true,
            params_authorized: true,
            on_failure: FailurePolicyV15::Skip,
            max_context_chars: 8 * 1024,
            timeout_ms: 1000,
        }
    }

    fn compat(requires_reasoning: bool) -> providers::ModelCompat {
        let mut compat = providers::ModelCompat::default();
        compat.requires_reasoning_content_on_assistant_messages = requires_reasoning;
        compat
    }

    fn base_view() -> RequestView {
        RequestView::new(
            vec![user_message(
                "u1",
                vec![text_block(BlockOrigin::UserBody, "hello")],
            )],
            Vec::new(),
        )
    }

    fn extension(overlay: Option<RequestOverlayV15>) -> RequestExtensionV15 {
        RequestExtensionV15 {
            contexts: Vec::new(),
            parameters: Vec::new(),
            overlay,
        }
    }

    fn overlay(edits: Vec<RequestEditV15>) -> RequestOverlayV15 {
        RequestOverlayV15 {
            edits,
            tools: None,
            drop_tool_messages: false,
        }
    }

    fn tool_definition(name: &str) -> providers::ToolDefinition {
        providers::ToolDefinition::new(
            name,
            format!("{name} description"),
            json!({"type": "object"}),
        )
    }

    fn first_text(message: &providers::Message) -> Option<&str> {
        message.blocks.iter().find_map(|block| match block {
            providers::MessageBlock::Text(text) => Some(text.as_str()),
            _ => None,
        })
    }

    fn parameter(id: &str, value: ParameterValueV15) -> ModelParameterValueV15 {
        ModelParameterValueV15 {
            id: id.to_owned(),
            value,
        }
    }

    fn parameter_descriptors() -> Vec<ModelParameterDescriptorV15> {
        vec![
            ModelParameterDescriptorV15 {
                id: "thinking".to_owned(),
                kind: ModelParameterKindV15::Choice,
                choices: vec!["off".into(), "low".into(), "high".into()],
                minimum: None,
                maximum: None,
                default: Some(ParameterValueV15::Choice("low".to_owned())),
                description_key: "plugins.model_param.thinking".to_owned(),
            },
            ModelParameterDescriptorV15 {
                id: "max_output_tokens".to_owned(),
                kind: ModelParameterKindV15::Integer,
                choices: Vec::new(),
                minimum: Some(1.0),
                maximum: Some(32_768.0),
                default: Some(ParameterValueV15::Integer(8192)),
                description_key: "plugins.model_param.max_output_tokens".to_owned(),
            },
        ]
    }

    #[test]
    fn lossless_projection_rejoins_split_text_and_round_trips_provider_messages() {
        let view = RequestView::new(
            vec![ViewMessage {
                id: "u1".to_owned(),
                role: RequestRoleV15::User,
                origin: MessageOriginV15::Conversation,
                source_plugin: None,
                plugin_context_sources: Vec::new(),
                blocks: vec![
                    text_block(BlockOrigin::UserBody, "Hello, "),
                    ViewBlock {
                        origin: BlockOrigin::HostAttachment,
                        merge_with_prev_text: true,
                        content: providers::MessageBlock::text("world!"),
                    },
                    ViewBlock {
                        origin: BlockOrigin::HostMention,
                        merge_with_prev_text: true,
                        content: providers::MessageBlock::text("\nLine two"),
                    },
                ],
            }],
            vec![tool_definition("read")],
        );
        let projected = view.project_messages();
        assert_eq!(projected.len(), 1);
        assert_eq!(projected[0].role, providers::MessageRole::User);
        assert_eq!(
            projected[0].blocks,
            vec![providers::MessageBlock::text("Hello, world!\nLine two")]
        );

        let original = vec![
            providers::Message::new(
                providers::MessageRole::User,
                vec![
                    providers::MessageBlock::text("hi"),
                    providers::MessageBlock::image(providers::MediaInput::bytes(
                        "image/png",
                        vec![1, 2, 3],
                    )),
                ],
            ),
            providers::Message::new(
                providers::MessageRole::Assistant,
                vec![
                    providers::MessageBlock::thinking("plan", None),
                    providers::MessageBlock::text("answer"),
                    providers::MessageBlock::tool_call("c1", "read", json!({"path": "a"})),
                ],
            ),
            providers::Message::new(
                providers::MessageRole::Tool,
                vec![providers::MessageBlock::tool_result(
                    "c1",
                    "result",
                    Vec::new(),
                    false,
                )],
            ),
        ];
        let view = RequestView::from_messages(original.clone()).with_tools(vec![tool_definition("read")]);
        assert_eq!(view.project_messages(), original);
    }

    #[test]
    fn metadata_uses_visible_text_and_tool_names_only() {
        let view = RequestView::new(
            vec![
                user_message(
                    "u1",
                    vec![text_block(BlockOrigin::UserBody, "hello")],
                ),
                assistant_message(
                    "a1",
                    vec![
                        ViewBlock {
                            origin: BlockOrigin::AssistantThinking,
                            merge_with_prev_text: false,
                            content: providers::MessageBlock::thinking("think", None),
                        },
                        text_block(BlockOrigin::AssistantText, "visible"),
                        ViewBlock {
                            origin: BlockOrigin::AssistantToolCall,
                            merge_with_prev_text: false,
                            content: providers::MessageBlock::tool_call(
                                "c1",
                                "read",
                                json!({"long": "arguments-do-not-count"}),
                            ),
                        },
                    ],
                ),
                tool_message("t1", "c1", "result"),
            ],
            vec![tool_definition("read")],
        );
        let (messages, tools) = view.metadata();
        assert_eq!(messages.len(), 3);
        assert_eq!(messages[0].text_chars, 5);
        assert_eq!(messages[1].text_chars, 7);
        assert_eq!(messages[1].tool_names, vec!["read".to_owned()]);
        assert_eq!(messages[2].text_chars, 6);
        assert_eq!(messages[2].tool_names, vec!["read".to_owned()]);
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0].name, "read");
        assert_eq!(
            tools[0].description_chars,
            "read description".chars().count() as u32
        );
    }

    #[test]
    fn replace_text_preserves_host_plugin_thinking_media_and_tool_result_fields() {
        let image = providers::MediaInput::bytes("image/png", vec![9, 8, 7]);
        let mut view = RequestView::new(
            vec![
                user_message(
                    "u1",
                    vec![
                        text_block(BlockOrigin::HostAttachment, "attachment"),
                        text_block(BlockOrigin::UserBody, "original"),
                        ViewBlock {
                            origin: BlockOrigin::HostMention,
                            merge_with_prev_text: true,
                            content: providers::MessageBlock::text("mention"),
                        },
                        text_block(BlockOrigin::ProjectData, "project"),
                        text_block(
                            BlockOrigin::PluginContext {
                                plugin_id: "legacy".to_owned(),
                            },
                            "legacy context",
                        ),
                        text_block(BlockOrigin::HostNote, "note"),
                    ],
                ),
                assistant_message(
                    "a1",
                    vec![
                        ViewBlock {
                            origin: BlockOrigin::AssistantThinking,
                            merge_with_prev_text: false,
                            content: providers::MessageBlock::thinking(
                                "plan",
                                Some(providers::ReasoningReplay::new(
                                    "openai",
                                    providers::Protocol::OpenAiCompletions,
                                    json!({"id": "replay"}),
                                )),
                            ),
                        },
                        text_block(BlockOrigin::AssistantText, "old answer"),
                        ViewBlock {
                            origin: BlockOrigin::HostAttachment,
                            merge_with_prev_text: false,
                            content: providers::MessageBlock::image(image.clone()),
                        },
                        ViewBlock {
                            origin: BlockOrigin::AssistantToolCall,
                            merge_with_prev_text: false,
                            content: providers::MessageBlock::tool_call("c1", "read", json!({})),
                        },
                    ],
                ),
                ViewMessage {
                    id: "t1".to_owned(),
                    role: RequestRoleV15::Tool,
                    origin: MessageOriginV15::Conversation,
                    source_plugin: None,
                    plugin_context_sources: Vec::new(),
                    blocks: vec![ViewBlock {
                        origin: BlockOrigin::ToolResult,
                        merge_with_prev_text: false,
                        content: providers::MessageBlock::tool_result(
                            "c1",
                            "old result",
                            vec![image.clone()],
                            true,
                        ),
                    }],
                },
            ],
            Vec::new(),
        );
        let ext = extension(Some(overlay(vec![
            RequestEditV15::ReplaceText(MessageTextEditV15 {
                id: "u1".to_owned(),
                text: "new".to_owned(),
            }),
            RequestEditV15::ReplaceText(MessageTextEditV15 {
                id: "a1".to_owned(),
                text: "new answer".to_owned(),
            }),
            RequestEditV15::ReplaceText(MessageTextEditV15 {
                id: "t1".to_owned(),
                text: "new result".to_owned(),
            }),
        ])));
        let outcome = apply_plugin_extension(
            &mut view,
            &plugin_meta("p"),
            &ext,
            1,
            "model",
            None,
            &compat(false),
        )
        .expect("overlay applies");
        assert!(outcome.overlay_audit.applied);

        let user_blocks = &view.messages[0].blocks;
        let origins: Vec<BlockOrigin> = user_blocks
            .iter()
            .map(|block| block.origin.clone())
            .collect();
        assert_eq!(
            origins,
            vec![
                BlockOrigin::HostAttachment,
                BlockOrigin::UserBody,
                BlockOrigin::HostMention,
                BlockOrigin::ProjectData,
                BlockOrigin::PluginContext {
                    plugin_id: "legacy".to_owned()
                },
                BlockOrigin::HostNote,
            ]
        );
        assert_eq!(
            user_blocks[0].content,
            providers::MessageBlock::text("attachment")
        );
        assert_eq!(
            user_blocks[1].content,
            providers::MessageBlock::text("new")
        );
        assert_eq!(
            user_blocks[2].content,
            providers::MessageBlock::text("mention")
        );
        assert_eq!(
            user_blocks[3].content,
            providers::MessageBlock::text("project")
        );
        assert_eq!(
            user_blocks[4].content,
            providers::MessageBlock::text("legacy context")
        );
        assert_eq!(
            user_blocks[5].content,
            providers::MessageBlock::text("note")
        );

        let assistant_blocks = &view.messages[1].blocks;
        assert_eq!(assistant_blocks[0].origin, BlockOrigin::AssistantThinking);
        assert_eq!(assistant_blocks[1].origin, BlockOrigin::AssistantText);
        assert_eq!(
            assistant_blocks[1].content,
            providers::MessageBlock::text("new answer")
        );
        assert_eq!(assistant_blocks[2].content, providers::MessageBlock::image(image.clone()));
        assert_eq!(assistant_blocks[3].origin, BlockOrigin::AssistantToolCall);

        let tool_block = &view.messages[2].blocks[0];
        assert_eq!(
            tool_block.content,
            providers::MessageBlock::tool_result(
                "c1",
                "new result",
                vec![image],
                true,
            )
        );
        assert_eq!(outcome.overlay_audit.edits.len(), 3);
        assert!(outcome.overlay_audit.edits.iter().all(|edit| !edit.truncated));
    }

    #[test]
    fn append_text_and_append_last_user_target_the_right_message() {
        let mut view = RequestView::new(
            vec![
                ViewMessage {
                    id: "summary".to_owned(),
                    role: RequestRoleV15::User,
                    origin: MessageOriginV15::HostGenerated,
                    source_plugin: None,
                    plugin_context_sources: Vec::new(),
                    blocks: vec![text_block(BlockOrigin::HostNote, "summary")],
                },
                user_message(
                    "u1",
                    vec![text_block(BlockOrigin::UserBody, "first")],
                ),
                assistant_message(
                    "a1",
                    vec![
                        ViewBlock {
                            origin: BlockOrigin::AssistantThinking,
                            merge_with_prev_text: false,
                            content: providers::MessageBlock::thinking("plan", None),
                        },
                        text_block(BlockOrigin::AssistantText, "answer"),
                        ViewBlock {
                            origin: BlockOrigin::AssistantToolCall,
                            merge_with_prev_text: false,
                            content: providers::MessageBlock::tool_call("c1", "read", json!({})),
                        },
                    ],
                ),
                tool_message("t1", "c1", "output"),
                ViewMessage {
                    id: "plugin-user".to_owned(),
                    role: RequestRoleV15::User,
                    origin: MessageOriginV15::PluginInserted,
                    source_plugin: Some("other".to_owned()),
                    plugin_context_sources: Vec::new(),
                    blocks: vec![text_block(BlockOrigin::InsertedText, "plugin text")],
                },
                user_message(
                    "u2",
                    vec![text_block(BlockOrigin::UserBody, "last")],
                ),
            ],
            Vec::new(),
        );
        let ext = extension(Some(overlay(vec![
            RequestEditV15::AppendText(MessageAppendV15 {
                id: "u1".to_owned(),
                text: " one".to_owned(),
            }),
            RequestEditV15::AppendText(MessageAppendV15 {
                id: "a1".to_owned(),
                text: " more".to_owned(),
            }),
            RequestEditV15::AppendText(MessageAppendV15 {
                id: "t1".to_owned(),
                text: "tail".to_owned(),
            }),
            RequestEditV15::AppendLastUser("!!".to_owned()),
        ])));
        apply_plugin_extension(
            &mut view,
            &plugin_meta("p"),
            &ext,
            1,
            "model",
            None,
            &compat(false),
        )
        .expect("append overlay applies");
        assert_eq!(
            view.messages[1].blocks[0].content,
            providers::MessageBlock::text("first one")
        );
        let assistant_blocks = &view.messages[2].blocks;
        let last_assistant_block = assistant_blocks.last().expect("assistant block");
        assert_eq!(last_assistant_block.origin, BlockOrigin::AssistantText);
        assert_eq!(
            last_assistant_block.content,
            providers::MessageBlock::text(" more")
        );
        assert_eq!(
            view.messages[3].blocks[0].content,
            providers::MessageBlock::tool_result("c1", "output\ntail", Vec::new(), false)
        );
        assert_eq!(
            view.messages[4].blocks[0].content,
            providers::MessageBlock::text("plugin text")
        );
        assert_eq!(
            view.messages[5].blocks[0].content,
            providers::MessageBlock::text("last!!")
        );

        let mut no_last_user = RequestView::new(
            vec![ViewMessage {
                id: "summary".to_owned(),
                role: RequestRoleV15::User,
                origin: MessageOriginV15::HostGenerated,
                source_plugin: None,
                plugin_context_sources: Vec::new(),
                blocks: vec![text_block(BlockOrigin::HostNote, "summary")],
            }],
            Vec::new(),
        );
        let before = no_last_user.clone();
        let error = apply_plugin_extension(
            &mut no_last_user,
            &plugin_meta("p"),
            &extension(Some(overlay(vec![RequestEditV15::AppendLastUser(
                "!!".to_owned(),
            )]))),
            1,
            "model",
            None,
            &compat(false),
        )
        .unwrap_err();
        assert!(matches!(error, OverlayError::Invalid(_)));
        assert_eq!(no_last_user, before);
    }

    #[test]
    fn cross_plugin_and_legacy_plugin_context_removal_are_rejected_transactionally() {
        let own_other = ViewMessage {
            id: "other-message".to_owned(),
            role: RequestRoleV15::User,
            origin: MessageOriginV15::PluginInserted,
            source_plugin: Some("other".to_owned()),
            plugin_context_sources: Vec::new(),
            blocks: vec![text_block(BlockOrigin::InsertedText, "other plugin")],
        };
        let mut view = RequestView::new(
            vec![
                user_message(
                    "u1",
                    vec![text_block(BlockOrigin::UserBody, "hello")],
                ),
                own_other,
            ],
            Vec::new(),
        );
        let before = view.clone();
        let ext = RequestExtensionV15 {
            contexts: vec![ContextBlockV15 {
                id: "ctx-1".to_owned(),
                position: ContextPositionV15::PreMessages,
                label: "Context".to_owned(),
                text: "context body".to_owned(),
            }],
            parameters: Vec::new(),
            overlay: Some(overlay(vec![RequestEditV15::ReplaceText(
                MessageTextEditV15 {
                    id: "other-message".to_owned(),
                    text: "hijacked".to_owned(),
                },
            )])),
        };
        let error = apply_plugin_extension(
            &mut view,
            &plugin_meta("p"),
            &ext,
            1,
            "model",
            None,
            &compat(false),
        )
        .unwrap_err();
        assert!(matches!(error, OverlayError::Invalid(_)));
        assert_eq!(view, before);

        let mut legacy = user_message(
            "u-legacy",
            vec![
                text_block(BlockOrigin::UserBody, "hello"),
                text_block(
                    BlockOrigin::PluginContext {
                        plugin_id: "legacy.plugin".to_owned(),
                    },
                    "persisted context",
                ),
            ],
        );
        legacy.plugin_context_sources = vec!["legacy.plugin".to_owned()];
        let mut view = RequestView::new(vec![legacy], Vec::new());
        let before = view.clone();
        let error = apply_plugin_extension(
            &mut view,
            &plugin_meta("p"),
            &extension(Some(overlay(vec![RequestEditV15::RemoveMessage(
                "u-legacy".to_owned(),
            )]))),
            1,
            "model",
            None,
            &compat(false),
        )
        .unwrap_err();
        assert!(matches!(error, OverlayError::Invalid(_)));
        assert_eq!(view, before);

        let mut own = RequestView::new(
            vec![
                user_message(
                    "u1",
                    vec![text_block(BlockOrigin::UserBody, "hello")],
                ),
                ViewMessage {
                    id: "own-message".to_owned(),
                    role: RequestRoleV15::User,
                    origin: MessageOriginV15::PluginInserted,
                    source_plugin: Some("p".to_owned()),
                    plugin_context_sources: Vec::new(),
                    blocks: vec![text_block(BlockOrigin::InsertedText, "own plugin")],
                },
            ],
            Vec::new(),
        );
        apply_plugin_extension(
            &mut own,
            &plugin_meta("p"),
            &extension(Some(overlay(vec![RequestEditV15::RemoveMessage(
                "own-message".to_owned(),
            )]))),
            1,
            "model",
            None,
            &compat(false),
        )
        .expect("own inserted message can be removed");
        assert_eq!(own.messages.len(), 1);
        assert_eq!(own.messages[0].id, "u1");
    }

    #[test]
    fn insert_messages_relocates_out_of_tool_call_result_gap() {
        let mut view = RequestView::new(
            vec![
                user_message(
                    "u1",
                    vec![text_block(BlockOrigin::UserBody, "hello")],
                ),
                assistant_message(
                    "a1",
                    vec![
                        text_block(BlockOrigin::AssistantText, "calling"),
                        ViewBlock {
                            origin: BlockOrigin::AssistantToolCall,
                            merge_with_prev_text: false,
                            content: providers::MessageBlock::tool_call("c1", "read", json!({})),
                        },
                    ],
                ),
                tool_message("t1", "c1", "result"),
            ],
            vec![tool_definition("read")],
        );
        let ext = extension(Some(overlay(vec![RequestEditV15::InsertMessages(
            RequestInsertV15 {
                position: InsertPositionV15::Before("t1".to_owned()),
                messages: vec![RequestMessageV15 {
                    role: InsertRoleV15::User,
                    text: "inserted".to_owned(),
                }],
            },
        )])));
        let outcome = apply_plugin_extension(
            &mut view,
            &plugin_meta("p"),
            &ext,
            3,
            "model",
            None,
            &compat(false),
        )
        .expect("relocated insert applies");
        let ids: Vec<&str> = view.messages.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, vec!["u1", "a1", "t1", "plugin:p:3:0"]);
        assert!(
            outcome
                .overlay_audit
                .repairs
                .contains(&REPAIR_RELOCATED_INSERT.to_owned())
        );
        let inserted = &view.messages[3];
        assert_eq!(inserted.role, RequestRoleV15::User);
        assert_eq!(inserted.origin, MessageOriginV15::PluginInserted);
        assert_eq!(inserted.source_plugin.as_deref(), Some("p"));
        assert_eq!(inserted.blocks[0].origin, BlockOrigin::InsertedText);
        assert_eq!(
            inserted.blocks[0].content,
            providers::MessageBlock::text("inserted")
        );
        assert_eq!(outcome.overlay_audit.inserted_ids.len(), 1);
        assert_eq!(outcome.overlay_audit.inserted_ids[0].id, "plugin:p:3:0");

        let ext = extension(Some(overlay(vec![RequestEditV15::InsertMessages(
            RequestInsertV15 {
                position: InsertPositionV15::After("a1".to_owned()),
                messages: vec![RequestMessageV15 {
                    role: InsertRoleV15::Assistant,
                    text: "after assistant".to_owned(),
                }],
            },
        )])));
        let outcome = apply_plugin_extension(
            &mut view,
            &plugin_meta("p"),
            &ext,
            4,
            "model",
            None,
            &compat(false),
        )
        .expect("after-assistant insert relocates");
        let ids: Vec<&str> = view.messages.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(
            ids,
            vec!["u1", "a1", "t1", "plugin:p:4:0", "plugin:p:3:0"]
        );
        assert!(
            outcome
                .overlay_audit
                .repairs
                .contains(&REPAIR_RELOCATED_INSERT.to_owned())
        );
    }

    #[test]
    fn insert_message_ids_skip_existing_build_indices() {
        let mut view = RequestView::new(
            vec![
                user_message(
                    "u1",
                    vec![text_block(BlockOrigin::UserBody, "hello")],
                ),
                ViewMessage {
                    id: "plugin:p:2:0".to_owned(),
                    role: RequestRoleV15::User,
                    origin: MessageOriginV15::PluginInserted,
                    source_plugin: Some("p".to_owned()),
                    plugin_context_sources: Vec::new(),
                    blocks: vec![text_block(BlockOrigin::InsertedText, "existing zero")],
                },
                ViewMessage {
                    id: "plugin:p:2:2".to_owned(),
                    role: RequestRoleV15::User,
                    origin: MessageOriginV15::PluginInserted,
                    source_plugin: Some("p".to_owned()),
                    plugin_context_sources: Vec::new(),
                    blocks: vec![text_block(BlockOrigin::InsertedText, "existing two")],
                },
            ],
            Vec::new(),
        );
        let ext = extension(Some(overlay(vec![RequestEditV15::InsertMessages(
            RequestInsertV15 {
                position: InsertPositionV15::End,
                messages: vec![RequestMessageV15 {
                    role: InsertRoleV15::User,
                    text: "new".to_owned(),
                }],
            },
        )])));
        let outcome = apply_plugin_extension(
            &mut view,
            &plugin_meta("p"),
            &ext,
            2,
            "model",
            None,
            &compat(false),
        )
        .expect("insert applies");
        assert_eq!(outcome.overlay_audit.inserted_ids[0].id, "plugin:p:2:3");
        let ids: Vec<&str> = view.messages.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(
            ids,
            vec!["u1", "plugin:p:2:0", "plugin:p:2:2", "plugin:p:2:3"]
        );
    }

    #[test]
    fn drop_tool_messages_strips_tool_calls_and_removes_thinking_only_assistant() {
        let mut view = RequestView::new(
            vec![
                user_message(
                    "u1",
                    vec![text_block(BlockOrigin::UserBody, "hello")],
                ),
                assistant_message(
                    "thinking-only",
                    vec![
                        ViewBlock {
                            origin: BlockOrigin::AssistantThinking,
                            merge_with_prev_text: false,
                            content: providers::MessageBlock::thinking("plan", None),
                        },
                        ViewBlock {
                            origin: BlockOrigin::AssistantToolCall,
                            merge_with_prev_text: false,
                            content: providers::MessageBlock::tool_call("c1", "read", json!({})),
                        },
                    ],
                ),
                tool_message("t1", "c1", "result"),
                assistant_message(
                    "kept",
                    vec![
                        ViewBlock {
                            origin: BlockOrigin::AssistantThinking,
                            merge_with_prev_text: false,
                            content: providers::MessageBlock::thinking("plan two", None),
                        },
                        text_block(BlockOrigin::AssistantText, "kept answer"),
                        ViewBlock {
                            origin: BlockOrigin::AssistantToolCall,
                            merge_with_prev_text: false,
                            content: providers::MessageBlock::tool_call("c2", "read", json!({})),
                        },
                    ],
                ),
                tool_message("t2", "c2", "result two"),
            ],
            Vec::new(),
        );
        let ext = extension(Some(RequestOverlayV15 {
            edits: Vec::new(),
            tools: None,
            drop_tool_messages: true,
        }));
        let outcome = apply_plugin_extension(
            &mut view,
            &plugin_meta("p"),
            &ext,
            1,
            "model",
            None,
            &compat(false),
        )
        .expect("drop tool messages applies");
        assert!(outcome.overlay_audit.drop_tool_messages);
        let ids: Vec<&str> = view.messages.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, vec!["u1", "kept"]);
        let kept = &view.messages[1];
        assert_eq!(kept.blocks.len(), 2);
        assert_eq!(kept.blocks[0].origin, BlockOrigin::AssistantThinking);
        assert_eq!(kept.blocks[1].origin, BlockOrigin::AssistantText);
        assert!(kept.blocks.iter().all(|block| !matches!(
            &block.content,
            providers::MessageBlock::ToolCall { .. }
        )));
    }

    #[test]
    fn tool_pairing_repair_synthesizes_missing_results_and_removes_orphans() {
        let mut messages = vec![
            user_message(
                "u1",
                vec![text_block(BlockOrigin::UserBody, "hello")],
            ),
            assistant_message(
                "a1",
                vec![
                    ViewBlock {
                        origin: BlockOrigin::AssistantToolCall,
                        merge_with_prev_text: false,
                        content: providers::MessageBlock::tool_call("c1", "read", json!({})),
                    },
                    ViewBlock {
                        origin: BlockOrigin::AssistantToolCall,
                        merge_with_prev_text: false,
                        content: providers::MessageBlock::tool_call("c2", "read", json!({})),
                    },
                ],
            ),
            tool_message("t1", "c1", "ok"),
            tool_message("orphan", "unknown-call", "orphan"),
            user_message(
                "u2",
                vec![text_block(BlockOrigin::UserBody, "next")],
            ),
        ];
        let mut repairs = Vec::new();
        repair_tool_pairing(&mut messages, &mut repairs);
        let ids: Vec<&str> = messages.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, vec!["u1", "a1", "t1", "host:missing-result:c2", "u2"]);
        assert!(repairs.contains(&REPAIR_MISSING_TOOL_RESULT.to_owned()));
        assert!(repairs.contains(&REPAIR_ORPHAN_TOOL_RESULT.to_owned()));
        let synthetic = &messages[3];
        assert_eq!(synthetic.role, RequestRoleV15::Tool);
        assert_eq!(synthetic.origin, MessageOriginV15::HostGenerated);
        assert_eq!(
            synthetic.blocks[0].content,
            providers::MessageBlock::tool_result(
                "c2",
                MISSING_TOOL_RESULT_TEXT,
                Vec::new(),
                true,
            )
        );

        let mut view = RequestView::new(
            vec![
                user_message(
                    "u1",
                    vec![text_block(BlockOrigin::UserBody, "hello")],
                ),
                assistant_message(
                    "a1",
                    vec![
                        text_block(BlockOrigin::AssistantText, "calling"),
                        ViewBlock {
                            origin: BlockOrigin::AssistantToolCall,
                            merge_with_prev_text: false,
                            content: providers::MessageBlock::tool_call(
                                "c1",
                                "read",
                                json!({}),
                            ),
                        },
                    ],
                ),
                tool_message("t1", "c1", "result"),
            ],
            Vec::new(),
        );
        let outcome = apply_plugin_extension(
            &mut view,
            &plugin_meta("p"),
            &extension(Some(overlay(vec![RequestEditV15::RemoveMessage(
                "t1".to_owned(),
            )]))),
            1,
            "model",
            None,
            &compat(false),
        )
        .expect("removing a tool result is repaired");
        let ids: Vec<&str> = view.messages.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, vec!["u1", "a1", "host:missing-result:c1"]);
        assert!(
            outcome
                .overlay_audit
                .repairs
                .contains(&REPAIR_MISSING_TOOL_RESULT.to_owned())
        );
        assert_eq!(
            view.messages[2].blocks[0].content,
            providers::MessageBlock::tool_result(
                "c1",
                MISSING_TOOL_RESULT_TEXT,
                Vec::new(),
                true,
            )
        );
    }

    #[test]
    fn tools_only_shrinks_and_keep_does_not_restore_removed_tools() {
        let mut view = RequestView::new(
            vec![user_message(
                "u1",
                vec![text_block(BlockOrigin::UserBody, "hello")],
            )],
            vec![
                tool_definition("alpha"),
                tool_definition("beta"),
                tool_definition("gamma"),
            ],
        );
        let ext = extension(Some(RequestOverlayV15 {
            edits: Vec::new(),
            tools: Some(RequestToolSetV15::Only(vec![
                "alpha".to_owned(),
                "gamma".to_owned(),
            ])),
            drop_tool_messages: false,
        }));
        let outcome = apply_plugin_extension(
            &mut view,
            &plugin_meta("p"),
            &ext,
            1,
            "model",
            None,
            &compat(false),
        )
        .expect("only tools applies");
        assert_eq!(
            outcome.overlay_audit.tools_before,
            vec!["alpha".to_owned(), "beta".to_owned(), "gamma".to_owned()]
        );
        assert_eq!(
            outcome.overlay_audit.tools_after,
            vec!["alpha".to_owned(), "gamma".to_owned()]
        );
        let names: Vec<&str> = view.tools.iter().map(|tool| tool.name.as_str()).collect();
        assert_eq!(names, vec!["alpha", "gamma"]);

        let ext = extension(Some(RequestOverlayV15 {
            edits: Vec::new(),
            tools: Some(RequestToolSetV15::Keep),
            drop_tool_messages: false,
        }));
        apply_plugin_extension(
            &mut view,
            &plugin_meta("q"),
            &ext,
            1,
            "model",
            None,
            &compat(false),
        )
        .expect("keep tools applies");
        let names: Vec<&str> = view.tools.iter().map(|tool| tool.name.as_str()).collect();
        assert_eq!(names, vec!["alpha", "gamma"]);

        let before = view.clone();
        for names in [
            vec!["alpha".to_owned(), "alpha".to_owned()],
            vec!["missing".to_owned()],
        ] {
            let ext = extension(Some(RequestOverlayV15 {
                edits: Vec::new(),
                tools: Some(RequestToolSetV15::Only(names)),
                drop_tool_messages: false,
            }));
            let error = apply_plugin_extension(
                &mut view,
                &plugin_meta("p"),
                &ext,
                1,
                "model",
                None,
                &compat(false),
            )
            .unwrap_err();
            assert!(matches!(error, OverlayError::Invalid(_)));
            assert_eq!(view, before);
        }

        let ext = extension(Some(RequestOverlayV15 {
            edits: Vec::new(),
            tools: Some(RequestToolSetV15::None),
            drop_tool_messages: false,
        }));
        apply_plugin_extension(
            &mut view,
            &plugin_meta("p"),
            &ext,
            1,
            "model",
            None,
            &compat(false),
        )
        .expect("none tools applies");
        assert!(view.tools.is_empty());
    }

    #[test]
    fn unauthorized_and_disabled_extension_parts_are_stripped_without_failing() {
        let make_extension = || RequestExtensionV15 {
            contexts: vec![ContextBlockV15 {
                id: "c1".to_owned(),
                position: ContextPositionV15::PreMessages,
                label: "Context".to_owned(),
                text: "context".to_owned(),
            }],
            parameters: vec![parameter(
                "thinking",
                ParameterValueV15::Choice("high".to_owned()),
            )],
            overlay: Some(overlay(vec![RequestEditV15::ReplaceText(
                MessageTextEditV15 {
                    id: "u1".to_owned(),
                    text: "changed".to_owned(),
                },
            )])),
        };

        let mut view = base_view();
        let mut meta = plugin_meta("p");
        meta.overlay_authorized = false;
        meta.params_authorized = false;
        let outcome = apply_plugin_extension(
            &mut view,
            &meta,
            &make_extension(),
            1,
            "model",
            None,
            &compat(false),
        )
        .expect("unauthorized parts are stripped");
        assert!(outcome.overlay_audit.submitted);
        assert!(!outcome.overlay_audit.applied);
        assert_eq!(
            outcome.overlay_audit.reason.as_deref(),
            Some("unauthorized")
        );
        assert!(outcome.parameter_audit.submitted);
        assert!(!outcome.parameter_audit.applied);
        assert_eq!(
            outcome.parameter_audit.reason.as_deref(),
            Some("unauthorized")
        );
        assert!(outcome.authorized_parameters.is_empty());
        assert_eq!(outcome.contexts.len(), 1);
        assert_eq!(view.messages[0].blocks[0].content, providers::MessageBlock::text("hello"));

        let mut view = base_view();
        let mut meta = plugin_meta("p");
        meta.overlay_enabled = false;
        let outcome = apply_plugin_extension(
            &mut view,
            &meta,
            &make_extension(),
            1,
            "model",
            None,
            &compat(false),
        )
        .expect("disabled overlay is stripped");
        assert_eq!(
            outcome.overlay_audit.reason.as_deref(),
            Some("not_enabled")
        );
        assert!(!outcome.overlay_audit.applied);
        assert_eq!(outcome.authorized_parameters.len(), 1);
        assert!(outcome.parameter_audit.applied);
        assert_eq!(view.messages[0].blocks[0].content, providers::MessageBlock::text("hello"));

        let mut view = base_view();
        let mut meta = plugin_meta("p");
        meta.params_authorized = false;
        let outcome = apply_plugin_extension(
            &mut view,
            &meta,
            &make_extension(),
            1,
            "model",
            None,
            &compat(false),
        )
        .expect("unauthorized params are stripped while overlay applies");
        assert!(outcome.overlay_audit.applied);
        assert_eq!(outcome.overlay_audit.reason, None);
        assert!(!outcome.parameter_audit.applied);
        assert_eq!(
            outcome.parameter_audit.reason.as_deref(),
            Some("unauthorized")
        );
        assert!(outcome.authorized_parameters.is_empty());
        assert_eq!(view.messages[0].blocks[0].content, providers::MessageBlock::text("changed"));
    }

    #[test]
    fn contexts_validate_limits_and_project_in_pre_user_post_order() {
        let mut view = RequestView::new(
            vec![user_message(
                "u1",
                vec![text_block(BlockOrigin::UserBody, "hello")],
            )],
            vec![tool_definition("read")],
        );
        let mut meta = plugin_meta("p");
        meta.max_context_chars = 1024;
        let ext = RequestExtensionV15 {
            contexts: vec![
                ContextBlockV15 {
                    id: "sys".to_owned(),
                    position: ContextPositionV15::SystemSuffix,
                    label: "Sys".to_owned(),
                    text: "sys".to_owned(),
                },
                ContextBlockV15 {
                    id: "pre".to_owned(),
                    position: ContextPositionV15::PreMessages,
                    label: "Pre".to_owned(),
                    text: "pre".to_owned(),
                },
                ContextBlockV15 {
                    id: "post".to_owned(),
                    position: ContextPositionV15::PostMessages,
                    label: "Post".to_owned(),
                    text: "post".to_owned(),
                },
            ],
            parameters: Vec::new(),
            overlay: None,
        };
        let outcome = apply_plugin_extension(
            &mut view,
            &meta,
            &ext,
            7,
            "model",
            Some("base"),
            &compat(false),
        )
        .expect("contexts apply");
        assert_eq!(outcome.contexts.len(), 3);
        assert_eq!(view.system_suffixes.len(), 1);
        assert_eq!(view.pre_messages.len(), 1);
        assert_eq!(view.post_messages.len(), 1);
        assert_eq!(view.pre_messages[0].id, "ctx:p:7:1");
        assert_eq!(view.post_messages[0].id, "ctx:p:7:2");
        assert_eq!(view.pre_messages[0].role, RequestRoleV15::Context);
        assert_eq!(view.pre_messages[0].origin, MessageOriginV15::PluginContext);
        assert_eq!(view.pre_messages[0].source_plugin.as_deref(), Some("p"));

        let request = view.project_to_text_request(
            "model",
            Some("base".to_owned()),
            None,
            None,
            None,
        );
        assert_eq!(
            request.system.as_deref(),
            Some(
                "base\n\n<plugin_context plugin=\"p\" label=\"Sys\">\nsys\n</plugin_context>"
            )
        );
        assert_eq!(request.messages.len(), 3);
        assert_eq!(
            first_text(&request.messages[0]),
            Some("<plugin_context plugin=\"p\" label=\"Pre\">\npre\n</plugin_context>")
        );
        assert_eq!(
            first_text(&request.messages[2]),
            Some("<plugin_context plugin=\"p\" label=\"Post\">\npost\n</plugin_context>")
        );
        let (messages, _) = view.metadata();
        assert_eq!(messages.len(), 3);
        assert_eq!(messages[0].id, "ctx:p:7:1");
        assert_eq!(messages[0].text_chars, 3);
        assert_eq!(messages[1].id, "u1");
        assert_eq!(messages[2].id, "ctx:p:7:2");
        assert_eq!(messages[2].text_chars, 4);

        let mut invalid_view = base_view();
        let before = invalid_view.clone();
        let duplicate = RequestExtensionV15 {
            contexts: vec![
                ContextBlockV15 {
                    id: "dup".to_owned(),
                    position: ContextPositionV15::SystemSuffix,
                    label: "One".to_owned(),
                    text: "one".to_owned(),
                },
                ContextBlockV15 {
                    id: "dup".to_owned(),
                    position: ContextPositionV15::PostMessages,
                    label: "Two".to_owned(),
                    text: "two".to_owned(),
                },
            ],
            parameters: Vec::new(),
            overlay: None,
        };
        let error = apply_plugin_extension(
            &mut invalid_view,
            &plugin_meta("p"),
            &duplicate,
            1,
            "model",
            None,
            &compat(false),
        )
        .unwrap_err();
        assert!(matches!(error, OverlayError::Invalid(_)));
        assert_eq!(invalid_view, before);

        let mut invalid_meta = plugin_meta("p");
        invalid_meta.max_context_chars = 4;
        let too_large = RequestExtensionV15 {
            contexts: vec![ContextBlockV15 {
                id: "large".to_owned(),
                position: ContextPositionV15::SystemSuffix,
                label: "L".to_owned(),
                text: "12345".to_owned(),
            }],
            parameters: Vec::new(),
            overlay: None,
        };
        let error = apply_plugin_extension(
            &mut invalid_view,
            &invalid_meta,
            &too_large,
            1,
            "model",
            None,
            &compat(false),
        )
        .unwrap_err();
        assert!(matches!(error, OverlayError::Invalid(_)));

        let mut per_plugin_meta = plugin_meta("p");
        per_plugin_meta.max_context_chars = 10;
        let per_plugin_limit = RequestExtensionV15 {
            contexts: vec![
                ContextBlockV15 {
                    id: "one".to_owned(),
                    position: ContextPositionV15::SystemSuffix,
                    label: "One".to_owned(),
                    text: "123456".to_owned(),
                },
                ContextBlockV15 {
                    id: "two".to_owned(),
                    position: ContextPositionV15::PostMessages,
                    label: "Two".to_owned(),
                    text: "12345".to_owned(),
                },
            ],
            parameters: Vec::new(),
            overlay: None,
        };
        let error = apply_plugin_extension(
            &mut invalid_view,
            &per_plugin_meta,
            &per_plugin_limit,
            1,
            "model",
            None,
            &compat(false),
        )
        .unwrap_err();
        assert!(matches!(error, OverlayError::Invalid(_)));

        let mut total_view = base_view();
        let big_text = "a".repeat(MAX_PLUGIN_CONTEXT_BYTES);
        for index in 0..4 {
            let mut meta = plugin_meta(&format!("plugin-{index}"));
            meta.max_context_chars = MAX_PLUGIN_CONTEXT_BYTES as u32;
            let ext = RequestExtensionV15 {
                contexts: vec![ContextBlockV15 {
                    id: format!("ctx-{index}"),
                    position: ContextPositionV15::SystemSuffix,
                    label: "Big".to_owned(),
                    text: big_text.clone(),
                }],
                parameters: Vec::new(),
                overlay: None,
            };
            apply_plugin_extension(
                &mut total_view,
                &meta,
                &ext,
                1,
                "model",
                None,
                &compat(false),
            )
            .expect("within total context budget");
        }
        let before = total_view.clone();
        let mut meta = plugin_meta("plugin-5");
        meta.max_context_chars = MAX_PLUGIN_CONTEXT_BYTES as u32;
        let ext = RequestExtensionV15 {
            contexts: vec![ContextBlockV15 {
                id: "ctx-5".to_owned(),
                position: ContextPositionV15::SystemSuffix,
                label: "Big".to_owned(),
                text: big_text,
            }],
            parameters: Vec::new(),
            overlay: None,
        };
        let error = apply_plugin_extension(
            &mut total_view,
            &meta,
            &ext,
            1,
            "model",
            None,
            &compat(false),
        )
        .unwrap_err();
        assert!(matches!(error, OverlayError::Invalid(_)));
        assert_eq!(total_view, before);
    }

    #[test]
    fn plugin_context_total_respects_global_plugin_byte_cap() {
        let mut view = base_view();
        let before = view.clone();
        let mut meta = plugin_meta("p");
        meta.max_context_chars = (MAX_PLUGIN_CONTEXT_BYTES as u32) * 2;
        let half = "a".repeat(MAX_PLUGIN_CONTEXT_BYTES / 2 + 1);
        let ext = RequestExtensionV15 {
            contexts: vec![
                ContextBlockV15 {
                    id: "one".to_owned(),
                    position: ContextPositionV15::SystemSuffix,
                    label: "One".to_owned(),
                    text: half.clone(),
                },
                ContextBlockV15 {
                    id: "two".to_owned(),
                    position: ContextPositionV15::PostMessages,
                    label: "Two".to_owned(),
                    text: half,
                },
            ],
            parameters: Vec::new(),
            overlay: None,
        };
        let error = apply_plugin_extension(
            &mut view,
            &meta,
            &ext,
            1,
            "model",
            None,
            &compat(false),
        )
        .unwrap_err();
        assert!(matches!(error, OverlayError::Invalid(_)));
        assert_eq!(view, before);
    }

    #[test]
    fn overlay_limits_reject_without_partial_changes() {
        let mut view = base_view();
        let before = view.clone();

        let too_many_edits = RequestOverlayV15 {
            edits: (0..MAX_OVERLAY_EDITS + 1)
                .map(|_| {
                    RequestEditV15::AppendText(MessageAppendV15 {
                        id: "u1".to_owned(),
                        text: "x".to_owned(),
                    })
                })
                .collect(),
            tools: None,
            drop_tool_messages: false,
        };
        assert!(matches!(
            apply_plugin_extension(
                &mut view,
                &plugin_meta("p"),
                &extension(Some(too_many_edits)),
                1,
                "model",
                None,
                &compat(false),
            ),
            Err(OverlayError::Invalid(_))
        ));
        assert_eq!(view, before);

        let large_replace = RequestOverlayV15 {
            edits: vec![RequestEditV15::ReplaceText(MessageTextEditV15 {
                id: "u1".to_owned(),
                text: "a".repeat(MAX_OVERLAY_REPLACE_OR_INSERT_BYTES + 1),
            })],
            tools: None,
            drop_tool_messages: false,
        };
        assert!(matches!(
            apply_plugin_extension(
                &mut view,
                &plugin_meta("p"),
                &extension(Some(large_replace)),
                1,
                "model",
                None,
                &compat(false),
            ),
            Err(OverlayError::Invalid(_))
        ));

        let large_append = RequestOverlayV15 {
            edits: vec![RequestEditV15::AppendLastUser(
                "a".repeat(MAX_OVERLAY_APPEND_BYTES + 1),
            )],
            tools: None,
            drop_tool_messages: false,
        };
        assert!(matches!(
            apply_plugin_extension(
                &mut view,
                &plugin_meta("p"),
                &extension(Some(large_append)),
                1,
                "model",
                None,
                &compat(false),
            ),
            Err(OverlayError::Invalid(_))
        ));

        let total_added = RequestOverlayV15 {
            edits: (0..3)
                .map(|_| {
                    RequestEditV15::ReplaceText(MessageTextEditV15 {
                        id: "u1".to_owned(),
                        text: "a".repeat(MAX_OVERLAY_REPLACE_OR_INSERT_BYTES),
                    })
                })
                .collect(),
            tools: None,
            drop_tool_messages: false,
        };
        assert!(matches!(
            apply_plugin_extension(
                &mut view,
                &plugin_meta("p"),
                &extension(Some(total_added)),
                1,
                "model",
                None,
                &compat(false),
            ),
            Err(OverlayError::Invalid(_))
        ));

        let insert_messages: Vec<RequestMessageV15> = (0..6)
            .map(|index| RequestMessageV15 {
                role: InsertRoleV15::User,
                text: format!("insert {index}"),
            })
            .collect();
        let too_many_inserts = RequestOverlayV15 {
            edits: vec![
                RequestEditV15::InsertMessages(RequestInsertV15 {
                    position: InsertPositionV15::End,
                    messages: insert_messages.clone(),
                }),
                RequestEditV15::InsertMessages(RequestInsertV15 {
                    position: InsertPositionV15::End,
                    messages: insert_messages.clone(),
                }),
                RequestEditV15::InsertMessages(RequestInsertV15 {
                    position: InsertPositionV15::End,
                    messages: insert_messages.clone(),
                }),
            ],
            tools: None,
            drop_tool_messages: false,
        };
        assert!(matches!(
            apply_plugin_extension(
                &mut view,
                &plugin_meta("p"),
                &extension(Some(too_many_inserts)),
                1,
                "model",
                None,
                &compat(false),
            ),
            Err(OverlayError::Invalid(_))
        ));

        let too_many_inserts_in_one_edit = RequestOverlayV15 {
            edits: vec![RequestEditV15::InsertMessages(RequestInsertV15 {
                position: InsertPositionV15::End,
                messages: (0..9)
                    .map(|index| RequestMessageV15 {
                        role: InsertRoleV15::User,
                        text: format!("insert {index}"),
                    })
                    .collect(),
            })],
            tools: None,
            drop_tool_messages: false,
        };
        assert!(matches!(
            apply_plugin_extension(
                &mut view,
                &plugin_meta("p"),
                &extension(Some(too_many_inserts_in_one_edit)),
                1,
                "model",
                None,
                &compat(false),
            ),
            Err(OverlayError::Invalid(_))
        ));

        let too_many_tools = RequestOverlayV15 {
            edits: Vec::new(),
            tools: Some(RequestToolSetV15::Only(
                (0..MAX_OVERLAY_ONLY_TOOLS + 1)
                    .map(|index| format!("tool-{index}"))
                    .collect(),
            )),
            drop_tool_messages: false,
        };
        assert!(matches!(
            apply_plugin_extension(
                &mut view,
                &plugin_meta("p"),
                &extension(Some(too_many_tools)),
                1,
                "model",
                None,
                &compat(false),
            ),
            Err(OverlayError::Invalid(_))
        ));
        assert_eq!(view, before);
    }

    #[test]
    fn parameter_priority_user_over_plugin_over_default_and_clamping() {
        let descriptors = parameter_descriptors();
        let plugins = vec![
            vec![
                parameter("thinking", ParameterValueV15::Choice("high".to_owned())),
                parameter("max_output_tokens", ParameterValueV15::Integer(4096)),
            ],
            vec![
                parameter("thinking", ParameterValueV15::Choice("off".to_owned())),
                parameter("max_output_tokens", ParameterValueV15::Integer(3000)),
            ],
        ];
        let result = apply_model_parameters(
            &descriptors,
            None,
            None,
            &plugins,
            ContextBudget::new(100_000, 4096),
            100_000,
            8192,
            1000,
        )
        .expect("valid plugin parameters");
        assert_eq!(result.thinking, Some(providers::ThinkingLevel::Off));
        assert_eq!(result.max_output_tokens, Some(3000));
        assert_eq!(result.audits.len(), 4);
        let first_thinking = result
            .audits
            .iter()
            .find(|audit| audit.id == "thinking" && audit.requested_value == json!("high"))
            .expect("first thinking audit");
        assert!(!first_thinking.applied);
        assert_eq!(
            first_thinking.reason.as_deref(),
            Some("overridden_by_later_plugin")
        );
        assert_eq!(first_thinking.effective_value, json!("off"));
        let second_thinking = result
            .audits
            .iter()
            .find(|audit| audit.id == "thinking" && audit.requested_value == json!("off"))
            .expect("second thinking audit");
        assert!(second_thinking.applied);
        assert_eq!(second_thinking.reason, None);
        assert_eq!(second_thinking.effective_value, json!("off"));

        let result = apply_model_parameters(
            &descriptors,
            Some(providers::ThinkingLevel::High),
            Some(2500),
            &plugins,
            ContextBudget::new(100_000, 4096),
            100_000,
            8192,
            1000,
        )
        .expect("user explicit overrides plugin");
        assert_eq!(result.thinking, Some(providers::ThinkingLevel::High));
        assert_eq!(result.max_output_tokens, Some(2500));
        assert!(result.audits.iter().all(|audit| !audit.applied));
        assert!(result
            .audits
            .iter()
            .all(|audit| audit.reason.as_deref() == Some("overridden_by_user")));
        let thinking_audit = result
            .audits
            .iter()
            .find(|audit| audit.id == "thinking")
            .expect("thinking audit");
        assert_eq!(thinking_audit.effective_value, json!("high"));
        let max_audit = result
            .audits
            .iter()
            .find(|audit| audit.id == "max_output_tokens")
            .expect("max audit");
        assert_eq!(max_audit.effective_value, json!(2500));

        let result = apply_model_parameters(
            &descriptors,
            None,
            None,
            &[vec![parameter(
                "max_output_tokens",
                ParameterValueV15::Integer(4096),
            )]],
            ContextBudget::new(100_000, 2048),
            100_000,
            8192,
            1000,
        )
        .expect("within descriptor bounds");
        assert_eq!(result.max_output_tokens, Some(2048));
        assert_eq!(result.audits.len(), 1);
        assert!(result.audits[0].clamped);
        assert!(result.audits[0].applied);
        assert_eq!(result.audits[0].effective_value, json!(2048));
        assert_eq!(result.audits[0].reason.as_deref(), Some("clamped_to_limit"));

        let result = apply_model_parameters(
            &descriptors,
            None,
            None,
            &[vec![parameter(
                "max_output_tokens",
                ParameterValueV15::Integer(8192),
            )]],
            ContextBudget::new(100_000, 8192),
            100_000,
            8192,
            96_000,
        )
        .expect("window exhausted is reported");
        assert_eq!(result.max_output_tokens, Some(2976));
        assert_eq!(result.audits.len(), 1);
        assert!(result.audits[0].clamped);
        assert!(result.audits[0].applied);
        assert_eq!(result.audits[0].effective_value, json!(2976));
        assert_eq!(
            result.audits[0].reason.as_deref(),
            Some("window_exhausted")
        );

        let defaults = apply_model_parameters(
            &descriptors,
            None,
            None,
            &[],
            ContextBudget::new(100_000, 4096),
            100_000,
            8192,
            1000,
        )
        .expect("defaults apply");
        assert_eq!(defaults.thinking, Some(providers::ThinkingLevel::Low));
        assert_eq!(defaults.max_output_tokens, Some(4096));
        assert!(defaults.audits.is_empty());
    }

    #[test]
    fn invalid_parameters_are_rejected() {
        let descriptors = parameter_descriptors();
        let budget = ContextBudget::new(100_000, 8192);
        let cases = vec![
            vec![parameter("unknown", ParameterValueV15::Text("x".to_owned()))],
            vec![parameter("thinking", ParameterValueV15::Boolean(true))],
            vec![parameter(
                "thinking",
                ParameterValueV15::Choice("max".to_owned()),
            )],
            vec![parameter("max_output_tokens", ParameterValueV15::Integer(0))],
            vec![parameter(
                "max_output_tokens",
                ParameterValueV15::Integer(40_000),
            )],
        ];
        for plugins in cases {
            let error = apply_model_parameters(
                &descriptors,
                None,
                None,
                &[plugins.clone()],
                budget,
                100_000,
                8192,
                1000,
            )
            .unwrap_err();
            assert!(matches!(error, ParamError::Invalid(_)));
            assert!(matches!(
                validate_plugin_parameters(&descriptors, &plugins[0]),
                Err(ParamError::Invalid(_))
            ));
        }
        assert!(validate_plugin_parameters(
            &descriptors,
            &[parameter(
                "thinking",
                ParameterValueV15::Choice("high".to_owned())
            )]
        )
        .is_ok());
    }

    #[test]
    fn validate_request_view_checks_structure_and_reasoning_invariants() {
        let replay = providers::ReasoningReplay::new(
            "deepseek",
            providers::Protocol::OpenAiCompletions,
            json!({"ciphertext": "opaque"}),
        );
        let base = RequestView::new(
            vec![
                user_message(
                    "u1",
                    vec![text_block(BlockOrigin::UserBody, "hello")],
                ),
                assistant_message(
                    "a1",
                    vec![
                        ViewBlock {
                            origin: BlockOrigin::AssistantThinking,
                            merge_with_prev_text: false,
                            content: providers::MessageBlock::thinking(
                                "plan",
                                Some(replay.clone()),
                            ),
                        },
                        ViewBlock {
                            origin: BlockOrigin::AssistantToolCall,
                            merge_with_prev_text: false,
                            content: providers::MessageBlock::tool_call("c1", "read", json!({})),
                        },
                    ],
                ),
                tool_message("t1", "c1", "result"),
            ],
            Vec::new(),
        );
        validate_request_view(&base, &base, &compat(true)).expect("base view is valid");

        let mut lost_thinking = base.clone();
        lost_thinking.messages[1].blocks.remove(0);
        assert!(matches!(
            validate_request_view(&base, &lost_thinking, &compat(true)),
            Err(OverlayError::Invalid(_))
        ));
        let mut lost_replay = base.clone();
        lost_replay.messages[1].blocks[0].content =
            providers::MessageBlock::thinking("plan", None);
        assert!(matches!(
            validate_request_view(&base, &lost_replay, &compat(true)),
            Err(OverlayError::Invalid(_))
        ));

        let mut replay_in_context = base.clone();
        replay_in_context.pre_messages.push(ViewMessage {
            id: "ctx:bad".to_owned(),
            role: RequestRoleV15::Context,
            origin: MessageOriginV15::PluginContext,
            source_plugin: Some("p".to_owned()),
            plugin_context_sources: Vec::new(),
            blocks: vec![ViewBlock {
                origin: BlockOrigin::PluginContext {
                    plugin_id: "p".to_owned(),
                },
                merge_with_prev_text: false,
                content: providers::MessageBlock::thinking("bad", Some(replay)),
            }],
        });
        assert!(matches!(
            validate_request_view(&base, &replay_in_context, &compat(false)),
            Err(OverlayError::Invalid(_))
        ));

        let assistant_first = RequestView::new(
            vec![
                assistant_message(
                    "a1",
                    vec![text_block(BlockOrigin::AssistantText, "hi")],
                ),
                user_message(
                    "u1",
                    vec![text_block(BlockOrigin::UserBody, "hello")],
                ),
            ],
            Vec::new(),
        );
        assert!(matches!(
            validate_request_view(&assistant_first, &assistant_first, &compat(false)),
            Err(OverlayError::Invalid(_))
        ));

        let empty_user = RequestView::new(
            vec![user_message(
                "u1",
                vec![text_block(BlockOrigin::UserBody, "")],
            )],
            Vec::new(),
        );
        assert!(matches!(
            validate_request_view(&empty_user, &empty_user, &compat(false)),
            Err(OverlayError::Invalid(_))
        ));

        let missing_tool_result = RequestView::new(
            vec![
                user_message(
                    "u1",
                    vec![text_block(BlockOrigin::UserBody, "hello")],
                ),
                assistant_message(
                    "a1",
                    vec![ViewBlock {
                        origin: BlockOrigin::AssistantToolCall,
                        merge_with_prev_text: false,
                        content: providers::MessageBlock::tool_call("c1", "read", json!({})),
                    }],
                ),
            ],
            Vec::new(),
        );
        assert!(matches!(
            validate_request_view(&missing_tool_result, &missing_tool_result, &compat(false)),
            Err(OverlayError::Invalid(_))
        ));
    }

    #[test]
    fn snapshot_is_deterministic_and_redacts_media_and_replay_payloads() {
        let mut view = RequestView::new(
            vec![
                user_message(
                    "u1",
                    vec![
                        text_block(BlockOrigin::UserBody, "look"),
                        ViewBlock {
                            origin: BlockOrigin::HostAttachment,
                            merge_with_prev_text: false,
                            content: providers::MessageBlock::image(
                                providers::MediaInput::bytes(
                                    "image/png",
                                    b"raw-image-bytes".to_vec(),
                                ),
                            ),
                        },
                        ViewBlock {
                            origin: BlockOrigin::HostAttachment,
                            merge_with_prev_text: false,
                            content: providers::MessageBlock::image(
                                providers::MediaInput::base64(
                                    "image/jpeg",
                                    "rawbase64secret",
                                ),
                            ),
                        },
                    ],
                ),
                assistant_message(
                    "a1",
                    vec![
                        ViewBlock {
                            origin: BlockOrigin::AssistantThinking,
                            merge_with_prev_text: false,
                            content: providers::MessageBlock::thinking(
                                "thought",
                                Some(providers::ReasoningReplay::new(
                                    "provider",
                                    providers::Protocol::OpenAiCompletions,
                                    json!({"ciphertext": "opaque-secret"}),
                                )),
                            ),
                        },
                        text_block(BlockOrigin::AssistantText, "answer"),
                        ViewBlock {
                            origin: BlockOrigin::AssistantToolCall,
                            merge_with_prev_text: false,
                            content: providers::MessageBlock::tool_call(
                                "c1",
                                "read",
                                json!({"path": "a"}),
                            ),
                        },
                    ],
                ),
                tool_message("t1", "c1", "tool-output"),
            ],
            vec![tool_definition("read")],
        );
        view.system_suffixes.push(AppliedContextBlock {
            id: "suffix".to_owned(),
            plugin_id: "p".to_owned(),
            position: ContextPositionV15::SystemSuffix,
            label: "Suffix".to_owned(),
            text: "extra".to_owned(),
        });
        let parameters = ModelParameterResult {
            thinking: Some(providers::ThinkingLevel::Low),
            max_output_tokens: Some(1024),
            audits: Vec::new(),
        };
        let first = serialize_request_snapshot(&view, Some("base system"), &parameters);
        let second = serialize_request_snapshot(&view, Some("base system"), &parameters);
        assert_eq!(first.body, second.body);
        assert_eq!(first.sha256, second.sha256);
        assert_eq!(first.sha256.len(), 64);
        assert!(first.sha256.chars().all(|character| character.is_ascii_hexdigit()));
        let encoded = serde_json::to_vec(&first.body).expect("snapshot encodes");
        assert_eq!(first.sha256, sha256_hex(&encoded));
        let encoded_text = String::from_utf8(encoded).expect("json utf8");
        assert!(!encoded_text.contains("raw-image-bytes"));
        assert!(!encoded_text.contains("rawbase64secret"));
        assert!(!encoded_text.contains("opaque-secret"));
        assert!(encoded_text.contains("sha256"));
        assert_eq!(first.body["parameters"]["thinking"], json!("low"));
        assert_eq!(first.body["parameters"]["max_output_tokens"], json!(1024));
        assert_eq!(first.body["tools"][0]["name"], json!("read"));
        assert_eq!(
            first.body["messages"].as_array().map(|messages| messages.len()),
            Some(3)
        );
        assert!(matches!(
            first.body["system"].as_str(),
            Some(system) if system.contains(
                "<plugin_context plugin=\"p\" label=\"Suffix\">\nextra\n</plugin_context>"
            )
        ));
    }
}
