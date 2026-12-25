use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::Instant;

use crate::document::{CanvasDocument, CanvasNode, CanvasNodeData, MediaNodeKind, NodeId, Point, Size};
use crate::error::CanvasError;
use crate::film::{FilmShot, film_order};
use crate::session::ViewPatch;
use crate::structure::selection_roots_v2;
use crate::zones::{ZoneCard, ZoneLink, place_in_zones};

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
    MediaAudio,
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
    FirstFrame,
    LastFrame,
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
    reference_links: Vec<(NodeId, NodeId)>,
    measured: HashMap<NodeId, Size>,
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

impl ArrangementInput {
    pub fn with_node_hints(mut self, hints: &[(NodeId, NodeLayoutHint)]) -> Self {
        let mut index = HashMap::with_capacity(hints.len());
        for (id, hint) in hints {
            index.insert(id.clone(), hint.clone());
        }
        self.input.hints = index;
        self
    }

    pub fn with_reference_links(mut self, reference_links: Vec<(NodeId, NodeId)>) -> Self {
        self.input.reference_links = reference_links;
        self
    }

    pub fn with_snap_grid(mut self, grid: Option<f64>) -> Self {
        self.input.snap_grid = grid.filter(|value| value.is_finite() && *value > 0.0);
        self
    }

    pub fn compute(self) -> Result<Arrangement, CanvasError> {
        let started = Instant::now();
        let input = self.input;
        let arrangement = match SelectionMode::from_scope(&input.scope) {
            Some(mode) => compute_selection(&input, mode)?,
            None => compute_smart(&input)?,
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
                fallback_role: stored_node_role(node),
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
        let mut roots: Vec<NodeId> = match &scope {
            ArrangeScope::All => nodes.iter().map(|node| node.id.clone()).collect(),
            ArrangeScope::Horizontal(selection)
            | ArrangeScope::Vertical(selection)
            | ArrangeScope::Grid(selection)
            | ArrangeScope::SmartSelection(selection) => selection_roots_v2(selection),
        };
        roots.sort();
        let input = LayoutInput {
            scope,
            nodes,
            index,
            edges,
            reference_links: Vec::new(),
            measured: sizes,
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

fn stored_node_role(node: &CanvasNode) -> SemanticNodeRole {
    match node.data() {
        CanvasNodeData::Media(media) => match media.inferred_kind() {
            MediaNodeKind::Audio => SemanticNodeRole::MediaAudio,
            MediaNodeKind::Image | MediaNodeKind::Video => SemanticNodeRole::Media,
        },
        CanvasNodeData::Note(_) => SemanticNodeRole::Note,
    }
}

fn compute_selection(
    input: &LayoutInput,
    mode: SelectionMode,
) -> Result<Arrangement, CanvasError> {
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

fn compute_smart(input: &LayoutInput) -> Result<Arrangement, CanvasError> {
    if input.roots.is_empty()
        || (input.roots.len() < 2 && !matches!(&input.scope, ArrangeScope::All))
    {
        return Ok(Arrangement::default());
    }
    let mut cards = Vec::with_capacity(input.roots.len());
    let mut index: HashMap<&NodeId, usize> = HashMap::with_capacity(input.roots.len());
    for root in &input.roots {
        let node = node_of(input, root.as_str()).ok_or(CanvasError::InvalidCommand)?;
        let size = input
            .measured
            .get(root)
            .ok_or(CanvasError::MissingDimensions)?;
        index.insert(root, cards.len());
        cards.push(ZoneCard {
            role: node_role(input, node),
            title: input.hints.get(root).map_or("", NodeLayoutHint::sort_key),
            width: size.width(),
            height: size.height(),
        });
    }
    let links: Vec<ZoneLink> = input
        .edges
        .iter()
        .filter_map(|edge| {
            Some(ZoneLink {
                source: *index.get(&edge.source)?,
                target: *index.get(&edge.target)?,
                purpose: edge.purpose,
            })
        })
        .collect();
    let mut reference_users: BTreeMap<&NodeId, Vec<usize>> = BTreeMap::new();
    for (reference, user) in &input.reference_links {
        if let Some(&user) = index.get(user) {
            reference_users.entry(reference).or_default().push(user);
        }
    }
    let reference_users: Vec<Vec<usize>> = reference_users.into_values().collect();
    let film: Vec<usize> = canvas_film_order(input, &HashMap::new())
        .into_iter()
        .filter_map(|id| index.get(id).copied())
        .collect();
    let local = place_in_zones(&cards, &links, &reference_users, &film);
    place_keeping_film_order(input, &local, &film)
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
    let place_at = |anchor: (f64, f64)| -> Result<Vec<(NodeId, Point)>, CanvasError> {
        let left = snap_coordinate(anchor.0, input.snap_grid);
        let top = snap_coordinate(anchor.1, input.snap_grid);
        input
            .roots
            .iter()
            .zip(local)
            .map(|(root, (local_x, local_y))| {
                let x = snap_coordinate(left + (local_x - base.0), input.snap_grid);
                let y = snap_coordinate(top + (local_y - base.1), input.snap_grid);
                Ok((root.clone(), Point::new(x, y)?))
            })
            .collect()
    };
    let current_order = canvas_film_order(input, &HashMap::new());
    let keeps_film_order = |positions: &[(NodeId, Point)]| {
        let moved: HashMap<&NodeId, Point> = positions
            .iter()
            .map(|(id, position)| (id, *position))
            .collect();
        canvas_film_order(input, &moved) == current_order
    };
    let preferred = place_at(top_left(&world))?;
    if keeps_film_order(&preferred) {
        return Ok(Arrangement {
            positions: preferred,
            film_order_conflict: false,
        });
    }
    let mut allowed_overlaps = None;
    for &video in videos {
        let (Some((world_x, world_y)), Some((local_x, local_y))) =
            (world.get(video), local.get(video))
        else {
            continue;
        };
        let positions = place_at((world_x - (local_x - base.0), world_y - (local_y - base.1)))?;
        if !keeps_film_order(&positions) {
            continue;
        }
        let allowed = *allowed_overlaps
            .get_or_insert_with(|| overlapped_unselected_cards(input, &preferred));
        if overlapped_unselected_cards(input, &positions) <= allowed {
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

fn overlapped_unselected_cards(input: &LayoutInput, positions: &[(NodeId, Point)]) -> usize {
    let selected: HashSet<&NodeId> = positions.iter().map(|(id, _)| id).collect();
    let selected_cards: Vec<(Point, Size)> = positions
        .iter()
        .filter_map(|(id, position)| Some((*position, *input.measured.get(id)?)))
        .collect();
    input
        .nodes
        .iter()
        .filter(|node| !selected.contains(&node.id))
        .filter_map(|node| {
            let size = input.measured.get(&node.id).copied().or(node.size)?;
            Some((node.position, size))
        })
        .filter(|(position, size)| {
            selected_cards
                .iter()
                .any(|(selected_position, selected_size)| {
                    position.x() < selected_position.x() + selected_size.width()
                        && selected_position.x() < position.x() + size.width()
                        && position.y() < selected_position.y() + selected_size.height()
                        && selected_position.y() < position.y() + size.height()
                })
        })
        .count()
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
