use std::collections::{HashMap, HashSet};

use crate::document::{CanvasDocumentV2, CanvasNode, CanvasNodeType, NodeId, Point};
use crate::error::CanvasError;
use crate::session::ViewPatch;
use crate::structure::{selection_tree_v2, world_position_v2};

fn translated_coordinate(coordinate: f64, origin: f64, target: f64) -> f64 {
    let offset = coordinate - origin;
    if offset.is_finite() {
        target + offset
    } else {
        (target - origin) + coordinate
    }
}

#[derive(Clone, Debug, Default)]
pub struct CanvasClipboard {
    source_project: String,
    nodes: Vec<CanvasNode>,
}

impl CanvasClipboard {
    pub fn copy(
        document: &CanvasDocumentV2,
        selection: &[NodeId],
        source_project: &str,
    ) -> Result<Self, CanvasError> {
        if source_project.is_empty() {
            return Err(CanvasError::ClipboardInvalid);
        }
        let tree = selection_tree_v2(document, selection);
        if tree.is_empty() {
            return Err(CanvasError::ClipboardInvalid);
        }
        let copied: HashSet<NodeId> = tree.iter().cloned().collect();
        let mut nodes = Vec::with_capacity(tree.len());
        for id in &tree {
            let node = document.node(id).ok_or(CanvasError::NodeNotFound)?;
            let mut copy = CanvasNode::new(node.id().clone(), node.data().clone(), node.position());
            if let Some(size) = node.size() {
                copy = copy.with_size(size);
            }
            match node.parent().filter(|parent| copied.contains(*parent)) {
                Some(parent) => copy = copy.with_parent(parent.clone()),
                None => {
                    copy = copy.with_position(world_position_v2(document, id)?);
                }
            }
            nodes.push(copy);
        }
        Ok(Self {
            source_project: source_project.to_owned(),
            nodes,
        })
    }

    pub fn source_project(&self) -> &str {
        &self.source_project
    }

    pub fn nodes(&self) -> &[CanvasNode] {
        &self.nodes
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    pub fn contains_reference(&self) -> bool {
        self.nodes
            .iter()
            .any(|node| node.node_type() == CanvasNodeType::Reference)
    }

    pub fn with_project_nodes(
        source_project: &str,
        nodes: Vec<CanvasNode>,
    ) -> Result<Self, CanvasError> {
        if source_project.is_empty() || nodes.is_empty() {
            return Err(CanvasError::ClipboardInvalid);
        }
        Ok(Self {
            source_project: source_project.to_owned(),
            nodes,
        })
    }
}

pub fn paste_canvas_nodes(
    document: &CanvasDocumentV2,
    clipboard: &CanvasClipboard,
    at: Point,
    project_id: &str,
) -> Result<Vec<ViewPatch>, CanvasError> {
    if clipboard.is_empty() || project_id.is_empty() {
        return Err(CanvasError::ClipboardInvalid);
    }
    if clipboard.source_project() != project_id {
        return Err(CanvasError::ClipboardInvalid);
    }
    let parents: HashMap<&NodeId, Option<&NodeId>> = clipboard
        .nodes()
        .iter()
        .map(|node| (node.id(), node.parent()))
        .collect();
    if parents.len() != clipboard.nodes().len() {
        return Err(CanvasError::ClipboardInvalid);
    }
    for node in clipboard.nodes() {
        if let Some(parent) = node.parent()
            && !parents.contains_key(parent)
        {
            return Err(CanvasError::ClipboardInvalid);
        }
    }
    let mut existing = HashSet::new();
    let mut mapping = HashMap::new();
    for node in clipboard.nodes() {
        let next = loop {
            let candidate = NodeId::new();
            if !existing.contains(&candidate) && document.node(&candidate).is_none() {
                existing.insert(candidate.clone());
                break candidate;
            }
        };
        mapping.insert(node.id().clone(), next);
    }
    let mut roots = Vec::new();
    for node in clipboard.nodes() {
        if node.parent().is_none() {
            roots.push(node.position());
        }
    }
    if roots.is_empty() {
        return Err(CanvasError::ClipboardInvalid);
    }
    let left = roots
        .iter()
        .map(|point| point.x())
        .fold(f64::INFINITY, f64::min);
    let top = roots
        .iter()
        .map(|point| point.y())
        .fold(f64::INFINITY, f64::min);
    let mut patches = Vec::with_capacity(clipboard.nodes().len());
    let base = document.nodes().len();
    for (offset, node) in clipboard.nodes().iter().enumerate() {
        let target = mapping
            .get(node.id())
            .ok_or(CanvasError::ClipboardInvalid)?;
        let position = match node.parent() {
            Some(_) => node.position(),
            None => Point::new(
                translated_coordinate(node.position().x(), left, at.x()),
                translated_coordinate(node.position().y(), top, at.y()),
            )
            .map_err(|_| CanvasError::ClipboardInvalid)?,
        };
        let mut copy = CanvasNode::new(target.clone(), node.data().clone(), position);
        if let Some(size) = node.size() {
            copy = copy.with_size(size);
        }
        if let Some(parent) = node.parent() {
            let next = mapping.get(parent).ok_or(CanvasError::ClipboardInvalid)?;
            copy = copy.with_parent(next.clone());
        }
        patches.push(ViewPatch::AddNode {
            index: base + offset,
            node: copy,
        });
    }
    Ok(patches)
}
