use std::cell::Cell;
use std::cell::RefCell;
use std::collections::HashMap;
use std::panic::Location;
use std::rc::Rc;

use gpui_kit::AnyElement;
use gpui_kit::App;
use gpui_kit::AvailableSpace;
use gpui_kit::Bounds;
use gpui_kit::ContentMask;
use gpui_kit::Div;
use gpui_kit::Element;
use gpui_kit::ElementId;
use gpui_kit::Entity;
use gpui_kit::ExternalPaths;
use gpui_kit::GlobalElementId;
use gpui_kit::Hitbox;
use gpui_kit::HitboxBehavior;
use gpui_kit::InspectorElementId;
use gpui_kit::InteractiveElement;
use gpui_kit::IntoElement;
use gpui_kit::LayoutId;
use gpui_kit::ParentElement;
use gpui_kit::Pixels;
use gpui_kit::Size as PixelSize;
use gpui_kit::Stateful;
use gpui_kit::Styled;
use gpui_kit::Subscription;
use gpui_kit::Window;
use gpui_kit::div;
use gpui_kit::fill;
use gpui_kit::point;
use gpui_kit::px;
use theme::AppTheme;
use theme::ThemePreference;
use theme::ThemeRegistry;
use tracing::debug;
use tracing::trace;
use tracing::warn;

use crate::contracts::DetailLevel;
use crate::contracts::DropPayload;
use crate::contracts::EdgeId;
use crate::contracts::GraphConfig;
use crate::contracts::GraphEvent;
use crate::contracts::GraphNode;
use crate::contracts::NodeId;
use crate::contracts::Point;
use crate::contracts::PortRef;
use crate::contracts::Selection;
use crate::contracts::Size;
use crate::contracts::Viewport;
use crate::controller::GraphController;
use crate::data::GraphData;
use crate::edge_path::EdgeGeometry;
use crate::edge_path::port_anchor;
use crate::interaction::FrameInputs;
use crate::interaction::Interaction;
use crate::interaction::Preview;
use crate::interaction::handle_key;
use crate::interaction::register_listeners;
use crate::render;
use crate::viewport::ConfigIssue;
use crate::viewport::ZoomRange;
use crate::viewport::sanitize_config;
use crate::viewport::sanitize_viewport;
use crate::viewport::screen_to_world;
use crate::viewport::visible_world_rect;
use crate::viewport::world_to_screen;

pub(crate) type EventHandler = Rc<dyn Fn(GraphEvent, &mut Window, &mut App)>;
pub(crate) type ConnectionValidator = Rc<dyn Fn(&PortRef, &PortRef) -> bool>;
pub(crate) type DetailResolver = Rc<dyn Fn(f32) -> DetailLevel>;
pub(crate) type NodeRenderer =
    Rc<dyn Fn(&NodeId, DetailLevel, &mut Window, &mut App) -> AnyElement>;

const PADDING_TOLERANCE: f32 = 0.5;

type PixelPoint = gpui_kit::Point<Pixels>;
type KeyInputs = Rc<RefCell<Option<(Hitbox, Rc<FrameInputs>)>>>;

#[non_exhaustive]
pub struct NodeGraph {
    id: ElementId,
    graph: Entity<GraphData>,
    selection: Selection,
    viewport: Viewport,
    config: GraphConfig,
    on_event: Option<EventHandler>,
    validator: Option<ConnectionValidator>,
    detail_level: Option<DetailResolver>,
    node_renderer: Option<NodeRenderer>,
    controller: Option<GraphController>,
}

impl NodeGraph {
    pub fn new(id: impl Into<ElementId>, graph: Entity<GraphData>) -> Self {
        Self {
            id: id.into(),
            graph,
            selection: Selection::default(),
            viewport: Viewport::default(),
            config: GraphConfig::default(),
            on_event: None,
            validator: None,
            detail_level: None,
            node_renderer: None,
            controller: None,
        }
    }

    pub fn selection(mut self, selection: &Selection) -> Self {
        self.selection = selection.clone();
        self
    }

    pub fn viewport(mut self, viewport: Viewport) -> Self {
        self.viewport = viewport;
        self
    }

    pub fn config(mut self, config: GraphConfig) -> Self {
        self.config = config;
        self
    }

