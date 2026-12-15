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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum CanvasNodeType {
    Reference,
    Media,
    Note,
    Group,
    Previz,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaNodeKind {
    Image,
    Video,
    Audio,
}

impl MediaNodeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Image => "image",
            Self::Video => "video",
            Self::Audio => "audio",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        match value {
            "image" => Some(Self::Image),
            "video" => Some(Self::Video),
            "audio" => Some(Self::Audio),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct MediaContent {
    src: String,
    label: Option<String>,
    kind: Option<MediaNodeKind>,
}

impl MediaContent {
    pub fn new(src: String) -> Result<Self, CanvasError> {
        if !valid_project_path(&src) {
            return Err(CanvasError::InvalidDocument("data"));
        }
        Ok(Self {
            src,
            label: None,
            kind: None,
        })
    }

    pub fn placeholder(kind: MediaNodeKind) -> Self {
        Self {
            src: String::new(),
            label: None,
            kind: Some(kind),
        }
    }

    pub fn with_kind(mut self, kind: MediaNodeKind) -> Self {
        self.kind = Some(kind);
        self
    }

    pub fn with_label(mut self, label: String) -> Result<Self, CanvasError> {
        if !valid_text(&label) {
            return Err(CanvasError::InvalidDocument("data"));
        }
        self.label = Some(label);
        Ok(self)
    }

    pub fn without_label(mut self) -> Self {
        self.label = None;
        self
    }

    pub fn src(&self) -> &str {
        &self.src
    }

    pub fn label(&self) -> Option<&str> {
        self.label.as_deref()
    }

    pub fn kind(&self) -> Option<MediaNodeKind> {
        self.kind
    }

    pub fn inferred_kind(&self) -> MediaNodeKind {
        self.kind
            .unwrap_or_else(|| infer_media_node_kind(&self.src))
    }

    pub fn is_empty(&self) -> bool {
        self.src.is_empty()
    }
}

fn infer_media_node_kind(path: &str) -> MediaNodeKind {
    let file_name = path.rsplit('/').next().unwrap_or(path);
    let extension = file_name
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase())
        .unwrap_or_default();
    match extension.as_str() {
        "mp4" | "mov" | "webm" | "mkv" | "avi" | "m4v" | "mpeg" | "mpg" => MediaNodeKind::Video,
        "wav" | "mp3" | "aac" | "flac" | "ogg" | "opus" | "weba" | "m4a" | "aif" | "aiff" => {
            MediaNodeKind::Audio
        }
        _ => MediaNodeKind::Image,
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
pub struct PrevizContent {
    src: String,
    name: Option<String>,
}

impl PrevizContent {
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
    Previz(PrevizContent),
}

impl CanvasNodeData {
    pub fn node_type(&self) -> CanvasNodeType {
        match self {
            Self::Reference(_) => CanvasNodeType::Reference,
            Self::Media(_) => CanvasNodeType::Media,
            Self::Note(_) => CanvasNodeType::Note,
            Self::Group(_) => CanvasNodeType::Group,
            Self::Previz(_) => CanvasNodeType::Previz,
        }
    }

    fn type_name(&self) -> &'static str {
        match self {
            Self::Reference(_) => "ref",
            Self::Media(_) => "media",
            Self::Note(_) => "note",
            Self::Group(_) => "group",
            Self::Previz(_) => "previz",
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
                if let Some(kind) = media.kind() {
                    data.insert("kind".to_owned(), Value::String(kind.as_str().to_owned()));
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
            Self::Previz(scene) => {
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
                let src = take_string(&mut data, "src")?;
                let kind = match data.shift_remove("kind") {
                    Some(Value::String(value)) => Some(
                        MediaNodeKind::parse(&value).ok_or(CanvasError::InvalidDocument("data"))?,
                    ),
                    Some(_) => return Err(CanvasError::InvalidDocument("data")),
                    None => None,
                };
                let mut media = if src.is_empty() {
                    let kind = kind.ok_or(CanvasError::InvalidDocument("data"))?;
                    MediaContent::placeholder(kind)
                } else {
                    if !valid_text(&src) {
                        return Err(CanvasError::InvalidDocument("data"));
                    }
                    let media = MediaContent::new(src)?;
                    match kind {
                        Some(kind) => media.with_kind(kind),
                        None => media,
                    }
                };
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
            "previz" => {
                let src = take_text(&mut data, "src")?;
                let mut scene = PrevizContent::new(src)?;
                if let Some(name) = take_optional_text(&mut data, "name")? {
                    scene = scene.with_name(name)?;
                }
                CanvasNodeData::Previz(scene)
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

const UTF8_BOM: &[u8] = b"\xef\xbb\xbf";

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

    pub(crate) fn bring_nodes_to_front(&mut self, nodes: &[NodeId]) -> Result<(), CanvasError> {
        if nodes.is_empty() {
            return Ok(());
        }
        for id in nodes {
            if self.node(id).is_none() {
                return Err(CanvasError::NodeNotFound);
            }
        }
        let parents = self
            .nodes
            .iter()
            .map(|node| (node.id().clone(), node.parent().cloned()))
            .collect::<HashMap<_, _>>();
        let mut children: HashMap<NodeId, Vec<NodeId>> = HashMap::new();
        for node in &self.nodes {
            if let Some(parent) = node.parent() {
                children
                    .entry(parent.clone())
                    .or_default()
                    .push(node.id().clone());
            }
        }
        let mut handled = HashSet::with_capacity(nodes.len());
        for id in nodes {
            if handled.contains(id) {
                continue;
            }
            let mut block = Vec::new();
            let mut visited = HashSet::new();
            collect_subtree(id, &children, &mut visited, &mut block);
            handled.extend(block.iter().cloned());
            let parent = parents.get(id).cloned().flatten();
            let block_ids = block.iter().cloned().collect::<HashSet<_>>();
            let mut moved = Vec::with_capacity(block.len());
            let mut remaining = Vec::with_capacity(self.nodes.len().saturating_sub(block.len()));
            for node in self.nodes.drain(..) {
                if block_ids.contains(node.id()) {
                    moved.push(node);
                } else {
                    remaining.push(node);
                }
            }
            let anchor = match &parent {
                None => remaining.len(),
                Some(parent_id) => remaining
                    .iter()
                    .enumerate()
                    .filter(|(_, node)| {
                        top_child_under(node.id(), parent_id, &parents)
                            .is_some_and(|top| &top != id)
                    })
                    .map(|(index, _)| index)
                    .max()
                    .map_or_else(
                        || {
                            remaining
                                .iter()
                                .position(|node| node.id() == parent_id)
                                .map_or(remaining.len(), |index| index + 1)
                        },
                        |index| index + 1,
                    ),
            }
            .min(remaining.len());
            remaining.splice(anchor..anchor, moved);
            self.nodes = remaining;
        }
        self.original_bytes = None;
        self.reindex();
        Ok(())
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

fn collect_subtree(
    id: &NodeId,
    children: &HashMap<NodeId, Vec<NodeId>>,
    visited: &mut HashSet<NodeId>,
    out: &mut Vec<NodeId>,
) {
    if !visited.insert(id.clone()) {
        return;
    }
    out.push(id.clone());
    if let Some(kids) = children.get(id) {
        for kid in kids {
            collect_subtree(kid, children, visited, out);
        }
    }
}

fn top_child_under(
    id: &NodeId,
    parent: &NodeId,
    parents: &HashMap<NodeId, Option<NodeId>>,
) -> Option<NodeId> {
    let mut visited = HashSet::new();
    let mut current = id.clone();
    while visited.insert(current.clone()) {
        match parents.get(&current)?.clone() {
            Some(current_parent) if &current_parent == parent => return Some(current),
            Some(current_parent) => current = current_parent,
            None => return None,
        }
    }
    None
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

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};

    use super::{
        CanvasDocumentV2, CanvasNode, CanvasNodeData, MediaContent, MediaNodeKind, NodeId, Point,
        collect_subtree, top_child_under,
    };

    #[test]
    fn cyclic_parent_graph_terminates_in_subtree_and_ancestor_walk() {
        let a = NodeId::parse("node_a").expect("valid node id");
        let b = NodeId::parse("node_b").expect("valid node id");
        let c = NodeId::parse("node_c").expect("valid node id");
        let mut children: HashMap<NodeId, Vec<NodeId>> = HashMap::new();
        children.insert(a.clone(), vec![b.clone()]);
        children.insert(b.clone(), vec![a.clone()]);
        let mut visited = HashSet::new();
        let mut out = Vec::new();
        collect_subtree(&a, &children, &mut visited, &mut out);
        assert_eq!(out, vec![a.clone(), b.clone()]);

        let mut parents: HashMap<NodeId, Option<NodeId>> = HashMap::new();
        parents.insert(a.clone(), Some(b.clone()));
        parents.insert(b.clone(), Some(a.clone()));
        assert_eq!(top_child_under(&a, &c, &parents), None);
    }

    #[test]
    fn placeholder_media_node_round_trips_with_kind_and_empty_src() {
        let id = NodeId::parse("placeholder").expect("node id");
        let content = MediaContent::placeholder(MediaNodeKind::Video)
            .with_label("Empty clip".to_owned())
            .expect("label");
        let document = CanvasDocumentV2::new("main".to_owned(), "Main".to_owned())
            .expect("canvas")
            .with_nodes(vec![CanvasNode::new(
                id.clone(),
                CanvasNodeData::Media(content),
                Point::new(10.0, 20.0).expect("point"),
            )])
            .expect("nodes");
        let bytes = document.to_bytes().expect("bytes");
        let value: serde_json::Value = serde_json::from_slice(&bytes).expect("json");
        assert_eq!(value["nodes"][0]["data"]["src"], "");
        assert_eq!(value["nodes"][0]["data"]["kind"], "video");
        let parsed = CanvasDocumentV2::parse(&bytes).expect("parsed");
        let node = parsed.node(&id).expect("node");
        let CanvasNodeData::Media(media) = node.data() else {
            panic!("media node");
        };
        assert!(media.is_empty());
        assert_eq!(media.src(), "");
        assert_eq!(media.kind(), Some(MediaNodeKind::Video));
        assert_eq!(media.inferred_kind(), MediaNodeKind::Video);
        assert_eq!(media.label(), Some("Empty clip"));
    }

    #[test]
    fn legacy_media_node_without_kind_parses_and_infers_from_extension() {
        let input = r#"{"openflowCanvas":true,"version":2,"id":"main","name":"Main","nodes":[{"id":"clip","type":"media","position":{"x":1,"y":2},"data":{"src":"media/imports/clip.mp4","label":"Clip"}}]}"#;
        let document = CanvasDocumentV2::parse(input.as_bytes()).expect("legacy canvas");
        let id = NodeId::parse("clip").expect("node id");
        let node = document.node(&id).expect("node");
        let CanvasNodeData::Media(media) = node.data() else {
            panic!("media node");
        };
        assert_eq!(media.kind(), None);
        assert_eq!(media.inferred_kind(), MediaNodeKind::Video);
        assert!(!media.is_empty());
        let round_trip: serde_json::Value =
            serde_json::from_slice(&document.to_bytes().expect("bytes")).expect("json");
        assert!(round_trip["nodes"][0]["data"].get("kind").is_none());

        let sound = CanvasDocumentV2::parse(
            br#"{"openflowCanvas":true,"version":2,"id":"main","name":"Main","nodes":[{"id":"sound","type":"media","position":{"x":1,"y":2},"data":{"src":"media/imports/voice.wav"}}]}"#,
        )
        .expect("audio canvas");
        let sound_id = NodeId::parse("sound").expect("node id");
        let sound_node = sound.node(&sound_id).expect("node");
        let CanvasNodeData::Media(sound_media) = sound_node.data() else {
            panic!("media node");
        };
        assert_eq!(sound_media.kind(), None);
        assert_eq!(sound_media.inferred_kind(), MediaNodeKind::Audio);
    }

    #[test]
    fn empty_media_node_without_kind_is_rejected() {
        let input = r#"{"openflowCanvas":true,"version":2,"id":"main","name":"Main","nodes":[{"id":"empty","type":"media","position":{"x":1,"y":2},"data":{"src":""}}]}"#;
        assert!(CanvasDocumentV2::parse(input.as_bytes()).is_err());
    }

    #[test]
    fn bring_nodes_to_front_preserves_child_move_when_followed_by_parent() {
        let parent_id = NodeId::parse("group_p").expect("parent id");
        let child_a = NodeId::parse("child_a").expect("child a id");
        let child_b = NodeId::parse("child_b").expect("child b id");
        let other_id = NodeId::parse("other").expect("other id");
        let mut document = CanvasDocumentV2::new("main".to_owned(), "Main".to_owned())
            .expect("canvas")
            .with_nodes(vec![
                CanvasNode::new(
                    parent_id.clone(),
                    CanvasNodeData::Group(super::GroupContent::new()),
                    Point::new(0.0, 0.0).expect("point"),
                ),
                CanvasNode::new(
                    child_a.clone(),
                    CanvasNodeData::Media(MediaContent::placeholder(MediaNodeKind::Image)),
                    Point::new(10.0, 10.0).expect("point"),
                )
                .with_parent(parent_id.clone()),
                CanvasNode::new(
                    child_b.clone(),
                    CanvasNodeData::Media(MediaContent::placeholder(MediaNodeKind::Image)),
                    Point::new(20.0, 20.0).expect("point"),
                )
                .with_parent(parent_id.clone()),
                CanvasNode::new(
                    other_id.clone(),
                    CanvasNodeData::Media(MediaContent::placeholder(MediaNodeKind::Image)),
                    Point::new(30.0, 30.0).expect("point"),
                ),
            ])
            .expect("nodes");
        document
            .bring_nodes_to_front(&[child_a.clone(), parent_id.clone()])
            .expect("bring to front succeeds");
        let order: Vec<&str> = document
            .nodes()
            .iter()
            .map(|node| node.id().as_str())
            .collect();
        assert_eq!(order, vec!["other", "group_p", "child_b", "child_a"]);
    }
}
