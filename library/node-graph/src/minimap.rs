use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::AnyElement;
use gpui_kit::App;
use gpui_kit::BorderStyle;
use gpui_kit::Bounds;
use gpui_kit::ContentMask;
use gpui_kit::Corners;
use gpui_kit::Element;
use gpui_kit::ElementId;
use gpui_kit::Entity;
use gpui_kit::GlobalElementId;
use gpui_kit::Hitbox;
use gpui_kit::HitboxBehavior;
use gpui_kit::Hsla;
use gpui_kit::InspectorElementId;
use gpui_kit::IntoElement;
use gpui_kit::LayoutId;
use gpui_kit::MouseButton;
use gpui_kit::MouseDownEvent;
use gpui_kit::MouseExitEvent;
use gpui_kit::MouseMoveEvent;
use gpui_kit::MouseUpEvent;
use gpui_kit::ParentElement;
use gpui_kit::Pixels;
use gpui_kit::ScrollDelta;
use gpui_kit::ScrollEvent;
use gpui_kit::Size as PixelSize;
use gpui_kit::Styled;
use gpui_kit::Window;
use gpui_kit::div;
use gpui_kit::fill;
use gpui_kit::point;
use gpui_kit::px;
use gpui_kit::quad;
use gpui_kit::transparent_black;
use theme::AppTheme;
use theme::Elevation;
use theme::ThemePreference;
use theme::ThemeRegistry;

use crate::contracts::GraphEvent;
use crate::contracts::NodeId;
use crate::contracts::Point;
use crate::contracts::Rect;
use crate::contracts::Size;
use crate::controller::GraphController;
use crate::data::GraphData;
use crate::interaction::DRAG_THRESHOLD_PX;
use crate::interaction::FrameInputs;
use crate::perf::GraphPerfSink;
use crate::perf::MinimapSample;
use crate::perf::PhaseTimer;
use crate::viewport::ViewportInsets;
use crate::viewport::ZoomRange;
use crate::viewport::center_viewport;
use crate::viewport::wheel_zoom_factor;

type PixelPoint = gpui_kit::Point<Pixels>;

const MINIMAP_NODE_FILL_OPACITY: f32 = 0.55;
const MINIMAP_VIEWPORT_FILL_OPACITY: f32 = 0.50;

fn minimap_node_style(theme: &AppTheme) -> (Hsla, Hsla) {
    (
        theme.colors.canvas.port.opacity(MINIMAP_NODE_FILL_OPACITY),
        theme.border_strong(),
    )
}

fn minimap_viewport_style(theme: &AppTheme) -> (Hsla, Hsla) {
    (
        theme.colors.accent.subtle.opacity(MINIMAP_VIEWPORT_FILL_OPACITY),
        theme.colors.canvas.edge_active,
    )
}

#[non_exhaustive]
pub struct MiniMap {
    id: ElementId,
    graph: Entity<GraphData>,
    controller: GraphController,
    hide_when_fitted: bool,
    perf: Option<Rc<dyn GraphPerfSink>>,
}

impl MiniMap {
    pub fn new(
        id: impl Into<ElementId>,
        graph: Entity<GraphData>,
        controller: &GraphController,
    ) -> Self {
        Self {
            id: id.into(),
            graph,
            controller: controller.clone(),
            hide_when_fitted: false,
            perf: None,
        }
    }

    pub fn hide_when_fitted(mut self) -> Self {
        self.hide_when_fitted = true;
        self
    }

    pub fn perf_sink(mut self, sink: Rc<dyn GraphPerfSink>) -> Self {
        self.perf = Some(sink);
        self
    }
}

impl IntoElement for MiniMap {
    type Element = AnyElement;

    fn into_element(self) -> Self::Element {
        div()
            .size_full()
            .child(MiniMapCanvas {
                id: self.id,
                graph: self.graph,
                controller: self.controller,
                hide_when_fitted: self.hide_when_fitted,
                perf: self.perf,
            })
            .into_any_element()
    }
}

struct MiniMapCanvas {
    id: ElementId,
    graph: Entity<GraphData>,
    controller: GraphController,
    hide_when_fitted: bool,
    perf: Option<Rc<dyn GraphPerfSink>>,
}

