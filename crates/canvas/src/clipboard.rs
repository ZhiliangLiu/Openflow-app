use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};

use serde_json::{Map, Value};
use uuid::Uuid;

use crate::document::{
    CanvasDocument, CanvasDocumentV2, CanvasNode, CanvasNodeType, Edge, EdgeId, Node, NodeId, Point,
};
use crate::error::CanvasError;
use crate::session::{Edit, ViewPatch};
use crate::structure::{selection_tree, selection_tree_v2, world_position, world_position_v2};

const MAX_SAFE_INTEGER: u64 = 9_007_199_254_740_991;

const NODE_RUNTIME_FIELDS: &[&str] = &[
    "computedPosition",
    "handleBounds",
    "selected",
    "dimensions",
    "isParent",
    "resizing",
    "dragging",
    "events",
    "initialized",
];

const EDGE_RUNTIME_FIELDS: &[&str] = &[
    "selected",
    "sourceNode",
    "targetNode",
    "sourceX",
    "sourceY",
    "targetX",
    "targetY",
    "events",
];

#[derive(Clone, Debug, Default)]
pub struct ClipboardPayload {
    nodes: Vec<Node>,
    edges: Vec<Edge>,
}

impl ClipboardPayload {
    pub fn copy(
        document: &CanvasDocument,
        selection: &[NodeId],
        data_patches: &HashMap<NodeId, Map<String, Value>>,
    ) -> Result<Self, CanvasError> {
        let tree = selection_tree(document, selection)?;
        if tree.is_empty() {
            return Err(CanvasError::ClipboardInvalid);
        }
        let copied: HashSet<NodeId> = tree.iter().cloned().collect();
        if data_patches.keys().any(|id| !copied.contains(id)) {
            return Err(CanvasError::ClipboardInvalid);
        }
        let mut nodes = Vec::with_capacity(tree.len());
        for id in &tree {
            let node = document.node(id).ok_or(CanvasError::NodeNotFound)?;
            if node.node_type().is_none_or(str::is_empty) {
                return Err(CanvasError::ClipboardInvalid);
            }
            node.position().ok_or(CanvasError::ClipboardInvalid)?;
            let mut fields = node.fields().clone();
            let original_parent = node.parent();
            let parent = original_parent.and_then(|parent| NodeId::parse(parent).ok());
            if !parent.is_some_and(|parent| copied.contains(&parent)) {
                fields.shift_remove("parentNode");
                if original_parent.is_some() {
                    fields.shift_remove("extent");
                    fields.insert("expandParent".to_owned(), Value::Bool(false));
                }
                let position =
                    world_position(document, id).map_err(|_| CanvasError::ClipboardInvalid)?;
                let mut projected = match fields.get("position").and_then(Value::as_object) {
                    Some(position) => position.clone(),
                    None => Map::new(),
                };
                projected.insert("x".to_owned(), Value::from(position.x()));
                projected.insert("y".to_owned(), Value::from(position.y()));
                fields.insert("position".to_owned(), Value::Object(projected));
            }
            if let Some(patch) = data_patches.get(id) {
                apply_data_patch(&mut fields, patch)?;
            }
            strip_node_runtime(&mut fields);
            nodes.push(Node::from_fields(fields).map_err(|_| CanvasError::ClipboardInvalid)?);
        }
        let mut edges = Vec::new();
        for edge in document.edges() {
            if !copied.contains(edge.source()) || !copied.contains(edge.target()) {
                continue;
            }
            let mut fields = edge.fields().clone();
            strip_edge_runtime(&mut fields);
            edges.push(Edge::from_fields(fields).map_err(|_| CanvasError::ClipboardInvalid)?);
        }
        Ok(Self { nodes, edges })
    }

