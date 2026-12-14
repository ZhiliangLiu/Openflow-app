use std::sync::Arc;
use std::time::Instant;

use crate::document::{CanvasDocumentV2, CanvasNode, CanvasNodeData, NodeId, Point, Size};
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
    AddNode {
        index: usize,
        node: CanvasNode,
    },
    RemoveNode {
        node: NodeId,
    },
    MoveNode {
        node: NodeId,
        position: Point,
    },
    ResizeNode {
        node: NodeId,
        size: Size,
    },
    ClearSize {
        node: NodeId,
    },
    SetParent {
        node: NodeId,
        parent: Option<NodeId>,
    },
    SetData {
        node: NodeId,
        data: CanvasNodeData,
    },
    BringNodesToFront {
        nodes: Vec<NodeId>,
    },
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
    document: Arc<CanvasDocumentV2>,
    edit_revision: u64,
    content_revision: u64,
    saved_revision: u64,
}

impl CanvasSessionV2 {
    pub fn open(document: CanvasDocumentV2) -> Self {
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

    pub fn document(&self) -> &CanvasDocumentV2 {
        self.document.as_ref()
    }

    pub fn shared_document(&self) -> Arc<CanvasDocumentV2> {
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

fn apply_view_patch(document: &mut CanvasDocumentV2, patch: ViewPatch) -> Result<(), CanvasError> {
    match patch {
        ViewPatch::AddNode { index, node } => {
            let id = node.id().clone();
            if document.node(&id).is_some() || index > document.nodes().len() {
                return Err(CanvasError::InvalidCommand);
            }
            document.insert_node(index, node)?;
        }
        ViewPatch::RemoveNode { node } => {
            let index = document
                .node_index(&node)
                .ok_or(CanvasError::NodeNotFound)?;
            if document.remove_node_at(index).is_none() {
                return Err(CanvasError::NodeNotFound);
            }
        }
        ViewPatch::MoveNode { node, position } => {
            let target = document.node_mut(&node).ok_or(CanvasError::NodeNotFound)?;
            target.set_position(position);
        }
        ViewPatch::ResizeNode { node, size } => {
            let target = document.node_mut(&node).ok_or(CanvasError::NodeNotFound)?;
            target.set_size(Some(size));
        }
        ViewPatch::ClearSize { node } => {
            let target = document.node_mut(&node).ok_or(CanvasError::NodeNotFound)?;
            target.set_size(None);
        }
        ViewPatch::SetParent { node, parent } => {
            let target = document.node_mut(&node).ok_or(CanvasError::NodeNotFound)?;
            target.set_parent(parent);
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
    }
    Ok(())
}

fn view_change(before: &CanvasDocumentV2, after: &CanvasDocumentV2) -> CanvasChange {
    let mut change = CanvasChange::default();
    let mut previous_order = before
        .nodes()
        .iter()
        .filter(|node| after.node(node.id()).is_some());
    for node in after.nodes() {
        match before.node(node.id()) {
            None => change.added.push(node.id().clone()),
            Some(previous) => {
                let order_changed = previous_order.next().map(|node| node.id()) != Some(node.id());
                if order_changed || previous != node.as_ref() {
                    change.changed.push(node.id().clone());
                }
            }
        }
    }
    for node in before.nodes() {
        if after.node(node.id()).is_none() {
            change.removed.push(node.id().clone());
        }
    }
    change
}

fn validate_view_patch_result(document: &CanvasDocumentV2) -> Result<(), CanvasError> {
    document.validate().map_err(|error| match error {
        CanvasError::InvalidDocument("parent") | CanvasError::InvalidNodeId => {
            CanvasError::InvalidCommand
        }
        other => other,
    })
}
