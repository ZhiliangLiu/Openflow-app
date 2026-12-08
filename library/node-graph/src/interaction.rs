use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::App;
use gpui_kit::Hitbox;
use gpui_kit::KeystrokeEvent;
use gpui_kit::Modifiers;
use gpui_kit::MouseButton;
use gpui_kit::MouseDownEvent;
use gpui_kit::MouseExitEvent;
use gpui_kit::MouseMoveEvent;
use gpui_kit::MouseUpEvent;
use gpui_kit::PinchEvent;
use gpui_kit::Pixels;
use gpui_kit::ScrollDelta;
use gpui_kit::ScrollEvent;
use gpui_kit::Window;
use gpui_kit::point;
use gpui_kit::px;
use tracing::trace;

use crate::contracts::EdgeId;
use crate::contracts::EdgePresentation;
use crate::contracts::GraphConfig;
use crate::contracts::GraphEvent;
use crate::contracts::GraphTarget;
use crate::contracts::GraphTool;
use crate::contracts::NodeId;
use crate::contracts::Point;
use crate::contracts::PortRef;
use crate::contracts::Rect;
use crate::contracts::Selection;
use crate::contracts::Size;
use crate::contracts::Viewport;
use crate::data::GraphData;
use crate::element::ConnectionValidator;
use crate::element::EventHandler;
use crate::viewport::ZoomRange;
use crate::viewport::pan_by;
use crate::viewport::pinch_zoom_factor;
use crate::viewport::screen_to_world;
use crate::viewport::snap_point;
use crate::viewport::wheel_zoom_factor;
use crate::viewport::world_to_screen;
use crate::viewport::zoom_at;

pub(crate) const DRAG_THRESHOLD_PX: f32 = 1.0;
pub(crate) const PORT_HIT_RADIUS_PX: f32 = 8.0;
pub(crate) const EDGE_HIT_TOLERANCE_PX: f32 = 20.0;
pub(crate) const RESIZE_HANDLE_PX: f32 = 10.0;
pub(crate) const MIN_NODE_SIZE: f32 = 10.0;

type PixelPoint = gpui_kit::Point<Pixels>;

