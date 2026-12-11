use std::collections::{HashMap, HashSet};

use serde_json::{Map, Value};
use uuid::Uuid;

use crate::document::{CanvasDocument, CanvasDocumentV2, Edge, EdgeId, Node, NodeId, Point, Size};
use crate::error::CanvasError;
use crate::session::{CanvasCommand, Edit};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewConnection {
    source: NodeId,
    source_handle: String,
    target: NodeId,
    target_handle: String,
}

impl NewConnection {
    pub fn new(
        source: NodeId,
        source_handle: String,
        target: NodeId,
        target_handle: String,
    ) -> Result<Self, CanvasError> {
        if source_handle.is_empty() || target_handle.is_empty() {
            return Err(CanvasError::InvalidCommand);
        }
        Ok(Self {
            source,
            source_handle,
            target,
            target_handle,
        })
    }

    pub(crate) fn source(&self) -> &NodeId {
        &self.source
    }

    pub(crate) fn source_handle(&self) -> &str {
        &self.source_handle
    }

    pub(crate) fn target(&self) -> &NodeId {
        &self.target
    }

    pub(crate) fn target_handle(&self) -> &str {
        &self.target_handle
    }
}

pub(crate) fn selection_roots(
    document: &CanvasDocument,
    selection: &[NodeId],
) -> Result<Vec<NodeId>, CanvasError> {
    let selected: HashSet<&NodeId> = selection.iter().collect();
    let mut roots = Vec::new();
    let mut seen = HashSet::new();
    for id in selection {
        if !seen.insert(id.clone()) {
            continue;
        }
        let mut is_root = true;
        let mut visited = HashSet::new();
        visited.insert(id.clone());
        if let Some(mut node) = document.node(id) {
            while let Some(parent) = parent_node(document, node) {
                if selected.contains(parent.id()) {
                    is_root = false;
                    break;
                }
                if !visited.insert(parent.id().clone()) {
                    break;
                }
                node = parent;
            }
        }
        if is_root {
            roots.push(id.clone());
        }
    }
    Ok(roots)
}

pub(crate) fn selection_tree(
    document: &CanvasDocument,
    selection: &[NodeId],
) -> Result<Vec<NodeId>, CanvasError> {
    let mut children: HashMap<&str, Vec<&NodeId>> = HashMap::new();
    for node in document.nodes() {
        if let Some(parent) = node.parent() {
            children.entry(parent).or_default().push(node.id());
        }
    }
    let roots = selection_roots(document, selection)?;
    let mut pending: Vec<&NodeId> = roots.iter().chain(selection).rev().collect();
    let mut result = Vec::new();
    let mut visited = HashSet::new();
    while let Some(id) = pending.pop() {
        if !visited.insert(id) {
            continue;
        }
        result.push(id.clone());
        if let Some(descendants) = children.get(id.as_str()) {
            pending.extend(descendants.iter().rev().copied());
        }
    }
    Ok(result)
}

pub(crate) fn world_position(document: &CanvasDocument, id: &NodeId) -> Result<Point, CanvasError> {
    let mut node = document.node(id).ok_or(CanvasError::InvalidCommand)?;
    let position = node.position().ok_or(CanvasError::InvalidCommand)?;
    let mut x = position.x();
    let mut y = position.y();
    let mut visited = HashSet::new();
    visited.insert(id.clone());
    while let Some(parent_name) = node.parent() {
        let parent_id = NodeId::parse(parent_name).map_err(|_| CanvasError::InvalidCommand)?;
        let parent = document
            .node(&parent_id)
            .ok_or(CanvasError::InvalidCommand)?;
        if !visited.insert(parent.id().clone()) {
            return Err(CanvasError::InvalidCommand);
        }
        let parent_position = parent.position().ok_or(CanvasError::InvalidCommand)?;
        x += parent_position.x();
        y += parent_position.y();
        node = parent;
    }
    Point::new(x, y)
}

pub(crate) fn selection_tree_v2(document: &CanvasDocumentV2, selection: &[NodeId]) -> Vec<NodeId> {
    let mut children: HashMap<&NodeId, Vec<&NodeId>> = HashMap::new();
    for node in document.nodes() {
        if let Some(parent) = node.parent() {
            children.entry(parent).or_default().push(node.id());
        }
    }
    let roots = selection_roots_v2(document, selection);
    let mut pending: Vec<&NodeId> = roots.iter().chain(selection).rev().collect();
    let mut result = Vec::new();
    let mut visited = HashSet::new();
    while let Some(id) = pending.pop() {
        if !visited.insert(id) {
            continue;
        }
        result.push(id.clone());
        if let Some(descendants) = children.get(id) {
            pending.extend(descendants.iter().rev().copied());
        }
    }
    result
}

pub(crate) fn selection_roots_v2(document: &CanvasDocumentV2, selection: &[NodeId]) -> Vec<NodeId> {
    let selected: HashSet<&NodeId> = selection.iter().collect();
    let mut roots = Vec::new();
    let mut seen = HashSet::new();
    for id in selection {
        if !seen.insert(id.clone()) {
            continue;
        }
        let mut is_root = true;
        let mut visited = HashSet::new();
        visited.insert(id.clone());
        if let Some(mut node) = document.node(id) {
            while let Some(parent) = node.parent() {
                if selected.contains(parent) {
                    is_root = false;
                    break;
                }
                if !visited.insert(parent.clone()) {
                    break;
                }
                let Some(next) = document.node(parent) else {
                    break;
                };
                node = next;
            }
        }
        if is_root {
            roots.push(id.clone());
        }
    }
    roots
}

pub(crate) fn world_position_v2(
    document: &CanvasDocumentV2,
    id: &NodeId,
) -> Result<Point, CanvasError> {
    let mut node = document.node(id).ok_or(CanvasError::InvalidCommand)?;
    let mut x = node.position().x();
    let mut y = node.position().y();
    let mut visited = HashSet::new();
    visited.insert(id.clone());
    while let Some(parent) = node.parent() {
        if !visited.insert(parent.clone()) {
            return Err(CanvasError::InvalidCommand);
        }
        let parent_node = document.node(parent).ok_or(CanvasError::InvalidCommand)?;
        x += parent_node.position().x();
        y += parent_node.position().y();
        node = parent_node;
    }
    Point::new(x, y)
}

