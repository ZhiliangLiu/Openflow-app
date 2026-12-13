use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use app::{AgentEvent, ToolCallView, ToolStatus};
use gpui_kit::base::text::{TextView as StreamingTextView, TextViewMotion};
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::message_scroller::MessageScroller;
use gpui_kit::component::text::TextView;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::json;
use theme::{AppTheme, ThemePreference, ThemeRegistry, TypographyRole};
use ui::agent::cards::render_tool_call;
use ui::agent::{TranscriptModel, TranscriptRow};
use ui::design::{Surface, typography};
use ui::perf::{BudgetResult, FrameTimer, WorkloadCounters};

const WINDOW_WIDTH: f32 = 1280.0;
const WINDOW_HEIGHT: f32 = 800.0;
const STREAM_BLOCK_ID: &str = "bench-stream";
const INTERLEAVE_EVERY_CHUNKS: usize = 16;
const FIRST_FRAME_BUDGET_MS: f64 = 300.0;
const FRAME_P95_BUDGET_MS: f64 = 16.7;
const FRAME_P99_BUDGET_MS: f64 = 33.0;
const STREAM_FADE: Duration = Duration::from_millis(280);
const STREAM_FADE_STAGGER: Duration = Duration::from_millis(10);

struct BenchView {
    transcript: Entity<TranscriptModel>,
    events: Arc<Vec<AgentEvent>>,
    next_event: usize,
}

impl BenchView {
    fn stream_frame(&mut self, cx: &mut Context<Self>) {
        if let Some(event) = self.events.get(self.next_event).cloned() {
            self.next_event += 1;
            self.transcript.update(cx, |model, cx| {
                model.push_stream_event(event, cx);
            });
        }
        cx.notify();
    }
}

impl Render for BenchView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let transcript = self.transcript.clone();
        let rows = MessageScroller::new(
            "chat-bench-transcript",
            self.transcript.read(cx).scroller().clone(),
            move |index, _window, cx| {
                let row = transcript.read(cx).rows().get(index).cloned();
                let Some(row) = row else {
                    return div().into_any_element();
                };
                div()
                    .child(transcript_row(&row, &transcript, cx))
                    .into_any_element()
            },
        )
        .scrollbar(true)
        .flex_1()
        .min_h_0();
        v_flex().size_full().min_h_0().child(rows)
    }
}

fn transcript_row(
    row: &TranscriptRow,
    transcript: &Entity<TranscriptModel>,
    cx: &App,
) -> AnyElement {
    match row {
        TranscriptRow::AssistantChunk {
            text_view, sealed, ..
        } => {
            if *sealed {
                TextView::new(text_view).into_any_element()
            } else {
                StreamingTextView::new(text_view)
                    .code_block_highlighter(|_| Vec::new())
                    .motion(
                        TextViewMotion::default()
                            .with_stream_fade(STREAM_FADE)
                            .with_stream_fade_stagger(STREAM_FADE_STAGGER),
                    )
                    .into_any_element()
            }
        }
        TranscriptRow::ThinkingCard {
            elapsed_seconds,
            streaming,
            full_text,
            detail,
            ..
        } => {
            let theme = cx.global::<AppTheme>();
            let size = theme.style.default_size;
            let status = if *streaming {
                format!("Thinking ({elapsed_seconds}s)")
            } else {
                format!("Thought for {elapsed_seconds}s")
            };
            let fallback_text = detail
                .is_none()
                .then(|| full_text.as_ref())
                .filter(|text| !text.is_empty())
                .map(|text| SharedString::from(text.to_owned()));
            Surface::new()
                .padding(theme.style.space.control_gap)
                .child(
                    h_flex().w_full().min_w_0().items_center().child(
                        typography(div(), TypographyRole::Metadata, size, cx)
                            .text_color(theme.colors.text.muted)
                            .child(SharedString::from(status)),
                    ),
                )
                .when_some(detail.clone(), |card, detail| {
                    card.child(TextView::new(&detail))
                })
                .when_some(fallback_text, |card, text| {
                    card.child(
                        typography(div(), TypographyRole::Caption, size, cx)
                            .text_color(theme.colors.text.secondary)
                            .child(text),
                    )
                })
                .into_any_element()
        }
        TranscriptRow::ToolCall { tool, .. } => {
            let expanded = transcript.read(cx).tool_expanded(&tool.id);
            let weak = transcript.downgrade();
            render_tool_call(tool, expanded, &weak, cx)
        }
        TranscriptRow::Welcome
        | TranscriptRow::UserMessage { .. }
        | TranscriptRow::BrowserTurn { .. }
        | TranscriptRow::CommandCall { .. }
        | TranscriptRow::Approval { .. }
        | TranscriptRow::Question { .. }
        | TranscriptRow::PlanChecklist { .. }
        | TranscriptRow::SubAgent { .. }
        | TranscriptRow::AssistantReferences { .. }
        | TranscriptRow::StatusNotice { .. } => div().into_any_element(),
    }
}