#[derive(Default)]
pub(crate) struct Interaction {
    preview: Preview,
    state: GestureState,
    hovered_node: Option<NodeId>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Preview {
    pub(crate) moved: HashMap<NodeId, Point>,
    pub(crate) resized: Option<(NodeId, Size)>,
    pub(crate) connection: Option<ConnectionPreview>,
    pub(crate) marquee: Option<Rect>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ConnectionPreview {
    pub(crate) from: PortRef,
    pub(crate) end: Point,
    pub(crate) target: Option<PortRef>,
    pub(crate) valid: bool,
}

pub(crate) struct FrameInputs {
    pub(crate) graph: gpui_kit::Entity<GraphData>,
    pub(crate) selection: Selection,
    pub(crate) viewport: Viewport,
    pub(crate) config: GraphConfig,
    pub(crate) bounds: gpui_kit::Bounds<Pixels>,
    pub(crate) on_event: Option<EventHandler>,
    pub(crate) validator: Option<ConnectionValidator>,
    pub(crate) edge_presentation: EdgePresentation,
}

#[derive(Clone, Debug, Default, PartialEq)]
enum GestureState {
    #[default]
    Idle,
    Pressed(Pressed),
    DraggingNodes(DraggingNodes),
    ResizingNode(ResizingNode),
    Connecting(Connecting),
    Marquee(Marquee),
    Panning(Panning),
}

#[derive(Clone, Debug, PartialEq)]
struct Pressed {
    target: PressTarget,
    button: MouseButton,
    start_screen: PixelPoint,
    start_world: Point,
    start_viewport: Viewport,
}

#[derive(Clone, Debug, PartialEq)]
enum PressTarget {
    Port(PortRef),
    Resize(NodeId),
    Node(NodeId),
    Edge(EdgeId),
    Canvas,
}

#[derive(Clone, Debug, PartialEq)]
struct DraggingNodes {
    start_world: Point,
    nodes: Vec<(NodeId, Point)>,
}

#[derive(Clone, Debug, PartialEq)]
struct ResizingNode {
    node: NodeId,
    start_size: Size,
    start_screen: PixelPoint,
}

#[derive(Clone, Debug, PartialEq)]
struct Connecting {
    from: PortRef,
    target: Option<PortRef>,
    valid: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct Marquee {
    start_world: Point,
    last_selection: Selection,
}

#[derive(Clone, Debug, PartialEq)]
struct Panning {
    start_screen: PixelPoint,
    start_viewport: Viewport,
}

impl Interaction {
    pub(crate) fn preview(&self) -> &Preview {
        &self.preview
    }

    pub(crate) fn is_gesture_active(&self) -> bool {
        !matches!(self.state, GestureState::Idle | GestureState::Pressed(_))
    }

    pub(crate) fn clear_hovered_if_missing(&mut self, exists: impl Fn(&NodeId) -> bool) -> bool {
        if self.hovered_node.as_ref().is_some_and(|id| !exists(id)) {
            self.hovered_node = None;
            true
        } else {
            false
        }
    }
}

pub(crate) fn register_listeners(
    interaction: Rc<RefCell<Interaction>>,
    hitbox: Hitbox,
    inputs: Rc<FrameInputs>,
    window: &mut Window,
) {
    let down_interaction = interaction.clone();
    let down_inputs = inputs.clone();
    let down_hitbox = hitbox.clone();
    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
        if !phase.bubble() || !down_hitbox.is_hovered(window) {
            return;
        }
        handle_mouse_down(&down_interaction, &down_inputs, event, window, cx);
    });

    let move_interaction = interaction.clone();
    let move_inputs = inputs.clone();
    let move_hitbox = hitbox.clone();
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
        if !phase.bubble() {
            return;
        }
        let inside = move_hitbox.is_hovered(window);
        handle_mouse_move(&move_interaction, &move_inputs, event, inside, window, cx);
    });

    let exit_interaction = interaction.clone();
    let exit_inputs = inputs.clone();
    window.on_mouse_event(move |_event: &MouseExitEvent, phase, window, cx| {
        if !phase.bubble() {
            return;
        }
        let had_hover = exit_interaction.borrow_mut().hovered_node.take().is_some();
        if had_hover {
            emit(&exit_inputs, GraphEvent::NodeHovered(None), window, cx);
        }
    });

    let up_interaction = interaction.clone();
    let up_inputs = inputs.clone();
    window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
        if !phase.bubble() {
            return;
        }
        handle_mouse_up(&up_interaction, &up_inputs, event, window, cx);
    });

    let scroll_interaction = interaction.clone();
    let scroll_inputs = inputs.clone();
    let scroll_hitbox = hitbox.clone();
    window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
        if !phase.bubble() || !scroll_hitbox.is_hovered(window) {
            return;
        }
        handle_scroll(&scroll_interaction, &scroll_inputs, event, window, cx);
    });

    let pinch_interaction = interaction;
    let pinch_inputs = inputs;
    let pinch_hitbox = hitbox;
    window.on_mouse_event(move |event: &PinchEvent, phase, window, cx| {
        if !phase.bubble() || !pinch_hitbox.is_hovered(window) {
            return;
        }
        handle_pinch(&pinch_interaction, &pinch_inputs, event, window, cx);
    });
}

pub(crate) fn handle_key(
    inputs: &FrameInputs,
    event: &KeystrokeEvent,
    window: &mut Window,
    cx: &mut App,
) {
    if event.keystroke.modifiers.modified() {
        return;
    }
    if event.keystroke.key != "delete" && event.keystroke.key != "backspace" {
        return;
    }
    if inputs.selection.edges().is_empty() {
        return;
    }
    emit(
        inputs,
        GraphEvent::EdgeRemoveRequested(inputs.selection.edges().to_vec()),
        window,
        cx,
    );
}

