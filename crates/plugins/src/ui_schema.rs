use std::collections::BTreeSet;

use serde::Deserialize;
use serde_json::Value;

use crate::contracts::{PluginError, PluginErrorCode};

pub const MAX_UI_JSON_BYTES: usize = 256 * 1024;
pub const MAX_UI_NODES: usize = 512;
pub const MAX_UI_DEPTH: usize = 16;
pub const MAX_UI_STRING_CHARS: usize = 4096;
pub const MAX_UI_ID_CHARS: usize = 64;
pub const MAX_UI_OPTIONS: usize = 100;
pub const MAX_UI_OPTION_VALUE_CHARS: usize = 256;
pub const MAX_UI_TEXTAREA_ROWS: usize = 20;

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct UiId(String);

impl UiId {
    pub fn parse(value: &str) -> Result<Self, PluginError> {
        if value.is_empty() || value.chars().count() > MAX_UI_ID_CHARS {
            return Err(invalid_ui());
        }
        Ok(Self(value.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiSpacing {
    Tight,
    Normal,
    Loose,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiAlignment {
    Start,
    Center,
    End,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiTone {
    Neutral,
    Success,
    Warning,
    Danger,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiButtonVariant {
    Primary,
    Secondary,
    Danger,
}

#[derive(Clone, Debug, PartialEq)]
pub struct UiNode {
    id: UiId,
    label_key: Option<String>,
    text: Option<String>,
    a11y_key: Option<String>,
    content: UiContent,
}

impl UiNode {
    pub fn id(&self) -> &UiId {
        &self.id
    }

    pub fn label_key(&self) -> Option<&str> {
        self.label_key.as_deref()
    }

    pub fn text(&self) -> Option<&str> {
        self.text.as_deref()
    }

    pub fn a11y_key(&self) -> Option<&str> {
        self.a11y_key.as_deref()
    }

    pub fn content(&self) -> &UiContent {
        &self.content
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct UiSelectOption {
    value: String,
    label_key: Option<String>,
    text: Option<String>,
}

impl UiSelectOption {
    pub fn value(&self) -> &str {
        &self.value
    }

    pub fn label_key(&self) -> Option<&str> {
        self.label_key.as_deref()
    }

    pub fn text(&self) -> Option<&str> {
        self.text.as_deref()
    }
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum UiContent {
    Column {
        spacing: UiSpacing,
        alignment: UiAlignment,
        children: Vec<UiNode>,
    },
    Row {
        spacing: UiSpacing,
        alignment: UiAlignment,
        children: Vec<UiNode>,
    },
    Heading,
    Text,
    Divider,
    Badge {
        tone: UiTone,
    },
    Callout {
        tone: UiTone,
    },
    Button {
        variant: UiButtonVariant,
        disabled: bool,
    },
    Switch {
        value: bool,
        disabled: bool,
    },
    TextInput {
        value: String,
        disabled: bool,
        placeholder_key: Option<String>,
        multiline: bool,
        rows: Option<usize>,
    },
    Select {
        value: String,
        options: Vec<UiSelectOption>,
        disabled: bool,
    },
    List {
        empty_key: String,
        children: Vec<UiNode>,
    },
    Progress {
        value: Option<f64>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct UiTree {
    root: UiNode,
    node_count: usize,
    depth: usize,
}

impl UiTree {
    pub fn parse(json: &str) -> Result<Self, PluginError> {
        if json.len() > MAX_UI_JSON_BYTES {
            return Err(invalid_ui());
        }
        let raw: RawNode = serde_json::from_str(json).map_err(|_| invalid_ui())?;
        let mut builder = TreeBuilder::default();
        let root = builder.build(raw, 1)?;
        Ok(Self {
            root,
            node_count: builder.node_count,
            depth: builder.depth,
        })
    }

    pub fn root(&self) -> &UiNode {
        &self.root
    }

    pub fn node(&self, id: &UiId) -> Option<&UiNode> {
        find_node(&self.root, id)
    }

    pub fn node_count(&self) -> usize {
        self.node_count
    }

    pub fn depth(&self) -> usize {
        self.depth
    }
}

fn find_node<'a>(node: &'a UiNode, id: &UiId) -> Option<&'a UiNode> {
    if &node.id == id {
        return Some(node);
    }
    match &node.content {
        UiContent::Column { children, .. }
        | UiContent::Row { children, .. }
        | UiContent::List { children, .. } => children.iter().find_map(|child| find_node(child, id)),
        UiContent::Heading
        | UiContent::Text
        | UiContent::Divider
        | UiContent::Badge { .. }
        | UiContent::Callout { .. }
        | UiContent::Button { .. }
        | UiContent::Switch { .. }
        | UiContent::TextInput { .. }
        | UiContent::Select { .. }
        | UiContent::Progress { .. } => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiEventKind {
    Click,
    Commit,
}

#[derive(Clone, Debug, PartialEq)]
pub enum UiEventValue {
    Null,
    Bool(bool),
    Text(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct UiEvent {
    revision: u64,
    id: UiId,
    kind: UiEventKind,
    value: UiEventValue,
}

impl UiEvent {
    pub fn new(revision: u64, id: UiId, kind: UiEventKind, value: UiEventValue) -> Self {
        Self {
            revision,
            id,
            kind,
            value,
        }
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn id(&self) -> &UiId {
        &self.id
    }

    pub fn kind(&self) -> UiEventKind {
        self.kind
    }

    pub fn value(&self) -> &UiEventValue {
        &self.value
    }

    pub fn validate(&self, tree: &UiTree) -> Result<(), PluginError> {
        let node = tree.node(&self.id).ok_or_else(invalid_ui)?;
        match (node.content(), self.kind, &self.value) {
            (
                UiContent::Button {
                    disabled: false, ..
                },
                UiEventKind::Click,
                UiEventValue::Null,
            ) => Ok(()),
            (
                UiContent::Switch {
                    disabled: false, ..
                },
                UiEventKind::Commit,
                UiEventValue::Bool(_),
            ) => Ok(()),
            (
                UiContent::TextInput {
                    disabled: false, ..
                },
                UiEventKind::Commit,
                UiEventValue::Text(text),
            ) if text.chars().count() <= MAX_UI_STRING_CHARS => Ok(()),
            (
                UiContent::Select {
                    disabled: false,
                    options,
                    ..
                },
                UiEventKind::Commit,
                UiEventValue::Text(value),
            ) if options
                .iter()
                .any(|option| option.value() == value.as_str()) =>
            {
                Ok(())
            }
            _ => Err(invalid_ui()),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct UiSnapshot {
    revision: u64,
    tree: UiTree,
}

impl UiSnapshot {
    pub fn new(revision: u64, tree: UiTree) -> Self {
        Self { revision, tree }
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn tree(&self) -> &UiTree {
        &self.tree
    }
}

#[derive(Default)]
struct TreeBuilder {
    ids: BTreeSet<UiId>,
    node_count: usize,
    depth: usize,
    primary_buttons: usize,
}

impl TreeBuilder {
    fn build(&mut self, raw: RawNode, depth: usize) -> Result<UiNode, PluginError> {
        if depth > MAX_UI_DEPTH || self.node_count + 1 > MAX_UI_NODES {
            return Err(invalid_ui());
        }
        let RawNode {
            id,
            node_type,
            label_key,
            a11y_key,
            children,
            spacing,
            alignment,
            tone,
            variant,
            disabled,
            value,
            placeholder_key,
            text,
            options,
            empty_key,
            multiline,
            rows,
        } = raw;
        let id = UiId::parse(&id)?;
        if !self.ids.insert(id.clone()) {
            return Err(invalid_ui());
        }
        self.node_count += 1;
        self.depth = self.depth.max(depth);
        let label_key = optional_key(label_key)?;
        let text = optional_text(text)?;
        let a11y_key = optional_key(a11y_key)?;
        if node_type.supports_dynamic_text() {
            if label_key.is_some() == text.is_some() {
                return Err(invalid_ui());
            }
        } else if text.is_some() {
            return Err(invalid_ui());
        }
        if node_type.text_bearing() && label_key.is_none() && text.is_none() {
            return Err(invalid_ui());
        }
        if node_type.interactive() && a11y_key.is_none() {
            return Err(invalid_ui());
        }
        let content = match node_type {
            RawNodeType::Column => {
                absent(&[
                    tone.is_some(),
                    variant.is_some(),
                    disabled.is_some(),
                    value.is_some(),
                    placeholder_key.is_some(),
                    options.is_some(),
                    empty_key.is_some(),
                    multiline.is_some(),
                    rows.is_some(),
                ])?;
                UiContent::Column {
                    spacing: spacing.map_or(UiSpacing::Normal, UiSpacing::from),
                    alignment: alignment.map_or(UiAlignment::Start, UiAlignment::from),
                    children: self.build_children(children.unwrap_or_default(), depth)?,
                }
            }
            RawNodeType::Row => {
                absent(&[
                    tone.is_some(),
                    variant.is_some(),
                    disabled.is_some(),
                    value.is_some(),
                    placeholder_key.is_some(),
                    options.is_some(),
                    empty_key.is_some(),
                    multiline.is_some(),
                    rows.is_some(),
                ])?;
                UiContent::Row {
                    spacing: spacing.map_or(UiSpacing::Normal, UiSpacing::from),
                    alignment: alignment.map_or(UiAlignment::Start, UiAlignment::from),
                    children: self.build_children(children.unwrap_or_default(), depth)?,
                }
            }
            RawNodeType::Heading => {
                absent(&[
                    children.is_some(),
                    spacing.is_some(),
                    alignment.is_some(),
                    tone.is_some(),
                    variant.is_some(),
                    disabled.is_some(),
                    value.is_some(),
                    placeholder_key.is_some(),
                    options.is_some(),
                    empty_key.is_some(),
                    multiline.is_some(),
                    rows.is_some(),
                ])?;
                UiContent::Heading
            }
            RawNodeType::Text => {
                absent(&[
                    children.is_some(),
                    spacing.is_some(),
                    alignment.is_some(),
                    tone.is_some(),
                    variant.is_some(),
                    disabled.is_some(),
                    value.is_some(),
                    placeholder_key.is_some(),
                    options.is_some(),
                    empty_key.is_some(),
                    multiline.is_some(),
                    rows.is_some(),
                ])?;
                UiContent::Text
            }
            RawNodeType::Divider => {
                absent(&[
                    children.is_some(),
                    spacing.is_some(),
                    alignment.is_some(),
                    tone.is_some(),
                    variant.is_some(),
                    disabled.is_some(),
                    value.is_some(),
                    placeholder_key.is_some(),
                    options.is_some(),
                    empty_key.is_some(),
                    multiline.is_some(),
                    rows.is_some(),
                ])?;
                UiContent::Divider
            }
            RawNodeType::Badge => {
                absent(&[
                    children.is_some(),
                    spacing.is_some(),
                    alignment.is_some(),
                    variant.is_some(),
                    disabled.is_some(),
                    value.is_some(),
                    placeholder_key.is_some(),
                    options.is_some(),
                    empty_key.is_some(),
                    multiline.is_some(),
                    rows.is_some(),
                ])?;
                UiContent::Badge {
                    tone: tone.map_or(UiTone::Neutral, UiTone::from),
                }
            }
            RawNodeType::Callout => {
                absent(&[
                    children.is_some(),
                    spacing.is_some(),
                    alignment.is_some(),
                    variant.is_some(),
                    disabled.is_some(),
                    value.is_some(),
                    placeholder_key.is_some(),
                    options.is_some(),
                    empty_key.is_some(),
                    multiline.is_some(),
                    rows.is_some(),
                ])?;
                UiContent::Callout {
                    tone: tone.map_or(UiTone::Neutral, UiTone::from),
                }
            }
            RawNodeType::Button => {
                absent(&[
                    children.is_some(),
                    spacing.is_some(),
                    alignment.is_some(),
                    tone.is_some(),
                    value.is_some(),
                    placeholder_key.is_some(),
                    options.is_some(),
                    empty_key.is_some(),
                    multiline.is_some(),
                    rows.is_some(),
                ])?;
                let variant = variant.map_or(UiButtonVariant::Secondary, UiButtonVariant::from);
                if variant == UiButtonVariant::Primary {
                    self.primary_buttons += 1;
                    if self.primary_buttons > 1 {
                        return Err(invalid_ui());
                    }
                }
                UiContent::Button {
                    variant,
                    disabled: disabled.unwrap_or(false),
                }
            }
            RawNodeType::Switch => {
                absent(&[
                    children.is_some(),
                    spacing.is_some(),
                    alignment.is_some(),
                    tone.is_some(),
                    variant.is_some(),
                    placeholder_key.is_some(),
                    options.is_some(),
                    empty_key.is_some(),
                    multiline.is_some(),
                    rows.is_some(),
                ])?;
                let value = match value {
                    None => false,
                    Some(Value::Bool(value)) => value,
                    Some(_) => return Err(invalid_ui()),
                };
                UiContent::Switch {
                    value,
                    disabled: disabled.unwrap_or(false),
                }
            }
            RawNodeType::TextInput => {
                absent(&[
                    children.is_some(),
                    spacing.is_some(),
                    alignment.is_some(),
                    tone.is_some(),
                    variant.is_some(),
                    options.is_some(),
                    empty_key.is_some(),
                ])?;
                let multiline = multiline.unwrap_or(false);
                let rows = match rows {
                    Some(rows) if multiline && (1..=MAX_UI_TEXTAREA_ROWS).contains(&rows) => {
                        Some(rows)
                    }
                    Some(_) => return Err(invalid_ui()),
                    None => None,
                };
                UiContent::TextInput {
                    value: text_value(value)?,
                    disabled: disabled.unwrap_or(false),
                    placeholder_key: optional_key(placeholder_key)?,
                    multiline,
                    rows,
                }
            }
            RawNodeType::Select => {
                absent(&[
                    children.is_some(),
                    spacing.is_some(),
                    alignment.is_some(),
                    tone.is_some(),
                    variant.is_some(),
                    placeholder_key.is_some(),
                    empty_key.is_some(),
                    multiline.is_some(),
                    rows.is_some(),
                ])?;
                let options = select_options(options)?;
                let value = select_value(value)?;
                if !options.iter().any(|option| option.value() == value.as_str()) {
                    return Err(invalid_ui());
                }
                UiContent::Select {
                    value,
                    options,
                    disabled: disabled.unwrap_or(false),
                }
            }
            RawNodeType::List => {
                absent(&[
                    spacing.is_some(),
                    alignment.is_some(),
                    tone.is_some(),
                    variant.is_some(),
                    disabled.is_some(),
                    value.is_some(),
                    placeholder_key.is_some(),
                    options.is_some(),
                    multiline.is_some(),
                    rows.is_some(),
                ])?;
                let empty_key = optional_key(empty_key)?.ok_or_else(invalid_ui)?;
                UiContent::List {
                    empty_key,
                    children: self.build_children(children.unwrap_or_default(), depth)?,
                }
            }
            RawNodeType::Progress => {
                absent(&[
                    children.is_some(),
                    spacing.is_some(),
                    alignment.is_some(),
                    tone.is_some(),
                    variant.is_some(),
                    disabled.is_some(),
                    placeholder_key.is_some(),
                    options.is_some(),
                    empty_key.is_some(),
                    multiline.is_some(),
                    rows.is_some(),
                ])?;
                UiContent::Progress {
                    value: progress_value(value)?,
                }
            }
        };
        Ok(UiNode {
            id,
            label_key,
            text,
            a11y_key,
            content,
        })
    }

    fn build_children(
        &mut self,
        children: Vec<RawNode>,
        depth: usize,
    ) -> Result<Vec<UiNode>, PluginError> {
        let mut nodes = Vec::with_capacity(children.len().min(MAX_UI_NODES));
        for child in children {
            nodes.push(self.build(child, depth + 1)?);
        }
        Ok(nodes)
    }
}

fn absent(fields: &[bool]) -> Result<(), PluginError> {
    if fields.iter().any(|present| *present) {
        return Err(invalid_ui());
    }
    Ok(())
}

fn optional_key(value: Option<String>) -> Result<Option<String>, PluginError> {
    match value {
        None => Ok(None),
        Some(value) if !value.is_empty() && value.chars().count() <= MAX_UI_STRING_CHARS => {
            Ok(Some(value))
        }
        Some(_) => Err(invalid_ui()),
    }
}

fn optional_text(value: Option<String>) -> Result<Option<String>, PluginError> {
    optional_key(value)
}

fn select_value(value: Option<Value>) -> Result<String, PluginError> {
    match value {
        Some(Value::String(value))
            if !value.is_empty() && value.chars().count() <= MAX_UI_OPTION_VALUE_CHARS =>
        {
            Ok(value)
        }
        _ => Err(invalid_ui()),
    }
}

fn select_options(options: Option<Vec<RawOption>>) -> Result<Vec<UiSelectOption>, PluginError> {
    let options = options.ok_or_else(invalid_ui)?;
    if options.is_empty() || options.len() > MAX_UI_OPTIONS {
        return Err(invalid_ui());
    }
    let mut values = BTreeSet::new();
    let mut parsed = Vec::with_capacity(options.len());
    for option in options {
        let value = match option.value {
            value
                if !value.is_empty()
                    && value.chars().count() <= MAX_UI_OPTION_VALUE_CHARS
                    && values.insert(value.clone()) =>
            {
                value
            }
            _ => return Err(invalid_ui()),
        };
        let label_key = optional_key(option.label_key)?;
        let text = optional_text(option.text)?;
        if label_key.is_some() == text.is_some() {
            return Err(invalid_ui());
        }
        parsed.push(UiSelectOption {
            value,
            label_key,
            text,
        });
    }
    Ok(parsed)
}

fn text_value(value: Option<Value>) -> Result<String, PluginError> {
    match value {
        None => Ok(String::new()),
        Some(Value::String(text)) if text.chars().count() <= MAX_UI_STRING_CHARS => Ok(text),
        Some(_) => Err(invalid_ui()),
    }
}

fn progress_value(value: Option<Value>) -> Result<Option<f64>, PluginError> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(number)) => match number.as_f64() {
            Some(value) if value.is_finite() && (0.0..=1.0).contains(&value) => Ok(Some(value)),
            _ => Err(invalid_ui()),
        },
        Some(_) => Err(invalid_ui()),
    }
}

fn invalid_ui() -> PluginError {
    PluginError::new(PluginErrorCode::InvalidUi)
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
enum RawNodeType {
    Column,
    Row,
    Heading,
    Text,
    Divider,
    Badge,
    Callout,
    Button,
    Switch,
    TextInput,
    Select,
    List,
    Progress,
}

impl RawNodeType {
    fn text_bearing(self) -> bool {
        match self {
            Self::Heading => true,
            Self::Text => true,
            Self::Badge => true,
            Self::Callout => true,
            Self::Button => true,
            Self::Switch => true,
            Self::TextInput => true,
            Self::Select => true,
            Self::Column => false,
            Self::Row => false,
            Self::Divider => false,
            Self::List => false,
            Self::Progress => false,
        }
    }

    fn supports_dynamic_text(self) -> bool {
        match self {
            Self::Heading => true,
            Self::Text => true,
            Self::Badge => true,
            Self::Callout => true,
            Self::Column => false,
            Self::Row => false,
            Self::Divider => false,
            Self::Button => false,
            Self::Switch => false,
            Self::TextInput => false,
            Self::Select => false,
            Self::List => false,
            Self::Progress => false,
        }
    }

    fn interactive(self) -> bool {
        match self {
            Self::Button => true,
            Self::Switch => true,
            Self::TextInput => true,
            Self::Select => true,
            Self::Column => false,
            Self::Row => false,
            Self::List => false,
            Self::Heading => false,
            Self::Text => false,
            Self::Divider => false,
            Self::Badge => false,
            Self::Callout => false,
            Self::Progress => false,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
enum RawSpacing {
    Tight,
    Normal,
    Loose,
}

impl From<RawSpacing> for UiSpacing {
    fn from(value: RawSpacing) -> Self {
        match value {
            RawSpacing::Tight => Self::Tight,
            RawSpacing::Normal => Self::Normal,
            RawSpacing::Loose => Self::Loose,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
enum RawAlignment {
    Start,
    Center,
    End,
}

impl From<RawAlignment> for UiAlignment {
    fn from(value: RawAlignment) -> Self {
        match value {
            RawAlignment::Start => Self::Start,
            RawAlignment::Center => Self::Center,
            RawAlignment::End => Self::End,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
enum RawTone {
    Neutral,
    Success,
    Warning,
    Danger,
}

impl From<RawTone> for UiTone {
    fn from(value: RawTone) -> Self {
        match value {
            RawTone::Neutral => Self::Neutral,
            RawTone::Success => Self::Success,
            RawTone::Warning => Self::Warning,
            RawTone::Danger => Self::Danger,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
enum RawButtonVariant {
    Primary,
    Secondary,
    Danger,
}

impl From<RawButtonVariant> for UiButtonVariant {
    fn from(value: RawButtonVariant) -> Self {
        match value {
            RawButtonVariant::Primary => Self::Primary,
            RawButtonVariant::Secondary => Self::Secondary,
            RawButtonVariant::Danger => Self::Danger,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct RawNode {
    id: String,
    #[serde(rename = "type")]
    node_type: RawNodeType,
    #[serde(default)]
    label_key: Option<String>,
    #[serde(default)]
    a11y_key: Option<String>,
    #[serde(default)]
    children: Option<Vec<RawNode>>,
    #[serde(default)]
    spacing: Option<RawSpacing>,
    #[serde(default)]
    alignment: Option<RawAlignment>,
    #[serde(default)]
    tone: Option<RawTone>,
    #[serde(default)]
    variant: Option<RawButtonVariant>,
    #[serde(default)]
    disabled: Option<bool>,
    #[serde(default)]
    value: Option<Value>,
    #[serde(default)]
    placeholder_key: Option<String>,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    options: Option<Vec<RawOption>>,
    #[serde(default)]
    empty_key: Option<String>,
    #[serde(default)]
    multiline: Option<bool>,
    #[serde(default)]
    rows: Option<usize>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct RawOption {
    value: String,
    #[serde(default)]
    label_key: Option<String>,
    #[serde(default)]
    text: Option<String>,
}
