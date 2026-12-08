use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use app::test_support::TestAppHarness;
use app::{
    AppError, AppHandle, CanvasCommand, CanvasId, NewConnection, NewProject, Point, Viewport,
    WorkspacePath,
};
use gpui_kit::*;
use ui::bench_fixtures::build_dense_canvas_fixture;
use ui::canvas::panel::CanvasPanel;
use ui::perf::{BudgetResult, FrameTimer, WorkloadCounters};
use ui::state::{AppState, UiPreferences};

const WINDOW_WIDTH: f32 = 1280.0;
const WINDOW_HEIGHT: f32 = 800.0;
const GRID_COLUMNS: usize = 40;
const COLUMN_SPACING: f64 = 160.0;
const ROW_SPACING: f64 = 120.0;
const IMAGE_RATIO: f64 = 0.10;
const FIRST_FRAME_BUDGET_MS: f64 = 500.0;
const FRAME_P95_BUDGET_MS: f64 = 16.7;
const FRAME_P99_BUDGET_MS: f64 = 33.0;

struct BenchView {
    canvas: Entity<CanvasPanel>,
}

impl Render for BenchView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.canvas.clone())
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
    canvas: Entity<CanvasPanel>,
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
            println!(
                "canvas-real-window frames={recorded} nodes={} edges={} first={first_frame_ms:.3}ms frame_p50={:.3}ms frame_p95={:.3}ms frame_p99={:.3}ms frame_max={:.3}ms budget={}",
                canvas.read(cx).node_count(),
                canvas.read(cx).edge_count(),
                percentiles.p50_ms,
                percentiles.p95_ms,
                percentiles.p99_ms,
                percentiles.max_ms,
                if success { "pass" } else { "fail" }
            );
            std::process::exit(if check && !success { 1 } else { 0 });
        }
        canvas.update(cx, |_, cx| cx.notify());
        schedule_frame(window, cx, state, canvas);
    });
}

fn build_canvas_commands(nodes: usize, edges: usize) -> (Vec<CanvasCommand>, f64) {
    let document = build_dense_canvas_fixture(nodes, edges, IMAGE_RATIO);
    let mut commands = Vec::new();
    for (index, node) in document.nodes().iter().enumerate() {
        let x = (index % GRID_COLUMNS) as f64 * COLUMN_SPACING;
        let y = (index / GRID_COLUMNS) as f64 * ROW_SPACING;
        let Ok(position) = Point::new(x, y) else {
            continue;
        };
        commands.push(CanvasCommand::AddNode {
            id: Some(node.id().clone()),
            node_type: node.node_type().unwrap_or("remote-textNode").to_owned(),
            position,
            data: node.data().cloned().unwrap_or_default(),
            parent: None,
        });
    }
    let mut connections = Vec::new();
    for edge in document.edges() {
        let Ok(connection) = NewConnection::new(
            edge.source().clone(),
            "output".to_owned(),
            edge.target().clone(),
            "input".to_owned(),
        ) else {
            continue;
        };
        connections.push(connection);
    }
    let rows = nodes.div_ceil(GRID_COLUMNS).max(1);
    let width = GRID_COLUMNS as f64 * COLUMN_SPACING;
    let height = rows as f64 * ROW_SPACING;
    let zoom = fit_zoom(width, height);
    commands.push(CanvasCommand::Connect { connections });
    if let Ok(viewport) = Viewport::new(0.0, 0.0, zoom) {
        commands.push(CanvasCommand::SetViewport { viewport });
    }
    (commands, zoom)
}

fn fit_zoom(width: f64, height: f64) -> f64 {
    if width <= 0.0 || height <= 0.0 {
        return 1.0;
    }
    (f64::from(WINDOW_WIDTH) / width)
        .min(f64::from(WINDOW_HEIGHT) / height)
        .clamp(0.2, 1.0)
}

