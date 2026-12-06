use std::collections::{HashMap, HashSet};
use std::time::Instant;

use serde_json::{Map, Value};
use uuid::Uuid;

use crate::clipboard::{ClipboardPayload, plan_paste};
use crate::document::{CanvasDocument, Edge, Node, NodeId, Point, Size, Viewport};
use crate::error::CanvasError;
use crate::layout::Arrangement;
use crate::structure::{NewConnection, plan_structure};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CanvasChange {
    added: Vec<NodeId>,
    removed: Vec<NodeId>,
    changed: Vec<NodeId>,
    edges_changed: bool,
    viewport_changed: bool,
}

impl CanvasChange {
    pub fn added(&self) -> &[NodeId] {
        &self.added
    }

    pub fn removed(&self) -> &[NodeId] {
        &self.removed
    }

    pub fn changed(&self) -> &[NodeId] {
        &self.changed
    }

    pub fn edges_changed(&self) -> bool {
        self.edges_changed
    }

    pub fn viewport_changed(&self) -> bool {
        self.viewport_changed
    }

    pub fn is_empty(&self) -> bool {
        self.added.is_empty()
            && self.removed.is_empty()
            && self.changed.is_empty()
            && !self.edges_changed
            && !self.viewport_changed
    }
}

#[non_exhaustive]
pub enum CanvasCommand {
    MoveNodes {
        moves: Vec<(NodeId, Point)>,
    },
    RenameNodes {
        renames: Vec<(NodeId, String)>,
    },
    SetViewport {
        viewport: Viewport,
    },
    AddNode {
        id: Option<NodeId>,
        node_type: String,
        position: Point,
        data: Value,
        parent: Option<NodeId>,
    },
    DeleteNodes {
        ids: Vec<NodeId>,
    },
    ResizeNodes {
        sizes: Vec<(NodeId, Size)>,
    },
    UpdateNodeData {
        id: NodeId,
        data: Value,
    },
    Connect {
        connections: Vec<NewConnection>,
    },
    DeleteEdges {
        ids: Vec<crate::document::EdgeId>,
    },
    Group {
        ids: Vec<NodeId>,
        measured: Vec<(NodeId, Size)>,
        label: String,
    },
    Ungroup {
        ids: Vec<NodeId>,
    },
    MergeGroups {
        ids: Vec<NodeId>,
        measured: Vec<(NodeId, Size)>,
    },
    FinishGroupDrag {
        moves: Vec<(NodeId, Point)>,
        measured: Vec<(NodeId, Size)>,
    },
    Paste {
        payload: ClipboardPayload,
        at: Point,
    },
    Arrange {
        arrangement: Arrangement,
        expected_revision: u64,
    },
    Batch {
        commands: Vec<CanvasCommand>,
    },
}

#[derive(Clone, Debug)]
enum EditOperation {
    SetNodeField {
        node: NodeId,
        path: Vec<String>,
        before: Option<Value>,
        after: Option<Value>,
        cleanup_empty_container: bool,
    },
    SetData {
        node: NodeId,
        data: Value,
        label_change: Option<FieldValues>,
    },
    SetViewport {
        before: Viewport,
        after: Viewport,
    },
    InsertNode {
        index: usize,
        node: Node,
    },
    RemoveNode {
        index: usize,
        node: Node,
    },
    InsertEdge {
        index: usize,
        edge: Edge,
    },
    RemoveEdge {
        index: usize,
        edge: Edge,
    },
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Edit {
    operations: Vec<EditOperation>,
}

impl Edit {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.operations.is_empty()
    }

    pub(crate) fn set_node_field(
        &mut self,
        document: &CanvasDocument,
        id: &NodeId,
        path: &[&str],
        value: Option<Value>,
    ) -> Result<(), CanvasError> {
        if path.is_empty() || path[0] == "id" {
            return Err(CanvasError::InvalidCommand);
        }
        let node = document.node(id).ok_or(CanvasError::InvalidCommand)?;
        let before = read_field(node.fields(), path)?;
        if before == value {
            return Ok(());
        }
        let cleanup_empty_container = path.len() == 2 && !node.fields().contains_key(path[0]);
        self.operations.push(EditOperation::SetNodeField {
            node: id.clone(),
            path: path.iter().map(|segment| (*segment).to_owned()).collect(),
            before,
            after: value,
            cleanup_empty_container,
        });
        Ok(())
    }

