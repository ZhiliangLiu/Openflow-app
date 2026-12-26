use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::rc::Weak;
use std::time::Instant;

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
use crate::contracts::PortDirection;
use crate::contracts::PortRef;
use crate::contracts::Rect;
use crate::contracts::Selection;
use crate::contracts::Size;
use crate::contracts::Viewport;
use crate::controller::GraphController;
use crate::data::GraphData;
use crate::element::ConnectionValidator;
use crate::element::EventHandler;
use crate::perf::GraphGesture;
use crate::perf::GraphPerfSink;
use crate::perf::micros;
use crate::perf::millis;
use crate::viewport::Alignment;
use crate::viewport::AlignmentCandidate;
use crate::viewport::AlignmentGuide;
use crate::viewport::GuideAxis;
use crate::viewport::ZoomRange;
use crate::viewport::alignment_for;
use crate::viewport::pan_by;
use crate::viewport::pinch_zoom_factor;
use crate::viewport::screen_to_world;
use crate::viewport::snap_for_drag;
use crate::viewport::snap_point;
use crate::viewport::visible_world_rect;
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
    hovered_edge: Option<EdgeId>,
    space_pan: bool,
    drag_alt: bool,
    last_world: Option<Point>,
    hit_tests: u32,
    hit_us: u64,
    active_perf: Option<ActivePerf>,
}

struct ActivePerf {
    gesture: GraphGesture,
    started: Instant,
    zoom: f32,
    nodes: usize,
    sink: Rc<dyn GraphPerfSink>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Preview {
    pub(crate) moved: HashMap<NodeId, Point>,
    pub(crate) resized: Option<(NodeId, Size)>,
    pub(crate) connection: Option<ConnectionPreview>,
    pub(crate) marquee: Option<Rect>,
    pub(crate) guides: Vec<AlignmentGuide>,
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
    pub(crate) interaction: Option<Weak<RefCell<Interaction>>>,
    pub(crate) perf: Option<Rc<dyn GraphPerfSink>>,
    pub(crate) uses_offscreen_canvas: bool,
    pub(crate) software_mode: bool,
}

impl FrameInputs {
    pub(crate) fn live_interaction(&self) -> Option<Rc<RefCell<Interaction>>> {
        self.interaction.as_ref().and_then(Weak::upgrade)
    }

    pub(crate) fn begin_hit_test(&self) -> Option<Instant> {
        self.perf.as_ref().map(|_| Instant::now())
    }

    pub(crate) fn finish_hit_test(&self, started: Option<Instant>) {
        let Some(started) = started else {
            return;
        };
        let Some(interaction) = self.live_interaction() else {
            return;
        };
        interaction
            .borrow_mut()
            .record_hit_test(micros(started.elapsed()));
    }

    pub(crate) fn pointer_pressed(&self) {
        if let Some(perf) = &self.perf {
            perf.pointer_pressed();
        }
    }

    pub(crate) fn node_count(&self, cx: &App) -> usize {
        self.graph.read(cx).node_count()
    }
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
    shift: bool,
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
pub(crate) struct DraggingNodes {
    primary: NodeId,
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
    button: MouseButton,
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

    pub(crate) fn space_pan(&self) -> bool {
        self.space_pan
    }

    pub(crate) fn is_panning(&self) -> bool {
        matches!(self.state, GestureState::Panning(_))
    }

    pub(crate) fn hovered_edge(&self) -> Option<&EdgeId> {
        self.hovered_edge.as_ref()
    }

    pub(crate) fn hovered_node(&self) -> Option<&NodeId> {
        self.hovered_node.as_ref()
    }

    pub(crate) fn perf_gesture(&self) -> Option<GraphGesture> {
        self.active_perf.as_ref().map(|active| active.gesture)
    }

    pub(crate) fn record_hit_test(&mut self, micros: u64) {
        self.hit_tests = self.hit_tests.saturating_add(1);
        self.hit_us = self.hit_us.saturating_add(micros);
    }

    pub(crate) fn take_hit_stats(&mut self) -> (u32, u64) {
        (
            std::mem::take(&mut self.hit_tests),
            std::mem::take(&mut self.hit_us),
        )
    }

    pub(crate) fn start_perf(&mut self, inputs: &FrameInputs, gesture: GraphGesture, nodes: usize) {
        self.finish_perf(None);
        let Some(sink) = inputs.perf.clone() else {
            return;
        };
        let zoom = inputs.viewport.zoom;
        sink.gesture_started(gesture, zoom, nodes);
        self.active_perf = Some(ActivePerf {
            gesture,
            started: Instant::now(),
            zoom,
            nodes,
            sink,
        });
    }