struct BenchState {
    frames: usize,
    recorded: usize,
    warmup: usize,
    started: Instant,
    last: Instant,
    first_frame_ms: Option<f64>,
    timer: FrameTimer,
    check: bool,
}

fn schedule_frame(
    window: &mut Window,
    _cx: &mut App,
    state: Rc<RefCell<BenchState>>,
    view: WeakEntity<BenchView>,
    counters: Arc<WorkloadCounters>,
) {
    window.on_next_frame(move |window, cx| {
        let now = Instant::now();
        let finished = {
            let mut state = state.borrow_mut();
            let delta = now.duration_since(state.last).as_secs_f64() * 1000.0;
            state.last = now;
            if state.first_frame_ms.is_none() {
                state.first_frame_ms = Some(state.started.elapsed().as_secs_f64() * 1000.0);
                None
            } else if state.warmup > 0 {
                state.warmup -= 1;
                None
            } else {
                state.timer.record(delta);
                state.recorded += 1;
                (state.recorded >= state.frames).then(|| {
                    (
                        state.recorded,
                        state.first_frame_ms.unwrap_or_default(),
                        state.timer.percentiles(),
                        state.check,
                    )
                })
            }
        };
        if let Some((recorded, first_frame_ms, percentiles, check)) = finished {
            let budget =
                BudgetResult::check(percentiles, FRAME_P95_BUDGET_MS, FRAME_P99_BUDGET_MS);
            let success = budget.passed && first_frame_ms <= FIRST_FRAME_BUDGET_MS;
            let rows = view
                .upgrade()
                .map(|view| view.read(cx).transcript.read(cx).rows().len())
                .unwrap_or_default();
            println!(
                "chat-real-window frames={recorded} rows={rows} flushes={} first={first_frame_ms:.3}ms frame_p50={:.3}ms frame_p95={:.3}ms frame_p99={:.3}ms frame_max={:.3}ms budget={}",
                counters.snapshot().transcript_flushes,
                percentiles.p50_ms,
                percentiles.p95_ms,
                percentiles.p99_ms,
                percentiles.max_ms,
                if success { "pass" } else { "fail" }
            );
            std::process::exit(if check && !success { 1 } else { 0 });
        }
        let Some(upgraded) = view.upgrade() else {
            std::process::exit(1);
        };
        upgraded.update(cx, |view, cx| view.stream_frame(cx));
        schedule_frame(window, cx, state, view, counters);
    });
}

fn stream_chunks(chars: usize, rate: usize) -> Vec<String> {
    let paragraph = "长文本流式渲染基准，用于测量转录追加与 Markdown 分块开销。\n\n";
    let length = paragraph.chars().count().max(1);
    let repeats = chars.div_ceil(length).max(1);
    paragraph
        .repeat(repeats)
        .chars()
        .take(chars)
        .collect::<Vec<_>>()
        .chunks(rate.max(1))
        .map(|chunk| chunk.iter().collect::<String>())
        .collect()
}

fn stream_events(chars: usize, rate: usize) -> Vec<AgentEvent> {
    let chunks = stream_chunks(chars, rate);
    let mut events =
        Vec::with_capacity(chunks.len() + (chunks.len() / INTERLEAVE_EVERY_CHUNKS + 1) * 5);
    let mut turn = 0usize;
    let mut current_text_block: Option<String> = None;
    for (index, chunk) in chunks.into_iter().enumerate() {
        if index.is_multiple_of(INTERLEAVE_EVERY_CHUNKS) {
            if let Some(block_id) = current_text_block.take() {
                events.push(AgentEvent::Text {
                    block_id,
                    delta: None,
                    content: None,
                    done: true,
                });
            }
            turn += 1;
            let thinking_id = format!("bench-thinking-{turn}");
            events.push(AgentEvent::Thinking {
                block_id: thinking_id.clone(),
                delta: Some(format!(
                    "Evaluating transcript turn {turn} layout, chunking thresholds, and tool call results."
                )),
                content: None,
                done: false,
            });
            events.push(AgentEvent::Thinking {
                block_id: thinking_id,
                delta: None,
                content: None,
                done: true,
            });
            let tool_block_id = format!("bench-tool-block-{turn}");
            let tool_id = format!("bench-tool-{turn}");
            let arguments = json!({
                "path": format!("crates/ui/src/section_{turn}.rs"),
                "lines": 120,
            });
            events.push(AgentEvent::Tool {
                block_id: tool_block_id.clone(),
                call: ToolCallView {
                    id: tool_id.clone(),
                    name: "read_file".to_owned(),
                    arguments: arguments.clone(),
                    status: ToolStatus::Running,
                    result: None,
                    question: None,
                },
            });
            events.push(AgentEvent::Tool {
                block_id: tool_block_id,
                call: ToolCallView {
                    id: tool_id,
                    name: "read_file".to_owned(),
                    arguments,
                    status: ToolStatus::Success,
                    result: Some(format!("Read 120 lines from section_{turn}.rs")),
                    question: None,
                },
            });
            current_text_block = Some(format!("{STREAM_BLOCK_ID}-{turn}"));
        }
        let block_id = current_text_block
            .clone()
            .unwrap_or_else(|| STREAM_BLOCK_ID.to_owned());
        events.push(AgentEvent::Text {
            block_id,
            delta: Some(chunk),
            content: None,
            done: false,
        });
    }
    if let Some(block_id) = current_text_block {
        events.push(AgentEvent::Text {
            block_id,
            delta: None,
            content: None,
            done: true,
        });
    }
    events
}

