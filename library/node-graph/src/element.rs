use std::cell::Cell;
use std::cell::RefCell;
use std::collections::HashMap;
use std::panic::Location;
use std::rc::Rc;
use std::time::Duration;
use std::time::Instant;

use gpui_kit::AnyElement;
use gpui_kit::AnyWindowHandle;
use gpui_kit::App;
use gpui_kit::AppContext;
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
use gpui_kit::Hsla;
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
use gpui_kit::Task;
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
use crate::contracts::EdgePresentation;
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
type NodeColorResolver = Rc<dyn Fn(&NodeId, &App) -> Hsla>;

const PADDING_TOLERANCE: f32 = 0.5;
pub(crate) const VIEWPORT_SETTLE_DURATION: Duration = Duration::from_millis(120);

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
    far_zoom_blocks: Option<(f32, NodeColorResolver)>,
    controller: Option<GraphController>,
    edge_presentation: EdgePresentation,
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
            far_zoom_blocks: None,
            controller: None,
            edge_presentation: EdgePresentation::default(),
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

    pub fn far_zoom_blocks(
        mut self,
        max_zoom: f32,
        color_of: impl Fn(&NodeId, &App) -> Hsla + 'static,
    ) -> Self {
        self.far_zoom_blocks = Some((max_zoom, Rc::new(color_of)));
        self
    }

    pub fn controller(mut self, controller: &GraphController) -> Self {
        self.controller = Some(controller.clone());
        self
    }

    pub fn edge_presentation(mut self, presentation: EdgePresentation) -> Self {
        self.edge_presentation = presentation;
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
                far_zoom_blocks: self.far_zoom_blocks,
                controller: self.controller,
                edge_presentation: self.edge_presentation,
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
    far_zoom_blocks: Option<(f32, NodeColorResolver)>,
    controller: Option<GraphController>,
    edge_presentation: EdgePresentation,
}