    pub fn has_workspace_references(&self, reference_keys: &[&str]) -> bool {
        self.nodes.iter().any(|node| {
            let Some(data) = node.data().and_then(Value::as_object) else {
                return false;
            };
            if reference_keys.iter().any(|key| {
                data.get(*key)
                    .and_then(Value::as_str)
                    .is_some_and(|value| !value.is_empty())
            }) {
                return true;
            }
            data.get("outputs")
                .and_then(Value::as_object)
                .is_some_and(|outputs| {
                    outputs.values().any(|output| {
                        is_node_output(output)
                            && output
                                .get("value")
                                .and_then(Value::as_object)
                                .and_then(|value| value.get("url"))
                                .and_then(Value::as_str)
                                .is_some_and(is_relative_url)
                    })
                })
        })
    }

    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }

    pub(crate) fn into_parts(self) -> (Vec<Node>, Vec<Edge>) {
        (self.nodes, self.edges)
    }
}

impl CanvasDocument {
    pub fn copy_with_remap(
        &self,
        node_ids: &HashMap<NodeId, NodeId>,
        asset_prefixes: &[(String, String)],
        text_paths: &HashMap<NodeId, String>,
    ) -> Result<Self, CanvasError> {
        if node_ids.len() != self.nodes().len()
            || self
                .nodes()
                .iter()
                .any(|node| !node_ids.contains_key(node.id()))
        {
            return Err(CanvasError::InvalidCommand);
        }
        let mut targets = HashSet::new();
        if node_ids
            .values()
            .any(|target| !targets.insert(target.clone()))
        {
            return Err(CanvasError::InvalidCommand);
        }
        if asset_prefixes
            .iter()
            .any(|(source, target)| source.is_empty() || target.is_empty())
        {
            return Err(CanvasError::InvalidCommand);
        }
        let mut prefixes: Vec<(&str, &str)> = asset_prefixes
            .iter()
            .map(|(source, target)| (source.as_str(), target.as_str()))
            .collect();
        prefixes.sort_by_key(|(source, _)| std::cmp::Reverse(source.len()));

        let mut nodes = Vec::with_capacity(self.nodes().len());
        for node in self.nodes() {
            let target = node_ids.get(node.id()).ok_or(CanvasError::InvalidCommand)?;
            let mut fields = node.fields().clone();
            fields.insert("id".to_owned(), Value::String(target.as_str().to_owned()));
            if let Some(parent) = node.parent().and_then(|parent| NodeId::parse(parent).ok())
                && let Some(next) = node_ids.get(&parent)
            {
                fields.insert(
                    "parentNode".to_owned(),
                    Value::String(next.as_str().to_owned()),
                );
            }
            if let Some(data) = fields.get_mut("data") {
                remap_paths(data, &prefixes);
                remap_references(data, node_ids);
                if let Some(path) = text_paths.get(node.id()) {
                    let Some(data) = data.as_object_mut() else {
                        return Err(CanvasError::InvalidCommand);
                    };
                    data.insert("textPath".to_owned(), Value::String(path.clone()));
                }
                if let Some(data) = data.as_object_mut() {
                    data.shift_remove("mediaTask");
                }
            }
            strip_node_runtime(&mut fields);
            nodes.push(Node::from_fields(fields).map_err(|_| CanvasError::InvalidCommand)?);
        }

        let mut used_edges: HashSet<EdgeId> = self
            .edges()
            .iter()
            .filter_map(|edge| edge.id().cloned())
            .collect();
        let mut edges = Vec::with_capacity(self.edges().len());
        for edge in self.edges() {
            let source = node_ids
                .get(edge.source())
                .ok_or(CanvasError::InvalidCommand)?;
            let target = node_ids
                .get(edge.target())
                .ok_or(CanvasError::InvalidCommand)?;
            let mut fields = edge.fields().clone();
            let id = loop {
                let candidate = EdgeId::parse(&Uuid::new_v4().to_string())?;
                if used_edges.insert(candidate.clone()) {
                    break candidate;
                }
            };
            fields.insert("id".to_owned(), Value::String(id.as_str().to_owned()));
            fields.insert(
                "source".to_owned(),
                Value::String(source.as_str().to_owned()),
            );
            fields.insert(
                "target".to_owned(),
                Value::String(target.as_str().to_owned()),
            );
            strip_edge_runtime(&mut fields);
            edges.push(Edge::from_fields(fields).map_err(|_| CanvasError::InvalidCommand)?);
        }

        CanvasDocument::from_parts(
            self.root_fields().clone(),
            self.viewport_fields().clone(),
            nodes,
            edges,
        )
    }
}

