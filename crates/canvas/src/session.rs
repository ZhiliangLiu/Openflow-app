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
        cleanup_empty_data: bool,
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

    pub(crate) fn net_has_structural(&self) -> bool {
        if self.operations.iter().any(|operation| {
            matches!(
                operation,
                EditOperation::InsertNode { .. }
                    | EditOperation::RemoveNode { .. }
                    | EditOperation::InsertEdge { .. }
                    | EditOperation::RemoveEdge { .. }
            )
        }) {
            return true;
        }
        net_field_changes(&self.operations)
            .values()
            .any(|(before, after)| before != after)
    }

    fn net_is_empty(&self) -> bool {
        if self.net_has_structural() {
            return false;
        }
        let mut viewport: Option<(Viewport, Viewport)> = None;
        for operation in &self.operations {
            if let EditOperation::SetViewport { before, after } = operation {
                match &mut viewport {
                    Some((_, last)) => *last = *after,
                    None => viewport = Some((*before, *after)),
                }
            }
        }
        viewport.is_none_or(|(before, after)| before == after)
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
        let cleanup_empty_data = path.len() == 2
            && path[0] == "data"
            && path[1] == "label"
            && !node.fields().contains_key("data");
        self.operations.push(EditOperation::SetNodeField {
            node: id.clone(),
            path: path.iter().map(|segment| (*segment).to_owned()).collect(),
            before,
            after: value,
            cleanup_empty_data,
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

    fn strip_viewport(&mut self) {
        self.operations
            .retain(|operation| !matches!(operation, EditOperation::SetViewport { .. }));
    }

    pub(crate) fn apply(&mut self, document: &mut CanvasDocument, forward: bool) -> CanvasChange {
        let operations: Vec<&mut EditOperation> = if forward {
            self.operations.iter_mut().collect()
        } else {
            self.operations.iter_mut().rev().collect()
        };
        for operation in operations {
            apply_operation(operation, document, forward);
        }
        canvas_change(&self.operations, document, forward)
    }
}

fn apply_operation(operation: &mut EditOperation, document: &mut CanvasDocument, forward: bool) {
    match operation {
        EditOperation::SetNodeField {
            node,
            path,
            before,
            after,
            cleanup_empty_data,
        } => {
            let value = if forward { after } else { before };
            let Some(target) = document.node_mut(node) else {
                logging::warn!("canvas edit lost node");
                return;
            };
            if apply_field(
                target.fields_mut(),
                path,
                value.as_ref(),
                *cleanup_empty_data,
            ) {
                return;
            }
            logging::warn!("canvas edit lost field");
        }
        EditOperation::SetViewport { before, after } => {
            let viewport = if forward { *after } else { *before };
            document.set_viewport(&viewport);
        }
        EditOperation::InsertNode { index, node } => {
            if forward {
                if let Err(error) = document.insert_node(*index, node.clone()) {
                    logging::warn!(code = %error.code(), "canvas edit could not insert node");
                }
                return;
            }
            let Some(current) = document.node(node.id()).cloned() else {
                logging::warn!("canvas edit lost inserted node");
                return;
            };
            *node = current;
            let Some(position) = document.node_index(node.id()) else {
                logging::warn!("canvas edit lost inserted node");
                return;
            };
            if document.remove_node_at(position).is_none() {
                logging::warn!("canvas edit lost inserted node");
            }
        }
        EditOperation::RemoveNode { index, node } => {
            if forward {
                let Some(current) = document.node(node.id()).cloned() else {
                    logging::warn!("canvas edit lost removed node");
                    return;
                };
                *node = current;
                let Some(position) = document.node_index(node.id()) else {
                    logging::warn!("canvas edit lost removed node");
                    return;
                };
                if document.remove_node_at(position).is_none() {
                    logging::warn!("canvas edit lost removed node");
                }
                return;
            }
            if let Err(error) = document.insert_node(*index, node.clone()) {
                logging::warn!(code = %error.code(), "canvas edit could not restore node");
            }
        }
        EditOperation::InsertEdge { index, edge } => {
            if forward {
                document.insert_edge(*index, edge.clone());
                return;
            }
            if remove_edge(document, Some(*index), edge).is_none() {
                logging::warn!("canvas edit lost inserted edge");
            }
        }
        EditOperation::RemoveEdge { index, edge } => {
            if !forward {
                document.insert_edge(*index, edge.clone());
                return;
            }
            match remove_edge(document, Some(*index), edge) {
                Some(current) => *edge = current,
                None => logging::warn!("canvas edit lost removed edge"),
            }
        }
    }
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
    cleanup_empty_data: bool,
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
    if cleanup_empty_data
        && path[0] == "data"
        && let Some(Value::Object(data)) = fields.get("data")
        && data.is_empty()
    {
        fields.shift_remove("data");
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
        let mut edit = match command {
            CanvasCommand::MoveNodes { moves } => plan_move(&self.document, moves)?,
            CanvasCommand::RenameNodes { renames } => plan_rename(&self.document, renames)?,
            CanvasCommand::UpdateNodeData { id, data } => {
                return self.apply_data(id, data);
            }
            CanvasCommand::SetViewport { viewport } => {
                let mut edit = Edit::new();
                edit.set_viewport(self.document.viewport(), viewport);
                let change = self.commit(edit)?;
                logging::debug!(
                    count = change.changed().len(),
                    duration_ms = started.elapsed().as_millis() as u64,
                    "canvas command applied"
                );
                return Ok(change);
            }
            command @ (CanvasCommand::AddNode { .. }
            | CanvasCommand::DeleteNodes { .. }
            | CanvasCommand::ResizeNodes { .. }
            | CanvasCommand::Connect { .. }
            | CanvasCommand::DeleteEdges { .. }
            | CanvasCommand::Group { .. }
            | CanvasCommand::Ungroup { .. }
            | CanvasCommand::MergeGroups { .. }
            | CanvasCommand::FinishGroupDrag { .. }) => plan_structure(&self.document, command)?,
            CanvasCommand::Paste { payload, at } => plan_paste(&self.document, payload, at)?,
            CanvasCommand::Arrange {
                arrangement,
                expected_revision,
            } => {
                if expected_revision != self.edit_revision {
                    return Err(CanvasError::StaleArrangement);
                }
                arrangement.into_edit(&self.document)?
            }
            CanvasCommand::Batch { commands } => {
                let planned = plan_batch(&self.document, commands, self.edit_revision, false)?;
                let change = self.commit_batch(planned)?;
                logging::debug!(
                    count = change.added().len() + change.removed().len() + change.changed().len(),
                    duration_ms = started.elapsed().as_millis() as u64,
                    "canvas command applied"
                );
                return Ok(change);
            }
        };
        let change = self.commit(std::mem::take(&mut edit))?;
        logging::debug!(
            count = change.added().len() + change.removed().len() + change.changed().len(),
            duration_ms = started.elapsed().as_millis() as u64,
            "canvas command applied"
        );
        Ok(change)
    }

    fn apply_data(&mut self, id: NodeId, data: Value) -> Result<CanvasChange, CanvasError> {
        let started = Instant::now();
        let planned = plan_data(&self.document, id, data)?;
        let change = self.commit_batch(planned)?;
        logging::debug!(
            count = change.added().len() + change.removed().len() + change.changed().len(),
            duration_ms = started.elapsed().as_millis() as u64,
            "canvas command applied"
        );
        Ok(change)
    }

    fn commit(&mut self, mut edit: Edit) -> Result<CanvasChange, CanvasError> {
        if edit.is_empty() || edit.net_is_empty() {
            return Ok(CanvasChange::default());
        }
        let change = edit.apply(&mut self.document, true);
        if change.is_empty() {
            return Ok(change);
        }
        self.document.invalidate_original_bytes();
        self.edit_revision = self.edit_revision.saturating_add(1);
        if edit.net_has_structural() {
            self.content_revision = self.content_revision.saturating_add(1);
            edit.strip_viewport();
            self.undo.push(edit);
            if self.undo.len() > 100 {
                self.undo.remove(0);
            }
            self.redo.clear();
        }
        Ok(change)
    }

    fn commit_batch(&mut self, planned: PlannedCommand) -> Result<CanvasChange, CanvasError> {
        let PlannedCommand { mut edit, data } = planned;
        if data.is_empty() && (edit.is_empty() || edit.net_is_empty()) {
            return Ok(CanvasChange::default());
        }
        let structural = edit.net_has_structural();
        let mut data_changed = false;
        for (id, value) in &data {
            let Some(node) = self.document.node_mut(id) else {
                continue;
            };
            if node.data() != Some(value) {
                node.fields_mut().insert("data".to_owned(), value.clone());
                data_changed = true;
            }
        }
        let mut change = if edit.is_empty() {
            CanvasChange::default()
        } else {
            edit.apply(&mut self.document, true)
        };
        for (id, value) in data {
            let Some(node) = self.document.node_mut(&id) else {
                continue;
            };
            let label = node.label().map(str::to_owned);
            let mut value = value;
            if let (Some(data), Some(label)) = (value.as_object_mut(), label) {
                data.insert("label".to_owned(), Value::String(label));
            }
            if node.data() == Some(&value) {
                continue;
            }
            node.fields_mut().insert("data".to_owned(), value);
            data_changed = true;
            if !change.changed.contains(&id)
                && !change.added.contains(&id)
                && !change.removed.contains(&id)
            {
                change.changed.push(id);
            }
        }
        if change.is_empty() && !data_changed {
            return Ok(change);
        }
        self.document.invalidate_original_bytes();
        self.edit_revision = self.edit_revision.saturating_add(1);
        if structural || data_changed {
            self.content_revision = self.content_revision.saturating_add(1);
        }
        if structural {
            let mut history = edit;
            history.strip_viewport();
            self.undo.push(history);
            if self.undo.len() > 100 {
                self.undo.remove(0);
            }
            self.redo.clear();
        }
        change
            .changed
            .sort_by_key(|id| self.document.node_index(id));
        Ok(change)
    }

    pub fn undo(&mut self) -> Option<CanvasChange> {
        let started = Instant::now();
        let mut edit = self.undo.pop()?;
        let change = edit.apply(&mut self.document, false);
        self.document.invalidate_original_bytes();
        self.edit_revision = self.edit_revision.saturating_add(1);
        self.content_revision = self.content_revision.saturating_add(1);
        self.redo.push(edit);
        logging::debug!(
            count = change.added().len() + change.removed().len() + change.changed().len(),
            duration_ms = started.elapsed().as_millis() as u64,
            "canvas undo applied"
        );
        Some(change)
    }

    pub fn redo(&mut self) -> Option<CanvasChange> {
        let started = Instant::now();
        let mut edit = self.redo.pop()?;
        let change = edit.apply(&mut self.document, true);
        self.document.invalidate_original_bytes();
        self.edit_revision = self.edit_revision.saturating_add(1);
        self.content_revision = self.content_revision.saturating_add(1);
        self.undo.push(edit);
        logging::debug!(
            count = change.added().len() + change.removed().len() + change.changed().len(),
            duration_ms = started.elapsed().as_millis() as u64,
            "canvas redo applied"
        );
        Some(change)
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
        let mut nodes = Vec::new();
        let mut ids = HashSet::new();
        for node in self.document.nodes() {
            if ids.insert(node.id().clone()) {
                nodes.push(node);
            }
        }
        for edit in self.undo.iter().chain(self.redo.iter()) {
            for operation in &edit.operations {
                let node = match operation {
                    EditOperation::InsertNode { node, .. }
                    | EditOperation::RemoveNode { node, .. } => node,
                    _ => continue,
                };
                if ids.insert(node.id().clone()) {
                    nodes.push(node);
                }
            }
        }
        nodes.into_iter()
    }

    pub fn edit_revision(&self) -> u64 {
        self.edit_revision
    }

    pub(crate) fn content_revision(&self) -> u64 {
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

struct PlannedCommand {
    edit: Edit,
    data: Vec<(NodeId, Value)>,
}

fn plan_command(
    document: &CanvasDocument,
    command: CanvasCommand,
    expected_revision: u64,
    prior_content_changed: bool,
) -> Result<PlannedCommand, CanvasError> {
    let edit = match command {
        CanvasCommand::MoveNodes { moves } => plan_move(document, moves)?,
        CanvasCommand::RenameNodes { renames } => plan_rename(document, renames)?,
        CanvasCommand::UpdateNodeData { id, data } => {
            return plan_data(document, id, data);
        }
        CanvasCommand::SetViewport { viewport } => plan_viewport(document, viewport),
        CanvasCommand::AddNode { .. }
        | CanvasCommand::DeleteNodes { .. }
        | CanvasCommand::ResizeNodes { .. }
        | CanvasCommand::Connect { .. }
        | CanvasCommand::DeleteEdges { .. }
        | CanvasCommand::Group { .. }
        | CanvasCommand::Ungroup { .. }
        | CanvasCommand::MergeGroups { .. }
        | CanvasCommand::FinishGroupDrag { .. } => plan_structure(document, command)?,
        CanvasCommand::Paste { payload, at } => {
            crate::clipboard::plan_paste(document, payload, at)?
        }
        CanvasCommand::Arrange {
            arrangement,
            expected_revision: revision,
        } => {
            if revision != expected_revision || prior_content_changed {
                return Err(CanvasError::StaleArrangement);
            }
            arrangement.into_edit(document)?
        }
        CanvasCommand::Batch { commands } => {
            return plan_batch(document, commands, expected_revision, prior_content_changed);
        }
    };
    Ok(PlannedCommand {
        edit,
        data: Vec::new(),
    })
}

fn plan_data(
    document: &CanvasDocument,
    id: NodeId,
    data: Value,
) -> Result<PlannedCommand, CanvasError> {
    if !data.is_object() {
        return Err(CanvasError::InvalidCommand);
    }
    let node = document.node(&id).ok_or(CanvasError::NodeNotFound)?;
    let before_label = node.label().map(str::to_owned);
    let after_label = data
        .as_object()
        .and_then(|data| data.get("label"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let label_changed = before_label != after_label;
    let data_changed = node.data() != Some(&data);
    if !label_changed && !data_changed {
        return Ok(PlannedCommand {
            edit: Edit::new(),
            data: Vec::new(),
        });
    }
    let mut edit = Edit::new();
    if label_changed {
        edit.set_node_field(
            document,
            &id,
            &["data", "label"],
            after_label.map(Value::String),
        )?;
    }
    let data = if data_changed {
        vec![(id, data)]
    } else {
        Vec::new()
    };
    Ok(PlannedCommand { edit, data })
}

fn plan_batch(
    document: &CanvasDocument,
    commands: Vec<CanvasCommand>,
    expected_revision: u64,
    mut content_changed: bool,
) -> Result<PlannedCommand, CanvasError> {
    let mut staged = document.clone();
    let mut edit = Edit::new();
    let mut data: Vec<(NodeId, Value)> = Vec::new();
    for command in commands {
        let planned = plan_command(&staged, command, expected_revision, content_changed)?;
        content_changed |= planned.edit.net_has_structural() || !planned.data.is_empty();
        if !planned.edit.is_empty() {
            let mut planned_edit = planned.edit;
            drop(planned_edit.apply(&mut staged, true));
            edit.append(planned_edit);
        }
        for (id, value) in planned.data {
            let Some(node) = staged.node_mut(&id) else {
                return Err(CanvasError::NodeNotFound);
            };
            node.fields_mut().insert("data".to_owned(), value.clone());
            if let Some((_, existing)) = data.iter_mut().find(|(existing, _)| existing == &id) {
                *existing = value;
            } else {
                data.push((id, value));
            }
        }
    }
    Ok(PlannedCommand { edit, data })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn content_revision_ignores_viewport_updates() {
        let value = json!({
            "openflowCanvas": true,
            "nodes": [{
                "id": "a",
                "type": "testNode",
                "position": {"x": 0, "y": 0},
                "data": {"label": "a"}
            }],
            "edges": [],
            "viewport": {"x": 0, "y": 0, "zoom": 1}
        });
        let document = CanvasDocument::parse(&serde_json::to_vec(&value).unwrap()).unwrap();
        let mut session = CanvasSession::open(document);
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
        session.undo().unwrap();
        assert_eq!(session.content_revision(), 2);
        session.redo().unwrap();
        assert_eq!(session.content_revision(), 3);
    }
}
