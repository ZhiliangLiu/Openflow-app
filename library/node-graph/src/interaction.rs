use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::Bounds;
use gpui_kit::Entity;
use gpui_kit::Hitbox;
use gpui_kit::Pixels;
use gpui_kit::Window;

use crate::contracts::{GraphConfig, NodeId, Point, PortRef, Rect, Selection, Size, Viewport};
use crate::data::GraphData;
use crate::element::{ConnectionValidator, EventHandler};

#[derive(Default)]
pub(crate) struct Interaction {
    preview: Preview,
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
    pub(crate) graph: Entity<GraphData>,
    pub(crate) selection: Selection,
    pub(crate) viewport: Viewport,
    pub(crate) config: GraphConfig,
    pub(crate) bounds: Bounds<Pixels>,
    pub(crate) on_event: Option<EventHandler>,
    pub(crate) validator: Option<ConnectionValidator>,
}

impl Interaction {
    pub(crate) fn preview(&self) -> &Preview {
        &self.preview
    }
}

pub(crate) fn register_listeners(
    _interaction: Rc<RefCell<Interaction>>,
    _hitbox: Hitbox,
    _inputs: Rc<FrameInputs>,
    _window: &mut Window,
) {
}
