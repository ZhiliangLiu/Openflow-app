use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::time::Instant;

use app::test_support::TestAppHarness;
use app::{
    AppError, AppHandle, CanvasDocumentV2, CanvasNode, CanvasNodeData, CreativeDefaults,
    GroupContent, NewSemanticProject, NodeId, Point, ProjectLocation, SemanticCanvasView, Viewport,
    WorkspacePath,
};
use gpui_kit::*;
use theme::{ThemePreference, ThemeRegistry};
use ui::bench_fixtures::{
    DENSE_COLUMN_SPACING, DENSE_GRID_COLUMNS, DENSE_ROW_SPACING, build_dense_semantic_fixture,
};
use ui::canvas::nodes::semantic::SemanticCanvasPanel;
use ui::perf::{BudgetResult, FrameTimer};
use ui::state::AppState;

const WINDOW_WIDTH: f32 = 1280.0;
const WINDOW_HEIGHT: f32 = 800.0;
const FIRST_FRAME_BUDGET_MS: f64 = 500.0;
const FRAME_P95_BUDGET_MS: f64 = 16.7;
const FRAME_P99_BUDGET_MS: f64 = 33.0;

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

async fn prepare_project(
    handle: &AppHandle,
    directory: &Path,
    nodes: usize,
    edges: usize,
    requested_zoom: Option<f64>,
    spread: bool,
    groups: bool,
) -> Result<(SemanticCanvasView, f64), AppError> {
    handle
        .create_semantic_project(
            NewSemanticProject::new(directory.to_path_buf(), "Canvas Bench")
                .with_creative_defaults(CreativeDefaults::default()),
        )
        .await?;
    let fixture = build_dense_semantic_fixture(nodes, edges)?;
    for (path, text) in &fixture.files {
        write_fixture(handle, path, text).await?;
    }
    let canvas = if spread {
        spread_canvas(&fixture.canvas)?
    } else {
        fixture.canvas
    };
    let canvas = if groups {
        grouped_canvas(&canvas)?
    } else {
        canvas
    };
    let canvas_bytes = canvas.to_bytes().map_err(AppError::from)?;
    let canvas_text = String::from_utf8(canvas_bytes).map_err(|error| {
        AppError::builder(app::ErrorCode::from_static("app.io"))
            .source(error)
            .build()
    })?;
    let canvas_path = WorkspacePath::parse("canvases/main.json")?;
    let canvas_revision = handle.semantic_source_revision(&canvas_path)?;
    handle
        .write_project_file(&canvas_path, &canvas_text, canvas_revision)
        .await?;
    handle
        .open_semantic_project(ProjectLocation::new(directory.to_path_buf()))
        .await?;
    handle.refresh_semantic_snapshot().await?;
    let path = WorkspacePath::parse("canvases/main.json")?;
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

const BENCH_CARD_WIDTH: f64 = 272.0;
const BENCH_CARD_HEIGHT: f64 = 140.0;
const BENCH_GROUP_PADDING: f64 = 40.0;
const BENCH_GROUP_SIZE: usize = DENSE_GRID_COLUMNS;

fn grouped_canvas(canvas: &CanvasDocumentV2) -> Result<CanvasDocumentV2, AppError> {
    let mut nodes = Vec::with_capacity(canvas.nodes().len() + canvas.nodes().len() / 10 + 1);
    for (group_index, chunk) in canvas.nodes().chunks(BENCH_GROUP_SIZE).enumerate() {
        let Some(first) = chunk.first() else {
            continue;
        };
        let mut min_x = first.position().x();
        let mut min_y = first.position().y();
        let mut max_x = min_x;
        let mut max_y = min_y;
        for node in chunk {
            let position = node.position();
            min_x = min_x.min(position.x());
            min_y = min_y.min(position.y());
            max_x = max_x.max(position.x());
            max_y = max_y.max(position.y());
        }
        let position = Point::new(
            min_x - BENCH_GROUP_PADDING,
            min_y - BENCH_GROUP_PADDING,
        )
        .map_err(AppError::from)?;
        let size = app::Size::new(
            max_x - min_x + BENCH_CARD_WIDTH + BENCH_GROUP_PADDING * 2.0,
            max_y - min_y + BENCH_CARD_HEIGHT + BENCH_GROUP_PADDING * 2.0,
        )
        .map_err(AppError::from)?;
        let group_id =
            NodeId::parse(&format!("bench-group-{group_index}")).map_err(AppError::from)?;
        let name = GroupContent::new()
            .with_name(format!("Group {}", group_index + 1))
            .map_err(AppError::from)?;
        nodes.push(
            CanvasNode::new(group_id.clone(), CanvasNodeData::Group(name), position)
                .with_size(size),
        );
        for child in chunk {
            let child_position = Point::new(
                child.position().x() - position.x(),
                child.position().y() - position.y(),
            )
            .map_err(AppError::from)?;
            nodes.push(
                child
                    .as_ref()
                    .clone()
                    .with_position(child_position)
                    .with_parent(group_id.clone()),
            );
        }
    }
    canvas.clone().with_nodes(nodes).map_err(AppError::from)
}

fn spread_canvas(canvas: &CanvasDocumentV2) -> Result<CanvasDocumentV2, AppError> {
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
    let mut groups = false;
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
                            "canvas-bench invalid --mode value: {value} (expected static|pan|zoom|drag|fit|select-all)"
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
            "--groups" => groups = true,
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
        nodes,
        edges,
        requested_zoom,
        spread,
        groups,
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
                        "canvas-bench mode={} nodes={nodes} edges={edges} zoom={zoom:.3} frames={frames} perf_logs={perf_logs} spread={spread} groups={groups}",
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
        fit_zoom, resolve_zoom,
    };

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
