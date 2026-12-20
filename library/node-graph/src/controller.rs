use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;
use std::time::Instant;

use gpui_kit::App;
use gpui_kit::Pixels;
use gpui_kit::Size as PixelSize;
use gpui_kit::Window;
use gpui_kit::base::motion::Easing;
use tracing::debug;
use tracing::trace;

use crate::contracts::GraphEvent;
use crate::contracts::NodeId;
use crate::contracts::Point;
use crate::contracts::Rect;
use crate::contracts::Selection;
use crate::contracts::Size;
use crate::contracts::Viewport;
use crate::interaction;
use crate::interaction::FrameInputs;
use crate::interaction::event_count;
use crate::interaction::event_name;
use crate::viewport::ViewportInsets;
use crate::viewport::ZoomRange;
use crate::viewport::center_viewport;
use crate::viewport::fit_viewport_with_occluders_and_hide_when_fitted;
use crate::viewport::reveal_viewport_with_required;
use crate::viewport::screen_to_world;
use crate::viewport::world_to_screen;

#[derive(Clone, Default)]
#[non_exhaustive]
pub struct GraphController {
    state: Rc<RefCell<ControllerState>>,
}

#[derive(Default)]
struct ControllerState {
    attached: Option<Rc<FrameInputs>>,
    pending: Option<ViewportRequest>,
    frame_pending: bool,
    transition: Option<ViewportTransition>,
    glow: Option<(NodeId, Instant)>,
    viewport_insets: ViewportInsets,
    frame_insets: ViewportInsets,
}

enum ViewportRequest {
    Fit(Option<Vec<NodeId>>, f32, f32, Vec<Rect>, Vec<Rect>),
    Reveal {
        bounds: Rect,
        required: Rect,
        margin: f32,
        max_zoom: f32,
        occluders: Vec<Rect>,
    },
    Center(Point, Option<f32>),
    Reset,
    Node(NodeId),
}

struct ViewportTransition {
    from: Viewport,
    to: Viewport,
    current: Viewport,
    node: Option<NodeId>,
    started_at: Instant,
    duration: Duration,
    easing: Easing,
    insets: ViewportInsets,
}

impl ViewportTransition {
    fn new(
        request: ViewportRequest,
        inputs: &FrameInputs,
        cx: &App,
        insets: ViewportInsets,
        frame_insets: ViewportInsets,
    ) -> Option<Self> {
        let from = inputs.viewport;
        let view = view_size(inputs.bounds.size);
        let range = ZoomRange::from_config(&inputs.config);
        let fit_insets = insets.plus(frame_insets);
        let uses_fit_insets = matches!(&request, ViewportRequest::Fit(..));
        let mut node = None;
        let mut unchanged = false;
        let to = match request {
            ViewportRequest::Fit(
                ids,
                padding,
                max_zoom,
                occluders,
                hide_when_fitted_occluders,
            ) => {
                let bounds = inputs.graph.read(cx).content_bounds(ids.as_deref())?;
                fit_viewport_with_occluders_and_hide_when_fitted(
                    bounds,
                    view,
                    padding,
                    range.with_max_zoom(max_zoom),
                    fit_insets,
                    &occluders,
                    &hide_when_fitted_occluders,
                )
            }
            ViewportRequest::Reveal {
                bounds,
                required,
                margin,
                max_zoom,
                occluders,
            } => {
                let viewport = reveal_viewport_with_required(
                    bounds,
                    required,
                    from,
                    view,
                    range.with_max_zoom(max_zoom),
                    insets,
                    margin,
                    &occluders,
                );
                unchanged = viewport == from;
                viewport
            }
            ViewportRequest::Center(point, zoom) => center_viewport(
                point,
                zoom.unwrap_or(from.zoom),
                view,
                range,
                insets,
            ),
            ViewportRequest::Reset => {
                let center = screen_to_world(from, insets.visible_center(view));
                center_viewport(center, 1., view, range, insets)
            }
            ViewportRequest::Node(id) => {
                let center = inputs.graph.read(cx).node_rect(&id)?.center();
                node = Some(id);
                center_viewport(center, from.zoom, view, range, insets)
            }
        };
        if unchanged {
            return None;
        }
        let curve = inputs.config.viewport_easing;
        let easing =
            Easing::cubic_bezier(curve.x1, curve.y1, curve.x2, curve.y2).unwrap_or_default();
        let transition_insets = if uses_fit_insets {
            fit_insets
        } else {
            insets
        };
        Some(Self {
            from,
            to,
            current: from,
            node,
            started_at: cx.background_executor().now(),
            duration: inputs.config.viewport_duration,
            easing,
            insets: transition_insets,
        })
    }