struct MiniMapFrame {
    bounds: Bounds<Pixels>,
    theme: AppTheme,
    geometry: Rc<MiniMapGeometry>,
    state: Rc<RefCell<MiniMapState>>,
    prepaint_us: u64,
}

struct MiniMapGeometry {
    mapping: MiniMapMapping,
    nodes: Rc<Vec<MiniMapNode>>,
    viewport: Option<Bounds<Pixels>>,
    hitbox: Hitbox,
}

struct MiniMapNode {
    id: NodeId,
    pixels: Bounds<Pixels>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct MiniMapSnapshotKey {
    graph_identity: u64,
    geometry_version: u64,
    appearance_version: u64,
    world_bits: [u32; 4],
    bounds_bits: [u32; 4],
    minimum_bits: u32,
}

impl MiniMapSnapshotKey {
    fn new(
        graph_identity: u64,
        graph: &GraphData,
        world_bounds: Rect,
        bounds: Bounds<Pixels>,
        minimum: Pixels,
    ) -> Self {
        Self {
            graph_identity,
            geometry_version: graph.geometry_version(),
            appearance_version: graph.appearance_version(),
            world_bits: [
                world_bounds.origin.x.to_bits(),
                world_bounds.origin.y.to_bits(),
                world_bounds.size.width.to_bits(),
                world_bounds.size.height.to_bits(),
            ],
            bounds_bits: [
                f32::from(bounds.origin.x).to_bits(),
                f32::from(bounds.origin.y).to_bits(),
                f32::from(bounds.size.width).to_bits(),
                f32::from(bounds.size.height).to_bits(),
            ],
            minimum_bits: f32::from(minimum).to_bits(),
        }
    }
}

struct MiniMapSnapshot {
    key: MiniMapSnapshotKey,
    mapping: MiniMapMapping,
    nodes: Rc<Vec<MiniMapNode>>,
}

#[derive(Clone, Copy)]
struct MiniMapMapping {
    scale: f32,
    world_origin: Point,
    pixel_origin: PixelPoint,
}

impl MiniMapMapping {
    fn world_to_pixel(&self, world: Point) -> PixelPoint {
        point(
            self.pixel_origin.x + px((world.x - self.world_origin.x) * self.scale),
            self.pixel_origin.y + px((world.y - self.world_origin.y) * self.scale),
        )
    }

    fn pixel_to_world(&self, pixel: PixelPoint) -> Point {
        Point::new(
            (f32::from(pixel.x - self.pixel_origin.x)) / self.scale + self.world_origin.x,
            (f32::from(pixel.y - self.pixel_origin.y)) / self.scale + self.world_origin.y,
        )
    }