    pub(crate) fn finish_perf(&mut self, zoom_end: Option<f32>) {
        let Some(active) = self.active_perf.take() else {
            return;
        };
        active.sink.gesture_ended(
            active.gesture,
            millis(active.started.elapsed()),
            active.zoom,
            zoom_end.unwrap_or(active.zoom),
            active.nodes,
        );
    }

    pub(crate) fn clear_hovered_if_missing(&mut self, exists: impl Fn(&NodeId) -> bool) -> bool {
        if self.hovered_node.as_ref().is_some_and(|id| !exists(id)) {
            self.hovered_node = None;
            true
        } else {
            false
        }
    }

    pub(crate) fn clear_hovered_edge_if_missing(
        &mut self,
        exists: impl Fn(&EdgeId) -> bool,
    ) -> bool {
        if self.hovered_edge.as_ref().is_some_and(|id| !exists(id)) {
            self.hovered_edge = None;
            true
        } else {
            false
        }
    }
}

pub(crate) fn cancel_gesture(interaction: &Rc<RefCell<Interaction>>, window: &mut Window) -> bool {
    let cancelled = reset_gesture(interaction);
    if cancelled {
        trace!("graph interaction cancelled");
        window.refresh();
    }
    cancelled
}

fn reset_gesture(interaction: &Rc<RefCell<Interaction>>) -> bool {
    let mut state = interaction.borrow_mut();
    state.finish_perf(None);
    let active = !matches!(state.state, GestureState::Idle);
    state.state = GestureState::Idle;
    state.preview = Preview::default();
    state.space_pan = false;
    state.drag_alt = false;
    active
}

pub(crate) fn set_space_pan(
    interaction: &Rc<RefCell<Interaction>>,
    held: bool,
    window: &mut Window,
) {
    let changed = {
        let mut state = interaction.borrow_mut();
        let changed = state.space_pan != held;
        state.space_pan = held;
        changed
    };
    if changed {
        window.refresh();
    }
}

pub(crate) fn update_drag_modifiers(
    inputs: &FrameInputs,
    interaction: &Rc<RefCell<Interaction>>,
    alt: bool,
    window: &mut Window,
    cx: &App,
) {
    let (dragging, world) = {
        let state = interaction.borrow();
        let Some(world) = state.last_world else {
            return;
        };
        match &state.state {
            GestureState::DraggingNodes(dragging) => (dragging.clone(), world),
            _ => return,
        }
    };
    if interaction.borrow().drag_alt == alt {
        return;
    }
    interaction.borrow_mut().drag_alt = alt;
    update_drag_at(interaction, inputs, &dragging, world, alt, window, cx);
}

pub(crate) fn nudge_selection(
    inputs: &FrameInputs,
    interaction: &Rc<RefCell<Interaction>>,
    delta: Point,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    if interaction.borrow().is_gesture_active() {
        return false;
    }
    let moves = {
        let graph = inputs.graph.read(cx);
        inputs
            .selection
            .nodes()
            .iter()
            .filter_map(|id| {
                let node = graph.node(id)?;
                node.draggable.then(|| {
                    (
                        id.clone(),
                        Point::new(node.position.x + delta.x, node.position.y + delta.y),
                    )
                })
            })
            .collect::<Vec<_>>()
    };
    if moves.is_empty() {
        return false;
    }
    emit(inputs, GraphEvent::NodesMoved(moves), window, cx);
    true
}

pub(crate) fn register_listeners(
    interaction: Rc<RefCell<Interaction>>,
    hitbox: Hitbox,
    inputs: Rc<FrameInputs>,
    controller: Option<GraphController>,
    window: &mut Window,
) {
    let down_interaction = interaction.clone();
    let down_inputs = inputs.clone();
    let down_hitbox = hitbox.clone();
    let down_controller = controller.clone();
    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
        if phase.capture()
            && down_hitbox.is_hovered(window)
            && let Some(controller) = &down_controller
        {
            controller.cancel_viewport_transition(window, cx);
        }
        if !phase.bubble() || !down_hitbox.is_hovered(window) || window.default_prevented() {
            return;
        }
        handle_mouse_down(&down_interaction, &down_inputs, event, window, cx);
    });

