use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::sync::LazyLock;

use app::{CanvasChange, CanvasDocument, EdgeId, Node, NodeId, NodeRunState, WorkspacePath};
use gpui_kit::SharedString;
use node_graph::{
    DetailLevel, EdgeStyle, GraphData, GraphEdge, GraphNode, GraphPort, Point, PortDirection,
    PortId, PortRef, PortSide, Size,
};
use theme::Category;

use crate::canvas::nodes::{NodeKind, classify_node, typed_port_category};
use crate::design::media::frame::{MediaItem, MediaSource, MediaState};
use crate::design::media::generation::GenerationStatus;
use crate::design::status::StatusTone;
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
pub struct NodeMedia {
    pub item: MediaItem,
    pub aspect: Option<f32>,
    pub has_result: bool,
    pub outer_width: Option<f32>,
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
    pub category: Category,
    pub status: StatusTone,
    pub generation: Option<GenerationStatus>,
    pub media: Option<NodeMedia>,
    pub revision: u64,
    pub running: bool,
    pub deletable: bool,
    pub title_is_default: bool,
}

pub fn status_tone(state: Option<&NodeRunState>) -> StatusTone {
    match state {
        Some(NodeRunState::Running { .. }) => StatusTone::Running,
        Some(NodeRunState::Succeeded) => StatusTone::Success,
        Some(NodeRunState::Failed(_)) => StatusTone::Danger,
        Some(NodeRunState::Blocked) | Some(NodeRunState::ResultUnknown { .. }) => {
            StatusTone::Warning
        }
        Some(NodeRunState::Waiting)
        | Some(NodeRunState::Cancelled)
        | Some(NodeRunState::Skipped)
        | Some(_)
        | None => StatusTone::Neutral,
    }
}

pub fn generation_status(
    state: Option<&NodeRunState>,
    has_result: bool,
) -> Option<GenerationStatus> {
    match state {
        Some(NodeRunState::Waiting) => Some(GenerationStatus::Queued),
        Some(NodeRunState::Running { .. }) => Some(GenerationStatus::Running),
        Some(NodeRunState::Succeeded) => Some(GenerationStatus::Succeeded),
        Some(NodeRunState::Failed(_)) => Some(GenerationStatus::Failed),
        Some(NodeRunState::ResultUnknown { .. }) => Some(GenerationStatus::ResultUnknown),
        Some(NodeRunState::Cancelled) => Some(GenerationStatus::Cancelled),
        Some(NodeRunState::Blocked) | Some(NodeRunState::Skipped) | Some(_) => None,
        None if has_result => Some(GenerationStatus::Succeeded),
        None => None,
    }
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
        index.fingerprint = fingerprint(doc);
        index
    }

    pub fn related_edges<'a>(&'a self, node: &NodeId) -> impl Iterator<Item = &'a EdgeId> {
        self.incoming
            .get(node)
            .into_iter()
            .flatten()
            .chain(self.outgoing.get(node).into_iter().flatten())
    }

    pub fn related_running_edges<'a>(
        &'a self,
        running: &'a HashSet<NodeId>,
    ) -> impl Iterator<Item = &'a EdgeId> {
        self.incoming
            .iter()
            .filter(|(node, _)| running.contains(node))
            .flat_map(|(_, edges)| edges)
            .chain(
                self.outgoing
                    .iter()
                    .filter(|(node, _)| running.contains(node))
                    .flat_map(|(_, edges)| edges),
            )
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

#[derive(Default)]
pub struct RunEdgeStarts {
    seeded: bool,
    starts: HashMap<EdgeId, std::time::Instant>,
}

impl RunEdgeStarts {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn seed(
        &mut self,
        running: HashSet<NodeId>,
        references: &ReferenceIndex,
        now: std::time::Instant,
        expired_after: std::time::Duration,
    ) {
        self.starts.clear();
        let expired = now.checked_sub(expired_after).unwrap_or(now);
        for edge in references.related_running_edges(&running) {
            self.starts.insert(edge.clone(), expired);
        }
        self.seeded = true;
    }

