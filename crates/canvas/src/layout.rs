use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::time::Instant;

use rust_sugiyama::configure::{Config, CrossingMinimization, RankingType};
use rust_sugiyama::from_vertices_and_edges;

use crate::document::{CanvasDocument, CanvasNodeType, NodeId, Point, Size};
use crate::error::CanvasError;
use crate::film::{FilmShot, film_order};
use crate::session::ViewPatch;
use crate::structure::selection_roots_v2;

const HUB_MIN_OUT_DEGREE: usize = 4;
const DUMMY_LANE_HEIGHT: f64 = 12.0;
const DUMMY_LANE_GAP: f64 = 12.0;
const DUMMY_CARD_CLEARANCE: f64 = 32.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum SemanticNodeRole {
    Character,
    Location,
    Prop,
    Style,
    Voice,
    EntityOther,
    Document,
    Media,
    GenerationImage,
    GenerationVideo,
    GenerationAudio,
    Note,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NodeLayoutHint {
    role: SemanticNodeRole,
    sort_key: String,
}

impl NodeLayoutHint {
    pub fn new(role: SemanticNodeRole) -> Self {
        Self {
            role,
            sort_key: String::new(),
        }
    }

    pub fn with_sort_key(mut self, sort_key: impl Into<String>) -> Self {
        self.sort_key = sort_key.into();
        self
    }

    pub fn role(&self) -> SemanticNodeRole {
        self.role
    }

    pub fn sort_key(&self) -> &str {
        &self.sort_key
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum ArrangeScope {
    All,
    Horizontal(Vec<NodeId>),
    Vertical(Vec<NodeId>),
    Grid(Vec<NodeId>),
    SmartSelection(Vec<NodeId>),
}

#[derive(Clone, Debug)]
pub struct ArrangementInput {
    input: LayoutInput,
}

#[derive(Clone, Debug, Default)]
pub struct Arrangement {
    positions: Vec<(NodeId, Point)>,
    film_order_conflict: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ProjectionPurpose {
    StructuralInput,
    Prompt,
    Sequence,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectionLine {
    source: NodeId,
    target: NodeId,
    purpose: ProjectionPurpose,
}

impl ProjectionLine {
    pub fn new(source: NodeId, target: NodeId, purpose: ProjectionPurpose) -> Self {
        Self {
            source,
            target,
            purpose,
        }
    }

    pub fn source(&self) -> &NodeId {
        &self.source
    }

    pub fn target(&self) -> &NodeId {
        &self.target
    }

    pub fn purpose(&self) -> ProjectionPurpose {
        self.purpose
    }
}

#[derive(Clone, Debug)]
struct LayoutNode {
    id: NodeId,
    position: Point,
    size: Option<Size>,
    fallback_role: SemanticNodeRole,
}

#[derive(Clone, Debug)]
struct LayoutEdge {
    source: NodeId,
    target: NodeId,
    purpose: ProjectionPurpose,
}

#[derive(Clone, Debug)]
struct LayoutInput {
    scope: ArrangeScope,
    nodes: Vec<LayoutNode>,
    index: HashMap<String, usize>,
    edges: Vec<LayoutEdge>,
    measured: HashMap<NodeId, Size>,
    available: Option<Size>,
    roots: Vec<NodeId>,
    hints: HashMap<NodeId, NodeLayoutHint>,
    snap_grid: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SelectionMode {
    Horizontal,
    Vertical,
    Grid,
}

impl SelectionMode {
    fn from_scope(scope: &ArrangeScope) -> Option<Self> {
        match scope {
            ArrangeScope::Horizontal(_) => Some(Self::Horizontal),
            ArrangeScope::Vertical(_) => Some(Self::Vertical),
            ArrangeScope::Grid(_) => Some(Self::Grid),
            ArrangeScope::All | ArrangeScope::SmartSelection(_) => None,
        }
    }
}

#[derive(Clone, Debug)]
struct LiftedEdge {
    source: usize,
    target: usize,
    structural: usize,
    prompt: usize,
    sequence: usize,
}

impl LiftedEdge {
    fn bias(&self) -> f64 {
        let total = self.structural + self.prompt + self.sequence;
        if total == 0 {
            return 0.0;
        }
        (self.prompt as f64 - self.structural as f64 - self.sequence as f64) / total as f64 * 0.25
    }
}

#[derive(Clone, Debug)]
struct SmartEntry {
    root: usize,
    vertical: f64,
    width: f64,
    height: f64,
    role: SemanticNodeRole,
    sort_key: String,
}

#[derive(Clone, Debug)]
struct SmartComponent {
    nodes: Vec<(usize, f64, f64)>,
    width: f64,
    height: f64,
    node_count: usize,
    min_root: usize,
}

#[derive(Clone, Debug)]
struct SmartBucket {
    nodes: Vec<(usize, f64, f64)>,
    width: f64,
    height: f64,
}

#[derive(Clone, Debug)]
enum LayerSlotKind {
    Real(SmartEntry),
    Dummy { source: usize, target: usize },
}

#[derive(Clone, Debug)]
struct LayerSlot {
    id: usize,
    kind: LayerSlotKind,
}

impl LayerSlot {
    fn is_dummy(&self) -> bool {
        matches!(self.kind, LayerSlotKind::Dummy { .. })
    }

    fn height(&self) -> f64 {
        match &self.kind {
            LayerSlotKind::Real(entry) => entry.height,
            LayerSlotKind::Dummy { .. } => DUMMY_LANE_HEIGHT,
        }
    }

    fn key_id(&self) -> usize {
        self.id
    }
}

impl ArrangementInput {
    pub fn with_node_hints(mut self, hints: &[(NodeId, NodeLayoutHint)]) -> Self {
        let mut index = HashMap::with_capacity(hints.len());
        for (id, hint) in hints {
            index.insert(id.clone(), hint.clone());
        }
        self.input.hints = index;
        self
    }

    pub fn with_snap_grid(mut self, grid: Option<f64>) -> Self {
        self.input.snap_grid = grid.filter(|value| value.is_finite() && *value > 0.0);
        self
    }

    pub fn compute(self) -> Result<Arrangement, CanvasError> {
        let started = Instant::now();
        let input = self.input;
        let arrangement = match &input.scope {
            ArrangeScope::All | ArrangeScope::SmartSelection(_) => compute_smart(&input)?,
            ArrangeScope::Horizontal(_) | ArrangeScope::Vertical(_) | ArrangeScope::Grid(_) => {
                compute_selection(&input)?
            }
        };
        logging::debug!(
            count = arrangement.positions.len(),
            duration_ms = started.elapsed().as_millis() as u64,
            "canvas.arrangement_completed"
        );
        Ok(arrangement)
    }
}

impl Arrangement {
    pub fn positions(&self) -> &[(NodeId, Point)] {
        &self.positions
    }

    pub fn film_order_conflict(&self) -> bool {
        self.film_order_conflict
    }

    pub fn into_patches(self, document: &CanvasDocument) -> Result<Vec<ViewPatch>, CanvasError> {
        let mut patches = Vec::new();
        for (id, position) in &self.positions {
            let original = document.node_position(id).ok_or(CanvasError::InvalidCommand)?;
            if original != *position {
                patches.push(ViewPatch::MoveNode {
                    node: id.clone(),
                    position: *position,
                });
            }
        }
        Ok(patches)
    }
}

impl CanvasDocument {
    pub fn arrangement_input(
        &self,
        scope: ArrangeScope,
        measured: &[(NodeId, Size)],
        available: Option<Size>,
        projection_lines: &[ProjectionLine],
    ) -> Result<ArrangementInput, CanvasError> {
        let mut sizes = HashMap::new();
        for (id, size) in measured {
            if sizes.insert(id.clone(), *size).is_some() {
                return Err(CanvasError::InvalidCommand);
            }
        }
        let mut nodes = Vec::with_capacity(self.nodes().len() + self.layouts().len());
        for layout in self.layouts() {
            nodes.push(LayoutNode {
                id: layout.id().clone(),
                position: layout.position(),
                size: layout.size(),
                fallback_role: SemanticNodeRole::Other,
            });
        }
        for node in self.nodes() {
            nodes.push(LayoutNode {
                id: node.id().clone(),
                position: node.position(),
                size: node.size(),
                fallback_role: role_for_node_type(node.node_type()),
            });
        }
        let index: HashMap<String, usize> = nodes
            .iter()
            .enumerate()
            .map(|(position, node)| (node.id.as_str().to_owned(), position))
            .collect();
        for line in projection_lines {
            if !index.contains_key(line.source().as_str())
                || !index.contains_key(line.target().as_str())
            {
                return Err(CanvasError::InvalidCommand);
            }
        }
        let edges = projection_lines
            .iter()
            .map(|line| LayoutEdge {
                source: line.source().clone(),
                target: line.target().clone(),
                purpose: line.purpose(),
            })
            .collect();
        let roots = match &scope {
            ArrangeScope::All => nodes.iter().map(|node| node.id.clone()).collect(),
            ArrangeScope::Horizontal(selection)
            | ArrangeScope::Vertical(selection)
            | ArrangeScope::Grid(selection)
            | ArrangeScope::SmartSelection(selection) => selection_roots_v2(selection),
        };
        let input = LayoutInput {
            scope,
            nodes,
            index,
            edges,
            measured: sizes,
            available,
            roots,
            hints: HashMap::new(),
            snap_grid: None,
        };
        if input.roots.len() >= 2 || matches!(&input.scope, ArrangeScope::All) {
            for root in &input.roots {
                node_of(&input, root.as_str()).ok_or(CanvasError::InvalidCommand)?;
                if !input.measured.contains_key(root) {
                    return Err(CanvasError::MissingDimensions);
                }
            }
        }
        Ok(ArrangementInput { input })
    }
}

fn role_for_node_type(node_type: CanvasNodeType) -> SemanticNodeRole {
    match node_type {
        CanvasNodeType::Media => SemanticNodeRole::Media,
        CanvasNodeType::Note => SemanticNodeRole::Note,
    }
}

fn compute_selection(input: &LayoutInput) -> Result<Arrangement, CanvasError> {
    let Some(mode) = SelectionMode::from_scope(&input.scope) else {
        return compute_smart(input);
    };
    if input.roots.len() < 2 {
        return Ok(Arrangement::default());
    }
    let mut items = Vec::with_capacity(input.roots.len());
    for root in &input.roots {
        let node = node_of(input, root.as_str()).ok_or(CanvasError::InvalidCommand)?;
        let size = *input
            .measured
            .get(root)
            .ok_or(CanvasError::MissingDimensions)?;
        items.push((node, size, node.position));
    }
    let only_videos = items
        .iter()
        .all(|(node, _, _)| node_role(input, node) == SemanticNodeRole::GenerationVideo);
    if only_videos {
        let ranks: HashMap<&NodeId, usize> = canvas_film_order(input, &HashMap::new())
            .into_iter()
            .enumerate()
            .map(|(rank, id)| (id, rank))
            .collect();
        items.sort_by_key(|(node, _, _)| ranks.get(&node.id).copied());
    } else {
        let horizontal = mode == SelectionMode::Horizontal;
        items.sort_by(|left, right| {
            let by_x = left.2.x().total_cmp(&right.2.x());
            let by_y = left.2.y().total_cmp(&right.2.y());
            let by_position = if horizontal {
                by_x.then(by_y)
            } else {
                by_y.then(by_x)
            };
            by_position.then_with(|| left.0.id.cmp(&right.0.id))
        });
    }
    let columns = match mode {
        SelectionMode::Horizontal => items.len(),
        SelectionMode::Vertical => 1,
        SelectionMode::Grid => (items.len() as f64).sqrt().ceil() as usize,
    };
    let rows = items.len().div_ceil(columns);
    let cell = |index: usize| {
        if only_videos && mode == SelectionMode::Grid {
            (index / rows, index % rows)
        } else {
            (index % columns, index / columns)
        }
    };
    let mut column_widths = vec![0.0_f64; columns];
    let mut row_heights = vec![0.0_f64; rows];
    for (index, (_, size, _)) in items.iter().enumerate() {
        let (column, row) = cell(index);
        column_widths[column] = column_widths[column].max(size.width());
        row_heights[row] = row_heights[row].max(size.height());
    }
    let origin_x = items
        .iter()
        .map(|(_, _, position)| position.x())
        .fold(f64::INFINITY, f64::min);
    let origin_y = items
        .iter()
        .map(|(_, _, position)| position.y())
        .fold(f64::INFINITY, f64::min);
    let mut column_positions = Vec::with_capacity(columns);
    let mut x = origin_x;
    for width in &column_widths {
        column_positions.push(x);
        x += width + 80.0;
    }
    let mut row_positions = Vec::with_capacity(rows);
    let mut y = origin_y;
    for height in &row_heights {
        row_positions.push(y);
        y += height + 80.0;
    }
    let mut positions = Vec::with_capacity(items.len());
    for (index, (node, size, _)) in items.iter().enumerate() {
        let (column, row) = cell(index);
        let world_x = column_positions[column]
            + if mode == SelectionMode::Vertical {
                (column_widths[column] - size.width()) / 2.0
            } else {
                0.0
            };
        let world_y = row_positions[row]
            + if mode == SelectionMode::Horizontal {
                (row_heights[row] - size.height()) / 2.0
            } else {
                0.0
            };
        let world_x = snap_coordinate(world_x, input.snap_grid);
        let world_y = snap_coordinate(world_y, input.snap_grid);
        let position = Point::new(world_x, world_y)?;
        positions.push((node.id.clone(), position));
    }
    Ok(Arrangement {
        positions,
        film_order_conflict: false,
    })
}

fn node_role(input: &LayoutInput, node: &LayoutNode) -> SemanticNodeRole {
    input
        .hints
        .get(&node.id)
        .map_or(node.fallback_role, NodeLayoutHint::role)
}

fn canvas_film_order<'a>(
    input: &'a LayoutInput,
    moved: &HashMap<&NodeId, Point>,
) -> Vec<&'a NodeId> {
    let shots = input
        .nodes
        .iter()
        .filter(|node| node_role(input, node) == SemanticNodeRole::GenerationVideo)
        .map(|node| {
            let position = moved.get(&node.id).copied().unwrap_or(node.position);
            FilmShot::new(&node.id, position, node.size)
        })
        .collect();
    let sequence: Vec<(&NodeId, &NodeId)> = input
        .edges
        .iter()
        .filter(|edge| edge.purpose == ProjectionPurpose::Sequence)
        .map(|edge| (&edge.source, &edge.target))
        .collect();
    film_order(shots, &sequence)
}

fn place_keeping_film_order(
    input: &LayoutInput,
    local: &[(f64, f64)],
    videos: &[usize],
) -> Result<Arrangement, CanvasError> {
    let mut world = Vec::with_capacity(input.roots.len());
    for root in &input.roots {
        let node = node_of(input, root.as_str()).ok_or(CanvasError::InvalidCommand)?;
        world.push((node.position.x(), node.position.y()));
    }
    let anchored: Vec<usize> = if videos.is_empty() {
        (0..world.len()).collect()
    } else {
        videos.to_vec()
    };
    let top_left = |points: &[(f64, f64)]| {
        anchored
            .iter()
            .filter_map(|index| points.get(*index))
            .fold((f64::INFINITY, f64::INFINITY), |(left, top), (x, y)| {
                (left.min(*x), top.min(*y))
            })
    };
    let base = top_left(local);
    let mut anchors = vec![top_left(&world)];
    anchors.extend(videos.iter().filter_map(|video| {
        let (world_x, world_y) = world.get(*video)?;
        let (local_x, local_y) = local.get(*video)?;
        Some((world_x - (local_x - base.0), world_y - (local_y - base.1)))
    }));
    let current_order = canvas_film_order(input, &HashMap::new());
    let mut allowed_overlaps = None;
    for (anchor_x, anchor_y) in anchors {
        let left = snap_coordinate(anchor_x, input.snap_grid);
        let top = snap_coordinate(anchor_y, input.snap_grid);
        let mut positions = Vec::with_capacity(input.roots.len());
        for (root, (local_x, local_y)) in input.roots.iter().zip(local) {
            let x = snap_coordinate(left + (local_x - base.0), input.snap_grid);
            let y = snap_coordinate(top + (local_y - base.1), input.snap_grid);
            positions.push((root.clone(), Point::new(x, y)?));
        }
        let (keeps_film_order, overlaps) = {
            let moved: HashMap<&NodeId, Point> = positions
                .iter()
                .map(|(id, position)| (id, *position))
                .collect();
            (
                canvas_film_order(input, &moved) == current_order,
                overlapped_unselected_cards(input, &moved),
            )
        };
        let allowed = *allowed_overlaps.get_or_insert(overlaps);
        if keeps_film_order && overlaps <= allowed {
            return Ok(Arrangement {
                positions,
                film_order_conflict: false,
            });
        }
    }
    Ok(Arrangement {
        positions: Vec::new(),
        film_order_conflict: true,
    })
}

fn overlapped_unselected_cards(input: &LayoutInput, moved: &HashMap<&NodeId, Point>) -> usize {
    let size_of = |id: &NodeId, stored: Option<Size>| input.measured.get(id).copied().or(stored);
    input
        .nodes
        .iter()
        .filter(|node| !moved.contains_key(&node.id))
        .filter_map(|node| Some((node.position, size_of(&node.id, node.size)?)))
        .filter(|(position, size)| {
            moved.iter().any(|(id, moved_position)| {
                size_of(id, None).is_some_and(|moved_size| {
                    position.x() < moved_position.x() + moved_size.width()
                        && moved_position.x() < position.x() + size.width()
                        && position.y() < moved_position.y() + moved_size.height()
                        && moved_position.y() < position.y() + size.height()
                })
            })
        })
        .count()
}

fn identify_hub_roots(
    connected_roots: &[usize],
    lifted: &HashMap<(usize, usize), LiftedEdge>,
    root_count: usize,
) -> HashSet<usize> {
    let mut out_degree = vec![0usize; root_count];
    let mut in_degree = vec![0usize; root_count];
    let mut has_sequence = vec![false; root_count];
    for edge in lifted.values() {
        if let Some(slot) = out_degree.get_mut(edge.source) {
            *slot += 1;
        }
        if let Some(slot) = in_degree.get_mut(edge.target) {
            *slot += 1;
        }
        if edge.sequence > 0 {
            if let Some(slot) = has_sequence.get_mut(edge.source) {
                *slot = true;
            }
            if let Some(slot) = has_sequence.get_mut(edge.target) {
                *slot = true;
            }
        }
    }
    let mut hubs = HashSet::new();
    for &root in connected_roots {
        let outgoing = out_degree.get(root).copied().unwrap_or(0);
        let incoming = in_degree.get(root).copied().unwrap_or(0);
        let sequence = has_sequence.get(root).copied().unwrap_or(false);
        if outgoing >= HUB_MIN_OUT_DEGREE
            && !sequence
            && (incoming == 0 || outgoing >= incoming * 3)
        {
            hubs.insert(root);
        }
    }
    if hubs.len() == connected_roots.len() {
        hubs.clear();
    }
    hubs
}

fn attach_hub_rail_to_components(
    components: &mut [SmartComponent],
    hub_roots: &HashSet<usize>,
    lifted: &HashMap<(usize, usize), LiftedEdge>,
    widths: &[f64],
    heights: &[f64],
    roles: &[SemanticNodeRole],
    sort_keys: &[String],
    node_gap: f64,
    rank_gap: f64,
) -> Result<Vec<usize>, CanvasError> {
    if hub_roots.is_empty() {
        return Ok(Vec::new());
    }
    let mut node_component: HashMap<usize, usize> = HashMap::new();
    for (component_index, component) in components.iter().enumerate() {
        for &(root, _, _) in &component.nodes {
            node_component.insert(root, component_index);
        }
    }
    let mut component_hubs: HashMap<usize, Vec<(usize, f64)>> = HashMap::new();
    let mut global_hubs = Vec::new();
    let mut sorted_hubs: Vec<usize> = hub_roots.iter().copied().collect();
    sorted_hubs.sort_by(|left, right| {
        roles
            .get(*left)
            .cmp(&roles.get(*right))
            .then_with(|| sort_keys.get(*left).cmp(&sort_keys.get(*right)))
            .then_with(|| left.cmp(right))
    });

    for hub in sorted_hubs {
        let mut target_components = HashSet::new();
        let mut target_ys = Vec::new();
        for edge in lifted.values() {
            if edge.source != hub {
                continue;
            }
            if let Some(&component_index) = node_component.get(&edge.target) {
                target_components.insert(component_index);
                if let Some(component) = components.get(component_index)
                    && let Some((_, _, node_y)) = component
                        .nodes
                        .iter()
                        .find(|(node, _, _)| *node == edge.target)
                {
                    target_ys.push(*node_y);
                }
            }
        }
        if target_components.len() == 1
            && let Some(&component_index) = target_components.iter().next()
        {
            let anchor_y = average(&target_ys).unwrap_or(0.0);
            component_hubs
                .entry(component_index)
                .or_default()
                .push((hub, anchor_y));
        } else {
            global_hubs.push(hub);
        }
    }

    for (component_index, mut hubs) in component_hubs {
        let Some(component) = components.get_mut(component_index) else {
            continue;
        };
        hubs.sort_by(|left, right| {
            roles
                .get(left.0)
                .cmp(&roles.get(right.0))
                .then_with(|| left.1.total_cmp(&right.1))
                .then_with(|| sort_keys.get(left.0).cmp(&sort_keys.get(right.0)))
                .then_with(|| left.0.cmp(&right.0))
        });
        let mut max_hub_width = 0.0_f64;
        let mut total_hub_height = 0.0_f64;
        for (index, (hub, _)) in hubs.iter().enumerate() {
            let width = widths
                .get(*hub)
                .copied()
                .ok_or(CanvasError::InvalidCommand)?;
            let height = heights
                .get(*hub)
                .copied()
                .ok_or(CanvasError::InvalidCommand)?;
            if index > 0 {
                total_hub_height += node_gap;
            }
            total_hub_height += height;
            max_hub_width = max_hub_width.max(width);
        }
        let edge_count: usize = lifted
            .values()
            .filter(|edge| hubs.iter().any(|(hub, _)| *hub == edge.source))
            .count();
        let corridor = (rank_gap + (edge_count as f64) * 6.0).clamp(rank_gap, rank_gap + 140.0);
        let shift_x = max_hub_width + corridor;
        for (_, node_x, _) in &mut component.nodes {
            *node_x += shift_x;
        }
        let hub_start_y = ((component.height - total_hub_height) / 2.0).max(0.0);
        let flow_shift_y = ((total_hub_height - component.height) / 2.0).max(0.0);
        for (_, _, node_y) in &mut component.nodes {
            *node_y += flow_shift_y;
        }
        component.width += shift_x;
        component.height = (component.height + flow_shift_y).max(total_hub_height);
        let mut hub_y = hub_start_y;
        for (hub, _) in &hubs {
            let width = widths
                .get(*hub)
                .copied()
                .ok_or(CanvasError::InvalidCommand)?;
            let height = heights
                .get(*hub)
                .copied()
                .ok_or(CanvasError::InvalidCommand)?;
            component
                .nodes
                .push((*hub, max_hub_width - width, hub_y));
            component.min_root = component.min_root.min(*hub);
            component.node_count += 1;
            hub_y += height + node_gap;
        }
    }

    Ok(global_hubs)
}

fn build_hub_component(
    hubs: &[usize],
    widths: &[f64],
    heights: &[f64],
    roles: &[SemanticNodeRole],
    sort_keys: &[String],
    node_gap: f64,
) -> Result<Option<SmartComponent>, CanvasError> {
    if hubs.is_empty() {
        return Ok(None);
    }
    let mut ordered = hubs.to_vec();
    ordered.sort_by(|left, right| {
        roles
            .get(*left)
            .cmp(&roles.get(*right))
            .then_with(|| sort_keys.get(*left).cmp(&sort_keys.get(*right)))
            .then_with(|| left.cmp(right))
    });
    let mut max_width = 0.0_f64;
    for root in &ordered {
        let width = widths
            .get(*root)
            .copied()
            .ok_or(CanvasError::InvalidCommand)?;
        max_width = max_width.max(width);
    }
    let mut nodes = Vec::with_capacity(ordered.len());
    let mut y = 0.0_f64;
    let mut min_root = usize::MAX;
    for root in ordered {
        let width = widths
            .get(root)
            .copied()
            .ok_or(CanvasError::InvalidCommand)?;
        let height = heights
            .get(root)
            .copied()
            .ok_or(CanvasError::InvalidCommand)?;
        nodes.push((root, max_width - width, y));
        y += height + node_gap;
        min_root = min_root.min(root);
    }
    Ok(Some(SmartComponent {
        node_count: nodes.len(),
        nodes,
        width: max_width,
        height: (y - node_gap).max(0.0),
        min_root,
    }))
}

fn has_video_role(input: &LayoutInput) -> bool {
    input.roots.iter().any(|root| {
        node_of(input, root.as_str()).is_some_and(|node| {
            input
                .hints
                .get(root)
                .map_or(node.fallback_role, NodeLayoutHint::role)
                == SemanticNodeRole::GenerationVideo
        })
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SpineSlot {
    Video,
    ExclusiveLeft(usize),
    Shared,
    DownstreamRight(usize),
    Flow,
    Unconnected,
}

struct SpineData {
    widths: Vec<f64>,
    heights: Vec<f64>,
    roles: Vec<SemanticNodeRole>,
    sort_keys: Vec<String>,
    lifted: HashMap<(usize, usize), LiftedEdge>,
    port_ranks: Vec<u8>,
}

struct SpineRowLayout {
    left_columns: Vec<Vec<usize>>,
    left_column_widths: Vec<f64>,
    left_column_lefts: Vec<f64>,
    right_columns: Vec<Vec<usize>>,
    right_column_lefts: Vec<f64>,
    band_height: f64,
}

fn image_like_role(role: SemanticNodeRole) -> bool {
    match role {
        SemanticNodeRole::GenerationImage | SemanticNodeRole::Media => true,
        SemanticNodeRole::Character
        | SemanticNodeRole::Location
        | SemanticNodeRole::Prop
        | SemanticNodeRole::Style
        | SemanticNodeRole::Voice
        | SemanticNodeRole::EntityOther
        | SemanticNodeRole::Document
        | SemanticNodeRole::GenerationVideo
        | SemanticNodeRole::GenerationAudio
        | SemanticNodeRole::Note
        | SemanticNodeRole::Other => false,
    }
}

fn shared_role_rank(role: SemanticNodeRole) -> u8 {
    match role {
        SemanticNodeRole::Character => 0,
        SemanticNodeRole::Location => 1,
        SemanticNodeRole::Prop => 2,
        SemanticNodeRole::Style => 3,
        SemanticNodeRole::Voice => 4,
        SemanticNodeRole::EntityOther => 5,
        SemanticNodeRole::GenerationImage => 6,
        SemanticNodeRole::Media => 7,
        SemanticNodeRole::Document => 8,
        SemanticNodeRole::Note => 9,
        SemanticNodeRole::Other => 10,
        SemanticNodeRole::GenerationVideo => 11,
        SemanticNodeRole::GenerationAudio => 12,
    }
}

fn lift_spine_edges(
    input: &LayoutInput,
    roots_by_name: &HashMap<String, usize>,
) -> HashMap<(usize, usize), LiftedEdge> {
    let mut lifted: HashMap<(usize, usize), LiftedEdge> = HashMap::new();
    for edge in &input.edges {
        let Some(source) = lift_to_root(roots_by_name, &edge.source) else {
            continue;
        };
        let Some(target) = lift_to_root(roots_by_name, &edge.target) else {
            continue;
        };
        if source == target {
            continue;
        }
        let entry = lifted.entry((source, target)).or_insert(LiftedEdge {
            source,
            target,
            structural: 0,
            prompt: 0,
            sequence: 0,
        });
        match edge.purpose {
            ProjectionPurpose::StructuralInput => entry.structural += 1,
            ProjectionPurpose::Prompt => entry.prompt += 1,
            ProjectionPurpose::Sequence => entry.sequence += 1,
        }
    }
    lifted
}

fn build_spine_data(input: &LayoutInput) -> Result<SpineData, CanvasError> {
    let count = input.roots.len();
    let mut widths = Vec::with_capacity(count);
    let mut heights = Vec::with_capacity(count);
    let mut roles = Vec::with_capacity(count);
    let mut sort_keys = Vec::with_capacity(count);
    let mut roots_by_name = HashMap::with_capacity(count);
    for (index, root) in input.roots.iter().enumerate() {
        roots_by_name.insert(root.as_str().to_owned(), index);
        let node = node_of(input, root.as_str()).ok_or(CanvasError::InvalidCommand)?;
        let size = input
            .measured
            .get(root)
            .ok_or(CanvasError::MissingDimensions)?;
        widths.push(size.width());
        heights.push(size.height());
        roles.push(
            input
                .hints
                .get(root)
                .map_or(node.fallback_role, NodeLayoutHint::role),
        );
        sort_keys.push(
            input
                .hints
                .get(root)
                .map_or_else(String::new, |hint| hint.sort_key().to_owned()),
        );
    }
    let lifted = lift_spine_edges(input, &roots_by_name);
    let mut port_ranks = vec![2u8; count];
    for edge in lifted.values() {
        let rank = if edge.structural > 0 {
            0
        } else if edge.prompt > 0 {
            1
        } else {
            2
        };
        if let Some(slot) = port_ranks.get_mut(edge.source) {
            *slot = (*slot).min(rank);
        }
    }
    Ok(SpineData {
        widths,
        heights,
        roles,
        sort_keys,
        lifted,
        port_ranks,
    })
}

fn build_forward_adjacency(data: &SpineData, dependencies_only: bool) -> Vec<Vec<usize>> {
    let count = data.widths.len();
    let mut keys: Vec<(usize, usize)> = data.lifted.keys().copied().collect();
    keys.sort_unstable();
    let mut adjacency = vec![Vec::new(); count];
    for (source, target) in keys {
        let Some(edge) = data.lifted.get(&(source, target)) else {
            continue;
        };
        if !dependencies_only || edge.structural > 0 || edge.prompt > 0 {
            if let Some(list) = adjacency.get_mut(source) {
                list.push(target);
            }
        }
    }
    for list in &mut adjacency {
        list.sort_unstable();
        list.dedup();
    }
    adjacency
}

fn reverse_adjacency(forward: &[Vec<usize>]) -> Vec<Vec<usize>> {
    let mut reverse = vec![Vec::new(); forward.len()];
    for (source, targets) in forward.iter().enumerate() {
        for &target in targets {
            if let Some(list) = reverse.get_mut(target) {
                list.push(source);
            }
        }
    }
    for list in &mut reverse {
        list.sort_unstable();
        list.dedup();
    }
    reverse
}

fn order_spine_videos(
    input: &LayoutInput,
    data: &SpineData,
    any_forward: &[Vec<usize>],
) -> (Vec<usize>, Vec<usize>) {
    let count = data.widths.len();
    let is_video: Vec<bool> = data
        .roles
        .iter()
        .map(|role| *role == SemanticNodeRole::GenerationVideo)
        .collect();
    let mut order_adjacency = vec![Vec::new(); count];
    for source in 0..count {
        if !is_video[source] {
            continue;
        }
        let mut visited = HashSet::new();
        let mut stack = Vec::new();
        for &neighbor in &any_forward[source] {
            if is_video[neighbor] {
                if neighbor != source {
                    order_adjacency[source].push(neighbor);
                }
            } else if image_like_role(data.roles[neighbor]) && visited.insert(neighbor) {
                stack.push(neighbor);
            }
        }
        while let Some(node) = stack.pop() {
            for &neighbor in &any_forward[node] {
                if is_video[neighbor] {
                    if neighbor != source {
                        order_adjacency[source].push(neighbor);
                    }
                } else if image_like_role(data.roles[neighbor]) && visited.insert(neighbor) {
                    stack.push(neighbor);
                }
            }
        }
        order_adjacency[source].sort_unstable();
        order_adjacency[source].dedup();
    }
    let mut undirected = vec![Vec::new(); count];
    for source in 0..count {
        if !is_video[source] {
            continue;
        }
        for &target in &order_adjacency[source] {
            if is_video[target] && target != source {
                undirected[source].push(target);
                undirected[target].push(source);
            }
        }
    }
    for list in &mut undirected {
        list.sort_unstable();
        list.dedup();
    }
    let mut group_of: Vec<Option<usize>> = vec![None; count];
    for start in 0..count {
        if !is_video[start] || group_of[start].is_some() {
            continue;
        }
        let mut stack = vec![start];
        group_of[start] = Some(start);
        while let Some(node) = stack.pop() {
            for &neighbor in &undirected[node] {
                if group_of[neighbor].is_none() {
                    group_of[neighbor] = Some(start);
                    stack.push(neighbor);
                }
            }
        }
    }
    let index_of: HashMap<&NodeId, usize> = input
        .roots
        .iter()
        .enumerate()
        .map(|(index, root)| (root, index))
        .collect();
    canvas_film_order(input, &HashMap::new())
        .into_iter()
        .filter_map(|id| {
            let video = *index_of.get(id)?;
            Some((video, (*group_of.get(video)?)?))
        })
        .unzip()
}

fn compute_video_memberships(
    data: &SpineData,
    spine_videos: &[usize],
    dep_forward: &[Vec<usize>],
) -> (Vec<Vec<usize>>, Vec<Vec<usize>>) {
    let count = data.widths.len();
    let mut row_of_video: Vec<Option<usize>> = vec![None; count];
    let mut is_video = vec![false; count];
    for (row, &video) in spine_videos.iter().enumerate() {
        if let Some(slot) = row_of_video.get_mut(video) {
            *slot = Some(row);
        }
        if let Some(slot) = is_video.get_mut(video) {
            *slot = true;
        }
    }
    let mut up_videos = vec![Vec::new(); count];
    for start in 0..count {
        if is_video[start] {
            continue;
        }
        let mut visited = HashSet::new();
        let mut stack = Vec::new();
        for &neighbor in &dep_forward[start] {
            if is_video[neighbor] {
                if let Some(Some(row)) = row_of_video.get(neighbor).copied() {
                    up_videos[start].push(row);
                }
            } else if visited.insert(neighbor) {
                stack.push(neighbor);
            }
        }
        while let Some(node) = stack.pop() {
            for &neighbor in &dep_forward[node] {
                if is_video[neighbor] {
                    if let Some(Some(row)) = row_of_video.get(neighbor).copied() {
                        up_videos[start].push(row);
                    }
                } else if visited.insert(neighbor) {
                    stack.push(neighbor);
                }
            }
        }
        up_videos[start].sort_unstable();
        up_videos[start].dedup();
    }
    let mut down_videos = vec![Vec::new(); count];
    for (row, &video) in spine_videos.iter().enumerate() {
        let mut visited = HashSet::new();
        let mut stack = Vec::new();
        for &neighbor in &dep_forward[video] {
            if is_video[neighbor] {
                continue;
            }
            if visited.insert(neighbor) {
                down_videos[neighbor].push(row);
                stack.push(neighbor);
            }
        }
        while let Some(node) = stack.pop() {
            for &neighbor in &dep_forward[node] {
                if is_video[neighbor] {
                    continue;
                }
                if visited.insert(neighbor) {
                    down_videos[neighbor].push(row);
                    stack.push(neighbor);
                }
            }
        }
    }
    for list in &mut down_videos {
        list.sort_unstable();
        list.dedup();
    }
    (up_videos, down_videos)
}

fn dependency_depths(
    start: usize,
    members: &BTreeSet<usize>,
    neighbors: &[Vec<usize>],
) -> BTreeMap<usize, usize> {
    let mut depths: BTreeMap<usize, usize> = BTreeMap::new();
    let mut visited = HashSet::new();
    let mut queue = VecDeque::new();
    queue.push_back((start, 0usize));
    visited.insert(start);
    while let Some((current, depth)) = queue.pop_front() {
        if let Some(list) = neighbors.get(current) {
            for &neighbor in list {
                if !members.contains(&neighbor) || visited.contains(&neighbor) {
                    continue;
                }
                visited.insert(neighbor);
                depths.insert(neighbor, depth + 1);
                queue.push_back((neighbor, depth + 1));
            }
        }
    }
    for &member in members {
        depths.entry(member).or_insert(1usize);
    }
    depths
}

fn column_stack_height(data: &SpineData, column: &[usize], node_gap: f64) -> f64 {
    let mut total = 0.0;
    for (index, &node) in column.iter().enumerate() {
        if index > 0 {
            total += node_gap;
        }
        total += data.heights[node];
    }
    total
}

fn build_spine_row(
    data: &SpineData,
    video: usize,
    row: usize,
    slots: &[SpineSlot],
    dep_forward: &[Vec<usize>],
    dep_reverse: &[Vec<usize>],
    node_gap: f64,
    rank_gap: f64,
) -> Result<SpineRowLayout, CanvasError> {
    let count = data.widths.len();
    let left_members: BTreeSet<usize> = (0..count)
        .filter(|node| slots[*node] == SpineSlot::ExclusiveLeft(row))
        .collect();
    let depths = dependency_depths(video, &left_members, dep_reverse);
    let max_depth = depths.values().copied().max().unwrap_or(0);
    let mut left_columns = vec![Vec::new(); max_depth];
    for (node, depth) in depths {
        if let Some(column) = left_columns.get_mut(depth.saturating_sub(1)) {
            column.push(node);
        }
    }
    for column in &mut left_columns {
        column.sort_by(|left, right| {
            data.port_ranks[*left]
                .cmp(&data.port_ranks[*right])
                .then_with(|| data.sort_keys[*left].cmp(&data.sort_keys[*right]))
                .then_with(|| left.cmp(right))
        });
    }
    let left_column_widths: Vec<f64> = left_columns
        .iter()
        .map(|column| {
            column
                .iter()
                .map(|node| data.widths[*node])
                .fold(0.0_f64, f64::max)
        })
        .collect();
    let mut left_column_lefts = Vec::with_capacity(left_column_widths.len());
    let mut right_edge = -rank_gap;
    for width in &left_column_widths {
        let left = right_edge - width;
        left_column_lefts.push(left);
        right_edge = left - rank_gap;
    }
    let right_members: BTreeSet<usize> = (0..count)
        .filter(|node| slots[*node] == SpineSlot::DownstreamRight(row))
        .collect();
    let right_depths = dependency_depths(video, &right_members, dep_forward);
    let right_max_depth = right_depths.values().copied().max().unwrap_or(0);
    let mut right_columns = vec![Vec::new(); right_max_depth];
    for (node, depth) in right_depths {
        if let Some(column) = right_columns.get_mut(depth.saturating_sub(1)) {
            column.push(node);
        }
    }
    for column in &mut right_columns {
        column.sort_by(|left, right| {
            data.sort_keys[*left]
                .cmp(&data.sort_keys[*right])
                .then_with(|| left.cmp(right))
        });
    }
    let right_column_widths: Vec<f64> = right_columns
        .iter()
        .map(|column| {
            column
                .iter()
                .map(|node| data.widths[*node])
                .fold(0.0_f64, f64::max)
        })
        .collect();
    let mut right_column_lefts = Vec::with_capacity(right_column_widths.len());
    let mut left_edge = data.widths[video] + rank_gap;
    for width in &right_column_widths {
        right_column_lefts.push(left_edge);
        left_edge += width + rank_gap;
    }
    let mut band_height = data.heights[video];
    for column in left_columns.iter().chain(right_columns.iter()) {
        band_height = band_height.max(column_stack_height(data, column, node_gap));
    }
    Ok(SpineRowLayout {
        left_columns,
        left_column_widths,
        left_column_lefts,
        right_columns,
        right_column_lefts,
        band_height,
    })
}

fn median_f64(values: &[f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let middle = sorted.len() / 2;
    if sorted.len() % 2 == 0 {
        (sorted[middle - 1] + sorted[middle]) / 2.0
    } else {
        sorted[middle]
    }
}

fn compact_column_tops(
    nodes: &[usize],
    heights: &[f64],
    desired_tops: &[f64],
    gap: f64,
) -> Vec<f64> {
    let count = nodes.len();
    if count == 0 {
        return Vec::new();
    }
    let mut offsets = Vec::with_capacity(count);
    let mut cumulative = 0.0;
    for (index, &node) in nodes.iter().enumerate() {
        offsets.push(cumulative);
        cumulative += heights[node];
        if index + 1 < count {
            cumulative += gap;
        }
    }
    let mut blocks: Vec<(f64, usize)> = Vec::new();
    for index in 0..count {
        let transformed = desired_tops.get(index).copied().unwrap_or(0.0)
            - offsets.get(index).copied().unwrap_or(0.0);
        blocks.push((transformed, 1));
        while blocks.len() >= 2 {
            let last_index = blocks.len() - 1;
            let previous_index = last_index - 1;
            let (previous_sum, previous_count) = match blocks.get(previous_index) {
                Some(block) => *block,
                None => break,
            };
            let (last_sum, last_count) = match blocks.get(last_index) {
                Some(block) => *block,
                None => break,
            };
            if previous_sum / previous_count as f64 <= last_sum / last_count as f64 {
                break;
            }
            blocks.pop();
            if let Some(previous) = blocks.get_mut(previous_index) {
                *previous = (previous_sum + last_sum, previous_count + last_count);
            }
        }
    }
    let mut isotonic = Vec::with_capacity(count);
    for (sum, block_count) in blocks {
        let mean = sum / block_count as f64;
        for _ in 0..block_count {
            isotonic.push(mean);
        }
    }
    let mut result = Vec::with_capacity(count);
    for (index, offset) in offsets.iter().enumerate() {
        let value = isotonic.get(index).copied().unwrap_or(0.0) + *offset;
        result.push(value);
    }
    result
}

fn place_shared_lane(
    data: &SpineData,
    shared_nodes: Vec<usize>,
    up_videos: &[Vec<usize>],
    row_centers: &[f64],
    lane_right: f64,
    spine_height: f64,
    node_gap: f64,
    layout: &mut HashMap<usize, (f64, f64)>,
) {
    if shared_nodes.is_empty() {
        return;
    }
    let mut entries: Vec<(usize, u8, f64, f64)> = shared_nodes
        .into_iter()
        .map(|node| {
            let users = &up_videos[node];
            let row_values: Vec<f64> = users.iter().map(|row| *row as f64).collect();
            let center_values: Vec<f64> = users
                .iter()
                .map(|row| row_centers.get(*row).copied().unwrap_or(0.0))
                .collect();
            let row_median = median_f64(&row_values);
            let center_median = median_f64(&center_values);
            (
                node,
                shared_role_rank(data.roles[node]),
                row_median,
                center_median,
            )
        })
        .collect();
    entries.sort_by(|left, right| {
        left.1
            .cmp(&right.1)
            .then_with(|| left.3.total_cmp(&right.3))
            .then_with(|| left.2.total_cmp(&right.2))
            .then_with(|| data.sort_keys[left.0].cmp(&data.sort_keys[right.0]))
            .then_with(|| left.0.cmp(&right.0))
    });
    let desired_centers: HashMap<usize, f64> = entries
        .iter()
        .map(|entry| (entry.0, entry.3))
        .collect();
    let lane_height = entries
        .iter()
        .map(|entry| data.heights[entry.0])
        .sum::<f64>()
        + node_gap * (entries.len().saturating_sub(1)) as f64;
    let total_weight: f64 = entries
        .iter()
        .map(|entry| data.heights[entry.0] + node_gap)
        .sum();
    let max_lane_height = (spine_height * 1.25).max(1.0);
    let columns = ((lane_height / max_lane_height).ceil() as usize).clamp(1, entries.len());
    let target_weight = total_weight / columns as f64;
    let mut chunks: Vec<Vec<usize>> = Vec::new();
    let mut current: Vec<usize> = Vec::new();
    let mut current_weight = 0.0;
    for (index, entry) in entries.iter().enumerate() {
        let remaining_nodes = entries.len() - index;
        if !current.is_empty()
            && chunks.len() + 1 < columns
            && current_weight >= target_weight
            && remaining_nodes >= columns - chunks.len() - 1
        {
            chunks.push(std::mem::take(&mut current));
            current_weight = 0.0;
        }
        current.push(entry.0);
        current_weight += data.heights[entry.0] + node_gap;
    }
    if !current.is_empty() {
        chunks.push(current);
    }
    let mut tops_per_chunk: Vec<Vec<f64>> = Vec::with_capacity(chunks.len());
    let mut widths_per_chunk: Vec<f64> = Vec::with_capacity(chunks.len());
    for chunk in &chunks {
        let desired_tops: Vec<f64> = chunk
            .iter()
            .map(|node| {
                desired_centers.get(node).copied().unwrap_or(0.0) - data.heights[*node] / 2.0
            })
            .collect();
        let tops = compact_column_tops(chunk, &data.heights, &desired_tops, node_gap);
        let width = chunk
            .iter()
            .map(|node| data.widths[*node])
            .fold(0.0_f64, f64::max);
        tops_per_chunk.push(tops);
        widths_per_chunk.push(width);
    }
    let mut chunk_lefts = vec![0.0; chunks.len()];
    let mut cursor_right = lane_right;
    for index in (0..chunks.len()).rev() {
        let width = widths_per_chunk[index];
        let left = cursor_right - width;
        chunk_lefts[index] = left;
        cursor_right = left - node_gap;
    }
    for (chunk_index, chunk) in chunks.iter().enumerate() {
        let column_left = chunk_lefts[chunk_index];
        let column_width = widths_per_chunk[chunk_index];
        let Some(tops) = tops_per_chunk.get(chunk_index) else {
            continue;
        };
        for (position, &node) in chunk.iter().enumerate() {
            let y = tops.get(position).copied().unwrap_or(0.0);
            let x = column_left + column_width - data.widths[node];
            layout.insert(node, (x, y));
        }
    }
}

fn layout_bounds(
    layout: &HashMap<usize, (f64, f64)>,
    widths: &[f64],
    heights: &[f64],
) -> (f64, f64, f64, f64) {
    let mut left = f64::INFINITY;
    let mut top = f64::INFINITY;
    let mut right = f64::NEG_INFINITY;
    let mut bottom = f64::NEG_INFINITY;
    for (&node, &(x, y)) in layout {
        let width = widths.get(node).copied().unwrap_or(0.0);
        let height = heights.get(node).copied().unwrap_or(0.0);
        left = left.min(x);
        top = top.min(y);
        right = right.max(x + width);
        bottom = bottom.max(y + height);
    }
    if !left.is_finite() || !top.is_finite() || !right.is_finite() || !bottom.is_finite() {
        return (0.0, 0.0, 0.0, 0.0);
    }
    (left, top, right, bottom)
}

fn layout_flow_components(
    data: &SpineData,
    flow_roots: &[usize],
    node_gap: f64,
    rank_gap: f64,
) -> Result<Vec<SmartComponent>, CanvasError> {
    if flow_roots.is_empty() {
        return Ok(Vec::new());
    }
    let flow_set: HashSet<usize> = flow_roots.iter().copied().collect();
    let count = data.widths.len();
    let mut undirected = vec![Vec::new(); count];
    let mut keys: Vec<(usize, usize)> = data.lifted.keys().copied().collect();
    keys.sort_unstable();
    for (source, target) in keys {
        if flow_set.contains(&source) && flow_set.contains(&target) && source != target {
            if let Some(list) = undirected.get_mut(source) {
                list.push(target);
            }
            if let Some(list) = undirected.get_mut(target) {
                list.push(source);
            }
        }
    }
    for list in &mut undirected {
        list.sort_unstable();
        list.dedup();
    }
    let mut visited = HashSet::new();
    let mut components = Vec::new();
    for &start in flow_roots {
        if !visited.insert(start) {
            continue;
        }
        let mut members = Vec::new();
        let mut stack = vec![start];
        while let Some(node) = stack.pop() {
            members.push(node);
            for &neighbor in &undirected[node] {
                if flow_set.contains(&neighbor) && visited.insert(neighbor) {
                    stack.push(neighbor);
                }
            }
        }
        members.sort_unstable();
        if members.len() == 1 {
            let root = members[0];
            components.push(SmartComponent {
                nodes: vec![(root, 0.0, 0.0)],
                width: data.widths[root],
                height: data.heights[root],
                node_count: 1,
                min_root: root,
            });
            continue;
        }
        let mut vertex_of = HashMap::with_capacity(members.len());
        let mut vertices = Vec::with_capacity(members.len());
        for (local, &root) in members.iter().enumerate() {
            vertex_of.insert(root, local as u32);
            vertices.push((local as u32, (data.heights[root], data.widths[root])));
        }
        let mut edges = Vec::new();
        for &(source, target) in data.lifted.keys() {
            if let (Some(&source_vertex), Some(&target_vertex)) =
                (vertex_of.get(&source), vertex_of.get(&target))
            {
                if source_vertex != target_vertex {
                    edges.push((source_vertex, target_vertex));
                }
            }
        }
        edges.sort_unstable();
        edges.dedup();
        let config = Config {
            minimum_length: 1,
            vertex_spacing: rank_gap,
            dummy_vertices: true,
            dummy_size: 1.0,
            ranking_type: RankingType::MinimizeEdgeLength,
            c_minimization: CrossingMinimization::Barycenter,
            transpose: false,
        };
        let layouts = from_vertices_and_edges(&vertices, &edges, &config);
        let mut added = false;
        for (layout, _, _) in layouts {
            if let Some(component) = build_flow_component(
                &members,
                &data.widths,
                &data.heights,
                &data.roles,
                &data.sort_keys,
                &data.lifted,
                &layout,
                node_gap,
                rank_gap,
            )? {
                components.push(component);
                added = true;
            }
        }
        if !added {
            let root = members[0];
            components.push(SmartComponent {
                nodes: vec![(root, 0.0, 0.0)],
                width: data.widths[root],
                height: data.heights[root],
                node_count: 1,
                min_root: root,
            });
        }
    }
    Ok(components)
}

fn place_unconnected_nodes(
    data: &SpineData,
    unconnected: Vec<usize>,
    origin_x: f64,
    top: f64,
    width_limit: f64,
    node_gap: f64,
    layout: &mut HashMap<usize, (f64, f64)>,
) {
    if unconnected.is_empty() {
        return;
    }
    let mut ordered = unconnected;
    ordered.sort_by(|left, right| {
        data.roles[*left]
            .cmp(&data.roles[*right])
            .then_with(|| data.sort_keys[*left].cmp(&data.sort_keys[*right]))
            .then_with(|| left.cmp(right))
    });
    let group_gap = node_gap * 0.5;
    let mut cursor_x = origin_x;
    let mut row_y = top;
    let mut row_height = 0.0_f64;
    let mut row_has_nodes = false;
    let mut current_role: Option<SemanticNodeRole> = None;
    for node in ordered {
        let role = data.roles[node];
        let new_group = current_role.is_some_and(|current| current != role);
        let gap = if new_group {
            node_gap + group_gap
        } else {
            node_gap
        };
        if row_has_nodes && cursor_x + gap + data.widths[node] > origin_x + width_limit {
            row_y += row_height + node_gap;
            cursor_x = origin_x;
            row_height = 0.0;
            row_has_nodes = false;
        }
        let x = if row_has_nodes {
            cursor_x + gap
        } else {
            origin_x
        };
        layout.insert(node, (x, row_y));
        row_height = row_height.max(data.heights[node]);
        cursor_x = x + data.widths[node];
        row_has_nodes = true;
        current_role = Some(role);
    }
}

fn compute_shot_spine(input: &LayoutInput) -> Result<Arrangement, CanvasError> {
    let data = build_spine_data(input)?;
    let count = data.widths.len();
    let mut sorted_heights = data.heights.clone();
    sorted_heights.sort_by(f64::total_cmp);
    let node_gap = (sorted_heights[count / 2] / 4.0).clamp(96.0, 160.0);
    let mut sorted_widths = data.widths.clone();
    sorted_widths.sort_by(f64::total_cmp);
    let rank_gap = (sorted_widths[count / 2] / 2.0).clamp(160.0, 320.0);
    let component_gap = node_gap.max(rank_gap) * 1.5;
    let any_forward = build_forward_adjacency(&data, false);
    let dep_forward = build_forward_adjacency(&data, true);
    let dep_reverse = reverse_adjacency(&dep_forward);
    let (spine_videos, block_of_row) = order_spine_videos(input, &data, &any_forward);
    let (up_videos, down_videos) =
        compute_video_memberships(&data, &spine_videos, &dep_forward);
    let mut connected = vec![false; count];
    for &(source, target) in data.lifted.keys() {
        if let Some(slot) = connected.get_mut(source) {
            *slot = true;
        }
        if let Some(slot) = connected.get_mut(target) {
            *slot = true;
        }
    }
    let mut slots = vec![SpineSlot::Unconnected; count];
    for node in 0..count {
        if data.roles[node] == SemanticNodeRole::GenerationVideo {
            slots[node] = SpineSlot::Video;
            continue;
        }
        if let Some(users) = up_videos.get(node) {
            if users.len() >= 2 {
                slots[node] = SpineSlot::Shared;
                continue;
            }
            if users.len() == 1 {
                slots[node] = SpineSlot::ExclusiveLeft(users[0]);
                continue;
            }
        }
        if let Some(consumers) = down_videos.get(node) {
            if let Some(&row) = consumers.first() {
                slots[node] = SpineSlot::DownstreamRight(row);
                continue;
            }
        }
        if connected.get(node).copied().unwrap_or(false) {
            slots[node] = SpineSlot::Flow;
        }
    }
    let mut rows = Vec::with_capacity(spine_videos.len());
    for (row, &video) in spine_videos.iter().enumerate() {
        rows.push(build_spine_row(
            &data,
            video,
            row,
            &slots,
            &dep_forward,
            &dep_reverse,
            node_gap,
            rank_gap,
        )?);
    }
    let mut row_tops = vec![0.0; rows.len()];
    let mut row_centers = vec![0.0; rows.len()];
    let mut row_cursor = 0.0;
    for row in 0..rows.len() {
        if row > 0 {
            let gap = if block_of_row.get(row) != block_of_row.get(row - 1) {
                component_gap
            } else {
                node_gap
            };
            row_cursor += gap;
        }
        row_tops[row] = row_cursor;
        row_centers[row] = row_cursor + rows[row].band_height / 2.0;
        row_cursor += rows[row].band_height;
    }
    let spine_height = row_cursor;
    let mut layout: HashMap<usize, (f64, f64)> = HashMap::with_capacity(count);
    let mut leftmost_exclusive = 0.0_f64;
    for (row, &video) in spine_videos.iter().enumerate() {
        let row_layout = &rows[row];
        let top = row_tops[row];
        let band = row_layout.band_height;
        let video_y = top + (band - data.heights[video]) / 2.0;
        layout.insert(video, (0.0, video_y));
        for (column_index, column) in row_layout.left_columns.iter().enumerate() {
            let stack_height = column_stack_height(&data, column, node_gap);
            let mut cursor_y = top + (band - stack_height) / 2.0;
            let column_left = row_layout
                .left_column_lefts
                .get(column_index)
                .copied()
                .unwrap_or(0.0);
            let column_width = row_layout
                .left_column_widths
                .get(column_index)
                .copied()
                .unwrap_or(0.0);
            for &node in column {
                let x = column_left + column_width - data.widths[node];
                layout.insert(node, (x, cursor_y));
                cursor_y += data.heights[node] + node_gap;
            }
            if let Some(&left) = row_layout.left_column_lefts.last() {
                leftmost_exclusive = leftmost_exclusive.min(left);
            }
        }
        for (column_index, column) in row_layout.right_columns.iter().enumerate() {
            let stack_height = column_stack_height(&data, column, node_gap);
            let mut cursor_y = top + (band - stack_height) / 2.0;
            let column_left = row_layout
                .right_column_lefts
                .get(column_index)
                .copied()
                .unwrap_or(0.0);
            for &node in column {
                layout.insert(node, (column_left, cursor_y));
                cursor_y += data.heights[node] + node_gap;
            }
        }
    }
    let shared_nodes: Vec<usize> = (0..count)
        .filter(|node| slots[*node] == SpineSlot::Shared)
        .collect();
    let lane_right = leftmost_exclusive - rank_gap;
    place_shared_lane(
        &data,
        shared_nodes,
        &up_videos,
        &row_centers,
        lane_right,
        spine_height,
        node_gap,
        &mut layout,
    );
    let bounds = layout_bounds(&layout, &data.widths, &data.heights);
    let flow_roots: Vec<usize> = (0..count)
        .filter(|node| slots[*node] == SpineSlot::Flow)
        .collect();
    let mut flow_bottom = bounds.3;
    let mut flow_components = layout_flow_components(&data, &flow_roots, node_gap, rank_gap)?;
    if !flow_components.is_empty() {
        flow_components.sort_by(|left, right| {
            right
                .node_count
                .cmp(&left.node_count)
                .then(left.min_root.cmp(&right.min_root))
        });
        let start_x = bounds.0;
        let widest = flow_components
            .iter()
            .map(|component| component.width)
            .fold(0.0_f64, f64::max);
        let width_limit = (bounds.2 - bounds.0).max(widest).max(1.0);
        let mut cursor_x = start_x;
        let mut cursor_y = bounds.3 + component_gap;
        let mut row_height = 0.0_f64;
        for component in &flow_components {
            if cursor_x > start_x && cursor_x + component.width > start_x + width_limit {
                cursor_x = start_x;
                cursor_y += row_height + component_gap;
                row_height = 0.0;
            }
            for (root, local_x, local_y) in &component.nodes {
                layout.insert(*root, (cursor_x + local_x, cursor_y + local_y));
            }
            cursor_x += component.width + component_gap;
            row_height = row_height.max(component.height);
        }
        flow_bottom = cursor_y + row_height;
    }
    let unconnected: Vec<usize> = (0..count)
        .filter(|node| slots[*node] == SpineSlot::Unconnected)
        .collect();
    if !unconnected.is_empty() {
        let top = flow_bottom + component_gap;
        let max_width = unconnected
            .iter()
            .map(|node| data.widths[*node])
            .fold(0.0_f64, f64::max);
        let width_limit = (bounds.2 - bounds.0).max(max_width).max(1.0);
        place_unconnected_nodes(
            &data,
            unconnected,
            bounds.0,
            top,
            width_limit,
            node_gap,
            &mut layout,
        );
    }
    let local = (0..count)
        .map(|index| layout.get(&index).copied())
        .collect::<Option<Vec<_>>>()
        .ok_or(CanvasError::InvalidCommand)?;
    place_keeping_film_order(input, &local, &spine_videos)
}

fn compute_smart(input: &LayoutInput) -> Result<Arrangement, CanvasError> {
    if input.roots.is_empty()
        || (input.roots.len() < 2 && !matches!(&input.scope, ArrangeScope::All))
    {
        return Ok(Arrangement::default());
    }
    if has_video_role(input) {
        return compute_shot_spine(input);
    }
    let mut widths = Vec::with_capacity(input.roots.len());
    let mut heights = Vec::with_capacity(input.roots.len());
    for root in &input.roots {
        let size = input
            .measured
            .get(root)
            .ok_or(CanvasError::MissingDimensions)?;
        widths.push(size.width());
        heights.push(size.height());
    }
    let mut sorted_heights = heights.clone();
    sorted_heights.sort_by(f64::total_cmp);
    let mut sorted_widths = widths.clone();
    sorted_widths.sort_by(f64::total_cmp);
    let node_gap = (sorted_heights[sorted_heights.len() / 2] / 4.0).clamp(96.0, 160.0);
    let rank_gap = (sorted_widths[sorted_widths.len() / 2] / 2.0).clamp(160.0, 320.0);
    let component_gap = node_gap.max(rank_gap) * 1.5;

    let mut roots_by_name = HashMap::with_capacity(input.roots.len());
    let mut roles = Vec::with_capacity(input.roots.len());
    let mut sort_keys = Vec::with_capacity(input.roots.len());
    let mut world = Vec::with_capacity(input.roots.len());
    for (index, root) in input.roots.iter().enumerate() {
        roots_by_name.insert(root.as_str().to_owned(), index);
        let node = node_of(input, root.as_str()).ok_or(CanvasError::InvalidCommand)?;
        roles.push(
            input
                .hints
                .get(root)
                .map_or(node.fallback_role, NodeLayoutHint::role),
        );
        sort_keys.push(
            input
                .hints
                .get(root)
                .map_or_else(String::new, |hint| hint.sort_key().to_owned()),
        );
        world.push(node.position);
    }

    let mut lifted: HashMap<(usize, usize), LiftedEdge> = HashMap::new();
    for edge in &input.edges {
        let Some(source) = lift_to_root(&roots_by_name, &edge.source) else {
            continue;
        };
        let Some(target) = lift_to_root(&roots_by_name, &edge.target) else {
            continue;
        };
        if source == target {
            continue;
        }
        let entry = lifted.entry((source, target)).or_insert(LiftedEdge {
            source,
            target,
            structural: 0,
            prompt: 0,
            sequence: 0,
        });
        match edge.purpose {
            ProjectionPurpose::StructuralInput => entry.structural += 1,
            ProjectionPurpose::Prompt => entry.prompt += 1,
            ProjectionPurpose::Sequence => entry.sequence += 1,
        }
    }

    let mut connected = vec![false; input.roots.len()];
    for edge in lifted.values() {
        if edge.source >= input.roots.len() || edge.target >= input.roots.len() {
            return Err(CanvasError::InvalidCommand);
        }
        connected[edge.source] = true;
        connected[edge.target] = true;
    }
    let connected_roots: Vec<usize> = (0..input.roots.len())
        .filter(|index| connected[*index])
        .collect();
    let isolated_roots: Vec<usize> = (0..input.roots.len())
        .filter(|index| !connected[*index])
        .collect();

    let hub_roots = identify_hub_roots(&connected_roots, &lifted, input.roots.len());
    let mut core_connected_flag = vec![false; input.roots.len()];
    for edge in lifted.values() {
        if !hub_roots.contains(&edge.source) && !hub_roots.contains(&edge.target) {
            core_connected_flag[edge.source] = true;
            core_connected_flag[edge.target] = true;
        }
    }
    let core_roots: Vec<usize> = connected_roots
        .iter()
        .copied()
        .filter(|root| !hub_roots.contains(root) && core_connected_flag[*root])
        .collect();
    let hub_only_targets: Vec<usize> = connected_roots
        .iter()
        .copied()
        .filter(|root| !hub_roots.contains(root) && !core_connected_flag[*root])
        .collect();

    let mut components = Vec::new();
    if !core_roots.is_empty() {
        let mut vertex_of = HashMap::with_capacity(core_roots.len());
        let mut vertices = Vec::with_capacity(core_roots.len());
        for (local, root) in core_roots.iter().enumerate() {
            let width = widths
                .get(*root)
                .copied()
                .ok_or(CanvasError::InvalidCommand)?;
            let height = heights
                .get(*root)
                .copied()
                .ok_or(CanvasError::InvalidCommand)?;
            vertex_of.insert(*root, local as u32);
            vertices.push((local as u32, (height, width)));
        }
        let mut edges = Vec::with_capacity(lifted.len());
        for edge in lifted.values() {
            if let (Some(&source), Some(&target)) =
                (vertex_of.get(&edge.source), vertex_of.get(&edge.target))
            {
                edges.push((source, target));
            }
        }
        edges.sort_unstable();
        edges.dedup();
        let config = Config {
            minimum_length: 1,
            vertex_spacing: rank_gap,
            dummy_vertices: true,
            dummy_size: 1.0,
            ranking_type: RankingType::MinimizeEdgeLength,
            c_minimization: CrossingMinimization::Barycenter,
            transpose: false,
        };
        let layouts = from_vertices_and_edges(&vertices, &edges, &config);
        for (layout, _, _) in layouts {
            if let Some(component) = build_flow_component(
                &core_roots,
                &widths,
                &heights,
                &roles,
                &sort_keys,
                &lifted,
                &layout,
                node_gap,
                rank_gap,
            )? {
                components.push(component);
            }
        }
    }

    if !hub_only_targets.is_empty() {
        let target_buckets = build_isolated_buckets(
            &hub_only_targets,
            &widths,
            &heights,
            &roles,
            &sort_keys,
            &world,
            node_gap,
        )?;
        for bucket in target_buckets {
            if let Some(min_root) = bucket.nodes.iter().map(|(root, _, _)| *root).min() {
                components.push(SmartComponent {
                    node_count: bucket.nodes.len(),
                    nodes: bucket.nodes,
                    width: bucket.width,
                    height: bucket.height,
                    min_root,
                });
            }
        }
    }

    let global_hubs = attach_hub_rail_to_components(
        &mut components,
        &hub_roots,
        &lifted,
        &widths,
        &heights,
        &roles,
        &sort_keys,
        node_gap,
        rank_gap,
    )?;

    let global_hub_component = build_hub_component(
        &global_hubs,
        &widths,
        &heights,
        &roles,
        &sort_keys,
        node_gap,
    )?;

    let buckets = build_isolated_buckets(
        &isolated_roots,
        &widths,
        &heights,
        &roles,
        &sort_keys,
        &world,
        node_gap,
    )?;

    let aspect = input
        .available
        .map(|size| (size.width() / size.height()).clamp(0.75, 2.0))
        .unwrap_or(1.6);
    let flow_area: f64 = components
        .iter()
        .map(|component| (component.width + component_gap) * (component.height + component_gap))
        .sum();
    let isolated_area: f64 = buckets
        .iter()
        .map(|bucket| (bucket.width + component_gap) * (bucket.height + component_gap))
        .sum();
    let widest = components
        .iter()
        .map(|component| component.width)
        .chain(buckets.iter().map(|bucket| bucket.width))
        .chain(global_hub_component.iter().map(|hub| hub.width))
        .fold(0.0_f64, f64::max);
    let flow_origin_x = global_hub_component
        .as_ref()
        .map_or(0.0, |hub| hub.width + component_gap);
    let max_flow_width = components
        .iter()
        .map(|component| component.width)
        .fold(0.0_f64, f64::max);
    let row_width = widest
        .max(((flow_area + isolated_area) * aspect).sqrt())
        .max(flow_origin_x + max_flow_width);

    components.sort_by(|left, right| {
        right
            .node_count
            .cmp(&left.node_count)
            .then(left.min_root.cmp(&right.min_root))
    });

    let mut layout: HashMap<usize, (f64, f64)> = HashMap::with_capacity(input.roots.len());
    let mut y = 0.0;
    if let Some(hub_component) = &global_hub_component {
        for (root, node_x, node_y) in &hub_component.nodes {
            layout.insert(*root, (*node_x, *node_y));
        }
    }

    let mut x = flow_origin_x;
    let mut row_height = 0.0;
    for component in &components {
        if x > flow_origin_x && x + component.width > row_width {
            x = flow_origin_x;
            y += row_height + component_gap;
            row_height = 0.0;
        }
        for (root, node_x, node_y) in &component.nodes {
            layout.insert(*root, (x + node_x, y + node_y));
        }
        x += component.width + component_gap;
        row_height = row_height.max(component.height);
    }
    let mut flow_bottom = if components.is_empty() {
        0.0
    } else {
        y + row_height
    };
    if let Some(hub_component) = &global_hub_component {
        flow_bottom = flow_bottom.max(hub_component.height);
    }

    let bucket_gap = rank_gap;
    let mut isolated_x = 0.0;
    let mut isolated_y = if components.is_empty() && global_hub_component.is_none() {
        0.0
    } else {
        flow_bottom + component_gap
    };
    let mut isolated_row_height = 0.0;
    for bucket in &buckets {
        if isolated_x > 0.0 && isolated_x + bucket.width > row_width {
            isolated_x = 0.0;
            isolated_y += isolated_row_height + component_gap;
            isolated_row_height = 0.0;
        }
        for (root, node_x, node_y) in &bucket.nodes {
            layout.insert(*root, (isolated_x + node_x, isolated_y + node_y));
        }
        isolated_x += bucket.width + bucket_gap;
        isolated_row_height = isolated_row_height.max(bucket.height);
    }

    let origin_x = world.iter().map(Point::x).fold(f64::INFINITY, f64::min);
    let origin_y = world.iter().map(Point::y).fold(f64::INFINITY, f64::min);
    let mut positions = Vec::with_capacity(input.roots.len());
    for (index, root) in input.roots.iter().enumerate() {
        let (local_x, local_y) = layout
            .get(&index)
            .copied()
            .ok_or(CanvasError::InvalidCommand)?;
        let world_x = snap_coordinate(origin_x + local_x, input.snap_grid);
        let world_y = snap_coordinate(origin_y + local_y, input.snap_grid);
        positions.push((root.clone(), Point::new(world_x, world_y)?));
    }
    Ok(Arrangement {
        positions,
        film_order_conflict: false,
    })
}

fn build_flow_component(
    connected_roots: &[usize],
    widths: &[f64],
    heights: &[f64],
    roles: &[SemanticNodeRole],
    sort_keys: &[String],
    lifted: &HashMap<(usize, usize), LiftedEdge>,
    layout: &[(usize, (f64, f64))],
    node_gap: f64,
    rank_gap: f64,
) -> Result<Option<SmartComponent>, CanvasError> {
    let mut member = HashSet::with_capacity(layout.len());
    let mut ranks: Vec<(f64, Vec<SmartEntry>)> = Vec::new();
    for (vertex, (vertical, horizontal)) in layout {
        let root = *connected_roots
            .get(*vertex)
            .ok_or(CanvasError::InvalidCommand)?;
        let entry = SmartEntry {
            root,
            vertical: *vertical,
            width: widths
                .get(root)
                .copied()
                .ok_or(CanvasError::InvalidCommand)?,
            height: heights
                .get(root)
                .copied()
                .ok_or(CanvasError::InvalidCommand)?,
            role: *roles.get(root).ok_or(CanvasError::InvalidCommand)?,
            sort_key: sort_keys
                .get(root)
                .cloned()
                .ok_or(CanvasError::InvalidCommand)?,
        };
        member.insert(root);
        match ranks
            .iter_mut()
            .find(|(rank, _)| rank.to_bits() == horizontal.to_bits())
        {
            Some((_, entries)) => entries.push(entry),
            None => ranks.push((*horizontal, vec![entry])),
        }
    }
    if ranks.is_empty() {
        return Ok(None);
    }
    ranks.sort_by(|left, right| left.0.total_cmp(&right.0));
    for (_, entries) in &mut ranks {
        entries.sort_by(|left, right| {
            left.vertical
                .total_cmp(&right.vertical)
                .then(left.root.cmp(&right.root))
        });
    }

    let mut rank_of_root: HashMap<usize, usize> = HashMap::with_capacity(member.len());
    for (rank_index, (_, entries)) in ranks.iter().enumerate() {
        for entry in entries {
            rank_of_root.insert(entry.root, rank_index);
        }
    }

    let mut next_slot_id = 0usize;
    let mut root_to_slot: HashMap<usize, usize> = HashMap::with_capacity(member.len());
    let mut layered: Vec<Vec<LayerSlot>> = Vec::with_capacity(ranks.len());
    for (_, entries) in ranks {
        let mut layer = Vec::with_capacity(entries.len());
        for entry in entries {
            let id = next_slot_id;
            next_slot_id += 1;
            root_to_slot.insert(entry.root, id);
            layer.push(LayerSlot {
                id,
                kind: LayerSlotKind::Real(entry),
            });
        }
        layered.push(layer);
    }

    let mut layer_edges: Vec<(usize, usize, f64)> = Vec::new();
    let mut sorted_lifted: Vec<&LiftedEdge> = lifted
        .values()
        .filter(|edge| member.contains(&edge.source) && member.contains(&edge.target))
        .collect();
    sorted_lifted.sort_by_key(|edge| (edge.source, edge.target));

    for edge in sorted_lifted {
        let Some(&source_rank) = rank_of_root.get(&edge.source) else {
            continue;
        };
        let Some(&target_rank) = rank_of_root.get(&edge.target) else {
            continue;
        };
        let Some(&source_slot) = root_to_slot.get(&edge.source) else {
            continue;
        };
        let Some(&target_slot) = root_to_slot.get(&edge.target) else {
            continue;
        };
        if target_rank <= source_rank {
            continue;
        }
        let bias = edge.bias();
        if target_rank == source_rank + 1 {
            layer_edges.push((source_slot, target_slot, bias));
            continue;
        }
        let mut previous_slot = source_slot;
        for intermediate_rank in (source_rank + 1)..target_rank {
            let dummy_id = next_slot_id;
            next_slot_id += 1;
            if let Some(layer) = layered.get_mut(intermediate_rank) {
                layer.push(LayerSlot {
                    id: dummy_id,
                    kind: LayerSlotKind::Dummy {
                        source: edge.source,
                        target: edge.target,
                    },
                });
            }
            layer_edges.push((previous_slot, dummy_id, 0.0));
            previous_slot = dummy_id;
        }
        layer_edges.push((previous_slot, target_slot, bias));
    }

    let mut successors: HashMap<usize, Vec<(usize, f64)>> = HashMap::new();
    let mut predecessors: HashMap<usize, Vec<usize>> = HashMap::new();
    for &(source, target, bias) in &layer_edges {
        successors.entry(source).or_default().push((target, bias));
        predecessors.entry(target).or_default().push(source);
    }

    let heights_map = layer_heights_map(&layered);
    let mut centers = layer_centers(&layered, node_gap);
    for _pass in 0..2 {
        for rank_index in (0..layered.len()).rev() {
            let Some(layer) = layered.get(rank_index) else {
                continue;
            };
            let mut keys = HashMap::with_capacity(layer.len());
            for slot in layer {
                let mut values = Vec::new();
                if let Some(neighbors) = successors.get(&slot.id) {
                    for (neighbor, bias) in neighbors {
                        if let (Some(center), Some(height)) = (
                            centers.get(neighbor).copied(),
                            heights_map.get(neighbor).copied(),
                        ) {
                            values.push(center + bias * height);
                        }
                    }
                }
                keys.insert(slot.id, average(&values));
            }
            if let Some(layer_mut) = layered.get_mut(rank_index) {
                sort_layer_slots(layer_mut, &keys);
                update_layer_centers(layer_mut, node_gap, &mut centers);
            }
        }
        for rank_index in 0..layered.len() {
            let Some(layer) = layered.get(rank_index) else {
                continue;
            };
            let mut keys = HashMap::with_capacity(layer.len());
            for slot in layer {
                let mut values = Vec::new();
                if let Some(neighbors) = predecessors.get(&slot.id) {
                    for neighbor in neighbors {
                        if let Some(center) = centers.get(neighbor).copied() {
                            values.push(center);
                        }
                    }
                }
                keys.insert(slot.id, average(&values));
            }
            if let Some(layer_mut) = layered.get_mut(rank_index) {
                sort_layer_slots(layer_mut, &keys);
                update_layer_centers(layer_mut, node_gap, &mut centers);
            }
        }
    }

    let y_coordinates = assign_brandes_kopf_y(&layered, &predecessors, &successors, node_gap);

    let mut nodes = Vec::new();
    let mut rank_x = 0.0;
    let mut max_bottom = 0.0_f64;
    let mut min_root = usize::MAX;
    for layer in &layered {
        let mut max_width = 0.0_f64;
        for slot in layer {
            if let LayerSlotKind::Real(entry) = &slot.kind {
                let y = y_coordinates.get(&slot.id).copied().unwrap_or(0.0);
                nodes.push((entry.root, rank_x, y));
                max_width = max_width.max(entry.width);
                max_bottom = max_bottom.max(y + entry.height);
                min_root = min_root.min(entry.root);
            }
        }
        if max_width > 0.0 {
            rank_x += max_width + rank_gap;
        }
    }
    if nodes.is_empty() {
        return Ok(None);
    }
    Ok(Some(SmartComponent {
        node_count: nodes.len(),
        nodes,
        width: (rank_x - rank_gap).max(0.0),
        height: max_bottom,
        min_root,
    }))
}

fn slot_gap(upper: &LayerSlot, lower: &LayerSlot, node_gap: f64) -> f64 {
    match (upper.is_dummy(), lower.is_dummy()) {
        (false, false) => node_gap,
        (true, true) => DUMMY_LANE_GAP,
        (false, true) | (true, false) => DUMMY_CARD_CLEARANCE,
    }
}

fn assign_brandes_kopf_y(
    layered: &[Vec<LayerSlot>],
    predecessors: &HashMap<usize, Vec<usize>>,
    successors: &HashMap<usize, Vec<(usize, f64)>>,
    node_gap: f64,
) -> HashMap<usize, f64> {
    let mut pos_in_layer: HashMap<usize, (usize, usize)> = HashMap::new();
    let mut slot_by_id: HashMap<usize, &LayerSlot> = HashMap::new();
    for (rank_index, layer) in layered.iter().enumerate() {
        for (position, slot) in layer.iter().enumerate() {
            pos_in_layer.insert(slot.id, (rank_index, position));
            slot_by_id.insert(slot.id, slot);
        }
    }
    if slot_by_id.is_empty() {
        return HashMap::new();
    }

    let mut preds_sorted: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut succs_sorted: HashMap<usize, Vec<usize>> = HashMap::new();
    for (&id, list) in predecessors {
        let mut sorted = list.clone();
        sorted.sort_by_key(|neighbor| {
            pos_in_layer
                .get(neighbor)
                .map_or(usize::MAX, |(_, pos)| *pos)
        });
        preds_sorted.insert(id, sorted);
    }
    for (&id, list) in successors {
        let mut sorted: Vec<usize> = list.iter().map(|(neighbor, _)| *neighbor).collect();
        sorted.sort_by_key(|neighbor| {
            pos_in_layer
                .get(neighbor)
                .map_or(usize::MAX, |(_, pos)| *pos)
        });
        succs_sorted.insert(id, sorted);
    }

    let layouts = [
        brandes_kopf_pass(
            layered,
            &preds_sorted,
            &pos_in_layer,
            &slot_by_id,
            node_gap,
            true,
            true,
        ),
        brandes_kopf_pass(
            layered,
            &preds_sorted,
            &pos_in_layer,
            &slot_by_id,
            node_gap,
            true,
            false,
        ),
        brandes_kopf_pass(
            layered,
            &succs_sorted,
            &pos_in_layer,
            &slot_by_id,
            node_gap,
            false,
            true,
        ),
        brandes_kopf_pass(
            layered,
            &succs_sorted,
            &pos_in_layer,
            &slot_by_id,
            node_gap,
            false,
            false,
        ),
    ];

    let mut widths_span = [0.0_f64; 4];
    for (index, pass) in layouts.iter().enumerate() {
        let min_y = pass.values().copied().fold(f64::INFINITY, f64::min);
        let max_y = pass
            .iter()
            .map(|(id, y)| y + slot_by_id.get(id).map_or(0.0, |slot| slot.height()))
            .fold(f64::NEG_INFINITY, f64::max);
        if min_y.is_finite() && max_y.is_finite() {
            widths_span[index] = max_y - min_y;
        }
    }
    let min_span_index = widths_span
        .iter()
        .enumerate()
        .min_by(|left, right| left.1.total_cmp(right.1))
        .map_or(0, |(index, _)| index);
    let anchor_min = layouts[min_span_index]
        .values()
        .copied()
        .fold(f64::INFINITY, f64::min);
    let anchor_max = layouts[min_span_index]
        .values()
        .copied()
        .fold(f64::NEG_INFINITY, f64::max);

    let mut normalized = Vec::with_capacity(4);
    for (index, pass) in layouts.iter().enumerate() {
        let pass_min = pass.values().copied().fold(f64::INFINITY, f64::min);
        let pass_max = pass.values().copied().fold(f64::NEG_INFINITY, f64::max);
        let shift = if !anchor_min.is_finite()
            || !anchor_max.is_finite()
            || !pass_min.is_finite()
            || !pass_max.is_finite()
        {
            0.0
        } else if index % 2 == 0 {
            anchor_min - pass_min
        } else {
            anchor_max - pass_max
        };
        let mut shifted = HashMap::with_capacity(pass.len());
        for (&id, &y) in pass {
            shifted.insert(id, y + shift);
        }
        normalized.push(shifted);
    }

    let mut ordered_ids: Vec<usize> = slot_by_id.keys().copied().collect();
    ordered_ids.sort_unstable();
    let mut combined: HashMap<usize, f64> = HashMap::with_capacity(slot_by_id.len());
    for &id in &ordered_ids {
        let mut ys = [
            normalized[0].get(&id).copied().unwrap_or(0.0),
            normalized[1].get(&id).copied().unwrap_or(0.0),
            normalized[2].get(&id).copied().unwrap_or(0.0),
            normalized[3].get(&id).copied().unwrap_or(0.0),
        ];
        ys.sort_by(f64::total_cmp);
        combined.insert(id, (ys[1] + ys[2]) * 0.5);
    }

    for layer in layered {
        let mut cursor = f64::NEG_INFINITY;
        for (index, slot) in layer.iter().enumerate() {
            let current = combined.get(&slot.id).copied().unwrap_or(0.0);
            let clamped = if index == 0 {
                current
            } else if let Some(prev) = layer.get(index - 1) {
                let min_allowed = cursor + prev.height() + slot_gap(prev, slot, node_gap);
                current.max(min_allowed)
            } else {
                current
            };
            combined.insert(slot.id, clamped);
            cursor = clamped;
        }
    }

    let global_min = combined.values().copied().fold(f64::INFINITY, f64::min);
    if global_min.is_finite() {
        for y in combined.values_mut() {
            *y -= global_min;
        }
    }
    combined
}

fn brandes_kopf_pass(
    layered: &[Vec<LayerSlot>],
    neighbors: &HashMap<usize, Vec<usize>>,
    pos_in_layer: &HashMap<usize, (usize, usize)>,
    slot_by_id: &HashMap<usize, &LayerSlot>,
    node_gap: f64,
    forward_ranks: bool,
    top_to_bottom: bool,
) -> HashMap<usize, f64> {
    let mut ordered_ids: Vec<usize> = slot_by_id.keys().copied().collect();
    ordered_ids.sort_unstable();
    let mut root: HashMap<usize, usize> = HashMap::with_capacity(slot_by_id.len());
    let mut align: HashMap<usize, usize> = HashMap::with_capacity(slot_by_id.len());
    for &id in &ordered_ids {
        root.insert(id, id);
        align.insert(id, id);
    }

    let rank_indices: Vec<usize> = if forward_ranks {
        (0..layered.len()).collect()
    } else {
        (0..layered.len()).rev().collect()
    };

    for &rank_index in &rank_indices {
        let Some(layer) = layered.get(rank_index) else {
            continue;
        };
        let mut bound = if top_to_bottom { -1_isize } else { isize::MAX };
        let slot_indices: Vec<usize> = if top_to_bottom {
            (0..layer.len()).collect()
        } else {
            (0..layer.len()).rev().collect()
        };
        for slot_index in slot_indices {
            let Some(slot) = layer.get(slot_index) else {
                continue;
            };
            let Some(adj) = neighbors.get(&slot.id) else {
                continue;
            };
            if adj.is_empty() {
                continue;
            }
            let lower_mid = (adj.len() - 1) / 2;
            let upper_mid = adj.len() / 2;
            let candidates = if top_to_bottom {
                if lower_mid == upper_mid {
                    vec![adj[lower_mid]]
                } else {
                    vec![adj[lower_mid], adj[upper_mid]]
                }
            } else if lower_mid == upper_mid {
                vec![adj[upper_mid]]
            } else {
                vec![adj[upper_mid], adj[lower_mid]]
            };
            for candidate in candidates {
                if align.get(&slot.id).copied() != Some(slot.id) {
                    break;
                }
                let Some(&(_, candidate_pos)) = pos_in_layer.get(&candidate) else {
                    continue;
                };
                let candidate_pos_signed = candidate_pos as isize;
                let can_align = if top_to_bottom {
                    bound < candidate_pos_signed
                } else {
                    bound > candidate_pos_signed
                };
                if can_align {
                    let candidate_root = root.get(&candidate).copied().unwrap_or(candidate);
                    align.insert(candidate, slot.id);
                    root.insert(slot.id, candidate_root);
                    align.insert(slot.id, candidate_root);
                    bound = candidate_pos_signed;
                }
            }
        }
    }

    let mut sink: HashMap<usize, usize> = HashMap::with_capacity(slot_by_id.len());
    let mut shift: HashMap<usize, f64> = HashMap::with_capacity(slot_by_id.len());
    let mut y: HashMap<usize, f64> = HashMap::with_capacity(slot_by_id.len());
    for &id in &ordered_ids {
        sink.insert(id, id);
        shift.insert(id, f64::INFINITY);
    }

    let mut pred_in_layer: HashMap<usize, usize> = HashMap::new();
    for layer in layered {
        let mut previous = None;
        let ordered: Vec<usize> = if top_to_bottom {
            (0..layer.len()).collect()
        } else {
            (0..layer.len()).rev().collect()
        };
        for idx in ordered {
            if let Some(slot) = layer.get(idx) {
                if let Some(prev_id) = previous {
                    pred_in_layer.insert(slot.id, prev_id);
                }
                previous = Some(slot.id);
            }
        }
    }

    for &id in &ordered_ids {
        if root.get(&id).copied() == Some(id) {
            place_block(
                id,
                &root,
                &align,
                &pred_in_layer,
                slot_by_id,
                node_gap,
                top_to_bottom,
                &mut sink,
                &mut shift,
                &mut y,
                0,
            );
        }
    }

    let mut result = HashMap::with_capacity(slot_by_id.len());
    for &id in &ordered_ids {
        let block_root = root.get(&id).copied().unwrap_or(id);
        let mut coord = y.get(&block_root).copied().unwrap_or(0.0);
        let block_sink = sink.get(&block_root).copied().unwrap_or(block_root);
        let sink_shift = shift.get(&block_sink).copied().unwrap_or(f64::INFINITY);
        if sink_shift.is_finite() {
            coord += sink_shift;
        }
        result.insert(id, coord);
    }
    result
}

#[expect(
    clippy::too_many_arguments,
    reason = "block placement updates several alignment and coordinate maps in one traversal"
)]
fn place_block(
    vertex: usize,
    root: &HashMap<usize, usize>,
    align: &HashMap<usize, usize>,
    pred_in_layer: &HashMap<usize, usize>,
    slot_by_id: &HashMap<usize, &LayerSlot>,
    node_gap: f64,
    top_to_bottom: bool,
    sink: &mut HashMap<usize, usize>,
    shift: &mut HashMap<usize, f64>,
    y: &mut HashMap<usize, f64>,
    depth: usize,
) {
    if y.contains_key(&vertex) || depth > slot_by_id.len() {
        return;
    }
    y.insert(vertex, 0.0);
    let mut current = vertex;
    let mut steps = 0usize;
    loop {
        if let Some(&pred) = pred_in_layer.get(&current) {
            let pred_root = root.get(&pred).copied().unwrap_or(pred);
            place_block(
                pred_root,
                root,
                align,
                pred_in_layer,
                slot_by_id,
                node_gap,
                top_to_bottom,
                sink,
                shift,
                y,
                depth + 1,
            );
            if sink.get(&vertex).copied() == Some(vertex) {
                let pred_sink = sink.get(&pred_root).copied().unwrap_or(pred_root);
                sink.insert(vertex, pred_sink);
            }
            let current_slot = slot_by_id.get(&current).copied();
            let pred_slot = slot_by_id.get(&pred).copied();
            let delta = match (current_slot, pred_slot) {
                (Some(curr), Some(prev)) => {
                    let gap = if top_to_bottom {
                        slot_gap(prev, curr, node_gap)
                    } else {
                        slot_gap(curr, prev, node_gap)
                    };
                    if top_to_bottom {
                        prev.height() + gap
                    } else {
                        curr.height() + gap
                    }
                }
                _ => node_gap,
            };
            let vertex_y = y.get(&vertex).copied().unwrap_or(0.0);
            let pred_y = y.get(&pred_root).copied().unwrap_or(0.0);
            let vertex_sink = sink.get(&vertex).copied().unwrap_or(vertex);
            let pred_sink = sink.get(&pred_root).copied().unwrap_or(pred_root);
            if vertex_sink != pred_sink {
                let existing = shift.get(&pred_sink).copied().unwrap_or(f64::INFINITY);
                let candidate = if top_to_bottom {
                    vertex_y - pred_y - delta
                } else {
                    vertex_y - pred_y + delta
                };
                if top_to_bottom {
                    shift.insert(pred_sink, existing.min(candidate));
                } else if existing.is_infinite() {
                    shift.insert(pred_sink, candidate);
                } else {
                    shift.insert(pred_sink, existing.max(candidate));
                }
            } else {
                let next_y = if top_to_bottom {
                    vertex_y.max(pred_y + delta)
                } else {
                    vertex_y.min(pred_y - delta)
                };
                y.insert(vertex, next_y);
            }
        }
        current = align.get(&current).copied().unwrap_or(vertex);
        steps += 1;
        if current == vertex || steps > slot_by_id.len() {
            break;
        }
    }
}

fn update_layer_centers(layer: &[LayerSlot], node_gap: f64, centers: &mut HashMap<usize, f64>) {
    let mut top = 0.0;
    for (index, slot) in layer.iter().enumerate() {
        if index > 0
            && let Some(prev) = layer.get(index - 1)
        {
            top += slot_gap(prev, slot, node_gap);
        }
        let height = slot.height();
        centers.insert(slot.id, top + height / 2.0);
        top += height;
    }
}

fn layer_centers(layered: &[Vec<LayerSlot>], node_gap: f64) -> HashMap<usize, f64> {
    let mut centers = HashMap::new();
    for layer in layered {
        update_layer_centers(layer, node_gap, &mut centers);
    }
    centers
}

fn layer_heights_map(layered: &[Vec<LayerSlot>]) -> HashMap<usize, f64> {
    let mut map = HashMap::new();
    for layer in layered {
        for slot in layer {
            map.insert(slot.id, slot.height());
        }
    }
    map
}

fn sort_layer_slots(layer: &mut [LayerSlot], keys: &HashMap<usize, Option<f64>>) {
    layer.sort_by(|left, right| {
        let left_key = quantized(keys.get(&left.id).copied().flatten());
        let right_key = quantized(keys.get(&right.id).copied().flatten());
        match (left_key, right_key) {
            (Some(left_key), Some(right_key)) => left_key
                .cmp(&right_key)
                .then_with(|| compare_slot_tie(left, right)),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        }
    });
}

fn compare_slot_tie(left: &LayerSlot, right: &LayerSlot) -> Ordering {
    match (&left.kind, &right.kind) {
        (LayerSlotKind::Real(left_entry), LayerSlotKind::Real(right_entry)) => left_entry
            .role
            .cmp(&right_entry.role)
            .then_with(|| left_entry.sort_key.cmp(&right_entry.sort_key))
            .then_with(|| left_entry.vertical.total_cmp(&right_entry.vertical))
            .then(left_entry.root.cmp(&right_entry.root)),
        (LayerSlotKind::Dummy { .. }, LayerSlotKind::Real(_)) => Ordering::Less,
        (LayerSlotKind::Real(_), LayerSlotKind::Dummy { .. }) => Ordering::Greater,
        (
            LayerSlotKind::Dummy {
                source: left_source,
                target: left_target,
            },
            LayerSlotKind::Dummy {
                source: right_source,
                target: right_target,
            },
        ) => left_source
            .cmp(right_source)
            .then(left_target.cmp(right_target))
            .then(left.key_id().cmp(&right.key_id())),
    }
}

fn build_isolated_buckets(
    isolated_roots: &[usize],
    widths: &[f64],
    heights: &[f64],
    roles: &[SemanticNodeRole],
    sort_keys: &[String],
    world: &[Point],
    node_gap: f64,
) -> Result<Vec<SmartBucket>, CanvasError> {
    let mut ordered = Vec::with_capacity(isolated_roots.len());
    for root in isolated_roots {
        let position = world.get(*root).ok_or(CanvasError::InvalidCommand)?;
        ordered.push((
            *roles.get(*root).ok_or(CanvasError::InvalidCommand)?,
            sort_keys
                .get(*root)
                .cloned()
                .ok_or(CanvasError::InvalidCommand)?,
            position.y(),
            position.x(),
            *root,
        ));
    }
    ordered.sort_by(|left, right| {
        left.0
            .cmp(&right.0)
            .then_with(|| left.1.cmp(&right.1))
            .then_with(|| left.2.total_cmp(&right.2))
            .then_with(|| left.3.total_cmp(&right.3))
            .then(left.4.cmp(&right.4))
    });
    let mut buckets = Vec::new();
    let mut current: Option<(SemanticNodeRole, Vec<usize>)> = None;
    for (role, _, _, _, root) in ordered {
        let same_role = current
            .as_ref()
            .is_some_and(|(current_role, _)| *current_role == role);
        if same_role {
            if let Some((_, roots)) = current.as_mut() {
                roots.push(root);
            }
            continue;
        }
        if let Some((_, roots)) = current.take() {
            buckets.push(grid_bucket(roots, widths, heights, node_gap)?);
        }
        current = Some((role, vec![root]));
    }
    if let Some((_, roots)) = current {
        buckets.push(grid_bucket(roots, widths, heights, node_gap)?);
    }
    Ok(buckets)
}

fn grid_bucket(
    roots: Vec<usize>,
    widths: &[f64],
    heights: &[f64],
    node_gap: f64,
) -> Result<SmartBucket, CanvasError> {
    let count = roots.len();
    let columns = ((count as f64).sqrt().ceil() as usize).clamp(1, 4);
    let rows = count.div_ceil(columns);
    let mut column_widths = vec![0.0_f64; columns];
    let mut row_heights = vec![0.0_f64; rows];
    for (index, root) in roots.iter().enumerate() {
        let column = index % columns;
        let row = index / columns;
        let width = widths
            .get(*root)
            .copied()
            .ok_or(CanvasError::InvalidCommand)?;
        let height = heights
            .get(*root)
            .copied()
            .ok_or(CanvasError::InvalidCommand)?;
        if let Some(slot) = column_widths.get_mut(column) {
            *slot = slot.max(width);
        }
        if let Some(slot) = row_heights.get_mut(row) {
            *slot = slot.max(height);
        }
    }
    let mut column_positions = Vec::with_capacity(columns);
    let mut x = 0.0;
    for width in &column_widths {
        column_positions.push(x);
        x += width + node_gap;
    }
    let bucket_width = (x - node_gap).max(0.0);
    let mut row_positions = Vec::with_capacity(rows);
    let mut y = 0.0;
    for height in &row_heights {
        row_positions.push(y);
        y += height + node_gap;
    }
    let bucket_height = (y - node_gap).max(0.0);
    let mut nodes = Vec::with_capacity(count);
    for (index, root) in roots.iter().enumerate() {
        let column = index % columns;
        let row = index / columns;
        let node_x = column_positions
            .get(column)
            .copied()
            .ok_or(CanvasError::InvalidCommand)?;
        let node_y = row_positions
            .get(row)
            .copied()
            .ok_or(CanvasError::InvalidCommand)?;
        nodes.push((*root, node_x, node_y));
    }
    Ok(SmartBucket {
        nodes,
        width: bucket_width,
        height: bucket_height,
    })
}

fn lift_to_root(roots: &HashMap<String, usize>, id: &NodeId) -> Option<usize> {
    roots.get(id.as_str()).copied()
}

fn average(values: &[f64]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    let sum: f64 = values.iter().sum();
    Some(sum / values.len() as f64)
}

fn quantized(value: Option<f64>) -> Option<i64> {
    value.map(|number| (number * 100.0).round() as i64)
}

fn snap_coordinate(value: f64, grid: Option<f64>) -> f64 {
    match grid {
        Some(grid) => {
            let snapped = (value / grid).round() * grid;
            if snapped.is_finite() { snapped } else { value }
        }
        None => value,
    }
}

fn node_of<'a>(input: &'a LayoutInput, id: &str) -> Option<&'a LayoutNode> {
    input
        .index
        .get(id)
        .and_then(|position| input.nodes.get(*position))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn real_slot(id: usize, height: f64) -> LayerSlot {
        LayerSlot {
            id,
            kind: LayerSlotKind::Real(SmartEntry {
                root: id,
                vertical: 0.0,
                width: 100.0,
                height,
                role: SemanticNodeRole::Other,
                sort_key: format!("n{id}"),
            }),
        }
    }

    #[test]
    fn brandes_kopf_aligns_odd_and_even_passes_when_min_span_pass_is_negative() {
        let layered = vec![
            vec![real_slot(0, 100.0), real_slot(1, 100.0)],
            vec![real_slot(2, 100.0)],
        ];
        let mut predecessors: HashMap<usize, Vec<usize>> = HashMap::new();
        predecessors.insert(2, vec![1]);
        let mut successors: HashMap<usize, Vec<(usize, f64)>> = HashMap::new();
        successors.insert(1, vec![(2, 1.0)]);

        let combined = assign_brandes_kopf_y(&layered, &predecessors, &successors, 20.0);
        let y0 = combined[&0];
        let y1 = combined[&1];
        let y2 = combined[&2];
        assert!(
            (y1 - y0 - 120.0).abs() < 1e-6,
            "expected slot 1 to stay one gap below slot 0, got y0={y0}, y1={y1}"
        );
        assert!(
            (y2 - y1).abs() < 1e-6,
            "expected slot 2 to align with slot 1, got y1={y1}, y2={y2}"
        );
    }

    #[test]
    fn single_root_smart_selection_is_noop_without_dimensions() {
        let root_id = NodeId::parse("node-1").expect("node id");
        let input = LayoutInput {
            scope: ArrangeScope::SmartSelection(vec![root_id.clone()]),
            nodes: Vec::new(),
            index: HashMap::new(),
            edges: Vec::new(),
            measured: HashMap::new(),
            available: None,
            roots: vec![root_id],
            hints: HashMap::new(),
            snap_grid: None,
        };
        let arrangement = compute_smart(&input).expect("single root smart selection is a no-op");
        assert!(arrangement.positions.is_empty());
    }
}
