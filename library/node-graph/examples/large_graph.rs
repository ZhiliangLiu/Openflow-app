use std::cell::Cell;
use std::io::Write;
use std::rc::Rc;
use std::time::Duration;
use std::time::Instant;

use gpui_kit::AnyElement;
use gpui_kit::AppContext;
use gpui_kit::Bounds;
use gpui_kit::Context;
use gpui_kit::Entity;
use gpui_kit::IntoElement;
use gpui_kit::ParentElement;
use gpui_kit::Render;
use gpui_kit::Styled;
use gpui_kit::Window;
use gpui_kit::WindowBounds;
use gpui_kit::WindowOptions;
use gpui_kit::div;
use gpui_kit::point;
use gpui_kit::px;
use gpui_kit::rgb;
use gpui_kit::size;
use gpui_kit::white;
use node_graph::DetailLevel;
use node_graph::EdgeId;
use node_graph::EdgeStyle;
use node_graph::FrameSample;
use node_graph::GraphConfig;
use node_graph::GraphData;
use node_graph::GraphEdge;
use node_graph::GraphEvent;
use node_graph::GraphNode;
use node_graph::GraphPerfSink;
use node_graph::GraphPort;
use node_graph::NodeGraph;
use node_graph::NodeId;
use node_graph::Point;
use node_graph::PortDirection;
use node_graph::PortId;
use node_graph::PortRef;
use node_graph::PortSide;
use node_graph::Selection;
use node_graph::Size;
use node_graph::Viewport;
use theme::AppTheme;
use theme::ThemePreference;
use theme::ThemeRegistry;

const NODE_WIDTH: f32 = 160.0;
const NODE_HEIGHT: f32 = 80.0;
const SPACING_X: f32 = 240.0;
const SPACING_Y: f32 = 160.0;
const BENCH_FRAMES: usize = 240;
const ZOOM_SWITCH_FRAME: usize = 120;

fn main() {
    let options = Options::parse();
    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        theme::install(
            ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
            cx,
        );
        let window_options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                point(px(60.0), px(60.0)),
                size(px(1400.0), px(900.0)),
            ))),
            ..WindowOptions::default()
        };
        let opened = gpui_kit::open_window(window_options, cx, move |_, cx| {
            cx.new(|cx| Demo::new(options, cx))
        });
        cx.spawn(async move |cx| {
            if opened.await.is_err() {
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
    });
}

#[derive(Clone, Copy)]
struct Options {
    nodes: usize,
    edges: usize,
    bench: bool,
    perf_logs: bool,
}

impl Options {
    fn parse() -> Self {
        let mut options = Options {
            nodes: 2000,
            edges: 0,
            bench: false,
            perf_logs: false,
        };
        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--nodes" => {
                    if let Some(value) = args.next()
                        && let Ok(nodes) = value.parse()
                    {
                        options.nodes = nodes;
                    }
                }
                "--edges" => {
                    if let Some(value) = args.next()
                        && let Ok(edges) = value.parse()
                    {
                        options.edges = edges;
                    }
                }
                "--bench" => options.bench = true,
                "--perf-logs" => {
                    options.bench = true;
                    options.perf_logs = true;
                }
                _ => {}
            }
        }
        if options.edges == 0 {
            options.edges = options.nodes.saturating_mul(4);
        }
        options
    }
}

#[derive(Default)]
struct FrameSink {
    frames: Cell<u64>,
    total_us: Cell<u64>,
}

impl GraphPerfSink for FrameSink {
    fn detailed(&self) -> bool {
        true
    }

    fn frame(&self, sample: FrameSample) {
        self.frames.set(self.frames.get().saturating_add(1));
        let total = sample.prepaint_us().saturating_add(sample.paint_us());
        self.total_us.set(self.total_us.get().saturating_add(total));
    }
}

struct Demo {
    nodes: Vec<GraphNode>,
    edges: Vec<GraphEdge>,
    graph: Entity<GraphData>,
    selection: Selection,
    viewport: Viewport,
    config: GraphConfig,
    bench: Option<Bench>,
    perf: Option<Rc<FrameSink>>,
}

impl Demo {
    fn new(options: Options, cx: &mut Context<Self>) -> Self {
        let (nodes, edges) = build_graph(options);
        let graph = cx.new({
            let nodes = nodes.clone();
            let edges = edges.clone();
            move |_| GraphData::new(nodes, edges)
        });
        Self {
            nodes,
            edges,
            graph,
            selection: Selection::default(),
            viewport: Viewport::default(),
            config: GraphConfig::default(),
            bench: options.bench.then(Bench::new),
            perf: options.perf_logs.then(|| Rc::new(FrameSink::default())),
        }
    }

