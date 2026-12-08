use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use app::{CanvasChange, CanvasDocument, EdgeId, Node, NodeId, NodeRunState};
use gpui_kit::SharedString;
use node_graph::{
    DetailLevel, EdgeStyle, GraphData, GraphEdge, GraphNode, GraphPort, Point, PortDirection,
    PortId, PortRef, PortSide, Size,
};

use crate::perf::WorkloadCounters;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZoomTier {
    Full,
    SimplifiedCard,
    ColorBlock,
}

#[derive(Clone, Debug)]
pub struct NodeViewModel {
    pub id: NodeId,
    pub node_type: SharedString,
    pub title: SharedString,
    pub summary: SharedString,
    pub detail_meta: Option<SharedString>,
    pub run_state: Option<NodeRunState>,
    pub quote_label: Option<SharedString>,
    pub has_image: bool,
    pub image_key: Option<SharedString>,
}

#[derive(Clone, Debug, Default)]
pub struct ReferenceIndex {
    incoming: HashMap<NodeId, Vec<EdgeId>>,
    outgoing: HashMap<NodeId, Vec<EdgeId>>,
    neighbors: HashMap<NodeId, Vec<NodeId>>,
    ordered_refs: HashMap<NodeId, Vec<NodeId>>,
    fingerprint: u64,
}

impl ReferenceIndex {
    pub fn rebuild(doc: &CanvasDocument) -> Self {
        let mut index = Self::default();
        let mut sources = HashMap::new();
        for edge in doc.edges() {
            let Some(id) = edge.id().cloned() else {
                continue;
            };
            let source = edge.source().clone();
            let target = edge.target().clone();
            sources.insert(id.clone(), source.clone());
            index
                .incoming
                .entry(target.clone())
                .or_default()
                .push(id.clone());
            index.outgoing.entry(source.clone()).or_default().push(id);
            let neighbors = index.neighbors.entry(target.clone()).or_default();
            if !neighbors.contains(&source) {
                neighbors.push(source.clone());
            }
            let neighbors = index.neighbors.entry(source.clone()).or_default();
            if !neighbors.contains(&target) {
                neighbors.push(target);
            }
        }
        for node in doc.nodes() {
            let order = reference_order(node.data());
            let mut ordered = index
                .incoming
                .get(node.id())
                .into_iter()
                .flatten()
                .filter_map(|edge| sources.get(edge).cloned())
                .collect::<Vec<_>>();
            if !order.is_empty() {
                ordered.sort_by_key(|source| {
                    order
                        .iter()
                        .position(|candidate| candidate == source)
                        .unwrap_or(usize::MAX)
                });
            }
            index.ordered_refs.insert(node.id().clone(), ordered);
        }
        index
    }

    pub fn related_edges<'a>(&'a self, node: &NodeId) -> impl Iterator<Item = &'a EdgeId> {
        self.incoming
            .get(node)
            .into_iter()
            .flatten()
            .chain(self.outgoing.get(node).into_iter().flatten())
    }

    pub fn related_nodes(&self, node: &NodeId) -> &[NodeId] {
        self.neighbors.get(node).map(Vec::as_slice).unwrap_or(&[])
    }

    pub fn ordered_references(&self, node: &NodeId) -> &[NodeId] {
        self.ordered_refs
            .get(node)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn fingerprint(&self) -> u64 {
        self.fingerprint
    }
}

fn reference_order(data: Option<&serde_json::Value>) -> Vec<NodeId> {
    let Some(data) = data else {
        return Vec::new();
    };
    let value = data
        .get("referenceOrder")
        .and_then(|value| value.get("in"))
        .or_else(|| data.get("referenceOrder"));
    value
        .and_then(serde_json::Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(serde_json::Value::as_str)
                .filter_map(|value| NodeId::parse(value).ok())
                .collect()
        })
        .unwrap_or_default()
}