    pub fn update(
        &mut self,
        running: HashSet<NodeId>,
        references: &ReferenceIndex,
        now: std::time::Instant,
    ) -> bool {
        let active: HashSet<EdgeId> = references
            .related_running_edges(&running)
            .cloned()
            .collect();
        let seeded = std::mem::replace(&mut self.seeded, true);
        let mut changed = false;
        self.starts.retain(|edge, _| {
            let keep = active.contains(edge);
            changed |= !keep;
            keep
        });
        if seeded {
            for edge in &active {
                if !self.starts.contains_key(edge) {
                    self.starts.insert(edge.clone(), now);
                    changed = true;
                }
            }
        }
        changed
    }

    pub fn running(&self) -> Arc<HashSet<node_graph::EdgeId>> {
        Arc::new(
            self.starts
                .keys()
                .map(|edge| node_graph::EdgeId::new(edge.as_str()))
                .collect(),
        )
    }

    pub fn starts(&self) -> Arc<HashMap<node_graph::EdgeId, std::time::Instant>> {
        Arc::new(
            self.starts
                .iter()
                .map(|(edge, start)| (node_graph::EdgeId::new(edge.as_str()), *start))
                .collect(),
        )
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
    revision: u64,
}

impl CanvasProjection {
    pub fn new(counters: Arc<WorkloadCounters>, node_padding: f32) -> Self {
        Self::with_port_inset(counters, node_padding + PORT_ROW_INSET)
    }

    pub fn with_port_inset(counters: Arc<WorkloadCounters>, port_inset: f32) -> Self {
        Self {
            counters,
            port_inset,
            nodes: HashMap::new(),
            order: Vec::new(),
            references: ReferenceIndex::default(),
            measured: HashMap::new(),
            edges: 0,
            edge_fingerprint: 0,
            revision: 0,
        }
    }

    fn next_revision(&mut self) -> u64 {
        self.revision = self.revision.wrapping_add(1).max(1);
        self.revision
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
            let revision = self.next_revision();
            let mut view = view_model(node, revision);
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
            let has_result = view.media.as_ref().is_some_and(|media| media.has_result);
            view.status = status_tone(view.run_state.as_ref());
            view.generation = generation_status(view.run_state.as_ref(), has_result);
            view.running = view
                .run_state
                .as_ref()
                .is_some_and(|state| matches!(state, NodeRunState::Running { .. }));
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
            let measured = self.measured.get(id).copied();
            let graph_node = graph_node(node, measured, self.port_inset);
            let (previous_run_state, geometry_moved) = {
                let previous = self.nodes.get(id);
                if previous.is_some_and(|previous| previous.node.fields() == node.fields()) {
                    continue;
                }
                (
                    previous.map(|previous| previous.view.run_state.clone()),
                    previous.is_none_or(|previous| previous.graph != graph_node),
                )
            };
            if geometry_moved {
                geometry_changed = true;
            }
            rebuilt += 1;
            self.counters.node_view_model_rebuilt();
            let revision = self.next_revision();
            let mut view = view_model(node, revision);
            if let Some(run_state) = previous_run_state {
                view.run_state = run_state;
                view.generation = generation_status(
                    view.run_state.as_ref(),
                    view.media.as_ref().is_some_and(|media| media.has_result),
                );
                view.status = status_tone(view.run_state.as_ref());
                view.running = view
                    .run_state
                    .as_ref()
                    .is_some_and(|state| matches!(state, NodeRunState::Running { .. }));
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
                let has_result = node
                    .view
                    .media
                    .as_ref()
                    .is_some_and(|media| media.has_result);
                node.view.status = status_tone(node.view.run_state.as_ref());
                node.view.generation = generation_status(Some(state), has_result);
                node.view.running = matches!(state, NodeRunState::Running { .. });
                changed = true;
            }
        }
        changed
    }

    pub fn running_nodes(&self) -> HashSet<NodeId> {
        self.nodes
            .iter()
            .filter(|(_, cached)| cached.view.running)
            .map(|(id, _)| id.clone())
            .collect()
    }

