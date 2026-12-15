use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tracing::debug;
use tracing::trace;
use tracing::warn;

use crate::contracts::{
    EdgeId, EdgeStyle, GraphEdge, GraphNode, GraphPort, NodeId, Point, PortId, PortRef, PortSide,
    Rect, Selection, Size,
};
use crate::edge_path::EdgeGeometry;
use crate::edge_path::EdgeHitDetail;
use crate::edge_path::FORWARD_SPAN_MIN_FOR_ARCH;
use crate::edge_path::OBSTACLE_BAND_PADDING;
use crate::edge_path::OBSTACLE_SPAN_INSET;
use crate::edge_path::port_anchor;
use crate::spatial::MarqueeRule;
use crate::spatial::PortGrid;
use crate::spatial::PortHit;
use crate::spatial::SpatialIndex;
use crate::spatial::marquee_selects;

const REPLACE_BUDGET: Duration = Duration::from_millis(16);
const GROUP_CONTENT_FALLBACK_HEIGHT: f32 = 32.0;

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
    pub dim_when_inactive: Option<bool>,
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
    outgoing_slot: usize,
}

struct FilteredInput {
    nodes: Vec<GraphNode>,
    edges: Vec<GraphEdge>,
    ignored: Vec<(InvalidReason, usize)>,
}

pub struct GraphData {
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
        let mut outgoing_slots: HashMap<NodeId, usize> = HashMap::with_capacity(data.nodes.len());
        for (sequence, edge) in filtered.edges.into_iter().enumerate() {
            let sequence = sequence as u32;
            let outgoing_slot = outgoing_slots.get(&edge.from.node).copied().unwrap_or(0);
            outgoing_slots.insert(edge.from.node.clone(), outgoing_slot + 1);
            let geometry = data.compute_geometry_with_slot(&edge, outgoing_slot);
            if geometry.is_some() {
                trace!("edge geometry computed");
            }
            if let Some(geometry) = &geometry {
                data.edge_index
                    .insert(edge.id.clone(), geometry.bounds, sequence);
            }
            let slot = data.allocate_edge_slot();
            data.edge_indices.insert(edge.id.clone(), slot);
            data.add_edge_adjacency(&edge);
            if let Some(target_slot) = data.edges.get_mut(slot) {
                *target_slot = Some(EdgeRecord {
                    edge,
                    sequence,
                    geometry,
                    outgoing_slot,
                });
            }
            data.next_edge_sequence = data.next_edge_sequence.max(sequence.saturating_add(1));
        }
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