pub(crate) fn fit_group_bounds(
    document: &CanvasDocument,
    groups: &HashSet<NodeId>,
    measured: &HashMap<NodeId, Size>,
    edit: &mut Edit,
) -> Result<(), CanvasError> {
    if groups.is_empty() {
        return Ok(());
    }
    let mut order = Vec::new();
    for id in groups {
        let Some(index) = document.node_index(id) else {
            continue;
        };
        order.push((ancestors(document, id).len(), index, id.clone()));
    }
    order.sort_by(|left, right| right.0.cmp(&left.0).then(left.1.cmp(&right.1)));
    let mut base = document.clone();
    let mut computed_sizes: HashMap<NodeId, Size> = HashMap::new();
    for (_, _, id) in order {
        let children: Vec<NodeId> = document
            .nodes()
            .iter()
            .filter(|node| node.parent() == Some(id.as_str()))
            .map(|node| node.id().clone())
            .collect();
        if children.is_empty() {
            continue;
        }
        let group_position = base
            .node(&id)
            .and_then(Node::position)
            .ok_or(CanvasError::InvalidCommand)?;
        let mut min_x = f64::INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_right = f64::NEG_INFINITY;
        let mut max_bottom = f64::NEG_INFINITY;
        let mut layouts = Vec::with_capacity(children.len());
        for child_id in children {
            let child_position = base
                .node(&child_id)
                .and_then(Node::position)
                .ok_or(CanvasError::InvalidCommand)?;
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
        let size = Size::new(max_right - left + 24.0, max_bottom - top + 24.0)
            .map_err(|_| CanvasError::InvalidCommand)?;
        if left != 0.0 || top != 0.0 {
            let group_target = Point::new(group_position.x() + left, group_position.y() + top)?;
            plan_position(edit, &mut base, &id, group_target)?;
            for (child_id, child_position) in layouts {
                let child_target = Point::new(child_position.x() - left, child_position.y() - top)?;
                plan_position(edit, &mut base, &child_id, child_target)?;
            }
        }
        plan_style_size(edit, &mut base, &id, size)?;
        computed_sizes.insert(id, size);
    }
    Ok(())
}

pub(crate) fn plan_structure(
    document: &CanvasDocument,
    command: CanvasCommand,
) -> Result<Edit, CanvasError> {
    match command {
        CanvasCommand::AddNode {
            id,
            node_type,
            position,
            data,
            parent,
        } => plan_add_node(document, id, node_type, position, data, parent),
        CanvasCommand::DeleteNodes { ids } => plan_delete_nodes(document, ids),
        CanvasCommand::ResizeNodes { sizes } => plan_resize_nodes(document, sizes),
        CanvasCommand::Connect { connections } => plan_connect(document, connections),
        CanvasCommand::DeleteEdges { ids } => plan_delete_edges(document, ids),
        CanvasCommand::Group {
            ids,
            measured,
            label,
        } => plan_group(document, ids, measured, label),
        CanvasCommand::Ungroup { ids } => plan_ungroup(document, ids),
        CanvasCommand::MergeGroups { ids, measured } => plan_merge_groups(document, ids, measured),
        CanvasCommand::FinishGroupDrag { moves, measured } => {
            plan_finish_group_drag(document, moves, measured)
        }
        CanvasCommand::MoveNodes { .. }
        | CanvasCommand::RenameNodes { .. }
        | CanvasCommand::SetViewport { .. }
        | CanvasCommand::UpdateNodeData { .. }
        | CanvasCommand::DuplicateNodes { .. }
        | CanvasCommand::PatchNodeData { .. }
        | CanvasCommand::SetNodeStyle { .. }
        | CanvasCommand::Paste { .. }
        | CanvasCommand::Arrange { .. }
        | CanvasCommand::Batch { .. } => Err(CanvasError::InvalidCommand),
    }
}

fn plan_add_node(
    document: &CanvasDocument,
    id: Option<NodeId>,
    node_type: String,
    position: Point,
    data: Value,
    parent: Option<NodeId>,
) -> Result<Edit, CanvasError> {
    if node_type.is_empty() || !data.is_object() {
        return Err(CanvasError::InvalidCommand);
    }
    let id = match id {
        Some(id) => {
            if document.node(&id).is_some() {
                return Err(CanvasError::InvalidCommand);
            }
            id
        }
        None => {
            let mut id = NodeId::new();
            while document.node(&id).is_some() {
                id = NodeId::new();
            }
            id
        }
    };
    if let Some(parent) = &parent {
        document.node(parent).ok_or(CanvasError::NodeNotFound)?;
    }
    let mut fields = Map::new();
    fields.insert("id".to_owned(), Value::String(id.as_str().to_owned()));
    fields.insert("type".to_owned(), Value::String(node_type));
    fields.insert(
        "position".to_owned(),
        Value::Object(position_object(position)),
    );
    if let Some(parent) = parent {
        fields.insert(
            "parentNode".to_owned(),
            Value::String(parent.as_str().to_owned()),
        );
    }
    fields.insert("data".to_owned(), data);
    let node = Node::from_fields(fields)?;
    let mut edit = Edit::new();
    edit.insert_node(document.nodes().len(), node);
    Ok(edit)
}

fn plan_delete_nodes(document: &CanvasDocument, ids: Vec<NodeId>) -> Result<Edit, CanvasError> {
    let mut delete_set = HashSet::new();
    for id in &ids {
        if !delete_set.insert(id.clone()) {
            return Err(CanvasError::InvalidCommand);
        }
    }
    for id in &ids {
        let node = document.node(id).ok_or(CanvasError::NodeNotFound)?;
        if is_forbidden(node.fields(), "deletable") {
            return Err(CanvasError::InvalidCommand);
        }
    }
    let delete_names: HashSet<&str> = ids.iter().map(NodeId::as_str).collect();
    for node in document.nodes() {
        if delete_set.contains(node.id()) {
            continue;
        }
        if node
            .parent()
            .is_some_and(|parent| delete_names.contains(parent))
        {
            return Err(CanvasError::InvalidCommand);
        }
    }
    let mut edge_indices = Vec::new();
    for (index, edge) in document.edges().iter().enumerate() {
        if !delete_set.contains(edge.source()) && !delete_set.contains(edge.target()) {
            continue;
        }
        if is_forbidden(edge.fields(), "deletable") {
            return Err(CanvasError::InvalidCommand);
        }
        edge_indices.push(index);
    }
    let mut node_indices: Vec<usize> = ids
        .iter()
        .filter_map(|id| document.node_index(id))
        .collect();
    node_indices.sort_unstable_by(|left, right| right.cmp(left));
    edge_indices.sort_unstable_by(|left, right| right.cmp(left));
    let mut edit = Edit::new();
    for index in edge_indices {
        edit.remove_edge(document, index)?;
    }
    for index in node_indices {
        let node = document
            .nodes()
            .get(index)
            .ok_or(CanvasError::InvalidCommand)?;
        edit.remove_node(document, node.id())?;
    }
    Ok(edit)
}

fn plan_resize_nodes(
    document: &CanvasDocument,
    sizes: Vec<(NodeId, Size)>,
) -> Result<Edit, CanvasError> {
    let mut edit = Edit::new();
    let mut seen = HashSet::new();
    for (id, size) in sizes {
        if !seen.insert(id.clone()) {
            return Err(CanvasError::InvalidCommand);
        }
        document.node(&id).ok_or(CanvasError::NodeNotFound)?;
        edit.set_node_field(
            document,
            &id,
            &["style", "width"],
            Some(Value::String(pixel_value(size.width()))),
        )?;
        edit.set_node_field(
            document,
            &id,
            &["style", "height"],
            Some(Value::String(pixel_value(size.height()))),
        )?;
    }
    Ok(edit)
}

fn plan_connect(
    document: &CanvasDocument,
    connections: Vec<NewConnection>,
) -> Result<Edit, CanvasError> {
    let mut edit = Edit::new();
    let mut batch_seen = HashSet::new();
    let mut taken_ids = HashSet::new();
    let mut created = 0usize;
    for connection in connections {
        let source = document
            .node(connection.source())
            .ok_or(CanvasError::NodeNotFound)?;
        let target = document
            .node(connection.target())
            .ok_or(CanvasError::NodeNotFound)?;
        if is_forbidden(source.fields(), "connectable")
            || is_forbidden(target.fields(), "connectable")
        {
            return Err(CanvasError::InvalidCommand);
        }
        let key = (
            connection.source().clone(),
            connection.source_handle().to_owned(),
            connection.target().clone(),
            connection.target_handle().to_owned(),
        );
        if !batch_seen.insert(key) {
            continue;
        }
        let exists = document.edges().iter().any(|edge| {
            edge.source() == connection.source()
                && edge.target() == connection.target()
                && edge.source_handle() == Some(connection.source_handle())
                && edge.target_handle() == Some(connection.target_handle())
        });
        if exists {
            continue;
        }
        let edge_id = unique_edge_id(document, &taken_ids);
        taken_ids.insert(edge_id.clone());
        let mut fields = Map::new();
        fields.insert("id".to_owned(), Value::String(edge_id));
        fields.insert(
            "source".to_owned(),
            Value::String(connection.source().as_str().to_owned()),
        );
        fields.insert(
            "sourceHandle".to_owned(),
            Value::String(connection.source_handle().to_owned()),
        );
        fields.insert(
            "target".to_owned(),
            Value::String(connection.target().as_str().to_owned()),
        );
        fields.insert(
            "targetHandle".to_owned(),
            Value::String(connection.target_handle().to_owned()),
        );
        fields.insert("type".to_owned(), Value::String("default".to_owned()));
        fields.insert("data".to_owned(), Value::Object(Map::new()));
        let edge = Edge::from_fields(fields)?;
        edit.insert_edge(document.edges().len() + created, edge);
        created += 1;
    }
    Ok(edit)
}

fn plan_delete_edges(document: &CanvasDocument, ids: Vec<EdgeId>) -> Result<Edit, CanvasError> {
    let mut seen_ids = HashSet::new();
    for id in &ids {
        if !seen_ids.insert(id.clone()) {
            return Err(CanvasError::InvalidCommand);
        }
    }
    let mut indices = Vec::new();
    let mut seen_indices = HashSet::new();
    for id in &ids {
        let mut matches = document
            .edges()
            .iter()
            .enumerate()
            .filter(|(_, edge)| edge.id() == Some(id))
            .map(|(index, _)| index);
        let Some(index) = matches.next() else {
            return Err(CanvasError::EdgeNotFound);
        };
        if matches.next().is_some() {
            return Err(CanvasError::AmbiguousEdgeId);
        }
        let edge = document.edge_at(index).ok_or(CanvasError::InvalidCommand)?;
        if is_forbidden(edge.fields(), "deletable") {
            return Err(CanvasError::InvalidCommand);
        }
        if seen_indices.insert(index) {
            indices.push(index);
        }
    }
    indices.sort_unstable_by(|left, right| right.cmp(left));
    let mut edit = Edit::new();
    for index in indices {
        edit.remove_edge(document, index)?;
    }
    Ok(edit)
}

fn measured_map(measured: Vec<(NodeId, Size)>) -> Result<HashMap<NodeId, Size>, CanvasError> {
    let mut result = HashMap::new();
    for (id, size) in measured {
        if result.insert(id, size).is_some() {
            return Err(CanvasError::InvalidCommand);
        }
    }
    Ok(result)
}

fn plan_group(
    document: &CanvasDocument,
    ids: Vec<NodeId>,
    measured: Vec<(NodeId, Size)>,
    label: String,
) -> Result<Edit, CanvasError> {
    let roots = selection_roots(document, &ids)?;
    if roots.is_empty() {
        return Ok(Edit::new());
    }
    let measured = measured_map(measured)?;
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_right = f64::NEG_INFINITY;
    let mut max_bottom = f64::NEG_INFINITY;
    let mut placements = Vec::with_capacity(roots.len());
    for root in &roots {
        let position = world_position(document, root)?;
        let size = measured
            .get(root)
            .copied()
            .ok_or(CanvasError::MissingDimensions)?;
        min_x = min_x.min(position.x());
        min_y = min_y.min(position.y());
        max_right = max_right.max(position.x() + size.width());
        max_bottom = max_bottom.max(position.y() + size.height());
        placements.push((root.clone(), position));
    }
    let width = max_right - min_x;
    let height = max_bottom - min_y;
    let group_size =
        Size::new(width + 48.0, height + 64.0).map_err(|_| CanvasError::InvalidCommand)?;
    let common_parent = common_parent(document, &roots);
    let parent_offset = parent_world(document, common_parent)?;
    let group_world = Point::new(min_x - 24.0, min_y - 40.0)?;
    let group_position = Point::new(
        group_world.x() - parent_offset.x(),
        group_world.y() - parent_offset.y(),
    )?;
    let group_id = new_node_id(document);
    let mut fields = Map::new();
    fields.insert("id".to_owned(), Value::String(group_id.as_str().to_owned()));
    fields.insert("type".to_owned(), Value::String("canvasGroup".to_owned()));
    if let Some(parent) = common_parent {
        fields.insert("parentNode".to_owned(), Value::String(parent.to_owned()));
    }
    fields.insert(
        "position".to_owned(),
        Value::Object(position_object(group_position)),
    );
    fields.insert(
        "style".to_owned(),
        Value::Object(style_size_object(group_size)),
    );
    fields.insert("connectable".to_owned(), Value::Bool(false));
    fields.insert("expandParent".to_owned(), Value::Bool(false));
    fields.insert(
        "data".to_owned(),
        Value::Object(Map::from_iter([("label".to_owned(), Value::String(label))])),
    );
    let group = Node::from_fields(fields)?;
    let root_set: HashSet<&str> = roots.iter().map(NodeId::as_str).collect();
    let insert_index = document
        .nodes()
        .iter()
        .position(|node| root_set.contains(node.id().as_str()))
        .ok_or(CanvasError::InvalidCommand)?;
    let mut edit = Edit::new();
    edit.insert_node(insert_index, group);
    for (root, position) in placements {
        set_parent(&mut edit, document, &root, Some(&group_id))?;
        let relative = Point::new(
            position.x() - group_world.x(),
            position.y() - group_world.y(),
        )?;
        set_position(&mut edit, document, &root, relative)?;
        set_detach(&mut edit, document, &root)?;
    }
    Ok(edit)
}

fn plan_ungroup(document: &CanvasDocument, ids: Vec<NodeId>) -> Result<Edit, CanvasError> {
    let mut group_set = HashSet::new();
    for id in &ids {
        if document
            .node(id)
            .is_some_and(|node| node.node_type() == Some("canvasGroup"))
        {
            group_set.insert(id.clone());
        }
    }
    if group_set.is_empty() {
        return Ok(Edit::new());
    }
    for id in &group_set {
        if let Some(node) = document.node(id)
            && is_forbidden(node.fields(), "deletable")
        {
            return Err(CanvasError::InvalidCommand);
        }
    }
    let mut edit = Edit::new();
    for node in document.nodes() {
        if group_set.contains(node.id()) {
            continue;
        }
        let Some(parent) = node.parent() else {
            continue;
        };
        if !group_set.iter().any(|group| group.as_str() == parent) {
            continue;
        }
        let position = world_position(document, node.id())?;
        let target = nearest_unselected_ancestor(document, &group_set, node.id());
        let target_position = match &target {
            Some(id) => world_position(document, id)?,
            None => Point::new(0.0, 0.0)?,
        };
        set_parent(&mut edit, document, node.id(), target.as_ref())?;
        let relative = Point::new(
            position.x() - target_position.x(),
            position.y() - target_position.y(),
        )?;
        set_position(&mut edit, document, node.id(), relative)?;
        set_detach(&mut edit, document, node.id())?;
    }
    let mut edge_indices = Vec::new();
    for (index, edge) in document.edges().iter().enumerate() {
        if group_set.contains(edge.source()) || group_set.contains(edge.target()) {
            if is_forbidden(edge.fields(), "deletable") {
                return Err(CanvasError::InvalidCommand);
            }
            edge_indices.push(index);
        }
    }
    let mut node_indices: Vec<usize> = group_set
        .iter()
        .filter_map(|id| document.node_index(id))
        .collect();
    node_indices.sort_unstable_by(|left, right| right.cmp(left));
    edge_indices.sort_unstable_by(|left, right| right.cmp(left));
    for index in edge_indices {
        edit.remove_edge(document, index)?;
    }
    for index in node_indices {
        let node = document
            .nodes()
            .get(index)
            .ok_or(CanvasError::InvalidCommand)?;
        edit.remove_node(document, node.id())?;
    }
    Ok(edit)
}

fn plan_merge_groups(
    document: &CanvasDocument,
    ids: Vec<NodeId>,
    measured: Vec<(NodeId, Size)>,
) -> Result<Edit, CanvasError> {
    let mut seen = HashSet::new();
    let mut candidates = Vec::new();
    for id in ids {
        if !seen.insert(id.clone()) {
            continue;
        }
        if document
            .node(&id)
            .is_some_and(|node| node.node_type() == Some("canvasGroup"))
        {
            candidates.push(id);
        }
    }
    let roots = selection_roots(document, &candidates)?;
    if roots.len() < 2 {
        return Err(CanvasError::InvalidCommand);
    }
    let first_id = roots.first().cloned().ok_or(CanvasError::InvalidCommand)?;
    let measured = measured_map(measured)?;
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_right = f64::NEG_INFINITY;
    let mut max_bottom = f64::NEG_INFINITY;
    for root in &roots {
        let position = world_position(document, root)?;
        let size = measured
            .get(root)
            .copied()
            .ok_or(CanvasError::MissingDimensions)?;
        min_x = min_x.min(position.x());
        min_y = min_y.min(position.y());
        max_right = max_right.max(position.x() + size.width());
        max_bottom = max_bottom.max(position.y() + size.height());
    }
    let merged_size = Size::new(max_right - min_x, max_bottom - min_y)
        .map_err(|_| CanvasError::InvalidCommand)?;
    let common_parent = common_parent(document, &roots);
    let parent_offset = parent_world(document, common_parent)?;
    let merged_position = Point::new(min_x - parent_offset.x(), min_y - parent_offset.y())?;
    let first = document
        .node(&first_id)
        .ok_or(CanvasError::NodeNotFound)?
        .clone();
    let mut merged_fields = first.fields().clone();
    write_position_fields(&mut merged_fields, merged_position)?;
    write_style_size_fields(&mut merged_fields, merged_size)?;
    match common_parent {
        Some(parent) => {
            merged_fields.insert("parentNode".to_owned(), Value::String(parent.to_owned()));
        }
        None => {
            merged_fields.shift_remove("parentNode");
        }
    }
    let merged = Node::from_fields(merged_fields)?;
    let root_set: HashSet<&str> = roots.iter().map(NodeId::as_str).collect();
    let mut edit = Edit::new();
    for node in document.nodes() {
        if root_set.contains(node.id().as_str()) {
            continue;
        }
        let Some(parent) = node.parent() else {
            continue;
        };
        if !root_set.contains(parent) {
            continue;
        }
        let position = world_position(document, node.id())?;
        set_parent(&mut edit, document, node.id(), Some(&first_id))?;
        let relative = Point::new(position.x() - min_x, position.y() - min_y)?;
        set_position(&mut edit, document, node.id(), relative)?;
        set_detach(&mut edit, document, node.id())?;
    }
    let removed_groups: HashSet<&str> = roots.iter().skip(1).map(NodeId::as_str).collect();
    for id in roots.iter().skip(1) {
        let node = document.node(id).ok_or(CanvasError::NodeNotFound)?;
        if is_forbidden(node.fields(), "deletable") {
            return Err(CanvasError::InvalidCommand);
        }
    }
    let mut edge_indices = Vec::new();
    for (index, edge) in document.edges().iter().enumerate() {
        if removed_groups.contains(edge.source().as_str())
            || removed_groups.contains(edge.target().as_str())
        {
            if is_forbidden(edge.fields(), "deletable") {
                return Err(CanvasError::InvalidCommand);
            }
            edge_indices.push(index);
        }
    }
    let mut node_indices: Vec<usize> = roots
        .iter()
        .filter_map(|id| document.node_index(id))
        .collect();
    node_indices.sort_unstable_by(|left, right| right.cmp(left));
    edge_indices.sort_unstable_by(|left, right| right.cmp(left));
    for index in edge_indices {
        edit.remove_edge(document, index)?;
    }
    for index in node_indices {
        let node = document
            .nodes()
            .get(index)
            .ok_or(CanvasError::InvalidCommand)?;
        edit.remove_node(document, node.id())?;
    }
    let mut kept_before = 0usize;
    let mut first_child = None;
    for node in document.nodes() {
        if root_set.contains(node.id().as_str()) {
            continue;
        }
        let parent = node.parent();
        if parent == Some(first_id.as_str())
            || parent.is_some_and(|parent| removed_groups.contains(parent))
        {
            first_child = Some(kept_before);
            break;
        }
        kept_before += 1;
    }
    let insert_index = match first_child {
        Some(index) => index,
        None => kept_before,
    };
    edit.insert_node(insert_index, merged);
    Ok(edit)
}

fn plan_finish_group_drag(
    document: &CanvasDocument,
    moves: Vec<(NodeId, Point)>,
    measured: Vec<(NodeId, Size)>,
) -> Result<Edit, CanvasError> {
    if moves.is_empty() {
        return Ok(Edit::new());
    }
    let measured = measured_map(measured)?;
    let mut preview = document.clone();
    let mut edit = Edit::new();
    let mut move_ids = Vec::with_capacity(moves.len());
    let mut seen = HashSet::new();
    for (id, position) in moves {
        if !seen.insert(id.clone()) {
            return Err(CanvasError::InvalidCommand);
        }
        let node = document.node(&id).ok_or(CanvasError::NodeNotFound)?;
        node.position().ok_or(CanvasError::InvalidCommand)?;
        if is_forbidden(node.fields(), "draggable") {
            return Err(CanvasError::NotMovable);
        }
        plan_position(&mut edit, &mut preview, &id, position)?;
        move_ids.push(id);
    }
    let roots = selection_roots(&preview, &move_ids)?;
    let mut visible_groups = Vec::new();
    for node in document.nodes() {
        if node.node_type() != Some("canvasGroup") {
            continue;
        }
        if node.fields().get("hidden").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        let rectangle = rectangle_for(&preview, &measured, node.id())?;
        if rectangle.size.is_none() {
            return Err(CanvasError::MissingDimensions);
        }
        visible_groups.push(node.id().clone());
    }
    for root in &roots {
        if rectangle_for(&preview, &measured, root)?.size.is_none() {
            return Err(CanvasError::MissingDimensions);
        }
    }
    let mut rectangles = HashMap::new();
    for id in roots.iter().chain(visible_groups.iter()) {
        if !rectangles.contains_key(id) {
            let rectangle = rectangle_for(&preview, &measured, id)?;
            rectangles.insert(id.clone(), rectangle);
        }
    }
    for root in &roots {
        let root_node = preview.node(root).ok_or(CanvasError::InvalidCommand)?;
        if let Some(parent) =
            parent_node(&preview, root_node).filter(|parent| !rectangles.contains_key(parent.id()))
        {
            let rectangle = rectangle_for(&preview, &measured, parent.id())?;
            rectangles.insert(parent.id().clone(), rectangle);
        }
    }
    let mut drag_groups = Vec::new();
    for id in &visible_groups {
        let rectangle = *rectangles.get(id).ok_or(CanvasError::InvalidCommand)?;
        let Some(size) = rectangle.size else {
            return Err(CanvasError::MissingDimensions);
        };
        drag_groups.push((id.clone(), rectangle.depth, size.width() * size.height()));
    }
    drag_groups.sort_by(|left, right| right.1.cmp(&left.1).then(left.2.total_cmp(&right.2)));
    let mut affected = HashSet::new();
    let mut reparented = false;
    for root in &roots {
        loop_ancestors(&preview, root, |ancestor| {
            let is_group = preview
                .node(ancestor)
                .is_some_and(|node| node.node_type() == Some("canvasGroup"));
            if is_group {
                affected.insert(ancestor.clone());
            }
        });
        let parent = preview
            .node(root)
            .and_then(|node| parent_node(&preview, node))
            .map(|node| node.id().clone());
        let retains_parent = match &parent {
            Some(parent_id) => {
                let parent_group = preview
                    .node(parent_id)
                    .is_some_and(|node| node.node_type() == Some("canvasGroup"));
                parent_group && intersects(&rectangles, root, parent_id)
            }
            None => false,
        };
        let mut target = None;
        for (group_id, _, _) in &drag_groups {
            if group_id == root || !intersects(&rectangles, root, group_id) {
                continue;
            }
            let descendant = ancestors(&preview, group_id).contains(root);
            if descendant {
                continue;
            }
            if retains_parent {
                let inside_parent = match &parent {
                    Some(parent_id) => ancestors(&preview, group_id).contains(parent_id),
                    None => false,
                };
                if !inside_parent {
                    continue;
                }
            }
            target = Some(group_id.clone());
            break;
        }
        let target = match target {
            Some(group_id) => Some(group_id),
            None if retains_parent => parent.clone(),
            None => None,
        };
        if target == parent {
            continue;
        }
        let parent_is_group = parent.as_ref().is_some_and(|parent_id| {
            preview
                .node(parent_id)
                .is_some_and(|node| node.node_type() == Some("canvasGroup"))
        });
        if target.is_none() && !parent_is_group {
            continue;
        }
        let rectangle = *rectangles.get(root).ok_or(CanvasError::InvalidCommand)?;
        let target_position = match &target {
            Some(group_id) => {
                let target_rectangle = rectangle_for(&preview, &measured, group_id)?;
                Point::new(target_rectangle.position.x(), target_rectangle.position.y())?
            }
            None => Point::new(0.0, 0.0)?,
        };
        let relative = Point::new(
            rectangle.position.x() - target_position.x(),
            rectangle.position.y() - target_position.y(),
        )?;
        plan_parent(&mut edit, &mut preview, root, target.as_ref())?;
        plan_position(&mut edit, &mut preview, root, relative)?;
        plan_detach(&mut edit, &mut preview, root)?;
        reparented = true;
        if let Some(group_id) = &target {
            affected.insert(group_id.clone());
            loop_ancestors(&preview, group_id, |ancestor| {
                let is_group = preview
                    .node(ancestor)
                    .is_some_and(|node| node.node_type() == Some("canvasGroup"));
                if is_group {
                    affected.insert(ancestor.clone());
                }
            });
        }
    }
    fit_group_bounds(&preview, &affected, &measured, &mut edit)?;
    if reparented {
        reorder_after_reparent(&preview, &mut edit);
    }
    Ok(edit)
}

fn reorder_after_reparent(document: &CanvasDocument, edit: &mut Edit) {
    let order = depth_first_order(document);
    let mut current: Vec<NodeId> = document
        .nodes()
        .iter()
        .map(|node| node.id())
        .cloned()
        .collect();
    for (target_index, desired) in order.iter().enumerate() {
        let Some(from) = current.iter().position(|id| id == desired) else {
            continue;
        };
        if from != target_index {
            edit.move_node(desired, from, target_index);
            current.remove(from);
            current.insert(target_index, desired.clone());
        }
    }
}

fn depth_first_order(document: &CanvasDocument) -> Vec<NodeId> {
    let mut children: HashMap<String, Vec<NodeId>> = HashMap::new();
    let mut roots = Vec::new();
    for node in document.nodes() {
        let parent = node
            .parent()
            .and_then(|parent| NodeId::parse(parent).ok())
            .filter(|parent| document.node(parent).is_some());
        match parent {
            Some(parent) => children
                .entry(parent.as_str().to_owned())
                .or_default()
                .push(node.id().clone()),
            None => roots.push(node.id().clone()),
        }
    }
    let mut order = Vec::with_capacity(document.nodes().len());
    let mut visited = HashSet::new();
    let mut stack: Vec<NodeId> = roots.into_iter().rev().collect();
    while let Some(id) = stack.pop() {
        if !visited.insert(id.clone()) {
            continue;
        }
        order.push(id.clone());
        if let Some(kids) = children.get(id.as_str()) {
            for kid in kids.iter().rev() {
                stack.push(kid.clone());
            }
        }
    }
    for node in document.nodes() {
        if !visited.contains(node.id()) {
            order.push(node.id().clone());
        }
    }
    order
}

fn parent_node<'a>(document: &'a CanvasDocument, node: &Node) -> Option<&'a Node> {
    let parent = NodeId::parse(node.parent()?).ok()?;
    document.node(&parent)
}

