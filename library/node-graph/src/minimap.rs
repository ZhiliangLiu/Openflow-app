use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::AnyElement;
use gpui_kit::App;
use gpui_kit::BorderStyle;
use gpui_kit::Bounds;
use gpui_kit::ContentMask;
use gpui_kit::Element;
use gpui_kit::ElementId;
use gpui_kit::Entity;
use gpui_kit::GlobalElementId;
use gpui_kit::Hitbox;
use gpui_kit::HitboxBehavior;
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
use theme::ThemePreference;
use theme::ThemeRegistry;

use crate::contracts::GraphEvent;
use crate::contracts::NodeId;
use crate::contracts::Point;
use crate::contracts::Rect;
use crate::contracts::Size;
use crate::controller::GraphController;
use crate::data::GraphData;
use crate::interaction::FrameInputs;
use crate::spatial::MarqueeRule;
use crate::spatial::marquee_selects;
use crate::viewport::ZoomRange;
use crate::viewport::screen_to_world;
use crate::viewport::wheel_zoom_factor;

type PixelPoint = gpui_kit::Point<Pixels>;

#[non_exhaustive]
pub struct MiniMap {
    id: ElementId,
    graph: Entity<GraphData>,
    controller: GraphController,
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
        }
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
            })
            .into_any_element()
    }
}

struct MiniMapCanvas {
    id: ElementId,
    graph: Entity<GraphData>,
    controller: GraphController,
}

struct MiniMapFrame {
    bounds: Bounds<Pixels>,
    theme: AppTheme,
    geometry: Rc<MiniMapGeometry>,
    state: Rc<RefCell<MiniMapState>>,
}

struct MiniMapGeometry {
    mapping: MiniMapMapping,
    nodes: Vec<MiniMapNode>,
    viewport: Option<Bounds<Pixels>>,
    hitbox: Hitbox,
}

struct MiniMapNode {
    id: NodeId,
    world: Rect,
    pixels: Bounds<Pixels>,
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
    dragging: bool,
}

impl MiniMapGeometry {
    fn node_at(&self, world: Point) -> Option<NodeId> {
        self.nodes
            .iter()
            .rev()
            .find(|node| rect_contains_point(node.world, world))
            .map(|node| node.id.clone())
    }
}