fn handle_mouse_down(
    interaction: &Rc<RefCell<Interaction>>,
    inputs: &FrameInputs,
    event: &MouseDownEvent,
    window: &mut Window,
    cx: &mut App,
) {
    let world = pointer_world(inputs, event.position);
    let target = {
        let graph = inputs.graph.read(cx);
        hit_target(inputs, graph, &inputs.selection, event.position, world)
    };
    match event.button {
        MouseButton::Right => {
            let target = match target {
                PressTarget::Port(port) => GraphTarget::Node(port.node),
                PressTarget::Resize(node) | PressTarget::Node(node) => GraphTarget::Node(node),
                PressTarget::Edge(edge) => GraphTarget::Edge(edge),
                PressTarget::Canvas => GraphTarget::Canvas,
            };
            {
                let mut state = interaction.borrow_mut();
                state.state = GestureState::Idle;
                state.preview = Preview::default();
            }
            emit(
                inputs,
                GraphEvent::ContextMenu {
                    target,
                    position: world,
                },
                window,
                cx,
            );
        }
        MouseButton::Left => {
            if event.click_count >= 2 {
                let activation = match target {
                    PressTarget::Port(port) => Some(GraphEvent::NodeActivated(port.node)),
                    PressTarget::Resize(node) | PressTarget::Node(node) => {
                        Some(GraphEvent::NodeActivated(node))
                    }
                    PressTarget::Edge(edge) => Some(GraphEvent::EdgeActivated(edge)),
                    PressTarget::Canvas => {
                        Some(GraphEvent::CanvasDoubleClicked { position: world })
                    }
                };
                {
                    let mut state = interaction.borrow_mut();
                    state.state = GestureState::Idle;
                    state.preview = Preview::default();
                }
                if let Some(event) = activation {
                    emit(inputs, event, window, cx);
                }
                return;
            }
            let pressed = Pressed {
                target,
                button: MouseButton::Left,
                start_screen: event.position,
                start_world: world,
                start_viewport: inputs.viewport,
            };
            let mut state = interaction.borrow_mut();
            state.state = GestureState::Pressed(pressed);
            state.preview = Preview::default();
        }
        MouseButton::Middle => {
            let had_hover = {
                let mut state = interaction.borrow_mut();
                state.state = GestureState::Panning(Panning {
                    start_screen: event.position,
                    start_viewport: inputs.viewport,
                });
                state.preview = Preview::default();
                state.hovered_node.take().is_some()
            };
            if had_hover {
                emit(inputs, GraphEvent::NodeHovered(None), window, cx);
            }
        }
        _ => {}
    }
}

fn handle_mouse_move(
    interaction: &Rc<RefCell<Interaction>>,
    inputs: &FrameInputs,
    event: &MouseMoveEvent,
    inside: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let world = pointer_world(inputs, event.position);
    if event.pressed_button.is_none() {
        let cancelled = {
            let mut state = interaction.borrow_mut();
            let cancelled = !matches!(state.state, GestureState::Idle);
            if cancelled {
                state.state = GestureState::Idle;
                state.preview = Preview::default();
            }
            cancelled
        };
        if cancelled {
            trace!("graph interaction cancelled");
            window.refresh();
        }
        let next = if inside {
            inputs.graph.read(cx).node_at(world, &inputs.selection)
        } else {
            None
        };
        let changed = {
            let mut state = interaction.borrow_mut();
            if state.hovered_node == next {
                false
            } else {
                state.hovered_node = next.clone();
                true
            }
        };
        if changed {
            emit(inputs, GraphEvent::NodeHovered(next), window, cx);
        }
        return;
    }
    let gesture = interaction.borrow().state.clone();
    match gesture {
        GestureState::Idle => {}
        GestureState::Pressed(pressed) => {
            let delta = event.position - pressed.start_screen;
            let distance = (f32::from(delta.x).powi(2) + f32::from(delta.y).powi(2)).sqrt();
            if distance < DRAG_THRESHOLD_PX {
                return;
            }
            begin_gesture(
                interaction,
                inputs,
                pressed,
                event.position,
                world,
                window,
                cx,
            );
        }
        GestureState::DraggingNodes(dragging) => {
            update_drag(interaction, inputs, &dragging, world, window);
        }
        GestureState::ResizingNode(resizing) => {
            update_resize(interaction, inputs, &resizing, event.position, window);
        }
        GestureState::Connecting(connecting) => {
            update_connection(interaction, inputs, &connecting, world, window, cx);
        }
        GestureState::Marquee(marquee) => {
            let (rectangle, selection) = marquee_selection(inputs, marquee.start_world, world, cx);
            let changed = selection != marquee.last_selection;
            {
                let mut state = interaction.borrow_mut();
                state.preview.marquee = Some(rectangle);
                if let GestureState::Marquee(current) = &mut state.state {
                    current.last_selection = selection.clone();
                }
            }
            window.refresh();
            if changed {
                emit(inputs, GraphEvent::SelectionChanged(selection), window, cx);
            }
        }
        GestureState::Panning(panning) => {
            let delta = event.position - panning.start_screen;
            let viewport = pan_by(
                panning.start_viewport,
                Point::new(f32::from(delta.x), f32::from(delta.y)),
            );
            if viewport != inputs.viewport {
                emit(inputs, GraphEvent::ViewportChanged(viewport), window, cx);
            }
        }
    }
}