    pub fn category(&self, node: &NodeId) -> Option<Category> {
        self.nodes.get(node).map(|cached| cached.view.category)
    }

    pub fn media(&self, node: &NodeId) -> Option<&NodeMedia> {
        self.nodes
            .get(node)
            .and_then(|cached| cached.view.media.as_ref())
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
        if cached.graph.fixed_size() {
            return false;
        }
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

fn view_model(node: &Node, revision: u64) -> NodeViewModel {
    let data = node.data();
    let node_type = node.node_type().unwrap_or("text").to_owned();
    let kind = classify_node(&node_type);
    let label = data
        .and_then(|data| data.get("label"))
        .and_then(serde_json::Value::as_str)
        .or_else(|| {
            node.fields()
                .get("label")
                .and_then(serde_json::Value::as_str)
        });
    let title_is_default = label.is_none();
    let title = label.unwrap_or(&node_type).to_owned();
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
    let explicit = explicit_size(node);
    let media = if matches!(kind, NodeKind::Image | NodeKind::Video | NodeKind::Audio) {
        node_media(node, &node_type, kind, revision).map(|mut media| {
            media.outer_width = explicit.map(|size| size.width);
            media
        })
    } else {
        None
    };
    let run_state: Option<NodeRunState> = None;
    let has_result = media.as_ref().is_some_and(|media| media.has_result);
    NodeViewModel {
        id: node.id().clone(),
        node_type: SharedString::from(node_type),
        title: SharedString::from(title),
        summary: SharedString::from(summary),
        detail_meta: None,
        run_state: run_state.clone(),
        quote_label: None,
        category: crate::design::icons::node_kind(kind).1,
        status: status_tone(run_state.as_ref()),
        generation: generation_status(run_state.as_ref(), has_result),
        media,
        revision,
        running: false,
        deletable: !forbidden(node, "deletable"),
        title_is_default,
    }
}

fn forbidden(node: &Node, key: &str) -> bool {
    node.fields().get(key).and_then(serde_json::Value::as_bool) == Some(false)
}

fn output_url(data: Option<&serde_json::Value>, output: &str) -> Option<String> {
    data.and_then(|data| data.get("outputs"))
        .and_then(|outputs| outputs.get(output))
        .and_then(|output| output.get("value"))
        .and_then(|value| value.get("url"))
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned)
}

pub fn node_media(
    node: &Node,
    node_type: &str,
    kind: NodeKind,
    revision: u64,
) -> Option<NodeMedia> {
    if !matches!(kind, NodeKind::Image | NodeKind::Video | NodeKind::Audio) {
        return None;
    }
    let data = node.data();
    let output = match kind {
        NodeKind::Image => "image",
        NodeKind::Video => "video",
        NodeKind::Audio => "audio",
        NodeKind::Text | NodeKind::Llm | NodeKind::Scene | NodeKind::Group | NodeKind::Other => {
            return None;
        }
    };
    let raw = output_url(data, output).or_else(|| {
        data.and_then(|data| data.get("mediaSource"))
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned)
    });
    let asset_type = match kind {
        NodeKind::Image => app::AssetType::Image,
        NodeKind::Video => app::AssetType::Video,
        NodeKind::Audio => app::AssetType::Audio,
        NodeKind::Text | NodeKind::Llm | NodeKind::Scene | NodeKind::Group | NodeKind::Other => {
            app::AssetType::Other
        }
    };
    let item = MediaItem::new(
        node.id().as_str().to_owned(),
        SharedString::from(node_type.to_owned()),
        asset_type,
        media_source(raw.as_deref()),
    )
    .revision(revision);
    let has_result = raw.is_some();
    let aspect = data
        .and_then(|data| data.get("width").and_then(serde_json::Value::as_f64))
        .zip(data.and_then(|data| data.get("height").and_then(serde_json::Value::as_f64)))
        .and_then(|(width, height)| {
            (width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0)
                .then(|| (width / height) as f32)
        });
    Some(NodeMedia {
        item,
        aspect,
        has_result,
        outer_width: None,
    })
}

