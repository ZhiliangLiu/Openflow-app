use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use crate::document::{CanvasDocument, Edge, Node, NodeId};
use crate::error::CanvasError;
use crate::session::CanvasSession;

#[non_exhaustive]
pub enum CanvasQuery {
    Overview(Value),
    FindNodes(Value),
    Nodes(Value),
    Edges(Value),
}

pub type CanvasQueryResult = Value;

#[derive(Clone, Debug, Default)]
pub struct CanvasQueryContext {
    canvas_id: String,
    selection: Vec<NodeId>,
    canvases: Vec<(String, String)>,
    node_types: Vec<(String, String)>,
}

impl CanvasQueryContext {
    pub fn new(canvas_id: String) -> Self {
        Self {
            canvas_id,
            ..Self::default()
        }
    }

    pub fn with_selection(mut self, mut selected: Vec<NodeId>) -> Self {
        let mut seen = HashSet::new();
        selected.retain(|id| seen.insert(id.clone()));
        self.selection = selected;
        self
    }

    pub fn with_canvases(mut self, canvases: Vec<(String, String)>) -> Self {
        self.canvases = canvases;
        self
    }

    pub fn with_node_types(mut self, node_types: Vec<(String, String)>) -> Self {
        self.node_types = node_types;
        self
    }

    pub(crate) fn canvas_id(&self) -> &str {
        &self.canvas_id
    }

    pub(crate) fn selection(&self) -> &[NodeId] {
        &self.selection
    }

    pub(crate) fn canvases(&self) -> &[(String, String)] {
        &self.canvases
    }

    pub(crate) fn node_types(&self) -> &[(String, String)] {
        &self.node_types
    }
}

const RESPONSE_BYTES: usize = 64 * 1024;
const PAGE_BYTES: usize = 52 * 1024;
const SCAN_LIMIT: usize = 2000;
const VALUE_BUDGET: i64 = 36 * 1024;
const VISIT_LIMIT: usize = 256;
const DEPTH_LIMIT: usize = 6;
const PATH_DEPTH_LIMIT: usize = 64;
const PATH_BYTES_LIMIT: usize = 2048;
const KEY_LIMIT: usize = 256;
const LABEL_LIMIT: usize = 512;
const CURSOR_LIMIT: usize = 4096;
const CURSOR_VERSION: u8 = 1;
const MAX_SAFE_INTEGER: u64 = 9_007_199_254_740_991;
const PROJECTION_FIELDS: [&str; 6] = ["label", "type", "position", "ports", "data", "outputs"];

impl CanvasSession {
    pub fn query(
        &self,
        request: &CanvasQuery,
        context: &CanvasQueryContext,
    ) -> Result<CanvasQueryResult, CanvasError> {
        let query = parse_query(request)?;
        if let Some(canvas_id) = query.canvas_id()
            && canvas_id != context.canvas_id()
        {
            return Err(CanvasError::InvalidQuery);
        }
        let metadata = match &query {
            ParsedQuery::Overview(args) => overview_metadata(args, context),
            ParsedQuery::FindNodes(_) | ParsedQuery::Nodes(_) | ParsedQuery::Edges(_) => {
                Value::Null
            }
        };
        let digest = query_digest(query.operation(), &query.filters(), &metadata)?;
        let binding = QueryBinding {
            session: self.query_session_id().to_string(),
            canvas: context.canvas_id().to_owned(),
            operation: query.operation(),
            digest,
            revision: self.content_revision(),
        };
        let offset = binding.offset(query.cursor())?;
        match &query {
            ParsedQuery::Overview(args) => {
                query_overview(self.document(), args, context, &binding, offset)
            }
            ParsedQuery::FindNodes(args) => {
                query_find_nodes(self.document(), args, context, &binding, offset)
            }
            ParsedQuery::Nodes(args) => {
                query_nodes(self.document(), args, context, &binding, offset)
            }
            ParsedQuery::Edges(args) => {
                query_edges(self.document(), args, context, &binding, offset)
            }
        }
    }
}

enum ParsedQuery {
    Overview(OverviewQuery),
    FindNodes(FindNodesQuery),
    Nodes(NodesQuery),
    Edges(EdgesQuery),
}

impl ParsedQuery {
    fn operation(&self) -> &'static str {
        match self {
            Self::Overview(_) => "getCanvas",
            Self::FindNodes(_) => "findCanvasNodes",
            Self::Nodes(_) => "getCanvasNodes",
            Self::Edges(_) => "getCanvasEdges",
        }
    }

    fn canvas_id(&self) -> Option<&str> {
        match self {
            Self::Overview(args) => args.canvas_id.as_deref(),
            Self::FindNodes(args) => args.canvas_id.as_deref(),
            Self::Nodes(args) => args.canvas_id.as_deref(),
            Self::Edges(args) => args.canvas_id.as_deref(),
        }
    }

    fn cursor(&self) -> Option<&str> {
        match self {
            Self::Overview(args) => args.cursor.as_deref(),
            Self::FindNodes(args) => args.cursor.as_deref(),
            Self::Nodes(args) => args.cursor.as_deref(),
            Self::Edges(args) => args.cursor.as_deref(),
        }
    }

    fn filters(&self) -> Value {
        match self {
            Self::Overview(args) => args.filters(),
            Self::FindNodes(args) => args.filters(),
            Self::Nodes(args) => args.filters(),
            Self::Edges(args) => args.filters(),
        }
    }
}

struct OverviewQuery {
    canvas_id: Option<String>,
    include: Option<Vec<String>>,
    limit: usize,
    cursor: Option<String>,
}

impl OverviewQuery {
    fn filters(&self) -> Value {
        let mut map = Map::new();
        if let Some(canvas_id) = &self.canvas_id {
            map.insert("canvasId".to_owned(), Value::String(canvas_id.clone()));
        }
        if let Some(include) = &self.include {
            map.insert("include".to_owned(), string_array(include));
        }
        map.insert("limit".to_owned(), Value::from(self.limit as u64));
        Value::Object(map)
    }