    fn rect_to_pixels(&self, rect: Rect) -> Bounds<Pixels> {
        let origin = self.world_to_pixel(rect.origin);
        let end = self.world_to_pixel(Point::new(rect.right(), rect.bottom()));
        Bounds::new(origin, PixelSize::new(end.x - origin.x, end.y - origin.y))
    }
}

#[derive(Default)]
struct MiniMapState {
    hovered: Option<NodeId>,
    pressed: Option<PixelPoint>,
    dragging: bool,
    snapshot: Option<MiniMapSnapshot>,
    snapshot_rebuilds: u64,
    snapshot_hits: u64,
}

impl MiniMapState {
    fn resolve_snapshot(
        &mut self,
        graph_identity: u64,
        graph: &GraphData,
        content: Option<Rect>,
        visible: Option<Rect>,
        bounds: Bounds<Pixels>,
        minimum: Pixels,
    ) -> (MiniMapMapping, Rc<Vec<MiniMapNode>>) {
        let union = match (content, visible) {
            (Some(content), Some(visible)) => content.union(&visible),
            (Some(content), None) => content,
            (None, Some(visible)) => visible,
            (None, None) => Rect::default(),
        };
        let key = MiniMapSnapshotKey::new(graph_identity, graph, union, bounds, minimum);
        if let Some(snapshot) = &self.snapshot
            && snapshot.key == key
        {
            self.snapshot_hits = self.snapshot_hits.wrapping_add(1);
            return (snapshot.mapping, snapshot.nodes.clone());
        }
        let mapping = mapping_for(bounds, union);
        let mut occupied_cells = std::collections::HashSet::new();
        let decimate = graph.node_count() > 400;
        let mut nodes = Vec::with_capacity(graph.node_count().min(512));
        for node in graph.nodes() {
            let world = Rect::new(node.position, node.size.unwrap_or_default());
            let mut pixels = mapping.rect_to_pixels(world);
            if decimate {
                let cell = (
                    (f32::from(pixels.origin.x) * 0.5).floor() as i32,
                    (f32::from(pixels.origin.y) * 0.5).floor() as i32,
                );
                if !occupied_cells.insert(cell) {
                    continue;
                }
            }
            if pixels.size.width < minimum || pixels.size.height < minimum {
                pixels = pixels.dilate(minimum);
            }
            nodes.push(MiniMapNode {
                id: node.id.clone(),
                pixels,
            });
        }
        let nodes = Rc::new(nodes);
        self.snapshot = Some(MiniMapSnapshot {
            key,
            mapping,
            nodes: nodes.clone(),
        });
        self.snapshot_rebuilds = self.snapshot_rebuilds.wrapping_add(1);
        (mapping, nodes)
    }
}

impl MiniMapGeometry {
    fn node_at(&self, position: PixelPoint) -> Option<NodeId> {
        self.nodes
            .iter()
            .rev()
            .find(|node| node.pixels.contains(&position))
            .map(|node| node.id.clone())
    }
}

impl Element for MiniMapCanvas {
    type RequestLayoutState = ();
    type PrepaintState = Option<MiniMapFrame>;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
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
        let measure = self.perf.as_ref().is_some_and(|perf| perf.detailed());
        let mut prepaint_timer = PhaseTimer::start(measure);
        let state = match id {
            Some(global_id) => window.with_element_state(global_id, |state, _window| {
                let state: Rc<RefCell<MiniMapState>> = state.unwrap_or_default();
                (state.clone(), state)
            }),
            None => Rc::new(RefCell::new(MiniMapState::default())),
        };
        let inputs = self.controller.inputs();
        let insets = self.controller.viewport_insets();
        let graph = self.graph.read(cx);
        let content = graph.content_bounds(None);
        let visible = inputs
            .as_ref()
            .and_then(|inputs| visible_world(inputs, insets));
        if self.hide_when_fitted
            && state.borrow().pressed.is_none()
            && content.is_none_or(|bounds| visible.is_some_and(|view| view.contains_rect(&bounds)))
        {
            let had_hover = state.borrow_mut().hovered.take().is_some();
            if had_hover {
                let controller = self.controller.clone();
                window.defer(cx, move |window, cx| {
                    controller.emit(GraphEvent::MiniMapNodeHovered(None), window, cx);
                });
            }
            return None;
        }
        let theme = match cx.try_global::<AppTheme>() {
            Some(theme) => theme.clone(),
            None => ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
        };
        let minimum = theme.style.focus_ring_width();
        let graph_identity = self.graph.entity_id().as_non_zero_u64().get();
        let (mapping, nodes) = state
            .borrow_mut()
            .resolve_snapshot(graph_identity, graph, content, visible, bounds, minimum);
        let viewport = visible.map(|visible| mapping.rect_to_pixels(visible));
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::BlockMouse);
        let geometry = Rc::new(MiniMapGeometry {
            mapping,
            nodes,
            viewport,
            hitbox,
        });
        Some(MiniMapFrame {
            bounds,
            theme,
            geometry,
            state,
            prepaint_us: prepaint_timer.elapsed_us(),
        })
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        frame: &mut Self::PrepaintState,
        window: &mut Window,
        _cx: &mut App,
    ) {
        let Some(frame) = frame else {
            return;
        };
        let mut paint_timer =
            PhaseTimer::start(self.perf.as_ref().is_some_and(|perf| perf.detailed()));
        register_listeners(
            frame.geometry.clone(),
            frame.state.clone(),
            self.controller.clone(),
            window,
        );
        let radius = frame.theme.style.radius.sm;
        let shadows = frame.theme.floating_shadow(Elevation::Popover);
        window.paint_drop_shadows(frame.bounds, Corners::all(radius), &shadows);
        window.paint_quad(quad(
            frame.bounds,
            Corners::all(radius),
            frame.theme.colors.surface.raised,
            frame.theme.style.border.width,
            frame.theme.colors.border.default,
            BorderStyle::Solid,
        ));
        window.with_content_mask(
            Some(ContentMask {
                bounds: frame.bounds,
            }),
            |window| {
                let (viewport_fill, viewport_outline) = minimap_viewport_style(&frame.theme);
                if let Some(viewport) = frame.geometry.viewport {
                    window.paint_quad(
                        fill(viewport, viewport_fill).corner_radii(frame.theme.style.radius.xs),
                    );
                }
                let (node_fill, node_border) = minimap_node_style(&frame.theme);
                for node in frame.geometry.nodes.iter() {
                    window.paint_quad(quad(
                        node.pixels,
                        frame.theme.style.radius.xs,
                        node_fill,
                        px(1.0),
                        node_border,
                        BorderStyle::Solid,
                    ));
                }
                if let Some(viewport) = frame.geometry.viewport {
                    window.paint_quad(quad(
                        viewport,
                        frame.theme.style.radius.xs,
                        transparent_black(),
                        frame.theme.style.border.width,
                        viewport_outline,
                        BorderStyle::Solid,
                    ));
                }
            },
        );
        window.paint_inset_shadows(frame.bounds, Corners::all(radius), &shadows);
        if let Some(perf) = &self.perf {
            perf.minimap(MinimapSample::new(
                frame.prepaint_us,
                paint_timer.elapsed_us(),
                frame.geometry.nodes.len(),
            ));
        }
    }
}

