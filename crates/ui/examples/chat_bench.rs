use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};
use std::time::Instant;

use app::{AgentEvent, ToolCallView, ToolStatus};
use gpui_kit::base::text::{CodeBlock, TextView as StreamingTextView, TextViewMotion};
use gpui_kit::base::v_flex;
use gpui_kit::component::message_scroller::MessageScroller;
use gpui_kit::component::{Sizable as _, Size};
use gpui_kit::*;
use serde_json::json;
use theme::{AppTheme, ThemePreference, ThemeRegistry};
use ui::agent::markdown_block::render_markdown_block;
use ui::agent::{TranscriptModel, TranscriptRow};
use ui::design::Disclosure;
use ui::perf::{BudgetResult, FrameTimer, WorkloadCounters};

const WINDOW_WIDTH: f32 = 1280.0;
const WINDOW_HEIGHT: f32 = 800.0;
const STREAM_BLOCK_ID: &str = "bench-stream";
const INTERLEAVE_EVERY_CHUNKS: usize = 16;
const FIRST_FRAME_BUDGET_MS: f64 = 300.0;
const FRAME_P95_BUDGET_MS: f64 = 16.7;
const FRAME_P99_BUDGET_MS: f64 = 33.0;
const EXPAND_TURNS: usize = 50;
const THINKING_BYTES: usize = 20 * 1_024;
const TOOL_OUTPUT_BYTES: usize = 60 * 1_024;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scenario {
    Stream,
    Expand,
    Million,
}

struct BenchView {
    transcript: Entity<TranscriptModel>,
    scenario: Scenario,
    events: Arc<Vec<AgentEvent>>,
    next_event: usize,
    expansion_step: u8,
    thinking_entry: Option<SharedString>,
    tool_id: Option<SharedString>,
}

impl BenchView {
    fn advance(&mut self, frame: usize, frames: usize, cx: &mut Context<Self>) {
        match self.scenario {
            Scenario::Stream => self.stream_frame(cx),
            Scenario::Expand | Scenario::Million => self.expand_frame(frame, frames, cx),
        }
        cx.notify();
    }

    fn stream_frame(&mut self, cx: &mut Context<Self>) {
        if let Some(event) = self.events.get(self.next_event).cloned() {
            self.next_event += 1;
            self.transcript.update(cx, |model, cx| {
                model.push_stream_event(event, cx);
            });
        }
    }

    fn expand_frame(&mut self, frame: usize, frames: usize, cx: &mut Context<Self>) {
        let (Some(entry), Some(tool)) = (&self.thinking_entry, &self.tool_id) else {
            return;
        };
        if self.scenario == Scenario::Expand && frame >= 2 {
            return;
        }
        if (4..frames.saturating_sub(2)).contains(&frame) {
            let scroller = self.transcript.read(cx).scroller().clone();
            scroller.update(cx, |state, cx| {
                let target = scroll_target(frame - 4, frames - 6, state.item_count());
                assert!(state.scroll_to_item(target, cx));
            });
            return;
        }
        self.transcript.update(cx, |model, cx| {
            let before = model.rows().len();
            match self.expansion_step {
                0 | 5 => model.toggle_thinking(entry.as_ref(), cx),
                1 | 4 => model.toggle_tool(tool.as_ref(), cx),
                2 => model.show_more_thinking(entry.as_ref(), cx),
                3 => model.show_more_tool(tool.as_ref(), cx),
                _ => return,
            }
            assert_ne!(model.rows().len(), before);
            self.expansion_step += 1;
        });
    }