    pub(crate) fn insert_node(&mut self, index: usize, node: Node) {
        self.operations
            .push(EditOperation::InsertNode { index, node });
    }

    pub(crate) fn remove_node(
        &mut self,
        document: &CanvasDocument,
        id: &NodeId,
    ) -> Result<(), CanvasError> {
        let index = document.node_index(id).ok_or(CanvasError::InvalidCommand)?;
        let node = document
            .node(id)
            .ok_or(CanvasError::InvalidCommand)?
            .clone();
        self.operations
            .push(EditOperation::RemoveNode { index, node });
        Ok(())
    }

    pub(crate) fn insert_edge(&mut self, index: usize, edge: Edge) {
        self.operations
            .push(EditOperation::InsertEdge { index, edge });
    }

    pub(crate) fn remove_edge(
        &mut self,
        document: &CanvasDocument,
        index: usize,
    ) -> Result<(), CanvasError> {
        let edge = document
            .edge_at(index)
            .ok_or(CanvasError::InvalidCommand)?
            .clone();
        self.operations
            .push(EditOperation::RemoveEdge { index, edge });
        Ok(())
    }

    pub(crate) fn set_viewport(&mut self, before: Viewport, after: Viewport) {
        if before != after {
            self.operations
                .push(EditOperation::SetViewport { before, after });
        }
    }

    pub(crate) fn append(&mut self, other: Edit) {
        self.operations.extend(other.operations);
    }

    fn into_history(self, keep_label: impl Fn(&NodeId) -> bool) -> Self {
        let operations = self
            .operations
            .into_iter()
            .filter_map(|operation| match operation {
                EditOperation::SetViewport { .. } => None,
                EditOperation::SetNodeField {
                    ref node, ref path, ..
                } if is_label_path(path) && !keep_label(node) => None,
                EditOperation::SetData {
                    node, label_change, ..
                } => label_change
                    .filter(|_| keep_label(&node))
                    .map(|(before, after)| EditOperation::SetNodeField {
                        node,
                        path: vec!["data".to_owned(), "label".to_owned()],
                        before,
                        after,
                        cleanup_empty_container: false,
                    }),
                operation => Some(operation),
            })
            .collect();
        Self { operations }
    }

    pub(crate) fn apply(&mut self, document: &mut CanvasDocument, forward: bool) -> CanvasChange {
        self.apply_operations(document, forward);
        canvas_change(&self.operations, document, forward)
    }

    fn apply_checked(
        &mut self,
        document: &mut CanvasDocument,
        forward: bool,
    ) -> Result<CanvasChange, CanvasError> {
        self.try_apply_operations(document, forward, true)?;
        Ok(canvas_change(&self.operations, document, forward))
    }

    fn apply_operations(&mut self, document: &mut CanvasDocument, forward: bool) {
        self.try_apply_operations(document, forward, false)
            .unwrap_or_default();
    }

    fn try_apply_operations(
        &mut self,
        document: &mut CanvasDocument,
        forward: bool,
        strict: bool,
    ) -> Result<(), CanvasError> {
        if forward {
            for operation in &mut self.operations {
                apply_operation(operation, document, true, strict)?;
            }
        } else {
            for operation in self.operations.iter_mut().rev() {
                apply_operation(operation, document, false, strict)?;
            }
        }
        Ok(())
    }
}