#[derive(Clone, Copy)]
enum ReleaseAction {
    Click,
    DragNodes,
    Resize,
    Connect,
    Marquee,
    Pan,
}

fn handle_mouse_up(
    interaction: &Rc<RefCell<Interaction>>,
    inputs: &FrameInputs,
    event: &MouseUpEvent,
    window: &mut Window,
    cx: &mut App,
) {
    let gesture = interaction.borrow().state.clone();
    let action = match &gesture {
        GestureState::Idle => return,
        GestureState::Pressed(pressed) => {
            if pressed.button != MouseButton::Left || event.button != MouseButton::Left {
                ReleaseAction::Pan
            } else {
                ReleaseAction::Click
            }
        }
        GestureState::DraggingNodes(_) => ReleaseAction::DragNodes,
        GestureState::ResizingNode(_) => ReleaseAction::Resize,
        GestureState::Connecting(_) => ReleaseAction::Connect,
        GestureState::Marquee(_) => ReleaseAction::Marquee,
        GestureState::Panning(_) => ReleaseAction::Pan,
    };
    let mut events = Vec::new();
    match (gesture, action) {
        (GestureState::Pressed(pressed), ReleaseAction::Click) => {
            if let Some(selection) = click_selection(inputs, &pressed.target, event.modifiers) {
                events.push(GraphEvent::SelectionChanged(selection));
            }
        }
        (GestureState::DraggingNodes(dragging), ReleaseAction::DragNodes) => {
            let preview = interaction.borrow().preview.moved.clone();
            let positions: Vec<(NodeId, Point)> = dragging
                .nodes
                .iter()
                .filter_map(|(id, _)| preview.get(id).map(|position| (id.clone(), *position)))
                .collect();
            if !positions.is_empty() {
                events.push(GraphEvent::NodesMoved(positions));
            }
        }
        (GestureState::ResizingNode(_), ReleaseAction::Resize) => {
            if let Some((node, size)) = interaction.borrow().preview.resized.clone() {
                events.push(GraphEvent::NodeResized(node, size));
            }
        }
        (GestureState::Connecting(connecting), ReleaseAction::Connect) => {
            let world = pointer_world(inputs, event.position);
            let candidate = {
                let graph = inputs.graph.read(cx);
                graph.nearest_port(
                    world,
                    world_connection_radius(inputs),
                    Some(&connecting.from),
                )
            };
            let target = candidate.and_then(|hit| {
                let target = hit.port;
                let valid = match &inputs.validator {
                    Some(validator) => validator(&connecting.from, &target),
                    None => true,
                };
                if valid { Some(target) } else { None }
            });
            if let Some(to) = target {
                events.push(GraphEvent::Connected {
                    from: connecting.from,
                    to,
                });
            } else {
                let on_node = {
                    let graph = inputs.graph.read(cx);
                    graph.node_at(world, &inputs.selection).is_some()
                };
                if !on_node {
                    events.push(GraphEvent::ConnectionDropped {
                        from: connecting.from,
                        position: world,
                    });
                }
            }
        }
        (GestureState::Marquee(marquee), ReleaseAction::Marquee) => {
            let world = pointer_world(inputs, event.position);
            let (_, selection) = marquee_selection(inputs, marquee.start_world, world, cx);
            if selection != marquee.last_selection {
                events.push(GraphEvent::SelectionChanged(selection));
            }
        }
        _ => {}
    }
    {
        let mut state = interaction.borrow_mut();
        state.state = GestureState::Idle;
        state.preview = Preview::default();
    }
    window.refresh();
    for event in events {
        emit(inputs, event, window, cx);
    }
}

