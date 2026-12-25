use std::collections::HashMap;
use std::collections::HashSet;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use std::time::Instant;

use gpui_kit::Hsla;
use theme::Category;
use theme::CubicBezier;

macro_rules! id_type {
    ($name:ident) => {
        #[derive(Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(Arc<str>);

        impl $name {
            pub fn new(id: impl Into<Arc<str>>) -> Self {
                Self(id.into())
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl From<&str> for $name {
            fn from(id: &str) -> Self {
                Self::new(id)
            }
        }

        impl From<String> for $name {
            fn from(id: String) -> Self {
                Self::new(id)
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str(&self.0)
            }
        }
    };
}

id_type!(NodeId);
id_type!(PortId);
id_type!(EdgeId);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

impl Point {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Size {
    pub width: f32,
    pub height: f32,
}

impl Size {
    pub const fn new(width: f32, height: f32) -> Self {
        Self { width, height }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub origin: Point,
    pub size: Size,
}

impl Rect {
    pub const fn new(origin: Point, size: Size) -> Self {
        Self { origin, size }
    }

    pub fn from_corners(a: Point, b: Point) -> Self {
        let x = a.x.min(b.x);
        let y = a.y.min(b.y);
        Self {
            origin: Point::new(x, y),
            size: Size::new((a.x - b.x).abs(), (a.y - b.y).abs()),
        }
    }

    pub fn right(&self) -> f32 {
        self.origin.x + self.size.width
    }

    pub fn bottom(&self) -> f32 {
        self.origin.y + self.size.height
    }

    pub fn center(&self) -> Point {
        Point::new(
            self.origin.x + self.size.width / 2.0,
            self.origin.y + self.size.height / 2.0,
        )
    }

    pub fn contains(&self, point: Point) -> bool {
        point.x >= self.origin.x
            && point.x <= self.right()
            && point.y >= self.origin.y
            && point.y <= self.bottom()
    }

    pub fn intersects(&self, other: &Rect) -> bool {
        self.origin.x <= other.right()
            && other.origin.x <= self.right()
            && self.origin.y <= other.bottom()
            && other.origin.y <= self.bottom()
    }

    pub fn intersection_area(&self, other: &Rect) -> f32 {
        let left = self.origin.x.max(other.origin.x);
        let top = self.origin.y.max(other.origin.y);
        let right = self.right().min(other.right());
        let bottom = self.bottom().min(other.bottom());
        if right <= left || bottom <= top {
            0.0
        } else {
            (right - left) * (bottom - top)
        }
    }

    pub fn contains_rect(&self, other: &Rect) -> bool {
        other.origin.x >= self.origin.x
            && other.origin.y >= self.origin.y
            && other.right() <= self.right()
            && other.bottom() <= self.bottom()
    }

    pub fn inflate(&self, amount: f32) -> Rect {
        Rect {
            origin: Point::new(self.origin.x - amount, self.origin.y - amount),
            size: Size::new(
                self.size.width + amount * 2.0,
                self.size.height + amount * 2.0,
            ),
        }
    }

    pub fn union(&self, other: &Rect) -> Rect {
        Rect::from_corners(
            Point::new(
                self.origin.x.min(other.origin.x),
                self.origin.y.min(other.origin.y),
            ),
            Point::new(
                self.right().max(other.right()),
                self.bottom().max(other.bottom()),
            ),
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct GraphNode {
    pub id: NodeId,
    pub position: Point,
    pub size: Option<Size>,
    pub size_is_provisional: bool,
    pub content_size: Option<Size>,
    pub layer: i32,
    pub ports: Vec<GraphPort>,
    pub resizable: bool,
    pub draggable: bool,
    fixed_size: bool,
}

impl Default for GraphNode {
    fn default() -> Self {
        Self {
            id: NodeId::default(),
            position: Point::default(),
            size: None,
            size_is_provisional: false,
            content_size: None,
            layer: 0,
            ports: Vec::new(),
            resizable: false,
            draggable: true,
            fixed_size: false,
        }
    }
}

impl GraphNode {
    pub fn with_fixed_size(mut self, fixed: bool) -> Self {
        self.fixed_size = fixed;
        self
    }

    pub fn fixed_size(&self) -> bool {
        self.fixed_size
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PortSide {
    Top,
    Right,
    Bottom,
    #[default]
    Left,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PortDirection {
    #[default]
    Output,
    Input,
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct GraphPort {
    pub id: PortId,
    pub side: PortSide,
    pub direction: PortDirection,
    pub offset: f32,
    pub offset_from_end: bool,
    category: Option<Category>,
}

impl Default for GraphPort {
    fn default() -> Self {
        Self {
            id: PortId::default(),
            side: PortSide::default(),
            direction: PortDirection::Output,
            offset: 0.0,
            offset_from_end: false,
            category: None,
        }
    }
}

impl GraphPort {
    pub fn with_category(mut self, category: Category) -> Self {
        self.category = Some(category);
        self
    }

    pub fn category(&self) -> Option<Category> {
        self.category
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct PortRef {
    pub node: NodeId,
    pub port: PortId,
}

#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct GraphEdge {
    pub id: EdgeId,
    pub from: PortRef,
    pub to: PortRef,
    pub style: EdgeStyle,
    pub label: Option<String>,
    pub quiet: bool,
    pub dimming: f32,
}

impl GraphEdge {
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub(crate) fn emphasis_differs(&self, other: &Self) -> bool {
        self.quiet != other.quiet || self.dimming.to_bits() != other.dimming.to_bits()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum EdgeStyle {
    #[default]
    Bezier,
    Polyline,
    Dashed,
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Viewport {
    pub offset: Point,
    pub zoom: f32,
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            offset: Point::default(),
            zoom: 1.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum GridStyle {
    #[default]
    Dots,
    Hidden,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DetailLevel {
    #[default]
    Full,
    Simplified,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum GraphTool {
    #[default]
    Select,
    Pan,
    Marquee,
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct GraphConfig {
    pub min_zoom: f32,
    pub max_zoom: f32,
    pub snap: Option<f32>,
    pub grid: GridStyle,
    pub connection_radius: f32,
    pub tool: GraphTool,
    pub viewport_duration: Duration,
    pub viewport_easing: CubicBezier,
}

impl Default for GraphConfig {
    fn default() -> Self {
        Self {
            min_zoom: 0.2,
            max_zoom: 8.0,
            snap: None,
            grid: GridStyle::Dots,
            connection_radius: 20.0,
            tool: GraphTool::Select,
            viewport_duration: Duration::ZERO,
            viewport_easing: CubicBezier::default(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    nodes: Vec<NodeId>,
    edges: Vec<EdgeId>,
    node_set: HashSet<NodeId>,
    edge_set: HashSet<EdgeId>,
}

impl Selection {
    pub fn new(
        nodes: impl IntoIterator<Item = NodeId>,
        edges: impl IntoIterator<Item = EdgeId>,
    ) -> Self {
        let mut selection = Self::default();
        for node in nodes {
            if selection.node_set.insert(node.clone()) {
                selection.nodes.push(node);
            }
        }
        for edge in edges {
            if selection.edge_set.insert(edge.clone()) {
                selection.edges.push(edge);
            }
        }
        selection
    }

    pub fn nodes(&self) -> &[NodeId] {
        &self.nodes
    }

    pub fn edges(&self) -> &[EdgeId] {
        &self.edges
    }

    pub fn contains_node(&self, node: &NodeId) -> bool {
        self.node_set.contains(node)
    }

    pub fn contains_edge(&self, edge: &EdgeId) -> bool {
        self.edge_set.contains(edge)
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty() && self.edges.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct EdgePresentation {
    visible: bool,
    active_color: Option<Hsla>,
    highlighted_edges: Arc<HashSet<EdgeId>>,
    running_edges: Arc<HashSet<EdgeId>>,
    run_starts: Arc<HashMap<EdgeId, Instant>>,
    focused_node: Option<NodeId>,
    animated: bool,
    reduced_motion: bool,
}

impl Default for EdgePresentation {
    fn default() -> Self {
        Self {
            visible: true,
            active_color: None,
            highlighted_edges: Arc::new(HashSet::new()),
            running_edges: Arc::new(HashSet::new()),
            run_starts: Arc::new(HashMap::new()),
            focused_node: None,
            animated: false,
            reduced_motion: false,
        }
    }
}

impl EdgePresentation {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }

    pub fn with_active_color(mut self, color: Option<Hsla>) -> Self {
        self.active_color = color;
        self
    }

    pub fn with_highlighted_edges(mut self, edges: Arc<HashSet<EdgeId>>) -> Self {
        self.highlighted_edges = edges;
        self
    }

    pub fn with_running_edges(mut self, edges: Arc<HashSet<EdgeId>>) -> Self {
        self.running_edges = edges;
        self
    }

    pub fn with_run_starts(mut self, starts: Arc<HashMap<EdgeId, Instant>>) -> Self {
        self.run_starts = starts;
        self
    }

    pub fn with_focused_node(mut self, node: Option<NodeId>) -> Self {
        self.focused_node = node;
        self
    }

    pub fn with_animated(mut self, animated: bool) -> Self {
        self.animated = animated;
        self
    }

    pub fn with_reduced_motion(mut self, reduced_motion: bool) -> Self {
        self.reduced_motion = reduced_motion;
        self
    }

    pub fn visible(&self) -> bool {
        self.visible
    }

    pub fn active_color(&self) -> Option<Hsla> {
        self.active_color
    }

    pub fn highlighted_edges(&self) -> &Arc<HashSet<EdgeId>> {
        &self.highlighted_edges
    }

    pub fn running_edges(&self) -> &Arc<HashSet<EdgeId>> {
        &self.running_edges
    }

    pub fn run_starts(&self) -> &Arc<HashMap<EdgeId, Instant>> {
        &self.run_starts
    }

    pub fn focused_node(&self) -> Option<&NodeId> {
        self.focused_node.as_ref()
    }

    pub fn animated(&self) -> bool {
        self.animated
    }

    pub fn reduced_motion(&self) -> bool {
        self.reduced_motion
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum GraphTarget {
    Canvas,
    Node(NodeId),
    Edge(EdgeId),
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum DropPayload {
    Files(Vec<PathBuf>),
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum GraphEvent {
    NodesMoved(Vec<(NodeId, Point)>),
    NodeResized(NodeId, Size),
    NodeMeasured(NodeId, Size),
    Connected {
        from: PortRef,
        to: PortRef,
    },
    ConnectionDropped {
        from: PortRef,
        position: Point,
    },
    EdgeRemoveRequested(Vec<EdgeId>),
    SelectionChanged(Selection),
    ViewportPreview(Viewport),
    ViewportChanged(Viewport),
    NodeClicked(NodeId),
    NodeActivated(NodeId),
    EdgeActivated(EdgeId),
    NodeHovered(Option<NodeId>),
    CanvasDoubleClicked {
        position: Point,
    },
    ContextMenu {
        target: GraphTarget,
        position: Point,
    },
    Drop {
        position: Point,
        payload: DropPayload,
    },
    MiniMapNodeClicked(NodeId),
    MiniMapNodeActivated(NodeId),
    MiniMapNodeHovered(Option<NodeId>),
}

pub use crate::{
    controller::GraphController,
    data::{EdgePatch, GraphData, GraphDelta, GraphDeltaError, GraphDeltaResult, NodePatch},
    element::NodeGraph,
    minimap::MiniMap,
};
