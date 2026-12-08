use std::sync::Arc;

use app::{AgentEvent, SessionMessage, SessionMessageRole, SessionSnapshot, UserMessageView};
use gpui_kit::base::text::TextViewState;
use gpui_kit::component::message_scroller::MessageScrollerState;
use gpui_kit::*;

use crate::perf::WorkloadCounters;
use crate::state::UiPreferences;

pub const MARKDOWN_CHUNK_BYTES: usize = 8 * 1024;
pub const TAIL_FOLLOW_THRESHOLD_PX: f32 = 48.0;
pub const IMAGE_SIZE_CACHE_CAPACITY: usize = 512;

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
        sealed: bool,
    },
    ThinkingCard {
        entry_id: SharedString,
        elapsed_tenths: u32,
        streaming: bool,
        expanded: bool,
        tail_preview: SharedString,
        full_text: Arc<str>,
    },
    ThinkingExpandedChunk {
        entry_id: SharedString,
        chunk_ix: usize,
        text_view: Entity<TextViewState>,
    },
    ToolCall {
        entry_id: SharedString,
        tool: app::ToolCallView,
        expanded: bool,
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

pub struct TranscriptModel {
    counters: Arc<WorkloadCounters>,
    rows: Vec<TranscriptRow>,
    scroller: Entity<MessageScrollerState>,
    unread: usize,
    pending_text: String,
    pending_thinking: String,
    last_entry: Option<String>,
}

impl TranscriptModel {
    pub fn new(
        counters: Arc<WorkloadCounters>,
        _prefs: Entity<UiPreferences>,
        cx: &mut Context<Self>,
    ) -> Self {
        let scroller = cx.new(|cx| MessageScrollerState::new(0, cx));
        Self {
            counters,
            rows: vec![TranscriptRow::Welcome],
            scroller,
            unread: 0,
            pending_text: String::new(),
            pending_thinking: String::new(),
            last_entry: None,
        }
    }

    pub fn rows(&self) -> &[TranscriptRow] {
        &self.rows
    }

    pub fn load_snapshot_background(&mut self, snapshot: SessionSnapshot, cx: &mut Context<Self>) {
        self.rows.clear();
        for message in snapshot.messages {
            self.push_message(message, cx);
        }
        if self.rows.is_empty() {
            self.rows.push(TranscriptRow::Welcome);
        }
        let count = self.rows.len();
        self.scroller.update(cx, |scroller, cx| {
            scroller.reset(count, cx);
        });
        logging::debug!(
            total_chars = snapshot.stats.total,
            rows = count,
            "session transcript loaded"
        );
        cx.notify();
    }

    fn push_message(&mut self, message: SessionMessage, cx: &mut Context<Self>) {
        let entry_id = SharedString::from(message.entry_id.clone());
        match message.role {
            SessionMessageRole::User => {
                self.rows.push(TranscriptRow::UserMessage {
                    entry_id: entry_id.clone(),
                    view: UserMessageView {
                        id: message.id.clone(),
                        queue_id: message.queue_id.clone(),
                        content: message.content.clone(),
                        attachments: message.attachments.clone(),
                        mentions: message.mentions.clone(),
                        delivery: message.delivery,
                        automation: message.automation.clone(),
                    },
                    steered: false,
                    from_automation: message.automation.is_some(),
                });
            }
            SessionMessageRole::Assistant => {
                for part in message.parts {
                    match part {
                        app::MessagePart::Text { content, .. } => {
                            for (chunk_ix, chunk) in
                                split_markdown_chunks(&content, MARKDOWN_CHUNK_BYTES)
                                    .into_iter()
                                    .enumerate()
                            {
                                let text_view =
                                    cx.new(move |cx| TextViewState::markdown(&chunk, cx));
                                self.rows.push(TranscriptRow::AssistantChunk {
                                    entry_id: entry_id.clone(),
                                    chunk_ix,
                                    text_view,
                                    sealed: true,
                                });
                            }
                        }
                        app::MessagePart::Thinking { content, .. } => {
                            self.rows.push(TranscriptRow::ThinkingCard {
                                entry_id: entry_id.clone(),
                                elapsed_tenths: 0,
                                streaming: false,
                                expanded: false,
                                tail_preview: SharedString::from(
                                    content.lines().rev().take(3).collect::<Vec<_>>().join("\n"),
                                ),
                                full_text: Arc::from(content),
                            });
                        }
                        app::MessagePart::Tool { call, .. } => {
                            self.rows.push(TranscriptRow::ToolCall {
                                entry_id: entry_id.clone(),
                                tool: call,
                                expanded: false,
                            });
                        }
                    }
                }
            }
        }
        self.last_entry = Some(message.entry_id);
    }

    pub fn push_stream_event(&mut self, event: AgentEvent, cx: &mut Context<Self>) {
        match event {
            AgentEvent::Text {
                delta,
                content,
                done,
                ..
            } => {
                if let Some(text) = content.or(delta) {
                    self.pending_text.push_str(&text);
                }
                if done {
                    self.flush_frame(cx);
                }
            }
            AgentEvent::Thinking {
                delta,
                content,
                done,
                ..
            } => {
                if let Some(text) = content.or(delta) {
                    self.pending_thinking.push_str(&text);
                }
                if done {
                    self.flush_frame(cx);
                }
            }
            _ => {}
        }
    }

    pub fn flush_frame(&mut self, cx: &mut Context<Self>) {
        self.counters.transcript_flushed();
        if !self.pending_text.is_empty() {
            let text = std::mem::take(&mut self.pending_text);
            if let Some(TranscriptRow::AssistantChunk {
                text_view, sealed, ..
            }) = self.rows.last_mut()
                && !*sealed
            {
                text_view.update(cx, |state, cx| state.push_str(&text, cx));
                self.counters.transcript_row_remeasured();
                let count = self.rows.len();
                self.scroller.update(cx, |scroller, cx| {
                    scroller.remeasure_items(count.saturating_sub(1)..count, cx);
                });
            } else {
                let text_view = cx.new(move |cx| TextViewState::markdown(&text, cx));
                self.rows.push(TranscriptRow::AssistantChunk {
                    entry_id: self
                        .last_entry
                        .clone()
                        .map(SharedString::from)
                        .unwrap_or_else(|| SharedString::from("stream")),
                    chunk_ix: 0,
                    text_view,
                    sealed: false,
                });
                self.counters.transcript_row_remeasured();
                self.scroller.update(cx, |scroller, cx| {
                    scroller.append(1, cx);
                });
            }
        }
        if !self.pending_thinking.is_empty() {
            let text = std::mem::take(&mut self.pending_thinking);
            if let Some(TranscriptRow::ThinkingCard {
                tail_preview,
                streaming,
                ..
            }) = self.rows.last_mut()
            {
                *streaming = true;
                *tail_preview =
                    SharedString::from(text.lines().rev().take(3).collect::<Vec<_>>().join("\n"));
                self.counters.transcript_row_remeasured();
            }
        }
        cx.notify();
    }

    pub fn toggle_thinking(&mut self, entry_id: &str, cx: &mut Context<Self>) {
        for row in &mut self.rows {
            if let TranscriptRow::ThinkingCard {
                entry_id: row_entry,
                expanded,
                ..
            } = row
                && row_entry.as_ref() == entry_id
            {
                *expanded = !*expanded;
                cx.notify();
                return;
            }
        }
    }

    pub fn scroller(&self) -> &Entity<MessageScrollerState> {
        &self.scroller
    }

    pub fn unread_while_scrolled_up(&self) -> usize {
        self.unread
    }

    pub fn jump_to_latest(&mut self, cx: &mut Context<Self>) {
        self.unread = 0;
        let count = self.rows.len();
        self.scroller.update(cx, |scroller, cx| {
            let _ = count;
            scroller.scroll_to_end(cx);
        });
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::split_markdown_chunks;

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
}