    fn sample(&self, view: Size, range: ZoomRange, elapsed: Duration) -> Viewport {
        if elapsed.is_zero() {
            return self.from;
        }
        let fraction = elapsed.as_secs_f32() / self.duration.as_secs_f32();
        let progress = self.easing.sample(fraction);
        let center = self.insets.visible_center(view);
        let start = screen_to_world(self.from, center);
        let end = screen_to_world(self.to, center);
        let mix = |a: f32, b: f32| a + (b - a) * progress;
        center_viewport(
            Point::new(mix(start.x, end.x), mix(start.y, end.y)),
            mix(self.from.zoom.ln(), self.to.zoom.ln()).exp(),
            view,
            range,
            self.insets,
        )
    }
}

impl GraphController {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_viewport_insets(&self, left: f32, right: f32) {
        self.state.borrow_mut().viewport_insets = ViewportInsets::new(left, right);
    }

    pub fn set_viewport_frame_insets(&self, left: f32, top: f32, right: f32, bottom: f32) {
        self.state.borrow_mut().frame_insets = ViewportInsets::full(left, top, right, bottom);
    }

    pub(crate) fn viewport_insets(&self) -> ViewportInsets {
        self.state.borrow().viewport_insets
    }

    pub(crate) fn attach(&self, inputs: Rc<FrameInputs>, window: &Window, cx: &mut App) {
        let mut state = self.state.borrow_mut();
        state.attached = Some(inputs);
        if state.pending.is_some() && !state.frame_pending {
            state.frame_pending = true;
            let controller = self.clone();
            window.defer(cx, move |window, cx| controller.advance(window, cx));
        }
    }

    pub(crate) fn inputs(&self) -> Option<Rc<FrameInputs>> {
        self.state.borrow().attached.clone()
    }

    pub(crate) fn emit(&self, event: GraphEvent, window: &mut Window, cx: &mut App) -> bool {
        let Some(inputs) = self.inputs() else {
            debug!("graph controller not attached");
            return false;
        };
        trace!(
            event = event_name(&event),
            count = event_count(&event),
            "graph event emitted"
        );
        if let Some(handler) = &inputs.on_event {
            handler(event, window, cx);
        }
        true
    }

    pub fn fit(&self, nodes: Option<&[NodeId]>, padding: f32, window: &mut Window) {
        let Some(inputs) = self.inputs() else {
            debug!("graph controller not attached");
            return;
        };
        let max_zoom = inputs.config.max_zoom;
        self.fit_with_max_zoom(nodes, padding, max_zoom, window);
    }

    pub fn fit_with_max_zoom(
        &self,
        nodes: Option<&[NodeId]>,
        padding: f32,
        max_zoom: f32,
        window: &mut Window,
    ) {
        self.fit_with_max_zoom_and_occluders(nodes, padding, max_zoom, &[], &[], window);
    }

    pub fn fit_with_occluders(
        &self,
        nodes: Option<&[NodeId]>,
        padding: f32,
        occluders: &[Rect],
        window: &mut Window,
    ) {
        let Some(inputs) = self.inputs() else {
            debug!("graph controller not attached");
            return;
        };
        let max_zoom = inputs.config.max_zoom;
        self.fit_with_max_zoom_and_occluders(nodes, padding, max_zoom, occluders, &[], window);
    }