fn register_listeners(
    geometry: Rc<MiniMapGeometry>,
    state: Rc<RefCell<MiniMapState>>,
    controller: GraphController,
    window: &mut Window,
) {
    let down_geometry = geometry.clone();
    let down_state = state.clone();
    let down_controller = controller.clone();
    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
        if !phase.bubble() || !down_geometry.hitbox.is_hovered(window) {
            return;
        }
        handle_down(
            &down_geometry,
            &down_state,
            &down_controller,
            event,
            window,
            cx,
        );
    });

    let move_geometry = geometry.clone();
    let move_state = state.clone();
    let move_controller = controller.clone();
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
        if !phase.bubble() {
            return;
        }
        let inside = move_geometry.hitbox.is_hovered(window);
        handle_move(
            &move_geometry,
            &move_state,
            &move_controller,
            event,
            inside,
            window,
            cx,
        );
    });

    let up_state = state.clone();
    let up_geometry = geometry.clone();
    let up_controller = controller.clone();
    window.on_mouse_event(move |event: &MouseUpEvent, phase, window, _cx| {
        if !phase.bubble() || event.button != MouseButton::Left {
            return;
        }
        let mut state = up_state.borrow_mut();
        let Some(pressed) = state.pressed.take() else {
            return;
        };
        if std::mem::take(&mut state.dragging) {
            window.refresh();
        } else if up_geometry.hitbox.is_hovered(window) {
            if let Some(id) = up_geometry.node_at(pressed) {
                up_controller.focus_node(id, window);
            } else {
                let world = up_geometry.mapping.pixel_to_world(pressed);
                up_controller.center_on(world, None, window);
            }
        }
    });

    let exit_state = state;
    let exit_controller = controller.clone();
    window.on_mouse_event(move |_event: &MouseExitEvent, phase, window, cx| {
        if !phase.bubble() {
            return;
        }
        let had_hover = {
            let mut state = exit_state.borrow_mut();
            state.pressed = None;
            state.dragging = false;
            state.hovered.take().is_some()
        };
        if had_hover {
            exit_controller.emit(GraphEvent::MiniMapNodeHovered(None), window, cx);
        }
    });

    let scroll_geometry = geometry.clone();
    let scroll_controller = controller.clone();
    window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
        if !phase.bubble() || !scroll_geometry.hitbox.is_hovered(window) {
            return;
        }
        scroll_controller.cancel_viewport_transition(window, cx);
        handle_scroll(&scroll_geometry, &scroll_controller, event, window, cx);
    });
}