    fn includes_canvases(&self) -> bool {
        self.include
            .as_ref()
            .is_some_and(|include| include.iter().any(|item| item == "canvases"))
    }

    fn includes_node_types(&self) -> bool {
        self.include
            .as_ref()
            .is_some_and(|include| include.iter().any(|item| item == "nodeTypes"))
    }
}

struct FindNodesQuery {
    canvas_id: Option<String>,
    query: Option<String>,
    types: Option<Vec<String>>,
    selected_only: Option<bool>,
    limit: usize,
    cursor: Option<String>,
}

impl FindNodesQuery {
    fn filters(&self) -> Value {
        let mut map = Map::new();
        if let Some(canvas_id) = &self.canvas_id {
            map.insert("canvasId".to_owned(), Value::String(canvas_id.clone()));
        }
        if let Some(query) = &self.query {
            map.insert("query".to_owned(), Value::String(query.clone()));
        }
        if let Some(types) = &self.types {
            map.insert("types".to_owned(), string_array(types));
        }
        if let Some(selected_only) = self.selected_only {
            map.insert("selectedOnly".to_owned(), Value::Bool(selected_only));
        }
        map.insert("limit".to_owned(), Value::from(self.limit as u64));
        Value::Object(map)
    }
}

struct NodesQuery {
    canvas_id: Option<String>,
    node_ids: Vec<String>,
    fields: Vec<String>,
    data_keys: Option<Vec<String>>,
    path: Option<Vec<String>>,
    value_offset: usize,
    value_limit: usize,
    text_offset: usize,
    text_limit: usize,
    cursor: Option<String>,
}

impl NodesQuery {
    fn filters(&self) -> Value {
        let mut map = Map::new();
        if let Some(canvas_id) = &self.canvas_id {
            map.insert("canvasId".to_owned(), Value::String(canvas_id.clone()));
        }
        map.insert("nodeIds".to_owned(), string_array(&self.node_ids));
        map.insert("fields".to_owned(), string_array(&self.fields));
        if let Some(data_keys) = &self.data_keys {
            map.insert("dataKeys".to_owned(), string_array(data_keys));
        }
        if let Some(path) = &self.path {
            map.insert("path".to_owned(), string_array(path));
        }
        map.insert(
            "valueOffset".to_owned(),
            Value::from(self.value_offset as u64),
        );
        map.insert(
            "valueLimit".to_owned(),
            Value::from(self.value_limit as u64),
        );
        map.insert(
            "textOffset".to_owned(),
            Value::from(self.text_offset as u64),
        );
        map.insert("textLimit".to_owned(), Value::from(self.text_limit as u64));
        Value::Object(map)
    }
}

struct EdgesQuery {
    canvas_id: Option<String>,
    node_ids: Option<Vec<String>>,
    direction: Direction,
    limit: usize,
    cursor: Option<String>,
}

