use std::cell::{Cell, RefCell};
use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::ops::{Deref, DerefMut};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use app::{
    AppError, AppHandle, ArrangeScope, CanvasDocument, CanvasNode, CanvasNodeData, CanvasPatch,
    CanvasSessionV2, ErrorCode, GenerationKind, MediaNodeKind, NodeId, NodeKey, NodeLayoutHint,
    NodeState, Point, ProjectPatch, ProjectTransaction, SemanticNodeRole, SemanticSnapshot,
    SymbolCategory, SymbolId, SymbolRow, SymbolScope, Target, ViewPatch, WorkspacePath,
};
use gpui_kit::base::{ElementExt as _, TestTextExt as _, h_flex, v_flex};
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Selectable as _;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::{Escape, InputEvent, InputState, Redo, Undo};
use gpui_kit::component::label::Label;
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Sizable, Size, WindowExt as _};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use node_graph::{
    DetailLevel, DropPayload, EdgePresentation, EdgeStyle, GraphConfig, GraphController, GraphData,
    GraphDelta, GraphEdge, GraphEvent, GraphNode, GraphPort, GraphTarget, MiniMap, NodeGraph,
    PortDirection, PortId, PortRef, PortSide, Selection, Viewport,
};
use project_model::{EntityKind, InputRole, SelectorValue};
use rust_i18n::t;
use serde::{Deserialize, Serialize};
use theme::{AppTheme, Category, FocusRingPlacement, SharedAppTheme, TypographyRole};

use crate::canvas::CanvasInsets;
use crate::canvas::candidate_strip::CandidateStrip;
use crate::canvas::nodes::card_layout::{
    AUDIO_MEDIA_ASPECT, CardContent, CardMetrics, CardPlan, CardRowKind, CardTier, detail_level,
    plan_card_for_motion, select_tier, select_tier_for_motion,
};
use crate::canvas::perf::{CanvasPerf, HistoryKind, InteractionKind, ScopedTimer};
use crate::canvas::run_bar::{RunBar, RunBarPhase};
use crate::design::dialog::{
    AppDialog, AppDialogWindowExt as _, DialogActions, DialogSize, DialogVariant,
};
use crate::design::icons::{Concept, concept};
use crate::design::media::cache::{
    DecodeTier, ImageMetadata, ThumbnailCache, ThumbnailPresentation, ThumbnailRequest,
    request_equals,
};
use crate::design::media::card::frame_presentation;
use crate::design::media::extract::ExtractionService;
use crate::design::media::frame::{
    MediaBadge, MediaFit, MediaFrame, MediaItem, MediaSource, MediaState,
};
use crate::design::media::generation::{
    AmbientMotion, GenerationFrame, GenerationStatus, canvas_ambient_allowed,
};
use crate::design::media::playback::{
    PlaybackKind, PlaybackOrigin, PlaybackSource, resolve_source_path, stop_current,
};
use crate::design::media::preview::{
    MediaPreview, open_playback_preview_dialog, preview_dialog_size, preview_display_size,
};
use crate::design::media::viewer::{ViewerOpenResult, ViewerOrigin, visible_origin};
use crate::design::toast::Toast;
use crate::design::{
    AppMenu, AppMenuItem, DropZone, EmptyState, EmptyStateVariant, FloatingToolbar,
    HoldToConfirmButton, IconButton, InputField, SecondTicker, StatusTone, Surface,
    SurfaceVariant, ToolbarSeparator, action_button, typography,
};
use crate::motion::{MotionChannel, transition_asymmetric};
use crate::plugin_ui;
use crate::state::{AppState, AppStateEvent, ErrorCenter, UiPreferences};
use crate::workspace::semantic_inspector::entity_image_prompt;
use crate::workspace::semantic_library::{SemanticLibraryDrag, is_image_path};

const GENERATION_PROMPT_OPEN: &str = "<prompt>";
const GENERATION_PROMPT_CLOSE: &str = "</prompt>";
const CANVAS_THUMBNAIL_BUDGET: usize = 32 << 20;
const MINIMAP_WIDTH: f32 = 168.0;
const MINIMAP_HEIGHT: f32 = 104.0;
const MENU_ESTIMATE_WIDTH: f32 = 220.0;
const MENU_ESTIMATE_HEIGHT: f32 = 200.0;
const ZOOM_STEP_FACTOR: f32 = 1.25;
const SYNCHRONOUS_PROJECTION_MAX_NODES: usize = 24;
const CARD_WIDTH_BUCKET_PX: f32 = 4.0;
const CARD_DEFAULT_WIDTH_REMS: f32 = 16.0;
const LOWER_NEIGHBOR_REVEAL_GAP: f32 = 48.0;
const FULL_DIMMING_FAN_OUT: f32 = 11.0;
const FULL_REFERENCE_DIMMING_FAN_OUT: f32 = 5.0;
const EMPTY_CANVAS_VARIANT: EmptyStateVariant = EmptyStateVariant::Page;
const MEDIA_WAVEFORM_PATTERN: [f32; 15] = [
    0.30, 0.55, 0.85, 0.45, 0.95, 0.65, 0.40, 0.80, 0.60, 1.0, 0.70, 0.45, 0.75, 0.50, 0.35,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ProjectionPurpose {
    Input,
    Prompt,
    Sequence,
}

impl ProjectionPurpose {
    pub fn label_key(self) -> &'static str {
        match self {
            Self::Input => "canvas.semantic.projection.input",
            Self::Prompt => "canvas.semantic.projection.prompt",
            Self::Sequence => "canvas.semantic.projection.sequence",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectionLine {
    source: NodeId,
    target: NodeId,
    purpose: ProjectionPurpose,
    address: String,
    roles: Vec<String>,
    count: usize,
}

impl ProjectionLine {
    pub fn new(
        source: NodeId,
        target: NodeId,
        purpose: ProjectionPurpose,
        address: String,
        roles: Vec<String>,
        count: usize,
    ) -> Self {
        Self {
            source,
            target,
            purpose,
            address,
            roles,
            count,
        }
    }

    pub fn source(&self) -> &NodeId {
        &self.source
    }

    pub fn target(&self) -> &NodeId {
        &self.target
    }

    pub fn purpose(&self) -> ProjectionPurpose {
        self.purpose
    }

    pub fn address(&self) -> &str {
        &self.address
    }

    pub fn roles(&self) -> &[String] {
        &self.roles
    }

    pub fn count(&self) -> usize {
        self.count
    }
}

pub fn projection_edge_id(line: &ProjectionLine) -> String {
    format!(
        "{}:{}:{}:{}",
        line.source().as_str(),
        line.target().as_str(),
        purpose_key(line.purpose()),
        line.address()
    )
}

pub fn line_for_edge<'a>(
    projection: &'a SemanticProjection,
    edge: &str,
) -> Option<&'a ProjectionLine> {
    projection
        .lines()
        .iter()
        .find(|line| projection_edge_id(line) == edge)
}

pub fn projection_edge_hover_label(line: &ProjectionLine) -> String {
    match line.purpose() {
        ProjectionPurpose::Prompt => {
            if line.address().contains("#desc") {
                t!("canvas.semantic.edge.prompt_desc").into_owned()
            } else if line.address().contains("#image") {
                t!("canvas.semantic.edge.prompt_image").into_owned()
            } else {
                t!("canvas.semantic.edge.prompt_asset").into_owned()
            }
        }
        ProjectionPurpose::Input => {
            if line.roles().iter().any(|role| role == "first-frame") {
                t!("canvas.semantic.edge.input_first_frame").into_owned()
            } else if line.roles().iter().any(|role| role == "last-frame") {
                t!("canvas.semantic.edge.input_last_frame").into_owned()
            } else if line.roles().iter().any(|role| role == "reference-image")
                || line.address().contains("#image")
            {
                t!("canvas.semantic.edge.input_reference_image").into_owned()
            } else {
                t!("canvas.semantic.edge.input_asset").into_owned()
            }
        }
        ProjectionPurpose::Sequence => t!("canvas.semantic.edge.label.sequence").into_owned(),
    }
}

fn edge_seconds_text(milliseconds: u64) -> String {
    let seconds = milliseconds / 1000;
    let remainder = milliseconds % 1000;
    if remainder == 0 {
        return format!("{seconds}s");
    }
    let digits = format!("{remainder:03}");
    format!("{seconds}.{}s", digits.trim_end_matches('0'))
}

fn edge_ratio_text(basis_points: u64) -> String {
    let whole = basis_points / 100;
    let remainder = basis_points % 100;
    if remainder == 0 {
        return format!("{whole}%");
    }
    let digits = format!("{remainder:02}");
    format!("{whole}.{}%", digits.trim_end_matches('0'))
}

fn edge_selector_label(selector: SelectorValue) -> Option<String> {
    match selector {
        SelectorValue::First => Some(t!("canvas.semantic.edge.frame.first").into_owned()),
        SelectorValue::Last => Some(t!("canvas.semantic.edge.frame.last").into_owned()),
        SelectorValue::Time(time) => Some(edge_seconds_text(time.get())),
        SelectorValue::Frame(index) => Some(format!("#{}", index.get())),
        SelectorValue::Ratio(ratio) => Some(edge_ratio_text(ratio.get())),
        SelectorValue::Name
        | SelectorValue::Summary
        | SelectorValue::Desc
        | SelectorValue::Image
        | SelectorValue::Output
        | SelectorValue::Unknown => None,
        _ => None,
    }
}

pub fn projection_edge_label(line: &ProjectionLine) -> Option<String> {
    if line.purpose() == ProjectionPurpose::Sequence
        || line.roles().iter().any(|role| role == "sequence")
    {
        return Some(t!("canvas.semantic.edge.label.sequence").into_owned());
    }
    let role = line.roles().iter().find_map(|role| match role.as_str() {
        "first-frame" => Some(SemanticRole::FirstFrame),
        "last-frame" => Some(SemanticRole::LastFrame),
        "reference-video" => Some(SemanticRole::ReferenceVideo),
        _ => None,
    })?;
    let role_label = match role {
        SemanticRole::FirstFrame => t!("canvas.semantic.edge.frame.first").into_owned(),
        SemanticRole::LastFrame => t!("canvas.semantic.edge.frame.last").into_owned(),
        SemanticRole::ReferenceVideo => t!(role.label_key()).into_owned(),
        _ => t!(role.label_key()).into_owned(),
    };
    if role == SemanticRole::ReferenceVideo {
        return Some(role_label);
    }
    let selector = Target::parse(line.address())
        .ok()
        .and_then(|target| target.selector());
    match selector.and_then(edge_selector_label) {
        Some(selector) => Some(format!("{role_label} · {selector}")),
        None => Some(role_label),
    }
}

fn projection_graph_edge(line: &ProjectionLine) -> GraphEdge {
    let mut edge = GraphEdge::default();
    edge.id = node_graph::EdgeId::new(projection_edge_id(line));
    let mut from = PortRef::default();
    from.node = node_graph::NodeId::new(line.source().as_str().to_owned());
    from.port = PortId::new("out");
    let mut to = PortRef::default();
    to.node = node_graph::NodeId::new(line.target().as_str().to_owned());
    to.port = PortId::new(match line.purpose() {
        ProjectionPurpose::Input | ProjectionPurpose::Sequence => "in",
        ProjectionPurpose::Prompt => "prompt",
    });
    edge.from = from;
    edge.to = to;
    edge.style = match line.purpose() {
        ProjectionPurpose::Sequence => EdgeStyle::Dashed,
        ProjectionPurpose::Input | ProjectionPurpose::Prompt => EdgeStyle::Bezier,
    };
    edge.quiet = match line.purpose() {
        ProjectionPurpose::Input => false,
        ProjectionPurpose::Prompt | ProjectionPurpose::Sequence => true,
    };
    edge.label = projection_edge_label(line);
    edge
}

fn edge_dimming(
    purpose: ProjectionPurpose,
    source: Option<&SemanticCard>,
    consumers: usize,
) -> f32 {
    match purpose {
        ProjectionPurpose::Sequence => return 0.0,
        ProjectionPurpose::Input | ProjectionPurpose::Prompt => {}
    }
    let full_dimming = if source.is_some_and(is_reference_source) {
        FULL_REFERENCE_DIMMING_FAN_OUT
    } else {
        FULL_DIMMING_FAN_OUT
    };
    (consumers.saturating_sub(1) as f32 / full_dimming).min(1.0)
}

fn consumer_counts(lines: &[ProjectionLine]) -> HashMap<&NodeId, usize> {
    let mut links = HashSet::with_capacity(lines.len());
    let mut counts = HashMap::new();
    for line in lines {
        let feeds_consumer = match line.purpose() {
            ProjectionPurpose::Input | ProjectionPurpose::Prompt => true,
            ProjectionPurpose::Sequence => false,
        };
        if feeds_consumer && links.insert((line.source(), line.target())) {
            *counts.entry(line.source()).or_insert(0) += 1;
        }
    }
    counts
}

fn is_reference_source(card: &SemanticCard) -> bool {
    match card.card_type() {
        SemanticCardType::Reference | SemanticCardType::Note => card.generation().is_none(),
        SemanticCardType::Media => false,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SemanticCardType {
    Reference,
    Media,
    Note,
}

impl SemanticCardType {
    pub fn label_key(self) -> &'static str {
        match self {
            Self::Reference => "canvas.semantic.card.reference",
            Self::Media => "canvas.semantic.card.media",
            Self::Note => "canvas.semantic.card.note",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SemanticGenerationCategory {
    Image,
    Video,
    Audio,
}

impl SemanticGenerationCategory {
    pub fn label_key(self) -> &'static str {
        match self {
            Self::Image => "canvas.semantic.generation.image",
            Self::Video => "canvas.semantic.generation.video",
            Self::Audio => "canvas.semantic.generation.audio",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GenerationPreview {
    Hidden,
    InProgress,
    Ready,
}

pub fn generation_preview(
    generation: Option<SemanticGenerationCategory>,
    generating: bool,
    has_image_output: bool,
) -> GenerationPreview {
    match generation {
        Some(
            SemanticGenerationCategory::Image
            | SemanticGenerationCategory::Video
            | SemanticGenerationCategory::Audio,
        ) if generating => GenerationPreview::InProgress,
        Some(SemanticGenerationCategory::Image) if has_image_output => GenerationPreview::Ready,
        Some(SemanticGenerationCategory::Video) if has_image_output => GenerationPreview::Ready,
        Some(SemanticGenerationCategory::Image)
        | Some(SemanticGenerationCategory::Video)
        | Some(SemanticGenerationCategory::Audio)
        | None => GenerationPreview::Hidden,
    }
}

#[derive(Clone, Debug)]
struct ActiveGeneration {
    status: GenerationStatus,
    elapsed: Duration,
    progress: Option<f32>,
    stage: Option<SharedString>,
}

impl ActiveGeneration {
    fn status_label(&self) -> SharedString {
        match self.status {
            GenerationStatus::Queued => t!("media.generation.queued").into_owned().into(),
            _ => t!("media.generation.running").into_owned().into(),
        }
    }

    fn detail(&self) -> Option<SharedString> {
        let mut parts = Vec::new();
        if let Some(stage) = self.stage.as_ref().filter(|stage| !stage.is_empty()) {
            parts.push(stage.to_string());
        }
        if self.status == GenerationStatus::Running && !self.elapsed.is_zero() {
            parts.push(crate::format::elapsed(self.elapsed));
        }
        if let Some(progress) = self.progress.filter(|progress| progress.is_finite()) {
            let percent = (progress.clamp(0.0, 1.0) * 100.0).round() as u32;
            parts.push(crate::format::percentage(percent));
        }
        (!parts.is_empty()).then(|| SharedString::from(parts.join(" · ")))
    }

    fn indicator_text(&self) -> SharedString {
        match self.detail() {
            Some(detail) => SharedString::from(format!("{} · {detail}", self.status_label())),
            None => self.status_label(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SemanticCardStatus {
    Neutral,
    Ready,
    Missing,
    Invalid,
}

impl SemanticCardStatus {
    pub fn from_node_state(state: Option<NodeState>) -> Self {
        match state {
            Some(NodeState::MissingOutput) => Self::Missing,
            Some(NodeState::Invalid) => Self::Invalid,
            Some(NodeState::Ready) => Self::Ready,
            _ => Self::Neutral,
        }
    }

    pub fn label_key(self) -> Option<&'static str> {
        match self {
            Self::Neutral => Some("canvas.semantic.status.neutral"),
            Self::Ready => None,
            Self::Missing => Some("canvas.semantic.status.missing"),
            Self::Invalid => Some("canvas.semantic.status.invalid"),
        }
    }

    pub fn tone(self) -> StatusTone {
        match self {
            Self::Neutral => StatusTone::Neutral,
            Self::Ready => StatusTone::Success,
            Self::Missing => StatusTone::Neutral,
            Self::Invalid => StatusTone::Danger,
        }
    }
}

#[derive(Clone, Debug)]
pub struct SemanticCard {
    data: Arc<SemanticCardData>,
    fingerprint: OnceLock<u64>,
}

impl PartialEq for SemanticCard {
    fn eq(&self, other: &Self) -> bool {
        self.data == other.data
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SemanticCardData {
    id: NodeId,
    card_type: SemanticCardType,
    title: SharedString,
    address: Option<String>,
    variant: Option<String>,
    status: SemanticCardStatus,
    locked: bool,
    stale: bool,
    generation: Option<SemanticGenerationCategory>,
    entity_kind: Option<EntityKind>,
    symbol_category: Option<SymbolCategory>,
    output: Option<String>,
    output_revision: u64,
    media_kind: Option<MediaNodeKind>,
    media_empty: bool,
    thumbnail: Option<String>,
    derived: bool,
    local_title_card: bool,
    local_preview_seconds: f64,
    local_preview_signature: u64,
    local_preview: Option<PathBuf>,
    position: Point,
    size: Option<node_graph::Size>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CanvasMediaNode {
    node: String,
    address: String,
    path: WorkspacePath,
    title: String,
    filename: String,
    media_type: project_model::MediaType,
}

impl CanvasMediaNode {
    pub fn node(&self) -> &str {
        &self.node
    }

    pub fn address(&self) -> &str {
        &self.address
    }

    pub fn path(&self) -> &WorkspacePath {
        &self.path
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn filename(&self) -> &str {
        &self.filename
    }

    pub fn media_type(&self) -> project_model::MediaType {
        self.media_type
    }

    #[cfg(test)]
    pub(crate) fn for_test(
        node: &str,
        address: &str,
        path: &str,
        title: &str,
        filename: &str,
        media_type: project_model::MediaType,
    ) -> Self {
        Self {
            node: node.to_owned(),
            address: address.to_owned(),
            path: WorkspacePath::parse(path).expect("media path"),
            title: title.to_owned(),
            filename: filename.to_owned(),
            media_type,
        }
    }
}

impl Deref for SemanticCard {
    type Target = SemanticCardData;

    fn deref(&self) -> &Self::Target {
        &self.data
    }
}

impl DerefMut for SemanticCard {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.fingerprint = OnceLock::new();
        Arc::make_mut(&mut self.data)
    }
}

impl SemanticCard {
    fn new(data: SemanticCardData) -> Self {
        Self {
            data: Arc::new(data),
            fingerprint: OnceLock::new(),
        }
    }

    fn fingerprint(&self) -> u64 {
        *self.fingerprint.get_or_init(|| card_fingerprint(self))
    }

    pub fn id(&self) -> &NodeId {
        &self.id
    }

    pub fn card_type(&self) -> SemanticCardType {
        self.card_type
    }

    pub fn title(&self) -> &SharedString {
        &self.title
    }

    pub fn address(&self) -> Option<&str> {
        self.address.as_deref()
    }

    pub fn variant(&self) -> Option<&str> {
        self.variant.as_deref()
    }

    pub fn status(&self) -> SemanticCardStatus {
        self.status
    }

    pub fn locked(&self) -> bool {
        self.locked
    }

    pub fn stale(&self) -> bool {
        self.stale
    }

    pub fn generation(&self) -> Option<SemanticGenerationCategory> {
        self.generation
    }

    pub fn entity_kind(&self) -> Option<EntityKind> {
        self.entity_kind
    }

    pub fn symbol_category(&self) -> Option<SymbolCategory> {
        self.symbol_category
    }

    pub fn thumbnail(&self) -> Option<&str> {
        self.thumbnail.as_deref()
    }

    pub fn derived(&self) -> bool {
        self.derived
    }

    pub fn local_title_card(&self) -> bool {
        self.local_title_card
    }

    fn local_preview_seconds(&self) -> f64 {
        self.local_preview_seconds
    }

    fn local_preview_signature(&self) -> u64 {
        self.local_preview_signature
    }

    fn local_preview(&self) -> Option<&Path> {
        self.local_preview.as_deref()
    }

    pub fn output(&self) -> Option<&str> {
        self.output.as_deref()
    }

    pub fn output_revision(&self) -> u64 {
        self.output_revision
    }

    pub fn media_kind(&self) -> Option<MediaNodeKind> {
        self.media_kind
    }

    pub fn media_empty(&self) -> bool {
        self.media_empty
    }

    pub fn position(&self) -> Point {
        self.position
    }

    pub fn size(&self) -> Option<node_graph::Size> {
        self.size
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SemanticProjection {
    cards: Vec<SemanticCard>,
    index: HashMap<NodeId, usize>,
    lines: Vec<ProjectionLine>,
    unresolved: Vec<String>,
}

impl SemanticProjection {
    pub fn cards(&self) -> &[SemanticCard] {
        &self.cards
    }

    pub fn lines(&self) -> &[ProjectionLine] {
        &self.lines
    }

    pub fn unresolved(&self) -> &[String] {
        &self.unresolved
    }

    pub fn card(&self, id: &NodeId) -> Option<&SemanticCard> {
        let index = self.index.get(id)?;
        self.cards.get(*index)
    }
}

fn locate_card<'a>(cards: &'a [SemanticCard], address: &str) -> Option<&'a SemanticCard> {
    if let Some(card) = cards.iter().find(|card| card.address() == Some(address)) {
        return Some(card);
    }
    let root = Target::parse(address).ok()?.root()?.clone();
    if let Some(card) = cards.iter().find(|card| {
        card.address()
            .and_then(|address| Target::parse(address).ok())
            .is_some_and(|target| target.root() == Some(&root) && target.members().is_empty())
    }) {
        return Some(card);
    }
    cards.iter().find(|card| {
        card.address()
            .and_then(|address| Target::parse(address).ok())
            .is_some_and(|target| target.root() == Some(&root))
    })
}

struct MountedReference {
    node: NodeId,
    address: String,
    root: Option<SymbolId>,
    category: Option<SymbolCategory>,
    file: Option<String>,
    media_path: Option<String>,
}

const RAIL_NODE_PREFIX: &str = "rail:";
const RAIL_CARD_WIDTH: f64 = 280.0;
const RAIL_CARD_HEIGHT: f64 = 280.0;
const RAIL_ITEM_GAP: f64 = 96.0;
const RAIL_COLUMN_GAP: f64 = 160.0;

pub fn rail_node_id(address: &str) -> String {
    format!("{RAIL_NODE_PREFIX}{}", address.replace('/', "~"))
}

fn document_scope(document: &CanvasDocument) -> SymbolScope {
    SymbolId::parse(document.id())
        .map(SymbolScope::Canvas)
        .unwrap_or(SymbolScope::Global)
}

fn canvas_card_size(size: Option<app::Size>) -> Option<node_graph::Size> {
    size.map(|size| node_graph::Size::new(size.width() as f32, size.height() as f32))
}

fn generation_card(
    row: &SymbolRow,
    snapshot: &SemanticSnapshot,
    position: Point,
    size: Option<node_graph::Size>,
) -> SemanticCard {
    let key = NodeKey::new(row.scope().clone(), row.root().clone());
    let generation = generation_category(snapshot, row);
    let status = if generation.is_some() {
        SemanticCardStatus::from_node_state(snapshot.core().node_state_in(&key))
    } else {
        SemanticCardStatus::Neutral
    };
    let output = snapshot
        .core()
        .output_media_in(&key)
        .map(|(path, _)| path.to_owned());
    let local_title_card = row.generation_params().is_some_and(|params| {
        params.provider().is_some_and(|provider| provider.trim() == "openflow-local")
            && params.model().is_some_and(|model| model.trim() == "title-card")
    });
    let local_preview_seconds = if local_title_card {
        let duration = row
            .generation_params()
            .and_then(|params| params.get("duration"))
            .and_then(|value| value.trim().parse::<f64>().ok())
            .filter(|value| value.is_finite() && *value > 0.0)
            .unwrap_or(5.0);
        (duration / 2.0).min(1.0)
    } else {
        1.0
    };
    let local_preview_signature = if local_title_card {
        let mut hasher = DefaultHasher::new();
        snapshot.text(row.file()).unwrap_or_default().hash(&mut hasher);
        hasher.finish()
    } else {
        0
    };
    SemanticCard::new(SemanticCardData {
        id: NodeId::parse(row.root().as_str()).unwrap_or_default(),
        card_type: SemanticCardType::Reference,
        title: SharedString::from(row.display_name().to_owned()),
        address: Some(row.address().to_owned()),
        variant: None,
        status,
        locked: row.generation_locked(),
        stale: false,
        generation,
        entity_kind: None,
        symbol_category: Some(row.category()),
        output,
        output_revision: 0,
        media_kind: None,
        media_empty: false,
        thumbnail: None,
        derived: false,
        local_title_card,
        local_preview_seconds,
        local_preview_signature,
        local_preview: None,
        position,
        size,
    })
}

pub fn project_semantic_canvas(
    document: &CanvasDocument,
    snapshot: &SemanticSnapshot,
) -> SemanticProjection {
    let scope = document_scope(document);
    let mut stored_cards = Vec::new();
    let mut mounts = Vec::new();
    let mut generation_rows: Vec<&SymbolRow> = snapshot
        .core()
        .rows_in_scope(&scope)
        .filter(|row| row.category() == SymbolCategory::GenerationNode && row.members().is_empty())
        .collect();
    generation_rows.sort_by(|left, right| left.root().as_str().cmp(right.root().as_str()));
    let mut rows_by_id: HashMap<NodeId, &SymbolRow> = HashMap::with_capacity(generation_rows.len());
    for row in &generation_rows {
        if let Ok(id) = NodeId::parse(row.root().as_str()) {
            rows_by_id.insert(id, row);
        }
    }
    let mut existing: Vec<(Point, Option<app::Size>)> = Vec::new();
    let mut seen_generation = HashSet::new();
    for layout in document.layouts() {
        let Some(row) = rows_by_id.get(layout.id()) else {
            continue;
        };
        let position = layout.position();
        let card = generation_card(row, snapshot, position, canvas_card_size(layout.size()));
        mounts.push(MountedReference {
            node: card.id().clone(),
            address: row.address().to_owned(),
            root: Some(row.root().clone()),
            category: Some(row.category()),
            file: Some(row.file().to_owned()),
            media_path: None,
        });
        existing.push((position, layout.size()));
        seen_generation.insert(layout.id().clone());
        stored_cards.push(card);
    }
    for node in document.nodes() {
        let card = card_for_node(node, snapshot, &scope, node.position());
        if let CanvasNodeData::Media(media) = node.data()
            && !media.is_empty()
        {
            mounts.push(MountedReference {
                node: node.id().clone(),
                address: Target::media(media.src()).as_str().to_owned(),
                root: None,
                category: None,
                file: None,
                media_path: Some(normalize_media_path(media.src()).to_owned()),
            });
        }
        existing.push((node.position(), node.size()));
        stored_cards.push(card);
    }
    let missing_ids: Vec<NodeId> = rows_by_id
        .keys()
        .filter(|id| !seen_generation.contains(*id))
        .cloned()
        .collect();
    let placed = app::auto_place_canvas_cards(&existing, &missing_ids);
    for (id, position) in placed {
        let Some(row) = rows_by_id.get(&id) else {
            continue;
        };
        let card = generation_card(row, snapshot, position, None);
        mounts.push(MountedReference {
            node: id.clone(),
            address: row.address().to_owned(),
            root: Some(row.root().clone()),
            category: Some(row.category()),
            file: Some(row.file().to_owned()),
            media_path: None,
        });
        stored_cards.push(card);
    }
    let rail_cards = derive_rail_cards(snapshot, &scope, &stored_cards);
    for card in &rail_cards {
        let row = card
            .address()
            .and_then(|address| snapshot.resolve_row_in_scope(&scope, address));
        mounts.push(MountedReference {
            node: card.id().clone(),
            address: card.address().map(str::to_owned).unwrap_or_default(),
            root: row.map(|row| row.root().clone()),
            category: row.map(SymbolRow::category),
            file: row.map(|row| row.file().to_owned()),
            media_path: None,
        });
    }
    let mut projection = SemanticProjection::default();
    let mut cards = rail_cards;
    cards.extend(stored_cards);
    for card in cards {
        projection
            .index
            .entry(card.id().clone())
            .or_insert(projection.cards.len());
        projection.cards.push(card);
    }
    projection.lines = project_lines(&mounts, &scope, snapshot);
    projection.unresolved = mounts
        .iter()
        .filter(|mount| mount.category.is_none() && mount.media_path.is_none())
        .map(|mount| mount.address.clone())
        .collect();
    projection
}

fn derive_rail_cards(
    snapshot: &SemanticSnapshot,
    scope: &SymbolScope,
    stored_cards: &[SemanticCard],
) -> Vec<SemanticCard> {
    let Some(anchor) = stored_cards.first() else {
        return Vec::new();
    };
    let mut consumers: Vec<(usize, &SemanticCard)> = stored_cards
        .iter()
        .enumerate()
        .filter(|(_, card)| card.generation().is_some())
        .collect();
    consumers.sort_by(|(left_index, left), (right_index, right)| {
        left.position()
            .y()
            .total_cmp(&right.position().y())
            .then_with(|| left.position().x().total_cmp(&right.position().x()))
            .then_with(|| left_index.cmp(right_index))
    });
    let core = snapshot.core();
    let mut entries: BTreeMap<String, (SemanticCard, Vec<(usize, f64)>)> = BTreeMap::new();
    let mut row_tops: Vec<f64> = Vec::new();
    for (_, consumer) in consumers {
        let top = consumer.position().y();
        if row_tops.last() != Some(&top) {
            row_tops.push(top);
        }
        let user = (row_tops.len() - 1, top);
        let Some(address) = consumer.address() else {
            continue;
        };
        let Some(row) = snapshot.resolve_row_in_scope(scope, address) else {
            continue;
        };
        if row.category() != SymbolCategory::GenerationNode {
            continue;
        }
        for target in core.file_reference_targets(row.file()) {
            let Ok(resolved) = project_model::resolve_in_scope(core, row.scope(), target) else {
                continue;
            };
            if !resolved.scope().is_global() {
                continue;
            }
            let Some(address) = rail_address_for_resolved(&resolved) else {
                continue;
            };
            if let Some((_, users)) = entries.get_mut(&address) {
                if users.last() != Some(&user) {
                    users.push(user);
                }
                continue;
            }
            let Some(row) = snapshot.resolve_row_in_scope(scope, &address) else {
                continue;
            };
            let Some(card) = rail_card(snapshot, &address, row, anchor.position()) else {
                continue;
            };
            entries.insert(address, (card, vec![user]));
        }
    }
    let mut ordered: Vec<(SemanticNodeRole, usize, f64, SemanticCard)> = entries
        .into_values()
        .filter_map(|(card, users)| {
            let (row, top) = *users.get(users.len().saturating_sub(1) / 2)?;
            Some((semantic_card_role(&card, Some(snapshot)), row, top, card))
        })
        .collect();
    ordered.sort_by(|left, right| {
        left.0
            .cmp(&right.0)
            .then_with(|| left.1.cmp(&right.1))
            .then_with(|| {
                app::natural_compare(
                    &left.3.title().to_string().to_lowercase(),
                    &right.3.title().to_string().to_lowercase(),
                )
            })
            .then_with(|| left.3.address().cmp(&right.3.address()))
    });
    let rows: Vec<app::RowCard> = ordered
        .iter()
        .map(|(_, row, top, _)| app::RowCard::new(*row, *top, RAIL_CARD_HEIGHT))
        .collect();
    let mut cards: Vec<SemanticCard> = ordered.into_iter().map(|(_, _, _, card)| card).collect();
    position_rail_cards(stored_cards, &rows, &mut cards);
    cards
}

fn rail_address_for_resolved(resolved: &app::ResolvedTarget) -> Option<String> {
    if resolved.target().media_path().is_some() {
        return None;
    }
    match resolved.category() {
        SymbolCategory::Entity | SymbolCategory::Variant => Some(resolved.address().to_owned()),
        SymbolCategory::Media => {
            let root = resolved.target().root()?;
            let variant = resolved.target().members().first()?;
            if variant.is_base_variant() {
                Some(root.as_str().to_owned())
            } else {
                Some(format!("{}/{}", root.as_str(), variant.as_str()))
            }
        }
        SymbolCategory::Project
        | SymbolCategory::Document
        | SymbolCategory::Section
        | SymbolCategory::GenerationNode
        | SymbolCategory::TimeMarker => None,
        _ => None,
    }
}

fn rail_card(
    snapshot: &SemanticSnapshot,
    address: &str,
    row: &SymbolRow,
    position: Point,
) -> Option<SemanticCard> {
    let id = NodeId::parse(&rail_node_id(address)).ok()?;
    Some(SemanticCard::new(SemanticCardData {
        id,
        card_type: SemanticCardType::Reference,
        title: SharedString::from(row.display_name().to_owned()),
        address: Some(address.to_owned()),
        variant: None,
        status: SemanticCardStatus::Neutral,
        locked: false,
        stale: false,
        generation: None,
        entity_kind: row.entity_kind(),
        symbol_category: Some(row.category()),
        output: None,
        output_revision: 0,
        media_kind: None,
        media_empty: false,
        thumbnail: entity_thumbnail_source(snapshot, row),
        derived: true,
        local_title_card: false,
        local_preview_seconds: 1.0,
        local_preview_signature: 0,
        local_preview: None,
        position,
        size: None,
    }))
}

fn entity_thumbnail_source(snapshot: &SemanticSnapshot, row: &SymbolRow) -> Option<String> {
    if !matches!(
        row.category(),
        SymbolCategory::Entity | SymbolCategory::Variant
    ) {
        return None;
    }
    if let (Some(source), Some(media_type)) = (row.media_source(), row.media_type())
        && media_type.is_image()
    {
        return Some(source.to_owned());
    }
    let variant = if row.category() == SymbolCategory::Variant {
        row.members().first()
    } else {
        None
    };
    let mut candidates: Vec<&SymbolRow> = snapshot
        .symbols()
        .filter(|candidate| {
            candidate.category() == SymbolCategory::Media
                && candidate.root() == row.root()
                && candidate
                    .media_type()
                    .is_some_and(|media_type| media_type.is_image())
                && variant.is_none_or(|variant| candidate.members().first() == Some(variant))
                && candidate.media_source().is_some()
        })
        .collect();
    candidates.sort_by(|left, right| {
        let left_default = left
            .members()
            .first()
            .is_some_and(SymbolId::is_base_variant);
        let right_default = right
            .members()
            .first()
            .is_some_and(SymbolId::is_base_variant);
        right_default
            .cmp(&left_default)
            .then_with(|| left.definition().start.cmp(&right.definition().start))
    });
    candidates
        .first()
        .and_then(|candidate| candidate.media_source().map(str::to_owned))
}

fn position_rail_cards(
    stored_cards: &[SemanticCard],
    rows: &[app::RowCard],
    rail_cards: &mut [SemanticCard],
) {
    let Some(min_x) = stored_cards
        .iter()
        .map(|card| card.position().x())
        .reduce(f64::min)
    else {
        return;
    };
    let mut x = min_x - RAIL_CARD_WIDTH - RAIL_COLUMN_GAP;
    for column in app::stack_in_columns(rows, RAIL_ITEM_GAP).into_iter().rev() {
        for (index, y) in column {
            if let Some(card) = rail_cards.get_mut(index)
                && let Ok(position) = Point::new(x, y)
            {
                card.position = position;
            }
        }
        x -= RAIL_CARD_WIDTH + RAIL_ITEM_GAP;
    }
}

fn card_size(node: &CanvasNode) -> Option<node_graph::Size> {
    canvas_card_size(node.size())
}

fn card_for_node(
    node: &CanvasNode,
    _snapshot: &SemanticSnapshot,
    _scope: &SymbolScope,
    position: Point,
) -> SemanticCard {
    match node.data() {
        CanvasNodeData::Media(media) => {
            let media_kind = media.inferred_kind();
            let media_empty = media.is_empty();
            let title = media.label().map(str::to_owned).unwrap_or_else(|| {
                if media_empty {
                    t!(media_kind_create_key(media_kind)).into_owned()
                } else {
                    media_file_name(media.src())
                }
            });
            SemanticCard::new(SemanticCardData {
                id: node.id().clone(),
                card_type: SemanticCardType::Media,
                title: SharedString::from(title),
                address: (!media_empty).then(|| Target::media(media.src()).as_str().to_owned()),
                variant: None,
                status: SemanticCardStatus::Neutral,
                locked: false,
                stale: false,
                generation: None,
                entity_kind: None,
                symbol_category: None,
                output: None,
                output_revision: 0,
                media_kind: Some(media_kind),
                media_empty,
                thumbnail: None,
                derived: false,
                local_title_card: false,
                local_preview_seconds: 1.0,
                local_preview_signature: 0,
                local_preview: None,
                position,
                size: card_size(node),
            })
        }
        CanvasNodeData::Note(note) => SemanticCard::new(SemanticCardData {
            id: node.id().clone(),
            card_type: SemanticCardType::Note,
            title: SharedString::from(note_title(note.text())),
            address: None,
            variant: None,
            status: SemanticCardStatus::Neutral,
            locked: false,
            stale: false,
            generation: None,
            entity_kind: None,
            symbol_category: None,
            output: None,
            output_revision: 0,
            media_kind: None,
            media_empty: false,
            thumbnail: None,
            derived: false,
            local_title_card: false,
            local_preview_seconds: 1.0,
            local_preview_signature: 0,
            local_preview: None,
            position,
            size: card_size(node),
        }),
        _ => SemanticCard::new(SemanticCardData {
            id: node.id().clone(),
            card_type: SemanticCardType::Note,
            title: SharedString::from(node.id().as_str().to_owned()),
            address: None,
            variant: None,
            status: SemanticCardStatus::Neutral,
            locked: false,
            stale: false,
            generation: None,
            entity_kind: None,
            symbol_category: None,
            output: None,
            output_revision: 0,
            media_kind: None,
            media_empty: false,
            thumbnail: None,
            derived: false,
            local_title_card: false,
            local_preview_seconds: 1.0,
            local_preview_signature: 0,
            local_preview: None,
            position,
            size: card_size(node),
        }),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConnectionTarget {
    consumer: NodeId,
    address: String,
    purpose: ProjectionPurpose,
}

impl ConnectionTarget {
    pub fn consumer(&self) -> &NodeId {
        &self.consumer
    }

    pub fn address(&self) -> &str {
        &self.address
    }

    pub fn purpose(&self) -> ProjectionPurpose {
        self.purpose
    }
}

pub fn connection_target(
    projection: &SemanticProjection,
    from: &PortRef,
    to: &PortRef,
) -> Option<ConnectionTarget> {
    let source = projection.card(&NodeId::parse(from.node.as_str()).ok()?)?;
    let consumer = projection.card(&NodeId::parse(to.node.as_str()).ok()?)?;
    consumer.generation()?;
    let address = source.address()?.to_owned();
    let purpose = match to.port.as_str() {
        "in" => ProjectionPurpose::Input,
        "prompt" => ProjectionPurpose::Prompt,
        _ => return None,
    };
    Some(ConnectionTarget {
        consumer: consumer.id().clone(),
        address,
        purpose,
    })
}

fn project_lines(
    mounts: &[MountedReference],
    scope: &SymbolScope,
    snapshot: &SemanticSnapshot,
) -> Vec<ProjectionLine> {
    let consumers: HashMap<&str, &MountedReference> = mounts
        .iter()
        .filter(|mount| mount.category == Some(SymbolCategory::GenerationNode))
        .filter_map(|mount| mount.file.as_deref().map(|file| (file, mount)))
        .collect();
    if consumers.is_empty() {
        return Vec::new();
    }
    let mounted_roots: BTreeSet<&SymbolId> = mounts
        .iter()
        .filter_map(|mount| mount.root.as_ref())
        .collect();
    let mut targets = Vec::new();
    let mut seen = BTreeSet::new();
    for row in snapshot.symbols() {
        if !mounted_roots.contains(row.root()) {
            continue;
        }
        let target = Target::symbol(row.root().clone(), row.members().to_vec());
        if seen.insert(target.as_str().to_owned()) {
            targets.push(target);
        }
    }
    for mount in mounts {
        if let Some(path) = mount.media_path.as_ref() {
            let target = Target::media(path.clone());
            if seen.insert(target.as_str().to_owned()) {
                targets.push(target);
            }
        }
    }
    let mut lines: BTreeMap<(String, NodeId, NodeId, ProjectionPurpose), ProjectionLine> =
        BTreeMap::new();
    let mut seen_usages = BTreeSet::new();
    for target in &targets {
        for usage in snapshot.core().references_in(scope, target) {
            let Some(consumer) = consumers.get(usage.path()).copied() else {
                continue;
            };
            if !seen_usages.insert((
                usage.path().to_owned(),
                (usage.range().start, usage.range().end),
                usage.target().as_str().to_owned(),
                consumer.node.clone(),
            )) {
                continue;
            }
            let purpose = match usage.role() {
                Some("sequence") => ProjectionPurpose::Sequence,
                Some(_) => ProjectionPurpose::Input,
                None => ProjectionPurpose::Prompt,
            };
            let Some(source) = select_source(mounts, usage.target()) else {
                continue;
            };
            let key = usage.target().as_str().to_owned();
            let entry = lines
                .entry((
                    key.clone(),
                    source.node.clone(),
                    consumer.node.clone(),
                    purpose,
                ))
                .or_insert_with(|| ProjectionLine {
                    source: source.node.clone(),
                    target: consumer.node.clone(),
                    purpose,
                    address: key,
                    roles: Vec::new(),
                    count: 0,
                });
            entry.count += 1;
            if let Some(role) = usage.role()
                && !entry.roles.iter().any(|existing| existing == role)
            {
                entry.roles.push(role.to_owned());
            }
        }
    }
    lines.into_values().collect()
}

fn select_source<'a>(
    mounts: &'a [MountedReference],
    target: &Target,
) -> Option<&'a MountedReference> {
    let mut candidates: Vec<&MountedReference> = mounts
        .iter()
        .filter(|mount| match (target.root(), mount.root.as_ref()) {
            (Some(root), Some(mount_root)) => root == mount_root,
            (None, None) => target
                .media_path()
                .zip(mount.media_path.as_deref())
                .is_some_and(|(path, mount_path)| normalize_media_path(path) == mount_path),
            (Some(_), None) | (None, Some(_)) => false,
        })
        .collect();
    candidates.sort_by(|left, right| {
        let left_exact = left.address == target.as_str();
        let right_exact = right.address == target.as_str();
        right_exact
            .cmp(&left_exact)
            .then_with(|| left.node.as_str().cmp(right.node.as_str()))
    });
    candidates.first().copied()
}

fn normalize_media_path(path: &str) -> &str {
    path.strip_prefix("media/").unwrap_or(path)
}

fn document_order(document: &CanvasDocument, nodes: &[NodeId]) -> Vec<NodeId> {
    let wanted = nodes.iter().cloned().collect::<HashSet<_>>();
    let mut ordered = document
        .layouts()
        .iter()
        .filter(|entry| wanted.contains(entry.id()))
        .map(|entry| entry.id().clone())
        .collect::<Vec<_>>();
    ordered.extend(
        document
            .nodes()
            .iter()
            .filter(|node| wanted.contains(node.id()))
            .map(|node| node.id().clone()),
    );
    for node in nodes {
        if !ordered.contains(node) {
            ordered.push(node.clone());
        }
    }
    ordered
}

fn canvas_after_patches(
    document: &CanvasDocument,
    patches: &[ViewPatch],
) -> Option<CanvasDocument> {
    let mut session = CanvasSessionV2::open(document.clone());
    let patch = CanvasPatch::new(session.content_revision()).with_patches(patches.to_vec());
    if let Err(error) = session.apply(patch) {
        logging::debug!(reason = ?error, "canvas local edit patch failed");
        return None;
    }
    Some(session.document().clone())
}

fn unplaced_card_patches(placements: &[ViewPatch], moves: &[ViewPatch]) -> Vec<ViewPatch> {
    let moved: HashSet<&NodeId> = moves
        .iter()
        .filter_map(|patch| match patch {
            ViewPatch::MoveNode { node, .. } => Some(node),
            _ => None,
        })
        .collect();
    placements
        .iter()
        .filter_map(|patch| match patch {
            ViewPatch::SetLayout { layout } if !moved.contains(layout.id()) => {
                Some(ViewPatch::MoveNode {
                    node: layout.id().clone(),
                    position: layout.position(),
                })
            }
            _ => None,
        })
        .collect()
}

fn is_move_patch(patch: &ViewPatch) -> bool {
    matches!(patch, ViewPatch::MoveNode { .. })
}

fn is_canvas_revision_conflict(error: &AppError) -> bool {
    matches!(
        error.code().as_str(),
        "project_model.revision_conflict" | "workspace.revision_conflict"
    )
}

fn receipt_has_new_nodes(
    receipt: &app::SemanticCanvasReceipt,
    input_nodes: &HashSet<NodeId>,
) -> bool {
    receipt.rebased()
        && receipt
            .latest_node_ids()
            .iter()
            .any(|node| !input_nodes.contains(node))
}

fn coalesce_move_patches(patches: &mut Vec<ViewPatch>) {
    let mut coalesced = Vec::with_capacity(patches.len());
    let mut move_indices = HashMap::new();
    for patch in patches.drain(..) {
        if let ViewPatch::MoveNode { node, position } = &patch {
            if let Some(&index) = move_indices.get(node) {
                if let Some(ViewPatch::MoveNode {
                    position: existing, ..
                }) = coalesced.get_mut(index)
                {
                    *existing = *position;
                    continue;
                }
            } else {
                move_indices.insert(node.clone(), coalesced.len());
            }
        }
        coalesced.push(patch);
    }
    *patches = coalesced;
}

fn selection_roots(projection: &SemanticProjection, selection: &Selection) -> Vec<NodeId> {
    let mut roots = Vec::new();
    let mut seen = HashSet::new();
    for id in selection.nodes() {
        let Ok(node_id) = NodeId::parse(id.as_str()) else {
            continue;
        };
        if projection.card(&node_id).is_none_or(SemanticCard::derived)
            || !seen.insert(node_id.clone())
        {
            continue;
        }
        roots.push(node_id);
    }
    roots
}

fn arrange_selection_with(
    panel: &WeakEntity<SemanticCanvasPanel>,
    scope: fn(Vec<NodeId>) -> ArrangeScope,
    window: &mut Window,
    cx: &mut App,
) {
    if let Some(panel) = panel.upgrade() {
        panel.update(cx, |panel, cx| {
            let roots = panel
                .selection
                .nodes()
                .iter()
                .filter_map(|id| NodeId::parse(id.as_str()).ok())
                .filter(|id| {
                    panel
                        .projection
                        .card(id)
                        .is_some_and(|card| !card.derived())
                })
                .collect();
            panel.arrange_canvas(Some(scope(roots)), Some(window), cx);
        });
    }
}

fn semantic_card_role(
    card: &SemanticCard,
    snapshot: Option<&SemanticSnapshot>,
) -> SemanticNodeRole {
    match card.card_type() {
        SemanticCardType::Media => match card.media_kind() {
            Some(MediaNodeKind::Audio) => SemanticNodeRole::MediaAudio,
            Some(MediaNodeKind::Image | MediaNodeKind::Video) | None => SemanticNodeRole::Media,
        },
        SemanticCardType::Note => SemanticNodeRole::Note,
        SemanticCardType::Reference => {
            if let Some(generation) = card.generation() {
                return match generation {
                    SemanticGenerationCategory::Image => SemanticNodeRole::GenerationImage,
                    SemanticGenerationCategory::Video => SemanticNodeRole::GenerationVideo,
                    SemanticGenerationCategory::Audio => SemanticNodeRole::GenerationAudio,
                };
            }
            if let Some(kind) = card.entity_kind() {
                return match kind {
                    EntityKind::Character => SemanticNodeRole::Character,
                    EntityKind::Location => SemanticNodeRole::Location,
                    EntityKind::Prop => SemanticNodeRole::Prop,
                    EntityKind::Style => SemanticNodeRole::Style,
                    EntityKind::Voice => SemanticNodeRole::Voice,
                    EntityKind::Other => SemanticNodeRole::EntityOther,
                    _ => SemanticNodeRole::EntityOther,
                };
            }
            match snapshot
                .zip(card.address())
                .and_then(|(snapshot, address)| snapshot.resolve_row(address))
                .map(SymbolRow::category)
            {
                Some(SymbolCategory::Document)
                | Some(SymbolCategory::Section)
                | Some(SymbolCategory::TimeMarker) => SemanticNodeRole::Document,
                _ => SemanticNodeRole::Other,
            }
        }
    }
}

fn inspector_target(card: &SemanticCard) -> Option<SemanticInspectorTarget> {
    match card.card_type() {
        SemanticCardType::Reference => card
            .address()
            .map(|address| SemanticInspectorTarget::Address(address.to_owned())),
        SemanticCardType::Media => {
            let (path, _) = media_preview_path(card.address()?)?;
            Some(SemanticInspectorTarget::Media {
                node: card.id().as_str().to_owned(),
                title: card.title().to_string(),
                path: path.as_str().to_owned(),
            })
        }
        SemanticCardType::Note => None,
    }
}

pub(crate) fn media_preview_path(address: &str) -> Option<(WorkspacePath, String)> {
    let target = Target::parse(address).ok()?;
    let media_path = target.media_path()?.to_owned();
    let path = if media_path.starts_with("media/") {
        media_path.clone()
    } else {
        format!("media/{media_path}")
    };
    let path = WorkspacePath::parse(&path).ok()?;
    Some((path, media_path))
}

fn canvas_media_item(address: &str) -> Option<MediaItem> {
    let (path, media_path) = media_preview_path(address)?;
    let label = media_path.rsplit('/').next().unwrap_or(&media_path);
    Some(MediaItem::new(
        ElementId::Name(format!("canvas-media-{address}").into()),
        label.to_owned(),
        media_asset_type(&media_path),
        MediaSource::ProjectFile(path),
    ))
}

fn card_thumbnail_item(card: &SemanticCard) -> Option<MediaItem> {
    let path = WorkspacePath::parse(card.thumbnail()?).ok()?;
    let label = path
        .as_str()
        .rsplit('/')
        .next()
        .unwrap_or_else(|| path.as_str());
    Some(MediaItem::new(
        ElementId::Name(format!("canvas-card-thumbnail-{}", card.id().as_str()).into()),
        label.to_owned(),
        app::AssetType::Image,
        MediaSource::ProjectFile(path),
    ))
}

fn image_item_aspect(item: &MediaItem, cache: &ThumbnailCache) -> Option<f32> {
    if item.asset_type() != app::AssetType::Image {
        return None;
    }
    let probe = ThumbnailRequest::new(
        item.clone(),
        gpui_kit::size(px(1.0), px(1.0)),
        1.0,
        MediaFit::Contain,
        DecodeTier::Thumbnail,
    );
    cache
        .presentation(&probe)
        .image_metadata()
        .and_then(ImageMetadata::oriented_size)
        .and_then(|size| {
            let width = f32::from(size.width);
            let height = f32::from(size.height);
            (width > 0.0 && height > 0.0).then(|| (width / height).clamp(3.0 / 4.0, 16.0 / 9.0))
        })
}

fn plain_image_aspect(card: &SemanticCard, cache: &ThumbnailCache) -> Option<f32> {
    if card.card_type() != SemanticCardType::Media
        || card.media_kind() != Some(MediaNodeKind::Image)
        || card.media_empty()
    {
        return None;
    }
    let item = card.address().and_then(canvas_media_item)?;
    image_item_aspect(&item, cache)
}

fn card_aspect_follows_decode(card: &SemanticCard) -> bool {
    match card.card_type() {
        SemanticCardType::Media => {
            card.media_kind() == Some(MediaNodeKind::Image) && !card.media_empty()
        }
        SemanticCardType::Reference | SemanticCardType::Note => {
            card.generation() == Some(SemanticGenerationCategory::Image) && card.output().is_some()
        }
    }
}

fn card_thumbnail_aspect(card: &SemanticCard, cache: &ThumbnailCache) -> Option<f32> {
    if card.card_type() == SemanticCardType::Media {
        return if card.media_kind() == Some(MediaNodeKind::Audio) {
            Some(AUDIO_MEDIA_ASPECT)
        } else {
            plain_image_aspect(card, cache)
        };
    }
    if card.generation() == Some(SemanticGenerationCategory::Image)
        && let Some(item) = card_output_media_item(card)
    {
        return image_item_aspect(&item, cache);
    }
    None
}

fn card_output_media_item(card: &SemanticCard) -> Option<MediaItem> {
    let output = card.output()?;
    Some(canvas_media_item(Target::media(output).as_str())?.revision(card.output_revision()))
}

fn output_workspace_path(output: &str) -> Option<WorkspacePath> {
    media_preview_path(Target::media(output).as_str()).map(|(path, _)| path)
}

fn apply_output_revisions(
    projection: &mut SemanticProjection,
    revisions: &mut HashMap<String, u64>,
) {
    let active = projection
        .cards
        .iter()
        .filter_map(|card| card.output())
        .filter_map(output_workspace_path)
        .map(|path| path.as_str().to_owned())
        .collect::<HashSet<_>>();
    revisions.retain(|path, _| active.contains(path));
    for card in &mut projection.cards {
        let revision = card
            .output()
            .and_then(output_workspace_path)
            .and_then(|path| revisions.get(path.as_str()))
            .copied()
            .unwrap_or_default();
        if card.output_revision != revision {
            card.output_revision = revision;
        }
    }
}

fn local_title_card_preview_item(card: &SemanticCard, path: &Path) -> MediaItem {
    MediaItem::new(
        ElementId::Name(format!("canvas-title-card-preview-{}", card.id().as_str()).into()),
        card.title().clone(),
        app::AssetType::Image,
        MediaSource::LocalFile(path.to_path_buf()),
    )
}

fn card_preview_media(card: &SemanticCard) -> Option<MediaItem> {
    if card.local_title_card()
        && card.output().is_none()
        && let Some(path) = card.local_preview()
    {
        return Some(local_title_card_preview_item(card, path));
    }
    if let Some(item) = card_thumbnail_item(card) {
        return Some(item);
    }
    if let Some(item) = card_output_media_item(card) {
        return Some(item);
    }
    card.address().and_then(canvas_media_item)
}

fn card_has_thumbnail(card: &SemanticCard, generating: bool) -> bool {
    if card.card_type() == SemanticCardType::Media {
        return true;
    }
    if card.local_title_card() && card.output().is_none() && card.local_preview().is_some() {
        return true;
    }
    if card_thumbnail_item(card).is_some() {
        return true;
    }
    let image = card
        .address()
        .and_then(canvas_media_item)
        .is_some_and(|item| item.asset_type() == app::AssetType::Image);
    if image {
        return true;
    }
    let result = card_output_media_item(card);
    generation_preview(card.generation(), generating, result.is_some()) != GenerationPreview::Hidden
}

pub(crate) fn media_asset_type(path: &str) -> app::AssetType {
    let extension = path
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase())
        .unwrap_or_default();
    match media_kind_for_extension(&extension) {
        Some(MediaNodeKind::Image) => app::AssetType::Image,
        Some(MediaNodeKind::Video) => app::AssetType::Video,
        Some(MediaNodeKind::Audio) => app::AssetType::Audio,
        None => app::AssetType::Other,
    }
}

fn media_kind_for_path(path: &Path) -> Option<MediaNodeKind> {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)?;
    media_kind_for_extension(&extension)
}

fn media_kind_for_extension(extension: &str) -> Option<MediaNodeKind> {
    match extension {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" | "avif" | "tif" | "tiff" => {
            Some(MediaNodeKind::Image)
        }
        "mp4" | "mov" | "webm" | "mkv" | "avi" | "m4v" | "mpeg" | "mpg" => {
            Some(MediaNodeKind::Video)
        }
        "wav" | "mp3" | "aac" | "flac" | "ogg" | "opus" | "weba" | "m4a" | "aif" | "aiff" => {
            Some(MediaNodeKind::Audio)
        }
        _ => None,
    }
}

fn category_for_media_kind(kind: MediaNodeKind) -> Category {
    match kind {
        MediaNodeKind::Image => Category::Image,
        MediaNodeKind::Video => Category::Video,
        MediaNodeKind::Audio => Category::Audio,
    }
}

fn concept_for_media_kind(kind: MediaNodeKind) -> Concept {
    match kind {
        MediaNodeKind::Image => Concept::Image,
        MediaNodeKind::Video => Concept::Video,
        MediaNodeKind::Audio => Concept::Audio,
    }
}

fn asset_type_for_media_kind(kind: MediaNodeKind) -> app::AssetType {
    match kind {
        MediaNodeKind::Image => app::AssetType::Image,
        MediaNodeKind::Video => app::AssetType::Video,
        MediaNodeKind::Audio => app::AssetType::Audio,
    }
}

fn media_kind_label_key(kind: MediaNodeKind) -> &'static str {
    match kind {
        MediaNodeKind::Image => "canvas.semantic.media.kind.image",
        MediaNodeKind::Video => "canvas.semantic.media.kind.video",
        MediaNodeKind::Audio => "canvas.semantic.media.kind.audio",
    }
}

fn media_kind_create_key(kind: MediaNodeKind) -> &'static str {
    match kind {
        MediaNodeKind::Image => "canvas.semantic.media.create_image",
        MediaNodeKind::Video => "canvas.semantic.media.create_video",
        MediaNodeKind::Audio => "canvas.semantic.media.create_audio",
    }
}

fn media_upload_prompt_key(kind: MediaNodeKind) -> &'static str {
    match kind {
        MediaNodeKind::Image => "canvas.semantic.media.upload.image",
        MediaNodeKind::Video => "canvas.semantic.media.upload.video",
        MediaNodeKind::Audio => "canvas.semantic.media.upload.audio",
    }
}

fn media_format_label(address: Option<&str>, kind: MediaNodeKind) -> String {
    let extension = address
        .and_then(|address| address.rsplit('/').next())
        .and_then(|file| file.split(['#', '?']).next())
        .and_then(|file| file.rsplit_once('.').map(|(_, extension)| extension))
        .map(str::trim)
        .filter(|extension| {
            !extension.is_empty()
                && extension
                    .chars()
                    .all(|character| character.is_ascii_alphanumeric())
        })
        .map(str::to_ascii_uppercase);
    extension.unwrap_or_else(|| t!(media_kind_label_key(kind)).into_owned())
}

fn media_file_name(path: &str) -> String {
    path.rsplit('/').next().unwrap_or(path).to_owned()
}

fn note_title(text: &str) -> String {
    text.lines()
        .find(|line| !line.trim().is_empty())
        .map_or_else(
            || t!("canvas.semantic.card.note").into_owned(),
            |line| line.trim().to_owned(),
        )
}

pub fn generation_category(
    snapshot: &SemanticSnapshot,
    row: &SymbolRow,
) -> Option<SemanticGenerationCategory> {
    if row.category() != SymbolCategory::GenerationNode {
        return None;
    }
    let text = snapshot.text(row.file())?;
    category_from_source(text)
}

fn category_from_source(source: &str) -> Option<SemanticGenerationCategory> {
    let opening = source
        .char_indices()
        .find(|(_, character)| *character == '<')
        .map(|(offset, _)| &source[offset..])?;
    if opening.starts_with("<image-gen") {
        Some(SemanticGenerationCategory::Image)
    } else if opening.starts_with("<video-gen") {
        Some(SemanticGenerationCategory::Video)
    } else if opening.starts_with("<audio-gen") {
        Some(SemanticGenerationCategory::Audio)
    } else {
        None
    }
}

pub fn generation_prompt(snapshot: &SemanticSnapshot, row: &SymbolRow) -> Option<String> {
    if row.category() != SymbolCategory::GenerationNode {
        return None;
    }
    let text = snapshot.text(row.file())?;
    let start = text.find(GENERATION_PROMPT_OPEN)? + GENERATION_PROMPT_OPEN.len();
    let rest = text.get(start..)?;
    let end = rest.find(GENERATION_PROMPT_CLOSE)?;
    rest.get(..end).map(str::to_owned)
}

const CANVAS_CLIPBOARD_FORMAT: &str = "openflow.canvas-refs";
const PASTE_TOKEN_PREFIX: &str = "openflow:paste-node:";

#[derive(Clone, Debug, Deserialize, Serialize)]
struct CanvasClipboardPayload {
    format: String,
    version: u8,
    project_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DropRefusal {
    InvalidReference,
    DocumentReferenceNotAllowed,
}

impl DropRefusal {
    pub fn message_key(&self) -> &'static str {
        match self {
            Self::InvalidReference => "canvas.semantic.drop.invalid",
            Self::DocumentReferenceNotAllowed => "canvas.semantic.prompt_drop.document_not_allowed",
        }
    }
}

pub fn plan_unmount(nodes: &[NodeId]) -> Vec<ViewPatch> {
    nodes
        .iter()
        .cloned()
        .map(|node| ViewPatch::RemoveNode { node })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReferenceMedia {
    Image,
    Video,
    Audio,
    Text,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SemanticRole {
    FirstFrame,
    LastFrame,
    ReferenceImage,
    StyleReference,
    InpaintMask,
    ControlDepth,
    ControlPose,
    ReferenceVideo,
    VoiceReference,
    AudioReference,
    BackgroundAudio,
    LipSyncAudio,
    Sequence,
}

impl SemanticRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::FirstFrame => "first-frame",
            Self::LastFrame => "last-frame",
            Self::ReferenceImage => "reference-image",
            Self::StyleReference => "style-reference",
            Self::InpaintMask => "inpaint-mask",
            Self::ControlDepth => "control-depth",
            Self::ControlPose => "control-pose",
            Self::ReferenceVideo => "reference-video",
            Self::VoiceReference => "voice-reference",
            Self::AudioReference => "audio-reference",
            Self::BackgroundAudio => "background-audio",
            Self::LipSyncAudio => "lip-sync-audio",
            Self::Sequence => "sequence",
        }
    }

    pub fn label_key(self) -> &'static str {
        match self {
            Self::FirstFrame => "canvas.semantic.role.first_frame",
            Self::LastFrame => "canvas.semantic.role.last_frame",
            Self::ReferenceImage => "canvas.semantic.role.reference_image",
            Self::StyleReference => "canvas.semantic.role.style_reference",
            Self::InpaintMask => "canvas.semantic.role.inpaint_mask",
            Self::ControlDepth => "canvas.semantic.role.control_depth",
            Self::ControlPose => "canvas.semantic.role.control_pose",
            Self::ReferenceVideo => "canvas.semantic.role.reference_video",
            Self::VoiceReference => "canvas.semantic.role.voice_reference",
            Self::AudioReference => "canvas.semantic.role.audio_reference",
            Self::BackgroundAudio => "canvas.semantic.role.background_audio",
            Self::LipSyncAudio => "canvas.semantic.role.lip_sync_audio",
            Self::Sequence => "canvas.semantic.role.sequence",
        }
    }

    pub fn single_value(self) -> bool {
        matches!(
            self,
            Self::FirstFrame
                | Self::LastFrame
                | Self::StyleReference
                | Self::VoiceReference
                | Self::LipSyncAudio
        )
    }

    fn accepts(self, source: ReferenceMedia) -> bool {
        match self {
            Self::FirstFrame
            | Self::LastFrame
            | Self::ReferenceImage
            | Self::StyleReference
            | Self::InpaintMask
            | Self::ControlDepth
            | Self::ControlPose => source == ReferenceMedia::Image,
            Self::ReferenceVideo | Self::Sequence => source == ReferenceMedia::Video,
            Self::VoiceReference
            | Self::AudioReference
            | Self::BackgroundAudio
            | Self::LipSyncAudio => source == ReferenceMedia::Audio,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoleOption {
    role: SemanticRole,
    taken: bool,
    replaces: bool,
}

impl RoleOption {
    pub fn role(&self) -> SemanticRole {
        self.role
    }

    pub fn taken(&self) -> bool {
        self.taken
    }

    pub fn replaces(&self) -> bool {
        self.replaces
    }

    pub fn label_key(&self) -> &'static str {
        self.role.label_key()
    }
}

pub fn role_options(
    generation: SemanticGenerationCategory,
    source: ReferenceMedia,
    existing: &[String],
) -> Vec<RoleOption> {
    let candidates: &[SemanticRole] = match generation {
        SemanticGenerationCategory::Image => &[
            SemanticRole::ReferenceImage,
            SemanticRole::StyleReference,
            SemanticRole::InpaintMask,
            SemanticRole::ControlDepth,
            SemanticRole::ControlPose,
        ],
        SemanticGenerationCategory::Video => &[
            SemanticRole::FirstFrame,
            SemanticRole::LastFrame,
            SemanticRole::ReferenceImage,
            SemanticRole::StyleReference,
            SemanticRole::ReferenceVideo,
            SemanticRole::AudioReference,
            SemanticRole::LipSyncAudio,
        ],
        SemanticGenerationCategory::Audio => &[
            SemanticRole::VoiceReference,
            SemanticRole::AudioReference,
            SemanticRole::BackgroundAudio,
            SemanticRole::LipSyncAudio,
        ],
    };
    let mut seen = BTreeSet::new();
    candidates
        .iter()
        .filter(|role| role.accepts(source))
        .filter(|role| seen.insert(**role))
        .map(|role| {
            let taken = existing.iter().any(|existing| existing == role.as_str());
            RoleOption {
                role: *role,
                taken,
                replaces: taken && role.single_value(),
            }
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PromptDropPreview {
    before: String,
    reference: String,
    after: String,
}

impl PromptDropPreview {
    pub fn before(&self) -> &str {
        &self.before
    }

    pub fn reference(&self) -> &str {
        &self.reference
    }

    pub fn after(&self) -> &str {
        &self.after
    }
}

pub fn preview_prompt_drop(prompt: &str, address: &str) -> Result<PromptDropPreview, DropRefusal> {
    let target = Target::parse(address).map_err(|_| DropRefusal::InvalidReference)?;
    let reference = target.as_braced();
    let after = if prompt.trim().is_empty() {
        reference.clone()
    } else if prompt.chars().last().is_some_and(char::is_whitespace) {
        format!("{prompt}{reference}")
    } else {
        format!("{prompt} {reference}")
    };
    Ok(PromptDropPreview {
        before: prompt.to_owned(),
        reference,
        after,
    })
}

pub fn prompt_drop_refusal(
    snapshot: &SemanticSnapshot,
    scope: &SymbolScope,
    address: &str,
) -> Result<(), DropRefusal> {
    Target::parse(address).map_err(|_| DropRefusal::InvalidReference)?;
    let is_document = snapshot
        .resolve_row_in_scope(scope, address)
        .is_some_and(|row| {
            matches!(
                row.category(),
                SymbolCategory::Document | SymbolCategory::Section
            )
        });
    if is_document {
        return Err(DropRefusal::DocumentReferenceNotAllowed);
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SceneTool {
    Panorama,
    Relighting,
    MultiAngle,
}

impl SceneTool {
    pub fn label_key(self) -> &'static str {
        match self {
            Self::Panorama => "scene.tool.panorama",
            Self::Relighting => "scene.tool.relighting",
            Self::MultiAngle => "scene.tool.multi_angle",
        }
    }

    pub fn description_key(self) -> &'static str {
        match self {
            Self::Panorama => "scene.tool.panorama_description",
            Self::Relighting => "scene.tool.relighting_description",
            Self::MultiAngle => "scene.tool.multi_angle_description",
        }
    }
}

pub fn scene_tools(generation: SemanticGenerationCategory) -> Vec<SceneTool> {
    match generation {
        SemanticGenerationCategory::Image => vec![
            SceneTool::Panorama,
            SceneTool::Relighting,
            SceneTool::MultiAngle,
        ],
        SemanticGenerationCategory::Video | SemanticGenerationCategory::Audio => Vec::new(),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SemanticInspectorTarget {
    Address(String),
    Media {
        node: String,
        title: String,
        path: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SemanticCanvasEvent {
    OpenInspector(SemanticInspectorTarget),
    OpenInspectorAndFocusPrompt(SemanticInspectorTarget),
    OpenInspectorAndFocusPromptForSource {
        target: SemanticInspectorTarget,
        source_entity: String,
        source_variant: Option<String>,
    },
    OpenInspectorAndFocusInputs(SemanticInspectorTarget),
    InspectSeams(app::NodeKey),
    OpenTrash,
}

impl gpui_kit::EventEmitter<SemanticCanvasEvent> for SemanticCanvasPanel {}

const KEYFRAME_CARD_SIZE: (f64, f64) = (320.0, 240.0);
const KEYFRAME_GAP: f64 = 160.0;

fn is_video_shot(card: &SemanticCard) -> bool {
    card.generation() == Some(SemanticGenerationCategory::Video)
}

fn keyframe_positions(
    video: (f64, f64),
    count: usize,
    existing: &[(f64, f64, f64, f64)],
) -> Vec<(f64, f64)> {
    let (width, height) = KEYFRAME_CARD_SIZE;
    let column_step = width + KEYFRAME_GAP / 2.0;
    let row_step = app::MOUNT_ROW_STEP;
    let rows = (0..count)
        .map(|row| video.1 + row as f64 * row_step)
        .collect::<Vec<_>>();
    let is_free = |x: f64| {
        rows.iter().all(|y| {
            !existing.iter().any(|(left, top, other_width, other_height)| {
                x < left + other_width
                    && x + width > *left
                    && *y < top + other_height
                    && y + height > *top
            })
        })
    };
    let mut x = video.0 - KEYFRAME_GAP - width;
    while !is_free(x) {
        x -= column_step;
    }
    rows.into_iter().map(|y| (x, y)).collect()
}

pub struct SemanticCanvasActions {
    handle: AppHandle,
    path: WorkspacePath,
    perf: Option<Rc<CanvasPerf>>,
}

impl SemanticCanvasActions {
    pub fn new(handle: AppHandle, path: WorkspacePath) -> Self {
        Self {
            handle,
            path,
            perf: None,
        }
    }

    pub fn with_perf(mut self, perf: Rc<CanvasPerf>) -> Self {
        self.perf = Some(perf);
        self
    }

    pub async fn load(&self) -> Result<app::SemanticCanvasView, AppError> {
        self.handle.open_semantic_canvas(&self.path).await
    }

    async fn apply_patches_at(
        &self,
        patches: Vec<ViewPatch>,
        revision: app::FileRevision,
    ) -> Result<app::SemanticCanvasReceipt, AppError> {
        let patch_count = patches.len();
        let edit = app::SemanticCanvasEdit::new(self.path.clone())
            .expected_revision(revision)
            .rebase_layout_only(true)
            .with_patches(patches);
        let timer = ScopedTimer::start();
        let result = self
            .handle
            .apply_semantic_canvas_edit(edit, Default::default())
            .await;
        if result.is_ok()
            && let Some(perf) = &self.perf
        {
            perf.record_save(timer.elapsed(), patch_count);
        }
        result
    }

    pub async fn create_placeholder_media_node(
        &self,
        kind: MediaNodeKind,
        position: Point,
    ) -> Result<app::SemanticCanvasReceipt, AppError> {
        let timer = ScopedTimer::start();
        let result = self
            .handle
            .create_placeholder_media_node(
                self.path.clone(),
                position,
                kind,
                None,
                Default::default(),
            )
            .await;
        if result.is_ok()
            && let Some(perf) = &self.perf
        {
            perf.record_save(timer.elapsed(), 1);
        }
        result
    }

    pub async fn import_media_files(
        &self,
        sources: Vec<PathBuf>,
        position: Point,
    ) -> Result<app::SemanticImageDropReceipt, AppError> {
        let count = sources.len();
        let timer = ScopedTimer::start();
        let result = self
            .handle
            .import_media_as_media_nodes(self.path.clone(), position, sources, Default::default())
            .await;
        if result.is_ok()
            && let Some(perf) = &self.perf
        {
            perf.record_import(timer.elapsed(), count);
        }
        result
    }

    pub async fn replace_media_file(
        &self,
        node: NodeId,
        source: PathBuf,
        expected_kind: Option<MediaNodeKind>,
    ) -> Result<app::SemanticCanvasReceipt, AppError> {
        let timer = ScopedTimer::start();
        let result = self
            .handle
            .replace_media_node_file(
                self.path.clone(),
                node,
                source,
                expected_kind,
                Default::default(),
            )
            .await;
        if result.is_ok()
            && let Some(perf) = &self.perf
        {
            perf.record_save(timer.elapsed(), 1);
        }
        result
    }

    pub async fn rename_media_label(
        &self,
        node: NodeId,
        label: String,
    ) -> Result<app::SemanticCanvasReceipt, AppError> {
        let timer = ScopedTimer::start();
        let result = self
            .handle
            .rename_media_node_label(self.path.clone(), node, label, Default::default())
            .await;
        if result.is_ok()
            && let Some(perf) = &self.perf
        {
            perf.record_save(timer.elapsed(), 1);
        }
        result
    }

    pub async fn move_nodes(
        &self,
        patches: Vec<ViewPatch>,
        revision: app::FileRevision,
    ) -> Result<app::SemanticCanvasReceipt, AppError> {
        if patches.is_empty() {
            return Err(app_error("app.semantic_transaction_invalid"));
        }
        self.apply_patches_at(patches, revision).await
    }

    pub async fn create_generation_node_and_mount(
        &self,
        request: app::SemanticGenerationNodeRequest,
        drop: Point,
    ) -> Result<app::SemanticGenerationNodeReceipt, AppError> {
        let mount = app::SemanticCanvasMount::new(self.path.clone(), drop);
        let target = app::SemanticNodeTarget::canvas(self.path.clone());
        self.handle
            .create_generation_node(request, target, Some(mount), Default::default())
            .await
    }

    pub async fn create_keyframes(
        &self,
        video: NodeKey,
        keyframes: Vec<(app::SeamEdge, app::SemanticGenerationNodeRequest, Point)>,
    ) -> Result<Vec<(NodeKey, Option<InputRole>)>, AppError> {
        self.handle
            .create_video_keyframes(video, keyframes, Default::default())
            .await
    }

    pub async fn copy_nodes(
        &self,
        nodes: &[NodeId],
    ) -> Result<app::SemanticCanvasCopyReceipt, AppError> {
        self.handle
            .copy_semantic_canvas_nodes(&self.path, nodes)
            .await
    }

    pub async fn paste_nodes(
        &self,
        revision: app::FileRevision,
        token: &str,
        at: Point,
    ) -> Result<app::SemanticCanvasReceipt, AppError> {
        let request =
            app::SemanticCanvasPaste::new(self.path.clone(), revision, token.to_owned(), at);
        let timer = ScopedTimer::start();
        let result = self
            .handle
            .paste_semantic_canvas_nodes(request, Default::default())
            .await;
        if let Ok(receipt) = &result
            && let Some(perf) = &self.perf
        {
            perf.record_paste(timer.elapsed(), receipt.node_ids().len());
        }
        result
    }

    pub async fn bind_role(
        &self,
        node: SymbolId,
        role: &str,
        target: &str,
    ) -> Result<(), AppError> {
        let scope = crate::state::app_state::canvas_scope_for_path(&self.path)
            .ok_or_else(|| app_error("app.invalid_path"))?;
        let request =
            app::SemanticInputBindingRequest::new(app::NodeKey::new(scope, node), role, target);
        self.handle
            .bind_semantic_generation_input(request, Default::default())
            .await?;
        Ok(())
    }

    pub async fn remove_inputs(
        &self,
        removals: Vec<app::SemanticInputRemoval>,
    ) -> Result<(), AppError> {
        if removals.is_empty() {
            return Ok(());
        }
        self.handle
            .remove_semantic_generation_inputs(removals, Default::default())
            .await?;
        Ok(())
    }

    pub async fn append_prompt_reference(
        &self,
        file: &str,
        address: &str,
    ) -> Result<PromptDropPreview, AppError> {
        let path = WorkspacePath::parse(file)?;
        let snapshot = self.handle.semantic_snapshot()?;
        let target = snapshot.symbols().find(|row| {
            row.file() == path.as_str() && row.category() == SymbolCategory::GenerationNode
        });
        let target_scope = target
            .map(|row| row.scope().clone())
            .unwrap_or(SymbolScope::Global);
        prompt_drop_refusal(&snapshot, &target_scope, address)
            .map_err(|refusal| app_error(refusal.message_key()))?;
        let bytes = self.handle.read_project_file(&path).await?;
        let source = String::from_utf8(bytes).map_err(|_| app_error("canvas.invalid_document"))?;
        let range =
            prompt_body_range(&source).ok_or_else(|| app_error("canvas.invalid_document"))?;
        let prompt = source
            .get(range.clone())
            .ok_or_else(|| app_error("canvas.invalid_document"))?;
        let preview = preview_prompt_drop(prompt, address)
            .map_err(|refusal| app_error(refusal.message_key()))?;
        let revision = self
            .handle
            .semantic_source_revision(&path)?
            .ok_or_else(|| app_error("canvas.invalid_document"))?;
        let transaction = ProjectTransaction::new(self.handle.project_epoch()?).with_patch(
            ProjectPatch::text(path, revision, range, prompt.to_owned(), preview.after()),
        );
        self.handle
            .commit_project_edit(transaction, Default::default())
            .await?;
        Ok(preview)
    }
}

pub fn app_error(code: &'static str) -> AppError {
    AppError::builder(ErrorCode::from_static(code)).build()
}
pub fn prompt_body_range(source: &str) -> Option<std::ops::Range<usize>> {
    let start = source.find(GENERATION_PROMPT_OPEN)? + GENERATION_PROMPT_OPEN.len();
    let rest = source.get(start..)?;
    let end = rest.find(GENERATION_PROMPT_CLOSE)? + start;
    Some(start..end)
}

pub fn existing_input_roles(snapshot: &SemanticSnapshot, row: &SymbolRow) -> Vec<String> {
    let Some(source) = snapshot.text(row.file()) else {
        return Vec::new();
    };
    let mut roles = Vec::new();
    let mut remainder = source;
    while let Some(offset) = remainder.find("<ref ") {
        let rest = remainder.get(offset..).unwrap_or_default();
        let Some(role_at) = rest.find("role=\"") else {
            break;
        };
        let value_start = role_at + "role=\"".len();
        let Some(value) = rest.get(value_start..) else {
            break;
        };
        let Some(close) = value.find('"') else {
            break;
        };
        if let Some(role) = value.get(..close)
            && !roles.iter().any(|existing| existing == role)
        {
            roles.push(role.to_owned());
        }
        remainder = value.get(close..).unwrap_or_default();
    }
    roles
}

actions!(
    openflow_semantic_canvas,
    [
        SemanticCanvasAddNode,
        SemanticCanvasArrange,
        SemanticCanvasFitView,
        SemanticCanvasResetZoom,
        SemanticCanvasToggleSnap,
        SemanticCanvasDelete,
        SemanticCanvasCopy,
        SemanticCanvasPaste,
        SemanticCanvasSelectAll,
        SemanticCanvasRename,
        SemanticCanvasFocusNext,
        SemanticCanvasFocusPrevious
    ]
);

struct SemanticOverlayMenu {
    position: node_graph::Point,
    menu: Entity<PopupMenu>,
    _subscription: Subscription,
}

struct PendingPromptDrop {
    file: String,
    address: String,
    preview: PromptDropPreview,
}

struct PendingRoleDrop {
    node: SymbolId,
    target: String,
}

struct CanvasRenameState {
    node: NodeId,
    original_title: String,
    input: Entity<InputState>,
    _subscription: Subscription,
}

pub fn accepted_image_paths(paths: &[PathBuf]) -> Option<Vec<PathBuf>> {
    if paths.is_empty() || !paths.iter().all(|path| is_image_path(path)) {
        return None;
    }
    Some(paths.to_vec())
}

pub fn accepted_media_paths(paths: &[PathBuf]) -> Option<Vec<PathBuf>> {
    if paths.is_empty() || !paths.iter().all(|path| media_kind_for_path(path).is_some()) {
        return None;
    }
    Some(paths.to_vec())
}

struct CanvasThumbnail {
    bounds: Bounds<Pixels>,
    overscan: bool,
    request: ThumbnailRequest,
    presentation: Option<ThumbnailPresentation>,
}

#[derive(Clone, Copy, Debug)]
struct CardLayoutEntry {
    fingerprint: u64,
    em_bits: u32,
    width_bucket: i32,
    tier: CardTier,
    title_lines: usize,
    viewport_epoch: u64,
    tier_deferred: bool,
}

type CardLayouts = RefCell<HashMap<NodeId, CardLayoutEntry>>;

impl CanvasThumbnail {
    fn samples_the_same_request(&self, other: &Self) -> bool {
        request_equals(&self.request, &other.request)
    }

    fn needs_the_same_decode(&self, other: &Self, cache: &ThumbnailCache) -> bool {
        if self.overscan != other.overscan
            || self.request.item.id() != other.request.item.id()
            || self.request.item.revision_tag() != other.request.item.revision_tag()
            || self.request.scale.to_bits() != other.request.scale.to_bits()
            || self.request.fit != other.request.fit
            || self.request.tier != other.request.tier
        {
            return false;
        }
        self.samples_the_same_request(other)
            || cache
                .known_needed_rung(&self.request)
                .is_some_and(|rung| cache.known_needed_rung(&other.request) == Some(rung))
    }
}

fn editing_context_focused(contexts: &[KeyContext]) -> bool {
    contexts.iter().any(|context| {
        context
            .primary()
            .is_some_and(|entry| matches!(entry.key.as_ref(), "Input" | "RichTextEditor"))
    })
}

fn semantic_card_element_id(prefix: &'static str, card_id: &NodeId) -> ElementId {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in card_id.as_str().as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    ElementId::NamedInteger(SharedString::from(prefix), hash)
}

type CanvasThumbnails = Rc<RefCell<BTreeMap<NodeId, CanvasThumbnail>>>;
type CanvasEdgePreferences = (String, String, bool);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct RecordedBounds {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

impl RecordedBounds {
    fn from_bounds(bounds: Bounds<Pixels>) -> Option<Self> {
        let left = f32::from(bounds.origin.x);
        let top = f32::from(bounds.origin.y);
        let right = left + f32::from(bounds.size.width);
        let bottom = top + f32::from(bounds.size.height);
        if left.is_finite()
            && top.is_finite()
            && right.is_finite()
            && bottom.is_finite()
            && right > left
            && bottom > top
        {
            Some(Self {
                left,
                top,
                right,
                bottom,
            })
        } else {
            None
        }
    }

    fn to_local_rect(self, origin_x: f32, origin_y: f32) -> Option<node_graph::Rect> {
        let left = self.left - origin_x;
        let top = self.top - origin_y;
        let width = self.right - self.left;
        let height = self.bottom - self.top;
        if left.is_finite()
            && top.is_finite()
            && width.is_finite()
            && height.is_finite()
            && width > 0.0
            && height > 0.0
        {
            Some(node_graph::Rect::new(
                node_graph::Point::new(left, top),
                node_graph::Size::new(width, height),
            ))
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct CanvasOverlayBounds {
    toolbar: Option<RecordedBounds>,
    zoom_bar: Option<RecordedBounds>,
    minimap: Option<RecordedBounds>,
}

fn viewport_key_bindings(cx: &App) -> Vec<KeyBinding> {
    let context = Rc::new(KeyBindingContextPredicate::Identifier(
        "SemanticCanvas".into(),
    ));
    let bindings: [(&'static str, Box<dyn Action>); 2] = [
        ("secondary-0", Box::new(SemanticCanvasFitView)),
        ("secondary-1", Box::new(SemanticCanvasResetZoom)),
    ];
    bindings
        .into_iter()
        .filter_map(|(keystrokes, action)| {
            match KeyBinding::load(keystrokes, action, Some(context.clone()), false, None, cx) {
                Ok(binding) => Some(binding),
                Err(error) => {
                    logging::warn!(keystrokes, reason = ?error, "canvas key binding rejected");
                    None
                }
            }
        })
        .collect()
}

fn canvas_edge_preferences(prefs: &UiPreferences) -> CanvasEdgePreferences {
    (
        prefs.edge_color_mode().to_owned(),
        prefs.edge_color().to_owned(),
        prefs.edge_animation_enabled(),
    )
}

pub struct SemanticCanvasPanel {
    app_state: Entity<AppState>,
    prefs: Option<Entity<UiPreferences>>,
    path: WorkspacePath,
    document: Option<Arc<CanvasDocument>>,
    revision: Option<app::FileRevision>,
    document_project: Option<String>,
    snapshot_version: Option<u64>,
    output_revisions: HashMap<String, u64>,
    projection: SemanticProjection,
    projection_generation: u64,
    graph: Entity<GraphData>,
    graph_node_order: Vec<node_graph::NodeId>,
    graph_edge_ids: HashSet<node_graph::EdgeId>,
    node_sizes: HashMap<node_graph::NodeId, (node_graph::Size, u64)>,
    deferred_measurements: HashSet<node_graph::NodeId>,
    controller: GraphController,
    selection: Selection,
    viewport: Viewport,
    run_bar: Entity<RunBar>,
    run_bar_phase: RunBarPhase,
    elapsed_ticker: SecondTicker,
    window_active: bool,
    candidate_strip: Option<Entity<CandidateStrip>>,
    candidate_node: Option<app::NodeKey>,
    _candidate_strip_observation: Option<Subscription>,
    pending_candidate_reveal: Option<node_graph::NodeId>,
    candidate_reveal_pending: Rc<Cell<bool>>,
    overlay_bounds: Rc<RefCell<CanvasOverlayBounds>>,
    snap_to_grid: bool,
    edge_runs: HashMap<node_graph::EdgeId, (app::TaskId, Instant)>,
    running_edges: Arc<HashSet<node_graph::EdgeId>>,
    run_starts: Arc<HashMap<node_graph::EdgeId, Instant>>,
    focus_handle: FocusHandle,
    thumbnail_cache: Entity<ThumbnailCache>,
    extraction: Entity<ExtractionService>,
    thumbnails: CanvasThumbnails,
    preview_request: Rc<RefCell<Option<ThumbnailRequest>>>,
    applied_preview_request: Rc<RefCell<Option<ThumbnailRequest>>>,
    card_layouts: CardLayouts,
    card_fingerprints: HashMap<NodeId, u64>,
    card_focus: HashMap<NodeId, FocusHandle>,
    title_card_preview_paths: HashMap<NodeId, PathBuf>,
    title_card_preview_jobs: HashMap<NodeId, (u64, app::CancellationToken, Task<()>)>,
    title_card_preview_signatures: HashMap<NodeId, u64>,
    stale_nodes: HashSet<String>,
    staleness_job: Option<(app::CancellationToken, Task<()>)>,
    perf: Rc<CanvasPerf>,
    viewport_flush_active: bool,
    viewport_epoch: u64,
    viewport_moved_at: Option<Instant>,
    remeasure_scheduled: bool,
    graph_built: bool,
    surface_origin: Rc<Cell<Option<(f32, f32)>>>,
    surface_size: Rc<Cell<Option<(f32, f32)>>>,
    insets: CanvasInsets,
    menu: Option<SemanticOverlayMenu>,
    pending_prompt: Option<PendingPromptDrop>,
    pending_role: Option<PendingRoleDrop>,
    rename: Option<CanvasRenameState>,
    space_pan_focus_subscribed: bool,
    notice: Option<SharedString>,
    notice_action: Option<CanvasNoticeAction>,
    notice_generation: u64,
    loading: bool,
    add_at: Option<Point>,
    viewport_save: Option<Task<()>>,
    load_sequence: LoadSequence,
    edit_base: Option<CanvasEditBase>,
    canvas_edit_generation: u64,
    canvas_edit_in_flight: bool,
    in_flight_canvas_edits: Vec<ViewPatch>,
    queued_canvas_edits: Vec<ViewPatch>,
    queued_arrange: Option<ArrangeRequest>,
    plugin_statuses: HashMap<String, app::PluginNodeStatus>,
    plugin_captures: Vec<app::PluginCaptureConfirmation>,
    resolving_captures: HashSet<String>,
    cancelling_statuses: HashSet<app::PluginNodeLease>,
    _subscriptions: Vec<Subscription>,
}

struct SemanticCanvasKeybindingsRegistered;

impl gpui_kit::Global for SemanticCanvasKeybindingsRegistered {}

#[derive(Clone, Debug, Default)]
struct CanvasEditBase {
    project: Option<String>,
    revision: Option<app::FileRevision>,
}

#[derive(Clone, Debug)]
enum CanvasNoticeAction {
    ArrangeAgain { scope: ArrangeScope },
    ArrangeAll,
}

#[derive(Clone, Debug)]
struct ArrangeRequest {
    scope: ArrangeScope,
    input_nodes: HashSet<NodeId>,
    retried: bool,
}

struct ArrangementPlan {
    patches: Vec<ViewPatch>,
    input_nodes: HashSet<NodeId>,
    film_order_conflict: bool,
}

#[derive(Default)]
struct LoadSequence(u64);

impl LoadSequence {
    fn begin(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(1);
        self.0
    }

    fn accepts(&self, sequence: u64) -> bool {
        self.0 == sequence
    }
}

fn saved_viewport(app_state: &Entity<AppState>, path: &WorkspacePath, cx: &App) -> Viewport {
    let Some(saved) = app_state
        .read(cx)
        .local_project_state()
        .and_then(|state| state.viewport(path.as_str()))
    else {
        return Viewport::default();
    };
    let mut viewport = Viewport::default();
    viewport.offset = node_graph::Point::new(saved.x() as f32, saved.y() as f32);
    viewport.zoom = (saved.zoom() as f32).clamp(
        app::Viewport::MIN_ZOOM as f32,
        app::Viewport::MAX_ZOOM as f32,
    );
    viewport
}

impl SemanticCanvasPanel {
    fn thumbnail_cache(
        app_state: &Entity<AppState>,
        cx: &mut Context<Self>,
    ) -> Entity<ThumbnailCache> {
        let handle = app_state.read(cx).handle().clone();
        cx.new(|cx| ThumbnailCache::new(handle, CANVAS_THUMBNAIL_BUDGET, cx))
    }

    fn observe_card_sources(
        thumbnail_cache: &Entity<ThumbnailCache>,
        extraction: &Entity<ExtractionService>,
        run_bar: &Entity<RunBar>,
        cx: &mut Context<Self>,
    ) -> Vec<Subscription> {
        vec![
            cx.observe(thumbnail_cache, |this, _, cx| {
                this.remeasure_scheduled = true;
                cx.notify();
            }),
            cx.observe(extraction, |_, _, cx| cx.notify()),
            cx.observe(run_bar, |this, run_bar, cx| {
                let phase = run_bar.read(cx).phase();
                if phase != this.run_bar_phase {
                    this.run_bar_phase = phase;
                    this.remeasure_stale_nodes(cx);
                    cx.notify();
                }
            }),
        ]
    }

    pub fn from_view(
        app_state: Entity<AppState>,
        view: app::SemanticCanvasView,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::build(
            app_state,
            view.path().clone(),
            view.document().clone(),
            Some(view.revision().clone()),
            cx,
        )
    }

    pub fn attach_preferences(&mut self, prefs: Entity<UiPreferences>, cx: &mut Context<Self>) {
        let mut last = canvas_edge_preferences(&prefs.read(cx));
        let observation = cx.observe(&prefs, move |_, prefs, cx| {
            let next = canvas_edge_preferences(&prefs.read(cx));
            if next != last {
                last = next;
                cx.notify();
            }
        });
        self.prefs = Some(prefs);
        self._subscriptions.push(observation);
    }

    fn build(
        app_state: Entity<AppState>,
        path: WorkspacePath,
        document: CanvasDocument,
        revision: Option<app::FileRevision>,
        cx: &mut Context<Self>,
    ) -> Self {
        let perf = Rc::new(CanvasPerf::new());
        perf.begin_open();
        let graph = cx.new(|_| GraphData::new(Vec::new(), Vec::new()));
        let focus_handle = cx.focus_handle().tab_stop(true);
        let run_bar = cx.new(|cx| RunBar::new(app_state.clone(), cx));
        let run_bar_phase = run_bar.read(cx).phase();
        let thumbnail_cache = Self::thumbnail_cache(&app_state, cx);
        let handle = app_state.read(cx).handle().clone();
        let extraction = ExtractionService::ensure(cx, Some(handle));
        let source_observations =
            Self::observe_card_sources(&thumbnail_cache, &extraction, &run_bar, cx);
        let viewport = saved_viewport(&app_state, &path, cx);
        let mut panel = Self {
            app_state,
            prefs: None,
            path,
            document: Some(Arc::new(document)),
            revision,
            document_project: None,
            snapshot_version: None,
            output_revisions: HashMap::new(),
            projection: SemanticProjection::default(),
            projection_generation: 0,
            graph,
            graph_node_order: Vec::new(),
            graph_edge_ids: HashSet::new(),
            node_sizes: HashMap::new(),
            deferred_measurements: HashSet::new(),
            controller: GraphController::new(),
            selection: Selection::default(),
            viewport,
            run_bar,
            run_bar_phase,
            elapsed_ticker: SecondTicker::new(),
            window_active: true,
            candidate_strip: None,
            candidate_node: None,
            _candidate_strip_observation: None,
            pending_candidate_reveal: None,
            candidate_reveal_pending: Rc::new(Cell::new(false)),
            overlay_bounds: Rc::new(RefCell::new(CanvasOverlayBounds::default())),
            snap_to_grid: false,
            edge_runs: HashMap::new(),
            running_edges: Arc::default(),
            run_starts: Arc::default(),
            focus_handle,
            thumbnail_cache,
            extraction,
            thumbnails: CanvasThumbnails::default(),
            preview_request: Rc::new(RefCell::new(None)),
            applied_preview_request: Rc::new(RefCell::new(None)),
            card_layouts: CardLayouts::default(),
            card_fingerprints: HashMap::new(),
            card_focus: HashMap::new(),
            title_card_preview_paths: HashMap::new(),
            title_card_preview_jobs: HashMap::new(),
            title_card_preview_signatures: HashMap::new(),
            stale_nodes: HashSet::new(),
            staleness_job: None,
            perf,
            viewport_flush_active: false,
            viewport_epoch: 0,
            viewport_moved_at: None,
            remeasure_scheduled: false,
            graph_built: false,
            surface_origin: Rc::new(Cell::new(None)),
            surface_size: Rc::new(Cell::new(None)),
            insets: CanvasInsets::default(),
            menu: None,
            pending_prompt: None,
            pending_role: None,
            rename: None,
            space_pan_focus_subscribed: false,
            notice: None,
            notice_action: None,
            notice_generation: 0,
            loading: false,
            add_at: None,
            viewport_save: None,
            load_sequence: LoadSequence::default(),
            edit_base: None,
            canvas_edit_generation: 0,
            canvas_edit_in_flight: false,
            in_flight_canvas_edits: Vec::new(),
            queued_canvas_edits: Vec::new(),
            queued_arrange: None,
            plugin_statuses: HashMap::new(),
            plugin_captures: Vec::new(),
            resolving_captures: HashSet::new(),
            cancelling_statuses: HashSet::new(),
            _subscriptions: source_observations,
        };
        panel.bind_keys(cx);
        panel.wire_run_bar(cx);
        panel.refresh_projection(cx);
        panel.refresh_plugin_statuses(cx);
        panel.document_project = panel.project_identity(cx);
        panel.snapshot_version = panel.app_state.read(cx).semantic_snapshot_version();
        panel.subscribe(cx);
        panel
            ._subscriptions
            .push(cx.on_release(|panel, _| panel.elapsed_ticker.stop()));
        panel.sync_elapsed_ticker(cx);
        panel
    }

    fn bind_keys(&mut self, cx: &mut Context<Self>) {
        if cx.has_global::<SemanticCanvasKeybindingsRegistered>() {
            return;
        }
        cx.set_global(SemanticCanvasKeybindingsRegistered);
        cx.bind_keys([
            KeyBinding::new("tab", SemanticCanvasAddNode, Some("SemanticCanvas")),
            KeyBinding::new("alt-shift-f", SemanticCanvasArrange, Some("SemanticCanvas")),
            KeyBinding::new(
                "alt-shift-g",
                SemanticCanvasToggleSnap,
                Some("SemanticCanvas"),
            ),
            KeyBinding::new("delete", SemanticCanvasDelete, Some("SemanticCanvas")),
            KeyBinding::new("backspace", SemanticCanvasDelete, Some("SemanticCanvas")),
            KeyBinding::new("cmd-c", SemanticCanvasCopy, Some("SemanticCanvas")),
            KeyBinding::new("ctrl-c", SemanticCanvasCopy, Some("SemanticCanvas")),
            KeyBinding::new("cmd-v", SemanticCanvasPaste, Some("SemanticCanvas")),
            KeyBinding::new("ctrl-v", SemanticCanvasPaste, Some("SemanticCanvas")),
            KeyBinding::new("cmd-a", SemanticCanvasSelectAll, Some("SemanticCanvas")),
            KeyBinding::new("ctrl-a", SemanticCanvasSelectAll, Some("SemanticCanvas")),
            KeyBinding::new("f2", SemanticCanvasRename, Some("SemanticCanvas")),
            KeyBinding::new("tab", SemanticCanvasFocusNext, Some("SemanticCanvasCard")),
            KeyBinding::new(
                "shift-tab",
                SemanticCanvasFocusPrevious,
                Some("SemanticCanvasCard"),
            ),
            KeyBinding::new("cmd-z", Undo, Some("SemanticCanvas")),
            KeyBinding::new("ctrl-z", Undo, Some("SemanticCanvas")),
            KeyBinding::new("cmd-shift-z", Redo, Some("SemanticCanvas")),
            KeyBinding::new("ctrl-shift-z", Redo, Some("SemanticCanvas")),
            KeyBinding::new("ctrl-y", Redo, Some("SemanticCanvas")),
        ]);
        let viewport_bindings = viewport_key_bindings(cx);
        cx.bind_keys(viewport_bindings);
    }

    fn subscribe(&mut self, cx: &mut Context<Self>) {
        let app_state = self.app_state.clone();
        let subscription = cx.subscribe(
            &app_state,
            |this, _, event: &AppStateEvent, cx| match event {
                AppStateEvent::SnapshotReplaced
                | AppStateEvent::ProjectChanged
                | AppStateEvent::DocumentChanged => {
                    this.reload(cx);
                    this.refresh_plugin_statuses(cx);
                }
                AppStateEvent::ExternalChange { path, .. } if path == &this.path => {
                    this.reload(cx);
                    this.refresh_plugin_statuses(cx);
                }
                AppStateEvent::ExternalChange { path, .. } => {
                    this.output_file_changed(path, cx);
                    if path.as_str().starts_with("media/") {
                        this.refresh_staleness(cx);
                    }
                }
                AppStateEvent::PluginsChanged => {
                    this.refresh_plugin_statuses(cx);
                    this.refresh_staleness(cx);
                }
                AppStateEvent::PluginNodeStatusChanged { .. } => {
                    this.refresh_plugin_statuses(cx);
                }
                AppStateEvent::SettingsChanged => this.refresh_staleness(cx),
                AppStateEvent::TasksUpdated => {
                    this.remeasure_stale_nodes(cx);
                    this.sync_elapsed_ticker(cx);
                    this.sync_running_edges(cx);
                    cx.notify();
                }
                AppStateEvent::ProjectsListChanged
                | AppStateEvent::PendingInteractionsUpdated
                | AppStateEvent::CapabilitiesChanged
                | AppStateEvent::RepositoryChanged
                | AppStateEvent::TrashChanged
                | AppStateEvent::UpdateChanged
                | AppStateEvent::PluginSettingsChanged { .. }
                | AppStateEvent::PluginActivityChanged { .. }
                | AppStateEvent::SessionOpenRequested
                | AppStateEvent::OpenGenerationNode => {}
            },
        );
        self._subscriptions.push(subscription);
        let snapshot = cx.observe(&app_state, |this, _, cx| {
            let version = this.app_state.read(cx).semantic_snapshot_version();
            if version != this.snapshot_version {
                this.snapshot_version = version;
                this.refresh_from_snapshot(cx);
                this.remeasure_stale_nodes(cx);
            }
        });
        self._subscriptions.push(snapshot);
    }

    fn active_generation_start(&self, cx: &App) -> Option<Instant> {
        if !self.window_active {
            return None;
        }
        let now = cx.background_executor().now();
        let state = self.app_state.read(cx);
        self.projection
            .cards()
            .iter()
            .filter_map(|card| {
                let symbol = card
                    .address()
                    .and_then(|address| SymbolId::parse(address).ok())?;
                let snapshot = state.active_generation_task(&symbol)?;
                matches!(snapshot.state(), app::TaskState::Running)
                    .then(|| now.checked_sub(snapshot.elapsed(now)).unwrap_or(now))
            })
            .min()
    }

    fn refresh_elapsed(&mut self, cx: &mut Context<Self>) -> Option<Instant> {
        let earliest_start = self.active_generation_start(cx);
        if earliest_start.is_some() {
            cx.notify();
        }
        earliest_start
    }

    fn sync_elapsed_ticker(&mut self, cx: &mut Context<Self>) {
        let earliest_start = self.active_generation_start(cx);
        let ticker = self.elapsed_ticker.clone();
        ticker.sync(earliest_start, cx, |panel, cx| panel.refresh_elapsed(cx));
    }

    fn sync_running_edges(&mut self, cx: &App) {
        let now = cx.background_executor().now();
        let state = self.app_state.read(cx);
        let tasks = self
            .projection
            .cards()
            .iter()
            .filter_map(|card| {
                let symbol = card
                    .address()
                    .and_then(|address| SymbolId::parse(address).ok())?;
                let snapshot = state.active_generation_task(&symbol)?;
                matches!(snapshot.state(), app::TaskState::Running)
                    .then(|| (card.id(), snapshot.id()))
            })
            .collect::<HashMap<_, _>>();
        let runs = self
            .projection
            .lines()
            .iter()
            .filter(|line| line.purpose() != ProjectionPurpose::Sequence)
            .filter_map(|line| {
                let task = *tasks.get(line.target())?;
                let edge = node_graph::EdgeId::new(projection_edge_id(line));
                let start = match self.edge_runs.get(&edge) {
                    Some((seen, start)) if seen == task => *start,
                    _ => now,
                };
                Some((edge, (task.clone(), start)))
            })
            .collect::<HashMap<_, _>>();
        if runs == self.edge_runs {
            return;
        }
        let running = runs.keys().cloned().collect::<HashSet<_>>();
        if running != *self.running_edges {
            self.running_edges = Arc::new(running);
        }
        self.run_starts = Arc::new(
            runs.iter()
                .map(|(edge, (_, start))| (edge.clone(), *start))
                .collect(),
        );
        self.edge_runs = runs;
    }

    pub fn set_window_active(&mut self, active: bool, cx: &mut Context<Self>) {
        if self.window_active == active {
            return;
        }
        self.window_active = active;
        self.sync_elapsed_ticker(cx);
        if active {
            cx.notify();
        }
    }

    fn active_generation(&self, card: &SemanticCard, cx: &App) -> Option<ActiveGeneration> {
        let symbol = card
            .address()
            .and_then(|address| SymbolId::parse(address).ok())?;
        let state = self.app_state.read(cx);
        if let Some(snapshot) = state.active_generation_task(&symbol) {
            let progress = snapshot
                .progress()
                .and_then(|progress| progress.fraction())
                .map(|fraction| fraction as f32);
            let stage = snapshot
                .progress()
                .and_then(|progress| progress.stage())
                .map(crate::i18n::localize_stage)
                .filter(|stage| !stage.is_empty())
                .map(SharedString::from);
            return Some(ActiveGeneration {
                status: GenerationStatus::from_task_state(snapshot.state()),
                elapsed: snapshot.elapsed(cx.background_executor().now()),
                progress,
                stage,
            });
        }
        if state.node_is_generating(&symbol) {
            return Some(ActiveGeneration {
                status: GenerationStatus::Queued,
                elapsed: Duration::ZERO,
                progress: None,
                stage: None,
            });
        }
        self.run_bar
            .read(cx)
            .node_is_generating(&symbol)
            .then(|| ActiveGeneration {
                status: GenerationStatus::Running,
                elapsed: Duration::ZERO,
                progress: None,
                stage: None,
            })
    }

    fn card_size_signature(&self, card: &SemanticCard, cx: &App) -> u64 {
        let generating = self.active_generation(card, cx).is_some();
        let cache = self.thumbnail_cache.read(cx);
        card_size_signature_with_aspect(card, card_thumbnail_aspect(card, &cache), generating)
    }

    fn remeasure_stale_nodes(&mut self, cx: &mut Context<Self>) {
        self.remeasure_nodes(|_| true, cx);
    }

    fn remeasure_decoded_nodes(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.remeasure_scheduled) {
            self.remeasure_nodes(card_aspect_follows_decode, cx);
        }
    }

    fn remeasure_deferred_nodes(&mut self, cx: &mut Context<Self>) {
        if self.deferred_measurements.is_empty()
            || detail_level(self.viewport.zoom, crate::design::text_scale(cx)) != DetailLevel::Full
        {
            return;
        }
        let deferred = std::mem::take(&mut self.deferred_measurements);
        self.graph.update(cx, |graph, _| {
            for id in &deferred {
                graph.invalidate_node_size(id);
            }
        });
    }

    fn remeasure_nodes(
        &mut self,
        affected: impl Fn(&SemanticCard) -> bool,
        cx: &mut Context<Self>,
    ) {
        let stale = self
            .projection
            .cards()
            .iter()
            .filter(|card| affected(card))
            .filter_map(|card| {
                let id = node_graph::NodeId::new(card.id().as_str().to_owned());
                let signature = self.card_size_signature(card, cx);
                self.node_sizes
                    .get(&id)
                    .is_some_and(|(_, stored)| *stored != signature)
                    .then_some(id)
            })
            .collect::<Vec<_>>();
        if stale.is_empty() {
            return;
        }
        let changed = self.graph.update(cx, |graph, cx| {
            let mut changed = false;
            for id in &stale {
                changed |= graph.invalidate_node_size(id);
            }
            if changed {
                cx.notify();
            }
            changed
        });
        if changed {
            cx.notify();
        }
    }

    fn effective_document(&self) -> Option<Arc<CanvasDocument>> {
        let mut effective = Arc::clone(self.document.as_ref()?);
        if !self.in_flight_canvas_edits.is_empty()
            && let Some(patched) = canvas_after_patches(&effective, &self.in_flight_canvas_edits)
        {
            effective = Arc::new(patched);
        }
        if !self.queued_canvas_edits.is_empty()
            && let Some(patched) = canvas_after_patches(&effective, &self.queued_canvas_edits)
        {
            effective = Arc::new(patched);
        }
        Some(effective)
    }

    fn begin_projection(&mut self) -> u64 {
        self.projection_generation = self.projection_generation.wrapping_add(1);
        self.projection_generation
    }

    fn refresh_projection(&mut self, cx: &mut Context<Self>) -> bool {
        self.begin_projection();
        let Some(document) = self.effective_document() else {
            return false;
        };
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned() else {
            return false;
        };
        let timer = ScopedTimer::start();
        let projection = project_semantic_canvas(&document, &snapshot);
        self.commit_projection(projection, timer.elapsed(), cx)
    }

    fn refresh_projection_in_background(
        &mut self,
        document: Arc<CanvasDocument>,
        snapshot: Arc<SemanticSnapshot>,
        cx: &mut Context<Self>,
    ) {
        let generation = self.begin_projection();
        let projection = cx.background_spawn(async move {
            let timer = ScopedTimer::start();
            let projection = project_semantic_canvas(&document, &snapshot);
            (projection, timer.elapsed())
        });
        cx.spawn(async move |this, cx| {
            let (projection, duration) = projection.await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    if panel.projection_generation == generation
                        && panel.commit_projection(projection, duration, cx)
                    {
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    fn commit_projection(
        &mut self,
        mut projection: SemanticProjection,
        duration: Duration,
        cx: &mut Context<Self>,
    ) -> bool {
        apply_output_revisions(&mut projection, &mut self.output_revisions);
        let previous = self.install_projection(projection, duration);
        self.apply_staleness();
        self.refresh_title_card_previews(cx);
        let changed = !self.graph_built || previous != self.projection;
        if changed {
            self.rebuild_graph(cx);
        }
        self.sync_elapsed_ticker(cx);
        self.refresh_staleness(cx);
        changed
    }

    fn apply_staleness(&mut self) -> bool {
        let stale_nodes = &self.stale_nodes;
        let mut changed = false;
        for card in &mut self.projection.cards {
            let stale = card.generation().is_some()
                && card.status() == SemanticCardStatus::Ready
                && card
                    .address()
                    .is_some_and(|address| stale_nodes.contains(address));
            if card.stale != stale {
                card.stale = stale;
                changed = true;
            }
        }
        changed
    }

    fn selected_video(&self) -> Option<&SemanticCard> {
        let [id] = self.selection.nodes() else {
            return None;
        };
        self.projection
            .cards()
            .iter()
            .find(|card| card.id().as_str() == id.as_str() && is_video_shot(card))
    }

    fn keyframe_target(&self) -> Option<&SemanticCard> {
        self.selected_video()
            .filter(|card| !card.local_title_card() && !card.derived())
    }

    fn seam_node(&self, cx: &App) -> Option<app::NodeKey> {
        let selected = self.selected_video()?;
        let shots = self.projection.cards().iter().filter(|card| is_video_shot(card));
        if shots.count() < 2 {
            return None;
        }
        let symbol = app::SymbolId::parse(selected.address()?).ok()?;
        Some(self.app_state.read(cx).node_key(&symbol))
    }

    fn lock_keyframes(&mut self, edges: &[app::SeamEdge], cx: &mut Context<Self>) {
        let Some(video) = self.keyframe_target() else {
            return;
        };
        let Some(symbol) = video
            .address()
            .and_then(|address| app::SymbolId::parse(address).ok())
        else {
            return;
        };
        let Some(scope) = crate::state::app_state::canvas_scope_for_path(&self.path) else {
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        let Ok(epoch) = handle.project_epoch() else {
            return;
        };
        let existing = self
            .projection
            .cards()
            .iter()
            .map(|card| {
                let graph_id = node_graph::NodeId::new(card.id().as_str().to_owned());
                let (width, height) = self
                    .node_sizes
                    .get(&graph_id)
                    .map(|(size, _)| *size)
                    .or(card.size())
                    .map_or(KEYFRAME_CARD_SIZE, |size| {
                        (f64::from(size.width), f64::from(size.height))
                    });
                (card.position().x(), card.position().y(), width, height)
            })
            .collect::<Vec<_>>();
        let video_position = (video.position().x(), video.position().y());
        let title = video.title().to_owned();
        let keyframes = edges
            .iter()
            .zip(keyframe_positions(video_position, edges.len(), &existing))
            .filter_map(|(edge, (x, y))| {
                let (name, prompt) = match edge {
                    app::SeamEdge::First => (
                        t!("canvas.semantic.keyframe.first_name", name = title.as_str()),
                        t!("canvas.semantic.keyframe.first_prompt"),
                    ),
                    app::SeamEdge::Last => (
                        t!("canvas.semantic.keyframe.last_name", name = title.as_str()),
                        t!("canvas.semantic.keyframe.last_prompt"),
                    ),
                };
                let request = app::SemanticGenerationNodeRequest::new(
                    epoch.clone(),
                    name,
                    app::GenerationKind::Image,
                )
                .with_prompt(prompt);
                Some((*edge, request, Point::new(x, y).ok()?))
            })
            .collect::<Vec<_>>();
        let actions = self.actions(cx);
        cx.spawn(async move |this, cx| {
            let result = actions
                .create_keyframes(NodeKey::new(scope, symbol), keyframes)
                .await;
            if handle.project_epoch().ok() != Some(epoch) {
                return;
            }
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| match result {
                    Ok(created) => panel.keyframes_created(&created, cx),
                    Err(error) => {
                        panel.handle_canvas_edit_error("canvas.semantic.keyframe", error, cx);
                    }
                });
            }
        })
        .detach();
    }

    fn keyframes_created(
        &mut self,
        created: &[(NodeKey, Option<InputRole>)],
        cx: &mut Context<Self>,
    ) {
        self.reload(cx);
        let roles = created.iter().map(|(_, role)| *role).collect::<Vec<_>>();
        if roles.contains(&None) {
            self.show_notice(t!("canvas.semantic.keyframe.unwired").into(), cx);
        } else if roles.contains(&Some(InputRole::ReferenceImage)) {
            self.show_notice(t!("canvas.semantic.keyframe.wired_reference").into(), cx);
        } else {
            self.show_transient_notice(t!("canvas.semantic.keyframe.wired_frame").into(), cx);
        }
        if let Some((node, _)) = created.first() {
            cx.emit(SemanticCanvasEvent::OpenInspectorAndFocusPrompt(
                SemanticInspectorTarget::Address(node.id().as_str().to_owned()),
            ));
        }
    }

    fn refresh_staleness(&mut self, cx: &mut Context<Self>) {
        if let Some((cancel, _)) = self.staleness_job.take() {
            cancel.cancel();
        }
        if !self.projection.cards().iter().any(|card| {
            card.generation().is_some() && card.status() == SemanticCardStatus::Ready
        }) {
            return;
        }
        let cancel = app::CancellationToken::new();
        let job_cancel = cancel.clone();
        let handle = self.app_state.read(cx).handle().clone();
        let path = self.path.clone();
        let task = cx.spawn(async move |this, cx| {
            let result = handle.canvas_stale_nodes(path, job_cancel).await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| match result {
                    Ok(summary) => {
                        panel.stale_nodes = summary
                            .into_iter()
                            .filter(|(_, staleness)| staleness.is_stale())
                            .map(|(node, _)| node.id().as_str().to_owned())
                            .collect();
                        if panel.apply_staleness() {
                            panel.remeasure_stale_nodes(cx);
                            cx.notify();
                        }
                    }
                    Err(error) => {
                        if error.code().as_str() != "app.cancelled" {
                            logging::debug!(
                                error.code = %error.code().as_str(),
                                "canvas staleness unavailable"
                            );
                        }
                    }
                });
            }
        });
        self.staleness_job = Some((cancel, task));
    }

    fn refresh_title_card_previews(&mut self, cx: &mut Context<Self>) {
        let wanted = self
            .projection
            .cards()
            .iter()
            .filter_map(|card| {
                if !card.local_title_card() || card.output().is_some() {
                    return None;
                }
                let symbol = app::SymbolId::parse(card.address()?).ok()?;
                Some((
                    card.id().clone(),
                    symbol,
                    card.local_preview_signature(),
                    card.local_preview_seconds(),
                ))
            })
            .collect::<Vec<_>>();
        let wanted_ids = wanted
            .iter()
            .map(|(id, _, _, _)| id.clone())
            .collect::<HashSet<_>>();
        self.title_card_preview_paths
            .retain(|id, _| wanted_ids.contains(id));
        self.title_card_preview_signatures
            .retain(|id, _| wanted_ids.contains(id));
        let stale_jobs = self
            .title_card_preview_jobs
            .keys()
            .filter(|id| !wanted_ids.contains(*id))
            .cloned()
            .collect::<Vec<_>>();
        for id in stale_jobs {
            if let Some((_, cancel, _)) = self.title_card_preview_jobs.remove(&id) {
                cancel.cancel();
            }
        }
        {
            let paths = &self.title_card_preview_paths;
            for card in &mut self.projection.cards {
                let show_preview = card.local_title_card() && card.output().is_none();
                let local_preview = if show_preview {
                    paths.get(card.id()).cloned()
                } else {
                    None
                };
                if card.local_preview != local_preview {
                    card.local_preview = local_preview;
                }
            }
        }
        for (node_id, symbol, signature, seconds) in wanted {
            if self.title_card_preview_signatures.get(&node_id) == Some(&signature) {
                continue;
            }
            if let Some((_, cancel, _)) = self.title_card_preview_jobs.remove(&node_id) {
                cancel.cancel();
            }
            self.title_card_preview_signatures
                .insert(node_id.clone(), signature);
            let cancel = app::CancellationToken::new();
            let job_cancel = cancel.clone();
            let node_key = self.app_state.read(cx).node_key(&symbol);
            let handle = self.app_state.read(cx).handle().clone();
            let job_id = node_id.clone();
            let task = cx.spawn(async move |this, cx| {
                let result = handle
                    .render_title_card_preview(node_key, seconds, job_cancel)
                    .await;
                if let Some(this) = this.upgrade() {
                    this.update(cx, |panel, cx| {
                        if panel.title_card_preview_signatures.get(&job_id) != Some(&signature) {
                            return;
                        }
                        match result {
                            Ok(path) => {
                                panel.title_card_preview_paths.insert(job_id.clone(), path.clone());
                                if let Some(card) = panel
                                    .projection
                                    .cards
                                    .iter_mut()
                                    .find(|card| card.id() == &job_id && card.output().is_none())
                                {
                                    card.local_preview = Some(path);
                                }
                            }
                            Err(error) => {
                                if error.code().as_str() != "app.cancelled" {
                                    panel.title_card_preview_paths.remove(&job_id);
                                    if let Some(card) = panel
                                        .projection
                                        .cards
                                        .iter_mut()
                                        .find(|card| card.id() == &job_id)
                                    {
                                        card.local_preview = None;
                                    }
                                    logging::debug!(
                                        error.code = %error.code().as_str(),
                                        "canvas title card preview unavailable"
                                    );
                                }
                            }
                        }
                        panel.remeasure_stale_nodes(cx);
                        cx.notify();
                    });
                }
            });
            self.title_card_preview_jobs
                .insert(node_id, (signature, cancel, task));
        }
    }

    fn output_file_changed(&mut self, path: &WorkspacePath, cx: &mut Context<Self>) {
        let Some(output) = self
            .projection
            .cards()
            .iter()
            .filter_map(|card| card.output())
            .filter_map(output_workspace_path)
            .find(|output| output == path)
            .map(|output| output.as_str().to_owned())
        else {
            return;
        };
        let revision = self.output_revisions.entry(output).or_default();
        *revision = revision.wrapping_add(1);
        let revision = *revision;
        for card in &mut self.projection.cards {
            if card
                .output()
                .and_then(output_workspace_path)
                .is_some_and(|output| output == *path)
            {
                card.output_revision = revision;
            }
        }
        cx.notify();
    }

    fn install_projection(
        &mut self,
        projection: SemanticProjection,
        duration: Duration,
    ) -> SemanticProjection {
        let mut fingerprints = HashMap::with_capacity(projection.cards().len());
        let mut changed = 0usize;
        for card in projection.cards() {
            let fingerprint = card.fingerprint();
            match self.card_fingerprints.get(card.id()) {
                Some(previous) if *previous == fingerprint => {}
                _ => changed = changed.saturating_add(1),
            }
            fingerprints.insert(card.id().clone(), fingerprint);
        }
        changed = changed.saturating_add(
            self.card_fingerprints
                .keys()
                .filter(|id| !fingerprints.contains_key(*id))
                .count(),
        );
        self.card_fingerprints = fingerprints;
        self.perf.record_projection(
            duration,
            projection.cards().len(),
            projection.lines().len(),
            changed,
        );
        let previous = std::mem::replace(&mut self.projection, projection);
        let rename_missing = self
            .rename
            .as_ref()
            .is_some_and(|rename| self.projection.card(&rename.node).is_none());
        if rename_missing {
            self.rename = None;
        }
        previous
    }

    fn refresh_from_snapshot(&mut self, cx: &mut Context<Self>) {
        let current = self.source_revision(cx);
        if self.revision.is_some() && current.as_ref() != self.revision.as_ref() {
            if self.canvas_edit_in_flight {
                return;
            }
            self.reload(cx);
            return;
        }
        let Some(document) = self.effective_document() else {
            return;
        };
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned() else {
            return;
        };
        let nodes = document.nodes().len() + document.layouts().len();
        if self.graph_built && nodes > SYNCHRONOUS_PROJECTION_MAX_NODES {
            self.refresh_projection_in_background(document, snapshot, cx);
        } else if self.refresh_projection(cx) {
            cx.notify();
        }
    }

    pub fn focus_canvas(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_handle.focus(window, cx);
    }

    pub fn focus_node(&mut self, node: &app::NodeId, window: &mut Window, cx: &mut Context<Self>) {
        let id = node_graph::NodeId::new(node.as_str().to_owned());
        if self.controller.is_attached() {
            self.controller.focus_node(id.clone(), window);
        } else {
            self.controller.focus_node_on_layout(id.clone());
        }
        self.select_focused_node(id, cx);
        self.focus_handle.focus(window, cx);
    }

    pub fn focus_node_on_layout(&mut self, node: &app::NodeId, cx: &mut Context<Self>) {
        let id = node_graph::NodeId::new(node.as_str().to_owned());
        self.controller.focus_node_on_layout(id.clone());
        self.select_focused_node(id, cx);
    }

    fn select_focused_node(&mut self, id: node_graph::NodeId, cx: &mut Context<Self>) {
        self.selection = Selection::new([id.clone()], []);
        self.raise_nodes(vec![id], cx);
        let base = self.edit_base(cx);
        self.edit_base = Some(base);
        self.sync_generation_targets(cx);
        cx.notify();
    }

    pub fn preview_card(
        &mut self,
        node: &app::NodeId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(card) = self.projection.card(node).cloned() else {
            return;
        };
        let Some(item) = card_preview_media(&card) else {
            return;
        };
        let origin_rect = self
            .thumbnails
            .borrow()
            .get(node)
            .map(|thumbnail| thumbnail.bounds);
        self.open_media_preview(node, item, card.title().clone(), origin_rect, window, cx);
    }

    pub fn selected_node_ids(&self) -> Vec<app::NodeId> {
        self.selection
            .nodes()
            .iter()
            .filter_map(|id| app::NodeId::parse(id.as_str()).ok())
            .collect()
    }

    pub fn from_projection(
        app_state: Entity<AppState>,
        path: WorkspacePath,
        document: CanvasDocument,
        projection: SemanticProjection,
        cx: &mut Context<Self>,
    ) -> Self {
        let perf = Rc::new(CanvasPerf::new());
        perf.begin_open();
        let graph = cx.new(|_| GraphData::new(Vec::new(), Vec::new()));
        let focus_handle = cx.focus_handle().tab_stop(true);
        let run_bar = cx.new(|cx| RunBar::new(app_state.clone(), cx));
        let run_bar_phase = run_bar.read(cx).phase();
        let thumbnail_cache = Self::thumbnail_cache(&app_state, cx);
        let handle = app_state.read(cx).handle().clone();
        let extraction = ExtractionService::ensure(cx, Some(handle));
        let source_observations =
            Self::observe_card_sources(&thumbnail_cache, &extraction, &run_bar, cx);
        let mut panel = Self {
            app_state,
            prefs: None,
            path,
            document: Some(Arc::new(document)),
            revision: None,
            document_project: None,
            snapshot_version: None,
            output_revisions: HashMap::new(),
            projection,
            projection_generation: 0,
            graph,
            graph_node_order: Vec::new(),
            graph_edge_ids: HashSet::new(),
            node_sizes: HashMap::new(),
            deferred_measurements: HashSet::new(),
            controller: GraphController::new(),
            selection: Selection::default(),
            viewport: Viewport::default(),
            run_bar,
            run_bar_phase,
            elapsed_ticker: SecondTicker::new(),
            window_active: true,
            candidate_strip: None,
            candidate_node: None,
            _candidate_strip_observation: None,
            pending_candidate_reveal: None,
            candidate_reveal_pending: Rc::new(Cell::new(false)),
            overlay_bounds: Rc::new(RefCell::new(CanvasOverlayBounds::default())),
            snap_to_grid: false,
            edge_runs: HashMap::new(),
            running_edges: Arc::default(),
            run_starts: Arc::default(),
            focus_handle,
            thumbnail_cache,
            extraction,
            thumbnails: CanvasThumbnails::default(),
            preview_request: Rc::new(RefCell::new(None)),
            applied_preview_request: Rc::new(RefCell::new(None)),
            card_layouts: CardLayouts::default(),
            card_fingerprints: HashMap::new(),
            card_focus: HashMap::new(),
            title_card_preview_paths: HashMap::new(),
            title_card_preview_jobs: HashMap::new(),
            title_card_preview_signatures: HashMap::new(),
            stale_nodes: HashSet::new(),
            staleness_job: None,
            perf,
            viewport_flush_active: false,
            viewport_epoch: 0,
            viewport_moved_at: None,
            remeasure_scheduled: false,
            graph_built: false,
            surface_origin: Rc::new(Cell::new(None)),
            surface_size: Rc::new(Cell::new(None)),
            insets: CanvasInsets::default(),
            menu: None,
            pending_prompt: None,
            pending_role: None,
            rename: None,
            space_pan_focus_subscribed: false,
            notice: None,
            notice_action: None,
            notice_generation: 0,
            loading: false,
            add_at: None,
            viewport_save: None,
            load_sequence: LoadSequence::default(),
            edit_base: None,
            canvas_edit_generation: 0,
            canvas_edit_in_flight: false,
            in_flight_canvas_edits: Vec::new(),
            queued_canvas_edits: Vec::new(),
            queued_arrange: None,
            plugin_statuses: HashMap::new(),
            plugin_captures: Vec::new(),
            resolving_captures: HashSet::new(),
            cancelling_statuses: HashSet::new(),
            _subscriptions: source_observations,
        };
        panel.bind_keys(cx);
        panel.wire_run_bar(cx);
        panel.rebuild_graph(cx);
        panel.refresh_title_card_previews(cx);
        panel.refresh_plugin_statuses(cx);
        panel.document_project = panel.project_identity(cx);
        panel
            ._subscriptions
            .push(cx.on_release(|panel, _| panel.elapsed_ticker.stop()));
        panel.sync_elapsed_ticker(cx);
        panel
    }

    pub fn path(&self) -> &WorkspacePath {
        &self.path
    }

    pub fn set_canvas_insets(&mut self, insets: CanvasInsets, cx: &mut Context<Self>) {
        if insets == self.insets {
            return;
        }
        self.insets = insets;
        self.controller
            .set_viewport_insets(f32::from(insets.left()), f32::from(insets.right()));
        cx.notify();
    }

    pub fn shared_document(&self) -> Option<Arc<CanvasDocument>> {
        self.document.clone()
    }

    pub fn is_loading(&self) -> bool {
        self.loading
    }

    pub fn clear_selection(&mut self, cx: &mut Context<Self>) {
        self.selection = Selection::default();
        self.menu = None;
        self.pending_prompt = None;
        self.pending_role = None;
        self.sync_generation_targets(cx);
        cx.notify();
    }

    fn refresh_plugin_statuses(&mut self, cx: &mut Context<Self>) {
        let addresses = self
            .projection
            .cards()
            .iter()
            .filter_map(|card| card.address().map(str::to_owned))
            .collect::<HashSet<_>>();
        self.plugin_statuses = self
            .app_state
            .read(cx)
            .plugin_node_statuses()
            .iter()
            .filter(|status| addresses.contains(status.node().as_str()))
            .map(|status| (status.node().as_str().to_owned(), status.clone()))
            .collect();
        let leases = self
            .plugin_statuses
            .values()
            .map(|status| status.lease().clone())
            .collect::<HashSet<_>>();
        self.cancelling_statuses
            .retain(|lease| leases.contains(lease));
        self.plugin_captures = self
            .app_state
            .read(cx)
            .plugin_capture_confirmations()
            .iter()
            .filter(|capture| capture.canvas() == &self.path)
            .cloned()
            .collect();
        let capture_ids: HashSet<&str> = self
            .plugin_captures
            .iter()
            .map(app::PluginCaptureConfirmation::id)
            .collect();
        self.resolving_captures
            .retain(|id| capture_ids.contains(id.as_str()));
        cx.notify();
    }

    fn plugin_capture_bars(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if self.plugin_captures.is_empty() {
            return Vec::new();
        }
        let panel = cx.weak_entity();
        let state = self.app_state.read(cx);
        let mut bars = Vec::with_capacity(self.plugin_captures.len());
        for capture in &self.plugin_captures {
            let plugin_name = state.plugin_display_name(capture.plugin());
            let node_title = self
                .projection
                .cards()
                .iter()
                .find(|card| card.address() == Some(capture.node().as_str()))
                .map(|card| card.title().to_string())
                .unwrap_or_else(|| capture.node().as_str().to_owned());
            let busy = self.resolving_captures.contains(capture.id());
            let confirm_id = capture.id().to_owned();
            let dismiss_id = capture.id().to_owned();
            let confirm_panel = panel.clone();
            let dismiss_panel = panel.clone();
            bars.push(plugin_ui::plugin_capture_confirmation_bar(
                capture,
                &plugin_name,
                &node_title,
                busy,
                Rc::new(move |_, cx| {
                    if let Some(panel) = confirm_panel.upgrade() {
                        panel.update(cx, |panel, cx| {
                            panel.confirm_plugin_capture(confirm_id.clone(), cx);
                        });
                    }
                }),
                Rc::new(move |_, cx| {
                    if let Some(panel) = dismiss_panel.upgrade() {
                        panel.update(cx, |panel, cx| {
                            panel.dismiss_plugin_capture(dismiss_id.clone(), cx);
                        });
                    }
                }),
                cx,
            ));
        }
        bars
    }

    fn confirm_plugin_capture(&mut self, confirmation_id: String, cx: &mut Context<Self>) {
        if !self.resolving_captures.insert(confirmation_id.clone()) {
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        let id = confirmation_id.clone();
        cx.spawn(async move |this, cx| {
            let result = handle
                .confirm_plugin_capture(&id, app::CancellationToken::new())
                .await;
            cx.update(|cx| {
                if let Err(error) = result {
                    ErrorCenter::report("canvas.plugin_capture", error, cx);
                }
                if let Some(panel) = this.upgrade() {
                    panel.update(cx, |panel, cx| {
                        panel.resolving_captures.remove(&confirmation_id);
                        panel.refresh_plugin_statuses(cx);
                    });
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn dismiss_plugin_capture(&mut self, confirmation_id: String, cx: &mut Context<Self>) {
        if !self.resolving_captures.insert(confirmation_id.clone()) {
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        let id = confirmation_id.clone();
        cx.spawn(async move |this, cx| {
            let result = handle.dismiss_plugin_capture(&id);
            cx.update(|cx| {
                if let Err(error) = result {
                    ErrorCenter::report("canvas.plugin_capture", error, cx);
                }
                if let Some(panel) = this.upgrade() {
                    panel.update(cx, |panel, cx| {
                        panel.resolving_captures.remove(&confirmation_id);
                        panel.refresh_plugin_statuses(cx);
                    });
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn plugin_status_element(
        &self,
        node: &NodeId,
        panel: WeakEntity<Self>,
        cx: &App,
    ) -> Option<AnyElement> {
        let address = self.projection.card(node)?.address()?;
        let status = self.plugin_statuses.get(address)?.clone();
        let cancelling = self.cancelling_statuses.contains(status.lease());
        let lease = status.lease().clone();
        Some(plugin_ui::plugin_status_row(
            &status,
            cancelling,
            Rc::new(move |_, cx| {
                if let Some(panel) = panel.upgrade() {
                    panel.update(cx, |panel, cx| {
                        panel.cancel_plugin_status(lease.clone(), cx);
                    });
                }
            }),
            cx,
        ))
    }

    fn cancel_plugin_status(&mut self, lease: app::PluginNodeLease, cx: &mut Context<Self>) {
        if !self.cancelling_statuses.insert(lease.clone()) {
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        if let Err(error) = handle.cancel_plugin_node_status(&lease) {
            self.cancelling_statuses.remove(&lease);
            ErrorCenter::report("canvas.plugin_status", error, cx);
        }
        cx.notify();
    }

    fn invoke_plugin_action(
        &mut self,
        action: app::PluginNodeAction,
        node: NodeId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let destinations = action.destinations().to_vec();
        if destinations.is_empty() {
            self.dispatch_plugin_action(action, node, cx);
            return;
        }
        let Some(card) = self.projection.card(&node) else {
            return;
        };
        let node_title = card.title().to_owned();
        let plugin_name =
            SharedString::from(self.app_state.read(cx).plugin_display_name(action.plugin()));
        let panel = cx.weak_entity();
        let restore = self.focus_handle.clone();
        let action_for_confirm = action.clone();
        plugin_ui::show_plugin_action_confirmation(
            SharedString::from(action.label().to_owned()),
            plugin_name,
            node_title,
            destinations,
            restore,
            window,
            cx,
            Rc::new(move |_, cx| {
                if let Some(panel) = panel.upgrade() {
                    panel.update(cx, |panel, cx| {
                        panel.dispatch_plugin_action(action_for_confirm.clone(), node.clone(), cx);
                    });
                }
            }),
        );
    }

    fn dispatch_plugin_action(
        &mut self,
        action: app::PluginNodeAction,
        node: NodeId,
        cx: &mut Context<Self>,
    ) {
        let Some(card) = self.projection.card(&node) else {
            return;
        };
        let Some(address) = card.address() else {
            return;
        };
        let Ok(symbol) = app::SymbolId::parse(address) else {
            return;
        };
        let Some(revision) = self.revision.clone() else {
            return;
        };
        let request = app::PluginNodeActionRequest::new(
            action.plugin().clone(),
            action.generation(),
            action.action().to_owned(),
            self.path.clone(),
            revision,
            symbol,
        );
        let handle = self.app_state.read(cx).handle().clone();
        match handle.invoke_plugin_node_action(request, app::CancellationToken::new()) {
            Ok(task) => {
                cx.spawn(async move |_this, cx| {
                    if let Err(error) = task.result().await {
                        cx.update(|cx| {
                            ErrorCenter::report("canvas.plugin_action", error, cx);
                        });
                    }
                })
                .detach();
            }
            Err(error) => ErrorCenter::report("canvas.plugin_action", error, cx),
        }
    }

    pub fn snapshot_open_plugin_action(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let card = self
            .projection
            .cards()
            .iter()
            .find(|card| {
                card.address()
                    .and_then(|address| app::SymbolId::parse(address).ok())
                    .is_some_and(|symbol| {
                        self.app_state
                            .read(cx)
                            .plugin_node_actions(&symbol)
                            .is_ok_and(|actions| !actions.is_empty())
                    })
            })
            .cloned()
            .ok_or_else(|| "no plugin action for the snapshot canvas".to_owned())?;
        let address = card
            .address()
            .ok_or_else(|| "the snapshot node has no address".to_owned())?;
        let symbol = app::SymbolId::parse(address).map_err(|error| format!("{error:?}"))?;
        let actions = self
            .app_state
            .read(cx)
            .plugin_node_actions(&symbol)
            .map_err(|error| format!("{error:?}"))?;
        let action = actions
            .into_iter()
            .next()
            .ok_or_else(|| "no plugin action for the snapshot canvas".to_owned())?;
        self.invoke_plugin_action(action, card.id().clone(), window, cx);
        Ok(())
    }

    fn wire_run_bar(&mut self, cx: &mut Context<Self>) {
        let panel = cx.weak_entity();
        let open_trash_panel = cx.weak_entity();
        self.run_bar.update(cx, |bar, cx| {
            bar.set_locate_handler(
                move |symbol, window, cx| {
                    if let Some(panel) = panel.upgrade() {
                        panel.update(cx, |panel, cx| {
                            panel.locate_symbol(symbol, window, cx);
                        });
                    }
                },
                cx,
            );
            bar.set_open_trash_handler(
                move |_, cx| {
                    if let Some(panel) = open_trash_panel.upgrade() {
                        panel.update(cx, |_, cx| {
                            cx.emit(SemanticCanvasEvent::OpenTrash);
                        });
                    }
                },
                cx,
            );
        });
    }

    pub fn can_locate_address(&self, address: &str) -> bool {
        locate_card(self.projection.cards(), address).is_some()
    }

    pub fn can_locate_node(&self, node: &app::NodeId) -> bool {
        self.projection.card(node).is_some()
    }

    pub fn reveal_address(
        &mut self,
        address: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let card = locate_card(self.projection.cards(), address).cloned();
        let Some(card) = card else {
            return false;
        };
        let Ok(node) = app::NodeId::parse(card.id().as_str()) else {
            return false;
        };
        self.focus_node(&node, window, cx);
        true
    }

    pub fn reveal_symbol(
        &mut self,
        symbol: &app::SymbolId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.reveal_address(symbol.as_str(), window, cx)
    }

    fn locate_symbol(&mut self, symbol: &SymbolId, window: &mut Window, cx: &mut Context<Self>) {
        if self.reveal_symbol(symbol, window, cx) {
            cx.emit(SemanticCanvasEvent::OpenInspector(
                SemanticInspectorTarget::Address(symbol.as_str().to_owned()),
            ));
        }
    }

    pub fn projection(&self) -> &SemanticProjection {
        &self.projection
    }

    pub fn status_metrics_version(&self, cx: &App) -> (u64, Option<u64>) {
        (
            self.graph.read(cx).geometry_version(),
            self.snapshot_version,
        )
    }

    pub fn canvas_media_nodes(&self) -> Vec<CanvasMediaNode> {
        self.projection
            .cards()
            .iter()
            .filter(|card| {
                card.card_type() == SemanticCardType::Media
                    && !card.media_empty()
                    && card.address().is_some()
            })
            .filter_map(|card| {
                let address = card.address()?.to_owned();
                let (path, media_path) = media_preview_path(&address)?;
                Some(CanvasMediaNode {
                    node: card.id().as_str().to_owned(),
                    address,
                    path,
                    title: card.title().to_string(),
                    filename: media_file_name(&media_path),
                    media_type: project_model::MediaType::from_path(&media_path),
                })
            })
            .collect()
    }

    pub fn viewport(&self) -> Viewport {
        self.viewport
    }

    pub fn snapshot_set_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        if !zoom.is_finite() {
            return;
        }
        self.viewport.zoom = zoom.clamp(
            app::Viewport::MIN_ZOOM as f32,
            app::Viewport::MAX_ZOOM as f32,
        );
        self.clear_candidate_reveal();
        cx.notify();
    }

    pub fn set_viewport(&mut self, viewport: Viewport, cx: &mut Context<Self>) {
        self.viewport = viewport;
        self.clear_candidate_reveal();
        cx.notify();
    }

    pub fn pan_viewport(&mut self, delta_x: f32, delta_y: f32, cx: &mut Context<Self>) {
        self.viewport.offset.x += delta_x;
        self.viewport.offset.y += delta_y;
        self.clear_candidate_reveal();
        cx.notify();
    }

    pub fn set_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        if !zoom.is_finite() {
            return;
        }
        self.viewport.zoom = zoom.clamp(0.2, 8.0);
        self.clear_candidate_reveal();
        cx.notify();
    }

    fn fit_occluders(&self) -> (Vec<node_graph::Rect>, Vec<node_graph::Rect>) {
        let Some((origin_x, origin_y)) = self.surface_origin.get() else {
            return (Vec::new(), Vec::new());
        };
        let measured = *self.overlay_bounds.borrow();
        let mut occluders = Vec::new();
        if let Some(toolbar) = measured
            .toolbar
            .and_then(|bounds| bounds.to_local_rect(origin_x, origin_y))
        {
            occluders.push(toolbar);
        }
        if let Some(zoom_bar) = measured
            .zoom_bar
            .and_then(|bounds| bounds.to_local_rect(origin_x, origin_y))
        {
            occluders.push(zoom_bar);
        }
        let mut hide_when_fitted_occluders = Vec::new();
        if !self.projection.cards().is_empty()
            && let Some(minimap) = measured
                .minimap
                .and_then(|bounds| bounds.to_local_rect(origin_x, origin_y))
        {
            hide_when_fitted_occluders.push(minimap);
        }
        (occluders, hide_when_fitted_occluders)
    }

    pub fn fit_to_view(&self, window: &mut Window) {
        let (occluders, hide_when_fitted_occluders) = self.fit_occluders();
        self.controller.fit_with_occluders_and_hide_when_fitted(
            None,
            0.1,
            &occluders,
            &hide_when_fitted_occluders,
            window,
        );
    }

    fn toggle_snap_to_grid(&mut self, cx: &mut Context<Self>) {
        self.snap_to_grid = !self.snap_to_grid;
        cx.notify();
    }

    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        let nodes = self
            .projection
            .cards()
            .iter()
            .filter(|card| !card.derived())
            .map(|card| node_graph::NodeId::new(card.id().as_str().to_owned()))
            .collect::<Vec<_>>();
        self.selection = Selection::new(nodes, []);
        self.sync_generation_targets(cx);
        cx.notify();
    }

    pub fn preview_drag_first_node(&mut self, delta_x: f64, delta_y: f64, cx: &mut Context<Self>) {
        let Some(first) = self
            .projection
            .cards
            .iter_mut()
            .find(|card| !card.derived())
        else {
            return;
        };
        let Ok(next) = Point::new(first.position.x() + delta_x, first.position.y() + delta_y)
        else {
            return;
        };
        first.position = next;
        let node_id = node_graph::NodeId::new(first.id.as_str().to_owned());
        self.begin_projection();
        if !self.selection.contains_node(&node_id) {
            self.selection = Selection::new([node_id], []);
        }
        self.rebuild_graph(cx);
        cx.notify();
    }

    pub fn notice(&self) -> Option<&SharedString> {
        self.notice.as_ref()
    }

    fn clear_notice(&mut self) {
        self.notice = None;
        self.notice_action = None;
        self.notice_generation = self.notice_generation.wrapping_add(1);
    }

    fn show_notice(&mut self, message: SharedString, cx: &mut Context<Self>) {
        self.notice = Some(message);
        self.notice_action = None;
        self.notice_generation = self.notice_generation.wrapping_add(1);
        cx.notify();
    }

    fn show_transient_notice(&mut self, message: SharedString, cx: &mut Context<Self>) {
        self.show_notice(message, cx);
        let generation = self.notice_generation;
        let hold = crate::motion::TRANSIENT_NOTICE_HOLD;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(hold).await;
            if let Some(panel) = this.upgrade() {
                panel.update(cx, |panel, cx| {
                    if panel.notice_generation == generation {
                        panel.clear_notice();
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    fn show_arrange_again_notice(&mut self, scope: ArrangeScope, cx: &mut Context<Self>) {
        self.show_notice(t!("canvas.semantic.notice.arrange_stale").into(), cx);
        self.notice_action = Some(CanvasNoticeAction::ArrangeAgain { scope });
        cx.notify();
    }

    fn show_film_order_notice(&mut self, cx: &mut Context<Self>) {
        self.show_transient_notice(t!("canvas.semantic.notice.arrange_film_order").into(), cx);
        self.notice_action = Some(CanvasNoticeAction::ArrangeAll);
    }

    fn handle_canvas_edit_error(
        &mut self,
        scope: &'static str,
        error: AppError,
        cx: &mut Context<Self>,
    ) {
        if is_canvas_revision_conflict(&error) {
            self.reload_after_conflict(cx);
            self.show_transient_notice(t!("canvas.semantic.notice.change_not_applied").into(), cx);
        } else {
            ErrorCenter::report(scope, error, cx);
        }
    }

    fn actions(&self, cx: &App) -> SemanticCanvasActions {
        SemanticCanvasActions::new(self.app_state.read(cx).handle().clone(), self.path.clone())
            .with_perf(self.perf.clone())
    }

    fn project_identity(&self, cx: &App) -> Option<String> {
        self.app_state
            .read(cx)
            .project()
            .and_then(|project| project.project_id())
            .map(str::to_owned)
    }

    fn source_revision(&self, cx: &App) -> Option<app::FileRevision> {
        self.app_state
            .read(cx)
            .handle()
            .semantic_source_revision(&self.path)
            .ok()
            .flatten()
    }

    fn edit_base(&self, cx: &App) -> CanvasEditBase {
        CanvasEditBase {
            project: self.project_identity(cx),
            revision: self.revision.clone(),
        }
    }

    fn remember_edit_base(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let base = self.edit_base(cx);
        self.edit_base = Some(base);
    }

    fn space_pan_allowed(&self, window: &Window) -> bool {
        self.focus_handle.is_focused(window) && !editing_context_focused(&window.context_stack())
    }

    fn subscribe_space_pan_focus_loss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.space_pan_focus_subscribed {
            return;
        }
        self.space_pan_focus_subscribed = true;
        let focus_handle = self.focus_handle.clone();
        let subscription = cx.on_blur(&focus_handle, window, |this, window, _| {
            this.controller.set_space_pan(false, window);
        });
        self._subscriptions.push(subscription);
    }

    fn handle_space_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.key != "space" || event.keystroke.modifiers.modified() {
            return;
        }
        if !self.space_pan_allowed(window) {
            return;
        }
        if event.is_held {
            cx.stop_propagation();
            return;
        }
        self.subscribe_space_pan_focus_loss(window, cx);
        self.controller.set_space_pan(true, window);
        cx.stop_propagation();
    }

    fn handle_space_key_up(
        &mut self,
        event: &KeyUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.key != "space" {
            return;
        }
        let allowed = self.space_pan_allowed(window);
        self.controller.set_space_pan(false, window);
        if allowed {
            cx.stop_propagation();
        }
    }

    fn current_edit_base(&mut self, cx: &App) -> CanvasEditBase {
        match self.edit_base.take() {
            Some(base) => base,
            None => self.edit_base(cx),
        }
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        self.reload_with_force(false, cx);
    }

    fn reload_after_conflict(&mut self, cx: &mut Context<Self>) {
        self.reload_with_force(true, cx);
    }

    fn reload_with_force(&mut self, force: bool, cx: &mut Context<Self>) {
        if !force
            && self.document.is_some()
            && self.document_project.is_some()
            && self.document_project == self.project_identity(cx)
            && let Some(current) = self.source_revision(cx)
            && self.revision.as_ref() == Some(&current)
        {
            self.flush_queued_canvas_edits(cx);
            return;
        }
        let actions = self.actions(cx);
        let sequence = self.load_sequence.begin();
        let project = self.project_identity(cx);
        self.loading = self.document.is_none();
        if self.loading {
            self.perf.begin_open();
        }
        cx.spawn(async move |this, cx| {
            let result = actions.load().await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    if !panel.load_sequence.accepts(sequence)
                        || panel.project_identity(cx) != project
                    {
                        return;
                    }
                    match result {
                        Ok(view) => {
                            panel.apply_document(
                                view.document().clone(),
                                Some(view.revision().clone()),
                                cx,
                            );
                        }
                        Err(error) => {
                            panel.loading = false;
                            ErrorCenter::report("canvas.semantic.load", error, cx);
                            cx.notify();
                        }
                    }
                });
            }
        })
        .detach();
        cx.notify();
    }

    fn apply_document(
        &mut self,
        document: CanvasDocument,
        revision: Option<app::FileRevision>,
        cx: &mut Context<Self>,
    ) {
        let Some(snapshot_version) = self
            .app_state
            .read(cx)
            .semantic_snapshot()
            .map(|snapshot| snapshot.version())
        else {
            self.loading = false;
            cx.notify();
            return;
        };
        self.snapshot_version = Some(snapshot_version);
        self.document = Some(Arc::new(document));
        self.revision = revision;
        let project = self.project_identity(cx);
        self.canvas_edit_generation = self.canvas_edit_generation.wrapping_add(1);
        self.canvas_edit_in_flight = false;
        self.in_flight_canvas_edits.clear();
        if self.document_project.is_some() && self.document_project != project {
            self.queued_canvas_edits.clear();
            self.queued_arrange = None;
        }
        if self.document_project != project {
            self.node_sizes.clear();
            self.output_revisions.clear();
            self.graph_built = false;
            self.graph.update(cx, |graph, _| graph.clear_raises());
        }
        self.document_project = project;
        self.loading = false;
        self.refresh_projection(cx);
        self.flush_queued_canvas_edits(cx);
        cx.notify();
    }

    fn rebuild_graph(&mut self, cx: &mut Context<Self>) {
        if self.document.is_none() {
            return;
        }
        self.card_layouts.borrow_mut().retain(|id, entry| {
            self.projection
                .card(id)
                .is_some_and(|card| card.fingerprint() == entry.fingerprint)
        });
        self.card_focus
            .retain(|id, _| self.projection.index.contains_key(id));
        for card in self.projection.cards() {
            self.card_focus
                .entry(card.id().clone())
                .or_insert_with(|| cx.focus_handle().tab_stop(true));
        }
        let node_padding = cx
            .try_global::<AppTheme>()
            .map_or(0.0, |theme| f32::from(theme.style.space.node_padding));
        let estimated_size = node_graph::Size::new(256.0 + node_padding * 2.0, 140.0);
        let mut nodes = Vec::with_capacity(self.projection.cards().len());
        let mut present = HashSet::with_capacity(self.projection.cards().len());
        for card in self.projection.cards() {
            let mut node = GraphNode::default();
            let id = node_graph::NodeId::new(card.id().as_str().to_owned());
            if !present.insert(id.clone()) {
                continue;
            }
            node.id = id.clone();
            node.position =
                node_graph::Point::new(card.position().x() as f32, card.position().y() as f32);
            node.draggable = !card.derived();
            let signature = self.card_size_signature(card, cx);
            match self.node_sizes.get(&id) {
                Some((size, stored)) if *stored == signature => node.size = Some(*size),
                _ => {
                    node.size = Some(estimated_size);
                    node.size_is_provisional = true;
                }
            }
            if let Some(size) = card.size() {
                node.size = Some(size);
                node = node.with_fixed_size(true);
            }
            let mut output = GraphPort::default();
            output.id = PortId::new("out");
            output.side = PortSide::Right;
            output.direction = PortDirection::Output;
            output.offset = 32.0;
            node.ports.push(output);
            if card.generation().is_some() {
                let mut input = GraphPort::default();
                input.id = PortId::new("in");
                input.side = PortSide::Left;
                input.direction = PortDirection::Input;
                input.offset = 32.0;
                node.ports.push(input);
                let mut prompt = GraphPort::default();
                prompt.id = PortId::new("prompt");
                prompt.side = PortSide::Left;
                prompt.direction = PortDirection::Input;
                prompt.offset = 104.0;
                node.ports.push(prompt);
            }
            nodes.push(node);
        }
        self.node_sizes.retain(|id, _| present.contains(id));
        let consumers = consumer_counts(self.projection.lines());
        let mut edges = Vec::with_capacity(self.projection.lines().len());
        let mut edge_ids = HashSet::with_capacity(self.projection.lines().len());
        for line in self.projection.lines() {
            let mut edge = projection_graph_edge(line);
            if !edge_ids.insert(edge.id.clone()) {
                continue;
            }
            edge.dimming = edge_dimming(
                line.purpose(),
                self.projection.card(line.source()),
                consumers.get(line.source()).copied().unwrap_or(0),
            );
            edges.push(edge);
        }
        let node_count = nodes.len();
        let edge_count = edges.len();
        let node_order = nodes
            .iter()
            .map(|node| node.id.clone())
            .collect::<Vec<_>>();
        let (kept_nodes, removed_nodes): (Vec<_>, Vec<_>) =
            std::mem::replace(&mut self.graph_node_order, node_order)
                .into_iter()
                .partition(|id| present.contains(id));
        let removed_edges = self
            .graph_edge_ids
            .difference(&edge_ids)
            .cloned()
            .collect::<Vec<_>>();
        self.graph_edge_ids = edge_ids;
        let stacking_kept = self.graph_node_order.starts_with(&kept_nodes);
        let rebuild = !self.graph_built || !stacking_kept;
        let timer = ScopedTimer::start();
        let applied = self.graph.update(cx, |graph, cx| {
            let version = graph.version();
            let applied = if rebuild {
                graph.replace(nodes, edges);
                Ok(())
            } else {
                nodes.retain(|node| graph.node(&node.id) != Some(node));
                let mut delta = GraphDelta::default();
                delta.expected_version = Some(version);
                delta.upsert_nodes = nodes;
                delta.remove_nodes = removed_nodes;
                delta.upsert_edges = edges;
                delta.remove_edges = removed_edges;
                graph.apply_delta(delta).map(|_| ())
            };
            if graph.version() != version {
                cx.notify();
            }
            applied
        });
        if let Err(error) = applied {
            logging::debug!(reason = ?error, "canvas graph delta rejected");
            self.graph_built = false;
            self.rebuild_graph(cx);
            return;
        }
        self.graph_built = true;
        self.perf
            .record_graph(timer.elapsed(), node_count, edge_count, rebuild);
        self.sync_running_edges(cx);
        self.sync_generation_targets(cx);
    }

    fn sync_generation_targets(&mut self, cx: &mut Context<Self>) {
        let scope = crate::state::app_state::canvas_scope_for_path(&self.path)
            .unwrap_or(app::SymbolScope::Global);
        let mut selected = Vec::new();
        for id in self.selection.nodes() {
            if let Ok(id) = NodeId::parse(id.as_str())
                && let Some(card) = self.projection.card(&id)
                && card.generation().is_some()
                && let Some(address) = card.address()
                && let Ok(symbol) = SymbolId::parse(address)
            {
                selected.push(app::NodeKey::new(scope.clone(), symbol));
            }
        }
        let selection_targets = selected.clone();
        let targets = if selected.is_empty() {
            let mut all = Vec::new();
            for card in self.projection.cards() {
                if card.generation().is_some()
                    && let Some(address) = card.address()
                    && let Ok(symbol) = SymbolId::parse(address)
                {
                    let key = app::NodeKey::new(scope.clone(), symbol);
                    if !all.contains(&key) {
                        all.push(key);
                    }
                }
            }
            all
        } else {
            selected
        };
        self.run_bar
            .update(cx, |bar, cx| bar.set_targets(targets, cx));
        if selection_targets.len() == 1
            && let Some(key) = selection_targets.first().cloned()
        {
            if self.candidate_node.as_ref() != Some(&key) {
                let strip_was_open = self.candidate_strip.is_some();
                let app_state = self.app_state.clone();
                let strip = cx.new(|cx| CandidateStrip::new(app_state, key.clone(), cx));
                let panel_weak = cx.weak_entity();
                strip.update(cx, |strip, cx| {
                    strip.set_open_trash_handler(
                        move |_, cx| {
                            if let Some(panel) = panel_weak.upgrade() {
                                panel.update(cx, |_, cx| {
                                    cx.emit(SemanticCanvasEvent::OpenTrash);
                                });
                            }
                        },
                        cx,
                    );
                });
                self._candidate_strip_observation =
                    Some(cx.observe(&strip, |_, _, cx| cx.notify()));
                self.candidate_strip = Some(strip);
                self.candidate_node = Some(key);
                if strip_was_open {
                    self.clear_candidate_reveal();
                } else {
                    self.arm_candidate_reveal();
                }
            }
        } else {
            self.candidate_strip = None;
            self._candidate_strip_observation = None;
            self.candidate_node = None;
            self.clear_candidate_reveal();
        }
    }

    fn arm_candidate_reveal(&mut self) {
        let selected = self
            .selection
            .nodes()
            .iter()
            .find(|id| {
                NodeId::parse(id.as_str())
                    .ok()
                    .and_then(|node| self.projection.card(&node))
                    .is_some_and(|card| card.generation().is_some())
            })
            .cloned();
        let pending = selected.is_some();
        self.pending_candidate_reveal = selected;
        self.candidate_reveal_pending.set(pending);
    }

    fn clear_candidate_reveal(&mut self) {
        self.pending_candidate_reveal = None;
        self.candidate_reveal_pending.set(false);
    }

    fn try_initial_candidate_reveal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(selected_id) = self.pending_candidate_reveal.clone() else {
            self.candidate_reveal_pending.set(false);
            return;
        };
        if self.candidate_strip.is_none() {
            self.clear_candidate_reveal();
            return;
        }
        if self
            .candidate_strip
            .as_ref()
            .is_some_and(|strip| strip.read(cx).is_loading())
        {
            return;
        }
        let Some((surface_width, surface_height)) = self.surface_size.get() else {
            return;
        };
        let Some((origin_x, origin_y)) = self.surface_origin.get() else {
            return;
        };
        let margin = {
            let theme = cx.global::<AppTheme>();
            f32::from(theme.style.layout.canvas_edge_margin)
        };
        let target_bounds = {
            let graph = self.graph.read(cx);
            let selected_bounds = node_bounds(graph, &selected_id);
            let expanded_bounds = reveal_target_bounds(graph, &selected_id, &self.projection);
            selected_bounds.map(|selected_bounds| {
                (
                    expanded_bounds.unwrap_or(selected_bounds),
                    selected_bounds,
                )
            })
        };
        let Some((target_bounds, selected_bounds)) = target_bounds else {
            self.clear_candidate_reveal();
            return;
        };
        let occluders = self.reveal_occluders(
            (surface_width, surface_height),
            (origin_x, origin_y),
            cx,
        );
        let max_zoom = self.viewport.zoom;
        self.clear_candidate_reveal();
        self.controller.reveal_bounds_with_required(
            target_bounds,
            selected_bounds,
            margin,
            max_zoom,
            &occluders,
            window,
        );
    }

    fn reveal_occluders(
        &self,
        surface: (f32, f32),
        origin: (f32, f32),
        cx: &App,
    ) -> Vec<node_graph::Rect> {
        let measured = *self.overlay_bounds.borrow();
        let mut occluders = Vec::new();
        if let Some(toolbar) = measured
            .toolbar
            .and_then(|bounds| bounds.to_local_rect(origin.0, origin.1))
        {
            occluders.push(toolbar);
        }
        if self.projection.cards().is_empty() {
            return occluders;
        }
        if let Some(zoom_bar) = measured
            .zoom_bar
            .and_then(|bounds| bounds.to_local_rect(origin.0, origin.1))
        {
            occluders.push(zoom_bar);
        }
        let theme = cx.global::<AppTheme>();
        let minimap_visible = surface.0 > 0.0
            && surface.1 > 0.0
            && self.insets.visible_width(surface.0) >= minimap_required_width(theme)
            && self
                .graph
                .read(cx)
                .content_bounds(None)
                .is_some_and(|content| {
                    let (left, visible_width) = self.insets.visible_range(surface.0);
                    let viewport = self.viewport;
                    let view_left = (left - viewport.offset.x) / viewport.zoom;
                    let view_top = -viewport.offset.y / viewport.zoom;
                    let view_right = (left + visible_width - viewport.offset.x) / viewport.zoom;
                    let view_bottom = (surface.1 - viewport.offset.y) / viewport.zoom;
                    let visible = node_graph::Rect::from_corners(
                        node_graph::Point::new(view_left, view_top),
                        node_graph::Point::new(view_right, view_bottom),
                    );
                    !visible.contains_rect(&content)
                });
        if minimap_visible
            && let Some(minimap) = measured
                .minimap
                .and_then(|bounds| bounds.to_local_rect(origin.0, origin.1))
        {
            occluders.push(minimap);
        }
        occluders
    }

    pub fn run_bar(&self) -> &Entity<RunBar> {
        &self.run_bar
    }

    pub fn candidate_strip(&self) -> Option<&Entity<CandidateStrip>> {
        self.candidate_strip.as_ref()
    }

    fn world_under_pointer(&self, window: &Window) -> Option<Point> {
        let pointer = window.mouse_position();
        let (origin_x, origin_y) = self.surface_origin.get()?;
        let x = (f32::from(pointer.x) - origin_x - self.viewport.offset.x) / self.viewport.zoom;
        let y = (f32::from(pointer.y) - origin_y - self.viewport.offset.y) / self.viewport.zoom;
        Point::new(f64::from(x), f64::from(y)).ok()
    }

    pub(crate) fn viewport_center(&self) -> Option<Point> {
        let (width, height) = self.surface_size.get()?;
        let (left, visible_width) = self.insets.visible_range(width);
        let x = (left + visible_width / 2.0 - self.viewport.offset.x) / self.viewport.zoom;
        let y = (height / 2.0 - self.viewport.offset.y) / self.viewport.zoom;
        Point::new(f64::from(x), f64::from(y)).ok()
    }

    fn zoom_by(&self, steps: i32, window: &mut Window) {
        let Some(center) = self.viewport_center() else {
            return;
        };
        let zoom = stepped_zoom(
            self.viewport.zoom,
            steps,
            app::Viewport::MIN_ZOOM as f32,
            app::Viewport::MAX_ZOOM as f32,
        );
        self.center_view_at(center, zoom, window);
    }

    fn zoom_to(&self, zoom: f32, window: &mut Window) {
        let Some(center) = self.viewport_center() else {
            return;
        };
        self.center_view_at(center, zoom, window);
    }

    fn center_view_at(&self, center: Point, zoom: f32, window: &mut Window) {
        let center = node_graph::Point::new(center.x() as f32, center.y() as f32);
        self.controller.center_on(center, Some(zoom), window);
    }

    fn open_menu(
        &mut self,
        at: Option<Point>,
        window: &mut Window,
        cx: &mut Context<Self>,
        build: impl FnOnce(WeakEntity<SemanticCanvasPanel>, bool) -> AppMenu,
    ) {
        if self.document.is_none() {
            return;
        }
        let at = at.or_else(|| self.viewport_center());
        let Some(at) = at else {
            return;
        };
        self.add_at = Some(at);
        self.pending_prompt = None;
        self.pending_role = None;
        let position = self.screen_position(at);
        let panel = cx.weak_entity();
        let has_nodes = !self.projection.cards().is_empty();
        let menu_data = build(panel, has_nodes);
        let menu_entity = PopupMenu::build(window, cx, move |menu, window, cx| {
            menu_data.build_in(menu, window, cx)
        });
        let subscription = cx.subscribe_in(
            &menu_entity,
            window,
            |this, _, _: &DismissEvent, window, cx| {
                this.menu = None;
                this.focus_handle.focus(window, cx);
                cx.notify();
            },
        );
        menu_entity.read(cx).focus_handle(cx).focus(window, cx);
        self.menu = Some(SemanticOverlayMenu {
            position,
            menu: menu_entity,
            _subscription: subscription,
        });
        cx.notify();
    }

    fn open_add_menu(&mut self, at: Option<Point>, window: &mut Window, cx: &mut Context<Self>) {
        self.open_menu(at, window, cx, |panel, has_nodes| {
            add_node_menu(panel, has_nodes)
        });
    }

    fn clipboard_can_paste(&self, cx: &App) -> bool {
        cx.read_from_clipboard()
            .and_then(|item| item.text())
            .is_some_and(|text| !text.trim().is_empty())
    }

    fn open_canvas_context_menu(
        &mut self,
        at: Option<Point>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let can_undo = self.app_state.read(cx).can_undo();
        let can_redo = self.app_state.read(cx).can_redo();
        let can_paste = self.clipboard_can_paste(cx);
        let state = CanvasContextMenuState {
            can_undo,
            can_redo,
            can_paste,
            zoom: self.viewport.zoom,
            snap_to_grid: self.snap_to_grid,
            focus_handle: self.focus_handle.clone(),
        };
        self.open_menu(at, window, cx, move |panel, has_nodes| {
            canvas_context_menu(panel, has_nodes, state)
        });
    }

    fn open_node_menu(
        &mut self,
        node: node_graph::NodeId,
        position: node_graph::Point,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Ok(node_id) = NodeId::parse(node.as_str()) else {
            return;
        };
        let graph_node = node_graph::NodeId::new(node.as_str().to_owned());
        if !self.selection.contains_node(&graph_node) {
            self.selection = Selection::new(std::iter::once(node.clone()), std::iter::empty());
            self.raise_nodes(vec![graph_node.clone()], cx);
            self.sync_generation_targets(cx);
        }
        let base = self.edit_base(cx);
        self.edit_base = Some(base);
        let card = self.projection.card(&node_id).cloned();
        let derived = card.as_ref().is_some_and(SemanticCard::derived);
        let address = card
            .as_ref()
            .and_then(|card| card.address().map(str::to_owned));
        let multi = self.selection.nodes().len() > 1;
        let plain_media = card
            .as_ref()
            .filter(|card| card.card_type() == SemanticCardType::Media)
            .map(|card| PlainMediaMenu {
                node: node_id.clone(),
                kind: card.media_kind().unwrap_or(MediaNodeKind::Image),
                empty: card.media_empty(),
                address: card.address().map(str::to_owned),
            });
        let media = card.as_ref().and_then(card_plugin_media_type);
        let plugin_actions = if !multi && media.is_some() {
            card.as_ref()
                .and_then(|card| card.address())
                .and_then(|address| app::SymbolId::parse(address).ok())
                .and_then(|symbol| self.app_state.read(cx).plugin_node_actions(&symbol).ok())
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let panel = cx.weak_entity();
        let entity_action = if multi {
            None
        } else {
            address
                .as_deref()
                .and_then(|address| entity_generation_action(&self.app_state, address, cx))
        };
        let keyframe_target = !multi && self.keyframe_target().is_some();
        let menu_entity = PopupMenu::build(window, cx, move |menu, window, cx| {
            node_menu(
                panel.clone(),
                plain_media.clone(),
                address.clone(),
                multi,
                plugin_actions.clone(),
                entity_action.clone(),
                keyframe_target,
                derived,
            )
            .build_in(menu, window, cx)
        });
        let subscription = cx.subscribe_in(
            &menu_entity,
            window,
            |this, _, _: &DismissEvent, window, cx| {
                this.menu = None;
                this.focus_handle.focus(window, cx);
                cx.notify();
            },
        );
        menu_entity.read(cx).focus_handle(cx).focus(window, cx);
        self.pending_prompt = None;
        self.pending_role = None;
        let position = Point::new(f64::from(position.x), f64::from(position.y))
            .map_or(position, |at| self.screen_position(at));
        self.menu = Some(SemanticOverlayMenu {
            position,
            menu: menu_entity,
            _subscription: subscription,
        });
        cx.notify();
    }

    fn screen_position(&self, at: Point) -> node_graph::Point {
        node_graph::Point::new(
            (at.x() as f32) * self.viewport.zoom + self.viewport.offset.x,
            (at.y() as f32) * self.viewport.zoom + self.viewport.offset.y,
        )
    }

    fn handle_library_drop(
        &mut self,
        addresses: Vec<String>,
        at: Option<Point>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(at) = at.or_else(|| self.viewport_center()) else {
            return;
        };
        let Some(address) = addresses.first().cloned() else {
            return;
        };
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned() else {
            return;
        };
        let category = snapshot.resolve_row(&address).map(SymbolRow::category);
        if !matches!(
            category,
            Some(SymbolCategory::Entity) | Some(SymbolCategory::Variant)
        ) {
            self.show_notice(t!("canvas.semantic.drop.invalid").into(), cx);
            return;
        }
        self.open_menu(Some(at), window, cx, move |panel, _| {
            library_drop_menu(panel, &address)
        });
    }

    fn create_generation_node_with_object(
        &mut self,
        address: String,
        kind: app::GenerationKind,
        cx: &mut Context<Self>,
    ) {
        let Some(at) = self.add_at.take() else {
            return;
        };
        let Ok(epoch) = self.app_state.read(cx).handle().project_epoch() else {
            return;
        };
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned() else {
            return;
        };
        let Some(row) = snapshot.resolve_row(&address) else {
            return;
        };
        let kind_label = match kind {
            app::GenerationKind::Image => t!("canvas.semantic.generation.image"),
            app::GenerationKind::Video => t!("canvas.semantic.generation.video"),
            app::GenerationKind::Audio => t!("canvas.semantic.generation.audio"),
            _ => t!("canvas.semantic.generation.image"),
        };
        let name = format!("{} {}", row.display_name(), kind_label);
        let mut request = app::SemanticGenerationNodeRequest::new(epoch, name, kind);
        match row.category() {
            SymbolCategory::Entity | SymbolCategory::Variant => {
                let primary_image = row.media_source().is_some()
                    && row
                        .media_type()
                        .is_some_and(|media_type| media_type.is_image() || media_type.is_video());
                if primary_image {
                    request = request.with_input(app::InputBinding::new(
                        "reference-image",
                        format!("{address}#image"),
                    ));
                } else if kind == app::GenerationKind::Image {
                    request = request.with_prompt(entity_image_prompt(
                        snapshot.core(),
                        row.root(),
                        row.members()
                            .first()
                            .map_or(app::SymbolId::DEFAULT_VARIANT, |variant| variant.as_str()),
                        row.entity_kind(),
                    ));
                } else {
                    request = request.with_prompt(format!("@{{{address}#desc}}"));
                }
            }
            SymbolCategory::Project
            | SymbolCategory::Document
            | SymbolCategory::Section
            | SymbolCategory::Media
            | SymbolCategory::GenerationNode
            | SymbolCategory::TimeMarker => return,
            _ => return,
        }
        let actions = self.actions(cx);
        cx.spawn(async move |this, cx| {
            let result = actions.create_generation_node_and_mount(request, at).await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| match result {
                    Ok(receipt) => {
                        let address = receipt.id().as_str().to_owned();
                        panel.reload(cx);
                        cx.emit(SemanticCanvasEvent::OpenInspectorAndFocusPrompt(
                            SemanticInspectorTarget::Address(address),
                        ));
                    }
                    Err(error) => {
                        panel.handle_canvas_edit_error("canvas.semantic.create", error, cx);
                    }
                });
            }
        })
        .detach();
    }

    fn create_placeholder_media(&mut self, kind: MediaNodeKind, cx: &mut Context<Self>) {
        let Some(at) = self.add_at.take() else {
            return;
        };
        let actions = self.actions(cx);
        cx.spawn(async move |this, cx| {
            let result = actions.create_placeholder_media_node(kind, at).await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| match result {
                    Ok(_) => panel.reload(cx),
                    Err(error) => {
                        panel.handle_canvas_edit_error("canvas.semantic.media.create", error, cx);
                    }
                });
            }
        })
        .detach();
    }

    fn import_media_files(&mut self, sources: Vec<PathBuf>, at: Point, cx: &mut Context<Self>) {
        if sources.is_empty() {
            return;
        }
        let actions = self.actions(cx);
        cx.spawn(async move |this, cx| {
            let result = actions.import_media_files(sources, at).await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| match result {
                    Ok(_) => panel.reload(cx),
                    Err(error) => {
                        panel.handle_canvas_edit_error("canvas.semantic.media.import", error, cx);
                    }
                });
            }
        })
        .detach();
    }

    fn replace_media_file_from_path(
        &mut self,
        node: NodeId,
        source: PathBuf,
        kind: MediaNodeKind,
        cx: &mut Context<Self>,
    ) {
        let actions = self.actions(cx);
        cx.spawn(async move |this, cx| {
            let result = actions.replace_media_file(node, source, Some(kind)).await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| match result {
                    Ok(_) => panel.reload(cx),
                    Err(error) => {
                        panel.handle_canvas_edit_error("canvas.semantic.media.replace", error, cx);
                    }
                });
            }
        })
        .detach();
    }

    fn pick_media_file_for_node(
        &mut self,
        node: NodeId,
        kind: MediaNodeKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = handle.select_file().await;
            if let Err(error) = this.update_in(cx, |panel, window, cx| match result {
                Ok(Some(path)) => {
                    if media_kind_for_path(&path) == Some(kind) {
                        panel.replace_media_file_from_path(node.clone(), path, kind, cx);
                    } else {
                        Toast::error(t!("canvas.semantic.media.kind_mismatch").into_owned())
                            .push(window, cx);
                    }
                }
                Ok(None) => {}
                Err(error) => ErrorCenter::report("canvas.semantic.media.pick", error, cx),
            }) {
                logging::debug!(reason = %error, "canvas media picker update dropped");
            }
        })
        .detach();
    }

    fn pick_media_files_to_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.add_at.take().or_else(|| self.viewport_center()) else {
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = handle.select_files().await;
            if let Err(error) = this.update_in(cx, |panel, window, cx| match result {
                Ok(Some(paths)) => {
                    let mut accepted = Vec::new();
                    let mut skipped = 0usize;
                    for path in paths {
                        if media_kind_for_path(&path).is_some() {
                            accepted.push(path);
                        } else {
                            skipped = skipped.saturating_add(1);
                        }
                    }
                    if skipped > 0 || accepted.is_empty() {
                        Toast::error(t!("canvas.semantic.media.unsupported").into_owned())
                            .push(window, cx);
                    }
                    if !accepted.is_empty() {
                        panel.import_media_files(accepted, at, cx);
                    }
                }
                Ok(None) => {}
                Err(error) => ErrorCenter::report("canvas.semantic.media.pick", error, cx),
            }) {
                logging::debug!(reason = %error, "canvas media import picker update dropped");
            }
        })
        .detach();
    }

    fn open_media_rename(
        &mut self,
        node: NodeId,
        current: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .rename
            .as_ref()
            .is_some_and(|rename| rename.node == node)
        {
            return;
        }
        let input = cx.new(|cx| InputState::new(window, cx).default_value(current.clone()));
        input.update(cx, |input, cx| {
            input.set_selected_range(0..current.len(), cx);
        });
        let focus = input.read(cx).focus_handle(cx);
        let subscription =
            cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } => {
                    this.commit_media_rename(window, true, cx);
                }
                InputEvent::Blur => {
                    this.commit_media_rename(window, false, cx);
                }
                InputEvent::Focus => cx.notify(),
            });
        self.rename = Some(CanvasRenameState {
            node,
            original_title: current.to_string(),
            input,
            _subscription: subscription,
        });
        window.focus(&focus, cx);
        cx.notify();
    }

    fn rename_selected_card(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let [id] = self.selection.nodes() else {
            return;
        };
        let Some(node) = NodeId::parse(id.as_str()).ok() else {
            return;
        };
        let Some(card) = self.projection.card(&node) else {
            return;
        };
        if card.derived() || card.card_type() != SemanticCardType::Media || card.media_empty() {
            return;
        }
        let title = card.title().clone();
        self.open_media_rename(node, title, window, cx);
    }

    fn cancel_media_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.rename.take().is_some() {
            self.focus_handle.focus(window, cx);
            cx.notify();
        }
    }

    fn commit_media_rename(&mut self, window: &mut Window, refocus: bool, cx: &mut Context<Self>) {
        let Some(rename) = self.rename.take() else {
            return;
        };
        let label = rename.input.read(cx).value().trim().to_owned();
        if refocus {
            self.focus_handle.focus(window, cx);
        }
        let has_label = self
            .document
            .as_ref()
            .and_then(|document| document.node(&rename.node))
            .is_some_and(|node| match node.data() {
                CanvasNodeData::Media(media) => media.label().is_some(),
                _ => false,
            });
        let changed = if label.is_empty() {
            has_label
        } else {
            label != rename.original_title.trim()
        };
        if changed {
            self.rename_media_node(rename.node, label, cx);
        }
        cx.notify();
    }

    fn rename_media_node(&mut self, node: NodeId, label: String, cx: &mut Context<Self>) {
        let actions = self.actions(cx);
        cx.spawn(async move |this, cx| {
            let result = actions.rename_media_label(node, label).await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| match result {
                    Ok(_) => panel.reload(cx),
                    Err(error) => {
                        panel.handle_canvas_edit_error("canvas.semantic.media.rename", error, cx);
                    }
                });
            }
        })
        .detach();
    }

    fn request_delete_generation_node(
        &mut self,
        node: NodeId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(scope) = crate::state::app_state::canvas_scope_for_path(&self.path) else {
            return;
        };
        let Ok(symbol) = SymbolId::parse(node.as_str()) else {
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        let epoch = handle.project_epoch().ok();
        let key = NodeKey::new(scope, symbol);
        cx.spawn_in(window, async move |this, cx| {
            let result = handle.semantic_symbol_delete_impact(&key).await;
            if handle.project_epoch().ok() != epoch {
                return;
            }
            if let Err(error) = this.update_in(cx, |panel, window, cx| match result {
                Ok(impact) if impact.reference_count() == 0 => {
                    panel.delete_cards(vec![node.clone()], window, cx);
                }
                Ok(impact) => panel.open_delete_generation_dialog(impact, node.clone(), window, cx),
                Err(error) => ErrorCenter::report("canvas.semantic.library_delete", error, cx),
            }) {
                logging::debug!(reason = %error, "canvas generation delete impact update dropped");
            }
        })
        .detach();
    }

    fn open_delete_generation_dialog(
        &mut self,
        impact: app::SemanticSymbolDeleteImpact,
        node: NodeId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let display_name = impact.display_name().to_owned();
        let references = crate::format::integer(impact.reference_count() as i64);
        let panel = cx.weak_entity();
        let handle = self.app_state.read(cx).handle().clone();
        let epoch = handle.project_epoch().ok();
        let body = t!(
            "canvas.semantic.library_delete.body",
            name = display_name.clone(),
            references = references
        )
        .into_owned();
        let title = t!(
            "canvas.semantic.library_delete.title",
            name = display_name.clone()
        )
        .into_owned();
        window.open_app_dialog(cx, move |_, _| {
            let delete_panel = panel.clone();
            let delete_node = node.clone();
            let handle = handle.clone();
            let epoch = epoch.clone();
            AppDialog::new("canvas-delete-generation-node")
                .variant(DialogVariant::Destructive)
                .size(DialogSize::Small)
                .title(title.clone())
                .subtitle(body.clone())
                .actions(
                    DialogActions::new()
                        .cancel(t!("shell.action.cancel"))
                        .primary(t!("canvas.semantic.library_delete.confirm")),
                )
                .on_confirm(move |_, window, cx| {
                    if let Some(panel) = delete_panel.upgrade()
                        && handle.project_epoch().ok() == epoch
                    {
                        let node = delete_node.clone();
                        panel.update(cx, |panel, cx| {
                            panel.delete_cards(vec![node], window, cx);
                        });
                    }
                    true
                })
        });
    }

    fn open_delete_cards_dialog(
        &mut self,
        nodes: Vec<NodeId>,
        names: Vec<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let count = crate::format::integer(nodes.len() as i64);
        let panel = cx.weak_entity();
        let handle = self.app_state.read(cx).handle().clone();
        let epoch = handle.project_epoch().ok();
        window.open_app_dialog(cx, move |_, cx| {
            let confirm = panel.clone();
            let nodes = nodes.clone();
            let handle = handle.clone();
            let epoch = epoch.clone();
            let hold = HoldToConfirmButton::new(
                "canvas-delete-cards-hold",
                t!("canvas.semantic.unmount.hold", count = count.clone()),
            )
            .on_confirm(move |window, cx| {
                window.close_dialog(cx);
                if let Some(panel) = confirm.upgrade()
                    && handle.project_epoch().ok() == epoch
                {
                    panel.update(cx, |panel, cx| {
                        panel.delete_cards(nodes.clone(), window, cx)
                    });
                }
            });
            AppDialog::new("canvas-delete-cards")
                .variant(DialogVariant::Destructive)
                .size(DialogSize::Small)
                .title(t!("canvas.semantic.unmount.title", count = count.clone()))
                .actions(DialogActions::new().cancel(t!("shell.action.cancel")))
                .child(
                    v_flex()
                        .id("canvas-delete-cards-names")
                        .max_h(cx.global::<AppTheme>().style.space.panel_padding * 8.)
                        .overflow_y_scroll()
                        .children(names.iter().cloned().map(|name| div().child(name))),
                )
                .child(hold)
        });
    }

    fn delete_cards(&mut self, nodes: Vec<NodeId>, window: &mut Window, cx: &mut Context<Self>) {
        let nodes: Vec<NodeId> = nodes
            .into_iter()
            .filter(|id| self.projection.card(id).is_some_and(|card| !card.derived()))
            .collect();
        if nodes.is_empty() {
            return;
        }
        let generation_nodes = nodes
            .iter()
            .filter(|id| {
                self.projection
                    .card(id)
                    .is_some_and(|card| card.generation().is_some())
            })
            .cloned()
            .collect::<Vec<_>>();
        let freeform_nodes = nodes
            .into_iter()
            .filter(|id| !generation_nodes.contains(id))
            .collect::<Vec<_>>();
        if generation_nodes.is_empty() {
            self.unmount_nodes(freeform_nodes, window, cx);
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        let path = self.path.clone();
        let project = self.project_identity(cx);
        let count = generation_nodes.len() + freeform_nodes.len();
        cx.spawn_in(window, async move |this, cx| {
            let result = handle
                .delete_canvas_cards(
                    path.clone(),
                    generation_nodes,
                    freeform_nodes,
                    Default::default(),
                )
                .await
                .map(|_| ());
            if let Err(error) = this.update_in(cx, |panel, window, cx| {
                if panel.project_identity(cx) != project {
                    return;
                }
                match result {
                    Ok(()) => {
                        panel.reload(cx);
                        let panel = cx.weak_entity();
                        Toast::success(t!(
                            "canvas.semantic.unmount.done",
                            count = crate::format::integer(count as i64)
                        ))
                        .action(t!("shell.action.undo"), move |_, cx| {
                            if let Some(panel) = panel.upgrade() {
                                panel.update(cx, |panel, cx| panel.undo(cx));
                            }
                        })
                        .push(window, cx);
                    }
                    Err(error) => {
                        panel.handle_canvas_edit_error("canvas.semantic.unmount", error, cx);
                    }
                }
            }) {
                logging::debug!(reason = ?error, "canvas window released before delete completed");
            }
        })
        .detach();
    }

    fn open_media_preview(
        &mut self,
        node: &NodeId,
        item: MediaItem,
        title: SharedString,
        origin_rect: Option<Bounds<Pixels>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match item.asset_type() {
            app::AssetType::Image => {
                self.open_image_preview(node, item, title, window, cx);
                return;
            }
            app::AssetType::Video | app::AssetType::Audio => {
                self.open_playback_preview(node, item, title, window, cx);
                return;
            }
            _ => {}
        }
        let handle = self.app_state.read(cx).handle().clone();
        let origin = origin_rect.and_then(|bounds| {
            let presentation = self
                .thumbnails
                .borrow()
                .get(node)
                .filter(|thumbnail| thumbnail.request.item.id() == item.id())?
                .presentation
                .clone()?;
            let panel = cx.weak_entity();
            let node = node.clone();
            let item_id = item.id().clone();
            let focus = window
                .focused(cx)
                .unwrap_or_else(|| self.focus_handle.clone());
            Some(
                ViewerOrigin::new(item_id.clone(), bounds, focus)
                    .thumbnail(presentation)
                    .current_bounds(move |_, cx| {
                        let panel = panel.upgrade()?;
                        let panel = panel.read(cx);
                        if panel.loading {
                            return None;
                        }
                        let thumbnails = panel.thumbnails.borrow();
                        let thumbnail = thumbnails.get(&node)?;
                        let ready = thumbnail.request.item.id() == &item_id
                            && thumbnail.presentation.is_some();
                        ready.then_some(thumbnail.bounds)
                    }),
            )
        });
        let result =
            crate::home::asset_viewer::open_image_viewer(handle, vec![item], 0, origin, window, cx);
        match result {
            ViewerOpenResult::Opened
            | ViewerOpenResult::Empty
            | ViewerOpenResult::OverlayActive => {}
            ViewerOpenResult::HostUnavailable => {
                self.show_notice(t!("canvas.semantic.preview_unavailable").into(), cx);
            }
        }
    }

    fn open_image_preview(
        &mut self,
        node: &NodeId,
        item: MediaItem,
        title: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        stop_current(cx);
        let cache = self.thumbnail_cache.clone();
        let theme = cx.global::<AppTheme>().clone();
        let viewport = window.viewport_size();
        let cached_natural = self
            .thumbnails
            .borrow()
            .get(node)
            .and_then(|thumbnail| thumbnail.presentation.as_ref())
            .and_then(|presentation| presentation.image_metadata())
            .cloned()
            .or_else(|| {
                let probe = ThumbnailRequest::new(
                    item.clone(),
                    gpui_kit::Size {
                        width: px(1.0),
                        height: px(1.0),
                    },
                    1.0,
                    MediaFit::Contain,
                    DecodeTier::Viewer,
                );
                cache
                    .read(cx)
                    .presentation(&probe)
                    .image_metadata()
                    .cloned()
            })
            .and_then(|metadata| metadata.oriented_size());
        let natural = cached_natural.unwrap_or(viewport);
        let display = preview_display_size(natural, viewport, &theme);
        let request = ThumbnailRequest::new(
            item,
            display,
            window.scale_factor(),
            MediaFit::Contain,
            DecodeTier::Viewer,
        );
        self.preview_request.borrow_mut().replace(request.clone());
        let dialog_size = preview_dialog_size(display, viewport, &theme);
        let max_height = dialog_size.height;
        let preview_view = cx.new(|cx| MediaPreview::new(cache, request, display, cx));
        let dialog_id = SharedString::from(format!("canvas-image-preview-{}", node.as_str()));
        let panel = cx.weak_entity();
        let preview_request = self.preview_request.clone();
        window.open_app_dialog(cx, move |_, _| {
            let panel = panel.clone();
            let preview_request = preview_request.clone();
            AppDialog::new(dialog_id.clone())
                .title(title.clone())
                .width(dialog_size.width)
                .max_h(max_height)
                .actions(DialogActions::new().cancel(t!("shell.action.close")))
                .child(preview_view.clone())
                .on_cancel(move |_, _, cx| {
                    preview_request.borrow_mut().take();
                    if let Some(panel) = panel.upgrade() {
                        panel.update(cx, |_, cx| cx.notify());
                    }
                })
        });
        cx.notify();
    }

    fn open_playback_preview(
        &mut self,
        node: &NodeId,
        item: MediaItem,
        title: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let handle = self.app_state.read(cx).handle().clone();
        let source = item.source().clone();
        let asset_type = item.asset_type();
        let dialog_id = format!("canvas-playback-preview-{}", node.as_str());
        cx.spawn_in(window, async move |this, cx| {
            let Some(path) = resolve_source_path(Some(&handle), &source).await else {
                if let Some(this) = this.upgrade() {
                    this.update(cx, |panel, cx| {
                        panel.show_notice(
                            t!("canvas.semantic.preview_unavailable").into(),
                            cx,
                        );
                    });
                }
                return;
            };
            let result = cx.update(|window, cx| {
                let kind = match asset_type {
                    app::AssetType::Video => PlaybackKind::Video,
                    app::AssetType::Audio => PlaybackKind::Audio,
                    _ => return,
                };
                let source = PlaybackSource::new(path)
                    .label(title.clone())
                    .origin(PlaybackOrigin::Viewer);
                open_playback_preview_dialog(
                    dialog_id.clone(),
                    title.clone(),
                    kind,
                    source,
                    window,
                    cx,
                );
            });
            if let Err(error) = result {
                logging::debug!(reason = %error, "canvas playback preview dropped");
            }
        })
        .detach();
    }

    fn undo(&mut self, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        let timer = ScopedTimer::start();
        cx.spawn(async move |this, cx| match handle.undo_project().await {
            Ok(Some(_)) => {
                if let Some(this) = this.upgrade() {
                    this.update(cx, |panel, cx| {
                        let nodes = panel.graph.read(cx).node_count();
                        panel
                            .perf
                            .record_history(HistoryKind::Undo, timer.elapsed(), nodes);
                        panel.reload(cx);
                    });
                }
            }
            Ok(None) => {}
            Err(error) => {
                cx.update(|cx| ErrorCenter::report("canvas.undo", error, cx));
            }
        })
        .detach();
    }

    fn redo(&mut self, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        let timer = ScopedTimer::start();
        cx.spawn(async move |this, cx| match handle.redo_project().await {
            Ok(Some(_)) => {
                if let Some(this) = this.upgrade() {
                    this.update(cx, |panel, cx| {
                        let nodes = panel.graph.read(cx).node_count();
                        panel
                            .perf
                            .record_history(HistoryKind::Redo, timer.elapsed(), nodes);
                        panel.reload(cx);
                    });
                }
            }
            Ok(None) => {}
            Err(error) => {
                cx.update(|cx| ErrorCenter::report("canvas.redo", error, cx));
            }
        })
        .detach();
    }

    fn arrange_canvas(
        &mut self,
        scope: Option<ArrangeScope>,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let Some(document) = self.effective_document() else {
            return;
        };
        let scope = match scope {
            Some(scope) => scope,
            None => {
                let roots = selection_roots(&self.projection, &self.selection);
                if roots.len() >= 2 {
                    ArrangeScope::SmartSelection(roots)
                } else {
                    ArrangeScope::All
                }
            }
        };
        let snapshot = self.app_state.read(cx).semantic_snapshot().cloned();
        let Some(plan) = self.plan_arrangement(
            &document,
            &self.projection,
            snapshot.as_deref(),
            scope.clone(),
            cx,
        ) else {
            return;
        };
        if plan.film_order_conflict {
            self.show_film_order_notice(cx);
            return;
        }
        if plan.patches.is_empty() {
            return;
        }
        let count = plan.patches.len();
        self.queue_canvas_edit(
            plan.patches,
            Some(ArrangeRequest {
                scope,
                input_nodes: plan.input_nodes,
                retried: false,
            }),
            cx,
        );
        logging::debug!(action = "canvas.arrange", count = count);
        if let Some(window) = window {
            self.fit_to_view(window);
        }
    }

    fn plan_arrangement(
        &self,
        document: &CanvasDocument,
        projection: &SemanticProjection,
        snapshot: Option<&SemanticSnapshot>,
        scope: ArrangeScope,
        cx: &App,
    ) -> Option<ArrangementPlan> {
        let node_padding = cx
            .try_global::<AppTheme>()
            .map_or(0.0, |theme| f32::from(theme.style.space.node_padding));
        let stored_cards: Vec<&SemanticCard> = projection
            .cards()
            .iter()
            .filter(|card| !card.derived())
            .collect();
        let input_nodes = stored_cards
            .iter()
            .map(|card| card.id().clone())
            .collect::<HashSet<_>>();
        let mut measured = Vec::with_capacity(stored_cards.len());
        for card in &stored_cards {
            let graph_id = node_graph::NodeId::new(card.id().as_str().to_owned());
            let signature = self.card_size_signature(card, cx);
            let stored = self.node_sizes.get(&graph_id);
            let size = match stored {
                Some((size, stored)) if *stored == signature => {
                    app::Size::new(f64::from(size.width), f64::from(size.height)).ok()
                }
                _ => None,
            }
            .or_else(|| {
                card.size().and_then(|size| {
                    app::Size::new(f64::from(size.width), f64::from(size.height)).ok()
                })
            })
            .or_else(|| app::Size::new(256.0 + f64::from(node_padding) * 2.0, 140.0).ok());
            if let Some(size) = size {
                measured.push((card.id().clone(), size));
            }
        }
        let placement_patches: Vec<ViewPatch> = stored_cards
            .iter()
            .filter(|card| {
                document.node(card.id()).is_none() && document.layout(card.id()).is_none()
            })
            .map(|card| ViewPatch::SetLayout {
                layout: app::NodeLayout::new(card.id().clone(), card.position()),
            })
            .collect();
        let mut document_patches = placement_patches.clone();
        document_patches.extend(
            document
                .layouts()
                .iter()
                .filter(|layout| !input_nodes.contains(layout.id()))
                .map(|layout| ViewPatch::RemoveNode {
                    node: layout.id().clone(),
                }),
        );
        let arrangement_document = if document_patches.is_empty() {
            document.clone()
        } else {
            canvas_after_patches(document, &document_patches).unwrap_or_else(|| document.clone())
        };
        let lines = projection
            .lines()
            .iter()
            .filter(|line| {
                projection
                    .card(line.source())
                    .is_some_and(|card| !card.derived())
                    && projection
                        .card(line.target())
                        .is_some_and(|card| !card.derived())
            })
            .map(|line| {
                let has_role = |name: &str| line.roles().iter().any(|role| role == name);
                app::CanvasProjectionLine::new(
                    line.source().clone(),
                    line.target().clone(),
                    match line.purpose() {
                        ProjectionPurpose::Input if has_role("first-frame") => {
                            app::CanvasProjectionPurpose::FirstFrame
                        }
                        ProjectionPurpose::Input if has_role("last-frame") => {
                            app::CanvasProjectionPurpose::LastFrame
                        }
                        ProjectionPurpose::Input => app::CanvasProjectionPurpose::StructuralInput,
                        ProjectionPurpose::Prompt => app::CanvasProjectionPurpose::Prompt,
                        ProjectionPurpose::Sequence => app::CanvasProjectionPurpose::Sequence,
                    },
                )
            })
            .collect::<Vec<_>>();
        let reference_links = projection
            .lines()
            .iter()
            .filter(|line| {
                projection
                    .card(line.source())
                    .is_some_and(SemanticCard::derived)
            })
            .map(|line| (line.source().clone(), line.target().clone()))
            .collect::<Vec<_>>();
        let hints = stored_cards
            .iter()
            .map(|card| {
                (
                    card.id().clone(),
                    NodeLayoutHint::new(semantic_card_role(card, snapshot))
                        .with_sort_key(card.title().to_string().to_lowercase()),
                )
            })
            .collect::<Vec<_>>();
        let arrangement = arrangement_document
            .arrangement_input(scope, &measured, &lines)
            .map(|input| {
                input
                    .with_node_hints(&hints)
                    .with_reference_links(reference_links)
                    .with_snap_grid(self.snap_to_grid.then_some(8.0))
            })
            .and_then(|input| input.compute())
            .and_then(|arrangement| {
                let film_order_conflict = arrangement.film_order_conflict();
                let patches = arrangement.into_patches(&arrangement_document)?;
                Ok((patches, film_order_conflict))
            });
        match arrangement {
            Ok((mut patches, film_order_conflict)) => {
                if !patches.is_empty() {
                    patches.extend(unplaced_card_patches(&placement_patches, &patches));
                }
                Some(ArrangementPlan {
                    patches,
                    input_nodes,
                    film_order_conflict,
                })
            }
            Err(error) => {
                logging::debug!(reason = ?error, "canvas.arrange_failed");
                None
            }
        }
    }

    fn retry_arrange(&mut self, request: &ArrangeRequest, cx: &mut Context<Self>) {
        let Some(document) = self.document.clone() else {
            self.show_arrange_again_notice(request.scope.clone(), cx);
            self.flush_queued_canvas_edits(cx);
            return;
        };
        let snapshot = self
            .app_state
            .read(cx)
            .handle()
            .semantic_snapshot()
            .ok()
            .or_else(|| self.app_state.read(cx).semantic_snapshot().cloned());
        let Some(snapshot) = snapshot else {
            self.show_arrange_again_notice(request.scope.clone(), cx);
            self.flush_queued_canvas_edits(cx);
            return;
        };
        let projection = project_semantic_canvas(&document, snapshot.as_ref());
        let Some(plan) = self.plan_arrangement(
            &document,
            &projection,
            Some(snapshot.as_ref()),
            request.scope.clone(),
            cx,
        ) else {
            self.show_arrange_again_notice(request.scope.clone(), cx);
            self.flush_queued_canvas_edits(cx);
            return;
        };
        if plan.film_order_conflict {
            self.show_film_order_notice(cx);
        }
        if plan.patches.is_empty() {
            self.flush_queued_canvas_edits(cx);
            cx.notify();
            return;
        }
        let Some(revision) = self.revision.clone() else {
            self.show_arrange_again_notice(request.scope.clone(), cx);
            self.flush_queued_canvas_edits(cx);
            return;
        };
        let retry = ArrangeRequest {
            scope: request.scope.clone(),
            input_nodes: plan.input_nodes,
            retried: true,
        };
        self.start_canvas_edit(
            plan.patches,
            revision,
            Some(document),
            Some(retry),
            cx,
        );
    }

    fn raise_nodes(&mut self, nodes: Vec<node_graph::NodeId>, cx: &mut Context<Self>) {
        if nodes.is_empty() {
            return;
        }
        let raised = self.graph.update(cx, |graph, _| graph.raise_nodes(&nodes));
        if raised {
            cx.notify();
        }
    }

    fn queue_canvas_edit(
        &mut self,
        patches: Vec<ViewPatch>,
        arrange: Option<ArrangeRequest>,
        cx: &mut Context<Self>,
    ) {
        if patches.is_empty() {
            return;
        }
        if self.canvas_edit_in_flight {
            let move_only = self.queued_canvas_edits.iter().all(is_move_patch)
                && patches.iter().all(is_move_patch);
            self.queued_canvas_edits.extend(patches);
            if move_only {
                coalesce_move_patches(&mut self.queued_canvas_edits);
            }
            if arrange.is_some() {
                self.queued_arrange = arrange;
            }
            self.refresh_projection(cx);
            cx.notify();
            return;
        }
        let base = self.current_edit_base(cx);
        if base.project.is_some() && base.project != self.project_identity(cx) {
            self.reload(cx);
            return;
        }
        let Some(revision) = base.revision else {
            self.reload(cx);
            return;
        };
        let document = self.document.clone();
        self.start_canvas_edit(patches, revision, document, arrange, cx);
    }

    fn start_canvas_edit(
        &mut self,
        patches: Vec<ViewPatch>,
        revision: app::FileRevision,
        base_document: Option<Arc<CanvasDocument>>,
        arrange: Option<ArrangeRequest>,
        cx: &mut Context<Self>,
    ) {
        self.canvas_edit_generation = self.canvas_edit_generation.wrapping_add(1);
        let edit_generation = self.canvas_edit_generation;
        self.canvas_edit_in_flight = true;
        self.in_flight_canvas_edits = patches.clone();
        self.refresh_projection(cx);
        cx.notify();
        let actions = self.actions(cx);
        let project = self.project_identity(cx);
        let applied = patches.clone();
        let base_revision = revision.clone();
        cx.spawn(async move |this, cx| {
            let result = actions.move_nodes(patches, revision).await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    if panel.canvas_edit_generation != edit_generation {
                        return;
                    }
                    panel.canvas_edit_in_flight = false;
                    panel.in_flight_canvas_edits.clear();
                    if panel.project_identity(cx) != project {
                        panel.queued_canvas_edits.clear();
                        panel.queued_arrange = None;
                        panel.refresh_projection(cx);
                        cx.notify();
                        return;
                    }
                    match result {
                        Ok(receipt) => {
                            if let Some(request) = arrange.as_ref().filter(|request| {
                                !request.retried
                                    && receipt_has_new_nodes(&receipt, &request.input_nodes)
                            }) {
                                if panel.adopt_canvas_edit(
                                    &receipt,
                                    &applied,
                                    base_document.as_ref(),
                                    &base_revision,
                                    cx,
                                ) {
                                    panel.retry_arrange(request, cx);
                                } else {
                                    panel.show_arrange_again_notice(
                                        request.scope.clone(),
                                        cx,
                                    );
                                    panel.refresh_projection(cx);
                                    cx.notify();
                                }
                                return;
                            }
                            let exhausted_scope = arrange
                                .as_ref()
                                .filter(|request| {
                                    request.retried
                                        && receipt_has_new_nodes(&receipt, &request.input_nodes)
                                })
                                .map(|request| request.scope.clone());
                            let adopted = panel.adopt_canvas_edit(
                                &receipt,
                                &applied,
                                base_document.as_ref(),
                                &base_revision,
                                cx,
                            );
                            if let Some(scope) = exhausted_scope {
                                panel.show_arrange_again_notice(scope, cx);
                            } else if !receipt.skipped_nodes().is_empty() {
                                panel.show_transient_notice(
                                    t!("canvas.semantic.notice.assistant_skipped_positions").into(),
                                    cx,
                                );
                            }
                            if adopted {
                                panel.flush_queued_canvas_edits(cx);
                            } else {
                                panel.refresh_projection(cx);
                                cx.notify();
                            }
                        }
                        Err(error) => {
                            panel.queued_canvas_edits.clear();
                            panel.queued_arrange = None;
                            if is_canvas_revision_conflict(&error) {
                                panel.reload_after_conflict(cx);
                                if let Some(request) = arrange
                                    .as_ref()
                                    .filter(|request| request.retried)
                                {
                                    panel.show_arrange_again_notice(
                                        request.scope.clone(),
                                        cx,
                                    );
                                } else {
                                    panel.show_transient_notice(
                                        t!("canvas.semantic.notice.change_not_applied").into(),
                                        cx,
                                    );
                                }
                            } else {
                                ErrorCenter::report("canvas.semantic.move", error, cx);
                            }
                            panel.refresh_projection(cx);
                            cx.notify();
                        }
                    }
                });
            }
        })
        .detach();
    }

    fn flush_queued_canvas_edits(&mut self, cx: &mut Context<Self>) {
        if self.canvas_edit_in_flight || self.queued_canvas_edits.is_empty() {
            return;
        }
        if self.document_project != self.project_identity(cx) {
            self.queued_canvas_edits.clear();
            self.queued_arrange = None;
            self.refresh_projection(cx);
            cx.notify();
            return;
        }
        let Some(revision) = self.revision.clone() else {
            self.queued_canvas_edits.clear();
            self.queued_arrange = None;
            self.reload(cx);
            self.refresh_projection(cx);
            cx.notify();
            return;
        };
        let patches = std::mem::take(&mut self.queued_canvas_edits);
        let arrange = self.queued_arrange.take();
        let document = self.document.clone();
        self.start_canvas_edit(patches, revision, document, arrange, cx);
    }

    fn adopt_canvas_edit(
        &mut self,
        receipt: &app::SemanticCanvasReceipt,
        patches: &[ViewPatch],
        base_document: Option<&Arc<CanvasDocument>>,
        base_revision: &app::FileRevision,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(edit_base) = &mut self.edit_base
            && edit_base.revision.as_ref() == Some(base_revision)
        {
            edit_base.revision = Some(receipt.revision().clone());
        }
        if let Some(latest) = receipt.shared_latest_document() {
            self.load_sequence.begin();
            self.document = Some(latest);
            self.revision = Some(receipt.revision().clone());
            self.refresh_projection(cx);
            cx.notify();
            return true;
        }
        let updated = base_document
            .filter(|base| {
                self.document
                    .as_ref()
                    .is_some_and(|current| Arc::ptr_eq(current, base))
            })
            .and_then(|base| canvas_after_patches(base, patches));
        if let Some(updated) = updated {
            self.load_sequence.begin();
            self.document = Some(Arc::new(updated));
            self.revision = Some(receipt.revision().clone());
            cx.notify();
            return true;
        }
        if self.revision.as_ref() == Some(receipt.revision()) {
            self.refresh_projection(cx);
            cx.notify();
            return true;
        }
        self.reload(cx);
        false
    }

    fn copy_selection(&mut self, cx: &mut Context<Self>) {
        let nodes: Vec<NodeId> = self
            .selection
            .nodes()
            .iter()
            .filter_map(|id| NodeId::parse(id.as_str()).ok())
            .filter(|id| self.projection.card(id).is_some_and(|card| !card.derived()))
            .collect();
        if nodes.is_empty() {
            return;
        }
        let count = nodes.len();
        let actions = self.actions(cx);
        let project_id = self.project_identity(cx);
        cx.spawn(async move |this, cx| {
            let result = actions.copy_nodes(&nodes).await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| match result {
                    Ok(receipt) => {
                        let payload = CanvasClipboardPayload {
                            format: CANVAS_CLIPBOARD_FORMAT.to_owned(),
                            version: 1,
                            project_id: project_id.clone(),
                        };
                        let token = receipt.token().to_owned();
                        let item = match serde_json::to_string(&payload) {
                            Ok(metadata) => {
                                ClipboardItem::new_string_with_metadata(token, metadata)
                            }
                            Err(error) => {
                                logging::debug!(
                                    reason = ?error,
                                    "canvas clipboard metadata unavailable"
                                );
                                ClipboardItem::new_string(token)
                            }
                        };
                        cx.write_to_clipboard(item);
                        panel.show_notice(
                            t!("canvas.semantic.copied", count = count).into(),
                            cx,
                        );
                    }
                    Err(error) => ErrorCenter::report("canvas.semantic.copy", error, cx),
                });
            }
        })
        .detach();
    }

    fn paste(&mut self, cx: &mut Context<Self>) {
        let Some(item) = cx.read_from_clipboard() else {
            return;
        };
        let Some(text) = item.text() else {
            return;
        };
        let text = text.trim().to_owned();
        if let Some(payload) = item
            .metadata()
            .and_then(|metadata| serde_json::from_str::<CanvasClipboardPayload>(metadata).ok())
            && payload.format == CANVAS_CLIPBOARD_FORMAT
            && payload.version == 1
            && payload.project_id != self.project_identity(cx)
        {
            self.show_notice(t!("canvas.semantic.drop.cross_project").into(), cx);
            return;
        }
        if text.starts_with(PASTE_TOKEN_PREFIX) {
            self.paste_structured(text, cx);
        }
    }

    fn paste_structured(&mut self, token: String, cx: &mut Context<Self>) {
        let Some(revision) = self.revision.clone() else {
            self.show_notice(t!("canvas.semantic.paste.unavailable").into(), cx);
            return;
        };
        let at = match self.viewport_center() {
            Some(at) => at,
            None => match Point::new(0.0, 0.0) {
                Ok(at) => at,
                Err(_) => return,
            },
        };
        let actions = self.actions(cx);
        let project = self.project_identity(cx);
        cx.spawn(async move |this, cx| {
            let result = actions.paste_nodes(revision, &token, at).await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    if panel.project_identity(cx) != project {
                        return;
                    }
                    match result {
                        Ok(receipt) => {
                            let count = receipt.node_ids().len();
                            panel.show_notice(
                                t!("canvas.semantic.pasted", count = count).into(),
                                cx,
                            );
                            panel.reload(cx);
                        }
                        Err(error) => {
                            panel.handle_canvas_edit_error("canvas.semantic.paste", error, cx);
                        }
                    }
                });
            }
        })
        .detach();
    }

    fn delete_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let nodes: Vec<NodeId> = self
            .selection
            .nodes()
            .iter()
            .filter_map(|id| NodeId::parse(id.as_str()).ok())
            .filter(|id| self.projection.card(id).is_some_and(|card| !card.derived()))
            .collect();
        if nodes.is_empty() {
            return;
        }
        let generation_nodes = nodes
            .iter()
            .filter(|id| {
                self.projection
                    .card(id)
                    .is_some_and(|card| card.generation().is_some())
            })
            .cloned()
            .collect::<Vec<_>>();
        let freeform_nodes = nodes
            .iter()
            .filter(|id| !generation_nodes.contains(id))
            .cloned()
            .collect::<Vec<_>>();
        if generation_nodes.is_empty() {
            match freeform_nodes.len() {
                0 => return,
                1 => {
                    self.unmount_nodes(freeform_nodes, window, cx);
                    return;
                }
                _ => {}
            }
        } else if generation_nodes.len() == 1 && freeform_nodes.is_empty() {
            self.request_delete_generation_node(generation_nodes[0].clone(), window, cx);
            return;
        }
        let names = nodes
            .iter()
            .map(|id| {
                self.projection.card(id).map_or_else(
                    || id.as_str().to_owned().into(),
                    |card| card.title().clone(),
                )
            })
            .collect::<Vec<_>>();
        self.open_delete_cards_dialog(nodes, names, window, cx);
    }

    fn unmount_nodes(&mut self, nodes: Vec<NodeId>, window: &mut Window, cx: &mut Context<Self>) {
        let nodes: Vec<NodeId> = nodes
            .into_iter()
            .filter(|id| self.projection.card(id).is_some_and(|card| !card.derived()))
            .collect();
        if nodes.is_empty() {
            return;
        }
        let base = self.current_edit_base(cx);
        if base.project.is_some() && base.project != self.project_identity(cx) {
            self.reload(cx);
            return;
        }
        let Some(revision) = base.revision else {
            self.reload(cx);
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        let path = self.path.clone();
        let count = nodes.len();
        let project = self.project_identity(cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = handle
                .apply_semantic_canvas_edit(
                    app::SemanticCanvasEdit::new(path)
                        .expected_revision(revision)
                        .with_patches(plan_unmount(&nodes)),
                    Default::default(),
                )
                .await;
            if let Some(this) = this.upgrade()
                && let Err(error) = this.update_in(cx, |panel, window, cx| {
                    if panel.project_identity(cx) != project {
                        return;
                    }
                    match result {
                        Ok(_) => {
                            panel.reload(cx);
                            if count > 1 {
                                let panel = cx.weak_entity();
                                Toast::success(t!(
                                    "canvas.semantic.unmount.done",
                                    count = crate::format::integer(count as i64)
                                ))
                                .action(t!("shell.action.undo"), move |_, cx| {
                                    if let Some(panel) = panel.upgrade() {
                                        panel.update(cx, |panel, cx| panel.undo(cx));
                                    }
                                })
                                .push(window, cx);
                            }
                        }
                        Err(error) => {
                            panel.handle_canvas_edit_error("canvas.semantic.unmount", error, cx);
                        }
                    }
                })
            {
                logging::debug!(reason = ?error, "canvas window released before unmount completed");
            }
        })
        .detach();
    }

    fn create_generation_node(
        &mut self,
        kind: app::GenerationKind,
        audio_mode: Option<app::AudioMode>,
        cx: &mut Context<Self>,
    ) {
        let Some(at) = self.add_at.take() else {
            return;
        };
        let Ok(epoch) = self.app_state.read(cx).handle().project_epoch() else {
            return;
        };
        let actions = self.actions(cx);
        let default_name = match kind {
            app::GenerationKind::Image => t!("canvas.semantic.generation.image").into_owned(),
            app::GenerationKind::Video => t!("canvas.semantic.generation.video").into_owned(),
            app::GenerationKind::Audio => match audio_mode {
                Some(app::AudioMode::Tts) => t!("canvas.semantic.audio_mode.tts").into_owned(),
                Some(app::AudioMode::Music) => t!("canvas.semantic.audio_mode.music").into_owned(),
                Some(app::AudioMode::SoundEffect) => {
                    t!("canvas.semantic.audio_mode.sfx").into_owned()
                }
                Some(_) | None => t!("canvas.semantic.generation.audio").into_owned(),
            },
            _ => t!("canvas.semantic.generation.image").into_owned(),
        };
        let expected_epoch = Some(epoch.clone());
        let check_handle = self.app_state.read(cx).handle().clone();
        let mut request = app::SemanticGenerationNodeRequest::new(epoch, default_name, kind);
        if let Some(mode) = audio_mode {
            request = request.with_audio_mode(mode);
        }
        cx.spawn(async move |this, cx| {
            let result = actions.create_generation_node_and_mount(request, at).await;
            if check_handle.project_epoch().ok() != expected_epoch {
                return;
            }
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| match result {
                    Ok(receipt) => {
                        let address = receipt.id().as_str().to_owned();
                        panel.reload(cx);
                        cx.emit(SemanticCanvasEvent::OpenInspectorAndFocusPrompt(
                            SemanticInspectorTarget::Address(address),
                        ));
                    }
                    Err(error) => {
                        panel.handle_canvas_edit_error("canvas.semantic.create", error, cx);
                    }
                });
            }
        })
        .detach();
    }

    fn generate_image_for_entity(
        &mut self,
        entity_address: String,
        include_default_primary_ref: bool,
        cx: &mut Context<Self>,
    ) {
        let handle = self.app_state.read(cx).handle().clone();
        let Ok(epoch) = handle.project_epoch() else {
            return;
        };
        let Ok(snapshot) = handle.semantic_snapshot() else {
            return;
        };
        let Some(row) = snapshot.resolve_row(&entity_address) else {
            return;
        };
        let (entity_id, variant_id, display_name) = match row.category() {
            app::SymbolCategory::Entity => {
                if row.entity_kind() == Some(app::EntityKind::Voice) {
                    return;
                }
                let Ok(default_variant) = app::SymbolId::parse("default") else {
                    return;
                };
                (
                    row.root().clone(),
                    default_variant,
                    row.display_name().to_owned(),
                )
            }
            app::SymbolCategory::Variant => {
                if snapshot
                    .resolve_row(row.root().as_str())
                    .and_then(|parent| parent.entity_kind())
                    == Some(app::EntityKind::Voice)
                {
                    return;
                }
                let Some(variant_id) = row.members().first().cloned() else {
                    return;
                };
                (
                    row.root().clone(),
                    variant_id,
                    row.display_name().to_owned(),
                )
            }
            _ => return,
        };
        let prompt = entity_image_prompt(
            snapshot.core(),
            &entity_id,
            variant_id.as_str(),
            row.entity_kind(),
        );
        let expected_epoch = Some(epoch.clone());
        let mut request = app::SemanticGenerationNodeRequest::new(
            epoch,
            format!(
                "{} {}",
                display_name,
                t!("canvas.semantic.generation.image")
            ),
            app::GenerationKind::Image,
        )
        .with_prompt(prompt)
        .with_source_entity(entity_id.clone(), variant_id.clone());
        if include_default_primary_ref && variant_id.as_str() != "default" {
            request = request.with_input(app::InputBinding::new(
                "reference-image",
                format!("{}/default#image", entity_id.as_str()),
            ));
        }
        let at = self
            .projection
            .cards()
            .iter()
            .find(|card| card.address() == Some(entity_address.as_str()))
            .and_then(|card| Point::new(card.position().x() + 360.0, card.position().y()).ok())
            .or_else(|| self.viewport_center());
        let Some(at) = at else {
            return;
        };
        let source_entity = entity_id.as_str().to_owned();
        let source_variant = Some(variant_id.as_str().to_owned());
        let check_handle = handle.clone();
        let actions = self.actions(cx);
        cx.spawn(async move |this, cx| {
            let result = actions.create_generation_node_and_mount(request, at).await;
            if check_handle.project_epoch().ok() != expected_epoch {
                return;
            }
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| match result {
                    Ok(receipt) => {
                        let address = receipt.id().as_str().to_owned();
                        panel.reload(cx);
                        cx.emit(SemanticCanvasEvent::OpenInspectorAndFocusPromptForSource {
                            target: SemanticInspectorTarget::Address(address),
                            source_entity: source_entity.clone(),
                            source_variant: source_variant.clone(),
                        });
                    }
                    Err(error) => {
                        panel.handle_canvas_edit_error("canvas.semantic.create", error, cx);
                    }
                });
            }
        })
        .detach();
    }

    fn begin_prompt_drop(&mut self, consumer: NodeId, address: String, cx: &mut Context<Self>) {
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned() else {
            return;
        };
        let Some(card) = self.projection.card(&consumer) else {
            return;
        };
        let Some(target) = card.address() else {
            return;
        };
        let Some(scope) = crate::state::app_state::canvas_scope_for_path(&self.path) else {
            return;
        };
        let Some(row) = snapshot.core().row_in_scope(&scope, target) else {
            return;
        };
        if let Err(refusal) = prompt_drop_refusal(&snapshot, row.scope(), &address) {
            self.show_notice(t!(refusal.message_key()).into(), cx);
            return;
        }
        let prompt = generation_prompt(&snapshot, row).unwrap_or_default();
        match preview_prompt_drop(&prompt, &address) {
            Ok(preview) => {
                self.pending_prompt = Some(PendingPromptDrop {
                    file: row.file().to_owned(),
                    address,
                    preview,
                });
                self.pending_role = None;
                cx.notify();
            }
            Err(refusal) => {
                self.show_notice(t!(refusal.message_key()).into(), cx);
            }
        }
    }

    fn begin_role_selection(
        &mut self,
        consumer: NodeId,
        address: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned() else {
            return;
        };
        let Some(card) = self.projection.card(&consumer) else {
            return;
        };
        let Some(generation) = card.generation() else {
            return;
        };
        let Some(target) = card.address() else {
            return;
        };
        let Some(scope) = crate::state::app_state::canvas_scope_for_path(&self.path) else {
            return;
        };
        let Some(row) = snapshot.core().row_in_scope(&scope, target) else {
            return;
        };
        let source = snapshot
            .core()
            .row_in_scope(&scope, &address)
            .or_else(|| snapshot.resolve_row(&address))
            .map_or_else(
                || reference_media_for_address(&address).unwrap_or(ReferenceMedia::Image),
                |row| source_media(&snapshot, row),
            );
        let is_video_wire =
            source == ReferenceMedia::Video && generation == SemanticGenerationCategory::Video;
        let options = if is_video_wire {
            Vec::new()
        } else {
            let existing = existing_input_roles(&snapshot, row);
            let options = role_options(generation, source, &existing);
            if options.is_empty() {
                self.show_notice(t!("canvas.semantic.input.no_roles").into(), cx);
                return;
            }
            options
        };
        let base = Target::parse(&address)
            .ok()
            .map(|target| target.address_text())
            .unwrap_or_else(|| address.clone());
        let node = row.root().clone();
        self.pending_role = Some(PendingRoleDrop {
            node,
            target: address,
        });
        self.pending_prompt = None;
        let panel = cx.weak_entity();
        let menu_entity = PopupMenu::build(window, cx, move |menu, window, cx| {
            if is_video_wire {
                video_wire_menu(panel.clone(), &base).build_in(menu, window, cx)
            } else {
                role_menu(panel.clone(), &options).build_in(menu, window, cx)
            }
        });
        let subscription = cx.subscribe_in(
            &menu_entity,
            window,
            |this, _, _: &DismissEvent, window, cx| {
                this.pending_role = None;
                this.menu = None;
                this.focus_handle.focus(window, cx);
                cx.notify();
            },
        );
        menu_entity.read(cx).focus_handle(cx).focus(window, cx);
        let position = self
            .viewport_center()
            .map_or(node_graph::Point::default(), |at| self.screen_position(at));
        self.menu = Some(SemanticOverlayMenu {
            position,
            menu: menu_entity,
            _subscription: subscription,
        });
        cx.notify();
    }

    fn confirm_role(&mut self, role: SemanticRole, cx: &mut Context<Self>) {
        self.confirm_role_with(role, None, false, cx);
    }

    fn confirm_role_with(
        &mut self,
        role: SemanticRole,
        target_override: Option<String>,
        focus_inputs: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(pending) = self.pending_role.take() else {
            return;
        };
        self.menu = None;
        let target = target_override.unwrap_or(pending.target);
        let node_address = pending.node.as_str().to_owned();
        let handle = self.app_state.read(cx).handle().clone();
        let epoch = handle.project_epoch().ok();
        let actions = self.actions(cx);
        cx.spawn(async move |this, cx| {
            let result = actions
                .bind_role(pending.node, role.as_str(), &target)
                .await;
            if handle.project_epoch().ok() != epoch {
                return;
            }
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| match result {
                    Ok(()) => {
                        panel.reload(cx);
                        if focus_inputs {
                            cx.emit(SemanticCanvasEvent::OpenInspectorAndFocusInputs(
                                SemanticInspectorTarget::Address(node_address.clone()),
                            ));
                        }
                    }
                    Err(error) => {
                        panel.handle_canvas_edit_error("canvas.semantic.bind_role", error, cx);
                    }
                });
            }
        })
        .detach();
        cx.notify();
    }

    fn confirm_prompt_drop(&mut self, cx: &mut Context<Self>) {
        let Some(pending) = self.pending_prompt.take() else {
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        let epoch = handle.project_epoch().ok();
        let actions = self.actions(cx);
        cx.spawn(async move |this, cx| {
            let result = actions
                .append_prompt_reference(&pending.file, &pending.address)
                .await;
            if handle.project_epoch().ok() != epoch {
                return;
            }
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| match result {
                    Ok(_) => panel.reload(cx),
                    Err(error) => {
                        panel.handle_canvas_edit_error("canvas.semantic.prompt_drop", error, cx);
                    }
                });
            }
        })
        .detach();
        cx.notify();
    }

    fn commit_viewport(&mut self, cx: &mut Context<Self>) {
        let Ok(viewport) = app::Viewport::new(
            f64::from(self.viewport.offset.x),
            f64::from(self.viewport.offset.y),
            f64::from(self.viewport.zoom),
        ) else {
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        let path = self.path.clone();
        let delay = cx.global::<AppTheme>().style.motion.slow;
        self.viewport_save = Some(cx.spawn(async move |_this, cx| {
            cx.background_executor().timer(delay).await;
            if let Err(error) = handle.set_semantic_canvas_viewport(path, viewport).await {
                logging::warn!(error.code = %error.code(), "semantic canvas viewport save failed");
            }
        }));
    }

    fn viewport_at_rest(&self, idle: Duration, cx: &App) -> bool {
        let now = cx.background_executor().now();
        self.perf.viewport_idle(idle)
            && self
                .viewport_moved_at
                .is_none_or(|moved_at| now.saturating_duration_since(moved_at) >= idle)
    }

    fn arm_viewport_flush(&mut self, cx: &mut Context<Self>) {
        self.viewport_moved_at = Some(cx.background_executor().now());
        if self.viewport_flush_active {
            return;
        }
        self.viewport_flush_active = true;
        let idle = cx.global::<AppTheme>().style.motion.slow;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(idle).await;
                let Some(panel) = this.upgrade() else {
                    return;
                };
                let done = panel.update(cx, |panel, cx| {
                    if panel.viewport_at_rest(idle, cx) {
                        panel.perf.flush_viewport();
                        panel.viewport_flush_active = false;
                        panel.viewport_epoch = panel.viewport_epoch.wrapping_add(1);
                        panel.remeasure_deferred_nodes(cx);
                        cx.notify();
                        true
                    } else {
                        false
                    }
                });
                if done {
                    return;
                }
            }
        })
        .detach();
    }

    fn log_interaction(
        &self,
        kind: InteractionKind,
        started: Instant,
        nodes: usize,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        let perf = self.perf.clone();
        window.on_next_frame(move |_, _| {
            perf.record_interaction(kind, started.elapsed(), nodes);
        });
    }

    fn delete_lines(&mut self, edges: &[node_graph::EdgeId], cx: &mut Context<Self>) {
        let mut removals = Vec::new();
        let mut prompt_selected = false;
        for edge in edges {
            let Some(line) = line_for_edge(&self.projection, edge.as_str()) else {
                continue;
            };
            match line.purpose() {
                ProjectionPurpose::Prompt => prompt_selected = true,
                ProjectionPurpose::Input | ProjectionPurpose::Sequence => {
                    let Some(card) = self.projection.card(line.target()) else {
                        continue;
                    };
                    let Some(address) = card.address() else {
                        continue;
                    };
                    let Ok(node) = SymbolId::parse(address) else {
                        continue;
                    };
                    let Some(scope) = crate::state::app_state::canvas_scope_for_path(&self.path)
                    else {
                        continue;
                    };
                    removals.push(app::SemanticInputRemoval::new(
                        app::NodeKey::new(scope, node),
                        line.roles().to_vec(),
                        line.address().to_owned(),
                    ));
                }
            }
        }
        if prompt_selected {
            self.show_notice(t!("canvas.semantic.projection.prompt_read_only").into(), cx);
        }
        if removals.is_empty() {
            return;
        }
        let actions = self.actions(cx);
        let project = self.project_identity(cx);
        cx.spawn(async move |this, cx| {
            let result = actions.remove_inputs(removals).await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    if panel.project_identity(cx) != project {
                        return;
                    }
                    match result {
                        Ok(()) => panel.reload(cx),
                        Err(error) => {
                            panel.handle_canvas_edit_error("canvas.semantic.unbind", error, cx);
                        }
                    }
                });
            }
        })
        .detach();
    }

    fn move_nodes(
        &mut self,
        moves: &[(node_graph::NodeId, node_graph::Point)],
        cx: &mut Context<Self>,
    ) {
        let (patches, raised) = {
            let Some(document) = self.effective_document() else {
                return;
            };
            let mut patches = Vec::with_capacity(moves.len() + 1);
            let mut moved = Vec::with_capacity(moves.len());
            for (id, position) in moves {
                let Some(node) = NodeId::parse(id.as_str()).ok() else {
                    continue;
                };
                if self
                    .projection
                    .card(&node)
                    .is_none_or(SemanticCard::derived)
                {
                    continue;
                }
                let Some(position) = Point::new(f64::from(position.x), f64::from(position.y)).ok()
                else {
                    continue;
                };
                patches.push(ViewPatch::MoveNode {
                    node: node.clone(),
                    position,
                });
                moved.push(node);
            }
            if patches.is_empty() {
                return;
            }
            let raised = document_order(&document, &moved);
            if !raised.is_empty() {
                patches.push(ViewPatch::BringNodesToFront {
                    nodes: raised.clone(),
                });
            }
            (patches, raised)
        };
        self.raise_nodes(
            raised
                .iter()
                .map(|id| node_graph::NodeId::new(id.as_str().to_owned()))
                .collect(),
            cx,
        );
        self.queue_canvas_edit(patches, None, cx);
    }

    fn handle_event(&mut self, event: &GraphEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            GraphEvent::SelectionChanged(selection) => {
                let raised = selection
                    .nodes()
                    .iter()
                    .filter(|id| !self.selection.contains_node(id))
                    .cloned()
                    .collect::<Vec<_>>();
                self.selection = selection.clone();
                self.raise_nodes(raised, cx);
                let base = self.edit_base(cx);
                self.edit_base = Some(base);
                self.sync_generation_targets(cx);
                cx.notify();
            }
            GraphEvent::ViewportPreview(viewport) => {
                let zoom_changed = (viewport.zoom - self.viewport.zoom).abs() > f32::EPSILON;
                let nodes = self.graph.read(cx).node_count();
                self.perf.note_viewport(zoom_changed, viewport.zoom, nodes);
                self.arm_viewport_flush(cx);
                self.clear_candidate_reveal();
                self.viewport = *viewport;
                cx.notify();
            }
            GraphEvent::ViewportChanged(viewport) => {
                let zoom_changed = (viewport.zoom - self.viewport.zoom).abs() > f32::EPSILON;
                let nodes = self.graph.read(cx).node_count();
                self.perf.note_viewport(zoom_changed, viewport.zoom, nodes);
                self.arm_viewport_flush(cx);
                self.clear_candidate_reveal();
                self.viewport = *viewport;
                self.commit_viewport(cx);
                cx.notify();
            }
            GraphEvent::CanvasDoubleClicked { position } => {
                let at = Point::new(f64::from(position.x), f64::from(position.y)).ok();
                self.open_add_menu(at, window, cx);
            }
            GraphEvent::ContextMenu { target, position } => {
                let started = self.perf.take_press();
                match target {
                    GraphTarget::Canvas => {
                        let at = Point::new(f64::from(position.x), f64::from(position.y)).ok();
                        self.open_canvas_context_menu(at, window, cx);
                        if let Some(started) = started {
                            self.log_interaction(
                                InteractionKind::ContextMenu,
                                started,
                                0,
                                window,
                                cx,
                            );
                        }
                    }
                    GraphTarget::Node(node) => {
                        self.open_node_menu(node.clone(), *position, window, cx);
                        if let Some(started) = started {
                            self.log_interaction(
                                InteractionKind::ContextMenu,
                                started,
                                0,
                                window,
                                cx,
                            );
                        }
                    }
                    GraphTarget::Edge(_) => {}
                    _ => {}
                }
            }
            GraphEvent::NodeClicked(node) => {
                let started = Instant::now();
                self.perf.take_press();
                let Ok(node_id) = NodeId::parse(node.as_str()) else {
                    return;
                };
                if let Some(focus_handle) = self.card_focus.get(&node_id).cloned() {
                    focus_handle.focus(window, cx);
                }
                if self.selection.contains_node(node) {
                    self.raise_nodes(vec![node.clone()], cx);
                }
                let single_selection = self.selection.nodes().len() == 1
                    && self
                        .selection
                        .nodes()
                        .first()
                        .is_some_and(|selected| selected.as_str() == node_id.as_str());
                if !single_selection {
                    return;
                }
                let Some(card) = self.projection.card(&node_id) else {
                    return;
                };
                let Some(target) = inspector_target(card) else {
                    return;
                };
                cx.emit(SemanticCanvasEvent::OpenInspector(target));
                self.log_interaction(InteractionKind::Inspector, started, 1, window, cx);
            }
            GraphEvent::NodeActivated(node) => {
                let started = self.perf.take_press();
                let Ok(node_id) = NodeId::parse(node.as_str()) else {
                    return;
                };
                let Some(card) = self.projection.card(&node_id) else {
                    return;
                };
                if card.card_type() == SemanticCardType::Media && card.media_empty() {
                    let kind = card.media_kind().unwrap_or(MediaNodeKind::Image);
                    self.pick_media_file_for_node(node_id.clone(), kind, window, cx);
                    return;
                }
                let origin_rect = self
                    .thumbnails
                    .borrow()
                    .get(&node_id)
                    .map(|thumbnail| thumbnail.bounds);
                if let Some(item) = card_preview_media(card) {
                    self.open_media_preview(
                        &node_id,
                        item,
                        card.title().clone(),
                        origin_rect,
                        window,
                        cx,
                    );
                    if let Some(started) = started {
                        self.log_interaction(InteractionKind::Preview, started, 1, window, cx);
                    }
                    return;
                }
                match card.card_type() {
                    SemanticCardType::Reference => {
                        if let Some(address) = card.address() {
                            cx.emit(SemanticCanvasEvent::OpenInspector(
                                SemanticInspectorTarget::Address(address.to_owned()),
                            ));
                            if let Some(started) = started {
                                self.log_interaction(
                                    InteractionKind::Inspector,
                                    started,
                                    1,
                                    window,
                                    cx,
                                );
                            }
                        }
                    }
                    SemanticCardType::Media | SemanticCardType::Note => {}
                }
            }
            GraphEvent::NodeMeasured(id, size) => {
                let node_id = NodeId::parse(id.as_str()).ok();
                let tier_deferred = node_id.as_ref().is_some_and(|node_id| {
                    self.card_layouts
                        .borrow()
                        .get(node_id)
                        .is_some_and(|entry| entry.tier_deferred)
                });
                if tier_deferred {
                    self.deferred_measurements.insert(id.clone());
                    return;
                }
                let id = node_graph::NodeId::new(id.as_str().to_owned());
                let size = *size;
                if size.width.is_finite()
                    && size.height.is_finite()
                    && size.width >= 0.0
                    && size.height >= 0.0
                {
                    let signature = node_id
                        .and_then(|node_id| self.projection.card(&node_id))
                        .map(|card| self.card_size_signature(card, cx))
                        .unwrap_or_default();
                    self.node_sizes.insert(id.clone(), (size, signature));
                }
                self.graph.update(cx, |graph, cx| {
                    if graph.set_node_measured_size(&id, size) {
                        cx.notify();
                    }
                });
            }
            GraphEvent::NodesMoved(moves) => self.move_nodes(moves, cx),
            GraphEvent::Connected { from, to } => {
                if let Some(target) = connection_target(&self.projection, from, to) {
                    match target.purpose() {
                        ProjectionPurpose::Input | ProjectionPurpose::Sequence => {
                            self.begin_role_selection(
                                target.consumer().clone(),
                                target.address().to_owned(),
                                window,
                                cx,
                            );
                        }
                        ProjectionPurpose::Prompt => {
                            self.begin_prompt_drop(
                                target.consumer().clone(),
                                target.address().to_owned(),
                                cx,
                            );
                        }
                    }
                }
            }
            GraphEvent::EdgeRemoveRequested(edges) => self.delete_lines(edges, cx),
            GraphEvent::Drop {
                position,
                payload: DropPayload::Files(paths),
            } => {
                let Some(paths) = accepted_media_paths(paths) else {
                    Toast::error(t!("canvas.semantic.media.unsupported").into_owned())
                        .push(window, cx);
                    return;
                };
                let Ok(at) = Point::new(f64::from(position.x), f64::from(position.y)) else {
                    return;
                };
                self.import_media_files(paths, at, cx);
            }
            GraphEvent::NodeResized(_, _)
            | GraphEvent::ConnectionDropped { .. }
            | GraphEvent::EdgeActivated(_)
            | GraphEvent::NodeHovered(_)
            | GraphEvent::MiniMapNodeClicked(_)
            | GraphEvent::MiniMapNodeActivated(_)
            | GraphEvent::MiniMapNodeHovered(_) => {}
            _ => {}
        }
    }

    fn keyboard_focused_card(&self, window: &Window) -> Option<node_graph::NodeId> {
        if !window.last_input_was_keyboard() {
            return None;
        }
        self.card_focus
            .iter()
            .find(|(_, handle)| card_focus_visible(Some(*handle), window))
            .map(|(id, _)| node_graph::NodeId::new(id.as_str().to_owned()))
    }

    fn canvas(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.loading {
            let insets = self.insets;
            return v_flex()
                .flex_1()
                .min_h_0()
                .items_center()
                .justify_center()
                .pl(insets.left())
                .pr(insets.right())
                .child(Label::new(t!("canvas.semantic.loading")))
                .into_any_element();
        }
        let empty = self.projection.cards().is_empty();
        let in_motion = self.viewport_flush_active;
        let can_add = self.document.is_some();
        let theme = cx.global::<AppTheme>().clone();
        let prompt_preview = self
            .pending_prompt
            .as_ref()
            .map(|pending| self.prompt_preview(pending, cx));
        let notice_action = self.notice_action.clone();
        let notice = self
            .notice
            .clone()
            .map(|notice| self.notice_view(notice, notice_action, window, cx));
        let text_scale = crate::design::text_scale(cx);
        let panel = cx.weak_entity();
        let status_panel = panel.clone();
        let drop_panel = panel.clone();
        let surface_origin = Rc::clone(&self.surface_origin);
        let surface_size = Rc::clone(&self.surface_size);
        let measured_thumbnails = CanvasThumbnails::default();
        let render_thumbnails = measured_thumbnails.clone();
        let thumbnails = self.thumbnails.clone();
        let thumbnail_cache = self.thumbnail_cache.clone();
        let render_cache = thumbnail_cache.clone();
        let extraction = self.extraction.clone();
        let render_extraction = extraction.clone();
        let preview_request = self.preview_request.clone();
        let applied_preview_request = self.applied_preview_request.clone();
        let controller = self.controller.clone();
        let selection = self.selection.clone();
        let graph = self.graph.clone();
        let category_panel = panel.clone();
        let perf = self.perf.clone();
        let render_perf = perf.clone();
        let block_panel = panel.clone();
        let mut config = GraphConfig::default();
        config.snap = self.snap_to_grid.then_some(8.0);
        config.tool = node_graph::GraphTool::Select;
        config.viewport_duration = theme.style.motion.normal;
        config.viewport_easing = theme.style.motion.easing_move;
        let (edge_mode, edge_color, edge_animated) = match self.prefs.as_ref() {
            Some(prefs) => canvas_edge_preferences(&prefs.read(cx)),
            None => ("theme".to_owned(), String::new(), true),
        };
        let element = NodeGraph::new(
            ElementId::Name(format!("semantic-canvas-{}", self.path.as_str()).into()),
            graph,
        )
        .selection(&selection)
        .viewport(self.viewport)
        .config(config)
        .controller(&controller)
        .perf_sink(perf.clone())
        .detail_level(move |zoom| detail_level(zoom, text_scale))
        .far_zoom_blocks(0.45, move |id, cx| {
            let theme = cx.global::<AppTheme>();
            let category = NodeId::parse(id.as_str()).ok().and_then(|node_id| {
                block_panel.upgrade().and_then(|panel| {
                    panel.read_with(cx, |panel, _| {
                        panel.projection.card(&node_id).map(card_category)
                    })
                })
            });
            match category {
                Some(category) => theme.category(category).opacity(0.85),
                None => theme.colors.surface.node,
            }
        })
        .measure_full_detail_only(true)
        .edge_presentation(
            EdgePresentation::new()
                .with_visible(true)
                .with_active_color(edge_highlight_color(&edge_mode, &edge_color, &theme))
                .with_running_edges(self.running_edges.clone())
                .with_run_starts(self.run_starts.clone())
                .with_focused_node(self.keyboard_focused_card(window))
                .with_animated(edge_animated)
                .with_reduced_motion(cx.reduce_motion()),
        )
        .node_category(move |id, cx| {
            let node_id = NodeId::parse(id.as_str()).ok()?;
            let panel = category_panel.upgrade()?;
            panel.read_with(cx, |panel, _| {
                panel.projection.card(&node_id).map(card_category)
            })
        })
        .node_renderer(move |id, _detail, zoom, _hovered, _selected, window, cx| {
            let Ok(node_id) = NodeId::parse(id.as_str()) else {
                return div().into_any_element();
            };
            let layout = panel.upgrade().and_then(|panel| {
                panel.read_with(cx, |panel, cx| {
                    let projected = panel.projection.card(&node_id)?;
                    let fingerprint = projected.fingerprint();
                    let card = projected.clone();
                    let active_generation = panel.active_generation(&card, cx);
                    let generating = active_generation.is_some();
                    let theme = cx.global::<AppTheme>();
                    let metrics = card_metrics(theme, crate::design::text_scale(cx));
                    let scaled = metrics.scaled(zoom);
                    let padding = f32::from(theme.style.space.node_padding);
                    let geometry = panel
                        .graph
                        .read(cx)
                        .node(id)
                        .map(|node| (node.size, node.fixed_size()));
                    let world_width = geometry
                        .and_then(|(size, _)| size)
                        .map(|size| (size.width - padding * 2.0).max(0.0))
                        .unwrap_or(CARD_DEFAULT_WIDTH_REMS * f32::from(window.rem_size()));
                    let height_limit = geometry
                        .and_then(|(size, fixed)| if fixed { size } else { None })
                        .map(|size| (size.height - padding * 2.0).max(0.0) * zoom);
                    let inner_width = world_width * zoom;
                    let title_width = (world_width - metrics.em - metrics.gap).max(0.0);
                    let width_bucket = (world_width / CARD_WIDTH_BUCKET_PX).round() as i32;
                    let em_bits = metrics.em.to_bits();
                    let (tier, title_lines) = {
                        let mut layouts = panel.card_layouts.borrow_mut();
                        let previous = layouts.get(&node_id).copied();
                        let cache_hit = previous.is_some_and(|entry| {
                            entry.fingerprint == fingerprint
                                && entry.em_bits == em_bits
                                && entry.width_bucket == width_bucket
                        });
                        let title_lines = match previous {
                            Some(entry) if cache_hit => entry.title_lines,
                            _ => card_title_lines(card.title(), title_width, &metrics, theme, cx),
                        };
                        let previous_tier = previous
                            .filter(|entry| {
                                !in_motion || entry.viewport_epoch == panel.viewport_epoch
                            })
                            .map(|entry| entry.tier);
                        let settled_tier = select_tier(inner_width, &scaled, previous_tier);
                        let tier = select_tier_for_motion(
                            inner_width,
                            &scaled,
                            previous_tier,
                            in_motion,
                        );
                        if previous.is_some_and(|entry| entry.tier != tier) {
                            panel.perf.tier_changed();
                        }
                        panel.perf.text_layout(cache_hit);
                        panel.perf.card_painted(tier);
                        layouts.insert(
                            node_id.clone(),
                            CardLayoutEntry {
                                fingerprint,
                                em_bits,
                                width_bucket,
                                tier,
                                title_lines,
                                viewport_epoch: panel.viewport_epoch,
                                tier_deferred: tier != settled_tier,
                            },
                        );
                        (tier, title_lines)
                    };
                    let thumbnail_aspect = {
                        let cache = panel.thumbnail_cache.read(cx);
                        card_thumbnail_aspect(&card, &cache)
                    };
                    let content = card_content(&card, generating, thumbnail_aspect);
                    let plan = plan_card_for_motion(
                        tier,
                        title_lines,
                        &content,
                        inner_width,
                        height_limit,
                        &scaled,
                        in_motion,
                    );
                    if plan.shows_thumbnail() {
                        panel.perf.thumbnail_painted();
                    }
                    let rename_input = panel
                        .rename
                        .as_ref()
                        .filter(|rename| rename.node == node_id)
                        .map(|rename| rename.input.clone());
                    let focus_handle = panel.card_focus.get(&node_id).cloned();
                    let ambient = card_ambient_motion(
                        plan.tier,
                        in_motion,
                        canvas_ambient_allowed(),
                    );
                    Some((
                        card,
                        active_generation,
                        ambient,
                        plan,
                        scaled,
                        inner_width,
                        rename_input,
                        focus_handle,
                    ))
                })
            });
            let Some((
                card,
                active_generation,
                ambient,
                plan,
                metrics,
                inner_width,
                rename_input,
                focus_handle,
            )) = layout
            else {
                return div().into_any_element();
            };
            let thumbnail = if plan.shows_thumbnail() {
                semantic_card_thumbnail(
                    &card,
                    active_generation.as_ref(),
                    ambient,
                    plan.thumbnail_aspect,
                    panel.clone(),
                    &render_cache,
                    &render_extraction,
                    metrics.scale,
                    render_thumbnails.clone(),
                    render_perf.as_ref(),
                    window,
                    cx,
                )
            } else {
                None
            };
            let plugin_status = status_panel
                .upgrade()
                .filter(|_| plan.tier == CardTier::Full)
                .and_then(|entity| {
                    entity.read_with(cx, |panel, cx| {
                        panel.plugin_status_element(&node_id, status_panel.clone(), cx)
                    })
                });
            semantic_card_element(
                &card,
                panel.clone(),
                &plan,
                &metrics,
                inner_width,
                active_generation.as_ref(),
                thumbnail,
                plugin_status,
                rename_input.as_ref(),
                focus_handle,
                window,
                cx,
            )
        })
        .on_event(move |event, window, cx| {
            if let Some(panel) = drop_panel.upgrade() {
                panel.update(cx, |panel, cx| {
                    panel.handle_event(&event, window, cx);
                });
            }
        });
        let margin = theme.style.layout.canvas_edge_margin;
        let insets = self.insets;
        let minimap_width = minimap_required_width(&theme);
        let show_minimap = self
            .surface_size
            .get()
            .is_some_and(|(width, _)| insets.visible_width(width) >= minimap_width);
        let remeasure_scheduled = self.remeasure_scheduled;
        let panel = cx.weak_entity();
        let reveal_panel = panel.clone();
        let surface_controller = controller.clone();
        let surface_overlay_bounds = self.overlay_bounds.clone();
        let toolbar_overlay_bounds = self.overlay_bounds.clone();
        let zoom_overlay_bounds = self.overlay_bounds.clone();
        let minimap_overlay_bounds = self.overlay_bounds.clone();
        let reveal_pending = self.candidate_reveal_pending.clone();
        let toolbar_fallback_inset =
            f32::from(margin) + f32::from(theme.style.layout.floating_toolbar_height);
        div()
            .flex_1()
            .min_h_0()
            .relative()
            .overflow_hidden()
            .on_children_prepainted(move |bounds, window, cx| {
                if let Some(bounds) = bounds.first() {
                    let preview_request = preview_request.borrow().clone();
                    settle_canvas_thumbnails(
                        *bounds,
                        &thumbnails,
                        &measured_thumbnails,
                        preview_request,
                        &applied_preview_request,
                        &thumbnail_cache,
                        &extraction,
                        in_motion,
                        window,
                        cx,
                    );
                    if remeasure_scheduled {
                        let panel = panel.clone();
                        window.defer(cx, move |_, cx| {
                            if let Some(panel) = panel.upgrade() {
                                panel.update(cx, |panel, cx| panel.remeasure_decoded_nodes(cx));
                            }
                        });
                    }
                    let width = f32::from(bounds.size.width);
                    let height = f32::from(bounds.size.height);
                    let origin_x = f32::from(bounds.origin.x);
                    let origin_y = f32::from(bounds.origin.y);
                    surface_size.set(Some((width, height)));
                    if empty || insets.visible_width(width) < minimap_width {
                        surface_overlay_bounds.borrow_mut().minimap = None;
                    }
                    if !empty && show_minimap != (insets.visible_width(width) >= minimap_width) {
                        let panel = panel.clone();
                        window.defer(cx, move |_, cx| {
                            if let Some(panel) = panel.upgrade() {
                                cx.notify(panel.entity_id());
                            }
                        });
                    }
                    surface_origin.set(Some((origin_x, origin_y)));
                    let toolbar_inset = {
                        let overlays = surface_overlay_bounds.borrow();
                        overlays
                            .toolbar
                            .map(|toolbar| (toolbar.bottom - origin_y).max(0.0))
                            .filter(|inset| inset.is_finite() && *inset > 0.0)
                            .unwrap_or(toolbar_fallback_inset)
                    };
                    surface_controller.set_viewport_frame_insets(0.0, toolbar_inset, 0.0, 0.0);
                    if reveal_pending.get() {
                        let panel = reveal_panel.clone();
                        window.defer(cx, move |window, cx| {
                            if let Some(panel) = panel.upgrade() {
                                panel.update(cx, |panel, cx| {
                                    panel.try_initial_candidate_reveal(window, cx);
                                });
                            }
                        });
                    }
                }
            })
            .id("semantic-canvas-surface")
            .test_support()
            .key_context("SemanticCanvas")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(SemanticCanvasPanel::handle_space_key_down))
            .on_key_up(cx.listener(SemanticCanvasPanel::handle_space_key_up))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(SemanticCanvasPanel::remember_edit_base),
            )
            .on_action(cx.listener(|this, _: &SemanticCanvasAddNode, window, cx| {
                this.open_add_menu(None, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SemanticCanvasArrange, window, cx| {
                this.arrange_canvas(None, Some(window), cx);
            }))
            .on_action(cx.listener(|this, _: &SemanticCanvasFitView, window, _| {
                this.fit_to_view(window);
            }))
            .on_action(cx.listener(|this, _: &SemanticCanvasResetZoom, window, _| {
                this.zoom_to(1.0, window);
            }))
            .on_action(cx.listener(|this, _: &SemanticCanvasToggleSnap, _, cx| {
                this.toggle_snap_to_grid(cx);
            }))
            .on_action(cx.listener(|this, _: &Undo, _, cx| {
                this.undo(cx);
            }))
            .on_action(cx.listener(|this, _: &Redo, _, cx| {
                this.redo(cx);
            }))
            .on_action(cx.listener(|this, _: &SemanticCanvasCopy, _, cx| {
                this.copy_selection(cx);
            }))
            .on_action(cx.listener(|this, _: &SemanticCanvasPaste, _, cx| {
                this.paste(cx);
            }))
            .on_action(cx.listener(|this, _: &SemanticCanvasSelectAll, _, cx| {
                this.select_all(cx);
            }))
            .on_action(cx.listener(|this, _: &SemanticCanvasDelete, window, cx| {
                this.delete_selection(window, cx);
            }))
            .on_action(cx.listener(|this, _: &SemanticCanvasRename, window, cx| {
                this.rename_selected_card(window, cx);
            }))
            .drag_over::<SemanticLibraryDrag>(|style, _, _, cx| canvas_drop_highlight(style, cx))
            .drag_over::<ExternalPaths>(|style, paths, _, cx| {
                if accepted_media_paths(paths.paths()).is_some() {
                    canvas_drop_highlight(style, cx)
                } else {
                    style
                }
            })
            .on_drop(
                cx.listener(|this, value: &SemanticLibraryDrag, window, cx| {
                    let at = this.world_under_pointer(window);
                    this.handle_library_drop(value.addresses().to_vec(), at, window, cx);
                }),
            )
            .child(element)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(insets.left())
                    .right(insets.right())
                    .when(empty, |frame| {
                        let add = action_button("semantic-canvas-empty-add", can_add, cx)
                            .label(t!("canvas.semantic.add_node"))
                            .icon(Icon::new(concept(Concept::Add)))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_add_menu(None, window, cx);
                            }));
                        frame.child(
                            div()
                                .absolute()
                                .inset_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    EmptyState::new(
                                        "semantic-canvas-empty",
                                        Icon::new(concept(Concept::Canvas)),
                                        t!("canvas.semantic.empty.title"),
                                    )
                                    .variant(EMPTY_CANVAS_VARIANT)
                                    .description(t!("canvas.semantic.empty.description"))
                                    .action(add),
                                ),
                        )
                    })
                    .child(
                        div()
                            .absolute()
                            .top(margin)
                            .left(margin)
                            .occlude()
                            .on_prepaint(move |bounds, _, _| {
                                let recorded = RecordedBounds::from_bounds(bounds);
                                let mut overlays = toolbar_overlay_bounds.borrow_mut();
                                if overlays.toolbar != recorded {
                                    overlays.toolbar = recorded;
                                }
                            })
                            .child(
                                FloatingToolbar::new("semantic-canvas-toolbar")
                                    .child(
                                        action_button(
                                            "semantic-canvas-add",
                                            self.document.is_some(),
                                            cx,
                                        )
                                        .ghost()
                                        .label(t!("canvas.semantic.add_node"))
                                        .icon(Icon::new(concept(Concept::Add)))
                                        .on_click(cx.listener(
                                            |this, _, window, cx| {
                                                this.open_add_menu(None, window, cx);
                                            },
                                        )),
                                    )
                                    .child(
                                        action_button(
                                            "semantic-canvas-arrange",
                                            self.document.is_some() && !empty,
                                            cx,
                                        )
                                        .ghost()
                                        .label(t!("canvas.semantic.arrange"))
                                        .icon(Icon::new(concept(Concept::AutoArrange)))
                                        .on_click(cx.listener(
                                            |this, _, window, cx| {
                                                this.arrange_canvas(None, Some(window), cx);
                                            },
                                        )),
                                    )
                                    .when(self.keyframe_target().is_some(), |toolbar| {
                                        toolbar.child(
                                            IconButton::new(
                                                "semantic-canvas-keyframe",
                                                Icon::new(concept(Concept::Image)),
                                                t!("canvas.semantic.keyframe.toolbar"),
                                            )
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.lock_keyframes(&[app::SeamEdge::First], cx);
                                            })),
                                        )
                                    })
                                    .when_some(self.seam_node(cx), |toolbar, node| {
                                        toolbar.child(
                                            action_button("semantic-canvas-seams", true, cx)
                                                .ghost()
                                                .label(t!("canvas.semantic.seams"))
                                                .icon(Icon::new(concept(Concept::Compare)))
                                                .on_click(cx.listener(move |_, _, _, cx| {
                                                    cx.emit(SemanticCanvasEvent::InspectSeams(
                                                        node.clone(),
                                                    ));
                                                })),
                                        )
                                    }),
                            ),
                    )
                    .when(!empty, |frame| {
                        let percent = (self.viewport.zoom * 100.0).round() as u32;
                        let label = crate::format::percentage(percent);
                        let bar_bottom = margin
                            + theme.style.layout.floating_toolbar_height
                            + theme.style.layout.canvas_edge_margin;
                        frame
                            .child(
                                div()
                                    .absolute()
                                    .bottom(margin)
                                    .left(margin)
                                    .occlude()
                                    .on_prepaint(move |bounds, _, _| {
                                        let recorded = RecordedBounds::from_bounds(bounds);
                                        let mut overlays = zoom_overlay_bounds.borrow_mut();
                                        if overlays.zoom_bar != recorded {
                                            overlays.zoom_bar = recorded;
                                        }
                                    })
                                    .child(
                                        FloatingToolbar::new("semantic-canvas-zoom")
                                            .min_width(theme.style.layout.zoom_bar_min_width)
                                            .child(
                                                IconButton::new(
                                                    "semantic-canvas-zoom-out",
                                                    Icon::new(concept(Concept::ZoomOut)),
                                                    t!("canvas.semantic.zoom_out"),
                                                )
                                                .on_click(cx.listener(|this, _, window, _| {
                                                    this.zoom_by(-1, window);
                                                })),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .justify_center()
                                                    .min_w(
                                                        theme
                                                            .style
                                                            .size_metrics(theme.style.default_size)
                                                            .button_height
                                                            + theme.style.space.control_gap,
                                                    )
                                                    .px(theme.style.space.control_gap)
                                                    .child(
                                                        typography(
                                                            Label::new(label.clone()),
                                                            TypographyRole::Metadata,
                                                            theme.style.default_size,
                                                            cx,
                                                        )
                                                        .text_color(theme.colors.text.muted),
                                                    ),
                                            )
                                            .child(
                                                IconButton::new(
                                                    "semantic-canvas-zoom-in",
                                                    Icon::new(concept(Concept::ZoomIn)),
                                                    t!("canvas.semantic.zoom_in"),
                                                )
                                                .on_click(cx.listener(|this, _, window, _| {
                                                    this.zoom_by(1, window);
                                                })),
                                            )
                                            .child(ToolbarSeparator::new())
                                            .child(
                                                IconButton::new(
                                                    "semantic-canvas-fit",
                                                    Icon::new(concept(Concept::Focus)),
                                                    t!("canvas.semantic.fit_view"),
                                                )
                                                .shortcut_in(
                                                    &SemanticCanvasFitView,
                                                    "SemanticCanvas",
                                                )
                                                .on_click(cx.listener(
                                                    |this, _, window, _| {
                                                        this.fit_to_view(window);
                                                    },
                                                )),
                                            )
                                            .child(
                                                IconButton::new(
                                                    "semantic-canvas-reset",
                                                    Icon::new(concept(Concept::Retry)),
                                                    t!("canvas.semantic.reset_zoom"),
                                                )
                                                .shortcut_in(
                                                    &SemanticCanvasResetZoom,
                                                    "SemanticCanvas",
                                                )
                                                .on_click(cx.listener(|this, _, window, _| {
                                                    this.zoom_to(1.0, window);
                                                })),
                                            )
                                            .child(
                                                IconButton::new(
                                                    "semantic-canvas-snap",
                                                    Icon::new(concept(Concept::SnapToGrid)),
                                                    t!("canvas.semantic.snap_to_grid"),
                                                )
                                                .shortcut_in(
                                                    &SemanticCanvasToggleSnap,
                                                    "SemanticCanvas",
                                                )
                                                .selected(self.snap_to_grid)
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.toggle_snap_to_grid(cx);
                                                })),
                                            ),
                                    ),
                            )
                            .when(show_minimap, |frame| {
                                frame.child(
                                    div()
                                        .absolute()
                                        .bottom(margin)
                                        .right(margin)
                                        .w(px(MINIMAP_WIDTH))
                                        .h(px(MINIMAP_HEIGHT))
                                        .on_prepaint(move |bounds, _, _| {
                                            let recorded = RecordedBounds::from_bounds(bounds);
                                            let mut overlays = minimap_overlay_bounds.borrow_mut();
                                            if overlays.minimap != recorded {
                                                overlays.minimap = recorded;
                                            }
                                        })
                                        .child(
                                            MiniMap::new(
                                                "semantic-minimap",
                                                self.graph.clone(),
                                                &controller,
                                            )
                                            .hide_when_fitted()
                                            .perf_sink(perf.clone()),
                                        ),
                                )
                            })
                            .when(
                                self.run_bar.read(cx).phase() != RunBarPhase::Idle,
                                |frame| {
                                    frame.child(
                                        v_flex()
                                            .absolute()
                                            .bottom(bar_bottom)
                                            .left(margin)
                                            .right(margin)
                                            .items_start()
                                            .child(
                                                div()
                                                    .max_w_full()
                                                    .min_w_0()
                                                    .occlude()
                                                    .child(self.run_bar.clone()),
                                            ),
                                    )
                                },
                            )
                    })
                    .when_some(prompt_preview, |frame, preview| frame.child(preview))
                    .when_some(notice, |frame, notice| frame.child(notice)),
            )
            .into_any_element()
    }

    fn notice_view(
        &self,
        notice: SharedString,
        action: Option<CanvasNoticeAction>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let opacity_id = ElementId::from("semantic-canvas-notice-opacity");
        let shown_generation = window.use_keyed_state(
            "semantic-canvas-notice-generation",
            cx,
            |_, _| Cell::new(0u64),
        );
        if shown_generation.read(cx).replace(self.notice_generation) != self.notice_generation {
            transition_asymmetric(
                opacity_id.clone(),
                false,
                MotionChannel::Opacity,
                window,
                cx,
            );
        }
        let opacity = transition_asymmetric(
            opacity_id,
            true,
            MotionChannel::Opacity,
            window,
            cx,
        );
        let action = action.map(|action| {
            let (label, scope) = match action {
                CanvasNoticeAction::ArrangeAgain { scope } => {
                    (t!("canvas.semantic.notice.arrange_again"), scope)
                }
                CanvasNoticeAction::ArrangeAll => {
                    (t!("canvas.semantic.arrange"), ArrangeScope::All)
                }
            };
            action_button("semantic-canvas-notice-arrange", true, cx)
                .label(label)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.clear_notice();
                    cx.notify();
                    this.arrange_canvas(Some(scope.clone()), Some(window), cx);
                }))
        });
        div()
            .absolute()
            .top(theme.style.layout.canvas_edge_margin)
            .right(theme.style.layout.canvas_edge_margin)
            .occlude()
            .opacity(opacity)
            .id("semantic-canvas-notice")
            .test_support()
            .child(
                Surface::new()
                    .variant(SurfaceVariant::Floating)
                    .padding(theme.style.space.panel_padding)
                    .child(
                        h_flex()
                            .items_center()
                            .gap(theme.style.space.control_gap)
                            .child(Label::new(notice))
                            .when_some(action, |row, action| row.child(action)),
                    ),
            )
            .into_any_element()
    }

    fn overlays(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut overlays = Vec::new();
        let theme = cx.global::<AppTheme>().clone();
        if let Some(menu) = self.menu.as_ref() {
            let (origin_x, origin_y) = self.surface_origin.get().unwrap_or((0.0, 0.0));
            let margin = f32::from(theme.style.layout.canvas_edge_margin);
            let anchor = self.surface_size.get().map_or(menu.position, |surface| {
                let (left, visible_width) = self.insets.visible_range(surface.0);
                let visible = visible_width >= minimap_required_width(&theme)
                    && self
                        .graph
                        .read(cx)
                        .content_bounds(None)
                        .is_some_and(|bounds| {
                            let viewport = node_graph::Rect::from_corners(
                                self.controller.screen_to_world(node_graph::Point::new(
                                    origin_x + left,
                                    origin_y,
                                )),
                                self.controller.screen_to_world(node_graph::Point::new(
                                    origin_x + left + visible_width,
                                    origin_y + surface.1,
                                )),
                            );
                            !viewport.contains_rect(&bounds)
                        });
                let local = node_graph::Point::new(menu.position.x - left, menu.position.y);
                let clamped = menu_anchor(local, (visible_width, surface.1), margin, visible);
                let clamped_x = if self.insets.right() > px(0.) {
                    clamped
                        .x
                        .min((visible_width - margin - MENU_ESTIMATE_WIDTH).max(margin))
                } else {
                    clamped.x
                };
                node_graph::Point::new(clamped_x + left, clamped.y)
            });
            let position = point(px(origin_x + anchor.x), px(origin_y + anchor.y));
            overlays.push(
                deferred(
                    anchored()
                        .anchor(Anchor::TopLeft)
                        .position(position)
                        .snap_to_window_with_margin(theme.style.layout.canvas_edge_margin)
                        .child(menu.menu.clone()),
                )
                .into_any_element(),
            );
        }
        overlays
    }

    fn prompt_preview(&self, pending: &PendingPromptDrop, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let preview = &pending.preview;
        let confirm = action_button("semantic-prompt-confirm", true, cx)
            .label(t!("canvas.semantic.prompt_drop.confirm"))
            .on_click(cx.listener(|this, _, _, cx| this.confirm_prompt_drop(cx)));
        let cancel = action_button("semantic-prompt-cancel", true, cx)
            .label(t!("canvas.semantic.prompt_drop.cancel"))
            .on_click(cx.listener(|this, _, _, cx| {
                this.pending_prompt = None;
                cx.notify();
            }));
        div()
            .absolute()
            .top(theme.style.layout.canvas_edge_margin)
            .right(theme.style.layout.canvas_edge_margin)
            .occlude()
            .id("semantic-prompt-preview")
            .test_support()
            .child(
                Surface::new()
                    .variant(SurfaceVariant::Floating)
                    .padding(theme.style.space.panel_padding)
                    .w(px(360.0))
                    .gap_2()
                    .child(
                        typography(div(), TypographyRole::Body, theme.style.default_size, cx)
                            .child(t!("canvas.semantic.prompt_drop.title")),
                    )
                    .child(
                        div()
                            .rounded(theme.style.radius.sm)
                            .bg(theme.colors.surface.sunken)
                            .p(theme.style.space.control_gap)
                            .text_color(theme.colors.text.secondary)
                            .child(preview.after().to_owned()),
                    )
                    .child(h_flex().justify_end().gap_2().child(cancel).child(confirm)),
            )
            .into_any_element()
    }
}

fn canvas_chrome_column(insets: CanvasInsets, content: impl IntoElement) -> Div {
    v_flex()
        .w_full()
        .flex_shrink_0()
        .pl(insets.left())
        .pr(insets.right())
        .child(content)
}

impl Render for SemanticCanvasPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let insets = self.insets;
        let capture_bars = self.plugin_capture_bars(cx);
        let canvas = self.canvas(window, cx);
        let overlays = self.overlays(cx);
        let candidate = self.candidate_strip.clone();
        v_flex()
            .size_full()
            .overflow_hidden()
            .bg(theme.colors.surface.canvas)
            .when(!capture_bars.is_empty(), |layout| {
                layout.child(canvas_chrome_column(
                    insets,
                    v_flex().w_full().min_w_0().children(capture_bars),
                ))
            })
            .child(canvas)
            .when_some(candidate, |layout, strip| {
                layout.child(canvas_chrome_column(
                    insets,
                    div()
                        .w_full()
                        .flex_shrink_0()
                        .border_t(theme.style.border.width)
                        .border_color(theme.colors.border.subtle)
                        .bg(theme.colors.surface.panel)
                        .p(theme.style.space.panel_padding)
                        .child(strip),
                ))
            })
            .children(overlays)
    }
}

fn purpose_key(purpose: ProjectionPurpose) -> &'static str {
    match purpose {
        ProjectionPurpose::Input => "input",
        ProjectionPurpose::Prompt => "prompt",
        ProjectionPurpose::Sequence => "sequence",
    }
}

pub fn stepped_zoom(zoom: f32, steps: i32, min: f32, max: f32) -> f32 {
    let zoom = if zoom.is_finite() { zoom } else { 1.0 };
    let min = if min.is_finite() { min } else { 0.2 };
    let max = if max.is_finite() { max } else { 8.0 };
    let (min, max) = if min <= max { (min, max) } else { (max, min) };
    (zoom * ZOOM_STEP_FACTOR.powi(steps)).clamp(min, max)
}

fn edge_highlight_color(mode: &str, color: &str, theme: &AppTheme) -> Option<Hsla> {
    match mode {
        "none" => Some(theme.colors.canvas.edge),
        "custom" => crate::state::preferences::parse_hex(color).map(Into::into),
        _ => None,
    }
}

fn minimap_required_width(theme: &AppTheme) -> f32 {
    let layout = &theme.style.layout;
    MINIMAP_WIDTH + f32::from(layout.dialog_sm + layout.canvas_edge_margin * 3.)
}

fn node_bounds(graph: &GraphData, id: &node_graph::NodeId) -> Option<node_graph::Rect> {
    let node = graph.node(id)?;
    let size = node.size?;
    if node.position.x.is_finite()
        && node.position.y.is_finite()
        && size.width.is_finite()
        && size.height.is_finite()
        && size.width > 0.0
        && size.height > 0.0
    {
        Some(node_graph::Rect::new(node.position, size))
    } else {
        None
    }
}

fn reveal_target_bounds(
    graph: &GraphData,
    selected_id: &node_graph::NodeId,
    projection: &SemanticProjection,
) -> Option<node_graph::Rect> {
    let selected = node_bounds(graph, selected_id)?;
    let mut nearest: Option<(f32, node_graph::Rect)> = None;
    for card in projection.cards() {
        let id = node_graph::NodeId::new(card.id().as_str().to_owned());
        if &id == selected_id {
            continue;
        }
        let Some(rect) = node_bounds(graph, &id) else {
            continue;
        };
        let overlap =
            rect.right().min(selected.right()) - rect.origin.x.max(selected.origin.x);
        if overlap <= 0.0 {
            continue;
        }
        let gap = rect.origin.y - selected.bottom();
        if gap < 0.0 || gap > LOWER_NEIGHBOR_REVEAL_GAP {
            continue;
        }
        if nearest.as_ref().is_none_or(|(best, _)| gap < *best) {
            nearest = Some((gap, rect));
        }
    }
    Some(nearest.map_or(selected, |(_, neighbor)| selected.union(&neighbor)))
}

fn menu_anchor(
    position: node_graph::Point,
    surface: (f32, f32),
    margin: f32,
    minimap_visible: bool,
) -> node_graph::Point {
    let max_x = (surface.0 - margin).max(margin);
    let max_y = (surface.1 - margin).max(margin);
    let mut x = position.x.clamp(margin, max_x);
    let mut y = position.y.clamp(margin, max_y);
    if !minimap_visible {
        return node_graph::Point::new(x, y);
    }
    let minimap_left = (surface.0 - margin - MINIMAP_WIDTH).max(margin);
    let minimap_top = (surface.1 - margin - MINIMAP_HEIGHT).max(margin);
    let overlaps = x + MENU_ESTIMATE_WIDTH > minimap_left && y + MENU_ESTIMATE_HEIGHT > minimap_top;
    if !overlaps {
        return node_graph::Point::new(x, y);
    }
    let clear_x = minimap_left - margin - MENU_ESTIMATE_WIDTH;
    if clear_x >= margin {
        x = clear_x;
    } else {
        y = (minimap_top - margin - MENU_ESTIMATE_HEIGHT).max(margin);
    }
    node_graph::Point::new(x, y)
}

fn source_media(snapshot: &SemanticSnapshot, row: &SymbolRow) -> ReferenceMedia {
    if let Some(generation) = generation_category(snapshot, row) {
        return match generation {
            SemanticGenerationCategory::Image => ReferenceMedia::Image,
            SemanticGenerationCategory::Video => ReferenceMedia::Video,
            SemanticGenerationCategory::Audio => ReferenceMedia::Audio,
        };
    }
    match row.media_source() {
        Some(source) => media_from_path(source),
        None => match row.category() {
            SymbolCategory::Document | SymbolCategory::Section => ReferenceMedia::Text,
            SymbolCategory::Project
            | SymbolCategory::Entity
            | SymbolCategory::Variant
            | SymbolCategory::Media
            | SymbolCategory::GenerationNode
            | SymbolCategory::TimeMarker => ReferenceMedia::Image,
            _ => ReferenceMedia::Image,
        },
    }
}

fn reference_media_for_address(address: &str) -> Option<ReferenceMedia> {
    Target::parse(address)
        .ok()?
        .media_path()
        .map(media_from_path)
}

fn media_from_path(path: &str) -> ReferenceMedia {
    let extension = path.rsplit('.').next().map(str::to_ascii_lowercase);
    match extension.as_deref() {
        Some("png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "tif" | "tiff" | "svg" | "ico") => {
            ReferenceMedia::Image
        }
        Some("mp4" | "mov" | "webm" | "mkv" | "avi" | "m4v" | "mpeg" | "mpg" | "wmv" | "flv") => {
            ReferenceMedia::Video
        }
        Some(
            "wav" | "mp3" | "aac" | "flac" | "ogg" | "opus" | "weba" | "aif" | "aiff" | "m4a"
            | "wma",
        ) => ReferenceMedia::Audio,
        Some(_) => ReferenceMedia::Text,
        None => ReferenceMedia::Image,
    }
}

fn card_ambient_motion(tier: CardTier, in_motion: bool, allowed: bool) -> AmbientMotion {
    match tier {
        CardTier::Glyph | CardTier::Minimal => AmbientMotion::Off,
        CardTier::Compact | CardTier::Full if !allowed => AmbientMotion::Off,
        CardTier::Compact | CardTier::Full if in_motion => AmbientMotion::Paused,
        CardTier::Compact | CardTier::Full => AmbientMotion::Stepped,
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "Card thumbnails receive the card, generation state, aspect, cache, measurements, perf and contexts."
)]
fn semantic_card_thumbnail(
    card: &SemanticCard,
    active_generation: Option<&ActiveGeneration>,
    ambient: AmbientMotion,
    aspect: f32,
    panel: WeakEntity<SemanticCanvasPanel>,
    cache: &Entity<ThumbnailCache>,
    extraction: &Entity<ExtractionService>,
    scale: f32,
    measured: CanvasThumbnails,
    perf: &CanvasPerf,
    window: &Window,
    cx: &App,
) -> Option<AnyElement> {
    let theme = SharedAppTheme::get(cx);
    let corner_radius = px(f32::from(theme.style.radius.md) * scale);
    let direct = card_thumbnail_item(card).or_else(|| {
        card.address()
            .and_then(canvas_media_item)
            .filter(|item| item.asset_type() == app::AssetType::Image)
    });
    if let Some(item) = direct {
        let fit = if card.card_type() == SemanticCardType::Media {
            MediaFit::Contain
        } else {
            MediaFit::Cover
        };
        return Some(semantic_thumbnail(
            card.id().clone(),
            item,
            fit,
            aspect,
            corner_radius,
            cache,
            measured,
            perf,
            window,
            cx,
        ));
    }
    if card.local_title_card()
        && card.output().is_none()
        && let Some(path) = card.local_preview()
    {
        let item = local_title_card_preview_item(card, path);
        return Some(semantic_thumbnail(
            card.id().clone(),
            item,
            MediaFit::Contain,
            aspect,
            corner_radius,
            cache,
            measured,
            perf,
            window,
            cx,
        ));
    }
    let output = card_output_media_item(card);
    let preview = generation_preview(
        card.generation(),
        active_generation.is_some(),
        output.is_some(),
    );
    match preview {
        GenerationPreview::Hidden => None,
        GenerationPreview::InProgress => {
            let state = active_generation
                .cloned()
                .unwrap_or_else(|| ActiveGeneration {
                    status: GenerationStatus::Running,
                    elapsed: Duration::ZERO,
                    progress: None,
                    stage: None,
                });
            Some(semantic_generation_frame(
                card.id().clone(),
                aspect,
                state.status,
                state.elapsed,
                state.progress,
                ambient,
                None,
                cache,
                measured,
                perf,
                window,
                cx,
            ))
        }
        GenerationPreview::Ready => {
            let item = output?;
            match item.asset_type() {
                app::AssetType::Video => Some(semantic_generation_video_frame(
                    card,
                    panel,
                    item,
                    aspect,
                    corner_radius,
                    scale,
                    extraction,
                    measured,
                    perf,
                    cx,
                )),
                app::AssetType::Image => Some(semantic_generation_frame(
                    card.id().clone(),
                    aspect,
                    GenerationStatus::Succeeded,
                    Duration::ZERO,
                    None,
                    AmbientMotion::Off,
                    Some(item),
                    cache,
                    measured,
                    perf,
                    window,
                    cx,
                )),
                _ => None,
            }
        }
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "the generation video frame receives the card, panel, poster source, grid state and canvas contexts"
)]
fn semantic_generation_video_frame(
    card: &SemanticCard,
    panel: WeakEntity<SemanticCanvasPanel>,
    item: MediaItem,
    aspect: f32,
    corner_radius: Pixels,
    scale: f32,
    extraction: &Entity<ExtractionService>,
    measured: CanvasThumbnails,
    perf: &CanvasPerf,
    cx: &App,
) -> AnyElement {
    let theme = SharedAppTheme::get(cx);
    let poster = extraction.read(cx).poster(&item);
    let duration = extraction.read(cx).duration(&item);
    let presentation = poster.as_ref().map(frame_presentation);
    let state = if presentation.is_some() {
        MediaState::Ready
    } else if extraction.read(cx).poster_failed(&item) {
        MediaState::PosterUnavailable
    } else {
        MediaState::Loading
    };
    perf.record_thumbnail(&item, presentation.as_ref(), &state);
    let radius = corner_radius;
    let border_width = px(f32::from(theme.style.border.width) * scale.max(0.5));
    let play_size = px(36.0 * scale);
    let play_icon = px(16.0 * scale);
    let play_label: SharedString = t!("media.player.play").into_owned().into();
    let node = card.id().clone();
    let click_item = item.clone();
    let title = card.title().clone();
    let click_panel = panel;
    let visual = MediaFrame::new(item.id().clone(), item.source().clone())
        .asset_type(app::AssetType::Video)
        .fit(MediaFit::Contain)
        .fill_container()
        .corner_radius(radius)
        .show_state_copy(false)
        .when(presentation.is_none(), |frame| frame.show_state_icon(false))
        .when_some(duration, |frame, duration| {
            frame.badge(MediaBadge::Duration(duration))
        })
        .when_some(presentation.clone(), MediaFrame::presentation);
    let measurement = {
        let item = item.clone();
        let measured = measured.clone();
        let node_id = card.id().clone();
        let presentation = presentation.clone();
        canvas(
            move |bounds, _, _| {
                measured.borrow_mut().insert(
                    node_id.clone(),
                    CanvasThumbnail {
                        bounds,
                        overscan: false,
                        request: ThumbnailRequest::new(
                            item.clone(),
                            bounds.size,
                            scale,
                            MediaFit::Contain,
                            DecodeTier::Thumbnail,
                        ),
                        presentation: presentation.clone(),
                    },
                );
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    };
    div()
        .relative()
        .w_full()
        .aspect_ratio(aspect)
        .rounded(radius)
        .overflow_hidden()
        .bg(theme.colors.surface.sunken)
        .child(visual)
        .child(measurement)
        .child(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_end()
                .justify_start()
                .p(px(f32::from(theme.style.space.control_gap) * scale))
                .child(
                    div()
                        .id(ElementId::Name(
                            format!("semantic-generation-video-play-{}", node.as_str()).into(),
                        ))
                        .test_support()
                        .role(Role::Button)
                        .aria_label(play_label)
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(play_size)
                        .rounded(theme.style.radius.full)
                        .bg(theme.colors.surface.node.opacity(0.84))
                        .border(border_width)
                        .border_color(theme.colors.border.default)
                        .on_mouse_down(MouseButton::Left, |_, window, cx| {
                            window.prevent_default();
                            cx.stop_propagation();
                        })
                        .on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            if let Some(panel) = click_panel.upgrade() {
                                let node = node.clone();
                                let item = click_item.clone();
                                let title = title.clone();
                                panel.update(cx, |panel, cx| {
                                    panel.open_playback_preview(&node, item, title, window, cx);
                                });
                            }
                        })
                        .child(
                            Icon::new(concept(Concept::Run))
                                .size(play_icon)
                                .text_color(theme.colors.text.primary),
                        ),
                ),
        )
        .into_any_element()
}

#[expect(
    clippy::too_many_arguments,
    reason = "the generation frame needs the node, status, media, cache, measurements, perf and contexts"
)]
fn semantic_generation_frame(
    node: NodeId,
    aspect: f32,
    status: GenerationStatus,
    elapsed: Duration,
    progress: Option<f32>,
    ambient: AmbientMotion,
    result: Option<MediaItem>,
    cache: &Entity<ThumbnailCache>,
    measured: CanvasThumbnails,
    perf: &CanvasPerf,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let id = ElementId::Name(format!("semantic-generation-{}", node.as_str()).into());
    let mut frame = GenerationFrame::new(id, aspect)
        .status(status)
        .elapsed(elapsed)
        .progress(progress)
        .ambient(ambient)
        .compact(true);
    let mut measurement = None;
    if let Some(item) = result {
        let cached = cache.read(cx).best_contained(&item);
        let state = cache.read(cx).state(&item);
        perf.record_thumbnail(&item, cached.as_ref(), &state);
        let presentation = cached.map(ThumbnailPresentation::instant);
        frame = frame.result(
            MediaFrame::new(item.id().clone(), item.source().clone())
                .asset_type(item.asset_type())
                .fit(MediaFit::Contain)
                .fill_container()
                .when_some(presentation.clone(), MediaFrame::presentation),
        );
        let scale = window.scale_factor();
        let measured = measured.clone();
        measurement = Some(
            canvas(
                move |bounds, _, _| {
                    measured.borrow_mut().insert(
                        node.clone(),
                        CanvasThumbnail {
                            bounds,
                            overscan: false,
                            request: ThumbnailRequest::new(
                                item.clone(),
                                bounds.size,
                                scale,
                                MediaFit::Contain,
                                DecodeTier::Thumbnail,
                            ),
                            presentation: presentation.clone(),
                        },
                    );
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0(),
        );
    }
    div()
        .relative()
        .w_full()
        .child(frame)
        .children(measurement)
        .into_any_element()
}

#[expect(
    clippy::too_many_arguments,
    reason = "Canvas thumbnails receive the node, media item, fit, aspect, radius, cache, measurements, perf and contexts."
)]
fn semantic_thumbnail(
    node: NodeId,
    item: MediaItem,
    fit: MediaFit,
    aspect: f32,
    corner_radius: Pixels,
    cache: &Entity<ThumbnailCache>,
    measured: CanvasThumbnails,
    perf: &CanvasPerf,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let scale = window.scale_factor();
    let cached = cache.read(cx).best_contained(&item);
    let state = cache.read(cx).state(&item);
    perf.record_thumbnail(&item, cached.as_ref(), &state);
    let presentation = cached.map(ThumbnailPresentation::instant);
    let frame = MediaFrame::new(item.id().clone(), item.source().clone())
        .asset_type(item.asset_type())
        .fit(fit)
        .fill_container()
        .corner_radius(corner_radius)
        .when_some(presentation.clone(), MediaFrame::presentation);
    div()
        .relative()
        .w_full()
        .aspect_ratio(aspect)
        .child(frame)
        .child(
            canvas(
                move |bounds, _, _| {
                    measured.borrow_mut().insert(
                        node.clone(),
                        CanvasThumbnail {
                            bounds,
                            overscan: false,
                            request: ThumbnailRequest::new(
                                item.clone(),
                                bounds.size,
                                scale,
                                fit,
                                DecodeTier::Thumbnail,
                            ),
                            presentation: presentation.clone(),
                        },
                    );
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0(),
        )
        .into_any_element()
}

fn settle_canvas_thumbnails(
    viewport: Bounds<Pixels>,
    thumbnails: &CanvasThumbnails,
    measured: &CanvasThumbnails,
    preview_request: Option<ThumbnailRequest>,
    applied_preview: &RefCell<Option<ThumbnailRequest>>,
    cache: &Entity<ThumbnailCache>,
    extraction: &Entity<ExtractionService>,
    in_motion: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let mut current = std::mem::take(&mut *measured.borrow_mut());
    let preview_changed = match (&*applied_preview.borrow(), &preview_request) {
        (None, None) => false,
        (Some(applied), Some(request)) => !request_equals(applied, request),
        _ => true,
    };
    if current.is_empty() && thumbnails.borrow().is_empty() && !preview_changed {
        return;
    }
    for thumbnail in current.values_mut() {
        thumbnail.overscan = !thumbnail.bounds.intersects(&viewport);
        if !visible_origin(thumbnail.bounds, viewport) {
            thumbnail.presentation = None;
        }
    }
    let keep_interest = {
        let previous = thumbnails.borrow();
        let cache_ref = cache.read(cx);
        let deferred = in_motion && !previous.is_empty();
        let unchanged = || {
            current.len() == previous.len()
                && current
                    .iter()
                    .zip(previous.iter())
                    .all(|((node, thumbnail), (other_node, other))| {
                        node == other_node && thumbnail.needs_the_same_decode(other, cache_ref)
                    })
        };
        !preview_changed && (deferred || unchanged())
    };
    if keep_interest {
        for (node, existing) in thumbnails.borrow_mut().iter_mut() {
            existing.presentation = None;
            if let Some(thumbnail) = current.remove(node) {
                existing.bounds = thumbnail.bounds;
                existing.presentation = thumbnail.presentation;
            }
        }
        return;
    }
    let requests_for = |overscan: bool| {
        current
            .values()
            .filter(move |thumbnail| thumbnail.overscan == overscan)
            .map(|thumbnail| thumbnail.request.clone())
    };
    let mut requests: Vec<ThumbnailRequest> = preview_request.iter().cloned().collect();
    requests.extend(requests_for(false));
    let prefetch: Vec<ThumbnailRequest> = requests_for(true).collect();
    let video_items: Vec<MediaItem> = requests
        .iter()
        .filter(|request| request.item.asset_type() == app::AssetType::Video)
        .map(|request| request.item.clone())
        .collect();
    let active_ids = video_items.iter().map(|item| item.id().clone()).collect();
    *applied_preview.borrow_mut() = preview_request;
    thumbnails.replace(current);
    let cache = cache.clone();
    let extraction = extraction.clone();
    window.defer(cx, move |window, cx| {
        cache.update(cx, |cache, cx| {
            cache.replace_interest(requests, prefetch, window, cx);
        });
        extraction.update(cx, |extraction, cx| {
            extraction.set_active("semantic-canvas", active_ids, cx);
            extraction.request_items(&video_items, cx);
        });
    });
}

fn card_metrics(theme: &AppTheme, text_scale: f32) -> CardMetrics {
    let body = theme
        .style
        .typography(TypographyRole::Body, theme.style.default_size);
    let caption = theme
        .style
        .typography(TypographyRole::Caption, theme.style.default_size);
    let em = f32::from(body.size) * text_scale;
    CardMetrics {
        title_line: f32::from(body.line_height) * text_scale,
        caption_line: f32::from(caption.line_height) * text_scale,
        reference_line: f32::from(caption.line_height),
        caption_em: f32::from(caption.size) * text_scale,
        em,
        glyph: em * 0.55,
        gap: f32::from(theme.style.space.control_gap),
        scale: 1.0,
    }
}

fn card_title_lines(
    title: &str,
    width: f32,
    metrics: &CardMetrics,
    theme: &AppTheme,
    cx: &App,
) -> usize {
    if !width.is_finite() || width <= 0.0 || !metrics.em.is_finite() || metrics.em <= 0.0 {
        return 1;
    }
    let body = theme
        .style
        .typography(TypographyRole::Body, theme.style.default_size);
    let font = Font {
        weight: FontWeight::MEDIUM,
        ..font(body.family)
    };
    let mut wrapper = cx.text_system().line_wrapper(font, px(metrics.em));
    let fragments = [LineFragment::text(title)];
    let boundaries = wrapper.wrap_line(&fragments, px(width), IndentAdjustment::NoIndent);
    (boundaries.count() + 1).clamp(1, 2)
}

fn card_fingerprint(card: &SemanticCard) -> u64 {
    let mut hasher = DefaultHasher::new();
    card.id().as_str().hash(&mut hasher);
    card.card_type().label_key().hash(&mut hasher);
    card.title().hash(&mut hasher);
    card.address().hash(&mut hasher);
    card.symbol_category()
        .map(SymbolCategory::as_str)
        .hash(&mut hasher);
    card.thumbnail().hash(&mut hasher);
    card.derived().hash(&mut hasher);
    card.status().label_key().hash(&mut hasher);
    card.locked().hash(&mut hasher);
    card.stale().hash(&mut hasher);
    card.generation()
        .map(|generation| generation.label_key())
        .hash(&mut hasher);
    card.output().hash(&mut hasher);
    card.media_kind()
        .map(|kind| kind.as_str())
        .hash(&mut hasher);
    card.media_empty().hash(&mut hasher);
    card.local_title_card().hash(&mut hasher);
    card.local_preview().hash(&mut hasher);
    card.size()
        .map(|size| (size.width.to_bits(), size.height.to_bits()))
        .hash(&mut hasher);
    hasher.finish()
}

fn card_content(
    card: &SemanticCard,
    generating: bool,
    thumbnail_aspect: Option<f32>,
) -> CardContent {
    let generating_media = generating
        && matches!(
            card.generation(),
            Some(
                SemanticGenerationCategory::Image
                    | SemanticGenerationCategory::Video
                    | SemanticGenerationCategory::Audio
            )
        );
    let plain_media = card.card_type() == SemanticCardType::Media;
    let audio_media = plain_media && card.media_kind() == Some(MediaNodeKind::Audio);
    let generating_audio =
        generating && card.generation() == Some(SemanticGenerationCategory::Audio);
    let thumbnail_aspect = if generating && card.generation().is_some() {
        None
    } else if audio_media {
        Some(AUDIO_MEDIA_ASPECT)
    } else {
        thumbnail_aspect
    };
    CardContent {
        thumbnail: card_has_thumbnail(card, generating),
        image: if plain_media {
            true
        } else {
            card.generation() == Some(SemanticGenerationCategory::Image)
                || generating_media
                || card_preview_media(card).is_some_and(|item| {
                    item.asset_type() == app::AssetType::Image
                        || (card.generation() == Some(SemanticGenerationCategory::Video)
                            && item.asset_type() == app::AssetType::Video)
                })
        },
        meta: !plain_media && card.address().is_some(),
        status: card_status_present(card, generating),
        thumbnail_aspect,
        compact_strip: audio_media || generating_audio,
    }
}

fn card_status_present(card: &SemanticCard, generating: bool) -> bool {
    card.generation().is_some()
        && (generating
            || card.locked()
            || card.stale()
            || matches!(
                card.status(),
                SemanticCardStatus::Missing | SemanticCardStatus::Invalid
            ))
}

fn generation_status_tone(status: GenerationStatus) -> StatusTone {
    match status {
        GenerationStatus::Queued | GenerationStatus::Cancelled => StatusTone::Neutral,
        GenerationStatus::Running => StatusTone::Running,
        GenerationStatus::Succeeded => StatusTone::Success,
        GenerationStatus::Failed => StatusTone::Danger,
        GenerationStatus::Interrupted | GenerationStatus::ResultUnknown => StatusTone::Warning,
    }
}

fn card_status_display(
    card: &SemanticCard,
    active_generation: Option<&ActiveGeneration>,
) -> Option<(StatusTone, SharedString)> {
    if let Some(active) = active_generation {
        return Some((
            generation_status_tone(active.status),
            active.indicator_text(),
        ));
    }
    if card.generation().is_none() {
        return None;
    }
    match card.status() {
        SemanticCardStatus::Ready if card.stale() => {
            let mut label = t!("canvas.semantic.status.stale").into_owned();
            if card.locked() {
                label.push_str(" · ");
                label.push_str(&t!("canvas.semantic.status.locked"));
            }
            Some((StatusTone::Warning, SharedString::from(label)))
        }
        SemanticCardStatus::Ready if card.locked() => Some((
            StatusTone::Neutral,
            SharedString::from(t!("canvas.semantic.status.locked").into_owned()),
        )),
        SemanticCardStatus::Ready | SemanticCardStatus::Neutral => None,
        SemanticCardStatus::Missing | SemanticCardStatus::Invalid => {
            let key = card.status().label_key()?;
            let mut label = t!(key).into_owned();
            if card.locked() {
                label.push_str(" · ");
                label.push_str(&t!("canvas.semantic.status.locked"));
            }
            Some((card.status().tone(), SharedString::from(label)))
        }
    }
}

fn entity_kind_label_key(kind: EntityKind) -> &'static str {
    match kind {
        EntityKind::Character => "workspace.inspector.kind.character",
        EntityKind::Location => "workspace.inspector.kind.location",
        EntityKind::Prop => "workspace.inspector.kind.prop",
        EntityKind::Style => "workspace.inspector.kind.style",
        EntityKind::Voice => "workspace.inspector.kind.voice",
        EntityKind::Other => "workspace.inspector.kind.other",
        _ => "workspace.inspector.kind.other",
    }
}

fn card_type_label(card: &SemanticCard) -> SharedString {
    let label = match card.card_type() {
        SemanticCardType::Reference => {
            if let Some(generation) = card.generation() {
                t!(generation.label_key()).into_owned()
            } else if let Some(kind) = card.entity_kind() {
                t!(entity_kind_label_key(kind)).into_owned()
            } else if matches!(
                card.symbol_category(),
                Some(SymbolCategory::Document | SymbolCategory::Section)
            ) {
                t!("workspace.library.kind.document").into_owned()
            } else {
                t!(card.card_type().label_key()).into_owned()
            }
        }
        SemanticCardType::Media => {
            let kind = card.media_kind().unwrap_or(MediaNodeKind::Image);
            t!(media_kind_create_key(kind)).into_owned()
        }
        SemanticCardType::Note => t!(card.card_type().label_key()).into_owned(),
    };
    SharedString::from(label)
}

fn card_status_color(tone: StatusTone, theme: &AppTheme) -> Hsla {
    match tone {
        StatusTone::Neutral => theme.colors.text.secondary,
        StatusTone::Running => theme.colors.accent.text,
        StatusTone::Info | StatusTone::Success | StatusTone::Warning | StatusTone::Danger => {
            tone.color(theme)
        }
    }
}

fn card_status_dot(tone: StatusTone, metrics: &CardMetrics, theme: &AppTheme) -> Div {
    let border_width = px(f32::from(theme.style.border.width) * metrics.scale.max(0.5));
    div()
        .flex_shrink_0()
        .size(px(metrics.em * 0.46))
        .rounded(theme.style.radius.full)
        .bg(tone.color(theme))
        .border(border_width)
        .border_color(theme.colors.surface.node)
}

fn card_preview_frame(element: AnyElement, metrics: &CardMetrics, cx: &App) -> AnyElement {
    let theme = SharedAppTheme::get(cx);
    let radius = px(f32::from(theme.style.radius.md) * metrics.scale);
    let border_width = px(f32::from(theme.style.border.width) * metrics.scale.max(0.5));
    div()
        .relative()
        .w_full()
        .min_w_0()
        .rounded(radius)
        .overflow_hidden()
        .border(border_width)
        .border_color(theme.colors.border.subtle)
        .bg(theme.colors.surface.sunken)
        .child(element)
        .into_any_element()
}

fn card_meta_row(
    card: &SemanticCard,
    plan: &CardPlan,
    metrics: &CardMetrics,
    width: f32,
    status_display: Option<&(StatusTone, SharedString)>,
    cx: &App,
) -> Option<Div> {
    if !plan
        .rows
        .iter()
        .any(|row| row.kind == CardRowKind::Meta)
    {
        return None;
    }
    let theme = SharedAppTheme::get(cx);
    let meta = (plan.tier == CardTier::Full
        && card.card_type() != SemanticCardType::Media
        && card.address().is_some())
    .then(|| {
        let type_label = card_type_label(card);
        let type_tooltip = type_label.clone();
        let type_text = type_label.clone();
        let mut row = h_flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(metrics.gap * 0.75))
            .child(
                card_typography(
                    div()
                        .id(semantic_card_element_id("semantic-card-type", card.id()))
                        .min_w_0()
                        .truncate(),
                    TypographyRole::Caption,
                    metrics,
                    cx,
                )
                .text_color(theme.colors.text.secondary)
                .tooltip(move |window, cx| Tooltip::new(type_tooltip.clone()).build(window, cx))
                .test_text(type_text)
                .child(type_label),
            );
        if let Some(address) = card.address() {
            let tooltip_address = SharedString::from(address.to_owned());
            let address_text = SharedString::from(address.to_owned());
            row = row
                .child(
                    card_typography(
                        div().flex_shrink_0(),
                        TypographyRole::Caption,
                        metrics,
                        cx,
                    )
                    .text_color(theme.colors.text.muted)
                    .child("·"),
                )
                .child(
                    card_typography(
                        div()
                            .id(semantic_card_element_id("semantic-card-meta-id", card.id()))
                            .min_w_0()
                            .truncate(),
                        TypographyRole::Code,
                        metrics,
                        cx,
                    )
                    .text_color(theme.colors.text.muted)
                    .tooltip(move |window, cx| {
                        Tooltip::new(tooltip_address.clone()).build(window, cx)
                    })
                    .test_text(address_text)
                    .child(address.to_owned()),
                );
        }
        row
    });
    let status = status_display.map(|display| {
        let tone = display.0;
        let label = display.1.clone();
        let color = card_status_color(tone, &theme);
        let max_width = if meta.is_some() {
            width * 0.58
        } else {
            width
        }
        .max(0.0);
        let tooltip_label = label.clone();
        card_typography(
            div()
                .id(semantic_card_element_id("semantic-card-status", card.id()))
                .role(Role::Status)
                .aria_label(label.clone())
                .flex_shrink_0()
                .min_w_0()
                .max_w(px(max_width))
                .truncate(),
            TypographyRole::Caption,
            metrics,
            cx,
        )
        .text_color(color)
        .font_weight(FontWeight::MEDIUM)
        .tooltip(move |window, cx| Tooltip::new(tooltip_label.clone()).build(window, cx))
        .test_text(label.clone())
        .child(label)
    });
    match (meta, status) {
        (None, None) => None,
        (meta, status) => Some(
            h_flex()
                .w_full()
                .min_w_0()
                .items_center()
                .gap(px(metrics.gap))
                .when_some(meta, |row, meta| row.child(meta))
                .when_some(status, |row, status| row.child(status)),
        ),
    }
}

fn card_typography<T: Styled>(
    element: T,
    role: TypographyRole,
    metrics: &CardMetrics,
    cx: &App,
) -> T {
    let theme = cx.global::<AppTheme>();
    let style = theme.style.typography(role, theme.style.default_size);
    let (size, line_height) = match role {
        TypographyRole::Body => (metrics.em, metrics.title_line),
        _ => (metrics.caption_em, metrics.caption_line),
    };
    let text_size = px(size);
    let text_line_height = px(line_height);
    element
        .font_family(style.family)
        .text_size(text_size)
        .line_height(text_line_height)
        .font_weight(style.weight)
}

fn card_title_row(
    card: &SemanticCard,
    title_lines: usize,
    metrics: &CardMetrics,
    color: Hsla,
    status_tone: Option<StatusTone>,
    status_label: Option<&SharedString>,
    tooltips: bool,
    panel: &WeakEntity<SemanticCanvasPanel>,
    rename_input: Option<&Entity<InputState>>,
    cx: &App,
) -> Div {
    let theme = cx.global::<AppTheme>();
    let title = card.title().clone();
    let tooltip_title = title.clone();
    let title_element = if let Some(input) = rename_input {
        let cancel_panel = panel.clone();
        div()
            .id(semantic_card_element_id("semantic-card-rename", card.id()))
            .test_support()
            .flex_1()
            .min_w_0()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(|_, _, cx| cx.stop_propagation())
            .on_action(move |_: &Escape, window, cx| {
                if let Some(panel) = cancel_panel.upgrade() {
                    panel.update(cx, |panel, cx| panel.cancel_media_rename(window, cx));
                }
                cx.stop_propagation();
            })
            .on_key_down(|event: &KeyDownEvent, _, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "escape") {
                    cx.stop_propagation();
                }
            })
            .child(
                InputField::new(input)
                    .with_size(Size::Small)
                    .aria_label(t!("canvas.semantic.media.rename.label").into_owned())
                    .w_full(),
            )
            .into_any_element()
    } else {
        card_typography(
            div()
                .id(semantic_card_element_id("semantic-card-title", card.id()))
                .flex_1()
                .min_w_0()
                .line_clamp(title_lines)
                .whitespace_normal(),
            TypographyRole::Body,
            metrics,
            cx,
        )
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme.colors.text.primary)
        .when(tooltips, |title| {
            title.tooltip(move |window, cx| Tooltip::new(tooltip_title.clone()).build(window, cx))
        })
        .test_text(title.clone())
        .child(title)
        .into_any_element()
    };
    let icon = div()
        .relative()
        .flex_shrink_0()
        .size(px(metrics.em))
        .child(
            Icon::new(concept(card_concept(card)))
                .size(px(metrics.em))
                .text_color(color),
        )
        .when_some(status_tone, |icon, tone| {
            let dot = card_status_dot(tone, metrics, cx.global::<AppTheme>());
            let marker = div()
                .absolute()
                .right(px(-metrics.em * 0.12))
                .bottom(px(-metrics.em * 0.12));
            let marker = match status_label {
                Some(label) => {
                    let tooltip_label = label.clone();
                    marker
                        .id(semantic_card_element_id("semantic-card-title-status", card.id()))
                        .role(Role::Status)
                        .aria_label(label.clone())
                        .when(tooltips, |marker| {
                            marker.tooltip(move |window, cx| {
                                Tooltip::new(tooltip_label.clone()).build(window, cx)
                            })
                        })
                        .child(dot)
                        .into_any_element()
                }
                None => marker.child(dot).into_any_element(),
            };
            icon.child(marker)
        });
    h_flex()
        .w_full()
        .min_w_0()
        .items_start()
        .gap(px(metrics.gap))
        .child(
            div()
                .h(px(metrics.title_line))
                .flex()
                .items_center()
                .flex_shrink_0()
                .child(icon),
        )
        .child(title_element)
        .when(card.local_title_card(), |row| {
            row.child(
                div().h(px(metrics.title_line)).flex().items_center().child(
                    Tag::new()
                        .outline()
                        .with_size(Size::XSmall)
                        .child(SharedString::from(t!("title_card.local_badge").into_owned())),
                ),
            )
        })
}

fn media_icon_badge(
    icon: Concept,
    color: Hsla,
    tint: f32,
    metrics: &CardMetrics,
    theme: &AppTheme,
) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .size(px(28.0 * metrics.scale))
        .rounded(theme.style.radius.full)
        .bg(color.opacity(tint))
        .child(
            Icon::new(concept(icon))
                .size(px(14.0 * metrics.scale))
                .text_color(color),
        )
}

fn media_upload_chip(
    label: SharedString,
    metrics: &CardMetrics,
    theme: &AppTheme,
    cx: &App,
) -> Div {
    let text_size = px(metrics.caption_em * 0.92);
    let text_line = px(metrics.caption_line * 0.92);
    let border_width = px(f32::from(theme.style.border.width) * metrics.scale.max(0.5));
    let pad_x = px(f32::from(theme.style.space.control_gap) * 0.75 * metrics.scale);
    let pad_y = px(f32::from(theme.style.space.field_detail_gap) * 0.5 * metrics.scale);
    div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .px(pad_x)
        .py(pad_y)
        .rounded(theme.style.radius.full)
        .border(border_width)
        .border_color(theme.colors.border.subtle)
        .bg(theme.colors.surface.raised)
        .child(
            card_typography(
                div().whitespace_nowrap(),
                TypographyRole::Caption,
                metrics,
                cx,
            )
            .text_size(text_size)
            .line_height(text_line)
            .text_color(theme.colors.text.secondary)
            .child(label),
        )
}

#[expect(
    clippy::too_many_arguments,
    reason = "Plain media cards receive their resolved plan, text metrics, measured width and canvas contexts."
)]
fn plain_media_thumbnail(
    card: &SemanticCard,
    panel: &WeakEntity<SemanticCanvasPanel>,
    image: Option<AnyElement>,
    aspect: f32,
    tier: CardTier,
    metrics: &CardMetrics,
    width: f32,
    cx: &mut App,
) -> AnyElement {
    let theme = SharedAppTheme::get(cx);
    let kind = card.media_kind().unwrap_or(MediaNodeKind::Image);
    let color = theme.category(category_for_media_kind(kind));
    let radius = px(f32::from(theme.style.radius.md) * metrics.scale);
    let border_width = px(f32::from(theme.style.border.width) * metrics.scale.max(0.5));
    let height = (width / aspect).max(0.0);
    if card.media_empty() {
        let drop_panel = panel.clone();
        let drop_node = card.id().clone();
        let upload_panel = panel.clone();
        let upload_node = card.id().clone();
        let concise = matches!(tier, CardTier::Glyph | CardTier::Minimal);
        let badge_tint = if kind == MediaNodeKind::Audio {
            0.14
        } else {
            0.12
        };
        let upload_body = if concise {
            div()
                .flex()
                .items_center()
                .justify_center()
                .size_full()
                .child(media_icon_badge(
                    concept_for_media_kind(kind),
                    color,
                    badge_tint,
                    metrics,
                    &theme,
                ))
                .into_any_element()
        } else if kind == MediaNodeKind::Audio {
            h_flex()
                .w_full()
                .h_full()
                .min_w_0()
                .items_center()
                .gap(px(metrics.gap))
                .px(px(f32::from(theme.style.space.control_gap) * metrics.scale))
                .child(media_icon_badge(
                    concept_for_media_kind(kind),
                    color,
                    badge_tint,
                    metrics,
                    &theme,
                ))
                .child(
                    card_typography(
                        div().flex_1().min_w_0().truncate().text_center(),
                        TypographyRole::Caption,
                        metrics,
                        cx,
                    )
                    .text_color(theme.colors.text.secondary)
                    .child(t!(media_upload_prompt_key(kind))),
                )
                .when(tier == CardTier::Full, |row| {
                    row.child(media_upload_chip(
                        t!("canvas.semantic.media.choose_file").into_owned().into(),
                        metrics,
                        &theme,
                        cx,
                    ))
                })
                .into_any_element()
        } else {
            v_flex()
                .w_full()
                .h_full()
                .items_center()
                .justify_center()
                .gap(px(metrics.gap))
                .px(px(f32::from(theme.style.space.control_gap) * metrics.scale))
                .child(media_icon_badge(
                    concept_for_media_kind(kind),
                    color,
                    badge_tint,
                    metrics,
                    &theme,
                ))
                .child(
                    card_typography(
                        div().w_full().min_w_0().truncate().text_center(),
                        TypographyRole::Caption,
                        metrics,
                        cx,
                    )
                    .text_color(theme.colors.text.secondary)
                    .child(t!(media_upload_prompt_key(kind))),
                )
                .child(media_upload_chip(
                    t!("canvas.semantic.media.choose_file").into_owned().into(),
                    metrics,
                    &theme,
                    cx,
                ))
                .into_any_element()
        };
        return DropZone::new(ElementId::Name(
            format!("semantic-media-drop-{}", card.id().as_str()).into(),
        ))
        .frameless()
        .accepts(vec![asset_type_for_media_kind(kind)])
        .on_drop_paths(move |paths, window, cx| {
            let Some(path) = paths.first().cloned() else {
                return;
            };
            if media_kind_for_path(&path) != Some(kind) {
                Toast::error(t!("canvas.semantic.media.kind_mismatch").into_owned())
                    .push(window, cx);
                return;
            }
            if let Some(panel) = drop_panel.upgrade() {
                panel.update(cx, |panel, cx| {
                    panel.replace_media_file_from_path(drop_node.clone(), path, kind, cx);
                });
            }
        })
        .on_skipped_paths(move |_, window, cx| {
            Toast::error(t!("canvas.semantic.media.kind_mismatch").into_owned()).push(window, cx);
        })
        .w_full()
        .h(px(height))
        .rounded(radius)
        .border(border_width)
        .border_dashed()
        .border_color(theme.colors.border.subtle)
        .bg(theme.colors.surface.sunken)
        .overflow_hidden()
        .child(
            div()
                .id(ElementId::Name(
                    format!("semantic-media-upload-{}", card.id().as_str()).into(),
                ))
                .test_support()
                .role(Role::Button)
                .aria_label(t!(media_upload_prompt_key(kind)).into_owned())
                .size_full()
                .on_click(move |_, window, cx| {
                    if let Some(panel) = upload_panel.upgrade() {
                        panel.update(cx, |panel, cx| {
                            panel.pick_media_file_for_node(upload_node.clone(), kind, window, cx);
                        });
                    }
                })
                .child(upload_body),
        )
        .into_any_element();
    }
    match kind {
        MediaNodeKind::Image => match image {
            Some(image) => div()
                .relative()
                .w_full()
                .rounded(radius)
                .overflow_hidden()
                .child(image)
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(radius)
                        .border(border_width)
                        .border_color(theme.colors.border.subtle.opacity(0.5)),
                )
                .into_any_element(),
            None => div()
                .relative()
                .w_full()
                .h(px(height))
                .rounded(radius)
                .border(border_width)
                .border_color(theme.colors.border.subtle)
                .bg(theme.colors.surface.sunken)
                .flex()
                .items_center()
                .justify_center()
                .child(media_icon_badge(
                    concept_for_media_kind(kind),
                    color,
                    0.14,
                    metrics,
                    &theme,
                ))
                .into_any_element(),
        },
        MediaNodeKind::Video => {
            let format_label = media_format_label(card.address(), kind);
            let play_badge = div()
                .flex()
                .items_center()
                .justify_center()
                .size(px(36.0 * metrics.scale))
                .rounded(theme.style.radius.full)
                .bg(theme.colors.surface.node.opacity(0.84))
                .border(border_width)
                .border_color(theme.colors.border.default)
                .child(
                    Icon::new(concept(Concept::Run))
                        .size(px(16.0 * metrics.scale))
                        .text_color(theme.colors.text.primary),
                );
            let mut visual = div()
                .relative()
                .w_full()
                .h(px(height))
                .rounded(radius)
                .overflow_hidden()
                .border(border_width)
                .border_color(theme.colors.border.subtle)
                .bg(theme.colors.surface.sunken);
            visual = if let Some(poster) = image {
                visual.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(poster),
                )
            } else {
                visual.child(div().absolute().inset_0().bg(color.opacity(0.08)))
            };
            visual = visual.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(play_badge),
            );
            if matches!(tier, CardTier::Full | CardTier::Compact) {
                let format_radius = px(f32::from(theme.style.radius.sm) * metrics.scale);
                visual = visual.child(
                    div()
                        .absolute()
                        .bottom(px(6.0 * metrics.scale))
                        .right(px(6.0 * metrics.scale))
                        .px(px(f32::from(theme.style.space.control_gap)
                            * 0.75
                            * metrics.scale))
                        .py(px(f32::from(theme.style.space.field_detail_gap)
                            * 0.5
                            * metrics.scale))
                        .rounded(format_radius)
                        .bg(theme.colors.surface.node.opacity(0.8))
                        .child(
                            card_typography(
                                div().whitespace_nowrap(),
                                TypographyRole::Caption,
                                metrics,
                                cx,
                            )
                            .text_color(theme.colors.text.secondary)
                            .child(format_label),
                        ),
                );
            }
            visual.into_any_element()
        }
        MediaNodeKind::Audio => {
            let format_label = media_format_label(card.address(), kind);
            let bar_width = px(2.0 * metrics.scale);
            let bar_gap = px(2.0 * metrics.scale);
            let waveform_height = 22.0 * metrics.scale;
            let waveform = h_flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .justify_center()
                .gap(bar_gap)
                .h(px(waveform_height))
                .overflow_hidden()
                .children(MEDIA_WAVEFORM_PATTERN.iter().copied().enumerate().map(
                    |(index, amplitude)| {
                        let opacity = if index % 2 == 0 { 0.45 } else { 0.75 };
                        div()
                            .flex_shrink_0()
                            .w(bar_width)
                            .h(px(waveform_height * amplitude))
                            .rounded(theme.style.radius.full)
                            .bg(color.opacity(opacity))
                    },
                ));
            h_flex()
                .w_full()
                .h(px(height))
                .min_w_0()
                .items_center()
                .gap(px(metrics.gap))
                .px(px(f32::from(theme.style.space.control_gap) * metrics.scale))
                .rounded(radius)
                .border(border_width)
                .border_color(theme.colors.border.subtle)
                .bg(theme.colors.surface.sunken)
                .overflow_hidden()
                .child(media_icon_badge(Concept::Run, color, 0.16, metrics, &theme))
                .child(waveform)
                .when(
                    matches!(tier, CardTier::Full | CardTier::Compact),
                    |strip| {
                        strip.child(
                            card_typography(
                                div().flex_shrink_0(),
                                TypographyRole::Caption,
                                metrics,
                                cx,
                            )
                            .text_color(theme.colors.text.muted)
                            .child(format_label),
                        )
                    },
                )
                .into_any_element()
        }
    }
}

fn card_focus_visible(focus_handle: Option<&FocusHandle>, window: &Window) -> bool {
    focus_handle.is_some_and(|handle| handle.is_focused(window)) && window.last_input_was_keyboard()
}

#[expect(
    clippy::too_many_arguments,
    reason = "Card rendering receives its resolved plan, text metrics and measured width."
)]
fn semantic_card_element(
    card: &SemanticCard,
    panel: WeakEntity<SemanticCanvasPanel>,
    plan: &CardPlan,
    metrics: &CardMetrics,
    width: f32,
    active_generation: Option<&ActiveGeneration>,
    thumbnail: Option<AnyElement>,
    plugin_status: Option<AnyElement>,
    rename_input: Option<&Entity<InputState>>,
    focus_handle: Option<FocusHandle>,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let theme = SharedAppTheme::get(cx);
    let color = theme.category(card_category(card));
    let plain_media = card.card_type() == SemanticCardType::Media;
    let card_focused = card_focus_visible(focus_handle.as_ref(), window);
    let title = card.title().clone();
    let status_display = card_status_display(card, active_generation);
    let status_tone = status_display.as_ref().map(|(tone, _)| *tone);
    let status_text_shown = status_display.is_some()
        && matches!(plan.tier, CardTier::Compact | CardTier::Full)
        && plan
            .rows
            .iter()
            .any(|row| row.kind == CardRowKind::Meta);
    let status_dot_label = status_display
        .as_ref()
        .map(|(_, label)| label)
        .filter(|_| !status_text_shown);
    let mut thumbnail = thumbnail;
    let mut body = v_flex().w_full().min_w_0().gap(px(metrics.gap));
    match plan.tier {
        CardTier::Glyph => {
            if let Some(input) = rename_input {
                body = body.child(card_title_row(
                    card,
                    plan.title_lines,
                    metrics,
                    color,
                    status_tone,
                    status_dot_label,
                    !plan.simplified,
                    &panel,
                    Some(input),
                    cx,
                ));
            }
            if plan.shows_thumbnail() {
                if plain_media {
                    let image = thumbnail.take();
                    body = body.child(plain_media_thumbnail(
                        card,
                        &panel,
                        image,
                        plan.thumbnail_aspect,
                        plan.tier,
                        metrics,
                        width,
                        cx,
                    ));
                } else if let Some(thumbnail) = thumbnail.take() {
                    body = body.child(card_preview_frame(thumbnail, metrics, cx));
                }
            } else {
                let block_height = width / plan.thumbnail_aspect;
                let block_radius = px(f32::from(theme.style.radius.md) * metrics.scale);
                let border_width = px(f32::from(theme.style.border.width) * metrics.scale.max(0.5));
                body = body.child(
                    div()
                        .w_full()
                        .h(px(block_height))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(block_radius)
                        .border(border_width)
                        .border_color(theme.colors.border.subtle)
                        .bg(theme.colors.surface.sunken)
                        .child(
                            Icon::new(concept(card_concept(card)))
                                .size(px(block_height * 0.45))
                                .text_color(color),
                        ),
                );
            }
        }
        CardTier::Minimal => {
            if plan.title_overlay {
                if plain_media {
                    let image = thumbnail.take();
                    body = body.child(plain_media_thumbnail(
                        card,
                        &panel,
                        image,
                        plan.thumbnail_aspect,
                        plan.tier,
                        metrics,
                        width,
                        cx,
                    ));
                } else if let Some(thumbnail) = thumbnail.take() {
                    body = body.child(card_preview_frame(thumbnail, metrics, cx));
                }
            } else {
                body = body.child(card_title_row(
                    card,
                    plan.title_lines,
                    metrics,
                    color,
                    status_tone,
                    status_dot_label,
                    !plan.simplified,
                    &panel,
                    rename_input,
                    cx,
                ));
            }
        }
        CardTier::Compact | CardTier::Full => {
            for row in &plan.rows {
                body = match row.kind {
                    CardRowKind::Title => body.child(card_title_row(
                        card,
                        plan.title_lines,
                        metrics,
                        color,
                        status_tone,
                        status_dot_label,
                        !plan.simplified,
                        &panel,
                        rename_input,
                        cx,
                    )),
                    CardRowKind::Thumbnail => {
                        if plain_media {
                            let image = thumbnail.take();
                            body.child(plain_media_thumbnail(
                                card,
                                &panel,
                                image,
                                plan.thumbnail_aspect,
                                plan.tier,
                                metrics,
                                width,
                                cx,
                            ))
                        } else if let Some(thumbnail) = thumbnail.take() {
                            body.child(card_preview_frame(thumbnail, metrics, cx))
                        } else {
                            body
                        }
                    }
                    CardRowKind::Meta => {
                        if let Some(meta) = card_meta_row(
                            card,
                            plan,
                            metrics,
                            width,
                            status_display.as_ref(),
                            cx,
                        ) {
                            body.child(meta)
                        } else {
                            body
                        }
                    }
                };
            }
            body = body.when(
                plan.reserved_height.is_some() && status_display.is_some(),
                |body| {
                    body.child(
                        card_typography(
                            div().flex_shrink_0(),
                            TypographyRole::Caption,
                            metrics,
                            cx,
                        )
                        .child(" "),
                    )
                },
            );
        }
    }
    let overlay_title = title.clone();
    let overlay_tooltip = title.clone();
    let consumer = card.id().clone();
    let body_panel = panel.clone();
    let input_panel = panel.clone();
    let input_consumer = card.id().clone();
    let keyboard_panel = panel.clone();
    let keyboard_target = inspector_target(card);
    let focus_ring = theme.focus_ring(FocusRingPlacement::Inset, theme.colors.surface.sunken);
    let focus_target = focus_handle.map(|focus_handle| {
        let input = div()
            .id(ElementId::Name(
                format!("semantic-card-focus-{}", card.id().as_str()).into(),
            ))
            .absolute()
            .top_0()
            .left_0()
            .w(theme.style.border.width)
            .h(theme.style.border.width)
            .key_context("SemanticCanvasCard")
            .track_focus(&focus_handle)
            .focusable()
            .on_action(|_: &SemanticCanvasFocusNext, window, cx| {
                window.focus_next(cx);
                cx.stop_propagation();
            })
            .on_action(|_: &SemanticCanvasFocusPrevious, window, cx| {
                window.focus_prev(cx);
                cx.stop_propagation();
            })
            .on_key_down(move |event: &KeyDownEvent, _window, cx| {
                match event.keystroke.key.as_str() {
                    "enter"
                        if !event.keystroke.modifiers.control
                            && !event.keystroke.modifiers.alt
                            && !event.keystroke.modifiers.platform =>
                    {
                        if let Some(panel) = keyboard_panel.upgrade() {
                            let target = keyboard_target.clone();
                            panel.update(cx, |_panel, cx| {
                                if let Some(target) = target {
                                    cx.emit(SemanticCanvasEvent::OpenInspector(target));
                                }
                                cx.notify();
                            });
                        }
                        cx.stop_propagation();
                    }
                    _ => {}
                }
            });
        input.into_any_element()
    });
    let surface_radius = px(f32::from(theme.style.radius.md) * metrics.scale);
    let focus_ring_for_surface = focus_ring.clone();
    let surface = div()
        .relative()
        .w_full()
        .min_w_0()
        .overflow_hidden()
        .rounded(surface_radius)
        .child(body)
        .when(card.derived(), |surface| {
            surface
                .bg(theme.colors.surface.sunken)
                .border(theme.style.border.width)
                .border_dashed()
                .border_color(theme.colors.border.subtle)
        })
        .when(card_focused, |surface| {
            surface.shadow(focus_ring_for_surface)
        })
        .when(plan.title_overlay && !plain_media, |card_element| {
            card_element.child(
                div()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .right_0()
                    .px(px(metrics.gap))
                    .py(px(metrics.gap))
                    .rounded_b(surface_radius)
                    .bg(theme.colors.surface.node.opacity(0.88))
                    .child(
                        card_typography(
                            div()
                                .id(semantic_card_element_id("semantic-card-overlay", card.id()))
                                .line_clamp(2)
                                .whitespace_normal(),
                            TypographyRole::Body,
                            metrics,
                            cx,
                        )
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.colors.text.primary)
                        .tooltip(move |window, cx| {
                            Tooltip::new(overlay_tooltip.clone()).build(window, cx)
                        })
                        .child(overlay_title),
                    ),
            )
        })
        .when_some(
            status_display.as_ref().filter(|_| {
                !plain_media
                    && (plan.tier == CardTier::Glyph
                        || (plan.tier == CardTier::Minimal && plan.title_overlay))
            }),
            |card_element, display| {
                let tone = display.0;
                let label = display.1.clone();
                let tooltip_label = label.clone();
                card_element.child(
                    div()
                        .id(semantic_card_element_id(
                            "semantic-card-status-overlay",
                            card.id(),
                        ))
                        .test_support()
                        .role(Role::Status)
                        .aria_label(label)
                        .tooltip(move |window, cx| {
                            Tooltip::new(tooltip_label.clone()).build(window, cx)
                        })
                        .absolute()
                        .top_0()
                        .left_0()
                        .p(px(metrics.gap))
                        .child(card_status_dot(tone, metrics, &theme)),
                )
            },
        )
        .when_some(
            plugin_status.filter(|_| plan.tier == CardTier::Full),
            |card_element, status| card_element.child(status),
        );
    div()
        .id(ElementId::Name(
            format!("semantic-card-{}", card.id().as_str()).into(),
        ))
        .relative()
        .w(px(width))
        .min_w_0()
        .drag_over::<SemanticLibraryDrag>(|style, _, _, cx| drop_highlight(style, cx))
        .when(card.generation().is_some(), |card_element| {
            card_element.on_drop(move |value: &SemanticLibraryDrag, _, cx| {
                if let Some(panel) = body_panel.upgrade() {
                    let consumer = consumer.clone();
                    let address = value.address().to_owned();
                    panel.update(cx, |panel, cx| {
                        panel.begin_prompt_drop(consumer, address, cx);
                    });
                }
            })
        })
        .when(card.generation().is_some(), |card_element| {
            card_element.child(
                div()
                    .id(ElementId::Name(
                        format!("semantic-input-{}", card.id().as_str()).into(),
                    ))
                    .absolute()
                    .left(px(-8.0 * metrics.scale))
                    .top(px(14.0 * metrics.scale))
                    .size(px(16.0 * metrics.scale))
                    .on_drop(move |value: &SemanticLibraryDrag, window, cx| {
                        if let Some(panel) = input_panel.upgrade() {
                            let consumer = input_consumer.clone();
                            let address = value.address().to_owned();
                            panel.update(cx, |panel, cx| {
                                panel.begin_role_selection(consumer, address, window, cx);
                            });
                        }
                    }),
            )
        })
        .child(surface)
        .when_some(focus_target, |card_element, focus_target| {
            card_element.child(focus_target)
        })
        .test_support()
        .into_any_element()
}

#[cfg(test)]
fn card_size_signature(card: &SemanticCard) -> u64 {
    card_size_signature_with_aspect(card, None, false)
}

fn card_size_signature_with_aspect(
    card: &SemanticCard,
    aspect: Option<f32>,
    generating: bool,
) -> u64 {
    let mut hasher = DefaultHasher::new();
    (card.card_type() as u8).hash(&mut hasher);
    card.title().as_ref().hash(&mut hasher);
    card.address().hash(&mut hasher);
    card.symbol_category()
        .map(SymbolCategory::as_str)
        .hash(&mut hasher);
    card.thumbnail().hash(&mut hasher);
    card.derived().hash(&mut hasher);
    card.variant().hash(&mut hasher);
    (card.status() as u8).hash(&mut hasher);
    card.locked().hash(&mut hasher);
    card.stale().hash(&mut hasher);
    card.generation()
        .map(|generation| generation as u8)
        .hash(&mut hasher);
    card.output().hash(&mut hasher);
    card.media_kind()
        .map(|kind| kind.as_str())
        .hash(&mut hasher);
    card.media_empty().hash(&mut hasher);
    generating.hash(&mut hasher);
    card.local_title_card().hash(&mut hasher);
    card_has_thumbnail(card, generating).hash(&mut hasher);
    aspect
        .filter(|aspect| aspect.is_finite() && *aspect > 0.0)
        .map(f32::to_bits)
        .hash(&mut hasher);
    hasher.finish()
}

fn card_category(card: &SemanticCard) -> Category {
    match card.card_type() {
        SemanticCardType::Reference => match card.generation() {
            Some(SemanticGenerationCategory::Image) => Category::Image,
            Some(SemanticGenerationCategory::Video) => Category::Video,
            Some(SemanticGenerationCategory::Audio) => Category::Audio,
            None => Category::Tool,
        },
        SemanticCardType::Media => {
            category_for_media_kind(card.media_kind().unwrap_or(MediaNodeKind::Image))
        }
        SemanticCardType::Note => Category::Text,
    }
}

fn card_concept(card: &SemanticCard) -> Concept {
    match card.card_type() {
        SemanticCardType::Reference => match card.generation() {
            Some(SemanticGenerationCategory::Image) => Concept::Image,
            Some(SemanticGenerationCategory::Video) => Concept::Video,
            Some(SemanticGenerationCategory::Audio) => Concept::Audio,
            None => match card.symbol_category() {
                Some(SymbolCategory::Document) | Some(SymbolCategory::Section) => Concept::Document,
                _ => match card.entity_kind() {
                    Some(EntityKind::Character) => Concept::Character,
                    Some(EntityKind::Location) => Concept::Location,
                    Some(EntityKind::Prop) => Concept::Prop,
                    Some(EntityKind::Style) => Concept::Style,
                    Some(EntityKind::Voice) => Concept::Voice,
                    None | Some(_) => Concept::AssetLibrary,
                },
            },
        },
        SemanticCardType::Media => {
            concept_for_media_kind(card.media_kind().unwrap_or(MediaNodeKind::Image))
        }
        SemanticCardType::Note => Concept::Document,
    }
}

fn drop_highlight(style: StyleRefinement, cx: &App) -> StyleRefinement {
    let theme = cx.global::<AppTheme>();
    style
        .border(theme.style.focus_ring_width())
        .border_color(theme.colors.accent.default)
        .rounded(theme.style.radius.md)
        .bg(theme.colors.accent.subtle)
}

fn canvas_drop_highlight(style: StyleRefinement, cx: &App) -> StyleRefinement {
    drop_highlight(style, cx).border_dashed()
}

struct CanvasContextMenuState {
    can_undo: bool,
    can_redo: bool,
    can_paste: bool,
    zoom: f32,
    snap_to_grid: bool,
    focus_handle: FocusHandle,
}

fn add_node_creation_menu(panel: WeakEntity<SemanticCanvasPanel>) -> AppMenu {
    let audio_menu = AppMenu::new()
        .item(generation_node_item(
            panel.clone(),
            app::GenerationKind::Audio,
            Some(app::AudioMode::Tts),
            "canvas.semantic.audio_mode.tts",
        ))
        .item(generation_node_item(
            panel.clone(),
            app::GenerationKind::Audio,
            Some(app::AudioMode::Music),
            "canvas.semantic.audio_mode.music",
        ))
        .item(generation_node_item(
            panel.clone(),
            app::GenerationKind::Audio,
            Some(app::AudioMode::SoundEffect),
            "canvas.semantic.audio_mode.sfx",
        ));
    let import_panel = panel.clone();
    let media_menu = AppMenu::new()
        .item(media_node_item(panel.clone(), MediaNodeKind::Image))
        .item(media_node_item(panel.clone(), MediaNodeKind::Video))
        .item(media_node_item(panel.clone(), MediaNodeKind::Audio))
        .separator()
        .item(
            AppMenuItem::new(t!("canvas.semantic.media.import"))
                .concept(Concept::NewFile)
                .on_select(move |_, window, cx| {
                    if let Some(panel) = import_panel.upgrade() {
                        panel.update(cx, |panel, cx| {
                            panel.pick_media_files_to_import(window, cx);
                        });
                    }
                }),
        );
    AppMenu::new()
        .submenu_with_concept(
            Concept::AssetLibrary,
            t!("canvas.semantic.media.menu"),
            media_menu,
        )
        .separator()
        .item(generation_node_item(
            panel.clone(),
            app::GenerationKind::Image,
            None,
            "canvas.semantic.generation.image",
        ))
        .item(generation_node_item(
            panel.clone(),
            app::GenerationKind::Video,
            None,
            "canvas.semantic.generation.video",
        ))
        .submenu_with_concept(
            Concept::Audio,
            t!("canvas.semantic.generation.audio"),
            audio_menu,
        )
}

fn add_node_menu(panel: WeakEntity<SemanticCanvasPanel>, has_nodes: bool) -> AppMenu {
    let menu = add_node_creation_menu(panel.clone());
    if !has_nodes {
        return menu;
    }
    let arrange_panel = panel;
    menu.separator().item(
        AppMenuItem::new(t!("canvas.semantic.arrange"))
            .concept(Concept::AutoArrange)
            .on_select(move |_, window, cx| {
                if let Some(panel) = arrange_panel.upgrade() {
                    panel.update(cx, |panel, cx| {
                        panel.arrange_canvas(None, Some(window), cx);
                    });
                }
            }),
    )
}

fn canvas_context_menu(
    panel: WeakEntity<SemanticCanvasPanel>,
    has_nodes: bool,
    state: CanvasContextMenuState,
) -> AppMenu {
    let CanvasContextMenuState {
        can_undo,
        can_redo,
        can_paste,
        zoom,
        snap_to_grid,
        focus_handle,
    } = state;
    let add_menu = add_node_creation_menu(panel);
    AppMenu::new()
        .submenu_with_concept(Concept::Add, t!("canvas.semantic.add_node"), add_menu)
        .separator()
        .item(
            AppMenuItem::new(t!("menu.paste"))
                .concept(Concept::Paste)
                .action(Box::new(SemanticCanvasPaste))
                .shortcut_from(focus_handle.clone())
                .disabled(!can_paste),
        )
        .item(
            AppMenuItem::new(t!("menu.select_all"))
                .concept(Concept::SelectAll)
                .action(Box::new(SemanticCanvasSelectAll))
                .shortcut_from(focus_handle.clone())
                .disabled(!has_nodes),
        )
        .item(
            AppMenuItem::new(t!("menu.undo"))
                .concept(Concept::Undo)
                .action(Box::new(Undo))
                .shortcut_from(focus_handle.clone())
                .disabled(!can_undo),
        )
        .item(
            AppMenuItem::new(t!("menu.redo"))
                .concept(Concept::Redo)
                .action(Box::new(Redo))
                .shortcut_from(focus_handle.clone())
                .disabled(!can_redo),
        )
        .separator()
        .item(
            AppMenuItem::new(t!("canvas.semantic.fit_view"))
                .concept(Concept::Focus)
                .action(Box::new(SemanticCanvasFitView))
                .shortcut_from(focus_handle.clone())
                .disabled(!has_nodes),
        )
        .item(
            AppMenuItem::new(t!("canvas.semantic.reset_zoom"))
                .concept(Concept::Retry)
                .action(Box::new(SemanticCanvasResetZoom))
                .shortcut_from(focus_handle.clone())
                .disabled((zoom - 1.0).abs() <= f32::EPSILON),
        )
        .item(
            AppMenuItem::new(t!("canvas.semantic.snap_to_grid"))
                .concept(Concept::SnapToGrid)
                .action(Box::new(SemanticCanvasToggleSnap))
                .shortcut_from(focus_handle.clone())
                .checked(snap_to_grid),
        )
        .separator()
        .item(
            AppMenuItem::new(t!("canvas.semantic.arrange"))
                .concept(Concept::AutoArrange)
                .action(Box::new(SemanticCanvasArrange))
                .shortcut_from(focus_handle)
                .disabled(!has_nodes),
        )
}

fn generation_node_item(
    panel: WeakEntity<SemanticCanvasPanel>,
    kind: app::GenerationKind,
    audio_mode: Option<app::AudioMode>,
    label_key: &'static str,
) -> AppMenuItem {
    let concept_value = match kind {
        app::GenerationKind::Image => Concept::Image,
        app::GenerationKind::Video => Concept::Video,
        app::GenerationKind::Audio => Concept::Audio,
        _ => Concept::Generate,
    };
    AppMenuItem::new(t!(label_key))
        .concept(concept_value)
        .on_select(move |_, _, cx| {
            if let Some(panel) = panel.upgrade() {
                panel.update(cx, |panel, cx| {
                    panel.create_generation_node(kind, audio_mode, cx);
                });
            }
        })
}

fn media_node_item(panel: WeakEntity<SemanticCanvasPanel>, kind: MediaNodeKind) -> AppMenuItem {
    AppMenuItem::new(t!(media_kind_create_key(kind)))
        .concept(concept_for_media_kind(kind))
        .on_select(move |_, _, cx| {
            if let Some(panel) = panel.upgrade() {
                panel.update(cx, |panel, cx| {
                    panel.create_placeholder_media(kind, cx);
                });
            }
        })
}

fn library_drop_menu(panel: WeakEntity<SemanticCanvasPanel>, address: &str) -> AppMenu {
    AppMenu::new()
        .item(library_generation_node_item(
            panel.clone(),
            address,
            app::GenerationKind::Image,
            "canvas.semantic.drop.new_image_node",
            Concept::Image,
        ))
        .item(library_generation_node_item(
            panel,
            address,
            app::GenerationKind::Video,
            "canvas.semantic.drop.new_video_node",
            Concept::Video,
        ))
}

fn library_generation_node_item(
    panel: WeakEntity<SemanticCanvasPanel>,
    address: &str,
    kind: app::GenerationKind,
    label_key: &'static str,
    concept_value: Concept,
) -> AppMenuItem {
    let address = address.to_owned();
    AppMenuItem::new(t!(label_key))
        .concept(concept_value)
        .on_select(move |_, _, cx| {
            if let Some(panel) = panel.upgrade() {
                let address = address.clone();
                panel.update(cx, |panel, cx| {
                    panel.create_generation_node_with_object(address.clone(), kind, cx);
                });
            }
        })
}

fn entity_generation_action(
    app_state: &Entity<AppState>,
    address: &str,
    cx: &App,
) -> Option<(String, bool)> {
    let snapshot = app_state.read(cx).handle().semantic_snapshot().ok()?;
    let row = snapshot.resolve_row(address)?;
    let (kind, is_non_default, default_has_primary) = match row.category() {
        app::SymbolCategory::Entity => (row.entity_kind()?, false, false),
        app::SymbolCategory::Variant => {
            let parent = snapshot.resolve_row(row.root().as_str())?;
            let non_default = row
                .members()
                .first()
                .is_some_and(|member| member.as_str() != "default");
            let default_primary = snapshot
                .resolve_row(&format!("{}/default", row.root().as_str()))
                .and_then(|default_row| default_row.media_source())
                .is_some();
            (parent.entity_kind()?, non_default, default_primary)
        }
        _ => return None,
    };
    if kind == app::EntityKind::Voice {
        return None;
    }
    let label = match kind {
        app::EntityKind::Character => t!("canvas.semantic.entity_generate.character"),
        app::EntityKind::Location => t!("canvas.semantic.entity_generate.location"),
        app::EntityKind::Prop => t!("canvas.semantic.entity_generate.prop"),
        app::EntityKind::Style => t!("canvas.semantic.entity_generate.style"),
        _ => t!("canvas.semantic.entity_generate.other"),
    };
    Some((label.into_owned(), is_non_default && default_has_primary))
}

#[derive(Clone)]
struct PlainMediaMenu {
    node: NodeId,
    kind: MediaNodeKind,
    empty: bool,
    address: Option<String>,
}

fn plain_media_menu(panel: WeakEntity<SemanticCanvasPanel>, media: PlainMediaMenu) -> AppMenu {
    let mut menu = AppMenu::new();
    if !media.empty {
        let preview_panel = panel.clone();
        let preview_node = media.node.clone();
        menu = menu.item(
            AppMenuItem::new(t!("canvas.semantic.media.node_menu.preview"))
                .concept(Concept::Preview)
                .on_select(move |_, window, cx| {
                    if let Some(panel) = preview_panel.upgrade() {
                        panel.update(cx, |panel, cx| {
                            panel.preview_card(&preview_node, window, cx);
                        });
                    }
                }),
        );
    }
    if !media.empty
        && let Some(address) = media
            .address
            .as_deref()
            .and_then(|address| Target::parse(address).ok())
            .filter(Target::is_media)
    {
        let reference = address.as_braced();
        menu = menu.item(
            AppMenuItem::new(t!("canvas.semantic.media.copy_reference"))
                .concept(Concept::Copy)
                .on_select(move |_, window, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(reference.clone()));
                    Toast::success(t!(
                        "workspace.inspector.media_reference_copied",
                        reference = reference.clone()
                    ))
                    .push(window, cx);
                }),
        );
    }
    let file_panel = panel.clone();
    let file_node = media.node.clone();
    let kind = media.kind;
    let file_label_key = if media.empty {
        "canvas.semantic.media.choose_file"
    } else {
        "canvas.semantic.media.replace_file"
    };
    menu = menu.item(
        AppMenuItem::new(t!(file_label_key))
            .concept(concept_for_media_kind(kind))
            .on_select(move |_, window, cx| {
                if let Some(panel) = file_panel.upgrade() {
                    panel.update(cx, |panel, cx| {
                        panel.pick_media_file_for_node(file_node.clone(), kind, window, cx);
                    });
                }
            }),
    );
    if !media.empty {
        let rename_panel = panel.clone();
        let rename_node = media.node.clone();
        menu = menu.item(
            AppMenuItem::new(t!("canvas.semantic.media.rename.menu"))
                .concept(Concept::Edit)
                .on_select(move |_, window, cx| {
                    if let Some(panel) = rename_panel.upgrade() {
                        panel.update(cx, |panel, cx| {
                            let title = panel
                                .projection
                                .card(&rename_node)
                                .map(|card| card.title().clone())
                                .unwrap_or_default();
                            panel.open_media_rename(rename_node.clone(), title, window, cx);
                        });
                    }
                }),
        );
    }
    let delete_panel = panel;
    menu.separator().item(
        AppMenuItem::new(t!("canvas.semantic.node_menu.delete"))
            .concept(Concept::Delete)
            .danger()
            .on_select(move |_, window, cx| {
                if let Some(panel) = delete_panel.upgrade() {
                    panel.update(cx, |panel, cx| panel.delete_selection(window, cx));
                }
            }),
    )
}

fn keyframe_item(
    panel: WeakEntity<SemanticCanvasPanel>,
    label: SharedString,
    edges: &'static [app::SeamEdge],
) -> AppMenuItem {
    AppMenuItem::new(label).on_select(move |_, _, cx| {
        if let Some(panel) = panel.upgrade() {
            panel.update(cx, |panel, cx| panel.lock_keyframes(edges, cx));
        }
    })
}

#[expect(
    clippy::too_many_arguments,
    reason = "the menu is assembled from independent card facts"
)]
fn node_menu(
    panel: WeakEntity<SemanticCanvasPanel>,
    plain_media: Option<PlainMediaMenu>,
    address: Option<String>,
    multi: bool,
    plugin_actions: Vec<app::PluginNodeAction>,
    entity_action: Option<(String, bool)>,
    keyframe_target: bool,
    derived: bool,
) -> AppMenu {
    if !multi && let Some(media) = plain_media {
        return plain_media_menu(panel, media);
    }
    let delete_panel = panel.clone();
    let mut menu = AppMenu::new();
    let mut leading = false;
    if multi {
        let smart_panel = panel.clone();
        let horizontal_panel = panel.clone();
        let vertical_panel = panel.clone();
        let grid_panel = panel.clone();
        let arrange_menu = AppMenu::new()
            .item(
                AppMenuItem::new(t!("canvas.semantic.node_menu.arrange_smart"))
                    .concept(Concept::AutoArrange)
                    .on_select(move |_, window, cx| {
                        arrange_selection_with(
                            &smart_panel,
                            |roots| ArrangeScope::SmartSelection(roots),
                            window,
                            cx,
                        );
                    }),
            )
            .item(
                AppMenuItem::new(t!("canvas.semantic.node_menu.arrange_horizontal")).on_select(
                    move |_, window, cx| {
                        arrange_selection_with(
                            &horizontal_panel,
                            |roots| ArrangeScope::Horizontal(roots),
                            window,
                            cx,
                        );
                    },
                ),
            )
            .item(
                AppMenuItem::new(t!("canvas.semantic.node_menu.arrange_vertical")).on_select(
                    move |_, window, cx| {
                        arrange_selection_with(
                            &vertical_panel,
                            |roots| ArrangeScope::Vertical(roots),
                            window,
                            cx,
                        );
                    },
                ),
            )
            .item(
                AppMenuItem::new(t!("canvas.semantic.node_menu.arrange_grid")).on_select(
                    move |_, window, cx| {
                        arrange_selection_with(
                            &grid_panel,
                            |roots| ArrangeScope::Grid(roots),
                            window,
                            cx,
                        );
                    },
                ),
            );
        menu = menu.submenu_with_concept(
            Concept::AutoArrange,
            t!("canvas.semantic.node_menu.arrange"),
            arrange_menu,
        );
        leading = true;
    }
    if keyframe_target {
        menu = menu.submenu_with_concept(
            Concept::Image,
            t!("canvas.semantic.keyframe.action"),
            AppMenu::new()
                .item(keyframe_item(
                    panel.clone(),
                    t!("canvas.semantic.keyframe.first").into(),
                    &[app::SeamEdge::First],
                ))
                .item(keyframe_item(
                    panel.clone(),
                    t!("canvas.semantic.keyframe.last").into(),
                    &[app::SeamEdge::Last],
                ))
                .item(keyframe_item(
                    panel.clone(),
                    t!("canvas.semantic.keyframe.both").into(),
                    &[app::SeamEdge::First, app::SeamEdge::Last],
                )),
        );
        leading = true;
    }
    if let Some(address) = address {
        leading = true;
        if let Some((label, show_ref_submenu)) = entity_action {
            if show_ref_submenu {
                let ref_panel = panel.clone();
                let ref_addr = address.clone();
                let desc_panel = panel.clone();
                let desc_addr = address.clone();
                menu = menu.submenu_with_concept(
                    Concept::Image,
                    label,
                    AppMenu::new()
                        .item(
                            AppMenuItem::new(t!(
                                "canvas.semantic.entity_generate.with_default_image"
                            ))
                            .on_select(move |_, _, cx| {
                                if let Some(panel) = ref_panel.upgrade() {
                                    panel.update(cx, |panel, cx| {
                                        panel.generate_image_for_entity(ref_addr.clone(), true, cx);
                                    });
                                }
                            }),
                        )
                        .item(
                            AppMenuItem::new(t!(
                                "canvas.semantic.entity_generate.description_only"
                            ))
                            .on_select(move |_, _, cx| {
                                if let Some(panel) = desc_panel.upgrade() {
                                    panel.update(cx, |panel, cx| {
                                        panel.generate_image_for_entity(
                                            desc_addr.clone(),
                                            false,
                                            cx,
                                        );
                                    });
                                }
                            }),
                        ),
                );
            } else {
                let gen_panel = panel.clone();
                let gen_addr = address.clone();
                menu = menu.item(AppMenuItem::new(label).concept(Concept::Image).on_select(
                    move |_, _, cx| {
                        if let Some(panel) = gen_panel.upgrade() {
                            panel.update(cx, |panel, cx| {
                                panel.generate_image_for_entity(gen_addr.clone(), false, cx);
                            });
                        }
                    },
                ));
            }
        }
        menu = menu.item(
            AppMenuItem::new(t!("canvas.semantic.node_menu.copy_address"))
                .concept(Concept::Copy)
                .on_select(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(address.clone()));
                }),
        );
    }
    let plugin_panel = panel.clone();
    if let Some(plugin_menu) = plugin_ui::plugin_node_actions_menu(
        &plugin_actions,
        Rc::new(move |action, window, cx| {
            if let Some(panel) = plugin_panel.upgrade() {
                let action = action.clone();
                panel.update(cx, |panel, cx| {
                    let node = panel
                        .selection
                        .nodes()
                        .first()
                        .and_then(|node| app::NodeId::parse(node.as_str()).ok());
                    if let Some(node) = node {
                        panel.invoke_plugin_action(action, node, window, cx);
                    }
                });
            }
        }),
    ) {
        menu = menu.submenu_with_concept(
            Concept::Plugins,
            t!("canvas.semantic.plugin_actions"),
            plugin_menu,
        );
        leading = true;
    }
    if leading && !derived {
        menu = menu.separator();
    }
    if !derived {
        menu = menu.item(
            AppMenuItem::new(t!("canvas.semantic.node_menu.delete"))
                .concept(Concept::Delete)
                .danger()
                .on_select(move |_, window, cx| {
                    if let Some(panel) = delete_panel.upgrade() {
                        panel.update(cx, |panel, cx| panel.delete_selection(window, cx));
                    }
                }),
        );
    }
    menu
}

pub fn card_plugin_media_type(card: &SemanticCard) -> Option<app::PluginNodeMediaType> {
    match card.card_type() {
        SemanticCardType::Reference => match card.generation() {
            Some(SemanticGenerationCategory::Image) => Some(app::PluginNodeMediaType::Image),
            Some(SemanticGenerationCategory::Video) => Some(app::PluginNodeMediaType::Video),
            Some(SemanticGenerationCategory::Audio) => Some(app::PluginNodeMediaType::Audio),
            None => None,
        },
        SemanticCardType::Media => match card.media_kind() {
            Some(MediaNodeKind::Image) => Some(app::PluginNodeMediaType::Image),
            Some(MediaNodeKind::Video) => Some(app::PluginNodeMediaType::Video),
            Some(MediaNodeKind::Audio) => Some(app::PluginNodeMediaType::Audio),
            None => Some(app::PluginNodeMediaType::Image),
        },
        SemanticCardType::Note => None,
    }
}

fn video_wire_item(
    panel: WeakEntity<SemanticCanvasPanel>,
    label: String,
    role: SemanticRole,
    target: String,
    focus_inputs: bool,
) -> AppMenuItem {
    AppMenuItem::new(label).on_select(move |_, _, cx| {
        if let Some(panel) = panel.upgrade() {
            let target = target.clone();
            panel.update(cx, |panel, cx| {
                panel.confirm_role_with(role, Some(target), focus_inputs, cx);
            });
        }
    })
}

fn video_wire_menu(panel: WeakEntity<SemanticCanvasPanel>, base: &str) -> AppMenu {
    let last_target = format!("{base}#last");
    let first_target = format!("{base}#first");
    let frame_menu = AppMenu::new()
        .item(video_wire_item(
            panel.clone(),
            t!("canvas.semantic.video_wire.reference_from_last").into_owned(),
            SemanticRole::ReferenceImage,
            last_target.clone(),
            false,
        ))
        .item(video_wire_item(
            panel.clone(),
            t!("canvas.semantic.video_wire.first_from_last").into_owned(),
            SemanticRole::FirstFrame,
            last_target.clone(),
            false,
        ))
        .item(video_wire_item(
            panel.clone(),
            t!("canvas.semantic.video_wire.first_from_first").into_owned(),
            SemanticRole::FirstFrame,
            first_target.clone(),
            false,
        ))
        .item(video_wire_item(
            panel.clone(),
            t!("canvas.semantic.video_wire.first_specific").into_owned(),
            SemanticRole::FirstFrame,
            last_target.clone(),
            true,
        ))
        .item(video_wire_item(
            panel.clone(),
            t!("canvas.semantic.video_wire.last_from_first").into_owned(),
            SemanticRole::LastFrame,
            first_target,
            false,
        ))
        .item(video_wire_item(
            panel.clone(),
            t!("canvas.semantic.video_wire.last_from_last").into_owned(),
            SemanticRole::LastFrame,
            last_target,
            false,
        ))
        .item(video_wire_item(
            panel.clone(),
            t!("canvas.semantic.video_wire.reference_video").into_owned(),
            SemanticRole::ReferenceVideo,
            base.to_owned(),
            false,
        ));
    let order_menu = AppMenu::new().item(video_wire_item(
        panel,
        t!("canvas.semantic.video_wire.sequence_only").into_owned(),
        SemanticRole::Sequence,
        base.to_owned(),
        false,
    ));
    AppMenu::new()
        .submenu(t!("canvas.semantic.video_wire.frame_group"), frame_menu)
        .submenu(t!("canvas.semantic.video_wire.order_group"), order_menu)
}

fn role_menu(panel: WeakEntity<SemanticCanvasPanel>, options: &[RoleOption]) -> AppMenu {
    let mut menu = AppMenu::new();
    for option in options {
        let role = option.role();
        let label = if option.replaces() {
            format!(
                "{} · {}",
                t!(option.label_key()),
                t!("canvas.semantic.role.replace")
            )
        } else {
            t!(option.label_key()).into_owned()
        };
        menu = menu.item(AppMenuItem::new(label).on_select({
            let panel = panel.clone();
            move |_, _, cx| {
                if let Some(panel) = panel.upgrade() {
                    panel.update(cx, |panel, cx| {
                        panel.confirm_role(role, cx);
                    });
                }
            }
        }));
    }
    menu
}

#[cfg(test)]
mod tests {
    use super::{
        ActiveGeneration, CanvasNoticeAction, CanvasThumbnail, CanvasThumbnails, CardLayoutEntry,
        EMPTY_CANVAS_VARIANT,
        GenerationPreview, LoadSequence, PendingPromptDrop, ProjectionLine, ProjectionPurpose,
        Selection, SemanticCanvasFitView, SemanticCanvasPanel, SemanticCanvasResetZoom,
        SemanticCanvasToggleSnap, SemanticCard, SemanticCardData, SemanticCardStatus,
        SemanticCardType, SemanticGenerationCategory, SemanticProjection, accepted_media_paths,
        apply_output_revisions, canvas_after_patches, card_ambient_motion, card_category,
        card_concept, card_content, card_focus_visible, card_has_thumbnail, card_metrics,
        card_output_media_item, card_preview_media, card_size, card_size_signature,
        card_size_signature_with_aspect, card_status_display, card_title_lines, card_type_label,
        coalesce_move_patches, consumer_counts, edge_dimming, edge_highlight_color,
        editing_context_focused, generation_preview, locate_card, media_asset_type, media_format_label, media_preview_path,
        menu_anchor, preview_prompt_drop, project_semantic_canvas, projection_edge_id,
        projection_edge_label, projection_graph_edge, reveal_target_bounds,
        settle_canvas_thumbnails, stepped_zoom,
    };
    use crate::canvas::nodes::card_layout::{AUDIO_MEDIA_ASPECT, CardTier};
    use crate::design::StatusTone;
    use crate::design::icons::Concept;
    use crate::design::media::cache::{DecodeTier, ThumbnailCache, ThumbnailRequest};
    use crate::design::media::extract::ExtractionService;
    use crate::design::media::frame::{MediaFit, MediaItem, MediaSource, MediaState};
    use crate::design::media::generation::{AmbientMotion, GenerationStatus};
    use crate::state::{AppState, ErrorCenter, UiPreferences, WorkspaceLayoutState};
    use app::{
        ArrangeScope, CanvasDocument, CanvasNode, CanvasNodeData, CreativeDefaults, MediaContent,
        MediaNodeKind, NewSemanticProject, NodeId, NoteContent, Point, SemanticCanvasEdit,
        SymbolId, ViewPatch, WorkspacePath,
    };
    use gpui_kit::base::test_support::texts;
    use gpui_kit::component::WindowExt as _;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{AppContext as _, Bounds, Context, TestAppContext, px};
    use project_model::EntityKind;
    use rust_i18n::t;
    use std::cell::{Cell, RefCell};
    use std::collections::{HashMap, HashSet};
    use std::path::PathBuf;
    use std::rc::Rc;
    use std::sync::Arc;
    use std::time::Duration;
    use theme::Category;

    fn reference_card(
        generation: Option<SemanticGenerationCategory>,
        entity_kind: Option<EntityKind>,
    ) -> SemanticCard {
        SemanticCard::new(SemanticCardData {
            id: NodeId::parse("reference-card").expect("node id"),
            card_type: SemanticCardType::Reference,
            title: "Li Laohan".into(),
            address: Some("li-laohan".to_owned()),
            variant: None,
            status: SemanticCardStatus::Neutral,
            locked: false,
            stale: false,
            generation,
            entity_kind,
            symbol_category: None,
            output: None,
            output_revision: 0,
            media_kind: None,
            media_empty: false,
            thumbnail: None,
            derived: false,
            local_title_card: false,
            local_preview_seconds: 1.0,
            local_preview_signature: 0,
            local_preview: None,
            position: Point::new(0.0, 0.0).expect("point"),
            size: None,
        })
    }

    fn projection_card(
        id: &NodeId,
        title: &str,
        card_type: SemanticCardType,
        generation: Option<SemanticGenerationCategory>,
    ) -> SemanticCard {
        SemanticCard::new(SemanticCardData {
            id: id.clone(),
            card_type,
            title: title.into(),
            address: None,
            variant: None,
            status: SemanticCardStatus::Neutral,
            locked: false,
            stale: false,
            generation,
            entity_kind: None,
            symbol_category: None,
            output: None,
            output_revision: 0,
            media_kind: None,
            media_empty: false,
            thumbnail: None,
            derived: false,
            local_title_card: false,
            local_preview_seconds: 1.0,
            local_preview_signature: 0,
            local_preview: None,
            position: Point::new(0.0, 0.0).expect("point"),
            size: None,
        })
    }

    fn media_card(id: &str, kind: MediaNodeKind, empty: bool) -> SemanticCard {
        let (title, address) = match kind {
            MediaNodeKind::Image => ("clip.png", "media:imports/clip.png"),
            MediaNodeKind::Video => ("clip.mp4", "media:imports/clip.mp4"),
            MediaNodeKind::Audio => ("voice.wav", "media:imports/voice.wav"),
        };
        let mut card = projection_card(
            &NodeId::parse(id).expect("node id"),
            title,
            SemanticCardType::Media,
            None,
        );
        card.media_kind = Some(kind);
        card.media_empty = empty;
        card.address = (!empty).then(|| address.to_owned());
        card
    }

    fn address_card(id: &str, address: &str) -> SemanticCard {
        let mut card = projection_card(
            &NodeId::parse(id).expect("node id"),
            address,
            SemanticCardType::Reference,
            None,
        );
        card.address = Some(address.to_owned());
        card
    }

    fn canvas_projection(
        cards: Vec<SemanticCard>,
        lines: Vec<ProjectionLine>,
    ) -> SemanticProjection {
        let mut projection = SemanticProjection::default();
        for card in cards {
            let index = projection.cards.len();
            projection.index.insert(card.id().clone(), index);
            projection.cards.push(card);
        }
        projection.lines = lines;
        projection
    }

    #[test]
    fn stepped_zoom_moves_in_steps_and_clamps_to_the_viewport_range() {
        let min = app::Viewport::MIN_ZOOM as f32;
        let max = app::Viewport::MAX_ZOOM as f32;
        assert_eq!(stepped_zoom(1.0, 0, min, max), 1.0);
        assert_eq!(stepped_zoom(1.0, 1, min, max), 1.25);
        assert_eq!(stepped_zoom(1.0, -1, min, max), 0.8);
        assert_eq!(stepped_zoom(max, 1, min, max), max);
        assert_eq!(stepped_zoom(min, -1, min, max), min);
    }

    #[test]
    fn reveal_target_bounds_include_the_immediate_lower_neighbor() {
        let graph_node = |id: &str, x: f32, y: f32, width: f32, height: f32| {
            let mut node = node_graph::GraphNode::default();
            node.id = node_graph::NodeId::new(id.to_owned());
            node.position = node_graph::Point::new(x, y);
            node.size = Some(node_graph::Size::new(width, height));
            node
        };
        let graph = node_graph::GraphData::new(
            vec![
                graph_node("focus", 440.0, 96.0, 280.0, 224.0),
                graph_node("note", 440.0, 340.0, 280.0, 44.0),
                graph_node("far", 440.0, 500.0, 280.0, 44.0),
                graph_node("side", 900.0, 340.0, 280.0, 44.0),
            ],
            Vec::new(),
        );
        let projection = canvas_projection(
            vec![
                projection_card(
                    &NodeId::parse("focus").expect("node id"),
                    "Focus",
                    SemanticCardType::Note,
                    None,
                ),
                projection_card(
                    &NodeId::parse("note").expect("node id"),
                    "Note",
                    SemanticCardType::Note,
                    None,
                ),
                projection_card(
                    &NodeId::parse("far").expect("node id"),
                    "Far",
                    SemanticCardType::Note,
                    None,
                ),
                projection_card(
                    &NodeId::parse("side").expect("node id"),
                    "Side",
                    SemanticCardType::Note,
                    None,
                ),
            ],
            Vec::new(),
        );
        let target = reveal_target_bounds(
            &graph,
            &node_graph::NodeId::new("focus"),
            &projection,
        )
        .expect("target bounds");
        assert_eq!(
            target,
            node_graph::Rect::new(
                node_graph::Point::new(440.0, 96.0),
                node_graph::Size::new(280.0, 288.0),
            )
        );
    }

    #[test]
    fn card_categories_follow_the_card_type_and_generation() {
        assert_eq!(
            card_category(&reference_card(
                Some(SemanticGenerationCategory::Video),
                None
            )),
            Category::Video
        );
        assert_eq!(card_category(&reference_card(None, None)), Category::Tool);
        assert_eq!(
            card_category(&media_card("image", MediaNodeKind::Image, false)),
            Category::Image
        );
        assert_eq!(
            card_category(&media_card("video", MediaNodeKind::Video, false)),
            Category::Video
        );
        assert_eq!(
            card_category(&media_card("audio", MediaNodeKind::Audio, true)),
            Category::Audio
        );
        assert_eq!(
            card_category(&projection_card(
                &NodeId::parse("note").expect("node id"),
                "note",
                SemanticCardType::Note,
                None,
            )),
            Category::Text
        );
    }

    #[test]
    fn card_type_labels_localize_builtin_types_and_leave_titles_and_ids_intact() {
        let generation = reference_card(Some(SemanticGenerationCategory::Image), None);
        assert_eq!(
            card_type_label(&generation).to_string(),
            t!("canvas.semantic.generation.image").to_string()
        );
        assert_eq!(generation.title().as_ref(), "Li Laohan");
        assert_eq!(generation.address(), Some("li-laohan"));
        let entity = reference_card(None, Some(EntityKind::Character));
        assert_eq!(
            card_type_label(&entity).to_string(),
            t!("workspace.inspector.kind.character").to_string()
        );
        let media = media_card("image-node", MediaNodeKind::Image, false);
        assert_eq!(
            card_type_label(&media).to_string(),
            t!("canvas.semantic.media.create_image").to_string()
        );
        let note = projection_card(
            &NodeId::parse("note").expect("node id"),
            "note",
            SemanticCardType::Note,
            None,
        );
        assert_eq!(
            card_type_label(&note).to_string(),
            t!("canvas.semantic.card.note").to_string()
        );
    }

    #[test]
    fn generation_status_labels_cover_missing_invalid_locked_and_active_states() {
        let mut card = reference_card(Some(SemanticGenerationCategory::Image), None);
        card.status = SemanticCardStatus::Missing;
        let content = card_content(&card, false, None);
        assert!(content.meta);
        assert!(content.status);
        let (tone, label) = card_status_display(&card, None).expect("missing status");
        assert_eq!(tone, StatusTone::Neutral);
        assert_eq!(
            label.to_string(),
            t!("canvas.semantic.status.missing").to_string()
        );
        card.status = SemanticCardStatus::Ready;
        assert!(!card_content(&card, false, None).status);
        assert!(card_status_display(&card, None).is_none());
        card.status = SemanticCardStatus::Neutral;
        assert!(!card_content(&card, false, None).status);
        assert!(card_status_display(&card, None).is_none());
        card.status = SemanticCardStatus::Invalid;
        assert!(card_content(&card, false, None).status);
        let (tone, label) = card_status_display(&card, None).expect("invalid status");
        assert_eq!(tone, StatusTone::Danger);
        assert_eq!(
            label.to_string(),
            t!("canvas.semantic.status.invalid").to_string()
        );
        card.status = SemanticCardStatus::Missing;
        card.locked = true;
        let (tone, label) = card_status_display(&card, None).expect("locked missing status");
        assert_eq!(tone, StatusTone::Neutral);
        assert_eq!(
            label.to_string(),
            format!(
                "{} · {}",
                t!("canvas.semantic.status.missing"),
                t!("canvas.semantic.status.locked")
            )
        );
        card.status = SemanticCardStatus::Ready;
        assert!(card_content(&card, false, None).status);
        let (tone, label) = card_status_display(&card, None).expect("locked status");
        assert_eq!(tone, StatusTone::Neutral);
        assert_eq!(
            label.to_string(),
            t!("canvas.semantic.status.locked").to_string()
        );
        card.stale = true;
        let (tone, label) = card_status_display(&card, None).expect("locked stale status");
        assert_eq!(tone, StatusTone::Warning);
        assert_eq!(
            label.to_string(),
            format!(
                "{} · {}",
                t!("canvas.semantic.status.stale"),
                t!("canvas.semantic.status.locked")
            )
        );
        card.locked = false;
        assert!(card_content(&card, false, None).status);
        let (tone, label) = card_status_display(&card, None).expect("stale status");
        assert_eq!(tone, StatusTone::Warning);
        assert_eq!(
            label.to_string(),
            t!("canvas.semantic.status.stale").to_string()
        );
        card.stale = false;
        card.locked = true;
        let active = ActiveGeneration {
            status: GenerationStatus::Running,
            elapsed: Duration::from_secs(12),
            progress: Some(0.5),
            stage: None,
        };
        let (tone, label) = card_status_display(&card, Some(&active)).expect("active status");
        assert_eq!(tone, StatusTone::Running);
        assert_eq!(label, active.indicator_text());
    }

    #[test]
    fn generation_placeholders_keep_category_aspects_and_ready_results_keep_their_own() {
        let audio = reference_card(Some(SemanticGenerationCategory::Audio), None);
        assert!(!card_content(&audio, false, None).compact_strip);
        let active_audio = card_content(&audio, true, None);
        assert!(active_audio.compact_strip);
        assert_eq!(active_audio.thumbnail_aspect, None);
        let image = reference_card(Some(SemanticGenerationCategory::Image), None);
        let active_image = card_content(&image, true, Some(0.75));
        assert_eq!(active_image.thumbnail_aspect, None);
        assert!(!active_image.compact_strip);
        let ready_image = card_content(&image, false, Some(0.75));
        assert_eq!(ready_image.thumbnail_aspect, Some(0.75));
    }

    #[test]
    fn locate_card_matches_generation_entity_and_variant_addresses() {
        let cards = vec![
            address_card("shot-card", "shot"),
            address_card("hero-card", "hero"),
            address_card("hero-variant-card", "hero/lin"),
        ];
        assert_eq!(
            locate_card(&cards, "shot").map(|card| card.id().as_str()),
            Some("shot-card")
        );
        assert_eq!(
            locate_card(&cards, "hero").map(|card| card.id().as_str()),
            Some("hero-card")
        );
        assert_eq!(
            locate_card(&cards, "hero/lin").map(|card| card.id().as_str()),
            Some("hero-variant-card")
        );
        let root_only = vec![address_card("hero-card", "hero")];
        assert_eq!(
            locate_card(&root_only, "hero/lin").map(|card| card.id().as_str()),
            Some("hero-card")
        );
        let variant_only = vec![address_card("hero-variant-card", "hero/lin")];
        assert_eq!(
            locate_card(&variant_only, "hero/other").map(|card| card.id().as_str()),
            Some("hero-variant-card")
        );
        assert!(locate_card(&cards, "missing").is_none());
    }

    #[test]
    fn reference_cards_use_their_entity_kind_icon_without_a_generation_category() {
        assert_eq!(
            card_concept(&reference_card(None, Some(EntityKind::Character))),
            Concept::Character
        );
        assert_eq!(
            card_concept(&reference_card(None, Some(EntityKind::Location))),
            Concept::Location
        );
        assert_eq!(
            card_concept(&reference_card(None, Some(EntityKind::Prop))),
            Concept::Prop
        );
        assert_eq!(
            card_concept(&reference_card(None, Some(EntityKind::Style))),
            Concept::Style
        );
        assert_eq!(
            card_concept(&reference_card(None, Some(EntityKind::Voice))),
            Concept::Voice
        );
        assert_eq!(
            card_concept(&reference_card(None, Some(EntityKind::Other))),
            Concept::AssetLibrary
        );
        assert_eq!(
            card_concept(&reference_card(None, None)),
            Concept::AssetLibrary
        );
        assert_eq!(
            card_concept(&reference_card(
                Some(SemanticGenerationCategory::Image),
                Some(EntityKind::Character)
            )),
            Concept::Image
        );
    }

    #[test]
    fn projection_edges_carry_projected_labels() {
        let source = NodeId::parse("source").expect("source");
        let target = NodeId::parse("target").expect("target");
        let sequence = ProjectionLine::new(
            source.clone(),
            target.clone(),
            ProjectionPurpose::Sequence,
            String::new(),
            vec!["sequence".to_owned()],
            1,
        );
        let edge = projection_graph_edge(&sequence);
        assert_eq!(edge.label, projection_edge_label(&sequence));
        assert!(edge.label.is_some());
        assert_eq!(edge.style, node_graph::EdgeStyle::Dashed);
        assert!(edge.quiet);
        assert_eq!(edge.to.port.as_str(), "in");

        let input = ProjectionLine::new(
            source.clone(),
            target.clone(),
            ProjectionPurpose::Input,
            "inn".to_owned(),
            vec!["first-frame".to_owned()],
            1,
        );
        let edge = projection_graph_edge(&input);
        assert_eq!(edge.label, projection_edge_label(&input));
        assert!(edge.label.is_some());
        assert_eq!(edge.style, node_graph::EdgeStyle::Bezier);
        assert!(!edge.quiet);
        assert_eq!(edge.to.port.as_str(), "in");

        let prompt = ProjectionLine::new(
            source,
            target,
            ProjectionPurpose::Prompt,
            "inn".to_owned(),
            Vec::new(),
            1,
        );
        let edge = projection_graph_edge(&prompt);
        assert_eq!(edge.label, projection_edge_label(&prompt));
        assert_eq!(edge.style, node_graph::EdgeStyle::Bezier);
        assert!(edge.quiet);
        assert_eq!(edge.to.port.as_str(), "prompt");
    }

    #[test]
    fn edge_dimming_grows_with_the_number_of_consumers_and_faster_for_references() {
        let shot = reference_card(Some(SemanticGenerationCategory::Image), None);
        let character = reference_card(None, Some(EntityKind::Character));
        let input =
            |source: &SemanticCard, count| edge_dimming(ProjectionPurpose::Input, Some(source), count);

        assert_eq!(input(&shot, 1), 0.0);
        for count in 1..12 {
            let step = input(&shot, count + 1) - input(&shot, count);
            assert!(step > 0.0 && step < 0.1);
        }
        assert_eq!(input(&shot, 40), 1.0);
        assert_eq!(input(&character, 1), 0.0);
        for count in 2..12 {
            assert!(input(&character, count) > input(&shot, count));
            assert!(input(&character, count) - input(&character, count - 1) < 0.25);
        }
        assert_eq!(input(&character, 40), 1.0);
        assert_eq!(
            edge_dimming(ProjectionPurpose::Sequence, Some(&character), 40),
            0.0
        );
    }

    #[test]
    fn consumer_counts_ignore_sequence_lines_and_repeated_links() {
        let id = |value: &str| NodeId::parse(value).expect("node id");
        let line = |target: &str, purpose| {
            ProjectionLine::new(
                id("frame"),
                id(target),
                purpose,
                "@frame".to_owned(),
                Vec::new(),
                1,
            )
        };
        let lines = [
            line("shot-a", ProjectionPurpose::Input),
            line("shot-a", ProjectionPurpose::Prompt),
            line("shot-b", ProjectionPurpose::Sequence),
        ];
        assert_eq!(consumer_counts(&lines).get(&id("frame")), Some(&1));
        let lines = [
            line("shot-a", ProjectionPurpose::Input),
            line("shot-b", ProjectionPurpose::Input),
        ];
        assert_eq!(consumer_counts(&lines).get(&id("frame")), Some(&2));
    }

    #[gpui_kit::test]
    fn notice_and_prompt_preview_anchor_to_the_canvas_top_right(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let harness = runtime
            .block_on(app::test_support::TestAppHarness::start())
            .expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        runtime
            .block_on(
                handle.create_semantic_project(
                    NewSemanticProject::new(directory.path().to_path_buf(), "Canvas")
                        .with_creative_defaults(CreativeDefaults::default()),
                ),
            )
            .expect("project created");
        runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                theme::ThemeRegistry::with_builtins()
                    .resolve(&theme::ThemePreference::default(), None),
                cx,
            );
        });
        let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
        let document = CanvasDocument::new("main".to_owned(), "Main".to_owned()).expect("canvas");
        let panel = cx.update(|cx| {
            cx.new(|cx| {
                SemanticCanvasPanel::build(
                    state,
                    WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path"),
                    document,
                    None,
                    cx,
                )
            })
        });
        panel.update(cx, |panel, cx| {
            panel.show_notice("Saved".into(), cx);
            panel.pending_prompt = Some(PendingPromptDrop {
                file: "canvases/main/nodes/shot.xml".to_owned(),
                address: "hero".to_owned(),
                preview: preview_prompt_drop("a rainy inn", "hero").expect("preview"),
            });
            cx.notify();
        });
        let (_root, window) = cx.add_window_view(|window, cx| {
            gpui_kit::component::Root::new(panel.clone(), window, cx)
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
        });
        let margin = window.update(|_, cx| {
            f32::from(
                cx.global::<theme::AppTheme>()
                    .style
                    .layout
                    .canvas_edge_margin,
            )
        });
        window.update(|window, _| {
            let surface = window.find("semantic-canvas-surface").bounds();
            let surface_right = f32::from(surface.origin.x) + f32::from(surface.size.width);
            let surface_top = f32::from(surface.origin.y);
            let notice = window.find("semantic-canvas-notice").bounds();
            let preview = window.find("semantic-prompt-preview").bounds();
            let notice_right = f32::from(notice.origin.x) + f32::from(notice.size.width);
            let preview_right = f32::from(preview.origin.x) + f32::from(preview.size.width);
            assert!((notice_right - (surface_right - margin)).abs() < 1.5);
            assert!((f32::from(notice.origin.y) - (surface_top + margin)).abs() < 1.5);
            assert!((preview_right - (surface_right - margin)).abs() < 1.5);
            assert!((f32::from(preview.origin.y) - (surface_top + margin)).abs() < 1.5);
            assert!(f32::from(notice.origin.x) > f32::from(surface.origin.x));
            assert!(f32::from(preview.origin.x) > f32::from(surface.origin.x));
            assert!(window.try_find("semantic-prompt-confirm").is_some());
        });
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[test]
    fn canvas_menus_stay_inside_the_surface_and_clear_the_minimap() {
        let surface = (960.0, 600.0);
        let clamped = menu_anchor(node_graph::Point::new(1200.0, 700.0), surface, 16.0, false);
        assert_eq!(clamped.x, 944.0);
        assert_eq!(clamped.y, 584.0);
        let cleared = menu_anchor(node_graph::Point::new(880.0, 560.0), surface, 16.0, true);
        assert_eq!(cleared.x, 540.0);
        assert_eq!(cleared.y, 560.0);
        let position = node_graph::Point::new(350.0, 560.0);
        assert_eq!(menu_anchor(position, (400.0, 600.0), 16.0, false), position);
    }

    #[test]
    fn local_canvas_patches_move_nodes_before_a_reload() {
        let node = NodeId::parse("card").expect("node id");
        let document = CanvasDocument::new("main".to_owned(), "Main".to_owned())
            .expect("canvas")
            .with_nodes(vec![CanvasNode::new(
                node.clone(),
                CanvasNodeData::Note(NoteContent::new("move me".to_owned())),
                Point::new(10.0, 20.0).expect("point"),
            )])
            .expect("nodes");
        let updated = canvas_after_patches(
            &document,
            &[ViewPatch::MoveNode {
                node: node.clone(),
                position: Point::new(80.0, 90.0).expect("point"),
            }],
        )
        .expect("patched canvas");
        let moved = updated.node(&node).expect("moved node");
        assert_eq!(moved.position().x(), 80.0);
        assert_eq!(moved.position().y(), 90.0);
    }

    #[test]
    fn keyframes_sit_left_of_the_video_and_skip_occupied_columns() {
        let video = (800.0, 100.0, 320.0, 240.0);
        assert_eq!(
            super::keyframe_positions((800.0, 100.0), 1, &[video]),
            [(320.0, 100.0)]
        );
        let below = (300.0, 400.0, 320.0, 240.0);
        assert_eq!(
            super::keyframe_positions((800.0, 100.0), 1, &[video, below]),
            [(320.0, 100.0)]
        );
        assert_eq!(
            super::keyframe_positions((800.0, 100.0), 2, &[video, below]),
            [(-80.0, 100.0), (-80.0, 388.0)]
        );
    }

    #[test]
    fn queued_moves_coalesce_to_the_latest_position() {
        let node = NodeId::parse("card").expect("node id");
        let mut patches = vec![
            ViewPatch::MoveNode {
                node: node.clone(),
                position: Point::new(10.0, 20.0).expect("point"),
            },
            ViewPatch::MoveNode {
                node: node.clone(),
                position: Point::new(30.0, 40.0).expect("point"),
            },
        ];
        coalesce_move_patches(&mut patches);
        assert_eq!(patches.len(), 1);
        assert!(matches!(patches[0], ViewPatch::MoveNode { .. }));
        if let ViewPatch::MoveNode { position, .. } = &patches[0] {
            assert_eq!(position.x(), 30.0);
            assert_eq!(position.y(), 40.0);
        }
    }

    #[gpui_kit::test]
    fn arrange_canvas_queues_flow_and_cluster_layout(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let harness = runtime
            .block_on(app::test_support::TestAppHarness::start())
            .expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        runtime
            .block_on(
                handle.create_semantic_project(
                    NewSemanticProject::new(directory.path().to_path_buf(), "Canvas")
                        .with_creative_defaults(CreativeDefaults::default()),
                ),
            )
            .expect("project created");
        runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
        let empty =
            CanvasDocument::new("main".to_owned(), "Main".to_owned()).expect("empty canvas");
        let panel = cx.update(|cx| {
            cx.new(|cx| {
                SemanticCanvasPanel::build(
                    state,
                    WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path"),
                    empty,
                    None,
                    cx,
                )
            })
        });
        let flow_a = NodeId::parse("flow-a").expect("node id");
        let flow_b = NodeId::parse("flow-b").expect("node id");
        let hero = NodeId::parse("hero").expect("node id");
        let hero_two = NodeId::parse("hero-2").expect("node id");
        let plate = NodeId::parse("plate").expect("node id");
        let note = |id: &NodeId, text: &str, x: f64, y: f64| {
            CanvasNode::new(
                id.clone(),
                CanvasNodeData::Note(NoteContent::new(text.to_owned())),
                Point::new(x, y).expect("point"),
            )
        };
        let document = CanvasDocument::new("main".to_owned(), "Main".to_owned())
            .expect("canvas")
            .with_nodes(vec![
                note(&flow_a, "flow a", 500.0, 200.0),
                note(&flow_b, "flow b", 700.0, 300.0),
                note(&hero, "hero", 0.0, 900.0),
                note(&hero_two, "hero two", 100.0, 900.0),
                note(&plate, "plate", 200.0, 900.0),
            ])
            .expect("nodes");
        let cards = vec![
            projection_card(
                &flow_a,
                "A",
                SemanticCardType::Reference,
                Some(SemanticGenerationCategory::Image),
            ),
            projection_card(
                &flow_b,
                "B",
                SemanticCardType::Reference,
                Some(SemanticGenerationCategory::Image),
            ),
            projection_card(&hero, "Hero", SemanticCardType::Media, None),
            projection_card(&hero_two, "Hero two", SemanticCardType::Media, None),
            projection_card(&plate, "Plate", SemanticCardType::Note, None),
        ];
        let lines = vec![ProjectionLine::new(
            flow_a.clone(),
            flow_b.clone(),
            ProjectionPurpose::Input,
            String::new(),
            Vec::new(),
            1,
        )];
        let measured_sizes = cards
            .iter()
            .map(|card| {
                (
                    node_graph::NodeId::new(card.id().as_str().to_owned()),
                    (
                        node_graph::Size::new(200.0, 120.0),
                        card_size_signature(card),
                    ),
                )
            })
            .collect::<HashMap<_, _>>();
        panel.update(cx, |panel, cx| {
            panel.document = Some(Arc::new(document));
            panel.node_sizes = measured_sizes;
            panel.projection = canvas_projection(cards, lines);
            panel.canvas_edit_in_flight = true;
            panel.arrange_canvas(None, None, cx);
        });
        let patches = cx.update(|cx| panel.read(cx).queued_canvas_edits.clone());
        let mut moved = HashMap::new();
        for patch in &patches {
            if let ViewPatch::MoveNode { node, position } = patch {
                moved.insert(node.clone(), position.clone());
            }
        }
        let width = 200.0;
        let height = 120.0;
        let rectangle = |id: &NodeId| {
            let position = moved.get(id).expect("moved node");
            (position.x(), position.y(), width, height)
        };
        let (flow_a_x, flow_a_y, _, _) = rectangle(&flow_a);
        let (flow_b_x, _, _, _) = rectangle(&flow_b);
        let (hero_x, hero_y, _, _) = rectangle(&hero);
        let (hero_two_x, hero_two_y, _, _) = rectangle(&hero_two);
        let (_, plate_y, _, _) = rectangle(&plate);
        assert!(flow_a_x < flow_b_x);
        assert!(hero_y > flow_a_y + height);
        assert_eq!(hero_y, hero_two_y);
        assert!(hero_x < hero_two_x);
        assert!(plate_y > hero_y + height);
        let boxes = [
            rectangle(&flow_a),
            rectangle(&flow_b),
            rectangle(&hero),
            rectangle(&hero_two),
            rectangle(&plate),
        ];
        for (index, first) in boxes.iter().enumerate() {
            for second in &boxes[index + 1..] {
                let overlaps = first.0 < second.0 + second.2
                    && second.0 < first.0 + first.2
                    && first.1 < second.1 + second.3
                    && second.1 < first.1 + first.3;
                assert!(!overlaps);
            }
        }
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn apply_document_rebuilds_the_graph_from_the_new_document(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let harness = runtime
            .block_on(app::test_support::TestAppHarness::start())
            .expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        runtime
            .block_on(
                handle.create_semantic_project(
                    NewSemanticProject::new(directory.path().to_path_buf(), "Canvas")
                        .with_creative_defaults(CreativeDefaults::default()),
                ),
            )
            .expect("project created");
        runtime
            .block_on(handle.write_project_file(
                &WorkspacePath::parse("entities/hero.xml").expect("entity path"),
                "<entity id=\"hero\" kind=\"character\" name=\"Hero\"><variant id=\"default\" name=\"Base\"><desc>calm</desc></variant></entity>",
                None,
            ))
            .expect("entity written");
        runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
        let empty =
            CanvasDocument::new("main".to_owned(), "Main".to_owned()).expect("empty canvas");
        let panel = cx.update(|cx| {
            cx.new(|cx| {
                SemanticCanvasPanel::build(
                    state,
                    WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path"),
                    empty,
                    None,
                    cx,
                )
            })
        });
        let document = CanvasDocument::new("main".to_owned(), "Main".to_owned())
            .expect("canvas")
            .with_nodes(vec![CanvasNode::new(
                NodeId::parse("hero-card").expect("node id"),
                CanvasNodeData::Note(NoteContent::new("hero".to_owned())),
                Point::new(10.0, 20.0).expect("point"),
            )])
            .expect("nodes");
        panel.update(cx, |panel, cx| {
            panel.apply_document(document, None, cx);
        });
        let bounds = cx.update(|cx| {
            panel
                .read(cx)
                .graph
                .read(cx)
                .content_bounds(Some(&[node_graph::NodeId::new("hero-card")]))
        });
        assert!(bounds.is_some());
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn node_sizes_survive_document_reloads_and_follow_the_card_signature(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let harness = runtime
            .block_on(app::test_support::TestAppHarness::start())
            .expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        runtime
            .block_on(
                handle.create_semantic_project(
                    NewSemanticProject::new(directory.path().to_path_buf(), "Canvas")
                        .with_creative_defaults(CreativeDefaults::default()),
                ),
            )
            .expect("project created");
        runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
        let empty =
            CanvasDocument::new("main".to_owned(), "Main".to_owned()).expect("empty canvas");
        let panel = cx.update(|cx| {
            cx.new(|cx| {
                SemanticCanvasPanel::build(
                    state,
                    WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path"),
                    empty,
                    None,
                    cx,
                )
            })
        });
        let document = CanvasDocument::new("main".to_owned(), "Main".to_owned())
            .expect("canvas")
            .with_nodes(vec![CanvasNode::new(
                NodeId::parse("note-card").expect("node id"),
                CanvasNodeData::Note(NoteContent::new("first draft".to_owned())),
                Point::new(10.0, 20.0).expect("point"),
            )])
            .expect("nodes");
        panel.update(cx, |panel, cx| {
            panel.apply_document(document.clone(), None, cx);
        });
        let card_id = NodeId::parse("note-card").expect("node id");
        let graph_id = node_graph::NodeId::new("note-card");
        let measured = node_graph::Size::new(320.0, 240.0);
        let moved = CanvasDocument::new("main".to_owned(), "Main".to_owned())
            .expect("canvas")
            .with_nodes(vec![CanvasNode::new(
                card_id.clone(),
                CanvasNodeData::Note(NoteContent::new("first draft".to_owned())),
                Point::new(40.0, 20.0).expect("point"),
            )])
            .expect("nodes");
        panel.update(cx, |panel, cx| {
            let signature =
                card_size_signature(panel.projection.card(&card_id).expect("projected card"));
            panel
                .node_sizes
                .insert(graph_id.clone(), (measured, signature));
            panel.apply_document(moved, None, cx);
        });
        let node = cx
            .update(|cx| panel.read(cx).graph.read(cx).node(&graph_id).cloned())
            .expect("graph node");
        assert_eq!(node.position, node_graph::Point::new(40.0, 20.0));
        assert_eq!(node.size, Some(measured));
        assert!(!node.size_is_provisional);

        let changed = CanvasDocument::new("main".to_owned(), "Main".to_owned())
            .expect("canvas")
            .with_nodes(vec![CanvasNode::new(
                card_id.clone(),
                CanvasNodeData::Note(NoteContent::new("rewritten".to_owned())),
                Point::new(10.0, 20.0).expect("point"),
            )])
            .expect("nodes");
        panel.update(cx, |panel, cx| {
            panel.apply_document(changed, None, cx);
        });
        let node = cx
            .update(|cx| panel.read(cx).graph.read(cx).node(&graph_id).cloned())
            .expect("graph node");
        assert!(node.size_is_provisional);
        assert_ne!(node.size, Some(measured));

        panel.update(cx, |panel, cx| {
            panel.in_flight_canvas_edits = vec![ViewPatch::MoveNode {
                node: card_id.clone(),
                position: Point::new(120.0, 80.0).expect("point"),
            }];
            panel.queued_canvas_edits = vec![ViewPatch::MoveNode {
                node: card_id.clone(),
                position: Point::new(240.0, 160.0).expect("point"),
            }];
            panel.document_project = Some("another-project".to_owned());
            panel.apply_document(document, None, cx);
            assert!(panel.in_flight_canvas_edits.is_empty());
            assert!(panel.queued_canvas_edits.is_empty());
            assert_eq!(
                panel.projection.card(&card_id).map(|card| card.position()),
                Some(Point::new(10.0, 20.0).expect("point"))
            );
        });
        assert!(cx.update(|cx| panel.read(cx).node_sizes.is_empty()));
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn remeasure_invalidates_generation_card_size_across_task_changes(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let harness = runtime
            .block_on(app::test_support::TestAppHarness::start())
            .expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        runtime
            .block_on(
                handle.create_semantic_project(
                    NewSemanticProject::new(directory.path().to_path_buf(), "Canvas")
                        .with_creative_defaults(CreativeDefaults::default()),
                ),
            )
            .expect("project created");
        runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
        let empty =
            CanvasDocument::new("main".to_owned(), "Main".to_owned()).expect("empty canvas");
        let panel = cx.update(|cx| {
            cx.new(|cx| {
                SemanticCanvasPanel::build(
                    state.clone(),
                    WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path"),
                    empty,
                    None,
                    cx,
                )
            })
        });
        let card_id = NodeId::parse("generation-card").expect("node id");
        let symbol = SymbolId::parse("shot").expect("symbol");
        let mut card = projection_card(
            &card_id,
            "Shot",
            SemanticCardType::Reference,
            Some(SemanticGenerationCategory::Image),
        );
        card.address = Some(symbol.as_str().to_owned());
        let graph_id = node_graph::NodeId::new(card_id.as_str());
        let measured = node_graph::Size::new(256.0, 420.0);
        panel.update(cx, |panel, cx| {
            panel.projection = canvas_projection(vec![card.clone()], Vec::new());
            let signature = panel.card_size_signature(&card, cx);
            panel
                .node_sizes
                .insert(graph_id.clone(), (measured, signature));
            panel.rebuild_graph(cx);
        });
        let node = cx
            .update(|cx| panel.read(cx).graph.read(cx).node(&graph_id).cloned())
            .expect("graph node");
        assert_eq!(node.size, Some(measured));
        assert!(!node.size_is_provisional);

        state.update(cx, |state, cx| {
            state.begin_generation_start(symbol.clone(), cx);
        });
        let node = cx
            .update(|cx| panel.read(cx).graph.read(cx).node(&graph_id).cloned())
            .expect("graph node");
        assert!(node.size_is_provisional);

        panel.update(cx, |panel, cx| {
            let signature = panel.card_size_signature(&card, cx);
            panel
                .node_sizes
                .insert(graph_id.clone(), (measured, signature));
            let changed = panel.graph.update(cx, |graph, cx| {
                let changed = graph.set_node_measured_size(&graph_id, measured);
                if changed {
                    cx.notify();
                }
                changed
            });
            assert!(changed);
        });
        let task = app::TaskId::new();
        state.update(cx, |state, cx| {
            state.register_generation_task(symbol.clone(), task.clone(), cx);
        });
        let node = cx
            .update(|cx| panel.read(cx).graph.read(cx).node(&graph_id).cloned())
            .expect("graph node");
        assert!(!node.size_is_provisional);

        state.update(cx, |state, cx| {
            state.clear_generation_task(&symbol, &task, cx);
        });
        let node = cx
            .update(|cx| panel.read(cx).graph.read(cx).node(&graph_id).cloned())
            .expect("graph node");
        assert!(node.size_is_provisional);

        panel.update(cx, |panel, cx| {
            panel.node_sizes.insert(graph_id.clone(), (measured, 0));
            panel.graph.update(cx, |graph, _| {
                assert!(graph.set_node_measured_size(&graph_id, measured));
            });
        });
        state.update(cx, |_, cx| cx.notify());
        let provisional = |cx: &mut TestAppContext| {
            cx.update(|cx| {
                panel
                    .read(cx)
                    .graph
                    .read(cx)
                    .node(&graph_id)
                    .expect("graph node")
                    .size_is_provisional
            })
        };
        assert!(!provisional(cx));

        let cache = panel.read_with(cx, |panel, _| panel.thumbnail_cache.clone());
        cache.update(cx, |_, cx| cx.notify());
        cache.update(cx, |_, cx| cx.notify());
        assert!(!provisional(cx));
        panel.update(cx, |panel, cx| {
            assert!(panel.remeasure_scheduled);
            panel.remeasure_decoded_nodes(cx);
            assert!(!panel.remeasure_scheduled);
        });
        assert!(!provisional(cx));
        panel.update(cx, |panel, cx| {
            let mut decoded = card.clone();
            decoded.output = Some("media/outputs/shot-1.png".to_owned());
            panel.projection = canvas_projection(vec![decoded], Vec::new());
            panel.remeasure_scheduled = true;
            panel.remeasure_decoded_nodes(cx);
        });
        assert!(provisional(cx));
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[test]
    fn card_clones_share_data_until_a_mutation_refreshes_the_fingerprint() {
        let mut card = reference_card(Some(SemanticGenerationCategory::Image), None);
        let original = card.fingerprint();
        let snapshot = card.clone();
        assert!(Arc::ptr_eq(&card.data, &snapshot.data));
        card.stale = true;
        assert_ne!(card.fingerprint(), original);
        assert_eq!(snapshot.fingerprint(), original);
        assert!(!snapshot.stale());
        card.stale = false;
        assert_eq!(card.fingerprint(), original);
        card.local_preview = Some(PathBuf::from("preview.png"));
        assert_ne!(card.fingerprint(), original);
    }

    #[test]
    fn ambient_motion_needs_a_readable_card_and_a_still_viewport() {
        for tier in [CardTier::Compact, CardTier::Full] {
            assert_eq!(
                card_ambient_motion(tier, false, true),
                AmbientMotion::Stepped
            );
            assert_eq!(card_ambient_motion(tier, true, true), AmbientMotion::Paused);
            assert_eq!(card_ambient_motion(tier, false, false), AmbientMotion::Off);
        }
        for tier in [CardTier::Glyph, CardTier::Minimal] {
            assert_eq!(card_ambient_motion(tier, false, true), AmbientMotion::Off);
        }
    }

    fn note_canvas(notes: &[(&str, &str, f64)]) -> CanvasDocument {
        CanvasDocument::new("main".to_owned(), "Main".to_owned())
            .expect("canvas")
            .with_nodes(
                notes
                    .iter()
                    .map(|(id, text, x)| {
                        CanvasNode::new(
                            NodeId::parse(id).expect("node id"),
                            CanvasNodeData::Note(NoteContent::new((*text).to_owned())),
                            Point::new(*x, 20.0).expect("point"),
                        )
                    })
                    .collect(),
            )
            .expect("nodes")
    }

    #[gpui_kit::test]
    fn projection_refreshes_touch_only_the_changed_cards(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let harness = runtime
            .block_on(app::test_support::TestAppHarness::start())
            .expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        runtime
            .block_on(
                handle.create_semantic_project(
                    NewSemanticProject::new(directory.path().to_path_buf(), "Canvas")
                        .with_creative_defaults(CreativeDefaults::default()),
                ),
            )
            .expect("project created");
        runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
        let panel = cx.update(|cx| {
            cx.new(|cx| {
                SemanticCanvasPanel::build(
                    state,
                    WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path"),
                    note_canvas(&[("a", "first", 0.0), ("b", "second", 400.0)]),
                    None,
                    cx,
                )
            })
        });
        let note_a = NodeId::parse("a").expect("node id");
        let note_b = NodeId::parse("b").expect("node id");
        let graph_a = node_graph::NodeId::new("a");
        let graph_b = node_graph::NodeId::new("b");
        let notifications = Rc::new(Cell::new(0));
        let _subscription = cx.update(|cx| {
            let graph = panel.read(cx).graph.clone();
            let notifications = notifications.clone();
            cx.observe(&graph, move |_, _| {
                notifications.set(notifications.get() + 1);
            })
        });
        panel.update(cx, |panel, _| {
            for card in panel.projection.cards() {
                panel.card_layouts.borrow_mut().insert(
                    card.id().clone(),
                    CardLayoutEntry {
                        fingerprint: card.fingerprint(),
                        em_bits: 0,
                        width_bucket: 0,
                        tier: CardTier::Full,
                        title_lines: 1,
                        viewport_epoch: 0,
                        tier_deferred: false,
                    },
                );
            }
        });
        let version = panel.read_with(cx, |panel, cx| panel.graph.read(cx).version());
        assert!(!panel.update(cx, |panel, cx| panel.refresh_projection(cx)));
        assert_eq!(notifications.get(), 0);
        panel.read_with(cx, |panel, cx| {
            assert_eq!(panel.graph.read(cx).version(), version);
            assert_eq!(panel.card_layouts.borrow().len(), 2);
        });

        panel.update(cx, |panel, cx| {
            let slot = panel.graph.read(cx).node_slot_generation(&graph_a);
            panel.document = Some(Arc::new(note_canvas(&[
                ("a", "first", 40.0),
                ("b", "rewritten", 400.0),
                ("c", "third", 800.0),
            ])));
            assert!(panel.refresh_projection(cx));
            let graph = panel.graph.read(cx);
            assert!(graph.version() > version);
            assert_eq!(graph.node_count(), 3);
            assert_eq!(graph.node_slot_generation(&graph_a), slot);
            assert_eq!(
                graph.node(&graph_a).map(|node| node.position),
                Some(node_graph::Point::new(40.0, 20.0))
            );
            let layouts = panel.card_layouts.borrow();
            assert!(layouts.contains_key(&note_a));
            assert!(!layouts.contains_key(&note_b));
        });
        assert_eq!(notifications.get(), 1);

        panel.update(cx, |panel, cx| {
            let version = panel.graph.read(cx).version();
            panel.document = Some(Arc::new(note_canvas(&[
                ("c", "third", 800.0),
                ("a", "first", 40.0),
            ])));
            assert!(panel.refresh_projection(cx));
            let graph = panel.graph.read(cx);
            assert_eq!(graph.node_count(), 2);
            assert!(graph.node(&graph_b).is_none());
            let removed = graph.version();
            assert!(removed > version);
            panel.document = Some(Arc::new(note_canvas(&[
                ("a", "first", 40.0),
                ("c", "third", 800.0),
            ])));
            assert!(panel.refresh_projection(cx));
            assert!(panel.graph.read(cx).version() > removed);
            assert!(panel.card_layouts.borrow().contains_key(&note_a));
        });
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn graph_deltas_follow_added_removed_and_newly_connectable_edges(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let harness = runtime
            .block_on(app::test_support::TestAppHarness::start())
            .expect("test app");
        let state = cx.update(|cx| cx.new(|cx| AppState::new(harness.handle(), cx)));
        let panel = cx.update(|cx| {
            cx.new(|cx| {
                SemanticCanvasPanel::build(
                    state,
                    WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path"),
                    note_canvas(&[]),
                    None,
                    cx,
                )
            })
        });
        let source = NodeId::parse("source").expect("node id");
        let target = NodeId::parse("target").expect("node id");
        let line = |address: &str| {
            ProjectionLine::new(
                source.clone(),
                target.clone(),
                ProjectionPurpose::Input,
                address.to_owned(),
                Vec::new(),
                1,
            )
        };
        let projection = |generation, lines| {
            canvas_projection(
                vec![
                    projection_card(&source, "Source", SemanticCardType::Reference, None),
                    projection_card(&target, "Target", SemanticCardType::Reference, generation),
                ],
                lines,
            )
        };
        let image = Some(SemanticGenerationCategory::Image);
        panel.update(cx, |panel, cx| {
            for (generation, addresses, edges) in [
                (None, vec!["one"], 0),
                (image, vec!["one"], 1),
                (image, vec!["one", "two"], 2),
                (image, vec!["two"], 1),
                (None, vec!["two"], 0),
                (image, vec!["two"], 1),
            ] {
                let lines = addresses.into_iter().map(line).collect();
                panel.projection = projection(generation, lines);
                panel.rebuild_graph(cx);
                assert_eq!(panel.graph.read(cx).edge_count(), edges);
            }
        });
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn background_projections_land_unless_a_newer_edit_supersedes_them(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let harness = runtime
            .block_on(app::test_support::TestAppHarness::start())
            .expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        runtime
            .block_on(
                handle.create_semantic_project(
                    NewSemanticProject::new(directory.path().to_path_buf(), "Canvas")
                        .with_creative_defaults(CreativeDefaults::default()),
                ),
            )
            .expect("project created");
        runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
        let ids = (0..30).map(|index| format!("note-{index}")).collect::<Vec<_>>();
        let canvas = |offset: f64| {
            let notes = ids
                .iter()
                .enumerate()
                .map(|(index, id)| (id.as_str(), "note", index as f64 * 400.0 + offset))
                .collect::<Vec<_>>();
            note_canvas(&notes)
        };
        let panel = cx.update(|cx| {
            cx.new(|cx| {
                SemanticCanvasPanel::build(
                    state,
                    WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path"),
                    canvas(0.0),
                    None,
                    cx,
                )
            })
        });
        let first = NodeId::parse("note-0").expect("node id");
        let position = |panel: &SemanticCanvasPanel| {
            panel.projection.card(&first).map(|card| card.position().x())
        };
        panel.update(cx, |panel, cx| {
            assert_eq!(panel.projection.cards().len(), 30);
            panel.document = Some(Arc::new(canvas(40.0)));
            panel.refresh_from_snapshot(cx);
            assert_eq!(position(panel), Some(0.0));
        });
        cx.run_until_parked();
        panel.read_with(cx, |panel, cx| {
            assert_eq!(position(panel), Some(40.0));
            assert_eq!(
                panel
                    .graph
                    .read(cx)
                    .node(&node_graph::NodeId::new("note-0"))
                    .map(|node| node.position.x),
                Some(40.0)
            );
        });

        panel.update(cx, |panel, cx| {
            panel.document = Some(Arc::new(canvas(80.0)));
            panel.refresh_from_snapshot(cx);
            panel.queued_canvas_edits = vec![ViewPatch::MoveNode {
                node: first.clone(),
                position: Point::new(120.0, 20.0).expect("point"),
            }];
            panel.refresh_projection(cx);
            assert_eq!(position(panel), Some(120.0));
        });
        cx.run_until_parked();
        panel.read_with(cx, |panel, _| assert_eq!(position(panel), Some(120.0)));
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn compact_cards_hide_the_status_text_in_motion_and_keep_their_size(cx: &mut TestAppContext) {
        let _locale = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let harness = runtime
            .block_on(app::test_support::TestAppHarness::start())
            .expect("test app");
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                theme::ThemeRegistry::with_builtins()
                    .resolve(&theme::ThemePreference::default(), None),
                cx,
            );
            cx.set_reduce_motion(true);
        });
        let state = cx.update(|cx| cx.new(|cx| AppState::new(harness.handle(), cx)));
        let panel = cx.update(|cx| {
            cx.new(|cx| {
                SemanticCanvasPanel::build(
                    state,
                    WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path"),
                    note_canvas(&[]),
                    None,
                    cx,
                )
            })
        });
        panel.update(cx, |panel, cx| {
            let mut card = projection_card(
                &NodeId::parse("shot").expect("node id"),
                "Shot",
                SemanticCardType::Reference,
                Some(SemanticGenerationCategory::Image),
            );
            card.address = Some("shot".to_owned());
            card.status = SemanticCardStatus::Missing;
            card.position = Point::new(600.0, 400.0).expect("point");
            panel.projection = canvas_projection(vec![card], Vec::new());
            panel.rebuild_graph(cx);
            let mut viewport = node_graph::Viewport::default();
            viewport.zoom = 0.6;
            panel.set_viewport(viewport, cx);
        });
        let (_root, window) = cx.add_window_view(|window, cx| {
            gpui_kit::component::Root::new(panel.clone(), window, cx)
        });
        let label = t!("canvas.semantic.status.missing").into_owned();
        let observe = |window: &mut gpui_kit::VisualTestContext| {
            for _ in 0..3 {
                window.update(|window, cx| {
                    window.simulate_next_frame(cx);
                    window.render_frame(cx);
                });
                window.run_until_parked();
            }
            window.update(|window, _| {
                let shown = texts(window)
                    .into_iter()
                    .any(|text| text.text().contains(label.as_str()));
                (shown, window.find("semantic-card-shot").bounds().size)
            })
        };
        let (shown, settled) = observe(window);
        assert!(shown);
        panel.update(window, |panel, cx| {
            panel.arm_viewport_flush(cx);
            cx.notify();
        });
        assert_eq!(observe(window), (false, settled));
        let idle = window.update(|_, cx| cx.global::<theme::AppTheme>().style.motion.slow);
        window.cx.background_executor.advance_clock(idle * 2);
        window.run_until_parked();
        assert!(!panel.read_with(window, |panel, _| panel.viewport_flush_active));
        assert_eq!(observe(window), (true, settled));
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn measurements_ignored_in_motion_are_taken_again_at_full_detail(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let harness = runtime
            .block_on(app::test_support::TestAppHarness::start())
            .expect("test app");
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                theme::ThemeRegistry::with_builtins()
                    .resolve(&theme::ThemePreference::default(), None),
                cx,
            );
        });
        let state = cx.update(|cx| cx.new(|cx| AppState::new(harness.handle(), cx)));
        let panel = cx.update(|cx| {
            cx.new(|cx| {
                SemanticCanvasPanel::build(
                    state,
                    WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path"),
                    note_canvas(&[]),
                    None,
                    cx,
                )
            })
        });
        let card_id = NodeId::parse("shot").expect("node id");
        let graph_id = node_graph::NodeId::new("shot");
        let stored = node_graph::Size::new(280.0, 200.0);
        let ignored = node_graph::Size::new(280.0, 160.0);
        panel.update(cx, |panel, cx| {
            let card = projection_card(&card_id, "Shot", SemanticCardType::Reference, None);
            let fingerprint = card.fingerprint();
            panel.projection = canvas_projection(vec![card], Vec::new());
            panel.rebuild_graph(cx);
            panel.graph.update(cx, |graph, _| {
                assert!(graph.set_node_measured_size(&graph_id, stored));
            });
            panel.card_layouts.borrow_mut().insert(
                card_id.clone(),
                CardLayoutEntry {
                    fingerprint,
                    em_bits: 0,
                    width_bucket: 0,
                    tier: CardTier::Compact,
                    title_lines: 1,
                    viewport_epoch: 0,
                    tier_deferred: true,
                },
            );
        });
        let idle = cx.update(|cx| cx.global::<theme::AppTheme>().style.motion.slow);
        let window = cx.add_empty_window();
        for (zoom, remeasured) in [(0.6, false), (1.0, true)] {
            window.update(|window, cx| {
                panel.update(cx, |panel, cx| {
                    panel.viewport.zoom = zoom;
                    panel.arm_viewport_flush(cx);
                    panel.handle_event(
                        &node_graph::GraphEvent::NodeMeasured(graph_id.clone(), ignored),
                        window,
                        cx,
                    );
                });
            });
            window.run_until_parked();
            window.cx.background_executor.advance_clock(idle * 2);
            window.run_until_parked();
            panel.read_with(window, |panel, cx| {
                assert!(!panel.viewport_flush_active);
                let graph = panel.graph.read(cx);
                let node = graph.node(&graph_id).expect("graph node");
                assert_eq!(node.size, Some(stored));
                assert_eq!(node.size_is_provisional, remeasured);
            });
        }
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn viewport_stays_in_motion_until_a_full_idle_period_passes(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let harness = runtime
            .block_on(app::test_support::TestAppHarness::start())
            .expect("test app");
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                theme::ThemeRegistry::with_builtins()
                    .resolve(&theme::ThemePreference::default(), None),
                cx,
            );
        });
        let state = cx.update(|cx| cx.new(|cx| AppState::new(harness.handle(), cx)));
        let document = CanvasDocument::new("main".to_owned(), "Main".to_owned()).expect("canvas");
        let panel = cx.update(|cx| {
            cx.new(|cx| {
                SemanticCanvasPanel::build(
                    state,
                    WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path"),
                    document,
                    None,
                    cx,
                )
            })
        });
        let idle = cx.update(|cx| cx.global::<theme::AppTheme>().style.motion.slow);
        panel.update(cx, |panel, cx| panel.arm_viewport_flush(cx));
        cx.run_until_parked();
        cx.executor().advance_clock(idle * 3 / 4);
        panel.update(cx, |panel, cx| panel.arm_viewport_flush(cx));
        cx.executor().advance_clock(idle / 2);
        cx.run_until_parked();
        assert!(panel.read_with(cx, |panel, _| panel.viewport_flush_active));
        cx.executor().advance_clock(idle);
        cx.run_until_parked();
        assert!(!panel.read_with(cx, |panel, _| panel.viewport_flush_active));
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn overscan_thumbnails_prefetch_and_motion_keeps_the_applied_interest(
        cx: &mut TestAppContext,
    ) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let harness = runtime
            .block_on(app::test_support::TestAppHarness::start())
            .expect("test app");
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                theme::ThemeRegistry::with_builtins()
                    .resolve(&theme::ThemePreference::default(), None),
                cx,
            );
        });
        let cache = cx.update(|cx| {
            cx.new(|cx| ThumbnailCache::new(harness.handle(), 1 << 20, cx))
        });
        let extraction = cx.update(|cx| ExtractionService::ensure(cx, Some(harness.handle())));
        let (_, window) = cx.add_window_view(|_, _| gpui_kit::Empty);
        let request = |id: &'static str| {
            ThumbnailRequest::new(
                MediaItem::new(
                    id,
                    "frame.png",
                    app::AssetType::Image,
                    MediaSource::Placeholder(MediaState::Ready),
                ),
                gpui_kit::size(px(100.0), px(100.0)),
                1.0,
                MediaFit::Cover,
                DecodeTier::Thumbnail,
            )
        };
        let thumbnails = CanvasThumbnails::default();
        let applied_preview = RefCell::new(None);
        let settle = |window: &mut gpui_kit::VisualTestContext,
                      placed: &[(&'static str, f32)],
                      in_motion: bool| {
            let measured = CanvasThumbnails::default();
            for &(id, left) in placed {
                measured.borrow_mut().insert(
                    NodeId::parse(id).expect("node id"),
                    CanvasThumbnail {
                        bounds: Bounds {
                            origin: gpui_kit::point(px(left), px(0.0)),
                            size: gpui_kit::size(px(100.0), px(100.0)),
                        },
                        overscan: false,
                        request: request(id),
                        presentation: None,
                    },
                );
            }
            window.update(|window, cx| {
                settle_canvas_thumbnails(
                    Bounds {
                        origin: gpui_kit::point(px(0.0), px(0.0)),
                        size: gpui_kit::size(px(400.0), px(400.0)),
                    },
                    &thumbnails,
                    &measured,
                    None,
                    &applied_preview,
                    &cache,
                    &extraction,
                    in_motion,
                    window,
                    cx,
                );
            });
            window.run_until_parked();
        };
        let interest = |window: &mut gpui_kit::VisualTestContext,
                        visible: &[&'static str],
                        prefetch: &[&'static str]| {
            let visible = visible.iter().map(|&id| request(id)).collect::<Vec<_>>();
            let prefetch = prefetch.iter().map(|&id| request(id)).collect::<Vec<_>>();
            cache.read_with(window, |cache, _| cache.matches_interest(&visible, &prefetch))
        };
        settle(window, &[("left", 0.0), ("right", 500.0)], false);
        assert!(interest(window, &["left"], &["right"]));

        settle(window, &[("left", -200.0), ("right", 300.0)], true);
        assert!(interest(window, &["left"], &["right"]));
        let right = NodeId::parse("right").expect("node id");
        assert_eq!(
            thumbnails
                .borrow()
                .get(&right)
                .map(|thumbnail| thumbnail.bounds.origin.x),
            Some(px(300.0))
        );

        settle(window, &[("left", -200.0), ("right", 300.0)], false);
        assert!(interest(window, &["right"], &["left"]));
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn dragging_a_card_persists_the_new_order_and_raises_it(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let harness = runtime
            .block_on(app::test_support::TestAppHarness::start())
            .expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        runtime
            .block_on(
                handle.create_semantic_project(
                    NewSemanticProject::new(directory.path().to_path_buf(), "Canvas")
                        .with_creative_defaults(CreativeDefaults::default()),
                ),
            )
            .expect("project created");
        let path = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
        let document = CanvasDocument::new("main".to_owned(), "Main".to_owned())
            .expect("canvas")
            .with_nodes(vec![
                CanvasNode::new(
                    NodeId::parse("note-a").expect("note id"),
                    CanvasNodeData::Note(NoteContent::new("drag me".to_owned())),
                    Point::new(40.0, 40.0).expect("point"),
                ),
                CanvasNode::new(
                    NodeId::parse("note-b").expect("note id"),
                    CanvasNodeData::Note(NoteContent::new("stay".to_owned())),
                    Point::new(420.0, 40.0).expect("point"),
                ),
            ])
            .expect("nodes");
        let text =
            String::from_utf8(document.to_bytes().expect("canvas bytes")).expect("canvas text");
        let revision = handle
            .semantic_source_revision(&path)
            .expect("revision")
            .expect("source revision");
        runtime
            .block_on(handle.write_project_file(&path, &text, Some(revision)))
            .expect("canvas written");
        runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        let view = runtime
            .block_on(handle.open_semantic_canvas(&path))
            .expect("canvas view");
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                theme::ThemeRegistry::with_builtins()
                    .resolve(&theme::ThemePreference::default(), None),
                cx,
            );
        });
        let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
        let (panel, window) =
            cx.add_window_view(|_, cx| SemanticCanvasPanel::from_view(state, view, cx));
        let note_a = node_graph::NodeId::new("note-a");
        let note_b = node_graph::NodeId::new("note-b");
        let version = window.update(|_, cx| panel.read(cx).graph.read(cx).version());
        window.update(|window, cx| {
            panel.update(cx, |panel, cx| {
                panel.handle_event(
                    &node_graph::GraphEvent::SelectionChanged(Selection::new(
                        vec![note_b.clone()],
                        Vec::new(),
                    )),
                    window,
                    cx,
                );
            });
        });
        assert!(window.update(|_, cx| panel.read(cx).graph.read(cx).version()) > version);
        let raised_version = window.update(|_, cx| panel.read(cx).graph.read(cx).version());
        window.update(|_, cx| {
            panel.update(cx, |panel, cx| panel.clear_selection(cx));
        });
        assert_eq!(
            window.update(|_, cx| panel.read(cx).graph.read(cx).version()),
            raised_version
        );
        let bytes = runtime
            .block_on(handle.read_project_file(&path))
            .expect("canvas read");
        let saved = CanvasDocument::parse(&bytes).expect("canvas parsed");
        let order = saved
            .nodes()
            .iter()
            .map(|node| node.id().as_str().to_owned())
            .collect::<Vec<_>>();
        assert_eq!(order, vec!["note-a".to_owned(), "note-b".to_owned()]);

        window.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.move_nodes(&[(note_a.clone(), node_graph::Point::new(120.0, 80.0))], cx);
            });
        });
        let mut landed = None;
        for _ in 0..600 {
            window.run_until_parked();
            let bytes = runtime
                .block_on(handle.read_project_file(&path))
                .expect("canvas read");
            let saved = CanvasDocument::parse(&bytes).expect("canvas parsed");
            let position = saved
                .node(&NodeId::parse("note-a").expect("note id"))
                .expect("note node")
                .position();
            landed = Some((position.x(), position.y()));
            if landed == Some((120.0, 80.0)) {
                let order = saved
                    .nodes()
                    .iter()
                    .map(|node| node.id().as_str().to_owned())
                    .collect::<Vec<_>>();
                assert_eq!(order, vec!["note-b".to_owned(), "note-a".to_owned()]);
                break;
            }
            runtime.block_on(async {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            });
        }
        assert_eq!(landed, Some((120.0, 80.0)), "the moved card did not land");
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn back_to_back_moves_queue_until_the_first_save_returns(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let harness = runtime
            .block_on(app::test_support::TestAppHarness::start())
            .expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        runtime
            .block_on(
                handle.create_semantic_project(
                    NewSemanticProject::new(directory.path().to_path_buf(), "Canvas")
                        .with_creative_defaults(CreativeDefaults::default()),
                ),
            )
            .expect("project created");
        let path = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
        let document = CanvasDocument::new("main".to_owned(), "Main".to_owned())
            .expect("canvas")
            .with_nodes(vec![CanvasNode::new(
                NodeId::parse("note").expect("note id"),
                CanvasNodeData::Note(NoteContent::new("move me".to_owned())),
                Point::new(40.0, 40.0).expect("point"),
            )])
            .expect("nodes");
        let text =
            String::from_utf8(document.to_bytes().expect("canvas bytes")).expect("canvas text");
        let revision = handle
            .semantic_source_revision(&path)
            .expect("revision")
            .expect("source revision");
        runtime
            .block_on(handle.write_project_file(&path, &text, Some(revision)))
            .expect("canvas written");
        runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        let view = runtime
            .block_on(handle.open_semantic_canvas(&path))
            .expect("canvas view");
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                theme::ThemeRegistry::with_builtins()
                    .resolve(&theme::ThemePreference::default(), None),
                cx,
            );
        });
        let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
        let (panel, window) =
            cx.add_window_view(|_, cx| SemanticCanvasPanel::from_view(state, view, cx));
        let node = node_graph::NodeId::new("note".to_owned());
        window.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.move_nodes(&[(node.clone(), node_graph::Point::new(120.0, 80.0))], cx);
                panel.move_nodes(&[(node.clone(), node_graph::Point::new(240.0, 160.0))], cx);
            });
        });
        let mut landed = None;
        for _ in 0..600 {
            window.run_until_parked();
            let bytes = runtime
                .block_on(handle.read_project_file(&path))
                .expect("canvas read");
            let document = CanvasDocument::parse(&bytes).expect("canvas parsed");
            let position = document
                .node(&NodeId::parse("note").expect("note id"))
                .expect("note node")
                .position();
            landed = Some((position.x(), position.y()));
            if landed == Some((240.0, 160.0)) {
                break;
            }
            runtime.block_on(async {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            });
        }
        assert_eq!(
            landed,
            Some((240.0, 160.0)),
            "the queued move did not land after the first save"
        );
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[gpui_kit::test]
    fn moved_cards_show_optimistically_before_the_save_returns(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let harness = runtime
            .block_on(app::test_support::TestAppHarness::start())
            .expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        runtime
            .block_on(
                handle.create_semantic_project(
                    NewSemanticProject::new(directory.path().to_path_buf(), "Canvas")
                        .with_creative_defaults(CreativeDefaults::default()),
                ),
            )
            .expect("project created");
        let path = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
        let document = CanvasDocument::new("main".to_owned(), "Main".to_owned())
            .expect("canvas")
            .with_nodes(vec![CanvasNode::new(
                NodeId::parse("note").expect("note id"),
                CanvasNodeData::Note(NoteContent::new("move me".to_owned())),
                Point::new(40.0, 40.0).expect("point"),
            )])
            .expect("nodes");
        let text =
            String::from_utf8(document.to_bytes().expect("canvas bytes")).expect("canvas text");
        let revision = handle
            .semantic_source_revision(&path)
            .expect("revision")
            .expect("source revision");
        runtime
            .block_on(handle.write_project_file(&path, &text, Some(revision)))
            .expect("canvas written");
        runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        let view = runtime
            .block_on(handle.open_semantic_canvas(&path))
            .expect("canvas view");
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                theme::ThemeRegistry::with_builtins()
                    .resolve(&theme::ThemePreference::default(), None),
                cx,
            );
        });
        let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
        let (panel, window) =
            cx.add_window_view(|_, cx| SemanticCanvasPanel::from_view(state, view, cx));
        let node = node_graph::NodeId::new("note".to_owned());
        let card_id = NodeId::parse("note").expect("note id");
        window.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.move_nodes(&[(node.clone(), node_graph::Point::new(120.0, 80.0))], cx);
                assert_eq!(
                    panel.graph.read(cx).node(&node).map(|node| node.position),
                    Some(node_graph::Point::new(120.0, 80.0))
                );
                assert_eq!(
                    panel.projection.card(&card_id).map(|card| card.position()),
                    Some(Point::new(120.0, 80.0).expect("point"))
                );
                panel.move_nodes(&[(node.clone(), node_graph::Point::new(240.0, 160.0))], cx);
                assert_eq!(
                    panel.graph.read(cx).node(&node).map(|node| node.position),
                    Some(node_graph::Point::new(240.0, 160.0))
                );
                assert_eq!(
                    panel.projection.card(&card_id).map(|card| card.position()),
                    Some(Point::new(240.0, 160.0).expect("point"))
                );
            });
        });
        let mut landed = None;
        for _ in 0..600 {
            window.run_until_parked();
            let bytes = runtime
                .block_on(handle.read_project_file(&path))
                .expect("canvas read");
            let document = CanvasDocument::parse(&bytes).expect("canvas parsed");
            let position = document.node(&card_id).expect("note node").position();
            landed = Some((position.x(), position.y()));
            if landed == Some((240.0, 160.0)) {
                break;
            }
            runtime.block_on(async {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            });
        }
        assert_eq!(landed, Some((240.0, 160.0)), "the moved card did not land");
        let mut settled = false;
        for _ in 0..600 {
            window.run_until_parked();
            settled = window.update(|_, cx| {
                let panel = panel.read(cx);
                panel.in_flight_canvas_edits.is_empty() && panel.queued_canvas_edits.is_empty()
            });
            if settled {
                break;
            }
            runtime.block_on(async {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            });
        }
        assert!(settled, "the canvas edit pipeline did not settle");
        let (graph_position, card_position) = window.update(|_, cx| {
            let panel = panel.read(cx);
            (
                panel.graph.read(cx).node(&node).map(|node| node.position),
                panel.projection.card(&card_id).map(|card| card.position()),
            )
        });
        assert_eq!(graph_position, Some(node_graph::Point::new(240.0, 160.0)));
        assert_eq!(
            card_position,
            Some(Point::new(240.0, 160.0).expect("point"))
        );
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    fn canvas_panel_with_files(
        files: &[(&str, &str)],
        canvas: &str,
        cx: &mut TestAppContext,
        check: impl FnOnce(&mut SemanticCanvasPanel, &mut Context<SemanticCanvasPanel>),
    ) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let harness = runtime
            .block_on(app::test_support::TestAppHarness::start())
            .expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        runtime
            .block_on(
                handle.create_semantic_project(
                    NewSemanticProject::new(directory.path().to_path_buf(), "Canvas")
                        .with_creative_defaults(CreativeDefaults::default()),
                ),
            )
            .expect("project created");
        for (path, text) in files {
            let path = WorkspacePath::parse(path).expect("file path");
            runtime
                .block_on(handle.write_project_file(&path, text, None))
                .expect("file written");
        }
        let path = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
        let revision = handle
            .semantic_source_revision(&path)
            .expect("revision")
            .expect("source revision");
        runtime
            .block_on(handle.write_project_file(&path, canvas, Some(revision)))
            .expect("canvas written");
        runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        let view = runtime
            .block_on(handle.open_semantic_canvas(&path))
            .expect("canvas view");
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                theme::ThemeRegistry::with_builtins()
                    .resolve(&theme::ThemePreference::default(), None),
                cx,
            );
        });
        let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
        let (panel, window) =
            cx.add_window_view(|_, cx| SemanticCanvasPanel::from_view(state, view, cx));
        window.update(|_, cx| panel.update(cx, check));
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    const THREE_SHOTS: [(&str, &str); 3] = [
        (
            "canvases/main/nodes/shot-a.xml",
            "<video-gen id=\"shot-a\" name=\"A\">\n  <params provider=\"studio\" model=\"video-preview\" />\n  <prompt>Shot.</prompt>\n</video-gen>\n",
        ),
        (
            "canvases/main/nodes/shot-b.xml",
            "<video-gen id=\"shot-b\" name=\"B\">\n  <params provider=\"studio\" model=\"video-preview\" />\n  <prompt>Shot.</prompt>\n</video-gen>\n",
        ),
        (
            "canvases/main/nodes/shot-c.xml",
            "<video-gen id=\"shot-c\" name=\"C\">\n  <params provider=\"studio\" model=\"video-preview\" />\n  <prompt>Shot.</prompt>\n</video-gen>\n",
        ),
    ];

    #[gpui_kit::test]
    fn arranging_shots_that_skip_a_neighbour_shows_a_notice_and_moves_nothing(
        cx: &mut TestAppContext,
    ) {
        let canvas = r#"{"openflowCanvas":true,"version":3,"id":"main","name":"Main","layout":{"shot-a":{"position":{"x":0,"y":0}},"shot-b":{"position":{"x":400,"y":0}},"shot-c":{"position":{"x":800,"y":0}}},"nodes":[]}"#;
        canvas_panel_with_files(&THREE_SHOTS, canvas, cx, |panel, cx| {
            let skipping = ["shot-a", "shot-c"]
                .map(|id| NodeId::parse(id).expect("node id"))
                .to_vec();
            panel.arrange_canvas(Some(ArrangeScope::SmartSelection(skipping)), None, cx);
            assert!(panel.in_flight_canvas_edits.is_empty());
            assert_eq!(
                panel.notice().map(ToString::to_string),
                Some(t!("canvas.semantic.notice.arrange_film_order").to_string())
            );
            assert!(matches!(
                panel.notice_action,
                Some(CanvasNoticeAction::ArrangeAll)
            ));
            panel.arrange_canvas(Some(ArrangeScope::All), None, cx);
            assert!(!panel.in_flight_canvas_edits.is_empty());
        });
    }

    #[gpui_kit::test]
    fn arranging_ignores_layout_entries_of_deleted_cards(cx: &mut TestAppContext) {
        let canvas = r#"{"openflowCanvas":true,"version":3,"id":"main","name":"Main","layout":{"gone":{"position":{"x":-900,"y":-900}},"shot-a":{"position":{"x":0,"y":0}},"shot-b":{"position":{"x":400,"y":0}},"shot-c":{"position":{"x":800,"y":0}}},"nodes":[]}"#;
        canvas_panel_with_files(&THREE_SHOTS, canvas, cx, |panel, cx| {
            panel.arrange_canvas(Some(ArrangeScope::All), None, cx);
            let moved: Vec<&str> = panel
                .in_flight_canvas_edits
                .iter()
                .filter_map(|patch| match patch {
                    ViewPatch::MoveNode { node, .. } => Some(node.as_str()),
                    _ => None,
                })
                .collect();
            assert_eq!(moved, ["shot-b", "shot-c"]);
            assert_eq!(panel.in_flight_canvas_edits.len(), moved.len());
        });
    }

    #[gpui_kit::test]
    fn arranging_places_an_image_that_only_uses_a_rail_entity_left_of_the_shots(
        cx: &mut TestAppContext,
    ) {
        let mut files = THREE_SHOTS.to_vec();
        files.push((
            "entities/hero.xml",
            "<entity id=\"hero\" kind=\"character\" name=\"Hero\">\n  <summary>Hero</summary>\n  <variant id=\"default\" name=\"base\">\n    <desc>Hero</desc>\n  </variant>\n</entity>\n",
        ));
        files.push((
            "canvases/main/nodes/portrait.xml",
            "<image-gen id=\"portrait\" name=\"Portrait\">\n  <params provider=\"studio\" model=\"image-preview\" />\n  <prompt>@{hero}</prompt>\n</image-gen>\n",
        ));
        let canvas = r#"{"openflowCanvas":true,"version":3,"id":"main","name":"Main","layout":{"shot-a":{"position":{"x":0,"y":0}},"shot-b":{"position":{"x":400,"y":0}},"shot-c":{"position":{"x":800,"y":0}},"portrait":{"position":{"x":1200,"y":0}}},"nodes":[]}"#;
        canvas_panel_with_files(&files, canvas, cx, |panel, cx| {
            panel.arrange_canvas(Some(ArrangeScope::All), None, cx);
            let portrait = panel
                .in_flight_canvas_edits
                .iter()
                .find_map(|patch| match patch {
                    ViewPatch::MoveNode { node, position } if node.as_str() == "portrait" => {
                        Some(*position)
                    }
                    _ => None,
                })
                .expect("portrait moved");
            assert!(portrait.x() < 0.0);
        });
    }

    #[gpui_kit::test]
    fn drag_rebases_onto_a_concurrent_edit_without_error_center(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let harness = runtime
            .block_on(app::test_support::TestAppHarness::start())
            .expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        runtime
            .block_on(
                handle.create_semantic_project(
                    NewSemanticProject::new(directory.path().to_path_buf(), "Canvas")
                        .with_creative_defaults(CreativeDefaults::default()),
                ),
            )
            .expect("project created");
        let path = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
        let note_id = NodeId::parse("note").expect("note id");
        let assistant_id = NodeId::parse("assistant").expect("assistant id");
        let document = CanvasDocument::new("main".to_owned(), "Main".to_owned())
            .expect("canvas")
            .with_nodes(vec![CanvasNode::new(
                note_id.clone(),
                CanvasNodeData::Note(NoteContent::new("move me".to_owned())),
                Point::new(40.0, 40.0).expect("point"),
            )])
            .expect("nodes");
        let text =
            String::from_utf8(document.to_bytes().expect("canvas bytes")).expect("canvas text");
        let revision = handle
            .semantic_source_revision(&path)
            .expect("revision")
            .expect("source revision");
        runtime
            .block_on(handle.write_project_file(&path, &text, Some(revision)))
            .expect("canvas written");
        runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        let view = runtime
            .block_on(handle.open_semantic_canvas(&path))
            .expect("canvas view");
        let stale_revision = view.revision().clone();
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                theme::ThemeRegistry::with_builtins()
                    .resolve(&theme::ThemePreference::default(), None),
                cx,
            );
        });
        let errors = cx.update(|cx| cx.new(ErrorCenter::new));
        cx.update(|cx| ErrorCenter::install_global(errors.clone(), cx));
        let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
        let (panel, window) =
            cx.add_window_view(|_, cx| SemanticCanvasPanel::from_view(state, view, cx));
        runtime
            .block_on(handle.apply_semantic_canvas_edit(
                SemanticCanvasEdit::new(path.clone())
                    .expected_revision(stale_revision)
                    .with_patch(ViewPatch::AddNode {
                        index: 1,
                        node: CanvasNode::new(
                            assistant_id.clone(),
                            CanvasNodeData::Note(NoteContent::new("assistant".to_owned())),
                            Point::new(300.0, 0.0).expect("point"),
                        ),
                    }),
                Default::default(),
            ))
            .expect("concurrent edit");
        window.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.move_nodes(
                    &[(
                        node_graph::NodeId::new("note"),
                        node_graph::Point::new(120.0, 80.0),
                    )],
                    cx,
                );
            });
        });
        let target = Point::new(120.0, 80.0).expect("point");
        let mut landed = None;
        for _ in 0..600 {
            window.run_until_parked();
            runtime.block_on(async {
                tokio::time::sleep(Duration::from_millis(5)).await;
            });
            let bytes = runtime
                .block_on(handle.read_project_file(&path))
                .expect("canvas read");
            let saved = CanvasDocument::parse(&bytes).expect("canvas parsed");
            let settled = window.update(|_, cx| {
                let panel = panel.read(cx);
                !panel.canvas_edit_in_flight && panel.queued_canvas_edits.is_empty()
            });
            landed = saved.node(&note_id).map(|node| node.position());
            if settled
                && landed == Some(target)
                && saved.node(&assistant_id).is_some()
                && window.update(|_, cx| panel.read(cx).projection.card(&assistant_id).is_some())
            {
                break;
            }
        }
        assert_eq!(landed, Some(target));
        window.update(|_, cx| {
            let panel = panel.read(cx);
            assert_eq!(
                panel.projection.card(&note_id).map(|card| card.position()),
                Some(target)
            );
            assert!(panel.projection.card(&assistant_id).is_some());
            assert!(errors.read(cx).items().is_empty());
        });
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn skipped_nodes_show_a_transient_in_canvas_notice(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let harness = runtime
            .block_on(app::test_support::TestAppHarness::start())
            .expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        runtime
            .block_on(
                handle.create_semantic_project(
                    NewSemanticProject::new(directory.path().to_path_buf(), "Canvas")
                        .with_creative_defaults(CreativeDefaults::default()),
                ),
            )
            .expect("project created");
        let path = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
        let note_id = NodeId::parse("note").expect("note id");
        let document = CanvasDocument::new("main".to_owned(), "Main".to_owned())
            .expect("canvas")
            .with_nodes(vec![CanvasNode::new(
                note_id.clone(),
                CanvasNodeData::Note(NoteContent::new("move me".to_owned())),
                Point::new(40.0, 40.0).expect("point"),
            )])
            .expect("nodes");
        let text =
            String::from_utf8(document.to_bytes().expect("canvas bytes")).expect("canvas text");
        let revision = handle
            .semantic_source_revision(&path)
            .expect("revision")
            .expect("source revision");
        runtime
            .block_on(handle.write_project_file(&path, &text, Some(revision)))
            .expect("canvas written");
        runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        let view = runtime
            .block_on(handle.open_semantic_canvas(&path))
            .expect("canvas view");
        let stale_revision = view.revision().clone();
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                theme::ThemeRegistry::with_builtins()
                    .resolve(&theme::ThemePreference::default(), None),
                cx,
            );
        });
        let errors = cx.update(|cx| cx.new(ErrorCenter::new));
        cx.update(|cx| ErrorCenter::install_global(errors.clone(), cx));
        let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
        let (panel, window) =
            cx.add_window_view(|_, cx| SemanticCanvasPanel::from_view(state, view, cx));
        runtime
            .block_on(handle.apply_semantic_canvas_edit(
                SemanticCanvasEdit::new(path.clone())
                    .expected_revision(stale_revision)
                    .with_patch(ViewPatch::RemoveNode {
                        node: note_id.clone(),
                    }),
                Default::default(),
            ))
            .expect("concurrent edit");
        window.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.move_nodes(
                    &[(
                        node_graph::NodeId::new("note"),
                        node_graph::Point::new(120.0, 80.0),
                    )],
                    cx,
                );
            });
        });
        let expected_notice = t!("canvas.semantic.notice.assistant_skipped_positions").to_string();
        let mut notice = None;
        for _ in 0..600 {
            window.run_until_parked();
            runtime.block_on(async {
                tokio::time::sleep(Duration::from_millis(5)).await;
            });
            let settled = window.update(|_, cx| {
                let panel = panel.read(cx);
                !panel.canvas_edit_in_flight && panel.queued_canvas_edits.is_empty()
            });
            notice = window.update(|_, cx| {
                panel
                    .read(cx)
                    .notice()
                    .map(|notice| notice.to_string())
            });
            if settled && notice.as_deref() == Some(expected_notice.as_str()) {
                break;
            }
        }
        assert_eq!(notice.as_deref(), Some(expected_notice.as_str()));
        window.update(|_, cx| {
            let panel = panel.read(cx);
            assert!(panel.projection.card(&note_id).is_none());
            assert!(errors.read(cx).items().is_empty());
        });
        window
            .cx
            .background_executor
            .advance_clock(crate::motion::TRANSIENT_NOTICE_HOLD + Duration::from_millis(100));
        window.run_until_parked();
        window.update(|_, cx| {
            assert!(panel.read(cx).notice().is_none());
        });
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn strict_conflict_reloads_and_shows_a_transient_notice_without_error_center(
        cx: &mut TestAppContext,
    ) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let harness = runtime
            .block_on(app::test_support::TestAppHarness::start())
            .expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        runtime
            .block_on(
                handle.create_semantic_project(
                    NewSemanticProject::new(directory.path().to_path_buf(), "Canvas")
                        .with_creative_defaults(CreativeDefaults::default()),
                ),
            )
            .expect("project created");
        let path = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
        let note_id = NodeId::parse("note").expect("note id");
        let assistant_id = NodeId::parse("assistant").expect("assistant id");
        let document = CanvasDocument::new("main".to_owned(), "Main".to_owned())
            .expect("canvas")
            .with_nodes(vec![CanvasNode::new(
                note_id.clone(),
                CanvasNodeData::Note(NoteContent::new("keep me".to_owned())),
                Point::new(40.0, 40.0).expect("point"),
            )])
            .expect("nodes");
        let text =
            String::from_utf8(document.to_bytes().expect("canvas bytes")).expect("canvas text");
        let revision = handle
            .semantic_source_revision(&path)
            .expect("revision")
            .expect("source revision");
        runtime
            .block_on(handle.write_project_file(&path, &text, Some(revision)))
            .expect("canvas written");
        runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        let view = runtime
            .block_on(handle.open_semantic_canvas(&path))
            .expect("canvas view");
        let stale_revision = view.revision().clone();
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                theme::ThemeRegistry::with_builtins()
                    .resolve(&theme::ThemePreference::default(), None),
                cx,
            );
        });
        let errors = cx.update(|cx| cx.new(ErrorCenter::new));
        cx.update(|cx| ErrorCenter::install_global(errors.clone(), cx));
        let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
        let (panel, window) =
            cx.add_window_view(|_, cx| SemanticCanvasPanel::from_view(state, view, cx));
        runtime
            .block_on(handle.apply_semantic_canvas_edit(
                SemanticCanvasEdit::new(path.clone())
                    .expected_revision(stale_revision)
                    .with_patch(ViewPatch::AddNode {
                        index: 1,
                        node: CanvasNode::new(
                            assistant_id.clone(),
                            CanvasNodeData::Note(NoteContent::new("assistant".to_owned())),
                            Point::new(300.0, 0.0).expect("point"),
                        ),
                    }),
                Default::default(),
            ))
            .expect("concurrent edit");
        window.update(|window, cx| {
            panel.update(cx, |panel, cx| {
                panel.unmount_nodes(vec![note_id.clone()], window, cx);
            });
        });
        let expected_notice = t!("canvas.semantic.notice.change_not_applied").to_string();
        let mut notice = None;
        let mut reloaded = false;
        for _ in 0..600 {
            window.run_until_parked();
            runtime.block_on(async {
                tokio::time::sleep(Duration::from_millis(5)).await;
            });
            notice = window.update(|_, cx| {
                panel
                    .read(cx)
                    .notice()
                    .map(|notice| notice.to_string())
            });
            reloaded = window.update(|_, cx| {
                let panel = panel.read(cx);
                panel.projection.card(&assistant_id).is_some()
                    && panel.projection.card(&note_id).is_some()
            });
            if notice.as_deref() == Some(expected_notice.as_str()) && reloaded {
                break;
            }
        }
        assert_eq!(notice.as_deref(), Some(expected_notice.as_str()));
        assert!(reloaded, "the latest canvas was not reloaded");
        let bytes = runtime
            .block_on(handle.read_project_file(&path))
            .expect("canvas read");
        let saved = CanvasDocument::parse(&bytes).expect("canvas parsed");
        assert!(saved.node(&note_id).is_some());
        assert!(saved.node(&assistant_id).is_some());
        window.update(|_, cx| {
            assert!(errors.read(cx).items().is_empty());
        });
        window
            .cx
            .background_executor
            .advance_clock(crate::motion::TRANSIENT_NOTICE_HOLD + Duration::from_millis(100));
        window.run_until_parked();
        window.update(|_, cx| {
            assert!(panel.read(cx).notice().is_none());
        });
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn arrange_retries_once_for_a_concurrently_added_node(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let harness = runtime
            .block_on(app::test_support::TestAppHarness::start())
            .expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        runtime
            .block_on(
                handle.create_semantic_project(
                    NewSemanticProject::new(directory.path().to_path_buf(), "Canvas")
                        .with_creative_defaults(CreativeDefaults::default()),
                ),
            )
            .expect("project created");
        let path = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
        let assistant_id = NodeId::parse("assistant").expect("assistant id");
        let document = CanvasDocument::new("main".to_owned(), "Main".to_owned())
            .expect("canvas")
            .with_nodes(vec![
                CanvasNode::new(
                    NodeId::parse("note-a").expect("note id"),
                    CanvasNodeData::Note(NoteContent::new("first".to_owned())),
                    Point::new(0.0, 0.0).expect("point"),
                ),
                CanvasNode::new(
                    NodeId::parse("note-b").expect("note id"),
                    CanvasNodeData::Note(NoteContent::new("second".to_owned())),
                    Point::new(1000.0, 900.0).expect("point"),
                ),
            ])
            .expect("nodes");
        let text =
            String::from_utf8(document.to_bytes().expect("canvas bytes")).expect("canvas text");
        let revision = handle
            .semantic_source_revision(&path)
            .expect("revision")
            .expect("source revision");
        runtime
            .block_on(handle.write_project_file(&path, &text, Some(revision)))
            .expect("canvas written");
        runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        let view = runtime
            .block_on(handle.open_semantic_canvas(&path))
            .expect("canvas view");
        let stale_revision = view.revision().clone();
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                theme::ThemeRegistry::with_builtins()
                    .resolve(&theme::ThemePreference::default(), None),
                cx,
            );
        });
        let errors = cx.update(|cx| cx.new(ErrorCenter::new));
        cx.update(|cx| ErrorCenter::install_global(errors.clone(), cx));
        let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
        let (panel, window) =
            cx.add_window_view(|_, cx| SemanticCanvasPanel::from_view(state, view, cx));
        let assistant_origin = Point::new(-1234.0, 5678.0).expect("point");
        runtime
            .block_on(handle.apply_semantic_canvas_edit(
                SemanticCanvasEdit::new(path.clone())
                    .expected_revision(stale_revision)
                    .with_patch(ViewPatch::AddNode {
                        index: 2,
                        node: CanvasNode::new(
                            assistant_id.clone(),
                            CanvasNodeData::Note(NoteContent::new("assistant".to_owned())),
                            assistant_origin,
                        ),
                    }),
                Default::default(),
            ))
            .expect("concurrent edit");
        window.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.arrange_canvas(Some(app::ArrangeScope::All), None, cx);
            });
        });
        let mut assistant_position = None;
        let mut projection_position = None;
        for _ in 0..600 {
            window.run_until_parked();
            runtime.block_on(async {
                tokio::time::sleep(Duration::from_millis(5)).await;
            });
            let bytes = runtime
                .block_on(handle.read_project_file(&path))
                .expect("canvas read");
            let saved = CanvasDocument::parse(&bytes).expect("canvas parsed");
            let settled = window.update(|_, cx| {
                let panel = panel.read(cx);
                !panel.canvas_edit_in_flight && panel.queued_canvas_edits.is_empty()
            });
            assistant_position = saved.node(&assistant_id).map(|node| node.position());
            projection_position = window.update(|_, cx| {
                panel
                    .read(cx)
                    .projection
                    .card(&assistant_id)
                    .map(|card| card.position())
            });
            if settled
                && assistant_position.is_some_and(|position| position != assistant_origin)
                && projection_position == assistant_position
            {
                break;
            }
        }
        assert!(
            assistant_position.is_some_and(|position| position != assistant_origin),
            "the concurrently added node was not arranged"
        );
        assert_eq!(projection_position, assistant_position);
        window.update(|_, cx| {
            assert!(errors.read(cx).items().is_empty());
            assert!(panel.read(cx).notice().is_none());
        });
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn effective_document_rolls_back_to_the_persisted_document(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let harness = runtime
            .block_on(app::test_support::TestAppHarness::start())
            .expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        runtime
            .block_on(
                handle.create_semantic_project(
                    NewSemanticProject::new(directory.path().to_path_buf(), "Canvas")
                        .with_creative_defaults(CreativeDefaults::default()),
                ),
            )
            .expect("project created");
        let path = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
        let document = CanvasDocument::new("main".to_owned(), "Main".to_owned())
            .expect("canvas")
            .with_nodes(vec![CanvasNode::new(
                NodeId::parse("note").expect("note id"),
                CanvasNodeData::Note(NoteContent::new("move me".to_owned())),
                Point::new(40.0, 40.0).expect("point"),
            )])
            .expect("nodes");
        let text =
            String::from_utf8(document.to_bytes().expect("canvas bytes")).expect("canvas text");
        let revision = handle
            .semantic_source_revision(&path)
            .expect("revision")
            .expect("source revision");
        runtime
            .block_on(handle.write_project_file(&path, &text, Some(revision)))
            .expect("canvas written");
        runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        let view = runtime
            .block_on(handle.open_semantic_canvas(&path))
            .expect("canvas view");
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                theme::ThemeRegistry::with_builtins()
                    .resolve(&theme::ThemePreference::default(), None),
                cx,
            );
        });
        let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
        let (panel, window) =
            cx.add_window_view(|_, cx| SemanticCanvasPanel::from_view(state, view, cx));
        let node = NodeId::parse("note").expect("note id");
        let graph_id = node_graph::NodeId::new("note".to_owned());
        window.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.in_flight_canvas_edits = vec![ViewPatch::MoveNode {
                    node: node.clone(),
                    position: Point::new(120.0, 80.0).expect("point"),
                }];
                panel.queued_canvas_edits = vec![ViewPatch::MoveNode {
                    node: node.clone(),
                    position: Point::new(240.0, 160.0).expect("point"),
                }];
                panel.refresh_projection(cx);
                assert_eq!(
                    panel
                        .effective_document()
                        .and_then(|document| document.node(&node).map(|node| node.position())),
                    Some(Point::new(240.0, 160.0).expect("point"))
                );
                assert_eq!(
                    panel.projection.card(&node).map(|card| card.position()),
                    Some(Point::new(240.0, 160.0).expect("point"))
                );
                assert_eq!(
                    panel
                        .graph
                        .read(cx)
                        .node(&graph_id)
                        .map(|node| node.position),
                    Some(node_graph::Point::new(240.0, 160.0))
                );
                panel.in_flight_canvas_edits = vec![ViewPatch::MoveNode {
                    node: NodeId::parse("missing").expect("missing id"),
                    position: Point::new(1.0, 2.0).expect("point"),
                }];
                panel.queued_canvas_edits.clear();
                assert_eq!(
                    panel
                        .effective_document()
                        .and_then(|document| document.node(&node).map(|node| node.position())),
                    Some(Point::new(40.0, 40.0).expect("point"))
                );
                panel.in_flight_canvas_edits.clear();
                panel.refresh_projection(cx);
                assert_eq!(
                    panel.projection.card(&node).map(|card| card.position()),
                    Some(Point::new(40.0, 40.0).expect("point"))
                );
                assert_eq!(
                    panel
                        .graph
                        .read(cx)
                        .node(&graph_id)
                        .map(|node| node.position),
                    Some(node_graph::Point::new(40.0, 40.0))
                );
                assert!(panel.document.as_ref().is_some_and(|document| {
                    document.node(&node).is_some_and(|node| {
                        node.position() == Point::new(40.0, 40.0).expect("point")
                    })
                }));
                panel.document_project = Some("another-project".to_owned());
                panel.queued_canvas_edits = vec![ViewPatch::MoveNode {
                    node: node.clone(),
                    position: Point::new(120.0, 80.0).expect("point"),
                }];
                panel.refresh_projection(cx);
                assert_eq!(
                    panel.projection.card(&node).map(|card| card.position()),
                    Some(Point::new(120.0, 80.0).expect("point"))
                );
                panel.flush_queued_canvas_edits(cx);
                assert!(panel.queued_canvas_edits.is_empty());
                assert_eq!(
                    panel.projection.card(&node).map(|card| card.position()),
                    Some(Point::new(40.0, 40.0).expect("point"))
                );
            });
        });
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[test]
    fn generation_preview_runs_for_every_media_kind_and_text_stays_compact() {
        for category in [
            SemanticGenerationCategory::Image,
            SemanticGenerationCategory::Video,
            SemanticGenerationCategory::Audio,
        ] {
            assert_eq!(
                generation_preview(Some(category), true, false),
                GenerationPreview::InProgress,
                "{category:?} without output"
            );
            assert_eq!(
                generation_preview(Some(category), true, true),
                GenerationPreview::InProgress,
                "{category:?} with output"
            );
        }
        assert_eq!(
            generation_preview(Some(SemanticGenerationCategory::Image), false, true),
            GenerationPreview::Ready
        );
        assert_eq!(
            generation_preview(Some(SemanticGenerationCategory::Image), false, false),
            GenerationPreview::Hidden
        );
        assert_eq!(
            generation_preview(Some(SemanticGenerationCategory::Video), false, true),
            GenerationPreview::Ready
        );
        assert_eq!(
            generation_preview(Some(SemanticGenerationCategory::Audio), false, true),
            GenerationPreview::Hidden
        );
        assert_eq!(
            generation_preview(None, true, true),
            GenerationPreview::Hidden
        );
    }

    #[test]
    fn generation_video_output_preview_tracks_the_output_revision_for_poster_cache() {
        let mut card = reference_card(Some(SemanticGenerationCategory::Video), None);
        card.output = Some("media/outputs/clip.mp4".to_owned());
        card.output_revision = 7;
        let first = card_preview_media(&card).expect("video preview");
        assert_eq!(first.asset_type(), app::AssetType::Video);
        assert_eq!(first.revision_tag(), 7);
        assert_eq!(
            first.source(),
            &MediaSource::ProjectFile(
                WorkspacePath::parse("media/outputs/clip.mp4").expect("workspace path")
            )
        );
        let cached = card_preview_media(&card).expect("cached video preview");
        assert_eq!(first.id(), cached.id());
        assert_eq!(first.revision_tag(), cached.revision_tag());
        card.output_revision = 8;
        let refreshed = card_preview_media(&card).expect("refreshed video preview");
        assert_eq!(first.id(), refreshed.id());
        assert_eq!(refreshed.revision_tag(), 8);
        let content = card_content(&card, false, None);
        assert!(content.thumbnail);
        assert!(content.image);
        assert!(card_has_thumbnail(&card, true));
        let mut audio = reference_card(Some(SemanticGenerationCategory::Audio), None);
        audio.output = Some("media/outputs/voice.wav".to_owned());
        assert!(!card_has_thumbnail(&audio, false));
    }

    #[test]
    fn card_size_signature_follows_generation_state() {
        for category in [
            SemanticGenerationCategory::Image,
            SemanticGenerationCategory::Video,
            SemanticGenerationCategory::Audio,
        ] {
            let card = projection_card(
                &NodeId::parse("generation-card").expect("node id"),
                "Generation",
                SemanticCardType::Reference,
                Some(category),
            );
            let idle = card_size_signature_with_aspect(&card, None, false);
            let generating = card_size_signature_with_aspect(&card, None, true);
            let finished = card_size_signature_with_aspect(&card, None, false);
            assert_ne!(idle, generating, "{category:?}");
            assert_eq!(finished, idle, "{category:?}");
        }
    }

    #[test]
    fn media_card_addresses_resolve_to_project_paths() {
        let (path, media_path) =
            media_preview_path("media:imports/portrait.png").expect("media path");
        assert_eq!(path.as_str(), "media/imports/portrait.png");
        assert_eq!(media_path, "media/imports/portrait.png");
    }

    #[test]
    fn a_late_load_result_is_discarded_once_a_newer_request_started() {
        let mut sequence = LoadSequence::default();
        let first = sequence.begin();
        let second = sequence.begin();
        assert!(!sequence.accepts(first));
        assert!(sequence.accepts(second));
    }

    #[gpui_kit::test]
    fn copying_a_selection_keeps_structured_nodes_for_paste(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let harness = runtime
            .block_on(app::test_support::TestAppHarness::start())
            .expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        runtime
            .block_on(
                handle.create_semantic_project(
                    NewSemanticProject::new(directory.path().to_path_buf(), "Canvas")
                        .with_creative_defaults(CreativeDefaults::default()),
                ),
            )
            .expect("project created");
        runtime
            .block_on(handle.write_project_file(
                &WorkspacePath::parse("entities/hero.xml").expect("entity path"),
                "<entity id=\"hero\" kind=\"character\" name=\"Hero\"><variant id=\"default\" name=\"Base\"><desc>calm</desc></variant></entity>",
                None,
            ))
            .expect("entity written");
        runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        let path = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
        let document = CanvasDocument::new("main".to_owned(), "Main".to_owned())
            .expect("canvas")
            .with_nodes(vec![
                CanvasNode::new(
                    NodeId::parse("note").expect("note id"),
                    CanvasNodeData::Note(NoteContent::new("keep this".to_owned())),
                    Point::new(40.0, 40.0).expect("point"),
                ),
                CanvasNode::new(
                    NodeId::parse("hero-card").expect("card id"),
                    CanvasNodeData::Note(NoteContent::new("hero".to_owned())),
                    Point::new(400.0, 40.0).expect("point"),
                ),
            ])
            .expect("nodes");
        let text =
            String::from_utf8(document.to_bytes().expect("canvas bytes")).expect("canvas text");
        let revision = handle
            .semantic_source_revision(&path)
            .expect("revision")
            .expect("source revision");
        runtime
            .block_on(handle.write_project_file(&path, &text, Some(revision)))
            .expect("canvas written");
        runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        let view = runtime
            .block_on(handle.open_semantic_canvas(&path))
            .expect("canvas view");
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                theme::ThemeRegistry::with_builtins()
                    .resolve(&theme::ThemePreference::default(), None),
                cx,
            );
        });
        let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
        let (panel, window) =
            cx.add_window_view(|_, cx| SemanticCanvasPanel::from_view(state, view, cx));
        window.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.selection = Selection::new(
                    ["note", "hero-card"]
                        .into_iter()
                        .map(|id| node_graph::NodeId::new(id.to_owned())),
                    std::iter::empty(),
                );
                panel.copy_selection(cx);
            });
        });
        let mut token = None;
        for _ in 0..600 {
            window.run_until_parked();
            token = window.update(|_, cx| {
                cx.read_from_clipboard()
                    .and_then(|item| item.text())
                    .filter(|text| text.starts_with("openflow:paste-node:"))
            });
            if token.is_some() {
                break;
            }
            runtime.block_on(async {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            });
        }
        assert!(
            token.is_some(),
            "the structured clipboard token was not written"
        );
        window.update(|_, cx| {
            panel.update(cx, |panel, cx| panel.paste(cx));
        });
        let mut cards = 0;
        for _ in 0..600 {
            window.run_until_parked();
            cards = window.update(|_, cx| panel.read(cx).projection().cards().len());
            if cards == 4 {
                break;
            }
            runtime.block_on(async {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            });
        }
        assert_eq!(cards, 4, "the note and reference were not both pasted");
        let notes = window.update(|_, cx| {
            panel
                .read(cx)
                .projection()
                .cards()
                .iter()
                .filter(|card| card.title() == "keep this")
                .count()
        });
        assert_eq!(notes, 2, "the pasted note lost its text");
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[gpui_kit::test]
    fn double_clicking_a_media_card_keeps_focus_in_its_preview_dialog(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let harness = runtime
            .block_on(app::test_support::TestAppHarness::start())
            .expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        runtime
            .block_on(
                handle.create_semantic_project(
                    NewSemanticProject::new(directory.path().to_path_buf(), "Canvas")
                        .with_creative_defaults(CreativeDefaults::default()),
                ),
            )
            .expect("project created");
        let document = CanvasDocument::new("main".to_owned(), "Main".to_owned())
            .expect("canvas")
            .with_nodes(vec![CanvasNode::new(
                NodeId::parse("media-card").expect("media id"),
                CanvasNodeData::Media(
                    MediaContent::new("media/imports/portrait.png".to_owned())
                        .expect("media content"),
                ),
                Point::new(40.0, 40.0).expect("point"),
            )])
            .expect("nodes");
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                theme::ThemeRegistry::with_builtins()
                    .resolve(&theme::ThemePreference::default(), None),
                cx,
            );
        });
        let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
        let panel = cx.update(|cx| {
            cx.new(|cx| {
                SemanticCanvasPanel::build(
                    state,
                    WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path"),
                    document,
                    None,
                    cx,
                )
            })
        });
        let (_root, window) = cx.add_window_view(|window, cx| {
            gpui_kit::component::Root::new(panel.clone(), window, cx)
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            window.double_click("semantic-card-media-card", cx);
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.has_active_dialog(cx));
            assert!(!panel.read(cx).focus_handle.is_focused(window));
            window.click("canvas-image-preview-media-card-cancel", cx);
        });
        window.run_until_parked();
        window
            .cx
            .background_executor
            .advance_clock(Duration::from_secs(1));
        window.run_until_parked();
        window.update(|window, cx| {
            window.render_frame(cx);
            assert!(!window.has_active_dialog(cx));
            assert!(
                panel
                    .read(cx)
                    .card_focus
                    .get(&NodeId::parse("media-card").expect("media id"))
                    .expect("card focus")
                    .is_focused(window)
            );
        });
        window
            .cx
            .background_executor
            .advance_clock(Duration::from_secs(1));
        window.run_until_parked();
        window.update(|window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            window.double_click("semantic-card-media-card", cx);
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.has_active_dialog(cx));
            assert!(!panel.read(cx).focus_handle.is_focused(window));
            window.press("escape", cx);
        });
        window.run_until_parked();
        window
            .cx
            .background_executor
            .advance_clock(Duration::from_secs(1));
        window.run_until_parked();
        window.update(|window, cx| {
            window.render_frame(cx);
            assert!(!window.has_active_dialog(cx));
            assert!(
                panel
                    .read(cx)
                    .card_focus
                    .get(&NodeId::parse("media-card").expect("media id"))
                    .expect("card focus")
                    .is_focused(window)
            );
        });
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn card_focus_ring_follows_keyboard_input_modality(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let harness = runtime
            .block_on(app::test_support::TestAppHarness::start())
            .expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        runtime
            .block_on(
                handle.create_semantic_project(
                    NewSemanticProject::new(directory.path().to_path_buf(), "Canvas")
                        .with_creative_defaults(CreativeDefaults::default()),
                ),
            )
            .expect("project created");
        let document = CanvasDocument::new("main".to_owned(), "Main".to_owned())
            .expect("canvas")
            .with_nodes(vec![
                CanvasNode::new(
                    NodeId::parse("note-a").expect("note id"),
                    CanvasNodeData::Note(NoteContent::new("first".to_owned())),
                    Point::new(40.0, 40.0).expect("point"),
                ),
                CanvasNode::new(
                    NodeId::parse("note-b").expect("note id"),
                    CanvasNodeData::Note(NoteContent::new("second".to_owned())),
                    Point::new(360.0, 40.0).expect("point"),
                ),
            ])
            .expect("nodes");
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                theme::ThemeRegistry::with_builtins()
                    .resolve(&theme::ThemePreference::default(), None),
                cx,
            );
        });
        let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
        let panel = cx.update(|cx| {
            cx.new(|cx| {
                SemanticCanvasPanel::build(
                    state,
                    WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path"),
                    document,
                    None,
                    cx,
                )
            })
        });
        let (_root, window) = cx.add_window_view(|window, cx| {
            gpui_kit::component::Root::new(panel.clone(), window, cx)
        });
        let note_a = NodeId::parse("note-a").expect("note id");
        window.update(|window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            window.click("semantic-card-note-a", cx);
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.render_frame(cx);
            let handle = panel
                .read(cx)
                .card_focus
                .get(&note_a)
                .expect("note a focus")
                .clone();
            assert!(handle.is_focused(window));
            assert!(
                panel
                    .read(cx)
                    .selection
                    .contains_node(&node_graph::NodeId::new("note-a"))
            );
            assert!(!window.last_input_was_keyboard());
            assert!(!card_focus_visible(Some(&handle), window));
            assert_eq!(panel.read(cx).keyboard_focused_card(window), None);
        });
        window.update(|window, cx| {
            window.press("enter", cx);
            let handle = panel
                .read(cx)
                .card_focus
                .get(&note_a)
                .expect("note a focus")
                .clone();
            assert!(handle.is_focused(window));
            assert!(window.last_input_was_keyboard());
            assert!(card_focus_visible(Some(&handle), window));
            assert_eq!(
                panel.read(cx).keyboard_focused_card(window),
                Some(node_graph::NodeId::new("note-a"))
            );
        });
        window.update(|window, cx| {
            window.click("semantic-card-note-a", cx);
        });
        window.run_until_parked();
        let focused_before = window.update(|window, cx| {
            window.render_frame(cx);
            assert!(!window.last_input_was_keyboard());
            panel.update(cx, |panel, cx| panel.focus_canvas(window, cx));
            window.render_frame(cx);
            window.focus_next(cx);
            window.render_frame(cx);
            let focused = panel
                .read(cx)
                .card_focus
                .iter()
                .find(|(_, handle)| handle.is_focused(window))
                .map(|(node, _)| node.clone())
                .expect("focus_next focuses a card");
            assert!(!card_focus_visible(
                panel.read(cx).card_focus.get(&focused),
                window
            ));
            focused
        });
        window.simulate_keystrokes("tab");
        window.update(|window, cx| {
            window.render_frame(cx);
            let focused = panel
                .read(cx)
                .card_focus
                .iter()
                .find(|(_, handle)| handle.is_focused(window))
                .map(|(node, _)| node.clone())
                .expect("tab focuses a card");
            assert_ne!(focused, focused_before);
            assert!(window.last_input_was_keyboard());
            assert!(card_focus_visible(
                panel.read(cx).card_focus.get(&focused),
                window
            ));
        });
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn long_latin_and_cjk_titles_wrap_within_two_lines(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let harness = runtime
            .block_on(app::test_support::TestAppHarness::start())
            .expect("test app");
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                theme::ThemeRegistry::with_builtins()
                    .resolve(&theme::ThemePreference::default(), None),
                cx,
            );
        });
        let (latin, cjk) = cx.update(|cx| {
            let theme = cx.global::<theme::AppTheme>();
            let metrics = card_metrics(theme, crate::design::text_scale(cx));
            (
                card_title_lines(
                    "Portrait study with multiple lighting angles and a crowded detail reference sheet",
                    112.0,
                    &metrics,
                    theme,
                    cx,
                ),
                card_title_lines(
                    "角色面部多角度全景与细节参考图集合",
                    112.0,
                    &metrics,
                    theme,
                    cx,
                ),
            )
        });
        assert_eq!(latin, 2);
        assert_eq!(cjk, 2);
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn right_clicking_each_node_kind_builds_its_menu(cx: &mut TestAppContext) {
        let _locale = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let harness = runtime
            .block_on(app::test_support::TestAppHarness::start())
            .expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        runtime
            .block_on(
                handle.create_semantic_project(
                    NewSemanticProject::new(directory.path().to_path_buf(), "Canvas")
                        .with_creative_defaults(CreativeDefaults::default()),
                ),
            )
            .expect("project created");
        runtime
            .block_on(handle.write_project_file(
                &WorkspacePath::parse("entities/hero.xml").expect("entity path"),
                "<entity id=\"hero\" kind=\"character\" name=\"Hero\"><variant id=\"default\" name=\"Base\"><desc>calm</desc></variant></entity>",
                None,
            ))
            .expect("entity written");
        runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        let document = CanvasDocument::new("main".to_owned(), "Main".to_owned())
            .expect("canvas")
            .with_nodes(vec![
                CanvasNode::new(
                    NodeId::parse("hero-card").expect("node id"),
                    CanvasNodeData::Note(NoteContent::new("hero".to_owned())),
                    Point::new(300.0, 200.0).expect("point"),
                ),
                CanvasNode::new(
                    NodeId::parse("media-card").expect("node id"),
                    CanvasNodeData::Media(
                        MediaContent::new("media/imports/portrait.png".to_owned())
                            .expect("media content"),
                    ),
                    Point::new(300.0, 500.0).expect("point"),
                ),
                CanvasNode::new(
                    NodeId::parse("note-card").expect("node id"),
                    CanvasNodeData::Note(NoteContent::new("note".to_owned())),
                    Point::new(700.0, 200.0).expect("point"),
                ),
            ])
            .expect("nodes");
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                theme::ThemeRegistry::with_builtins()
                    .resolve(&theme::ThemePreference::default(), None),
                cx,
            );
        });
        let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
        let panel = cx.update(|cx| {
            cx.new(|cx| {
                SemanticCanvasPanel::build(
                    state,
                    WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path"),
                    document,
                    None,
                    cx,
                )
            })
        });
        let (_root, window) = cx.add_window_view(|window, cx| {
            gpui_kit::component::Root::new(panel.clone(), window, cx)
        });
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
            for node in ["hero-card", "media-card", "note-card"] {
                panel.update(cx, |panel, cx| {
                    panel.handle_event(
                        &node_graph::GraphEvent::ContextMenu {
                            target: node_graph::GraphTarget::Node(node_graph::NodeId::new(node)),
                            position: node_graph::Point::new(320.0, 220.0),
                        },
                        window,
                        cx,
                    );
                    assert!(panel.menu.is_some(), "{node} did not open its menu");
                });
                window.draw(cx).clear(cx);
            }
            panel.update(cx, |panel, cx| {
                panel.selection = Selection::new(
                    [
                        node_graph::NodeId::new("hero-card"),
                        node_graph::NodeId::new("media-card"),
                    ],
                    std::iter::empty(),
                );
                panel.handle_event(
                    &node_graph::GraphEvent::ContextMenu {
                        target: node_graph::GraphTarget::Node(node_graph::NodeId::new("hero-card")),
                        position: node_graph::Point::new(320.0, 220.0),
                    },
                    window,
                    cx,
                );
                assert!(panel.menu.is_some(), "multi-selection menu did not open");
            });
            window.draw(cx).clear(cx);
            panel.update(cx, |panel, cx| {
                panel.handle_event(
                    &node_graph::GraphEvent::ContextMenu {
                        target: node_graph::GraphTarget::Canvas,
                        position: node_graph::Point::new(900.0, 700.0),
                    },
                    window,
                    cx,
                );
                assert!(panel.menu.is_some(), "canvas menu did not open");
            });
            window.draw(cx).clear(cx);
            {
                let mut menu = window.within("popup-menu");
                for label in [
                    "Add node",
                    "Paste",
                    "Select All",
                    "Undo",
                    "Redo",
                    "Fit view",
                    "Reset zoom",
                    "Snap to grid",
                    "Arrange canvas",
                ] {
                    assert!(
                        menu.try_find_by_label(label).is_some(),
                        "canvas context menu is missing {label}"
                    );
                }
                assert_eq!(
                    menu.try_find_by_label("Undo")
                        .and_then(|item| item.disabled()),
                    Some(true),
                    "undo should be disabled before any edit"
                );
                assert_ne!(
                    menu.try_find_by_label("Select All")
                        .and_then(|item| item.disabled()),
                    Some(true),
                    "select all should be available when the canvas has nodes"
                );
                menu.press("escape", cx);
            }
            window.draw(cx).clear(cx);
            panel.update(cx, |panel, cx| panel.open_add_menu(None, window, cx));
            window.draw(cx).clear(cx);
            let menu = window.within("popup-menu");
            assert!(
                menu.try_find_by_label("Paste").is_none(),
                "the add-node menu must stay focused on creation"
            );
            assert!(
                menu.try_find_by_label("Image generation").is_some(),
                "the add-node menu keeps the creation entries"
            );
        });
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn labeled_plain_media_card_exposes_display_name_and_canonical_media_data(
        cx: &mut TestAppContext,
    ) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let harness = runtime
            .block_on(app::test_support::TestAppHarness::start())
            .expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        runtime
            .block_on(
                handle.create_semantic_project(
                    NewSemanticProject::new(directory.path().to_path_buf(), "Canvas")
                        .with_creative_defaults(CreativeDefaults::default()),
                ),
            )
            .expect("project created");
        runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        let media = MediaContent::new("media/imports/cover.png".to_owned())
            .expect("media content")
            .with_kind(MediaNodeKind::Image)
            .with_label("封面图".to_owned())
            .expect("label");
        let document = CanvasDocument::new("main".to_owned(), "Main".to_owned())
            .expect("canvas")
            .with_nodes(vec![
                CanvasNode::new(
                    NodeId::parse("labeled-cover").expect("node id"),
                    CanvasNodeData::Media(media),
                    Point::new(20.0, 20.0).expect("point"),
                ),
                CanvasNode::new(
                    NodeId::parse("empty-media").expect("node id"),
                    CanvasNodeData::Media(MediaContent::placeholder(MediaNodeKind::Image)),
                    Point::new(280.0, 20.0).expect("point"),
                ),
                CanvasNode::new(
                    NodeId::parse("note-card").expect("node id"),
                    CanvasNodeData::Note(NoteContent::new("note".to_owned())),
                    Point::new(20.0, 280.0).expect("point"),
                ),
            ])
            .expect("nodes");
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                theme::ThemeRegistry::with_builtins()
                    .resolve(&theme::ThemePreference::default(), None),
                cx,
            );
        });
        let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
        let panel = cx.update(|cx| {
            cx.new(|cx| {
                SemanticCanvasPanel::build(
                    state,
                    WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path"),
                    document,
                    None,
                    cx,
                )
            })
        });
        let (_root, window) = cx.add_window_view(|window, cx| {
            gpui_kit::component::Root::new(panel.clone(), window, cx)
        });
        let nodes = window.update(|_, cx| {
            let panel = panel.read(cx);
            assert_eq!(panel.projection().cards()[0].title(), "封面图");
            panel.canvas_media_nodes()
        });
        assert_eq!(nodes.len(), 1);
        let node = &nodes[0];
        assert_eq!(node.node(), "labeled-cover");
        assert_eq!(node.title(), "封面图");
        assert_eq!(node.filename(), "cover.png");
        assert_eq!(node.address(), "media:imports/cover.png");
        assert_eq!(node.path().as_str(), "media/imports/cover.png");
        assert_eq!(node.media_type(), project_model::MediaType::Image);
        assert_eq!(
            app::Target::parse(node.address())
                .expect("media target")
                .as_braced(),
            "@{media:imports/cover.png}"
        );
        window.update(|window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            panel.update(cx, |panel, cx| panel.focus_handle.focus(window, cx));
        });
        for id in ["empty-media", "note-card"] {
            window.update(|window, cx| {
                panel.update(cx, |panel, cx| {
                    panel.selection = Selection::new([node_graph::NodeId::new(id)], []);
                    panel.focus_handle.focus(window, cx);
                });
                window.render_frame(cx);
                window.press("f2", cx);
                assert!(panel.read(cx).rename.is_none(), "f2 must ignore {id}");
            });
        }
        window.update(|window, cx| {
            panel.update(cx, |panel, cx| {
                panel.selection = Selection::new([node_graph::NodeId::new("labeled-cover")], []);
                panel.focus_handle.focus(window, cx);
            });
            window.render_frame(cx);
            window.press("f2", cx);
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.render_frame(cx);
            let rename = panel.read(cx).rename.as_ref().expect("inline rename");
            assert_eq!(rename.input.read(cx).value().as_ref(), "封面图");
            let input = rename.input.clone();
            input.update(cx, |input, cx| input.set_value("Draft", window, cx));
            window.render_frame(cx);
            window.press("escape", cx);
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.render_frame(cx);
            assert!(panel.read(cx).rename.is_none());
            panel.update(cx, |panel, cx| {
                panel.open_media_rename(
                    NodeId::parse("labeled-cover").expect("node id"),
                    "封面图".into(),
                    window,
                    cx,
                );
            });
            window.render_frame(cx);
            window.press("enter", cx);
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.render_frame(cx);
            assert!(panel.read(cx).rename.is_none());
        });
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[test]
    fn persisted_node_sizes_reach_the_card_layout() {
        let loose = CanvasNode::new(
            NodeId::parse("loose-card").expect("node id"),
            CanvasNodeData::Note(NoteContent::new("note".to_owned())),
            Point::new(0.0, 0.0).expect("point"),
        );
        assert_eq!(card_size(&loose), None);
        let sized = loose.with_size(app::Size::new(320.0, 200.0).expect("size"));
        assert_eq!(card_size(&sized), Some(node_graph::Size::new(320.0, 200.0)));
    }

    #[test]
    fn plain_media_cards_use_inferred_kind_for_styling_and_placeholders() {
        for (kind, category, concept, asset_type) in [
            (
                MediaNodeKind::Image,
                Category::Image,
                Concept::Image,
                app::AssetType::Image,
            ),
            (
                MediaNodeKind::Video,
                Category::Video,
                Concept::Video,
                app::AssetType::Video,
            ),
            (
                MediaNodeKind::Audio,
                Category::Audio,
                Concept::Audio,
                app::AssetType::Audio,
            ),
        ] {
            let populated = media_card("populated", kind, false);
            assert_eq!(card_category(&populated), category);
            assert_eq!(card_concept(&populated), concept);
            let preview = card_preview_media(&populated).expect("populated media preview");
            assert_eq!(preview.asset_type(), asset_type);
            let placeholder = media_card("placeholder", kind, true);
            assert!(placeholder.media_empty());
            assert!(placeholder.address().is_none());
            assert!(card_preview_media(&placeholder).is_none());
            assert_eq!(card_category(&placeholder), category);
            assert_eq!(card_concept(&placeholder), concept);
            let content = card_content(&placeholder, false, None);
            assert!(content.thumbnail);
            assert!(content.image);
            assert!(!content.meta);
            assert!(!content.status);
            assert_eq!(content.compact_strip, kind == MediaNodeKind::Audio);
            assert_eq!(
                content.thumbnail_aspect,
                (kind == MediaNodeKind::Audio).then_some(AUDIO_MEDIA_ASPECT)
            );
            let populated_content = card_content(&populated, false, None);
            assert!(populated_content.thumbnail);
            assert!(populated_content.image);
            assert!(!populated_content.meta);
            assert!(!populated_content.status);
            assert_eq!(
                populated_content.compact_strip,
                kind == MediaNodeKind::Audio
            );
        }
        assert_eq!(
            media_format_label(Some("media:imports/clip.mp4"), MediaNodeKind::Video),
            "MP4"
        );
        assert_eq!(
            media_format_label(Some("media:imports/voice.flac"), MediaNodeKind::Audio),
            "FLAC"
        );
        assert_eq!(
            media_format_label(Some("media:imports/clip.mov#t=2"), MediaNodeKind::Video),
            "MOV"
        );
        assert_eq!(
            media_format_label(None, MediaNodeKind::Video),
            t!("canvas.semantic.media.kind.video").to_string()
        );
        assert_eq!(
            media_format_label(Some("media:imports/clip"), MediaNodeKind::Audio),
            t!("canvas.semantic.media.kind.audio").to_string()
        );
        assert_eq!(
            media_format_label(Some("media:imports/clip.bad ext"), MediaNodeKind::Image),
            t!("canvas.semantic.media.kind.image").to_string()
        );
        assert_eq!(
            accepted_media_paths(&[
                PathBuf::from("scene.png"),
                PathBuf::from("clip.mp4"),
                PathBuf::from("voice.wav"),
            ])
            .map(|paths| paths.len()),
            Some(3)
        );
        assert!(
            accepted_media_paths(&[PathBuf::from("scene.png"), PathBuf::from("notes.txt"),])
                .is_none()
        );
        assert!(accepted_media_paths(&[]).is_none());
        assert_eq!(media_asset_type("clip.m4v"), app::AssetType::Video);
        assert_eq!(media_asset_type("voice.aiff"), app::AssetType::Audio);
    }

    #[gpui_kit::test]
    fn plain_media_placeholders_render_upload_controls(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let harness = runtime
            .block_on(app::test_support::TestAppHarness::start())
            .expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        runtime
            .block_on(
                handle.create_semantic_project(
                    NewSemanticProject::new(directory.path().to_path_buf(), "Canvas")
                        .with_creative_defaults(CreativeDefaults::default()),
                ),
            )
            .expect("project created");
        runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                theme::ThemeRegistry::with_builtins()
                    .resolve(&theme::ThemePreference::default(), None),
                cx,
            );
        });
        let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
        let document = CanvasDocument::new("main".to_owned(), "Main".to_owned())
            .expect("canvas")
            .with_nodes(vec![
                CanvasNode::new(
                    NodeId::parse("image-placeholder").expect("node id"),
                    CanvasNodeData::Media(MediaContent::placeholder(MediaNodeKind::Image)),
                    Point::new(0.0, 0.0).expect("point"),
                ),
                CanvasNode::new(
                    NodeId::parse("video-placeholder").expect("node id"),
                    CanvasNodeData::Media(MediaContent::placeholder(MediaNodeKind::Video)),
                    Point::new(280.0, 0.0).expect("point"),
                ),
                CanvasNode::new(
                    NodeId::parse("audio-placeholder").expect("node id"),
                    CanvasNodeData::Media(MediaContent::placeholder(MediaNodeKind::Audio)),
                    Point::new(0.0, 260.0).expect("point"),
                ),
            ])
            .expect("nodes");
        let panel = cx.update(|cx| {
            cx.new(|cx| {
                SemanticCanvasPanel::build(
                    state,
                    WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path"),
                    document,
                    None,
                    cx,
                )
            })
        });
        let (_root, window) = cx.add_window_view(|window, cx| {
            gpui_kit::component::Root::new(panel.clone(), window, cx)
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
        });
        window.update(|window, _| {
            for id in [
                "image-placeholder",
                "video-placeholder",
                "audio-placeholder",
            ] {
                let upload = format!("semantic-media-upload-{id}");
                assert!(
                    window.try_find(upload.clone()).is_some(),
                    "missing upload action for {id}"
                );
                assert!(
                    window
                        .within(format!("semantic-media-drop-{id}"))
                        .try_find(upload)
                        .is_some(),
                    "missing drop target wrapping upload action for {id}"
                );
            }
        });
        let kinds = cx.update(|cx| {
            panel
                .read(cx)
                .projection()
                .cards()
                .iter()
                .map(|card| (card.media_kind(), card.media_empty()))
                .collect::<Vec<_>>()
        });
        assert_eq!(
            kinds,
            vec![
                (Some(MediaNodeKind::Image), true),
                (Some(MediaNodeKind::Video), true),
                (Some(MediaNodeKind::Audio), true),
            ]
        );
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn populated_plain_media_cards_trigger_preview_and_close_cleanly(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let harness = runtime
            .block_on(app::test_support::TestAppHarness::start())
            .expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        runtime
            .block_on(
                handle.create_semantic_project(
                    NewSemanticProject::new(directory.path().to_path_buf(), "Canvas")
                        .with_creative_defaults(CreativeDefaults::default()),
                ),
            )
            .expect("project created");
        runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        let document = CanvasDocument::new("main".to_owned(), "Main".to_owned())
            .expect("canvas")
            .with_nodes(vec![CanvasNode::new(
                NodeId::parse("plain-image-card").expect("node id"),
                CanvasNodeData::Media(
                    MediaContent::new("media/imports/plain.png".to_owned())
                        .expect("media content")
                        .with_kind(MediaNodeKind::Image),
                ),
                Point::new(40.0, 40.0).expect("point"),
            )])
            .expect("nodes");
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                theme::ThemeRegistry::with_builtins()
                    .resolve(&theme::ThemePreference::default(), None),
                cx,
            );
        });
        let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
        let panel = cx.update(|cx| {
            cx.new(|cx| {
                SemanticCanvasPanel::build(
                    state,
                    WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path"),
                    document,
                    None,
                    cx,
                )
            })
        });
        let (_root, window) = cx.add_window_view(|window, cx| {
            gpui_kit::component::Root::new(panel.clone(), window, cx)
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            panel.update(cx, |panel, cx| {
                panel.handle_event(
                    &node_graph::GraphEvent::NodeActivated(node_graph::NodeId::new(
                        "plain-image-card",
                    )),
                    window,
                    cx,
                );
            });
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.has_active_dialog(cx));
            assert!(
                window
                    .try_find("canvas-image-preview-plain-image-card-cancel")
                    .is_some()
            );
        });
        window.update(|window, cx| {
            window.click("canvas-image-preview-plain-image-card-cancel", cx);
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.render_frame(cx);
            assert!(!window.has_active_dialog(cx));
        });
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn empty_canvas_uses_page_empty_state_and_add_node_action(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let harness = runtime
            .block_on(app::test_support::TestAppHarness::start())
            .expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        runtime
            .block_on(
                handle.create_semantic_project(
                    NewSemanticProject::new(directory.path().to_path_buf(), "Canvas")
                        .with_creative_defaults(CreativeDefaults::default()),
                ),
            )
            .expect("project created");
        runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                theme::ThemeRegistry::with_builtins()
                    .resolve(&theme::ThemePreference::default(), None),
                cx,
            );
        });
        let path = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
        let view = runtime
            .block_on(handle.open_semantic_canvas(&path))
            .expect("canvas view");
        let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
        let panel = cx.update(|cx| cx.new(|cx| SemanticCanvasPanel::from_view(state, view, cx)));
        let (_root, window) = cx.add_window_view(|window, cx| {
            gpui_kit::component::Root::new(panel.clone(), window, cx)
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
        });
        assert_eq!(EMPTY_CANVAS_VARIANT, crate::design::EmptyStateVariant::Page);
        window.update(|window, _| {
            let surface = window.find("semantic-canvas-surface").bounds();
            let action = window.find("semantic-canvas-empty-add").bounds();
            let surface_center = f32::from(surface.origin.x) + f32::from(surface.size.width) / 2.0;
            let action_center = f32::from(action.origin.x) + f32::from(action.size.width) / 2.0;
            assert!((surface_center - action_center).abs() < 2.0);
            assert!(window.try_find("semantic-canvas-empty").is_some());
        });
        window.update(|window, cx| {
            window.click("semantic-canvas-empty-add", cx);
        });
        window.run_until_parked();
        assert!(cx.update(|cx| panel.read(cx).menu.is_some()));
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[test]
    fn generation_output_media_revision_ignores_snapshot_version_changes() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime
            .block_on(app::test_support::TestAppHarness::start())
            .expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        let request = NewSemanticProject::new(directory.path().to_path_buf(), "Projection")
            .with_creative_defaults(
                CreativeDefaults::new("16:9", "1080p", 24, "en-US").expect("creative defaults"),
            );
        runtime
            .block_on(handle.create_semantic_project(request))
            .expect("project created");
        let write = |path: &str, text: &str| {
            let path = WorkspacePath::parse(path).expect("workspace path");
            runtime
                .block_on(handle.write_project_file(&path, text, None))
                .expect("file written");
        };
        write(
            "canvases/main/nodes/shot.xml",
            "<image-gen id=\"shot\" name=\"Shot\">\n  <params provider=\"studio\" model=\"image-preview\" />\n  <prompt>rain</prompt>\n</image-gen>\n",
        );
        write(
            "canvases/main/results/shot.json",
            r#"{"version":2,"node":"shot","src":"media/outputs/shot-1.png"}"#,
        );
        runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        let first = handle.semantic_snapshot().expect("first snapshot");
        write(
            "entities/linxiao.xml",
            "<entity id=\"linxiao\" kind=\"character\" name=\"Linxiao\"><variant id=\"default\" name=\"Default\"><desc>desc</desc></variant></entity>",
        );
        runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        let second = handle.semantic_snapshot().expect("second snapshot");
        assert_ne!(first.version(), second.version());
        let document = CanvasDocument::new("main".to_owned(), "Main".to_owned()).expect("canvas");
        let first_projection = project_semantic_canvas(&document, &first);
        let second_projection = project_semantic_canvas(&document, &second);
        let first_card = first_projection
            .cards()
            .iter()
            .find(|card| card.output() == Some("media/outputs/shot-1.png"))
            .cloned()
            .expect("first output card");
        let second_card = second_projection
            .cards()
            .iter()
            .find(|card| card.output() == Some("media/outputs/shot-1.png"))
            .cloned()
            .expect("second output card");
        assert_eq!(first_card.output_revision(), second_card.output_revision());
        let first_item = card_output_media_item(&first_card).expect("first output media");
        let second_item = card_output_media_item(&second_card).expect("second output media");
        assert_eq!(first_item.id(), second_item.id());
        assert_eq!(first_item.revision_tag(), second_item.revision_tag());
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[test]
    fn output_revisions_apply_and_prune_inactive_paths() {
        let mut card = projection_card(
            &NodeId::parse("shot-card").expect("node id"),
            "Shot",
            SemanticCardType::Reference,
            Some(SemanticGenerationCategory::Image),
        );
        card.output = Some("media/outputs/shot-1.png".to_owned());
        let mut projection = canvas_projection(vec![card], Vec::new());
        let mut revisions = HashMap::from([
            ("media/outputs/shot-1.png".to_owned(), 2),
            ("media/outputs/old.png".to_owned(), 5),
        ]);
        apply_output_revisions(&mut projection, &mut revisions);
        assert_eq!(projection.cards[0].output_revision(), 2);
        assert_eq!(revisions.len(), 1);
        assert_eq!(revisions.get("media/outputs/shot-1.png"), Some(&2));
    }

    #[test]
    fn same_id_image_revision_change_invalidates_thumbnail_request() {
        let frame_bounds = Bounds {
            origin: gpui_kit::point(px(0.0), px(0.0)),
            size: gpui_kit::size(px(240.0), px(135.0)),
        };
        let first_item = MediaItem::new(
            "media-slot-1",
            "frame.png",
            app::AssetType::Image,
            MediaSource::Placeholder(MediaState::Ready),
        )
        .revision(1);
        let second_item = MediaItem::new(
            "media-slot-1",
            "frame.png",
            app::AssetType::Image,
            MediaSource::Placeholder(MediaState::Ready),
        )
        .revision(2);
        let first = super::CanvasThumbnail {
            bounds: frame_bounds,
            overscan: false,
            request: ThumbnailRequest::new(
                first_item,
                frame_bounds.size,
                2.0,
                MediaFit::Cover,
                DecodeTier::Thumbnail,
            ),
            presentation: None,
        };
        let same_revision = super::CanvasThumbnail {
            bounds: frame_bounds,
            overscan: false,
            request: ThumbnailRequest::new(
                MediaItem::new(
                    "media-slot-1",
                    "frame.png",
                    app::AssetType::Image,
                    MediaSource::Placeholder(MediaState::Ready),
                )
                .revision(1),
                frame_bounds.size,
                2.0,
                MediaFit::Cover,
                DecodeTier::Thumbnail,
            ),
            presentation: None,
        };
        let updated_revision = super::CanvasThumbnail {
            bounds: frame_bounds,
            overscan: false,
            request: ThumbnailRequest::new(
                second_item,
                frame_bounds.size,
                2.0,
                MediaFit::Cover,
                DecodeTier::Thumbnail,
            ),
            presentation: None,
        };
        assert!(first.samples_the_same_request(&same_revision));
        assert!(!first.samples_the_same_request(&updated_revision));
    }

    #[test]
    fn editing_contexts_block_space_pan() {
        let input = [gpui_kit::KeyContext::parse("Input").expect("context")];
        let rich_text = [gpui_kit::KeyContext::parse("RichTextEditor").expect("context")];
        let canvas = [gpui_kit::KeyContext::parse("SemanticCanvas").expect("context")];
        assert!(editing_context_focused(&input));
        assert!(editing_context_focused(&rich_text));
        assert!(!editing_context_focused(&canvas));
        assert!(!editing_context_focused(&[]));
    }

    #[test]
    fn edge_highlight_color_follows_mode_and_preference() {
        let theme =
            theme::ThemeRegistry::with_builtins().resolve(&theme::ThemePreference::default(), None);
        assert_eq!(edge_highlight_color("theme", "#ff8800", &theme), None);
        assert_eq!(
            edge_highlight_color("none", "#ff8800", &theme),
            Some(theme.colors.canvas.edge)
        );
        let custom = edge_highlight_color("custom", "#ff8800", &theme).expect("custom color");
        let rgba: gpui_kit::Rgba = custom.into();
        assert!((rgba.r - 255. / 255.).abs() < 0.01);
        assert!((rgba.g - 136. / 255.).abs() < 0.01);
        assert!(rgba.b.abs() < 0.01);
        assert_eq!(edge_highlight_color("custom", "not-a-color", &theme), None);
    }

    #[gpui_kit::test]
    fn unrelated_preferences_updates_do_not_invalidate_the_canvas(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let harness = runtime
            .block_on(app::test_support::TestAppHarness::start())
            .expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        runtime
            .block_on(
                handle.create_semantic_project(
                    NewSemanticProject::new(directory.path().to_path_buf(), "Canvas")
                        .with_creative_defaults(CreativeDefaults::default()),
                ),
            )
            .expect("project created");
        runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                theme::ThemeRegistry::with_builtins()
                    .resolve(&theme::ThemePreference::default(), None),
                cx,
            );
        });
        let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
        let prefs = cx.update(|cx| cx.new(|cx| UiPreferences::new(handle, None, cx)));
        let document = CanvasDocument::new("main".to_owned(), "Main".to_owned()).expect("canvas");
        let panel = cx.update(|cx| {
            cx.new(|cx| {
                SemanticCanvasPanel::build(
                    state,
                    WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path"),
                    document,
                    None,
                    cx,
                )
            })
        });
        panel.update(cx, |panel, cx| {
            panel.attach_preferences(prefs.clone(), cx);
        });
        cx.run_until_parked();
        let notifications = Rc::new(Cell::new(0));
        let _subscription = cx.update(|cx| {
            let notifications = notifications.clone();
            cx.observe(&panel, move |_, _| {
                notifications.set(notifications.get() + 1);
            })
        });
        cx.update(|cx| {
            prefs.update(cx, |prefs, cx| {
                prefs.store_layout("project".to_owned(), WorkspaceLayoutState::default(), cx);
            });
        });
        cx.run_until_parked();
        assert_eq!(notifications.get(), 0);
        cx.update(|cx| {
            prefs.update(cx, |prefs, cx| prefs.set_edge_color_mode("custom", cx));
        });
        cx.run_until_parked();
        assert_eq!(notifications.get(), 1);
        cx.update(|cx| {
            prefs.update(cx, |prefs, cx| {
                prefs.store_layout("project".to_owned(), WorkspaceLayoutState::default(), cx);
            });
        });
        cx.run_until_parked();
        assert_eq!(notifications.get(), 1);
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn viewport_shortcuts_use_the_platform_modifier(cx: &mut TestAppContext) {
        for (os, expected) in [
            (gpui_kit::OperatingSystem::Mac, ["cmd-0", "cmd-1"]),
            (gpui_kit::OperatingSystem::Windows, ["ctrl-0", "ctrl-1"]),
            (gpui_kit::OperatingSystem::Linux, ["ctrl-0", "ctrl-1"]),
        ] {
            cx.set_platform_info(gpui_kit::PlatformInfo {
                os,
                target: gpui_kit::PlatformTarget::Native,
            });
            let keystrokes = cx.update(|cx| {
                super::viewport_key_bindings(cx)
                    .iter()
                    .flat_map(|binding| binding.keystrokes())
                    .map(|keystroke| keystroke.inner().unparse(os))
                    .collect::<Vec<_>>()
            });
            assert_eq!(keystrokes, expected);
        }
    }

    #[gpui_kit::test]
    fn viewport_shortcuts_and_menu_rows_match_the_toolbar(cx: &mut TestAppContext) {
        let _locale = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let harness = runtime
            .block_on(app::test_support::TestAppHarness::start())
            .expect("test app");
        let document = CanvasDocument::new("main".to_owned(), "Main".to_owned())
            .expect("canvas")
            .with_nodes(vec![CanvasNode::new(
                NodeId::parse("note-card").expect("node id"),
                CanvasNodeData::Note(NoteContent::new("note".to_owned())),
                Point::new(300.0, 200.0).expect("point"),
            )])
            .expect("nodes");
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                theme::ThemeRegistry::with_builtins()
                    .resolve(&theme::ThemePreference::default(), None),
                cx,
            );
            cx.set_reduce_motion(true);
        });
        let state = cx.update(|cx| cx.new(|cx| AppState::new(harness.handle(), cx)));
        let panel = cx.update(|cx| {
            cx.new(|cx| {
                SemanticCanvasPanel::build(
                    state,
                    WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path"),
                    document,
                    None,
                    cx,
                )
            })
        });
        panel.update(cx, |panel, cx| {
            let mut card = address_card("note-card", "note");
            card.position = Point::new(300.0, 200.0).expect("point");
            panel.projection = canvas_projection(vec![card], Vec::new());
            panel.rebuild_graph(cx);
        });
        let (_root, window) = cx.add_window_view(|window, cx| {
            gpui_kit::component::Root::new(panel.clone(), window, cx)
        });
        let settle = |window: &mut gpui_kit::VisualTestContext| {
            for _ in 0..4 {
                window.update(|window, cx| {
                    window.simulate_next_frame(cx);
                    window.render_frame(cx);
                });
                window.run_until_parked();
            }
        };
        let mut start = node_graph::Viewport::default();
        start.zoom = 2.0;
        start.offset = node_graph::Point::new(40.0, 30.0);
        let reset = |window: &mut gpui_kit::VisualTestContext| {
            window.update(|window, cx| {
                panel.update(cx, |panel, cx| {
                    panel.set_viewport(start, cx);
                    panel.snap_to_grid = false;
                    panel.focus_canvas(window, cx);
                });
            });
            settle(window);
        };
        let outcome = |window: &mut gpui_kit::VisualTestContext| {
            settle(window);
            panel.read_with(window, |panel, _| (panel.viewport, panel.snap_to_grid))
        };
        settle(window);
        let (fit_hint, reset_hint) = if cfg!(target_os = "macos") {
            ("kbd:cmd-0", "kbd:cmd-1")
        } else {
            ("kbd:ctrl-0", "kbd:ctrl-1")
        };
        let commands = [
            ("semantic-canvas-fit", "secondary-0", "Fit view", fit_hint),
            (
                "semantic-canvas-reset",
                "secondary-1",
                "Reset zoom",
                reset_hint,
            ),
            (
                "semantic-canvas-snap",
                "alt-shift-g",
                "Snap to grid",
                "kbd:alt-shift-g",
            ),
        ];
        let toolbar_actions: [Box<dyn gpui_kit::Action>; 3] = [
            Box::new(SemanticCanvasFitView),
            Box::new(SemanticCanvasResetZoom),
            Box::new(SemanticCanvasToggleSnap),
        ];
        for ((button, _, _, hint), action) in commands.into_iter().zip(toolbar_actions) {
            let shortcut = window.update(|window, cx| {
                let context =
                    gpui_kit::KeyContext::parse("SemanticCanvas").expect("canvas key context");
                window
                    .highest_precedence_binding_for_action_in_context(&*action, context)
                    .and_then(|binding| {
                        let keystroke = binding.keystrokes().first()?;
                        Some(keystroke.inner().unparse(cx.platform_info().os))
                    })
            });
            assert_eq!(
                shortcut.map(|shortcut| format!("kbd:{shortcut}")).as_deref(),
                Some(hint),
                "{button} shows another shortcut"
            );
        }
        for (button, key, label, hint) in commands {
            reset(window);
            window.update(|window, cx| window.click(button, cx));
            let expected = outcome(window);
            assert_ne!(expected, (start, false), "{button} changed nothing");
            reset(window);
            window.update(|window, cx| window.press(key, cx));
            assert_eq!(outcome(window), expected, "{key} differs from {button}");
            reset(window);
            window.update(|window, cx| {
                panel.update(cx, |panel, cx| {
                    panel.open_canvas_context_menu(None, window, cx);
                });
                window.render_frame(cx);
                window.render_frame(cx);
            });
            assert!(window.debug_bounds(hint).is_some(), "{label} has no {hint}");
            let row = window.update(|window, _| {
                window
                    .within("popup-menu")
                    .try_find_by_label(label)
                    .expect("menu row")
                    .bounds()
            });
            window.simulate_click(row.center(), gpui_kit::Modifiers::default());
            assert_eq!(outcome(window), expected, "{label} differs from {button}");
        }
        panel.update(window, |panel, cx| {
            panel.projection = SemanticProjection::default();
            panel.rebuild_graph(cx);
        });
        reset(window);
        window.update(|window, cx| window.press("secondary-0", cx));
        assert_eq!(outcome(window), (start, false));
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn active_generation_elapsed_refreshes_once_per_second_and_stops_idle(
        cx: &mut TestAppContext,
    ) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let harness = runtime
            .block_on(app::test_support::TestAppHarness::start())
            .expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        runtime
            .block_on(
                handle.create_semantic_project(
                    NewSemanticProject::new(directory.path().to_path_buf(), "Canvas")
                        .with_creative_defaults(CreativeDefaults::default()),
                ),
            )
            .expect("project created");
        runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        harness.seed_snapshot_tasks();
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                theme::ThemeRegistry::with_builtins()
                    .resolve(&theme::ThemePreference::default(), None),
                cx,
            );
            cx.set_reduce_motion(true);
        });
        cx.executor().advance_clock(Duration::from_secs(60));
        let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
        let symbol = SymbolId::parse("shot").expect("symbol");
        let task_id = cx.update(|cx| {
            state
                .read(cx)
                .tasks()
                .iter()
                .find(|task| matches!(task.state(), app::TaskState::Running))
                .expect("running task")
                .id()
                .clone()
        });
        cx.update(|cx| {
            state.update(cx, |state, cx| {
                state.register_generation_task(symbol.clone(), task_id.clone(), cx);
            });
        });
        let card_id = NodeId::parse("generation-card").expect("node id");
        let mut card = projection_card(
            &card_id,
            "Shot",
            SemanticCardType::Reference,
            Some(SemanticGenerationCategory::Image),
        );
        card.address = Some(symbol.as_str().to_owned());
        card.position = Point::new(360.0, 240.0).expect("point");
        let document = CanvasDocument::new("main".to_owned(), "Main".to_owned()).expect("canvas");
        let panel = cx.update(|cx| {
            cx.new(|cx| {
                SemanticCanvasPanel::build(
                    state.clone(),
                    WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path"),
                    document,
                    None,
                    cx,
                )
            })
        });
        let queued_symbol = SymbolId::parse("queued-shot").expect("symbol");
        let queued_id = NodeId::parse("queued-card").expect("node id");
        let idle_id = NodeId::parse("idle-card").expect("node id");
        let source_id = NodeId::parse("source-card").expect("node id");
        let (next_task, queued_task) = cx.update(|cx| {
            let tasks = state.read(cx).tasks();
            let next = tasks
                .iter()
                .find(|task| {
                    matches!(task.state(), app::TaskState::Running) && task.id() != &task_id
                })
                .expect("second running task");
            let queued = tasks
                .iter()
                .find(|task| matches!(task.state(), app::TaskState::Queued))
                .expect("queued task");
            (next.id().clone(), queued.id().clone())
        });
        cx.update(|cx| {
            state.update(cx, |state, cx| {
                state.register_generation_task(queued_symbol.clone(), queued_task, cx);
            });
        });
        let line = |target: &NodeId, purpose: ProjectionPurpose| {
            ProjectionLine::new(
                source_id.clone(),
                target.clone(),
                purpose,
                "source".to_owned(),
                Vec::new(),
                1,
            )
        };
        let input = line(&card_id, ProjectionPurpose::Input);
        let prompt = line(&card_id, ProjectionPurpose::Prompt);
        let fed_edges = [&input, &prompt]
            .map(|line| node_graph::EdgeId::new(projection_edge_id(line)))
            .into_iter()
            .collect::<HashSet<_>>();
        let lines = vec![
            input,
            prompt,
            line(&card_id, ProjectionPurpose::Sequence),
            line(&queued_id, ProjectionPurpose::Input),
            line(&idle_id, ProjectionPurpose::Input),
        ];
        let cards = vec![
            card,
            address_card("source-card", "source"),
            address_card("queued-card", queued_symbol.as_str()),
            address_card("idle-card", "idle-shot"),
        ];
        let first_seen = cx.update(|cx| cx.background_executor().now());
        panel.update(cx, |panel, cx| {
            panel.projection = canvas_projection(cards, lines);
            panel.rebuild_graph(cx);
            assert_eq!(*panel.running_edges, fed_edges);
            assert_eq!(panel.run_starts.len(), fed_edges.len());
            assert!(panel.run_starts.values().all(|start| *start == first_seen));
        });
        let (edges, starts) = panel.read_with(cx, |panel, _| {
            (panel.running_edges.clone(), panel.run_starts.clone())
        });
        cx.executor().advance_clock(Duration::from_secs(1));
        panel.update(cx, |panel, cx| {
            panel.rebuild_graph(cx);
            assert!(Arc::ptr_eq(&panel.running_edges, &edges));
            assert!(Arc::ptr_eq(&panel.run_starts, &starts));
        });
        cx.update(|cx| {
            state.update(cx, |state, cx| {
                state.register_generation_task(symbol.clone(), next_task, cx);
            });
        });
        panel.read_with(cx, |panel, _| {
            assert!(Arc::ptr_eq(&panel.running_edges, &edges));
            assert!(panel.run_starts.values().all(|start| *start > first_seen));
        });
        cx.update(|cx| {
            state.update(cx, |state, cx| {
                state.register_generation_task(symbol.clone(), task_id.clone(), cx);
            });
        });
        panel.update(cx, |panel, cx| panel.sync_elapsed_ticker(cx));
        let notifications = Rc::new(Cell::new(0));
        let _subscription = cx.update(|cx| {
            let notifications = notifications.clone();
            cx.observe(&panel, move |_, _| {
                notifications.set(notifications.get() + 1);
            })
        });
        let (_root, window) = cx.add_window_view(|window, cx| {
            gpui_kit::component::Root::new(panel.clone(), window, cx)
        });
        window.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
            window.render_frame(cx);
        });
        window.run_until_parked();
        let painted = |window: &gpui_kit::Window| {
            texts(window)
                .into_iter()
                .filter(|text| text.visible())
                .map(|text| text.text().to_owned())
                .collect::<Vec<_>>()
        };
        let before_elapsed = window.update(|_, cx| {
            let now = cx.background_executor().now();
            state
                .read(cx)
                .active_generation_task(&symbol)
                .expect("active generation")
                .elapsed(now)
        });
        let before_label = crate::format::elapsed(before_elapsed);
        let before_texts = window.update(|window, _| painted(window));
        assert!(
            before_texts.iter().any(|text| text.contains(&before_label)),
            "canvas did not render elapsed {before_label:?}: {before_texts:?}"
        );
        notifications.set(0);
        window
            .cx
            .background_executor
            .advance_clock(Duration::from_secs(1));
        window.run_until_parked();
        assert_eq!(notifications.get(), 1);
        window.update(|window, cx| {
            window.render_frame(cx);
        });
        let after_elapsed = window.update(|_, cx| {
            let now = cx.background_executor().now();
            state
                .read(cx)
                .active_generation_task(&symbol)
                .expect("active generation")
                .elapsed(now)
        });
        let after_label = crate::format::elapsed(after_elapsed);
        let after_texts = window.update(|window, _| painted(window));
        assert_ne!(before_label, after_label);
        assert!(
            after_texts.iter().any(|text| text.contains(&after_label)),
            "canvas did not render elapsed {after_label:?}: {after_texts:?}"
        );
        window.cx.update(|cx| {
            state.update(cx, |state, cx| {
                state.clear_generation_task(&symbol, &task_id, cx);
            });
        });
        panel.read_with(window, |panel, _| {
            assert!(panel.running_edges.is_empty());
            assert!(panel.run_starts.is_empty());
        });
        window.run_until_parked();
        notifications.set(0);
        window
            .cx
            .background_executor
            .advance_clock(Duration::from_secs(1));
        window.run_until_parked();
        assert_eq!(notifications.get(), 0);
        window.cx.update(|cx| {
            state.update(cx, |state, cx| {
                state.register_generation_task(symbol.clone(), task_id.clone(), cx);
            });
        });
        window.run_until_parked();
        notifications.set(0);
        window
            .cx
            .background_executor
            .advance_clock(Duration::from_secs(1));
        window.run_until_parked();
        assert_eq!(notifications.get(), 1);
        window.cx.update(|cx| {
            panel.update(cx, |panel, cx| panel.set_window_active(false, cx));
        });
        notifications.set(0);
        window
            .cx
            .background_executor
            .advance_clock(Duration::from_secs(1));
        window.run_until_parked();
        assert_eq!(notifications.get(), 0);
        window.cx.update(|cx| {
            panel.update(cx, |panel, cx| panel.set_window_active(true, cx));
        });
        window.run_until_parked();
        assert_eq!(notifications.get(), 1);
        notifications.set(0);
        window
            .cx
            .background_executor
            .advance_clock(Duration::from_secs(1));
        window.run_until_parked();
        assert_eq!(notifications.get(), 1);
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }
}
