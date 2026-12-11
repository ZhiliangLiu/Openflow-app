use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::App;
use gpui_kit::Pixels;
use gpui_kit::Size as PixelSize;
use gpui_kit::Window;
use tracing::debug;
use tracing::trace;

use crate::contracts::GraphEvent;
use crate::contracts::NodeId;
use crate::contracts::Point;
use crate::contracts::Selection;
use crate::contracts::Size;
use crate::interaction;
use crate::interaction::FrameInputs;
use crate::interaction::event_count;
use crate::interaction::event_name;
use crate::viewport::ZoomRange;
use crate::viewport::center_viewport;
use crate::viewport::fit_viewport;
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
}

impl GraphController {
    pub fn new() -> Self {
        Self::default()
    }

    pub(crate) fn attach(&self, inputs: Rc<FrameInputs>) {
        self.state.borrow_mut().attached = Some(inputs);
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
        if self.inputs().is_none() {
            debug!("graph controller not attached");
            return;
        }
        let selected = nodes.map(<[NodeId]>::to_vec);
        let controller = self.clone();
        window.on_next_frame(move |window, cx| {
            let Some(inputs) = controller.inputs() else {
                debug!("graph controller not attached");
                return;
            };
            let bounds = {
                let graph = inputs.graph.read(cx);
                graph.content_bounds(selected.as_deref())
            };
            let Some(bounds) = bounds else {
                return;
            };
            let view = view_size(inputs.bounds.size);
            let viewport = fit_viewport(
                bounds,
                view,
                padding,
                ZoomRange::from_config(&inputs.config).with_max_zoom(max_zoom),
            );
            controller.emit(GraphEvent::ViewportChanged(viewport), window, cx);
        });
    }

    pub fn select_nodes(&self, nodes: Vec<NodeId>, window: &mut Window, cx: &mut App) {
        let selection = Selection::new(nodes, Vec::new());
        self.emit(GraphEvent::SelectionChanged(selection), window, cx);
    }

    pub fn center_on(&self, point: Point, zoom: Option<f32>, window: &mut Window) {
        if self.inputs().is_none() {
            debug!("graph controller not attached");
            return;
        }
        let controller = self.clone();
        window.on_next_frame(move |window, cx| {
            let Some(inputs) = controller.inputs() else {
                debug!("graph controller not attached");
                return;
            };
            let zoom = zoom.unwrap_or(inputs.viewport.zoom);
            let view = view_size(inputs.bounds.size);
            let viewport =
                center_viewport(point, zoom, view, ZoomRange::from_config(&inputs.config));
            controller.emit(GraphEvent::ViewportChanged(viewport), window, cx);
        });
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