pub fn media_source(raw: Option<&str>) -> MediaSource {
    let Some(raw) = raw.map(str::trim).filter(|raw| !raw.is_empty()) else {
        return MediaSource::Placeholder(MediaState::Missing);
    };
    if raw.starts_with("http://") || raw.starts_with("https://") {
        return MediaSource::Placeholder(MediaState::RemoteBlocked);
    }
    if raw.starts_with("file://") || raw.starts_with('/') || raw.contains("://") {
        return MediaSource::Placeholder(MediaState::NoPermission);
    }
    if raw
        .split('/')
        .any(|segment| segment == ".." || segment == ".")
    {
        return MediaSource::Placeholder(MediaState::Broken);
    }
    match WorkspacePath::parse(raw) {
        Ok(path) if !path.as_str().is_empty() => MediaSource::ProjectFile(path),
        Ok(_) => MediaSource::Placeholder(MediaState::Missing),
        Err(_) => MediaSource::Placeholder(MediaState::Broken),
    }
}

fn graph_node(node: &Node, measured: Option<Size>, port_inset: f32) -> GraphNode {
    let position = node
        .position()
        .map(|position| Point::new(position.x() as f32, position.y() as f32))
        .unwrap_or_default();
    let kind = classify_node(node.node_type().unwrap_or_default());
    let explicit = explicit_size(node);
    let mut graph = GraphNode::default();
    graph.id = node_graph::NodeId::new(node.id().as_str());
    graph.position = position;
    graph.size = Some(explicit.or(measured).unwrap_or(COLOR_BLOCK_SIZE));
    graph.size_is_provisional = measured.is_none() && explicit.is_none();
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
    if let Some(category) = typed_port_category(kind) {
        output = output.with_category(category);
    }
    graph.ports = vec![input, output];
    graph.resizable = node.node_type() != Some("canvasGroup");
    graph.draggable = true;
    graph = graph.with_fixed_size(explicit_size(node).is_some());
    graph
}

pub fn explicit_size(node: &Node) -> Option<Size> {
    let width = node
        .fields()
        .get("style")
        .and_then(|style| style.get("width"))
        .and_then(serde_json::Value::as_str)
        .and_then(px_value);
    let height = node
        .fields()
        .get("style")
        .and_then(|style| style.get("height"))
        .and_then(serde_json::Value::as_str)
        .and_then(px_value);
    width
        .zip(height)
        .map(|(width, height)| Size::new(width, height))
}

