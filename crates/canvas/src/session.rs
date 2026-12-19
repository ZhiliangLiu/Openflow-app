use std::sync::Arc;
use std::time::Instant;

use crate::document::{
    CanvasDocument, CanvasNode, CanvasNodeData, NodeId, NodeLayout, Point, Size,
};
use crate::error::CanvasError;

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

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum ViewPatch {
    AddNode { index: usize, node: CanvasNode },
    RemoveNode { node: NodeId },
    MoveNode { node: NodeId, position: Point },
    ResizeNode { node: NodeId, size: Size },
    ClearSize { node: NodeId },
    SetData { node: NodeId, data: CanvasNodeData },
    BringNodesToFront { nodes: Vec<NodeId> },
    SetLayout { layout: NodeLayout },
}

#[derive(Clone, Debug, Default)]
pub struct CanvasPatch {
    expected_revision: u64,
    patches: Vec<ViewPatch>,
}

impl CanvasPatch {
    pub fn new(expected_revision: u64) -> Self {
        Self {
            expected_revision,
            patches: Vec::new(),
        }
    }

    pub fn with(mut self, patch: ViewPatch) -> Self {
        self.patches.push(patch);
        self
    }

    pub fn with_patches(mut self, patches: Vec<ViewPatch>) -> Self {
        self.patches.extend(patches);
        self
    }

    pub fn push(&mut self, patch: ViewPatch) {
        self.patches.push(patch);
    }

    pub fn expected_revision(&self) -> u64 {
        self.expected_revision
    }

    pub fn patches(&self) -> &[ViewPatch] {
        &self.patches
    }

    pub fn is_empty(&self) -> bool {
        self.patches.is_empty()
    }
}

pub struct CanvasSessionV2 {
    document: Arc<CanvasDocument>,
    edit_revision: u64,
    content_revision: u64,
    saved_revision: u64,
}

impl CanvasSessionV2 {
    pub fn open(document: CanvasDocument) -> Self {
        Self {
            document: Arc::new(document),
            edit_revision: 0,
            content_revision: 0,
            saved_revision: 0,
        }
    }

    pub fn apply(&mut self, patch: CanvasPatch) -> Result<CanvasChange, CanvasError> {
        if patch.is_empty() {
            return Ok(CanvasChange::default());
        }
        if patch.expected_revision() != self.content_revision {
            return Err(CanvasError::StaleArrangement);
        }
        let started = Instant::now();
        let mut staged = (*self.document).clone();
        for view_patch in patch.patches {
            apply_view_patch(&mut staged, view_patch)?;
        }
        let change = view_change(&self.document, &staged);
        if change.is_empty() {
            return Ok(change);
        }
        validate_view_patch_result(&staged)?;
        staged.invalidate_original_bytes();
        self.document = Arc::new(staged);
        self.edit_revision = self.edit_revision.saturating_add(1);
        self.content_revision = self.content_revision.saturating_add(1);
        logging::debug!(
            count = change.added().len() + change.removed().len() + change.changed().len(),
            duration_ms = started.elapsed().as_millis() as u64,
            "canvas.view_patch_applied"
        );
        Ok(change)
    }

    pub fn document(&self) -> &CanvasDocument {
        self.document.as_ref()
    }

    pub fn shared_document(&self) -> Arc<CanvasDocument> {
        Arc::clone(&self.document)
    }

    pub fn edit_revision(&self) -> u64 {
        self.edit_revision
    }