fn begin_gesture(
    interaction: &Rc<RefCell<Interaction>>,
    inputs: &FrameInputs,
    pressed: Pressed,
    position: PixelPoint,
    world: Point,
    window: &mut Window,
    cx: &mut App,
) {
    match pressed.target.clone() {
        PressTarget::Node(id) => {
            let mut candidates = if inputs.selection.contains_node(&id) {
                inputs.selection.nodes().to_vec()
            } else {
                vec![id]
            };
            if candidates.is_empty() {
                return;
            }
            let dragged: Vec<(NodeId, Point)> = {
                let graph = inputs.graph.read(cx);
                candidates
                    .drain(..)
                    .filter_map(|id| {
                        let node = graph.node(&id)?;
                        if node.draggable {
                            Some((id, node.position))
                        } else {
                            None
                        }
                    })
                    .collect()
            };
            if dragged.is_empty() {
                return;
            }
            clear_hovered(interaction, inputs, window, cx);
            {
                let mut state = interaction.borrow_mut();
                state.state = GestureState::DraggingNodes(DraggingNodes {
                    start_world: pressed.start_world,
                    nodes: dragged.clone(),
                });
            }
            update_drag(
                interaction,
                inputs,
                &DraggingNodes {
                    start_world: pressed.start_world,
                    nodes: dragged,
                },
                world,
                window,
            );
        }
        PressTarget::Port(from) => {
            clear_hovered(interaction, inputs, window, cx);
            {
                let mut state = interaction.borrow_mut();
                state.state = GestureState::Connecting(Connecting {
                    from: from.clone(),
                    target: None,
                    valid: false,
                });
                state.preview.connection = Some(ConnectionPreview {
                    from,
                    end: world,
                    target: None,
                    valid: false,
                });
            }
            window.refresh();
        }
        PressTarget::Resize(node) => {
            let start_size = {
                let graph = inputs.graph.read(cx);
                graph.node(&node).and_then(|node| node.size)
            };
            let Some(start_size) = start_size else {
                return;
            };
            clear_hovered(interaction, inputs, window, cx);
            let resizing = ResizingNode {
                node,
                start_size,
                start_screen: pressed.start_screen,
            };
            {
                let mut state = interaction.borrow_mut();
                state.state = GestureState::ResizingNode(resizing.clone());
            }
            update_resize(interaction, inputs, &resizing, position, window);
        }
        PressTarget::Edge(_) => {}
        PressTarget::Canvas => match inputs.config.tool {
            GraphTool::Marquee => {
                clear_hovered(interaction, inputs, window, cx);
                let marquee = Marquee {
                    start_world: pressed.start_world,
                    last_selection: inputs.selection.clone(),
                };
                {
                    let mut state = interaction.borrow_mut();
                    state.state = GestureState::Marquee(marquee.clone());
                }
                let (rectangle, selection) =
                    marquee_selection(inputs, pressed.start_world, world, cx);
                let changed = selection != marquee.last_selection;
                {
                    let mut state = interaction.borrow_mut();
                    state.preview.marquee = Some(rectangle);
                    if let GestureState::Marquee(current) = &mut state.state {
                        current.last_selection = selection.clone();
                    }
                }
                window.refresh();
                if changed {
                    emit(inputs, GraphEvent::SelectionChanged(selection), window, cx);
                }
            }
            GraphTool::Pan => {
                clear_hovered(interaction, inputs, window, cx);
                {
                    let mut state = interaction.borrow_mut();
                    state.state = GestureState::Panning(Panning {
                        start_screen: pressed.start_screen,
                        start_viewport: pressed.start_viewport,
                    });
                }
                let delta = position - pressed.start_screen;
                let viewport = pan_by(
                    pressed.start_viewport,
                    Point::new(f32::from(delta.x), f32::from(delta.y)),
                );
                if viewport != inputs.viewport {
                    emit(inputs, GraphEvent::ViewportChanged(viewport), window, cx);
                }
            }
            GraphTool::Select => {}
        },
    }
}

