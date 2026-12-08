use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use gpui_kit::base::v_flex;
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::label::Label;
use gpui_kit::*;
use ui::bench_fixtures::build_dense_canvas_fixture;
use ui::perf::{BudgetResult, FrameTimer};

struct BenchView {
    nodes: Vec<(f32, f32, SharedString)>,
    edge_count: usize,
    work: Rc<RefCell<Vec<f64>>>,
}

impl Render for BenchView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let started = Instant::now();
        let element = self.render_canvas(cx);
        self.work
            .borrow_mut()
            .push(started.elapsed().as_secs_f64() * 1000.0);
        element
    }
}

impl BenchView {
    fn render_canvas(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let mut canvas = div().relative().size_full().overflow_hidden();
        for (x, y, label) in &self.nodes {
            if *x < -220.0 || *x > 1280.0 || *y < -96.0 || *y > 800.0 {
                continue;
            }
            canvas = canvas.child(
                v_flex()
                    .absolute()
                    .left(px(*x))
                    .top(px(*y))
                    .w(px(220.0))
                    .h(px(96.0))
                    .p_2()
                    .rounded(cx.theme().radius)
                    .bg(cx.theme().popover)
                    .border_1()
                    .border_color(cx.theme().border)
                    .child(Label::new(label.clone()).text_xs()),
            );
        }
        for index in 0..self.edge_count {
            let x = (index % 97) as f32 * 80.0;
            let y = ((index / 97) % 73) as f32 * 60.0;
            if x > 1280.0 || y > 800.0 {
                continue;
            }
            canvas = canvas.child(
                div()
                    .absolute()
                    .left(px(x))
                    .top(px(y))
                    .w(px(64.0))
                    .h(px(1.0))
                    .bg(cx.theme().border),
            );
        }
        canvas.into_any_element()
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
) {
    window.on_next_frame(move |window, cx| {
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
            let success = budget.passed && first <= 500.0;
            passed.store(success, Ordering::Relaxed);
            println!(
                "canvas-real-window frames={} first={:.3}ms render_p95={:.3}ms render_p99={:.3}ms frame_p95={:.3}ms frame_p99={:.3}ms",
                state.recorded,
                first,
                work_percentiles.p95_ms,
                work_percentiles.p99_ms,
                percentiles.p95_ms,
                percentiles.p99_ms
            );
            std::process::exit(if success { 0 } else { 1 });
        }
        if let Some(view) = view.upgrade() {
            view.update(cx, |_, cx| cx.notify());
        }
        schedule_frame(window, cx, state, view);
    });
}

fn main() {
    let mut nodes = 1000usize;
    let mut edges = 3000usize;
    let mut frames = 60usize;
    let mut bench = false;
    let mut check = false;
    let mut arguments = std::env::args().skip(1);
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--nodes" => {
                nodes = arguments
                    .next()
                    .and_then(|value| value.parse().ok())
                    .unwrap_or(nodes)
            }
            "--edges" => {
                edges = arguments
                    .next()
                    .and_then(|value| value.parse().ok())
                    .unwrap_or(edges)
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
    let document = build_dense_canvas_fixture(nodes, edges, 0.10);
    let positions = document
        .nodes()
        .iter()
        .map(|node| {
            let position = node.position();
            (
                position
                    .map(|point| point.x() as f32 * 0.2)
                    .unwrap_or_default(),
                position
                    .map(|point| point.y() as f32 * 0.2)
                    .unwrap_or_default(),
                SharedString::from(
                    node.data()
                        .and_then(|data| data.get("label"))
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("node")
                        .to_owned(),
                ),
            )
        })
        .collect::<Vec<_>>();
    let passed = Arc::new(AtomicBool::new(false));
    let passed_for_window = Arc::clone(&passed);
    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        cx.activate(true);
        let passed = Arc::clone(&passed_for_window);
        let opened = gpui_kit::open_window(WindowOptions::default(), cx, move |_, cx| {
            cx.new(|_| BenchView {
                nodes: positions,
                edge_count: edges,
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
            schedule_frame(window, cx, state, weak);
        }) {
            logging::error!(reason = ?error, "benchmark window unavailable");
            cx.quit();
        }
    });
    if bench {
        println!("canvas-real-window nodes={nodes} edges={edges}");
    }
    let _ = (&passed, check);
}