    let move_interaction = interaction.clone();
    let move_inputs = inputs.clone();
    let move_hitbox = hitbox.clone();
    let move_controller = controller.clone();
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
        if phase.capture()
            && event.pressed_button.is_some()
            && move_hitbox.is_hovered(window)
            && let Some(controller) = &move_controller
        {
            controller.cancel_viewport_transition(window, cx);
        }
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
        let (had_hover, had_edge_hover) = {
            let mut interaction = exit_interaction.borrow_mut();
            (
                interaction.hovered_node.take().is_some(),
                interaction.hovered_edge.take().is_some(),
            )
        };
        if had_edge_hover {
            window.refresh();
        }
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
    let scroll_controller = controller.clone();
    window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
        if phase.capture()
            && scroll_hitbox.is_hovered(window)
            && let Some(controller) = &scroll_controller
        {
            controller.cancel_viewport_transition(window, cx);
        }
        if !phase.bubble() || !scroll_hitbox.is_hovered(window) {
            return;
        }
        handle_scroll(&scroll_interaction, &scroll_inputs, event, window, cx);
    });

    let pinch_interaction = interaction;
    let pinch_inputs = inputs;
    let pinch_hitbox = hitbox;
    let pinch_controller = controller;
    window.on_mouse_event(move |event: &PinchEvent, phase, window, cx| {
        if phase.capture()
            && pinch_hitbox.is_hovered(window)
            && let Some(controller) = &pinch_controller
        {
            controller.cancel_viewport_transition(window, cx);
        }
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
    interaction.borrow_mut().hovered_edge = None;
    inputs.pointer_pressed();
    if event.button == MouseButton::Left && interaction.borrow().space_pan {
        {
            let mut state = interaction.borrow_mut();
            state.state = GestureState::Panning(Panning {
                button: event.button,
                start_screen: event.position,
                start_viewport: inputs.viewport,
            });
            state.preview = Preview::default();
            state.last_world = Some(world);
        }
        interaction
            .borrow_mut()
            .start_perf(inputs, GraphGesture::Pan, inputs.node_count(cx));
        window.refresh();
        return;
    }
    let hit_started = inputs.begin_hit_test();
    let target = {
        let graph = inputs.graph.read(cx);
        hit_target(inputs, graph, &inputs.selection, event.position, world)
    };
    inputs.finish_hit_test(hit_started);
    interaction.borrow_mut().last_world = Some(world);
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
                shift: event.modifiers.shift,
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
                    button: MouseButton::Middle,
                    start_screen: event.position,
                    start_viewport: inputs.viewport,
                });
                state.preview = Preview::default();
                state.hovered_node.take().is_some()
            };
            if had_hover {
                emit(inputs, GraphEvent::NodeHovered(None), window, cx);
            }
            interaction
                .borrow_mut()
                .start_perf(inputs, GraphGesture::Pan, inputs.node_count(cx));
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
            state.last_world = Some(world);
            cancelled
        };
        if cancelled {
            trace!("graph interaction cancelled");
            interaction
                .borrow_mut()
                .finish_perf(Some(inputs.viewport.zoom));
            window.refresh();
        }
        let hit_started = inputs.begin_hit_test();
        let next = if inside {
            inputs.graph.read(cx).node_at(world, &inputs.selection)
        } else {
            None
        };
        let edge = if inside && next.is_none() {
            hover_edge(inputs, world, cx)
        } else {
            None
        };
        inputs.finish_hit_test(hit_started);
        let (node_changed, edge_changed) = {
            let mut state = interaction.borrow_mut();
            let node_changed = state.hovered_node != next;
            if node_changed {
                state.hovered_node = next.clone();
            }
            let edge_changed = state.hovered_edge != edge;
            if edge_changed {
                state.hovered_edge = edge;
            }
            (node_changed, edge_changed)
        };
        if node_changed {
            emit(inputs, GraphEvent::NodeHovered(next), window, cx);
        }
        if edge_changed {
            window.refresh();
        }
        return;
    }
    {
        let mut state = interaction.borrow_mut();
        state.last_world = Some(world);
        if !matches!(state.state, GestureState::Idle) {
            state.hovered_edge = None;
        }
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
            update_drag(interaction, inputs, &dragging, world, window, cx);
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReleaseAction {
    Click,
    DragNodes,
    Resize,
    Connect,
    Marquee,
    Pan,
}

fn release_action_for(gesture: &GestureState, button: MouseButton) -> Option<ReleaseAction> {
    if button != MouseButton::Left
        && matches!(
            gesture,
            GestureState::DraggingNodes(_)
                | GestureState::ResizingNode(_)
                | GestureState::Connecting(_)
                | GestureState::Marquee(_)
        )
    {
        return None;
    }
    match gesture {
        GestureState::Idle => None,
        GestureState::Pressed(pressed) => {
            if button != pressed.button {
                return None;
            }
            if pressed.button != MouseButton::Left {
                Some(ReleaseAction::Pan)
            } else {
                Some(ReleaseAction::Click)
            }
        }
        GestureState::DraggingNodes(_) => Some(ReleaseAction::DragNodes),
        GestureState::ResizingNode(_) => Some(ReleaseAction::Resize),
        GestureState::Connecting(_) => Some(ReleaseAction::Connect),
        GestureState::Marquee(_) => Some(ReleaseAction::Marquee),
        GestureState::Panning(panning) => (button == panning.button).then_some(ReleaseAction::Pan),
    }
}

fn handle_mouse_up(
    interaction: &Rc<RefCell<Interaction>>,
    inputs: &FrameInputs,
    event: &MouseUpEvent,
    window: &mut Window,
    cx: &mut App,
) {
    let gesture = interaction.borrow().state.clone();
    let Some(action) = release_action_for(&gesture, event.button) else {
        return;
    };
    let mut events = Vec::new();
    match (gesture, action) {
        (GestureState::Pressed(pressed), ReleaseAction::Click) => {
            if let Some(selection) = click_selection(inputs, &pressed.target, event.modifiers) {
                events.push(GraphEvent::SelectionChanged(selection));
            }
            let delta = event.position - pressed.start_screen;
            let distance = (f32::from(delta.x).powi(2) + f32::from(delta.y).powi(2)).sqrt();
            if distance < DRAG_THRESHOLD_PX
                && let PressTarget::Node(node) = pressed.target
            {
                events.push(GraphEvent::NodeClicked(node));
            }
        }
        (GestureState::DraggingNodes(dragging), ReleaseAction::DragNodes) => {
            let world = pointer_world(inputs, event.position);
            update_drag_at(
                interaction,
                inputs,
                &dragging,
                world,
                event.modifiers.alt,
                window,
                cx,
            );
            let preview = interaction.borrow().preview.moved.clone();
            let positions: Vec<(NodeId, Point)> = dragging
                .nodes
                .iter()
                .filter_map(|(id, start)| {
                    let position = preview.get(id)?;
                    (position != start).then(|| (id.clone(), *position))
                })
                .collect();
            {
                let mut state = interaction.borrow_mut();
                state.preview = Preview::default();
            }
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
            let hit_started = inputs.begin_hit_test();
            let resolved = {
                let graph = inputs.graph.read(cx);
                resolve_port(inputs, graph, &connecting.from, world)
            };
            inputs.finish_hit_test(hit_started);
            match resolved {
                Some(resolved) if resolved.valid => {
                    events.push(GraphEvent::Connected {
                        from: resolved.canonical.0,
                        to: resolved.canonical.1,
                    });
                }
                Some(_) => {}
                None => {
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
    interaction
        .borrow_mut()
        .finish_perf(Some(inputs.viewport.zoom));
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

fn select_primary_dragged_node(pressed: &NodeId, dragged: &[(NodeId, Point)]) -> Option<NodeId> {
    dragged
        .iter()
        .find(|(dragged_id, _)| dragged_id == pressed)
        .or_else(|| dragged.first())
        .map(|(dragged_id, _)| dragged_id.clone())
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
                vec![id.clone()]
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
            let Some(primary) = select_primary_dragged_node(&id, &dragged) else {
                return;
            };
            clear_hovered(interaction, inputs, window, cx);
            {
                let mut state = interaction.borrow_mut();
                state.state = GestureState::DraggingNodes(DraggingNodes {
                    primary: primary.clone(),
                    start_world: pressed.start_world,
                    nodes: dragged.clone(),
                });
                state.drag_alt = window.modifiers().alt;
            }
            interaction.borrow_mut().start_perf(
                inputs,
                GraphGesture::DragNodes,
                inputs.node_count(cx),
            );
            update_drag(
                interaction,
                inputs,
                &DraggingNodes {
                    primary,
                    start_world: pressed.start_world,
                    nodes: dragged,
                },
                world,
                window,
                cx,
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
            interaction.borrow_mut().start_perf(
                inputs,
                GraphGesture::Connect,
                inputs.node_count(cx),
            );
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
            interaction.borrow_mut().start_perf(
                inputs,
                GraphGesture::Resize,
                inputs.node_count(cx),
            );
            update_resize(interaction, inputs, &resizing, position, window);
        }
        PressTarget::Edge(_) => {}
        PressTarget::Canvas => {
            let start_marquee = match inputs.config.tool {
                GraphTool::Select => pressed.shift,
                GraphTool::Marquee => true,
                GraphTool::Pan => false,
            };
            if start_marquee {
                clear_hovered(interaction, inputs, window, cx);
                let marquee = Marquee {
                    start_world: pressed.start_world,
                    last_selection: inputs.selection.clone(),
                };
                {
                    let mut state = interaction.borrow_mut();
                    state.state = GestureState::Marquee(marquee.clone());
                }
                interaction.borrow_mut().start_perf(
                    inputs,
                    GraphGesture::Marquee,
                    inputs.node_count(cx),
                );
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
            } else {
                clear_hovered(interaction, inputs, window, cx);
                {
                    let mut state = interaction.borrow_mut();
                    state.state = GestureState::Panning(Panning {
                        button: pressed.button,
                        start_screen: pressed.start_screen,
                        start_viewport: pressed.start_viewport,
                    });
                }
                interaction.borrow_mut().start_perf(
                    inputs,
                    GraphGesture::Pan,
                    inputs.node_count(cx),
                );
                let delta = position - pressed.start_screen;
                let viewport = pan_by(
                    pressed.start_viewport,
                    Point::new(f32::from(delta.x), f32::from(delta.y)),
                );
                if viewport != inputs.viewport {
                    emit(inputs, GraphEvent::ViewportChanged(viewport), window, cx);
                }
            }
        }
    }
}

fn update_drag(
    interaction: &Rc<RefCell<Interaction>>,
    inputs: &FrameInputs,
    dragging: &DraggingNodes,
    world: Point,
    window: &mut Window,
    cx: &App,
) {
    let alt = window.modifiers().alt;
    interaction.borrow_mut().drag_alt = alt;
    update_drag_at(interaction, inputs, dragging, world, alt, window, cx);
}

pub(crate) fn update_drag_at(
    interaction: &Rc<RefCell<Interaction>>,
    inputs: &FrameInputs,
    dragging: &DraggingNodes,
    world: Point,
    alt: bool,
    window: &mut Window,
    cx: &App,
) {
    let primary_start = dragging
        .nodes
        .iter()
        .find(|(id, _)| id == &dragging.primary)
        .map(|(_, start)| *start)
        .unwrap_or_default();
    let delta = Point::new(
        world.x - dragging.start_world.x,
        world.y - dragging.start_world.y,
    );
    let raw_primary = Point::new(primary_start.x + delta.x, primary_start.y + delta.y);
    let grid = snap_for_drag(inputs.config.snap, alt);
    let snapped = snap_point(raw_primary, grid);
    let primary_size = {
        let graph = inputs.graph.read(cx);
        graph
            .node(&dragging.primary)
            .and_then(|node| node.size)
            .unwrap_or_default()
    };
    let (alignment, candidates) =
        alignment_candidates(inputs, &dragging.nodes, &dragging.primary, raw_primary, cx);
    let mut final_primary = snapped;
    if let Some((correction, _)) = alignment.x {
        final_primary.x = raw_primary.x + correction;
    }
    if let Some((correction, _)) = alignment.y {
        final_primary.y = raw_primary.y + correction;
    }
    let primary_delta = Point::new(
        final_primary.x - primary_start.x,
        final_primary.y - primary_start.y,
    );
    let moved: HashMap<NodeId, Point> = dragging
        .nodes
        .iter()
        .map(|(id, start)| {
            (
                id.clone(),
                Point::new(start.x + primary_delta.x, start.y + primary_delta.y),
            )
        })
        .collect();
    let corrected = Rect::new(final_primary, primary_size);
    let guides = build_guides(corrected, &alignment, &candidates);
    let mut state = interaction.borrow_mut();
    state.preview.moved = moved;
    state.preview.guides = guides;
    state.last_world = Some(world);
    drop(state);
    window.refresh();
}

fn alignment_candidates(
    inputs: &FrameInputs,
    moving: &[(NodeId, Point)],
    primary: &NodeId,
    raw_primary: Point,
    cx: &App,
) -> (Alignment, Vec<AlignmentCandidate>) {
    let view_size = Size::new(
        f32::from(inputs.bounds.size.width),
        f32::from(inputs.bounds.size.height),
    );
    let visible = visible_world_rect(inputs.viewport, view_size, 0.0);
    let mut candidates = Vec::new();
    let alignment = {
        let graph = inputs.graph.read(cx);
        let Some(primary_rect) = graph.node_rect(primary) else {
            return (Alignment::default(), Vec::new());
        };
        for id in graph.nodes_in(visible) {
            if id == *primary || moving.iter().any(|(candidate, _)| *candidate == id) {
                continue;
            }
            let Some(node) = graph.node(&id) else {
                continue;
            };
            if node.size.is_none() || node.size_is_provisional {
                continue;
            }
            let Some(rect) = graph.node_rect(&id) else {
                continue;
            };
            let Some(sequence) = graph.node_sequence(&id) else {
                continue;
            };
            candidates.push(AlignmentCandidate { rect, sequence });
        }
        alignment_for(Rect::new(raw_primary, primary_rect.size), &candidates)
    };
    (alignment, candidates)
}

fn build_guides(
    moving: Rect,
    alignment: &Alignment,
    candidates: &[AlignmentCandidate],
) -> Vec<AlignmentGuide> {
    let mut guides = Vec::new();
    if let Some((_, guide)) = alignment.x {
        let mut top = moving.origin.y;
        let mut bottom = moving.bottom();
        for candidate in candidates {
            if candidate.rect.origin.x <= guide && guide <= candidate.rect.right() {
                top = top.min(candidate.rect.origin.y);
                bottom = bottom.max(candidate.rect.bottom());
            }
        }
        guides.push(AlignmentGuide {
            axis: GuideAxis::Vertical,
            start: Point::new(guide, top),
            end: Point::new(guide, bottom),
        });
    }
    if let Some((_, guide)) = alignment.y {
        let mut left = moving.origin.x;
        let mut right = moving.right();
        for candidate in candidates {
            if candidate.rect.origin.y <= guide && guide <= candidate.rect.bottom() {
                left = left.min(candidate.rect.origin.x);
                right = right.max(candidate.rect.right());
            }
        }
        guides.push(AlignmentGuide {
            axis: GuideAxis::Horizontal,
            start: Point::new(left, guide),
            end: Point::new(right, guide),
        });
    }
    guides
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
    let resolved = {
        let graph = inputs.graph.read(cx);
        let hit_started = inputs.begin_hit_test();
        let resolved = resolve_port(inputs, graph, &connecting.from, world);
        inputs.finish_hit_test(hit_started);
        resolved
    };
    let (target, valid) = match resolved {
        Some(resolved) => (Some(resolved.target), resolved.valid),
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

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ResolvedPort {
    pub(crate) canonical: (PortRef, PortRef),
    pub(crate) target: PortRef,
    pub(crate) valid: bool,
}

fn port_direction(graph: &GraphData, reference: &PortRef) -> Option<PortDirection> {
    graph
        .node(&reference.node)?
        .ports
        .iter()
        .find(|port| port.id == reference.port)
        .map(|port| port.direction)
}

pub(crate) fn resolve_port(
    inputs: &FrameInputs,
    graph: &GraphData,
    from: &PortRef,
    world: Point,
) -> Option<ResolvedPort> {
    resolve_port_with(
        graph,
        from,
        world,
        world_connection_radius(inputs),
        inputs.validator.as_ref(),
    )
}

pub(crate) fn resolve_port_with(
    graph: &GraphData,
    from: &PortRef,
    world: Point,
    radius: f32,
    validator: Option<&ConnectionValidator>,
) -> Option<ResolvedPort> {
    let from_direction = port_direction(graph, from)?;
    let hit = graph.nearest_port_if(world, radius, Some(from), |candidate| {
        if candidate.node == from.node {
            return false;
        }
        match (from_direction, port_direction(graph, candidate)) {
            (PortDirection::Output, Some(PortDirection::Input)) => true,
            (PortDirection::Input, Some(PortDirection::Output)) => true,
            (PortDirection::Output, Some(PortDirection::Output))
            | (PortDirection::Input, Some(PortDirection::Input))
            | (_, None) => false,
        }
    })?;
    let (canonical_from, canonical_to) = match from_direction {
        PortDirection::Output => (from.clone(), hit.port.clone()),
        PortDirection::Input => (hit.port.clone(), from.clone()),
    };
    let valid = match validator {
        Some(validator) => validator(&canonical_from, &canonical_to),
        None => true,
    };
    Some(ResolvedPort {
        canonical: (canonical_from, canonical_to),
        target: hit.port,
        valid,
    })
}

fn hover_edge(inputs: &FrameInputs, world: Point, cx: &mut App) -> Option<EdgeId> {
    let graph = inputs.graph.read(cx);
    let zoom = inputs.viewport.zoom;
    if graph
        .nearest_port(world, PORT_HIT_RADIUS_PX / zoom, None)
        .is_some()
    {
        return None;
    }
    if graph.node_at(world, &inputs.selection).is_some() {
        return None;
    }
    let tolerance = EDGE_HIT_TOLERANCE_PX / zoom;
    let presentation = &inputs.edge_presentation;
    let software_fast_batch =
        inputs.software_mode && graph.edge_count() > crate::render::FAST_EDGE_COUNT_THRESHOLD;
    let is_active = |edge: &crate::contracts::GraphEdge| {
        inputs.selection.contains_edge(&edge.id)
            || inputs.selection.contains_node(&edge.from.node)
            || inputs.selection.contains_node(&edge.to.node)
            || presentation.highlighted_edges().contains(&edge.id)
            || presentation.running_edges().contains(&edge.id)
    };
    let elbows = crate::render::active_edges_are_elbows(graph, &inputs.selection, presentation, zoom);
    let detail_for = |edge: &crate::contracts::GraphEdge| {
        crate::render::edge_hit_detail(
            zoom,
            is_active(edge) && !elbows,
            software_fast_batch,
            inputs.uses_offscreen_canvas,
        )
    };
    if presentation.visible() {
        graph.edge_at_with_detail(world, tolerance, detail_for, |_| true)
    } else {
        graph.edge_at_with_detail(world, tolerance, detail_for, is_active)
    }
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
    let hit_started = inputs.begin_hit_test();
    let rectangle = Rect::from_corners(start_world, world);
    let selection = {
        let graph = inputs.graph.read(cx);
        Selection::new(graph.nodes_in_marquee(rectangle), Vec::new())
    };
    inputs.finish_hit_test(hit_started);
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
            ScrollDelta::Lines(delta) | ScrollDelta::Pages(delta) => (None, Some(delta.y)),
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
        let delta = event
            .delta
            .pixel_delta_for_viewport(window.line_height(), inputs.bounds.size);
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
    if event.modifiers.control
        && let Some(perf) = &inputs.perf
    {
        perf.zoom_input(GraphGesture::ZoomWheel);
    }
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
    if let Some(perf) = &inputs.perf {
        perf.zoom_input(GraphGesture::ZoomPinch);
    }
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
    let presentation = &inputs.edge_presentation;
    let software_fast_batch =
        inputs.software_mode && graph.edge_count() > crate::render::FAST_EDGE_COUNT_THRESHOLD;
    let is_active = |edge: &crate::contracts::GraphEdge| {
        selection.contains_edge(&edge.id)
            || selection.contains_node(&edge.from.node)
            || selection.contains_node(&edge.to.node)
            || presentation.highlighted_edges().contains(&edge.id)
            || presentation.running_edges().contains(&edge.id)
    };
    let elbows = crate::render::active_edges_are_elbows(graph, selection, presentation, zoom);
    let detail_for = |edge: &crate::contracts::GraphEdge| {
        crate::render::edge_hit_detail(
            zoom,
            is_active(edge) && !elbows,
            software_fast_batch,
            inputs.uses_offscreen_canvas,
        )
    };
    let edge = if presentation.visible() {
        graph.edge_at_with_detail(world, tolerance, detail_for, |_| true)
    } else {
        graph.edge_at_with_detail(world, tolerance, detail_for, is_active)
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
        GraphEvent::ViewportPreview(_) => "viewport_preview",
        GraphEvent::ViewportChanged(_) => "viewport_changed",
        GraphEvent::NodeClicked(_) => "node_clicked",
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
        GraphEvent::ViewportPreview(_) | GraphEvent::ViewportChanged(_) => 0,
        GraphEvent::NodeClicked(_) => 1,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contracts::GraphNode;
    use crate::contracts::GraphPort;
    use crate::contracts::PortId;
    use crate::contracts::PortSide;

    fn node(id: &str, x: f32, direction: PortDirection, side: PortSide) -> GraphNode {
        let mut node = GraphNode::default();
        node.id = NodeId::new(id);
        node.position = Point::new(x, 0.0);
        node.size = Some(Size::new(100.0, 50.0));
        node.size_is_provisional = false;
        node.resizable = true;
        node.draggable = true;
        let mut port = GraphPort::default();
        port.id = PortId::new(match direction {
            PortDirection::Output => "output",
            PortDirection::Input => "input",
        });
        port.side = side;
        port.direction = direction;
        port.offset = 25.0;
        port.offset_from_end = false;
        node.ports = vec![port];
        node
    }

    fn reference(id: &str, port: &str) -> PortRef {
        PortRef {
            node: NodeId::new(id),
            port: PortId::new(port),
        }
    }

    #[test]
    fn valid_port_outranks_closer_incompatible_port() {
        let graph = GraphData::new(
            vec![
                node("source", 0.0, PortDirection::Input, PortSide::Left),
                node("near", 150.0, PortDirection::Input, PortSide::Left),
                node("far", 400.0, PortDirection::Output, PortSide::Left),
                node("out", 800.0, PortDirection::Output, PortSide::Right),
            ],
            Vec::new(),
        );
        let from = reference("source", "input");
        let near = Point::new(150.0, 25.0);
        let output = Point::new(900.0, 25.0);

        let resolved = resolve_port_with(&graph, &from, near, 260.0, None).expect("resolved");
        assert_eq!(resolved.target, reference("far", "output"));
        assert_eq!(
            resolved.canonical,
            (reference("far", "output"), from.clone()),
            "dragging from an input is reported as Output to Input"
        );
        assert_eq!(
            resolve_port_with(&graph, &from, near, 260.0, None).map(|resolved| resolved.target),
            Some(reference("far", "output")),
            "the closer same-direction port is skipped"
        );

        let rejected = |_: &PortRef, _: &PortRef| false;
        let validator: ConnectionValidator = Rc::new(rejected);
        let invalid =
            resolve_port_with(&graph, &from, output, 20.0, Some(&validator)).expect("hit");
        assert_eq!(invalid.target, reference("out", "output"));
        assert!(!invalid.valid);

        let seen = Rc::new(std::cell::RefCell::new(Vec::new()));
        let recorder: ConnectionValidator = {
            let seen = seen.clone();
            Rc::new(move |left: &PortRef, right: &PortRef| {
                seen.borrow_mut().push((left.clone(), right.clone()));
                true
            })
        };
        let forward = resolve_port_with(&graph, &from, output, 20.0, Some(&recorder)).expect("hit");
        assert_eq!(
            seen.borrow().as_slice(),
            std::slice::from_ref(&forward.canonical),
            "the validator sees the canonical Output to Input pair once"
        );
        assert_eq!(
            forward.canonical,
            (reference("out", "output"), from.clone())
        );

        let reverse = resolve_port_with(
            &graph,
            &reference("out", "output"),
            Point::new(0.0, 25.0),
            20.0,
            None,
        )
        .expect("resolved");
        assert_eq!(
            reverse.canonical,
            (reference("out", "output"), from.clone())
        );

        let mut both = node("both", 0.0, PortDirection::Output, PortSide::Right);
        let mut input = GraphPort::default();
        input.id = PortId::new("input");
        input.side = PortSide::Left;
        input.direction = PortDirection::Input;
        input.offset = 25.0;
        both.ports.push(input);
        let same_node = GraphData::new(vec![both], Vec::new());
        let source = reference("both", "output");
        assert_eq!(
            resolve_port_with(&same_node, &source, Point::new(10.0, 25.0), 100.0, None),
            None,
            "a node cannot connect to itself"
        );
    }

    #[test]
    fn select_primary_dragged_node_falls_back_when_pressed_node_is_locked() {
        let locked = NodeId::new("locked");
        let movable = NodeId::new("movable");
        let second = NodeId::new("second");
        let dragged = vec![
            (movable.clone(), Point::new(10.0, 20.0)),
            (second.clone(), Point::new(30.0, 40.0)),
        ];
        assert_eq!(
            select_primary_dragged_node(&locked, &dragged),
            Some(movable.clone())
        );
        assert_eq!(select_primary_dragged_node(&second, &dragged), Some(second));
        assert_eq!(select_primary_dragged_node(&locked, &[]), None);
    }

    #[test]
    fn release_action_ignores_unrelated_mouse_buttons_during_pressed_and_panning() {
        let pressed = GestureState::Pressed(Pressed {
            target: PressTarget::Canvas,
            button: MouseButton::Left,
            shift: false,
            start_screen: gpui_kit::point(px(10.0), px(20.0)),
            start_world: Point::new(10.0, 20.0),
            start_viewport: Viewport::default(),
        });
        assert_eq!(release_action_for(&pressed, MouseButton::Right), None);
        assert_eq!(release_action_for(&pressed, MouseButton::Middle), None);
        assert_eq!(
            release_action_for(&pressed, MouseButton::Left),
            Some(ReleaseAction::Click)
        );

        let panning = GestureState::Panning(Panning {
            button: MouseButton::Middle,
            start_screen: gpui_kit::point(px(10.0), px(20.0)),
            start_viewport: Viewport::default(),
        });
        assert_eq!(release_action_for(&panning, MouseButton::Left), None);
        assert_eq!(release_action_for(&panning, MouseButton::Right), None);
        assert_eq!(
            release_action_for(&panning, MouseButton::Middle),
            Some(ReleaseAction::Pan)
        );
    }
}