async fn prepare_project(
    handle: &AppHandle,
    directory: &Path,
    nodes: usize,
    edges: usize,
) -> Result<(CanvasId, f64), AppError> {
    handle
        .create_project(NewProject::new(directory.to_path_buf()))
        .await?;
    let canvas_path = WorkspacePath::parse("画布1.json")?;
    let view = handle.open_canvas(&canvas_path).await?;
    let canvas_id = *view.id();
    let (commands, zoom) = build_canvas_commands(nodes, edges);
    handle
        .apply_canvas(&canvas_id, CanvasCommand::Batch { commands })
        .await?;
    Ok((canvas_id, zoom))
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
                    .unwrap_or(nodes);
            }
            "--edges" => {
                edges = arguments
                    .next()
                    .and_then(|value| value.parse().ok())
                    .unwrap_or(edges);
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
    let frames = frames.max(1);
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            logging::error!(reason = ?error, "benchmark runtime unavailable");
            std::process::exit(1);
        }
    };
    let harness = match runtime.block_on(TestAppHarness::start()) {
        Ok(harness) => harness,
        Err(error) => {
            logging::error!(reason = ?error, "benchmark app unavailable");
            std::process::exit(1);
        }
    };
    let handle = harness.handle();
    let directory = harness.data_directory().join("canvas-bench-project");
    if let Err(error) = std::fs::create_dir_all(&directory) {
        eprintln!("canvas-bench project directory unavailable: {error}");
        std::process::exit(1);
    }
    let (canvas_id, zoom) =
        match runtime.block_on(prepare_project(&handle, &directory, nodes, edges)) {
            Ok(prepared) => prepared,
            Err(error) => {
                eprintln!("canvas-bench project preparation failed: {error:?}");
                std::process::exit(1);
            }
        };
    let settings = runtime.block_on(handle.settings()).ok();
    let counters = Arc::new(WorkloadCounters::new());
    let handle_for_window = handle.clone();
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
            let app_state = cx.new(|cx| AppState::new(handle_for_window.clone(), cx));
            let prefs =
                cx.new(|cx| UiPreferences::new(handle_for_window.clone(), settings.clone(), cx));
            let counters = counters.clone();
            let started = Instant::now();
            let opened = gpui_kit::open_window(options, cx, move |_, cx| {
                let canvas = cx.new(|cx| {
                    CanvasPanel::new(
                        canvas_id,
                        app_state.clone(),
                        prefs.clone(),
                        counters.clone(),
                        cx,
                    )
                });
                cx.new(|_| BenchView { canvas })
            });
            let Ok((handle, view)) = opened else {
                logging::error!("failed to open benchmark window");
                std::process::exit(1);
            };
            if bench {
                println!("canvas-bench nodes={nodes} edges={edges} zoom={zoom:.3} frames={frames}");
            }
            let canvas = view.read(cx).canvas.clone();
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
            if let Err(error) = handle.update(cx, |_, window, cx| {
                schedule_frame(window, cx, state, canvas);
            }) {
                logging::error!(reason = ?error, "benchmark window unavailable");
                std::process::exit(1);
            }
        });
}

#[cfg(test)]
mod tests {
    use super::{COLUMN_SPACING, GRID_COLUMNS, ROW_SPACING, fit_zoom};

    #[test]
    fn fits_a_thousand_node_grid_into_the_window() {
        let rows = 1000usize.div_ceil(GRID_COLUMNS);
        let zoom = fit_zoom(
            GRID_COLUMNS as f64 * COLUMN_SPACING,
            rows as f64 * ROW_SPACING,
        );
        assert!((zoom - 0.2).abs() < 1e-9);
    }

    #[test]
    fn keeps_a_small_canvas_at_natural_zoom_and_rejects_a_degenerate_size() {
        assert!((fit_zoom(100.0, 100.0) - 1.0).abs() < 1e-9);
        assert!((fit_zoom(0.0, 0.0) - 1.0).abs() < 1e-9);
    }
}
