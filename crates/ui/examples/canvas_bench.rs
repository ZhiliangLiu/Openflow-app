use std::cell::RefCell;
use std::cmp::Ordering;
use std::path::Path;
use std::rc::Rc;
use std::time::Instant;

use app::test_support::TestAppHarness;
use app::{
    AppError, AppHandle, CanvasDocument, CreativeDefaults, NewSemanticProject, NodeId, NodeLayout,
    Point, ProjectLocation, SemanticCanvasView, Viewport, WorkspacePath,
};
use gpui_kit::*;
use theme::{ThemePreference, ThemeRegistry};
use ui::bench_fixtures::{
    DENSE_COLUMN_SPACING, DENSE_GRID_COLUMNS, DENSE_ROW_SPACING, DenseSemanticFixture,
    build_dense_semantic_fixture,
};
use ui::canvas::nodes::semantic::SemanticCanvasPanel;
use ui::perf::{BudgetResult, FrameTimer};
use ui::state::AppState;

const WINDOW_WIDTH: f32 = 1280.0;
const WINDOW_HEIGHT: f32 = 800.0;
const FIRST_FRAME_BUDGET_MS: f64 = 500.0;
const FRAME_P95_BUDGET_MS: f64 = 16.7;
const FRAME_P99_BUDGET_MS: f64 = 33.0;
const HUB_IDENTIFIER: &str = "first-hub";
const HUB_CONSUMERS: usize = 100;
const HUB_CONSUMER_COLUMNS: usize = 10;
const HUB_COLUMN_SPACING: f64 = 400.0;
const HUB_ROW_SPACING: f64 = 260.0;
const HUB_GRIP_X: f32 = 140.0;
const HUB_GRIP_Y: f32 = 16.0;
const HUB_PROBE_STEP: usize = 1;
const HUB_PRESS_STEP: usize = 2;
const HUB_TRAVEL_STEPS: usize = 20;
const HUB_STEP_X_PX: f32 = 4.0;
const HUB_STEP_Y_PX: f32 = 2.0;

struct BenchView {
    canvas: Entity<SemanticCanvasPanel>,
}

impl Render for BenchView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.canvas.clone())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BudgetVerdict {
    Pass,
    Fail,
    SkippedSoftware,
}

impl BudgetVerdict {
    fn new(software: bool, passed: bool) -> Self {
        if software {
            Self::SkippedSoftware
        } else if passed {
            Self::Pass
        } else {
            Self::Fail
        }
    }

    fn slug(self) -> &'static str {
        match self {
            Self::Pass => "pass",
            Self::Fail => "fail",
            Self::SkippedSoftware => "skipped-software",
        }
    }

    fn failed(self) -> bool {
        match self {
            Self::Pass | Self::SkippedSoftware => false,
            Self::Fail => true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BenchMode {
    Static,
    Pan,
    Zoom,
    Drag,
    DragHub,
    Fit,
    SelectAll,
}

impl BenchMode {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "static" => Some(Self::Static),
            "pan" => Some(Self::Pan),
            "zoom" => Some(Self::Zoom),
            "drag" => Some(Self::Drag),
            "drag-hub" => Some(Self::DragHub),
            "fit" => Some(Self::Fit),
            "select-all" => Some(Self::SelectAll),
            _ => None,
        }
    }

    fn slug(self) -> &'static str {
        match self {
            Self::Static => "static",
            Self::Pan => "pan",
            Self::Zoom => "zoom",
            Self::Drag => "drag",
            Self::DragHub => "drag-hub",
            Self::Fit => "fit",
            Self::SelectAll => "select-all",
        }
    }
}