impl EdgesQuery {
    fn filters(&self) -> Value {
        let mut map = Map::new();
        if let Some(canvas_id) = &self.canvas_id {
            map.insert("canvasId".to_owned(), Value::String(canvas_id.clone()));
        }
        if let Some(node_ids) = &self.node_ids {
            map.insert("nodeIds".to_owned(), string_array(node_ids));
        }
        map.insert(
            "direction".to_owned(),
            Value::String(self.direction.as_str().to_owned()),
        );
        map.insert("limit".to_owned(), Value::from(self.limit as u64));
        Value::Object(map)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Direction {
    Incoming,
    Outgoing,
    Both,
}

impl Direction {
    fn as_str(self) -> &'static str {
        match self {
            Self::Incoming => "incoming",
            Self::Outgoing => "outgoing",
            Self::Both => "both",
        }
    }
}

fn parse_query(request: &CanvasQuery) -> Result<ParsedQuery, CanvasError> {
    match request {
        CanvasQuery::Overview(value) => parse_overview(value).map(ParsedQuery::Overview),
        CanvasQuery::FindNodes(value) => parse_find_nodes(value).map(ParsedQuery::FindNodes),
        CanvasQuery::Nodes(value) => parse_nodes(value).map(ParsedQuery::Nodes),
        CanvasQuery::Edges(value) => parse_edges(value).map(ParsedQuery::Edges),
    }
}

fn parse_overview(value: &Value) -> Result<OverviewQuery, CanvasError> {
    let map = value.as_object().ok_or(CanvasError::InvalidQuery)?;
    reject_unknown(map, &["canvasId", "include", "cursor", "limit"])?;
    let canvas_id = optional_node_id(map, "canvasId")?;
    let include = parse_include(map)?;
    let cursor = optional_cursor(map)?;
    let limit = usize::try_from(optional_integer(map, "limit", 1, 100)?.unwrap_or(30))
        .map_err(|_| CanvasError::InvalidQuery)?;
    Ok(OverviewQuery {
        canvas_id,
        include,
        limit,
        cursor,
    })
}

fn parse_find_nodes(value: &Value) -> Result<FindNodesQuery, CanvasError> {
    let map = value.as_object().ok_or(CanvasError::InvalidQuery)?;
    reject_unknown(
        map,
        &[
            "canvasId",
            "query",
            "types",
            "selectedOnly",
            "cursor",
            "limit",
        ],
    )?;
    let canvas_id = optional_node_id(map, "canvasId")?;
    let query = optional_string(map, "query", 200, true)?;
    let types = string_list(map, "types", false, 0, 20, 256, false)?;
    let selected_only = optional_bool(map, "selectedOnly")?;
    let limit = usize::try_from(optional_integer(map, "limit", 1, 100)?.unwrap_or(30))
        .map_err(|_| CanvasError::InvalidQuery)?;
    let cursor = optional_cursor(map)?;
    Ok(FindNodesQuery {
        canvas_id,
        query,
        types,
        selected_only,
        limit,
        cursor,
    })
}

fn parse_nodes(value: &Value) -> Result<NodesQuery, CanvasError> {
    let map = value.as_object().ok_or(CanvasError::InvalidQuery)?;
    reject_unknown(
        map,
        &[
            "canvasId",
            "nodeIds",
            "fields",
            "dataKeys",
            "path",
            "valueOffset",
            "valueLimit",
            "textOffset",
            "textLimit",
            "cursor",
        ],
    )?;
    let canvas_id = optional_node_id(map, "canvasId")?;
    let node_ids =
        string_list(map, "nodeIds", true, 1, 20, 256, false)?.ok_or(CanvasError::InvalidQuery)?;
    let unique: HashSet<&str> = node_ids.iter().map(String::as_str).collect();
    if unique.len() != node_ids.len() {
        return Err(CanvasError::InvalidQuery);
    }
    let fields = parse_fields(map)?;
    let data_keys = string_list(map, "dataKeys", false, 1, 20, 256, false)?;
    let path = parse_path(map)?;
    let value_offset =
        usize::try_from(optional_integer(map, "valueOffset", 0, u64::MAX)?.unwrap_or(0))
            .map_err(|_| CanvasError::InvalidQuery)?;
    let value_limit = usize::try_from(optional_integer(map, "valueLimit", 1, 100)?.unwrap_or(30))
        .map_err(|_| CanvasError::InvalidQuery)?;
    let text_offset =
        usize::try_from(optional_integer(map, "textOffset", 0, u64::MAX)?.unwrap_or(0))
            .map_err(|_| CanvasError::InvalidQuery)?;
    let text_limit = usize::try_from(optional_integer(map, "textLimit", 1, 4000)?.unwrap_or(1000))
        .map_err(|_| CanvasError::InvalidQuery)?;
    if path.is_none() && (text_offset > 0 || value_offset > 0) {
        return Err(CanvasError::InvalidQuery);
    }
    let cursor = optional_cursor(map)?;
    Ok(NodesQuery {
        canvas_id,
        node_ids,
        fields,
        data_keys,
        path,
        value_offset,
        value_limit,
        text_offset,
        text_limit,
        cursor,
    })
}

fn parse_edges(value: &Value) -> Result<EdgesQuery, CanvasError> {
    let map = value.as_object().ok_or(CanvasError::InvalidQuery)?;
    reject_unknown(
        map,
        &["canvasId", "nodeIds", "direction", "cursor", "limit"],
    )?;
    let canvas_id = optional_node_id(map, "canvasId")?;
    let node_ids = string_list(map, "nodeIds", false, 1, 20, 256, false)?;
    let direction = parse_direction(map)?;
    let limit = usize::try_from(optional_integer(map, "limit", 1, 200)?.unwrap_or(100))
        .map_err(|_| CanvasError::InvalidQuery)?;
    let cursor = optional_cursor(map)?;
    Ok(EdgesQuery {
        canvas_id,
        node_ids,
        direction,
        limit,
        cursor,
    })
}

fn parse_include(map: &Map<String, Value>) -> Result<Option<Vec<String>>, CanvasError> {
    match map.get("include") {
        None => Ok(None),
        Some(Value::Array(items)) => {
            if items.len() > 2 {
                return Err(CanvasError::InvalidQuery);
            }
            let mut include = Vec::new();
            for item in items {
                let Some(text) = item.as_str() else {
                    return Err(CanvasError::InvalidQuery);
                };
                if text != "canvases" && text != "nodeTypes" {
                    return Err(CanvasError::InvalidQuery);
                }
                include.push(text.to_owned());
            }
            Ok(Some(include))
        }
        Some(_) => Err(CanvasError::InvalidQuery),
    }
}

fn parse_fields(map: &Map<String, Value>) -> Result<Vec<String>, CanvasError> {
    match map.get("fields") {
        None => Ok(vec![
            "label".to_owned(),
            "type".to_owned(),
            "position".to_owned(),
        ]),
        Some(Value::Array(items)) => {
            if items.len() > PROJECTION_FIELDS.len() {
                return Err(CanvasError::InvalidQuery);
            }
            let mut fields = Vec::new();
            for item in items {
                let Some(text) = item.as_str() else {
                    return Err(CanvasError::InvalidQuery);
                };
                if !PROJECTION_FIELDS.contains(&text) {
                    return Err(CanvasError::InvalidQuery);
                }
                fields.push(text.to_owned());
            }
            Ok(fields)
        }
        Some(_) => Err(CanvasError::InvalidQuery),
    }
}

fn parse_path(map: &Map<String, Value>) -> Result<Option<Vec<String>>, CanvasError> {
    match map.get("path") {
        None => Ok(None),
        Some(Value::Array(items)) => {
            if items.is_empty() || items.len() > PATH_DEPTH_LIMIT {
                return Err(CanvasError::InvalidQuery);
            }
            let mut path = Vec::new();
            for item in items {
                let Some(text) = item.as_str() else {
                    return Err(CanvasError::InvalidQuery);
                };
                if utf16_len(text) > 256 {
                    return Err(CanvasError::InvalidQuery);
                }
                path.push(text.to_owned());
            }
            if !path
                .first()
                .is_some_and(|first| PROJECTION_FIELDS.contains(&first.as_str()))
            {
                return Err(CanvasError::InvalidQuery);
            }
            let encoded =
                serde_json::to_vec(&string_array(&path)).map_err(|_| CanvasError::InvalidQuery)?;
            if encoded.len() > PATH_BYTES_LIMIT {
                return Err(CanvasError::InvalidQuery);
            }
            Ok(Some(path))
        }
        Some(_) => Err(CanvasError::InvalidQuery),
    }
}

fn parse_direction(map: &Map<String, Value>) -> Result<Direction, CanvasError> {
    match map.get("direction") {
        None => Ok(Direction::Both),
        Some(Value::String(text)) => match text.as_str() {
            "incoming" => Ok(Direction::Incoming),
            "outgoing" => Ok(Direction::Outgoing),
            "both" => Ok(Direction::Both),
            _ => Err(CanvasError::InvalidQuery),
        },
        Some(_) => Err(CanvasError::InvalidQuery),
    }
}

fn optional_node_id(map: &Map<String, Value>, key: &str) -> Result<Option<String>, CanvasError> {
    optional_string(map, key, 256, false)
}

fn optional_cursor(map: &Map<String, Value>) -> Result<Option<String>, CanvasError> {
    optional_string(map, "cursor", CURSOR_LIMIT, false)
}

fn optional_bool(map: &Map<String, Value>, key: &str) -> Result<Option<bool>, CanvasError> {
    match map.get(key) {
        None => Ok(None),
        Some(Value::Bool(value)) => Ok(Some(*value)),
        Some(_) => Err(CanvasError::InvalidQuery),
    }
}

fn optional_string(
    map: &Map<String, Value>,
    key: &str,
    max: usize,
    allow_empty: bool,
) -> Result<Option<String>, CanvasError> {
    match map.get(key) {
        None => Ok(None),
        Some(Value::String(text)) => {
            let length = utf16_len(text);
            if (allow_empty || length > 0) && length <= max {
                Ok(Some(text.clone()))
            } else {
                Err(CanvasError::InvalidQuery)
            }
        }
        Some(_) => Err(CanvasError::InvalidQuery),
    }
}

fn optional_integer(
    map: &Map<String, Value>,
    key: &str,
    min: u64,
    max: u64,
) -> Result<Option<u64>, CanvasError> {
    match map.get(key) {
        None => Ok(None),
        Some(value) => integer_value(value, min, max).map(Some),
    }
}

fn integer_value(value: &Value, min: u64, max: u64) -> Result<u64, CanvasError> {
    let number = if let Some(number) = value.as_u64() {
        number
    } else if let Some(number) = value.as_f64() {
        const U64_UPPER_BOUND: f64 = 18_446_744_073_709_551_616.0;
        if !number.is_finite() || number.fract() != 0.0 || number < 0.0 || number >= U64_UPPER_BOUND
        {
            return Err(CanvasError::InvalidQuery);
        }
        number as u64
    } else {
        return Err(CanvasError::InvalidQuery);
    };
    if number < min || number > max {
        return Err(CanvasError::InvalidQuery);
    }
    Ok(number)
}

fn string_list(
    map: &Map<String, Value>,
    key: &str,
    required: bool,
    min: usize,
    max: usize,
    element_max: usize,
    allow_empty_element: bool,
) -> Result<Option<Vec<String>>, CanvasError> {
    match map.get(key) {
        None if required => Err(CanvasError::InvalidQuery),
        None => Ok(None),
        Some(Value::Array(items)) => {
            if items.len() < min || items.len() > max {
                return Err(CanvasError::InvalidQuery);
            }
            let mut result = Vec::new();
            for item in items {
                let Some(text) = item.as_str() else {
                    return Err(CanvasError::InvalidQuery);
                };
                let length = utf16_len(text);
                if length > element_max || (!allow_empty_element && length == 0) {
                    return Err(CanvasError::InvalidQuery);
                }
                result.push(text.to_owned());
            }
            Ok(Some(result))
        }
        Some(_) => Err(CanvasError::InvalidQuery),
    }
}

fn reject_unknown(map: &Map<String, Value>, allowed: &[&str]) -> Result<(), CanvasError> {
    if map.keys().any(|key| !allowed.contains(&key.as_str())) {
        return Err(CanvasError::InvalidQuery);
    }
    Ok(())
}

fn overview_metadata(args: &OverviewQuery, context: &CanvasQueryContext) -> Value {
    let canvases = if args.includes_canvases() {
        context.canvases()
    } else {
        &[]
    };
    let node_types = if args.includes_node_types() {
        context.node_types()
    } else {
        &[]
    };
    let mut metadata = Map::new();
    metadata.insert(
        "canvases".to_owned(),
        Value::Array(
            canvases
                .iter()
                .map(|(id, name)| canvas_item(id, name))
                .collect(),
        ),
    );
    metadata.insert(
        "types".to_owned(),
        Value::Array(
            node_types
                .iter()
                .map(|(node_type, label)| node_type_item(node_type, label))
                .collect(),
        ),
    );
    Value::Object(metadata)
}

fn query_digest(operation: &str, filters: &Value, metadata: &Value) -> Result<String, CanvasError> {
    let input = Value::Array(vec![
        Value::String(operation.to_owned()),
        filters.clone(),
        metadata.clone(),
    ]);
    let bytes = serde_json::to_vec(&input).map_err(CanvasError::Json)?;
    Ok(Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

struct QueryBinding {
    session: String,
    canvas: String,
    operation: &'static str,
    digest: String,
    revision: u64,
}

impl QueryBinding {
    fn offset(&self, cursor: Option<&str>) -> Result<usize, CanvasError> {
        let Some(cursor) = cursor else {
            return Ok(0);
        };
        if cursor.is_empty() || utf16_len(cursor) > CURSOR_LIMIT {
            return Err(CanvasError::InvalidQueryCursor);
        }
        let stored: StoredCursor =
            serde_json::from_str(cursor).map_err(|_| CanvasError::InvalidQueryCursor)?;
        if stored.version != CURSOR_VERSION || stored.offset > MAX_SAFE_INTEGER {
            return Err(CanvasError::InvalidQueryCursor);
        }
        if stored.session != self.session
            || stored.canvas != self.canvas
            || stored.operation != self.operation
            || stored.digest != self.digest
            || stored.revision != self.revision
        {
            return Err(CanvasError::StaleQueryCursor);
        }
        usize::try_from(stored.offset).map_err(|_| CanvasError::InvalidQueryCursor)
    }

    fn encode(&self, offset: usize) -> Result<Value, CanvasError> {
        let offset = u64::try_from(offset).map_err(|_| CanvasError::InvalidQuery)?;
        let cursor = StoredCursor {
            version: CURSOR_VERSION,
            session: self.session.clone(),
            canvas: self.canvas.clone(),
            operation: self.operation.to_owned(),
            digest: self.digest.clone(),
            revision: self.revision,
            offset,
        };
        serde_json::to_string(&cursor)
            .map(Value::String)
            .map_err(CanvasError::Json)
    }
}

#[derive(Deserialize, Serialize)]
struct StoredCursor {
    version: u8,
    session: String,
    canvas: String,
    operation: String,
    digest: String,
    revision: u64,
    offset: u64,
}

#[derive(Default)]
struct Page {
    items: Vec<Value>,
    bytes: usize,
}

impl Page {
    fn append(&mut self, value: Value) -> Result<bool, CanvasError> {
        let size = json_size(&value)? + 1;
        if self.bytes + size > PAGE_BYTES {
            if self.items.is_empty() {
                return Err(CanvasError::QueryBudget);
            }
            return Ok(false);
        }
        self.bytes += size;
        self.items.push(value);
        Ok(true)
    }
}

fn finish(
    binding: &QueryBinding,
    canvas_id: &str,
    items_field: Option<&str>,
    page: Page,
    extra: Map<String, Value>,
    has_more: bool,
    next_offset: usize,
) -> Result<Value, CanvasError> {
    let mut result = Map::new();
    result.insert("canvasId".to_owned(), Value::String(canvas_id.to_owned()));
    if let Some(field) = items_field {
        result.insert(field.to_owned(), Value::Array(page.items));
    }
    for (key, value) in extra {
        result.insert(key, value);
    }
    result.insert("hasMore".to_owned(), Value::Bool(has_more));
    let next_cursor = if has_more {
        binding.encode(next_offset)?
    } else {
        Value::Null
    };
    result.insert("nextCursor".to_owned(), next_cursor);
    let value = Value::Object(result);
    if json_size(&value)? > RESPONSE_BYTES {
        return Err(CanvasError::QueryBudget);
    }
    Ok(value)
}

fn query_overview(
    document: &CanvasDocument,
    args: &OverviewQuery,
    context: &CanvasQueryContext,
    binding: &QueryBinding,
    offset: usize,
) -> Result<Value, CanvasError> {
    let canvases = if args.includes_canvases() {
        context.canvases()
    } else {
        &[]
    };
    let node_types = if args.includes_node_types() {
        context.node_types()
    } else {
        &[]
    };
    let total = canvases.len().max(node_types.len());
    let mut page = Page::default();
    let mut canvas_items = Vec::new();
    let mut type_items = Vec::new();
    let mut index = offset;
    while index < total && page.items.len() < args.limit {
        let mut pair = Map::new();
        if let Some((id, name)) = canvases.get(index) {
            pair.insert("canvas".to_owned(), canvas_item(id, name));
        }
        if let Some((node_type, label)) = node_types.get(index) {
            pair.insert("type".to_owned(), node_type_item(node_type, label));
        }
        if !page.append(Value::Object(pair))? {
            break;
        }
        if let Some((id, name)) = canvases.get(index) {
            canvas_items.push(canvas_item(id, name));
        }
        if let Some((node_type, label)) = node_types.get(index) {
            type_items.push(node_type_item(node_type, label));
        }
        index += 1;
    }
    let mut extra = Map::new();
    extra.insert(
        "id".to_owned(),
        Value::String(context.canvas_id().to_owned()),
    );
    extra.insert(
        "nodeCount".to_owned(),
        Value::from(document.nodes().len() as u64),
    );
    extra.insert(
        "edgeCount".to_owned(),
        Value::from(document.edges().len() as u64),
    );
    extra.insert(
        "selectedCount".to_owned(),
        Value::from(context.selection().len() as u64),
    );
    extra.insert("viewport".to_owned(), viewport_value(document));
    if args.includes_canvases() {
        extra.insert("canvases".to_owned(), Value::Array(canvas_items));
        extra.insert("canvasCount".to_owned(), Value::from(canvases.len() as u64));
    }
    if args.includes_node_types() {
        extra.insert("availableNodeTypes".to_owned(), Value::Array(type_items));
        extra.insert(
            "nodeTypeCount".to_owned(),
            Value::from(node_types.len() as u64),
        );
    }
    finish(
        binding,
        context.canvas_id(),
        None,
        page,
        extra,
        index < total,
        index,
    )
}

fn query_find_nodes(
    document: &CanvasDocument,
    args: &FindNodesQuery,
    context: &CanvasQueryContext,
    binding: &QueryBinding,
    offset: usize,
) -> Result<Value, CanvasError> {
    let nodes = document.nodes();
    let selection: HashSet<&NodeId> = context.selection().iter().collect();
    let types = args
        .types
        .as_ref()
        .filter(|types| !types.is_empty())
        .map(|types| types.iter().map(String::as_str).collect::<HashSet<_>>());
    let keyword = args
        .query
        .as_deref()
        .map(str::trim)
        .map(str::to_lowercase)
        .filter(|query| !query.is_empty());
    let selected_only = args.selected_only.unwrap_or(false);
    let start = offset;
    let mut page = Page::default();
    let mut index = offset;
    while index < nodes.len() && index - start < SCAN_LIMIT && page.items.len() < args.limit {
        let node = &nodes[index];
        let label = node_label(node);
        let selected = selection.contains(node.id());
        let type_matches = types
            .as_ref()
            .is_none_or(|types| types.contains(node.node_type().unwrap_or("")));
        let selection_matches = !selected_only || selected;
        let keyword_matches = keyword.as_ref().is_none_or(|keyword| {
            format!("{} {}", node.id(), label)
                .to_lowercase()
                .contains(keyword)
        });
        if type_matches
            && selection_matches
            && keyword_matches
            && !page.append(node_summary(node, selected))?
        {
            break;
        }
        index += 1;
    }
    let mut extra = Map::new();
    extra.insert("scanned".to_owned(), Value::from((index - start) as u64));
    extra.insert("totalNodes".to_owned(), Value::from(nodes.len() as u64));
    finish(
        binding,
        context.canvas_id(),
        Some("nodes"),
        page,
        extra,
        index < nodes.len(),
        index,
    )
}

fn query_nodes(
    document: &CanvasDocument,
    args: &NodesQuery,
    context: &CanvasQueryContext,
    binding: &QueryBinding,
    offset: usize,
) -> Result<Value, CanvasError> {
    let mut ids = Vec::new();
    let mut seen = HashSet::new();
    for id in &args.node_ids {
        if seen.insert(id.as_str()) {
            ids.push(id.as_str());
        }
    }
    let selection: HashSet<&NodeId> = context.selection().iter().collect();
    let mut page = Page::default();
    let mut index = offset;
    while index < ids.len() {
        let node = find_node(document, ids[index])?;
        let selected = selection.contains(node.id());
        let value = node_detail(node, args, selected)?;
        if !page.append(value)? {
            break;
        }
        index += 1;
    }
    finish(
        binding,
        context.canvas_id(),
        Some("nodes"),
        page,
        Map::new(),
        index < ids.len(),
        index,
    )
}

fn query_edges(
    document: &CanvasDocument,
    args: &EdgesQuery,
    context: &CanvasQueryContext,
    binding: &QueryBinding,
    offset: usize,
) -> Result<Value, CanvasError> {
    let ids = match &args.node_ids {
        Some(node_ids) => {
            let mut set = HashSet::new();
            for id in node_ids {
                let node = find_node(document, id)?;
                set.insert(node.id().as_str());
            }
            Some(set)
        }
        None => None,
    };
    let edges = document.edges();
    let start = offset;
    let mut page = Page::default();
    let mut index = offset;
    while index < edges.len() && index - start < SCAN_LIMIT && page.items.len() < args.limit {
        let edge = &edges[index];
        let matches = ids.as_ref().is_none_or(|ids| match args.direction {
            Direction::Incoming => ids.contains(edge.target().as_str()),
            Direction::Outgoing => ids.contains(edge.source().as_str()),
            Direction::Both => {
                ids.contains(edge.source().as_str()) || ids.contains(edge.target().as_str())
            }
        });
        if matches && !page.append(edge_summary(edge))? {
            break;
        }
        index += 1;
    }
    let mut extra = Map::new();
    extra.insert("scanned".to_owned(), Value::from((index - start) as u64));
    extra.insert("totalEdges".to_owned(), Value::from(edges.len() as u64));
    finish(
        binding,
        context.canvas_id(),
        Some("edges"),
        page,
        extra,
        index < edges.len(),
        index,
    )
}

fn find_node<'a>(document: &'a CanvasDocument, text: &str) -> Result<&'a Node, CanvasError> {
    let id = NodeId::parse(text).map_err(|_| CanvasError::NodeNotFound)?;
    document.node(&id).ok_or(CanvasError::NodeNotFound)
}

fn node_label(node: &Node) -> String {
    if let Some(label) = node.label() {
        return label.to_owned();
    }
    if let Some(label) = node.fields().get("label").and_then(Value::as_str) {
        return label.to_owned();
    }
    node.id().as_str().to_owned()
}

fn position_value(node: &Node) -> Option<Value> {
    let position = node.fields().get("position")?;
    match position {
        Value::Object(fields) => {
            let mut value = Map::new();
            if let Some(x) = fields.get("x") {
                value.insert("x".to_owned(), x.clone());
            }
            if let Some(y) = fields.get("y") {
                value.insert("y".to_owned(), y.clone());
            }
            Some(Value::Object(value))
        }
        _ => None,
    }
}

fn node_summary(node: &Node, selected: bool) -> Value {
    let label = node_label(node);
    let truncated = utf16_len(&label) > LABEL_LIMIT;
    let mut summary = Map::new();
    summary.insert(
        "id".to_owned(),
        Value::String(node.id().as_str().to_owned()),
    );
    if let Some(node_type) = node.fields().get("type") {
        summary.insert("type".to_owned(), node_type.clone());
    }
    summary.insert(
        "label".to_owned(),
        Value::String(if truncated {
            utf16_slice(&label, 0, LABEL_LIMIT)
        } else {
            label
        }),
    );
    if truncated {
        summary.insert("labelTruncated".to_owned(), Value::Bool(true));
    }
    summary.insert("selected".to_owned(), Value::Bool(selected));
    Value::Object(summary)
}

fn edge_summary(edge: &Edge) -> Value {
    let mut summary = Map::new();
    if let Some(id) = edge.fields().get("id") {
        summary.insert("id".to_owned(), id.clone());
    }
    summary.insert(
        "source".to_owned(),
        Value::String(edge.source().as_str().to_owned()),
    );
    summary.insert(
        "target".to_owned(),
        Value::String(edge.target().as_str().to_owned()),
    );
    if let Some(handle) = edge.fields().get("sourceHandle") {
        summary.insert("sourceHandle".to_owned(), handle.clone());
    }
    if let Some(handle) = edge.fields().get("targetHandle") {
        summary.insert("targetHandle".to_owned(), handle.clone());
    }
    Value::Object(summary)
}

fn node_detail(node: &Node, args: &NodesQuery, selected: bool) -> Result<Value, CanvasError> {
    let data_object = node.data().and_then(Value::as_object);
    let mut fields = Map::new();
    fields.insert("label".to_owned(), Value::String(node_label(node)));
    if let Some(node_type) = node.fields().get("type") {
        fields.insert("type".to_owned(), node_type.clone());
    }
    if let Some(position) = position_value(node) {
        fields.insert("position".to_owned(), position);
    }
    fields.insert(
        "ports".to_owned(),
        data_object
            .and_then(|data| data.get("handles"))
            .filter(|handles| !handles.is_null())
            .cloned()
            .unwrap_or_else(|| Value::Array(Vec::new())),
    );
    fields.insert(
        "outputs".to_owned(),
        data_object
            .and_then(|data| data.get("outputs"))
            .filter(|outputs| !outputs.is_null())
            .cloned()
            .unwrap_or_else(|| Value::Object(Map::new())),
    );
    if let Some(data) = node.data() {
        fields.insert("data".to_owned(), data.clone());
    }
    let options = ValueOptions {
        text_offset: args.text_offset,
        text_limit: args.text_limit,
        value_offset: args.value_offset,
        value_limit: args.value_limit,
    };
    if let Some(path) = &args.path {
        let mut current = Value::Object(fields);
        for part in path {
            current = path_step(&current, part).ok_or(CanvasError::InvalidQuery)?;
        }
        if args.text_offset > 0 && !current.is_string() {
            return Err(CanvasError::InvalidQuery);
        }
        if args.value_offset > 0 && !(current.is_object() || current.is_array()) {
            return Err(CanvasError::InvalidQuery);
        }
        let projection = project_value(&current, &options, path)?;
        let mut value = Map::new();
        value.insert(
            "id".to_owned(),
            Value::String(node.id().as_str().to_owned()),
        );
        value.insert("path".to_owned(), string_array(path));
        value.insert("value".to_owned(), projection.value);
        value.insert(
            "truncated".to_owned(),
            truncated_array(&projection.truncated),
        );
        return Ok(Value::Object(value));
    }
    let mut projected = Map::new();
    for field in &args.fields {
        if field == "data" && args.data_keys.is_some() {
            projected.insert(
                "data".to_owned(),
                Value::Object(data_subset(
                    node.data(),
                    args.data_keys.as_deref().unwrap_or(&[]),
                )),
            );
            continue;
        }
        if let Some(value) = fields.get(field) {
            projected.insert(field.clone(), value.clone());
        }
    }
    let projected_keys: Vec<String> = projected.keys().cloned().collect();
    let projection = project_value(&Value::Object(projected), &options, &[])?;
    let mut truncated = Vec::new();
    for item in projection.truncated {
        if item.path.is_empty() {
            let start = item.next_offset.unwrap_or(0);
            for field in projected_keys.iter().skip(start) {
                truncated.push(OmittedValue {
                    path: vec![field.clone()],
                    reason: "budget",
                    total: None,
                    next_offset: None,
                });
            }
        } else {
            truncated.push(item);
        }
    }
    let mut value = Map::new();
    value.insert(
        "id".to_owned(),
        Value::String(node.id().as_str().to_owned()),
    );
    if let Value::Object(projected) = projection.value {
        for (key, field_value) in projected {
            value.insert(key, field_value);
        }
    }
    value.insert("selected".to_owned(), Value::Bool(selected));
    value.insert("truncated".to_owned(), truncated_array(&truncated));
    Ok(Value::Object(value))
}

fn data_subset(data: Option<&Value>, keys: &[String]) -> Map<String, Value> {
    let mut subset = Map::new();
    let Some(data) = data else {
        return subset;
    };
    for key in keys {
        let value = match data {
            Value::Object(map) => map.get(key),
            Value::Array(items) => key.parse::<usize>().ok().and_then(|index| items.get(index)),
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => None,
        };
        if let Some(value) = value {
            subset.insert(key.clone(), value.clone());
        }
    }
    subset
}

fn path_step(value: &Value, part: &str) -> Option<Value> {
    match value {
        Value::Object(map) => map.get(part).cloned(),
        Value::Array(items) => part
            .parse::<usize>()
            .ok()
            .and_then(|index| items.get(index))
            .cloned(),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => None,
    }
}

fn truncated_array(items: &[OmittedValue]) -> Value {
    Value::Array(items.iter().map(OmittedValue::to_value).collect())
}

fn canvas_item(id: &str, name: &str) -> Value {
    let mut item = Map::new();
    item.insert("id".to_owned(), Value::String(id.to_owned()));
    item.insert("name".to_owned(), Value::String(name.to_owned()));
    Value::Object(item)
}

fn node_type_item(node_type: &str, label: &str) -> Value {
    let mut item = Map::new();
    item.insert("type".to_owned(), Value::String(node_type.to_owned()));
    item.insert("label".to_owned(), Value::String(label.to_owned()));
    Value::Object(item)
}

fn viewport_value(document: &CanvasDocument) -> Value {
    let viewport = document.viewport();
    let mut value = Map::new();
    value.insert("x".to_owned(), number_value(viewport.x()));
    value.insert("y".to_owned(), number_value(viewport.y()));
    value.insert("zoom".to_owned(), number_value(viewport.zoom()));
    Value::Object(value)
}

fn number_value(value: f64) -> Value {
    const I64_UPPER_BOUND: f64 = 9_223_372_036_854_775_808.0;
    if value == 0.0 {
        return Value::from(0);
    }
    if value.fract() == 0.0 && value >= i64::MIN as f64 && value < I64_UPPER_BOUND {
        return Value::from(value as i64);
    }
    Value::from(value)
}

fn string_array(items: &[String]) -> Value {
    Value::Array(items.iter().cloned().map(Value::String).collect())
}

fn json_size(value: &Value) -> Result<usize, CanvasError> {
    serde_json::to_vec(value)
        .map(|bytes| bytes.len())
        .map_err(CanvasError::Json)
}

fn utf16_len(text: &str) -> usize {
    text.chars().map(char::len_utf16).sum()
}

fn splits_surrogate(text: &str, index: usize) -> bool {
    let mut units = 0;
    for character in text.chars() {
        let width = character.len_utf16();
        if units < index && index < units + width {
            return true;
        }
        units += width;
        if units >= index {
            return false;
        }
    }
    false
}

fn utf16_slice(text: &str, start: usize, end: usize) -> String {
    if start >= end {
        return String::new();
    }
    let mut units = 0;
    let mut result = String::new();
    for character in text.chars() {
        let width = character.len_utf16();
        let char_start = units;
        let char_end = units + width;
        units = char_end;
        if char_start >= start && char_end <= end {
            result.push(character);
        }
        if char_end >= end {
            break;
        }
    }
    result
}

#[derive(Clone, Copy)]
struct ValueOptions {
    text_offset: usize,
    text_limit: usize,
    value_offset: usize,
    value_limit: usize,
}

struct Projection {
    value: Value,
    truncated: Vec<OmittedValue>,
}

struct OmittedValue {
    path: Vec<String>,
    reason: &'static str,
    total: Option<usize>,
    next_offset: Option<usize>,
}

impl OmittedValue {
    fn to_value(&self) -> Value {
        let mut value = Map::new();
        value.insert("path".to_owned(), string_array(&self.path));
        value.insert("reason".to_owned(), Value::String(self.reason.to_owned()));
        if let Some(total) = self.total {
            value.insert("total".to_owned(), Value::from(total as u64));
        }
        if let Some(next_offset) = self.next_offset {
            value.insert("nextOffset".to_owned(), Value::from(next_offset as u64));
        }
        Value::Object(value)
    }
}

fn project_value(
    value: &Value,
    options: &ValueOptions,
    path: &[String],
) -> Result<Projection, CanvasError> {
    Projector::new(*options).project(value, path)
}

struct Projector {
    options: ValueOptions,
    remaining: i64,
    visited: usize,
    truncated: Vec<OmittedValue>,
}

impl Projector {
    fn new(options: ValueOptions) -> Self {
        Self {
            options,
            remaining: VALUE_BUDGET,
            visited: 0,
            truncated: Vec::new(),
        }
    }

