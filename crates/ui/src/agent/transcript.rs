use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};

use app::{
    AgentEvent, MessagePart, SessionMessage, SessionMessageRole, SessionSnapshot, UserMessageView,
};
use gpui_kit::base::text::TextViewState;
use gpui_kit::component::message_scroller::MessageScrollerState;
use gpui_kit::*;
use project_model::{SemanticSnapshot, SymbolId, SymbolScope};
use rust_i18n::t;

use crate::agent::markdown_block::parse_markdown_blocks_cached;
use crate::agent::tool_details::{self, ToolPresentation};
use crate::agent::virtual_index::{
    BlockMetrics, DETAIL_CHUNK_BYTES, DETAIL_CHUNK_MAX_LINES, ESTIMATED_ROW_HEIGHT_PX,
    STREAM_SEAL_BYTES, TranscriptIndex, VIEWPORT_OVERSCAN_AFTER, VIEWPORT_OVERSCAN_BEFORE,
    split_detail_chunks,
};
use crate::design::mention_picker::{
    InlineReferenceChip, InlineReferenceSegment, parse_inline_reference_segments,
    reference_canvas_candidates, reference_source_address, resolved_reference_name_in_scope,
};
use crate::design::reference_addresses;
use crate::perf::WorkloadCounters;

pub const MARKDOWN_CHUNK_BYTES: usize = 8_192;

const STREAM_FLUSH_INTERVAL: Duration = Duration::from_millis(16);
const THINKING_TICK: Duration = Duration::from_secs(1);
const DEFAULT_ESTIMATE_WIDTH_PX: f32 = 640.0;
const DEFAULT_LINE_HEIGHT_PX: f32 = 21.0;
const DEFAULT_ROW_PADDING_PX: f32 = 20.0;
pub(crate) const TRANSCRIPT_USER_BUBBLE_WIDTH_RATIO: f32 = 0.85;
pub(crate) const LIVE_ENTRY_ID: &str = "live";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TranscriptEvent {
    HeaderChanged,
}

#[derive(Clone)]
pub enum TranscriptRow {
    Welcome,
    UserMessage {
        entry_id: SharedString,
        view: UserMessageView,
        steered: bool,
        from_automation: bool,
    },
    PluginContext {
        entry_id: SharedString,
        view: app::PluginContextView,
    },
    AssistantChunk {
        entry_id: SharedString,
        chunk_ix: usize,
        display: Arc<str>,
        text_view: Option<Entity<TextViewState>>,
        source: SharedString,
        sealed: bool,
        entered_at: Option<Instant>,
    },
    AssistantReferences {
        message_id: SharedString,
        references: Vec<String>,
    },
    ThinkingCard {
        entry_id: SharedString,
        duration: Option<Duration>,
        streaming: bool,
        expanded: bool,
        preview: Arc<str>,
        full_text: Arc<str>,
        truncated: bool,
        full: bool,
    },
    ThinkingDetailChunk {
        parent_entry_id: SharedString,
        chunk_ix: usize,
        content: Arc<str>,
        show_more: bool,
        show_less: bool,
    },
    ToolCall {
        entry_id: SharedString,
        row: ToolRow,
    },
    ToolDetailChunk {
        parent_tool_id: SharedString,
        chunk_ix: usize,
        content: Arc<str>,
        show_more: bool,
        show_less: bool,
    },
    BrowserTurn {
        turn_id: SharedString,
        calls: Vec<app::ToolCallView>,
    },
    CommandCall {
        entry_id: SharedString,
        command: SharedString,
        cwd: SharedString,
        unsandboxed: bool,
        tail_lines: Vec<SharedString>,
        total_lines: usize,
    },
    PlanChecklist {
        checklist: app::Checklist,
    },
    SubAgent {
        view: app::SubAgentView,
    },
    PromptProposal {
        entry_id: SharedString,
        proposal: app::PromptProposal,
        expanded: bool,
    },
    StatusNotice {
        code: SharedString,
        retryable: bool,
    },
}

#[derive(Clone)]
pub struct ToolRow {
    call: Arc<app::ToolCallView>,
    presentation: Arc<ToolPresentation>,
    full: bool,
}

impl ToolRow {
    pub fn call(&self) -> &app::ToolCallView {
        &self.call
    }

    pub(crate) fn presentation(&self) -> &ToolPresentation {
        &self.presentation
    }

    pub fn full(&self) -> bool {
        self.full
    }
}

impl TranscriptRow {
    fn clear_entrance(&mut self) {
        if let Self::AssistantChunk { entered_at, .. } = self {
            *entered_at = None;
        }
    }

    fn estimated_height_px(&self) -> f32 {
        match self {
            Self::Welcome => 220.0,
            Self::UserMessage { view, .. } => {
                BlockMetrics::estimate_markdown(
                    &view.content,
                    DEFAULT_ESTIMATE_WIDTH_PX * TRANSCRIPT_USER_BUBBLE_WIDTH_RATIO,
                    DEFAULT_LINE_HEIGHT_PX,
                    DEFAULT_ROW_PADDING_PX + 24.0,
                    false,
                )
                .height_px
            }
            Self::PluginContext { view, .. } => {
                BlockMetrics::estimate_markdown(
                    &view.text,
                    DEFAULT_ESTIMATE_WIDTH_PX,
                    DEFAULT_LINE_HEIGHT_PX,
                    DEFAULT_ROW_PADDING_PX + 24.0,
                    false,
                )
                .height_px
            }
            Self::AssistantChunk { display, .. } => {
                BlockMetrics::estimate_markdown(
                    display,
                    DEFAULT_ESTIMATE_WIDTH_PX,
                    DEFAULT_LINE_HEIGHT_PX,
                    DEFAULT_ROW_PADDING_PX,
                    false,
                )
                .height_px
            }
            Self::ThinkingDetailChunk { content, .. } => {
                BlockMetrics::estimate_markdown(
                    content,
                    DEFAULT_ESTIMATE_WIDTH_PX,
                    DEFAULT_LINE_HEIGHT_PX,
                    12.0,
                    false,
                )
                .height_px
            }
            Self::ToolDetailChunk { content, .. } => {
                BlockMetrics::estimate_markdown(
                    content,
                    DEFAULT_ESTIMATE_WIDTH_PX,
                    DEFAULT_LINE_HEIGHT_PX,
                    12.0,
                    true,
                )
                .height_px
            }
            Self::ThinkingCard { .. }
            | Self::ToolCall { .. }
            | Self::BrowserTurn { .. }
            | Self::SubAgent { .. }
            | Self::StatusNotice { .. } => BlockMetrics::fixed(36.0).height_px,
            Self::PromptProposal { expanded, .. } => {
                BlockMetrics::fixed(if *expanded { 280.0 } else { 120.0 }).height_px
            }
            Self::AssistantReferences { .. } => BlockMetrics::fixed(48.0).height_px,
            Self::CommandCall { tail_lines, .. } => {
                BlockMetrics::fixed(44.0 + (tail_lines.len() as f32) * 18.0).height_px
            }
            Self::PlanChecklist { checklist } => {
                BlockMetrics::fixed(44.0 + (checklist.items.len() as f32) * 24.0).height_px
            }
        }
    }
}

enum PreparedContent {
    User {
        view: UserMessageView,
        from_automation: bool,
    },
    PluginContext(app::PluginContextView),
    Text(String),
    Thinking {
        content: String,
        duration_ms: Option<u64>,
    },
    Tool(app::ToolCallView),
    References {
        message_id: String,
        references: Vec<String>,
    },
}

struct PreparedRow {
    entry_id: SharedString,
    chunk_ix: usize,
    content: PreparedContent,
}

#[derive(Default)]
struct FlushGate {
    pending: bool,
}

impl FlushGate {
    fn request(&mut self) -> bool {
        if self.pending {
            return false;
        }
        self.pending = true;
        true
    }

    fn take(&mut self) -> bool {
        std::mem::replace(&mut self.pending, false)
    }
}

#[derive(Default)]
struct TextStream {
    block_id: Option<String>,
    received_delta: bool,
}

impl TextStream {
    fn starts_block(&mut self, block_id: &str) -> bool {
        if self.block_id.as_deref() == Some(block_id) {
            return false;
        }
        self.block_id = Some(block_id.to_owned());
        self.received_delta = false;
        true
    }

    fn record_delta(&mut self) {
        self.received_delta = true;
    }

    fn accepts_full_content(&self) -> bool {
        !self.received_delta
    }

    fn reset(&mut self) {
        self.block_id = None;
        self.received_delta = false;
    }
}

#[derive(Default)]
struct LiveThinkingBlock {
    entry_id: Option<SharedString>,
    received_delta: bool,
    done: bool,
}

pub fn split_markdown_chunks(source: &str, max_bytes: usize) -> Vec<String> {
    if source.is_empty() {
        return Vec::new();
    }
    let link_definitions = source
        .lines()
        .filter(|line| {
            let trimmed = line.trim_start();
            trimmed.starts_with('[') && trimmed.contains("]:")
        })
        .collect::<Vec<_>>()
        .join("\n");
    let mut chunks = split_markdown_source(source, max_bytes);
    if !link_definitions.is_empty() {
        let prefix = format!("{link_definitions}\n");
        for chunk in chunks.iter_mut().skip(1) {
            chunk.insert_str(0, &prefix);
        }
    }
    chunks
}

fn split_markdown_source(source: &str, max_bytes: usize) -> Vec<String> {
    let mut chunks = Vec::new();
    let mut current = String::new();
    let mut fence: Option<&str> = None;
    for line in source.split_inclusive('\n') {
        if current.len() + line.len() > max_bytes && fence.is_none() && !current.is_empty() {
            chunks.push(std::mem::take(&mut current));
        }
        let trimmed = line.trim_start();
        let opens_fence = trimmed.starts_with("```") || trimmed.starts_with("~~~");
        if opens_fence {
            let marker = if trimmed.starts_with("```") {
                "```"
            } else {
                "~~~"
            };
            fence = match fence {
                Some(active) if active == marker => None,
                None => Some(marker),
                other => other,
            };
        }
        current.push_str(line);
    }
    if !current.is_empty() {
        chunks.push(current);
    }
    chunks
}

pub fn markdown_seal_offset(source: &str, max_bytes: usize) -> Option<usize> {
    if source.len() <= max_bytes {
        return None;
    }
    let mut fence: Option<&str> = None;
    let mut offset = 0;
    for line in source.split_inclusive('\n') {
        let trimmed = line.trim_start();
        let marker = if trimmed.starts_with("```") {
            Some("```")
        } else if trimmed.starts_with("~~~") {
            Some("~~~")
        } else {
            None
        };
        if let Some(marker) = marker {
            fence = match fence {
                Some(active) if active == marker => None,
                None => Some(marker),
                other => other,
            };
        }
        offset += line.len();
        if fence.is_none() && offset >= max_bytes && line.trim().is_empty() {
            return Some(offset);
        }
    }
    None
}

fn escape_markdown(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for ch in text.chars() {
        if matches!(
            ch,
            '\\' | '`'
                | '*'
                | '_'
                | '{'
                | '}'
                | '['
                | ']'
                | '('
                | ')'
                | '#'
                | '+'
                | '-'
                | '.'
                | '!'
                | '|'
                | '<'
                | '>'
                | '&'
                | '~'
        ) {
            escaped.push('\\');
        }
        escaped.push(ch);
    }
    escaped
}

pub(crate) fn readable_references(
    source: &str,
    snapshot: Option<&SemanticSnapshot>,
    markdown: bool,
) -> String {
    readable_references_in_scope(source, snapshot, &SymbolScope::Global, markdown, false)
}

fn readable_references_in_scope(
    source: &str,
    snapshot: Option<&SemanticSnapshot>,
    scope: &SymbolScope,
    markdown: bool,
    address_fallback: bool,
) -> String {
    if snapshot.is_none() && !address_fallback {
        return source.to_owned();
    }
    let segments = parse_inline_reference_segments(source);
    if !segments
        .iter()
        .any(|segment| matches!(segment, InlineReferenceSegment::Reference(_)))
    {
        return source.to_owned();
    }
    let mut output = String::with_capacity(source.len());
    for segment in segments {
        match segment {
            InlineReferenceSegment::Text(text) => output.push_str(&text),
            InlineReferenceSegment::Reference(reference) => {
                let Some(address) = reference_source_address(&reference) else {
                    output.push_str(&reference);
                    continue;
                };
                if let Some(snapshot) = snapshot {
                    if let Some(name) =
                        resolved_reference_name_in_scope(snapshot, scope, &reference)
                    {
                        if markdown {
                            output.push_str(&escape_markdown(&name));
                        } else {
                            output.push_str(&name);
                        }
                    } else {
                        let label = t!("doc.reference.invalid", address = address).into_owned();
                        if markdown {
                            output.push_str("**");
                            output.push_str(&escape_markdown(&label));
                            output.push_str("**");
                        } else {
                            output.push_str(&label);
                        }
                    }
                } else if markdown {
                    output.push_str(&escape_markdown(address));
                } else {
                    output.push_str(address);
                }
            }
        }
    }
    output
}

pub(crate) fn readable_references_markdown(
    source: &str,
    snapshot: Option<&SemanticSnapshot>,
) -> String {
    readable_references(source, snapshot, true)
}

pub(crate) fn readable_references_question_markdown(
    source: &str,
    snapshot: Option<&SemanticSnapshot>,
    scope: &SymbolScope,
) -> String {
    readable_references_in_scope(source, snapshot, scope, true, true)
}

fn trim_blank_lines(source: &str) -> &str {
    let leading = source
        .split_inclusive('\n')
        .take_while(|line| line.trim().is_empty())
        .map(str::len)
        .sum::<usize>();
    let rest = &source[leading..];
    let trailing = rest
        .char_indices()
        .rev()
        .find(|(_, ch)| !matches!(ch, '\n' | '\r' | ' ' | '\t'))
        .map(|(index, ch)| index + ch.len_utf8())
        .unwrap_or(0);
    &rest[..trailing]
}

pub(crate) fn readable_references_text(
    source: &str,
    snapshot: Option<&SemanticSnapshot>,
) -> String {
    readable_references(trim_blank_lines(source), snapshot, false)
}

fn row_matches_ident(entry_id: &str, message: &SessionMessage) -> bool {
    entry_id == message.entry_id.as_str() || entry_id == message.id.as_str()
}

fn thinking_row_matches(entry_id: &str, message: &SessionMessage) -> bool {
    [message.entry_id.as_str(), message.id.as_str()]
        .into_iter()
        .any(|prefix| {
            entry_id == prefix
                || entry_id
                    .strip_prefix(prefix)
                    .is_some_and(|rest| rest.starts_with("#thinking-"))
        })
}

fn row_matches_message(row: &TranscriptRow, message: &SessionMessage) -> bool {
    match row {
        TranscriptRow::UserMessage { entry_id, .. }
        | TranscriptRow::PluginContext { entry_id, .. }
        | TranscriptRow::AssistantChunk { entry_id, .. }
        | TranscriptRow::PromptProposal { entry_id, .. } => {
            row_matches_ident(entry_id.as_ref(), message)
        }
        TranscriptRow::ToolCall { entry_id, row } => {
            row_matches_ident(entry_id.as_ref(), message)
                || message.parts.iter().any(|part| {
                    matches!(part, MessagePart::Tool { call, .. } if call.id == row.call.id)
                })
        }
        TranscriptRow::ToolDetailChunk { parent_tool_id, .. } => {
            message.parts.iter().any(|part| {
                matches!(
                    part,
                    MessagePart::Tool { call, .. }
                        if call.id.as_str() == parent_tool_id.as_ref()
                )
            })
        }
        TranscriptRow::AssistantReferences { message_id, .. } => {
            message_id.as_ref() == message.id.as_str()
                || message_id.as_ref() == message.entry_id.as_str()
        }
        TranscriptRow::ThinkingCard { entry_id, .. } => {
            thinking_row_matches(entry_id.as_ref(), message)
        }
        TranscriptRow::ThinkingDetailChunk {
            parent_entry_id, ..
        } => thinking_row_matches(parent_entry_id.as_ref(), message),
        _ => false,
    }
}

fn prepare_rows(messages: Vec<SessionMessage>) -> Vec<PreparedRow> {
    let mut prepared = Vec::new();
    for message in messages {
        let entry_id = SharedString::from(message.entry_id.clone());
        match message.role {
            SessionMessageRole::User => {
                prepared.push(PreparedRow {
                    entry_id,
                    chunk_ix: 0,
                    content: PreparedContent::User {
                        view: UserMessageView {
                            id: message.id.clone(),
                            queue_id: message.queue_id.clone(),
                            content: message.content.clone(),
                            attachments: message.attachments.clone(),
                            mentions: message.mentions.clone(),
                            delivery: message.delivery,
                            automation: message.automation.clone(),
                            rewritten_by: message.rewritten_by.clone(),
                            original: message.original.clone(),
                        },
                        from_automation: message.automation.is_some(),
                    },
                });
            }
            SessionMessageRole::PluginContext => {
                if let Some(view) = message.plugin_context.clone() {
                    prepared.push(PreparedRow {
                        entry_id,
                        chunk_ix: 0,
                        content: PreparedContent::PluginContext(view),
                    });
                }
            }
            SessionMessageRole::Assistant => {
                let message_id = message.id.clone();
                let references = reference_addresses(&message.content);
                let mut chunk_ix = 0;
                for part in message.parts {
                    match part {
                        MessagePart::Text { content, .. } => {
                            for chunk in split_markdown_source(&content, MARKDOWN_CHUNK_BYTES) {
                                prepared.push(PreparedRow {
                                    entry_id: entry_id.clone(),
                                    chunk_ix,
                                    content: PreparedContent::Text(chunk),
                                });
                                chunk_ix += 1;
                            }
                        }
                        MessagePart::Thinking {
                            content,
                            duration_ms,
                            ..
                        } => {
                            prepared.push(PreparedRow {
                                entry_id: SharedString::from(format!(
                                    "{entry_id}#thinking-{chunk_ix}"
                                )),
                                chunk_ix,
                                content: PreparedContent::Thinking {
                                    content,
                                    duration_ms,
                                },
                            });
                            chunk_ix += 1;
                        }
                        MessagePart::Tool { call, .. } => {
                            prepared.push(PreparedRow {
                                entry_id: entry_id.clone(),
                                chunk_ix,
                                content: PreparedContent::Tool(call),
                            });
                            chunk_ix += 1;
                        }
                    }
                }
                if !references.is_empty() {
                    prepared.push(PreparedRow {
                        entry_id: entry_id.clone(),
                        chunk_ix,
                        content: PreparedContent::References {
                            message_id,
                            references,
                        },
                    });
                }
            }
        }
    }
    prepared
}

