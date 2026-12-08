use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::sync::LazyLock;

use app::{CanvasChange, CanvasDocument, EdgeId, Node, NodeId, NodeRunState};
use gpui_kit::SharedString;
use node_graph::{
    DetailLevel, EdgeStyle, GraphData, GraphEdge, GraphNode, GraphPort, Point, PortDirection,
    PortId, PortRef, PortSide, Size,
};

use crate::perf::WorkloadCounters;

pub(crate) const COLOR_BLOCK_MAX_ZOOM: f32 = 0.25;
pub(crate) const COLOR_BLOCK_SIZE: Size = Size::new(120.0, 60.0);
const PORT_ROW_INSET: f32 = 18.0;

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
    neighbors: HashMap<NodeId, HashSet<NodeId>>,
    ordered_refs: HashMap<NodeId, Vec<NodeId>>,
    fingerprint: u64,
}

static EMPTY_NEIGHBORS: LazyLock<HashSet<NodeId>> = LazyLock::new(HashSet::new);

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
            index
                .neighbors
                .entry(target.clone())
                .or_default()
                .insert(source.clone());
            index
                .neighbors
                .entry(source.clone())
                .or_default()
                .insert(target);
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

    pub fn related_nodes(&self, node: &NodeId) -> &HashSet<NodeId> {
        self.neighbors.get(node).unwrap_or(&EMPTY_NEIGHBORS)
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
    port_inset: f32,
}