fn apply_operation(
    operation: &mut EditOperation,
    document: &mut CanvasDocument,
    forward: bool,
    strict: bool,
) -> Result<(), CanvasError> {
    match operation {
        EditOperation::SetNodeField {
            node,
            path,
            before,
            after,
            cleanup_empty_container,
        } => {
            let Some(target) = document.node_mut(node) else {
                if strict {
                    return Err(CanvasError::NodeNotFound);
                }
                logging::warn!("canvas edit lost node");
                return Ok(());
            };
            let (departing, value) = if forward {
                (before, after)
            } else {
                (after, before)
            };
            if is_label_path(path)
                && departing.as_ref().and_then(Value::as_str).is_none()
                && target.label().is_none()
            {
                let current = target.data().and_then(|data| data.get("label"));
                if current != departing.as_ref() {
                    *departing = current.cloned();
                }
            }
            if apply_field(
                target.fields_mut(),
                path,
                value.as_ref(),
                *cleanup_empty_container,
            ) {
                return Ok(());
            }
            if strict {
                return Err(CanvasError::InvalidCommand);
            }
            logging::warn!("canvas edit lost field");
        }
        EditOperation::SetData { node, data, .. } => {
            let Some(target) = document.node_mut(node) else {
                if strict {
                    return Err(CanvasError::NodeNotFound);
                }
                logging::warn!("canvas edit lost node");
                return Ok(());
            };
            target.fields_mut().insert("data".to_owned(), data.clone());
        }
        EditOperation::SetViewport { before, after } => {
            let viewport = if forward { *after } else { *before };
            document.set_viewport(&viewport);
        }
        EditOperation::InsertNode { index, node } => {
            if forward {
                if let Err(error) = document.insert_node(*index, node.clone()) {
                    if strict {
                        return Err(error);
                    }
                    logging::warn!(code = %error.code(), "canvas edit could not insert node");
                }
                return Ok(());
            }
            let Some(current) = document.node(node.id()).cloned() else {
                if strict {
                    return Err(CanvasError::NodeNotFound);
                }
                logging::warn!("canvas edit lost inserted node");
                return Ok(());
            };
            *node = current;
            let Some(position) = document.node_index(node.id()) else {
                if strict {
                    return Err(CanvasError::NodeNotFound);
                }
                logging::warn!("canvas edit lost inserted node");
                return Ok(());
            };
            if document.remove_node_at(position).is_none() {
                if strict {
                    return Err(CanvasError::NodeNotFound);
                }
                logging::warn!("canvas edit lost inserted node");
            }
        }
        EditOperation::RemoveNode { index, node } => {
            if forward {
                let Some(current) = document.node(node.id()).cloned() else {
                    if strict {
                        return Err(CanvasError::NodeNotFound);
                    }
                    logging::warn!("canvas edit lost removed node");
                    return Ok(());
                };
                *node = current;
                let Some(position) = document.node_index(node.id()) else {
                    if strict {
                        return Err(CanvasError::NodeNotFound);
                    }
                    logging::warn!("canvas edit lost removed node");
                    return Ok(());
                };
                if document.remove_node_at(position).is_none() {
                    if strict {
                        return Err(CanvasError::NodeNotFound);
                    }
                    logging::warn!("canvas edit lost removed node");
                }
                return Ok(());
            }
            if let Err(error) = document.insert_node(*index, node.clone()) {
                if strict {
                    return Err(error);
                }
                logging::warn!(code = %error.code(), "canvas edit could not restore node");
            }
        }
        EditOperation::InsertEdge { index, edge } => {
            if forward {
                document.insert_edge(*index, edge.clone());
                return Ok(());
            }
            if remove_edge(document, Some(*index), edge).is_none() {
                if strict {
                    return Err(CanvasError::EdgeNotFound);
                }
                logging::warn!("canvas edit lost inserted edge");
            }
        }
        EditOperation::RemoveEdge { index, edge } => {
            if !forward {
                document.insert_edge(*index, edge.clone());
                return Ok(());
            }
            match remove_edge(document, Some(*index), edge) {
                Some(current) => *edge = current,
                None => {
                    if strict {
                        return Err(CanvasError::EdgeNotFound);
                    }
                    logging::warn!("canvas edit lost removed edge");
                }
            }
        }
    }
    Ok(())
}

fn preflight(document: &CanvasDocument, edit: &Edit, forward: bool) -> Result<(), CanvasError> {
    let mut probe = document.clone();
    let mut edit = edit.clone();
    edit.try_apply_operations(&mut probe, forward, true)
}

fn is_label_path(path: &[String]) -> bool {
    matches!(path, [container, field] if container == "data" && field == "label")
}

fn same_edge(left: &Edge, right: &Edge) -> bool {
    match (left.id(), right.id()) {
        (Some(left), Some(right)) => left == right,
        (None, None) => {
            left.source() == right.source()
                && left.target() == right.target()
                && left.fields() == right.fields()
        }
        _ => false,
    }
}

fn remove_edge(
    document: &mut CanvasDocument,
    preferred: Option<usize>,
    edge: &Edge,
) -> Option<Edge> {
    if let Some(index) = preferred {
        let same = document
            .edge_at(index)
            .is_some_and(|current| same_edge(current, edge));
        if same {
            return document.remove_edge_at(index);
        }
    }
    for index in (0..document.edges().len()).rev() {
        let same = document
            .edge_at(index)
            .is_some_and(|current| same_edge(current, edge));
        if same {
            return document.remove_edge_at(index);
        }
    }
    None
}