    pub fn content_revision(&self) -> u64 {
        self.content_revision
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

fn apply_view_patch(document: &mut CanvasDocument, patch: ViewPatch) -> Result<(), CanvasError> {
    match patch {
        ViewPatch::AddNode { index, node } => {
            let id = node.id().clone();
            if document.node(&id).is_some()
                || document.layout(&id).is_some()
                || index > document.nodes().len()
            {
                return Err(CanvasError::InvalidCommand);
            }
            document.insert_node(index, node)?;
        }
        ViewPatch::RemoveNode { node } => {
            if let Some(index) = document.node_index(&node) {
                if document.remove_node_at(index).is_none() {
                    return Err(CanvasError::NodeNotFound);
                }
            } else if let Some(index) = document.layout_index(&node) {
                if document.remove_layout_at(index).is_none() {
                    return Err(CanvasError::NodeNotFound);
                }
            } else {
                return Err(CanvasError::NodeNotFound);
            }
        }
        ViewPatch::MoveNode { node, position } => {
            if let Some(target) = document.node_mut(&node) {
                target.set_position(position);
            } else if let Some(layout) = document.layout_mut(&node) {
                layout.set_position(position);
            } else {
                document.insert_layout(NodeLayout::new(node, position))?;
            }
        }
        ViewPatch::ResizeNode { node, size } => {
            if let Some(target) = document.node_mut(&node) {
                target.set_size(Some(size));
            } else if let Some(layout) = document.layout_mut(&node) {
                layout.set_size(Some(size));
            } else {
                return Err(CanvasError::NodeNotFound);
            }
        }
        ViewPatch::ClearSize { node } => {
            if let Some(target) = document.node_mut(&node) {
                target.set_size(None);
            } else if let Some(layout) = document.layout_mut(&node) {
                layout.set_size(None);
            } else {
                return Err(CanvasError::NodeNotFound);
            }
        }
        ViewPatch::SetData { node, data } => {
            let target = document.node_mut(&node).ok_or(CanvasError::NodeNotFound)?;
            if target.node_type() != data.node_type() {
                return Err(CanvasError::InvalidCommand);
            }
            target.set_data(data);
        }
        ViewPatch::BringNodesToFront { nodes } => {
            document.bring_nodes_to_front(&nodes)?;
        }
        ViewPatch::SetLayout { layout } => {
            document.replace_layout(layout)?;
        }
    }
    Ok(())
}

fn view_change(before: &CanvasDocument, after: &CanvasDocument) -> CanvasChange {
    let mut change = CanvasChange::default();
    let mut previous_node_order = before
        .nodes()
        .iter()
        .map(|node| node.id())
        .filter(|id| after.node(id).is_some());
    for node in after.nodes() {
        match before.node(node.id()) {
            None => change.added.push(node.id().clone()),
            Some(previous) => {
                let order_changed = previous_node_order.next() != Some(node.id());
                if order_changed || previous != node.as_ref() {
                    change.changed.push(node.id().clone());
                }
            }
        }
    }
    let mut previous_layout_order = before
        .layouts()
        .iter()
        .map(|entry| entry.id())
        .filter(|id| after.layout(id).is_some());
    for layout in after.layouts() {
        match before.layout(layout.id()) {
            None => change.added.push(layout.id().clone()),
            Some(previous) => {
                let order_changed = previous_layout_order.next() != Some(layout.id());
                if order_changed || previous != layout.as_ref() {
                    change.changed.push(layout.id().clone());
                }
            }
        }
    }
    for node in before.nodes() {
        if after.node(node.id()).is_none() {
            change.removed.push(node.id().clone());
        }
    }
    for layout in before.layouts() {
        if after.layout(layout.id()).is_none() {
            change.removed.push(layout.id().clone());
        }
    }
    change
}

fn validate_view_patch_result(document: &CanvasDocument) -> Result<(), CanvasError> {
    document.validate().map_err(|error| match error {
        CanvasError::InvalidNodeId => CanvasError::InvalidCommand,
        other => other,
    })
}

#[cfg(test)]
mod tests {
    use super::view_change;
    use crate::document::{
        CanvasDocument, CanvasNode, CanvasNodeData, NodeId, NodeLayout, NoteContent, Point,
    };

    #[test]
    fn view_change_moving_id_between_nodes_and_layouts_does_not_mark_siblings_changed() {
        let moved_id = NodeId::parse("moved").expect("valid id");
        let sibling_node_id = NodeId::parse("sibling-node").expect("valid id");
        let sibling_layout_id = NodeId::parse("sibling-layout").expect("valid id");
        let origin = Point::new(0.0, 0.0).expect("valid point");

        let mut before =
            CanvasDocument::new("doc".to_owned(), "Test".to_owned()).expect("valid doc");
        before
            .insert_node(
                0,
                CanvasNode::new(
                    moved_id.clone(),
                    CanvasNodeData::Note(NoteContent::new("moved".to_owned())),
                    origin,
                ),
            )
            .expect("insert moved node");
        before
            .insert_node(
                1,
                CanvasNode::new(
                    sibling_node_id.clone(),
                    CanvasNodeData::Note(NoteContent::new("sibling".to_owned())),
                    origin,
                ),
            )
            .expect("insert sibling node");
        before
            .insert_layout(NodeLayout::new(sibling_layout_id.clone(), origin))
            .expect("insert sibling layout");

        let mut after =
            CanvasDocument::new("doc".to_owned(), "Test".to_owned()).expect("valid doc");
        after
            .insert_node(
                0,
                CanvasNode::new(
                    sibling_node_id.clone(),
                    CanvasNodeData::Note(NoteContent::new("sibling".to_owned())),
                    origin,
                ),
            )
            .expect("insert sibling node");
        after
            .insert_layout(NodeLayout::new(sibling_layout_id.clone(), origin))
            .expect("insert sibling layout");
        after
            .insert_layout(NodeLayout::new(moved_id.clone(), origin))
            .expect("insert moved layout");

        let node_to_layout = view_change(&before, &after);
        assert_eq!(node_to_layout.added(), std::slice::from_ref(&moved_id));
        assert_eq!(node_to_layout.removed(), std::slice::from_ref(&moved_id));
        assert!(node_to_layout.changed().is_empty());

        let layout_to_node = view_change(&after, &before);
        assert_eq!(layout_to_node.added(), std::slice::from_ref(&moved_id));
        assert_eq!(layout_to_node.removed(), std::slice::from_ref(&moved_id));
        assert!(layout_to_node.changed().is_empty());
    }
}