fn ancestors(document: &CanvasDocument, id: &NodeId) -> Vec<NodeId> {
    let mut result = Vec::new();
    loop_ancestors(document, id, |ancestor| result.push(ancestor.clone()));
    result
}

fn loop_ancestors(document: &CanvasDocument, id: &NodeId, mut visit: impl FnMut(&NodeId)) {
    let mut visited = HashSet::new();
    visited.insert(id.clone());
    let Some(mut node) = document.node(id) else {
        return;
    };
    while let Some(parent) = parent_node(document, node) {
        if !visited.insert(parent.id().clone()) {
            return;
        }
        visit(parent.id());
        node = parent;
    }
}

fn common_parent<'a>(document: &'a CanvasDocument, roots: &[NodeId]) -> Option<&'a str> {
    let first = roots
        .first()
        .and_then(|id| document.node(id))
        .and_then(Node::parent);
    let common = roots
        .iter()
        .all(|id| document.node(id).and_then(Node::parent) == first);
    if common { first } else { None }
}

fn parent_world(document: &CanvasDocument, parent: Option<&str>) -> Result<Point, CanvasError> {
    match parent {
        Some(parent) => {
            let id = NodeId::parse(parent).map_err(|_| CanvasError::InvalidCommand)?;
            world_position(document, &id)
        }
        None => Point::new(0.0, 0.0),
    }
}