    fn seed_expand_scenario(&mut self, cx: &mut App) -> usize {
        let mut chars = 0;
        let turns = if self.scenario == Scenario::Million {
            200
        } else {
            EXPAND_TURNS
        };
        let turn_pad = if self.scenario == Scenario::Million {
            "Detailed production architecture note for virtualized transcript stress verification.\n".repeat(40)
        } else {
            String::new()
        };
        for turn in 0..turns {
            let reply = format!(
                "Turn {turn} reply with a short paragraph.\n\n{turn_pad}Second paragraph."
            );
            chars += reply.chars().count();
            self.transcript.update(cx, |model, cx| {
                model.push_stream_event(
                    AgentEvent::Text {
                        block_id: format!("bench-turn-{turn}"),
                        delta: None,
                        content: Some(reply),
                        done: true,
                    },
                    cx,
                );
            });
        }
        let thinking_bytes = if self.scenario == Scenario::Million {
            120 * 1_024
        } else {
            THINKING_BYTES
        };
        let mut thinking = String::with_capacity(thinking_bytes);
        for line in 0..thinking_bytes / 15 {
            thinking.push_str(&format!("reasoning {line:04}\n"));
        }
        chars += thinking.chars().count();
        self.transcript.update(cx, |model, cx| {
            model.push_stream_event(
                AgentEvent::Thinking {
                    block_id: "bench-thinking".to_owned(),
                    delta: None,
                    content: Some(thinking),
                    done: true,
                    duration_ms: None,
                },
                cx,
            );
        });
        let tool_bytes = if self.scenario == Scenario::Million {
            200 * 1_024
        } else {
            TOOL_OUTPUT_BYTES
        };
        let mut output = String::with_capacity(tool_bytes);
        for line in 0..tool_bytes / 20 {
            output.push_str(&format!("command line {line:06}\n"));
        }
        let result = format!("exit_code: 0\nsandboxed: true\nstdout:\n{output}");
        chars += result.chars().count();
        self.transcript.update(cx, |model, cx| {
            model.push_stream_event(
                AgentEvent::Tool {
                    block_id: "bench-tool".to_owned(),
                    call: app::ToolCallView {
                        id: "bench-tool".to_owned(),
                        name: "exec_command".to_owned(),
                        arguments: serde_json::json!({"cmd": "bench --expand"}),
                        status: app::ToolStatus::Success,
                        result: Some(result),
                        question: None,
                    },
                },
                cx,
            );
        });
        let (thinking_entry, tool_id) = {
            let rows = self.transcript.read(cx).rows();
            let thinking_entry = rows.iter().find_map(|row| match row {
                TranscriptRow::ThinkingCard { entry_id, .. } => Some(entry_id.clone()),
                _ => None,
            });
            let tool_id = rows.iter().find_map(|row| match row {
                TranscriptRow::ToolCall { row, .. } => {
                    Some(SharedString::from(row.call().id.clone()))
                }
                _ => None,
            });
            (thinking_entry, tool_id)
        };
        self.thinking_entry = thinking_entry;
        self.tool_id = tool_id;
        assert!(self.scenario != Scenario::Million || chars >= 1_000_000);
        chars
    }
}

impl Render for BenchView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let transcript = self.transcript.clone();
        let rows = MessageScroller::new(
            "chat-bench-transcript",
            self.transcript.read(cx).scroller().clone(),
            move |index, window, cx| {
                let row = transcript.read(cx).rows().get(index);
                let Some(row) = row else {
                    return div().into_any_element();
                };
                div()
                    .child(transcript_row(row, &transcript, window, cx))
                    .into_any_element()
            },
        )
        .with_row_style(StyleRefinement::default().pb(px(0.)))
        .scrollbar(true)
        .flex_1()
        .min_h_0();
        v_flex().size_full().min_h_0().child(rows)
    }
}

fn shared_empty_highlighter()
-> Arc<dyn Fn(&CodeBlock) -> Vec<(Range<usize>, HighlightStyle)> + Send + Sync> {
    static HIGHLIGHTER: OnceLock<
        Arc<dyn Fn(&CodeBlock) -> Vec<(Range<usize>, HighlightStyle)> + Send + Sync>,
    > = OnceLock::new();
    HIGHLIGHTER.get_or_init(|| Arc::new(|_| Vec::new())).clone()
}