    pub fn fit_with_occluders_and_hide_when_fitted(
        &self,
        nodes: Option<&[NodeId]>,
        padding: f32,
        occluders: &[Rect],
        hide_when_fitted_occluders: &[Rect],
        window: &mut Window,
    ) {
        let Some(inputs) = self.inputs() else {
            debug!("graph controller not attached");
            return;
        };
        let max_zoom = inputs.config.max_zoom;
        self.fit_with_max_zoom_and_occluders(
            nodes,
            padding,
            max_zoom,
            occluders,
            hide_when_fitted_occluders,
            window,
        );
    }

    fn fit_with_max_zoom_and_occluders(
        &self,
        nodes: Option<&[NodeId]>,
        padding: f32,
        max_zoom: f32,
        occluders: &[Rect],
        hide_when_fitted_occluders: &[Rect],
        window: &mut Window,
    ) {
        let ids = nodes.map(<[NodeId]>::to_vec);
        self.request(
            ViewportRequest::Fit(
                ids,
                padding,
                max_zoom,
                occluders.to_vec(),
                hide_when_fitted_occluders.to_vec(),
            ),
            window,
        );
    }

    pub fn reveal_bounds(
        &self,
        bounds: Rect,
        margin: f32,
        max_zoom: f32,
        occluders: &[Rect],
        window: &Window,
    ) {
        self.reveal_bounds_with_required(bounds, bounds, margin, max_zoom, occluders, window);
    }

    pub fn reveal_bounds_with_required(
        &self,
        bounds: Rect,
        required: Rect,
        margin: f32,
        max_zoom: f32,
        occluders: &[Rect],
        window: &Window,
    ) {
        self.request(
            ViewportRequest::Reveal {
                bounds,
                required,
                margin,
                max_zoom,
                occluders: occluders.to_vec(),
            },
            window,
        );
    }

    pub fn select_nodes(&self, nodes: Vec<NodeId>, window: &mut Window, cx: &mut App) {
        let selection = Selection::new(nodes, Vec::new());
        self.emit(GraphEvent::SelectionChanged(selection), window, cx);
    }

    pub fn center_on(&self, point: Point, zoom: Option<f32>, window: &mut Window) {
        self.request(ViewportRequest::Center(point, zoom), window);
    }

    pub fn reset_zoom(&self, window: &mut Window) {
        self.request(ViewportRequest::Reset, window);
    }

    pub fn focus_node_on_layout(&self, id: NodeId) {
        self.state.borrow_mut().pending = Some(ViewportRequest::Node(id));
    }

    pub fn focus_node(&self, id: NodeId, window: &Window) {
        self.request(ViewportRequest::Node(id), window);
    }

    pub fn is_attached(&self) -> bool {
        self.inputs().is_some()
    }

    fn request(&self, request: ViewportRequest, window: &Window) {
        if self.inputs().is_none() {
            debug!("graph controller not attached");
            return;
        }
        self.state.borrow_mut().pending = Some(request);
        self.schedule_frame(window);
    }

    fn schedule_frame(&self, window: &Window) {
        if std::mem::replace(&mut self.state.borrow_mut().frame_pending, true) {
            return;
        }
        let controller = self.clone();
        window.on_next_frame(move |window, cx| controller.advance(window, cx));
    }