fn nearest_unselected_ancestor(
    document: &CanvasDocument,
    groups: &HashSet<NodeId>,
    id: &NodeId,
) -> Option<NodeId> {
    let mut visited = HashSet::new();
    let mut node = document.node(id)?;
    while let Some(parent) = parent_node(document, node) {
        if !groups.contains(parent.id()) {
            return Some(parent.id().clone());
        }
        if !visited.insert(parent.id().clone()) {
            return None;
        }
        node = parent;
    }
    None
}

#[derive(Clone, Copy)]
struct Rectangle {
    position: Point,
    size: Option<Size>,
    depth: usize,
}

fn rectangle_for(
    document: &CanvasDocument,
    measured: &HashMap<NodeId, Size>,
    id: &NodeId,
) -> Result<Rectangle, CanvasError> {
    Ok(Rectangle {
        position: world_position(document, id)?,
        size: measured.get(id).copied(),
        depth: ancestors(document, id).len(),
    })
}

fn intersects(rectangles: &HashMap<NodeId, Rectangle>, node: &NodeId, group: &NodeId) -> bool {
    let (Some(first), Some(second)) = (rectangles.get(node), rectangles.get(group)) else {
        return false;
    };
    let (Some(first_size), Some(second_size)) = (first.size, second.size) else {
        return false;
    };
    first_size.width() > 0.0
        && first_size.height() > 0.0
        && second_size.width() > 0.0
        && second_size.height() > 0.0
        && first.position.x() < second.position.x() + second_size.width()
        && first.position.x() + first_size.width() > second.position.x()
        && first.position.y() < second.position.y() + second_size.height()
        && first.position.y() + first_size.height() > second.position.y()
}