    fn apply_event(&mut self, event: GraphEvent, cx: &mut Context<Self>) {
        match event {
            GraphEvent::NodesMoved(positions) => {
                for (id, position) in positions {
                    if let Some(node) = self.nodes.iter_mut().find(|node| node.id == id) {
                        node.position = position;
                    }
                }
            }
            GraphEvent::NodeResized(id, size) | GraphEvent::NodeMeasured(id, size) => {
                if let Some(node) = self.nodes.iter_mut().find(|node| node.id == id) {
                    node.size = Some(size);
                }
            }
            GraphEvent::Connected { from, to } => {
                let mut edge = GraphEdge::default();
                edge.id = EdgeId::new(format!("e-{}", self.edges.len()));
                edge.from = from;
                edge.to = to;
                edge.style = EdgeStyle::Bezier;
                self.edges.push(edge);
            }
            GraphEvent::ViewportChanged(viewport) => self.viewport = viewport,
            GraphEvent::SelectionChanged(selection) => self.selection = selection,
            _ => return,
        }
        let nodes = self.nodes.clone();
        let edges = self.edges.clone();
        self.graph
            .update(cx, |graph, _| graph.replace(nodes, edges));
        cx.notify();
    }

    fn step_bench(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut bench) = self.bench.take() else {
            return;
        };
        let now = Instant::now();
        if let Some(last) = bench.last {
            let elapsed = now - last;
            match bench.phase {
                BenchPhase::Pan => bench.pan.push(elapsed),
                BenchPhase::Zoom => bench.zoom.push(elapsed),
            }
        }
        bench.last = Some(now);
        match bench.phase {
            BenchPhase::Pan => {
                self.viewport.offset.x += 6.0;
                self.viewport.offset.y += 3.0;
                bench.pan_frames += 1;
                if bench.pan_frames >= BENCH_FRAMES {
                    bench.phase = BenchPhase::Zoom;
                }
            }
            BenchPhase::Zoom => {
                let factor = if bench.zoom_frames < ZOOM_SWITCH_FRAME {
                    1.01
                } else {
                    1.0 / 1.01
                };
                let view = window.viewport_size();
                let anchor = Point::new(f32::from(view.width) / 2.0, f32::from(view.height) / 2.0);
                let zoom =
                    (self.viewport.zoom * factor).clamp(self.config.min_zoom, self.config.max_zoom);
                let ratio = zoom / self.viewport.zoom;
                self.viewport.offset = Point::new(
                    anchor.x - (anchor.x - self.viewport.offset.x) * ratio,
                    anchor.y - (anchor.y - self.viewport.offset.y) * ratio,
                );
                self.viewport.zoom = zoom;
                bench.zoom_frames += 1;
                if bench.zoom_frames >= BENCH_FRAMES {
                    report(
                        &bench,
                        self.nodes.len(),
                        self.edges.len(),
                        self.perf.as_deref(),
                        window,
                        cx,
                    );
                    cx.quit();
                    return;
                }
            }
        }
        self.bench = Some(bench);
        window.request_animation_frame();
    }
}

impl Render for Demo {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.step_bench(window, cx);
        let entity = cx.entity();
        let selection = self.selection.clone();
        let viewport = self.viewport;
        let config = self.config.clone();
        let mut graph = NodeGraph::new("node-graph", self.graph.clone())
            .selection(&selection)
            .viewport(viewport)
            .config(config)
            .detail_level(|zoom| {
                if zoom < 0.4 {
                    DetailLevel::Simplified
                } else {
                    DetailLevel::Full
                }
            })
            .node_renderer(|id, level, _zoom, _hovered, _selected, _window, cx| {
                node_content(id, level, cx)
            })
            .on_event(move |event, _window, cx| {
                entity.update(cx, |demo, cx| demo.apply_event(event, cx));
            });
        if let Some(perf) = &self.perf {
            graph = graph.perf_sink(perf.clone());
        }
        div().size_full().child(graph)
    }
}

fn node_content(id: &NodeId, level: DetailLevel, cx: &mut gpui_kit::App) -> AnyElement {
    if level == DetailLevel::Simplified {
        return div().size_full().bg(rgb(0x3b82f6)).into_any_element();
    }
    let color = cx
        .try_global::<AppTheme>()
        .map(|theme| theme.colors.text.primary)
        .unwrap_or_else(white);
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .text_color(color)
        .child(id.as_str().to_string())
        .into_any_element()
}

struct Bench {
    phase: BenchPhase,
    pan_frames: usize,
    zoom_frames: usize,
    last: Option<Instant>,
    pan: Vec<Duration>,
    zoom: Vec<Duration>,
}

#[derive(Clone, Copy)]
enum BenchPhase {
    Pan,
    Zoom,
}

