use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::time::Instant;

use rust_sugiyama::configure::{Config, CrossingMinimization, RankingType};
use rust_sugiyama::from_vertices_and_edges;

use crate::document::{CanvasDocumentV2, CanvasNodeType, NodeId, Point, Size};
use crate::error::CanvasError;
use crate::session::ViewPatch;
use crate::structure::selection_roots_v2;

const SEQUENCE_WRAP_COLUMNS: usize = 6;
const SEQUENCE_WRAP_MIN_RANKS: usize = 7;
const SEQUENCE_WRAP_MIN_EDGES: usize = 4;
const HUB_MIN_OUT_DEGREE: usize = 4;
const DUMMY_LANE_HEIGHT: f64 = 12.0;
const DUMMY_LANE_GAP: f64 = 12.0;
const DUMMY_CARD_CLEARANCE: f64 = 32.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum SemanticNodeRole {
    Group,
    Character,
    Location,
    Prop,
    Style,
    Voice,
    EntityOther,
    Document,
    Media,
    Previz,
    GenerationText,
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
    groups: Vec<NodeId>,
    measured: HashMap<NodeId, Size>,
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
    parent: Option<String>,
    position: Option<Point>,
    is_group: bool,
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
    groups: Vec<NodeId>,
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

    pub fn into_patches(self, document: &CanvasDocumentV2) -> Result<Vec<ViewPatch>, CanvasError> {
        let mut staged = document.clone();
        for (id, position) in &self.positions {
            let node = staged.node_mut(id).ok_or(CanvasError::InvalidCommand)?;
            node.set_position(*position);
        }
        if !self.groups.is_empty() {
            let groups: HashSet<NodeId> = self.groups.iter().cloned().collect();
            fit_group_bounds_v2(&mut staged, &groups, &self.measured)?;
        }
        let mut patches = Vec::new();
        for node in staged.nodes() {
            let original = document
                .node(node.id())
                .ok_or(CanvasError::InvalidCommand)?;
            if original.position() != node.position() {
                patches.push(ViewPatch::MoveNode {
                    node: node.id().clone(),
                    position: node.position(),
                });
            }
            if original.size() != node.size() {
                match node.size() {
                    Some(size) => patches.push(ViewPatch::ResizeNode {
                        node: node.id().clone(),
                        size,
                    }),
                    None => patches.push(ViewPatch::ClearSize {
                        node: node.id().clone(),
                    }),
                }
            }
        }
        Ok(patches)
    }
}