fn update_drag(
    interaction: &Rc<RefCell<Interaction>>,
    inputs: &FrameInputs,
    dragging: &DraggingNodes,
    world: Point,
    window: &mut Window,
) {
    let delta = Point::new(
        world.x - dragging.start_world.x,
        world.y - dragging.start_world.y,
    );
    let mut moved = HashMap::new();
    for (id, start) in &dragging.nodes {
        moved.insert(
            id.clone(),
            snap_point(
                Point::new(start.x + delta.x, start.y + delta.y),
                inputs.config.snap,
            ),
        );
    }
    let mut state = interaction.borrow_mut();
    state.preview.moved = moved;
    drop(state);
    window.refresh();
}

fn update_resize(
    interaction: &Rc<RefCell<Interaction>>,
    inputs: &FrameInputs,
    resizing: &ResizingNode,
    position: PixelPoint,
    window: &mut Window,
) {
    let delta = position - resizing.start_screen;
    let zoom = inputs.viewport.zoom;
    let size = Size::new(
        (resizing.start_size.width + f32::from(delta.x) / zoom).max(MIN_NODE_SIZE),
        (resizing.start_size.height + f32::from(delta.y) / zoom).max(MIN_NODE_SIZE),
    );
    let mut state = interaction.borrow_mut();
    state.preview.resized = Some((resizing.node.clone(), size));
    drop(state);
    window.refresh();
}

fn update_connection(
    interaction: &Rc<RefCell<Interaction>>,
    inputs: &FrameInputs,
    connecting: &Connecting,
    world: Point,
    window: &mut Window,
    cx: &mut App,
) {
    let candidate = {
        let graph = inputs.graph.read(cx);
        graph.nearest_port(
            world,
            world_connection_radius(inputs),
            Some(&connecting.from),
        )
    };
    let (target, valid) = match candidate {
        Some(hit) => {
            let target = hit.port;
            let valid = match &inputs.validator {
                Some(validator) => validator(&connecting.from, &target),
                None => true,
            };
            (Some(target), valid)
        }
        None => (None, false),
    };
    let mut state = interaction.borrow_mut();
    state.preview.connection = Some(ConnectionPreview {
        from: connecting.from.clone(),
        end: world,
        target: target.clone(),
        valid,
    });
    if let GestureState::Connecting(current) = &mut state.state {
        current.target = target;
        current.valid = valid;
    }
    drop(state);
    window.refresh();
}

fn world_connection_radius(inputs: &FrameInputs) -> f32 {
    inputs.config.connection_radius / inputs.viewport.zoom
}

fn marquee_selection(
    inputs: &FrameInputs,
    start_world: Point,
    world: Point,
    cx: &mut App,
) -> (Rect, Selection) {
    let rectangle = Rect::from_corners(start_world, world);
    let selection = {
        let graph = inputs.graph.read(cx);
        Selection::new(graph.nodes_in_marquee(rectangle), Vec::new())
    };
    (rectangle, selection)
}