fn main() {
    let mut chars = 1_000_000usize;
    let mut rate = 6000usize;
    let mut frames = 0usize;
    let mut bench = false;
    let mut check = false;
    let mut arguments = std::env::args().skip(1);
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--chars" => {
                chars = arguments
                    .next()
                    .and_then(|value| value.parse().ok())
                    .unwrap_or(chars);
            }
            "--rate" => {
                rate = arguments
                    .next()
                    .and_then(|value| value.parse().ok())
                    .unwrap_or(rate);
            }
            "--frames" => {
                frames = arguments
                    .next()
                    .and_then(|value| value.parse().ok())
                    .unwrap_or(frames);
            }
            "--bench" => bench = true,
            "--check-budget" => {
                bench = true;
                check = true;
            }
            _ => {}
        }
    }
    let events = Arc::new(stream_events(chars, rate));
    if frames == 0 {
        frames = events.len() + 30;
    }
    let counters = Arc::new(WorkloadCounters::new());
    let counters_for_window = Arc::clone(&counters);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            point(px(0.0), px(0.0)),
            size(px(WINDOW_WIDTH), px(WINDOW_HEIGHT)),
        ))),
        ..WindowOptions::default()
    };
    gpui_kit::application()
        .with_assets(ui::assets::AppAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
            cx.activate(true);
            let counters = counters_for_window.clone();
            let started = Instant::now();
            let opened = gpui_kit::open_window(options, cx, move |_, cx| {
                let transcript = cx.new(|cx| TranscriptModel::new(counters.clone(), cx));
                cx.new(|_| BenchView {
                    transcript,
                    events: events.clone(),
                    next_event: 0,
                })
            });
            cx.spawn(async move |cx| {
                let Ok((handle, view)) = opened.await else {
                    logging::error!("failed to open benchmark window");
                    std::process::exit(1);
                };
                if bench {
                    println!("chat-bench chars={chars} rate={rate} frames={frames}");
                }
                let state = Rc::new(RefCell::new(BenchState {
                    frames,
                    recorded: 0,
                    warmup: 5,
                    started,
                    last: started,
                    first_frame_ms: None,
                    timer: FrameTimer::new(frames),
                    check,
                }));
                let weak = view.downgrade();
                let scheduled = cx.update(|cx| {
                    handle.update(cx, |_, window, cx| {
                        schedule_frame(window, cx, state, weak, counters_for_window);
                    })
                });
                if let Err(error) = scheduled {
                    logging::error!(reason = ?error, "benchmark window unavailable");
                    std::process::exit(1);
                }
            })
            .detach();
        });
}

#[cfg(test)]
mod tests {
    use app::AgentEvent;

    use super::{stream_chunks, stream_events};

    #[test]
    fn splits_the_stream_into_one_chunk_per_frame() {
        let chunks = stream_chunks(1_000, 100);
        assert_eq!(chunks.len(), 10);
        assert!(chunks.iter().all(|chunk| chunk.chars().count() == 100));
    }

    #[test]
    fn stops_at_the_requested_character_count() {
        let chunks = stream_chunks(150, 100);
        assert_eq!(chunks.len(), 2);
        assert_eq!(
            chunks
                .iter()
                .map(|chunk| chunk.chars().count())
                .sum::<usize>(),
            150
        );
    }

    #[test]
    fn interleaves_thinking_and_tool_events_with_text() {
        let events = stream_events(2_000, 100);
        let thinking = events
            .iter()
            .filter(|event| matches!(event, AgentEvent::Thinking { .. }))
            .count();
        let tools = events
            .iter()
            .filter(|event| matches!(event, AgentEvent::Tool { .. }))
            .count();
        let text = events
            .iter()
            .filter(|event| matches!(event, AgentEvent::Text { .. }))
            .count();
        assert!(thinking >= 4);
        assert!(tools >= 4);
        assert!(text >= 20);
    }
}
