use std::collections::{HashMap, HashSet};

use crate::document::{CanvasDocumentV2, NodeId, Point};
use crate::error::CanvasError;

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