fn build_prepared_row(row: PreparedRow, skills: &[app::SkillEntry]) -> TranscriptRow {
    match row.content {
        PreparedContent::User {
            view,
            from_automation,
        } => TranscriptRow::UserMessage {
            entry_id: row.entry_id,
            view,
            steered: false,
            from_automation,
        },
        PreparedContent::PluginContext(view) => TranscriptRow::PluginContext {
            entry_id: row.entry_id,
            view,
        },
        PreparedContent::Text(text) => {
            let display = Arc::<str>::from(text.as_str());
            TranscriptRow::AssistantChunk {
                entry_id: row.entry_id,
                chunk_ix: row.chunk_ix,
                display,
                text_view: None,
                source: SharedString::from(text),
                sealed: true,
                entered_at: None,
            }
        }
        PreparedContent::Thinking {
            content,
            duration_ms,
        } => {
            let (preview, truncated) = tool_details::markdown_preview(&content);
            TranscriptRow::ThinkingCard {
                entry_id: row.entry_id,
                duration: duration_ms.map(Duration::from_millis),
                streaming: false,
                expanded: false,
                preview: Arc::from(preview),
                full_text: Arc::from(content),
                truncated,
                full: false,
            }
        }
        PreparedContent::Tool(call) => {
            let presentation = tool_details::format_tool(&call, skills);
            TranscriptRow::ToolCall {
                entry_id: row.entry_id,
                row: ToolRow {
                    call: Arc::new(call),
                    presentation: Arc::new(presentation),
                    full: false,
                },
            }
        }
        PreparedContent::References {
            message_id,
            references,
        } => TranscriptRow::AssistantReferences {
            message_id: SharedString::from(message_id),
            references,
        },
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum LiveRowMarker {
    AssistantChunk(usize),
    Thinking(SharedString),
    Tool(SharedString),
}

pub struct TranscriptModel {
    counters: Arc<WorkloadCounters>,
    rows: Vec<TranscriptRow>,
    index: TranscriptIndex,
    image_generation: u64,
    expanded_tools: HashSet<SharedString>,
    expanded_rewrites: HashSet<SharedString>,
    expanded_plugin_contexts: HashSet<SharedString>,
    scroller: Entity<MessageScrollerState>,
    session_name: Option<SharedString>,
    unread: usize,
    load_generation: u64,
    stream_chunk_ix: usize,
    active_text_row: Option<usize>,
    text_entered: bool,
    active_text: String,
    active_has_references: bool,
    text_stream: TextStream,
    pending_text: String,
    flush_gate: FlushGate,
    active_thinking_row: Option<usize>,
    active_text_block: Option<String>,
    active_thinking_block: Option<String>,
    thinking_blocks: HashMap<String, LiveThinkingBlock>,
    live_turn_rows: Vec<(String, LiveRowMarker)>,
    thinking_started: Option<Instant>,
    thinking_text: String,
    pending_thinking: String,
    thinking_ticker: u64,
    skills: Vec<app::SkillEntry>,
    semantic_snapshot: Option<Arc<app::SemanticSnapshot>>,
    inline_reference_scope: SymbolScope,
    inline_references: HashMap<String, InlineReferenceChip>,
    reference_canvases: HashMap<SharedString, Vec<Vec<SymbolId>>>,
    reply_diagnostics: HashMap<SharedString, Vec<app::SemanticAgentDiagnostic>>,
    prompt_proposal_busy: HashSet<String>,
    _scroller_subscription: Subscription,
}

impl EventEmitter<TranscriptEvent> for TranscriptModel {}

impl TranscriptModel {
    pub fn new(counters: Arc<WorkloadCounters>, cx: &mut Context<Self>) -> Self {
        let scroller = cx.new(|cx| {
            MessageScrollerState::new(1, cx).with_uniform_item_height(px(ESTIMATED_ROW_HEIGHT_PX))
        });
        let subscription = cx.observe(&scroller, |this, scroller, cx| {
            let mut changed = false;
            if this.unread > 0 && !scroller.read(cx).is_scrolled_up() {
                this.unread = 0;
                changed = true;
            }
            if this.sync_viewport_window(cx) {
                changed = true;
            }
            if changed {
                cx.notify();
            }
        });
        let mut model = Self {
            counters,
            rows: vec![TranscriptRow::Welcome],
            index: TranscriptIndex::default(),
            image_generation: 0,
            expanded_tools: HashSet::new(),
            expanded_rewrites: HashSet::new(),
            expanded_plugin_contexts: HashSet::new(),
            scroller,
            session_name: None,
            unread: 0,
            load_generation: 0,
            stream_chunk_ix: 0,
            active_text_row: None,
            text_entered: false,
            active_text: String::new(),
            active_has_references: false,
            text_stream: TextStream::default(),
            pending_text: String::new(),
            flush_gate: FlushGate::default(),
            active_thinking_row: None,
            active_text_block: None,
            active_thinking_block: None,
            thinking_blocks: HashMap::new(),
            live_turn_rows: Vec::new(),
            thinking_started: None,
            thinking_text: String::new(),
            pending_thinking: String::new(),
            thinking_ticker: 0,
            skills: Vec::new(),
            semantic_snapshot: None,
            inline_reference_scope: SymbolScope::Global,
            inline_references: HashMap::new(),
            reference_canvases: HashMap::new(),
            reply_diagnostics: HashMap::new(),
            prompt_proposal_busy: HashSet::new(),
            _scroller_subscription: subscription,
        };
        model.rebuild_indices();
        model
    }

    fn set_session_name(&mut self, name: Option<SharedString>, cx: &mut Context<Self>) {
        if self.session_name != name {
            self.session_name = name;
            cx.emit(TranscriptEvent::HeaderChanged);
        }
    }

    fn rebuild_indices(&mut self) {
        self.index.clear();
        for (index, row) in self.rows.iter().enumerate() {
            match row {
                TranscriptRow::UserMessage { view, .. } => {
                    self.index
                        .user_index
                        .insert(SharedString::from(view.id.clone()), index);
                    if !view.attachments.is_empty() || !view.mentions.is_empty() {
                        self.index.image_user_indices.push(index);
                    }
                }
                TranscriptRow::AssistantChunk { entry_id, .. } => {
                    self.index
                        .assistant_turn_tail
                        .insert(entry_id.clone(), index);
                    self.index.last_assistant_chunk = Some(index);
                }
                TranscriptRow::ThinkingCard { entry_id, .. } => {
                    self.index.thinking_index.insert(entry_id.clone(), index);
                }
                TranscriptRow::ThinkingDetailChunk {
                    parent_entry_id, ..
                } => {
                    let count = self
                        .index
                        .thinking_detail_counts
                        .entry(parent_entry_id.clone())
                        .or_insert(0);
                    *count = count.saturating_add(1);
                }
                TranscriptRow::ToolCall { row, .. } => {
                    self.index
                        .tool_index
                        .insert(SharedString::from(row.call.id.clone()), index);
                }
                TranscriptRow::ToolDetailChunk { parent_tool_id, .. } => {
                    let count = self
                        .index
                        .tool_detail_counts
                        .entry(parent_tool_id.clone())
                        .or_insert(0);
                    *count = count.saturating_add(1);
                }
                TranscriptRow::Welcome
                | TranscriptRow::PluginContext { .. }
                | TranscriptRow::AssistantReferences { .. }
                | TranscriptRow::BrowserTurn { .. }
                | TranscriptRow::CommandCall { .. }
                | TranscriptRow::PlanChecklist { .. }
                | TranscriptRow::SubAgent { .. }
                | TranscriptRow::PromptProposal { .. }
                | TranscriptRow::StatusNotice { .. } => {}
            }
        }
    }

    fn viewport_window_range(&self, cx: &App) -> Range<usize> {
        let len = self.rows.len();
        if len == 0 {
            return 0..0;
        }
        let scroller = self.scroller.read(cx);
        let anchor = if scroller.is_following_tail() {
            len.saturating_sub(1)
        } else {
            scroller
                .logical_scroll_top()
                .item_ix
                .min(len.saturating_sub(1))
        };
        let start = anchor.saturating_sub(VIEWPORT_OVERSCAN_BEFORE);
        let end = anchor.saturating_add(VIEWPORT_OVERSCAN_AFTER).min(len);
        start..end
    }

    pub fn sync_viewport_window(&mut self, cx: &mut Context<Self>) -> bool {
        let window = self.viewport_window_range(cx);
        if window.is_empty() {
            return false;
        }
        for index in window {
            let Some(row) = self.rows.get(index) else {
                continue;
            };
            match row {
                TranscriptRow::AssistantChunk {
                    display,
                    sealed: true,
                    ..
                } => {
                    let parsed = parse_markdown_blocks_cached(display);
                    std::hint::black_box(parsed.len());
                }
                TranscriptRow::ThinkingDetailChunk { content, .. }
                | TranscriptRow::ToolDetailChunk { content, .. } => {
                    let parsed = parse_markdown_blocks_cached(content);
                    std::hint::black_box(parsed.len());
                }
                TranscriptRow::AssistantChunk { sealed: false, .. }
                | TranscriptRow::Welcome
                | TranscriptRow::UserMessage { .. }
                | TranscriptRow::PluginContext { .. }
                | TranscriptRow::AssistantReferences { .. }
                | TranscriptRow::ThinkingCard { .. }
                | TranscriptRow::ToolCall { .. }
                | TranscriptRow::BrowserTurn { .. }
                | TranscriptRow::CommandCall { .. }
                | TranscriptRow::PlanChecklist { .. }
                | TranscriptRow::SubAgent { .. }
                | TranscriptRow::PromptProposal { .. }
                | TranscriptRow::StatusNotice { .. } => {}
            }
        }
        false
    }

    pub fn is_assistant_turn_tail(&self, index: usize) -> bool {
        let Some(TranscriptRow::AssistantChunk {
            entry_id,
            sealed: true,
            ..
        }) = self.rows.get(index)
        else {
            return false;
        };
        self.index.assistant_turn_tail.get(entry_id) == Some(&index)
    }

    pub fn is_last_assistant_chunk(&self, index: usize) -> bool {
        self.index.last_assistant_chunk == Some(index)
    }

    pub fn image_user_indices(&self) -> &[usize] {
        &self.index.image_user_indices
    }

    pub fn image_generation(&self) -> u64 {
        self.image_generation
    }

    pub fn resident_text_view_count(&self) -> usize {
        self.rows
            .iter()
            .filter(|row| {
                matches!(
                    row,
                    TranscriptRow::AssistantChunk {
                        text_view: Some(_),
                        ..
                    }
                )
            })
            .count()
    }

    pub fn estimated_total_height(&self) -> f64 {
        self.rows
            .iter()
            .map(|row| f64::from(row.estimated_height_px()))
            .sum()
    }

    pub fn set_semantic_snapshot(
        &mut self,
        snapshot: Option<Arc<app::SemanticSnapshot>>,
        cx: &mut Context<Self>,
    ) {
        let previous_version = self.semantic_snapshot_version();
        self.semantic_snapshot = snapshot;
        let version_changed = previous_version != self.semantic_snapshot_version();
        let remeasured = self
            .rows
            .iter()
            .enumerate()
            .filter_map(|(index, row)| {
                let changed = matches!(
                    row,
                    TranscriptRow::AssistantChunk { sealed: true, .. } if version_changed
                ) || matches!(
                    row,
                    TranscriptRow::UserMessage { view, .. } if view.content.contains("@{")
                ) || matches!(row, TranscriptRow::AssistantReferences { .. });
                changed.then_some(index)
            })
            .collect::<Vec<_>>();
        if !remeasured.is_empty() {
            self.scroller.update(cx, |scroller, cx| {
                for index in remeasured {
                    scroller.remeasure_items(index..index.saturating_add(1), cx);
                }
            });
        }
        self.rebuild_inline_references();
        self.rebuild_reference_canvases();
        cx.notify();
    }

    pub fn set_reference_scope(&mut self, scope: SymbolScope) {
        if self.inline_reference_scope == scope {
            return;
        }
        self.inline_reference_scope = scope;
        self.rebuild_inline_references();
    }

    pub(crate) fn inline_references_for_scope(
        &self,
        scope: &SymbolScope,
    ) -> Option<&HashMap<String, InlineReferenceChip>> {
        self.inline_reference_scope
            .eq(scope)
            .then_some(&self.inline_references)
    }

    fn rebuild_inline_references(&mut self) {
        self.inline_references.clear();
        let mut segments = Vec::new();
        for row in &self.rows {
            if let TranscriptRow::AssistantChunk { display, .. } = row {
                segments.extend(parse_inline_reference_segments(display.as_ref()));
            }
        }
        self.cache_inline_references(segments);
    }

    fn cache_inline_references(&mut self, segments: Vec<InlineReferenceSegment>) {
        let snapshot = self.semantic_snapshot.clone();
        let Some(snapshot) = snapshot else {
            return;
        };
        let core = snapshot.core();
        let scope = self.inline_reference_scope.clone();
        for segment in segments {
            let InlineReferenceSegment::Reference(source) = segment else {
                continue;
            };
            if self.inline_references.contains_key(&source) {
                continue;
            }
            let chip = InlineReferenceChip::resolve(&source, Some(core), &scope, None);
            self.inline_references.insert(source, chip);
        }
    }

    fn rebuild_reference_canvases(&mut self) {
        self.reference_canvases.clear();
        let Some(snapshot) = self.semantic_snapshot.as_deref() else {
            return;
        };
        let core = snapshot.core();
        for row in &self.rows {
            let TranscriptRow::AssistantReferences {
                message_id,
                references,
            } = row
            else {
                continue;
            };
            let candidates = references
                .iter()
                .map(|source| reference_canvas_candidates(core, source))
                .collect();
            self.reference_canvases.insert(message_id.clone(), candidates);
        }
    }

    pub(crate) fn reference_canvas_candidates(
        &self,
        message_id: &str,
    ) -> Option<&[Vec<SymbolId>]> {
        self.reference_canvases
            .get(message_id)
            .map(Vec::as_slice)
    }

    pub fn set_skills(&mut self, skills: Vec<app::SkillEntry>, cx: &mut Context<Self>) {
        self.skills = skills;
        let mut changed = Vec::new();
        for (index, row) in self.rows.iter_mut().enumerate() {
            if let TranscriptRow::ToolCall { row, .. } = row
                && row.call.name == "read_skill"
            {
                let presentation = Arc::new(tool_details::format_tool(&row.call, &self.skills));
                if presentation != row.presentation {
                    row.presentation = presentation;
                    changed.push(index);
                }
            }
        }
        for index in changed {
            self.scroller.update(cx, |scroller, cx| {
                scroller.remeasure_items(index..index + 1, cx);
            });
        }
        cx.notify();
    }

    pub fn semantic_snapshot(&self) -> Option<&app::SemanticSnapshot> {
        self.semantic_snapshot.as_deref()
    }

    pub fn semantic_snapshot_version(&self) -> Option<u64> {
        self.semantic_snapshot
            .as_deref()
            .map(app::SemanticSnapshot::version)
    }

    pub fn set_reply_diagnostics(
        &mut self,
        message_id: SharedString,
        diagnostics: Vec<app::SemanticAgentDiagnostic>,
        cx: &mut Context<Self>,
    ) {
        self.reply_diagnostics.insert(message_id.clone(), diagnostics);
        let index = self.rows.iter().position(|row| {
            matches!(
                row,
                TranscriptRow::AssistantReferences {
                    message_id: row_id,
                    ..
                } if row_id == &message_id
            )
        });
        if let Some(index) = index {
            self.scroller.update(cx, |scroller, cx| {
                scroller.remeasure_items(index..index + 1, cx);
            });
        }
        cx.notify();
    }

    pub fn reply_diagnostics(&self, message_id: &str) -> &[app::SemanticAgentDiagnostic] {
        self.reply_diagnostics
            .get(message_id)
            .map_or(&[], Vec::as_slice)
    }

    pub fn rows(&self) -> &[TranscriptRow] {
        &self.rows
    }

    pub fn session_name(&self) -> Option<&SharedString> {
        self.session_name.as_ref()
    }

    pub fn scroller(&self) -> &Entity<MessageScrollerState> {
        &self.scroller
    }

    pub fn unread_while_scrolled_up(&self) -> usize {
        self.unread
    }

    pub fn tool_expanded(&self, tool_id: &str) -> bool {
        self.expanded_tools.contains(tool_id)
    }

    pub fn rewrite_expanded(&self, entry_id: &str) -> bool {
        self.expanded_rewrites.contains(entry_id)
    }

    pub fn toggle_rewrite(&mut self, entry_id: &str, cx: &mut Context<Self>) {
        let entry_id = SharedString::from(entry_id);
        if !self.expanded_rewrites.remove(&entry_id) {
            self.expanded_rewrites.insert(entry_id.clone());
        }
        if let Some(index) = self.rows.iter().position(|row| {
            matches!(row, TranscriptRow::UserMessage { entry_id: current, .. } if *current == entry_id)
        }) {
            self.scroller.update(cx, |scroller, cx| {
                scroller.remeasure_items(index..index + 1, cx);
            });
        }
        cx.notify();
    }

    pub fn plugin_context_expanded(&self, id: &str) -> bool {
        self.expanded_plugin_contexts.contains(id)
    }

    pub fn toggle_plugin_context(&mut self, id: &str, cx: &mut Context<Self>) {
        let id = SharedString::from(id);
        if !self.expanded_plugin_contexts.remove(&id) {
            self.expanded_plugin_contexts.insert(id.clone());
        }
        if let Some(index) = self.rows.iter().position(|row| {
            matches!(row, TranscriptRow::PluginContext { view, .. } if view.id.as_str() == id.as_ref())
        }) {
            self.scroller.update(cx, |scroller, cx| {
                scroller.remeasure_items(index..index + 1, cx);
            });
        }
        cx.notify();
    }

    pub fn sync_plugin_contexts(&mut self, snapshot: &SessionSnapshot, cx: &mut Context<Self>) {
        let mut changed = false;
        let mut updated = Vec::new();
        let mut missing = Vec::new();
        for (message_index, message) in snapshot.messages.iter().enumerate() {
            if message.role != SessionMessageRole::PluginContext {
                continue;
            }
            let Some(view) = message.plugin_context.as_ref() else {
                continue;
            };
            let index = self.rows.iter().position(|row| {
                matches!(
                    row,
                    TranscriptRow::PluginContext { entry_id, .. }
                        if entry_id.as_ref() == message.entry_id.as_str()
                )
            });
            match index {
                Some(index) => {
                    if let Some(TranscriptRow::PluginContext {
                        view: current, ..
                    }) = self.rows.get_mut(index)
                        && *current != *view
                    {
                        *current = view.clone();
                        updated.push(index);
                        changed = true;
                    }
                }
                None => {
                    missing.push((message_index, message.entry_id.clone(), view.clone()));
                }
            }
        }
        for (message_index, entry_id, view) in missing {
            let mut insert_at = None;
            for previous in snapshot.messages[..message_index].iter().rev() {
                if let Some(index) = self
                    .rows
                    .iter()
                    .rposition(|row| row_matches_message(row, previous))
                {
                    insert_at = Some(index + 1);
                    break;
                }
            }
            if insert_at.is_none() {
                for next in &snapshot.messages[message_index + 1..] {
                    if let Some(index) = self
                        .rows
                        .iter()
                        .position(|row| row_matches_message(row, next))
                    {
                        insert_at = Some(index);
                        break;
                    }
                }
            }
            let insert_at = insert_at.unwrap_or(self.rows.len());
            self.rows.insert(
                insert_at,
                TranscriptRow::PluginContext {
                    entry_id: SharedString::from(entry_id),
                    view,
                },
            );
            for active in [&mut self.active_text_row, &mut self.active_thinking_row]
                .into_iter()
                .flatten()
            {
                if *active >= insert_at {
                    *active = active.saturating_add(1);
                }
            }
            for index in &mut updated {
                if *index >= insert_at {
                    *index = index.saturating_add(1);
                }
            }
            self.rebuild_indices();
            self.scroller.update(cx, |scroller, cx| {
                scroller.splice(insert_at..insert_at, 1, cx);
            });
            changed = true;
        }
        if !updated.is_empty() {
            self.scroller.update(cx, |scroller, cx| {
                for index in updated {
                    scroller.remeasure_items(index..index.saturating_add(1), cx);
                }
            });
        }
        if changed {
            cx.notify();
        }
    }

    pub fn toggle_prompt_proposal(&mut self, call_id: &str, cx: &mut Context<Self>) {
        let mut changed = None;
        for (index, row) in self.rows.iter_mut().enumerate() {
            if let TranscriptRow::PromptProposal {
                proposal, expanded, ..
            } = row
                && proposal.call_id() == call_id
            {
                *expanded = !*expanded;
                changed = Some(index);
                break;
            }
        }
        if let Some(index) = changed {
            self.scroller.update(cx, |scroller, cx| {
                scroller.remeasure_items(index..index + 1, cx);
            });
            cx.notify();
        }
    }

    pub fn prompt_proposal_busy(&self, call_id: &str) -> bool {
        self.prompt_proposal_busy.contains(call_id)
    }

    pub fn set_prompt_proposal_busy(
        &mut self,
        call_id: String,
        busy: bool,
        cx: &mut Context<Self>,
    ) {
        if busy {
            self.prompt_proposal_busy.insert(call_id);
        } else {
            self.prompt_proposal_busy.remove(&call_id);
        }
        cx.notify();
    }

    fn splice_detail_rows(
        &mut self,
        header_index: usize,
        old_count: usize,
        new_rows: Vec<TranscriptRow>,
        cx: &mut Context<Self>,
    ) {
        let start = header_index.saturating_add(1);
        let end = start.saturating_add(old_count).min(self.rows.len());
        let new_count = new_rows.len();
        self.rows.splice(start..end, new_rows);
        if end != start + new_count {
            for active in [&mut self.active_text_row, &mut self.active_thinking_row]
                .into_iter()
                .flatten()
            {
                if *active >= end {
                    *active = *active - (end - start) + new_count;
                }
            }
            self.rebuild_indices();
        }
        self.scroller.update(cx, |scroller, cx| {
            let shared_end = end.min(start + new_count);
            if end != start + new_count {
                scroller.splice(shared_end..end, start + new_count - shared_end, cx);
            }
            scroller.remeasure_items(header_index..shared_end, cx);
        });
        self.sync_viewport_window(cx);
    }

    fn build_thinking_detail_rows(
        parent_entry_id: &SharedString,
        source: &str,
        truncated: bool,
        full: bool,
    ) -> Vec<TranscriptRow> {
        let chunks = split_detail_chunks(source, DETAIL_CHUNK_BYTES, DETAIL_CHUNK_MAX_LINES);
        let last_index = chunks.len().saturating_sub(1);
        let mut rows = Vec::with_capacity(chunks.len());
        for (chunk_ix, content) in chunks.into_iter().enumerate() {
            let last = chunk_ix == last_index;
            rows.push(TranscriptRow::ThinkingDetailChunk {
                parent_entry_id: parent_entry_id.clone(),
                chunk_ix,
                content,
                show_more: truncated && !full && last,
                show_less: truncated && full && last,
            });
        }
        rows
    }

    fn build_tool_detail_rows(
        parent_tool_id: &SharedString,
        source: &str,
        truncated: bool,
        full: bool,
    ) -> Vec<TranscriptRow> {
        let chunks = split_detail_chunks(source, DETAIL_CHUNK_BYTES, DETAIL_CHUNK_MAX_LINES);
        let last_index = chunks.len().saturating_sub(1);
        let mut rows = Vec::with_capacity(chunks.len());
        for (chunk_ix, content) in chunks.into_iter().enumerate() {
            let last = chunk_ix == last_index;
            rows.push(TranscriptRow::ToolDetailChunk {
                parent_tool_id: parent_tool_id.clone(),
                chunk_ix,
                content,
                show_more: truncated && !full && last,
                show_less: truncated && full && last,
            });
        }
        rows
    }

    pub fn toggle_tool(&mut self, tool_id: &str, cx: &mut Context<Self>) {
        let tool_id = SharedString::from(tool_id);
        let row_index = self.index.tool_index.get(&tool_id).copied();
        let expanding = if self.expanded_tools.remove(&tool_id) {
            false
        } else {
            self.expanded_tools.insert(tool_id.clone());
            true
        };
        let Some(index) = row_index else {
            cx.notify();
            return;
        };
        let old_count = self
            .index
            .tool_detail_counts
            .get(&tool_id)
            .copied()
            .unwrap_or(0);
        if expanding {
            let body_spec = match self.rows.get(index) {
                Some(TranscriptRow::ToolCall { row, .. })
                    if row.presentation.skills.is_empty()
                        && row.presentation.asked_questions.is_empty() =>
                {
                    let markdown = row.presentation.body_markdown(row.full);
                    Some((markdown, row.presentation.truncated(), row.full))
                }
                _ => None,
            };
            let new_rows = match body_spec {
                Some((markdown, truncated, full)) if !markdown.is_empty() => {
                    Self::build_tool_detail_rows(&tool_id, &markdown, truncated, full)
                }
                _ => Vec::new(),
            };
            self.splice_detail_rows(index, old_count, new_rows, cx);
        } else {
            self.splice_detail_rows(index, old_count, Vec::new(), cx);
        }
        cx.notify();
    }

    pub(crate) fn snapshot_show_conversation(
        &mut self,
        user: &str,
        assistant: &str,
        cx: &mut Context<Self>,
    ) {
        self.load_generation = self.load_generation.saturating_add(1);
        let generation = self.load_generation;
        self.expanded_tools.clear();
        self.expanded_rewrites.clear();
        self.expanded_plugin_contexts.clear();
        self.reply_diagnostics.clear();
        self.reset_streaming_state();
        self.set_session_name(Some(SharedString::from("雨夜推门分镜")), cx);
        let view = UserMessageView {
            id: "snapshot-user-1".to_owned(),
            queue_id: None,
            content: user.to_owned(),
            attachments: Vec::new(),
            mentions: Vec::new(),
            delivery: None,
            automation: None,
            rewritten_by: Vec::new(),
            original: None,
        };
        let mut prepared = vec![PreparedRow {
            entry_id: SharedString::from("snapshot-user-1"),
            chunk_ix: 0,
            content: PreparedContent::User {
                view,
                from_automation: false,
            },
        }];
        for (chunk_ix, chunk) in split_markdown_source(assistant, MARKDOWN_CHUNK_BYTES)
            .into_iter()
            .enumerate()
        {
            prepared.push(PreparedRow {
                entry_id: SharedString::from("snapshot-assistant-1"),
                chunk_ix,
                content: PreparedContent::Text(chunk),
            });
        }
        self.install_prepared(prepared, Vec::new(), Vec::new(), generation, cx);
    }

    pub(crate) fn snapshot_show_empty(&mut self, cx: &mut Context<Self>) {
        self.load_generation = self.load_generation.saturating_add(1);
        let generation = self.load_generation;
        self.expanded_tools.clear();
        self.expanded_rewrites.clear();
        self.expanded_plugin_contexts.clear();
        self.reply_diagnostics.clear();
        self.reset_streaming_state();
        self.set_session_name(None, cx);
        self.install_prepared(Vec::new(), Vec::new(), Vec::new(), generation, cx);
    }

    pub(crate) fn snapshot_show_plugin_conversation(&mut self, cx: &mut Context<Self>) {
        let zh = rust_i18n::locale().starts_with("zh");
        self.load_generation = self.load_generation.saturating_add(1);
        let generation = self.load_generation;
        self.expanded_tools.clear();
        self.expanded_rewrites.clear();
        self.expanded_plugin_contexts.clear();
        self.reply_diagnostics.clear();
        self.reset_streaming_state();
        self.set_session_name(
            Some(SharedString::from(if zh {
                "雨夜分镜 · 插件协作"
            } else {
                "Rainy Night Storyboard · Plugin Collaboration"
            })),
            cx,
        );
        let original = if zh {
            "把雨夜客栈门口改成分镜。"
        } else {
            "Make a rainy inn storyboard."
        };
        let rewritten = if zh {
            "把雨夜客栈门口改成三格分镜，突出青色布衣，并补上雨声节奏。"
        } else {
            "Rewrite the rainy inn entrance as three panels with rain pacing."
        };
        let context_text = if zh {
            "上一轮确认：保持青色与暖黄灯笼的对比。"
        } else {
            "Keep cyan and warm lantern light."
        };
        let assistant = if zh {
            "已按 Prompt Kit 的格式整理为三格分镜。"
        } else {
            "Formatted the storyboard with Prompt Kit."
        };
        let view = UserMessageView {
            id: "snapshot-plugin-user".to_owned(),
            queue_id: None,
            content: rewritten.to_owned(),
            attachments: Vec::new(),
            mentions: Vec::new(),
            delivery: None,
            automation: None,
            rewritten_by: vec![app::RewriteInfo {
                plugin_name: "Prompt Kit".to_owned(),
            }],
            original: Some(original.to_owned()),
        };
        let context = app::PluginContextView {
            id: "snapshot-plugin-context-1".to_owned(),
            plugin_id: "example.assistant".to_owned(),
            plugin_name: "Prompt Kit".to_owned(),
            plugin_version: "1.4.0".to_owned(),
            text: context_text.to_owned(),
            consumed_by: None,
        };
        let mut prepared = vec![
            PreparedRow {
                entry_id: SharedString::from("snapshot-plugin-user"),
                chunk_ix: 0,
                content: PreparedContent::User {
                    view,
                    from_automation: false,
                },
            },
            PreparedRow {
                entry_id: SharedString::from("snapshot-plugin-context-1"),
                chunk_ix: 0,
                content: PreparedContent::PluginContext(context),
            },
        ];
        for (chunk_ix, chunk) in split_markdown_source(assistant, MARKDOWN_CHUNK_BYTES)
            .into_iter()
            .enumerate()
        {
            prepared.push(PreparedRow {
                entry_id: SharedString::from("snapshot-plugin-assistant"),
                chunk_ix,
                content: PreparedContent::Text(chunk),
            });
        }
        self.install_prepared(prepared, Vec::new(), Vec::new(), generation, cx);
        self.expanded_rewrites
            .insert(SharedString::from("snapshot-plugin-user"));
        self.rebuild_indices();
        cx.notify();
    }

    pub(crate) fn snapshot_show_references(
        &mut self,
        user: &str,
        assistant: &str,
        cx: &mut Context<Self>,
    ) {
        let zh = rust_i18n::locale().starts_with("zh");
        self.snapshot_show_conversation(user, assistant, cx);
        let references = reference_addresses(assistant);
        if !references.is_empty() {
            self.rows.push(TranscriptRow::AssistantReferences {
                message_id: SharedString::from("snapshot-assistant-1"),
                references,
            });
            self.rebuild_indices();
            self.rebuild_reference_canvases();
            let count = self.rows.len();
            self.scroller.update(cx, |scroller, cx| {
                scroller.reset(count, cx);
                scroller.scroll_to_end(cx);
            });
        }
        self.set_session_name(
            Some(SharedString::from(if zh {
                "引用解析检查"
            } else {
                "Reference Resolution Check"
            })),
            cx,
        );
        cx.notify();
    }

    pub(crate) fn snapshot_show_thinking_and_tools(&mut self, cx: &mut Context<Self>) {
        let zh = rust_i18n::locale().starts_with("zh");
        self.load_generation = self.load_generation.saturating_add(1);
        let generation = self.load_generation;
        self.expanded_tools.clear();
        self.expanded_rewrites.clear();
        self.expanded_plugin_contexts.clear();
        self.reply_diagnostics.clear();
        self.reset_streaming_state();
        self.set_session_name(
            Some(SharedString::from(if zh {
                "雨夜分镜与工具调用"
            } else {
                "Rainy Night Storyboard & Tools"
            })),
            cx,
        );
        let user_text = if zh {
            "检查 @{linxiao} 和 @{inn} 的设定，更新 `nodes/shot.xml` 并验证镜头连贯性。"
        } else {
            "Inspect @{linxiao} and @{inn}, update `nodes/shot.xml`, and verify shot continuity."
        };
        let thinking_text = if zh {
            "1. 先读取 `entities/linxiao.xml` 确认主角外貌约束（左眉尾浅疤、青色布衣）。
2. 对照 `nodes/shot.xml` 中的提示词与输入绑定，补全雨夜灯笼侧光细节。
3. 派发连贯性子代理复核分镜节奏并输出验证结果。"
        } else {
            "1. Read `entities/linxiao.xml` to confirm character continuity traits (left eyebrow scar, cyan linen robe).
2. Compare `nodes/shot.xml` prompt and input bindings, adding rainy lantern sidelight details.
3. Dispatch a continuity sub-agent to verify shot pacing and report checks."
        };
        let tool_result = if zh {
            r#"{"id":"linxiao","kind":"character","variant":"default","traits":["左眉尾浅疤","青色布衣","黑发微乱"]}"#
        } else {
            r#"{"id":"linxiao","kind":"character","variant":"default","traits":["left eyebrow scar","cyan linen robe","windswept dark hair"]}"#
        };
        let assistant_text = if zh {
            "已完成设定核对与提示词补全。`nodes/shot.xml` 已引用 @{linxiao} 与 @{inn}，连贯性检查全部通过。"
        } else {
            "Completed entity verification and prompt refinement. `nodes/shot.xml` references @{linxiao} and @{inn}, and continuity checks passed."
        };
        let view = UserMessageView {
            id: "snapshot-think-user".to_owned(),
            queue_id: None,
            content: user_text.to_owned(),
            attachments: Vec::new(),
            mentions: Vec::new(),
            delivery: None,
            automation: None,
            rewritten_by: Vec::new(),
            original: None,
        };
        let prepared = vec![
            PreparedRow {
                entry_id: SharedString::from("snapshot-think-user"),
                chunk_ix: 0,
                content: PreparedContent::User {
                    view,
                    from_automation: false,
                },
            },
            PreparedRow {
                entry_id: SharedString::from("snapshot-think-1"),
                chunk_ix: 0,
                content: PreparedContent::Thinking {
                    content: thinking_text.to_owned(),
                    duration_ms: Some(3_200),
                },
            },
            PreparedRow {
                entry_id: SharedString::from("snapshot-tool-row-1"),
                chunk_ix: 0,
                content: PreparedContent::Tool(app::ToolCallView {
                    id: "snapshot-tool-1".to_owned(),
                    name: "read".to_owned(),
                    arguments: serde_json::json!({
                        "path": "entities/linxiao.xml"
                    }),
                    status: app::ToolStatus::Success,
                    result: Some(tool_result.to_owned()),
                    question: None,
                }),
            },
            PreparedRow {
                entry_id: SharedString::from("snapshot-think-reply"),
                chunk_ix: 0,
                content: PreparedContent::Text(assistant_text.to_owned()),
            },
        ];
        self.install_prepared(prepared, Vec::new(), Vec::new(), generation, cx);
        let mut checklist = app::Checklist::default();
        checklist.explanation = Some(if zh {
            "雨夜推门分镜核查计划".to_owned()
        } else {
            "Rainy night shot verification plan".to_owned()
        });
        checklist.items = vec![
            app::ChecklistItem::new(
                if zh {
                    "读取角色与场景设定"
                } else {
                    "Read character and location definitions"
                },
                app::ChecklistStatus::Completed,
            ),
            app::ChecklistItem::new(
                if zh {
                    "校对 nodes/shot.xml 提示词绑定"
                } else {
                    "Verify nodes/shot.xml prompt bindings"
                },
                app::ChecklistStatus::InProgress,
            ),
            app::ChecklistItem::new(
                if zh {
                    "生成候选镜头并审看"
                } else {
                    "Generate and review candidate takes"
                },
                app::ChecklistStatus::Pending,
            ),
        ];
        let sub_agent = app::SubAgentView {
            file: app::SessionFile::default(),
            run_id: None,
            parent_file: app::SessionFile::default(),
            name: if zh {
                "子代理 · 镜头连贯性审查".to_owned()
            } else {
                "Sub-Agent · Shot Continuity Reviewer".to_owned()
            },
            task: if zh {
                "校验角色外观与光线连贯性".to_owned()
            } else {
                "Verify character appearance and lighting continuity".to_owned()
            },
            status: app::SubAgentStatus::Completed,
            result: None,
            provider_id: None,
            model_id: None,
            thinking_level: None,
        };
        let insert_at = self.rows.len().saturating_sub(1);
        self.rows.insert(
            insert_at,
            TranscriptRow::CommandCall {
                entry_id: SharedString::from("snapshot-cmd-1"),
                command: SharedString::from("openflow-validate --shots nodes/shot.xml"),
                cwd: SharedString::from("openflow-semantic-sample"),
                unsandboxed: false,
                tail_lines: vec![
                    SharedString::from("OK entities/linxiao.xml (2 media refs)"),
                    SharedString::from("OK nodes/shot.xml (all @refs resolved)"),
                ],
                total_lines: 2,
            },
        );
        self.rows
            .insert(insert_at + 1, TranscriptRow::PlanChecklist { checklist });
        self.rows
            .insert(insert_at + 2, TranscriptRow::SubAgent { view: sub_agent });
        self.rebuild_indices();
        let count = self.rows.len();
        self.scroller.update(cx, |scroller, cx| {
            scroller.reset(count, cx);
        });
        self.toggle_thinking("snapshot-think-1", cx);
        self.toggle_tool("snapshot-tool-1", cx);
        self.scroller.update(cx, |scroller, cx| {
            if !scroller.scroll_to_item(1, cx) {
                scroller.scroll_to_end(cx);
            }
        });
        self.sync_viewport_window(cx);
        cx.notify();
    }

    pub(crate) fn snapshot_show_approval_and_question(&mut self, cx: &mut Context<Self>) {
        let zh = rust_i18n::locale().starts_with("zh");
        self.load_generation = self.load_generation.saturating_add(1);
        let generation = self.load_generation;
        self.expanded_tools.clear();
        self.expanded_rewrites.clear();
        self.expanded_plugin_contexts.clear();
        self.reply_diagnostics.clear();
        self.reset_streaming_state();
        self.set_session_name(
            Some(SharedString::from(if zh {
                "审批与交互确认"
            } else {
                "Approvals & Confirmation"
            })),
            cx,
        );
        let user_text = if zh {
            "把 @{linxiao} 的雨夜分镜改动写回 `nodes/shot.xml` 和 `docs/script.md`，并运行导出校验脚本。"
        } else {
            "Apply the rainy night storyboard updates to `nodes/shot.xml` and `docs/script.md`, then run the export validation script."
        };
        let view = UserMessageView {
            id: "snapshot-approval-user".to_owned(),
            queue_id: None,
            content: user_text.to_owned(),
            attachments: Vec::new(),
            mentions: Vec::new(),
            delivery: None,
            automation: None,
            rewritten_by: Vec::new(),
            original: None,
        };
        let prepared = vec![
            PreparedRow {
                entry_id: SharedString::from("snapshot-approval-user"),
                chunk_ix: 0,
                content: PreparedContent::User {
                    view,
                    from_automation: false,
                },
            },
            PreparedRow {
                entry_id: SharedString::from("snapshot-approval-tool"),
                chunk_ix: 0,
                content: PreparedContent::Tool(app::ToolCallView {
                    id: "snapshot-approval-call-1".to_owned(),
                    name: "apply_patch".to_owned(),
                    arguments: serde_json::json!({
                        "files": ["nodes/shot.xml", "docs/script.md"]
                    }),
                    status: app::ToolStatus::Running,
                    result: None,
                    question: None,
                }),
            },
        ];
        self.install_prepared(prepared, Vec::new(), Vec::new(), generation, cx);
        self.rebuild_indices();
        let count = self.rows.len();
        self.scroller.update(cx, |scroller, cx| {
            scroller.reset(count, cx);
            scroller.scroll_to_end(cx);
        });
        self.sync_viewport_window(cx);
        cx.notify();
    }

    pub fn load_snapshot(&mut self, snapshot: SessionSnapshot, cx: &mut Context<Self>) -> Task<()> {
        self.load_generation = self.load_generation.saturating_add(1);
        let generation = self.load_generation;
        self.expanded_tools.clear();
        self.expanded_rewrites.clear();
        self.expanded_plugin_contexts.clear();
        self.reply_diagnostics.clear();
        self.clear_entrances(cx);
        self.reset_streaming_state();
        self.set_session_name(snapshot.name.clone().map(SharedString::from), cx);
        self.prompt_proposal_busy.clear();
        let prompt_help_node = snapshot
            .file
            .prompt_help_node()
            .and_then(|node| app::SymbolId::parse(node).ok());
        let proposals = prompt_help_node
            .as_ref()
            .map(|node| app::AppHandle::prompt_proposals_from_snapshot(&snapshot, node))
            .unwrap_or_default();
        let sub_agents = snapshot.sub_agents.clone();
        let messages = snapshot.messages;
        logging::debug!(
            total_chars = snapshot.stats.total,
            messages = messages.len(),
            "session transcript requested"
        );
        cx.notify();
        cx.spawn(async move |this, cx| {
            let prepared = cx
                .background_spawn(async move { prepare_rows(messages) })
                .await;
            if let Err(error) = this.update(cx, |model, cx| {
                model.install_prepared(prepared, proposals, sub_agents, generation, cx)
            }) {
                logging::warn!(reason = ?error, "transcript released before snapshot install");
            }
        })
    }

    pub(super) fn clear_entrances(&mut self, cx: &mut Context<Self>) {
        for row in &mut self.rows {
            row.clear_entrance();
        }
        cx.notify();
    }

    fn reset_streaming_state(&mut self) {
        self.active_text_row = None;
        self.text_entered = false;
        self.active_text.clear();
        self.active_has_references = false;
        self.text_stream.reset();
        self.pending_text.clear();
        self.flush_gate.take();
        self.active_thinking_row = None;
        self.active_text_block = None;
        self.active_thinking_block = None;
        self.thinking_blocks.clear();
        self.live_turn_rows.clear();
        self.thinking_started = None;
        self.thinking_text.clear();
        self.pending_thinking.clear();
        self.thinking_ticker = self.thinking_ticker.wrapping_add(1);
    }

    fn install_prepared(
        &mut self,
        prepared: Vec<PreparedRow>,
        proposals: Vec<app::PromptProposal>,
        sub_agents: Vec<app::SubAgentView>,
        generation: u64,
        cx: &mut Context<Self>,
    ) {
        if generation != self.load_generation {
            return;
        }
        self.rows.clear();
        let skills = &self.skills;
        let mut remaining = proposals;
        let mut built = prepared
            .into_iter()
            .filter_map(|row| {
                let propose_call = match &row.content {
                    PreparedContent::Tool(call) if call.name == "propose_prompt" => {
                        Some(call.id.clone())
                    }
                    _ => None,
                };
                if let Some(call_id) = propose_call {
                    let index = remaining
                        .iter()
                        .position(|proposal| proposal.call_id() == call_id)?;
                    let proposal = remaining.remove(index);
                    return Some(TranscriptRow::PromptProposal {
                        entry_id: row.entry_id.clone(),
                        proposal,
                        expanded: false,
                    });
                }
                Some(build_prepared_row(row, skills))
            })
            .collect::<Vec<_>>();
        for proposal in remaining {
            built.push(TranscriptRow::PromptProposal {
                entry_id: SharedString::from(proposal.call_id().to_owned()),
                proposal,
                expanded: false,
            });
        }
        built.extend(
            sub_agents
                .into_iter()
                .map(|view| TranscriptRow::SubAgent { view }),
        );
        self.rows.extend(built);
        if self.rows.is_empty() {
            self.rows.push(TranscriptRow::Welcome);
        }
        self.image_generation = self.image_generation.wrapping_add(1);
        self.rebuild_indices();
        self.rebuild_inline_references();
        self.rebuild_reference_canvases();
        let count = self.rows.len();
        self.unread = 0;
        self.scroller.update(cx, |scroller, cx| {
            scroller.reset(count, cx);
            scroller.scroll_to_end(cx);
        });
        self.sync_viewport_window(cx);
        cx.notify();
    }

    pub fn push_stream_event(&mut self, event: AgentEvent, cx: &mut Context<Self>) {
        match event {
            AgentEvent::Text {
                block_id,
                delta,
                content,
                done,
            } => self.apply_text(block_id, delta, content, done, cx),
            AgentEvent::Thinking {
                block_id,
                delta,
                content,
                done,
                duration_ms,
            } => self.apply_thinking(block_id, delta, content, done, duration_ms, cx),
            AgentEvent::Tool { block_id, call } => self.apply_tool(block_id, call, cx),
            AgentEvent::Retry { block_prefix, .. } => {
                self.apply_retry(&block_prefix, cx);
                return;
            }
            AgentEvent::Rewound { entry_id } => {
                self.rewind_from(&entry_id, cx);
                return;
            }
            AgentEvent::UserMessage(view) => self.apply_user_message(view, cx),
            AgentEvent::SubAgent(view) => {
                self.apply_sub_agent(view, cx);
                return;
            }
            AgentEvent::SessionInfoUpdated { name } => {
                self.set_session_name(Some(SharedString::from(name)), cx);
                cx.notify();
                return;
            }
            _ => return,
        }
        self.schedule_flush(cx);
    }

    fn apply_text(
        &mut self,
        block_id: String,
        delta: Option<String>,
        content: Option<String>,
        done: bool,
        cx: &mut Context<Self>,
    ) {
        if self.text_stream.starts_block(&block_id) {
            self.flush_frame(cx);
            self.seal_active_text(cx);
            self.finish_thinking(cx);
            self.text_entered = false;
        }
        self.active_text_block = Some(block_id);
        if let Some(delta) = delta
            && !delta.is_empty()
        {
            self.text_stream.record_delta();
            self.pending_text.push_str(&delta);
        }
        if done {
            if let Some(content) = content
                && self.text_stream.accepts_full_content()
                && !content.is_empty()
            {
                self.pending_text.push_str(&content);
            }
            self.flush_frame(cx);
            self.seal_active_text(cx);
            self.text_stream.reset();
            self.active_text_block = None;
            self.text_entered = false;
        }
    }

    fn apply_thinking(
        &mut self,
        block_id: String,
        delta: Option<String>,
        content: Option<String>,
        done: bool,
        duration_ms: Option<u64>,
        cx: &mut Context<Self>,
    ) {
        let reported = duration_ms.map(Duration::from_millis);
        if self.active_thinking_block.as_deref() != Some(block_id.as_str()) {
            if done {
                if self.thinking_blocks.contains_key(&block_id) {
                    if let Some(block) = self.thinking_blocks.get(&block_id)
                        && block.done
                    {
                        return;
                    }
                    let entry_id = self.thinking_blocks.get_mut(&block_id).and_then(|block| {
                        block.done = true;
                        block.entry_id.clone()
                    });
                    if let Some(entry_id) = entry_id {
                        self.update_thinking_duration(&entry_id, reported, cx);
                    }
                    return;
                }
                let has_content = content.as_deref().is_some_and(|text| !text.is_empty())
                    || delta.as_deref().is_some_and(|text| !text.is_empty());
                if !has_content {
                    return;
                }
            }
            self.flush_frame(cx);
            self.finish_thinking(cx);
            self.active_thinking_block = Some(block_id.clone());
            self.thinking_blocks
                .insert(block_id.clone(), LiveThinkingBlock::default());
            self.thinking_started = Some(cx.background_executor().now());
        }
        if let Some(delta) = delta.as_deref().filter(|text| !text.is_empty()) {
            if let Some(block) = self.thinking_blocks.get_mut(&block_id) {
                if block.done {
                    return;
                }
                block.received_delta = true;
            }
            self.pending_thinking.push_str(delta);
        }
        if !done {
            return;
        }
        let accepts_full = self
            .thinking_blocks
            .get(&block_id)
            .is_some_and(|block| !block.received_delta);
        if accepts_full && let Some(content) = content.as_deref().filter(|text| !text.is_empty()) {
            self.pending_thinking.push_str(content);
        }
        self.flush_frame(cx);
        self.finish_thinking_with(reported, cx);
        self.finish_thinking_block(&block_id, reported, cx);
    }

    fn apply_user_message(&mut self, view: app::UserMessageView, cx: &mut Context<Self>) {
        self.flush_frame(cx);
        self.seal_active_text(cx);
        self.finish_thinking(cx);
        let user_key = SharedString::from(view.id.clone());
        if self.index.user_index.contains_key(&user_key) {
            return;
        }
        let has_media = !view.attachments.is_empty() || !view.mentions.is_empty();
        let entry_id = user_key.clone();
        let from_automation = view.automation.is_some();
        self.note_new_row(cx);
        self.rows.push(TranscriptRow::UserMessage {
            entry_id,
            view,
            steered: false,
            from_automation,
        });
        let index = self.rows.len().saturating_sub(1);
        self.index.user_index.insert(user_key, index);
        if has_media {
            self.index.image_user_indices.push(index);
            self.image_generation = self.image_generation.wrapping_add(1);
        }
        self.scroller.update(cx, |scroller, cx| {
            scroller.append(1, cx);
            scroller.remeasure_items(index..index + 1, cx);
        });
        cx.notify();
    }

    fn apply_sub_agent(&mut self, view: app::SubAgentView, cx: &mut Context<Self>) {
        let existing = self.rows.iter().position(|row| {
            matches!(
                row,
                TranscriptRow::SubAgent { view: current } if current.file == view.file
            )
        });
        if let Some(index) = existing {
            if let Some(TranscriptRow::SubAgent { view: current }) = self.rows.get_mut(index) {
                *current = view;
            }
            self.scroller.update(cx, |scroller, cx| {
                scroller.remeasure_items(index..index + 1, cx);
            });
            cx.notify();
            return;
        }
        self.note_new_row(cx);
        self.rows.push(TranscriptRow::SubAgent { view });
        let index = self.rows.len().saturating_sub(1);
        self.rebuild_indices();
        self.scroller.update(cx, |scroller, cx| {
            scroller.append(1, cx);
            scroller.remeasure_items(index..index + 1, cx);
        });
        cx.notify();
    }

    fn apply_retry(&mut self, block_prefix: &str, cx: &mut Context<Self>) {
        let mut removed_chunks = HashSet::new();
        let mut removed_thinking = HashSet::new();
        let mut removed_tools = HashSet::new();
        self.live_turn_rows.retain(|(block_id, marker)| {
            if !block_id.starts_with(block_prefix) {
                return true;
            }
            match marker {
                LiveRowMarker::AssistantChunk(chunk_ix) => {
                    removed_chunks.insert(*chunk_ix);
                }
                LiveRowMarker::Thinking(entry_id) => {
                    removed_thinking.insert(entry_id.clone());
                }
                LiveRowMarker::Tool(tool_id) => {
                    removed_tools.insert(tool_id.clone());
                }
            }
            false
        });
        if self
            .active_text_block
            .as_deref()
            .is_some_and(|block_id| block_id.starts_with(block_prefix))
        {
            self.active_text_row = None;
            self.active_text_block = None;
            self.text_entered = false;
            self.active_text.clear();
            self.active_has_references = false;
            self.text_stream.reset();
            self.pending_text.clear();
        }
        if self
            .active_thinking_block
            .as_deref()
            .is_some_and(|block_id| block_id.starts_with(block_prefix))
        {
            self.active_thinking_row = None;
            self.active_thinking_block = None;
            self.thinking_started = None;
            self.thinking_text.clear();
            self.pending_thinking.clear();
            self.thinking_ticker = self.thinking_ticker.wrapping_add(1);
        }
        self.thinking_blocks
            .retain(|block_id, _| !block_id.starts_with(block_prefix));
        for tool_id in &removed_tools {
            self.expanded_tools.remove(tool_id);
        }
        if removed_chunks.is_empty() && removed_thinking.is_empty() && removed_tools.is_empty() {
            return;
        }
        let before = self.rows.len();
        self.rows.retain(|row| match row {
            TranscriptRow::AssistantChunk {
                entry_id, chunk_ix, ..
            } => !(entry_id.as_ref() == LIVE_ENTRY_ID && removed_chunks.contains(chunk_ix)),
            TranscriptRow::ThinkingCard { entry_id, .. } => !removed_thinking.contains(entry_id),
            TranscriptRow::ThinkingDetailChunk {
                parent_entry_id, ..
            } => !removed_thinking.contains(parent_entry_id),
            TranscriptRow::ToolCall { row, .. } => !removed_tools.contains(row.call.id.as_str()),
            TranscriptRow::ToolDetailChunk { parent_tool_id, .. } => {
                !removed_tools.contains(parent_tool_id)
            }
            _ => true,
        });
        if self.rows.len() != before {
            self.active_text_row = None;
            self.active_thinking_row = None;
            self.rebuild_indices();
            let count = self.rows.len();
            self.scroller.update(cx, |scroller, cx| {
                scroller.reset(count, cx);
                scroller.scroll_to_end(cx);
            });
            self.sync_viewport_window(cx);
            cx.notify();
        }
    }

    pub fn rewind_from(&mut self, entry_id: &str, cx: &mut Context<Self>) {
        let Some(index) = self.rows.iter().position(|row| {
            matches!(
                row,
                TranscriptRow::UserMessage { entry_id: row_entry_id, .. }
                    if row_entry_id.as_ref() == entry_id
            )
        }) else {
            return;
        };
        self.reset_streaming_state();
        self.rows.truncate(index);
        if self.rows.is_empty() {
            self.rows.push(TranscriptRow::Welcome);
        }
        self.image_generation = self.image_generation.wrapping_add(1);
        self.rebuild_indices();
        self.rebuild_inline_references();
        self.rebuild_reference_canvases();
        let count = self.rows.len();
        self.scroller.update(cx, |scroller, cx| {
            scroller.reset(count, cx);
            scroller.scroll_to_end(cx);
        });
        self.sync_viewport_window(cx);
        cx.notify();
    }

    pub fn rebind_fork_entry_ids(&mut self, snapshot: &SessionSnapshot, cx: &mut Context<Self>) {
        let replies = snapshot
            .messages
            .iter()
            .filter(|message| message.role == SessionMessageRole::Assistant)
            .filter_map(|message| {
                message
                    .reply_to
                    .as_ref()
                    .map(|reply_to| (reply_to.as_str(), message.entry_id.as_str()))
            })
            .collect::<HashMap<_, _>>();
        let mut current_user = None;
        let mut changed = false;
        for row in &mut self.rows {
            match row {
                TranscriptRow::UserMessage { entry_id, .. } => {
                    current_user = Some(entry_id.to_string());
                }
                TranscriptRow::AssistantChunk { entry_id, .. }
                    if entry_id.as_ref() == LIVE_ENTRY_ID =>
                {
                    if let Some(user) = current_user.as_deref()
                        && let Some(reply) = replies.get(user)
                    {
                        *entry_id = SharedString::from((*reply).to_owned());
                        changed = true;
                    }
                }
                _ => {}
            }
        }
        if changed {
            self.rebuild_indices();
            cx.notify();
        }
    }

    fn apply_tool(&mut self, block_id: String, call: app::ToolCallView, cx: &mut Context<Self>) {
        self.flush_frame(cx);
        self.seal_active_text(cx);
        self.finish_thinking(cx);
        if call.name == "propose_prompt" {
            return;
        }
        let call = Arc::new(call);
        let tool_key = SharedString::from(call.id.clone());
        if let Some(&index) = self.index.tool_index.get(&tool_key) {
            let unchanged = matches!(
                self.rows.get(index),
                Some(TranscriptRow::ToolCall { row, .. }) if row.call.as_ref() == call.as_ref()
            );
            if unchanged {
                return;
            }
            let presentation = Arc::new(tool_details::format_tool(&call, &self.skills));
            let expanded = self.expanded_tools.contains(&tool_key);
            let old_count = self
                .index
                .tool_detail_counts
                .get(&tool_key)
                .copied()
                .unwrap_or(0);
            let mut updated_body = None;
            let mut clear_detail_rows = false;
            if let Some(TranscriptRow::ToolCall { row, .. }) = self.rows.get_mut(index) {
                row.call = call;
                row.presentation = presentation;
                if expanded {
                    if row.presentation.skills.is_empty()
                        && row.presentation.asked_questions.is_empty()
                    {
                        let markdown = row.presentation.body_markdown(row.full);
                        updated_body = Some((markdown, row.presentation.truncated(), row.full));
                    } else {
                        clear_detail_rows = true;
                    }
                }
            }
            if clear_detail_rows && old_count > 0 {
                self.splice_detail_rows(index, old_count, Vec::new(), cx);
            } else if let Some((markdown, truncated, full)) = updated_body {
                let new_rows = if markdown.is_empty() {
                    Vec::new()
                } else {
                    Self::build_tool_detail_rows(&tool_key, &markdown, truncated, full)
                };
                self.splice_detail_rows(index, old_count, new_rows, cx);
            } else {
                self.scroller.update(cx, |scroller, cx| {
                    scroller.remeasure_items(index..index + 1, cx);
                });
            }
            cx.notify();
            return;
        }
        let presentation = Arc::new(tool_details::format_tool(&call, &self.skills));
        self.note_new_row(cx);
        self.live_turn_rows
            .push((block_id, LiveRowMarker::Tool(tool_key.clone())));
        self.rows.push(TranscriptRow::ToolCall {
            entry_id: SharedString::from(LIVE_ENTRY_ID),
            row: ToolRow {
                call,
                presentation,
                full: false,
            },
        });
        let index = self.rows.len().saturating_sub(1);
        self.index.tool_index.insert(tool_key, index);
        self.scroller.update(cx, |scroller, cx| {
            scroller.append(1, cx);
            scroller.remeasure_items(index..index + 1, cx);
        });
        cx.notify();
    }

    pub fn flush_frame(&mut self, cx: &mut Context<Self>) {
        self.flush_gate.take();
        if self.pending_text.is_empty() && self.pending_thinking.is_empty() {
            return;
        }
        self.counters.transcript_flushed();
        self.write_pending_text(cx);
        self.write_pending_thinking(cx);
        cx.notify();
    }

    fn schedule_flush(&mut self, cx: &mut Context<Self>) {
        if self.pending_text.is_empty() && self.pending_thinking.is_empty() {
            return;
        }
        if !self.flush_gate.request() {
            return;
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(STREAM_FLUSH_INTERVAL).await;
            if let Err(error) = this.update(cx, |model, cx| model.flush_frame(cx)) {
                logging::warn!(reason = ?error, "transcript released before stream flush");
            }
        })
        .detach();
    }

    fn write_pending_text(&mut self, cx: &mut Context<Self>) {
        let pending = std::mem::take(&mut self.pending_text);
        let mut rest = pending.as_str();
        while !rest.is_empty() {
            if self.active_text.len().saturating_add(rest.len()) <= STREAM_SEAL_BYTES {
                self.append_active_text(rest, cx);
                break;
            }
            let mut combined = String::with_capacity(self.active_text.len() + rest.len());
            combined.push_str(&self.active_text);
            combined.push_str(rest);
            let Some(offset) = markdown_seal_offset(&combined, STREAM_SEAL_BYTES) else {
                self.append_active_text(rest, cx);
                break;
            };
            let Some(cut) = offset.checked_sub(self.active_text.len()) else {
                self.append_active_text(rest, cx);
                break;
            };
            if cut == 0 {
                self.append_active_text(rest, cx);
                break;
            }
            let Some((head, tail)) = rest.split_at_checked(cut) else {
                self.append_active_text(rest, cx);
                break;
            };
            self.append_active_text(head, cx);
            self.seal_active_text(cx);
            rest = tail;
        }
    }

    fn append_active_text(&mut self, text: &str, cx: &mut Context<Self>) {
        if text.is_empty() {
            return;
        }
        if !self.active_has_references
            && (text.contains("@{") || (self.active_text.ends_with('@') && text.starts_with('{')))
        {
            self.active_has_references = true;
        }
        self.active_text.push_str(text);
        let created = self.active_text_row.is_none();
        if created {
            let text_view = cx.new(|cx| TextViewState::markdown("", cx).selectable(true));
            let chunk_ix = self.stream_chunk_ix;
            self.stream_chunk_ix = self.stream_chunk_ix.saturating_add(1);
            self.note_new_row(cx);
            if let Some(block_id) = self.active_text_block.clone() {
                self.live_turn_rows
                    .push((block_id, LiveRowMarker::AssistantChunk(chunk_ix)));
            }
            self.rows.push(TranscriptRow::AssistantChunk {
                entry_id: SharedString::from(LIVE_ENTRY_ID),
                chunk_ix,
                display: Arc::from(""),
                text_view: Some(text_view),
                source: SharedString::default(),
                sealed: false,
                entered_at: (!self.text_entered).then(|| cx.background_executor().now()),
            });
            self.text_entered = true;
            let row_index = self.rows.len().saturating_sub(1);
            self.active_text_row = Some(row_index);
            self.index
                .assistant_turn_tail
                .insert(SharedString::from(LIVE_ENTRY_ID), row_index);
            self.index.last_assistant_chunk = Some(row_index);
            self.scroller.update(cx, |scroller, cx| {
                scroller.append(1, cx);
            });
        }
        let Some(index) = self.active_text_row else {
            return;
        };
        if let Some(TranscriptRow::AssistantChunk {
            display,
            text_view,
            ..
        }) = self.rows.get_mut(index)
        {
            if self.active_has_references {
                *display = Arc::<str>::from(self.active_text.as_str());
            }
            if let Some(view) = text_view.as_ref() {
                view.update(cx, |state, cx| state.push_str(text, cx));
            }
        }
        if self.active_has_references && text.contains('}') {
            let segments = parse_inline_reference_segments(&self.active_text);
            self.cache_inline_references(segments);
        }
        self.counters.transcript_row_remeasured();
        self.scroller.update(cx, |scroller, cx| {
            scroller.remeasure_items(index..index + 1, cx);
        });
    }

    fn seal_active_text(&mut self, cx: &mut Context<Self>) {
        let Some(index) = self.active_text_row.take() else {
            return;
        };
        let raw = std::mem::take(&mut self.active_text);
        let segments = parse_inline_reference_segments(&raw);
        let display_arc = Arc::<str>::from(raw.as_str());
        let source = SharedString::from(raw);
        if let Some(TranscriptRow::AssistantChunk {
            display: row_display,
            text_view,
            sealed,
            source: row_source,
            ..
        }) = self.rows.get_mut(index)
        {
            *row_display = display_arc;
            *sealed = true;
            *row_source = source;
            *text_view = None;
        }
        self.active_has_references = false;
        self.cache_inline_references(segments);
        self.sync_viewport_window(cx);
        self.scroller.update(cx, |scroller, cx| {
            scroller.remeasure_items(index..index + 1, cx);
        });
    }

    fn write_pending_thinking(&mut self, cx: &mut Context<Self>) {
        let text = std::mem::take(&mut self.pending_thinking);
        if text.is_empty() {
            return;
        }
        self.thinking_text.push_str(&text);
        if self.active_thinking_row.is_none() {
            let entry_id =
                SharedString::from(format!("{LIVE_ENTRY_ID}-thinking-{}", self.stream_chunk_ix));
            self.stream_chunk_ix = self.stream_chunk_ix.saturating_add(1);
            if let Some(block_id) = self.active_thinking_block.clone() {
                self.live_turn_rows
                    .push((block_id.clone(), LiveRowMarker::Thinking(entry_id.clone())));
                if let Some(block) = self.thinking_blocks.get_mut(&block_id) {
                    block.entry_id = Some(entry_id.clone());
                }
            }
            self.note_new_row(cx);
            self.rows.push(TranscriptRow::ThinkingCard {
                entry_id: entry_id.clone(),
                duration: None,
                streaming: true,
                expanded: false,
                preview: Arc::from(""),
                full_text: Arc::from(""),
                truncated: false,
                full: false,
            });
            let row_index = self.rows.len().saturating_sub(1);
            self.active_thinking_row = Some(row_index);
            self.index.thinking_index.insert(entry_id, row_index);
            self.ensure_thinking_ticker(cx);
            self.scroller.update(cx, |scroller, cx| {
                scroller.append(1, cx);
            });
        }
        let Some(index) = self.active_thinking_row else {
            return;
        };
        let duration = self.thinking_elapsed_duration(cx.background_executor().now());
        if let Some(TranscriptRow::ThinkingCard {
            duration: row_duration,
            expanded,
            full,
            truncated,
            ..
        }) = self.rows.get_mut(index)
        {
            *row_duration = duration;
            if *expanded && (*full || !*truncated) {
                self.refresh_thinking_details(index, cx);
            }
        }
        self.counters.transcript_row_remeasured();
        self.scroller.update(cx, |scroller, cx| {
            scroller.remeasure_items(index..index + 1, cx);
        });
    }

    fn thinking_elapsed_duration(&self, now: Instant) -> Option<Duration> {
        self.thinking_started
            .map(|started| now.saturating_duration_since(started))
    }

    fn ensure_thinking_ticker(&mut self, cx: &mut Context<Self>) {
        if self.active_thinking_row.is_none() && self.thinking_started.is_none() {
            return;
        }
        self.thinking_ticker = self.thinking_ticker.wrapping_add(1);
        let ticker = self.thinking_ticker;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(THINKING_TICK).await;
                let keep_going = this.update(cx, |model, cx| {
                    if model.thinking_ticker != ticker {
                        return false;
                    }
                    let Some(index) = model.active_thinking_row else {
                        return false;
                    };
                    model.refresh_thinking_elapsed(index, cx);
                    true
                });
                match keep_going {
                    Ok(true) => {}
                    Ok(false) | Err(_) => return,
                }
            }
        })
        .detach();
    }

    fn refresh_thinking_elapsed(&mut self, index: usize, cx: &mut Context<Self>) {
        let duration = self.thinking_elapsed_duration(cx.background_executor().now());
        if let Some(TranscriptRow::ThinkingCard {
            duration: row_duration,
            ..
        }) = self.rows.get_mut(index)
        {
            if *row_duration == duration {
                return;
            }
            *row_duration = duration;
            cx.notify();
        }
    }

    fn finish_thinking(&mut self, cx: &mut Context<Self>) {
        self.finish_thinking_with(None, cx);
    }

    fn finish_thinking_with(&mut self, reported: Option<Duration>, cx: &mut Context<Self>) {
        self.active_thinking_block = None;
        let Some(index) = self.active_thinking_row.take() else {
            self.thinking_started = None;
            self.thinking_text.clear();
            return;
        };
        self.thinking_ticker = self.thinking_ticker.wrapping_add(1);
        let now = cx.background_executor().now();
        let duration = reported.or_else(|| self.thinking_elapsed_duration(now));
        self.thinking_started = None;
        let text = std::mem::take(&mut self.thinking_text);
        let (preview, truncated) = tool_details::markdown_preview(&text);
        let full_text = Arc::<str>::from(text.as_str());
        let preview = Arc::<str>::from(preview);
        if let Some(TranscriptRow::ThinkingCard {
            streaming,
            duration: row_duration,
            preview: row_preview,
            full_text: row_text,
            truncated: row_truncated,
            ..
        }) = self.rows.get_mut(index)
        {
            *streaming = false;
            *row_duration = duration;
            *row_preview = preview;
            *row_text = full_text;
            *row_truncated = truncated;
        }
        if matches!(
            self.rows.get(index),
            Some(TranscriptRow::ThinkingCard { expanded: true, .. })
        ) {
            self.refresh_thinking_details(index, cx);
        } else {
            self.scroller.update(cx, |scroller, cx| {
                scroller.remeasure_items(index..index + 1, cx);
            });
        }
        cx.notify();
    }

    fn finish_thinking_block(
        &mut self,
        block_id: &str,
        reported: Option<Duration>,
        cx: &mut Context<Self>,
    ) {
        let entry_id = self.thinking_blocks.get_mut(block_id).and_then(|block| {
            block.done = true;
            block.entry_id.clone()
        });
        if let Some(entry_id) = entry_id {
            self.update_thinking_duration(&entry_id, reported, cx);
        }
    }

    fn update_thinking_duration(
        &mut self,
        entry_id: &SharedString,
        reported: Option<Duration>,
        cx: &mut Context<Self>,
    ) {
        let Some(reported) = reported else {
            return;
        };
        let Some(&index) = self.index.thinking_index.get(entry_id) else {
            return;
        };
        let changed = if let Some(TranscriptRow::ThinkingCard {
            duration: row_duration,
            ..
        }) = self.rows.get_mut(index)
        {
            if *row_duration == Some(reported) {
                false
            } else {
                *row_duration = Some(reported);
                true
            }
        } else {
            false
        };
        if !changed {
            return;
        }
        self.scroller.update(cx, |scroller, cx| {
            scroller.remeasure_items(index..index + 1, cx);
        });
        cx.notify();
    }

    fn note_new_row(&mut self, cx: &mut Context<Self>) {
        if matches!(self.rows.first(), Some(TranscriptRow::Welcome)) {
            self.rows.remove(0);
            self.rebuild_indices();
            self.scroller.update(cx, |scroller, cx| {
                scroller.splice(0..1, 0, cx);
            });
        }
        if self.scroller.read(cx).is_scrolled_up() {
            self.unread = self.unread.saturating_add(1);
        }
    }

    fn refresh_thinking_details(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(TranscriptRow::ThinkingCard {
            entry_id,
            expanded,
            preview,
            full_text,
            truncated,
            full,
            ..
        }) = self.rows.get_mut(index)
        else {
            return;
        };
        let entry_id = entry_id.clone();
        let old_count = self
            .index
            .thinking_detail_counts
            .get(&entry_id)
            .copied()
            .unwrap_or(0);
        let new_rows = if *expanded {
            let source = if self.active_thinking_row == Some(index) {
                if *full {
                    Arc::<str>::from(self.thinking_text.as_str())
                } else {
                    let (text, clipped) = tool_details::markdown_preview(&self.thinking_text);
                    *truncated = clipped;
                    Arc::from(text)
                }
            } else if *full {
                full_text.clone()
            } else {
                preview.clone()
            };
            Self::build_thinking_detail_rows(&entry_id, &source, *truncated, *full)
        } else {
            Vec::new()
        };
        self.splice_detail_rows(index, old_count, new_rows, cx);
    }

    pub fn toggle_thinking(&mut self, entry_id: &str, cx: &mut Context<Self>) {
        let Some(&index) = self.index.thinking_index.get(&SharedString::from(entry_id)) else {
            return;
        };
        if let Some(TranscriptRow::ThinkingCard { expanded, .. }) = self.rows.get_mut(index) {
            *expanded = !*expanded;
            self.refresh_thinking_details(index, cx);
            cx.notify();
        }
    }

    pub fn show_more_thinking(&mut self, entry_id: &str, cx: &mut Context<Self>) {
        let Some(&index) = self.index.thinking_index.get(&SharedString::from(entry_id)) else {
            return;
        };
        if let Some(TranscriptRow::ThinkingCard { full, .. }) = self.rows.get_mut(index) {
            *full = true;
            self.refresh_thinking_details(index, cx);
            cx.notify();
        }
    }

    pub fn show_less_thinking(&mut self, entry_id: &str, cx: &mut Context<Self>) {
        let Some(&index) = self.index.thinking_index.get(&SharedString::from(entry_id)) else {
            return;
        };
        if let Some(TranscriptRow::ThinkingCard { full, .. }) = self.rows.get_mut(index) {
            *full = false;
            self.refresh_thinking_details(index, cx);
            cx.notify();
        }
    }

    pub fn show_more_tool(&mut self, tool_id: &str, cx: &mut Context<Self>) {
        self.set_tool_full(tool_id, true, cx);
    }

    pub fn show_less_tool(&mut self, tool_id: &str, cx: &mut Context<Self>) {
        self.set_tool_full(tool_id, false, cx);
    }

    fn set_tool_full(&mut self, tool_id: &str, full: bool, cx: &mut Context<Self>) {
        let tool_key = SharedString::from(tool_id);
        let Some(&index) = self.index.tool_index.get(&tool_key) else {
            return;
        };
        let expanded = self.expanded_tools.contains(&tool_key);
        let mut markdown = None;
        if let Some(TranscriptRow::ToolCall { row, .. }) = self.rows.get_mut(index) {
            row.full = full;
            if expanded
                && row.presentation.skills.is_empty()
                && row.presentation.asked_questions.is_empty()
            {
                markdown = Some((
                    row.presentation.body_markdown(full),
                    row.presentation.truncated(),
                ));
            }
        }
        if let Some((markdown, truncated)) = markdown {
            let old_count = self
                .index
                .tool_detail_counts
                .get(&tool_key)
                .copied()
                .unwrap_or(0);
            let new_rows = Self::build_tool_detail_rows(&tool_key, &markdown, truncated, full);
            self.splice_detail_rows(index, old_count, new_rows, cx);
        }
        cx.notify();
    }

    pub fn jump_to_latest(&mut self, cx: &mut Context<Self>) {
        self.unread = 0;
        self.scroller.update(cx, |scroller, cx| {
            scroller.scroll_to_end(cx);
        });
        self.sync_viewport_window(cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use app::{AgentEvent, SessionMessage, SessionMessageRole};
    use gpui_kit::{AppContext, SharedString, TestAppContext};
    use project_model::{
        CreativeDefaults, SemanticSnapshot, SemanticUpdate, SourceFile, parse_source,
        update_snapshot,
    };

    use super::{
        FlushGate, LIVE_ENTRY_ID, PreparedContent, PreparedRow, TextStream, TranscriptModel,
        TranscriptRow, build_prepared_row, escape_markdown, markdown_seal_offset, prepare_rows,
        readable_references_markdown, readable_references_question_markdown,
        readable_references_text, split_markdown_chunks,
    };
    use crate::perf::WorkloadCounters;
    const LINXIAO: &str = r#"<entity id="linxiao" kind="character" name="林霄">
  <variant id="default" name="少年">
    <desc>黑发微乱，穿青色布衣。</desc>
  </variant>
  <variant id="elder" name="老年">
    <desc>须发花白。</desc>
  </variant>
</entity>
"#;

    fn reference_snapshot() -> SemanticSnapshot {
        let source = SourceFile::new(
            "entities/linxiao.xml".to_owned(),
            "rev-1".to_owned(),
            Arc::from(LINXIAO.as_bytes()),
        );
        let update = SemanticUpdate::new()
            .with_defaults(CreativeDefaults::default())
            .with_file(parse_source(source, None));
        update_snapshot(None, update)
    }

    #[test]
    fn assistant_references_become_a_trailing_read_only_row() {
        let message = SessionMessage {
            id: "assistant-1".to_owned(),
            entry_id: "assistant-1".to_owned(),
            role: SessionMessageRole::Assistant,
            content: "见 @{linxiao} 与 @{inn#name}".to_owned(),
            parts: Vec::new(),
            reply_to: None,
            error: None,
            streaming: false,
            attachments: Vec::new(),
            mentions: Vec::new(),
            automation: None,
            queue_id: None,
            delivery: None,
            report: None,
            peer_message: None,
            plugin_context: None,
            rewritten_by: Vec::new(),
            original: None,
        };
        let rows = prepare_rows(vec![message]);
        assert!(rows.iter().any(|row| matches!(
            &row.content,
            PreparedContent::References { message_id, references }
                if message_id == "assistant-1"
                    && references.as_slice()
                        == ["@{linxiao}".to_owned(), "@{inn#name}".to_owned()]
        )));
    }

    #[test]
    fn readable_references_replace_braced_addresses_outside_code() {
        let snapshot = reference_snapshot();
        let source = "见 @{linxiao} 和 `@{linxiao}`。\n\n```xml\n<ref>@{linxiao}</ref>\n```\n\n    @{linxiao}\n\n@{linxiao/elder} 与 @{missing}";
        let display = readable_references_markdown(source, Some(&snapshot));
        assert!(display.contains("见 林霄 和 `@{linxiao}`"));
        assert!(display.contains("<ref>@{linxiao}</ref>"));
        assert!(display.contains("    @{linxiao}"));
        assert!(display.contains("林霄 · 老年"));
        assert!(display.contains("missing"));
        assert!(!display.contains("@{missing}"));
        assert_eq!(display.matches("@{linxiao}").count(), 3);
    }

    #[test]
    fn readable_text_drops_blank_edge_lines_and_keeps_indentation() {
        let snapshot = reference_snapshot();
        assert_eq!(
            readable_references_text("\n\n  见 @{linxiao}\n\n", Some(&snapshot)),
            "  见 林霄"
        );
        assert_eq!(readable_references_text("\n \n", None), "");
        assert_eq!(
            readable_references_text("first\n\nsecond\n", None),
            "first\n\nsecond"
        );
    }

    #[test]
    fn readable_text_keeps_code_spans_literal_without_markdown_escapes() {
        let snapshot = reference_snapshot();
        let source = "甲 @{linxiao} 乙 `@{linxiao}`";
        assert_eq!(
            readable_references_text(source, Some(&snapshot)),
            "甲 林霄 乙 `@{linxiao}`"
        );
        assert_eq!(
            readable_references_text("plain @{linxiao}", None),
            "plain @{linxiao}"
        );
    }

    #[test]
    fn markdown_reference_names_escape_html_and_entities() {
        assert_eq!(escape_markdown("A<主角> & B"), "A\\<主角\\> \\& B");
    }

    #[test]
    fn question_references_resolve_and_never_show_raw_syntax() {
        let snapshot = reference_snapshot();
        let scope = project_model::SymbolScope::Global;
        let resolved =
            readable_references_question_markdown("见 @{linxiao} 与 @{missing}", Some(&snapshot), &scope);
        assert!(resolved.contains("林霄"));
        assert!(resolved.contains("missing"));
        assert!(!resolved.contains("@{"));
        let fallback = readable_references_question_markdown("见 @{linxiao}", None, &scope);
        assert_eq!(fallback, "见 linxiao");
    }

    #[gpui_kit::test]
    fn assistant_chunks_keep_the_raw_reference_payload_for_copy(cx: &mut TestAppContext) {
        let raw = "见 @{linxiao} 与 `@{linxiao}`";
        cx.update(|cx| {
            let model = cx.new(|cx| TranscriptModel::new(Arc::new(WorkloadCounters::new()), cx));
            model.update(cx, |_, _| {
                let row = build_prepared_row(
                    PreparedRow {
                        entry_id: SharedString::from("assistant-1"),
                        chunk_ix: 0,
                        content: PreparedContent::Text(raw.to_owned()),
                    },
                    &[],
                );
                match row {
                    TranscriptRow::AssistantChunk {
                        source,
                        display,
                        sealed,
                        ..
                    } => {
                        assert!(sealed);
                        assert_eq!(source.as_ref(), raw);
                        assert_eq!(display.as_ref(), raw);
                    }
                    _ => panic!("assistant chunk expected"),
                }
            });
        });
    }

    #[test]
    fn user_references_display_names_but_keep_the_raw_copy_content() {
        let snapshot = reference_snapshot();
        let view = app::UserMessageView {
            id: "user-1".to_owned(),
            queue_id: None,
            content: "见 @{linxiao}".to_owned(),
            attachments: Vec::new(),
            mentions: Vec::new(),
            delivery: None,
            automation: None,
            rewritten_by: Vec::new(),
            original: None,
        };
        assert_eq!(
            readable_references_text(&view.content, Some(&snapshot)),
            "见 林霄"
        );
        assert_eq!(view.content, "见 @{linxiao}");
    }

    #[gpui_kit::test]
    fn streamed_deltas_coalesce_into_one_flush(cx: &mut TestAppContext) {
        let counters = Arc::new(WorkloadCounters::new());
        let model = cx.update(|cx| {
            let counters = counters.clone();
            cx.new(|cx| TranscriptModel::new(counters, cx))
        });
        cx.update(|cx| {
            model.update(cx, |model, cx| {
                for index in 0..64 {
                    model.push_stream_event(
                        AgentEvent::Text {
                            block_id: "text-0".to_owned(),
                            delta: Some(format!("word {index} ")),
                            content: None,
                            done: false,
                        },
                        cx,
                    );
                }
            });
        });
        cx.executor()
            .advance_clock(super::STREAM_FLUSH_INTERVAL * 2);
        cx.run_until_parked();
        assert_eq!(counters.snapshot().transcript_flushes, 1);
    }

    #[gpui_kit::test]
    fn streamed_continuations_do_not_create_fresh_entrances(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let model = cx.new(|cx| TranscriptModel::new(Arc::new(WorkloadCounters::new()), cx));
            model.update(cx, |model, cx| {
                let entrances = |model: &TranscriptModel| {
                    model
                        .rows()
                        .iter()
                        .filter_map(|row| match row {
                            TranscriptRow::AssistantChunk { entered_at, .. } => *entered_at,
                            _ => None,
                        })
                        .collect::<Vec<_>>()
                };
                model.append_active_text("first chunk", cx);
                let first = entrances(model);
                assert_eq!(first.len(), 1);
                assert!(!first.is_empty());
                model.append_active_text(" grows", cx);
                model.append_active_text(" more", cx);
                assert_eq!(entrances(model), first);
                model.clear_entrances(cx);
                assert!(entrances(model).is_empty());
            });
        });
    }

    #[gpui_kit::test]
    fn a_new_session_does_not_reuse_entrance_keys(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let model = cx.new(|cx| TranscriptModel::new(Arc::new(WorkloadCounters::new()), cx));
            model.update(cx, |model, cx| {
                model.append_active_text("before", cx);
                model.reset_streaming_state();
                model.append_active_text("after", cx);
                let chunks = model
                    .rows()
                    .iter()
                    .filter_map(|row| match row {
                        TranscriptRow::AssistantChunk { chunk_ix, .. } => Some(*chunk_ix),
                        _ => None,
                    })
                    .collect::<Vec<_>>();
                assert_eq!(chunks, [0, 1]);
            });
        });
    }

    #[gpui_kit::test]
    fn tool_cards_expand_independently(cx: &mut TestAppContext) {
        let counters = Arc::new(WorkloadCounters::new());
        let model = cx.update(|cx| cx.new(|cx| TranscriptModel::new(counters, cx)));
        cx.update(|cx| {
            model.update(cx, |model, cx| model.toggle_tool("tool-1", cx));
            assert!(model.read(cx).tool_expanded("tool-1"));
            assert!(!model.read(cx).tool_expanded("tool-2"));
        });
    }

    #[gpui_kit::test]
    fn expanded_tool_stays_open_and_updates_details_when_call_finishes(
        cx: &mut TestAppContext,
    ) {
        let model = cx
            .update(|cx| cx.new(|cx| TranscriptModel::new(Arc::new(WorkloadCounters::new()), cx)));
        cx.update(|cx| {
            model.update(cx, |model, cx| {
                model.push_stream_event(
                    AgentEvent::Tool {
                        block_id: "call-1".to_owned(),
                        call: app::ToolCallView {
                            id: "call-1".to_owned(),
                            name: "read".to_owned(),
                            arguments: serde_json::json!({"path": "entities/linxiao.xml"}),
                            status: app::ToolStatus::Running,
                            result: None,
                            question: None,
                        },
                    },
                    cx,
                );
                model.toggle_tool("call-1", cx);
                assert!(model.tool_expanded("call-1"));
                assert!(model.rows().iter().any(|row| matches!(
                    row,
                    TranscriptRow::ToolCall { row, .. }
                        if row.call.status == app::ToolStatus::Running
                            && row.presentation.target.as_deref()
                                == Some("entities/linxiao.xml")
                )));
                assert!(model.rows().iter().any(|row| matches!(
                    row,
                    TranscriptRow::ToolDetailChunk { .. }
                )));
                model.push_stream_event(
                    AgentEvent::Tool {
                        block_id: "call-1".to_owned(),
                        call: app::ToolCallView {
                            id: "call-1".to_owned(),
                            name: "read".to_owned(),
                            arguments: serde_json::json!({"path": "entities/linxiao.xml"}),
                            status: app::ToolStatus::Success,
                            result: Some("{\"ok\":true}".to_owned()),
                            question: None,
                        },
                    },
                    cx,
                );
                assert!(model.tool_expanded("call-1"));
                assert!(model.rows().iter().any(|row| matches!(
                    row,
                    TranscriptRow::ToolCall { row, .. }
                        if row.call.status == app::ToolStatus::Success && !row.full
                )));
                assert!(model.rows().iter().any(|row| matches!(
                    row,
                    TranscriptRow::ToolDetailChunk { content, .. } if content.contains("ok")
                )));
                assert_eq!(model.rows().len(), model.scroller.read(cx).item_count());
            });
        });
    }

    #[test]
    fn done_after_deltas_does_not_repeat_the_full_text() {
        let mut stream = TextStream::default();
        assert!(stream.starts_block("text-0"));
        assert!(stream.accepts_full_content());
        stream.record_delta();
        assert!(!stream.accepts_full_content());
        assert!(!stream.starts_block("text-0"));
        assert!(stream.starts_block("text-1"));
        assert!(stream.accepts_full_content());
    }

    #[test]
    fn a_frame_flush_is_scheduled_once_per_burst() {
        let mut gate = FlushGate::default();
        assert!(gate.request());
        assert!(!gate.request());
        assert!(!gate.request());
        assert!(gate.take());
        assert!(!gate.take());
        assert!(gate.request());
    }

    #[test]
    fn seals_at_a_markdown_boundary_outside_code_fences() {
        let mut source = String::from("intro paragraph\n\n```rust\n");
        source.push_str(&"let value = 1;\n".repeat(700));
        source.push_str("```\n\nfollowing paragraph\n\n");
        let offset = markdown_seal_offset(&source, 8 * 1024);
        assert!(offset.is_some(), "a boundary after the fence");
        let offset = offset.unwrap_or(0);
        assert!(offset >= 8 * 1024);
        assert_eq!(source[..offset].matches("```").count() % 2, 0);
        assert!(source[offset..].starts_with("following paragraph"));
    }

    #[test]
    fn keeps_a_growing_fence_in_one_chunk() {
        let mut source = String::from("```text\n");
        source.push_str(&"line\n".repeat(4000));
        assert_eq!(markdown_seal_offset(&source, 8 * 1024), None);
    }

    #[test]
    fn chunks_do_not_split_code_fences() {
        let source = format!(
            "intro\n\n```rust\n{}\n```\n\ntail",
            "let value = 1;\n".repeat(2000)
        );
        let chunks = split_markdown_chunks(&source, 1024);
        assert!(!chunks.is_empty());
        let joined = chunks.join("");
        assert_eq!(joined.matches("```").count(), source.matches("```").count());
    }

    #[test]
    fn chunks_repeat_reference_definitions() {
        let source = format!("[id]: https://example.com\n\n{}", "text\n".repeat(2000));
        let chunks = split_markdown_chunks(&source, 1024);
        assert!(chunks.len() > 1);
        assert!(chunks[1..].iter().all(|chunk| chunk.contains("[id]:")));
        assert_eq!(super::split_markdown_source(&source, 1024).concat(), source);
    }

    fn tool_call(
        id: &str,
        name: &str,
        status: app::ToolStatus,
        result: Option<&str>,
    ) -> app::ToolCallView {
        app::ToolCallView {
            id: id.to_owned(),
            name: name.to_owned(),
            arguments: serde_json::json!({"names": ["workflow"]}),
            status,
            result: result.map(str::to_owned),
            question: None,
        }
    }

    #[gpui_kit::test]
    fn streamed_tool_events_update_one_row_in_place(cx: &mut TestAppContext) {
        let model = cx
            .update(|cx| cx.new(|cx| TranscriptModel::new(Arc::new(WorkloadCounters::new()), cx)));
        cx.update(|cx| {
            model.update(cx, |model, cx| {
                model.push_stream_event(
                    AgentEvent::Tool {
                        block_id: "call-1".to_owned(),
                        call: tool_call("call-1", "read_skill", app::ToolStatus::Running, None),
                    },
                    cx,
                );
                model.push_stream_event(
                    AgentEvent::Tool {
                        block_id: "call-1".to_owned(),
                        call: tool_call(
                            "call-1",
                            "read_skill",
                            app::ToolStatus::Success,
                            Some(
                                "{\"skills\":[{\"name\":\"workflow\",\"location\":\"builtin\",\"content\":\"# Workflow\"}],\"missing\":[]}",
                            ),
                        ),
                    },
                    cx,
                );
            });
        });
        let rows = cx.update(|cx| model.read(cx).rows().to_vec());
        let tools = rows
            .iter()
            .filter_map(|row| match row {
                TranscriptRow::ToolCall { row, .. } => {
                    Some((row.call.clone(), row.presentation.clone()))
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0].0.status, app::ToolStatus::Success);
        assert_eq!(tools[0].1.skills.len(), 1);
        assert!(tools[0].1.sections.is_empty());
        assert_eq!(tools[0].1.skills[0].name, "workflow");
    }

    #[gpui_kit::test]
    fn expanded_request_input_drops_raw_details_when_answered(cx: &mut TestAppContext) {
        let model = cx
            .update(|cx| cx.new(|cx| TranscriptModel::new(Arc::new(WorkloadCounters::new()), cx)));
        let arguments = serde_json::json!({
            "question": "Confirm the look",
            "questions": [{
                "id": "look",
                "header": "Look",
                "question": "Which look?",
                "type": "choice",
                "options": [{"label": "Rain coat"}, {"label": "Robe"}]
            }]
        });
        let call = |status, result: Option<&str>| app::ToolCallView {
            id: "call-1".to_owned(),
            name: "requestInput".to_owned(),
            arguments: arguments.clone(),
            status,
            result: result.map(str::to_owned),
            question: None,
        };
        cx.update(|cx| {
            model.update(cx, |model, cx| {
                model.push_stream_event(
                    AgentEvent::Tool {
                        block_id: "call-1".to_owned(),
                        call: call(app::ToolStatus::Running, None),
                    },
                    cx,
                );
                model.toggle_tool("call-1", cx);
            });
        });
        cx.update(|cx| {
            model.update(cx, |model, cx| {
                model.push_stream_event(
                    AgentEvent::Tool {
                        block_id: "call-1".to_owned(),
                        call: call(
                            app::ToolStatus::Success,
                            Some(
                                "{\"status\":\"answered\",\"answers\":[{\"id\":\"look\",\"header\":\"Look\",\"question\":\"Which look?\",\"selected\":[\"Rain coat\"],\"text\":null,\"custom\":null,\"note\":null}]}",
                            ),
                        ),
                    },
                    cx,
                );
            });
        });
        let rows = cx.update(|cx| model.read(cx).rows().to_vec());
        assert!(rows.iter().any(|row| matches!(
            row,
            TranscriptRow::ToolCall { row, .. } if row.presentation.asked_questions.len() == 1
        )));
        assert!(
            !rows
                .iter()
                .any(|row| matches!(row, TranscriptRow::ToolDetailChunk { .. }))
        );
    }

    #[gpui_kit::test]
    fn a_streamed_user_message_appears_with_its_entry_id(cx: &mut TestAppContext) {
        let model = cx
            .update(|cx| cx.new(|cx| TranscriptModel::new(Arc::new(WorkloadCounters::new()), cx)));
        cx.update(|cx| {
            model.update(cx, |model, cx| {
                model.push_stream_event(
                    AgentEvent::UserMessage(app::UserMessageView {
                        id: "user-9".to_owned(),
                        queue_id: None,
                        content: "hello".to_owned(),
                        attachments: Vec::new(),
                        mentions: Vec::new(),
                        delivery: None,
                        automation: None,
                        rewritten_by: Vec::new(),
                        original: None,
                    }),
                    cx,
                );
            });
        });
        let rows = cx.update(|cx| model.read(cx).rows().to_vec());
        assert!(rows.iter().any(|row| matches!(
            row,
            TranscriptRow::UserMessage { entry_id, view, .. }
                if entry_id.as_ref() == "user-9" && view.id == "user-9"
        )));
    }

    #[gpui_kit::test]
    fn reference_opener_can_span_stream_flushes(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let model = cx.new(|cx| TranscriptModel::new(Arc::new(WorkloadCounters::new()), cx));
            model.update(cx, |model, cx| {
                model.append_active_text("见 @", cx);
                model.append_active_text("{linxiao}", cx);
                assert!(model.active_has_references);
                model.seal_active_text(cx);
                assert!(!model.active_has_references);
            });
        });
    }

    #[gpui_kit::test]
    fn streaming_partial_mention_stays_plain_until_closing_brace(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        crate::state::runtime::install(runtime.handle().clone());
        let harness = runtime
            .block_on(app::test_support::TestAppHarness::start())
            .expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        runtime
            .block_on(handle.create_semantic_project(app::NewSemanticProject::new(
                directory.path().to_path_buf(),
                "Transcript",
            )))
            .expect("project created");
        let path = app::WorkspacePath::parse("entities/linxiao.xml").expect("entity path");
        runtime
            .block_on(handle.write_project_file(&path, LINXIAO, None))
            .expect("entity written");
        runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        let snapshot = handle.semantic_snapshot().expect("snapshot");
        cx.update(|cx| {
            let model = cx.new(|cx| TranscriptModel::new(Arc::new(WorkloadCounters::new()), cx));
            model.update(cx, |model, cx| {
                model.set_semantic_snapshot(Some(snapshot), cx);
                let scope = project_model::SymbolScope::Global;
                model.append_active_text("见 @{linx", cx);
                let partial = model
                    .rows()
                    .last()
                    .and_then(|row| match row {
                        TranscriptRow::AssistantChunk { display, .. } => {
                            Some(display.to_string())
                        }
                        _ => None,
                    })
                    .unwrap_or_default();
                assert_eq!(partial, "见 @{linx");
                assert!(!crate::design::mention_picker::has_inline_reference(&partial));
                assert!(
                    model
                        .inline_references_for_scope(&scope)
                        .is_some_and(|references| !references.contains_key("@{linxiao}"))
                );
                model.append_active_text("iao}", cx);
                let complete = model
                    .rows()
                    .last()
                    .and_then(|row| match row {
                        TranscriptRow::AssistantChunk { display, .. } => {
                            Some(display.to_string())
                        }
                        _ => None,
                    })
                    .unwrap_or_default();
                assert_eq!(complete, "见 @{linxiao}");
                assert!(crate::design::mention_picker::has_inline_reference(&complete));
                assert!(
                    model
                        .inline_references_for_scope(&scope)
                        .is_some_and(|references| {
                            references
                                .get("@{linxiao}")
                                .is_some_and(|chip| chip.label() == "林霄")
                        })
                );
                model.seal_active_text(cx);
                assert!(
                    model
                        .inline_references_for_scope(&scope)
                        .is_some_and(|references| references.contains_key("@{linxiao}"))
                );
            });
        });
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn expanded_thinking_stays_live_across_preview_limit(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let model = cx.new(|cx| TranscriptModel::new(Arc::new(WorkloadCounters::new()), cx));
            model.update(cx, |model, cx| {
                model.pending_thinking.push_str("start");
                model.flush_frame(cx);
                let entry_id = model
                    .index
                    .thinking_index
                    .keys()
                    .next()
                    .cloned()
                    .unwrap_or_default();
                model.toggle_thinking(&entry_id, cx);
                model.pending_thinking.push_str(&"a".repeat(9000));
                model.flush_frame(cx);
                assert!(matches!(
                    model.rows.last(),
                    Some(TranscriptRow::ThinkingDetailChunk {
                        show_more: true,
                        ..
                    })
                ));
                model.show_more_thinking(&entry_id, cx);
                model.pending_thinking.push_str("end");
                model.flush_frame(cx);
                assert!(
                    matches!(model.rows.last(), Some(TranscriptRow::ThinkingDetailChunk {
                    content, show_more: false, ..
                }) if content.ends_with("end"))
                );
                model.finish_thinking(cx);
                assert!(model.rows.iter().any(|row| matches!(
                    row,
                    TranscriptRow::ThinkingCard {
                        expanded: true,
                        ..
                    }
                )));
                assert_eq!(model.rows.len(), model.scroller.read(cx).item_count());
                model.toggle_thinking(&entry_id, cx);
                assert_eq!(model.scroller.read(cx).item_count(), 1);
            });
        });
    }

    #[gpui_kit::test]
    fn timed_thinking_keeps_the_real_elapsed_time(cx: &mut TestAppContext) {
        let model = cx
            .update(|cx| cx.new(|cx| TranscriptModel::new(Arc::new(WorkloadCounters::new()), cx)));
        cx.update(|cx| {
            model.update(cx, |model, cx| {
                model.push_stream_event(
                    AgentEvent::Thinking {
                        block_id: "think-1".to_owned(),
                        delta: Some("first thought".to_owned()),
                        content: None,
                        done: false,
                        duration_ms: None,
                    },
                    cx,
                );
            });
        });
        cx.executor().advance_clock(Duration::from_secs(3));
        cx.run_until_parked();
        cx.update(|cx| {
            model.update(cx, |model, cx| {
                model.push_stream_event(
                    AgentEvent::Thinking {
                        block_id: "think-1".to_owned(),
                        delta: None,
                        content: Some("first thought".to_owned()),
                        done: true,
                        duration_ms: None,
                    },
                    cx,
                );
            });
        });
        let elapsed = cx.update(|cx| {
            model.read(cx).rows().iter().find_map(|row| match row {
                TranscriptRow::ThinkingCard { duration, .. } => Some(*duration),
                _ => None,
            })
        });
        assert_eq!(elapsed, Some(Some(Duration::from_secs(3))));
    }

    #[gpui_kit::test]
    fn active_thinking_keeps_millisecond_duration_and_uses_reported_finish(
        cx: &mut TestAppContext,
    ) {
        let model = cx
            .update(|cx| cx.new(|cx| TranscriptModel::new(Arc::new(WorkloadCounters::new()), cx)));
        cx.update(|cx| {
            model.update(cx, |model, cx| {
                model.push_stream_event(
                    AgentEvent::Thinking {
                        block_id: "think-1".to_owned(),
                        delta: Some("short thought".to_owned()),
                        content: None,
                        done: false,
                        duration_ms: None,
                    },
                    cx,
                );
                model.flush_frame(cx);
            });
        });
        cx.update(|cx| {
            let rows = model.read(cx).rows();
            let card = rows.iter().find_map(|row| match row {
                TranscriptRow::ThinkingCard {
                    duration,
                    streaming,
                    ..
                } => Some((*duration, *streaming)),
                _ => None,
            });
            let (duration, streaming) = card.expect("active thinking card");
            assert!(streaming);
            assert!(duration.is_some_and(|duration| duration < Duration::from_secs(1)));
        });
        cx.update(|cx| {
            model.update(cx, |model, cx| {
                model.push_stream_event(
                    AgentEvent::Thinking {
                        block_id: "think-1".to_owned(),
                        delta: None,
                        content: Some("short thought".to_owned()),
                        done: true,
                        duration_ms: Some(350),
                    },
                    cx,
                );
            });
        });
        cx.update(|cx| {
            let rows = model.read(cx).rows();
            let card = rows.iter().find_map(|row| match row {
                TranscriptRow::ThinkingCard {
                    duration,
                    streaming,
                    ..
                } => Some((*duration, *streaming)),
                _ => None,
            });
            assert_eq!(card, Some((Some(Duration::from_millis(350)), false)));
        });
    }

    #[gpui_kit::test]
    fn reported_thinking_duration_updates_a_card_closed_by_text(cx: &mut TestAppContext) {
        let model = cx
            .update(|cx| cx.new(|cx| TranscriptModel::new(Arc::new(WorkloadCounters::new()), cx)));
        cx.update(|cx| {
            model.update(cx, |model, cx| {
                model.push_stream_event(
                    AgentEvent::Thinking {
                        block_id: "0:think".to_owned(),
                        delta: Some("short thought".to_owned()),
                        content: None,
                        done: false,
                        duration_ms: None,
                    },
                    cx,
                );
                model.push_stream_event(
                    AgentEvent::Text {
                        block_id: "0:text".to_owned(),
                        delta: Some("answer".to_owned()),
                        content: None,
                        done: false,
                    },
                    cx,
                );
                model.flush_frame(cx);
                model.push_stream_event(
                    AgentEvent::Thinking {
                        block_id: "0:think".to_owned(),
                        delta: None,
                        content: Some("short thought".to_owned()),
                        done: true,
                        duration_ms: Some(350),
                    },
                    cx,
                );
            });
        });
        cx.update(|cx| {
            let cards = model
                .read(cx)
                .rows()
                .iter()
                .filter_map(|row| match row {
                    TranscriptRow::ThinkingCard {
                        duration,
                        streaming,
                        ..
                    } => Some((*duration, *streaming)),
                    _ => None,
                })
                .collect::<Vec<_>>();
            assert_eq!(cards, vec![(Some(Duration::from_millis(350)), false)]);
        });
    }

    #[gpui_kit::test]
    fn reported_durations_attach_to_their_own_thinking_blocks(cx: &mut TestAppContext) {
        let model = cx
            .update(|cx| cx.new(|cx| TranscriptModel::new(Arc::new(WorkloadCounters::new()), cx)));
        cx.update(|cx| {
            model.update(cx, |model, cx| {
                model.push_stream_event(
                    AgentEvent::Thinking {
                        block_id: "0:first".to_owned(),
                        delta: Some("first thought".to_owned()),
                        content: None,
                        done: false,
                        duration_ms: None,
                    },
                    cx,
                );
                model.push_stream_event(
                    AgentEvent::Text {
                        block_id: "0:text".to_owned(),
                        delta: Some("answer".to_owned()),
                        content: None,
                        done: false,
                    },
                    cx,
                );
                model.push_stream_event(
                    AgentEvent::Thinking {
                        block_id: "0:second".to_owned(),
                        delta: Some("second thought".to_owned()),
                        content: None,
                        done: false,
                        duration_ms: None,
                    },
                    cx,
                );
                model.flush_frame(cx);
                model.push_stream_event(
                    AgentEvent::Thinking {
                        block_id: "0:first".to_owned(),
                        delta: None,
                        content: Some("first thought".to_owned()),
                        done: true,
                        duration_ms: Some(1_200),
                    },
                    cx,
                );
                model.push_stream_event(
                    AgentEvent::Thinking {
                        block_id: "0:second".to_owned(),
                        delta: None,
                        content: Some("second thought".to_owned()),
                        done: true,
                        duration_ms: Some(3_500),
                    },
                    cx,
                );
            });
        });
        cx.update(|cx| {
            let cards = model
                .read(cx)
                .rows()
                .iter()
                .filter_map(|row| match row {
                    TranscriptRow::ThinkingCard {
                        duration,
                        streaming,
                        ..
                    } => Some((*duration, *streaming)),
                    _ => None,
                })
                .collect::<Vec<_>>();
            assert_eq!(
                cards,
                vec![
                    (Some(Duration::from_millis(1_200)), false),
                    (Some(Duration::from_millis(3_500)), false),
                ]
            );
        });
    }

    #[test]
    fn hydration_preserves_recorded_thinking_durations_and_legacy_none() {
        let message = SessionMessage {
            id: "assistant-1".to_owned(),
            entry_id: "assistant-1".to_owned(),
            role: SessionMessageRole::Assistant,
            content: String::new(),
            parts: vec![
                app::MessagePart::Thinking {
                    id: "thinking-0".to_owned(),
                    content: "fast".to_owned(),
                    collapsed: true,
                    duration_ms: Some(350),
                },
                app::MessagePart::Thinking {
                    id: "thinking-1".to_owned(),
                    content: "minutes".to_owned(),
                    collapsed: true,
                    duration_ms: Some(125_000),
                },
                app::MessagePart::Thinking {
                    id: "thinking-2".to_owned(),
                    content: "legacy".to_owned(),
                    collapsed: true,
                    duration_ms: None,
                },
            ],
            reply_to: None,
            error: None,
            streaming: false,
            attachments: Vec::new(),
            mentions: Vec::new(),
            automation: None,
            queue_id: None,
            delivery: None,
            report: None,
            peer_message: None,
            plugin_context: None,
            rewritten_by: Vec::new(),
            original: None,
        };
        let durations = prepare_rows(vec![message])
            .into_iter()
            .map(|row| match build_prepared_row(row, &[]) {
                TranscriptRow::ThinkingCard { duration, .. } => duration,
                _ => panic!("thinking row should hydrate as a thinking card"),
            })
            .collect::<Vec<Option<Duration>>>();
        assert_eq!(
            durations,
            vec![
                Some(Duration::from_millis(350)),
                Some(Duration::from_secs(125)),
                None,
            ]
        );
    }

    #[gpui_kit::test]
    fn show_more_reveals_the_full_tool_body(cx: &mut TestAppContext) {
        let content = "line\n".repeat(400);
        let result = format!("exit_code: 0\nsandboxed: true\nstdout:\n{content}");
        let model = cx
            .update(|cx| cx.new(|cx| TranscriptModel::new(Arc::new(WorkloadCounters::new()), cx)));
        cx.update(|cx| {
            model.update(cx, |model, cx| {
                model.push_stream_event(
                    AgentEvent::Tool {
                        block_id: "call-1".to_owned(),
                        call: tool_call(
                            "call-1",
                            "exec_command",
                            app::ToolStatus::Success,
                            Some(&result),
                        ),
                    },
                    cx,
                );
                model.toggle_tool("call-1", cx);
            });
        });
        assert!(cx.update(|cx| {
            model
                .read(cx)
                .rows()
                .iter()
                .any(|row| matches!(row, TranscriptRow::ToolCall { row, .. } if row.presentation.truncated()))
        }));
        cx.update(|cx| model.update(cx, |model, cx| model.show_more_tool("call-1", cx)));
        assert!(cx.update(|cx| {
            let rows = model.read(cx).rows();
            let marked_full = rows
                .iter()
                .any(|row| matches!(row, TranscriptRow::ToolCall { row, .. } if row.full));
            let detail_chunks = rows
                .iter()
                .filter(|row| matches!(row, TranscriptRow::ToolDetailChunk { .. }))
                .count();
            marked_full && detail_chunks >= 1
        }));
    }

    #[gpui_kit::test]
    fn show_less_folds_thinking_and_tool_previews_back(cx: &mut TestAppContext) {
        let model = cx
            .update(|cx| cx.new(|cx| TranscriptModel::new(Arc::new(WorkloadCounters::new()), cx)));
        cx.update(|cx| {
            model.update(cx, |model, cx| {
                model
                    .pending_thinking
                    .push_str(&"thinking line\n".repeat(1200));
                model.flush_frame(cx);
                let entry_id = model
                    .index
                    .thinking_index
                    .keys()
                    .next()
                    .cloned()
                    .unwrap_or_default();
                model.toggle_thinking(&entry_id, cx);
                assert!(matches!(
                    model.rows.last(),
                    Some(TranscriptRow::ThinkingDetailChunk {
                        show_more: true,
                        show_less: false,
                        ..
                    })
                ));
                model.show_more_thinking(&entry_id, cx);
                assert!(matches!(
                    model.rows.last(),
                    Some(TranscriptRow::ThinkingDetailChunk {
                        show_more: false,
                        show_less: true,
                        ..
                    })
                ));
                model.show_less_thinking(&entry_id, cx);
                assert!(matches!(
                    model.rows.last(),
                    Some(TranscriptRow::ThinkingDetailChunk {
                        show_more: true,
                        show_less: false,
                        ..
                    })
                ));
                model.finish_thinking(cx);
            });
        });
        let content = "line\n".repeat(400);
        let result = format!("exit_code: 0\nsandboxed: true\nstdout:\n{content}");
        cx.update(|cx| {
            model.update(cx, |model, cx| {
                model.push_stream_event(
                    AgentEvent::Tool {
                        block_id: "call-less".to_owned(),
                        call: tool_call(
                            "call-less",
                            "exec_command",
                            app::ToolStatus::Success,
                            Some(&result),
                        ),
                    },
                    cx,
                );
                model.toggle_tool("call-less", cx);
                assert!(matches!(
                    model.rows.last(),
                    Some(TranscriptRow::ToolDetailChunk {
                        show_more: true,
                        show_less: false,
                        ..
                    })
                ));
                model.show_more_tool("call-less", cx);
                assert!(matches!(
                    model.rows.last(),
                    Some(TranscriptRow::ToolDetailChunk {
                        show_more: false,
                        show_less: true,
                        ..
                    })
                ));
                assert!(model.rows.iter().any(|row| matches!(
                    row,
                    TranscriptRow::ToolCall { row, .. } if row.full
                )));
                model.show_less_tool("call-less", cx);
                assert!(matches!(
                    model.rows.last(),
                    Some(TranscriptRow::ToolDetailChunk {
                        show_more: true,
                        show_less: false,
                        ..
                    })
                ));
                assert!(model.rows.iter().any(|row| matches!(
                    row,
                    TranscriptRow::ToolCall { row, .. } if !row.full
                )));
            });
        });
    }

    #[gpui_kit::test]
    fn million_char_session_caps_resident_text_views_and_virtualizes_details(
        cx: &mut TestAppContext,
    ) {
        let counters = Arc::new(WorkloadCounters::new());
        let model = cx.update(|cx| cx.new(|cx| TranscriptModel::new(counters, cx)));
        let mut messages = Vec::new();
        let paragraph =
            "这是一段用于百万字性能测试的中文与代码混合段落，包含场景描述与台词约束。\n\n";
        let turn_body = paragraph.repeat(24);
        for index in 0..250 {
            messages.push(SessionMessage {
                id: format!("assistant-{index}"),
                entry_id: format!("assistant-{index}"),
                role: SessionMessageRole::Assistant,
                content: turn_body.clone(),
                parts: vec![
                    app::MessagePart::Thinking {
                        id: format!("thinking-{index}"),
                        collapsed: true,
                        content: "推理步骤分析与镜头校验记录\n".repeat(300),
                        duration_ms: None,
                    },
                    app::MessagePart::Text {
                        id: format!("text-{index}"),
                        collapsed: false,
                        content: turn_body.clone(),
                    },
                ],
                reply_to: None,
                error: None,
                streaming: false,
                attachments: Vec::new(),
                mentions: Vec::new(),
                automation: None,
                queue_id: None,
                delivery: None,
                report: None,
                peer_message: None,
                plugin_context: None,
                rewritten_by: Vec::new(),
                original: None,
            });
        }
        let prepared = prepare_rows(messages);
        let prepared_count = prepared.len();
        assert!(prepared_count > 400);
        cx.update(|cx| {
            model.update(cx, |model, cx| {
                let generation = model.load_generation;
                model.install_prepared(prepared, Vec::new(), Vec::new(), generation, cx);
            });
        });
        cx.update(|cx| {
            let state = model.read(cx);
            assert_eq!(state.rows().len(), prepared_count);
            assert!(
                state.resident_text_view_count() == 0,
                "unexpected resident text views: {}",
                state.resident_text_view_count()
            );
            assert!(state.estimated_total_height() > 10_000.0);
        });
        let thinking_id = cx.update(|cx| {
            model
                .read(cx)
                .rows()
                .iter()
                .rev()
                .find_map(|row| match row {
                    TranscriptRow::ThinkingCard { entry_id, .. } => Some(entry_id.clone()),
                    _ => None,
                })
        });
        let thinking_id = thinking_id.expect("thinking card present");
        cx.update(|cx| {
            model.update(cx, |model, cx| {
                model.toggle_thinking(thinking_id.as_ref(), cx);
                model.show_more_thinking(thinking_id.as_ref(), cx);
            });
        });
        cx.update(|cx| {
            let state = model.read(cx);
            let detail_chunks = state
                .rows()
                .iter()
                .filter(|row| matches!(row, TranscriptRow::ThinkingDetailChunk { .. }))
                .count();
            assert!(detail_chunks > 2);
            let last = state.rows.len() - 1;
            assert!(state.is_assistant_turn_tail(last));
            assert!(state.is_last_assistant_chunk(last));
            assert_eq!(state.scroller.read(cx).item_count(), state.rows.len());
            assert_eq!(state.resident_text_view_count(), 0);
        });
        cx.update(|cx| {
            model.update(cx, |model, cx| {
                model.toggle_thinking(thinking_id.as_ref(), cx);
            });
        });
        cx.update(|cx| {
            let detail_chunks = model
                .read(cx)
                .rows()
                .iter()
                .filter(|row| matches!(row, TranscriptRow::ThinkingDetailChunk { .. }))
                .count();
            assert_eq!(detail_chunks, 0);
        });
    }

    #[gpui_kit::test]
    fn retry_event_rolls_back_partial_live_thinking_and_text_rows(cx: &mut TestAppContext) {
        let model = cx
            .update(|cx| cx.new(|cx| TranscriptModel::new(Arc::new(WorkloadCounters::new()), cx)));
        cx.update(|cx| {
            model.update(cx, |model, cx| {
                model.push_stream_event(
                    AgentEvent::Thinking {
                        block_id: "0:thinking-0".to_owned(),
                        delta: Some("aborted draft thought".to_owned()),
                        content: None,
                        done: false,
                        duration_ms: None,
                    },
                    cx,
                );
                model.push_stream_event(
                    AgentEvent::Text {
                        block_id: "0:text-0".to_owned(),
                        delta: Some("stale partial reply".to_owned()),
                        content: None,
                        done: false,
                    },
                    cx,
                );
                model.flush_frame(cx);
                assert!(model.rows().iter().any(|row| matches!(
                    row,
                    TranscriptRow::ThinkingCard { .. } | TranscriptRow::AssistantChunk { .. }
                )));

                model.push_stream_event(
                    AgentEvent::Retry {
                        block_prefix: "0:".to_owned(),
                        reply_to: None,
                    },
                    cx,
                );
                assert!(!model.rows().iter().any(|row| matches!(
                    row,
                    TranscriptRow::ThinkingCard { .. } | TranscriptRow::AssistantChunk { .. }
                )));

                model.push_stream_event(
                    AgentEvent::Text {
                        block_id: "0:text-0".to_owned(),
                        delta: Some("clean retried reply".to_owned()),
                        content: Some("clean retried reply".to_owned()),
                        done: true,
                    },
                    cx,
                );
                let text = model
                    .rows()
                    .iter()
                    .find_map(|row| match row {
                        TranscriptRow::AssistantChunk { source, .. } => Some(source.to_string()),
                        _ => None,
                    })
                    .expect("retried reply chunk");
                assert_eq!(text, "clean retried reply");
            });
        });
    }

    #[test]
    fn reloaded_messages_keep_rewrite_details_and_plugin_context() {
        let message = SessionMessage {
            id: "user-1".to_owned(),
            entry_id: "user-1".to_owned(),
            role: SessionMessageRole::User,
            content: "rewritten request".to_owned(),
            parts: Vec::new(),
            reply_to: None,
            error: None,
            streaming: false,
            attachments: Vec::new(),
            mentions: Vec::new(),
            automation: None,
            queue_id: None,
            delivery: None,
            report: None,
            peer_message: None,
            plugin_context: None,
            rewritten_by: vec![app::RewriteInfo {
                plugin_name: "Prompt Kit".to_owned(),
            }],
            original: Some("original request".to_owned()),
        };
        let prepared = prepare_rows(vec![message]);
        let user = prepared
            .iter()
            .find_map(|row| match &row.content {
                PreparedContent::User { view, .. } => Some(view),
                _ => None,
            })
            .expect("user view");
        assert_eq!(user.rewritten_by.len(), 1);
        assert_eq!(user.rewritten_by[0].plugin_name, "Prompt Kit");
        assert_eq!(user.original.as_deref(), Some("original request"));

        let plugin_context = SessionMessage {
            id: "ctx-1".to_owned(),
            entry_id: "ctx-1".to_owned(),
            role: SessionMessageRole::PluginContext,
            content: "Keep the rain motif.".to_owned(),
            parts: Vec::new(),
            reply_to: None,
            error: None,
            streaming: false,
            attachments: Vec::new(),
            mentions: Vec::new(),
            automation: None,
            queue_id: None,
            delivery: None,
            report: None,
            peer_message: None,
            plugin_context: Some(app::PluginContextView {
                id: "ctx-1".to_owned(),
                plugin_id: "example.assistant".to_owned(),
                plugin_name: "Prompt Kit".to_owned(),
                plugin_version: "1.4.0".to_owned(),
                text: "Keep the rain motif.".to_owned(),
                consumed_by: Some("user-2".to_owned()),
            }),
            rewritten_by: Vec::new(),
            original: None,
        };
        let prepared = prepare_rows(vec![plugin_context]);
        let row = build_prepared_row(prepared.into_iter().next().expect("row"), &[]);
        match row {
            TranscriptRow::PluginContext { view, .. } => {
                assert_eq!(view.plugin_name, "Prompt Kit");
                assert!(view.consumed());
            }
            _ => panic!("expected a plugin context row"),
        }
    }

    fn snapshot_user(entry_id: &str, content: &str) -> SessionMessage {
        SessionMessage {
            id: entry_id.to_owned(),
            entry_id: entry_id.to_owned(),
            role: SessionMessageRole::User,
            content: content.to_owned(),
            parts: Vec::new(),
            reply_to: None,
            error: None,
            streaming: false,
            attachments: Vec::new(),
            mentions: Vec::new(),
            automation: None,
            queue_id: None,
            delivery: None,
            report: None,
            peer_message: None,
            plugin_context: None,
            rewritten_by: Vec::new(),
            original: None,
        }
    }

    fn snapshot_assistant(entry_id: &str, content: &str, streaming: bool) -> SessionMessage {
        SessionMessage {
            id: entry_id.to_owned(),
            entry_id: entry_id.to_owned(),
            role: SessionMessageRole::Assistant,
            content: content.to_owned(),
            parts: Vec::new(),
            reply_to: None,
            error: None,
            streaming,
            attachments: Vec::new(),
            mentions: Vec::new(),
            automation: None,
            queue_id: None,
            delivery: None,
            report: None,
            peer_message: None,
            plugin_context: None,
            rewritten_by: Vec::new(),
            original: None,
        }
    }

    #[gpui_kit::test]
    fn late_plugin_context_inserts_before_streaming_rows(cx: &mut TestAppContext) {
        let model = cx.update(|cx| {
            cx.new(|cx| TranscriptModel::new(Arc::new(WorkloadCounters::new()), cx))
        });
        cx.update(|cx| {
            model.update(cx, |model, cx| {
                let first_user = app::UserMessageView {
                    id: "user-1".to_owned(),
                    queue_id: None,
                    content: "first".to_owned(),
                    attachments: Vec::new(),
                    mentions: Vec::new(),
                    delivery: None,
                    automation: None,
                    rewritten_by: Vec::new(),
                    original: None,
                };
                model.install_prepared(
                    vec![
                        PreparedRow {
                            entry_id: SharedString::from("user-1"),
                            chunk_ix: 0,
                            content: PreparedContent::User {
                                view: first_user,
                                from_automation: false,
                            },
                        },
                        PreparedRow {
                            entry_id: SharedString::from("assistant-1"),
                            chunk_ix: 0,
                            content: PreparedContent::Text("first reply".to_owned()),
                        },
                    ],
                    Vec::new(),
                    Vec::new(),
                    0,
                    cx,
                );
                model.push_stream_event(
                    AgentEvent::UserMessage(app::UserMessageView {
                        id: "user-2".to_owned(),
                        queue_id: None,
                        content: "second".to_owned(),
                        attachments: Vec::new(),
                        mentions: Vec::new(),
                        delivery: None,
                        automation: None,
                        rewritten_by: Vec::new(),
                        original: None,
                    }),
                    cx,
                );
                model.push_stream_event(
                    AgentEvent::Text {
                        block_id: "t2".to_owned(),
                        delta: Some("streaming ".to_owned()),
                        content: None,
                        done: false,
                    },
                    cx,
                );
                model.flush_frame(cx);
                let snapshot = app::test_support::session_snapshot(vec![
                    snapshot_user("user-1", "first"),
                    snapshot_assistant("assistant-1", "first reply", false),
                    snapshot_user("user-2", "second"),
                    SessionMessage {
                        id: "ctx-late".to_owned(),
                        entry_id: "ctx-late".to_owned(),
                        role: SessionMessageRole::PluginContext,
                        content: "late context".to_owned(),
                        parts: Vec::new(),
                        reply_to: None,
                        error: None,
                        streaming: false,
                        attachments: Vec::new(),
                        mentions: Vec::new(),
                        automation: None,
                        queue_id: None,
                        delivery: None,
                        report: None,
                        peer_message: None,
                        plugin_context: Some(app::PluginContextView {
                            id: "ctx-late".to_owned(),
                            plugin_id: "example.assistant".to_owned(),
                            plugin_name: "Prompt Kit".to_owned(),
                            plugin_version: "1.4.0".to_owned(),
                            text: "late context".to_owned(),
                            consumed_by: None,
                        }),
                        rewritten_by: Vec::new(),
                        original: None,
                    },
                    snapshot_assistant("streaming-run", "streaming ", true),
                ]);
                model.sync_plugin_contexts(&snapshot, cx);
                assert_eq!(model.rows.len(), 5);
                assert!(matches!(
                    &model.rows[0],
                    TranscriptRow::UserMessage { entry_id, .. } if entry_id.as_ref() == "user-1"
                ));
                assert!(matches!(
                    &model.rows[1],
                    TranscriptRow::AssistantChunk { entry_id, .. }
                        if entry_id.as_ref() == "assistant-1"
                ));
                assert!(matches!(
                    &model.rows[2],
                    TranscriptRow::UserMessage { entry_id, .. } if entry_id.as_ref() == "user-2"
                ));
                match &model.rows[3] {
                    TranscriptRow::PluginContext { entry_id, view } => {
                        assert_eq!(entry_id.as_ref(), "ctx-late");
                        assert_eq!(view.text, "late context");
                    }
                    _ => panic!("late plugin context inserted at the wrong position"),
                }
                match &model.rows[4] {
                    TranscriptRow::AssistantChunk {
                        entry_id,
                        sealed,
                        ..
                    } => {
                        assert_eq!(entry_id.as_ref(), LIVE_ENTRY_ID);
                        assert!(!sealed);
                    }
                    _ => panic!("streaming row moved"),
                }
                assert_eq!(model.active_text_row, Some(4));
                assert_eq!(model.active_text, "streaming ");
                model.push_stream_event(
                    AgentEvent::Text {
                        block_id: "t2".to_owned(),
                        delta: Some("continued".to_owned()),
                        content: None,
                        done: false,
                    },
                    cx,
                );
                model.flush_frame(cx);
                assert_eq!(model.active_text_row, Some(4));
                assert_eq!(model.active_text, "streaming continued");
                match &model.rows[4] {
                    TranscriptRow::AssistantChunk {
                        entry_id,
                        sealed,
                        ..
                    } => {
                        assert_eq!(entry_id.as_ref(), LIVE_ENTRY_ID);
                        assert!(!sealed);
                    }
                    _ => panic!("streaming row replaced"),
                }
            });
        });
        cx.update(|cx| {
            let model = model.read(cx);
            assert_eq!(model.scroller.read(cx).item_count(), model.rows.len());
        });
    }

    #[gpui_kit::test]
    fn completed_assistant_tool_rows_anchor_late_plugin_context(cx: &mut TestAppContext) {
        let model = cx.update(|cx| {
            cx.new(|cx| TranscriptModel::new(Arc::new(WorkloadCounters::new()), cx))
        });
        cx.update(|cx| {
            model.update(cx, |model, cx| {
                model.push_stream_event(
                    AgentEvent::UserMessage(app::UserMessageView {
                        id: "user-1".to_owned(),
                        queue_id: None,
                        content: "check".to_owned(),
                        attachments: Vec::new(),
                        mentions: Vec::new(),
                        delivery: None,
                        automation: None,
                        rewritten_by: Vec::new(),
                        original: None,
                    }),
                    cx,
                );
                model.push_stream_event(
                    AgentEvent::Text {
                        block_id: "t1".to_owned(),
                        delta: Some("checking".to_owned()),
                        content: None,
                        done: false,
                    },
                    cx,
                );
                let call = app::ToolCallView {
                    id: "call-1".to_owned(),
                    name: "read".to_owned(),
                    arguments: serde_json::json!({"path": "entities/linxiao.xml"}),
                    status: app::ToolStatus::Success,
                    result: Some("ok".to_owned()),
                    question: None,
                };
                model.push_stream_event(
                    AgentEvent::Tool {
                        block_id: "call-1".to_owned(),
                        call: call.clone(),
                    },
                    cx,
                );
                let mut assistant = snapshot_assistant("assistant-1", "checking", false);
                assistant.reply_to = Some("user-1".to_owned());
                assistant.parts = vec![
                    app::MessagePart::Text {
                        id: "assistant-1:0".to_owned(),
                        content: "checking".to_owned(),
                        collapsed: false,
                    },
                    app::MessagePart::Tool {
                        id: "assistant-1:1".to_owned(),
                        call,
                    },
                ];
                let snapshot = app::test_support::session_snapshot(vec![
                    snapshot_user("user-1", "check"),
                    assistant,
                    SessionMessage {
                        id: "ctx-late".to_owned(),
                        entry_id: "ctx-late".to_owned(),
                        role: SessionMessageRole::PluginContext,
                        content: "late context".to_owned(),
                        parts: Vec::new(),
                        reply_to: None,
                        error: None,
                        streaming: false,
                        attachments: Vec::new(),
                        mentions: Vec::new(),
                        automation: None,
                        queue_id: None,
                        delivery: None,
                        report: None,
                        peer_message: None,
                        plugin_context: Some(app::PluginContextView {
                            id: "ctx-late".to_owned(),
                            plugin_id: "example.assistant".to_owned(),
                            plugin_name: "Prompt Kit".to_owned(),
                            plugin_version: "1.4.0".to_owned(),
                            text: "late context".to_owned(),
                            consumed_by: None,
                        }),
                        rewritten_by: Vec::new(),
                        original: None,
                    },
                ]);
                model.rebind_fork_entry_ids(&snapshot, cx);
                model.sync_plugin_contexts(&snapshot, cx);
                assert_eq!(model.rows.len(), 4);
                assert!(matches!(
                    &model.rows[0],
                    TranscriptRow::UserMessage { entry_id, .. } if entry_id.as_ref() == "user-1"
                ));
                assert!(matches!(
                    &model.rows[1],
                    TranscriptRow::AssistantChunk { entry_id, .. }
                        if entry_id.as_ref() == "assistant-1"
                ));
                assert!(matches!(
                    &model.rows[2],
                    TranscriptRow::ToolCall { row, .. } if row.call.id == "call-1"
                ));
                assert!(matches!(
                    &model.rows[3],
                    TranscriptRow::PluginContext { entry_id, .. }
                        if entry_id.as_ref() == "ctx-late"
                ));
                model.sync_plugin_contexts(&snapshot, cx);
                assert_eq!(model.rows.len(), 4);
            });
        });
        cx.update(|cx| {
            let model = model.read(cx);
            assert_eq!(model.scroller.read(cx).item_count(), model.rows.len());
        });
    }
}
