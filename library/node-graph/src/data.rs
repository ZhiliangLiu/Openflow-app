use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use tracing::debug;
use tracing::trace;
use tracing::warn;

use crate::contracts::{
    EdgeId, EdgeStyle, GraphEdge, GraphNode, GraphPort, NodeId, Point, PortId, PortRef, PortSide,
    Rect, Selection, Size,
};
use crate::edge_path::EdgeEnds;
use crate::edge_path::EdgeGeometry;
use crate::edge_path::EdgeHitDetail;
use crate::edge_path::ROUTE_REACH;
use crate::edge_path::backward_shift;
use crate::edge_path::departure_slope;
use crate::edge_path::endpoint_offset;
use crate::edge_path::port_anchor;
use crate::edge_path::position_on_side;
use crate::edge_path::runs_backward;
use crate::spatial::MarqueeRule;
use crate::spatial::PortGrid;
use crate::spatial::PortHit;
use crate::spatial::SpatialIndex;
use crate::spatial::marquee_selects;

const REPLACE_BUDGET: Duration = Duration::from_millis(16);
const LAYERED_CONTENT_FALLBACK_HEIGHT: f32 = 32.0;
const MAX_SEPARATE_CARD_QUERIES: usize = 16;
const MAX_ROUTE_WORKERS: usize = 8;
const MIN_EDGES_PER_ROUTE_WORKER: usize = 128;

