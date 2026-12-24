use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::AppContext;
use gpui_kit::Bounds;
use gpui_kit::Context;
use gpui_kit::Entity;
use gpui_kit::InteractiveElement;
use gpui_kit::IntoElement;
use gpui_kit::ParentElement;
use gpui_kit::Pixels;
use gpui_kit::Render;
use gpui_kit::Styled;
use gpui_kit::TestAppContext;
use gpui_kit::VisualTestContext;
use gpui_kit::Window;
use gpui_kit::div;
use gpui_kit::point;
use gpui_kit::px;
use gpui_kit::rems;
use gpui_kit::size;
use node_graph::DetailLevel;
use node_graph::EdgeId;
use node_graph::EdgePresentation;
use node_graph::EdgeStyle;
use node_graph::GraphConfig;
use node_graph::GraphController;
use node_graph::GraphData;
use node_graph::GraphEdge;
use node_graph::GraphEvent;
use node_graph::GraphNode;
use node_graph::GraphPerfSink;
use node_graph::MiniMap;
use node_graph::NodeGraph;
use node_graph::NodeId;
use node_graph::Point;
use node_graph::PortId;
use node_graph::PortRef;
use node_graph::Selection;
use node_graph::Size;
use node_graph::Viewport;
use theme::ThemePreference;
use theme::ThemeRegistry;

pub struct Host {
    pub graph: Entity<GraphData>,
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
    pub selection: Selection,
    pub viewport: Viewport,
    pub config: GraphConfig,
    pub events: Rc<RefCell<Vec<GraphEvent>>>,
    pub rendered: Rc<RefCell<Vec<NodeId>>>,
    pub levels: Rc<RefCell<Vec<(NodeId, DetailLevel)>>>,
    pub apply_events: bool,
    pub accept_connections: bool,
    pub detail_threshold: f32,
    pub measure_full_detail_only: bool,
    pub node_rem_width: Option<f32>,
    pub node_rem_height: f32,
    pub controller: Option<GraphController>,
    pub canvas_bounds: Option<Bounds<Pixels>>,
    pub show_minimap: bool,
    pub edge_presentation: EdgePresentation,
    pub perf_sink: Option<Rc<dyn GraphPerfSink>>,
}

impl Host {
    fn new(nodes: Vec<GraphNode>, edges: Vec<GraphEdge>, cx: &mut Context<Self>) -> Self {
        let graph = cx.new({
            let nodes = nodes.clone();
            let edges = edges.clone();
            move |_| GraphData::new(nodes, edges)
        });
        Self {
            graph,
            nodes,
            edges,
            selection: Selection::default(),
            viewport: Viewport::default(),
            config: GraphConfig::default(),
            events: Rc::new(RefCell::new(Vec::new())),
            rendered: Rc::new(RefCell::new(Vec::new())),
            levels: Rc::new(RefCell::new(Vec::new())),
            apply_events: true,
            accept_connections: true,
            detail_threshold: 0.5,
            measure_full_detail_only: false,
            node_rem_width: None,
            node_rem_height: 4.0,
            controller: None,
            canvas_bounds: None,
            show_minimap: false,
            edge_presentation: EdgePresentation::default(),
            perf_sink: None,
        }
    }

    fn apply(&mut self, event: GraphEvent, cx: &mut Context<Self>) {
        if self.apply_events {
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
                        node.size_is_provisional = false;
                    }
                }
                GraphEvent::Connected { from, to } => {
                    let mut edge = GraphEdge::default();
                    edge.id = EdgeId::new(format!("edge-{}", self.edges.len()));
                    edge.from = from;
                    edge.to = to;
                    edge.style = EdgeStyle::Bezier;
                    self.edges.push(edge);
                }
                GraphEvent::ViewportPreview(viewport) | GraphEvent::ViewportChanged(viewport) => {
                    self.viewport = viewport;
                }
                GraphEvent::SelectionChanged(selection) => self.selection = selection,
                _ => return,
            }
            self.graph.update(cx, |graph, _| {
                graph.replace(self.nodes.clone(), self.edges.clone())
            });
        }
        cx.notify();
    }
}