fn px_value(text: &str) -> Option<f32> {
    let value = text.trim().strip_suffix("px")?;
    let value = value.parse::<f32>().ok()?;
    (value.is_finite() && value > 0.0).then_some(value)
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
        COLOR_BLOCK_SIZE, CachedNode, CanvasProjection, PORT_ROW_INSET, ReferenceIndex,
        RunEdgeStarts, Size, generation_status, graph_node, media_source, node_media, view_model,
    };
    use crate::canvas::nodes::NodeKind;
    use crate::design::media::frame::{MediaSource, MediaState};
    use crate::design::media::generation::GenerationStatus;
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
                    view: view_model(node, 1),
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
    fn node_media_source_is_project_gated() {
        assert!(matches!(
            media_source(Some("assets/node/image.png")),
            MediaSource::ProjectFile(_)
        ));
        assert_eq!(
            media_source(None),
            MediaSource::Placeholder(MediaState::Missing)
        );
        assert_eq!(
            media_source(Some("   ")),
            MediaSource::Placeholder(MediaState::Missing)
        );
        assert_eq!(
            media_source(Some("https://example.com/image.png")),
            MediaSource::Placeholder(MediaState::RemoteBlocked)
        );
        assert_eq!(
            media_source(Some("/tmp/image.png")),
            MediaSource::Placeholder(MediaState::NoPermission)
        );
        assert_eq!(
            media_source(Some("file://localhost/tmp/image.png")),
            MediaSource::Placeholder(MediaState::NoPermission)
        );
        assert_eq!(
            media_source(Some("../secret.png")),
            MediaSource::Placeholder(MediaState::Broken)
        );
        assert_eq!(
            media_source(Some("./assets/image.png")),
            MediaSource::Placeholder(MediaState::Broken)
        );
    }

    #[test]
    fn generation_status_prefers_live_state_and_falls_back_to_result() {
        assert_eq!(generation_status(None, false), None);
        assert_eq!(
            generation_status(None, true),
            Some(GenerationStatus::Succeeded)
        );
        assert_eq!(
            generation_status(
                Some(&app::NodeRunState::Running {
                    task: None,
                    progress: None
                }),
                true
            ),
            Some(GenerationStatus::Running)
        );
        assert_eq!(
            generation_status(Some(&app::NodeRunState::Waiting), true),
            Some(GenerationStatus::Queued)
        );
        assert_eq!(
            generation_status(Some(&app::NodeRunState::Blocked), true),
            None
        );
        assert_eq!(
            generation_status(Some(&app::NodeRunState::Skipped), true),
            None
        );
    }

    #[test]
    fn node_media_keeps_node_identity_and_advances_the_revision() {
        let document = CanvasDocument::parse(
            br#"{"openflowCanvas":true,"nodes":[{"id":"a","type":"remote-imageNode","position":{"x":0,"y":0},"data":{"outputs":{"image":{"value":{"url":"assets/a.png"}}}}},{"id":"b","type":"remote-imageNode","position":{"x":0,"y":0},"data":{"outputs":{"image":{"value":{"url":"assets/b.png"}}}}}],"edges":[],"viewport":{"x":0,"y":0,"zoom":1}}"#,
        )
        .expect("canvas document");
        let first = document.nodes().first().expect("first node");
        let second = document.nodes().get(1).expect("second node");
        let first_media =
            node_media(first, "remote-imageNode", NodeKind::Image, 1).expect("first media");
        let same = node_media(first, "remote-imageNode", NodeKind::Image, 2).expect("revision");
        let other =
            node_media(second, "remote-imageNode", NodeKind::Image, 1).expect("second media");
        assert_eq!(first_media.item.id(), same.item.id());
        assert_ne!(first_media.item.revision_tag(), same.item.revision_tag());
        assert_ne!(first_media.item.id(), other.item.id());
    }

    #[test]
    fn edge_starts_follow_new_run_edges_without_progress_replay() {
        let document = CanvasDocument::parse(
            br#"{"openflowCanvas":true,"nodes":[{"id":"a","type":"testNode","position":{"x":0,"y":0},"data":{"label":"a"}},{"id":"b","type":"testNode","position":{"x":100,"y":0},"data":{"label":"b"}}],"edges":[{"id":"e","source":"a","target":"b"}],"viewport":{"x":0,"y":0,"zoom":1}}"#,
        )
        .expect("canvas document");
        let references = ReferenceIndex::rebuild(&document);
        let mut starts = RunEdgeStarts::new();
        let start = std::time::Instant::now();
        let a = app::NodeId::parse("a").expect("a");
        let b = app::NodeId::parse("b").expect("b");
        let mut running = std::collections::HashSet::new();
        running.insert(a.clone());
        let seeded = starts.update(running.clone(), &references, start);
        assert!(!seeded);
        assert!(
            starts.starts().is_empty(),
            "the initial seed paints no dots"
        );

        let edge = references.related_edges(&a).next().cloned().expect("edge");
        let edge_key = node_graph::EdgeId::new(edge.as_str());
        running.insert(b.clone());
        assert!(starts.update(running.clone(), &references, start));
        let first_start = starts.starts().get(&edge_key).copied().expect("started");
        assert_eq!(first_start, start);

        let later = start + std::time::Duration::from_millis(120);
        assert!(!starts.update(running.clone(), &references, later));
        assert_eq!(
            starts.starts().get(&edge_key).copied(),
            Some(start),
            "progress on an already-active edge does not restart it"
        );

        running.clear();
        assert!(starts.update(running.clone(), &references, later));
        assert!(starts.starts().is_empty());

        running.insert(b.clone());
        assert!(starts.update(running, &references, later));
        assert_eq!(starts.starts().get(&edge_key).copied(), Some(later));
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