impl Bench {
    fn new() -> Self {
        Self {
            phase: BenchPhase::Pan,
            pan_frames: 0,
            zoom_frames: 0,
            last: None,
            pan: Vec::with_capacity(BENCH_FRAMES),
            zoom: Vec::with_capacity(BENCH_FRAMES),
        }
    }
}

fn report(
    bench: &Bench,
    nodes: usize,
    edges: usize,
    perf: Option<&FrameSink>,
    window: &mut Window,
    cx: &mut gpui_kit::App,
) {
    let mut output = std::io::stdout().lock();
    let pan = stats(&bench.pan);
    let zoom = stats(&bench.zoom);
    if writeln!(
        output,
        "nodes={nodes} edges={edges} pan p50={:.3}ms p95={:.3}ms max={:.3}ms",
        pan.0, pan.1, pan.2
    )
    .is_err()
    {
        return;
    }
    if writeln!(
        output,
        "nodes={nodes} edges={edges} zoom p50={:.3}ms p95={:.3}ms max={:.3}ms",
        zoom.0, zoom.1, zoom.2
    )
    .is_err()
    {
        return;
    }
    if let Some(interval) = window.refresh_interval(cx) {
        let hertz = 1.0 / interval.as_secs_f64();
        if writeln!(output, "refresh={hertz:.0}Hz").is_err() {
            return;
        }
    }
    if let Some(perf) = perf {
        let frames = perf.frames.get();
        let average_us = if frames == 0 {
            0.0
        } else {
            perf.total_us.get() as f64 / frames as f64
        };
        if writeln!(
            output,
            "perf_logs=true frames={frames} graph_avg={average_us:.3}us"
        )
        .is_err()
        {
            return;
        }
    }
    drop(output);
}

fn stats(samples: &[Duration]) -> (f64, f64, f64) {
    if samples.is_empty() {
        return (0.0, 0.0, 0.0);
    }
    let mut sorted = samples.to_vec();
    sorted.sort_unstable();
    let milliseconds = |duration: Duration| duration.as_secs_f64() * 1000.0;
    let p50 = milliseconds(sorted[sorted.len() * 50 / 100]);
    let p95 = milliseconds(sorted[sorted.len() * 95 / 100]);
    let max = milliseconds(sorted[sorted.len() - 1]);
    (p50, p95, max)
}

fn build_graph(options: Options) -> (Vec<GraphNode>, Vec<GraphEdge>) {
    let count = options.nodes.max(1);
    let columns = (count as f32).sqrt().ceil() as usize;
    let columns = columns.max(1);
    let mut nodes = Vec::with_capacity(count);
    for index in 0..count {
        let column = index % columns;
        let row = index / columns;
        let id = NodeId::new(format!("n-{index}"));
        let mut node = GraphNode::default();
        node.id = id;
        node.position = Point::new(column as f32 * SPACING_X, row as f32 * SPACING_Y);
        node.size = Some(Size::new(NODE_WIDTH, NODE_HEIGHT));
        node.layer = 0;
        node.ports = vec![
            port("in-0", PortSide::Left, PortDirection::Input, 20.0),
            port("in-1", PortSide::Left, PortDirection::Input, 60.0),
            port("out-0", PortSide::Right, PortDirection::Output, 20.0),
            port("out-1", PortSide::Right, PortDirection::Output, 60.0),
        ];
        node.resizable = true;
        node.draggable = true;
        nodes.push(node);
    }

    let mut edges = Vec::with_capacity(options.edges);
    'outer: for node_index in 0..count {
        for offset in [1, 2, columns, columns * 2] {
            if edges.len() >= options.edges {
                break 'outer;
            }
            let target = node_index + offset;
            if target >= count {
                continue;
            }
            let index = edges.len();
            let (source_port, target_port) = if index % 2 == 0 {
                ("out-0", "in-0")
            } else {
                ("out-1", "in-1")
            };
            let mut edge = GraphEdge::default();
            edge.id = EdgeId::new(format!("e-{index}"));
            edge.from = port_ref(&NodeId::new(format!("n-{node_index}")), source_port);
            edge.to = port_ref(&NodeId::new(format!("n-{target}")), target_port);
            edge.style = if index % 2 == 0 {
                EdgeStyle::Bezier
            } else {
                EdgeStyle::Polyline
            };
            edges.push(edge);
        }
    }
    (nodes, edges)
}

fn port(id: &str, side: PortSide, direction: PortDirection, offset: f32) -> GraphPort {
    let mut port = GraphPort::default();
    port.id = PortId::new(id);
    port.side = side;
    port.direction = direction;
    port.offset = offset;
    port
}

fn port_ref(node: &NodeId, port: &str) -> PortRef {
    let mut port_ref = PortRef::default();
    port_ref.node = node.clone();
    port_ref.port = PortId::new(port);
    port_ref
}