pub fn removable_asset_directories(removed: &[NodeId], retained: &[&Node]) -> Vec<String> {
    let mut reserved: HashSet<String> = HashSet::new();
    for node in retained {
        reserved.insert(node.id().as_str().to_lowercase());
        if let Some(data) = node.data() {
            collect_asset_directories(data, &mut reserved);
        }
    }
    let mut seen = HashSet::new();
    let mut directories = Vec::new();
    for id in removed {
        let name = id.as_str();
        if !valid_windows_name(name) {
            continue;
        }
        let folded = name.to_lowercase();
        if reserved.contains(&folded) || !seen.insert(folded) {
            continue;
        }
        directories.push(format!("assets/{name}"));
    }
    directories
}

fn translated_coordinate(coordinate: f64, origin: f64, target: f64) -> f64 {
    let offset = coordinate - origin;
    if offset.is_finite() {
        target + offset
    } else {
        (target - origin) + coordinate
    }
}

pub(crate) fn plan_paste(
    document: &CanvasDocument,
    payload: ClipboardPayload,
    at: Point,
) -> Result<Edit, CanvasError> {
    let (nodes, edges) = payload.into_parts();
    if nodes.is_empty() {
        return Err(CanvasError::ClipboardInvalid);
    }
    let parents: HashMap<&str, Option<&str>> = nodes
        .iter()
        .map(|node| (node.id().as_str(), node.parent()))
        .collect();
    if parents.len() != nodes.len() {
        return Err(CanvasError::ClipboardInvalid);
    }
    let mut visited = HashMap::with_capacity(parents.len());
    for &root in parents.keys() {
        let mut current = Some(root);
        while let Some(id) = current {
            match visited.entry(id) {
                Entry::Occupied(entry) if *entry.get() == root => {
                    return Err(CanvasError::ClipboardInvalid);
                }
                Entry::Occupied(_) => break,
                Entry::Vacant(entry) => {
                    entry.insert(root);
                    current = *parents.get(id).ok_or(CanvasError::ClipboardInvalid)?;
                }
            }
        }
    }
    let mut existing = HashSet::new();
    let mut mapping = HashMap::new();
    for node in &nodes {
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
    for node in &nodes {
        if node.parent().is_some() {
            continue;
        }
        roots.push(node.position().ok_or(CanvasError::ClipboardInvalid)?);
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

    let mut edit = Edit::new();
    let node_base = document.nodes().len();
    for (index, node) in nodes.iter().enumerate() {
        let target = mapping
            .get(node.id())
            .ok_or(CanvasError::ClipboardInvalid)?;
        let mut fields = node.fields().clone();
        fields.insert("id".to_owned(), Value::String(target.as_str().to_owned()));
        if let Some(parent) = node.parent().and_then(|parent| NodeId::parse(parent).ok()) {
            let next = mapping.get(&parent).ok_or(CanvasError::ClipboardInvalid)?;
            fields.insert(
                "parentNode".to_owned(),
                Value::String(next.as_str().to_owned()),
            );
        } else {
            fields.shift_remove("parentNode");
            let position = node.position().ok_or(CanvasError::ClipboardInvalid)?;
            let mut projected = fields
                .get("position")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            let position = Point::new(
                translated_coordinate(position.x(), left, at.x()),
                translated_coordinate(position.y(), top, at.y()),
            )
            .map_err(|_| CanvasError::ClipboardInvalid)?;
            projected.insert("x".to_owned(), Value::from(position.x()));
            projected.insert("y".to_owned(), Value::from(position.y()));
            fields.insert("position".to_owned(), Value::Object(projected));
        }
        if let Some(data) = fields.get_mut("data") {
            remap_references(data, &mapping);
        }
        strip_node_runtime(&mut fields);
        let node = Node::from_fields(fields).map_err(|_| CanvasError::ClipboardInvalid)?;
        edit.insert_node(node_base + index, node);
    }

    let mut used_edges: HashSet<EdgeId> = document
        .edges()
        .iter()
        .filter_map(|edge| edge.id().cloned())
        .collect();
    let edge_base = document.edges().len();
    for (index, edge) in edges.iter().enumerate() {
        let source = mapping
            .get(edge.source())
            .ok_or(CanvasError::ClipboardInvalid)?;
        let target = mapping
            .get(edge.target())
            .ok_or(CanvasError::ClipboardInvalid)?;
        let mut fields = edge.fields().clone();
        let id = loop {
            let candidate = EdgeId::parse(&Uuid::new_v4().to_string())?;
            if used_edges.insert(candidate.clone()) {
                break candidate;
            }
        };
        fields.insert("id".to_owned(), Value::String(id.as_str().to_owned()));
        fields.insert(
            "source".to_owned(),
            Value::String(source.as_str().to_owned()),
        );
        fields.insert(
            "target".to_owned(),
            Value::String(target.as_str().to_owned()),
        );
        strip_edge_runtime(&mut fields);
        edit.insert_edge(
            edge_base + index,
            Edge::from_fields(fields).map_err(|_| CanvasError::ClipboardInvalid)?,
        );
    }
    Ok(edit)
}

fn apply_data_patch(
    fields: &mut Map<String, Value>,
    patch: &Map<String, Value>,
) -> Result<(), CanvasError> {
    if patch.is_empty() {
        return Ok(());
    }
    if !fields.contains_key("data") {
        fields.insert("data".to_owned(), Value::Object(Map::new()));
    }
    let Some(data) = fields.get_mut("data").and_then(Value::as_object_mut) else {
        return Err(CanvasError::ClipboardInvalid);
    };
    for (key, value) in patch {
        if value.is_null() {
            data.shift_remove(key);
        } else {
            data.insert(key.clone(), value.clone());
        }
    }
    Ok(())
}

pub(crate) fn strip_node_runtime(fields: &mut Map<String, Value>) {
    for field in NODE_RUNTIME_FIELDS {
        fields.shift_remove(*field);
    }
    if let Some(data) = fields.get_mut("data").and_then(Value::as_object_mut) {
        data.shift_remove("mediaTask");
    }
}

pub(crate) fn strip_edge_runtime(fields: &mut Map<String, Value>) {
    for field in EDGE_RUNTIME_FIELDS {
        fields.shift_remove(*field);
    }
}

fn valid_windows_name(name: &str) -> bool {
    if name.is_empty()
        || name.ends_with('.')
        || name.ends_with(' ')
        || name
            .chars()
            .any(|character| character.is_control() || r#"<>:"/\|?*"#.contains(character))
    {
        return false;
    }
    let lower = name.to_ascii_lowercase();
    let stem = lower.split('.').next().unwrap_or(&lower);
    !matches!(stem, "con" | "prn" | "aux" | "nul")
        && !(stem.len() == 4
            && (stem.starts_with("com") || stem.starts_with("lpt"))
            && matches!(stem.as_bytes()[3], b'1'..=b'9'))
}

fn collect_asset_directories(value: &Value, reserved: &mut HashSet<String>) {
    match value {
        Value::String(text) => {
            let normalized = text.replace('\\', "/");
            let parts: Vec<&str> = normalized
                .split('/')
                .filter(|part| !part.is_empty() && *part != ".")
                .collect();
            if parts.len() >= 2 && parts[0].eq_ignore_ascii_case("assets") && !parts.contains(&"..")
            {
                reserved.insert(parts[1].to_lowercase());
            }
        }
        Value::Array(values) => {
            for value in values {
                collect_asset_directories(value, reserved);
            }
        }
        Value::Object(values) => {
            for value in values.values() {
                collect_asset_directories(value, reserved);
            }
        }
        _ => {}
    }
}

fn is_relative_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    if lower.starts_with("//") {
        return false;
    }
    let mut chars = lower.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_lowercase() {
        return true;
    }
    let Some(colon) = lower.find(':') else {
        return true;
    };
    let scheme = &lower[..colon];
    !scheme
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || matches!(character, '+' | '-' | '.'))
}

fn is_node_output(value: &Value) -> bool {
    let Some(object) = value.as_object() else {
        return false;
    };
    let Some(data_type) = object.get("dataType").and_then(Value::as_str) else {
        return false;
    };
    let Some(value) = object.get("value") else {
        return false;
    };
    match data_type {
        "STRING" => value.is_string(),
        "BOOLEAN" => value.is_boolean(),
        "INT" => {
            value
                .as_i64()
                .is_some_and(|value| value.unsigned_abs() <= MAX_SAFE_INTEGER)
                || value
                    .as_u64()
                    .is_some_and(|value| value <= MAX_SAFE_INTEGER)
        }
        "FLOAT" => value.as_f64().is_some_and(f64::is_finite),
        "IMAGE" | "MASK" | "VIDEO" | "AUDIO" | "FILE" => {
            let Some(value) = value.as_object() else {
                return false;
            };
            let Some(url) = value.get("url").and_then(Value::as_str) else {
                return false;
            };
            let Some(mime_type) = value.get("mimeType").and_then(Value::as_str) else {
                return false;
            };
            if url.trim().is_empty() {
                return false;
            }
            if data_type == "FILE" {
                return valid_mime_type(mime_type);
            }
            let media = if data_type == "MASK" {
                "image".to_owned()
            } else {
                data_type.to_ascii_lowercase()
            };
            mime_type
                .strip_prefix(&media)
                .is_some_and(|rest| rest.starts_with('/') && rest.len() > 1)
        }
        _ => false,
    }
}

fn valid_mime_type(mime_type: &str) -> bool {
    let Some((kind, subtype)) = mime_type.split_once('/') else {
        return false;
    };
    !kind.is_empty()
        && !subtype.is_empty()
        && !subtype.contains('/')
        && !kind.chars().any(char::is_whitespace)
        && !subtype.chars().any(char::is_whitespace)
}

fn remap_paths(value: &mut Value, prefixes: &[(&str, &str)]) {
    match value {
        Value::String(text) => {
            let normalized = text.replace('\\', "/");
            for (source, target) in prefixes {
                if normalized == *source {
                    *text = (*target).to_owned();
                    return;
                }
                if let Some(rest) = normalized.strip_prefix(source)
                    && rest.starts_with('/')
                {
                    *text = format!("{target}{rest}");
                    return;
                }
            }
        }
        Value::Array(values) => {
            for value in values {
                remap_paths(value, prefixes);
            }
        }
        Value::Object(values) => {
            for value in values.values_mut() {
                remap_paths(value, prefixes);
            }
        }
        _ => {}
    }
}

pub(crate) fn remap_references(value: &mut Value, ids: &HashMap<NodeId, NodeId>) {
    let Some(object) = value.as_object_mut() else {
        return;
    };
    if let Some(order) = object
        .get_mut("referenceOrder")
        .and_then(Value::as_object_mut)
    {
        for order in order.values_mut() {
            if let Some(order) = order.as_array_mut() {
                for entry in order {
                    if let Some(text) = entry.as_str() {
                        *entry = Value::String(remap_reference(text, ids));
                    }
                }
            }
        }
    }
    if let Some(prompt) = object.get_mut("promptModel").and_then(Value::as_array_mut) {
        for line in prompt {
            let Some(line) = line.as_array_mut() else {
                continue;
            };
            for tag in line {
                let Some(tag) = tag.as_object_mut() else {
                    continue;
                };
                if tag.get("type").and_then(Value::as_str) != Some("Custom") {
                    continue;
                }
                let Some(html) = tag.get("html").and_then(Value::as_str).map(str::to_owned) else {
                    continue;
                };
                if let Some(remapped) = remap_html_references(&html, ids) {
                    tag.insert("html".to_owned(), Value::String(remapped));
                }
            }
        }
    }
}

fn remap_html_references(html: &str, ids: &HashMap<NodeId, NodeId>) -> Option<String> {
    const MARKER: &str = "data-reference-id=";
    let mut output = String::with_capacity(html.len());
    let mut cursor = 0;
    let mut changed = false;
    while let Some(found) = html[cursor..].find(MARKER) {
        let start = cursor + found;
        output.push_str(&html[cursor..start]);
        let value_start = start + MARKER.len();
        let quote = match html.as_bytes().get(value_start).copied() {
            Some(b'"') => b'"',
            Some(b'\'') => b'\'',
            _ => {
                output.push_str(MARKER);
                cursor = value_start;
                continue;
            }
        };
        let quoted_start = value_start + 1;
        let Some(relative_end) = html[quoted_start..].find(quote as char) else {
            output.push_str(MARKER);
            cursor = value_start;
            continue;
        };
        let value_end = quoted_start + relative_end;
        let value = &html[quoted_start..value_end];
        let remapped = remap_reference(value, ids);
        if remapped != value {
            changed = true;
        }
        output.push_str(MARKER);
        output.push(quote as char);
        output.push_str(&remapped);
        output.push(quote as char);
        cursor = value_end + 1;
    }
    output.push_str(&html[cursor..]);
    changed.then_some(output)
}

fn remap_reference(value: &str, ids: &HashMap<NodeId, NodeId>) -> String {
    let Some(decoded) = percent_decode(value) else {
        return value.to_owned();
    };
    let Ok(Value::Array(pair)) = serde_json::from_str::<Value>(&decoded) else {
        return value.to_owned();
    };
    if pair.len() != 2 {
        return value.to_owned();
    }
    let Some(old) = pair[0].as_str().and_then(|text| NodeId::parse(text).ok()) else {
        return value.to_owned();
    };
    let Some(new) = ids.get(&old) else {
        return value.to_owned();
    };
    let remapped = Value::Array(vec![
        Value::String(new.as_str().to_owned()),
        pair[1].clone(),
    ]);
    let Ok(text) = serde_json::to_string(&remapped) else {
        return value.to_owned();
    };
    percent_encode(&text)
}

fn percent_decode(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let high = hex_value(*bytes.get(index + 1)?)?;
            let low = hex_value(*bytes.get(index + 2)?)?;
            decoded.push(high * 16 + low);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(decoded).ok()
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn percent_encode(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric()
            || matches!(
                byte,
                b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')'
            )
        {
            encoded.push(byte as char);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reference_encoding_matches_uri_component() {
        let text = "[\"a b\",\"中\"]";
        let encoded = percent_encode(text);
        assert_eq!(percent_decode(&encoded).as_deref(), Some(text));
        assert!(!encoded.contains(' '));
    }

    #[test]
    fn html_reference_remap_skips_bad_attributes() {
        let old = NodeId::parse("old").unwrap();
        let new = NodeId::parse("new").unwrap();
        let ids = HashMap::from([(old, new)]);
        let encoded = percent_encode("[\"old\",\"out\"]");
        let html = format!(
            "<span>see data-reference-id=broken</span><span data-reference-id=\"{encoded}\">chip</span>"
        );
        let remapped = remap_html_references(&html, &ids).unwrap();
        assert!(remapped.contains("data-reference-id=broken"));
        assert!(remapped.contains("%22new%22"));
        assert!(!remapped.contains("%22old%22"));
    }
}
