use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};

use app::{
    AgentEvent, MessagePart, SessionMessage, SessionMessageRole, SessionSnapshot, UserMessageView,
};
use gpui_kit::base::motion::Presence;
use gpui_kit::base::text::TextViewState;
use gpui_kit::component::message_scroller::MessageScrollerState;
use gpui_kit::*;
use project_model::{SemanticSnapshot, scan_references};
use theme::AppTheme;

use crate::agent::tool_details::{self, ToolPresentation};
use crate::design::mention_picker::reference_display_name;
use crate::design::reference_addresses;
use crate::motion::{self, MotionChannel, MotionDuration, MotionEasing};
use crate::perf::WorkloadCounters;

pub const MARKDOWN_CHUNK_BYTES: usize = 8_192;

const STREAM_FLUSH_INTERVAL: Duration = Duration::from_millis(16);
const THINKING_TICK: Duration = Duration::from_secs(1);
const INITIAL_SCREEN_ROWS: usize = 24;
pub(crate) const LIVE_ENTRY_ID: &str = "live";

#[derive(Clone)]
pub enum TranscriptRow {
    Welcome,
    UserMessage {
        entry_id: SharedString,
        view: UserMessageView,
        steered: bool,
        from_automation: bool,
    },
    AssistantChunk {
        entry_id: SharedString,
        chunk_ix: usize,
        text_view: Entity<TextViewState>,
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
        elapsed_seconds: u32,
        streaming: bool,
        expanded: bool,
        preview: Arc<str>,
        full_text: Arc<str>,
        truncated: bool,
        full: bool,
        detail: Option<Entity<TextViewState>>,
    },
    ToolCall {
        entry_id: SharedString,
        row: ToolRow,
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
    Approval {
        id: app::ApprovalId,
        expired: bool,
    },
    Question {
        id: app::QuestionId,
    },
    PlanChecklist {
        checklist: app::Checklist,
    },
    SubAgent {
        view: app::SubAgentView,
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
    detail: Option<Entity<TextViewState>>,
    full: bool,
}

impl ToolRow {
    pub fn call(&self) -> &app::ToolCallView {
        &self.call
    }

    pub(crate) fn presentation(&self) -> &ToolPresentation {
        &self.presentation
    }

    pub fn detail(&self) -> Option<&Entity<TextViewState>> {
        self.detail.as_ref()
    }

    pub fn full(&self) -> bool {
        self.full
    }
}

impl TranscriptRow {
    pub(super) fn entrance(&self, window: &mut Window, cx: &mut App) -> (f32, Pixels) {
        let Self::AssistantChunk {
            entry_id,
            chunk_ix,
            entered_at: Some(start),
            ..
        } = self
        else {
            return (1., Pixels::ZERO);
        };
        let motion = cx.global::<AppTheme>().style.motion;
        if !window.is_window_active()
            || cx
                .background_executor()
                .now()
                .saturating_duration_since(*start)
                >= motion.fast
        {
            return (1., Pixels::ZERO);
        }
        let progress = Presence::new((entry_id.clone(), format!("entrance-{chunk_ix}")), true)
            .transition(motion::transition_policy(
                MotionDuration::Fast,
                MotionEasing::Enter,
                MotionChannel::Opacity,
                cx,
            ))
            .sample(window, cx)
            .progress
            .clamp(0., 1.);
        (progress, motion.distance_short * (1. - progress))
    }

    fn clear_entrance(&mut self) {
        if let Self::AssistantChunk { entered_at, .. } = self {
            *entered_at = None;
        }
    }
}

enum PreparedContent {
    User {
        view: UserMessageView,
        from_automation: bool,
    },
    Text(String),
    Thinking(String),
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
    let mut chunks = Vec::new();
    let mut current = String::new();
    let mut fence: Option<&str> = None;
    for line in source.split_inclusive('\n') {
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
        let would_exceed = current.len() + line.len() > max_bytes;
        if would_exceed && fence.is_none() && !current.is_empty() {
            chunks.push(current);
            current = String::new();
            if !link_definitions.is_empty() {
                current.push_str(&link_definitions);
                current.push('\n');
            }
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

fn fence_marker(line: &str) -> Option<char> {
    let marker = line.chars().next()?;
    if !matches!(marker, '`' | '~') {
        return None;
    }
    let run = line.chars().take_while(|ch| *ch == marker).count();
    (run >= 3).then_some(marker)
}

fn inline_code_ranges(line: &str, base: usize, ranges: &mut Vec<Range<usize>>) {
    let bytes = line.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] != b'`' {
            index += 1;
            continue;
        }
        let open = index;
        let mut run = 0;
        while index + run < bytes.len() && bytes[index + run] == b'`' {
            run += 1;
        }
        let mut search = index + run;
        let mut close = None;
        while search < bytes.len() {
            if bytes[search] == b'`' {
                let mut close_run = 0;
                while search + close_run < bytes.len() && bytes[search + close_run] == b'`' {
                    close_run += 1;
                }
                if close_run == run {
                    close = Some(search + close_run);
                    break;
                }
                search += close_run;
            } else {
                search += 1;
            }
        }
        match close {
            Some(end) => {
                ranges.push(base + open..base + end);
                index = end;
            }
            None => index += run,
        }
    }
}

fn code_ranges(source: &str) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    let mut fence: Option<char> = None;
    let mut offset = 0;
    for line in source.split_inclusive('\n') {
        let start = offset;
        let end = offset + line.len();
        offset = end;
        let trimmed = line.trim_start_matches(' ');
        let indent = line.len() - trimmed.len();
        if fence.is_some() {
            if let Some(active) = fence
                && fence_marker(trimmed) == Some(active)
            {
                fence = None;
            }
            ranges.push(start..end);
            continue;
        }
        if indent >= 4 || line.starts_with('\t') {
            ranges.push(start..end);
            continue;
        }
        if let Some(marker) = fence_marker(trimmed) {
            fence = Some(marker);
            ranges.push(start..end);
            continue;
        }
        inline_code_ranges(line, start, &mut ranges);
    }
    ranges
}

fn inside_code(ranges: &[Range<usize>], span: &Range<usize>) -> bool {
    ranges
        .iter()
        .any(|range| range.start <= span.start && span.end <= range.end)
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
    let Some(snapshot) = snapshot else {
        return source.to_owned();
    };
    let code = code_ranges(source);
    let range = 0..source.len();
    let mut references = scan_references(source, std::slice::from_ref(&range))
        .filter(|reference| reference.is_braced() && !inside_code(&code, &reference.span()))
        .collect::<Vec<_>>();
    if references.is_empty() {
        return source.to_owned();
    }
    references.sort_by_key(|reference| reference.span().start);
    let mut output = String::with_capacity(source.len());
    let mut cursor = 0;
    for reference in references {
        let span = reference.span();
        if span.start < cursor {
            continue;
        }
        let Some(name) = reference_display_name(snapshot, reference.text()) else {
            continue;
        };
        output.push_str(&source[cursor..span.start]);
        if markdown {
            output.push_str(&escape_markdown(&name));
        } else {
            output.push_str(&name);
        }
        cursor = span.end;
    }
    output.push_str(&source[cursor..]);
    output
}

pub(crate) fn readable_references_markdown(
    source: &str,
    snapshot: Option<&SemanticSnapshot>,
) -> String {
    readable_references(source, snapshot, true)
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
                        },
                        from_automation: message.automation.is_some(),
                    },
                });
            }
            SessionMessageRole::Assistant => {
                let message_id = message.id.clone();
                let references = reference_addresses(&message.content);
                let mut chunk_ix = 0;
                for part in message.parts {
                    match part {
                        MessagePart::Text { content, .. } => {
                            for chunk in split_markdown_chunks(&content, MARKDOWN_CHUNK_BYTES) {
                                prepared.push(PreparedRow {
                                    entry_id: entry_id.clone(),
                                    chunk_ix,
                                    content: PreparedContent::Text(chunk),
                                });
                                chunk_ix += 1;
                            }
                        }
                        MessagePart::Thinking { content, .. } => {
                            prepared.push(PreparedRow {
                                entry_id: SharedString::from(format!(
                                    "{entry_id}#thinking-{chunk_ix}"
                                )),
                                chunk_ix,
                                content: PreparedContent::Thinking(content),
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

fn build_prepared_row(
    row: PreparedRow,
    snapshot: Option<&SemanticSnapshot>,
    skills: &[app::SkillEntry],
    cx: &mut Context<TranscriptModel>,
) -> TranscriptRow {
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
        PreparedContent::Text(text) => {
            let display = readable_references_markdown(&text, snapshot);
            let text_view = cx.new(|cx| TextViewState::markdown(&display, cx));
            TranscriptRow::AssistantChunk {
                entry_id: row.entry_id,
                chunk_ix: row.chunk_ix,
                text_view,
                source: SharedString::from(text),
                sealed: true,
                entered_at: None,
            }
        }
        PreparedContent::Thinking(content) => {
            let (preview, truncated) = tool_details::markdown_preview(&content);
            TranscriptRow::ThinkingCard {
                entry_id: row.entry_id,
                elapsed_seconds: 0,
                streaming: false,
                expanded: false,
                preview: Arc::from(preview),
                full_text: Arc::from(content),
                truncated,
                full: false,
                detail: None,
            }
        }
        PreparedContent::Tool(call) => {
            let presentation = tool_details::format_tool(&call, skills);
            TranscriptRow::ToolCall {
                entry_id: row.entry_id,
                row: ToolRow {
                    call: Arc::new(call),
                    presentation: Arc::new(presentation),
                    detail: None,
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

pub struct TranscriptModel {
    counters: Arc<WorkloadCounters>,
    rows: Vec<TranscriptRow>,
    expanded_tools: HashSet<SharedString>,
    scroller: Entity<MessageScrollerState>,
    session_name: Option<SharedString>,
    unread: usize,
    load_generation: u64,
    stream_chunk_ix: usize,
    active_text_row: Option<usize>,
    text_entered: bool,
    active_text: String,
    active_display: String,
    text_stream: TextStream,
    pending_text: String,
    flush_gate: FlushGate,
    active_thinking_row: Option<usize>,
    thinking_started: Option<Instant>,
    thinking_text: String,
    thinking_stream: TextStream,
    pending_thinking: String,
    thinking_ticker: u64,
    deferred_rows: Vec<PreparedRow>,
    skills: Vec<app::SkillEntry>,
    semantic_snapshot: Option<Arc<app::SemanticSnapshot>>,
    reply_diagnostics: HashMap<SharedString, Vec<app::SemanticAgentDiagnostic>>,
    _scroller_subscription: Subscription,
}

impl TranscriptModel {
    pub fn new(counters: Arc<WorkloadCounters>, cx: &mut Context<Self>) -> Self {
        let scroller = cx.new(|cx| MessageScrollerState::new(0, cx));
        let subscription = cx.observe(&scroller, |this, scroller, cx| {
            if this.unread > 0 && !scroller.read(cx).is_scrolled_up() {
                this.unread = 0;
                cx.notify();
            }
        });
        Self {
            counters,
            rows: vec![TranscriptRow::Welcome],
            expanded_tools: HashSet::new(),
            scroller,
            session_name: None,
            unread: 0,
            load_generation: 0,
            stream_chunk_ix: 0,
            active_text_row: None,
            text_entered: false,
            active_text: String::new(),
            active_display: String::new(),
            text_stream: TextStream::default(),
            pending_text: String::new(),
            flush_gate: FlushGate::default(),
            active_thinking_row: None,
            thinking_started: None,
            thinking_text: String::new(),
            thinking_stream: TextStream::default(),
            pending_thinking: String::new(),
            thinking_ticker: 0,
            deferred_rows: Vec::new(),
            skills: Vec::new(),
            semantic_snapshot: None,
            reply_diagnostics: HashMap::new(),
            _scroller_subscription: subscription,
        }
    }

    pub fn set_semantic_snapshot(
        &mut self,
        snapshot: Option<Arc<app::SemanticSnapshot>>,
        cx: &mut Context<Self>,
    ) {
        self.semantic_snapshot = snapshot;
        cx.notify();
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

    pub fn set_reply_diagnostics(
        &mut self,
        message_id: SharedString,
        diagnostics: Vec<app::SemanticAgentDiagnostic>,
        cx: &mut Context<Self>,
    ) {
        self.reply_diagnostics.insert(message_id, diagnostics);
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

    pub fn toggle_tool(&mut self, tool_id: &str, cx: &mut Context<Self>) {
        let tool_id = SharedString::from(tool_id);
        let row_index = self.rows.iter().position(|row| {
            matches!(row, TranscriptRow::ToolCall { row, .. } if row.call.id.as_str() == tool_id.as_ref())
        });
        let expanding = if self.expanded_tools.remove(&tool_id) {
            false
        } else {
            self.expanded_tools.insert(tool_id.clone());
            true
        };
        if expanding {
            let mut markdown = None;
            for row in self.rows.iter_mut() {
                if let TranscriptRow::ToolCall { row: tool_row, .. } = row
                    && tool_row.call.id.as_str() == tool_id.as_ref()
                {
                    if tool_row.detail.is_none() && tool_row.presentation.skills.is_empty() {
                        markdown = Some(tool_row.presentation.body_markdown(tool_row.full));
                    }
                    break;
                }
            }
            if let Some(markdown) = markdown {
                let detail = cx.new(|cx| TextViewState::markdown(&markdown, cx));
                for row in self.rows.iter_mut() {
                    if let TranscriptRow::ToolCall { row: tool_row, .. } = row
                        && tool_row.call.id.as_str() == tool_id.as_ref()
                    {
                        tool_row.detail = Some(detail);
                        break;
                    }
                }
            }
        }
        if let Some(index) = row_index {
            self.scroller.update(cx, |scroller, cx| {
                scroller.remeasure_items(index..index + 1, cx);
            });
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
        self.deferred_rows.clear();
        self.expanded_tools.clear();
        self.reply_diagnostics.clear();
        self.reset_streaming_state();
        self.session_name = Some(SharedString::from("雨夜推门分镜"));
        let view = UserMessageView {
            id: "snapshot-user-1".to_owned(),
            queue_id: None,
            content: user.to_owned(),
            attachments: Vec::new(),
            mentions: Vec::new(),
            delivery: None,
            automation: None,
        };
        let mut prepared = vec![PreparedRow {
            entry_id: SharedString::from("snapshot-user-1"),
            chunk_ix: 0,
            content: PreparedContent::User {
                view,
                from_automation: false,
            },
        }];
        for (chunk_ix, chunk) in split_markdown_chunks(assistant, MARKDOWN_CHUNK_BYTES)
            .into_iter()
            .enumerate()
        {
            prepared.push(PreparedRow {
                entry_id: SharedString::from("snapshot-assistant-1"),
                chunk_ix,
                content: PreparedContent::Text(chunk),
            });
        }
        self.install_prepared(prepared, generation, cx);
    }

    pub(crate) fn snapshot_show_thinking_and_tools(&mut self, cx: &mut Context<Self>) {
        let zh = rust_i18n::locale().starts_with("zh");
        self.load_generation = self.load_generation.saturating_add(1);
        let generation = self.load_generation;
        self.deferred_rows.clear();
        self.expanded_tools.clear();
        self.reply_diagnostics.clear();
        self.reset_streaming_state();
        self.session_name = Some(SharedString::from(if zh {
            "雨夜分镜与工具调用"
        } else {
            "Rainy Night Storyboard & Tools"
        }));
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
                content: PreparedContent::Thinking(thinking_text.to_owned()),
            },
            PreparedRow {
                entry_id: SharedString::from("snapshot-tool-row-1"),
                chunk_ix: 0,
                content: PreparedContent::Tool(app::ToolCallView {
                    id: "snapshot-tool-1".to_owned(),
                    name: "read_file".to_owned(),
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
        self.install_prepared(prepared, generation, cx);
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
                    "生成候选镜头并导入看片灯箱"
                } else {
                    "Generate candidate takes for Lightbox triage"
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
        cx.notify();
    }

    pub(crate) fn snapshot_show_approval_and_question(&mut self, cx: &mut Context<Self>) {
        let zh = rust_i18n::locale().starts_with("zh");
        self.load_generation = self.load_generation.saturating_add(1);
        let generation = self.load_generation;
        self.deferred_rows.clear();
        self.expanded_tools.clear();
        self.reply_diagnostics.clear();
        self.reset_streaming_state();
        self.session_name = Some(SharedString::from(if zh {
            "审批与交互确认"
        } else {
            "Approvals & Confirmation"
        }));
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
        self.install_prepared(prepared, generation, cx);
        self.rows.push(TranscriptRow::Approval {
            id: app::ApprovalId::from_host("snapshot-approval-patch"),
            expired: false,
        });
        self.rows.push(TranscriptRow::Question {
            id: app::QuestionId::from_host("snapshot-question-1"),
        });
        let count = self.rows.len();
        self.scroller.update(cx, |scroller, cx| {
            scroller.reset(count, cx);
            scroller.scroll_to_end(cx);
        });
        cx.notify();
    }

    pub fn load_snapshot(&mut self, snapshot: SessionSnapshot, cx: &mut Context<Self>) -> Task<()> {
        self.load_generation = self.load_generation.saturating_add(1);
        let generation = self.load_generation;
        self.deferred_rows.clear();
        self.expanded_tools.clear();
        self.reply_diagnostics.clear();
        self.clear_entrances(cx);
        self.reset_streaming_state();
        self.session_name = snapshot.name.map(SharedString::from);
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
                model.install_prepared(prepared, generation, cx)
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
        self.active_display.clear();
        self.text_stream.reset();
        self.pending_text.clear();
        self.flush_gate.take();
        self.active_thinking_row = None;
        self.thinking_started = None;
        self.thinking_text.clear();
        self.thinking_stream.reset();
        self.pending_thinking.clear();
        self.thinking_ticker = self.thinking_ticker.wrapping_add(1);
    }

    fn install_prepared(
        &mut self,
        prepared: Vec<PreparedRow>,
        generation: u64,
        cx: &mut Context<Self>,
    ) {
        if generation != self.load_generation {
            return;
        }
        self.rows.clear();
        let mut prepared = prepared;
        let start = prepared.len().saturating_sub(INITIAL_SCREEN_ROWS);
        let tail = prepared.split_off(start);
        let snapshot = self.semantic_snapshot.clone();
        let tail_rows = tail
            .into_iter()
            .map(|row| {
                build_prepared_row(
                    row,
                    snapshot.as_deref().map(|snapshot| snapshot.core()),
                    &self.skills,
                    cx,
                )
            })
            .collect::<Vec<_>>();
        self.rows.extend(tail_rows);
        if self.rows.is_empty() {
            self.rows.push(TranscriptRow::Welcome);
        }
        let count = self.rows.len();
        self.unread = 0;
        self.scroller.update(cx, |scroller, cx| {
            scroller.reset(count, cx);
            scroller.scroll_to_end(cx);
        });
        self.deferred_rows = prepared;
        if self.deferred_rows.is_empty() {
            cx.notify();
        } else {
            let this = cx.weak_entity();
            cx.defer(move |cx| {
                if let Err(error) = this.update(cx, |model, cx| model.splice_deferred_rows(cx)) {
                    logging::warn!(reason = ?error, "transcript released before deferred rows");
                }
            });
        }
    }

    fn splice_deferred_rows(&mut self, cx: &mut Context<Self>) {
        let deferred = std::mem::take(&mut self.deferred_rows);
        if deferred.is_empty() {
            return;
        }
        let count = deferred.len();
        let snapshot = self.semantic_snapshot.clone();
        let built = deferred
            .into_iter()
            .map(|row| {
                build_prepared_row(
                    row,
                    snapshot.as_deref().map(|snapshot| snapshot.core()),
                    &self.skills,
                    cx,
                )
            })
            .collect::<Vec<_>>();
        self.rows.splice(0..0, built);
        self.active_text_row = self.active_text_row.map(|index| index + count);
        self.active_thinking_row = self.active_thinking_row.map(|index| index + count);
        self.scroller.update(cx, |scroller, cx| {
            scroller.splice(0..0, count, cx);
        });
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
            } => self.apply_thinking(block_id, delta, content, done, cx),
            AgentEvent::Tool { call, .. } => self.apply_tool(call, cx),
            AgentEvent::UserMessage(view) => self.apply_user_message(view, cx),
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
            self.text_entered = false;
        }
    }

    fn apply_thinking(
        &mut self,
        block_id: String,
        delta: Option<String>,
        content: Option<String>,
        done: bool,
        cx: &mut Context<Self>,
    ) {
        if self.thinking_stream.starts_block(&block_id) {
            self.flush_frame(cx);
            self.finish_thinking(cx);
            self.thinking_started = Some(cx.background_executor().now());
        }
        if let Some(delta) = delta
            && !delta.is_empty()
        {
            self.thinking_stream.record_delta();
            self.pending_thinking.push_str(&delta);
        }
        if done {
            if let Some(content) = content
                && self.thinking_stream.accepts_full_content()
                && !content.is_empty()
            {
                self.pending_thinking.push_str(&content);
            }
            self.flush_frame(cx);
            self.finish_thinking(cx);
            self.thinking_stream.reset();
        }
    }

    fn apply_user_message(&mut self, view: app::UserMessageView, cx: &mut Context<Self>) {
        self.flush_frame(cx);
        self.seal_active_text(cx);
        self.finish_thinking(cx);
        if self.rows.iter().any(|row| {
            matches!(
                row,
                TranscriptRow::UserMessage { view: existing, .. } if existing.id == view.id
            )
        }) {
            return;
        }
        let entry_id = SharedString::from(view.id.clone());
        let from_automation = view.automation.is_some();
        self.note_new_row(cx);
        self.rows.push(TranscriptRow::UserMessage {
            entry_id,
            view,
            steered: false,
            from_automation,
        });
        let index = self.rows.len().saturating_sub(1);
        self.scroller.update(cx, |scroller, cx| {
            scroller.append(1, cx);
            scroller.remeasure_items(index..index + 1, cx);
        });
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
            cx.notify();
        }
    }

    fn apply_tool(&mut self, call: app::ToolCallView, cx: &mut Context<Self>) {
        self.flush_frame(cx);
        self.seal_active_text(cx);
        self.finish_thinking(cx);
        let call = Arc::new(call);
        if let Some(index) = self.rows.iter().position(
            |row| matches!(row, TranscriptRow::ToolCall { row, .. } if row.call.id == call.id),
        ) {
            let unchanged = matches!(
                self.rows.get(index),
                Some(TranscriptRow::ToolCall { row, .. }) if row.call.as_ref() == call.as_ref()
            );
            if unchanged {
                return;
            }
            let presentation = Arc::new(tool_details::format_tool(&call, &self.skills));
            if let Some(TranscriptRow::ToolCall { row, .. }) = self.rows.get_mut(index) {
                row.call = call;
                row.presentation = presentation;
                if let Some(detail) = row.detail.as_ref() {
                    let markdown = row.presentation.body_markdown(row.full);
                    detail.update(cx, |state, cx| state.set_text(&markdown, cx));
                }
            }
            self.scroller.update(cx, |scroller, cx| {
                scroller.remeasure_items(index..index + 1, cx);
            });
            cx.notify();
            return;
        }
        let presentation = Arc::new(tool_details::format_tool(&call, &self.skills));
        self.note_new_row(cx);
        self.rows.push(TranscriptRow::ToolCall {
            entry_id: SharedString::from(LIVE_ENTRY_ID),
            row: ToolRow {
                call,
                presentation,
                detail: None,
                full: false,
            },
        });
        let index = self.rows.len().saturating_sub(1);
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
            if self.active_text.len().saturating_add(rest.len()) <= MARKDOWN_CHUNK_BYTES {
                self.append_active_text(rest, cx);
                break;
            }
            let mut combined = String::with_capacity(self.active_text.len() + rest.len());
            combined.push_str(&self.active_text);
            combined.push_str(rest);
            let Some(offset) = markdown_seal_offset(&combined, MARKDOWN_CHUNK_BYTES) else {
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

    fn readable_active_text(&self) -> String {
        readable_references_markdown(
            &self.active_text,
            self.semantic_snapshot
                .as_deref()
                .map(|snapshot| snapshot.core()),
        )
    }

    fn append_active_text(&mut self, text: &str, cx: &mut Context<Self>) {
        if text.is_empty() {
            return;
        }
        self.active_text.push_str(text);
        let created = self.active_text_row.is_none();
        if created {
            let text_view = cx.new(|cx| TextViewState::markdown("", cx));
            let chunk_ix = self.stream_chunk_ix;
            self.stream_chunk_ix = self.stream_chunk_ix.saturating_add(1);
            self.note_new_row(cx);
            self.rows.push(TranscriptRow::AssistantChunk {
                entry_id: SharedString::from(LIVE_ENTRY_ID),
                chunk_ix,
                text_view,
                source: SharedString::default(),
                sealed: false,
                entered_at: (!self.text_entered).then(|| cx.background_executor().now()),
            });
            self.text_entered = true;
            self.active_text_row = Some(self.rows.len().saturating_sub(1));
            self.scroller.update(cx, |scroller, cx| {
                scroller.append(1, cx);
            });
        }
        let Some(index) = self.active_text_row else {
            return;
        };
        let display = self.readable_active_text();
        let display_changed = display != self.active_display;
        if let Some(TranscriptRow::AssistantChunk { text_view, .. }) = self.rows.get(index) {
            if display_changed {
                text_view.update(cx, |state, cx| state.set_text(&display, cx));
            } else {
                text_view.update(cx, |state, cx| state.push_str(text, cx));
            }
        }
        self.active_display = display;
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
        let display = readable_references_markdown(
            &raw,
            self.semantic_snapshot
                .as_deref()
                .map(|snapshot| snapshot.core()),
        );
        let display_changed = display != self.active_display;
        let source = SharedString::from(raw);
        if let Some(TranscriptRow::AssistantChunk {
            text_view,
            sealed,
            source: row_source,
            ..
        }) = self.rows.get_mut(index)
        {
            if display_changed {
                text_view.update(cx, |state, cx| state.set_text(&display, cx));
            }
            *sealed = true;
            *row_source = source;
        }
        self.active_display.clear();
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
            self.note_new_row(cx);
            self.rows.push(TranscriptRow::ThinkingCard {
                entry_id,
                elapsed_seconds: 0,
                streaming: true,
                expanded: false,
                preview: Arc::from(""),
                full_text: Arc::from(""),
                truncated: false,
                full: false,
                detail: None,
            });
            self.active_thinking_row = Some(self.rows.len().saturating_sub(1));
            self.ensure_thinking_ticker(cx);
            self.scroller.update(cx, |scroller, cx| {
                scroller.append(1, cx);
            });
        }
        let Some(index) = self.active_thinking_row else {
            return;
        };
        let elapsed_seconds = self.thinking_elapsed_seconds(cx.background_executor().now());
        let over_preview = self.thinking_text.len() > tool_details::PREVIEW_MAX_BYTES;
        if let Some(TranscriptRow::ThinkingCard {
            elapsed_seconds: row_elapsed,
            streaming,
            detail,
            truncated,
            ..
        }) = self.rows.get_mut(index)
        {
            *row_elapsed = elapsed_seconds;
            *streaming = true;
            if over_preview {
                *truncated = true;
            }
            if let Some(detail) = detail.as_ref()
                && !*truncated
            {
                detail.update(cx, |state, cx| state.push_str(&text, cx));
            }
        }
        self.counters.transcript_row_remeasured();
        self.scroller.update(cx, |scroller, cx| {
            scroller.remeasure_items(index..index + 1, cx);
        });
    }

    fn thinking_elapsed_seconds(&self, now: Instant) -> u32 {
        self.thinking_started
            .map(|started| {
                now.saturating_duration_since(started)
                    .as_secs()
                    .min(u64::from(u32::MAX)) as u32
            })
            .unwrap_or(0)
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
        let elapsed_seconds = self.thinking_elapsed_seconds(cx.background_executor().now());
        if let Some(TranscriptRow::ThinkingCard {
            elapsed_seconds: row_elapsed,
            ..
        }) = self.rows.get_mut(index)
        {
            if *row_elapsed == elapsed_seconds {
                return;
            }
            *row_elapsed = elapsed_seconds;
            cx.notify();
        }
    }

    fn finish_thinking(&mut self, cx: &mut Context<Self>) {
        let Some(index) = self.active_thinking_row.take() else {
            return;
        };
        self.thinking_ticker = self.thinking_ticker.wrapping_add(1);
        let elapsed_seconds = self.thinking_elapsed_seconds(cx.background_executor().now());
        self.thinking_started = None;
        let text = std::mem::take(&mut self.thinking_text);
        let (preview, truncated) = tool_details::markdown_preview(&text);
        let full_text = Arc::<str>::from(text.as_str());
        let preview = Arc::<str>::from(preview);
        if let Some(TranscriptRow::ThinkingCard {
            streaming,
            elapsed_seconds: row_elapsed,
            preview: row_preview,
            full_text: row_text,
            truncated: row_truncated,
            detail,
            full,
            ..
        }) = self.rows.get_mut(index)
        {
            *streaming = false;
            *row_elapsed = elapsed_seconds;
            *row_preview = preview;
            *row_text = full_text;
            *row_truncated = truncated;
            if let Some(detail) = detail.as_ref() {
                let source = if *full {
                    row_text.clone()
                } else {
                    row_preview.clone()
                };
                detail.update(cx, |state, cx| state.set_text(&source, cx));
            }
        }
        self.scroller.update(cx, |scroller, cx| {
            scroller.remeasure_items(index..index + 1, cx);
        });
        cx.notify();
    }

    fn note_new_row(&mut self, cx: &mut Context<Self>) {
        if matches!(self.rows.first(), Some(TranscriptRow::Welcome)) {
            self.rows.remove(0);
            self.scroller.update(cx, |scroller, cx| {
                scroller.splice(0..1, 0, cx);
            });
        }
        if self.scroller.read(cx).is_scrolled_up() {
            self.unread = self.unread.saturating_add(1);
        }
    }

    pub fn toggle_thinking(&mut self, entry_id: &str, cx: &mut Context<Self>) {
        let row_index = self.rows.iter().position(|row| {
            matches!(
                row,
                TranscriptRow::ThinkingCard { entry_id: row_entry, .. }
                    if row_entry.as_ref() == entry_id
            )
        });
        let active = row_index
            .filter(|index| self.active_thinking_row == Some(*index))
            .map(|_| tool_details::markdown_preview(&self.thinking_text).0);
        let mut source = None;
        if let Some(index) = row_index
            && let Some(TranscriptRow::ThinkingCard {
                expanded,
                preview,
                full_text,
                full,
                detail,
                ..
            }) = self.rows.get_mut(index)
        {
            *expanded = !*expanded;
            if *expanded && detail.is_none() {
                source = Some(if *full {
                    full_text.clone()
                } else if let Some(active) = active.as_ref() {
                    Arc::<str>::from(active.as_str())
                } else {
                    preview.clone()
                });
            }
        }
        if let Some(source) = source {
            let detail = cx.new(|cx| TextViewState::markdown(&source, cx));
            if let Some(index) = row_index
                && let Some(TranscriptRow::ThinkingCard {
                    detail: row_detail, ..
                }) = self.rows.get_mut(index)
            {
                *row_detail = Some(detail);
            }
        }
        if let Some(index) = row_index {
            self.scroller.update(cx, |scroller, cx| {
                scroller.remeasure_items(index..index + 1, cx);
            });
        }
        cx.notify();
    }

    pub fn show_more_thinking(&mut self, entry_id: &str, cx: &mut Context<Self>) {
        let row_index = self.rows.iter().position(|row| {
            matches!(
                row,
                TranscriptRow::ThinkingCard { entry_id: row_entry, .. }
                    if row_entry.as_ref() == entry_id
            )
        });
        let mut source = None;
        if let Some(index) = row_index
            && let Some(TranscriptRow::ThinkingCard {
                full,
                full_text,
                expanded,
                detail,
                ..
            }) = self.rows.get_mut(index)
        {
            *full = true;
            if *expanded {
                if let Some(detail) = detail.as_ref() {
                    detail.update(cx, |state, cx| state.set_text(full_text.as_ref(), cx));
                } else {
                    source = Some(full_text.clone());
                }
            }
        }
        if let Some(source) = source {
            let detail = cx.new(|cx| TextViewState::markdown(&source, cx));
            if let Some(index) = row_index
                && let Some(TranscriptRow::ThinkingCard {
                    detail: row_detail, ..
                }) = self.rows.get_mut(index)
            {
                *row_detail = Some(detail);
            }
        }
        if let Some(index) = row_index {
            self.scroller.update(cx, |scroller, cx| {
                scroller.remeasure_items(index..index + 1, cx);
            });
        }
        cx.notify();
    }

    pub fn show_more_tool(&mut self, tool_id: &str, cx: &mut Context<Self>) {
        let row_index = self.rows.iter().position(|row| {
            matches!(row, TranscriptRow::ToolCall { row, .. } if row.call.id.as_str() == tool_id)
        });
        let mut markdown = None;
        for row in self.rows.iter_mut() {
            if let TranscriptRow::ToolCall { row, .. } = row
                && row.call.id.as_str() == tool_id
            {
                row.full = true;
                let body = row.presentation.body_markdown(true);
                if let Some(detail) = row.detail.as_ref() {
                    detail.update(cx, |state, cx| state.set_text(&body, cx));
                } else {
                    markdown = Some(body);
                }
                break;
            }
        }
        if let Some(markdown) = markdown {
            let detail = cx.new(|cx| TextViewState::markdown(&markdown, cx));
            for row in self.rows.iter_mut() {
                if let TranscriptRow::ToolCall { row: tool_row, .. } = row
                    && tool_row.call.id.as_str() == tool_id
                {
                    tool_row.detail = Some(detail);
                    break;
                }
            }
        }
        if let Some(index) = row_index {
            self.scroller.update(cx, |scroller, cx| {
                scroller.remeasure_items(index..index + 1, cx);
            });
        }
        cx.notify();
    }

    pub fn jump_to_latest(&mut self, cx: &mut Context<Self>) {
        self.unread = 0;
        self.scroller.update(cx, |scroller, cx| {
            scroller.scroll_to_end(cx);
        });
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
        FlushGate, PreparedContent, PreparedRow, TextStream, TranscriptModel, TranscriptRow,
        build_prepared_row, escape_markdown, markdown_seal_offset, prepare_rows,
        readable_references_markdown, readable_references_text, split_markdown_chunks,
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

    #[gpui_kit::test]
    fn assistant_chunks_keep_the_raw_reference_payload_for_copy(cx: &mut TestAppContext) {
        let snapshot = reference_snapshot();
        let raw = "见 @{linxiao} 与 `@{linxiao}`";
        cx.update(|cx| {
            let model = cx.new(|cx| TranscriptModel::new(Arc::new(WorkloadCounters::new()), cx));
            model.update(cx, |_, cx| {
                let row = build_prepared_row(
                    PreparedRow {
                        entry_id: SharedString::from("assistant-1"),
                        chunk_ix: 0,
                        content: PreparedContent::Text(raw.to_owned()),
                    },
                    Some(&snapshot),
                    &[],
                    cx,
                );
                match row {
                    TranscriptRow::AssistantChunk { source, sealed, .. } => {
                        assert!(sealed);
                        assert_eq!(source.as_ref(), raw);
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
                    },
                    cx,
                );
            });
        });
        let elapsed = cx.update(|cx| {
            model.read(cx).rows().iter().find_map(|row| match row {
                TranscriptRow::ThinkingCard {
                    elapsed_seconds, ..
                } => Some(*elapsed_seconds),
                _ => None,
            })
        });
        assert_eq!(elapsed, Some(3));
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
            model.read(cx).rows().iter().any(|row| {
                matches!(row, TranscriptRow::ToolCall { row, .. } if row.full && row.detail.is_some())
            })
        }));
    }
}