impl CanvasDocumentV2 {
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
        let mut nodes = Vec::with_capacity(self.nodes().len());
        for node in self.nodes() {
            nodes.push(LayoutNode {
                id: node.id().clone(),
                parent: node.parent().map(|parent| parent.as_str().to_owned()),
                position: Some(node.position()),
                is_group: node.node_type() == CanvasNodeType::Group,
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
            ArrangeScope::All => nodes
                .iter()
                .filter(|node| node.parent.is_none())
                .map(|node| node.id.clone())
                .collect(),
            ArrangeScope::Horizontal(selection)
            | ArrangeScope::Vertical(selection)
            | ArrangeScope::Grid(selection)
            | ArrangeScope::SmartSelection(selection) => selection_roots_v2(self, selection),
        };
        let mut input = LayoutInput {
            scope,
            nodes,
            index,
            edges,
            measured: sizes,
            available,
            roots,
            groups: Vec::new(),
            hints: HashMap::new(),
            snap_grid: None,
        };
        if !matches!(&input.scope, ArrangeScope::All) && input.roots.len() >= 2 {
            let mut groups = Vec::new();
            let mut seen = HashSet::new();
            for root in &input.roots {
                let mut current =
                    node_of(&input, root.as_str()).ok_or(CanvasError::InvalidCommand)?;
                let mut visited = HashSet::new();
                while let Some(parent) = current.parent.as_deref() {
                    if !visited.insert(current.id.as_str()) {
                        return Err(CanvasError::InvalidCommand);
                    }
                    if !seen.insert(parent) {
                        break;
                    }
                    current = node_of(&input, parent).ok_or(CanvasError::InvalidCommand)?;
                    if current.is_group {
                        groups.push(current.id.clone());
                    }
                }
            }
            for group in &groups {
                world_position_in(&input, group.as_str())?;
                for child in input
                    .nodes
                    .iter()
                    .filter(|node| node.parent.as_deref() == Some(group.as_str()))
                {
                    if !input.measured.contains_key(&child.id) {
                        return Err(CanvasError::MissingDimensions);
                    }
                }
            }
            input.groups = groups;
        }
        if input.roots.len() >= 2 || matches!(&input.scope, ArrangeScope::All) {
            for root in &input.roots {
                let node = node_of(&input, root.as_str()).ok_or(CanvasError::InvalidCommand)?;
                if !input.measured.contains_key(root) {
                    return Err(CanvasError::MissingDimensions);
                }
                if node.parent.is_some() {
                    world_position_in(&input, root.as_str())?;
                }
            }
        }
        Ok(ArrangementInput { input })
    }
}

fn role_for_node_type(node_type: CanvasNodeType) -> SemanticNodeRole {
    match node_type {
        CanvasNodeType::Group => SemanticNodeRole::Group,
        CanvasNodeType::Media => SemanticNodeRole::Media,
        CanvasNodeType::Previz => SemanticNodeRole::Previz,
        CanvasNodeType::Note => SemanticNodeRole::Note,
        CanvasNodeType::Reference => SemanticNodeRole::Other,
    }
}

fn fit_group_bounds_v2(
    document: &mut CanvasDocumentV2,
    groups: &HashSet<NodeId>,
    measured: &HashMap<NodeId, Size>,
) -> Result<(), CanvasError> {
    if groups.is_empty() {
        return Ok(());
    }
    let mut order = Vec::new();
    for id in groups {
        let Some(index) = document.node_index(id) else {
            continue;
        };
        order.push((v2_depth(document, id), index, id.clone()));
    }
    order.sort_by(|left, right| right.0.cmp(&left.0).then(left.1.cmp(&right.1)));
    let mut computed_sizes: HashMap<NodeId, Size> = HashMap::new();
    for (_, _, id) in order {
        let children: Vec<NodeId> = document
            .nodes()
            .iter()
            .filter(|node| node.parent() == Some(&id))
            .map(|node| node.id().clone())
            .collect();
        if children.is_empty() {
            continue;
        }
        let group_position = document
            .node(&id)
            .ok_or(CanvasError::InvalidCommand)?
            .position();
        let mut min_x = f64::INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_right = f64::NEG_INFINITY;
        let mut max_bottom = f64::NEG_INFINITY;
        let mut layouts = Vec::with_capacity(children.len());
        for child_id in children {
            let child_position = document
                .node(&child_id)
                .ok_or(CanvasError::InvalidCommand)?
                .position();
            let size = computed_sizes
                .get(&child_id)
                .copied()
                .or_else(|| measured.get(&child_id).copied())
                .ok_or(CanvasError::MissingDimensions)?;
            min_x = min_x.min(child_position.x());
            min_y = min_y.min(child_position.y());
            max_right = max_right.max(child_position.x() + size.width());
            max_bottom = max_bottom.max(child_position.y() + size.height());
            layouts.push((child_id, child_position));
        }
        let left = min_x - 24.0;
        let top = min_y - 40.0;
        let size = Size::new(max_right - left + 24.0, max_bottom - top + 24.0)?;
        if left != 0.0 || top != 0.0 {
            let group_target = Point::new(group_position.x() + left, group_position.y() + top)?;
            document
                .node_mut(&id)
                .ok_or(CanvasError::InvalidCommand)?
                .set_position(group_target);
            for (child_id, child_position) in layouts {
                let child_target = Point::new(child_position.x() - left, child_position.y() - top)?;
                document
                    .node_mut(&child_id)
                    .ok_or(CanvasError::InvalidCommand)?
                    .set_position(child_target);
            }
        }
        document
            .node_mut(&id)
            .ok_or(CanvasError::InvalidCommand)?
            .set_size(Some(size));
        computed_sizes.insert(id, size);
    }
    Ok(())
}

fn v2_depth(document: &CanvasDocumentV2, id: &NodeId) -> usize {
    let mut depth = 0;
    let mut visited = HashSet::new();
    visited.insert(id.clone());
    let mut current = document.node(id).and_then(|node| node.parent().cloned());
    while let Some(parent) = current {
        if !visited.insert(parent.clone()) {
            break;
        }
        depth += 1;
        current = document
            .node(&parent)
            .and_then(|node| node.parent().cloned());
    }
    depth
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
        let position = world_position_in(input, root.as_str())?;
        let parent = parent_world_position(input, root)?;
        items.push((node, size, position, parent));
    }
    let horizontal = mode == SelectionMode::Horizontal;
    items.sort_by(|left, right| {
        if horizontal {
            left.2
                .x()
                .total_cmp(&right.2.x())
                .then(left.2.y().total_cmp(&right.2.y()))
        } else {
            left.2
                .y()
                .total_cmp(&right.2.y())
                .then(left.2.x().total_cmp(&right.2.x()))
        }
    });
    let columns = match mode {
        SelectionMode::Horizontal => items.len(),
        SelectionMode::Vertical => 1,
        SelectionMode::Grid => (items.len() as f64).sqrt().ceil() as usize,
    };
    let rows = items.len().div_ceil(columns);
    let mut column_widths = vec![0.0_f64; columns];
    let mut row_heights = vec![0.0_f64; rows];
    for (index, (_, size, _, _)) in items.iter().enumerate() {
        let column = index % columns;
        let row = index / columns;
        column_widths[column] = column_widths[column].max(size.width());
        row_heights[row] = row_heights[row].max(size.height());
    }
    let origin_x = items
        .iter()
        .map(|(_, _, position, _)| position.x())
        .fold(f64::INFINITY, f64::min);
    let origin_y = items
        .iter()
        .map(|(_, _, position, _)| position.y())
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
    for (index, (node, size, _, parent)) in items.iter().enumerate() {
        let column = index % columns;
        let row = index / columns;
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
        let position = Point::new(world_x - parent.x(), world_y - parent.y())?;
        positions.push((node.id.clone(), position));
    }
    Ok(Arrangement {
        positions,
        groups: input.groups.clone(),
        measured: input.measured.clone(),
    })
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

fn attach_hub_header_to_components(
    components: &mut [SmartComponent],
    hub_roots: &HashSet<usize>,
    lifted: &HashMap<(usize, usize), LiftedEdge>,
    widths: &[f64],
    heights: &[f64],
    roles: &[SemanticNodeRole],
    sort_keys: &[String],
    node_gap: f64,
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
        let mut target_xs = Vec::new();
        for edge in lifted.values() {
            if edge.source != hub {
                continue;
            }
            if let Some(&component_index) = node_component.get(&edge.target) {
                target_components.insert(component_index);
                if let Some(component) = components.get(component_index)
                    && let Some((_, node_x, _)) = component
                        .nodes
                        .iter()
                        .find(|(node, _, _)| *node == edge.target)
                {
                    target_xs.push(*node_x);
                }
            }
        }
        if target_components.len() == 1
            && let Some(&component_index) = target_components.iter().next()
        {
            let anchor_x = average(&target_xs).unwrap_or(0.0);
            component_hubs
                .entry(component_index)
                .or_default()
                .push((hub, anchor_x));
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
        let mut max_hub_height = 0.0_f64;
        let mut total_hub_width = 0.0_f64;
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
                total_hub_width += node_gap;
            }
            total_hub_width += width;
            max_hub_height = max_hub_height.max(height);
        }
        let edge_count: usize = lifted
            .values()
            .filter(|edge| hubs.iter().any(|(hub, _)| *hub == edge.source))
            .count();
        let corridor = (node_gap * 0.5 + (edge_count as f64) * 10.0).clamp(48.0, 140.0);
        let shift_y = max_hub_height + corridor;
        for (_, _, node_y) in &mut component.nodes {
            *node_y += shift_y;
        }
        component.height += shift_y;
        let mut hub_x = 0.0_f64;
        for (hub, _) in &hubs {
            let width = widths
                .get(*hub)
                .copied()
                .ok_or(CanvasError::InvalidCommand)?;
            let height = heights
                .get(*hub)
                .copied()
                .ok_or(CanvasError::InvalidCommand)?;
            let hub_y = max_hub_height - height;
            component.nodes.push((*hub, hub_x, hub_y));
            component.min_root = component.min_root.min(*hub);
            component.node_count += 1;
            hub_x += width + node_gap;
        }
        component.width = component.width.max(total_hub_width);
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
    let mut nodes = Vec::with_capacity(ordered.len());
    let mut x = 0.0_f64;
    let mut max_height = 0.0_f64;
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
        nodes.push((root, x, 0.0));
        x += width + node_gap;
        max_height = max_height.max(height);
        min_root = min_root.min(root);
    }
    Ok(Some(SmartComponent {
        node_count: nodes.len(),
        nodes,
        width: (x - node_gap).max(0.0),
        height: max_height,
        min_root,
    }))
}

