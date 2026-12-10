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
    pub const MIN_ZOOM: f64 = 0.2;
    pub const MAX_ZOOM: f64 = 8.0;
    pub const DEFAULT: Self = Self {
        x: 0.0,
        y: 0.0,
        zoom: 1.0,
    };

    pub fn new(x: f64, y: f64, zoom: f64) -> Result<Self, CanvasError> {
        if !x.is_finite() || !y.is_finite() || !zoom.is_finite() || zoom <= 0.0 {
            return Err(CanvasError::InvalidCommand);
        }
        Ok(Self { x, y, zoom })
    }

    pub fn clamped(x: f64, y: f64, zoom: f64) -> Result<Self, CanvasError> {
        if !x.is_finite() || !y.is_finite() || !zoom.is_finite() {
            return Err(CanvasError::InvalidCommand);
        }
        Ok(Self {
            x,
            y,
            zoom: zoom.clamp(Self::MIN_ZOOM, Self::MAX_ZOOM),
        })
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum CanvasNodeType {
    Reference,
    Media,
    Note,
    Group,
    TrumanMap,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ReferenceView {
    target: String,
    active_variant: Option<String>,
    collapsed: bool,
}

impl ReferenceView {
    pub fn new(target: String) -> Result<Self, CanvasError> {
        if !valid_text(&target) {
            return Err(CanvasError::InvalidDocument("data"));
        }
        Ok(Self {
            target,
            active_variant: None,
            collapsed: false,
        })
    }

    pub fn with_active_variant(mut self, active_variant: String) -> Result<Self, CanvasError> {
        if !valid_text(&active_variant) {
            return Err(CanvasError::InvalidDocument("data"));
        }
        self.active_variant = Some(active_variant);
        Ok(self)
    }

    pub fn with_collapsed(mut self, collapsed: bool) -> Self {
        self.collapsed = collapsed;
        self
    }

    pub fn target(&self) -> &str {
        &self.target
    }

    pub fn active_variant(&self) -> Option<&str> {
        self.active_variant.as_deref()
    }

    pub fn collapsed(&self) -> bool {
        self.collapsed
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct MediaContent {
    src: String,
    label: Option<String>,
}

impl MediaContent {
    pub fn new(src: String) -> Result<Self, CanvasError> {
        if !valid_project_path(&src) {
            return Err(CanvasError::InvalidDocument("data"));
        }
        Ok(Self { src, label: None })
    }

    pub fn with_label(mut self, label: String) -> Result<Self, CanvasError> {
        if !valid_text(&label) {
            return Err(CanvasError::InvalidDocument("data"));
        }
        self.label = Some(label);
        Ok(self)
    }

    pub fn src(&self) -> &str {
        &self.src
    }

    pub fn label(&self) -> Option<&str> {
        self.label.as_deref()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct NoteContent {
    text: String,
}

impl NoteContent {
    pub fn new(text: String) -> Self {
        Self { text }
    }

    pub fn text(&self) -> &str {
        &self.text
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct GroupStyle {
    fields: Map<String, Value>,
}

impl GroupStyle {
    pub fn new(fields: Map<String, Value>) -> Self {
        Self { fields }
    }

    pub fn fields(&self) -> &Map<String, Value> {
        &self.fields
    }

    pub fn is_empty(&self) -> bool {
        self.fields.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct GroupContent {
    name: Option<String>,
    style: Option<GroupStyle>,
}

impl GroupContent {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_name(mut self, name: String) -> Result<Self, CanvasError> {
        if !valid_text(&name) {
            return Err(CanvasError::InvalidDocument("data"));
        }
        self.name = Some(name);
        Ok(self)
    }

    pub fn with_style(mut self, style: GroupStyle) -> Self {
        self.style = if style.is_empty() { None } else { Some(style) };
        self
    }

    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    pub fn style(&self) -> Option<&GroupStyle> {
        self.style.as_ref()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct TrumanMapContent {
    src: String,
    name: Option<String>,
}

impl TrumanMapContent {
    pub fn new(src: String) -> Result<Self, CanvasError> {
        if !valid_scene_path(&src) {
            return Err(CanvasError::InvalidDocument("data"));
        }
        Ok(Self { src, name: None })
    }

    pub fn with_name(mut self, name: String) -> Result<Self, CanvasError> {
        if !valid_text(&name) {
            return Err(CanvasError::InvalidDocument("data"));
        }
        self.name = Some(name);
        Ok(self)
    }

    pub fn src(&self) -> &str {
        &self.src
    }

    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CanvasNodeData {
    Reference(ReferenceView),
    Media(MediaContent),
    Note(NoteContent),
    Group(GroupContent),
    TrumanMap(TrumanMapContent),
}

impl CanvasNodeData {
    pub fn node_type(&self) -> CanvasNodeType {
        match self {
            Self::Reference(_) => CanvasNodeType::Reference,
            Self::Media(_) => CanvasNodeType::Media,
            Self::Note(_) => CanvasNodeType::Note,
            Self::Group(_) => CanvasNodeType::Group,
            Self::TrumanMap(_) => CanvasNodeType::TrumanMap,
        }
    }

    fn type_name(&self) -> &'static str {
        match self {
            Self::Reference(_) => "ref",
            Self::Media(_) => "media",
            Self::Note(_) => "note",
            Self::Group(_) => "group",
            Self::TrumanMap(_) => "trumanmap",
        }
    }

    fn to_value(&self) -> Value {
        let mut data = Map::new();
        match self {
            Self::Reference(view) => {
                data.insert("target".to_owned(), Value::String(view.target().to_owned()));
                if view.active_variant().is_some() || view.collapsed() {
                    let mut value = Map::new();
                    if let Some(active_variant) = view.active_variant() {
                        value.insert(
                            "activeVariant".to_owned(),
                            Value::String(active_variant.to_owned()),
                        );
                    }
                    if view.collapsed() {
                        value.insert("collapsed".to_owned(), Value::Bool(true));
                    }
                    data.insert("view".to_owned(), Value::Object(value));
                }
            }
            Self::Media(media) => {
                data.insert("src".to_owned(), Value::String(media.src().to_owned()));
                if let Some(label) = media.label() {
                    data.insert("label".to_owned(), Value::String(label.to_owned()));
                }
            }
            Self::Note(note) => {
                data.insert("text".to_owned(), Value::String(note.text().to_owned()));
            }
            Self::Group(group) => {
                if let Some(name) = group.name() {
                    data.insert("name".to_owned(), Value::String(name.to_owned()));
                }
                if let Some(style) = group.style()
                    && !style.is_empty()
                {
                    data.insert("style".to_owned(), Value::Object(style.fields().clone()));
                }
            }
            Self::TrumanMap(scene) => {
                data.insert("src".to_owned(), Value::String(scene.src().to_owned()));
                if let Some(name) = scene.name() {
                    data.insert("name".to_owned(), Value::String(name.to_owned()));
                }
            }
        }
        Value::Object(data)
    }

    fn from_value(node_type: &str, value: Value) -> Result<Self, CanvasError> {
        let Value::Object(mut data) = value else {
            return Err(CanvasError::InvalidDocument("data"));
        };
        let content = match node_type {
            "ref" => {
                let target = take_text(&mut data, "target")?;
                let view = match data.shift_remove("view") {
                    Some(value) => parse_reference_view(value)?,
                    None => (None, false),
                };
                let mut reference = ReferenceView::new(target)?;
                if let Some(active_variant) = view.0 {
                    reference = reference.with_active_variant(active_variant)?;
                }
                CanvasNodeData::Reference(reference.with_collapsed(view.1))
            }
            "media" => {
                let src = take_text(&mut data, "src")?;
                let mut media = MediaContent::new(src)?;
                if let Some(label) = take_optional_text(&mut data, "label")? {
                    media = media.with_label(label)?;
                }
                CanvasNodeData::Media(media)
            }
            "note" => {
                let text = take_string(&mut data, "text")?;
                CanvasNodeData::Note(NoteContent::new(text))
            }
            "group" => {
                let mut group = GroupContent::new();
                if let Some(name) = take_optional_text(&mut data, "name")? {
                    group = group.with_name(name)?;
                }
                if let Some(value) = data.shift_remove("style") {
                    let Value::Object(fields) = value else {
                        return Err(CanvasError::InvalidDocument("data"));
                    };
                    group = group.with_style(GroupStyle::new(fields));
                }
                CanvasNodeData::Group(group)
            }
            "trumanmap" => {
                let src = take_text(&mut data, "src")?;
                let mut scene = TrumanMapContent::new(src)?;
                if let Some(name) = take_optional_text(&mut data, "name")? {
                    scene = scene.with_name(name)?;
                }
                CanvasNodeData::TrumanMap(scene)
            }
            _ => return Err(CanvasError::InvalidDocument("node")),
        };
        if !data.is_empty() {
            return Err(CanvasError::InvalidDocument("data"));
        }
        Ok(content)
    }
}

fn parse_reference_view(value: Value) -> Result<(Option<String>, bool), CanvasError> {
    let Value::Object(mut fields) = value else {
        return Err(CanvasError::InvalidDocument("data"));
    };
    let active_variant = take_optional_text(&mut fields, "activeVariant")?;
    let collapsed = match fields.shift_remove("collapsed") {
        Some(Value::Bool(collapsed)) => collapsed,
        Some(_) => return Err(CanvasError::InvalidDocument("data")),
        None => false,
    };
    if !fields.is_empty() {
        return Err(CanvasError::InvalidDocument("data"));
    }
    Ok((active_variant, collapsed))
}

#[derive(Clone, Debug, PartialEq)]
pub struct CanvasNode {
    id: NodeId,
    position: Point,
    size: Option<Size>,
    parent: Option<NodeId>,
    data: CanvasNodeData,
}

impl CanvasNode {
    pub fn new(id: NodeId, data: CanvasNodeData, position: Point) -> Self {
        Self {
            id,
            position,
            size: None,
            parent: None,
            data,
        }
    }

    pub fn with_size(mut self, size: Size) -> Self {
        self.size = Some(size);
        self
    }

    pub fn with_position(mut self, position: Point) -> Self {
        self.position = position;
        self
    }

    pub fn with_parent(mut self, parent: NodeId) -> Self {
        self.parent = Some(parent);
        self
    }

    pub fn id(&self) -> &NodeId {
        &self.id
    }

    pub fn position(&self) -> Point {
        self.position
    }

    pub fn size(&self) -> Option<Size> {
        self.size
    }

    pub fn parent(&self) -> Option<&NodeId> {
        self.parent.as_ref()
    }

    pub fn data(&self) -> &CanvasNodeData {
        &self.data
    }

    pub fn node_type(&self) -> CanvasNodeType {
        self.data.node_type()
    }

    pub(crate) fn set_position(&mut self, position: Point) {
        self.position = position;
    }

    pub(crate) fn set_size(&mut self, size: Option<Size>) {
        self.size = size;
    }

    pub(crate) fn set_parent(&mut self, parent: Option<NodeId>) {
        self.parent = parent;
    }

    pub(crate) fn set_data(&mut self, data: CanvasNodeData) {
        self.data = data;
    }

    fn to_value(&self) -> Value {
        let mut fields = Map::new();
        fields.insert("id".to_owned(), Value::String(self.id.as_str().to_owned()));
        fields.insert(
            "type".to_owned(),
            Value::String(self.data.type_name().to_owned()),
        );
        fields.insert(
            "position".to_owned(),
            Value::Object(point_object(self.position)),
        );
        if let Some(size) = self.size {
            fields.insert(
                "size".to_owned(),
                Value::Object(Map::from_iter([
                    ("width".to_owned(), Value::from(size.width())),
                    ("height".to_owned(), Value::from(size.height())),
                ])),
            );
        }
        if let Some(parent) = &self.parent {
            fields.insert(
                "parentNode".to_owned(),
                Value::String(parent.as_str().to_owned()),
            );
        }
        fields.insert("data".to_owned(), self.data.to_value());
        Value::Object(fields)
    }

    fn from_value(value: Value) -> Result<Self, CanvasError> {
        let Value::Object(mut fields) = value else {
            return Err(CanvasError::InvalidDocument("node"));
        };
        let id = NodeId::parse(&take_string(&mut fields, "id")?)?;
        let node_type = take_text(&mut fields, "type")?;
        let position = match fields.shift_remove("position") {
            Some(value) => parse_point_value(value)?,
            None => return Err(CanvasError::InvalidDocument("position")),
        };
        let size = match fields.shift_remove("size") {
            Some(value) => Some(parse_size_value(value)?),
            None => None,
        };
        let parent = match fields.shift_remove("parentNode") {
            Some(Value::String(parent)) => Some(NodeId::parse(&parent)?),
            Some(_) => return Err(CanvasError::InvalidDocument("parent")),
            None => None,
        };
        let data = match fields.shift_remove("data") {
            Some(value) => CanvasNodeData::from_value(&node_type, value)?,
            None => return Err(CanvasError::InvalidDocument("data")),
        };
        if !fields.is_empty() {
            return Err(CanvasError::InvalidDocument("node"));
        }
        let mut node = CanvasNode::new(id, data, position);
        if let Some(size) = size {
            node = node.with_size(size);
        }
        if let Some(parent) = parent {
            node = node.with_parent(parent);
        }
        Ok(node)
    }
}

#[derive(Clone, Debug)]
pub struct CanvasDocumentV2 {
    id: String,
    name: String,
    aliases: Vec<String>,
    nodes: Vec<Arc<CanvasNode>>,
    index: HashMap<NodeId, usize>,
    original_bytes: Option<Arc<[u8]>>,
}

impl CanvasDocumentV2 {
    pub fn new(id: String, name: String) -> Result<Self, CanvasError> {
        if !valid_canvas_id(&id) {
            return Err(CanvasError::InvalidDocument("id"));
        }
        if !valid_name(&name) {
            return Err(CanvasError::InvalidDocument("name"));
        }
        Ok(Self {
            id,
            name,
            aliases: Vec::new(),
            nodes: Vec::new(),
            index: HashMap::new(),
            original_bytes: None,
        })
    }

    pub fn parse(bytes: &[u8]) -> Result<Self, CanvasError> {
        let input = bytes.strip_prefix(UTF8_BOM).unwrap_or(bytes);
        let value = serde_json::from_slice::<Value>(input).map_err(CanvasError::Json)?;
        let Value::Object(mut root) = value else {
            return Err(CanvasError::NotCanvas);
        };
        match root.shift_remove("openflowCanvas") {
            Some(Value::Bool(true)) => {}
            Some(_) | None => return Err(CanvasError::NotCanvas),
        }
        match root
            .shift_remove("version")
            .and_then(|value| value.as_u64())
        {
            Some(2) => {}
            Some(_) | None => return Err(CanvasError::InvalidDocument("version")),
        }
        let id = match root.shift_remove("id") {
            Some(Value::String(id)) => id,
            Some(_) | None => return Err(CanvasError::InvalidDocument("id")),
        };
        if !valid_canvas_id(&id) {
            return Err(CanvasError::InvalidDocument("id"));
        }
        let name = match root.shift_remove("name") {
            Some(Value::String(name)) => name,
            Some(_) | None => return Err(CanvasError::InvalidDocument("name")),
        };
        if !valid_name(&name) {
            return Err(CanvasError::InvalidDocument("name"));
        }
        let aliases = match root.shift_remove("aliases") {
            Some(Value::Array(values)) => {
                let mut aliases = Vec::with_capacity(values.len());
                for value in values {
                    let Value::String(alias) = value else {
                        return Err(CanvasError::InvalidDocument("aliases"));
                    };
                    aliases.push(alias);
                }
                aliases
            }
            Some(_) => return Err(CanvasError::InvalidDocument("aliases")),
            None => Vec::new(),
        };
        validate_aliases(&aliases)?;
        let Value::Array(values) = root
            .shift_remove("nodes")
            .ok_or(CanvasError::InvalidDocument("nodes"))?
        else {
            return Err(CanvasError::InvalidDocument("nodes"));
        };
        if !root.is_empty() {
            return Err(CanvasError::InvalidDocument("root"));
        }
        let mut nodes = Vec::with_capacity(values.len());
        let mut index = HashMap::with_capacity(values.len());
        for value in values {
            let node = CanvasNode::from_value(value)?;
            if index.insert(node.id().clone(), nodes.len()).is_some() {
                return Err(CanvasError::InvalidNodeId);
            }
            nodes.push(Arc::new(node));
        }
        let document = Self {
            id,
            name,
            aliases,
            nodes,
            index,
            original_bytes: Some(Arc::from(bytes)),
        };
        document.validate()?;
        Ok(document)
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>, CanvasError> {
        self.validate()?;
        if let Some(bytes) = &self.original_bytes {
            return Ok(bytes.to_vec());
        }
        let mut root = Map::new();
        root.insert("openflowCanvas".to_owned(), Value::Bool(true));
        root.insert("version".to_owned(), Value::from(2));
        root.insert("id".to_owned(), Value::String(self.id.clone()));
        root.insert("name".to_owned(), Value::String(self.name.clone()));
        if !self.aliases.is_empty() {
            root.insert(
                "aliases".to_owned(),
                Value::Array(
                    self.aliases
                        .iter()
                        .map(|alias| Value::String(alias.clone()))
                        .collect(),
                ),
            );
        }
        root.insert(
            "nodes".to_owned(),
            Value::Array(self.nodes.iter().map(|node| node.to_value()).collect()),
        );
        let mut bytes =
            serde_json::to_vec_pretty(&Value::Object(root)).map_err(CanvasError::Json)?;
        bytes.push(b'\n');
        Ok(bytes)
    }

    pub fn with_aliases(mut self, aliases: Vec<String>) -> Result<Self, CanvasError> {
        validate_aliases(&aliases)?;
        self.aliases = aliases;
        self.original_bytes = None;
        Ok(self)
    }

    pub fn with_nodes(mut self, nodes: Vec<CanvasNode>) -> Result<Self, CanvasError> {
        self.nodes = nodes.into_iter().map(Arc::new).collect();
        self.original_bytes = None;
        self.reindex();
        self.validate()?;
        Ok(self)
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn aliases(&self) -> &[String] {
        &self.aliases
    }

    pub fn nodes(&self) -> &[Arc<CanvasNode>] {
        &self.nodes
    }

    pub fn node(&self, id: &NodeId) -> Option<&CanvasNode> {
        self.index
            .get(id)
            .and_then(|&index| self.nodes.get(index))
            .map(Arc::as_ref)
    }

    pub fn validate(&self) -> Result<(), CanvasError> {
        if !valid_canvas_id(&self.id) {
            return Err(CanvasError::InvalidDocument("id"));
        }
        if !valid_name(&self.name) {
            return Err(CanvasError::InvalidDocument("name"));
        }
        validate_aliases(&self.aliases)?;
        let mut ids = HashSet::with_capacity(self.nodes.len());
        for node in &self.nodes {
            if !ids.insert(node.id().clone()) {
                return Err(CanvasError::InvalidNodeId);
            }
        }
        for node in &self.nodes {
            let mut visited = HashSet::new();
            let mut current = node.parent();
            while let Some(parent) = current {
                if !visited.insert(parent.clone()) || !ids.contains(parent) {
                    return Err(CanvasError::InvalidDocument("parent"));
                }
                let parent_node = self
                    .node(parent)
                    .ok_or(CanvasError::InvalidDocument("parent"))?;
                if !matches!(parent_node.data(), CanvasNodeData::Group(_)) {
                    return Err(CanvasError::InvalidDocument("parent"));
                }
                current = parent_node.parent();
            }
        }
        Ok(())
    }

    pub(crate) fn node_index(&self, id: &NodeId) -> Option<usize> {
        self.index.get(id).copied()
    }

    pub(crate) fn node_mut(&mut self, id: &NodeId) -> Option<&mut CanvasNode> {
        let index = self.node_index(id)?;
        self.original_bytes = None;
        let node = self.nodes.get_mut(index)?;
        Some(Arc::make_mut(node))
    }

    pub(crate) fn insert_node(
        &mut self,
        index: usize,
        node: CanvasNode,
    ) -> Result<(), CanvasError> {
        if index > self.nodes.len() || self.index.contains_key(node.id()) {
            return Err(CanvasError::InvalidNodeId);
        }
        self.original_bytes = None;
        self.nodes.insert(index, Arc::new(node));
        self.reindex();
        Ok(())
    }

    pub(crate) fn remove_node_at(&mut self, index: usize) -> Option<CanvasNode> {
        if index >= self.nodes.len() {
            return None;
        }
        self.original_bytes = None;
        let node = self.nodes.remove(index);
        self.reindex();
        Some(match Arc::try_unwrap(node) {
            Ok(node) => node,
            Err(node) => (*node).clone(),
        })
    }

    pub(crate) fn invalidate_original_bytes(&mut self) {
        self.original_bytes = None;
    }

    fn reindex(&mut self) {
        self.index.clear();
        for (position, node) in self.nodes.iter().enumerate() {
            self.index.insert(node.id().clone(), position);
        }
    }
}

fn point_object(point: Point) -> Map<String, Value> {
    Map::from_iter([
        ("x".to_owned(), Value::from(point.x())),
        ("y".to_owned(), Value::from(point.y())),
    ])
}

fn parse_point_value(value: Value) -> Result<Point, CanvasError> {
    let Value::Object(mut fields) = value else {
        return Err(CanvasError::InvalidDocument("position"));
    };
    let x = take_number(&mut fields, "x", "position")?;
    let y = take_number(&mut fields, "y", "position")?;
    if !fields.is_empty() {
        return Err(CanvasError::InvalidDocument("position"));
    }
    Point::new(x, y).map_err(|_| CanvasError::InvalidDocument("position"))
}

fn parse_size_value(value: Value) -> Result<Size, CanvasError> {
    let Value::Object(mut fields) = value else {
        return Err(CanvasError::InvalidDocument("size"));
    };
    let width = take_number(&mut fields, "width", "size")?;
    let height = take_number(&mut fields, "height", "size")?;
    if !fields.is_empty() {
        return Err(CanvasError::InvalidDocument("size"));
    }
    Size::new(width, height).map_err(|_| CanvasError::InvalidDocument("size"))
}

fn take_string(fields: &mut Map<String, Value>, key: &str) -> Result<String, CanvasError> {
    match fields.shift_remove(key) {
        Some(Value::String(value)) => Ok(value),
        Some(_) | None => Err(CanvasError::InvalidDocument("data")),
    }
}

fn take_text(fields: &mut Map<String, Value>, key: &str) -> Result<String, CanvasError> {
    let value = take_string(fields, key)?;
    if !valid_text(&value) {
        return Err(CanvasError::InvalidDocument("data"));
    }
    Ok(value)
}

fn take_optional_text(
    fields: &mut Map<String, Value>,
    key: &str,
) -> Result<Option<String>, CanvasError> {
    match fields.shift_remove(key) {
        Some(Value::String(value)) => {
            if !valid_text(&value) {
                return Err(CanvasError::InvalidDocument("data"));
            }
            Ok(Some(value))
        }
        Some(_) => Err(CanvasError::InvalidDocument("data")),
        None => Ok(None),
    }
}

fn take_number(
    fields: &mut Map<String, Value>,
    key: &str,
    reason: &'static str,
) -> Result<f64, CanvasError> {
    match fields.shift_remove(key) {
        Some(value) => value.as_f64().ok_or(CanvasError::InvalidDocument(reason)),
        None => Err(CanvasError::InvalidDocument(reason)),
    }
}

fn valid_text(text: &str) -> bool {
    !text.trim().is_empty() && !text.chars().any(char::is_control)
}

fn valid_name(name: &str) -> bool {
    valid_text(name)
}

fn valid_canvas_id(id: &str) -> bool {
    let mut chars = id.chars();
    match chars.next() {
        Some(first) => {
            first.is_ascii_lowercase()
                && chars.all(|character| {
                    character.is_ascii_lowercase()
                        || character.is_ascii_digit()
                        || character == '_'
                        || character == '-'
                })
                && id.len() <= 64
        }
        None => false,
    }
}

fn validate_aliases(aliases: &[String]) -> Result<(), CanvasError> {
    if aliases.len() > 8 {
        return Err(CanvasError::InvalidDocument("aliases"));
    }
    let mut seen = HashSet::with_capacity(aliases.len());
    for alias in aliases {
        if alias.chars().any(char::is_control) {
            return Err(CanvasError::InvalidDocument("aliases"));
        }
        let trimmed = alias.trim();
        let scalars = trimmed.chars().count();
        if scalars == 0 || scalars > 64 || !seen.insert(trimmed.to_lowercase()) {
            return Err(CanvasError::InvalidDocument("aliases"));
        }
    }
    Ok(())
}

fn valid_project_path(path: &str) -> bool {
    if path.is_empty()
        || path.chars().any(char::is_control)
        || path.contains('\\')
        || path.contains(':')
        || path.starts_with('/')
    {
        return false;
    }
    path.split('/')
        .all(|segment| !segment.is_empty() && segment != "." && segment != "..")
}

fn valid_scene_path(path: &str) -> bool {
    if !valid_project_path(path) {
        return false;
    }
    let segments: Vec<&str> = path.split('/').collect();
    matches!(segments.as_slice(), ["scenes", scene, "scene.json"] if valid_canvas_id(scene))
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