        let mut dirty_nodes = HashSet::new();
        let mut dirty_rects: Vec<Rect> = Vec::new();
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
                            dirty_nodes.insert(id.clone());
                        }
                        if node_geometry_changed || layer_changed {
                            dirty_rects.push(old.rect);
                            dirty_rects.push(rect);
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
                    dirty_nodes.insert(id.clone());
                    dirty_rects.push(rect);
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
            dirty_rects.push(record.rect);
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
        let mut changed_edges = 0usize;
        let mut new_edge_indices = HashMap::with_capacity(filtered.edges.len());
        let mut max_edge_sequence = 0u32;
        let dirty_union = dirty_rects
            .iter()
            .copied()
            .reduce(|acc, rect| acc.union(&rect));
        let mut outgoing_slots: HashMap<NodeId, usize> =
            HashMap::with_capacity(self.node_indices.len());

        for (sequence, edge) in filtered.edges.into_iter().enumerate() {
            let sequence = sequence as u32;
            max_edge_sequence = max_edge_sequence.max(sequence.saturating_add(1));
            let outgoing_slot = outgoing_slots.get(&edge.from.node).copied().unwrap_or(0);
            outgoing_slots.insert(edge.from.node.clone(), outgoing_slot + 1);
            let endpoint_dirty =
                dirty_nodes.contains(&edge.from.node) || dirty_nodes.contains(&edge.to.node);
            let id = edge.id.clone();
            match old_edges.remove(&id) {
                Some((slot, old)) => {
                    let structural_same = !endpoint_dirty
                        && old.edge.from == edge.from
                        && old.edge.to == edge.to
                        && old.edge.style == edge.style;
                    let appearance_diff = old.edge.label != edge.label
                        || old.edge.dim_when_inactive != edge.dim_when_inactive;
                    let spans_dirty = structural_same
                        && dirty_union.is_some()
                        && old.geometry.as_ref().is_some_and(|geom| {
                            edge.style != EdgeStyle::Polyline
                                && geom.from_side == PortSide::Right
                                && geom.to_side == PortSide::Left
                                && corridor_band(geom.from, geom.to).is_some_and(|band| {
                                    dirty_union.is_some_and(|union| union.intersects(&band))
                                        && (dirty_rects.len() > 16
                                            || dirty_rects
                                                .iter()
                                                .any(|rect| rect.intersects(&band)))
                                })
                        });
                    let (geometry, rebuilt, sequence_changed) =
                        if structural_same && old.outgoing_slot == outgoing_slot && !spans_dirty {
                            (old.geometry, false, old.sequence != sequence)
                        } else if structural_same {
                            let geometry = self.compute_geometry_with_slot(&edge, outgoing_slot);
                            if geometry.is_some() {
                                trace!("edge geometry computed");
                            }
                            let geom_changed = geometry != old.geometry;
                            (
                                geometry,
                                geom_changed,
                                old.sequence != sequence || geom_changed,
                            )
                        } else {
                            let geometry = self.compute_geometry_with_slot(&edge, outgoing_slot);
                            if geometry.is_some() {
                                trace!("edge geometry computed");
                            }
                            (geometry, true, true)
                        };
                    let mut edge_changed = false;
                    if rebuilt || sequence_changed {
                        match &geometry {
                            Some(geometry) => {
                                self.edge_index.update(&id, geometry.bounds, sequence);
                            }
                            None => self.edge_index.remove(&id),
                        }
                        geometry_changed = true;
                        edge_changed = true;
                    }
                    if appearance_diff || old.edge.style != edge.style {
                        appearance_changed = true;
                        edge_changed = true;
                    }
                    if edge_changed {
                        changed_edges += 1;
                    }
                    self.add_edge_adjacency(&edge);
                    if let Some(target_slot) = self.edges.get_mut(slot) {
                        *target_slot = Some(EdgeRecord {
                            edge,
                            sequence,
                            geometry,
                            outgoing_slot,
                        });
                    }
                    new_edge_indices.insert(id, slot);
                }
                None => {
                    let geometry = self.compute_geometry_with_slot(&edge, outgoing_slot);
                    if geometry.is_some() {
                        trace!("edge geometry computed");
                    }
                    if let Some(geometry) = &geometry {
                        self.edge_index
                            .insert(id.clone(), geometry.bounds, sequence);
                    }
                    self.add_edge_adjacency(&edge);
                    let slot = self.allocate_edge_slot();
                    if let Some(target_slot) = self.edges.get_mut(slot) {
                        *target_slot = Some(EdgeRecord {
                            edge,
                            sequence,
                            geometry,
                            outgoing_slot,
                        });
                    }
                    new_edge_indices.insert(id, slot);
                    geometry_changed = true;
                    appearance_changed = true;
                    changed_edges += 1;
                }
            }
        }
        let removed_edges = old_edges.len();
        if removed_edges > 0 {
            geometry_changed = true;
            appearance_changed = true;
        }
        for (id, (slot, _)) in old_edges {
            self.edge_index.remove(&id);
            self.free_edge_slot(slot);
        }
        self.edge_indices = new_edge_indices;
        self.next_edge_sequence = self.next_edge_sequence.max(max_edge_sequence);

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
        let mut dirty_geometry_nodes: HashSet<NodeId> = HashSet::new();
        let mut dirty_rects: Vec<Rect> = Vec::new();
        let mut dirty_outgoing_sources: HashSet<NodeId> = HashSet::new();
        let mut overlap_changes: Vec<(NodeId, Rect, Rect)> = Vec::new();
        let mut removed_neighbors: HashSet<NodeId> = HashSet::new();

        for edge_id in delta.remove_edges {
            let source_node = self.edge(&edge_id).map(|edge| edge.from.node.clone());
            if self.remove_edge_by_id(&edge_id) {
                if let Some(source_node) = source_node {
                    dirty_outgoing_sources.insert(source_node);
                }
                geometry_changed = true;
                appearance_changed = true;
            }
        }

        for node_id in delta.remove_nodes {
            if let Some(incident_edges) = self.edges_of_node.get(&node_id) {
                for edge_id in incident_edges {
                    if let Some(edge) = self.edge(edge_id)
                        && edge.from.node != node_id
                    {
                        dirty_outgoing_sources.insert(edge.from.node.clone());
                    }
                }
            }
            if let Some(previous_rect) = self.remove_node_by_id(&node_id) {
                dirty_rects.push(previous_rect);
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
                        dirty_rects.push(previous_rect);
                        dirty_rects.push(rect);
                    }
                    if node_geometry_changed {
                        self.node_index.update(&id, rect, sequence);
                        if let Some(Some(updated)) = self.nodes.get(slot) {
                            Self::set_ports(&mut self.port_grid, &updated.node, sequence);
                        }
                        dirty_geometry_nodes.insert(id.clone());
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
                dirty_rects.push(rect);
                overlap_changes.push((id.clone(), rect, rect));
                dirty_geometry_nodes.insert(id);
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
                dirty_rects.push(previous_rect);
                dirty_rects.push(current_rect);
            }
            if node_geometry_changed {
                self.node_index.update(&patch.id, current_rect, sequence);
                if let Some(Some(updated)) = self.nodes.get(slot) {
                    Self::set_ports(&mut self.port_grid, &updated.node, sequence);
                }
                dirty_geometry_nodes.insert(patch.id.clone());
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

        if !dirty_geometry_nodes.is_empty() {
            let mut affected_edges: HashSet<EdgeId> = HashSet::new();
            for node_id in &dirty_geometry_nodes {
                if let Some(edge_ids) = self.edges_of_node.get(node_id) {
                    affected_edges.extend(edge_ids.iter().cloned());
                }
            }
            let mut dangling_edges = Vec::new();
            for edge_id in affected_edges {
                let Some(&edge_slot) = self.edge_indices.get(&edge_id) else {
                    continue;
                };
                let Some(Some(edge_record)) = self.edges.get(edge_slot) else {
                    continue;
                };
                if !self.edge_endpoints_valid(&edge_record.edge) {
                    dangling_edges.push(edge_id);
                    continue;
                }
                let geometry =
                    self.compute_geometry_with_slot(&edge_record.edge, edge_record.outgoing_slot);
                let sequence = edge_record.sequence;
                match &geometry {
                    Some(geometry) => self.edge_index.update(&edge_id, geometry.bounds, sequence),
                    None => self.edge_index.remove(&edge_id),
                }
                if let Some(Some(record)) = self.edges.get_mut(edge_slot) {
                    record.geometry = geometry;
                }
            }
            for edge_id in dangling_edges {
                let source_node = self.edge(&edge_id).map(|edge| edge.from.node.clone());
                if self.remove_edge_by_id(&edge_id) {
                    if let Some(source_node) = source_node {
                        dirty_outgoing_sources.insert(source_node);
                    }
                    geometry_changed = true;
                    appearance_changed = true;
                }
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
                    || existing.edge.dim_when_inactive != edge.dim_when_inactive;
                let source_changed = existing.edge.from.node != edge.from.node;
                let previous_edge = existing.edge.clone();
                let sequence = existing.sequence;
                let outgoing_slot = existing.outgoing_slot;
                if endpoints_or_style_changed {
                    self.remove_edge_adjacency(&previous_edge);
                    self.add_edge_adjacency(&edge);
                    if source_changed {
                        dirty_outgoing_sources.insert(previous_edge.from.node.clone());
                        dirty_outgoing_sources.insert(edge.from.node.clone());
                    }
                    let geometry = self.compute_geometry_with_slot(&edge, outgoing_slot);
                    match &geometry {
                        Some(geometry) => self.edge_index.update(&id, geometry.bounds, sequence),
                        None => self.edge_index.remove(&id),
                    }
                    let style_changed = previous_edge.style != edge.style;
                    if let Some(Some(record)) = self.edges.get_mut(slot) {
                        record.edge = edge;
                        record.geometry = geometry;
                    }
                    geometry_changed = true;
                    if appearance_diff || style_changed {
                        appearance_changed = true;
                    }
                } else if appearance_diff {
                    if let Some(Some(record)) = self.edges.get_mut(slot) {
                        record.edge.label = edge.label;
                        record.edge.dim_when_inactive = edge.dim_when_inactive;
                    }
                    appearance_changed = true;
                }
            } else {
                let sequence = self.next_edge_sequence;
                self.next_edge_sequence = self.next_edge_sequence.saturating_add(1);
                let outgoing_slot = self.count_outgoing_edges(&edge.from.node);
                dirty_outgoing_sources.insert(edge.from.node.clone());
                let geometry = self.compute_geometry_with_slot(&edge, outgoing_slot);
                if let Some(geometry) = &geometry {
                    self.edge_index
                        .insert(id.clone(), geometry.bounds, sequence);
                }
                self.add_edge_adjacency(&edge);
                let slot = self.allocate_edge_slot();
                if let Some(target_slot) = self.edges.get_mut(slot) {
                    *target_slot = Some(EdgeRecord {
                        edge,
                        sequence,
                        geometry,
                        outgoing_slot,
                    });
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
            if let Some(dim_when_inactive) = patch.dim_when_inactive {
                candidate.dim_when_inactive = dim_when_inactive;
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
                || existing.edge.dim_when_inactive != candidate.dim_when_inactive;
            let style_changed = existing.edge.style != candidate.style;
            let source_changed = existing.edge.from.node != candidate.from.node;
            let previous_edge = existing.edge.clone();
            let sequence = existing.sequence;
            let outgoing_slot = existing.outgoing_slot;
            if endpoints_or_style_changed {
                self.remove_edge_adjacency(&previous_edge);
                self.add_edge_adjacency(&candidate);
                if source_changed {
                    dirty_outgoing_sources.insert(previous_edge.from.node.clone());
                    dirty_outgoing_sources.insert(candidate.from.node.clone());
                }
                let geometry = self.compute_geometry_with_slot(&candidate, outgoing_slot);
                match &geometry {
                    Some(geometry) => self.edge_index.update(&patch.id, geometry.bounds, sequence),
                    None => self.edge_index.remove(&patch.id),
                }
                if let Some(Some(record)) = self.edges.get_mut(slot) {
                    record.edge = candidate;
                    record.geometry = geometry;
                }
                geometry_changed = true;
                if appearance_diff || style_changed {
                    appearance_changed = true;
                }
            } else if appearance_diff {
                if let Some(Some(record)) = self.edges.get_mut(slot) {
                    record.edge.label = candidate.label;
                    record.edge.dim_when_inactive = candidate.dim_when_inactive;
                }
                appearance_changed = true;
            }
        }

        if !dirty_outgoing_sources.is_empty()
            && self.refresh_outgoing_slots(&dirty_outgoing_sources)
        {
            geometry_changed = true;
        }
        if !dirty_rects.is_empty() && self.reroute_crossing_edges(&dirty_rects) {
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
        for edge_id in self.edges_of_node.get(id).into_iter().flatten() {
            let Some(&edge_index) = self.edge_indices.get(edge_id) else {
                continue;
            };
            let Some(outgoing_slot) = self
                .edges
                .get(edge_index)
                .and_then(Option::as_ref)
                .map(|record| record.outgoing_slot)
            else {
                continue;
            };
            let Some(geometry) = self
                .edges
                .get(edge_index)
                .and_then(Option::as_ref)
                .and_then(|record| self.compute_geometry_with_slot(&record.edge, outgoing_slot))
            else {
                continue;
            };
            if let Some(Some(record)) = self.edges.get_mut(edge_index) {
                self.edge_index
                    .update(edge_id, geometry.bounds, record.sequence);
                record.geometry = Some(geometry);
            }
        }
        self.reroute_crossing_edges(&[previous, current]);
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
                    record.rect.size.height.min(GROUP_CONTENT_FALLBACK_HEIGHT),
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

    fn compute_geometry_with_slot(
        &self,
        edge: &GraphEdge,
        outgoing_slot: usize,
    ) -> Option<Arc<EdgeGeometry>> {
        let from_record = self.node_record(&edge.from.node)?;
        let from_port = from_record
            .node
            .ports
            .iter()
            .find(|port| port.id == edge.from.port)?;
        let from_size = from_record.node.size?;
        let to_record = self.node_record(&edge.to.node)?;
        let to_port = to_record
            .node
            .ports
            .iter()
            .find(|port| port.id == edge.to.port)?;
        let to_size = to_record.node.size?;
        Some(Arc::new(self.route_geometry(
            edge,
            port_anchor(from_record.node.position, from_size, from_port),
            from_port.side,
            port_anchor(to_record.node.position, to_size, to_port),
            to_port.side,
            from_record.rect,
            to_record.rect,
            outgoing_slot,
        )))
    }

    pub(crate) fn preview_edge_geometry(
        &self,
        edge: &GraphEdge,
        from_position: Point,
        from_size: Size,
        to_position: Point,
        to_size: Size,
    ) -> Option<Arc<EdgeGeometry>> {
        let from_record = self.node_record(&edge.from.node)?;
        let from_port = from_record
            .node
            .ports
            .iter()
            .find(|port| port.id == edge.from.port)?;
        let to_record = self.node_record(&edge.to.node)?;
        let to_port = to_record
            .node
            .ports
            .iter()
            .find(|port| port.id == edge.to.port)?;
        let outgoing_slot = self
            .edge_record(&edge.id)
            .map_or(0, |record| record.outgoing_slot);
        Some(Arc::new(self.route_geometry(
            edge,
            port_anchor(from_position, from_size, from_port),
            from_port.side,
            port_anchor(to_position, to_size, to_port),
            to_port.side,
            Rect::new(from_position, from_size),
            Rect::new(to_position, to_size),
            outgoing_slot,
        )))
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "routed geometry combines endpoint anchors, sides, rectangles, and a lane slot"
    )]
    fn route_geometry(
        &self,
        edge: &GraphEdge,
        from_anchor: Point,
        from_side: PortSide,
        to_anchor: Point,
        to_side: PortSide,
        from_rect: Rect,
        to_rect: Rect,
        outgoing_slot: usize,
    ) -> EdgeGeometry {
        if edge.style != EdgeStyle::Polyline
            && from_side == PortSide::Right
            && to_side == PortSide::Left
            && let Some(band) = corridor_band(from_anchor, to_anchor)
        {
            let mut obstacles = Vec::new();
            for candidate_id in self.node_index.query_unordered(band) {
                if candidate_id == edge.from.node || candidate_id == edge.to.node {
                    continue;
                }
                if let Some(candidate) = self.node_record(&candidate_id)
                    && candidate.node.layer >= 0
                {
                    obstacles.push(candidate.rect);
                }
            }
            let lane_offset = ((outgoing_slot % 6) as f32) * 8.0;
            return EdgeGeometry::compute_routed(
                edge.style,
                from_anchor,
                from_side,
                to_anchor,
                to_side,
                Some(from_rect),
                Some(to_rect),
                &obstacles,
                lane_offset,
            );
        }
        EdgeGeometry::compute_between(
            edge.style,
            from_anchor,
            from_side,
            to_anchor,
            to_side,
            Some(from_rect),
            Some(to_rect),
        )
    }

    fn node_record(&self, id: &NodeId) -> Option<&NodeRecord> {
        self.node_indices
            .get(id)
            .and_then(|index| self.nodes.get(*index))
            .and_then(Option::as_ref)
    }

    fn count_outgoing_edges(&self, source_node: &NodeId) -> usize {
        self.edges_of_node
            .get(source_node)
            .into_iter()
            .flatten()
            .filter(|edge_id| {
                self.edge_record(edge_id)
                    .is_some_and(|record| record.edge.from.node == *source_node)
            })
            .count()
    }

    fn refresh_outgoing_slots(&mut self, sources: &HashSet<NodeId>) -> bool {
        let mut changed = false;
        for source in sources {
            let mut outgoing: Vec<(u32, usize)> = self
                .edges_of_node
                .get(source)
                .into_iter()
                .flatten()
                .filter_map(|edge_id| {
                    let &slot = self.edge_indices.get(edge_id)?;
                    let record = self.edges.get(slot).and_then(Option::as_ref)?;
                    (record.edge.from.node == *source).then_some((record.sequence, slot))
                })
                .collect();
            outgoing.sort_unstable_by_key(|(sequence, _)| *sequence);
            for (new_outgoing_slot, (_, edge_slot)) in outgoing.into_iter().enumerate() {
                let Some(record) = self.edges.get(edge_slot).and_then(Option::as_ref) else {
                    continue;
                };
                if record.outgoing_slot == new_outgoing_slot {
                    continue;
                }
                let edge_id = record.edge.id.clone();
                let sequence = record.sequence;
                let geometry = self.compute_geometry_with_slot(&record.edge, new_outgoing_slot);
                let geom_changed = geometry != record.geometry;
                if geom_changed {
                    match &geometry {
                        Some(geometry) => {
                            self.edge_index.update(&edge_id, geometry.bounds, sequence)
                        }
                        None => self.edge_index.remove(&edge_id),
                    }
                    changed = true;
                }
                if let Some(Some(record)) = self.edges.get_mut(edge_slot) {
                    record.outgoing_slot = new_outgoing_slot;
                    record.geometry = geometry;
                }
            }
        }
        changed
    }

    fn reroute_crossing_edges(&mut self, dirty_rects: &[Rect]) -> bool {
        let Some(dirty_union) = dirty_rects
            .iter()
            .copied()
            .reduce(|acc, rect| acc.union(&rect))
        else {
            return false;
        };
        let mut crossing = Vec::new();
        for (edge_index, slot) in self.edges.iter().enumerate() {
            let Some(record) = slot else {
                continue;
            };
            if let Some(geometry) = &record.geometry
                && record.edge.style != EdgeStyle::Polyline
                && geometry.from_side == PortSide::Right
                && geometry.to_side == PortSide::Left
                && corridor_band(geometry.from, geometry.to).is_some_and(|band| {
                    dirty_union.intersects(&band)
                        && (dirty_rects.len() > 16
                            || dirty_rects.iter().any(|rect| rect.intersects(&band)))
                })
            {
                crossing.push(edge_index);
            }
        }
        let mut changed = false;
        for edge_index in crossing {
            let Some((edge_id, sequence, outgoing_slot, old_geometry)) = self
                .edges
                .get(edge_index)
                .and_then(Option::as_ref)
                .map(|record| {
                    (
                        record.edge.id.clone(),
                        record.sequence,
                        record.outgoing_slot,
                        record.geometry.clone(),
                    )
                })
            else {
                continue;
            };
            let Some(geometry) = self
                .edges
                .get(edge_index)
                .and_then(Option::as_ref)
                .and_then(|record| self.compute_geometry_with_slot(&record.edge, outgoing_slot))
            else {
                continue;
            };
            if Some(&geometry) != old_geometry.as_ref() {
                self.edge_index.update(&edge_id, geometry.bounds, sequence);
                if let Some(Some(record)) = self.edges.get_mut(edge_index) {
                    record.geometry = Some(geometry);
                }
                changed = true;
            }
        }
        changed
    }

    fn edge_record(&self, id: &EdgeId) -> Option<&EdgeRecord> {
        self.edge_indices
            .get(id)
            .and_then(|index| self.edges.get(*index))
            .and_then(Option::as_ref)
    }
}

fn corridor_band(from: Point, to: Point) -> Option<Rect> {
    if to.x - from.x <= FORWARD_SPAN_MIN_FOR_ARCH {
        return None;
    }
    Some(Rect::from_corners(
        Point::new(
            from.x + OBSTACLE_SPAN_INSET,
            from.y.min(to.y) - OBSTACLE_BAND_PADDING,
        ),
        Point::new(
            to.x - OBSTACLE_SPAN_INSET,
            from.y.max(to.y) + OBSTACLE_BAND_PADDING,
        ),
    ))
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
    fn group_content_does_not_mark_its_members_or_an_occluding_body() {
        let mut group = node("group", 0.0, 0.0, 1000.0, 500.0);
        group.layer = -1;
        group.content_size = Some(Size::new(1000.0, 30.0));
        let first = node("first", 40.0, 80.0, 200.0, 150.0);
        let second = node("second", 300.0, 80.0, 200.0, 150.0);
        let data = GraphData::new(
            vec![group.clone(), first.clone(), second.clone()],
            Vec::new(),
        );
        assert!(!data.node_overlaps(&group.id));
        assert!(!data.node_overlaps(&first.id));
        assert!(!data.node_overlaps(&second.id));

        let low = node("low", 100.0, 300.0, 200.0, 150.0);
        let high = node("high", 150.0, 350.0, 200.0, 150.0);
        let data = GraphData::new(vec![group.clone(), low.clone(), high.clone()], Vec::new());
        assert!(data.node_overlaps(&low.id));
        assert!(data.node_overlaps(&high.id));
        assert!(!data.node_overlaps(&group.id));

        let header = node("header", 0.0, 0.0, 200.0, 80.0);
        let data = GraphData::new(vec![group.clone(), header.clone()], Vec::new());
        assert!(data.node_overlaps(&group.id));
        assert!(data.node_overlaps(&header.id));

        let mut fallback_group = node("fallback", 0.0, 0.0, 1000.0, 500.0);
        fallback_group.layer = -1;
        let member = node("member", 40.0, 80.0, 200.0, 150.0);
        let data = GraphData::new(vec![fallback_group.clone(), member.clone()], Vec::new());
        assert!(!data.node_overlaps(&fallback_group.id));
        assert!(!data.node_overlaps(&member.id));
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
    fn layer_change_reroutes_crossing_edges() {
        let mut a = node("a", 0.0, 0.0, 100.0, 60.0);
        a.ports = vec![port("out", PortSide::Right)];
        let mut b = node("b", 600.0, 0.0, 100.0, 60.0);
        b.ports = vec![port("in", PortSide::Left)];
        let mut group = node("group", 300.0, 0.0, 100.0, 60.0);
        group.layer = -1;
        let graph_edge = edge("e", ("a", "out"), ("b", "in"));
        let edge_id = graph_edge.id.clone();
        let mut data = GraphData::new(
            vec![a.clone(), b.clone(), group.clone()],
            vec![graph_edge.clone()],
        );
        let direct = data.edge_geometry(&edge_id).expect("direct geometry");
        assert_eq!(direct.points.len(), 4);
        let mut card = group;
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
    fn measured_size_preserves_source_lane_slot() {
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
            dim_when_inactive: Some(true),
            appearance_dirty: false,
        });
        assert!(data.apply_delta(dim_patch).is_ok());
        assert_eq!(data.geometry_version(), geometry_before);
        assert!(data.appearance_version() > appearance_before);
        assert!(
            data.edge(&EdgeId::new("e"))
                .expect("edge")
                .dim_when_inactive
        );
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