fn new_node_id(document: &CanvasDocument) -> NodeId {
    let mut id = NodeId::new();
    while document.node(&id).is_some() {
        id = NodeId::new();
    }
    id
}

fn unique_edge_id(document: &CanvasDocument, taken: &HashSet<String>) -> String {
    loop {
        let candidate = Uuid::new_v4().to_string();
        let exists = document
            .edges()
            .iter()
            .any(|edge| edge.id().is_some_and(|id| id.as_str() == candidate));
        if !exists && !taken.contains(&candidate) {
            return candidate;
        }
    }
}

fn is_forbidden(fields: &Map<String, Value>, key: &str) -> bool {
    fields.get(key).and_then(Value::as_bool) == Some(false)
}

fn pixel_value(value: f64) -> String {
    format!("{}px", value)
}

fn position_object(position: Point) -> Map<String, Value> {
    Map::from_iter([
        ("x".to_owned(), Value::from(position.x())),
        ("y".to_owned(), Value::from(position.y())),
    ])
}

fn style_size_object(size: Size) -> Map<String, Value> {
    Map::from_iter([
        ("width".to_owned(), Value::String(pixel_value(size.width()))),
        (
            "height".to_owned(),
            Value::String(pixel_value(size.height())),
        ),
    ])
}

fn write_position_fields(
    fields: &mut Map<String, Value>,
    position: Point,
) -> Result<(), CanvasError> {
    let entry = fields
        .entry("position".to_owned())
        .or_insert_with(|| Value::Object(Map::new()));
    let object = entry.as_object_mut().ok_or(CanvasError::InvalidCommand)?;
    object.insert("x".to_owned(), Value::from(position.x()));
    object.insert("y".to_owned(), Value::from(position.y()));
    Ok(())
}