pub(crate) struct CanvasFrame {
    bounds: Bounds<Pixels>,
    hitbox: Hitbox,
    inputs: Rc<FrameInputs>,
    interaction: Rc<RefCell<Interaction>>,
    theme: AppTheme,
    preview: Preview,
    nodes: Vec<PaintedNode>,
    batched_frames: render::FrameBatches,
    batched_ports: Vec<PixelPoint>,
    edges: Vec<PaintedEdge>,
    rem_size: Pixels,
    edge_skip_warned: Rc<Cell<bool>>,
    edge_batch_warned: Rc<Cell<bool>>,
    node_batch_warned: Rc<Cell<bool>>,
    edge_visible: bool,
    animate_edges: bool,
    edge_flow_phase_px: f32,
    inactive_edge_color: Hsla,
    active_edge_color: Hsla,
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
    edge_batch_warned: Rc<Cell<bool>>,
    node_batch_warned: Rc<Cell<bool>>,
    key_inputs: KeyInputs,
    key_subscription: Option<Subscription>,
    last_viewport: Option<Viewport>,
    last_viewport_change: Option<Instant>,
    viewport_settle_task: Option<Task<()>>,
    edge_flow_phase_px: f32,
    last_flow_tick: Option<Instant>,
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
            edge_batch_warned: Rc::new(Cell::new(false)),
            node_batch_warned: Rc::new(Cell::new(false)),
            key_inputs: Rc::new(RefCell::new(None)),
            key_subscription: None,
            last_viewport: None,
            last_viewport_change: None,
            viewport_settle_task: None,
            edge_flow_phase_px: 0.0,
            last_flow_tick: None,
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
        window.with_content_mask(
            Some(ContentMask {
                bounds: frame.bounds,
            }),
            |window| {
                if !render::paint_background(
                    frame.bounds,
                    inputs.viewport,
                    inputs.config.grid,
                    &frame.theme,
                    window,
                ) && !frame.edge_skip_warned.replace(true)
                {
                    warn!(count = 1, "grid path skipped, painted dots individually");
                }
                if frame.edge_visible
                    && !render::paint_edge_batch(
                        frame
                            .edges
                            .iter()
                            .filter(|edge| !edge.active)
                            .map(|edge| &edge.geometry),
                        inputs.viewport,
                        frame.bounds.origin,
                        edge_width,
                        frame.inactive_edge_color,
                        window,
                    )
                {
                    let mut skipped = 0;
                    for edge in frame.edges.iter().filter(|edge| !edge.active) {
                        if !render::paint_edge(
                            &edge.geometry,
                            inputs.viewport,
                            frame.bounds.origin,
                            edge_width,
                            frame.inactive_edge_color,
                            window,
                        ) {
                            skipped += 1;
                        }
                    }
                    if !frame.edge_batch_warned.replace(true) {
                        warn!(
                            skipped,
                            "edge batch path failed, painted inactive edges individually"
                        );
                    }
                }
                for edge in frame.edges.iter().filter(|edge| edge.active) {
                    let painted = if frame.animate_edges {
                        render::paint_edge_dashed(
                            &edge.geometry,
                            inputs.viewport,
                            frame.bounds.origin,
                            active_width,
                            frame.active_edge_color,
                            frame.edge_flow_phase_px,
                            window,
                        )
                    } else {
                        render::paint_edge(
                            &edge.geometry,
                            inputs.viewport,
                            frame.bounds.origin,
                            active_width,
                            frame.active_edge_color,
                            window,
                        )
                    };
                    if !painted && !frame.edge_skip_warned.replace(true) {
                        warn!(count = 1, "edge path skipped");
                    }
                }
                if !render::paint_node_batches(
                    &frame.batched_frames,
                    &frame.batched_ports,
                    &frame.theme,
                    window,
                ) && !frame.node_batch_warned.replace(true)
                {
                    warn!("node path skipped, painted the affected batch individually");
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
        if frame.animate_edges {
            window.request_animation_frame();
        }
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
        let cleared_hover = {
            let data = self.graph.read(cx);
            state
                .interaction
                .borrow_mut()
                .clear_hovered_if_missing(|id| data.node(id).is_some())
        };
        if cleared_hover {
            let handler = self.on_event.clone();
            window.defer(cx, move |window, cx| {
                trace!(event = "node_hovered", count = 0, "graph event emitted");
                if let Some(handler) = handler {
                    handler(GraphEvent::NodeHovered(None), window, cx);
                }
            });
        }
        let padding = f32::from(theme.style.space.node_padding);
        let view = Size::new(f32::from(bounds.size.width), f32::from(bounds.size.height));
        let visible = visible_world_rect(viewport, view, render::OVERSCAN_PX);
        let preview = state.interaction.borrow().preview().clone();
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);

        let far_zoom_color = self
            .far_zoom_blocks
            .as_ref()
            .filter(|(max_zoom, _)| viewport.zoom < *max_zoom)
            .map(|(_, color_of)| color_of);
        let mut batched_ports = Vec::new();
        let mut batched_frames = render::FrameBatches::new();
        let (node_data, painted_edges, visible_node_count) = {
            let data = self.graph.read(cx);
            let mut node_ids = data.nodes_in(visible);
            let visible_node_count = node_ids.len();
            if let Some(color_of) = far_zoom_color {
                let (per_node, batched) =
                    partition_visible_nodes(node_ids, &self.selection, &preview);
                node_ids = per_node;
                batched_frames = render::group_frames_by_color(batched.iter().filter_map(|id| {
                    let node = data.node(id)?;
                    let frame = node_bounds(bounds.origin, viewport, node.position, node.size);
                    batched_ports.extend(node.ports.iter().map(|port| {
                        port_screen(node.position, node.size, port, bounds.origin, viewport)
                    }));
                    Some((color_of(id, cx), frame))
                }));
            }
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
            let edges: Vec<PaintedEdge> = edge_ids
                .iter()
                .filter_map(|id| {
                    let edge = data.edge(id)?;
                    let active = self.selection.contains_edge(&edge.id)
                        || self.selection.contains_node(&edge.from.node)
                        || self.selection.contains_node(&edge.to.node)
                        || preview.moved.contains_key(&edge.from.node)
                        || preview.moved.contains_key(&edge.to.node)
                        || matches!(&preview.resized, Some((id, _)) if id == &edge.from.node || id == &edge.to.node)
                        || self.edge_presentation.highlighted_edges().contains(&edge.id);
                    if !self.edge_presentation.visible() && !active {
                        return None;
                    }
                    let geometry = preview_edge_geometry(data, edge, &preview)
                        .or_else(|| data.edge_geometry(id).cloned())?;
                    Some(PaintedEdge { geometry, active })
                })
                .collect();
            (nodes, edges, visible_node_count)
        };

        let now = cx.background_executor().now();
        let viewport_changed = state
            .last_viewport
            .is_some_and(|previous| previous != viewport);
        if viewport_changed {
            state.last_viewport_change = Some(now);
        }
        state.last_viewport = Some(viewport);
        let settle_remaining = state
            .last_viewport_change
            .map(|changed| {
                VIEWPORT_SETTLE_DURATION.saturating_sub(now.saturating_duration_since(changed))
            })
            .unwrap_or_default();
        let gesture_active = state.interaction.borrow().is_gesture_active();
        let has_visible_active_edges = painted_edges.iter().any(|edge| edge.active);
        let resumable = self.edge_presentation.animated()
            && !self.edge_presentation.reduced_motion()
            && has_visible_active_edges
            && !gesture_active
            && settle_remaining > Duration::ZERO;
        if !resumable {
            state.viewport_settle_task = None;
        } else if viewport_changed || state.viewport_settle_task.is_none() {
            state.viewport_settle_task = Some(spawn_settle_task(
                cx,
                window.window_handle(),
                settle_remaining,
            ));
        }
        let is_viewport_moving =
            viewport_changed || settle_remaining > Duration::ZERO || gesture_active;
        let animate_edges = should_animate_edges(
            &self.edge_presentation,
            is_viewport_moving,
            has_visible_active_edges,
        );
        if animate_edges {
            if let Some(last_tick) = state.last_flow_tick {
                let elapsed = now
                    .saturating_duration_since(last_tick)
                    .as_secs_f32()
                    .min(0.1);
                state.edge_flow_phase_px = (state.edge_flow_phase_px
                    + elapsed * render::EDGE_FLOW_SPEED_PX_PER_SEC)
                    .rem_euclid(render::EDGE_FLOW_PERIOD_PX);
            }
            state.last_flow_tick = Some(now);
            let active_edges = painted_edges.iter().filter(|edge| edge.active).count();
            trace!(
                phase_px = state.edge_flow_phase_px,
                active_edges, "edge flow frame requested"
            );
        } else {
            state.last_flow_tick = None;
        }
        let focus_active = !self.selection.is_empty()
            || !preview.moved.is_empty()
            || preview.resized.is_some()
            || !self.edge_presentation.highlighted_edges().is_empty();
        let (inactive_edge_color, active_edge_color) =
            resolve_edge_colors(&self.edge_presentation, focus_active, &theme);

        let rem_size = window.rem_size();
        let detail_level = self.detail_level.clone();
        let node_renderer = self.node_renderer.clone();
        let mut painted_nodes = Vec::with_capacity(node_data.len());
        for node in &node_data {
            let (position, size) = preview_geometry(node, &preview);
            let preview_resized = preview
                .resized
                .as_ref()
                .is_some_and(|(id, _)| id == &node.id);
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
            let layout_size = size.filter(|_| preview_resized || !node.size_is_provisional);
            let available = match layout_size {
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
            let last_reported = state.measured.get(&node.id);
            let report_differs = last_reported.is_none_or(|last| {
                (last.width - measured.width).abs() > PADDING_TOLERANCE
                    || (last.height - measured.height).abs() > PADDING_TOLERANCE
            });
            if !preview_resized && (layout_size.is_none() || size_differs) && report_differs {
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

        let inputs = Rc::new(FrameInputs {
            graph: self.graph.clone(),
            selection: self.selection.clone(),
            viewport,
            config,
            bounds,
            on_event: self.on_event.clone(),
            validator: self.validator.clone(),
            edge_presentation: self.edge_presentation.clone(),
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
            visible_nodes = visible_node_count,
            visible_edges = painted_edges.len(),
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
            batched_frames,
            batched_ports,
            edges: painted_edges,
            rem_size,
            edge_skip_warned: state.edge_skip_warned.clone(),
            edge_batch_warned: state.edge_batch_warned.clone(),
            node_batch_warned: state.node_batch_warned.clone(),
            edge_visible: self.edge_presentation.visible(),
            animate_edges,
            edge_flow_phase_px: state.edge_flow_phase_px,
            inactive_edge_color,
            active_edge_color,
        }
    }
}

pub(crate) fn should_animate_edges(
    presentation: &EdgePresentation,
    is_viewport_moving: bool,
    has_visible_active_edges: bool,
) -> bool {
    presentation.animated()
        && !presentation.reduced_motion()
        && !is_viewport_moving
        && has_visible_active_edges
}

pub(crate) fn resolve_edge_colors(
    presentation: &EdgePresentation,
    focus_active: bool,
    theme: &AppTheme,
) -> (Hsla, Hsla) {
    let active_color = presentation
        .active_color()
        .unwrap_or(theme.colors.canvas.edge_active);
    let mut inactive_color = theme.colors.canvas.edge;
    if focus_active {
        inactive_color.a *= render::DIMMED_EDGE_OPACITY;
    }
    (inactive_color, active_color)
}

fn spawn_settle_task(cx: &mut App, window: AnyWindowHandle, remaining: Duration) -> Task<()> {
    cx.spawn(async move |cx| {
        cx.background_executor().timer(remaining).await;
        if cx
            .update_window(window, |_, window, _| window.refresh())
            .is_err()
        {
            trace!("edge flow settle refresh skipped");
        }
    })
}

fn issue_reason(issue: ConfigIssue) -> &'static str {
    match issue {
        ConfigIssue::ZoomRange => "zoom_range",
        ConfigIssue::Snap => "snap",
        ConfigIssue::ConnectionRadius => "connection_radius",
        ConfigIssue::Viewport => "viewport",
    }
}

fn partition_visible_nodes(
    nodes: Vec<NodeId>,
    selection: &Selection,
    preview: &Preview,
) -> (Vec<NodeId>, Vec<NodeId>) {
    nodes.into_iter().partition(|id| {
        selection.contains_node(id)
            || preview.moved.contains_key(id)
            || preview.resized.as_ref().is_some_and(|(node, _)| node == id)
    })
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
    fn keeps_selected_moved_and_resized_nodes_out_of_batches() {
        let selected = NodeId::new("selected");
        let moved = NodeId::new("moved");
        let resized = NodeId::new("resized");
        let first = NodeId::new("first");
        let second = NodeId::new("second");
        let selection = Selection::new([selected.clone()], []);
        let preview = Preview {
            moved: HashMap::from([(moved.clone(), Point::new(10.0, 20.0))]),
            resized: Some((resized.clone(), Size::new(100.0, 50.0))),
            ..Preview::default()
        };
        let visible = vec![
            first.clone(),
            selected.clone(),
            moved.clone(),
            second.clone(),
            resized.clone(),
        ];
        assert_eq!(
            partition_visible_nodes(visible, &selection, &preview),
            (vec![selected, moved, resized], vec![first, second])
        );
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

    #[test]
    fn should_animate_edges_obeys_pause_and_idle_invariants() {
        for animated in [false, true] {
            for reduced_motion in [false, true] {
                for is_viewport_moving in [false, true] {
                    for has_visible_active_edges in [false, true] {
                        let presentation = EdgePresentation::new()
                            .with_animated(animated)
                            .with_reduced_motion(reduced_motion);
                        assert_eq!(
                            should_animate_edges(
                                &presentation,
                                is_viewport_moving,
                                has_visible_active_edges
                            ),
                            animated
                                && !reduced_motion
                                && !is_viewport_moving
                                && has_visible_active_edges
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn edge_stroke_colors_apply_active_override_and_focus_dimming() {
        let theme = ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None);
        let custom = Hsla {
            h: 0.5,
            s: 0.4,
            l: 0.3,
            a: 0.8,
        };
        let (inactive, active) = resolve_edge_colors(&EdgePresentation::new(), false, &theme);
        assert_eq!(active, theme.colors.canvas.edge_active);
        assert_eq!(inactive, theme.colors.canvas.edge);
        let (_, overridden) = resolve_edge_colors(
            &EdgePresentation::new().with_active_color(Some(custom)),
            false,
            &theme,
        );
        assert_eq!(overridden, custom);
        let (dimmed, _) = resolve_edge_colors(&EdgePresentation::new(), true, &theme);
        assert!((dimmed.a - theme.colors.canvas.edge.a * render::DIMMED_EDGE_OPACITY).abs() < 1e-6);
        assert_eq!(dimmed.h, theme.colors.canvas.edge.h);
        assert_eq!(dimmed.s, theme.colors.canvas.edge.s);
        assert_eq!(dimmed.l, theme.colors.canvas.edge.l);
    }
}