impl Render for Host {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.rendered.borrow_mut().clear();
        self.levels.borrow_mut().clear();
        let weak = cx.entity().downgrade();
        let events = self.events.clone();
        let rendered = self.rendered.clone();
        let levels = self.levels.clone();
        let rem_width = self.node_rem_width;
        let rem_height = self.node_rem_height;
        let threshold = self.detail_threshold;
        let measure_full_detail_only = self.measure_full_detail_only;
        let mut graph = NodeGraph::new("node-graph", self.graph.clone())
            .selection(&self.selection)
            .viewport(self.viewport)
            .config(self.config.clone())
            .edge_presentation(self.edge_presentation.clone());
        if !self.accept_connections {
            graph = graph.validate_connection(|_, _| false);
        }
        if let Some(controller) = &self.controller {
            graph = graph.controller(controller);
        }
        if let Some(sink) = &self.perf_sink {
            graph = graph.perf_sink(sink.clone());
        }
        let graph = graph
            .on_event(move |event, _window, cx| {
                events.borrow_mut().push(event.clone());
                weak.update(cx, |host, cx| host.apply(event, cx)).unwrap();
            })
            .detail_level(move |zoom| {
                if zoom < threshold {
                    DetailLevel::Simplified
                } else {
                    DetailLevel::Full
                }
            })
            .measure_full_detail_only(measure_full_detail_only)
            .node_renderer(move |id, level, _zoom, _hovered, _selected, _window, _cx| {
                rendered.borrow_mut().push(id.clone());
                levels.borrow_mut().push((id.clone(), level));
                let label = format!("node-{}", id.as_str());
                let mut element = div().size_full().debug_selector(move || label);
                if let Some(width) = rem_width {
                    let content_label = format!("content-{}", id.as_str());
                    element = element.child(
                        div()
                            .w(rems(width))
                            .h(rems(rem_height))
                            .debug_selector(move || content_label),
                    );
                }
                element.into_any_element()
            });
        let canvas = match self.canvas_bounds {
            Some(bounds) => div()
                .absolute()
                .left(bounds.origin.x)
                .top(bounds.origin.y)
                .w(bounds.size.width)
                .h(bounds.size.height)
                .child(graph),
            None => div().size_full().child(graph),
        };
        let mut root = div().size_full().relative().child(canvas);
        if self.show_minimap
            && let Some(controller) = &self.controller
        {
            root = root.child(
                div()
                    .absolute()
                    .right(px(10.0))
                    .bottom(px(10.0))
                    .w(px(200.0))
                    .h(px(150.0))
                    .debug_selector(|| "minimap".to_string())
                    .child(MiniMap::new("minimap", self.graph.clone(), controller)),
            );
        }
        root
    }
}

pub fn open_host(
    cx: &mut TestAppContext,
    nodes: Vec<GraphNode>,
    edges: Vec<GraphEdge>,
) -> (Entity<Host>, &mut VisualTestContext) {
    cx.set_global(ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None));
    open_host_inner(cx, nodes, edges)
}

pub fn open_host_without_theme(
    cx: &mut TestAppContext,
    nodes: Vec<GraphNode>,
    edges: Vec<GraphEdge>,
) -> (Entity<Host>, &mut VisualTestContext) {
    open_host_inner(cx, nodes, edges)
}

fn open_host_inner(
    cx: &mut TestAppContext,
    nodes: Vec<GraphNode>,
    edges: Vec<GraphEdge>,
) -> (Entity<Host>, &mut VisualTestContext) {
    let (host, visual) = cx.add_window_view(move |_window, cx| Host::new(nodes, edges, cx));
    visual.simulate_resize(size(px(1000.0), px(800.0)));
    visual.run_until_parked();
    (host, visual)
}

pub fn host_point(x: f32, y: f32) -> gpui_kit::Point<Pixels> {
    point(px(x), px(y))
}

pub fn screen_world(viewport: Viewport, x: f32, y: f32) -> Point {
    Point::new(
        (x - viewport.offset.x) / viewport.zoom,
        (y - viewport.offset.y) / viewport.zoom,
    )
}

pub fn default_padding() -> f32 {
    let theme = ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None);
    f32::from(theme.style.space.node_padding)
}

pub fn selection_of(events: &[GraphEvent]) -> Option<&Selection> {
    events.iter().rev().find_map(|event| match event {
        GraphEvent::SelectionChanged(selection) => Some(selection),
        _ => None,
    })
}

pub fn last_viewport(events: &[GraphEvent]) -> Option<Viewport> {
    events.iter().rev().find_map(|event| match event {
        GraphEvent::ViewportChanged(viewport) => Some(*viewport),
        _ => None,
    })
}

pub fn node_with_port(
    id: &str,
    position: Point,
    size: Size,
    port: &str,
    side: node_graph::PortSide,
    offset: f32,
) -> (GraphNode, PortRef) {
    let mut node = GraphNode::default();
    node.id = NodeId::new(id);
    node.position = position;
    node.size = Some(size);
    let mut graph_port = node_graph::GraphPort::default();
    graph_port.id = PortId::new(port);
    graph_port.side = side;
    graph_port.direction = match side {
        node_graph::PortSide::Left => node_graph::PortDirection::Input,
        node_graph::PortSide::Top | node_graph::PortSide::Right | node_graph::PortSide::Bottom => {
            node_graph::PortDirection::Output
        }
    };
    graph_port.offset = offset;
    node.ports = vec![graph_port];
    let mut port_ref = PortRef::default();
    port_ref.node = node.id.clone();
    port_ref.port = PortId::new(port);
    (node, port_ref)
}

pub fn viewport(offset: Point, zoom: f32) -> Viewport {
    let mut viewport = Viewport::default();
    viewport.offset = offset;
    viewport.zoom = zoom;
    viewport
}