struct BenchState {
    frames: usize,
    requested_edges: usize,
    mode: BenchMode,
    base_zoom: f32,
    step: usize,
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
    canvas: Entity<SemanticCanvasPanel>,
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
            let finished_mode = state.borrow().mode;
            if finished_mode == BenchMode::DragHub && !release_hub(&canvas, window, cx) {
                fail_hub_drag("the drag was cancelled, so the frames do not measure a drag");
            }
            let budget =
                BudgetResult::check(percentiles, FRAME_P95_BUDGET_MS, FRAME_P99_BUDGET_MS);
            let passed = budget.passed && first_frame_ms <= FIRST_FRAME_BUDGET_MS;
            let gpu_specs = window.gpu_specs();
            let software = gpu_specs
                .as_ref()
                .is_some_and(|specs| specs.is_software_emulated);
            let verdict = BudgetVerdict::new(software, passed);
            let renderer = match &gpu_specs {
                Some(specs) => format!(
                    "{} device={:?}",
                    renderer_kind(specs.is_software_emulated),
                    specs.device_name
                ),
                None => "unknown".to_owned(),
            };
            let projection = canvas.read(cx).projection();
            let (requested_edges, mode, base_zoom) = {
                let state = state.borrow();
                (state.requested_edges, state.mode, state.base_zoom)
            };
            let projected_edges = projection.lines().len();
            println!(
                "canvas-real-window mode={} zoom={base_zoom:.3} frames={recorded} nodes={} edges={projected_edges} requested_edges={requested_edges} renderer={renderer} first={first_frame_ms:.3}ms frame_p50={:.3}ms frame_p95={:.3}ms frame_p99={:.3}ms frame_max={:.3}ms budget={} first_budget={FIRST_FRAME_BUDGET_MS:.1}ms p95_budget={FRAME_P95_BUDGET_MS:.1}ms p99_budget={FRAME_P99_BUDGET_MS:.1}ms",
                mode.slug(),
                projection.cards().len(),
                percentiles.p50_ms,
                percentiles.p95_ms,
                percentiles.p99_ms,
                percentiles.max_ms,
                verdict.slug(),
            );
            let projection_mismatch = projected_edges != requested_edges;
            if projection_mismatch {
                println!(
                    "canvas-bench note=\"projected edges do not match requested edges\" requested_edges={requested_edges} projected_edges={projected_edges}"
                );
            }
            if software {
                println!(
                    "canvas-bench renderer=software note=\"frame budget checks are not enforced on a software renderer; run --check-budget on a hardware renderer\" p95_budget={FRAME_P95_BUDGET_MS:.1}ms p99_budget={FRAME_P99_BUDGET_MS:.1}ms"
                );
            }
            let enforce = check && !software;
            std::process::exit(if (enforce && verdict.failed()) || (check && projection_mismatch) {
                1
            } else {
                0
            });
        }
        let (mode, step, base_zoom) = {
            let mut state = state.borrow_mut();
            let step = state.step;
            state.step += 1;
            (state.mode, step, state.base_zoom)
        };
        apply_mode_step(mode, step, base_zoom, &canvas, window, cx);
        schedule_frame(window, cx, state, canvas);
    });
}

fn apply_mode_step(
    mode: BenchMode,
    step: usize,
    base_zoom: f32,
    canvas: &Entity<SemanticCanvasPanel>,
    window: &mut Window,
    cx: &mut App,
) {
    match mode {
        BenchMode::Static => {
            canvas.update(cx, |_, cx| cx.notify());
        }
        BenchMode::Pan => {
            let direction = if (step / 30).is_multiple_of(2) {
                1.0
            } else {
                -1.0
            };
            canvas.update(cx, |panel, cx| {
                panel.pan_viewport(12.0 * direction, 6.0 * direction, cx);
            });
        }
        BenchMode::Zoom => {
            let phase = (step % 60) as f32 / 60.0;
            let wave = (phase * std::f32::consts::TAU).sin();
            let target_zoom = (base_zoom * (1.0 + 0.35 * wave)).clamp(0.2, 8.0);
            canvas.update(cx, |panel, cx| {
                panel.set_zoom(target_zoom, cx);
            });
        }
        BenchMode::DragHub => dispatch_hub_drag(step, canvas, window, cx),
        BenchMode::Drag => {
            let direction = if (step / 20).is_multiple_of(2) {
                1.0
            } else {
                -1.0
            };
            canvas.update(cx, |panel, cx| {
                panel.preview_drag_first_node(8.0 * direction, 4.0 * direction, cx);
            });
        }
        BenchMode::Fit => {
            if step.is_multiple_of(2) {
                canvas.update(cx, |panel, cx| {
                    panel.set_zoom((base_zoom * 1.5).clamp(0.2, 8.0), cx);
                });
            } else {
                canvas.read(cx).fit_to_view(window);
                canvas.update(cx, |_, cx| cx.notify());
            }
        }
        BenchMode::SelectAll => {
            if step.is_multiple_of(2) {
                canvas.update(cx, |panel, cx| {
                    panel.select_all(cx);
                });
            } else {
                canvas.update(cx, |panel, cx| {
                    panel.clear_selection(cx);
                });
            }
        }
    }
}