fn read_field(fields: &Map<String, Value>, path: &[&str]) -> Result<Option<Value>, CanvasError> {
    let mut value = match fields.get(path[0]) {
        Some(value) => value,
        None => return Ok(None),
    };
    for segment in &path[1..] {
        let Some(object) = value.as_object() else {
            return Err(CanvasError::InvalidCommand);
        };
        let Some(next) = object.get(*segment) else {
            return Ok(None);
        };
        value = next;
    }
    Ok(Some(value.clone()))
}

fn apply_field(
    fields: &mut Map<String, Value>,
    path: &[String],
    value: Option<&Value>,
    cleanup_empty_container: bool,
) -> bool {
    if path.is_empty() {
        return false;
    }
    if path.len() == 1 {
        match value {
            Some(value) => {
                fields.insert(path[0].clone(), value.clone());
            }
            None => {
                fields.shift_remove(&path[0]);
            }
        }
        return true;
    }
    {
        let mut object = &mut *fields;
        for segment in &path[..path.len() - 1] {
            let entry = object
                .entry(segment.clone())
                .or_insert_with(|| Value::Object(Map::new()));
            let Some(next) = entry.as_object_mut() else {
                return false;
            };
            object = next;
        }
        let last = &path[path.len() - 1];
        match value {
            Some(value) => {
                object.insert(last.clone(), value.clone());
            }
            None => {
                object.shift_remove(last);
            }
        }
    }
    if cleanup_empty_container
        && let Some(Value::Object(container)) = fields.get(&path[0])
        && container.is_empty()
    {
        fields.shift_remove(&path[0]);
    }
    true
}

type NodeFieldPath = (NodeId, Vec<String>);
type FieldValues = (Option<Value>, Option<Value>);
type NetFieldChanges = HashMap<NodeFieldPath, FieldValues>;

fn net_field_changes(operations: &[EditOperation]) -> NetFieldChanges {
    let mut changes = HashMap::new();
    for operation in operations {
        let EditOperation::SetNodeField {
            node,
            path,
            before,
            after,
            ..
        } = operation
        else {
            continue;
        };
        let key = (node.clone(), path.clone());
        match changes.get_mut(&key) {
            Some((_, last)) => *last = after.clone(),
            None => {
                changes.insert(key, (before.clone(), after.clone()));
            }
        }
    }
    changes
}

fn canvas_change(
    operations: &[EditOperation],
    document: &CanvasDocument,
    forward: bool,
) -> CanvasChange {
    let mut added = Vec::new();
    let mut removed = Vec::new();
    let mut changed = Vec::new();
    let mut edges_changed = false;
    let mut viewport_changed = false;
    for operation in operations {
        match operation {
            EditOperation::SetNodeField { .. } => {}
            EditOperation::SetData { node, .. } => changed.push(node.clone()),
            EditOperation::SetViewport { before, after } => {
                viewport_changed |= before != after;
            }
            EditOperation::InsertNode { node, .. } => {
                if forward {
                    added.push(node.id().clone());
                } else {
                    removed.push(node.id().clone());
                }
            }
            EditOperation::RemoveNode { node, .. } => {
                if forward {
                    removed.push(node.id().clone());
                } else {
                    added.push(node.id().clone());
                }
            }
            EditOperation::InsertEdge { .. } | EditOperation::RemoveEdge { .. } => {
                edges_changed = true;
            }
        }
    }
    let net_changed: HashSet<NodeId> = net_field_changes(operations)
        .into_iter()
        .filter(|(_, (before, after))| before != after)
        .map(|((node, _), _)| node)
        .collect();
    changed.extend(net_changed);
    let added_set: HashSet<NodeId> = added.iter().cloned().collect();
    let removed_set: HashSet<NodeId> = removed.iter().cloned().collect();
    let mut replaced = Vec::new();
    for id in &added_set {
        if removed_set.contains(id) && document.node_index(id).is_some() {
            replaced.push(id.clone());
        }
    }
    added.retain(|id| !removed_set.contains(id));
    removed.retain(|id| !added_set.contains(id));
    changed.retain(|id| !added_set.contains(id) && !removed_set.contains(id));
    changed.extend(replaced);
    let mut seen = HashSet::new();
    added.retain(|id| seen.insert(id.clone()));
    seen.clear();
    removed.retain(|id| seen.insert(id.clone()));
    seen.clear();
    changed.retain(|id| seen.insert(id.clone()));
    added.sort_by_key(|id| document.node_index(id));
    let removed_positions: HashMap<NodeId, usize> = operations
        .iter()
        .filter_map(|operation| match operation {
            EditOperation::InsertNode { index, node } if !forward => {
                Some((node.id().clone(), *index))
            }
            EditOperation::RemoveNode { index, node } if forward => {
                Some((node.id().clone(), *index))
            }
            _ => None,
        })
        .collect();
    removed.sort_by_key(|id| removed_positions.get(id).copied().unwrap_or(usize::MAX));
    changed.sort_by_key(|id| document.node_index(id));
    CanvasChange {
        added,
        removed,
        changed,
        edges_changed,
        viewport_changed,
    }
}