fn transcript_row(
    row: &TranscriptRow,
    transcript: &Entity<TranscriptModel>,
    _window: &Window,
    cx: &App,
) -> AnyElement {
    let motion = &cx.global::<AppTheme>().style.motion;
    match row {
        TranscriptRow::AssistantChunk {
            entry_id,
            chunk_ix,
            display,
            text_view,
            sealed,
            ..
        } => {
            if *sealed {
                render_markdown_block(
                    ElementId::named_usize(
                        SharedString::from(format!("bench-md-{entry_id}")),
                        *chunk_ix,
                    ),
                    display,
                    false,
                    cx,
                )
            } else {
                match text_view {
                    Some(view) => StreamingTextView::new(view)
                        .shared_code_block_highlighter(shared_empty_highlighter())
                        .motion(
                            TextViewMotion::default()
                                .with_stream_fade(motion.normal)
                                .with_stream_fade_stagger(motion.stagger_step),
                        )
                        .into_any_element(),
                    None => render_markdown_block(
                        ElementId::named_usize(
                            SharedString::from(format!("bench-stream-md-{entry_id}")),
                            *chunk_ix,
                        ),
                        display,
                        false,
                        cx,
                    ),
                }
            }
        }
        TranscriptRow::ThinkingCard {
            entry_id,
            duration,
            expanded,
            ..
        } => {
            let summary = div().child(SharedString::from(match duration {
                Some(duration) => format!(
                    "Thought for {}",
                    ui::format::thinking_duration(*duration)
                ),
                None => "Thought".to_owned(),
            }));
            Disclosure::new(ElementId::Name(format!("bench-thinking-{entry_id}").into()))
                .with_size(Size::Small)
                .expanded(*expanded)
                .summary(summary)
                .into_any_element()
        }
        TranscriptRow::ThinkingDetailChunk {
            parent_entry_id,
            chunk_ix,
            content,
            ..
        } => render_markdown_block(
            ElementId::Name(format!("bench-thinking-md-{parent_entry_id}-{chunk_ix}").into()),
            content,
            true,
            cx,
        ),
        TranscriptRow::ToolDetailChunk {
            parent_tool_id,
            chunk_ix,
            content,
            ..
        } => render_markdown_block(
            ElementId::Name(format!("bench-tool-md-{parent_tool_id}-{chunk_ix}").into()),
            content,
            false,
            cx,
        ),
        TranscriptRow::ToolCall { row, .. } => {
            let call = row.call();
            let expanded = transcript.read(cx).tool_expanded(&call.id);
            let summary = div().child(SharedString::from(format!(
                "{} {}",
                call.name,
                if expanded { "open" } else { "closed" }
            )));
            Disclosure::new(ElementId::Name(format!("bench-tool-{}", call.id).into()))
                .with_size(Size::Small)
                .expanded(expanded)
                .summary(summary)
                .into_any_element()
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
        | TranscriptRow::PromptProposal { .. }
        | TranscriptRow::StatusNotice { .. } => div().into_any_element(),
    }
}

fn scroll_target(frame: usize, frames: usize, rows: usize) -> usize {
    let middle = frames / 2;
    if frame <= middle {
        (middle - frame) * (rows - 1) / middle
    } else {
        (frame - middle) * (rows - 1) / (frames - middle - 1)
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
    last_step: u8,
    expand_samples: Vec<f64>,
    scenario: Scenario,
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
        let step = view
            .upgrade()
            .map(|view| view.read(cx).expansion_step)
            .unwrap_or(0);
        let (finished, should_advance, frame, frames) = {
            let mut state = state.borrow_mut();
            let delta = now.duration_since(state.last).as_secs_f64() * 1000.0;
            state.last = now;
            if step != state.last_step {
                state.expand_samples.push(delta);
                state.last_step = step;
            }
            let finished = if state.first_frame_ms.is_none() {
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
                        state.expand_samples.clone(),
                    )
                })
            };
            let should_advance = state.scenario == Scenario::Stream || state.warmup == 0;
            (finished, should_advance, state.recorded, state.frames)
        };
        if let Some((recorded, first_frame_ms, percentiles, check, expand_samples)) = finished {
            let budget =
                BudgetResult::check(percentiles, FRAME_P95_BUDGET_MS, FRAME_P99_BUDGET_MS);
            let expected_samples = match state.borrow().scenario {
                Scenario::Stream => 0,
                Scenario::Expand => 2,
                Scenario::Million => 6,
            };
            let expand_ok = expand_samples.len() == expected_samples
                && expand_samples.iter().all(|sample| *sample <= FRAME_P95_BUDGET_MS);
            let success = budget.passed && expand_ok && first_frame_ms <= FIRST_FRAME_BUDGET_MS;
            let rows = view
                .upgrade()
                .map(|view| view.read(cx).transcript.read(cx).rows().len())
                .unwrap_or_default();
            let expand = expand_samples
                .iter()
                .map(|sample| format!("{sample:.3}"))
                .collect::<Vec<_>>()
                .join(",");
            println!(
                "chat-real-window frames={recorded} rows={rows} flushes={} first={first_frame_ms:.3}ms frame_p50={:.3}ms frame_p95={:.3}ms frame_p99={:.3}ms frame_max={:.3}ms expand=[{expand}] budget={}",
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
        if should_advance {
            upgraded.update(cx, |view, cx| view.advance(frame, frames, cx));
        }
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
                duration_ms: None,
            });
            events.push(AgentEvent::Thinking {
                block_id: thinking_id,
                delta: None,
                content: None,
                done: true,
                duration_ms: None,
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
    let mut scenario = Scenario::Stream;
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
            "--scenario" => {
                scenario = match arguments.next().as_deref() {
                    Some("expand") => Scenario::Expand,
                    Some("million") => Scenario::Million,
                    _ => Scenario::Stream,
                };
            }
            "--bench" => bench = true,
            "--check-budget" => {
                bench = true;
                check = true;
            }
            _ => {}
        }
    }
    let events = Arc::new(if scenario == Scenario::Stream {
        stream_events(chars, rate)
    } else {
        Vec::new()
    });
    if frames == 0 {
        frames = match scenario {
            Scenario::Stream => events.len() + 30,
            Scenario::Expand => 40,
            Scenario::Million => 127,
        };
    }
    assert!(scenario != Scenario::Million || frames >= 9, "million needs at least 9 frames");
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
                let mut view = BenchView {
                    transcript,
                    scenario,
                    events: events.clone(),
                    next_event: 0,
                    expansion_step: 0,
                    thinking_entry: None,
                    tool_id: None,
                };
                let chars = if scenario == Scenario::Stream {
                    chars
                } else {
                    view.seed_expand_scenario(cx)
                };
                if bench {
                    println!("chat-bench chars={chars} rate={rate} frames={frames}");
                }
                cx.new(|_| view)
            });
            cx.spawn(async move |cx| {
                let Ok((handle, view)) = opened.await else {
                    logging::error!("failed to open benchmark window");
                    std::process::exit(1);
                };
                let state = Rc::new(RefCell::new(BenchState {
                    frames,
                    recorded: 0,
                    warmup: 5,
                    started,
                    last: started,
                    first_frame_ms: None,
                    timer: FrameTimer::new(frames),
                    check,
                    last_step: 0,
                    expand_samples: Vec::new(),
                    scenario,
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

    use super::{scroll_target, stream_chunks, stream_events};

    #[test]
    fn scrolls_from_the_tail_to_the_first_row_and_back() {
        let targets = (0..5).map(|frame| scroll_target(frame, 5, 101)).collect::<Vec<_>>();
        assert_eq!(targets, [100, 50, 0, 50, 100]);
    }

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