fn dispatch_hub_drag(
    step: usize,
    canvas: &Entity<SemanticCanvasPanel>,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(position) = hub_pointer(hub_travel_offset(step), canvas, cx) else {
        fail_hub_drag("the hub card is not on the canvas");
    };
    if step == HUB_PROBE_STEP {
        probe_hub(position, canvas, window, cx);
    }
    match step.cmp(&HUB_PRESS_STEP) {
        Ordering::Less => {}
        Ordering::Equal => press_hub(position, window, cx),
        Ordering::Greater => move_hub(position, window, cx),
    }
}

fn probe_hub(
    position: gpui_kit::Point<Pixels>,
    canvas: &Entity<SemanticCanvasPanel>,
    window: &mut Window,
    cx: &mut App,
) {
    if !Bounds::new(point(px(0.0), px(0.0)), window.viewport_size()).contains(&position) {
        fail_hub_drag("the hub card is outside the window, use a smaller --zoom");
    }
    press_hub(position, window, cx);
    lift_pointer(position, window, cx);
    let selected = canvas.read(cx).selected_node_ids();
    if !selected.iter().any(|id| id.as_str() == HUB_IDENTIFIER) {
        fail_hub_drag("a press does not reach the hub card, so no drag can start");
    }
    canvas.update(cx, |panel, cx| panel.clear_selection(cx));
}

fn fail_hub_drag(reason: &str) -> ! {
    eprintln!("canvas-bench drag-hub failed: {reason}");
    std::process::exit(1);
}

fn press_hub(position: gpui_kit::Point<Pixels>, window: &mut Window, cx: &mut App) {
    window.dispatch_event(
        PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position,
            click_count: 1,
            ..MouseDownEvent::default()
        }),
        cx,
    );
}

fn move_hub(position: gpui_kit::Point<Pixels>, window: &mut Window, cx: &mut App) {
    window.dispatch_event(
        PlatformInput::MouseMove(MouseMoveEvent {
            position,
            pressed_button: Some(MouseButton::Left),
            modifiers: Modifiers::default(),
        }),
        cx,
    );
}

fn lift_pointer(position: gpui_kit::Point<Pixels>, window: &mut Window, cx: &mut App) {
    window.dispatch_event(
        PlatformInput::MouseUp(MouseUpEvent {
            button: MouseButton::Left,
            position,
            click_count: 1,
            ..MouseUpEvent::default()
        }),
        cx,
    );
}

fn release_hub(canvas: &Entity<SemanticCanvasPanel>, window: &mut Window, cx: &mut App) -> bool {
    let start = hub_position(canvas, cx);
    let full_travel = hub_travel_offset(HUB_PRESS_STEP + HUB_TRAVEL_STEPS);
    let Some(position) = hub_pointer(full_travel, canvas, cx) else {
        return false;
    };
    lift_pointer(position, window, cx);
    hub_position(canvas, cx) != start
}

fn hub_position(canvas: &Entity<SemanticCanvasPanel>, cx: &App) -> Option<Point> {
    canvas
        .read(cx)
        .projection()
        .cards()
        .iter()
        .find(|card| card.id().as_str() == HUB_IDENTIFIER)
        .map(|card| card.position())
}