#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct NodePatch {
    pub id: NodeId,
    pub position: Option<Point>,
    pub size: Option<Option<Size>>,
    pub size_is_provisional: Option<bool>,
    pub content_size: Option<Option<Size>>,
    pub layer: Option<i32>,
    pub ports: Option<Vec<GraphPort>>,
    pub resizable: Option<bool>,
    pub draggable: Option<bool>,
    pub fixed_size: Option<bool>,
    pub appearance_dirty: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct EdgePatch {
    pub id: EdgeId,
    pub from: Option<PortRef>,
    pub to: Option<PortRef>,
    pub style: Option<EdgeStyle>,
    pub label: Option<Option<String>>,
    pub quiet: Option<bool>,
    pub dimming: Option<f32>,
    pub appearance_dirty: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct GraphDelta {
    pub expected_version: Option<u64>,
    pub upsert_nodes: Vec<GraphNode>,
    pub update_nodes: Vec<NodePatch>,
    pub remove_nodes: Vec<NodeId>,
    pub upsert_edges: Vec<GraphEdge>,
    pub update_edges: Vec<EdgePatch>,
    pub remove_edges: Vec<EdgeId>,
    pub appearance_dirty: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct GraphDeltaResult {
    pub geometry_changed: bool,
    pub appearance_changed: bool,
    pub version: u64,
    pub geometry_version: u64,
    pub appearance_version: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum GraphDeltaError {
    VersionMismatch { expected: u64, actual: u64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum InvalidReason {
    DuplicateNode,
    DuplicatePort,
    InvalidGeometry,
    DuplicateEdge,
    MissingNode,
    MissingPort,
}

impl InvalidReason {
    fn as_str(self) -> &'static str {
        match self {
            InvalidReason::DuplicateNode => "duplicate_node",
            InvalidReason::DuplicatePort => "duplicate_port",
            InvalidReason::InvalidGeometry => "invalid_geometry",
            InvalidReason::DuplicateEdge => "duplicate_edge",
            InvalidReason::MissingNode => "missing_node",
            InvalidReason::MissingPort => "missing_port",
        }
    }
}

struct NodeRecord {
    node: GraphNode,
    sequence: u32,
    rect: Rect,
    raise: u64,
    slot_generation: u64,
}

struct EdgeRecord {
    edge: GraphEdge,
    sequence: u32,
    geometry: Option<Arc<EdgeGeometry>>,
    from_offset: f32,
    to_offset: f32,
}

impl EdgeRecord {
    fn new(edge: GraphEdge, sequence: u32) -> Self {
        Self {
            edge,
            sequence,
            geometry: None,
            from_offset: 0.0,
            to_offset: 0.0,
        }
    }
}

struct SideEnd<'a> {
    anchor: Point,
    side: PortSide,
    slope: f32,
    edge: &'a EdgeId,
    slot: usize,
    outgoing: bool,
}

impl SideEnd<'_> {
    fn backward(&self) -> bool {
        runs_backward(self.side, self.outgoing)
    }
}

fn side_offsets(ends: &[SideEnd], rect: Rect) -> Vec<f32> {
    ends.iter()
        .enumerate()
        .map(|(position, end)| endpoint_offset(end.anchor, end.side, rect, position, ends.len()))
        .collect()
}

fn offset_range(offsets: &[f32]) -> Option<(f32, f32)> {
    Some((*offsets.first()?, *offsets.last()?))
}

fn mean_slope(ends: &[SideEnd]) -> f32 {
    ends.iter().map(|end| end.slope).sum::<f32>() / ends.len() as f32
}

#[derive(Default)]
struct StaleGeometry {
    moved_nodes: HashSet<NodeId>,
    spread_nodes: HashSet<NodeId>,
    edges: Vec<EdgeId>,
    card_rects: Vec<Rect>,
}

impl StaleGeometry {
    fn spread_ends_of(&mut self, edge: &GraphEdge) {
        self.spread_nodes.insert(edge.from.node.clone());
        self.spread_nodes.insert(edge.to.node.clone());
    }
}

struct FilteredInput {
    nodes: Vec<GraphNode>,
    edges: Vec<GraphEdge>,
    ignored: Vec<(InvalidReason, usize)>,
}

pub(crate) struct SortedCards {
    rects: Vec<(Rect, usize)>,
    widest: f32,
}

pub struct GraphData {
    cards_by_x: OnceLock<SortedCards>,
    nodes: Vec<Option<NodeRecord>>,
    free_node_slots: Vec<usize>,
    slot_generations: Vec<u64>,
    node_indices: HashMap<NodeId, usize>,
    edges: Vec<Option<EdgeRecord>>,
    free_edge_slots: Vec<usize>,
    edge_indices: HashMap<EdgeId, usize>,
    edges_of_node: HashMap<NodeId, Vec<EdgeId>>,
    node_index: SpatialIndex<NodeId>,
    edge_index: SpatialIndex<EdgeId>,
    port_grid: PortGrid,
    warned_reasons: HashSet<InvalidReason>,
    slow_update_warned: bool,
    version: u64,
    geometry_version: u64,
    appearance_version: u64,
    next_node_sequence: u32,
    next_edge_sequence: u32,
    raise_counter: u64,
    overlapping: HashSet<NodeId>,
}

impl GraphData {
    pub fn new(nodes: Vec<GraphNode>, edges: Vec<GraphEdge>) -> Self {
        let started = Instant::now();
        let filtered = filter_input(nodes, edges);
        let mut data = Self::empty();
        data.report_ignored(&filtered.ignored);
        for (sequence, node) in filtered.nodes.into_iter().enumerate() {
            let sequence = sequence as u32;
            let rect = node_rect(&node);
            let id = node.id.clone();
            data.node_index.insert(id.clone(), rect, sequence);
            Self::set_ports(&mut data.port_grid, &node, sequence);
            let (slot, slot_generation) = data.allocate_node_slot();
            if let Some(target_slot) = data.nodes.get_mut(slot) {
                *target_slot = Some(NodeRecord {
                    node,
                    sequence,
                    rect,
                    raise: 0,
                    slot_generation,
                });
            }
            data.node_indices.insert(id.clone(), slot);
            data.record_inserted_overlaps(&id, rect);
            data.next_node_sequence = data.next_node_sequence.max(sequence.saturating_add(1));
        }
        for (sequence, edge) in filtered.edges.into_iter().enumerate() {
            let sequence = sequence as u32;
            let slot = data.allocate_edge_slot();
            data.edge_indices.insert(edge.id.clone(), slot);
            data.add_edge_adjacency(&edge);
            if let Some(target_slot) = data.edges.get_mut(slot) {
                *target_slot = Some(EdgeRecord::new(edge, sequence));
            }
            data.next_edge_sequence = data.next_edge_sequence.max(sequence.saturating_add(1));
        }
        data.refresh_edge_geometry(StaleGeometry {
            moved_nodes: data.node_indices.keys().cloned().collect(),
            ..StaleGeometry::default()
        });
        trace!(
            nodes = data.node_count(),
            edges = data.edge_count(),
            "graph projection built"
        );
        trace!(
            items = data.node_index.len() + data.edge_index.len(),
            "spatial index rebuilt"
        );
        debug!(
            nodes = data.node_count(),
            edges = data.edge_count(),
            duration_us = started.elapsed().as_micros() as u64,
            "graph data created"
        );
        data
    }

    pub fn replace(&mut self, nodes: Vec<GraphNode>, edges: Vec<GraphEdge>) {
        let started = Instant::now();
        let filtered = filter_input(nodes, edges);
        self.report_ignored(&filtered.ignored);

        let mut old_nodes: HashMap<NodeId, (usize, NodeRecord)> =
            HashMap::with_capacity(self.node_indices.len());
        let old_indices = std::mem::take(&mut self.node_indices);
        for (id, slot) in old_indices {
            if let Some(record) = self.nodes.get_mut(slot).and_then(Option::take) {
                old_nodes.insert(id, (slot, record));
            }
        }

        let mut stale = StaleGeometry::default();
        let mut geometry_changed = false;
        let mut appearance_changed = false;
        let mut changed_nodes = 0usize;
        let mut overlap_changes = Vec::new();
        let mut removed_neighbors = HashSet::new();
        let mut new_node_indices = HashMap::with_capacity(filtered.nodes.len());
        let mut max_node_sequence = 0u32;

        for (sequence, node) in filtered.nodes.into_iter().enumerate() {
            let sequence = sequence as u32;
            max_node_sequence = max_node_sequence.max(sequence.saturating_add(1));
            let rect = node_rect(&node);
            let id = node.id.clone();
            match old_nodes.remove(&id) {
                Some((slot, mut old)) => {
                    if old.node != node || old.sequence != sequence {
                        let node_geometry_changed = old.node.position != node.position
                            || old.node.size != node.size
                            || old.node.ports != node.ports;
                        let layer_changed = old.node.layer != node.layer;
                        let overlap_changed = node_geometry_changed
                            || old.node.content_size != node.content_size
                            || layer_changed;
                        let metadata_changed = old.node.resizable != node.resizable
                            || old.node.draggable != node.draggable
                            || old.node.fixed_size() != node.fixed_size()
                            || old.node.size_is_provisional != node.size_is_provisional;
                        if node_geometry_changed {
                            stale.moved_nodes.insert(id.clone());
                        }
                        if node_geometry_changed || layer_changed {
                            stale.card_rects.push(old.rect);
                            stale.card_rects.push(rect);
                        }
                        if node_geometry_changed || overlap_changed || old.sequence != sequence {
                            geometry_changed = true;
                        }
                        if metadata_changed {
                            appearance_changed = true;
                        }
                        if node_geometry_changed || old.sequence != sequence {
                            self.node_index.update(&id, rect, sequence);
                            Self::set_ports(&mut self.port_grid, &node, sequence);
                        }
                        if overlap_changed {
                            overlap_changes.push((id.clone(), old.rect, rect));
                        }
                        old.node = node;
                        old.sequence = sequence;
                        old.rect = rect;
                        changed_nodes += 1;
                    }
                    if let Some(target_slot) = self.nodes.get_mut(slot) {
                        *target_slot = Some(old);
                    }
                    new_node_indices.insert(id, slot);
                }
                None => {
                    self.node_index.insert(id.clone(), rect, sequence);
                    Self::set_ports(&mut self.port_grid, &node, sequence);
                    overlap_changes.push((id.clone(), rect, rect));
                    stale.moved_nodes.insert(id.clone());
                    stale.card_rects.push(rect);
                    changed_nodes += 1;
                    geometry_changed = true;
                    appearance_changed = true;
                    let (slot, slot_generation) = self.allocate_node_slot();
                    if let Some(target_slot) = self.nodes.get_mut(slot) {
                        *target_slot = Some(NodeRecord {
                            node,
                            sequence,
                            rect,
                            raise: 0,
                            slot_generation,
                        });
                    }
                    new_node_indices.insert(id, slot);
                }
            }
        }
        let removed_nodes = old_nodes.len();
        if removed_nodes > 0 {
            geometry_changed = true;
            appearance_changed = true;
        }
        for (id, (slot, record)) in &old_nodes {
            stale.card_rects.push(record.rect);
            removed_neighbors.extend(self.rect_neighbors(record.rect, id));
            self.node_index.remove(id);
            self.port_grid.remove_node(id);
            self.overlapping.remove(id);
            self.free_node_slot(*slot);
        }
        self.node_indices = new_node_indices;
        self.next_node_sequence = self.next_node_sequence.max(max_node_sequence);
        for neighbor in removed_neighbors {
            if self.node_record(&neighbor).is_some() && !self.node_has_overlap(&neighbor) {
                self.overlapping.remove(&neighbor);
            }
        }
        for (id, previous, current) in overlap_changes {
            self.refresh_changed_overlaps(&id, previous, current);
        }

        let mut old_edges: HashMap<EdgeId, (usize, EdgeRecord)> =
            HashMap::with_capacity(self.edge_indices.len());
        let old_edge_indices = std::mem::take(&mut self.edge_indices);
        for (id, slot) in old_edge_indices {
            if let Some(record) = self.edges.get_mut(slot).and_then(Option::take) {
                old_edges.insert(id, (slot, record));
            }
        }
        self.edges_of_node.clear();
        let mut changed_edges: HashSet<EdgeId> = HashSet::new();
        let mut new_edge_indices = HashMap::with_capacity(filtered.edges.len());
        let mut max_edge_sequence = 0u32;

        for (sequence, edge) in filtered.edges.into_iter().enumerate() {
            let sequence = sequence as u32;
            max_edge_sequence = max_edge_sequence.max(sequence.saturating_add(1));
            let id = edge.id.clone();
            self.add_edge_adjacency(&edge);
            match old_edges.remove(&id) {
                Some((slot, mut old)) => {
                    let path_changed = old.edge.from != edge.from
                        || old.edge.to != edge.to
                        || old.edge.style != edge.style;
                    if path_changed {
                        stale.spread_ends_of(&old.edge);
                        stale.spread_ends_of(&edge);
                        stale.edges.push(id.clone());
                    }
                    if old.sequence != sequence
                        && let Some(geometry) = &old.geometry
                    {
                        self.edge_index.update(&id, geometry.bounds, sequence);
                    }
                    if path_changed || old.sequence != sequence {
                        geometry_changed = true;
                        changed_edges.insert(id.clone());
                    }
                    if old.edge.label != edge.label
                        || old.edge.emphasis_differs(&edge)
                        || old.edge.style != edge.style
                    {
                        appearance_changed = true;
                        changed_edges.insert(id.clone());
                    }
                    old.edge = edge;
                    old.sequence = sequence;
                    if let Some(target_slot) = self.edges.get_mut(slot) {
                        *target_slot = Some(old);
                    }
                    new_edge_indices.insert(id, slot);
                }
                None => {
                    stale.spread_ends_of(&edge);
                    stale.edges.push(id.clone());
                    let slot = self.allocate_edge_slot();
                    if let Some(target_slot) = self.edges.get_mut(slot) {
                        *target_slot = Some(EdgeRecord::new(edge, sequence));
                    }
                    changed_edges.insert(id.clone());
                    new_edge_indices.insert(id, slot);
                    geometry_changed = true;
                    appearance_changed = true;
                }
            }
        }
        let removed_edges = old_edges.len();
        if removed_edges > 0 {
            geometry_changed = true;
            appearance_changed = true;
        }
        for (id, (slot, record)) in old_edges {
            stale.spread_ends_of(&record.edge);
            self.edge_index.remove(&id);
            self.free_edge_slot(slot);
        }
        self.edge_indices = new_edge_indices;
        self.next_edge_sequence = self.next_edge_sequence.max(max_edge_sequence);
        let rerouted_edges = self.refresh_edge_geometry(stale);
        geometry_changed |= !rerouted_edges.is_empty();
        changed_edges.extend(rerouted_edges);
        let changed_edges = changed_edges.len();

        if geometry_changed {
            self.geometry_version = self.geometry_version.wrapping_add(1);
        }
        if appearance_changed {
            self.appearance_version = self.appearance_version.wrapping_add(1);
        }
        if geometry_changed
            || appearance_changed
            || changed_nodes > 0
            || removed_nodes > 0
            || changed_edges > 0
            || removed_edges > 0
        {
            self.version = self.version.wrapping_add(1);
        }

        let elapsed = started.elapsed();
        if elapsed > REPLACE_BUDGET {
            let duration_ms = elapsed.as_millis() as u64;
            if self.slow_update_warned {
                debug!(
                    duration_ms,
                    nodes = self.node_count(),
                    edges = self.edge_count(),
                    "graph projection update exceeded budget"
                );
            } else {
                self.slow_update_warned = true;
                warn!(
                    duration_ms,
                    nodes = self.node_count(),
                    edges = self.edge_count(),
                    "graph projection update exceeded budget"
                );
            }
        }
        trace!(
            changed_nodes,
            removed_nodes, changed_edges, removed_edges, "graph projection updated"
        );
    }

    pub fn apply_delta(&mut self, delta: GraphDelta) -> Result<GraphDeltaResult, GraphDeltaError> {
        if let Some(expected) = delta.expected_version
            && expected != self.version
        {
            return Err(GraphDeltaError::VersionMismatch {
                expected,
                actual: self.version,
            });
        }

        let mut geometry_changed = false;
        let mut appearance_changed = delta.appearance_dirty;
        let mut stale = StaleGeometry::default();
        let mut overlap_changes: Vec<(NodeId, Rect, Rect)> = Vec::new();
        let mut removed_neighbors: HashSet<NodeId> = HashSet::new();

        for edge_id in delta.remove_edges {
            if let Some(edge) = self.edge(&edge_id) {
                stale.spread_ends_of(edge);
            }
            if self.remove_edge_by_id(&edge_id) {
                geometry_changed = true;
                appearance_changed = true;
            }
        }

        for node_id in delta.remove_nodes {
            for edge_id in self.edges_of_node.get(&node_id).into_iter().flatten() {
                if let Some(edge) = self.edge(edge_id) {
                    stale.spread_ends_of(edge);
                }
            }
            if let Some(previous_rect) = self.remove_node_by_id(&node_id) {
                stale.card_rects.push(previous_rect);
                removed_neighbors.extend(self.rect_neighbors(previous_rect, &node_id));
                geometry_changed = true;
                appearance_changed = true;
            }
        }

        for mut node in delta.upsert_nodes {
            sanitize_node_ports(&mut node);
            if !valid_geometry(&node) {
                continue;
            }
            let rect = node_rect(&node);
            let id = node.id.clone();
            if let Some(&slot) = self.node_indices.get(&id) {
                if let Some(Some(existing)) = self.nodes.get_mut(slot)
                    && existing.node != node
                {
                    let node_geometry_changed = existing.node.position != node.position
                        || existing.node.size != node.size
                        || existing.node.ports != node.ports;
                    let layer_changed = existing.node.layer != node.layer;
                    let overlap_changed = node_geometry_changed
                        || existing.node.content_size != node.content_size
                        || layer_changed;
                    let metadata_changed = existing.node.resizable != node.resizable
                        || existing.node.draggable != node.draggable
                        || existing.node.fixed_size() != node.fixed_size()
                        || existing.node.size_is_provisional != node.size_is_provisional;
                    let previous_rect = existing.rect;
                    let sequence = existing.sequence;
                    existing.node = node;
                    existing.rect = rect;
                    if node_geometry_changed || layer_changed {
                        stale.card_rects.push(previous_rect);
                        stale.card_rects.push(rect);
                    }
                    if node_geometry_changed {
                        self.node_index.update(&id, rect, sequence);
                        if let Some(Some(updated)) = self.nodes.get(slot) {
                            Self::set_ports(&mut self.port_grid, &updated.node, sequence);
                        }
                        stale.moved_nodes.insert(id.clone());
                        geometry_changed = true;
                    }
                    if overlap_changed {
                        overlap_changes.push((id, previous_rect, rect));
                        geometry_changed = true;
                    }
                    if metadata_changed {
                        appearance_changed = true;
                    }
                }
            } else {
                let sequence = self.next_node_sequence;
                self.next_node_sequence = self.next_node_sequence.saturating_add(1);
                let (slot, slot_generation) = self.allocate_node_slot();
                self.node_index.insert(id.clone(), rect, sequence);
                Self::set_ports(&mut self.port_grid, &node, sequence);
                if let Some(target_slot) = self.nodes.get_mut(slot) {
                    *target_slot = Some(NodeRecord {
                        node,
                        sequence,
                        rect,
                        raise: 0,
                        slot_generation,
                    });
                }
                self.node_indices.insert(id.clone(), slot);
                stale.card_rects.push(rect);
                overlap_changes.push((id.clone(), rect, rect));
                stale.moved_nodes.insert(id);
                geometry_changed = true;
                appearance_changed = true;
            }
        }

        for patch in delta.update_nodes {
            let Some(&slot) = self.node_indices.get(&patch.id) else {
                continue;
            };
            let Some(Some(existing)) = self.nodes.get(slot) else {
                continue;
            };
            let mut candidate = existing.node.clone();
            if let Some(position) = patch.position {
                candidate.position = position;
            }
            if let Some(size) = patch.size {
                candidate.size = size;
            }
            if let Some(size_is_provisional) = patch.size_is_provisional {
                candidate.size_is_provisional = size_is_provisional;
            }
            if let Some(content_size) = patch.content_size {
                candidate.content_size = content_size;
            }
            if let Some(layer) = patch.layer {
                candidate.layer = layer;
            }
            if let Some(ports) = patch.ports {
                candidate.ports = ports;
                sanitize_node_ports(&mut candidate);
            }
            if let Some(resizable) = patch.resizable {
                candidate.resizable = resizable;
            }
            if let Some(draggable) = patch.draggable {
                candidate.draggable = draggable;
            }
            if let Some(fixed_size) = patch.fixed_size {
                candidate = candidate.with_fixed_size(fixed_size);
            }
            if !valid_geometry(&candidate) {
                continue;
            }
            if patch.appearance_dirty {
                appearance_changed = true;
            }
            if candidate == existing.node {
                continue;
            }
            let node_geometry_changed = existing.node.position != candidate.position
                || existing.node.size != candidate.size
                || existing.node.ports != candidate.ports;
            let layer_changed = existing.node.layer != candidate.layer;
            let overlap_changed = node_geometry_changed
                || existing.node.content_size != candidate.content_size
                || layer_changed;
            let metadata_changed = existing.node.resizable != candidate.resizable
                || existing.node.draggable != candidate.draggable
                || existing.node.fixed_size() != candidate.fixed_size()
                || existing.node.size_is_provisional != candidate.size_is_provisional;
            let previous_rect = existing.rect;
            let sequence = existing.sequence;
            let current_rect = node_rect(&candidate);
            if let Some(Some(record)) = self.nodes.get_mut(slot) {
                record.node = candidate;
                record.rect = current_rect;
            }
            if node_geometry_changed || layer_changed {
                stale.card_rects.push(previous_rect);
                stale.card_rects.push(current_rect);
            }
            if node_geometry_changed {
                self.node_index.update(&patch.id, current_rect, sequence);
                if let Some(Some(updated)) = self.nodes.get(slot) {
                    Self::set_ports(&mut self.port_grid, &updated.node, sequence);
                }
                stale.moved_nodes.insert(patch.id.clone());
                geometry_changed = true;
            }
            if overlap_changed {
                overlap_changes.push((patch.id.clone(), previous_rect, current_rect));
                geometry_changed = true;
            }
            if metadata_changed {
                appearance_changed = true;
            }
        }

        for neighbor in removed_neighbors {
            if self.node_record(&neighbor).is_some() && !self.node_has_overlap(&neighbor) {
                self.overlapping.remove(&neighbor);
            }
        }
        for (id, previous, current) in overlap_changes {
            if self.node_record(&id).is_some() {
                self.refresh_changed_overlaps(&id, previous, current);
            }
        }

        let mut dangling_edges: HashSet<EdgeId> = HashSet::new();
        for node_id in &stale.moved_nodes {
            for edge_id in self.edges_of_node.get(node_id).into_iter().flatten() {
                if self
                    .edge(edge_id)
                    .is_some_and(|edge| !self.edge_endpoints_valid(edge))
                {
                    dangling_edges.insert(edge_id.clone());
                }
            }
        }
        for edge_id in dangling_edges {
            if let Some(edge) = self.edge(&edge_id) {
                stale.spread_ends_of(edge);
            }
            if self.remove_edge_by_id(&edge_id) {
                geometry_changed = true;
                appearance_changed = true;
            }
        }

        for edge in delta.upsert_edges {
            if !self.edge_endpoints_valid(&edge) {
                continue;
            }
            let id = edge.id.clone();
            if let Some(&slot) = self.edge_indices.get(&id) {
                let Some(Some(existing)) = self.edges.get(slot) else {
                    continue;
                };
                if existing.edge == edge {
                    continue;
                }
                let endpoints_or_style_changed = existing.edge.from != edge.from
                    || existing.edge.to != edge.to
                    || existing.edge.style != edge.style;
                let appearance_diff = existing.edge.label != edge.label
                    || existing.edge.emphasis_differs(&edge);
                let previous_edge = existing.edge.clone();
                if endpoints_or_style_changed {
                    self.remove_edge_adjacency(&previous_edge);
                    self.add_edge_adjacency(&edge);
                    stale.spread_ends_of(&previous_edge);
                    stale.spread_ends_of(&edge);
                    stale.edges.push(id);
                    let style_changed = previous_edge.style != edge.style;
                    if let Some(Some(record)) = self.edges.get_mut(slot) {
                        record.edge = edge;
                    }
                    geometry_changed = true;
                    if appearance_diff || style_changed {
                        appearance_changed = true;
                    }
                } else if appearance_diff {
                    if let Some(Some(record)) = self.edges.get_mut(slot) {
                        record.edge.label = edge.label;
                        record.edge.quiet = edge.quiet;
                        record.edge.dimming = edge.dimming;
                    }
                    appearance_changed = true;
                }
            } else {
                let sequence = self.next_edge_sequence;
                self.next_edge_sequence = self.next_edge_sequence.saturating_add(1);
                stale.spread_ends_of(&edge);
                stale.edges.push(id.clone());
                self.add_edge_adjacency(&edge);
                let slot = self.allocate_edge_slot();
                if let Some(target_slot) = self.edges.get_mut(slot) {
                    *target_slot = Some(EdgeRecord::new(edge, sequence));
                }
                self.edge_indices.insert(id, slot);
                geometry_changed = true;
                appearance_changed = true;
            }
        }

        for patch in delta.update_edges {
            let Some(&slot) = self.edge_indices.get(&patch.id) else {
                continue;
            };
            let Some(Some(existing)) = self.edges.get(slot) else {
                continue;
            };
            let mut candidate = existing.edge.clone();
            if let Some(from) = patch.from {
                candidate.from = from;
            }
            if let Some(to) = patch.to {
                candidate.to = to;
            }
            if let Some(style) = patch.style {
                candidate.style = style;
            }
            if let Some(label) = patch.label {
                candidate.label = label;
            }
            if let Some(quiet) = patch.quiet {
                candidate.quiet = quiet;
            }
            if let Some(dimming) = patch.dimming {
                candidate.dimming = dimming;
            }
            if !self.edge_endpoints_valid(&candidate) {
                continue;
            }
            if patch.appearance_dirty {
                appearance_changed = true;
            }
            if candidate == existing.edge {
                continue;
            }
            let endpoints_or_style_changed = existing.edge.from != candidate.from
                || existing.edge.to != candidate.to
                || existing.edge.style != candidate.style;
            let appearance_diff = existing.edge.label != candidate.label
                || existing.edge.emphasis_differs(&candidate);
            let style_changed = existing.edge.style != candidate.style;
            let previous_edge = existing.edge.clone();
            if endpoints_or_style_changed {
                self.remove_edge_adjacency(&previous_edge);
                self.add_edge_adjacency(&candidate);
                stale.spread_ends_of(&previous_edge);
                stale.spread_ends_of(&candidate);
                stale.edges.push(patch.id);
                if let Some(Some(record)) = self.edges.get_mut(slot) {
                    record.edge = candidate;
                }
                geometry_changed = true;
                if appearance_diff || style_changed {
                    appearance_changed = true;
                }
            } else if appearance_diff {
                if let Some(Some(record)) = self.edges.get_mut(slot) {
                    record.edge.label = candidate.label;
                    record.edge.quiet = candidate.quiet;
                    record.edge.dimming = candidate.dimming;
                }
                appearance_changed = true;
            }
        }

        if !self.refresh_edge_geometry(stale).is_empty() {
            geometry_changed = true;
        }

        if geometry_changed {
            self.geometry_version = self.geometry_version.wrapping_add(1);
        }
        if appearance_changed {
            self.appearance_version = self.appearance_version.wrapping_add(1);
        }
        if geometry_changed || appearance_changed {
            self.version = self.version.wrapping_add(1);
        }

        Ok(GraphDeltaResult {
            geometry_changed,
            appearance_changed,
            version: self.version,
            geometry_version: self.geometry_version,
            appearance_version: self.appearance_version,
        })
    }

    pub fn node_slot_generation(&self, id: &NodeId) -> Option<u64> {
        self.node_record(id).map(|record| record.slot_generation)
    }

    pub fn set_node_measured_size_for_generation(
        &mut self,
        id: &NodeId,
        expected_generation: u64,
        size: Size,
    ) -> bool {
        let Some(current_generation) = self.node_slot_generation(id) else {
            return false;
        };
        if current_generation != expected_generation {
            return false;
        }
        self.set_node_measured_size(id, size)
    }

    pub fn set_node_measured_size(&mut self, id: &NodeId, size: Size) -> bool {
        if !valid_size(size) {
            return false;
        }
        let Some(index) = self.node_indices.get(id).copied() else {
            return false;
        };
        let Some(Some(record)) = self.nodes.get_mut(index) else {
            return false;
        };
        let geometry_changed = record.node.size != Some(size);
        if !geometry_changed && !record.node.size_is_provisional {
            return false;
        }
        record.node.size = Some(size);
        record.node.size_is_provisional = false;
        if !geometry_changed {
            return true;
        }
        let previous = record.rect;
        record.rect = node_rect(&record.node);
        let current = record.rect;
        let sequence = record.sequence;
        self.node_index.update(id, current, sequence);
        if let Some(Some(record)) = self.nodes.get(index) {
            Self::set_ports(&mut self.port_grid, &record.node, sequence);
        }
        self.refresh_changed_overlaps(id, previous, current);
        self.refresh_edge_geometry(StaleGeometry {
            moved_nodes: HashSet::from([id.clone()]),
            card_rects: vec![previous, current],
            ..StaleGeometry::default()
        });
        self.geometry_version = self.geometry_version.wrapping_add(1);
        self.version = self.version.wrapping_add(1);
        true
    }

    pub fn invalidate_node_size(&mut self, id: &NodeId) -> bool {
        let Some(index) = self.node_indices.get(id).copied() else {
            return false;
        };
        let Some(Some(record)) = self.nodes.get_mut(index) else {
            return false;
        };
        if record.node.fixed_size() || record.node.size_is_provisional {
            return false;
        }
        record.node.size_is_provisional = true;
        self.version = self.version.wrapping_add(1);
        true
    }

    pub(crate) fn edges(&self) -> impl Iterator<Item = (&GraphEdge, Option<&Arc<EdgeGeometry>>)> {
        self.edges
            .iter()
            .flatten()
            .map(|record| (&record.edge, record.geometry.as_ref()))
    }

    pub fn node(&self, id: &NodeId) -> Option<&GraphNode> {
        self.node_record(id).map(|record| &record.node)
    }

    pub(crate) fn node_rect(&self, id: &NodeId) -> Option<Rect> {
        self.node_index.rect(id)
    }

    pub(crate) fn nodes(&self) -> impl Iterator<Item = &GraphNode> {
        self.nodes.iter().flatten().map(|record| &record.node)
    }

    pub(crate) fn node_sequence(&self, id: &NodeId) -> Option<u32> {
        self.node_record(id).map(|record| record.sequence)
    }

    pub(crate) fn nodes_in(&self, area: Rect) -> Vec<NodeId> {
        self.node_index.query(area)
    }

    pub(crate) fn nodes_in_unordered(&self, area: Rect) -> Vec<NodeId> {
        self.node_index.query_unordered(area)
    }

    pub(crate) fn node_overlaps(&self, id: &NodeId) -> bool {
        self.overlapping.contains(id)
    }

    pub fn raise_nodes(&mut self, nodes: &[NodeId]) -> bool {
        let mut raised = false;
        let skip_top = nodes.len() == 1;
        for id in nodes {
            let Some(&index) = self.node_indices.get(id) else {
                continue;
            };
            if skip_top
                && self
                    .nodes
                    .get(index)
                    .and_then(Option::as_ref)
                    .is_some_and(|record| {
                        record.raise == self.raise_counter && self.raise_counter != 0
                    })
            {
                continue;
            }
            self.raise_counter = self.raise_counter.saturating_add(1);
            if let Some(Some(record)) = self.nodes.get_mut(index) {
                record.raise = self.raise_counter;
                raised = true;
            }
        }
        if raised {
            self.geometry_version = self.geometry_version.wrapping_add(1);
            self.version = self.version.wrapping_add(1);
        }
        raised
    }

    pub fn clear_raises(&mut self) {
        let mut cleared = false;
        for record in self.nodes.iter_mut().flatten() {
            if record.raise != 0 {
                record.raise = 0;
                cleared = true;
            }
        }
        self.raise_counter = 0;
        if cleared {
            self.geometry_version = self.geometry_version.wrapping_add(1);
            self.version = self.version.wrapping_add(1);
        }
    }

    pub(crate) fn node_at(&self, point: Point, selection: &Selection) -> Option<NodeId> {
        let candidates = self.node_index.query_point(point);
        let mut best: Option<(&NodeRecord, (i32, u64, bool, u32))> = None;
        for id in &candidates {
            let Some(record) = self.node_record(id) else {
                continue;
            };
            if !record.rect.contains(point) {
                continue;
            }
            let key = (
                record.node.layer,
                record.raise,
                selection.contains_node(&record.node.id),
                record.sequence,
            );
            if best.as_ref().is_none_or(|(_, best_key)| key > *best_key) {
                best = Some((record, key));
            }
        }
        best.map(|(record, _)| record.node.id.clone())
    }

    pub(crate) fn nodes_in_marquee(&self, marquee: Rect) -> Vec<NodeId> {
        let candidates = self.node_index.query(marquee);
        candidates
            .into_iter()
            .filter(|id| {
                self.node_record(id).is_some_and(|record| {
                    marquee_selects(record.rect, marquee, MarqueeRule::Partial)
                })
            })
            .collect()
    }

    pub(crate) fn edge(&self, id: &EdgeId) -> Option<&GraphEdge> {
        self.edge_record(id).map(|record| &record.edge)
    }

    pub(crate) fn edge_geometry(&self, id: &EdgeId) -> Option<Arc<EdgeGeometry>> {
        self.edge_record(id)
            .and_then(|record| record.geometry.as_ref().map(Arc::clone))
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn geometry_version(&self) -> u64 {
        self.geometry_version
    }

    pub fn appearance_version(&self) -> u64 {
        self.appearance_version
    }

    pub fn bump_appearance_version(&mut self) -> u64 {
        self.appearance_version = self.appearance_version.wrapping_add(1);
        self.version = self.version.wrapping_add(1);
        self.appearance_version
    }

    pub(crate) fn edges_in(&self, area: Rect) -> Vec<EdgeId> {
        self.edge_index.query(area)
    }

    pub(crate) fn edges_of_node(&self, id: &NodeId) -> &[EdgeId] {
        self.edges_of_node.get(id).map_or(&[], Vec::as_slice)
    }

    #[cfg(test)]
    pub(crate) fn edge_at(&self, point: Point, tolerance: f32) -> Option<EdgeId> {
        self.edge_at_if(point, tolerance, |_| true)
    }

    #[cfg(test)]
    pub(crate) fn edge_at_if(
        &self,
        point: Point,
        tolerance: f32,
        predicate: impl Fn(&GraphEdge) -> bool,
    ) -> Option<EdgeId> {
        self.edge_at_with_detail(point, tolerance, |_| EdgeHitDetail::Full, predicate)
    }

    pub(crate) fn edge_at_with_detail(
        &self,
        point: Point,
        tolerance: f32,
        detail_for: impl Fn(&GraphEdge) -> EdgeHitDetail,
        predicate: impl Fn(&GraphEdge) -> bool,
    ) -> Option<EdgeId> {
        if !point.x.is_finite() || !point.y.is_finite() || !tolerance.is_finite() || tolerance < 0.0
        {
            return None;
        }
        let area = Rect::new(
            Point::new(point.x - tolerance, point.y - tolerance),
            Size::new(tolerance * 2.0, tolerance * 2.0),
        );
        let mut best: Option<(f32, u32, EdgeId)> = None;
        for id in self.edge_index.query_unordered(area) {
            let Some(record) = self.edge_record(&id) else {
                continue;
            };
            if !predicate(&record.edge) {
                continue;
            }
            let Some(geometry) = &record.geometry else {
                continue;
            };
            let detail = detail_for(&record.edge);
            let distance = geometry.distance_to_with_detail(point, detail);
            if !distance.is_finite() || distance > tolerance {
                continue;
            }
            let better = match &best {
                None => true,
                Some((best_distance, best_sequence, _)) => {
                    distance < *best_distance
                        || (distance == *best_distance && record.sequence < *best_sequence)
                }
            };
            if better {
                best = Some((distance, record.sequence, id.clone()));
            }
        }
        best.map(|(_, _, id)| id)
    }

    pub(crate) fn port(&self, port_ref: &PortRef) -> Option<PortHit> {
        let record = self.node_record(&port_ref.node)?;
        let port = record
            .node
            .ports
            .iter()
            .find(|port| port.id == port_ref.port)?;
        let size = record.node.size?;
        Some(PortHit {
            port: port_ref.clone(),
            position: port_anchor(record.node.position, size, port),
            side: port.side,
        })
    }

    pub(crate) fn nearest_port(
        &self,
        point: Point,
        radius: f32,
        exclude: Option<&PortRef>,
    ) -> Option<PortHit> {
        self.port_grid.nearest(point, radius, exclude)
    }

    pub(crate) fn nearest_port_if(
        &self,
        point: Point,
        radius: f32,
        exclude: Option<&PortRef>,
        predicate: impl Fn(&PortRef) -> bool,
    ) -> Option<PortHit> {
        self.port_grid.nearest_if(point, radius, exclude, predicate)
    }

    pub fn fully_measured(&self) -> bool {
        self.nodes
            .iter()
            .flatten()
            .all(|record| !record.node.size_is_provisional)
    }

    pub fn content_bounds(&self, nodes: Option<&[NodeId]>) -> Option<Rect> {
        match nodes {
            Some(ids) => ids
                .iter()
                .filter_map(|id| self.node_rect(id))
                .reduce(|bounds, rect| bounds.union(&rect)),
            None => self.node_index.root_bounds(),
        }
    }

    pub(crate) fn draw_order(&self, nodes: &mut [NodeId], selection: &Selection) {
        nodes.sort_by_key(|id| match self.node_record(id) {
            Some(record) => (
                record.node.layer,
                record.raise,
                selection.contains_node(id),
                record.sequence,
            ),
            None => (i32::MIN, 0, false, u32::MAX),
        });
    }

    pub fn node_count(&self) -> usize {
        self.node_indices.len()
    }

    pub fn edge_count(&self) -> usize {
        self.edge_indices.len()
    }

    fn empty() -> Self {
        Self {
            cards_by_x: OnceLock::new(),
            nodes: Vec::new(),
            free_node_slots: Vec::new(),
            slot_generations: Vec::new(),
            node_indices: HashMap::new(),
            edges: Vec::new(),
            free_edge_slots: Vec::new(),
            edge_indices: HashMap::new(),
            edges_of_node: HashMap::new(),
            node_index: SpatialIndex::new(),
            edge_index: SpatialIndex::new(),
            port_grid: PortGrid::new(),
            warned_reasons: HashSet::new(),
            slow_update_warned: false,
            version: 0,
            geometry_version: 0,
            appearance_version: 0,
            next_node_sequence: 0,
            next_edge_sequence: 0,
            raise_counter: 0,
            overlapping: HashSet::new(),
        }
    }

    fn allocate_node_slot(&mut self) -> (usize, u64) {
        if let Some(slot) = self.free_node_slots.pop() {
            let generation = if let Some(slot_generation) = self.slot_generations.get_mut(slot) {
                *slot_generation = slot_generation.wrapping_add(1).max(1);
                *slot_generation
            } else {
                1
            };
            (slot, generation)
        } else {
            let slot = self.nodes.len();
            self.nodes.push(None);
            self.slot_generations.push(1);
            (slot, 1)
        }
    }

    fn free_node_slot(&mut self, slot: usize) {
        if let Some(entry) = self.nodes.get_mut(slot) {
            *entry = None;
        }
        if let Some(slot_generation) = self.slot_generations.get_mut(slot) {
            *slot_generation = slot_generation.wrapping_add(1).max(1);
        }
        self.free_node_slots.push(slot);
    }

    fn allocate_edge_slot(&mut self) -> usize {
        if let Some(slot) = self.free_edge_slots.pop() {
            slot
        } else {
            let slot = self.edges.len();
            self.edges.push(None);
            slot
        }
    }

    fn free_edge_slot(&mut self, slot: usize) {
        if let Some(entry) = self.edges.get_mut(slot) {
            *entry = None;
        }
        self.free_edge_slots.push(slot);
    }

    fn add_edge_adjacency(&mut self, edge: &GraphEdge) {
        self.edges_of_node
            .entry(edge.from.node.clone())
            .or_default()
            .push(edge.id.clone());
        if edge.to.node != edge.from.node {
            self.edges_of_node
                .entry(edge.to.node.clone())
                .or_default()
                .push(edge.id.clone());
        }
    }

    fn remove_edge_adjacency(&mut self, edge: &GraphEdge) {
        if let Some(list) = self.edges_of_node.get_mut(&edge.from.node) {
            list.retain(|candidate| candidate != &edge.id);
        }
        if edge.to.node != edge.from.node
            && let Some(list) = self.edges_of_node.get_mut(&edge.to.node)
        {
            list.retain(|candidate| candidate != &edge.id);
        }
    }

    fn remove_edge_by_id(&mut self, edge_id: &EdgeId) -> bool {
        let Some(slot) = self.edge_indices.remove(edge_id) else {
            return false;
        };
        if let Some(record) = self.edges.get_mut(slot).and_then(Option::take) {
            self.remove_edge_adjacency(&record.edge);
        }
        self.edge_index.remove(edge_id);
        self.free_edge_slot(slot);
        true
    }

    fn remove_node_by_id(&mut self, node_id: &NodeId) -> Option<Rect> {
        let slot = self.node_indices.remove(node_id)?;
        let record = self.nodes.get_mut(slot).and_then(Option::take)?;
        let previous_rect = record.rect;
        self.node_index.remove(node_id);
        self.port_grid.remove_node(node_id);
        self.overlapping.remove(node_id);
        self.free_node_slot(slot);
        if let Some(incident_edges) = self.edges_of_node.remove(node_id) {
            for edge_id in incident_edges {
                self.remove_edge_by_id(&edge_id);
            }
        }
        Some(previous_rect)
    }

    fn edge_endpoints_valid(&self, edge: &GraphEdge) -> bool {
        let Some(from_record) = self.node_record(&edge.from.node) else {
            return false;
        };
        let Some(to_record) = self.node_record(&edge.to.node) else {
            return false;
        };
        from_record
            .node
            .ports
            .iter()
            .any(|port| port.id == edge.from.port)
            && to_record
                .node
                .ports
                .iter()
                .any(|port| port.id == edge.to.port)
    }

    fn rect_neighbors(&self, rect: Rect, exclude: &NodeId) -> Vec<NodeId> {
        self.node_index
            .query_unordered(rect)
            .into_iter()
            .filter(|id| {
                id != exclude
                    && self
                        .node_index
                        .rect(id)
                        .is_some_and(|other| other.intersection_area(&rect) > 0.0)
            })
            .collect()
    }

    fn content_rect(record: &NodeRecord) -> Rect {
        match record.node.content_size {
            Some(size) => Rect::new(record.node.position, size),
            None if record.node.layer < 0 => Rect::new(
                record.node.position,
                Size::new(
                    record.rect.size.width,
                    record.rect.size.height.min(LAYERED_CONTENT_FALLBACK_HEIGHT),
                ),
            ),
            None => record.rect,
        }
    }

    fn records_overlap(left: &NodeRecord, right: &NodeRecord) -> bool {
        let left_content = Self::content_rect(left);
        let right_content = Self::content_rect(right);
        match (left.node.layer < 0, right.node.layer < 0) {
            (false, false) => left.rect.intersection_area(&right.rect) > 0.0,
            (true, false) => left_content.intersection_area(&right.rect) > 0.0,
            (false, true) => left.rect.intersection_area(&right_content) > 0.0,
            (true, true) => {
                left_content.intersection_area(&right.rect) > 0.0
                    || left.rect.intersection_area(&right_content) > 0.0
            }
        }
    }

    fn node_pair_overlaps(&self, left: &NodeId, right: &NodeId) -> bool {
        let (Some(left), Some(right)) = (self.node_record(left), self.node_record(right)) else {
            return false;
        };
        Self::records_overlap(left, right)
    }

    fn record_inserted_overlaps(&mut self, id: &NodeId, rect: Rect) {
        for neighbor in self.rect_neighbors(rect, id) {
            if self.node_pair_overlaps(id, &neighbor) {
                self.overlapping.insert(id.clone());
                self.overlapping.insert(neighbor);
            }
        }
    }

    fn refresh_changed_overlaps(&mut self, id: &NodeId, previous: Rect, current: Rect) {
        self.overlapping.remove(id);
        let mut neighbors = self.rect_neighbors(previous, id);
        for neighbor in self.rect_neighbors(current, id) {
            if !neighbors.contains(&neighbor) {
                neighbors.push(neighbor);
            }
        }
        let mut marked = false;
        for neighbor in neighbors {
            if self.node_pair_overlaps(id, &neighbor) {
                self.overlapping.insert(id.clone());
                self.overlapping.insert(neighbor);
                marked = true;
            } else if self.node_record(&neighbor).is_some() && !self.node_has_overlap(&neighbor) {
                self.overlapping.remove(&neighbor);
            }
        }
        if marked {
            self.overlapping.insert(id.clone());
        }
    }

    fn node_has_overlap(&self, id: &NodeId) -> bool {
        let Some(record) = self.node_record(id) else {
            return false;
        };
        self.rect_neighbors(record.rect, id)
            .into_iter()
            .any(|neighbor| self.node_pair_overlaps(id, &neighbor))
    }

    fn report_ignored(&mut self, ignored: &[(InvalidReason, usize)]) {
        for (reason, count) in ignored {
            if self.warned_reasons.insert(*reason) {
                warn!(
                    reason = reason.as_str(),
                    ignored = count,
                    "ignored invalid graph input"
                );
            }
        }
    }

    fn set_ports(port_grid: &mut PortGrid, node: &GraphNode, sequence: u32) {
        let Some(size) = node.size else {
            port_grid.remove_node(&node.id);
            return;
        };
        let ports = node
            .ports
            .iter()
            .enumerate()
            .map(|(index, port)| {
                (
                    PortRef {
                        node: node.id.clone(),
                        port: port.id.clone(),
                    },
                    port_anchor(node.position, size, port),
                    port.side,
                    (sequence, index as u32),
                )
            })
            .collect();
        port_grid.set_node_ports(&node.id, ports);
    }

    fn sized_rect(&self, id: &NodeId) -> Option<Rect> {
        self.node_record(id)
            .filter(|record| record.node.size.is_some())
            .map(|record| record.rect)
    }

    fn attached_ends(&self, edge: &GraphEdge, from_rect: Rect, to_rect: Rect) -> Option<EdgeEnds> {
        let from_port = self.node_port(&edge.from)?;
        let to_port = self.node_port(&edge.to)?;
        let ends = EdgeEnds {
            from: port_anchor(from_rect.origin, from_rect.size, from_port),
            from_side: from_port.side,
            to: port_anchor(to_rect.origin, to_rect.size, to_port),
            to_side: to_port.side,
        };
        Some(ends.attached(from_rect, to_rect))
    }

    fn node_port(&self, reference: &PortRef) -> Option<&GraphPort> {
        self.node_record(&reference.node)?
            .node
            .ports
            .iter()
            .find(|port| port.id == reference.port)
    }

    pub(crate) fn edge_geometry_between(
        &self,
        edge: &GraphEdge,
        from_rect: Rect,
        to_rect: Rect,
        preview_cards: Option<&SortedCards>,
    ) -> Option<Arc<EdgeGeometry>> {
        let (from_offset, to_offset) = self
            .edge_record(&edge.id)
            .map_or((0.0, 0.0), |record| (record.from_offset, record.to_offset));
        let ends = self.attached_ends(edge, from_rect, to_rect)?.spread(
            from_rect,
            to_rect,
            from_offset,
            to_offset,
        );
        Some(Arc::new(EdgeGeometry::routed(
            edge.style,
            ends,
            route_lane(&edge.from.node),
            |area| self.cards_in(area, edge, preview_cards),
        )))
    }

    fn cards_in(
        &self,
        area: Rect,
        edge: &GraphEdge,
        preview_cards: Option<&SortedCards>,
    ) -> Vec<Rect> {
        let cards = preview_cards
            .unwrap_or_else(|| self.cards_by_x.get_or_init(|| self.sorted_cards(|_, rect| rect)));
        let from = self.node_indices.get(&edge.from.node);
        let to = self.node_indices.get(&edge.to.node);
        let first = cards
            .rects
            .partition_point(|(card, _)| card.origin.x + cards.widest < area.origin.x);
        cards
            .rects
            .iter()
            .skip(first)
            .take_while(|(card, _)| card.origin.x <= area.right())
            .filter(|(card, slot)| card.intersects(&area) && Some(slot) != from && Some(slot) != to)
            .map(|(card, _)| *card)
            .collect()
    }

    pub(crate) fn sorted_cards(&self, rect_of: impl Fn(&GraphNode, Rect) -> Rect) -> SortedCards {
        let mut rects: Vec<(Rect, usize)> = self
            .nodes
            .iter()
            .enumerate()
            .filter_map(|(slot, record)| Some((record.as_ref()?, slot)))
            .filter(|(record, _)| record.node.layer >= 0)
            .map(|(record, slot)| (rect_of(&record.node, record.rect), slot))
            .collect();
        rects.sort_by(|(left, _), (right, _)| left.origin.x.total_cmp(&right.origin.x));
        SortedCards {
            widest: rects
                .iter()
                .map(|(card, _)| card.size.width)
                .fold(0.0, f32::max),
            rects,
        }
    }

    fn node_record(&self, id: &NodeId) -> Option<&NodeRecord> {
        self.node_indices
            .get(id)
            .and_then(|index| self.nodes.get(*index))
            .and_then(Option::as_ref)
    }

    fn refresh_edge_geometry(&mut self, stale: StaleGeometry) -> Vec<EdgeId> {
        self.cards_by_x.take();
        let mut spread_nodes = stale.spread_nodes;
        let mut slots: BTreeSet<usize> = stale
            .edges
            .iter()
            .filter_map(|id| self.edge_indices.get(id).copied())
            .collect();
        for id in stale.moved_nodes {
            for edge_id in self.edges_of_node.get(&id).into_iter().flatten() {
                slots.extend(self.edge_indices.get(edge_id).copied());
                if let Some(edge) = self.edge(edge_id) {
                    spread_nodes.insert(edge.from.node.clone());
                    spread_nodes.insert(edge.to.node.clone());
                }
            }
        }
        for id in &spread_nodes {
            slots.extend(self.spread_node_ends(id));
        }
        slots.extend(self.edges_affected_by_cards(&stale.card_rects));
        let slots: Vec<usize> = slots.into_iter().collect();
        let mut changed = Vec::new();
        for (slot, geometry) in slots.iter().copied().zip(self.compute_geometry(&slots)) {
            let Some(record) = self.edges.get(slot).and_then(Option::as_ref) else {
                continue;
            };
            let edge = &record.edge;
            if geometry.is_some() {
                trace!("edge geometry computed");
            }
            if geometry == record.geometry {
                continue;
            }
            let id = edge.id.clone();
            match &geometry {
                Some(geometry) => self
                    .edge_index
                    .update(&id, geometry.bounds, record.sequence),
                None => self.edge_index.remove(&id),
            }
            if let Some(Some(record)) = self.edges.get_mut(slot) {
                record.geometry = geometry;
            }
            changed.push(id);
        }
        changed
    }

    fn compute_geometry(&self, slots: &[usize]) -> Vec<Option<Arc<EdgeGeometry>>> {
        let compute = |slot: &usize| {
            let edge = &self.edges.get(*slot)?.as_ref()?.edge;
            let from_rect = self.sized_rect(&edge.from.node)?;
            let to_rect = self.sized_rect(&edge.to.node)?;
            self.edge_geometry_between(edge, from_rect, to_rect, None)
        };
        let workers = std::thread::available_parallelism()
            .map_or(1, usize::from)
            .min(MAX_ROUTE_WORKERS)
            .min(slots.len() / MIN_EDGES_PER_ROUTE_WORKER);
        if workers < 2 {
            return slots.iter().map(compute).collect();
        }
        std::thread::scope(|scope| {
            let running: Vec<_> = slots
                .chunks(slots.len().div_ceil(workers))
                .map(|part| scope.spawn(move || part.iter().map(compute).collect::<Vec<_>>()))
                .collect();
            running
                .into_iter()
                .flat_map(|worker| match worker.join() {
                    Ok(geometry) => geometry,
                    Err(payload) => std::panic::resume_unwind(payload),
                })
                .collect()
        })
    }

    fn spread_node_ends(&mut self, id: &NodeId) -> Vec<usize> {
        let Some(rect) = self.sized_rect(id) else {
            return Vec::new();
        };
        let mut side_ends = Vec::new();
        for edge_id in self.edges_of_node.get(id).into_iter().flatten() {
            let Some(&slot) = self.edge_indices.get(edge_id) else {
                continue;
            };
            let Some(edge) = self.edge(edge_id) else {
                continue;
            };
            let Some(ends) = self
                .sized_rect(&edge.from.node)
                .zip(self.sized_rect(&edge.to.node))
                .and_then(|(from_rect, to_rect)| self.attached_ends(edge, from_rect, to_rect))
            else {
                continue;
            };
            if edge.from.node == *id {
                side_ends.push(SideEnd {
                    anchor: ends.from,
                    side: ends.from_side,
                    slope: departure_slope(ends.from, ends.from_side, ends.to),
                    edge: edge_id,
                    slot,
                    outgoing: true,
                });
            }
            if edge.to.node == *id {
                side_ends.push(SideEnd {
                    anchor: ends.to,
                    side: ends.to_side,
                    slope: departure_slope(ends.to, ends.to_side, ends.from),
                    edge: edge_id,
                    slot,
                    outgoing: false,
                });
            }
        }
        side_ends.sort_by(|left, right| {
            (left.side as u8)
                .cmp(&(right.side as u8))
                .then_with(|| {
                    position_on_side(left.anchor, left.side)
                        .total_cmp(&position_on_side(right.anchor, right.side))
                })
                .then_with(|| left.backward().cmp(&right.backward()))
                .then_with(|| left.slope.total_cmp(&right.slope))
                .then_with(|| left.edge.cmp(right.edge))
                .then_with(|| left.outgoing.cmp(&right.outgoing))
        });
        let mut offsets = Vec::with_capacity(side_ends.len());
        for group in
            side_ends.chunk_by(|left, right| left.side == right.side && left.anchor == right.anchor)
        {
            let (forward, backward) = group.split_at(group.partition_point(|end| !end.backward()));
            let forward_offsets = side_offsets(forward, rect);
            let backward_offsets = side_offsets(backward, rect);
            let shift = match (
                forward.first(),
                offset_range(&forward_offsets),
                offset_range(&backward_offsets),
            ) {
                (Some(end), Some(forward_range), Some(backward_range)) => backward_shift(
                    end.anchor,
                    end.side,
                    rect,
                    forward_range,
                    backward_range,
                    mean_slope(backward) >= mean_slope(forward),
                ),
                _ => 0.0,
            };
            for (end, offset) in forward.iter().zip(forward_offsets) {
                offsets.push((end.slot, end.outgoing, offset));
            }
            for (end, offset) in backward.iter().zip(backward_offsets) {
                offsets.push((end.slot, end.outgoing, offset + shift));
            }
        }
        let mut moved = Vec::new();
        for (slot, outgoing, offset) in offsets {
            let Some(Some(record)) = self.edges.get_mut(slot) else {
                continue;
            };
            let current = if outgoing {
                &mut record.from_offset
            } else {
                &mut record.to_offset
            };
            if *current != offset {
                *current = offset;
                moved.push(slot);
            }
        }
        moved
    }

    fn edges_affected_by_cards(&self, card_rects: &[Rect]) -> Vec<usize> {
        let merged: Vec<Rect>;
        let areas: &[Rect] = if card_rects.len() > MAX_SEPARATE_CARD_QUERIES {
            merged = card_rects
                .iter()
                .copied()
                .reduce(|union, rect| union.union(&rect))
                .into_iter()
                .collect();
            &merged
        } else {
            card_rects
        };
        let mut slots = Vec::new();
        for area in areas {
            for id in self.edge_index.query_unordered(area.inflate(ROUTE_REACH)) {
                let reached = self
                    .edge_record(&id)
                    .and_then(|record| record.geometry.as_ref())
                    .and_then(|geometry| geometry.obstacle_area)
                    .is_some_and(|reach| reach.intersects(area));
                if reached {
                    slots.extend(self.edge_indices.get(&id).copied());
                }
            }
        }
        slots
    }

    fn edge_record(&self, id: &EdgeId) -> Option<&EdgeRecord> {
        self.edge_indices
            .get(id)
            .and_then(|index| self.edges.get(*index))
            .and_then(Option::as_ref)
    }
}

fn sanitize_node_ports(node: &mut GraphNode) {
    let mut seen_ports = HashSet::new();
    let mut ports = Vec::with_capacity(node.ports.len());
    for port in node.ports.drain(..) {
        if seen_ports.insert(port.id.clone()) {
            ports.push(port);
        }
    }
    node.ports = ports;
}

fn route_lane(source: &NodeId) -> u32 {
    source.as_str().bytes().fold(0, |lane: u32, byte| {
        lane.wrapping_mul(31).wrapping_add(u32::from(byte))
    })
}

fn filter_input(nodes: Vec<GraphNode>, edges: Vec<GraphEdge>) -> FilteredInput {
    let mut counts: HashMap<InvalidReason, usize> = HashMap::new();
    let mut seen_nodes = HashSet::new();
    let mut kept_nodes = Vec::new();
    for mut node in nodes {
        if !seen_nodes.insert(node.id.clone()) {
            *counts.entry(InvalidReason::DuplicateNode).or_insert(0) += 1;
            continue;
        }
        let mut seen_ports = HashSet::new();
        let mut ports = Vec::with_capacity(node.ports.len());
        for port in node.ports.drain(..) {
            if seen_ports.insert(port.id.clone()) {
                ports.push(port);
            } else {
                *counts.entry(InvalidReason::DuplicatePort).or_insert(0) += 1;
            }
        }
        node.ports = ports;
        if !valid_geometry(&node) {
            *counts.entry(InvalidReason::InvalidGeometry).or_insert(0) += 1;
            continue;
        }
        kept_nodes.push(node);
    }

    let port_sets: HashMap<NodeId, HashSet<PortId>> = kept_nodes
        .iter()
        .map(|node| {
            (
                node.id.clone(),
                node.ports.iter().map(|port| port.id.clone()).collect(),
            )
        })
        .collect();

    let mut seen_edges = HashSet::new();
    let mut kept_edges = Vec::new();
    for edge in edges {
        if !seen_edges.insert(edge.id.clone()) {
            *counts.entry(InvalidReason::DuplicateEdge).or_insert(0) += 1;
            continue;
        }
        let Some(from_ports) = port_sets.get(&edge.from.node) else {
            *counts.entry(InvalidReason::MissingNode).or_insert(0) += 1;
            continue;
        };
        let Some(to_ports) = port_sets.get(&edge.to.node) else {
            *counts.entry(InvalidReason::MissingNode).or_insert(0) += 1;
            continue;
        };
        if !from_ports.contains(&edge.from.port) || !to_ports.contains(&edge.to.port) {
            *counts.entry(InvalidReason::MissingPort).or_insert(0) += 1;
            continue;
        }
        kept_edges.push(edge);
    }

    let ignored = [
        InvalidReason::DuplicateNode,
        InvalidReason::DuplicatePort,
        InvalidReason::InvalidGeometry,
        InvalidReason::DuplicateEdge,
        InvalidReason::MissingNode,
        InvalidReason::MissingPort,
    ]
    .into_iter()
    .filter_map(|reason| counts.remove(&reason).map(|count| (reason, count)))
    .collect();

    FilteredInput {
        nodes: kept_nodes,
        edges: kept_edges,
        ignored,
    }
}

fn valid_geometry(node: &GraphNode) -> bool {
    if !node.position.x.is_finite() || !node.position.y.is_finite() {
        return false;
    }
    node.size.is_none_or(valid_size)
        && node.content_size.is_none_or(valid_size)
        && node.ports.iter().all(|port| port.offset.is_finite())
}

fn valid_size(size: Size) -> bool {
    size.width.is_finite() && size.height.is_finite() && size.width >= 0.0 && size.height >= 0.0
}

fn node_rect(node: &GraphNode) -> Rect {
    Rect::new(node.position, node.size.unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contracts::{EdgeStyle, GraphPort, PortDirection, PortSide};

    fn node(id: &str, x: f32, y: f32, width: f32, height: f32) -> GraphNode {
        let mut node = GraphNode::default();
        node.id = NodeId::new(id);
        node.position = Point::new(x, y);
        node.size = Some(Size::new(width, height));
        node.size_is_provisional = false;
        node.layer = 0;
        node.ports = Vec::new();
        node.resizable = false;
        node.draggable = true;
        node
    }

    fn port(id: &str, side: PortSide) -> GraphPort {
        let mut port = GraphPort::default();
        port.id = PortId::new(id);
        port.side = side;
        port.direction = PortDirection::Output;
        port.offset = 25.0;
        port.offset_from_end = false;
        port
    }

    fn edge(id: &str, from: (&str, &str), to: (&str, &str)) -> GraphEdge {
        GraphEdge {
            id: EdgeId::new(id),
            from: PortRef {
                node: NodeId::new(from.0),
                port: PortId::new(from.1),
            },
            to: PortRef {
                node: NodeId::new(to.0),
                port: PortId::new(to.1),
            },
            style: EdgeStyle::Bezier,
            ..GraphEdge::default()
        }
    }

    #[test]
    fn duplicate_ids_keep_first() {
        let first = node("a", 0.0, 0.0, 100.0, 50.0);
        let mut duplicate = node("a", 500.0, 0.0, 100.0, 50.0);
        duplicate.layer = 3;
        let data = GraphData::new(vec![first, duplicate], Vec::new());
        assert_eq!(data.node_count(), 1);
        assert_eq!(
            data.node(&NodeId::new("a")).map(|node| node.position),
            Some(Point::new(0.0, 0.0))
        );
        assert_eq!(data.node(&NodeId::new("a")).map(|node| node.layer), Some(0));
    }

    #[test]
    fn dangling_edges_are_ignored() {
        let data = GraphData::new(
            vec![
                node("a", 0.0, 0.0, 100.0, 50.0),
                node("b", 300.0, 0.0, 100.0, 50.0),
            ],
            vec![
                edge("e1", ("ghost", "out"), ("b", "in")),
                edge("e2", ("a", "nope"), ("b", "in")),
            ],
        );
        assert_eq!(data.edge_count(), 0);
        assert!(data.edge(&EdgeId::new("e1")).is_none());
        assert!(data.edge(&EdgeId::new("e2")).is_none());
    }

    #[test]
    fn moved_node_updates_node_port_and_edge_index() {
        let mut a = node("a", 0.0, 0.0, 100.0, 50.0);
        a.ports = vec![port("out", PortSide::Right)];
        let mut b = node("b", 300.0, 0.0, 100.0, 50.0);
        b.ports = vec![port("in", PortSide::Left)];
        let edge = edge("e", ("a", "out"), ("b", "in"));
        let mut data = GraphData::new(vec![a.clone(), b.clone()], vec![edge.clone()]);
        let empty = Selection::default();
        assert_eq!(
            data.node_at(Point::new(10.0, 10.0), &empty),
            Some(NodeId::new("a"))
        );
        assert_eq!(
            data.nearest_port(Point::new(100.0, 25.0), 5.0, None)
                .map(|hit| hit.port),
            Some(PortRef {
                node: NodeId::new("a"),
                port: PortId::new("out")
            })
        );
        assert_eq!(
            data.edge_at(Point::new(200.0, 25.0), 1.0),
            Some(EdgeId::new("e"))
        );

        a.position = Point::new(0.0, 200.0);
        data.replace(vec![a, b], vec![edge]);
        assert_eq!(data.node_at(Point::new(10.0, 10.0), &empty), None);
        assert_eq!(
            data.node_at(Point::new(10.0, 210.0), &empty),
            Some(NodeId::new("a"))
        );
        assert_eq!(data.nearest_port(Point::new(100.0, 25.0), 5.0, None), None);
        assert_eq!(
            data.nearest_port(Point::new(100.0, 225.0), 5.0, None)
                .map(|hit| hit.port),
            Some(PortRef {
                node: NodeId::new("a"),
                port: PortId::new("out")
            })
        );
        assert_eq!(data.edge_at(Point::new(200.0, 25.0), 1.0), None);
        assert_eq!(
            data.edge_at(Point::new(200.0, 125.0), 2.0),
            Some(EdgeId::new("e"))
        );
    }

    #[test]
    fn measured_node_size_updates_bounds_ports_and_connected_edges() {
        let mut source = node("a", 0.0, 0.0, 120.0, 60.0);
        source.size_is_provisional = true;
        source.ports = vec![port("out", PortSide::Right)];
        let mut target = node("b", 300.0, 0.0, 120.0, 60.0);
        target.ports = vec![port("in", PortSide::Left)];
        let edge = edge("e", ("a", "out"), ("b", "in"));
        let edge_id = edge.id.clone();
        let source_id = source.id.clone();
        let source_port = edge.from.clone();
        let mut data = GraphData::new(vec![source, target], vec![edge]);

        let measured = Size::new(220.0, 100.0);
        assert!(data.set_node_measured_size(&source_id, measured));
        assert_eq!(
            data.node(&source_id).and_then(|node| node.size),
            Some(measured)
        );
        assert_eq!(
            data.node(&source_id).map(|node| node.size_is_provisional),
            Some(false)
        );
        assert_eq!(
            data.node_rect(&source_id),
            Some(Rect::new(Point::default(), measured))
        );
        assert_eq!(data.nearest_port(Point::new(120.0, 25.0), 1.0, None), None);
        let new_anchor = Point::new(220.0, 25.0);
        assert_eq!(
            data.nearest_port(new_anchor, 1.0, None).map(|hit| hit.port),
            Some(source_port)
        );
        assert_eq!(
            data.edge_geometry(&edge_id).map(|geometry| geometry.from),
            Some(new_anchor)
        );
        assert!(!data.set_node_measured_size(&source_id, measured));
    }

    #[test]
    fn invalidated_node_size_becomes_provisional_again() {
        let mut node_a = node("a", 0.0, 0.0, 120.0, 60.0);
        node_a.size_is_provisional = true;
        let id = node_a.id.clone();
        let mut data = GraphData::new(vec![node_a], Vec::new());
        let measured = Size::new(220.0, 100.0);
        assert!(data.set_node_measured_size(&id, measured));
        assert!(!data.invalidate_node_size(&NodeId::new("missing")));
        assert!(data.invalidate_node_size(&id));
        assert_eq!(
            data.node(&id).map(|node| node.size_is_provisional),
            Some(true)
        );
        assert!(!data.invalidate_node_size(&id));
        assert!(data.set_node_measured_size(&id, measured));
        let fixed = node("b", 0.0, 0.0, 120.0, 60.0).with_fixed_size(true);
        let fixed_id = fixed.id.clone();
        let mut data = GraphData::new(vec![fixed], Vec::new());
        assert!(!data.invalidate_node_size(&fixed_id));
    }

    #[test]
    fn reordered_nodes_update_draw_order() {
        let a = node("a", 0.0, 0.0, 100.0, 50.0);
        let b = node("b", 200.0, 0.0, 100.0, 50.0);
        let c = node("c", 400.0, 0.0, 100.0, 50.0);
        let mut data = GraphData::new(vec![c.clone(), a.clone(), b.clone()], Vec::new());
        let mut ids = vec![a.id.clone(), b.id.clone(), c.id.clone()];
        data.draw_order(&mut ids, &Selection::default());
        assert_eq!(ids, vec![c.id.clone(), a.id.clone(), b.id.clone()]);
        let area = Rect::new(Point::new(-10.0, -10.0), Size::new(1000.0, 200.0));
        assert_eq!(
            data.nodes_in(area),
            vec![c.id.clone(), a.id.clone(), b.id.clone()]
        );
        assert_eq!(data.node_sequence(&NodeId::new("c")), Some(0));
        let version = data.version();
        data.replace(vec![b, c, a], Vec::new());
        assert!(data.version() > version);
        let mut ids = vec![NodeId::new("a"), NodeId::new("b"), NodeId::new("c")];
        data.draw_order(&mut ids, &Selection::default());
        assert_eq!(
            ids,
            vec![NodeId::new("b"), NodeId::new("c"), NodeId::new("a")]
        );
    }

    #[test]
    fn overlapping_nodes_are_tracked_and_raise_changes_hit_order() {
        let a = node("a", 0.0, 0.0, 100.0, 100.0);
        let b = node("b", 50.0, 50.0, 100.0, 100.0);
        let c = node("c", 400.0, 0.0, 100.0, 100.0);
        let mut data = GraphData::new(vec![a.clone(), b.clone(), c.clone()], Vec::new());
        assert!(data.node_overlaps(&a.id));
        assert!(data.node_overlaps(&b.id));
        assert!(!data.node_overlaps(&c.id));
        let empty = Selection::default();
        assert_eq!(
            data.node_at(Point::new(60.0, 60.0), &empty),
            Some(b.id.clone())
        );
        let version = data.version();
        assert!(data.raise_nodes(&[a.id.clone()]));
        assert!(data.version() > version);
        assert_eq!(
            data.node_at(Point::new(60.0, 60.0), &empty),
            Some(a.id.clone())
        );
        let mut order = vec![a.id.clone(), b.id.clone()];
        data.draw_order(&mut order, &empty);
        assert_eq!(order, vec![b.id.clone(), a.id.clone()]);
        assert!(!data.raise_nodes(&[a.id.clone()]));
        data.clear_raises();
        assert_eq!(
            data.node_at(Point::new(60.0, 60.0), &empty),
            Some(b.id.clone())
        );
    }

    #[test]
    fn overlap_set_follows_moved_measured_and_removed_nodes() {
        let mut a = node("a", 0.0, 0.0, 100.0, 100.0);
        let b = node("b", 300.0, 0.0, 100.0, 100.0);
        let c = node("c", 500.0, 0.0, 100.0, 100.0);
        let mut data = GraphData::new(vec![a.clone(), b.clone(), c.clone()], Vec::new());
        assert!(!data.node_overlaps(&a.id) && !data.node_overlaps(&b.id));

        a.position = Point::new(250.0, 0.0);
        data.replace(vec![a.clone(), b.clone(), c.clone()], Vec::new());
        assert!(data.node_overlaps(&a.id) && data.node_overlaps(&b.id));
        assert!(!data.node_overlaps(&c.id));

        a.position = Point::new(0.0, 0.0);
        data.replace(vec![a.clone(), b.clone(), c.clone()], Vec::new());
        assert!(!data.node_overlaps(&a.id) && !data.node_overlaps(&b.id));

        assert!(data.set_node_measured_size(&a.id, Size::new(350.0, 100.0)));
        assert!(data.node_overlaps(&a.id) && data.node_overlaps(&b.id));

        data.replace(vec![b.clone(), c.clone()], Vec::new());
        assert!(!data.node_overlaps(&b.id));
        assert!(!data.node_overlaps(&c.id));
    }

    #[test]
    fn unsized_node_has_no_ports_or_edge_geometry() {
        let mut a = node("a", 0.0, 0.0, 0.0, 0.0);
        a.size = None;
        a.ports = vec![port("out", PortSide::Right)];
        let mut b = node("b", 5000.0, 0.0, 100.0, 50.0);
        b.ports = vec![port("in", PortSide::Left)];
        let data = GraphData::new(vec![a, b], vec![edge("e", ("a", "out"), ("b", "in"))]);
        let port_ref = PortRef {
            node: NodeId::new("a"),
            port: PortId::new("out"),
        };
        assert!(data.port(&port_ref).is_none());
        assert!(
            data.nearest_port(Point::new(0.0, 0.0), 100.0, None)
                .is_none()
        );
        assert!(data.edge_geometry(&EdgeId::new("e")).is_none());
        assert!(data.edge_at(Point::new(2500.0, 25.0), 10000.0).is_none());
    }

    #[test]
    fn moving_obstacle_out_of_corridor_restores_direct_edge() {
        let mut a = node("a", 0.0, 0.0, 100.0, 60.0);
        a.ports = vec![port("out", PortSide::Right)];
        let mut b = node("b", 600.0, 0.0, 100.0, 60.0);
        b.ports = vec![port("in", PortSide::Left)];
        let blocker = node("blocker", 300.0, 0.0, 100.0, 60.0);
        let graph_edge = edge("e", ("a", "out"), ("b", "in"));
        let edge_id = graph_edge.id.clone();
        let mut data = GraphData::new(
            vec![a.clone(), b.clone(), blocker.clone()],
            vec![graph_edge.clone()],
        );
        let routed = data.edge_geometry(&edge_id).expect("routed geometry");
        assert!(routed.points.len() > 4);
        let mut moved_blocker = blocker;
        moved_blocker.position = Point::new(300.0, 800.0);
        data.replace(vec![a, b, moved_blocker], vec![graph_edge]);
        let direct = data.edge_geometry(&edge_id).expect("direct geometry");
        assert_eq!(direct.points.len(), 4);
    }

    #[test]
    fn large_boards_route_every_edge_like_a_single_edge() {
        let columns = 30;
        let count = columns * 20;
        let nodes: Vec<GraphNode> = (0..count)
            .map(|index| {
                let mut card = node(
                    &format!("n{index}"),
                    (index % columns) as f32 * 300.0,
                    (index / columns) as f32 * 180.0,
                    200.0,
                    100.0,
                );
                card.ports = vec![port("in", PortSide::Left), port("out", PortSide::Right)];
                card
            })
            .collect();
        let edges: Vec<GraphEdge> = (0..count)
            .map(|index| {
                let source = format!("n{index}");
                let target = format!("n{}", (index * 7 + 33) % count);
                edge(&format!("e{index}"), (&source, "out"), (&target, "in"))
            })
            .collect();
        let data = GraphData::new(nodes, edges.clone());
        assert!(edges.len() >= 2 * MIN_EDGES_PER_ROUTE_WORKER);
        let mut bent = 0;
        for edge in &edges {
            let rects = data
                .sized_rect(&edge.from.node)
                .zip(data.sized_rect(&edge.to.node));
            let (from_rect, to_rect) = rects.expect("card rects");
            let single = data.edge_geometry_between(edge, from_rect, to_rect, None);
            let stored = data.edge_geometry(&edge.id).expect("stored geometry");
            assert_eq!(single.as_deref(), Some(&*stored));
            bent += usize::from(stored.points.len() > 4);
        }
        assert!(bent > 0);
    }

    #[test]
    fn layer_change_reroutes_crossing_edges() {
        let mut a = node("a", 0.0, 0.0, 100.0, 60.0);
        a.ports = vec![port("out", PortSide::Right)];
        let mut b = node("b", 600.0, 0.0, 100.0, 60.0);
        b.ports = vec![port("in", PortSide::Left)];
        let mut background = node("background", 300.0, 0.0, 100.0, 60.0);
        background.layer = -1;
        let graph_edge = edge("e", ("a", "out"), ("b", "in"));
        let edge_id = graph_edge.id.clone();
        let mut data = GraphData::new(
            vec![a.clone(), b.clone(), background.clone()],
            vec![graph_edge.clone()],
        );
        let direct = data.edge_geometry(&edge_id).expect("direct geometry");
        assert_eq!(direct.points.len(), 4);
        let mut card = background;
        card.layer = 0;
        data.replace(vec![a, b, card], vec![graph_edge]);
        let routed = data.edge_geometry(&edge_id).expect("routed geometry");
        assert!(routed.points.len() > 4);
    }

    #[test]
    fn measured_size_reroutes_crossing_obstacle_edges() {
        let mut a = node("a", 0.0, 0.0, 100.0, 60.0);
        a.ports = vec![port("out", PortSide::Right)];
        let mut b = node("b", 600.0, 0.0, 100.0, 60.0);
        b.ports = vec![port("in", PortSide::Left)];
        let mut blocker = node("blocker", 300.0, -100.0, 100.0, 80.0);
        blocker.size_is_provisional = true;
        let graph_edge = edge("e", ("a", "out"), ("b", "in"));
        let edge_id = graph_edge.id.clone();
        let blocker_id = blocker.id.clone();
        let mut data = GraphData::new(vec![a, b, blocker], vec![graph_edge]);
        let direct = data.edge_geometry(&edge_id).expect("direct geometry");
        assert_eq!(direct.points.len(), 4);
        assert!(data.set_node_measured_size(&blocker_id, Size::new(100.0, 240.0)));
        let routed = data.edge_geometry(&edge_id).expect("routed geometry");
        assert!(routed.points.len() > 4);
    }

    #[test]
    fn measured_size_keeps_a_single_edge_on_its_port() {
        let mut incoming = node("incoming", -400.0, 0.0, 100.0, 50.0);
        incoming.ports = vec![port("out", PortSide::Right)];
        let mut source = node("source", 0.0, 0.0, 100.0, 50.0);
        source.ports = vec![port("in", PortSide::Left), port("out", PortSide::Right)];
        let mut target = node("target", 600.0, 0.0, 100.0, 50.0);
        target.ports = vec![port("in", PortSide::Left)];
        let incoming_edge = edge("incoming", ("incoming", "out"), ("source", "in"));
        let outgoing_edge = edge("outgoing", ("source", "out"), ("target", "in"));
        let outgoing_id = outgoing_edge.id.clone();
        let target_id = target.id.clone();
        let mut data = GraphData::new(
            vec![incoming, source, target],
            vec![incoming_edge, outgoing_edge],
        );
        assert!(data.set_node_measured_size(&target_id, Size::new(140.0, 80.0)));
        let geometry = data.edge_geometry(&outgoing_id).expect("outgoing geometry");
        assert_eq!(geometry.points.first().map(|point| point.y), Some(25.0));
        assert_eq!(geometry.points.get(1).map(|point| point.y), Some(25.0));
    }

    fn hub_graph() -> (Vec<GraphNode>, Vec<GraphEdge>) {
        let mut hub = node("hub", 0.0, 0.0, 100.0, 50.0);
        hub.ports = vec![port("out", PortSide::Right)];
        let mut nodes = vec![hub];
        let mut edges = Vec::new();
        for (id, y) in [("low", 400.0), ("high", -400.0), ("middle", 10.0)] {
            let mut target = node(id, 300.0, y, 100.0, 50.0);
            target.ports = vec![port("in", PortSide::Left)];
            nodes.push(target);
            edges.push(edge(id, ("hub", "out"), (id, "in")));
        }
        (nodes, edges)
    }

    fn start_heights<const COUNT: usize>(data: &GraphData, ids: [&str; COUNT]) -> [f32; COUNT] {
        ids.map(|id| {
            data.edge_geometry(&EdgeId::new(id))
                .expect("edge geometry")
                .from
                .y
        })
    }

    #[test]
    fn edges_on_one_port_spread_in_target_order() {
        let (nodes, edges) = hub_graph();
        let mut data = GraphData::new(nodes, edges);
        assert_eq!(
            start_heights(&data, ["high", "middle", "low"]),
            [21.0, 25.0, 29.0]
        );

        let move_low_to_the_top = GraphDelta {
            update_nodes: vec![NodePatch {
                id: NodeId::new("low"),
                position: Some(Point::new(300.0, -800.0)),
                ..NodePatch::default()
            }],
            ..GraphDelta::default()
        };
        assert!(data.apply_delta(move_low_to_the_top).is_ok());
        assert_eq!(
            start_heights(&data, ["low", "high", "middle"]),
            [21.0, 25.0, 29.0]
        );

        let remove_high = GraphDelta {
            remove_edges: vec![EdgeId::new("high")],
            ..GraphDelta::default()
        };
        assert!(data.apply_delta(remove_high).is_ok());
        assert_eq!(start_heights(&data, ["low", "middle"]), [23.0, 27.0]);
        assert_eq!(
            data.nearest_port(Point::new(100.0, 25.0), 1.0, None)
                .map(|hit| hit.position),
            Some(Point::new(100.0, 25.0))
        );
    }

    #[test]
    fn edges_entering_one_port_spread_in_source_order() {
        let mut sink = node("sink", 600.0, 0.0, 100.0, 50.0);
        sink.ports = vec![port("in", PortSide::Left)];
        let mut nodes = vec![sink];
        let mut edges = Vec::new();
        for (id, y) in [("low", 300.0), ("high", -300.0)] {
            let mut source = node(id, 0.0, y, 100.0, 50.0);
            source.ports = vec![port("out", PortSide::Right)];
            nodes.push(source);
            edges.push(edge(id, (id, "out"), ("sink", "in")));
        }
        let data = GraphData::new(nodes, edges);
        let end = |id: &str| {
            data.edge_geometry(&EdgeId::new(id))
                .expect("edge geometry")
                .to
                .y
        };
        assert_eq!((end("high"), end("low")), (23.0, 27.0));
    }

    #[test]
    fn column_and_backward_links_report_their_real_sides() {
        let mut source = node("source", 600.0, 0.0, 100.0, 60.0);
        source.ports = vec![port("out", PortSide::Right)];
        let mut below = node("below", 620.0, 200.0, 100.0, 60.0);
        below.ports = vec![port("in", PortSide::Left)];
        let mut behind = node("behind", 0.0, 0.0, 100.0, 60.0);
        behind.ports = vec![port("in", PortSide::Left)];
        let data = GraphData::new(
            vec![source, below, behind],
            vec![
                edge("down", ("source", "out"), ("below", "in")),
                edge("back", ("source", "out"), ("behind", "in")),
            ],
        );
        let sides = |id: &str| {
            let geometry = data.edge_geometry(&EdgeId::new(id)).expect("edge geometry");
            (geometry.from_side, geometry.to_side)
        };
        assert_eq!(sides("down"), (PortSide::Bottom, PortSide::Top));
        assert_eq!(sides("back"), (PortSide::Left, PortSide::Right));
        assert_eq!(
            data.edge_at(Point::new(660.0, 130.0), 4.0),
            Some(EdgeId::new("down"))
        );
        assert_eq!(
            data.edge_at(Point::new(350.0, 25.0), 4.0),
            Some(EdgeId::new("back"))
        );
    }

    #[test]
    fn opposite_directions_on_one_side_keep_apart() {
        let card = |id: &str, x: f32, y: f32| {
            let mut card = node(id, x, y, 200.0, 71.0);
            card.ports = vec![port("in", PortSide::Left), port("out", PortSide::Right)];
            card
        };
        let data = GraphData::new(
            vec![
                card("first", 0.0, 0.0),
                card("bridge", 0.0, 167.0),
                card("shot", 400.0, 0.0),
                card("next", 400.0, 167.0),
            ],
            vec![
                edge("into-shot", ("first", "out"), ("shot", "in")),
                edge("back", ("shot", "out"), ("bridge", "in")),
                edge("into-next", ("bridge", "out"), ("next", "in")),
            ],
        );
        let ends = |id: &str| {
            let geometry = data.edge_geometry(&EdgeId::new(id)).expect("edge geometry");
            (geometry.from.y, geometry.to.y)
        };
        let port_y = 25.0;
        assert_eq!(ends("into-shot").1, port_y);
        assert_eq!(ends("back"), (port_y + 16.0, port_y + 167.0 - 16.0));
        assert_eq!(ends("into-next").0, port_y + 167.0);
    }

    #[test]
    fn indexed_reroute_matches_a_full_scan_on_random_graphs() {
        let mut state = 0x9e37_79b9_u64;
        let mut random = move |limit: u64| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state % limit
        };
        for _ in 0..8 {
            let mut nodes: Vec<GraphNode> = (0..40)
                .map(|index| {
                    let mut card = node(
                        &format!("n{index}"),
                        random(3000) as f32,
                        random(2000) as f32,
                        120.0 + random(160) as f32,
                        60.0 + random(240) as f32,
                    );
                    card.ports = vec![port("in", PortSide::Left), port("out", PortSide::Right)];
                    card
                })
                .collect();
            let edges: Vec<GraphEdge> = (0..70)
                .map(|index| {
                    let from = format!("n{}", random(40));
                    let to = format!("n{}", random(40));
                    edge(&format!("e{index}"), (from.as_str(), "out"), (to.as_str(), "in"))
                })
                .collect();
            let mut data = GraphData::new(nodes.clone(), edges.clone());
            for _ in 0..12 {
                let moved = random(40) as usize;
                let position = Point::new(random(3000) as f32, random(2000) as f32);
                let previous = Rect::new(nodes[moved].position, nodes[moved].size.expect("size"));
                let current = Rect::new(position, previous.size);
                nodes[moved].position = position;

                let areas = [previous, current];
                let found: BTreeSet<usize> =
                    data.edges_affected_by_cards(&areas).into_iter().collect();
                let scanned: BTreeSet<usize> = data
                    .edges
                    .iter()
                    .enumerate()
                    .filter(|(_, record)| {
                        record
                            .as_ref()
                            .and_then(|record| record.geometry.as_ref())
                            .and_then(|geometry| geometry.obstacle_area)
                            .is_some_and(|reach| areas.iter().any(|area| reach.intersects(area)))
                    })
                    .map(|(slot, _)| slot)
                    .collect();
                assert_eq!(found, scanned);

                let delta = GraphDelta {
                    update_nodes: vec![NodePatch {
                        id: nodes[moved].id.clone(),
                        position: Some(position),
                        ..NodePatch::default()
                    }],
                    ..GraphDelta::default()
                };
                assert!(data.apply_delta(delta).is_ok());
                let rebuilt = GraphData::new(nodes.clone(), edges.clone());
                for edge in &edges {
                    assert_eq!(
                        data.edge_geometry(&edge.id),
                        rebuilt.edge_geometry(&edge.id)
                    );
                }
            }
        }
    }

    #[test]
    fn edge_geometry_shares_arc_and_tracks_version() {
        let mut a = node("a", 0.0, 0.0, 100.0, 50.0);
        a.ports = vec![port("out", PortSide::Right)];
        let mut b = node("b", 300.0, 0.0, 100.0, 50.0);
        b.ports = vec![port("in", PortSide::Left)];
        let graph_edge = edge("e", ("a", "out"), ("b", "in"));
        let edge_id = graph_edge.id.clone();
        let mut data = GraphData::new(vec![a.clone(), b.clone()], vec![graph_edge.clone()]);
        assert_eq!(data.version(), 0);
        let first = data.edge_geometry(&edge_id).expect("first geometry");
        let second = data.edge_geometry(&edge_id).expect("second geometry");
        assert!(Arc::ptr_eq(&first, &second));

        data.replace(vec![a.clone(), b.clone()], vec![graph_edge.clone()]);
        assert_eq!(data.version(), 0);

        a.position = Point::new(0.0, 100.0);
        data.replace(vec![a.clone(), b.clone()], vec![graph_edge.clone()]);
        assert_eq!(data.version(), 1);

        let far = node("far", 0.0, 2000.0, 100.0, 50.0);
        let mut data2 = GraphData::new(
            vec![a.clone(), b.clone(), far.clone()],
            vec![graph_edge.clone()],
        );
        let initial_arc = data2.edge_geometry(&edge_id).expect("initial far geometry");
        let mut far_moved = far;
        far_moved.position = Point::new(50.0, 2200.0);
        data2.replace(vec![a, b, far_moved], vec![graph_edge]);
        let after_far_arc = data2.edge_geometry(&edge_id).expect("after far geometry");
        assert!(Arc::ptr_eq(&initial_arc, &after_far_arc));
    }

    #[test]
    fn apply_delta_updates_geometry_appearance_and_rejects_stale_slot_generation() {
        let mut source = node("a", 0.0, 0.0, 100.0, 50.0);
        source.ports = vec![port("out", PortSide::Right)];
        let mut target = node("b", 300.0, 0.0, 100.0, 50.0);
        target.ports = vec![port("in", PortSide::Left)];
        let connection = edge("e", ("a", "out"), ("b", "in"));
        let mut data = GraphData::new(vec![source.clone(), target.clone()], vec![connection]);

        let generation_a_initial = data.node_slot_generation(&source.id).expect("gen a");
        let geometry_before = data.geometry_version();
        let appearance_before = data.appearance_version();

        let move_delta = GraphDelta {
            expected_version: Some(data.version()),
            update_nodes: vec![NodePatch {
                id: source.id.clone(),
                position: Some(Point::new(0.0, 120.0)),
                ..NodePatch::default()
            }],
            ..GraphDelta::default()
        };
        let move_result = data.apply_delta(move_delta).expect("move delta");
        assert!(move_result.geometry_changed);
        assert!(!move_result.appearance_changed);
        assert_eq!(data.geometry_version(), geometry_before + 1);
        assert_eq!(data.appearance_version(), appearance_before);
        assert_eq!(
            data.edge_geometry(&EdgeId::new("e"))
                .map(|geometry| geometry.from),
            Some(Point::new(100.0, 145.0))
        );

        let label_delta = GraphDelta {
            expected_version: Some(data.version()),
            update_edges: vec![EdgePatch {
                id: EdgeId::new("e"),
                label: Some(Some("step".to_string())),
                ..EdgePatch::default()
            }],
            ..GraphDelta::default()
        };
        let label_result = data.apply_delta(label_delta).expect("label delta");
        assert!(!label_result.geometry_changed);
        assert!(label_result.appearance_changed);
        assert_eq!(data.geometry_version(), geometry_before + 1);
        assert_eq!(data.appearance_version(), appearance_before + 1);

        let remove_and_reinsert = GraphDelta {
            remove_nodes: vec![source.id.clone()],
            upsert_nodes: vec![source.clone()],
            ..GraphDelta::default()
        };
        data.apply_delta(remove_and_reinsert)
            .expect("reinsert delta");
        let generation_a_reused = data.node_slot_generation(&source.id).expect("gen a reused");
        assert!(generation_a_reused > generation_a_initial);
        assert!(!data.set_node_measured_size_for_generation(
            &source.id,
            generation_a_initial,
            Size::new(250.0, 90.0),
        ));
        assert!(data.set_node_measured_size_for_generation(
            &source.id,
            generation_a_reused,
            Size::new(250.0, 90.0),
        ));
        assert_eq!(
            data.node(&source.id).and_then(|item| item.size),
            Some(Size::new(250.0, 90.0))
        );

        let mismatch = data.apply_delta(GraphDelta {
            expected_version: Some(0),
            ..GraphDelta::default()
        });
        assert_eq!(
            mismatch,
            Err(GraphDeltaError::VersionMismatch {
                expected: 0,
                actual: data.version(),
            })
        );
    }

    #[test]
    fn root_bounds_matches_content_bounds_for_empty_and_unmeasured_nodes() {
        let empty = GraphData::new(Vec::new(), Vec::new());
        assert_eq!(empty.content_bounds(None), None);

        let mut unmeasured = node("u", 40.0, 60.0, 0.0, 0.0);
        unmeasured.size = None;
        let measured = node("m", 200.0, 100.0, 80.0, 50.0);
        let data = GraphData::new(vec![unmeasured, measured], Vec::new());
        assert_eq!(
            data.content_bounds(None),
            Some(Rect::new(Point::new(40.0, 60.0), Size::new(240.0, 90.0)))
        );
    }

    #[test]
    fn far_zoom_edge_hit_geometry_matches_displayed_simplified_path() {
        let mut source = node("a", 0.0, 0.0, 100.0, 50.0);
        source.ports = vec![port("out", PortSide::Right)];
        let mut target = node("b", 300.0, 200.0, 100.0, 50.0);
        target.ports = vec![port("in", PortSide::Left)];
        let graph_edge = edge("e", ("a", "out"), ("b", "in"));
        let data = GraphData::new(vec![source, target], vec![graph_edge]);

        let elbow_point = Point::new(200.0, 25.0);
        assert_eq!(
            data.edge_at_with_detail(
                elbow_point,
                3.0,
                |_| EdgeHitDetail::OrthogonalFast,
                |_| true
            ),
            Some(EdgeId::new("e"))
        );
        assert_eq!(
            data.edge_at_with_detail(elbow_point, 3.0, |_| EdgeHitDetail::Full, |_| true),
            None
        );

        let chord_midpoint = Point::new(200.0, 125.0);
        assert_eq!(
            data.edge_at_with_detail(
                chord_midpoint,
                2.0,
                |_| EdgeHitDetail::SimplifiedBezier,
                |_| true
            ),
            Some(EdgeId::new("e"))
        );
    }

    #[test]
    fn delta_reroutes_crossing_obstacle_and_dim_patch_skips_geometry_bump() {
        let mut source = node("a", 0.0, 0.0, 100.0, 60.0);
        source.ports = vec![port("out", PortSide::Right)];
        let mut target = node("b", 600.0, 0.0, 100.0, 60.0);
        target.ports = vec![port("in", PortSide::Left)];
        let obstacle = node("obstacle", 300.0, 800.0, 100.0, 60.0);
        let mut data = GraphData::new(
            vec![source, target, obstacle],
            vec![edge("e", ("a", "out"), ("b", "in"))],
        );
        let direct = data
            .edge_geometry(&EdgeId::new("e"))
            .expect("baseline geometry");
        assert_eq!(direct.points.len(), 4);

        let mut move_obstacle = GraphDelta::default();
        move_obstacle.update_nodes.push(NodePatch {
            id: NodeId::new("obstacle"),
            position: Some(Point::new(300.0, 0.0)),
            size: None,
            size_is_provisional: None,
            content_size: None,
            ports: None,
            layer: None,
            draggable: None,
            resizable: None,
            fixed_size: None,
            appearance_dirty: false,
        });
        assert!(data.apply_delta(move_obstacle).is_ok());
        let rerouted = data
            .edge_geometry(&EdgeId::new("e"))
            .expect("rerouted geometry");
        assert!(
            rerouted.points.len() > 4,
            "moving an obstacle into the corridor should reroute the crossing edge"
        );

        let geometry_before = data.geometry_version();
        let appearance_before = data.appearance_version();
        let mut dim_patch = GraphDelta::default();
        dim_patch.update_edges.push(EdgePatch {
            id: EdgeId::new("e"),
            from: None,
            to: None,
            style: None,
            label: None,
            quiet: Some(true),
            dimming: Some(0.5),
            appearance_dirty: false,
        });
        assert!(data.apply_delta(dim_patch).is_ok());
        assert_eq!(data.geometry_version(), geometry_before);
        assert!(data.appearance_version() > appearance_before);
        let dimmed = data.edge(&EdgeId::new("e")).expect("edge");
        assert!(dimmed.quiet);
        assert_eq!(dimmed.dimming, 0.5);
    }

    #[test]
    fn edge_at_with_detail_returns_none_for_non_finite_point() {
        let mut source = node("a", 0.0, 0.0, 100.0, 60.0);
        source.ports = vec![port("out", PortSide::Right)];
        let mut target = node("b", 200.0, 0.0, 100.0, 60.0);
        target.ports = vec![port("in", PortSide::Left)];
        let data = GraphData::new(
            vec![source, target],
            vec![edge("e", ("a", "out"), ("b", "in"))],
        );
        assert_eq!(
            data.edge_at_with_detail(
                Point::new(f32::NAN, 30.0),
                10.0,
                |_| EdgeHitDetail::Full,
                |_| true,
            ),
            None
        );
        assert_eq!(
            data.edge_at_with_detail(
                Point::new(150.0, f32::INFINITY),
                10.0,
                |_| EdgeHitDetail::Full,
                |_| true,
            ),
            None
        );
    }
}
