use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::time::Instant;

use rust_sugiyama::configure::{Config, CrossingMinimization, RankingType};
use rust_sugiyama::from_vertices_and_edges;

use crate::document::{CanvasDocumentV2, CanvasNodeType, NodeId, Point, Size};
use crate::error::CanvasError;
use crate::session::ViewPatch;
use crate::structure::selection_roots_v2;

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

fn compute_smart(input: &LayoutInput) -> Result<Arrangement, CanvasError> {
    if input.roots.is_empty() {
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

    let mut components = Vec::new();
    if !connected_roots.is_empty() {
        let mut vertex_of = HashMap::with_capacity(connected_roots.len());
        let mut vertices = Vec::with_capacity(connected_roots.len());
        for (local, root) in connected_roots.iter().enumerate() {
            let width = widths.get(*root).copied().ok_or(CanvasError::InvalidCommand)?;
            let height = heights
                .get(*root)
                .copied()
                .ok_or(CanvasError::InvalidCommand)?;
            vertex_of.insert(*root, local as u32);
            vertices.push((local as u32, (height, width)));
        }
        let mut edges = Vec::with_capacity(lifted.len());
        for edge in lifted.values() {
            let source = *vertex_of
                .get(&edge.source)
                .ok_or(CanvasError::InvalidCommand)?;
            let target = *vertex_of
                .get(&edge.target)
                .ok_or(CanvasError::InvalidCommand)?;
            edges.push((source, target));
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
                &connected_roots,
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
        .fold(0.0_f64, f64::max);
    let row_width = widest.max(((flow_area + isolated_area) * aspect).sqrt());

    components.sort_by(|left, right| {
        right
            .node_count
            .cmp(&left.node_count)
            .then(left.min_root.cmp(&right.min_root))
    });

    let mut layout: HashMap<usize, (f64, f64)> = HashMap::with_capacity(input.roots.len());
    let mut x = 0.0;
    let mut y = 0.0;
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
    let flow_bottom = if components.is_empty() {
        0.0
    } else {
        y + row_height
    };

    let mut isolated_x = 0.0;
    let mut isolated_y = if components.is_empty() {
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

    let origin_x = world
        .iter()
        .map(Point::x)
        .fold(f64::INFINITY, f64::min);
    let origin_y = world
        .iter()
        .map(Point::y)
        .fold(f64::INFINITY, f64::min);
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
            width: widths.get(root).copied().ok_or(CanvasError::InvalidCommand)?,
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

    let mut successors: HashMap<usize, Vec<(usize, f64)>> = HashMap::new();
    let mut predecessors: HashMap<usize, Vec<usize>> = HashMap::new();
    for edge in lifted.values() {
        if member.contains(&edge.source) && member.contains(&edge.target) {
            successors
                .entry(edge.source)
                .or_default()
                .push((edge.target, edge.bias()));
            predecessors
                .entry(edge.target)
                .or_default()
                .push(edge.source);
        }
    }
    let sizes: HashMap<usize, f64> = ranks
        .iter()
        .flat_map(|(_, entries)| entries.iter())
        .map(|entry| (entry.root, entry.height))
        .collect();

    for rank_index in (0..ranks.len()).rev() {
        let centers = rank_centers(&ranks, node_gap);
        let Some((_, entries)) = ranks.get(rank_index) else {
            return Err(CanvasError::InvalidCommand);
        };
        let mut keys = HashMap::with_capacity(entries.len());
        for entry in entries {
            let mut values = Vec::new();
            if let Some(neighbors) = successors.get(&entry.root) {
                for (neighbor, bias) in neighbors {
                    if let (Some(center), Some(height)) =
                        (centers.get(neighbor).copied(), sizes.get(neighbor).copied())
                    {
                        values.push(center + bias * height);
                    }
                }
            }
            keys.insert(entry.root, average(&values));
        }
        let Some((_, entries)) = ranks.get_mut(rank_index) else {
            return Err(CanvasError::InvalidCommand);
        };
        sort_rank(entries, &keys);
    }

    for rank_index in 0..ranks.len() {
        let centers = rank_centers(&ranks, node_gap);
        let Some((_, entries)) = ranks.get(rank_index) else {
            return Err(CanvasError::InvalidCommand);
        };
        let mut keys = HashMap::with_capacity(entries.len());
        for entry in entries {
            let mut values = Vec::new();
            if let Some(neighbors) = predecessors.get(&entry.root) {
                for neighbor in neighbors {
                    if let Some(center) = centers.get(neighbor).copied() {
                        values.push(center);
                    }
                }
            }
            keys.insert(entry.root, average(&values));
        }
        let Some((_, entries)) = ranks.get_mut(rank_index) else {
            return Err(CanvasError::InvalidCommand);
        };
        sort_rank(entries, &keys);
    }

    let rank_heights: Vec<f64> = ranks
        .iter()
        .map(|(_, entries)| {
            let mut height = 0.0;
            for (index, entry) in entries.iter().enumerate() {
                if index > 0 {
                    height += node_gap;
                }
                height += entry.height;
            }
            height
        })
        .collect();
    let tallest = rank_heights.iter().copied().fold(0.0_f64, f64::max);
    let mut nodes = Vec::new();
    let mut rank_x = 0.0;
    let mut min_root = usize::MAX;
    for (rank_index, (_, entries)) in ranks.iter().enumerate() {
        let rank_height = rank_heights
            .get(rank_index)
            .copied()
            .ok_or(CanvasError::InvalidCommand)?;
        let mut max_width = 0.0_f64;
        let mut top = (tallest - rank_height) / 2.0;
        for entry in entries {
            nodes.push((entry.root, rank_x, top));
            top += entry.height + node_gap;
            max_width = max_width.max(entry.width);
            min_root = min_root.min(entry.root);
        }
        rank_x += max_width + rank_gap;
    }
    if nodes.is_empty() {
        return Ok(None);
    }
    Ok(Some(SmartComponent {
        node_count: nodes.len(),
        nodes,
        width: (rank_x - rank_gap).max(0.0),
        height: tallest,
        min_root,
    }))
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
        let width = widths.get(*root).copied().ok_or(CanvasError::InvalidCommand)?;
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

fn lift_to_root(
    input: &LayoutInput,
    roots: &HashMap<String, usize>,
    id: &NodeId,
) -> Option<usize> {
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

fn rank_centers(ranks: &[(f64, Vec<SmartEntry>)], node_gap: f64) -> HashMap<usize, f64> {
    let mut centers = HashMap::new();
    for (_, entries) in ranks {
        let mut top = 0.0;
        for entry in entries {
            centers.insert(entry.root, top + entry.height / 2.0);
            top += entry.height + node_gap;
        }
    }
    centers
}

fn average(values: &[f64]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    let sum: f64 = values.iter().sum();
    Some(sum / values.len() as f64)
}

fn sort_rank(entries: &mut [SmartEntry], keys: &HashMap<usize, Option<f64>>) {
    entries.sort_by(|left, right| {
        let left_key = quantized(keys.get(&left.root).copied().flatten());
        let right_key = quantized(keys.get(&right.root).copied().flatten());
        match (left_key, right_key) {
            (Some(left_key), Some(right_key)) => left_key
                .cmp(&right_key)
                .then_with(|| left.role.cmp(&right.role))
                .then_with(|| left.sort_key.cmp(&right.sort_key))
                .then_with(|| left.vertical.total_cmp(&right.vertical))
                .then(left.root.cmp(&right.root)),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        }
    });
}

fn quantized(value: Option<f64>) -> Option<i64> {
    value.map(|number| (number * 100.0).round() as i64)
}

fn snap_coordinate(value: f64, grid: Option<f64>) -> f64 {
    match grid {
        Some(grid) => {
            let snapped = (value / grid).round() * grid;
            if snapped.is_finite() {
                snapped
            } else {
                value
            }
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