fn hub_pointer(
    offset: gpui_kit::Point<Pixels>,
    canvas: &Entity<SemanticCanvasPanel>,
    cx: &App,
) -> Option<gpui_kit::Point<Pixels>> {
    let start = hub_position(canvas, cx)?;
    let viewport = canvas.read(cx).viewport();
    let world_x = start.x() as f32 + HUB_GRIP_X;
    let world_y = start.y() as f32 + HUB_GRIP_Y;
    let grip = point(
        px(world_x * viewport.zoom + viewport.offset.x),
        px(world_y * viewport.zoom + viewport.offset.y),
    );
    Some(grip + offset)
}

fn hub_travel_offset(step: usize) -> gpui_kit::Point<Pixels> {
    let travel = hub_travel(step) as f32;
    point(px(travel * HUB_STEP_X_PX), px(travel * HUB_STEP_Y_PX))
}

fn hub_travel(step: usize) -> usize {
    if step <= HUB_PRESS_STEP {
        return 0;
    }
    let period = HUB_TRAVEL_STEPS * 2 - 2;
    let phase = (step - HUB_PRESS_STEP - 1) % period;
    if phase < HUB_TRAVEL_STEPS {
        phase + 1
    } else {
        period + 1 - phase
    }
}

fn resolve_zoom(nodes: usize, requested_zoom: Option<f64>, spread: bool) -> f64 {
    match requested_zoom {
        Some(zoom) if zoom.is_finite() => zoom.clamp(0.2, 8.0),
        _ => grid_zoom(nodes, spread),
    }
}

fn fit_zoom(width: f64, height: f64) -> f64 {
    if width <= 0.0 || height <= 0.0 {
        return 1.0;
    }
    (f64::from(WINDOW_WIDTH) / width)
        .min(f64::from(WINDOW_HEIGHT) / height)
        .clamp(0.2, 1.0)
}

fn renderer_kind(software: bool) -> &'static str {
    if software { "software" } else { "hardware" }
}

async fn write_fixture(handle: &AppHandle, path: &str, text: &str) -> Result<(), AppError> {
    let path = WorkspacePath::parse(path)?;
    handle.write_project_file(&path, text, None).await?;
    Ok(())
}

fn build_fixture(
    mode: BenchMode,
    nodes: usize,
    edges: usize,
) -> Result<DenseSemanticFixture, AppError> {
    match mode {
        BenchMode::DragHub => add_hub(build_dense_semantic_fixture(
            nodes,
            edges.saturating_sub(HUB_CONSUMERS),
        )?),
        BenchMode::Static
        | BenchMode::Pan
        | BenchMode::Zoom
        | BenchMode::Drag
        | BenchMode::Fit
        | BenchMode::SelectAll => build_dense_semantic_fixture(nodes, edges),
    }
}

fn add_hub(mut fixture: DenseSemanticFixture) -> Result<DenseSemanticFixture, AppError> {
    let top = fixture
        .canvas
        .layouts()
        .iter()
        .map(|layout| layout.position().y())
        .fold(0.0, f64::max)
        + HUB_ROW_SPACING * 2.0;
    let rows = HUB_CONSUMERS.div_ceil(HUB_CONSUMER_COLUMNS);
    let mut layouts = vec![card_layout(
        HUB_IDENTIFIER,
        0.0,
        top + HUB_ROW_SPACING * (rows - 1) as f64 / 2.0,
    )?];
    layouts.extend(
        fixture
            .canvas
            .layouts()
            .iter()
            .map(|layout| layout.as_ref().clone()),
    );
    fixture.files.push(image_card_file(HUB_IDENTIFIER, ""));
    let reference = format!("    <ref role=\"reference-image\" target=\"{HUB_IDENTIFIER}\" />\n");
    for index in 0..HUB_CONSUMERS {
        let identifier = format!("hub-consumer{index}");
        let column = index % HUB_CONSUMER_COLUMNS;
        let row = index / HUB_CONSUMER_COLUMNS;
        layouts.push(card_layout(
            &identifier,
            (column + 1) as f64 * HUB_COLUMN_SPACING,
            top + row as f64 * HUB_ROW_SPACING,
        )?);
        fixture.files.push(image_card_file(&identifier, &reference));
    }
    fixture.canvas = fixture.canvas.with_layout(layouts).map_err(AppError::from)?;
    fixture.generation_nodes += HUB_CONSUMERS + 1;
    fixture.lines += HUB_CONSUMERS;
    Ok(fixture)
}