    fn project(mut self, value: &Value, path: &[String]) -> Result<Projection, CanvasError> {
        let value = self.copy(value, path, 0)?;
        Ok(Projection {
            value,
            truncated: self.truncated,
        })
    }

    fn omit(
        &mut self,
        path: &[String],
        reason: &'static str,
        total: Option<usize>,
        next_offset: Option<usize>,
    ) -> Result<Value, CanvasError> {
        let entry = OmittedValue {
            path: path.to_vec(),
            reason,
            total,
            next_offset,
        };
        self.remaining -= json_size(&entry.to_value())? as i64 + 1;
        self.truncated.push(entry);
        Ok(Value::Null)
    }

    fn copy(&mut self, value: &Value, path: &[String], depth: usize) -> Result<Value, CanvasError> {
        let path_size = json_size(&string_array(path))?;
        if path_size > PATH_BYTES_LIMIT {
            let parent = path.get(..path.len().saturating_sub(1)).unwrap_or(&[]);
            return self.omit(parent, "pathBytesLimit", None, None);
        }
        let reserve = path_size + 1024;
        if self.remaining < reserve as i64 {
            return self.omit(path, "budget", None, None);
        }
        self.visited += 1;
        if self.visited > VISIT_LIMIT {
            return self.omit(path, "budget", None, None);
        }
        match value {
            Value::String(text) => self.copy_text(text, path, reserve),
            Value::Null | Value::Bool(_) | Value::Number(_) => {
                self.remaining -= 32;
                Ok(value.clone())
            }
            Value::Array(items) => self.copy_array(items, path, depth, reserve),
            Value::Object(map) => self.copy_object(map, path, depth, reserve),
        }
    }