pub struct CanvasSession {
    document: CanvasDocument,
    undo: Vec<Edit>,
    redo: Vec<Edit>,
    edit_revision: u64,
    content_revision: u64,
    saved_revision: u64,
    session_id: Uuid,
}

impl CanvasSession {
    pub fn open(document: CanvasDocument) -> Self {
        Self {
            document,
            undo: Vec::new(),
            redo: Vec::new(),
            edit_revision: 0,
            content_revision: 0,
            saved_revision: 0,
            session_id: Uuid::new_v4(),
        }
    }

    pub fn apply(&mut self, command: CanvasCommand) -> Result<CanvasChange, CanvasError> {
        let started = Instant::now();
        let change = match command {
            CanvasCommand::Batch { commands } => self.apply_batch(commands)?,
            command => {
                let mut edit = plan_command(&self.document, command, self.edit_revision, false)?;
                let change = edit.apply(&mut self.document, true);
                let history = edit.into_history(|_| true);
                self.record_change(&change, history);
                change
            }
        };
        logging::debug!(
            count = change.added().len() + change.removed().len() + change.changed().len(),
            duration_ms = started.elapsed().as_millis() as u64,
            "canvas command applied"
        );
        Ok(change)
    }

    fn apply_batch(&mut self, commands: Vec<CanvasCommand>) -> Result<CanvasChange, CanvasError> {
        let mut staged = self.document.clone();
        let mut edit = Edit::new();
        let mut content_changed = false;
        plan_batch(
            &mut staged,
            &mut edit,
            commands,
            self.edit_revision,
            &mut content_changed,
        )?;
        let removed: HashSet<NodeId> = edit
            .operations
            .iter()
            .filter_map(|operation| match operation {
                EditOperation::RemoveNode { node, .. } => Some(node.id().clone()),
                _ => None,
            })
            .collect();
        let (change, structural) = batch_change(&self.document, &staged, &removed);
        if !change.is_empty() {
            let history = if structural {
                edit.into_history(|id| {
                    removed.contains(id)
                        || self
                            .document
                            .node(id)
                            .zip(staged.node(id))
                            .is_none_or(|(before, after)| before.label() != after.label())
                })
            } else {
                Edit::new()
            };
            self.document = staged;
            self.record_change(&change, history);
        }
        Ok(change)
    }

    fn record_change(&mut self, change: &CanvasChange, history: Edit) {
        if change.is_empty() {
            return;
        }
        self.document.invalidate_original_bytes();
        self.edit_revision = self.edit_revision.saturating_add(1);
        if !change.added.is_empty()
            || !change.removed.is_empty()
            || !change.changed.is_empty()
            || change.edges_changed
        {
            self.content_revision = self.content_revision.saturating_add(1);
        }
        if !history.is_empty() {
            self.undo.push(history);
            if self.undo.len() > 100 {
                self.undo.remove(0);
            }
            self.redo.clear();
        }
    }

    pub fn undo(&mut self) -> Result<Option<CanvasChange>, CanvasError> {
        let Some(edit) = self.undo.last() else {
            return Ok(None);
        };
        preflight(&self.document, edit, false).map_err(|_| CanvasError::HistoryConflict)?;
        let started = Instant::now();
        let mut edit = self.undo.pop().ok_or(CanvasError::HistoryConflict)?;
        let change = edit
            .apply_checked(&mut self.document, false)
            .map_err(|_| CanvasError::HistoryConflict)?;
        self.document.invalidate_original_bytes();
        self.edit_revision = self.edit_revision.saturating_add(1);
        self.content_revision = self.content_revision.saturating_add(1);
        self.redo.push(edit);
        logging::debug!(
            count = change.added().len() + change.removed().len() + change.changed().len(),
            duration_ms = started.elapsed().as_millis() as u64,
            "canvas undo applied"
        );
        Ok(Some(change))
    }