    pub fn on_event(
        mut self,
        handler: impl Fn(GraphEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_event = Some(Rc::new(handler));
        self
    }

    pub fn validate_connection(
        mut self,
        validator: impl Fn(&PortRef, &PortRef) -> bool + 'static,
    ) -> Self {
        self.validator = Some(Rc::new(validator));
        self
    }

    pub fn detail_level(mut self, resolver: impl Fn(f32) -> DetailLevel + 'static) -> Self {
        self.detail_level = Some(Rc::new(resolver));
        self
    }

    pub fn node_renderer(
        mut self,
        renderer: impl Fn(&NodeId, DetailLevel, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        self.node_renderer = Some(Rc::new(renderer));
        self
    }

    pub fn controller(mut self, controller: &GraphController) -> Self {
        self.controller = Some(controller.clone());
        self
    }
}

impl IntoElement for NodeGraph {
    type Element = Stateful<Div>;

    fn into_element(self) -> Self::Element {
        let origin = Rc::new(Cell::new(PixelPoint::default()));
        let on_event = self.on_event.clone();
        let viewport = self.viewport;
        let range = ZoomRange::from_config(&self.config);
        let (viewport, _) = sanitize_viewport(viewport, range);
        let drop_origin = origin.clone();
        div()
            .id(self.id)
            .size_full()
            .relative()
            .overflow_hidden()
            .on_drop::<ExternalPaths>(move |paths, window, _cx| {
                let Some(handler) = &on_event else {
                    return;
                };
                let local = window.mouse_position() - drop_origin.get();
                let position =
                    screen_to_world(viewport, Point::new(f32::from(local.x), f32::from(local.y)));
                handler(
                    GraphEvent::Drop {
                        position,
                        payload: DropPayload::Files(paths.paths().to_vec()),
                    },
                    window,
                    _cx,
                );
            })
            .child(GraphCanvas {
                origin,
                graph: self.graph,
                selection: self.selection,
                viewport: self.viewport,
                config: self.config,
                on_event: self.on_event,
                validator: self.validator,
                detail_level: self.detail_level,
                node_renderer: self.node_renderer,
                controller: self.controller,
            })
    }
}

pub(crate) struct GraphCanvas {
    origin: Rc<Cell<PixelPoint>>,
    graph: Entity<GraphData>,
    selection: Selection,
    viewport: Viewport,
    config: GraphConfig,
    on_event: Option<EventHandler>,
    validator: Option<ConnectionValidator>,
    detail_level: Option<DetailResolver>,
    node_renderer: Option<NodeRenderer>,
    controller: Option<GraphController>,
}

pub(crate) struct CanvasFrame {
    bounds: Bounds<Pixels>,
    hitbox: Hitbox,
    inputs: Rc<FrameInputs>,
    interaction: Rc<RefCell<Interaction>>,
    theme: AppTheme,
    preview: Preview,
    nodes: Vec<PaintedNode>,
    edges: Vec<PaintedEdge>,
    rem_size: Pixels,
    edge_skip_warned: Rc<Cell<bool>>,
}

struct PaintedNode {
    frame: Bounds<Pixels>,
    ports: Vec<PixelPoint>,
    selected: bool,
    resizable: bool,
    element: AnyElement,
}

struct PaintedEdge {
    geometry: EdgeGeometry,
    active: bool,
}

struct CanvasState {
    interaction: Rc<RefCell<Interaction>>,
    measured: HashMap<NodeId, Size>,
    warned_config: Vec<ConfigIssue>,
    fallback_theme: Option<Rc<AppTheme>>,
    theme_missing_warned: bool,
    created_logged: bool,
    edge_skip_warned: Rc<Cell<bool>>,
    key_inputs: KeyInputs,
    key_subscription: Option<Subscription>,
}

impl Default for CanvasState {
    fn default() -> Self {
        Self {
            interaction: Rc::new(RefCell::new(Interaction::default())),
            measured: HashMap::new(),
            warned_config: Vec::new(),
            fallback_theme: None,
            theme_missing_warned: false,
            created_logged: false,
            edge_skip_warned: Rc::new(Cell::new(false)),
            key_inputs: Rc::new(RefCell::new(None)),
            key_subscription: None,
        }
    }
}

impl Element for GraphCanvas {
    type RequestLayoutState = ();
    type PrepaintState = CanvasFrame;

    fn id(&self) -> Option<ElementId> {
        Some(ElementId::Name("node-graph-canvas".into()))
    }

    fn source_location(&self) -> Option<&'static Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut layout = div().size_full().into_any_element();
        (layout.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.origin.set(bounds.origin);
        match id {
            Some(global_id) => window.with_element_state(global_id, |state, window| {
                let mut state = state.unwrap_or_default();
                let frame = self.prepaint_canvas(bounds, &mut state, window, cx);
                (frame, state)
            }),
            None => {
                let mut state = CanvasState::default();
                self.prepaint_canvas(bounds, &mut state, window, cx)
            }
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        frame: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        register_listeners(
            frame.interaction.clone(),
            frame.hitbox.clone(),
            frame.inputs.clone(),
            window,
        );
        let inputs = frame.inputs.clone();
        let zoom = inputs.viewport.zoom;
        let edge_width = px(f32::from(frame.theme.style.canvas.edge_width));
        let active_width = px(f32::from(frame.theme.style.canvas.edge_active_width));
        let edge_color = frame.theme.colors.canvas.edge;
        let active_color = frame.theme.colors.canvas.edge_active;
        window.with_content_mask(
            Some(ContentMask {
                bounds: frame.bounds,
            }),
            |window| {
                render::paint_background(
                    frame.bounds,
                    inputs.viewport,
                    inputs.config.grid,
                    &frame.theme,
                    window,
                );
                for edge in &frame.edges {
                    let (width, color) = if edge.active {
                        (active_width, active_color)
                    } else {
                        (edge_width, edge_color)
                    };
                    if !render::paint_edge(
                        &edge.geometry,
                        inputs.viewport,
                        frame.bounds.origin,
                        width,
                        color,
                        window,
                    ) && !frame.edge_skip_warned.replace(true)
                    {
                        warn!(count = 1, "edge path skipped");
                    }
                }
                for node in &mut frame.nodes {
                    render::paint_node_frame(node.frame, zoom, node.selected, &frame.theme, window);
                    window.with_rem_size(Some(frame.rem_size), |window| {
                        node.element.paint(window, cx)
                    });
                    render::paint_ports(&node.ports, &frame.theme, window);
                    if node.selected && node.resizable {
                        paint_resize_handle(node.frame, &frame.theme, window);
                    }
                }
                if let Some(connection) = &frame.preview.connection {
                    let resolved = {
                        let graph = inputs.graph.read(cx);
                        let from = graph.port(&connection.from);
                        let target = connection
                            .target
                            .as_ref()
                            .and_then(|target| graph.port(target));
                        from.map(|from| (from, target))
                    };
                    if let Some((from, target)) = resolved {
                        let target = if connection.valid {
                            target.as_ref()
                        } else {
                            None
                        };
                        if !render::paint_connection_preview(
                            &from,
                            connection,
                            target,
                            inputs.viewport,
                            frame.bounds.origin,
                            &frame.theme,
                            window,
                        ) && !frame.edge_skip_warned.replace(true)
                        {
                            warn!(count = 1, "edge path skipped");
                        }
                    }
                }
                if let Some(marquee) = frame.preview.marquee {
                    render::paint_marquee(
                        marquee,
                        inputs.viewport,
                        frame.bounds.origin,
                        &frame.theme,
                        window,
                    );
                }
            },
        );
    }
}

impl GraphCanvas {
    fn prepaint_canvas(
        &mut self,
        bounds: Bounds<Pixels>,
        state: &mut CanvasState,
        window: &mut Window,
        cx: &mut App,
    ) -> CanvasFrame {
        let (config, config_issues) = sanitize_config(&self.config);
        for issue in config_issues {
            if !state.warned_config.contains(&issue) {
                state.warned_config.push(issue);
                warn!(reason = issue_reason(issue), "invalid graph config");
            }
        }
        let range = ZoomRange::from_config(&config);
        let (viewport, viewport_issue) = sanitize_viewport(self.viewport, range);
        if let Some(issue) = viewport_issue
            && !state.warned_config.contains(&issue)
        {
            state.warned_config.push(issue);
            warn!(reason = issue_reason(issue), "invalid graph config");
        }
        if !state.created_logged {
            let data = self.graph.read(cx);
            debug!(
                nodes = data.node_count(),
                edges = data.edge_count(),
                "node graph created"
            );
            state.created_logged = true;
        }
        let theme = match cx.try_global::<AppTheme>() {
            Some(theme) => theme.clone(),
            None => {
                if !state.theme_missing_warned {
                    state.theme_missing_warned = true;
                    warn!("theme global missing");
                }
                let fallback = state.fallback_theme.get_or_insert_with(|| {
                    Rc::new(
                        ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                    )
                });
                (**fallback).clone()
            }
        };
        let padding = f32::from(theme.style.space.node_padding);
        let view = Size::new(f32::from(bounds.size.width), f32::from(bounds.size.height));
        let visible = visible_world_rect(viewport, view, render::OVERSCAN_PX);
        let preview = state.interaction.borrow().preview().clone();
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);

        let (node_data, edge_data) = {
            let data = self.graph.read(cx);
            let mut node_ids = data.nodes_in(visible);
            data.draw_order(&mut node_ids, &self.selection);
            let nodes: Vec<GraphNode> = node_ids
                .iter()
                .filter_map(|id| data.node(id).cloned())
                .collect();
            let mut edge_ids = data.edges_in(visible);
            for id in preview.moved.keys() {
                for edge_id in data.edges_of_node(id) {
                    if !edge_ids.contains(edge_id) {
                        edge_ids.push(edge_id.clone());
                    }
                }
            }
            if let Some((id, _)) = &preview.resized {
                for edge_id in data.edges_of_node(id) {
                    if !edge_ids.contains(edge_id) {
                        edge_ids.push(edge_id.clone());
                    }
                }
            }
            let edges: Vec<(EdgeId, EdgeGeometry, NodeId, NodeId)> = edge_ids
                .iter()
                .filter_map(|id| {
                    let edge = data.edge(id)?;
                    let geometry = preview_edge_geometry(data, edge, &preview)
                        .or_else(|| data.edge_geometry(id).cloned())?;
                    Some((
                        edge.id.clone(),
                        geometry,
                        edge.from.node.clone(),
                        edge.to.node.clone(),
                    ))
                })
                .collect();
            (nodes, edges)
        };

        let rem_size = window.rem_size();
        let detail_level = self.detail_level.clone();
        let node_renderer = self.node_renderer.clone();
        let mut painted_nodes = Vec::with_capacity(node_data.len());
        for node in &node_data {
            let (position, size) = preview_geometry(node, &preview);
            let selected = self.selection.contains_node(&node.id);
            let frame = node_bounds(bounds.origin, viewport, position, size);
            let content_origin = point(
                frame.origin.x + px(padding * viewport.zoom),
                frame.origin.y + px(padding * viewport.zoom),
            );
            let ports = node_ports(node, position, size, bounds.origin, viewport);
            let level = match &detail_level {
                Some(resolver) => resolver(viewport.zoom),
                None => DetailLevel::Full,
            };
            let mut element = match &node_renderer {
                Some(renderer) => renderer(&node.id, level, window, cx),
                None => div().size_full().into_any_element(),
            };
            let available = match size {
                Some(size) => PixelSize::new(
                    AvailableSpace::Definite(px(
                        (size.width - padding * 2.0).max(0.0) * viewport.zoom
                    )),
                    AvailableSpace::Definite(px(
                        (size.height - padding * 2.0).max(0.0) * viewport.zoom
                    )),
                ),
                None => PixelSize::new(AvailableSpace::MinContent, AvailableSpace::MinContent),
            };
            let content_size = window.with_rem_size(Some(rem_size * viewport.zoom), |window| {
                element.layout_as_root(available, window, cx)
            });
            let _focus_handle = window.with_rem_size(Some(rem_size * viewport.zoom), |window| {
                element.prepaint_at(content_origin, window, cx)
            });
            let measured = Size::new(
                f32::from(content_size.width) / viewport.zoom + padding * 2.0,
                f32::from(content_size.height) / viewport.zoom + padding * 2.0,
            );
            let resolved_size = size.unwrap_or_default();
            let size_differs = (measured.width - resolved_size.width).abs() > PADDING_TOLERANCE
                || (measured.height - resolved_size.height).abs() > PADDING_TOLERANCE;
            let preview_resized = matches!(&preview.resized, Some((id, _)) if id == &node.id);
            let last_reported = state.measured.get(&node.id);
            let report_differs = last_reported.is_none_or(|last| {
                (last.width - measured.width).abs() > PADDING_TOLERANCE
                    || (last.height - measured.height).abs() > PADDING_TOLERANCE
            });
            if !preview_resized && node.size.is_none_or(|_| size_differs) && report_differs {
                state.measured.insert(node.id.clone(), measured);
                let handler = self.on_event.clone();
                let id = node.id.clone();
                window.defer(cx, move |window, cx| {
                    if let Some(handler) = handler {
                        handler(GraphEvent::NodeMeasured(id.clone(), measured), window, cx);
                    }
                });
            }
            painted_nodes.push(PaintedNode {
                frame,
                ports,
                selected,
                resizable: node.resizable,
                element,
            });
        }

        let edges: Vec<PaintedEdge> = edge_data
            .into_iter()
            .map(|(edge_id, geometry, from_node, to_node)| PaintedEdge {
                active: self.selection.contains_edge(&edge_id)
                    || self.selection.contains_node(&from_node)
                    || self.selection.contains_node(&to_node)
                    || preview.moved.contains_key(&from_node)
                    || preview.moved.contains_key(&to_node)
                    || matches!(&preview.resized, Some((id, _)) if id == &from_node || id == &to_node),
                geometry,
            })
            .collect();

        let inputs = Rc::new(FrameInputs {
            graph: self.graph.clone(),
            selection: self.selection.clone(),
            viewport,
            config,
            bounds,
            on_event: self.on_event.clone(),
            validator: self.validator.clone(),
        });
        if let Some(controller) = &self.controller {
            controller.attach(inputs.clone());
        }
        *state.key_inputs.borrow_mut() = Some((hitbox.clone(), inputs.clone()));
        if state.key_subscription.is_none() {
            let key_inputs = state.key_inputs.clone();
            let subscription = cx.observe_keystrokes(move |event, window, cx| {
                if window.focused(cx).is_some() {
                    return;
                }
                let Some((hitbox, inputs)) = key_inputs.borrow().clone() else {
                    return;
                };
                if !hitbox.is_hovered_at(window.mouse_position(), window) {
                    return;
                }
                handle_key(&inputs, event, window, cx);
            });
            state.key_subscription = Some(subscription);
        }
        trace!(
            visible_nodes = painted_nodes.len(),
            visible_edges = edges.len(),
            zoom = viewport.zoom,
            "node graph frame"
        );
        CanvasFrame {
            bounds,
            hitbox,
            inputs,
            interaction: state.interaction.clone(),
            theme,
            preview,
            nodes: painted_nodes,
            edges,
            rem_size,
            edge_skip_warned: state.edge_skip_warned.clone(),
        }
    }
}

fn issue_reason(issue: ConfigIssue) -> &'static str {
    match issue {
        ConfigIssue::ZoomRange => "zoom_range",
        ConfigIssue::Snap => "snap",
        ConfigIssue::ConnectionRadius => "connection_radius",
        ConfigIssue::Viewport => "viewport",
    }
}

fn node_bounds(
    origin: PixelPoint,
    viewport: Viewport,
    position: Point,
    size: Option<Size>,
) -> Bounds<Pixels> {
    let screen = world_to_screen(viewport, position);
    let size = size.unwrap_or_default();
    Bounds::new(
        point(origin.x + px(screen.x), origin.y + px(screen.y)),
        PixelSize::new(
            px(size.width * viewport.zoom),
            px(size.height * viewport.zoom),
        ),
    )
}

fn preview_geometry(node: &GraphNode, preview: &Preview) -> (Point, Option<Size>) {
    let position = preview
        .moved
        .get(&node.id)
        .copied()
        .unwrap_or(node.position);
    let size = match &preview.resized {
        Some((id, size)) if id == &node.id => Some(*size),
        _ => node.size,
    };
    (position, size)
}

fn node_ports(
    node: &GraphNode,
    position: Point,
    size: Option<Size>,
    origin: PixelPoint,
    viewport: Viewport,
) -> Vec<PixelPoint> {
    node.ports
        .iter()
        .map(|port| port_screen(position, size, port, origin, viewport))
        .collect()
}

fn port_screen(
    position: Point,
    size: Option<Size>,
    port: &crate::contracts::GraphPort,
    origin: PixelPoint,
    viewport: Viewport,
) -> PixelPoint {
    let anchor = port_anchor(position, size.unwrap_or_default(), port.side, port.offset);
    let screen = world_to_screen(viewport, anchor);
    point(origin.x + px(screen.x), origin.y + px(screen.y))
}

fn preview_edge_geometry(
    data: &GraphData,
    edge: &crate::contracts::GraphEdge,
    preview: &Preview,
) -> Option<EdgeGeometry> {
    let from_moved = preview.moved.get(&edge.from.node);
    let to_moved = preview.moved.get(&edge.to.node);
    let from_resized = match &preview.resized {
        Some((id, size)) if id == &edge.from.node => Some(*size),
        _ => None,
    };
    let to_resized = match &preview.resized {
        Some((id, size)) if id == &edge.to.node => Some(*size),
        _ => None,
    };
    if from_moved.is_none() && to_moved.is_none() && from_resized.is_none() && to_resized.is_none()
    {
        return None;
    }
    let from_node = data.node(&edge.from.node)?;
    let to_node = data.node(&edge.to.node)?;
    let from_size = from_resized.or(from_node.size)?;
    let to_size = to_resized.or(to_node.size)?;
    let from_position = from_moved.copied().unwrap_or(from_node.position);
    let to_position = to_moved.copied().unwrap_or(to_node.position);
    let from_port = from_node
        .ports
        .iter()
        .find(|port| port.id == edge.from.port)?;
    let to_port = to_node.ports.iter().find(|port| port.id == edge.to.port)?;
    Some(EdgeGeometry::compute(
        edge.style,
        port_anchor(from_position, from_size, from_port.side, from_port.offset),
        from_port.side,
        port_anchor(to_position, to_size, to_port.side, to_port.offset),
        to_port.side,
    ))
}

fn paint_resize_handle(bounds: Bounds<Pixels>, theme: &AppTheme, window: &mut Window) {
    let size = px(10.0);
    let handle = Bounds::new(
        point(
            bounds.origin.x + bounds.size.width - size,
            bounds.origin.y + bounds.size.height - size,
        ),
        PixelSize::new(size, size),
    );
    window.paint_quad(
        fill(handle, theme.colors.canvas.edge_active)
            .corner_radii(px(f32::from(theme.style.radius.xs))),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contracts::GraphPort;
    use crate::contracts::PortId;
    use crate::contracts::PortSide;

    fn port(id: &str, side: PortSide, offset: f32) -> GraphPort {
        GraphPort {
            id: PortId::new(id),
            side,
            offset,
            ..GraphPort::default()
        }
    }

    fn node() -> GraphNode {
        GraphNode {
            id: NodeId::new("a"),
            position: Point::new(10.0, 20.0),
            size: Some(Size::new(200.0, 100.0)),
            ports: vec![
                port("right", PortSide::Right, 50.0),
                port("bottom", PortSide::Bottom, 100.0),
            ],
            ..GraphNode::default()
        }
    }

    #[test]
    fn port_dots_follow_drag_preview() {
        let node = node();
        let mut preview = Preview::default();
        preview
            .moved
            .insert(NodeId::new("a"), Point::new(40.0, 60.0));
        let viewport = Viewport {
            offset: Point::new(5.0, 7.0),
            zoom: 2.0,
        };
        let origin = point(px(3.0), px(4.0));
        let (position, size) = preview_geometry(&node, &preview);
        assert_eq!(
            node_ports(&node, position, size, origin, viewport),
            vec![
                point(px(3.0 + 240.0 * 2.0 + 5.0), px(4.0 + 110.0 * 2.0 + 7.0)),
                point(px(3.0 + 140.0 * 2.0 + 5.0), px(4.0 + 160.0 * 2.0 + 7.0)),
            ]
        );
    }

    #[test]
    fn port_dots_follow_resize_preview() {
        let node = node();
        let preview = Preview {
            resized: Some((NodeId::new("a"), Size::new(300.0, 240.0))),
            ..Preview::default()
        };
        let viewport = Viewport {
            offset: Point::new(5.0, 7.0),
            zoom: 2.0,
        };
        let origin = point(px(3.0), px(4.0));
        let (position, size) = preview_geometry(&node, &preview);
        assert_eq!(
            node_ports(&node, position, size, origin, viewport),
            vec![
                point(px(3.0 + 310.0 * 2.0 + 5.0), px(4.0 + 70.0 * 2.0 + 7.0)),
                point(px(3.0 + 110.0 * 2.0 + 5.0), px(4.0 + 260.0 * 2.0 + 7.0)),
            ]
        );
    }
}
