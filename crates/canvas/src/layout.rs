use std::collections::{HashMap, HashSet};
use std::time::Instant;

use rust_sugiyama::configure::{Config, CrossingMinimization, RankingType};
use rust_sugiyama::from_vertices_and_edges;

use crate::document::{CanvasDocument, CanvasDocumentV2, CanvasNodeType, NodeId, Point, Size};
use crate::error::CanvasError;
use crate::session::{Edit, ViewPatch};
use crate::structure::{fit_group_bounds, selection_roots, selection_roots_v2};

#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum ArrangeScope {
    All,
    Horizontal(Vec<NodeId>),
    Vertical(Vec<NodeId>),
    Grid(Vec<NodeId>),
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
    draggable: bool,
}

#[derive(Clone, Debug)]
struct LayoutInput {
    scope: ArrangeScope,
    nodes: Vec<LayoutNode>,
    index: HashMap<String, usize>,
    edges: Vec<(NodeId, NodeId)>,
    measured: HashMap<NodeId, Size>,
    available: Option<Size>,
    roots: Vec<NodeId>,
    groups: Vec<NodeId>,
}

impl ArrangementInput {
    pub fn compute(self) -> Result<Arrangement, CanvasError> {
        let started = Instant::now();
        let input = self.input;
        let arrangement = match &input.scope {
            ArrangeScope::All => compute_all(&input)?,
            ArrangeScope::Horizontal(_) | ArrangeScope::Vertical(_) | ArrangeScope::Grid(_) => {
                compute_selection(&input)?
            }
        };
        logging::debug!(
            count = arrangement.positions.len(),
            duration_ms = started.elapsed().as_millis() as u64,
            "canvas arrangement completed"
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

    pub(crate) fn into_edit(self, document: &CanvasDocument) -> Result<Edit, CanvasError> {
        let mut edit = Edit::new();
        for (id, position) in &self.positions {
            let node = document.node(id).ok_or(CanvasError::InvalidCommand)?;
            if node.position() == Some(*position) {
                continue;
            }
            if node.position().is_none() {
                return Err(CanvasError::InvalidCommand);
            }
            edit.set_node_field(
                document,
                id,
                &["position", "x"],
                Some(serde_json::Value::from(position.x())),
            )?;
            edit.set_node_field(
                document,
                id,
                &["position", "y"],
                Some(serde_json::Value::from(position.y())),
            )?;
        }
        if !self.groups.is_empty() {
            let mut staged = document.clone();
            drop(edit.apply(&mut staged, true));
            let groups: HashSet<NodeId> = self.groups.iter().cloned().collect();
            fit_group_bounds(&staged, &groups, &self.measured, &mut edit)?;
        }
        Ok(edit)
    }
}

impl CanvasDocument {
    pub fn arrangement_input(
        &self,
        scope: ArrangeScope,
        measured: &[(NodeId, Size)],
        available: Option<Size>,
    ) -> Result<ArrangementInput, CanvasError> {
        let mut sizes = HashMap::new();
        for (id, size) in measured {
            if sizes.insert(id.clone(), *size).is_some() {
                return Err(CanvasError::InvalidCommand);
            }
        }
        let mut nodes = Vec::with_capacity(self.nodes().len());
        for node in self.nodes() {
            let parent = node.parent();
            if matches!(&scope, ArrangeScope::All)
                && let Some(parent) = parent
            {
                NodeId::parse(parent).map_err(|_| CanvasError::InvalidCommand)?;
            }
            nodes.push(LayoutNode {
                id: node.id().clone(),
                parent: parent.map(str::to_owned),
                position: node.position(),
                is_group: node.node_type() == Some("canvasGroup"),
                draggable: node
                    .fields()
                    .get("draggable")
                    .and_then(serde_json::Value::as_bool)
                    != Some(false),
            });
        }
        let edges = self
            .edges()
            .iter()
            .map(|edge| (edge.source().clone(), edge.target().clone()))
            .collect();
        let roots = match &scope {
            ArrangeScope::All => nodes
                .iter()
                .filter(|node| node.parent.is_none())
                .map(|node| node.id.clone())
                .collect(),
            ArrangeScope::Horizontal(selection)
            | ArrangeScope::Vertical(selection)
            | ArrangeScope::Grid(selection) => selection_roots(self, selection)?,
        };
        let index = nodes
            .iter()
            .enumerate()
            .map(|(position, node)| (node.id.as_str().to_owned(), position))
            .collect();
        let mut input = LayoutInput {
            scope,
            nodes,
            index,
            edges,
            measured: sizes,
            available,
            roots,
            groups: Vec::new(),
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
                if node.position.is_none() {
                    return Err(CanvasError::InvalidCommand);
                }
                if !node.draggable {
                    return Err(CanvasError::NotMovable);
                }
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
                draggable: true,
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
            .map(|line| (line.source().clone(), line.target().clone()))
            .collect();
        let roots = match &scope {
            ArrangeScope::All => nodes
                .iter()
                .filter(|node| node.parent.is_none())
                .map(|node| node.id.clone())
                .collect(),
            ArrangeScope::Horizontal(selection)
            | ArrangeScope::Vertical(selection)
            | ArrangeScope::Grid(selection) => selection_roots_v2(self, selection),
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
    let horizontal = matches!(input.scope, ArrangeScope::Horizontal(_));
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
    let columns = match &input.scope {
        ArrangeScope::Horizontal(_) => items.len(),
        ArrangeScope::Vertical(_) => 1,
        ArrangeScope::Grid(_) => (items.len() as f64).sqrt().ceil() as usize,
        ArrangeScope::All => 1,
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
        let mode = match &input.scope {
            ArrangeScope::Horizontal(_) => 0,
            ArrangeScope::Vertical(_) => 1,
            ArrangeScope::Grid(_) => 2,
            ArrangeScope::All => 2,
        };
        let world_x = column_positions[column]
            + if mode == 1 {
                (column_widths[column] - size.width()) / 2.0
            } else {
                0.0
            };
        let world_y = row_positions[row]
            + if mode == 0 {
                (row_heights[row] - size.height()) / 2.0
            } else {
                0.0
            };
        let position = Point::new(world_x - parent.x(), world_y - parent.y())?;
        positions.push((node.id.clone(), position));
    }
    Ok(Arrangement {
        positions,
        groups: input.groups.clone(),
        measured: input.measured.clone(),
    })
}

fn compute_all(input: &LayoutInput) -> Result<Arrangement, CanvasError> {
    if input.roots.is_empty() {
        return Ok(Arrangement::default());
    }
    let mut widths = input
        .roots
        .iter()
        .map(|id| input.measured.get(id).map(Size::width))
        .collect::<Option<Vec<_>>>()
        .ok_or(CanvasError::MissingDimensions)?;
    let mut heights = input
        .roots
        .iter()
        .map(|id| input.measured.get(id).map(Size::height))
        .collect::<Option<Vec<_>>>()
        .ok_or(CanvasError::MissingDimensions)?;
    widths.sort_by(f64::total_cmp);
    heights.sort_by(f64::total_cmp);
    let node_gap = (heights[heights.len() / 2] / 4.0).clamp(96.0, 160.0);
    let rank_gap = (widths[widths.len() / 2] / 2.0).clamp(160.0, 320.0);
    let group_gap = node_gap.max(rank_gap) * 1.5;

    let mut root_index = HashMap::new();
    let mut vertices = Vec::with_capacity(input.roots.len());
    for (index, root) in input.roots.iter().enumerate() {
        root_index.insert(root.clone(), index as u32);
        let size = input
            .measured
            .get(root)
            .ok_or(CanvasError::MissingDimensions)?;
        vertices.push((index as u32, (size.height(), size.width())));
    }
    let mut edges = HashSet::new();
    for (source, target) in &input.edges {
        let source = root_of(input, source)?;
        let target = root_of(input, target)?;
        if source != target {
            let source = root_index
                .get(&source)
                .copied()
                .ok_or(CanvasError::InvalidCommand)?;
            let target = root_index
                .get(&target)
                .copied()
                .ok_or(CanvasError::InvalidCommand)?;
            edges.insert((source, target));
        }
    }
    let mut edges: Vec<(u32, u32)> = edges.into_iter().collect();
    edges.sort_unstable();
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
    let aspect = input
        .available
        .map(|size| (size.width() / size.height()).clamp(0.75, 2.0))
        .unwrap_or(1.6);
    let mut packed = Vec::new();
    for (layout, _, _) in layouts {
        let mut raw = Vec::new();
        let mut rank_lefts = HashMap::new();
        for (index, (node_x, node_y)) in layout {
            let root = input.roots.get(index).ok_or(CanvasError::InvalidCommand)?;
            let size = input
                .measured
                .get(root)
                .ok_or(CanvasError::MissingDimensions)?;
            let left = node_y - size.width() / 2.0;
            let top = node_x - size.height() / 2.0;
            rank_lefts
                .entry(node_y.to_bits())
                .and_modify(|current: &mut f64| *current = current.min(left))
                .or_insert(left);
            raw.push((root.clone(), top, node_y.to_bits()));
        }
        if raw.is_empty() {
            continue;
        }
        let mut entries = Vec::new();
        let mut min_x = f64::INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        for (root, top, rank) in raw {
            let left = *rank_lefts.get(&rank).ok_or(CanvasError::InvalidCommand)?;
            let size = input
                .measured
                .get(&root)
                .ok_or(CanvasError::MissingDimensions)?;
            min_x = min_x.min(left);
            min_y = min_y.min(top);
            max_x = max_x.max(left + size.width());
            max_y = max_y.max(top + size.height());
            entries.push((root, left, top));
        }
        packed.push((entries, min_x, min_y, max_x - min_x, max_y - min_y));
    }
    packed.sort_by_key(|(entries, _, _, _, _)| {
        entries
            .iter()
            .filter_map(|(root, _, _)| root_index.get(root).copied())
            .min()
            .unwrap_or(u32::MAX)
    });
    let area = packed
        .iter()
        .map(|(_, _, _, width, height)| (width + group_gap) * (height + group_gap))
        .sum::<f64>();
    let row_width = packed
        .iter()
        .map(|(_, _, _, width, _)| *width)
        .fold(0.0_f64, f64::max)
        .max((area * aspect).sqrt());
    let origin_x = input
        .nodes
        .iter()
        .filter(|node| node.parent.is_none())
        .filter_map(|node| node.position.map(|point| point.x()))
        .fold(f64::INFINITY, f64::min);
    let origin_y = input
        .nodes
        .iter()
        .filter(|node| node.parent.is_none())
        .filter_map(|node| node.position.map(|point| point.y()))
        .fold(f64::INFINITY, f64::min);
    let mut positions = Vec::new();
    let mut x = 0.0;
    let mut y = 0.0;
    let mut row_height = 0.0;
    for (entries, min_x, min_y, component_width, component_height) in packed {
        if x > 0.0 && x + component_width > row_width {
            x = 0.0;
            y += row_height + group_gap;
            row_height = 0.0;
        }
        for (root, left, top) in entries {
            positions.push((
                root,
                Point::new(origin_x + x + left - min_x, origin_y + y + top - min_y)?,
            ));
        }
        x += component_width + group_gap;
        row_height = row_height.max(component_height);
    }
    positions.sort_by_key(|(id, _)| root_index.get(id).copied().unwrap_or(u32::MAX));
    if positions.len() != input.roots.len() {
        return Err(CanvasError::InvalidCommand);
    }
    Ok(Arrangement {
        positions,
        groups: Vec::new(),
        measured: input.measured.clone(),
    })
}

fn node_of<'a>(input: &'a LayoutInput, id: &str) -> Option<&'a LayoutNode> {
    input
        .index
        .get(id)
        .and_then(|position| input.nodes.get(*position))
}

fn root_of(input: &LayoutInput, id: &NodeId) -> Result<NodeId, CanvasError> {
    let mut current = id.as_str();
    let mut visited = HashSet::new();
    loop {
        if !visited.insert(current) {
            return Err(CanvasError::InvalidCommand);
        }
        let node = node_of(input, current).ok_or(CanvasError::InvalidCommand)?;
        match node.parent.as_deref() {
            Some(parent) => current = parent,
            None => return Ok(node.id.clone()),
        }
    }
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