impl CanvasProjection {
    pub fn new(counters: Arc<WorkloadCounters>, node_padding: f32) -> Self {
        Self {
            counters,
            port_inset: node_padding + PORT_ROW_INSET,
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
        let previous_len = self.nodes.len();
        let mut previous = std::mem::take(&mut self.nodes);
        let mut order = std::mem::take(&mut self.order);
        order.clear();
        let mut next = HashMap::with_capacity(doc.nodes().len());
        let mut rebuilt = 0usize;
        let mut geometry_changed = false;
        for node in doc.nodes() {
            let id = node.id().clone();
            order.push(id.clone());
            let measured = self.measured.get(&id).copied();
            let existing = previous.remove(&id);
            if existing
                .as_ref()
                .is_some_and(|existing| Arc::ptr_eq(&existing.node, node))
            {
                if let Some(existing) = existing {
                    next.insert(id, existing);
                }
                continue;
            }
            let mut view = view_model(node, measured);
            let graph_node = graph_node(node, measured, self.port_inset);
            if existing
                .as_ref()
                .is_none_or(|existing| existing.graph != graph_node)
            {
                geometry_changed = true;
            }
            rebuilt += 1;
            self.counters.node_view_model_rebuilt();
            if let Some(existing) = &existing {
                view.run_state = existing.view.run_state.clone();
            }
            next.insert(
                id,
                CachedNode {
                    node: Arc::clone(node),
                    view,
                    graph: graph_node,
                },
            );
        }
        geometry_changed |= next.len() != previous_len;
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
        let mut removed_any = false;
        for id in change.removed() {
            removed_any |= self.nodes.remove(id).is_some();
            self.references.incoming.remove(id);
            self.references.outgoing.remove(id);
            self.references.neighbors.remove(id);
        }
        let structural = !change.added().is_empty() || !change.removed().is_empty();
        if structural || self.order.len() != doc.nodes().len() {
            let mut order = std::mem::take(&mut self.order);
            order.clear();
            order.extend(doc.nodes().iter().map(|node| node.id().clone()));
            self.order = order;
        }
        let touched = change
            .added()
            .iter()
            .chain(change.changed().iter())
            .cloned()
            .collect::<HashSet<_>>();
        let (rebuilt, geometry) = self.refresh_nodes(doc.nodes(), &touched);
        let mut geometry_changed = removed_any || change.edges_changed() || geometry;
        self.edges = doc.edges().len();
        if change.edges_changed() {
            self.references = ReferenceIndex::rebuild(doc);
            self.edge_fingerprint = fingerprint(doc);
            self.counters.reference_index_rebuilt();
            geometry_changed = true;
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

    fn refresh_nodes(&mut self, nodes: &[Arc<Node>], touched: &HashSet<NodeId>) -> (usize, bool) {
        let mut rebuilt = 0usize;
        let mut geometry_changed = false;
        for node in nodes {
            let id = node.id();
            if !touched.contains(id) {
                continue;
            }
            let previous = self.nodes.get(id);
            if previous.is_some_and(|previous| previous.node.fields() == node.fields()) {
                continue;
            }
            let measured = self.measured.get(id).copied();
            let graph_node = graph_node(node, measured, self.port_inset);
            if previous.is_none_or(|previous| previous.graph != graph_node) {
                geometry_changed = true;
            }
            rebuilt += 1;
            self.counters.node_view_model_rebuilt();
            let mut view = view_model(node, measured);
            if let Some(previous) = previous {
                view.run_state = previous.view.run_state.clone();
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
        (rebuilt, geometry_changed)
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

    pub fn apply_node_measured(
        &mut self,
        node: &NodeId,
        size: Size,
        graph: &gpui_kit::Entity<GraphData>,
        cx: &mut gpui_kit::App,
    ) -> bool {
        let Some(cached) = self.nodes.get_mut(node) else {
            return false;
        };
        let changed = graph.update(cx, |data, cx| {
            let changed = data.set_node_measured_size(&cached.graph.id, size);
            if changed {
                cx.notify();
            }
            changed
        });
        if changed {
            self.measured.insert(node.clone(), size);
            cached.graph.size = Some(size);
            cached.graph.size_is_provisional = false;
        }
        changed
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
        } else if zoom >= COLOR_BLOCK_MAX_ZOOM {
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

fn graph_node(node: &Node, measured: Option<Size>, port_inset: f32) -> GraphNode {
    let position = node
        .position()
        .map(|position| Point::new(position.x() as f32, position.y() as f32))
        .unwrap_or_default();
    let mut graph = GraphNode::default();
    graph.id = node_graph::NodeId::new(node.id().as_str());
    graph.position = position;
    graph.size = Some(measured.unwrap_or(COLOR_BLOCK_SIZE));
    graph.size_is_provisional = measured.is_none();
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
    input.offset = port_inset;
    input.offset_from_end = true;
    let mut output = GraphPort::default();
    output.id = PortId::new("output");
    output.side = PortSide::Right;
    output.direction = PortDirection::Output;
    output.offset = port_inset;
    output.offset_from_end = true;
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

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use app::CanvasDocument;
    use serde_json::json;

    use super::{
        COLOR_BLOCK_SIZE, CachedNode, CanvasProjection, PORT_ROW_INSET, Size, graph_node,
        view_model,
    };
    use crate::perf::WorkloadCounters;

    fn canvas(labels: &[&str]) -> CanvasDocument {
        let nodes = labels
            .iter()
            .enumerate()
            .map(|(index, label)| {
                json!({
                    "id": format!("node-{index}"),
                    "type": "remote-textNode",
                    "position": { "x": 0.0, "y": 0.0 },
                    "data": { "label": label }
                })
            })
            .collect::<Vec<_>>();
        let document = json!({
            "openflowCanvas": true,
            "nodes": nodes,
            "edges": [],
            "viewport": { "x": 0.0, "y": 0.0, "zoom": 1.0 }
        });
        CanvasDocument::parse(document.to_string().as_bytes()).expect("canvas fixture")
    }

    fn projection_for(document: &CanvasDocument) -> CanvasProjection {
        let mut projection = CanvasProjection::new(Arc::new(WorkloadCounters::new()), 0.0);
        for node in document.nodes() {
            let id = node.id().clone();
            projection.nodes.insert(
                id.clone(),
                CachedNode {
                    node: Arc::clone(node),
                    view: view_model(node, None),
                    graph: graph_node(node, None, PORT_ROW_INSET),
                },
            );
            projection.order.push(id);
        }
        projection
    }

    #[test]
    fn graph_node_has_hit_geometry_before_measurement() -> Result<(), &'static str> {
        let document = canvas(&["a"]);
        let node = document.nodes().first().ok_or("missing fixture node")?;
        let provisional = graph_node(node, None, PORT_ROW_INSET);
        assert_eq!(provisional.size, Some(COLOR_BLOCK_SIZE));
        assert!(provisional.size_is_provisional);
        let measured = Size::new(250.0, 180.0);
        let measured_node = graph_node(node, Some(measured), PORT_ROW_INSET);
        assert_eq!(measured_node.size, Some(measured));
        assert!(!measured_node.size_is_provisional);
        Ok(())
    }

    #[test]
    fn refresh_rebuilds_only_changed_nodes() {
        let before = canvas(&["a", "b", "c"]);
        let after = canvas(&["a", "changed", "c"]);
        let mut projection = projection_for(&before);
        let untouched = after.nodes()[0].id().clone();
        let changed = after.nodes()[1].id().clone();
        let touched = [changed.clone(), untouched.clone()]
            .into_iter()
            .collect::<std::collections::HashSet<_>>();
        let base = projection.counters().snapshot();
        let (rebuilt, geometry_changed) = projection.refresh_nodes(after.nodes(), &touched);
        assert_eq!(rebuilt, 1);
        assert!(!geometry_changed);
        assert_eq!(projection.counters().diff(base).node_view_models_rebuilt, 1);
        assert_eq!(
            projection
                .view_model(&changed)
                .expect("changed view")
                .title
                .as_ref(),
            "changed"
        );
        assert_eq!(
            projection
                .view_model(&untouched)
                .expect("untouched view")
                .title
                .as_ref(),
            "a"
        );
        assert_eq!(projection.node_count(), 3);
    }
}