fn compute_smart(input: &LayoutInput) -> Result<Arrangement, CanvasError> {
    if input.roots.is_empty()
        || (input.roots.len() < 2 && !matches!(&input.scope, ArrangeScope::All))
    {
        return Ok(Arrangement::default());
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
    let group_gap = node_gap.max(rank_gap) * 1.5;

    let mut roots_by_name = HashMap::with_capacity(input.roots.len());
    let mut roles = Vec::with_capacity(input.roots.len());
    let mut sort_keys = Vec::with_capacity(input.roots.len());
    let mut world = Vec::with_capacity(input.roots.len());
    let mut parents = Vec::with_capacity(input.roots.len());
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
        world.push(world_position_in(input, root.as_str())?);
        parents.push(parent_world_position(input, root)?);
    }

    let mut lifted: HashMap<(usize, usize), LiftedEdge> = HashMap::new();
    for edge in &input.edges {
        let Some(source) = lift_to_root(input, &roots_by_name, &edge.source) else {
            continue;
        };
        let Some(target) = lift_to_root(input, &roots_by_name, &edge.target) else {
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

    let global_hubs = attach_hub_header_to_components(
        &mut components,
        &hub_roots,
        &lifted,
        &widths,
        &heights,
        &roles,
        &sort_keys,
        node_gap,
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
        .map(|component| (component.width + group_gap) * (component.height + group_gap))
        .sum();
    let isolated_area: f64 = buckets
        .iter()
        .map(|bucket| (bucket.width + group_gap) * (bucket.height + group_gap))
        .sum();
    let widest = components
        .iter()
        .map(|component| component.width)
        .chain(buckets.iter().map(|bucket| bucket.width))
        .chain(global_hub_component.iter().map(|hub| hub.width))
        .fold(0.0_f64, f64::max);
    let row_width = widest.max(((flow_area + isolated_area) * aspect).sqrt());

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
        y = hub_component.height + group_gap;
    }

    let mut x = 0.0;
    let mut row_height = 0.0;
    for component in &components {
        if x > 0.0 && x + component.width > row_width {
            x = 0.0;
            y += row_height + group_gap;
            row_height = 0.0;
        }
        for (root, node_x, node_y) in &component.nodes {
            layout.insert(*root, (x + node_x, y + node_y));
        }
        x += component.width + group_gap;
        row_height = row_height.max(component.height);
    }
    let flow_bottom = if components.is_empty() && global_hub_component.is_none() {
        0.0
    } else if components.is_empty() {
        y
    } else {
        y + row_height
    };

    let mut isolated_x = 0.0;
    let mut isolated_y = if components.is_empty() && global_hub_component.is_none() {
        0.0
    } else {
        flow_bottom + group_gap
    };
    let mut isolated_row_height = 0.0;
    for bucket in &buckets {
        if isolated_x > 0.0 && isolated_x + bucket.width > row_width {
            isolated_x = 0.0;
            isolated_y += isolated_row_height + group_gap;
            isolated_row_height = 0.0;
        }
        for (root, node_x, node_y) in &bucket.nodes {
            layout.insert(*root, (isolated_x + node_x, isolated_y + node_y));
        }
        isolated_x += bucket.width + group_gap;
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
        let parent = parents
            .get(index)
            .copied()
            .ok_or(CanvasError::InvalidCommand)?;
        let world_x = snap_coordinate(origin_x + local_x, input.snap_grid);
        let world_y = snap_coordinate(origin_y + local_y, input.snap_grid);
        positions.push((
            root.clone(),
            Point::new(world_x - parent.x(), world_y - parent.y())?,
        ));
    }
    Ok(Arrangement {
        positions,
        groups: input.groups.clone(),
        measured: input.measured.clone(),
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

    let sequence_edge_count = lifted
        .values()
        .filter(|edge| {
            edge.sequence > 0 && member.contains(&edge.source) && member.contains(&edge.target)
        })
        .count();

    if ranks.len() >= SEQUENCE_WRAP_MIN_RANKS && sequence_edge_count >= SEQUENCE_WRAP_MIN_EDGES {
        return layout_wrapped_ranks(&ranks, node_gap, rank_gap);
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

fn layout_wrapped_ranks(
    ranks: &[(f64, Vec<SmartEntry>)],
    node_gap: f64,
    rank_gap: f64,
) -> Result<Option<SmartComponent>, CanvasError> {
    let columns = SEQUENCE_WRAP_COLUMNS.min(ranks.len());
    let mut column_widths = vec![0.0_f64; columns];
    for (rank_index, (_, entries)) in ranks.iter().enumerate() {
        let column = rank_index % columns;
        for entry in entries {
            if let Some(slot) = column_widths.get_mut(column) {
                *slot = slot.max(entry.width);
            }
        }
    }
    let mut column_xs = Vec::with_capacity(columns);
    let mut cursor_x = 0.0_f64;
    for width in &column_widths {
        column_xs.push(cursor_x);
        cursor_x += width + rank_gap;
    }
    let total_width = (cursor_x - rank_gap).max(0.0);
    let row_count = ranks.len().div_ceil(columns);
    let mut row_heights = vec![0.0_f64; row_count];
    for (rank_index, (_, entries)) in ranks.iter().enumerate() {
        let row = rank_index / columns;
        let mut rank_height = 0.0_f64;
        for (index, entry) in entries.iter().enumerate() {
            if index > 0 {
                rank_height += node_gap;
            }
            rank_height += entry.height;
        }
        if let Some(slot) = row_heights.get_mut(row) {
            *slot = slot.max(rank_height);
        }
    }
    let band_gap = node_gap + 64.0;
    let mut row_ys = Vec::with_capacity(row_count);
    let mut cursor_y = 0.0_f64;
    for height in &row_heights {
        row_ys.push(cursor_y);
        cursor_y += height + band_gap;
    }
    let total_height = (cursor_y - band_gap).max(0.0);
    let mut nodes = Vec::new();
    let mut min_root = usize::MAX;
    for (rank_index, (_, entries)) in ranks.iter().enumerate() {
        let row = rank_index / columns;
        let column = rank_index % columns;
        let rank_x = column_xs.get(column).copied().unwrap_or(0.0);
        let mut node_y = row_ys.get(row).copied().unwrap_or(0.0);
        for entry in entries {
            nodes.push((entry.root, rank_x, node_y));
            node_y += entry.height + node_gap;
            min_root = min_root.min(entry.root);
        }
    }
    if nodes.is_empty() {
        return Ok(None);
    }
    Ok(Some(SmartComponent {
        node_count: nodes.len(),
        nodes,
        width: total_width,
        height: total_height,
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

fn lift_to_root(input: &LayoutInput, roots: &HashMap<String, usize>, id: &NodeId) -> Option<usize> {
    let mut current = id.as_str().to_owned();
    let mut visited = HashSet::new();
    loop {
        if !visited.insert(current.clone()) {
            return None;
        }
        if let Some(index) = roots.get(&current) {
            return Some(*index);
        }
        let node = node_of(input, current.as_str())?;
        current = node.parent.clone()?;
    }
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

fn world_position_in(input: &LayoutInput, id: &str) -> Result<Point, CanvasError> {
    let mut current = id;
    let mut visited = HashSet::new();
    let mut x = 0.0;
    let mut y = 0.0;
    loop {
        if !visited.insert(current) {
            return Err(CanvasError::InvalidCommand);
        }
        let node = node_of(input, current).ok_or(CanvasError::InvalidCommand)?;
        let position = node.position.ok_or(CanvasError::InvalidCommand)?;
        x += position.x();
        y += position.y();
        match node.parent.as_deref() {
            Some(parent) => current = parent,
            None => return Point::new(x, y),
        }
    }
}

fn parent_world_position(input: &LayoutInput, id: &NodeId) -> Result<Point, CanvasError> {
    let node = node_of(input, id.as_str()).ok_or(CanvasError::InvalidCommand)?;
    match node.parent.as_deref() {
        Some(parent) => world_position_in(input, parent),
        None => Point::new(0.0, 0.0),
    }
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
            groups: Vec::new(),
            hints: HashMap::new(),
            snap_grid: None,
        };
        let arrangement = compute_smart(&input).expect("single root smart selection is a no-op");
        assert!(arrangement.positions.is_empty());
    }
}
