use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::Arc;

use serde_json::{Map, Value};
use uuid::Uuid;

use crate::error::CanvasError;

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(String);

impl NodeId {
    pub fn parse(text: &str) -> Result<Self, CanvasError> {
        if text.is_empty()
            || text == "."
            || text == ".."
            || text.contains('/')
            || text.contains('\\')
            || text.contains('\0')
        {
            return Err(CanvasError::InvalidNodeId);
        }
        Ok(Self(text.to_owned()))
    }

    pub fn new() -> Self {
        Self(Uuid::new_v4().to_string())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Default for NodeId {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for NodeId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EdgeId(String);

impl EdgeId {
    pub fn parse(text: &str) -> Result<Self, CanvasError> {
        if text.is_empty() {
            return Err(CanvasError::InvalidCommand);
        }
        Ok(Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for EdgeId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    x: f64,
    y: f64,
}

impl Point {
    pub fn new(x: f64, y: f64) -> Result<Self, CanvasError> {
        if !x.is_finite() || !y.is_finite() {
            return Err(CanvasError::InvalidCommand);
        }
        Ok(Self { x, y })
    }

    pub fn x(&self) -> f64 {
        self.x
    }

    pub fn y(&self) -> f64 {
        self.y
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Size {
    width: f64,
    height: f64,
}

impl Size {
    pub fn new(width: f64, height: f64) -> Result<Self, CanvasError> {
        if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
            return Err(CanvasError::InvalidCommand);
        }
        Ok(Self { width, height })
    }

    pub fn width(&self) -> f64 {
        self.width
    }

    pub fn height(&self) -> f64 {
        self.height
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    x: f64,
    y: f64,
    zoom: f64,
}

impl Viewport {
    pub fn new(x: f64, y: f64, zoom: f64) -> Result<Self, CanvasError> {
        if !x.is_finite() || !y.is_finite() || !zoom.is_finite() || zoom <= 0.0 {
            return Err(CanvasError::InvalidCommand);
        }
        Ok(Self { x, y, zoom })
    }

    pub fn x(&self) -> f64 {
        self.x
    }

    pub fn y(&self) -> f64 {
        self.y
    }

    pub fn zoom(&self) -> f64 {
        self.zoom
    }
}

#[derive(Clone, Debug)]
pub struct Node {
    id: NodeId,
    fields: Map<String, Value>,
}

impl Node {
    pub fn id(&self) -> &NodeId {
        &self.id
    }

    pub fn node_type(&self) -> Option<&str> {
        self.fields.get("type").and_then(Value::as_str)
    }

    pub fn position(&self) -> Option<Point> {
        let position = self.fields.get("position")?.as_object()?;
        let x = position.get("x")?.as_f64()?;
        let y = position.get("y")?.as_f64()?;
        Point::new(x, y).ok()
    }

    pub fn parent(&self) -> Option<&str> {
        self.fields.get("parentNode").and_then(Value::as_str)
    }

    pub fn label(&self) -> Option<&str> {
        self.data()
            .and_then(Value::as_object)
            .and_then(|data| data.get("label"))
            .and_then(Value::as_str)
    }

    pub fn data(&self) -> Option<&Value> {
        self.fields.get("data")
    }

    pub fn fields(&self) -> &Map<String, Value> {
        &self.fields
    }

    pub(crate) fn from_fields(fields: Map<String, Value>) -> Result<Self, CanvasError> {
        let id = fields
            .get("id")
            .and_then(Value::as_str)
            .ok_or(CanvasError::InvalidNodeId)?;
        let id = NodeId::parse(id)?;
        Ok(Self { id, fields })
    }

    pub(crate) fn fields_mut(&mut self) -> &mut Map<String, Value> {
        &mut self.fields
    }
}

#[derive(Clone, Debug)]
pub struct Edge {
    id: Option<EdgeId>,
    source: NodeId,
    target: NodeId,
    fields: Map<String, Value>,
}

impl Edge {
    pub fn id(&self) -> Option<&EdgeId> {
        self.id.as_ref()
    }

    pub fn source(&self) -> &NodeId {
        &self.source
    }

    pub fn target(&self) -> &NodeId {
        &self.target
    }

    pub fn source_handle(&self) -> Option<&str> {
        self.fields.get("sourceHandle").and_then(Value::as_str)
    }

    pub fn target_handle(&self) -> Option<&str> {
        self.fields.get("targetHandle").and_then(Value::as_str)
    }

    pub fn fields(&self) -> &Map<String, Value> {
        &self.fields
    }

    pub(crate) fn from_fields(fields: Map<String, Value>) -> Result<Self, CanvasError> {
        let id = fields
            .get("id")
            .and_then(Value::as_str)
            .filter(|text| !text.is_empty())
            .map(|text| EdgeId(text.to_owned()));
        let source = fields
            .get("source")
            .and_then(Value::as_str)
            .ok_or(CanvasError::DanglingEdge)
            .and_then(NodeId::parse)
            .map_err(|_| CanvasError::DanglingEdge)?;
        let target = fields
            .get("target")
            .and_then(Value::as_str)
            .ok_or(CanvasError::DanglingEdge)
            .and_then(NodeId::parse)
            .map_err(|_| CanvasError::DanglingEdge)?;
        Ok(Self {
            id,
            source,
            target,
            fields,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CanvasHeader {
    Candidate,
    NeedsFullDocument,
    NotCanvas,
}

const UTF8_BOM: &[u8] = b"\xef\xbb\xbf";

pub fn is_canvas_header(prefix: &[u8], file_is_complete: bool) -> CanvasHeader {
    if !file_is_complete && UTF8_BOM.starts_with(prefix) {
        return CanvasHeader::NeedsFullDocument;
    }
    let prefix = prefix.strip_prefix(UTF8_BOM).unwrap_or(prefix);
    let start = skip_whitespace(prefix, 0);
    if !file_is_complete && start == prefix.len() {
        return CanvasHeader::NeedsFullDocument;
    }
    if prefix.get(start) != Some(&b'{') {
        return CanvasHeader::NotCanvas;
    }
    if has_marker_first(prefix, start) {
        return CanvasHeader::Candidate;
    }
    match parse_legacy_json(prefix) {
        Ok(Value::Object(root)) => {
            if root.get("openflowCanvas") == Some(&Value::Bool(true)) {
                CanvasHeader::Candidate
            } else {
                CanvasHeader::NotCanvas
            }
        }
        Ok(_) => CanvasHeader::NotCanvas,
        Err(_) if file_is_complete => CanvasHeader::NotCanvas,
        Err(_) => CanvasHeader::NeedsFullDocument,
    }
}

fn skip_whitespace(bytes: &[u8], mut index: usize) -> usize {
    while bytes.get(index).is_some_and(u8::is_ascii_whitespace) {
        index += 1;
    }
    index
}

fn has_marker_first(bytes: &[u8], mut index: usize) -> bool {
    const MARKER: &[u8] = br#""openflowCanvas""#;
    index = skip_whitespace(bytes, index + 1);
    if !bytes[index..].starts_with(MARKER) {
        return false;
    }
    index = skip_whitespace(bytes, index + MARKER.len());
    if bytes.get(index) != Some(&b':') {
        return false;
    }
    index = skip_whitespace(bytes, index + 1);
    if !bytes[index..].starts_with(b"true") {
        return false;
    }
    index = skip_whitespace(bytes, index + 4);
    matches!(bytes.get(index), Some(b',') | Some(b'}'))
}

fn parse_legacy_json(bytes: &[u8]) -> Result<Value, serde_json::Error> {
    match serde_json::from_slice(bytes) {
        Err(original_error) if original_error.is_syntax() => {
            if let Some(repaired) = repair_unpaired_surrogates(bytes) {
                serde_json::from_slice(&repaired)
            } else {
                Err(original_error)
            }
        }
        result => result,
    }
}

fn repair_unpaired_surrogates(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut string_start = None;
    let mut offset = 0;
    let mut copied_until = 0;
    let mut repaired = Vec::new();
    while let Some(&byte) = bytes.get(offset) {
        match byte {
            b'"' => {
                if let Some(start) = string_start.take() {
                    if copied_until > start
                        && bytes.get(skip_whitespace(bytes, offset + 1)) == Some(&b':')
                    {
                        return None;
                    }
                } else {
                    string_start = Some(offset);
                }
                offset += 1;
            }
            b'\\' if string_start.is_some() => match escaped_utf16_unit(&bytes[offset..]) {
                Some(0xd800..=0xdbff)
                    if matches!(
                        escaped_utf16_unit(&bytes[offset + 6..]),
                        Some(0xdc00..=0xdfff)
                    ) =>
                {
                    offset += 12;
                }
                Some(0xd800..=0xdfff) => {
                    repaired.extend_from_slice(&bytes[copied_until..offset]);
                    repaired.extend_from_slice(br"\ufffd");
                    offset += 6;
                    copied_until = offset;
                }
                _ => offset += 2,
            },
            _ => offset += 1,
        }
    }
    if copied_until == 0 {
        return None;
    }
    repaired.extend_from_slice(&bytes[copied_until..]);
    Some(repaired)
}

fn escaped_utf16_unit(bytes: &[u8]) -> Option<u16> {
    let digits = bytes.strip_prefix(br"\u")?.get(..4)?;
    if !digits.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    u16::from_str_radix(std::str::from_utf8(digits).ok()?, 16).ok()
}

#[derive(Clone, Debug)]
pub struct CanvasDocument {
    root: Map<String, Value>,
    nodes: Vec<Arc<Node>>,
    edges: Vec<Arc<Edge>>,
    index: HashMap<NodeId, usize>,
    viewport: Viewport,
    viewport_fields: Map<String, Value>,
    original_bytes: Option<Arc<[u8]>>,
}

impl CanvasDocument {
    pub fn new() -> Self {
        let viewport = Viewport {
            x: 0.0,
            y: 0.0,
            zoom: 1.0,
        };
        let mut viewport_fields = Map::new();
        viewport_fields.insert("x".to_owned(), Value::from(0));
        viewport_fields.insert("y".to_owned(), Value::from(0));
        viewport_fields.insert("zoom".to_owned(), Value::from(1));
        Self {
            root: Map::new(),
            nodes: Vec::new(),
            edges: Vec::new(),
            index: HashMap::new(),
            viewport,
            viewport_fields,
            original_bytes: None,
        }
    }

    pub fn parse(bytes: &[u8]) -> Result<Self, CanvasError> {
        let input = bytes.strip_prefix(UTF8_BOM).unwrap_or(bytes);
        let value = parse_legacy_json(input).map_err(CanvasError::Json)?;
        let Value::Object(mut root) = value else {
            return Err(CanvasError::NotCanvas);
        };
        if root.shift_remove("openflowCanvas") != Some(Value::Bool(true)) {
            return Err(CanvasError::NotCanvas);
        }
        let nodes = match root.shift_remove("nodes") {
            Some(Value::Array(nodes)) => nodes,
            _ => return Err(CanvasError::InvalidDocument("nodes")),
        };
        let edges = match root.shift_remove("edges") {
            Some(Value::Array(edges)) => edges,
            _ => return Err(CanvasError::InvalidDocument("edges")),
        };
        let (viewport, viewport_fields) = match root.shift_remove("viewport") {
            Some(Value::Object(fields)) => parse_viewport(&fields)?,
            _ => return Err(CanvasError::InvalidDocument("viewport")),
        };

        let mut index = HashMap::new();
        let mut stored_nodes = Vec::with_capacity(nodes.len());
        for value in nodes {
            let Value::Object(fields) = value else {
                return Err(CanvasError::InvalidNodeId);
            };
            let node = Node::from_fields(fields)?;
            if index.insert(node.id.clone(), stored_nodes.len()).is_some() {
                return Err(CanvasError::InvalidNodeId);
            }
            stored_nodes.push(Arc::new(node));
        }

        let mut stored_edges = Vec::with_capacity(edges.len());
        for value in edges {
            let Value::Object(fields) = value else {
                return Err(CanvasError::DanglingEdge);
            };
            let edge = Edge::from_fields(fields)?;
            if !index.contains_key(&edge.source) || !index.contains_key(&edge.target) {
                return Err(CanvasError::DanglingEdge);
            }
            stored_edges.push(Arc::new(edge));
        }

        Ok(Self {
            root,
            nodes: stored_nodes,
            edges: stored_edges,
            index,
            viewport,
            viewport_fields,
            original_bytes: Some(Arc::from(bytes)),
        })
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>, CanvasError> {
        self.validate()?;
        if let Some(bytes) = &self.original_bytes {
            return Ok(bytes.to_vec());
        }
        let mut root = Map::new();
        root.insert("openflowCanvas".to_owned(), Value::Bool(true));
        root.insert(
            "nodes".to_owned(),
            Value::Array(
                self.nodes
                    .iter()
                    .map(|node| Value::Object(node.fields.clone()))
                    .collect(),
            ),
        );
        root.insert(
            "edges".to_owned(),
            Value::Array(
                self.edges
                    .iter()
                    .map(|edge| Value::Object(edge.fields.clone()))
                    .collect(),
            ),
        );
        root.insert(
            "viewport".to_owned(),
            Value::Object(self.viewport_fields.clone()),
        );
        for (key, value) in &self.root {
            root.insert(key.clone(), value.clone());
        }
        serde_json::to_vec(&Value::Object(root)).map_err(CanvasError::Json)
    }

    pub fn nodes(&self) -> &[Arc<Node>] {
        &self.nodes
    }

    pub fn edges(&self) -> &[Arc<Edge>] {
        &self.edges
    }

    pub fn viewport(&self) -> Viewport {
        self.viewport
    }

    pub fn node(&self, id: &NodeId) -> Option<&Node> {
        self.index
            .get(id)
            .and_then(|&index| self.nodes.get(index))
            .map(Arc::as_ref)
    }

    pub fn validate(&self) -> Result<(), CanvasError> {
        let mut ids = HashSet::with_capacity(self.nodes.len());
        for node in &self.nodes {
            if !ids.insert(node.id.clone()) {
                return Err(CanvasError::InvalidNodeId);
            }
            if node.fields.get("id").and_then(Value::as_str) != Some(node.id.as_str()) {
                return Err(CanvasError::InvalidNodeId);
            }
        }
        for edge in &self.edges {
            if !ids.contains(&edge.source) || !ids.contains(&edge.target) {
                return Err(CanvasError::DanglingEdge);
            }
            let source = edge
                .fields
                .get("source")
                .and_then(Value::as_str)
                .ok_or(CanvasError::DanglingEdge)
                .and_then(NodeId::parse)
                .map_err(|_| CanvasError::DanglingEdge)?;
            let target = edge
                .fields
                .get("target")
                .and_then(Value::as_str)
                .ok_or(CanvasError::DanglingEdge)
                .and_then(NodeId::parse)
                .map_err(|_| CanvasError::DanglingEdge)?;
            if source != edge.source || target != edge.target {
                return Err(CanvasError::DanglingEdge);
            }
        }
        let (viewport, _) = parse_viewport(&self.viewport_fields)?;
        if viewport != self.viewport {
            return Err(CanvasError::InvalidDocument("viewport"));
        }
        Ok(())
    }

    pub(crate) fn root_fields(&self) -> &Map<String, Value> {
        &self.root
    }

    pub(crate) fn viewport_fields(&self) -> &Map<String, Value> {
        &self.viewport_fields
    }

    pub(crate) fn node_index(&self, id: &NodeId) -> Option<usize> {
        self.index.get(id).copied()
    }

    pub(crate) fn node_mut(&mut self, id: &NodeId) -> Option<&mut Node> {
        let index = self.node_index(id)?;
        let node = self.nodes.get_mut(index)?;
        Some(Arc::make_mut(node))
    }

    pub(crate) fn insert_node(&mut self, index: usize, node: Node) -> Result<(), CanvasError> {
        if index > self.nodes.len() || self.index.contains_key(node.id()) {
            return Err(CanvasError::InvalidNodeId);
        }
        self.nodes.insert(index, Arc::new(node));
        self.reindex();
        Ok(())
    }

    pub(crate) fn remove_node_at(&mut self, index: usize) -> Option<Node> {
        if index >= self.nodes.len() {
            return None;
        }
        let node = self.nodes.remove(index);
        self.reindex();
        Some(into_owned_node(node))
    }

    pub(crate) fn edge_at(&self, index: usize) -> Option<&Edge> {
        self.edges.get(index).map(Arc::as_ref)
    }

    pub(crate) fn insert_edge(&mut self, index: usize, edge: Edge) -> Result<(), CanvasError> {
        if index > self.edges.len() {
            return Err(CanvasError::HistoryConflict);
        }
        self.edges.insert(index, Arc::new(edge));
        Ok(())
    }

    pub(crate) fn remove_edge_at(&mut self, index: usize) -> Option<Edge> {
        if index >= self.edges.len() {
            return None;
        }
        Some(into_owned_edge(self.edges.remove(index)))
    }

    pub(crate) fn set_viewport(&mut self, viewport: &Viewport) {
        self.viewport = *viewport;
        self.viewport_fields
            .insert("x".to_owned(), Value::from(viewport.x));
        self.viewport_fields
            .insert("y".to_owned(), Value::from(viewport.y));
        self.viewport_fields
            .insert("zoom".to_owned(), Value::from(viewport.zoom));
    }

    pub(crate) fn from_parts(
        root: Map<String, Value>,
        viewport_fields: Map<String, Value>,
        nodes: Vec<Node>,
        edges: Vec<Edge>,
    ) -> Result<Self, CanvasError> {
        let (viewport, viewport_fields) = parse_viewport(&viewport_fields)?;
        let nodes: Vec<Arc<Node>> = nodes.into_iter().map(Arc::new).collect();
        let edges: Vec<Arc<Edge>> = edges.into_iter().map(Arc::new).collect();
        let mut index = HashMap::new();
        for (position, node) in nodes.iter().enumerate() {
            if index.insert(node.id.clone(), position).is_some() {
                return Err(CanvasError::InvalidNodeId);
            }
        }
        for edge in &edges {
            if !index.contains_key(&edge.source) || !index.contains_key(&edge.target) {
                return Err(CanvasError::DanglingEdge);
            }
        }
        let document = Self {
            root,
            nodes,
            edges,
            index,
            viewport,
            viewport_fields,
            original_bytes: None,
        };
        document.validate()?;
        Ok(document)
    }

    pub(crate) fn invalidate_original_bytes(&mut self) {
        self.original_bytes = None;
    }

    fn reindex(&mut self) {
        self.index.clear();
        for (position, node) in self.nodes.iter().enumerate() {
            self.index.insert(node.id.clone(), position);
        }
    }
}

impl Default for CanvasDocument {
    fn default() -> Self {
        Self::new()
    }
}

fn into_owned_node(node: Arc<Node>) -> Node {
    match Arc::try_unwrap(node) {
        Ok(node) => node,
        Err(node) => (*node).clone(),
    }
}

fn into_owned_edge(edge: Arc<Edge>) -> Edge {
    match Arc::try_unwrap(edge) {
        Ok(edge) => edge,
        Err(edge) => (*edge).clone(),
    }
}

fn parse_viewport(
    fields: &Map<String, Value>,
) -> Result<(Viewport, Map<String, Value>), CanvasError> {
    let x = fields
        .get("x")
        .and_then(Value::as_f64)
        .ok_or(CanvasError::InvalidDocument("viewport"))?;
    let y = fields
        .get("y")
        .and_then(Value::as_f64)
        .ok_or(CanvasError::InvalidDocument("viewport"))?;
    let zoom = fields
        .get("zoom")
        .and_then(Value::as_f64)
        .ok_or(CanvasError::InvalidDocument("viewport"))?;
    let viewport =
        Viewport::new(x, y, zoom).map_err(|_| CanvasError::InvalidDocument("viewport"))?;
    Ok((viewport, fields.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unedited_bytes_are_shared_not_copied() {
        let bytes =
            br#"{"openflowCanvas":true,"nodes":[],"edges":[],"viewport":{"x":0,"y":0,"zoom":1}}"#;
        let document = CanvasDocument::parse(bytes).unwrap();
        let clone = document.clone();
        let original = document.original_bytes.as_ref().expect("bytes");
        let copied = clone.original_bytes.as_ref().expect("bytes");
        assert!(Arc::ptr_eq(original, copied));
    }
}