fn write_style_size_fields(fields: &mut Map<String, Value>, size: Size) -> Result<(), CanvasError> {
    let entry = fields
        .entry("style".to_owned())
        .or_insert_with(|| Value::Object(Map::new()));
    let object = entry.as_object_mut().ok_or(CanvasError::InvalidCommand)?;
    object.insert("width".to_owned(), Value::String(pixel_value(size.width())));
    object.insert(
        "height".to_owned(),
        Value::String(pixel_value(size.height())),
    );
    Ok(())
}

fn write_position(
    document: &mut CanvasDocument,
    id: &NodeId,
    position: Point,
) -> Result<(), CanvasError> {
    let node = document.node_mut(id).ok_or(CanvasError::InvalidCommand)?;
    write_position_fields(node.fields_mut(), position)
}

fn write_style_size(
    document: &mut CanvasDocument,
    id: &NodeId,
    size: Size,
) -> Result<(), CanvasError> {
    let node = document.node_mut(id).ok_or(CanvasError::InvalidCommand)?;
    write_style_size_fields(node.fields_mut(), size)
}

fn write_parent(
    document: &mut CanvasDocument,
    id: &NodeId,
    parent: Option<&NodeId>,
) -> Result<(), CanvasError> {
    let node = document.node_mut(id).ok_or(CanvasError::InvalidCommand)?;
    match parent {
        Some(parent) => {
            node.fields_mut().insert(
                "parentNode".to_owned(),
                Value::String(parent.as_str().to_owned()),
            );
        }
        None => {
            node.fields_mut().shift_remove("parentNode");
        }
    }
    Ok(())
}

