use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use app::AgentEvent;
use gpui_kit::base::text::{TextView as StreamingTextView, TextViewMotion};
use gpui_kit::base::v_flex;
use gpui_kit::component::message_scroller::MessageScroller;
use gpui_kit::component::text::TextView;
use gpui_kit::component::{Sizable as _, Size};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use theme::{ThemePreference, ThemeRegistry};
use ui::agent::{TranscriptModel, TranscriptRow};
use ui::design::Disclosure;
use ui::perf::{BudgetResult, FrameTimer, WorkloadCounters};

const WINDOW_WIDTH: f32 = 1280.0;
const WINDOW_HEIGHT: f32 = 800.0;
const STREAM_BLOCK_ID: &str = "bench-stream";
const FIRST_FRAME_BUDGET_MS: f64 = 300.0;
const FRAME_P95_BUDGET_MS: f64 = 16.7;
const FRAME_P99_BUDGET_MS: f64 = 33.0;
const STREAM_FADE: Duration = Duration::from_millis(280);
const STREAM_FADE_STAGGER: Duration = Duration::from_millis(10);
const EXPAND_TURNS: usize = 50;
const THINKING_BYTES: usize = 20 * 1_024;
const TOOL_OUTPUT_BYTES: usize = 60 * 1_024;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scenario {
    Stream,
    Expand,
}

struct BenchView {
    transcript: Entity<TranscriptModel>,
    scenario: Scenario,
    chunks: Arc<Vec<String>>,
    next_chunk: usize,
    completed: bool,
    expansion_step: u8,
    thinking_entry: Option<SharedString>,
    tool_id: Option<SharedString>,
}

impl BenchView {
    fn advance(&mut self, cx: &mut Context<Self>) {
        match self.scenario {
            Scenario::Stream => self.stream_frame(cx),
            Scenario::Expand => self.expand_frame(cx),
        }
        cx.notify();
    }

    fn stream_frame(&mut self, cx: &mut Context<Self>) {
        if let Some(delta) = self.chunks.get(self.next_chunk).cloned() {
            self.next_chunk += 1;
            self.transcript.update(cx, |model, cx| {
                model.push_stream_event(
                    AgentEvent::Text {
                        block_id: STREAM_BLOCK_ID.to_owned(),
                        delta: Some(delta),
                        content: None,
                        done: false,
                    },
                    cx,
                );
            });
        }
        if self.next_chunk >= self.chunks.len() && !self.completed {
            self.completed = true;
            self.transcript.update(cx, |model, cx| {
                model.push_stream_event(
                    AgentEvent::Text {
                        block_id: STREAM_BLOCK_ID.to_owned(),
                        delta: None,
                        content: None,
                        done: true,
                    },
                    cx,
                );
            });
        }
    }

    fn expand_frame(&mut self, cx: &mut Context<Self>) {
        match self.expansion_step {
            0 => {
                if let Some(entry) = self.thinking_entry.clone() {
                    self.transcript
                        .update(cx, |model, cx| model.toggle_thinking(entry.as_ref(), cx));
                }
                self.expansion_step = 1;
            }
            1 => {
                if let Some(id) = self.tool_id.clone() {
                    self.transcript
                        .update(cx, |model, cx| model.toggle_tool(id.as_ref(), cx));
                }
                self.expansion_step = 2;
                self.completed = true;
            }
            _ => {}
        }
    }

    fn seed_expand_scenario(&mut self, cx: &mut App) {
        for turn in 0..EXPAND_TURNS {
            self.transcript.update(cx, |model, cx| {
                model.push_stream_event(
                    AgentEvent::Text {
                        block_id: format!("bench-turn-{turn}"),
                        delta: None,
                        content: Some(format!(
                            "Turn {turn} reply with a short paragraph.\n\nSecond paragraph."
                        )),
                        done: true,
                    },
                    cx,
                );
            });
        }
        let thinking = "reasoning line\n".repeat(THINKING_BYTES / 15);
        self.transcript.update(cx, |model, cx| {
            model.push_stream_event(
                AgentEvent::Thinking {
                    block_id: "bench-thinking".to_owned(),
                    delta: None,
                    content: Some(thinking),
                    done: true,
                },
                cx,
            );
        });
        let output = "command output line\n".repeat(TOOL_OUTPUT_BYTES / 20);
        let result = format!("exit_code: 0\nsandboxed: true\nstdout:\n{output}");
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
    }
}

impl Render for BenchView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let transcript = self.transcript.clone();
        let rows = MessageScroller::new(
            "chat-bench-transcript",
            self.transcript.read(cx).scroller().clone(),
            move |index, window, cx| {
                let row = transcript.read(cx).rows().get(index).cloned();
                let Some(row) = row else {
                    return div().into_any_element();
                };
                div()
                    .child(transcript_row(&row, &transcript, window, cx))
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

fn transcript_row(
    row: &TranscriptRow,
    transcript: &Entity<TranscriptModel>,
    _window: &Window,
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
            entry_id,
            elapsed_seconds,
            expanded,
            detail,
            ..
        } => {
            let summary = div().child(SharedString::from(format!(
                "Thought for {elapsed_seconds} s"
            )));
            let disclosure =
                Disclosure::new(ElementId::Name(format!("bench-thinking-{entry_id}").into()))
                    .with_size(Size::Small)
                    .expanded(*expanded)
                    .summary(summary);
            v_flex()
                .child(disclosure)
                .when_some(detail.as_ref().filter(|_| *expanded), |column, detail| {
                    column.child(TextView::new(detail))
                })
                .into_any_element()
        }
        TranscriptRow::ToolCall { row, .. } => {
            let call = row.call();
            let expanded = transcript.read(cx).tool_expanded(&call.id);
            let summary = div().child(SharedString::from(format!(
                "{} {}",
                call.name,
                if expanded { "open" } else { "closed" }
            )));
            let disclosure =
                Disclosure::new(ElementId::Name(format!("bench-tool-{}", call.id).into()))
                    .with_size(Size::Small)
                    .expanded(expanded)
                    .summary(summary);
            v_flex()
                .child(disclosure)
                .when_some(
                    expanded.then(|| row.detail()).flatten(),
                    |column, detail| column.child(TextView::new(detail)),
                )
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
        let (finished, should_advance) = {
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
            (finished, should_advance)
        };
        if let Some((recorded, first_frame_ms, percentiles, check, expand_samples)) = finished {
            let budget =
                BudgetResult::check(percentiles, FRAME_P95_BUDGET_MS, FRAME_P99_BUDGET_MS);
            let expand_ok = expand_samples
                .iter()
                .all(|sample| *sample <= FRAME_P95_BUDGET_MS);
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
            upgraded.update(cx, |view, cx| view.advance(cx));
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
    if frames == 0 {
        frames = match scenario {
            Scenario::Stream => chars.div_ceil(rate.max(1)) + 30,
            Scenario::Expand => 40,
        };
    }
    let chunks = Arc::new(stream_chunks(chars, rate));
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
                    chunks: chunks.clone(),
                    next_chunk: 0,
                    completed: false,
                    expansion_step: 0,
                    thinking_entry: None,
                    tool_id: None,
                };
                if scenario == Scenario::Expand {
                    view.seed_expand_scenario(cx);
                }
                cx.new(|_| view)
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
    use super::stream_chunks;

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
}