fn handle_scroll(
    interaction: &Rc<RefCell<Interaction>>,
    inputs: &FrameInputs,
    event: &ScrollEvent,
    window: &mut Window,
    cx: &mut App,
) {
    let local = pointer_local(inputs, event.position);
    let viewport = if event.modifiers.control {
        let (pixel, line) = match event.delta {
            ScrollDelta::Pixels(delta) => (Some(f32::from(delta.y)), None),
            ScrollDelta::Lines(delta) => (None, Some(delta.y)),
        };
        let factor = wheel_zoom_factor(pixel, line);
        let range = ZoomRange::from_config(&inputs.config);
        zoom_at(
            inputs.viewport,
            Point::new(f32::from(local.x), f32::from(local.y)),
            factor,
            range,
        )
    } else {
        let delta = event.delta.pixel_delta(window.line_height());
        if delta.x == px(0.0) && delta.y == px(0.0) {
            return;
        }
        pan_by(
            inputs.viewport,
            Point::new(f32::from(delta.x), f32::from(delta.y)),
        )
    };
    if viewport == inputs.viewport {
        return;
    }
    clear_hovered(interaction, inputs, window, cx);
    emit(inputs, GraphEvent::ViewportChanged(viewport), window, cx);
}

fn handle_pinch(
    interaction: &Rc<RefCell<Interaction>>,
    inputs: &FrameInputs,
    event: &PinchEvent,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(factor) = pinch_zoom_factor(event.delta) else {
        return;
    };
    let local = pointer_local(inputs, event.position);
    let range = ZoomRange::from_config(&inputs.config);
    let viewport = zoom_at(
        inputs.viewport,
        Point::new(f32::from(local.x), f32::from(local.y)),
        factor,
        range,
    );
    if viewport == inputs.viewport {
        return;
    }
    clear_hovered(interaction, inputs, window, cx);
    emit(inputs, GraphEvent::ViewportChanged(viewport), window, cx);
}

fn clear_hovered(
    interaction: &Rc<RefCell<Interaction>>,
    inputs: &FrameInputs,
    window: &mut Window,
    cx: &mut App,
) {
    let had_hover = interaction.borrow_mut().hovered_node.take().is_some();
    if had_hover {
        emit(inputs, GraphEvent::NodeHovered(None), window, cx);
    }
}

fn hit_target(
    inputs: &FrameInputs,
    graph: &GraphData,
    selection: &Selection,
    position: PixelPoint,
    world: Point,
) -> PressTarget {
    let zoom = inputs.viewport.zoom;
    if let Some(hit) = graph.nearest_port(world, PORT_HIT_RADIUS_PX / zoom, None) {
        return PressTarget::Port(hit.port);
    }
    let handle = px(RESIZE_HANDLE_PX);
    for id in selection.nodes().iter().rev() {
        let Some(node) = graph.node(id) else {
            continue;
        };
        if !node.resizable || node.size.is_none() {
            continue;
        }
        let Some(rect) = graph.node_rect(id) else {
            continue;
        };
        let screen = world_to_screen(inputs.viewport, Point::new(rect.right(), rect.bottom()));
        let right = inputs.bounds.origin.x + px(screen.x);
        let bottom = inputs.bounds.origin.y + px(screen.y);
        if position.x >= right - handle
            && position.x <= right
            && position.y >= bottom - handle
            && position.y <= bottom
        {
            return PressTarget::Resize(id.clone());
        }
    }
    if let Some(id) = graph.node_at(world, selection) {
        return PressTarget::Node(id);
    }
    let tolerance = EDGE_HIT_TOLERANCE_PX / zoom;
    let edge = if inputs.edge_presentation.visible() {
        graph.edge_at(world, tolerance)
    } else {
        let presentation = &inputs.edge_presentation;
        graph.edge_at_if(world, tolerance, |edge| {
            selection.contains_edge(&edge.id)
                || selection.contains_node(&edge.from.node)
                || selection.contains_node(&edge.to.node)
                || presentation.highlighted_edges().contains(&edge.id)
        })
    };
    if let Some(id) = edge {
        return PressTarget::Edge(id);
    }
    PressTarget::Canvas
}

fn click_selection(
    inputs: &FrameInputs,
    target: &PressTarget,
    modifiers: Modifiers,
) -> Option<Selection> {
    let toggle = modifiers.shift || modifiers.platform;
    let mut nodes = inputs.selection.nodes().to_vec();
    let mut edges = inputs.selection.edges().to_vec();
    match target {
        PressTarget::Node(id) => {
            if toggle {
                toggle_item(&mut nodes, id.clone());
            } else {
                nodes = vec![id.clone()];
                edges.clear();
            }
        }
        PressTarget::Edge(id) => {
            if toggle {
                toggle_item(&mut edges, id.clone());
            } else {
                edges = vec![id.clone()];
                nodes.clear();
            }
        }
        PressTarget::Canvas => {
            if toggle {
                return None;
            }
            nodes.clear();
            edges.clear();
        }
        PressTarget::Port(_) | PressTarget::Resize(_) => return None,
    }
    let selection = Selection::new(nodes, edges);
    if selection == inputs.selection {
        None
    } else {
        Some(selection)
    }
}