fn fingerprint(doc: &CanvasDocument) -> u64 {
    let mut hasher = DefaultHasher::new();
    for edge in doc.edges() {
        edge.id().hash(&mut hasher);
        edge.source().hash(&mut hasher);
        edge.target().hash(&mut hasher);
    }
    hasher.finish()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProjectionOutcome {
    pub graph_replaced: bool,
    pub rebuilt_nodes: usize,
    pub reference_index_rebuilt: bool,
}

struct CachedNode {
    node: Arc<Node>,
    view: NodeViewModel,
    graph: GraphNode,
}

pub struct CanvasProjection {
    counters: Arc<WorkloadCounters>,
    nodes: HashMap<NodeId, CachedNode>,
    order: Vec<NodeId>,
    references: ReferenceIndex,
    measured: HashMap<NodeId, Size>,
    edges: usize,
    edge_fingerprint: u64,
}

impl CanvasProjection {
    pub fn new(counters: Arc<WorkloadCounters>) -> Self {
        Self {
            counters,
            nodes: HashMap::new(),
            order: Vec::new(),
            references: ReferenceIndex::default(),
            measured: HashMap::new(),
            edges: 0,
            edge_fingerprint: 0,
        }
    }

    pub fn counters(&self) -> &Arc<WorkloadCounters> {
        &self.counters
    }

    pub fn sync_full(
        &mut self,
        doc: &CanvasDocument,
        graph: &gpui_kit::Entity<GraphData>,
        cx: &mut gpui_kit::App,
    ) -> ProjectionOutcome {
        self.counters.projection_run();
        let mut rebuilt = 0usize;
        let mut next = HashMap::with_capacity(doc.nodes().len());
        let mut order = Vec::with_capacity(doc.nodes().len());
        for node in doc.nodes() {
            let id = node.id().clone();
            order.push(id.clone());
            if let Some(cached) = self.nodes.get(&id)
                && Arc::ptr_eq(&cached.node, node)
            {
                next.insert(
                    id,
                    CachedNode {
                        node: Arc::clone(node),
                        view: cached.view.clone(),
                        graph: cached.graph.clone(),
                    },
                );
                continue;
            }
            let view = view_model(node, self.measured.get(&id).copied());
            let graph_node = graph_node(node, self.measured.get(&id).copied());
            rebuilt += 1;
            self.counters.node_view_model_rebuilt();
            next.insert(
                id,
                CachedNode {
                    node: Arc::clone(node),
                    view,
                    graph: graph_node,
                },
            );
        }
        let geometry_changed = next.len() != self.nodes.len()
            || next.iter().any(|(id, cached)| {
                self.nodes
                    .get(id)
                    .is_none_or(|previous| previous.graph != cached.graph)
            });
        self.nodes = next;
        self.order = order;
        self.edges = doc.edges().len();
        let mut reference_rebuilt = false;
        let current_fingerprint = fingerprint(doc);
        if geometry_changed
            || current_fingerprint != self.edge_fingerprint
            || self.references.incoming.is_empty() && !doc.edges().is_empty()
        {
            self.replace_graph(doc, graph, cx);
            reference_rebuilt = true;
            self.references = ReferenceIndex::rebuild(doc);
            self.edge_fingerprint = current_fingerprint;
            self.counters.reference_index_rebuilt();
        }
        logging::trace!(
            nodes = self.node_count(),
            rebuilt,
            graph_replaced = geometry_changed,
            "canvas projection updated"
        );
        ProjectionOutcome {
            graph_replaced: geometry_changed,
            rebuilt_nodes: rebuilt,
            reference_index_rebuilt: reference_rebuilt,
        }
    }

    pub fn apply_change(
        &mut self,
        doc: &CanvasDocument,
        change: &CanvasChange,
        graph: &gpui_kit::Entity<GraphData>,
        cx: &mut gpui_kit::App,
    ) -> ProjectionOutcome {
        self.counters.projection_run();
        let mut rebuilt = 0usize;
        let mut touched = HashSet::new();
        for id in change
            .added()
            .iter()
            .chain(change.changed().iter())
            .chain(change.removed().iter())
        {
            touched.insert(id.clone());
        }
        let mut removed = false;
        for id in change.removed() {
            removed |= self.nodes.remove(id).is_some();
            self.references.incoming.remove(id);
            self.references.outgoing.remove(id);
            self.references.neighbors.remove(id);
        }
        let mut geometry_changed = removed || change.edges_changed();
        let mut next_order = Vec::with_capacity(doc.nodes().len());
        for node in doc.nodes() {
            let id = node.id().clone();
            next_order.push(id.clone());
            if !touched.contains(&id) {
                continue;
            }
            let previous = self.nodes.get(&id);
            let view = view_model(node, self.measured.get(&id).copied());
            let graph_node = graph_node(node, self.measured.get(&id).copied());
            if previous.is_none_or(|previous| previous.graph != graph_node) {
                geometry_changed = true;
            }
            if previous.is_none_or(|previous| !Arc::ptr_eq(&previous.node, node)) {
                rebuilt += 1;
                self.counters.node_view_model_rebuilt();
            }
            self.nodes.insert(
                id.clone(),
                CachedNode {
                    node: Arc::clone(node),
                    view,
                    graph: graph_node,
                },
            );
        }
        self.order = next_order;
        self.edges = doc.edges().len();
        if change.edges_changed() {
            self.references = ReferenceIndex::rebuild(doc);
            self.edge_fingerprint = fingerprint(doc);
            self.counters.reference_index_rebuilt();
        }
        if geometry_changed {
            self.replace_graph(doc, graph, cx);
        }
        ProjectionOutcome {
            graph_replaced: geometry_changed,
            rebuilt_nodes: rebuilt,
            reference_index_rebuilt: change.edges_changed(),
        }
    }

    pub fn apply_run_states(&mut self, updates: &[(NodeId, NodeRunState)]) -> bool {
        let mut changed = false;
        for (id, state) in updates {
            if let Some(node) = self.nodes.get_mut(id) {
                node.view.run_state = Some(state.clone());
                changed = true;
            }
        }
        changed
    }

    pub fn apply_node_measured(&mut self, node: &NodeId, size: Size) {
        self.measured.insert(node.clone(), size);
        if let Some(cached) = self.nodes.get_mut(node) {
            cached.graph.size = Some(size);
        }
    }

    pub fn view_model(&self, node: &NodeId) -> Option<&NodeViewModel> {
        self.nodes.get(node).map(|cached| &cached.view)
    }

    pub fn references(&self) -> &ReferenceIndex {
        &self.references
    }

    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    pub fn edge_count(&self) -> usize {
        self.edges
    }

    pub fn ordered_ids(&self) -> &[NodeId] {
        &self.order
    }

    pub fn detail_level(zoom: f32) -> DetailLevel {
        if zoom >= 0.5 {
            DetailLevel::Full
        } else {
            DetailLevel::Simplified
        }
    }

    pub fn zoom_tier(zoom: f32) -> ZoomTier {
        if zoom >= 0.5 {
            ZoomTier::Full
        } else if zoom >= 0.25 {
            ZoomTier::SimplifiedCard
        } else {
            ZoomTier::ColorBlock
        }
    }

    fn replace_graph(
        &self,
        doc: &CanvasDocument,
        graph: &gpui_kit::Entity<GraphData>,
        cx: &mut gpui_kit::App,
    ) {
        let nodes = self
            .order
            .iter()
            .filter_map(|id| self.nodes.get(id))
            .map(|cached| cached.graph.clone())
            .collect::<Vec<_>>();
        let edges = doc
            .edges()
            .iter()
            .enumerate()
            .map(|(index, edge)| {
                let mut graph_edge = GraphEdge::default();
                graph_edge.id = node_graph::EdgeId::new(
                    edge.id()
                        .map(app::EdgeId::as_str)
                        .map(str::to_owned)
                        .unwrap_or_else(|| format!("edge-{index}")),
                );
                graph_edge.from = edge_ref(edge.source(), "output");
                graph_edge.to = edge_ref(edge.target(), "input");
                graph_edge.style = EdgeStyle::Bezier;
                graph_edge
            })
            .collect::<Vec<_>>();
        graph.update(cx, |data, _| data.replace(nodes, edges));
        self.counters.graph_data_replaced();
    }
}

fn view_model(node: &Node, _size: Option<Size>) -> NodeViewModel {
    let data = node.data();
    let node_type = node.node_type().unwrap_or("text").to_owned();
    let title = data
        .and_then(|data| data.get("label"))
        .and_then(serde_json::Value::as_str)
        .or_else(|| {
            node.fields()
                .get("label")
                .and_then(serde_json::Value::as_str)
        })
        .unwrap_or(&node_type)
        .to_owned();
    let summary = data
        .and_then(|data| {
            data.get("textSnapshot")
                .or_else(|| data.get("text"))
                .or_else(|| data.get("prompt"))
                .or_else(|| data.get("summary"))
        })
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    let summary = summary.chars().take(200).collect::<String>();
    let has_image = data
        .and_then(|data| data.get("outputs"))
        .and_then(|outputs| outputs.get("image"))
        .is_some();
    let image_key = data
        .and_then(|data| data.get("outputs"))
        .and_then(|outputs| outputs.get("image"))
        .and_then(|output| output.get("value"))
        .and_then(|value| value.get("url"))
        .and_then(serde_json::Value::as_str)
        .map(SharedString::from);
    NodeViewModel {
        id: node.id().clone(),
        node_type: SharedString::from(node_type),
        title: SharedString::from(title),
        summary: SharedString::from(summary),
        detail_meta: None,
        run_state: None,
        quote_label: None,
        has_image,
        image_key,
    }
}

fn graph_node(node: &Node, measured: Option<Size>) -> GraphNode {
    let position = node
        .position()
        .map(|position| Point::new(position.x() as f32, position.y() as f32))
        .unwrap_or_default();
    let size = measured;
    let mut graph = GraphNode::default();
    graph.id = node_graph::NodeId::new(node.id().as_str());
    graph.position = position;
    graph.size = size;
    graph.layer = node
        .fields()
        .get("zIndex")
        .and_then(serde_json::Value::as_i64)
        .and_then(|value| i32::try_from(value).ok())
        .unwrap_or(0);
    let mut input = GraphPort::default();
    input.id = PortId::new("input");
    input.side = PortSide::Left;
    input.direction = PortDirection::Input;
    input.offset = 0.5;
    let mut output = GraphPort::default();
    output.id = PortId::new("output");
    output.side = PortSide::Right;
    output.direction = PortDirection::Output;
    output.offset = 0.5;
    graph.ports = vec![input, output];
    graph.resizable = node.node_type() != Some("canvasGroup");
    graph.draggable = true;
    graph
}

pub fn edge_ref(node: &NodeId, port: &str) -> PortRef {
    let mut reference = PortRef::default();
    reference.node = node_graph::NodeId::new(node.as_str());
    reference.port = PortId::new(port);
    reference
}

pub fn edge_style() -> EdgeStyle {
    EdgeStyle::Bezier
}