fn write_detach(document: &mut CanvasDocument, id: &NodeId) -> Result<(), CanvasError> {
    let node = document.node_mut(id).ok_or(CanvasError::InvalidCommand)?;
    node.fields_mut().shift_remove("extent");
    node.fields_mut()
        .insert("expandParent".to_owned(), Value::Bool(false));
    Ok(())
}

fn set_position(
    edit: &mut Edit,
    document: &CanvasDocument,
    id: &NodeId,
    position: Point,
) -> Result<(), CanvasError> {
    edit.set_node_field(
        document,
        id,
        &["position", "x"],
        Some(Value::from(position.x())),
    )?;
    edit.set_node_field(
        document,
        id,
        &["position", "y"],
        Some(Value::from(position.y())),
    )?;
    Ok(())
}

fn set_parent(
    edit: &mut Edit,
    document: &CanvasDocument,
    id: &NodeId,
    parent: Option<&NodeId>,
) -> Result<(), CanvasError> {
    let value = parent.map(|parent| Value::String(parent.as_str().to_owned()));
    edit.set_node_field(document, id, &["parentNode"], value)
}

fn set_detach(edit: &mut Edit, document: &CanvasDocument, id: &NodeId) -> Result<(), CanvasError> {
    edit.set_node_field(document, id, &["extent"], None)?;
    edit.set_node_field(document, id, &["expandParent"], Some(Value::Bool(false)))?;
    Ok(())
}