fn handle_down(
    geometry: &MiniMapGeometry,
    state: &Rc<RefCell<MiniMapState>>,
    controller: &GraphController,
    event: &MouseDownEvent,
    window: &mut Window,
    cx: &mut App,
) {
    controller.cancel_viewport_transition(window, cx);
    if event.button != MouseButton::Left {
        return;
    }
    state.borrow_mut().pressed = Some(event.position);
    if let Some(id) = geometry.node_at(event.position) {
        let event = if event.click_count >= 2 {
            GraphEvent::MiniMapNodeActivated(id)
        } else {
            GraphEvent::MiniMapNodeClicked(id)
        };
        controller.emit(event, window, cx);
    }
}

fn handle_move(
    geometry: &MiniMapGeometry,
    state: &Rc<RefCell<MiniMapState>>,
    controller: &GraphController,
    event: &MouseMoveEvent,
    inside: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let world = geometry.mapping.pixel_to_world(event.position);
    let hovered = if inside {
        geometry.node_at(event.position)
    } else {
        None
    };
    let (changed, dragging) = {
        let mut state = state.borrow_mut();
        let changed = state.hovered != hovered;
        state.hovered = hovered.clone();
        if event.pressed_button != Some(MouseButton::Left) {
            state.pressed = None;
            state.dragging = false;
        } else if let Some(start) = state.pressed {
            let delta = event.position - start;
            state.dragging |= f32::from(delta.x).hypot(f32::from(delta.y)) >= DRAG_THRESHOLD_PX;
        }
        (changed, state.dragging)
    };
    if changed {
        controller.emit(GraphEvent::MiniMapNodeHovered(hovered), window, cx);
    }
    if dragging && event.pressed_button == Some(MouseButton::Left) {
        controller.cancel_viewport_transition(window, cx);
        if let Some(inputs) = controller.inputs() {
            center_now(controller, &inputs, world, inputs.viewport.zoom, window, cx);
        }
    }
}

fn handle_scroll(
    geometry: &MiniMapGeometry,
    controller: &GraphController,
    event: &ScrollEvent,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(inputs) = controller.inputs() else {
        return;
    };
    let world = geometry.mapping.pixel_to_world(event.position);
    let factor = match &event.delta {
        ScrollDelta::Pixels(delta) => wheel_zoom_factor(Some(f32::from(delta.y)), None),
        ScrollDelta::Lines(delta) | ScrollDelta::Pages(delta) => {
            wheel_zoom_factor(None, Some(delta.y))
        }
    };
    let zoom = inputs.viewport.zoom * factor;
    center_now(controller, &inputs, world, zoom, window, cx);
}

fn center_now(
    controller: &GraphController,
    inputs: &FrameInputs,
    world: Point,
    zoom: f32,
    window: &mut Window,
    cx: &mut App,
) {
    let size = inputs.bounds.size;
    let view = Size::new(f32::from(size.width), f32::from(size.height));
    let viewport = center_viewport(
        world,
        zoom,
        view,
        ZoomRange::from_config(&inputs.config),
        controller.viewport_insets(),
    );
    controller.emit(GraphEvent::ViewportChanged(viewport), window, cx);
}

fn visible_world(inputs: &FrameInputs, insets: ViewportInsets) -> Option<Rect> {
    let width = f32::from(inputs.bounds.size.width);
    let height = f32::from(inputs.bounds.size.height);
    if width <= 0.0 || height <= 0.0 {
        return None;
    }
    Some(insets.visible_world(inputs.viewport, Size::new(width, height)))
}