impl Element for MiniMapCanvas {
    type RequestLayoutState = ();
    type PrepaintState = MiniMapFrame;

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
        let state = match id {
            Some(global_id) => window.with_element_state(global_id, |state, _window| {
                let state: Rc<RefCell<MiniMapState>> = state.unwrap_or_default();
                (state.clone(), state)
            }),
            None => Rc::new(RefCell::new(MiniMapState::default())),
        };
        let theme = match cx.try_global::<AppTheme>() {
            Some(theme) => theme.clone(),
            None => ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
        };
        let inputs = self.controller.inputs();
        let (content, nodes) = {
            let graph = self.graph.read(cx);
            (
                graph.content_bounds(None),
                graph
                    .nodes()
                    .map(|node| {
                        (
                            node.id.clone(),
                            Rect::new(node.position, node.size.unwrap_or_default()),
                        )
                    })
                    .collect::<Vec<_>>(),
            )
        };
        let visible = inputs.as_ref().and_then(|inputs| visible_world(inputs));
        let union = match (content, visible) {
            (Some(content), Some(visible)) => content.union(&visible),
            (Some(content), None) => content,
            (None, Some(visible)) => visible,
            (None, None) => Rect::default(),
        };
        let mapping = mapping_for(bounds, union);
        let nodes = nodes
            .into_iter()
            .map(|(id, world)| MiniMapNode {
                id,
                world,
                pixels: mapping.rect_to_pixels(world),
            })
            .collect();
        let viewport = visible.map(|visible| mapping.rect_to_pixels(visible));
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let geometry = Rc::new(MiniMapGeometry {
            mapping,
            nodes,
            viewport,
            hitbox,
        });
        MiniMapFrame {
            bounds,
            theme,
            geometry,
            state,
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
        _cx: &mut App,
    ) {
        register_listeners(
            frame.geometry.clone(),
            frame.state.clone(),
            self.controller.clone(),
            window,
        );
        window.with_content_mask(
            Some(ContentMask {
                bounds: frame.bounds,
            }),
            |window| {
                window.paint_quad(fill(frame.bounds, frame.theme.colors.surface.panel));
                for node in &frame.geometry.nodes {
                    window.paint_quad(quad(
                        node.pixels,
                        2.0,
                        frame.theme.colors.surface.node,
                        px(1.0),
                        frame.theme.colors.border.default,
                        BorderStyle::Solid,
                    ));
                }
                if let Some(viewport) = frame.geometry.viewport {
                    window.paint_quad(quad(
                        viewport,
                        0.0,
                        transparent_black(),
                        px(1.0),
                        frame.theme.colors.canvas.edge_active,
                        BorderStyle::Solid,
                    ));
                }
            },
        );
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
    window.on_mouse_event(move |_event: &MouseUpEvent, phase, _window, _cx| {
        if !phase.bubble() {
            return;
        }
        up_state.borrow_mut().dragging = false;
    });

    let exit_state = state;
    let exit_controller = controller.clone();
    window.on_mouse_event(move |_event: &MouseExitEvent, phase, window, cx| {
        if !phase.bubble() {
            return;
        }
        let had_hover = {
            let mut state = exit_state.borrow_mut();
            state.dragging = false;
            state.hovered.take().is_some()
        };
        if had_hover {
            exit_controller.emit(GraphEvent::MiniMapNodeHovered(None), window, cx);
        }
    });

    let scroll_geometry = geometry.clone();
    let scroll_controller = controller.clone();
    window.on_mouse_event(move |event: &ScrollEvent, phase, window, _cx| {
        if !phase.bubble() || !scroll_geometry.hitbox.is_hovered(window) {
            return;
        }
        handle_scroll(&scroll_geometry, &scroll_controller, event, window);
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
    if event.button != MouseButton::Left {
        return;
    }
    state.borrow_mut().dragging = true;
    let world = geometry.mapping.pixel_to_world(event.position);
    if let Some(id) = geometry.node_at(world) {
        let event = if event.click_count >= 2 {
            GraphEvent::MiniMapNodeActivated(id)
        } else {
            GraphEvent::MiniMapNodeClicked(id)
        };
        controller.emit(event, window, cx);
    }
    controller.center_on(world, None, window);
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
        geometry.node_at(world)
    } else {
        None
    };
    let (changed, dragging) = {
        let mut state = state.borrow_mut();
        let changed = state.hovered != hovered;
        state.hovered = hovered.clone();
        if event.pressed_button.is_none() {
            state.dragging = false;
        }
        (changed, state.dragging)
    };
    if changed {
        controller.emit(GraphEvent::MiniMapNodeHovered(hovered), window, cx);
    }
    if dragging && event.pressed_button == Some(MouseButton::Left) {
        controller.center_on(world, None, window);
    }
}

fn handle_scroll(
    geometry: &MiniMapGeometry,
    controller: &GraphController,
    event: &ScrollEvent,
    window: &mut Window,
) {
    let Some(inputs) = controller.inputs() else {
        return;
    };
    let world = geometry.mapping.pixel_to_world(event.position);
    let factor = match &event.delta {
        ScrollDelta::Pixels(delta) => wheel_zoom_factor(Some(f32::from(delta.y)), None),
        ScrollDelta::Lines(delta) => wheel_zoom_factor(None, Some(delta.y)),
    };
    let range = ZoomRange::from_config(&inputs.config);
    let zoom = range.clamp(inputs.viewport.zoom * factor);
    controller.center_on(world, Some(zoom), window);
}

fn rect_contains_point(rect: Rect, point: Point) -> bool {
    marquee_selects(
        Rect::new(point, Size::default()),
        rect,
        MarqueeRule::Contain,
    )
}

fn visible_world(inputs: &FrameInputs) -> Option<Rect> {
    let width = f32::from(inputs.bounds.size.width);
    let height = f32::from(inputs.bounds.size.height);
    if width <= 0.0 || height <= 0.0 {
        return None;
    }
    Some(Rect::from_corners(
        screen_to_world(inputs.viewport, Point::new(0.0, 0.0)),
        screen_to_world(inputs.viewport, Point::new(width, height)),
    ))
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