    pub fn redo(&mut self) -> Result<Option<CanvasChange>, CanvasError> {
        let Some(edit) = self.redo.last() else {
            return Ok(None);
        };
        preflight(&self.document, edit, true).map_err(|_| CanvasError::HistoryConflict)?;
        let started = Instant::now();
        let mut edit = self.redo.pop().ok_or(CanvasError::HistoryConflict)?;
        let change = edit
            .apply_checked(&mut self.document, true)
            .map_err(|_| CanvasError::HistoryConflict)?;
        self.document.invalidate_original_bytes();
        self.edit_revision = self.edit_revision.saturating_add(1);
        self.content_revision = self.content_revision.saturating_add(1);
        self.undo.push(edit);
        logging::debug!(
            count = change.added().len() + change.removed().len() + change.changed().len(),
            duration_ms = started.elapsed().as_millis() as u64,
            "canvas redo applied"
        );
        Ok(Some(change))
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn document(&self) -> &CanvasDocument {
        &self.document
    }

    pub fn retained_nodes(&self) -> impl Iterator<Item = &Node> {
        self.document.nodes().iter().chain(
            self.undo
                .iter()
                .chain(&self.redo)
                .flat_map(|edit| &edit.operations)
                .filter_map(|operation| match operation {
                    EditOperation::InsertNode { node, .. }
                    | EditOperation::RemoveNode { node, .. } => Some(node),
                    _ => None,
                }),
        )
    }

    pub fn edit_revision(&self) -> u64 {
        self.edit_revision
    }

    pub fn content_revision(&self) -> u64 {
        self.content_revision
    }

    pub(crate) fn query_session_id(&self) -> Uuid {
        self.session_id
    }

    pub fn is_modified(&self) -> bool {
        self.edit_revision != self.saved_revision
    }

    pub fn mark_saved(&mut self, edit_revision: u64) {
        if edit_revision <= self.saved_revision || edit_revision > self.edit_revision {
            return;
        }
        self.saved_revision = edit_revision;
    }
}

fn plan_move(document: &CanvasDocument, moves: Vec<(NodeId, Point)>) -> Result<Edit, CanvasError> {
    let mut edit = Edit::new();
    let mut seen = HashSet::new();
    for (id, position) in moves {
        if !seen.insert(id.clone()) {
            return Err(CanvasError::InvalidCommand);
        }
        let node = document.node(&id).ok_or(CanvasError::NodeNotFound)?;
        if node.fields().get("draggable").and_then(Value::as_bool) == Some(false) {
            return Err(CanvasError::NotMovable);
        }
        let current = node.position().ok_or(CanvasError::InvalidCommand)?;
        if current == position {
            continue;
        }
        edit.set_node_field(
            document,
            &id,
            &["position", "x"],
            Some(Value::from(position.x())),
        )?;
        edit.set_node_field(
            document,
            &id,
            &["position", "y"],
            Some(Value::from(position.y())),
        )?;
    }
    Ok(edit)
}

fn plan_rename(
    document: &CanvasDocument,
    renames: Vec<(NodeId, String)>,
) -> Result<Edit, CanvasError> {
    let mut edit = Edit::new();
    let mut seen = HashSet::new();
    for (id, name) in renames {
        if !seen.insert(id.clone()) || name.is_empty() {
            return Err(CanvasError::InvalidCommand);
        }
        let node = document.node(&id).ok_or(CanvasError::NodeNotFound)?;
        if let Some(data) = node.data()
            && !data.is_object()
        {
            return Err(CanvasError::InvalidCommand);
        }
        if node.label() == Some(name.as_str()) {
            continue;
        }
        edit.set_node_field(document, &id, &["data", "label"], Some(Value::String(name)))?;
    }
    Ok(edit)
}

fn plan_viewport(document: &CanvasDocument, viewport: Viewport) -> Edit {
    let mut edit = Edit::new();
    edit.set_viewport(document.viewport(), viewport);
    edit
}

fn plan_command(
    document: &CanvasDocument,
    command: CanvasCommand,
    expected_revision: u64,
    prior_content_changed: bool,
) -> Result<Edit, CanvasError> {
    match command {
        CanvasCommand::MoveNodes { moves } => plan_move(document, moves),
        CanvasCommand::RenameNodes { renames } => plan_rename(document, renames),
        CanvasCommand::UpdateNodeData { id, data } => plan_data(document, id, data),
        CanvasCommand::SetViewport { viewport } => Ok(plan_viewport(document, viewport)),
        CanvasCommand::AddNode { .. }
        | CanvasCommand::DeleteNodes { .. }
        | CanvasCommand::ResizeNodes { .. }
        | CanvasCommand::Connect { .. }
        | CanvasCommand::DeleteEdges { .. }
        | CanvasCommand::Group { .. }
        | CanvasCommand::Ungroup { .. }
        | CanvasCommand::MergeGroups { .. }
        | CanvasCommand::FinishGroupDrag { .. } => plan_structure(document, command),
        CanvasCommand::Paste { payload, at } => plan_paste(document, payload, at),
        CanvasCommand::Arrange {
            arrangement,
            expected_revision: revision,
        } => {
            if revision != expected_revision || prior_content_changed {
                return Err(CanvasError::StaleArrangement);
            }
            arrangement.into_edit(document)
        }
        CanvasCommand::Batch { .. } => Err(CanvasError::InvalidCommand),
    }
}

fn plan_data(document: &CanvasDocument, id: NodeId, data: Value) -> Result<Edit, CanvasError> {
    let after = data.as_object().ok_or(CanvasError::InvalidCommand)?;
    let node = document.node(&id).ok_or(CanvasError::NodeNotFound)?;
    let mut edit = Edit::new();
    if node.data() != Some(&data) {
        let after = after.get("label");
        let label_change = (node.label() != after.and_then(Value::as_str)).then(|| {
            let before = node.data().and_then(|data| data.get("label"));
            (before.cloned(), after.cloned())
        });
        edit.operations.push(EditOperation::SetData {
            node: id,
            data,
            label_change,
        });
    }
    Ok(edit)
}

fn plan_batch(
    staged: &mut CanvasDocument,
    edit: &mut Edit,
    commands: Vec<CanvasCommand>,
    expected_revision: u64,
    content_changed: &mut bool,
) -> Result<(), CanvasError> {
    for command in commands {
        if let CanvasCommand::Batch { commands } = command {
            plan_batch(staged, edit, commands, expected_revision, content_changed)?;
            continue;
        }
        let mut planned = plan_command(staged, command, expected_revision, *content_changed)?;
        *content_changed |= planned
            .operations
            .iter()
            .any(|operation| !matches!(operation, EditOperation::SetViewport { .. }));
        planned.apply_operations(staged, true);
        edit.append(planned);
    }
    Ok(())
}

fn batch_change(
    before: &CanvasDocument,
    after: &CanvasDocument,
    removed: &HashSet<NodeId>,
) -> (CanvasChange, bool) {
    let mut change = CanvasChange {
        viewport_changed: before.viewport() != after.viewport(),
        edges_changed: !before
            .edges()
            .iter()
            .map(Edge::fields)
            .eq(after.edges().iter().map(Edge::fields)),
        ..CanvasChange::default()
    };
    let mut structural = change.edges_changed;
    let mut previous_order = before
        .nodes()
        .iter()
        .filter(|node| after.node(node.id()).is_some());
    for node in after.nodes() {
        let Some(previous) = before.node(node.id()) else {
            change.added.push(node.id().clone());
            continue;
        };
        let order_changed = previous_order.next().map(Node::id) != Some(node.id());
        let replaced = removed.contains(node.id());
        if order_changed || replaced || previous.fields() != node.fields() {
            change.changed.push(node.id().clone());
            structural |= order_changed
                || replaced
                || previous.label() != node.label()
                || previous
                    .fields()
                    .iter()
                    .filter(|(key, _)| *key != "data")
                    .any(|(key, value)| node.fields().get(key) != Some(value))
                || node
                    .fields()
                    .keys()
                    .any(|key| key != "data" && !previous.fields().contains_key(key));
        }
    }
    for node in before.nodes() {
        if after.node(node.id()).is_none() {
            change.removed.push(node.id().clone());
        }
    }
    structural |= !change.added.is_empty() || !change.removed.is_empty();
    (change, structural)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn session_with_nodes() -> CanvasSession {
        let value = json!({
            "openflowCanvas": true,
            "nodes": [
                {
                    "id": "a",
                    "type": "testNode",
                    "position": {"x": 0, "y": 0},
                    "data": {"label": "a"}
                },
                {
                    "id": "b",
                    "type": "testNode",
                    "position": {"x": 20, "y": 0},
                    "data": {"label": "b"}
                }
            ],
            "edges": [],
            "viewport": {"x": 0, "y": 0, "zoom": 1}
        });
        CanvasSession::open(CanvasDocument::parse(&serde_json::to_vec(&value).unwrap()).unwrap())
    }

    fn move_node(session: &mut CanvasSession, id: &str, x: f64) {
        session
            .apply(CanvasCommand::MoveNodes {
                moves: vec![(NodeId::parse(id).unwrap(), Point::new(x, 10.0).unwrap())],
            })
            .unwrap();
    }

    fn remove_directly(session: &mut CanvasSession, id: &str) {
        let id = NodeId::parse(id).unwrap();
        let position = session.document.node_index(&id).unwrap();
        session.document.remove_node_at(position).unwrap();
    }

    #[test]
    fn undo_with_inconsistent_record_returns_history_conflict_and_changes_nothing() {
        let mut session = session_with_nodes();
        move_node(&mut session, "a", 10.0);
        remove_directly(&mut session, "a");
        let edit_revision = session.edit_revision();
        let content_revision = session.content_revision();
        let undo_len = session.undo.len();
        let redo_len = session.redo.len();

        assert!(matches!(session.undo(), Err(CanvasError::HistoryConflict)));
        assert_eq!(session.edit_revision(), edit_revision);
        assert_eq!(session.content_revision(), content_revision);
        assert_eq!(session.undo.len(), undo_len);
        assert_eq!(session.redo.len(), redo_len);
        assert!(
            session
                .document()
                .node(&NodeId::parse("a").unwrap())
                .is_none()
        );
    }

    #[test]
    fn redo_with_inconsistent_record_returns_history_conflict_and_changes_nothing() {
        let mut session = session_with_nodes();
        move_node(&mut session, "a", 10.0);
        session.undo().unwrap().unwrap();
        remove_directly(&mut session, "a");
        let edit_revision = session.edit_revision();
        let content_revision = session.content_revision();
        let undo_len = session.undo.len();
        let redo_len = session.redo.len();

        assert!(matches!(session.redo(), Err(CanvasError::HistoryConflict)));
        assert_eq!(session.edit_revision(), edit_revision);
        assert_eq!(session.content_revision(), content_revision);
        assert_eq!(session.undo.len(), undo_len);
        assert_eq!(session.redo.len(), redo_len);
        assert!(
            session
                .document()
                .node(&NodeId::parse("a").unwrap())
                .is_none()
        );
    }

    #[test]
    fn conflict_keeps_both_stacks() {
        let mut session = session_with_nodes();
        move_node(&mut session, "a", 10.0);
        move_node(&mut session, "b", 30.0);
        session.undo().unwrap().unwrap();
        remove_directly(&mut session, "a");
        let edit_revision = session.edit_revision();
        let content_revision = session.content_revision();
        let undo_len = session.undo.len();
        let redo_len = session.redo.len();

        assert!(matches!(session.undo(), Err(CanvasError::HistoryConflict)));
        assert_eq!(session.edit_revision(), edit_revision);
        assert_eq!(session.content_revision(), content_revision);
        assert_eq!(session.undo.len(), undo_len);
        assert_eq!(session.redo.len(), redo_len);
    }

    #[test]
    fn content_revision_ignores_viewport_updates() {
        let mut session = session_with_nodes();
        assert_eq!(session.content_revision(), 0);
        session
            .apply(CanvasCommand::MoveNodes {
                moves: vec![(NodeId::parse("a").unwrap(), Point::new(10.0, 10.0).unwrap())],
            })
            .unwrap();
        assert_eq!(session.content_revision(), 1);
        session
            .apply(CanvasCommand::SetViewport {
                viewport: Viewport::new(1.0, 2.0, 3.0).unwrap(),
            })
            .unwrap();
        assert_eq!(session.content_revision(), 1);
        session.undo().unwrap().unwrap();
        assert_eq!(session.content_revision(), 2);
        session.redo().unwrap().unwrap();
        assert_eq!(session.content_revision(), 3);
    }
}