fn card_layout(identifier: &str, x: f64, y: f64) -> Result<NodeLayout, AppError> {
    let position = Point::new(x, y).map_err(AppError::from)?;
    let id = NodeId::parse(identifier).map_err(AppError::from)?;
    Ok(NodeLayout::new(id, position))
}

fn image_card_file(identifier: &str, references: &str) -> (String, String) {
    (
        format!("canvases/main/nodes/{identifier}.xml"),
        format!(
            "<image-gen id=\"{identifier}\" name=\"{identifier}\">\n  <params model=\"poster-preview\" provider=\"studio\" />\n  <inputs>\n{references}  </inputs>\n  <prompt>benchmark {identifier}</prompt>\n</image-gen>\n"
        ),
    )
}

async fn prepare_project(
    handle: &AppHandle,
    directory: &Path,
    mode: BenchMode,
    nodes: usize,
    edges: usize,
    requested_zoom: Option<f64>,
    spread: bool,
) -> Result<(SemanticCanvasView, f64), AppError> {
    handle
        .create_semantic_project(
            NewSemanticProject::new(directory.to_path_buf(), "Canvas Bench")
                .with_creative_defaults(CreativeDefaults::default()),
        )
        .await?;
    let fixture = build_fixture(mode, nodes, edges)?;
    for (path, text) in &fixture.files {
        write_fixture(handle, path, text).await?;
    }
    let canvas = if spread {
        spread_canvas(&fixture.canvas)?
    } else {
        fixture.canvas
    };
    let canvas_bytes = canvas.to_bytes().map_err(AppError::from)?;
    let canvas_text = String::from_utf8(canvas_bytes).map_err(|error| {
        AppError::builder(app::ErrorCode::from_static("app.io"))
            .source(error)
            .build()
    })?;
    let canvas_path = WorkspacePath::parse("canvases/main/canvas.json")?;
    let canvas_revision = handle.semantic_source_revision(&canvas_path)?;
    handle
        .write_project_file(&canvas_path, &canvas_text, canvas_revision)
        .await?;
    handle
        .open_semantic_project(ProjectLocation::new(directory.to_path_buf()))
        .await?;
    handle.refresh_semantic_snapshot().await?;
    let path = WorkspacePath::parse("canvases/main/canvas.json")?;
    let zoom = resolve_zoom(nodes, requested_zoom, spread);
    let viewport = Viewport::new(0.0, 0.0, zoom)?;
    handle
        .set_semantic_canvas_viewport(path.clone(), viewport)
        .await?;
    let view = handle.open_semantic_canvas(&path).await?;
    Ok((view, zoom))
}

fn grid_zoom(nodes: usize, spread: bool) -> f64 {
    let rows = nodes.div_ceil(DENSE_GRID_COLUMNS).max(1);
    let spacing = if spread { 2.0 } else { 1.0 };
    fit_zoom(
        DENSE_GRID_COLUMNS as f64 * DENSE_COLUMN_SPACING * spacing,
        rows as f64 * DENSE_ROW_SPACING * spacing,
    )
}

fn spread_canvas(canvas: &CanvasDocument) -> Result<CanvasDocument, AppError> {
    let nodes = canvas
        .nodes()
        .iter()
        .map(|node| {
            let position = node.position();
            Point::new(position.x() * 2.0, position.y() * 2.0)
                .map(|position| node.as_ref().clone().with_position(position))
                .map_err(AppError::from)
        })
        .collect::<Result<Vec<_>, _>>()?;
    canvas.clone().with_nodes(nodes).map_err(AppError::from)
}