    fn copy_text(
        &mut self,
        text: &str,
        path: &[String],
        reserve: usize,
    ) -> Result<Value, CanvasError> {
        let options = self.options;
        let length = utf16_len(text);
        let budget_units = ((self.remaining - reserve as i64) / 6).max(0) as usize;
        if options.text_offset < length && (budget_units == 0 || options.text_limit == 0) {
            return self.omit(path, "budget", Some(length), None);
        }
        let mut end = length
            .min(options.text_offset.saturating_add(options.text_limit))
            .min(options.text_offset.saturating_add(budget_units));
        if end > options.text_offset && end < length && splits_surrogate(text, end) {
            end += 1;
        }
        let slice = utf16_slice(text, options.text_offset, end);
        self.remaining -= json_size(&Value::String(slice.clone()))? as i64;
        if options.text_offset > 0 || end < length {
            let next_offset = if end > options.text_offset && end < length {
                Some(end)
            } else {
                None
            };
            self.omit(path, "text", Some(length), next_offset)?;
        }
        Ok(Value::String(slice))
    }

    fn copy_array(
        &mut self,
        items: &[Value],
        path: &[String],
        depth: usize,
        reserve: usize,
    ) -> Result<Value, CanvasError> {
        if path.len() >= PATH_DEPTH_LIMIT {
            return self.omit(path, "pathDepthLimit", None, None);
        }
        if depth >= DEPTH_LIMIT {
            return self.omit(path, "depth", None, None);
        }
        let offset = if depth == 0 {
            self.options.value_offset
        } else {
            0
        };
        let mut result = Vec::new();
        let mut count = 0;
        let mut index = offset;
        let mut stopped = false;
        while index < items.len() {
            if count >= self.options.value_limit
                || self.remaining < reserve as i64
                || self.visited >= VISIT_LIMIT
            {
                self.omit(path, "entries", Some(items.len()), Some(index))?;
                stopped = true;
                break;
            }
            let mut child = path.to_vec();
            child.push(index.to_string());
            result.push(self.copy(&items[index], &child, depth + 1)?);
            count += 1;
            index += 1;
        }
        if !stopped && offset > 0 && offset + count >= items.len() {
            self.omit(path, "entries", Some(items.len()), None)?;
        }
        Ok(Value::Array(result))
    }

