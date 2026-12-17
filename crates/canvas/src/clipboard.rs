use std::collections::{HashMap, HashSet};

use crate::document::{CanvasDocument, CanvasNode, NodeId, NodeLayout, Point};
use crate::error::CanvasError;
use crate::session::ViewPatch;
use crate::structure::selection_roots_v2;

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
    layouts: Vec<NodeLayout>,
}

impl CanvasClipboard {
    pub fn copy(
        document: &CanvasDocument,
        selection: &[NodeId],
        source_project: &str,
    ) -> Result<Self, CanvasError> {
        if source_project.is_empty() {
            return Err(CanvasError::ClipboardInvalid);
        }
        let tree = selection_roots_v2(selection);
        if tree.is_empty() {
            return Err(CanvasError::ClipboardInvalid);
        }
        let mut nodes = Vec::new();
        let mut layouts = Vec::new();
        for id in &tree {
            if let Some(node) = document.node(id) {
                let mut copy =
                    CanvasNode::new(node.id().clone(), node.data().clone(), node.position());
                if let Some(size) = node.size() {
                    copy = copy.with_size(size);
                }
                nodes.push(copy);
            } else if let Some(layout) = document.layout(id) {
                layouts.push(layout.clone());
            } else {
                return Err(CanvasError::NodeNotFound);
            }
        }
        if nodes.is_empty() && layouts.is_empty() {
            return Err(CanvasError::ClipboardInvalid);
        }
        Ok(Self {
            source_project: source_project.to_owned(),
            nodes,
            layouts,
        })
    }

    pub fn source_project(&self) -> &str {
        &self.source_project
    }

    pub fn nodes(&self) -> &[CanvasNode] {
        &self.nodes
    }

    pub fn layouts(&self) -> &[NodeLayout] {
        &self.layouts
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty() && self.layouts.is_empty()
    }

    pub fn contains_generation_nodes(&self) -> bool {
        !self.layouts.is_empty()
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
            layouts: Vec::new(),
        })
    }

    fn bounds(&self) -> Option<(f64, f64)> {
        let mut x = f64::INFINITY;
        let mut y = f64::INFINITY;
        for node in &self.nodes {
            x = x.min(node.position().x());
            y = y.min(node.position().y());
        }
        for layout in &self.layouts {
            x = x.min(layout.position().x());
            y = y.min(layout.position().y());
        }
        x.is_finite().then_some((x, y))
    }
}

pub fn paste_canvas_nodes(
    document: &CanvasDocument,
    clipboard: &CanvasClipboard,
    at: Point,
    project_id: &str,
) -> Result<Vec<ViewPatch>, CanvasError> {
    paste_canvas_nodes_with_layouts(document, clipboard, at, project_id, &HashMap::new())
}

pub fn paste_canvas_nodes_with_layouts(
    document: &CanvasDocument,
    clipboard: &CanvasClipboard,
    at: Point,
    project_id: &str,
    layout_ids: &HashMap<NodeId, NodeId>,
) -> Result<Vec<ViewPatch>, CanvasError> {
    if clipboard.is_empty() || project_id.is_empty() {
        return Err(CanvasError::ClipboardInvalid);
    }
    if clipboard.source_project() != project_id {
        return Err(CanvasError::ClipboardInvalid);
    }
    let Some((left, top)) = clipboard.bounds() else {
        return Err(CanvasError::ClipboardInvalid);
    };
    let mut existing: HashSet<NodeId> = document
        .nodes()
        .iter()
        .map(|node| node.id().clone())
        .chain(document.layouts().iter().map(|entry| entry.id().clone()))
        .collect();
    for target in layout_ids.values() {
        if document.node(target).is_some()
            || existing.contains(target)
            || !existing.insert(target.clone())
        {
            return Err(CanvasError::ClipboardInvalid);
        }
    }
    let mut mapping = HashMap::new();
    for node in clipboard.nodes() {
        let next = loop {
            let candidate = NodeId::new();
            if existing.insert(candidate.clone()) {
                break candidate;
            }
        };
        mapping.insert(node.id().clone(), next);
    }
    let mut patches = Vec::with_capacity(clipboard.nodes().len() + clipboard.layouts().len());
    let base = document.nodes().len();
    for (offset, node) in clipboard.nodes().iter().enumerate() {
        let target = mapping
            .get(node.id())
            .ok_or(CanvasError::ClipboardInvalid)?;
        let position = Point::new(
            translated_coordinate(node.position().x(), left, at.x()),
            translated_coordinate(node.position().y(), top, at.y()),
        )
        .map_err(|_| CanvasError::ClipboardInvalid)?;
        let mut copy = CanvasNode::new(target.clone(), node.data().clone(), position);
        if let Some(size) = node.size() {
            copy = copy.with_size(size);
        }
        patches.push(ViewPatch::AddNode {
            index: base + offset,
            node: copy,
        });
    }
    for layout in clipboard.layouts() {
        let target = layout_ids
            .get(layout.id())
            .ok_or(CanvasError::ClipboardInvalid)?;
        let position = Point::new(
            translated_coordinate(layout.position().x(), left, at.x()),
            translated_coordinate(layout.position().y(), top, at.y()),
        )
        .map_err(|_| CanvasError::ClipboardInvalid)?;
        let mut copy = NodeLayout::new(target.clone(), position).with_collapsed(layout.collapsed());
        if let Some(size) = layout.size() {
            copy = copy.with_size(size);
        }
        patches.push(ViewPatch::SetLayout { layout: copy });
    }
    Ok(patches)
}