fn main() {
    let mut nodes = 1000usize;
    let mut edges = 3000usize;
    let mut frames = 60usize;
    let mut mode = BenchMode::Static;
    let mut requested_zoom: Option<f64> = None;
    let mut bench = false;
    let mut check = false;
    let mut perf_logs = false;
    let mut spread = false;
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
            "--mode" => {
                let Some(value) = arguments.next() else {
                    eprintln!("canvas-bench missing value for --mode");
                    std::process::exit(1);
                };
                match BenchMode::parse(&value) {
                    Some(parsed) => mode = parsed,
                    None => {
                        eprintln!(
                            "canvas-bench invalid --mode value: {value} (expected static|pan|zoom|drag|drag-hub|fit|select-all)"
                        );
                        std::process::exit(1);
                    }
                }
            }
            "--zoom" => {
                let Some(value) = arguments.next() else {
                    eprintln!("canvas-bench missing value for --zoom");
                    std::process::exit(1);
                };
                match value.parse::<f64>() {
                    Ok(parsed) if parsed.is_finite() && parsed > 0.0 => {
                        requested_zoom = Some(parsed);
                    }
                    _ => {
                        eprintln!("canvas-bench invalid --zoom value: {value}");
                        std::process::exit(1);
                    }
                }
            }
            "--bench" => bench = true,
            "--perf-logs" => perf_logs = true,
            "--spread" => spread = true,
            "--check-budget" => {
                bench = true;
                check = true;
            }
            _ => {}
        }
    }
    let frames = frames.max(1);
    ui::canvas::perf::set_detailed(perf_logs);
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
    let started = if perf_logs {
        runtime.block_on(TestAppHarness::start_for_snapshot("trace"))
    } else {
        runtime.block_on(TestAppHarness::start())
    };
    let harness = match started {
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
    let (view, zoom) = match runtime.block_on(prepare_project(
        &handle,
        &directory,
        mode,
        nodes,
        edges,
        requested_zoom,
        spread,
    )) {
        Ok(prepared) => prepared,
        Err(error) => {
            eprintln!("canvas-bench project preparation failed: {error:?}");
            std::process::exit(1);
        }
    };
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
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
            cx.activate(true);
            let app_state = cx.new(|cx| AppState::new(handle_for_window.clone(), cx));
            let started = Instant::now();
            let opened = gpui_kit::open_window(options, cx, move |_, cx| {
                let canvas = cx.new(|cx| SemanticCanvasPanel::from_view(app_state, view, cx));
                cx.new(|_| BenchView { canvas })
            });
            cx.spawn(async move |cx| {
                let Ok((handle, window_view)) = opened.await else {
                    logging::error!("failed to open benchmark window");
                    std::process::exit(1);
                };
                if bench {
                    println!(
                        "canvas-bench mode={} nodes={nodes} edges={edges} zoom={zoom:.3} frames={frames} perf_logs={perf_logs} spread={spread}",
                        mode.slug()
                    );
                }
                let canvas = cx.update(|cx| window_view.read(cx).canvas.clone());
                let state = Rc::new(RefCell::new(BenchState {
                    frames,
                    requested_edges: edges,
                    mode,
                    base_zoom: zoom as f32,
                    step: 0,
                    recorded: 0,
                    warmup: 5,
                    started,
                    last: started,
                    first_frame_ms: None,
                    timer: FrameTimer::new(frames),
                    check,
                }));
                let scheduled = cx.update(|cx| {
                    handle.update(cx, |_, window, cx| {
                        schedule_frame(window, cx, state, canvas);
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
    use super::{
        BenchMode, BudgetVerdict, DENSE_COLUMN_SPACING, DENSE_GRID_COLUMNS, DENSE_ROW_SPACING,
        HUB_CONSUMERS, HUB_IDENTIFIER, HUB_PRESS_STEP, HUB_TRAVEL_STEPS, build_fixture, fit_zoom,
        hub_travel, resolve_zoom,
    };

    #[test]
    fn drag_hub_moves_on_every_frame_and_never_returns_to_the_start() {
        assert_eq!(hub_travel(HUB_PRESS_STEP), 0);
        for step in HUB_PRESS_STEP + 1..HUB_PRESS_STEP + HUB_TRAVEL_STEPS * 4 {
            assert!((1..=HUB_TRAVEL_STEPS).contains(&hub_travel(step)));
            assert_eq!(hub_travel(step).abs_diff(hub_travel(step - 1)), 1);
        }
        assert_eq!(hub_travel(HUB_PRESS_STEP + HUB_TRAVEL_STEPS), HUB_TRAVEL_STEPS);
    }

    #[test]
    fn drag_hub_puts_the_hub_first_and_keeps_the_requested_edge_count() {
        let fixture = build_fixture(BenchMode::DragHub, 1000, 3000).expect("fixture");
        assert_eq!(fixture.lines, 3000);
        let first = fixture.canvas.layouts().first().expect("first layout");
        assert_eq!(first.id().as_str(), HUB_IDENTIFIER);
        let hub_reference = format!("target=\"{HUB_IDENTIFIER}\"");
        let hub_edges = fixture
            .files
            .iter()
            .map(|(_, text)| text.matches(&hub_reference).count())
            .sum::<usize>();
        assert_eq!(hub_edges, HUB_CONSUMERS);
    }

    #[test]
    fn fits_a_thousand_node_grid_into_the_window() {
        let rows = 1000usize.div_ceil(DENSE_GRID_COLUMNS);
        let zoom = fit_zoom(
            DENSE_GRID_COLUMNS as f64 * DENSE_COLUMN_SPACING,
            rows as f64 * DENSE_ROW_SPACING,
        );
        assert!((zoom - 0.2).abs() < 1e-9);
    }

    #[test]
    fn keeps_a_small_canvas_at_natural_zoom_and_rejects_a_degenerate_size() {
        assert!((fit_zoom(100.0, 100.0) - 1.0).abs() < 1e-9);
        assert!((fit_zoom(0.0, 0.0) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn software_renderers_report_the_budget_as_skipped() {
        assert_eq!(
            BudgetVerdict::new(true, true).slug(),
            "skipped-software",
            "a software renderer never reports a pass"
        );
        assert_eq!(BudgetVerdict::new(true, false).slug(), "skipped-software");
        assert!(!BudgetVerdict::new(true, false).failed());
        assert_eq!(BudgetVerdict::new(false, true).slug(), "pass");
        assert!(!BudgetVerdict::new(false, true).failed());
        assert_eq!(BudgetVerdict::new(false, false).slug(), "fail");
        assert!(BudgetVerdict::new(false, false).failed());
    }

    #[test]
    fn parses_all_interaction_modes_and_zoom_override() {
        assert_eq!(BenchMode::parse("static"), Some(BenchMode::Static));
        assert_eq!(BenchMode::parse("pan"), Some(BenchMode::Pan));
        assert_eq!(BenchMode::parse("zoom"), Some(BenchMode::Zoom));
        assert_eq!(BenchMode::parse("drag"), Some(BenchMode::Drag));
        assert_eq!(BenchMode::parse("drag-hub"), Some(BenchMode::DragHub));
        assert_eq!(BenchMode::parse("fit"), Some(BenchMode::Fit));
        assert_eq!(BenchMode::parse("select-all"), Some(BenchMode::SelectAll));
        assert_eq!(BenchMode::parse("unknown"), None);
        assert!((resolve_zoom(1000, Some(1.0), false) - 1.0).abs() < 1e-9);
        assert!((resolve_zoom(1000, Some(0.05), false) - 0.2).abs() < 1e-9);
        assert!((resolve_zoom(1000, Some(12.0), false) - 8.0).abs() < 1e-9);
        assert!((resolve_zoom(1000, None, false) - 0.2).abs() < 1e-9);
        assert!((resolve_zoom(1000, None, true) - 0.2).abs() < 1e-9);
    }
}