fn toggle_item<T: PartialEq>(items: &mut Vec<T>, item: T) {
    if let Some(position) = items.iter().position(|current| current == &item) {
        items.remove(position);
    } else {
        items.push(item);
    }
}

fn pointer_local(inputs: &FrameInputs, position: PixelPoint) -> PixelPoint {
    point(
        position.x - inputs.bounds.origin.x,
        position.y - inputs.bounds.origin.y,
    )
}

fn pointer_world(inputs: &FrameInputs, position: PixelPoint) -> Point {
    let local = pointer_local(inputs, position);
    screen_to_world(
        inputs.viewport,
        Point::new(f32::from(local.x), f32::from(local.y)),
    )
}

fn emit(inputs: &FrameInputs, event: GraphEvent, window: &mut Window, cx: &mut App) {
    trace!(
        event = event_name(&event),
        count = event_count(&event),
        "graph event emitted"
    );
    if let Some(handler) = &inputs.on_event {
        handler(event, window, cx);
    }
    window.refresh();
}

pub(crate) fn event_name(event: &GraphEvent) -> &'static str {
    match event {
        GraphEvent::NodesMoved(_) => "nodes_moved",
        GraphEvent::NodeResized(_, _) => "node_resized",
        GraphEvent::NodeMeasured(_, _) => "node_measured",
        GraphEvent::Connected { .. } => "connected",
        GraphEvent::ConnectionDropped { .. } => "connection_dropped",
        GraphEvent::EdgeRemoveRequested(_) => "edge_remove_requested",
        GraphEvent::SelectionChanged(_) => "selection_changed",
        GraphEvent::ViewportChanged(_) => "viewport_changed",
        GraphEvent::NodeActivated(_) => "node_activated",
        GraphEvent::EdgeActivated(_) => "edge_activated",
        GraphEvent::NodeHovered(_) => "node_hovered",
        GraphEvent::CanvasDoubleClicked { .. } => "canvas_double_clicked",
        GraphEvent::ContextMenu { .. } => "context_menu",
        GraphEvent::Drop { .. } => "drop",
        GraphEvent::MiniMapNodeClicked(_) => "mini_map_node_clicked",
        GraphEvent::MiniMapNodeActivated(_) => "mini_map_node_activated",
        GraphEvent::MiniMapNodeHovered(_) => "mini_map_node_hovered",
    }
}

pub(crate) fn event_count(event: &GraphEvent) -> usize {
    match event {
        GraphEvent::NodesMoved(positions) => positions.len(),
        GraphEvent::NodeResized(_, _) => 1,
        GraphEvent::NodeMeasured(_, _) => 1,
        GraphEvent::Connected { .. } => 1,
        GraphEvent::ConnectionDropped { .. } => 1,
        GraphEvent::EdgeRemoveRequested(edges) => edges.len(),
        GraphEvent::SelectionChanged(selection) => {
            selection.nodes().len() + selection.edges().len()
        }
        GraphEvent::ViewportChanged(_) => 0,
        GraphEvent::NodeActivated(_) => 1,
        GraphEvent::EdgeActivated(_) => 1,
        GraphEvent::NodeHovered(node) => usize::from(node.is_some()),
        GraphEvent::CanvasDoubleClicked { .. } => 0,
        GraphEvent::ContextMenu { .. } => 0,
        GraphEvent::Drop { .. } => 0,
        GraphEvent::MiniMapNodeClicked(_) => 1,
        GraphEvent::MiniMapNodeActivated(_) => 1,
        GraphEvent::MiniMapNodeHovered(node) => usize::from(node.is_some()),
    }
}
