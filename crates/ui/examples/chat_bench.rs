use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use gpui_kit::base::v_flex;
use gpui_kit::component::label::Label;
use gpui_kit::component::text::{TextView, TextViewState};
use gpui_kit::*;
use ui::perf::{BudgetResult, FrameTimer};

struct BenchView {
    text: Entity<TextViewState>,
    pending: Rc<RefCell<String>>,
    work: Rc<RefCell<Vec<f64>>>,
}

impl Render for BenchView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let started = Instant::now();
        let element = v_flex()
            .size_full()
            .p_4()
            .child(Label::new("chat benchmark").text_xs())
            .child(TextView::new(&self.text).flex_1().min_h_0())
            .into_any_element();
        self.work
            .borrow_mut()
            .push(started.elapsed().as_secs_f64() * 1000.0);
        element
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
    work: Rc<RefCell<Vec<f64>>>,
    passed: Arc<AtomicBool>,
}

fn schedule_frame(
    window: &mut Window,
    _cx: &mut App,
    state: Rc<RefCell<BenchState>>,
    view: WeakEntity<BenchView>,
    rate: usize,
) {
    window.on_next_frame(move |window, cx| {
        if let Some(view) = view.upgrade() {
            view.update(cx, |view, cx| {
                let mut pending = view.pending.borrow_mut();
                if !pending.is_empty() {
                    let end = pending
                        .char_indices()
                        .nth(rate)
                        .map(|(index, _)| index)
                        .unwrap_or(pending.len());
                    let chunk = pending[..end].to_owned();
                    pending.drain(..end);
                    let keep = chunk
                        .char_indices()
                        .rev()
                        .nth(1_000)
                        .map(|(index, _)| index)
                        .unwrap_or(0);
                    view.text.update(cx, |text, cx| {
                        text.set_text(&chunk[keep..], cx);
                    });
                }
                cx.notify();
            });
        }
        let (done, passed) = {
            let mut state = state.borrow_mut();
            let now = Instant::now();
            let delta = now.duration_since(state.last).as_secs_f64() * 1000.0;
            state.last = now;
            if state.first_frame_ms.is_none() {
                state.first_frame_ms = Some(state.started.elapsed().as_secs_f64() * 1000.0);
                state.last = now;
                (false, state.passed.clone())
            } else if state.warmup > 0 {
                state.warmup -= 1;
                (false, state.passed.clone())
            } else {
                state.timer.record(delta);
                state.recorded += 1;
                (state.recorded >= state.frames, state.passed.clone())
            }
        };
        if done {
            let state = state.borrow();
            let percentiles = state.timer.percentiles();
            let work = state.work.borrow().clone();
            let mut work_timer = FrameTimer::new(work.len().max(1));
            for value in &work {
                work_timer.record(*value);
            }
            let work_percentiles = work_timer.percentiles();
            let budget = BudgetResult::check(work_percentiles, 16.7, 33.0);
            let first = state.first_frame_ms.unwrap_or_default();
            let success = budget.passed && first <= 300.0;
            passed.store(success, Ordering::Relaxed);
            println!(
                "chat-real-window frames={} first={:.3}ms render_p95={:.3}ms render_p99={:.3}ms frame_p95={:.3}ms frame_p99={:.3}ms",
                state.recorded,
                first,
                work_percentiles.p95_ms,
                work_percentiles.p99_ms,
                percentiles.p95_ms,
                percentiles.p99_ms
            );
            cx.quit();
            return;
        }
        schedule_frame(window, cx, state, view, rate);
    });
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
                    .unwrap_or(chars)
            }
            "--rate" => {
                rate = arguments
                    .next()
                    .and_then(|value| value.parse().ok())
                    .unwrap_or(rate)
            }
            "--frames" => {
                frames = arguments
                    .next()
                    .and_then(|value| value.parse().ok())
                    .unwrap_or(frames)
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
    let content = "长".repeat(chars);
    let passed = Arc::new(AtomicBool::new(false));
    let passed_for_window = Arc::clone(&passed);
    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        cx.activate(true);
        let pending = Rc::new(RefCell::new(content));
        let pending_for_view = Rc::clone(&pending);
        let passed = Arc::clone(&passed_for_window);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                point(px(0.0), px(0.0)),
                size(px(1280.0), px(800.0)),
            ))),
            ..WindowOptions::default()
        };
        let opened = gpui_kit::open_window(options, cx, move |window, cx| {
            let text = cx.new(|cx| TextViewState::markdown("", cx));
            let _ = window;
            cx.new(|_| BenchView {
                text,
                pending: pending_for_view,
                work: Rc::new(RefCell::new(Vec::new())),
            })
        });
        let started = Instant::now();
        let Ok((handle, view)) = opened else {
            logging::error!("failed to open benchmark window");
            cx.quit();
            return;
        };
        let work = view.read(cx).work.clone();
        let state = Rc::new(RefCell::new(BenchState {
            frames,
            recorded: 0,
            warmup: 5,
            started,
            last: started,
            first_frame_ms: None,
            timer: FrameTimer::new(frames),
            work,
            passed,
        }));
        let weak = view.downgrade();
        if let Err(error) = handle.update(cx, |_, window, cx| {
            schedule_frame(window, cx, state, weak, rate);
        }) {
            logging::error!(reason = ?error, "benchmark window unavailable");
            cx.quit();
        }
    });
    if bench {
        println!("chat-real-window chars={chars} rate={rate}");
    }
    let _ = (&passed, check);
}