    fn copy_object(
        &mut self,
        map: &Map<String, Value>,
        path: &[String],
        depth: usize,
        reserve: usize,
    ) -> Result<Value, CanvasError> {
        if path.len() >= PATH_DEPTH_LIMIT {
            return self.omit(path, "pathDepthLimit", None, None);
        }
        if depth >= DEPTH_LIMIT {
            return self.omit(path, "depth", None, None);
        }
        let offset = if depth == 0 {
            self.options.value_offset
        } else {
            0
        };
        let mut result = Map::new();
        let mut count = 0;
        let mut index = 0;
        let mut stopped = false;
        for (key, entry) in map {
            let current = index;
            index += 1;
            if current < offset {
                continue;
            }
            if count >= self.options.value_limit
                || self.remaining < reserve as i64
                || self.visited >= VISIT_LIMIT
            {
                self.omit(path, "entries", None, Some(current))?;
                stopped = true;
                break;
            }
            if utf16_len(key) > KEY_LIMIT {
                self.omit(path, "keyTooLong", None, Some(index))?;
                stopped = true;
                break;
            }
            self.remaining -= json_size(&Value::String(key.clone()))? as i64 + 2;
            let mut child = path.to_vec();
            child.push(key.clone());
            result.insert(key.clone(), self.copy(entry, &child, depth + 1)?);
            count += 1;
        }
        if !stopped && offset > 0 {
            self.omit(path, "entries", None, None)?;
        }
        Ok(Value::Object(result))
    }
}