fn plan_position(
    edit: &mut Edit,
    document: &mut CanvasDocument,
    id: &NodeId,
    position: Point,
) -> Result<(), CanvasError> {
    set_position(edit, document, id, position)?;
    write_position(document, id, position)
}

fn plan_parent(
    edit: &mut Edit,
    document: &mut CanvasDocument,
    id: &NodeId,
    parent: Option<&NodeId>,
) -> Result<(), CanvasError> {
    set_parent(edit, document, id, parent)?;
    write_parent(document, id, parent)
}

fn plan_detach(
    edit: &mut Edit,
    document: &mut CanvasDocument,
    id: &NodeId,
) -> Result<(), CanvasError> {
    set_detach(edit, document, id)?;
    write_detach(document, id)
}

fn plan_style_size(
    edit: &mut Edit,
    document: &mut CanvasDocument,
    id: &NodeId,
    size: Size,
) -> Result<(), CanvasError> {
    edit.set_node_field(
        document,
        id,
        &["style", "width"],
        Some(Value::String(pixel_value(size.width()))),
    )?;
    edit.set_node_field(
        document,
        id,
        &["style", "height"],
        Some(Value::String(pixel_value(size.height()))),
    )?;
    write_style_size(document, id, size)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn parse_document(value: serde_json::Value) -> CanvasDocument {
        CanvasDocument::parse(&serde_json::to_vec(&value).unwrap()).unwrap()
    }

    fn id(text: &str) -> NodeId {
        NodeId::parse(text).unwrap()
    }

    fn tree_document() -> CanvasDocument {
        parse_document(json!({
            "openflowCanvas": true,
            "nodes": [
                {"id": "outer", "type": "canvasGroup", "position": {"x": 0, "y": 0}},
                {"id": "inner", "type": "canvasGroup", "parentNode": "outer", "position": {"x": 10, "y": 10}},
                {"id": "leaf", "type": "testNode", "parentNode": "inner", "position": {"x": 5, "y": 5}},
                {"id": "other", "type": "testNode", "position": {"x": 100, "y": 100}}
            ],
            "edges": [],
            "viewport": {"x": 0, "y": 0, "zoom": 1}
        }))
    }

    #[test]
    fn selection_roots_keep_selection_order_and_skip_descendants() {
        let document = tree_document();
        let roots = selection_roots(
            &document,
            &[id("leaf"), id("other"), id("inner"), id("other")],
        )
        .unwrap();
        assert_eq!(roots, vec![id("other"), id("inner")]);
        let tree = selection_tree(&document, &[id("leaf"), id("other")]).unwrap();
        assert_eq!(tree, vec![id("leaf"), id("other")]);
    }

    #[test]
    fn selection_roots_tolerate_cycles() {
        let document = parse_document(json!({
            "openflowCanvas": true,
            "nodes": [
                {"id": "a", "type": "testNode", "parentNode": "b", "position": {"x": 0, "y": 0}},
                {"id": "b", "type": "testNode", "parentNode": "a", "position": {"x": 0, "y": 0}}
            ],
            "edges": [],
            "viewport": {"x": 0, "y": 0, "zoom": 1}
        }));
        assert!(selection_roots(&document, &[id("a")]).unwrap().is_empty());
        assert!(
            selection_roots(&document, &[id("a"), id("b")])
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            selection_tree(&document, &[id("a")]).unwrap(),
            vec![id("a"), id("b")]
        );
    }

    #[test]
    fn selection_tree_keeps_document_order_at_great_depth() {
        let depth = 4096;
        let mut nodes = vec![json!({"id": "0"})];
        nodes.extend(
            (1..=depth).map(
                |index| json!({"id": index.to_string(), "parentNode": (index - 1).to_string()}),
            ),
        );
        nodes.push(json!({"id": "sibling", "parentNode": "0"}));
        let document = parse_document(json!({
            "openflowCanvas": true,
            "nodes": nodes,
            "edges": [],
            "viewport": {"x": 0, "y": 0, "zoom": 1}
        }));

        let tree = std::thread::Builder::new()
            .stack_size(256 * 1024)
            .spawn(move || selection_tree(&document, &[id("0")]).unwrap())
            .unwrap()
            .join()
            .unwrap();
        let expected = (0..=depth)
            .map(|index| id(&index.to_string()))
            .chain([id("sibling")])
            .collect::<Vec<_>>();
        assert_eq!(tree, expected);
    }

    #[test]
    fn world_position_sums_ancestors_and_rejects_broken_chains() {
        let document = tree_document();
        let position = world_position(&document, &id("leaf")).unwrap();
        assert_eq!(position.x(), 15.0);
        assert_eq!(position.y(), 15.0);
        assert!(matches!(
            world_position(&document, &id("missing")),
            Err(CanvasError::InvalidCommand)
        ));
        let cycle = parse_document(json!({
            "openflowCanvas": true,
            "nodes": [
                {"id": "a", "type": "testNode", "parentNode": "b", "position": {"x": 1, "y": 1}},
                {"id": "b", "type": "testNode", "parentNode": "a", "position": {"x": 2, "y": 2}}
            ],
            "edges": [],
            "viewport": {"x": 0, "y": 0, "zoom": 1}
        }));
        assert!(matches!(
            world_position(&cycle, &id("a")),
            Err(CanvasError::InvalidCommand)
        ));
        let dangling = parse_document(json!({
            "openflowCanvas": true,
            "nodes": [
                {"id": "a", "type": "testNode", "parentNode": "missing", "position": {"x": 1, "y": 1}}
            ],
            "edges": [],
            "viewport": {"x": 0, "y": 0, "zoom": 1}
        }));
        assert!(matches!(
            world_position(&dangling, &id("a")),
            Err(CanvasError::InvalidCommand)
        ));
    }

    #[test]
    fn fit_group_bounds_requires_child_dimensions() {
        let document = tree_document();
        let groups = HashSet::from([id("inner")]);
        let measured = HashMap::new();
        let mut edit = Edit::new();
        assert!(matches!(
            fit_group_bounds(&document, &groups, &measured, &mut edit),
            Err(CanvasError::MissingDimensions)
        ));
    }
}
