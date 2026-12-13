use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use app::AgentEvent;
use gpui_kit::base::text::{TextView as StreamingTextView, TextViewMotion};
use gpui_kit::base::v_flex;
use gpui_kit::component::message_scroller::MessageScroller;
use gpui_kit::component::text::TextView;
use gpui_kit::*;
use ui::agent::{TranscriptModel, TranscriptRow};
use ui::perf::{BudgetResult, FrameTimer, WorkloadCounters};

const WINDOW_WIDTH: f32 = 1280.0;
const WINDOW_HEIGHT: f32 = 800.0;
const STREAM_BLOCK_ID: &str = "bench-stream";
const FIRST_FRAME_BUDGET_MS: f64 = 300.0;
const FRAME_P95_BUDGET_MS: f64 = 16.7;
const FRAME_P99_BUDGET_MS: f64 = 33.0;
const STREAM_FADE: Duration = Duration::from_millis(280);
const STREAM_FADE_STAGGER: Duration = Duration::from_millis(10);

struct BenchView {
    transcript: Entity<TranscriptModel>,
    chunks: Arc<Vec<String>>,
    next_chunk: usize,
    completed: bool,
}

impl BenchView {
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
                div().child(transcript_row(&row)).into_any_element()
            },
        )
        .scrollbar(true)
        .flex_1()
        .min_h_0();
        v_flex().size_full().min_h_0().child(rows)
    }
}

fn transcript_row(row: &TranscriptRow) -> AnyElement {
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
        TranscriptRow::Welcome
        | TranscriptRow::UserMessage { .. }
        | TranscriptRow::ThinkingCard { .. }
        | TranscriptRow::ToolCall { .. }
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
    if frames == 0 {
        frames = chars.div_ceil(rate.max(1)) + 30;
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
            cx.activate(true);
            let counters = counters_for_window.clone();
            let started = Instant::now();
            let opened = gpui_kit::open_window(options, cx, move |_, cx| {
                let transcript = cx.new(|cx| TranscriptModel::new(counters.clone(), cx));
                cx.new(|_| BenchView {
                    transcript,
                    chunks: chunks.clone(),
                    next_chunk: 0,
                    completed: false,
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
