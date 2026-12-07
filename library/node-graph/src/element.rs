use std::rc::Rc;

use gpui_kit::AnyElement;
use gpui_kit::App;
use gpui_kit::Div;
use gpui_kit::ElementId;
use gpui_kit::Entity;
use gpui_kit::InteractiveElement;
use gpui_kit::IntoElement;
use gpui_kit::Stateful;
use gpui_kit::Window;
use gpui_kit::div;

use crate::contracts::{
    DetailLevel, GraphConfig, GraphEvent, NodeId, PortRef, Selection, Viewport,
};
use crate::data::GraphData;

pub(crate) type EventHandler = Rc<dyn Fn(GraphEvent, &mut Window, &mut App)>;
pub(crate) type ConnectionValidator = Rc<dyn Fn(&PortRef, &PortRef) -> bool>;
pub(crate) type DetailResolver = Rc<dyn Fn(f32) -> DetailLevel>;
pub(crate) type NodeRenderer =
    Rc<dyn Fn(&NodeId, DetailLevel, &mut Window, &mut App) -> AnyElement>;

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
}

impl IntoElement for NodeGraph {
    type Element = Stateful<Div>;

    fn into_element(self) -> Self::Element {
        div().id(self.id)
    }
}