    fn advance(&self, window: &mut Window, cx: &mut App) {
        let Some(inputs) = self.inputs() else {
            return;
        };
        let mut state = self.state.borrow_mut();
        state.frame_pending = false;
        let insets = state.viewport_insets;
        let frame_insets = state.frame_insets;
        if let Some(request) = state.pending.take()
            && let Some(transition) =
                ViewportTransition::new(request, &inputs, cx, insets, frame_insets)
        {
            state.transition = Some(transition);
            state.glow = None;
        }
        let Some(mut transition) = state.transition.take() else {
            return;
        };
        let view = view_size(inputs.bounds.size);
        let range = ZoomRange::from_config(&inputs.config);
        if let Some(id) = &transition.node
            && let Some(bounds) = inputs.graph.read(cx).node_rect(id)
        {
            transition.to = center_viewport(
                bounds.center(),
                transition.to.zoom,
                view,
                range,
                transition.insets,
            );
        }
        let now = cx.background_executor().now();
        let elapsed = now.saturating_duration_since(transition.started_at);
        let animate =
            window.is_window_active() && !cx.reduce_motion() && !transition.duration.is_zero();
        if !animate || elapsed >= transition.duration || transition.from == transition.to {
            if animate {
                state.glow = transition.node.map(|id| (id, now));
            }
            drop(state);
            self.emit(GraphEvent::ViewportChanged(transition.to), window, cx);
        } else {
            transition.current = transition.sample(view, range, elapsed);
            let current = transition.current;
            state.transition = Some(transition);
            drop(state);
            self.schedule_frame(window);
            if current != inputs.viewport {
                self.emit(GraphEvent::ViewportPreview(current), window, cx);
            }
        }
    }

    pub fn cancel_viewport_transition(&self, window: &mut Window, cx: &mut App) {
        let mut state = self.state.borrow_mut();
        state.pending = None;
        let transition = state.transition.take();
        drop(state);
        if let Some(transition) = transition {
            self.emit(GraphEvent::ViewportChanged(transition.current), window, cx);
        }
    }

    pub(crate) fn glow(&self, now: Instant, duration: Duration) -> Option<(NodeId, f32)> {
        let mut state = self.state.borrow_mut();
        let (id, start) = state.glow.as_ref()?;
        let elapsed = now.saturating_duration_since(*start);
        if elapsed >= duration {
            state.glow = None;
            return None;
        }
        let opacity = 1. - elapsed.as_secs_f32() / duration.as_secs_f32();
        Some((id.clone(), opacity))
    }

    pub fn screen_to_world(&self, point: Point) -> Point {
        let Some(inputs) = self.inputs() else {
            return point;
        };
        let local = Point::new(
            point.x - f32::from(inputs.bounds.origin.x),
            point.y - f32::from(inputs.bounds.origin.y),
        );
        screen_to_world(inputs.viewport, local)
    }

    pub fn world_to_screen(&self, point: Point) -> Point {
        let Some(inputs) = self.inputs() else {
            return point;
        };
        let screen = world_to_screen(inputs.viewport, point);
        Point::new(
            screen.x + f32::from(inputs.bounds.origin.x),
            screen.y + f32::from(inputs.bounds.origin.y),
        )
    }

    pub fn cancel_gesture(&self, window: &mut Window) -> bool {
        let Some(interaction) = self.inputs().and_then(|inputs| inputs.live_interaction()) else {
            return false;
        };
        interaction::cancel_gesture(&interaction, window)
    }

    pub fn update_drag_modifiers(&self, alt: bool, window: &mut Window, cx: &App) {
        let Some(inputs) = self.inputs() else {
            return;
        };
        let Some(interaction) = inputs.live_interaction() else {
            return;
        };
        interaction::update_drag_modifiers(&inputs, &interaction, alt, window, cx);
    }

    pub fn set_space_pan(&self, held: bool, window: &mut Window) {
        let Some(interaction) = self.inputs().and_then(|inputs| inputs.live_interaction()) else {
            return;
        };
        interaction::set_space_pan(&interaction, held, window);
    }

    pub fn nudge_selection(&self, delta: Point, window: &mut Window, cx: &mut App) -> bool {
        let Some(inputs) = self.inputs() else {
            return false;
        };
        let Some(interaction) = inputs.live_interaction() else {
            return false;
        };
        interaction::nudge_selection(&inputs, &interaction, delta, window, cx)
    }
}

fn view_size(size: PixelSize<Pixels>) -> Size {
    Size::new(f32::from(size.width), f32::from(size.height))
}