fn mapping_for(bounds: Bounds<Pixels>, world: Rect) -> MiniMapMapping {
    let width = f32::from(bounds.size.width);
    let height = f32::from(bounds.size.height);
    let scale_x = if world.size.width > 0.0 {
        width / world.size.width
    } else {
        f32::INFINITY
    };
    let scale_y = if world.size.height > 0.0 {
        height / world.size.height
    } else {
        f32::INFINITY
    };
    let scale = scale_x.min(scale_y);
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let drawn_width = world.size.width * scale;
    let drawn_height = world.size.height * scale;
    let origin_x = f32::from(bounds.origin.x) + (width - drawn_width) / 2.0;
    let origin_y = f32::from(bounds.origin.y) + (height - drawn_height) / 2.0;
    MiniMapMapping {
        scale,
        world_origin: world.origin,
        pixel_origin: point(px(origin_x), px(origin_y)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contracts::{GraphDelta, GraphNode, NodePatch};
    use theme::AppearanceMode;

    #[test]
    fn minimap_silhouettes_and_viewport_tint_stay_legible_in_both_modes() {
        let registry = theme::ThemeRegistry::with_builtins();
        for appearance in [AppearanceMode::Light, AppearanceMode::Dark] {
            let mut preference = theme::ThemePreference::default();
            preference.appearance = appearance;
            let resolved = registry.resolve(&preference, None);
            let (node_fill, node_border) = minimap_node_style(&resolved);
            assert_ne!(node_fill, resolved.colors.surface.node);
            assert_ne!(node_border, resolved.colors.border.default);
            let (viewport_fill, viewport_outline) = minimap_viewport_style(&resolved);
            assert!(viewport_fill.a < resolved.colors.accent.subtle.a);
            assert_ne!(viewport_outline, resolved.colors.surface.raised);
        }
    }

    fn test_node(id: &str, x: f32, y: f32, width: f32, height: f32) -> GraphNode {
        let mut node = GraphNode::default();
        node.id = NodeId::new(id);
        node.position = Point::new(x, y);
        node.size = Some(Size::new(width, height));
        node
    }

    #[test]
    fn minimap_snapshot_hits_cache_within_content_and_invalidates_on_pan_out_of_bounds() {
        let mut graph = GraphData::new(
            vec![
                test_node("a", 0.0, 0.0, 200.0, 100.0),
                test_node("b", 800.0, 600.0, 200.0, 100.0),
            ],
            Vec::new(),
        );
        let bounds = Bounds::new(point(px(0.0), px(0.0)), PixelSize::new(px(200.0), px(140.0)));
        let minimum = px(2.0);
        let content = graph.content_bounds(None);
        let mut state = MiniMapState::default();

        let inside_first = Some(Rect::new(Point::new(100.0, 100.0), Size::new(300.0, 200.0)));
        let (_, first_nodes) = state.resolve_snapshot(1, &graph, content, inside_first, bounds, minimum);
        assert_eq!(state.snapshot_rebuilds, 1);
        assert_eq!(state.snapshot_hits, 0);

        let inside_second = Some(Rect::new(Point::new(250.0, 200.0), Size::new(300.0, 200.0)));
        let (_, second_nodes) = state.resolve_snapshot(1, &graph, content, inside_second, bounds, minimum);
        assert_eq!(state.snapshot_rebuilds, 1);
        assert_eq!(state.snapshot_hits, 1);
        assert!(Rc::ptr_eq(&first_nodes, &second_nodes));

        let outside = Some(Rect::new(Point::new(1400.0, 900.0), Size::new(300.0, 200.0)));
        let (_, third_nodes) = state.resolve_snapshot(1, &graph, content, outside, bounds, minimum);
        assert_eq!(state.snapshot_rebuilds, 2);
        assert!(!Rc::ptr_eq(&second_nodes, &third_nodes));

        let _ = graph.apply_delta(GraphDelta {
            update_nodes: vec![NodePatch {
                id: NodeId::new("a"),
                position: Some(Point::new(20.0, 10.0)),
                ..NodePatch::default()
            }],
            ..GraphDelta::default()
        });
        let updated_content = graph.content_bounds(None);
        let (_, fourth_nodes) = state.resolve_snapshot(1, &graph, updated_content, outside, bounds, minimum);
        assert_eq!(state.snapshot_rebuilds, 3);
        assert!(!Rc::ptr_eq(&third_nodes, &fourth_nodes));
    }
}
