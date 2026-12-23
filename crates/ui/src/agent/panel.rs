use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use app::{AgentApprovalPolicy, AppHandle, AssetType, ContextUsage, WorkspacePath};
use gpui_kit::assets::IconName;
use gpui_kit::base::text::{TextView as StreamingTextView, TextViewMotion};
use gpui_kit::base::{
    ElementExt as _, Scrollbar, ScrollbarMode, ScrollbarThumbStyle, h_flex, v_flex,
};
use gpui_kit::Size as GeometrySize;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Copy, Escape, Input, InputEvent, InputState, TextareaState};
use gpui_kit::component::message_scroller::MessageScroller;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Disableable as _, Icon, Selectable as _, Sizable as _, Size};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, FocusRingPlacement, TypographyRole};

use crate::agent::cards;
use crate::agent::composer::{
    Composer, ComposerAccessory, ComposerEvent, PendingMention, PluginCommand,
    resolve_surface_label, surface_empty_caption, surface_loading_row,
};
use crate::agent::history_and_auto::HistoryView;
use crate::agent::markdown_block::{
    ChatSelectionEventLayer, ChatTextSelectionHandle, MarkdownReferenceContext,
    render_markdown_block, render_markdown_block_with_references,
    render_markdown_block_with_selection, selectable_alert, styled_plain_text,
};
use crate::agent::prompt_help::{
    PromptProposalCardActions, composer_models, live_prompt_for_node, node_locked, node_missing,
    preferred_agent_model, proposal_node_name, render_prompt_proposal_card,
};
use crate::agent::transcript::{
    LIVE_ENTRY_ID, TranscriptEvent, TranscriptModel, TranscriptRow,
    readable_references_question_markdown,
};
use crate::assets::{EmptyArtScene, empty_art_path};
use crate::design::brand::BrandBackdrop;
use crate::design::generative_art::art_fallback;
use crate::design::icon_button::empty_code_block_highlighter;
use crate::design::icons::{Concept, concept, status};
use crate::design::media::cache::{DecodeTier, ThumbnailCache, ThumbnailRequest};
use crate::design::media::frame::{MediaFit, MediaFrame, MediaItem, MediaSource};
use crate::design::mention_picker::{
    InlineReferenceChip, InlineReferenceNeighbor, InlineReferenceSegment, ReferenceClick,
    has_inline_reference, inline_reference_leading_margin, inline_reference_trailing_margin,
    localized_list_separator, parse_inline_reference_segments, reference_display_name,
    reference_source_address, resolve_inline_reference,
};
use crate::design::toast::Toast;
use crate::design::{
    AppMenu, AppMenuItem, ArtTone, Disclosure, FilterChip, IconButton, InlineAlert, InputField,
    OptionCard, PanelHeader, ReferenceAnchor, ReferenceDetails, ReferenceDetailsEvent, Row,
    ScrollRegion, StageProgress, StatusBadge, StatusBadgeVariant, StatusDot, StatusTone, Surface,
    SurfaceVariant, SwitchField, TextareaField, ToggleChip, action_button, action_button_sized,
    apply_reference_edit, diagnostic_message, option_media_size_for,
    reference_chips_with_canvas_candidates, typography,
};
use crate::i18n::localize_error;
use crate::layout::WindowClass;
use crate::perf::WorkloadCounters;
use crate::plugin_ui;
use crate::shell::root::control_size;
use crate::state::errors::ErrorClass;
use crate::state::preferences::{AGENT_DEFAULT_MODEL_KEY, agent_model_key};
use crate::state::{AppState, AppStateEvent, ErrorCenter, UiPreferences};

actions!(openflow_agent, [NewChat]);

const MESSAGE_IMAGE_CACHE_BYTES: usize = 16_777_216;
const RETRY_TICK: Duration = Duration::from_secs(1);
const AGENT_BRAND_ART_SEED: u64 = 0x0f10_2029;
const PLUGIN_PROCESSING_DELAY: Duration = Duration::from_millis(150);

#[derive(Clone)]
struct LastMessage {
    text: String,
    mentions: Vec<PendingMention>,
    selection: Option<app::ModelSelection>,
}

struct PendingDraft {
    text: String,
    mentions: Vec<PendingMention>,
}

#[derive(Clone)]
struct QueuedPrompt {
    id: u64,
    message: LastMessage,
}

fn merge_pending_drafts(drafts: impl IntoIterator<Item = LastMessage>) -> PendingDraft {
    let mut text = String::new();
    let mut mentions = Vec::new();
    for draft in drafts {
        mentions.extend(draft.mentions);
        if draft.text.trim().is_empty() {
            continue;
        }
        if !text.is_empty() {
            text.push_str("\n\n");
        }
        text.push_str(&draft.text);
    }
    PendingDraft { text, mentions }
}

fn queued_preview(message: &LastMessage) -> SharedString {
    if !message.text.trim().is_empty() {
        return SharedString::from(message.text.clone());
    }
    SharedString::from(
        message
            .mentions
            .iter()
            .map(|mention| mention.label.clone())
            .collect::<Vec<_>>()
            .join(", "),
    )
}

fn single_line_queue_preview(text: &str) -> SharedString {
    SharedString::from(text.split_whitespace().collect::<Vec<_>>().join(" "))
}

fn draft_mentions(mentions: &[app::AgentMention]) -> Vec<PendingMention> {
    mentions
        .iter()
        .map(|mention| PendingMention {
            key: mention.id.clone(),
            label: mention.label.clone(),
            reference: None,
            template_kind: None,
            default_source: None,
            restored: Some(mention.clone()),
        })
        .collect()
}

fn pending_from_fork(draft: &app::UserMessageDraft) -> PendingDraft {
    logging::debug!(
        attachments = draft.attachments.len(),
        "forked draft attachments are not restored in the composer"
    );
    PendingDraft {
        text: draft.text.clone(),
        mentions: draft_mentions(&draft.mentions),
    }
}

#[derive(Clone, Debug)]
pub struct LocateMention(app::AgentMention);

impl LocateMention {
    pub fn mention(&self) -> &app::AgentMention {
        &self.0
    }
}

impl EventEmitter<LocateMention> for AgentPanel {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocateReference {
    source: String,
    scope: app::SymbolScope,
}

impl LocateReference {
    pub fn new(source: impl Into<String>, scope: app::SymbolScope) -> Self {
        Self {
            source: source.into(),
            scope,
        }
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    pub fn scope(&self) -> &app::SymbolScope {
        &self.scope
    }
}

impl EventEmitter<LocateReference> for AgentPanel {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenSkill(String);

impl OpenSkill {
    pub fn path(&self) -> &str {
        &self.0
    }
}

impl EventEmitter<OpenSkill> for AgentPanel {}

#[derive(Clone)]
enum SessionTarget {
    Current,
    New,
    Existing(app::SessionFile),
    Requested(app::SessionFile),
    Forked {
        session: app::SessionHandle,
        draft: Option<app::UserMessageDraft>,
    },
}

struct ChatError {
    error: app::AppError,
    retry_remaining: Option<u64>,
}

#[derive(Clone)]
struct RewindTarget {
    message_id: String,
    attachments: Vec<app::Attachment>,
}

#[derive(Clone)]
struct RewindRequest {
    message_id: String,
    text: String,
    mentions: Vec<app::AgentMention>,
    attachments: Vec<app::Attachment>,
}

enum RunActivity {
    Waiting,
    Retrying {
        attempt: u32,
        attempts: u32,
        remaining: u64,
        error_code: String,
    },
}

struct RewindAction {
    entry_id: SharedString,
    text: String,
    mentions: Vec<app::AgentMention>,
    attachments: Vec<app::Attachment>,
    disabled_reason: Option<SharedString>,
}

#[derive(Default)]
struct ApprovalAnswers {
    answered: HashSet<app::ApprovalId>,
    expired: HashSet<app::ApprovalId>,
}

impl ApprovalAnswers {
    fn begin(&mut self, id: &app::ApprovalId) -> bool {
        if self.expired.contains(id) {
            return false;
        }
        self.answered.insert(id.clone())
    }

    fn finish(
        &mut self,
        id: &app::ApprovalId,
        result: Result<(), app::AppError>,
    ) -> Option<app::AppError> {
        match result {
            Ok(()) => None,
            Err(error)
                if matches!(
                    error.code().as_str(),
                    "agent.approval_invalid" | "app.request_expired" | "app.approval_not_found"
                ) =>
            {
                logging::debug!(approval = %id, "approval answer already settled");
                self.answered.remove(id);
                self.expired.insert(id.clone());
                None
            }
            Err(error) => {
                self.answered.remove(id);
                Some(error)
            }
        }
    }

    fn answered(&self, id: &app::ApprovalId) -> bool {
        self.answered.contains(id)
    }

    fn expired(&self, id: &app::ApprovalId) -> bool {
        self.expired.contains(id)
    }

    fn retain(&mut self, approvals: &[app::PendingApproval]) {
        self.answered
            .retain(|id| approvals.iter().any(|approval| approval.id() == id));
        self.expired
            .retain(|id| approvals.iter().any(|approval| approval.id() == id));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ApprovalChoice {
    Decide(app::ApprovalDecision),
    AllowAllSandboxed,
}

#[derive(Default)]
struct QuestionAnswers {
    answered: HashSet<app::QuestionId>,
    expired: HashSet<app::QuestionId>,
}

impl QuestionAnswers {
    fn begin(&mut self, id: &app::QuestionId) -> bool {
        if self.expired.contains(id) || self.answered.contains(id) {
            return false;
        }
        self.answered.insert(id.clone());
        true
    }

    fn finish(
        &mut self,
        id: &app::QuestionId,
        result: Result<(), app::AppError>,
    ) -> Option<app::AppError> {
        match result {
            Ok(()) => None,
            Err(error) if error.code().as_str() == "app.request_expired" => {
                self.answered.remove(id);
                self.expired.insert(id.clone());
                None
            }
            Err(error) => {
                self.answered.remove(id);
                Some(error)
            }
        }
    }

    fn answered(&self, id: &app::QuestionId) -> bool {
        self.answered.contains(id)
    }

    fn expired(&self, id: &app::QuestionId) -> bool {
        self.expired.contains(id)
    }

    fn retain(&mut self, questions: &[app::PendingQuestion]) {
        self.answered
            .retain(|id| questions.iter().any(|question| question.id() == id));
        self.expired
            .retain(|id| questions.iter().any(|question| question.id() == id));
    }
}

const QUESTION_FREE_TEXT_FIELD: &str = "answer";

fn question_custom_key(field: &str) -> String {
    format!("{field}.custom")
}

fn question_note_key(field: &str) -> String {
    format!("{field}.note")
}

fn question_options(field: &app::QuestionField) -> Vec<app::QuestionOption> {
    if field.field_type == "confirm" && field.options.is_empty() {
        return vec![
            app::QuestionOption::new("yes", ""),
            app::QuestionOption::new("no", ""),
        ];
    }
    field.options.clone()
}

fn question_option_label(option: &app::QuestionOption) -> String {
    if !option.label.trim().is_empty() {
        return option.label.clone();
    }
    match option.value.as_str() {
        "approve" => t!("agent.question.option.approve").into_owned(),
        "reject" => t!("agent.question.option.reject").into_owned(),
        "yes" => t!("agent.question.option.yes").into_owned(),
        "no" => t!("agent.question.option.no").into_owned(),
        other => other.to_owned(),
    }
}

#[derive(Clone)]
enum QuestionTextPiece {
    Text(String),
    Reference(InlineReferenceChip),
}

fn question_piece_character(text: &str, from_end: bool) -> InlineReferenceNeighbor {
    let character = if from_end {
        text.chars().next_back()
    } else {
        text.chars().next()
    };
    character.map_or(InlineReferenceNeighbor::Boundary, InlineReferenceNeighbor::Text)
}

struct QuestionResolvedText {
    plain: String,
    pieces: Vec<QuestionTextPiece>,
    has_chips: bool,
}

fn question_resolved_text(
    source: &str,
    snapshot: Option<&project_model::SemanticSnapshot>,
    scope: &app::SymbolScope,
) -> QuestionResolvedText {
    let mut plain = String::with_capacity(source.len());
    let mut pieces = Vec::new();
    let mut current_text = String::new();
    for segment in parse_inline_reference_segments(source) {
        match segment {
            InlineReferenceSegment::Text(text) => {
                plain.push_str(&text);
                current_text.push_str(&text);
            }
            InlineReferenceSegment::Reference(reference) => {
                let address = reference_source_address(&reference).unwrap_or(reference.as_str());
                match snapshot {
                    Some(snapshot) => {
                        let chip = resolve_inline_reference(&reference, snapshot, scope);
                        plain.push_str(chip.label());
                        if !current_text.is_empty() {
                            pieces.push(QuestionTextPiece::Text(std::mem::take(
                                &mut current_text,
                            )));
                        }
                        pieces.push(QuestionTextPiece::Reference(chip));
                    }
                    None => {
                        plain.push_str(address);
                        current_text.push_str(address);
                    }
                }
            }
        }
    }
    if !current_text.is_empty() {
        pieces.push(QuestionTextPiece::Text(current_text));
    }
    let has_chips = pieces
        .iter()
        .any(|piece| matches!(piece, QuestionTextPiece::Reference(_)));
    QuestionResolvedText {
        plain,
        pieces,
        has_chips,
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "Reference pieces keep their typography, colour, width, selection and element identity explicit."
)]
fn question_reference_pieces_row(
    id_prefix: &str,
    resolved: &QuestionResolvedText,
    role: TypographyRole,
    medium: bool,
    color: Hsla,
    size: Size,
    fill_width: bool,
    selection: Option<&ChatTextSelectionHandle>,
    cx: &App,
) -> AnyElement {
    let mut row = h_flex()
        .min_w_0()
        .flex_wrap()
        .items_center();
    if fill_width {
        row = row.w_full();
    }
    for (index, piece) in resolved.pieces.iter().enumerate() {
        match piece {
            QuestionTextPiece::Text(text) => {
                if medium {
                    row = row.child(
                        typography(div().min_w_0(), role, size, cx)
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(color)
                            .child(SharedString::from(text.clone())),
                    );
                } else {
                    row = row.child(
                        styled_plain_text(
                            ElementId::Name(format!("{id_prefix}-text-{index}").into()),
                            SharedString::from(text.clone()),
                            role,
                            color,
                            selection,
                            cx,
                        )
                        .fit_content(),
                    );
                }
            }
            QuestionTextPiece::Reference(chip) => {
                let identifier = format!("{id_prefix}-ref-{index}-{}", chip.address());
                let before = match index
                    .checked_sub(1)
                    .and_then(|previous| resolved.pieces.get(previous))
                {
                    None => InlineReferenceNeighbor::Boundary,
                    Some(QuestionTextPiece::Text(text)) => question_piece_character(text, true),
                    Some(QuestionTextPiece::Reference(_)) => InlineReferenceNeighbor::Reference,
                };
                let after = match resolved.pieces.get(index + 1) {
                    None => InlineReferenceNeighbor::Boundary,
                    Some(QuestionTextPiece::Text(text)) => question_piece_character(text, false),
                    Some(QuestionTextPiece::Reference(_)) => InlineReferenceNeighbor::Reference,
                };
                let chip_element = chip.clone().into_chip_element(
                    ElementId::Name(identifier.into()),
                    None,
                    true,
                );
                row = row.child(
                    div()
                        .flex_shrink_0()
                        .max_w_full()
                        .min_w_0()
                        .ml(inline_reference_leading_margin(before, cx))
                        .mr(inline_reference_trailing_margin(after, cx))
                        .child(chip_element),
                );
            }
        }
    }
    row.into_any_element()
}

#[expect(
    clippy::too_many_arguments,
    reason = "Resolved reference text keeps its typography, colour, selection, scope and context explicit."
)]
fn render_question_reference_text(
    id: ElementId,
    source: &str,
    role: TypographyRole,
    color: Hsla,
    selection: Option<&ChatTextSelectionHandle>,
    snapshot: Option<&project_model::SemanticSnapshot>,
    scope: &app::SymbolScope,
    cx: &App,
) -> AnyElement {
    let resolved = question_resolved_text(source, snapshot, scope);
    if !resolved.has_chips {
        return styled_plain_text(
            id,
            SharedString::from(resolved.plain),
            role,
            color,
            selection,
            cx,
        )
        .into_any_element();
    }
    let id_prefix = id.to_string();
    let size = cx.global::<AppTheme>().style.default_size;
    question_reference_pieces_row(
        &id_prefix,
        &resolved,
        role,
        false,
        color,
        size,
        true,
        selection,
        cx,
    )
}

fn render_question_reference_inline(
    id_prefix: &str,
    resolved: &QuestionResolvedText,
    role: TypographyRole,
    medium: bool,
    color: Hsla,
    size: Size,
    cx: &App,
) -> AnyElement {
    question_reference_pieces_row(
        id_prefix,
        resolved,
        role,
        medium,
        color,
        size,
        false,
        None,
        cx,
    )
}

fn is_multi_step_question(request: &app::QuestionRequest) -> bool {
    (2..=4).contains(&request.fields.len())
        && request.fields.iter().all(|field| {
            field
                .prompt
                .as_deref()
                .is_some_and(|prompt| !prompt.trim().is_empty())
        })
}

fn field_has_options(field: &app::QuestionField) -> bool {
    !question_options(field).is_empty()
        || matches!(field.field_type.as_str(), "radio" | "checkbox" | "confirm")
}

fn is_note_field(field: &app::QuestionField) -> bool {
    matches!(
        field.field_type.as_str(),
        "radio" | "checkbox" | "confirm" | "select" | "multiselect" | "multiSelect"
    )
}

fn field_is_multiline(field: &app::QuestionField) -> bool {
    matches!(
        field.field_type.as_str(),
        "" | "textarea" | "multiline" | "longtext" | "freeform"
    )
}

fn option_has_media(option: &app::QuestionOption) -> bool {
    option.media.is_some() || option.media_path.is_some() || option.media_missing
}

fn option_layout_is_image_first(options: &[app::QuestionOption]) -> bool {
    !options.is_empty() && options.iter().all(option_has_media)
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct QuestionFieldError {
    field: String,
    message: SharedString,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum QuestionChoice {
    Option(usize),
    Other,
}

struct QuestionGridWidth(Option<Pixels>);

#[derive(Clone, Copy, Debug, Default)]
struct PanelLayoutHeight(Option<Pixels>);

#[derive(Clone, Copy, Debug, Default)]
struct ComposerLayoutHeight(Option<Pixels>);

#[derive(Clone, Copy, Debug, Default)]
struct QuestionCardMetrics {
    content: Option<Pixels>,
    footer: Option<Pixels>,
    error: Option<Pixels>,
}

fn prepaint_height_recorder<T: 'static>(
    state: Entity<T>,
    panel: WeakEntity<AgentPanel>,
    get: fn(&T) -> Option<Pixels>,
    set: fn(&mut T, Pixels),
) -> impl FnOnce(Bounds<Pixels>, &mut Window, &mut App) + 'static {
    move |bounds, window, cx| {
        let height = bounds.size.height;
        if get(&state.read(cx)) == Some(height) {
            return;
        }
        let state = state.clone();
        window.defer(cx, move |_, cx| {
            state.update(cx, |state, _| set(state, height));
            if let Some(panel) = panel.upgrade() {
                panel.update(cx, |_, cx| cx.notify());
            }
        });
    }
}

fn question_scrollbar_gutter(theme: &AppTheme) -> Pixels {
    theme.style.space.field_label_gap
}

fn question_scrollbar_thumb(
    thumb: ScrollbarThumbStyle,
    width: Pixels,
    inset: Pixels,
    radius: Pixels,
) -> ScrollbarThumbStyle {
    thumb.width(width).inset(inset).radius(radius)
}

fn question_scrollbar(
    scroll: &ScrollHandle,
    id: ElementId,
    theme: &AppTheme,
) -> Scrollbar {
    let track_width = question_scrollbar_gutter(theme);
    let thumb_width = theme.style.space.field_detail_gap;
    let thumb_inset = theme.style.border.width;
    let thumb_radius = theme.style.radius.full;
    Scrollbar::vertical(scroll)
        .id(id)
        .mode(ScrollbarMode::Always)
        .styles(move |styles| {
            styles
                .track(move |track| track.width(track_width))
                .thumb(move |thumb| {
                    question_scrollbar_thumb(thumb, thumb_width, thumb_inset, thumb_radius)
                })
                .thumb_hover(move |thumb| {
                    question_scrollbar_thumb(thumb, thumb_width, thumb_inset, thumb_radius)
                })
                .thumb_active(move |thumb| {
                    question_scrollbar_thumb(thumb, thumb_width, thumb_inset, thumb_radius)
                })
        })
}

fn question_card_natural_height(
    theme: &AppTheme,
    metrics: QuestionCardMetrics,
    has_error: bool,
) -> Option<Pixels> {
    let error_height = if has_error {
        metrics.error
    } else {
        Some(Pixels::ZERO)
    };
    let (Some(content), Some(footer), Some(error)) =
        (metrics.content, metrics.footer, error_height)
    else {
        return None;
    };
    let children = if has_error { 3. } else { 2. };
    Some(
        content
            + footer
            + error
            + theme.style.border.width * 2.
            + theme.style.space.field_detail_gap * 2.
            + theme.style.space.field_detail_gap * (children - 1.)
            + MEASURED_HEIGHT_ROUNDING * children,
    )
}

const INTERACTIONS_DOCK_MAX_FRACTION: f32 = 0.70;
const MEASURED_HEIGHT_ROUNDING: Pixels = px(0.5);
const QUESTION_COMPACT_MEDIA_MAX_WIDTH: f32 = 420.;

type QuestionOptionBounds = Rc<RefCell<HashMap<String, Vec<Option<Bounds<Pixels>>>>>>;

#[derive(Clone, Debug, Default)]
struct QuestionDraft {
    values: HashMap<String, serde_json::Value>,
    error: Option<SharedString>,
    field_errors: HashMap<String, SharedString>,
    step: usize,
    focused_option: Option<usize>,
    hovered_option: Option<(String, usize)>,
    custom_selected: HashSet<String>,
    custom_cleared: HashSet<String>,
    notes_open: HashSet<String>,
    preview_expanded: Option<String>,
    scroll: ScrollHandle,
    pending_scroll: Option<(String, usize)>,
    option_bounds: QuestionOptionBounds,
}

impl QuestionDraft {
    fn is_multi(field: &app::QuestionField) -> bool {
        matches!(
            field.field_type.as_str(),
            "checkbox" | "multiselect" | "multiSelect"
        )
    }

    fn is_switch(field: &app::QuestionField) -> bool {
        matches!(field.field_type.as_str(), "switch" | "boolean" | "toggle")
    }

    fn is_number(field: &app::QuestionField) -> bool {
        matches!(field.field_type.as_str(), "number" | "inputNumber")
    }

    fn required_error() -> SharedString {
        SharedString::from(t!("agent.question.required_field").into_owned())
    }

    fn invalid_error() -> SharedString {
        SharedString::from(t!("agent.question.invalid").into_owned())
    }

    fn first_option_index(field: &app::QuestionField) -> Option<usize> {
        if field_has_options(field) || (field.allow_custom && field.field_type != "confirm") {
            Some(0)
        } else {
            None
        }
    }

    fn custom_allowed(field: &app::QuestionField) -> bool {
        field.allow_custom && field.field_type != "confirm"
    }

    fn selected_options(&self, field: &str) -> Vec<String> {
        match self.values.get(field) {
            Some(serde_json::Value::String(selected)) => vec![selected.clone()],
            Some(serde_json::Value::Array(items)) => items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_owned))
                .collect(),
            _ => Vec::new(),
        }
    }

    fn select(&mut self, field: &app::QuestionField, option: &str) {
        self.error = None;
        self.field_errors.remove(&field.field);
        if Self::is_multi(field) {
            let mut items = self.selected_options(&field.field);
            if let Some(index) = items.iter().position(|item| item == option) {
                items.remove(index);
            } else {
                items.push(option.to_owned());
            }
            self.values.insert(
                field.field.clone(),
                serde_json::Value::Array(
                    items.into_iter().map(serde_json::Value::String).collect(),
                ),
            );
        } else {
            self.custom_selected.remove(&field.field);
            self.custom_cleared.insert(field.field.clone());
            self.values.insert(
                field.field.clone(),
                serde_json::Value::String(option.to_owned()),
            );
        }
    }

    fn activate_custom(&mut self, field: &app::QuestionField) -> bool {
        self.error = None;
        self.field_errors.remove(&field.field);
        if Self::is_multi(field) {
            if self.custom_selected.contains(&field.field) {
                self.custom_selected.remove(&field.field);
                self.custom_cleared.insert(field.field.clone());
                false
            } else {
                self.custom_selected.insert(field.field.clone());
                self.custom_cleared.remove(&field.field);
                true
            }
        } else {
            self.values.remove(&field.field);
            self.custom_selected.insert(field.field.clone());
            self.custom_cleared.remove(&field.field);
            true
        }
    }

    fn custom_selected(&self, field: &app::QuestionField, text: &str) -> bool {
        Self::custom_allowed(field)
            && !self.custom_cleared.contains(&field.field)
            && (self.custom_selected.contains(&field.field) || !text.trim().is_empty())
    }

    fn set_switch(&mut self, field: &str, enabled: bool) {
        self.error = None;
        self.field_errors.remove(field);
        self.values
            .insert(field.to_owned(), serde_json::Value::Bool(enabled));
    }

    fn switch(&self, field: &str) -> bool {
        matches!(self.values.get(field), Some(serde_json::Value::Bool(true)))
    }

    fn reveal_note(&mut self, field: &str) {
        self.notes_open.insert(field.to_owned());
    }

    fn note_open(&self, field: &str) -> bool {
        self.notes_open.contains(field)
    }

    fn update_hovered(&mut self, field: &str, option: usize, hovered: bool) -> bool {
        if hovered {
            let next = Some((field.to_owned(), option));
            if self.hovered_option == next {
                return false;
            }
            self.hovered_option = next;
            true
        } else if self
            .hovered_option
            .as_ref()
            .is_some_and(|(hovered_field, hovered_option)| {
                hovered_field == field && *hovered_option == option
            })
        {
            self.hovered_option = None;
            true
        } else {
            false
        }
    }

    fn field_has_answer(
        &self,
        field: &app::QuestionField,
        text_values: &HashMap<String, String>,
    ) -> bool {
        if Self::is_switch(field) {
            return true;
        }
        if field_has_options(field) {
            let selected = self.selected_options(&field.field);
            let custom = Self::custom_allowed(field)
                && !self.custom_cleared.contains(&field.field)
                && text_values
                    .get(&question_custom_key(&field.field))
                    .is_some_and(|text| !text.trim().is_empty());
            return !selected.is_empty() || custom;
        }
        text_values
            .get(&field.field)
            .is_some_and(|text| !text.trim().is_empty())
    }

    fn build_answer(
        &self,
        request: &app::QuestionRequest,
        text_values: &HashMap<String, String>,
    ) -> Result<app::QuestionAnswer, Vec<QuestionFieldError>> {
        let mut values = serde_json::Map::new();
        let mut errors = Vec::new();
        if request.fields.is_empty() {
            let text = text_values
                .get(QUESTION_FREE_TEXT_FIELD)
                .map(|text| text.trim())
                .unwrap_or_default();
            if text.is_empty() {
                errors.push(QuestionFieldError {
                    field: QUESTION_FREE_TEXT_FIELD.to_owned(),
                    message: Self::required_error(),
                });
            } else {
                values.insert(
                    QUESTION_FREE_TEXT_FIELD.to_owned(),
                    serde_json::Value::String(text.to_owned()),
                );
            }
            return if errors.is_empty() {
                Ok(app::QuestionAnswer { values })
            } else {
                Err(errors)
            };
        }
        for field in &request.fields {
            if Self::is_switch(field) {
                values.insert(
                    field.field.clone(),
                    serde_json::Value::Bool(self.switch(&field.field)),
                );
                continue;
            }
            if field_has_options(field) {
                let options = question_options(field);
                let custom_key = question_custom_key(&field.field);
                let custom_text = text_values
                    .get(&custom_key)
                    .map(|text| text.trim())
                    .unwrap_or_default();
                let has_custom = Self::custom_allowed(field)
                    && !self.custom_cleared.contains(&field.field)
                    && !custom_text.is_empty();
                if Self::is_multi(field) {
                    let selected = self
                        .selected_options(&field.field)
                        .into_iter()
                        .filter(|value| options.iter().any(|option| option.value == *value))
                        .collect::<Vec<_>>();
                    if selected.is_empty() && !has_custom {
                        if field.required {
                            errors.push(QuestionFieldError {
                                field: field.field.clone(),
                                message: Self::required_error(),
                            });
                        }
                    } else {
                        if !selected.is_empty() {
                            values.insert(
                                field.field.clone(),
                                serde_json::Value::Array(
                                    selected.into_iter().map(serde_json::Value::String).collect(),
                                ),
                            );
                        }
                        if has_custom {
                            values.insert(
                                custom_key,
                                serde_json::Value::String(custom_text.to_owned()),
                            );
                        }
                    }
                } else if has_custom {
                    values.insert(
                        custom_key,
                        serde_json::Value::String(custom_text.to_owned()),
                    );
                } else {
                    let selected = self
                        .values
                        .get(&field.field)
                        .and_then(|value| value.as_str())
                        .map(str::to_owned);
                    if let Some(selected) = selected {
                        if options.iter().any(|option| option.value == selected) {
                            values.insert(
                                field.field.clone(),
                                serde_json::Value::String(selected),
                            );
                        } else {
                            errors.push(QuestionFieldError {
                                field: field.field.clone(),
                                message: Self::invalid_error(),
                            });
                        }
                    } else if field.required {
                        errors.push(QuestionFieldError {
                            field: field.field.clone(),
                            message: Self::required_error(),
                        });
                    }
                }
                if is_note_field(field) {
                    let note_key = question_note_key(&field.field);
                    if let Some(note) = text_values
                        .get(&note_key)
                        .map(|text| text.trim())
                        .filter(|text| !text.is_empty())
                    {
                        values.insert(note_key, serde_json::Value::String(note.to_owned()));
                    }
                }
                continue;
            }
            let raw = text_values
                .get(&field.field)
                .map(|text| text.trim())
                .unwrap_or_default();
            if raw.is_empty() {
                if field.required {
                    errors.push(QuestionFieldError {
                        field: field.field.clone(),
                        message: Self::required_error(),
                    });
                }
                continue;
            }
            if Self::is_number(field) {
                let Ok(number) = raw.parse::<f64>() else {
                    errors.push(QuestionFieldError {
                        field: field.field.clone(),
                        message: Self::invalid_error(),
                    });
                    continue;
                };
                let Some(number) = serde_json::Number::from_f64(number) else {
                    errors.push(QuestionFieldError {
                        field: field.field.clone(),
                        message: Self::invalid_error(),
                    });
                    continue;
                };
                values.insert(field.field.clone(), serde_json::Value::Number(number));
            } else {
                values.insert(
                    field.field.clone(),
                    serde_json::Value::String(raw.to_owned()),
                );
            }
        }
        if errors.is_empty() {
            Ok(app::QuestionAnswer { values })
        } else {
            Err(errors)
        }
    }

    #[cfg(test)]
    fn answer(
        &self,
        request: &app::QuestionRequest,
        text_values: &HashMap<String, String>,
    ) -> Result<app::QuestionAnswer, SharedString> {
        self.build_answer(request, text_values).map_err(|errors| {
            errors
                .into_iter()
                .next()
                .map(|error| error.message)
                .unwrap_or_else(Self::required_error)
        })
    }
}

#[derive(Clone)]
enum QuestionInput {
    Single(Entity<InputState>),
    Multi(Entity<TextareaState>),
}

fn read_question_text_values(
    inputs: &HashMap<String, QuestionInput>,
    cx: &App,
) -> HashMap<String, String> {
    inputs
        .iter()
        .map(|(field, input)| {
            let value = match input {
                QuestionInput::Single(state) => state.read(cx).value().to_string(),
                QuestionInput::Multi(state) => state.read(cx).value().to_string(),
            };
            (field.clone(), value)
        })
        .collect()
}

fn focus_question_input(
    inputs: &HashMap<String, QuestionInput>,
    key: &str,
    window: &mut Window,
    cx: &mut Context<AgentPanel>,
) {
    match inputs.get(key) {
        Some(QuestionInput::Single(state)) => {
            state.update(cx, |state, cx| state.focus(window, cx));
        }
        Some(QuestionInput::Multi(state)) => {
            state.update(cx, |state, cx| state.focus(window, cx));
        }
        None => {}
    }
}

fn clear_question_input(
    inputs: &HashMap<String, QuestionInput>,
    key: &str,
    window: &mut Window,
    cx: &mut Context<AgentPanel>,
) {
    if let Some(QuestionInput::Single(state)) = inputs.get(key) {
        state.update(cx, |state, cx| state.set_value("", window, cx));
    }
}

fn option_media_item(
    question_id_text: &str,
    field_name: &str,
    option: &app::QuestionOption,
) -> Option<MediaItem> {
    if option.media_missing {
        return None;
    }
    let path = option.media_path.as_deref()?.trim();
    if path.is_empty() {
        return None;
    }
    let id = ElementId::Name(
        format!("agent-question-media-{question_id_text}-{field_name}-{}", option.value).into(),
    );
    let source = WorkspacePath::parse(path).ok().map(MediaSource::ProjectFile)?;
    Some(MediaItem::new(
        id,
        question_option_label(option),
        AssetType::Image,
        source,
    ))
}

fn option_media_request(
    item: &MediaItem,
    image_first: bool,
    compact: bool,
    scale: f32,
    cx: &App,
) -> ThumbnailRequest {
    let theme = cx.global::<AppTheme>();
    let (width, height) = option_media_size_for(theme, image_first, compact);
    ThumbnailRequest::new(
        item.clone(),
        GeometrySize { width, height },
        scale,
        MediaFit::Cover,
        DecodeTier::Thumbnail,
    )
}

fn question_media_requests(panel: &AgentPanel, scale: f32, cx: &App) -> Vec<ThumbnailRequest> {
    let mut requests = Vec::new();
    for question in panel.visible_questions() {
        let id_text = question.id().to_string();
        for field in &question.request().fields {
            if !field_has_options(field) {
                continue;
            }
            let options = question_options(field);
            let image_first = option_layout_is_image_first(&options);
            for option in &options {
                if let Some(item) = option_media_item(&id_text, &field.field, option) {
                    requests.push(option_media_request(&item, image_first, false, scale, cx));
                }
            }
        }
    }
    requests
}

fn reveal_opacity(id: ElementId, window: &mut Window, cx: &mut App) -> f32 {
    if !window.is_window_active() {
        return 1.;
    }
    let policy = crate::motion::transition_policy(
        crate::motion::MotionDuration::Normal,
        crate::motion::MotionEasing::Enter,
        crate::motion::MotionChannel::Opacity,
        cx,
    );
    gpui_kit::base::motion::Presence::new(id, true)
        .transition(policy)
        .sample(window, cx)
        .progress
        .clamp(0., 1.)
}

fn question_reveal(
    id: impl Into<gpui_kit::base::motion::TransitionId>,
    visible: bool,
    channel: crate::motion::MotionChannel,
    window: &mut Window,
    cx: &mut App,
) -> f32 {
    if !window.is_window_active() {
        return if visible { 1. } else { 0. };
    }
    crate::motion::transition(
        id,
        if visible { 1.0_f32 } else { 0.0 },
        crate::motion::MotionDuration::Normal,
        if visible {
            crate::motion::MotionEasing::Enter
        } else {
            crate::motion::MotionEasing::Exit
        },
        channel,
        window,
        cx,
    )
    .clamp(0., 1.)
}

fn option_grid_columns(width: Option<Pixels>, window_compact: bool) -> u16 {
    if width.map_or(!window_compact, |width| {
        width >= px(QUESTION_GRID_MIN_WIDTH)
    }) {
        2
    } else {
        1
    }
}

const QUESTION_GRID_MIN_WIDTH: f32 = 300.;
const PREVIEW_CLIP_LINES: usize = 6;
const PREVIEW_CLIP_BYTES: usize = 320;

fn preview_needs_clip(preview: &str) -> bool {
    preview.len() > PREVIEW_CLIP_BYTES || preview.matches('\n').count() >= PREVIEW_CLIP_LINES
}

fn option_preview(options: &[app::QuestionOption], index: usize) -> Option<(usize, &str)> {
    options
        .get(index)
        .and_then(|option| option.preview.as_deref())
        .map(str::trim)
        .filter(|preview| !preview.is_empty())
        .map(|preview| (index, preview))
}

fn question_field_aria_label(field: &app::QuestionField) -> SharedString {
    if !field.title.trim().is_empty() {
        return SharedString::from(field.title.clone());
    }
    if let Some(prompt) = field
        .prompt
        .as_deref()
        .map(str::trim)
        .filter(|prompt| !prompt.is_empty())
    {
        return SharedString::from(prompt.to_owned());
    }
    SharedString::from(t!("agent.question.title").into_owned())
}

fn record_question_option_bounds(
    element: impl IntoElement,
    field: String,
    option_index: usize,
    bounds_map: QuestionOptionBounds,
) -> AnyElement {
    div()
        .w_full()
        .min_w_0()
        .on_prepaint(move |bounds, _, _| {
            let mut map = bounds_map.borrow_mut();
            let entries = map.entry(field).or_default();
            if entries.len() <= option_index {
                entries.resize(option_index + 1, None);
            }
            if entries[option_index] != Some(bounds) {
                entries[option_index] = Some(bounds);
            }
        })
        .child(element)
        .into_any_element()
}

fn snapshot_structured_question_request(zh: bool) -> app::QuestionRequest {
    let look_options = vec![
        app::QuestionOption {
            value: "rain_coat".to_owned(),
            label: if zh {
                "雨衣".to_owned()
            } else {
                "Rain coat".to_owned()
            },
            description: Some(if zh {
                "涂蜡帆布雨衣，雨珠在灯笼侧光下发亮。".to_owned()
            } else {
                "Oiled canvas rain coat with rain beads catching the lantern light."
                    .to_owned()
            }),
            recommended: true,
            preview: Some(if zh {
                "**推荐造型 · 雨衣**\n\n- 防水涂蜡帆布，肩线硬挺\n- 袖口与下摆挂有雨珠高光\n- 与雨夜灯笼侧光形成冷暖对比".to_owned()
            } else {
                "**Recommended look · Rain coat**\n\n- Oiled canvas with structured shoulders\n- Rain beads glint on the cuffs and hem\n- Cool canvas against warm lantern sidelight"
                    .to_owned()
            }),
            media: Some("@{linxiao/default}".to_owned()),
            media_path: Some("media/imports/linxiao-portrait.png".to_owned()),
            media_missing: false,
        },
        app::QuestionOption {
            value: "cyan_robe".to_owned(),
            label: if zh {
                "青色布衣".to_owned()
            } else {
                "Cyan linen robe".to_owned()
            },
            description: Some(if zh {
                "延续前几镜已经建立的青色布衣连续性。".to_owned()
            } else {
                "Keeps the cyan linen continuity established in the earlier shots.".to_owned()
            }),
            recommended: false,
            preview: None,
            media: None,
            media_path: None,
            media_missing: false,
        },
        app::QuestionOption {
            value: "dark_cloak".to_owned(),
            label: if zh {
                "深色斗篷".to_owned()
            } else {
                "Dark hooded cloak".to_owned()
            },
            description: Some(if zh {
                "更安静的雨夜轮廓，参考图尚未解析。".to_owned()
            } else {
                "A quieter silhouette for the storm; its reference image is unresolved."
                    .to_owned()
            }),
            recommended: false,
            preview: None,
            media: Some("@{shot01}".to_owned()),
            media_path: None,
            media_missing: true,
        },
    ];
    let detail_options = vec![
        app::QuestionOption::new(
            "lantern",
            if zh {
                "灯笼侧光"
            } else {
                "Lantern sidelight"
            },
        ),
        app::QuestionOption::new(
            "puddles",
            if zh {
                "积水倒影"
            } else {
                "Puddle reflections"
            },
        ),
        app::QuestionOption::new(
            "rain_on_sleeve",
            if zh {
                "袖口雨珠"
            } else {
                "Rain beads on sleeves"
            },
        ),
    ]
    .into_iter()
    .map(|mut option| {
        option.description = Some(if zh {
            format!("补充「{}」的雨夜细节。", option.label)
        } else {
            format!("Add {} to the rainy-night look.", option.label.to_lowercase())
        });
        option
    })
    .collect::<Vec<_>>();
    let look = app::QuestionField {
        field: "look".to_owned(),
        title: if zh {
            "造型".to_owned()
        } else {
            "Look".to_owned()
        },
        field_type: "radio".to_owned(),
        options: look_options,
        required: true,
        prompt: Some(if zh {
            "@{linxiao} 在雨夜分镜里穿哪一套造型？".to_owned()
        } else {
            "Which look should @{linxiao} wear in the rainy-night storyboard?".to_owned()
        }),
        allow_custom: true,
        placeholder: None,
    };
    let details = app::QuestionField {
        field: "details".to_owned(),
        title: if zh {
            "细节".to_owned()
        } else {
            "Details".to_owned()
        },
        field_type: "checkbox".to_owned(),
        options: detail_options,
        required: false,
        prompt: Some(if zh {
            "还要在分镜里补充哪些雨夜细节？".to_owned()
        } else {
            "Which rainy-night details should the storyboard include?".to_owned()
        }),
        allow_custom: true,
        placeholder: None,
    };
    app::QuestionRequest::new(
        app::RunId::new(),
        app::SessionHandle::for_snapshot(),
        if zh {
            "雨夜分镜方案确认"
        } else {
            "Confirm rainy-night storyboard plan"
        },
        if zh {
            "是否按当前方案生成三格分镜并写入 `nodes/shot.xml`？"
        } else {
            "Generate the three-panel storyboard and write it to `nodes/shot.xml` with the current plan?"
        },
    )
    .with_fields(vec![look, details])
}

fn question_error_caption(
    id: String,
    error: SharedString,
    selection: &ChatTextSelectionHandle,
    cx: &App,
) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    div()
        .min_w_0()
        .child(styled_plain_text(
            ElementId::Name(id.into()),
            error,
            TypographyRole::Caption,
            theme.colors.status.danger,
            Some(selection),
            cx,
        ))
        .into_any_element()
}

#[derive(Clone, Copy)]
enum QueueAction {
    Steer,
    Delete,
    Edit,
}

#[derive(Clone)]
enum QueueTarget {
    Local(u64),
    Runtime(String),
}

struct TranscriptViewportView {
    app_state: Entity<AppState>,
    transcript: Entity<TranscriptModel>,
    composer: Entity<Composer>,
    thumbnails: Entity<ThumbnailCache>,
    panel: WeakEntity<AgentPanel>,
    focus_handle: FocusHandle,
    selection: ChatTextSelectionHandle,
    last_image_state: Rc<Cell<(u64, u32, u64)>>,
    _subscriptions: Vec<Subscription>,
}

impl TranscriptViewportView {
    fn new(
        app_state: Entity<AppState>,
        transcript: Entity<TranscriptModel>,
        composer: Entity<Composer>,
        thumbnails: Entity<ThumbnailCache>,
        panel: WeakEntity<AgentPanel>,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        let selection = ChatTextSelectionHandle::new(focus_handle.clone());
        let mut subscriptions = Vec::new();
        subscriptions.push(cx.observe(&transcript, |_, _, cx| cx.notify()));
        subscriptions.push(cx.observe(&composer, |_, _, cx| cx.notify()));
        subscriptions.push(cx.observe(&thumbnails, |_, _, cx| cx.notify()));
        let scroller = transcript.read(cx).scroller().clone();
        subscriptions.push(cx.observe(&scroller, |_, _, cx| cx.notify()));
        Self {
            app_state,
            transcript,
            composer,
            thumbnails,
            panel,
            focus_handle,
            selection,
            last_image_state: Rc::new(Cell::new((u64::MAX, 0, 0))),
            _subscriptions: subscriptions,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct SurfaceKey {
    plugin_id: app::PluginId,
    surface_id: String,
    slot: app::AssistantSurfaceSlot,
    message_id: Option<String>,
}

impl SurfaceKey {
    fn token(&self) -> String {
        let base = format!(
            "{}-{}-{}",
            self.plugin_id.as_str(),
            self.surface_id,
            surface_slot_token(self.slot)
        );
        match &self.message_id {
            Some(message_id) => format!("{base}-{message_id}"),
            None => base,
        }
    }
}

#[derive(Clone, Default)]
struct SurfaceEntry {
    view: Option<app::AssistantSurfaceView>,
    inputs: HashMap<String, Entity<InputState>>,
    input_values: HashMap<String, String>,
    pending_input: Option<String>,
    error: Option<SharedString>,
    loading: bool,
}

fn surface_slot_token(slot: app::AssistantSurfaceSlot) -> &'static str {
    match slot {
        app::AssistantSurfaceSlot::SidebarPage => "sidebar",
        app::AssistantSurfaceSlot::ComposerAccessory => "composer",
        app::AssistantSurfaceSlot::MessageAction => "message",
    }
}

fn surface_key_for_descriptor(
    descriptor: &app::AssistantSurfaceDescriptor,
    message_id: Option<String>,
) -> Option<SurfaceKey> {
    let plugin_id = app::PluginId::parse(descriptor.plugin_id()).ok()?;
    Some(SurfaceKey {
        plugin_id,
        surface_id: descriptor.surface_id().to_owned(),
        slot: descriptor.slot(),
        message_id,
    })
}

fn surface_event_sink(panel: WeakEntity<AgentPanel>, key: SurfaceKey) -> plugin_ui::PluginUiEventSink {
    Rc::new(
        move |draft: plugin_ui::PluginUiEventDraft,
              window: &mut Window,
              cx: &mut App| {
            if let Some(panel) = panel.upgrade() {
                panel.update(cx, |panel, cx| {
                    panel.send_surface_event(key.clone(), draft, window, cx);
                });
            }
        },
    )
}

fn surface_event_json(revision: u64, draft: &plugin_ui::PluginUiEventDraft) -> String {
    let value = match &draft.value {
        app::UiEventValue::Null => serde_json::Value::Null,
        app::UiEventValue::Bool(value) => serde_json::Value::Bool(*value),
        app::UiEventValue::Text(value) => serde_json::Value::String(value.clone()),
    };
    let kind = match draft.kind {
        app::UiEventKind::Click => "click",
        app::UiEventKind::Commit => "commit",
    };
    serde_json::json!({
        "revision": revision,
        "id": draft.component.as_str(),
        "kind": kind,
        "value": value,
    })
    .to_string()
}

pub struct AgentPanel {
    app_state: Entity<AppState>,
    transcript: Entity<TranscriptModel>,
    viewport: Entity<TranscriptViewportView>,
    composer: Entity<Composer>,
    reference_details: Entity<ReferenceDetails>,
    reference_scope: app::SymbolScope,
    prefs: Entity<UiPreferences>,
    approvals: Vec<app::PendingApproval>,
    approval_answers: ApprovalAnswers,
    questions: Vec<app::PendingQuestion>,
    question_answers: QuestionAnswers,
    question_drafts: HashMap<app::QuestionId, QuestionDraft>,
    question_focuses: HashMap<app::QuestionId, FocusHandle>,
    default_selection: Option<app::ModelSelection>,
    session_model: Option<(String, String)>,
    session_thinking: Option<Option<app::ThinkingLevel>>,
    history: Entity<HistoryView>,
    history_open: bool,
    session_name_override: Option<(app::SessionFile, SharedString)>,
    session: Option<app::SessionHandle>,
    current_file: Option<app::SessionFile>,
    parent_file: Option<app::SessionFile>,
    run: Option<app::TaskHandle<app::AgentOutput>>,
    run_id: Option<app::RunId>,
    queue: app::AgentQueue,
    queue_recovering: bool,
    queue_busy: bool,
    queue_collapsed: bool,
    project_generation: u64,
    generation: u64,
    stop_generation: u64,
    finished_turn: bool,
    submit_serial: u64,
    opening: bool,
    error: Option<ChatError>,
    rewind: Option<RewindTarget>,
    activity: Option<RunActivity>,
    activity_ticker: u64,
    retry_task: Option<Task<()>>,
    diagnostics_task: Option<Task<()>>,
    models_generation: u64,
    mention_query_task: Option<Task<()>>,
    templates_generation: u64,
    templates_task: Option<Task<()>>,
    templates: Vec<app::TemplateEntry>,
    last_message: Option<LastMessage>,
    pending_prompts: VecDeque<QueuedPrompt>,
    deferred_prompts: VecDeque<QueuedPrompt>,
    next_local_id: u64,
    session_running: bool,
    stopping: bool,
    session_readonly: bool,
    plugin_session: app::PluginSessionView,
    plugin_audit: app::SessionPluginAuditSummary,
    plugin_audit_generation: u64,
    expanded_overlays: HashSet<String>,
    tool_rewrite_rewritten: HashSet<String>,
    sidebar_surfaces: Vec<app::AssistantSurfaceDescriptor>,
    composer_surfaces: Vec<app::AssistantSurfaceDescriptor>,
    message_surfaces: Vec<app::AssistantSurfaceDescriptor>,
    surface_entries: HashMap<SurfaceKey, SurfaceEntry>,
    surface_generation: u64,
    open_sidebar_surface: Option<SurfaceKey>,
    open_message_surface: Option<SurfaceKey>,
    self_weak: WeakEntity<AgentPanel>,
    pending_send_serial: Option<u64>,
    pending_send_cancel: Option<app::CancellationToken>,
    pending_send_task: Option<Task<()>>,
    send_delay_task: Option<Task<()>>,
    window_handle: AnyWindowHandle,
    _subscriptions: Vec<Subscription>,
}

impl AgentPanel {
    pub fn new(
        app_state: Entity<AppState>,
        prefs: Entity<UiPreferences>,
        counters: std::sync::Arc<WorkloadCounters>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let transcript = cx.new(|cx| TranscriptModel::new(counters, cx));
        let composer = cx.new(|cx| Composer::new(window, cx));
        let approval_policy = prefs.read(cx).agent_approval_policy();
        composer.update(cx, |composer, cx| {
            composer.set_app_state(app_state.clone());
            composer.set_approval_policy(approval_policy, cx);
        });
        let reference_details = cx.new(|cx| ReferenceDetails::new(app_state.clone(), cx));
        let handle = app_state.read(cx).handle().clone();
        let commands = handle.assistant_commands();
        composer.update(cx, |composer, cx| composer.set_plugin_commands(commands, cx));
        let thumbnails = cx.new(|cx| ThumbnailCache::new(handle, MESSAGE_IMAGE_CACHE_BYTES, cx));
        let approvals = app_state.read(cx).approvals().to_vec();
        let questions = app_state.read(cx).questions().to_vec();
        let window_handle = window.window_handle();
        let history_panel = cx.weak_entity();
        let viewport_panel = cx.weak_entity();
        let self_weak = cx.weak_entity();
        let viewport = cx.new(|cx| {
            TranscriptViewportView::new(
                app_state.clone(),
                transcript.clone(),
                composer.clone(),
                thumbnails.clone(),
                viewport_panel,
                cx,
            )
        });
        let history = cx.new(|cx| HistoryView::new(app_state.clone(), history_panel, window, cx));
        let panel_context = Rc::new(KeyBindingContextPredicate::Identifier("AgentPanel".into()));
        match KeyBinding::load(
            "secondary-shift-n",
            Box::new(NewChat),
            Some(panel_context),
            false,
            None,
            cx,
        ) {
            Ok(binding) => cx.bind_keys([binding]),
            Err(error) => {
                logging::warn!(reason = ?error, "agent panel key binding rejected");
            }
        }
        let reference_scope = app_state.read(cx).active_canvas_scope();
        transcript.update(cx, |model, _| {
            model.set_reference_scope(reference_scope.clone());
        });
        let mut panel = Self {
            app_state: app_state.clone(),
            transcript,
            viewport,
            composer: composer.clone(),
            reference_details,
            reference_scope,
            prefs,
            approvals,
            approval_answers: ApprovalAnswers::default(),
            questions,
            question_answers: QuestionAnswers::default(),
            question_drafts: HashMap::new(),
            question_focuses: HashMap::new(),
            default_selection: None,
            session_model: None,
            session_thinking: None,
            history,
            history_open: false,
            session_name_override: None,
            session: None,
            current_file: None,
            parent_file: None,
            run: None,
            run_id: None,
            queue: app::AgentQueue::default(),
            queue_recovering: false,
            queue_busy: false,
            queue_collapsed: false,
            project_generation: 0,
            generation: 0,
            stop_generation: 0,
            finished_turn: false,
            submit_serial: 0,
            opening: false,
            error: None,
            rewind: None,
            activity: None,
            activity_ticker: 0,
            retry_task: None,
            diagnostics_task: None,
            models_generation: 0,
            mention_query_task: None,
            templates_generation: 0,
            templates_task: None,
            templates: Vec::new(),
            last_message: None,
            pending_prompts: VecDeque::new(),
            deferred_prompts: VecDeque::new(),
            next_local_id: 1,
            session_running: false,
            stopping: false,
            session_readonly: false,
            plugin_session: app::PluginSessionView::default(),
            plugin_audit: app::SessionPluginAuditSummary::default(),
            plugin_audit_generation: 0,
            expanded_overlays: HashSet::new(),
            tool_rewrite_rewritten: HashSet::new(),
            sidebar_surfaces: Vec::new(),
            composer_surfaces: Vec::new(),
            message_surfaces: Vec::new(),
            surface_entries: HashMap::new(),
            surface_generation: 0,
            open_sidebar_surface: None,
            open_message_surface: None,
            self_weak,
            pending_send_serial: None,
            pending_send_cancel: None,
            pending_send_task: None,
            send_delay_task: None,
            window_handle,
            _subscriptions: Vec::new(),
        };
        for question in panel.questions.clone() {
            panel
                .question_focuses
                .insert(question.id().clone(), cx.focus_handle());
            panel
                .question_drafts
                .entry(question.id().clone())
                .or_default();
        }
        let thumbnail_subscription = cx.observe(&thumbnails, |_, _, cx| cx.notify());
        panel._subscriptions.push(thumbnail_subscription);
        let state_subscription =
            cx.subscribe(
                &app_state,
                |this, _, event: &AppStateEvent, cx| match event {
                    AppStateEvent::ProjectChanged => {
                        this.project_generation = this.project_generation.wrapping_add(1);
                        this.history_open = false;
                        this.history.update(cx, |history, cx| history.reset(cx));
                        this.session = None;
                        this.parent_file = None;
                        this.current_file = this
                            .app_state
                            .update(cx, |state, _| state.take_pending_agent_session())
                            .or_else(|| migration_session_file(&this.app_state, cx));
                        this.run = None;
                        this.run_id = None;
                        this.queue = app::AgentQueue::default();
                        this.queue_recovering = false;
                        this.queue_busy = false;
                        this.queue_collapsed = false;
                        this.opening = false;
                        this.session_running = false;
                        this.stopping = false;
                        this.session_readonly = false;
                        this.plugin_session = app::PluginSessionView::default();
                        this.reset_plugin_assistant_state(cx);
                        if let Some(cancel) = this.pending_send_cancel.take() {
                            cancel.cancel();
                        }
                        this.pending_send_serial = None;
                        this.pending_send_task = None;
                        this.send_delay_task = None;
                        this.deferred_prompts.append(&mut this.pending_prompts);
                        this.last_message = None;
                        this.error = None;
                        this.rewind = None;
                        this.clear_activity();
                        this.retry_task = None;
                        this.diagnostics_task = None;
                        this.templates.clear();
                        this.refresh_approvals(cx);
                        this.refresh_questions(cx);
                        this.refresh_plugin_commands(cx);
                        this.composer.update(cx, |composer, cx| {
                            composer.set_templates(Vec::new(), cx);
                            composer.set_skills(Vec::new(), cx);
                            composer.set_stopping(false, cx);
                            composer.set_plugin_processing(false, cx);
                            composer.clear_pending_mentions(cx);
                        });
                        this.open_session(cx);
                        this.load_templates(cx);
                        this.load_skills(cx);
                    }
                    AppStateEvent::SnapshotReplaced => {
                        this.refresh_approvals(cx);
                        this.refresh_questions(cx);
                        this.refresh_plugin_commands(cx);
                        this.open_session(cx);
                        this.load_templates(cx);
                        this.load_skills(cx);
                        if this.history_open {
                            this.history.update(cx, |history, cx| history.refresh(cx));
                        }
                    }
                    AppStateEvent::SessionOpenRequested => {
                        if this.app_state.read(cx).project().is_none() {
                            return;
                        }
                        let file = this
                            .app_state
                            .update(cx, |state, _| state.take_pending_agent_session());
                        if let Some(file) = file {
                            this.current_file = Some(file.clone());
                            this.open_target(SessionTarget::Requested(file), cx);
                        }
                    }
                    AppStateEvent::PendingInteractionsUpdated => {
                        this.refresh_approvals(cx);
                        this.refresh_questions(cx);
                        cx.notify();
                    }
                    AppStateEvent::SettingsChanged => {
                        this.load_models(cx);
                        this.refresh_assistant_surfaces(cx);
                    }
                    AppStateEvent::PluginActivityChanged { .. } => {
                        this.refresh_assistant_surfaces(cx);
                    }
                    AppStateEvent::PluginsChanged
                    | AppStateEvent::PluginSettingsChanged { .. } => {
                        this.refresh_plugin_commands(cx);
                        this.refresh_plugin_audit(cx);
                        this.refresh_assistant_surfaces(cx);
                        let replace_all = this.plugin_session.replace_all.clone();
                        if let Some(participant) = replace_all {
                            let active = plugin_replace_all_active(
                                this.app_state.read(cx).handle(),
                                &participant,
                            );
                            if !active {
                                this.plugin_session.replace_all = None;
                                cx.notify();
                            }
                        }
                    }
                    AppStateEvent::ProjectsListChanged
                    | AppStateEvent::DocumentChanged
                    | AppStateEvent::TasksUpdated
                    | AppStateEvent::ExternalChange { .. }
                    | AppStateEvent::CapabilitiesChanged
                    | AppStateEvent::LocalModelsChanged
                    | AppStateEvent::RepositoryChanged
                    | AppStateEvent::TrashChanged
                    | AppStateEvent::PluginNodeStatusChanged { .. }
                    | AppStateEvent::UpdateChanged
                    | AppStateEvent::OpenGenerationNode => {}
                },
            );
        panel._subscriptions.push(state_subscription);
        let composer_subscription = cx.subscribe_in(
            &composer,
            window,
            |this, _, event: &ComposerEvent, window, cx| match event {
                ComposerEvent::Send {
                    text,
                    mentions,
                    selection,
                    default_thinking_level,
                } => {
                    let selection = selection.clone().or_else(|| {
                        this.default_selection.clone().map(|mut selection| {
                            selection.thinking_level = *default_thinking_level;
                            selection
                        })
                    });
                    this.send(text.to_string(), mentions.clone(), selection, cx);
                }
                ComposerEvent::ModelChanged { selection } => {
                    this.session_model = None;
                    this.session_thinking = None;
                    let selection = selection.clone();
                    this.prefs.update(cx, |prefs, cx| {
                        prefs.set_agent_model(selection, cx);
                    });
                }
                ComposerEvent::ThinkingLevelChanged { model_key, level } => {
                    this.session_thinking = None;
                    if model_key == AGENT_DEFAULT_MODEL_KEY
                        && let Some(selection) = this.default_selection.as_mut()
                    {
                        selection.thinking_level = *level;
                    }
                    let model_key = model_key.clone();
                    let level = *level;
                    this.prefs.update(cx, |prefs, cx| {
                        prefs.set_agent_thinking_level(model_key, level, cx);
                    });
                }
                ComposerEvent::ApprovalPolicyChanged(policy) => {
                    let policy = *policy;
                    if let Some(session) = this.session.clone() {
                        let handle = this.app_state.read(cx).handle().clone();
                        if let Err(error) =
                            handle.set_agent_session_approval_policy(&session, policy)
                        {
                            this.report_error(error, cx);
                        }
                    }
                    this.prefs.update(cx, |prefs, cx| {
                        prefs.set_agent_approval_policy(policy, cx);
                    });
                }
                ComposerEvent::ContextLimitChanged(limit) => {
                    this.set_session_context_limit(*limit, cx);
                }
                ComposerEvent::Compact => this.compact_session(cx),
                ComposerEvent::Stop => this.stop(cx),
                ComposerEvent::RunPluginCommand {
                    short_name,
                    name,
                    args,
                } => {
                    this.run_plugin_command(
                        short_name.clone(),
                        name.clone(),
                        args.clone(),
                        cx,
                    );
                }
                ComposerEvent::CancelPluginProcessing => {
                    this.cancel_pending_send(window, cx);
                }
                ComposerEvent::PreviewTemplate { id } => {
                    let mention = app::AgentMention {
                        id: format!("preview-{id}"),
                        label: format!("template:{id}"),
                        source: app::MentionSource::Template {
                            id: id.clone(),
                            template_kind: String::new(),
                        },
                        data_type: "STRING".to_owned(),
                        value: serde_json::Value::Null,
                    };
                    this.locate_mention(mention, cx);
                }
                ComposerEvent::QueryMentions {
                    request_id,
                    scope,
                    text,
                } => {
                    this.query_mentions(*request_id, scope.clone(), text.clone(), cx);
                }
                ComposerEvent::ReferenceActivated(source) => {
                    this.open_reference_details(source.clone(), window, cx);
                }
                ComposerEvent::ReferenceJumpRequested(source) => {
                    this.jump_from_chip(source.clone(), window, cx);
                }
            },
        );
        panel._subscriptions.push(composer_subscription);
        let details_subscription = cx.subscribe_in(
            &panel.reference_details,
            window,
            |panel, _, event: &ReferenceDetailsEvent, window, cx| match event {
                ReferenceDetailsEvent::Jump { source } => {
                    panel.jump_from_details(source.clone(), window, cx);
                }
                ReferenceDetailsEvent::Edit {
                    source,
                    replacement,
                } => {
                    panel.edit_reference(source.clone(), replacement.clone(), window, cx);
                }
                ReferenceDetailsEvent::Dismissed {
                    source,
                    restore_focus: true,
                } => {
                    panel.restore_reference_focus(source.clone(), window, cx);
                    panel.clear_tracked_reference(cx);
                }
                ReferenceDetailsEvent::Dismissed {
                    restore_focus: false,
                    ..
                } => {
                    panel.clear_tracked_reference(cx);
                }
                ReferenceDetailsEvent::AnchorLost { source } => {
                    panel.restore_reference_focus_without_reveal(source.clone(), window, cx);
                    panel.clear_tracked_reference(cx);
                }
            },
        );
        panel._subscriptions.push(details_subscription);
        let transcript_subscription = cx.subscribe(
            &panel.transcript,
            |_, _, event: &TranscriptEvent, cx| match event {
                TranscriptEvent::HeaderChanged => cx.notify(),
            },
        );
        panel._subscriptions.push(transcript_subscription);
        let history_subscription = cx.observe(&panel.history, |panel, _, cx| {
            if !panel.history_open {
                cx.notify();
            }
        });
        panel._subscriptions.push(history_subscription);
        let activation_subscription = cx.observe_window_activation(window, |panel, window, cx| {
            if !window.is_window_active() {
                panel
                    .transcript
                    .update(cx, |model, cx| model.clear_entrances(cx));
            }
            cx.notify();
        });
        panel._subscriptions.push(activation_subscription);
        let app_observation = cx.observe(&panel.app_state, |panel, _, cx| {
            let (version, scope) = {
                let state = panel.app_state.read(cx);
                (
                    state.semantic_snapshot_version(),
                    state.active_canvas_scope(),
                )
            };
            let mut changed = false;
            let transcript_version = panel.transcript.read(cx).semantic_snapshot_version();
            if transcript_version != version {
                let semantic = panel.app_state.read(cx).semantic_snapshot().cloned();
                panel.transcript.update(cx, |model, cx| {
                    model.set_semantic_snapshot(semantic.clone(), cx);
                });
                panel.composer.update(cx, |composer, cx| {
                    composer.set_semantic_snapshot(semantic, cx);
                });
                changed = true;
            }
            if panel.reference_scope != scope {
                panel.reference_scope = scope.clone();
                panel.transcript.update(cx, |model, _| {
                    model.set_reference_scope(scope.clone());
                });
                panel
                    .composer
                    .update(cx, |composer, cx| composer.refresh_references(cx));
                panel
                    .reference_details
                    .update(cx, |details, cx| details.set_scope(scope, cx));
                panel.viewport.update(cx, |_, cx| cx.notify());
                changed = true;
            }
            if changed {
                cx.notify();
            }
        });
        panel._subscriptions.push(app_observation);
        let current_file = app_state
            .update(cx, |state, _| state.take_pending_agent_session())
            .or_else(|| migration_session_file(&app_state, cx));
        panel.current_file = current_file;
        panel.open_session(cx);
        panel.load_models(cx);
        panel.load_templates(cx);
        panel.load_skills(cx);
        panel
    }

    fn load_models(&mut self, cx: &mut Context<Self>) {
        self.models_generation = self.models_generation.wrapping_add(1);
        let models_generation = self.models_generation;
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            let choices = handle.text_model_choices().await;
            if let Err(error) = this.update(cx, |panel, cx| {
                if panel.models_generation != models_generation {
                    return;
                }
                match choices {
                    Ok(choices) => {
                        panel.default_selection =
                            choices.first().map(|choice| choice.selection().clone());
                        let models = composer_models(choices);
                        let preferred = panel
                            .session_model
                            .clone()
                            .or_else(|| preferred_agent_model(panel.prefs.read(cx)));
                        let efforts = panel.prefs.read(cx).agent_thinking_levels().clone();
                        let session_model = panel.session_model.clone();
                        let session_thinking = panel.session_thinking;
                        panel.composer.update(cx, |composer, cx| {
                            composer.set_models(
                                models,
                                preferred.as_ref().map(|(provider_id, model_id)| {
                                    (provider_id.as_str(), model_id.as_str())
                                }),
                                &efforts,
                                cx,
                            );
                            if session_model.is_some() || session_thinking.is_some() {
                                composer.apply_session_selection(
                                    session_model
                                        .as_ref()
                                        .map(|(provider_id, _)| provider_id.as_str()),
                                    session_model
                                        .as_ref()
                                        .map(|(_, model_id)| model_id.as_str()),
                                    session_thinking,
                                    cx,
                                );
                            }
                        });
                    }
                    Err(error) => ErrorCenter::report("agent.models", error, cx),
                }
            }) {
                logging::warn!(reason = ?error, "agent panel released before model choices");
            }
        })
        .detach();
    }

    fn restore_composer_selection(&mut self, cx: &mut Context<Self>) {
        if self.session_model.is_none() && self.session_thinking.is_none() {
            let preferred = preferred_agent_model(self.prefs.read(cx));
            let efforts = self.prefs.read(cx).agent_thinking_levels().clone();
            self.composer.update(cx, |composer, cx| {
                composer.apply_preferred_selection(
                    preferred
                        .as_ref()
                        .map(|(provider_id, model_id)| (provider_id.as_str(), model_id.as_str())),
                    &efforts,
                    cx,
                );
            });
            return;
        }
        let preferred = self
            .session_model
            .clone()
            .or_else(|| preferred_agent_model(self.prefs.read(cx)));
        let thinking = self.session_thinking.unwrap_or_else(|| {
            preferred
                .as_ref()
                .and_then(|(provider_id, model_id)| {
                    self.prefs
                        .read(cx)
                        .agent_thinking_level(&agent_model_key(provider_id, model_id))
                })
                .unwrap_or(None)
        });
        self.composer.update(cx, |composer, cx| {
            composer.apply_session_selection(
                preferred
                    .as_ref()
                    .map(|(provider_id, _)| provider_id.as_str()),
                preferred.as_ref().map(|(_, model_id)| model_id.as_str()),
                Some(thinking),
                cx,
            );
        });
    }

    fn open_session(&mut self, cx: &mut Context<Self>) {
        self.open_target(SessionTarget::Current, cx);
    }

    fn open_new_session(&mut self, cx: &mut Context<Self>) {
        self.open_target(SessionTarget::New, cx);
    }

    fn current_session_id(&self) -> Option<String> {
        self.session
            .as_ref()
            .map(|session| session.session_id().as_str().to_owned())
    }

    fn reset_plugin_assistant_state(&mut self, cx: &mut Context<Self>) {
        self.plugin_audit = app::SessionPluginAuditSummary::default();
        self.plugin_audit_generation = self.plugin_audit_generation.wrapping_add(1);
        self.expanded_overlays.clear();
        self.tool_rewrite_rewritten.clear();
        self.sidebar_surfaces.clear();
        self.composer_surfaces.clear();
        self.message_surfaces.clear();
        self.surface_entries.clear();
        self.surface_generation = self.surface_generation.wrapping_add(1);
        self.open_sidebar_surface = None;
        self.open_message_surface = None;
        self.composer.update(cx, |composer, cx| {
            composer.set_assistant_accessories(Vec::new(), cx);
        });
        self.viewport.update(cx, |_, cx| cx.notify());
    }

    fn refresh_plugin_audit(&mut self, cx: &mut Context<Self>) {
        self.plugin_audit_generation = self.plugin_audit_generation.wrapping_add(1);
        let generation = self.plugin_audit_generation;
        let Some(session_id) = self.current_session_id() else {
            self.plugin_audit = app::SessionPluginAuditSummary::default();
            cx.notify();
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        let task_session = session_id.clone();
        cx.spawn(async move |this, cx| {
            let summary = cx
                .background_spawn(async move {
                    handle.session_plugin_audit_summary(&task_session)
                })
                .await;
            let valid_overlays = summary
                .overlays
                .iter()
                .map(overlay_disclosure_key)
                .collect::<HashSet<_>>();
            if let Err(error) = this.update(cx, move |panel, cx| {
                if panel.plugin_audit_generation != generation
                    || panel.current_session_id().as_deref() != Some(session_id.as_str())
                {
                    return;
                }
                panel.plugin_audit = summary;
                panel
                    .expanded_overlays
                    .retain(|key| valid_overlays.contains(key));
                panel.viewport.update(cx, |_, cx| cx.notify());
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "agent panel released before plugin audit summary");
            }
        })
        .detach();
    }

    fn refresh_assistant_surfaces(&mut self, cx: &mut Context<Self>) {
        self.surface_generation = self.surface_generation.wrapping_add(1);
        let handle = self.app_state.read(cx).handle().clone();
        let scope = app::RunScope::Main;
        self.sidebar_surfaces =
            handle.assistant_surfaces(app::AssistantSurfaceSlot::SidebarPage, Some(scope));
        self.composer_surfaces =
            handle.assistant_surfaces(app::AssistantSurfaceSlot::ComposerAccessory, Some(scope));
        self.message_surfaces =
            handle.assistant_surfaces(app::AssistantSurfaceSlot::MessageAction, Some(scope));
        if self.open_sidebar_surface.as_ref().is_some_and(|key| {
            !self
                .sidebar_surfaces
                .iter()
                .any(|descriptor| surface_descriptor_matches_key(descriptor, key))
        }) {
            self.open_sidebar_surface = None;
        }
        if self.open_message_surface.as_ref().is_some_and(|key| {
            !self
                .message_surfaces
                .iter()
                .any(|descriptor| surface_descriptor_matches_key(descriptor, key))
        }) {
            let removed = self.open_message_surface.take();
            if let Some(key) = removed {
                self.surface_entries.remove(&key);
            }
        }
        let open_message = self.open_message_surface.clone();
        let sidebar = self.sidebar_surfaces.clone();
        let composer = self.composer_surfaces.clone();
        self.surface_entries.retain(|key, _| match key.slot {
            app::AssistantSurfaceSlot::SidebarPage => {
                sidebar.iter().any(|descriptor| surface_descriptor_matches_key(descriptor, key))
            }
            app::AssistantSurfaceSlot::ComposerAccessory => composer
                .iter()
                .any(|descriptor| surface_descriptor_matches_key(descriptor, key)),
            app::AssistantSurfaceSlot::MessageAction => open_message.as_ref() == Some(key),
        });
        self.sync_composer_surfaces(cx);
        let mut requested = HashSet::new();
        let keys = self
            .sidebar_surfaces
            .iter()
            .chain(self.composer_surfaces.iter())
            .filter_map(|descriptor| surface_key_for_descriptor(descriptor, None))
            .collect::<Vec<_>>();
        for key in keys {
            if requested.insert(key.clone()) {
                self.request_surface_render(key, cx);
            }
        }
        if let Some(key) = open_message
            && requested.insert(key.clone())
        {
            self.request_surface_render(key, cx);
        }
        self.viewport.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    fn surface_needs_render(&self, key: &SurfaceKey) -> bool {
        match self.surface_entries.get(key) {
            None => true,
            Some(entry) => {
                entry.error.is_some()
                    || (!entry.loading
                        && entry
                            .view
                            .as_ref()
                            .is_none_or(|view| view.tree().is_none()))
            }
        }
    }

    fn request_surface_render(&mut self, key: SurfaceKey, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        let generation = self.surface_generation;
        let window_handle = self.window_handle;
        let session_id = self.current_session_id();
        let locale = rust_i18n::locale().to_string();
        let is_accessory = key.slot == app::AssistantSurfaceSlot::ComposerAccessory;
        {
            let entry = self.surface_entries.entry(key.clone()).or_default();
            entry.loading = true;
            entry.error = None;
            entry.pending_input = None;
        }
        let request = app::SurfaceRequest {
            surface_id: key.surface_id.clone(),
            slot: key.slot,
            session_id,
            message_id: key.message_id.clone(),
            scope: Some(app::RunScope::Main),
            locale,
        };
        cx.notify();
        let plugin_id = key.plugin_id.as_str().to_owned();
        let task_key = key;
        cx.spawn(async move |this, cx| {
            let result = handle
                .render_assistant_surface(plugin_id, request, app::CancellationToken::new())
                .await;
            if let Err(error) = window_handle.update(cx, move |_, window, cx| {
                if let Err(update_error) = this.update(cx, move |panel, cx| {
                    if panel.surface_generation == generation {
                        panel.apply_surface_result(task_key, result, window, cx);
                    }
                }) {
                    logging::warn!(
                        reason = ?update_error,
                        "agent panel released before assistant surface rendered"
                    );
                }
            }) {
                logging::warn!(reason = ?error, "agent panel window unavailable for assistant surface");
            }
        })
        .detach();
        if is_accessory {
            self.sync_composer_surfaces(cx);
        }
    }

    fn apply_surface_result(
        &mut self,
        key: SurfaceKey,
        result: Result<app::AssistantSurfaceView, app::AppError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut entry = self.surface_entries.remove(&key).unwrap_or_default();
        entry.loading = false;
        match result {
            Ok(view) => {
                entry.error = None;
                if let Some(tree) = view.tree() {
                    self.sync_surface_inputs(&key, tree, &mut entry, window, cx);
                }
                entry.pending_input = None;
                entry.view = Some(view);
            }
            Err(error) => {
                entry.pending_input = None;
                entry.error = Some(SharedString::from(localize_error(&error).message));
            }
        }
        self.surface_entries.insert(key, entry);
        self.sync_composer_surfaces(cx);
        cx.notify();
    }

    fn sync_surface_inputs(
        &mut self,
        key: &SurfaceKey,
        tree: &app::UiTree,
        entry: &mut SurfaceEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let entries = plugin_ui::collect_text_inputs(tree);
        let ids = entries
            .iter()
            .map(|(id, _, _)| id.as_str().to_owned())
            .collect::<HashSet<_>>();
        entry.inputs.retain(|id, _| ids.contains(id));
        entry.input_values.retain(|id, _| ids.contains(id));
        for (id, value, _disabled) in entries {
            let component = id.clone();
            let id_key = id.as_str().to_owned();
            let tree_value = value.to_owned();
            entry.input_values.insert(id_key.clone(), tree_value.clone());
            if let Some(input) = entry.inputs.get(&id_key).cloned() {
                let focused = input.read(cx).focus_handle(cx).is_focused(window);
                let committed = entry.pending_input.as_deref() == Some(id_key.as_str());
                if (committed || !focused)
                    && input.read(cx).value().as_ref() != tree_value.as_str()
                {
                    input.update(cx, |state, cx| {
                        state.set_value(tree_value.clone(), window, cx);
                    });
                }
                continue;
            }
            let initial = SharedString::from(tree_value);
            let input = cx.new(|cx| InputState::new(window, cx).default_value(initial));
            let surface_key = key.clone();
            let subscription = cx.subscribe_in(
                &input,
                window,
                move |panel: &mut AgentPanel,
                      _: &Entity<InputState>,
                      event: &InputEvent,
                      window: &mut Window,
                      cx: &mut Context<AgentPanel>| {
                    match event {
                        InputEvent::PressEnter { .. } | InputEvent::Blur => {
                            panel.commit_surface_input(
                                surface_key.clone(),
                                component.clone(),
                                window,
                                cx,
                            );
                        }
                        InputEvent::Change | InputEvent::Focus => {}
                    }
                    cx.notify();
                },
            );
            self._subscriptions.push(subscription);
            entry.inputs.insert(id_key, input);
        }
    }

    fn send_surface_event(
        &mut self,
        key: SurfaceKey,
        draft: plugin_ui::PluginUiEventDraft,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self.surface_entries.get(&key) else {
            return;
        };
        let Some(view) = entry.view.as_ref() else {
            return;
        };
        if entry.loading || view.busy() {
            return;
        }
        let revision = view.revision();
        let event_json = surface_event_json(revision, &draft);
        let pending_input = (draft.kind == app::UiEventKind::Commit)
            .then(|| draft.component.as_str().to_owned());
        let handle = self.app_state.read(cx).handle().clone();
        let generation = self.surface_generation;
        let window_handle = self.window_handle;
        let plugin_id = key.plugin_id.as_str().to_owned();
        let surface_id = key.surface_id.clone();
        let is_accessory = key.slot == app::AssistantSurfaceSlot::ComposerAccessory;
        let task_key = key.clone();
        if let Some(entry) = self.surface_entries.get_mut(&key) {
            entry.loading = true;
            entry.error = None;
            entry.pending_input = pending_input;
        }
        if is_accessory {
            self.sync_composer_surfaces(cx);
        }
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = handle
                .send_assistant_surface_event(
                    plugin_id,
                    surface_id,
                    revision,
                    event_json,
                    app::CancellationToken::new(),
                )
                .await;
            if let Err(error) = window_handle.update(cx, move |_, window, cx| {
                if let Err(update_error) = this.update(cx, move |panel, cx| {
                    if panel.surface_generation == generation {
                        panel.apply_surface_result(task_key, result, window, cx);
                    }
                }) {
                    logging::warn!(
                        reason = ?update_error,
                        "agent panel released before assistant surface event"
                    );
                }
            }) {
                logging::warn!(
                    reason = ?error,
                    "agent panel window unavailable for assistant surface event"
                );
            }
        })
        .detach();
    }

    fn commit_surface_input(
        &mut self,
        key: SurfaceKey,
        component: app::UiId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let value = {
            let Some(entry) = self.surface_entries.get(&key) else {
                return;
            };
            let Some(input) = entry.inputs.get(component.as_str()) else {
                return;
            };
            let value = input.read(cx).value().to_string();
            if entry.input_values.get(component.as_str()) == Some(&value) {
                return;
            }
            value
        };
        self.send_surface_event(
            key,
            plugin_ui::PluginUiEventDraft {
                component,
                kind: app::UiEventKind::Commit,
                value: app::UiEventValue::Text(value),
            },
            window,
            cx,
        );
    }

    fn sync_composer_surfaces(&mut self, cx: &mut Context<Self>) {
        let descriptors = self.composer_surfaces.clone();
        let mut accessories = Vec::new();
        for descriptor in descriptors {
            let Some(key) = surface_key_for_descriptor(&descriptor, None) else {
                continue;
            };
            let Some(entry) = self.surface_entries.get(&key) else {
                let sink = surface_event_sink(self.self_weak.clone(), key.clone());
                let retry_panel = self.self_weak.clone();
                let retry_key = key.clone();
                let on_retry: Rc<dyn Fn(&mut Window, &mut App)> =
                    Rc::new(move |_window, cx| {
                        if let Some(panel) = retry_panel.upgrade() {
                            panel.update(cx, |panel, cx| {
                                panel.request_surface_render(retry_key.clone(), cx);
                            });
                        }
                    });
                accessories.push(ComposerAccessory {
                    plugin: key.plugin_id.clone(),
                    descriptor,
                    view: None,
                    inputs: HashMap::new(),
                    loading: true,
                    error: None,
                    on_event: sink,
                    on_retry,
                });
                continue;
            };
            let sink = surface_event_sink(self.self_weak.clone(), key.clone());
            let retry_panel = self.self_weak.clone();
            let retry_key = key.clone();
            let on_retry: Rc<dyn Fn(&mut Window, &mut App)> = Rc::new(move |_window, cx| {
                if let Some(panel) = retry_panel.upgrade() {
                    panel.update(cx, |panel, cx| {
                        panel.request_surface_render(retry_key.clone(), cx);
                    });
                }
            });
            accessories.push(ComposerAccessory {
                plugin: key.plugin_id.clone(),
                descriptor,
                view: entry.view.clone(),
                inputs: entry.inputs.clone(),
                loading: entry.loading,
                error: entry.error.clone(),
                on_event: sink,
                on_retry,
            });
        }
        self.composer.update(cx, |composer, cx| {
            composer.set_assistant_accessories(accessories, cx);
        });
    }

    fn toggle_sidebar_surface(&mut self, key: SurfaceKey, cx: &mut Context<Self>) {
        if self.open_sidebar_surface.as_ref() == Some(&key) {
            self.open_sidebar_surface = None;
        } else {
            self.open_sidebar_surface = Some(key.clone());
            if self.surface_needs_render(&key) {
                self.request_surface_render(key, cx);
            }
        }
        cx.notify();
    }

    fn toggle_message_surface(&mut self, key: SurfaceKey, cx: &mut Context<Self>) {
        if self.open_message_surface.as_ref() == Some(&key) {
            self.close_surface(&key, cx);
            return;
        }
        if let Some(previous) = self.open_message_surface.take() {
            self.surface_entries.remove(&previous);
        }
        self.open_message_surface = Some(key.clone());
        if self.surface_needs_render(&key) {
            self.request_surface_render(key, cx);
        }
        self.viewport.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    fn close_surface(&mut self, key: &SurfaceKey, cx: &mut Context<Self>) {
        if self.open_sidebar_surface.as_ref() == Some(key) {
            self.open_sidebar_surface = None;
        }
        if self.open_message_surface.as_ref() == Some(key) {
            self.open_message_surface = None;
            self.surface_entries.remove(key);
        }
        self.viewport.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    fn toggle_tool_rewrite(&mut self, tool_call_id: &str, cx: &mut Context<Self>) {
        if !self.tool_rewrite_rewritten.remove(tool_call_id) {
            self.tool_rewrite_rewritten.insert(tool_call_id.to_owned());
        }
        self.viewport.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn history_view(&self) -> &Entity<HistoryView> {
        &self.history
    }

    pub(crate) fn current_file(&self) -> Option<app::SessionFile> {
        self.current_file.clone()
    }

    pub(crate) fn apply_session_rename(
        &mut self,
        file: &app::SessionFile,
        name: SharedString,
        cx: &mut Context<Self>,
    ) {
        if self.current_file.as_ref() == Some(file) {
            self.session_name_override = Some((file.clone(), name));
            cx.notify();
        }
    }

    fn has_session_content(&self, cx: &App) -> bool {
        session_title(self.session_name(cx)).is_some() || self.has_conversation_messages(cx)
    }

    fn has_conversation_messages(&self, cx: &App) -> bool {
        self.transcript.read(cx).rows().iter().any(|row| {
            matches!(
                row,
                TranscriptRow::UserMessage { .. } | TranscriptRow::AssistantChunk { .. }
            )
        })
    }

    fn start_header_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(file) = self.current_file.clone() else {
            return;
        };
        if self.opening
            || self.run.is_some()
            || self.session_running
            || self.session_readonly
            || !self.has_session_content(cx)
        {
            return;
        }
        let title: SharedString = session_title(self.session_name(cx))
            .unwrap_or_else(|| SharedString::from(t!("agent.history.untitled").into_owned()));
        let restore_focus = self
            .composer
            .read(cx)
            .input()
            .map(|input| input.read(cx).focus_handle(cx));
        self.history.update(cx, |history, cx| {
            history.start_header_rename(file, title, restore_focus, window, cx);
        });
        cx.notify();
    }

    fn session_name<'a>(&'a self, cx: &'a App) -> Option<&'a SharedString> {
        self.session_name_override
            .as_ref()
            .filter(|(file, _)| self.current_file.as_ref() == Some(file))
            .map(|(_, name)| name)
            .or_else(|| self.transcript.read(cx).session_name())
    }

    #[cfg(test)]
    pub(crate) fn session_name_override(&self) -> Option<&SharedString> {
        self.session_name_override
            .as_ref()
            .filter(|(file, _)| self.current_file.as_ref() == Some(file))
            .map(|(_, name)| name)
    }

    #[cfg(test)]
    pub(crate) fn history_open(&self) -> bool {
        self.history_open
    }

    pub(crate) fn open_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.app_state.read(cx).project().is_none() {
            return;
        }
        self.history_open = true;
        let focus = self.history.update(cx, |history, cx| {
            history.refresh(cx);
            history.focus_handle()
        });
        window.defer(cx, move |window, cx| {
            window.focus(&focus, cx);
        });
        cx.notify();
    }

    pub(crate) fn close_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.history_open = false;
        let composer = self.composer.clone();
        window.defer(cx, move |window, cx| {
            composer.update(cx, |composer, cx| composer.focus(window, cx));
        });
        cx.notify();
    }

    pub(crate) fn open_history_session(&mut self, file: app::SessionFile, cx: &mut Context<Self>) {
        if self.opening {
            return;
        }
        self.history_open = false;
        self.open_target(SessionTarget::Existing(file), cx);
    }

    pub(crate) fn open_subagent(&mut self, file: app::SessionFile, cx: &mut Context<Self>) {
        if self.opening {
            return;
        }
        self.history_open = false;
        self.open_target(SessionTarget::Existing(file), cx);
    }

    pub(crate) fn open_forked_session(
        &mut self,
        forked: app::ForkedSession,
        cx: &mut Context<Self>,
    ) {
        self.history_open = false;
        self.open_target(
            SessionTarget::Forked {
                session: forked.session,
                draft: forked.draft,
            },
            cx,
        );
    }

    pub(crate) fn start_new_chat(&mut self, cx: &mut Context<Self>) {
        self.history_open = false;
        self.open_new_session(cx);
    }

    pub(crate) fn new_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.history_open = false;
        self.open_new_session(cx);
        self.composer
            .update(cx, |composer, cx| composer.focus(window, cx));
        cx.notify();
    }

    pub(crate) fn snapshot_show_history(&mut self, cx: &mut Context<Self>) {
        self.history_open = true;
        let current = self.current_file.clone().unwrap_or_default();
        self.current_file = Some(current.clone());
        self.history
            .update(cx, |history, cx| history.snapshot_seed(Some(current), cx));
        cx.notify();
    }

    pub(crate) fn snapshot_history_ready(&self) -> bool {
        self.history_open
    }

    fn fork_from(&mut self, entry_id: String, point: app::ForkPoint, cx: &mut Context<Self>) {
        if self.opening || self.run.is_some() || self.session_running || entry_id == LIVE_ENTRY_ID {
            return;
        }
        let Some(session) = self.session.clone() else {
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        let generation = self.generation;
        let project_generation = self.project_generation;
        self.opening = true;
        cx.spawn(async move |this, cx| {
            match handle.fork_agent_session(&session, &entry_id, point).await {
                Ok(forked) => {
                    let opened = this.update(cx, |panel, cx| {
                        if panel.generation != generation
                            || panel.project_generation != project_generation
                        {
                            return;
                        }
                        panel.open_target(
                            SessionTarget::Forked {
                                session: forked.session,
                                draft: forked.draft,
                            },
                            cx,
                        );
                    });
                    if let Err(error) = opened {
                        logging::warn!(reason = ?error, "agent panel released before fork open");
                    }
                }
                Err(error) => {
                    if let Err(update) = this.update(cx, |panel, cx| {
                        if panel.generation == generation
                            && panel.project_generation == project_generation
                        {
                            panel.opening = false;
                            panel.report_error(error, cx);
                        }
                    }) {
                        logging::warn!(reason = ?update, "agent panel released before fork error");
                    }
                }
            }
        })
        .detach();
    }

    fn is_current_generation(&self, generation: u64, project_generation: u64) -> bool {
        self.generation == generation && self.project_generation == project_generation
    }

    fn open_target(&mut self, mut target: SessionTarget, cx: &mut Context<Self>) {
        let fallback_file = self.current_file.clone();
        let fallback_parent = self.parent_file.clone();
        if matches!(&target, SessionTarget::Current | SessionTarget::Existing(_)) && self.opening {
            return;
        }
        if self.app_state.read(cx).project().is_none() {
            return;
        }
        if !matches!(&target, SessionTarget::Current) {
            self.deferred_prompts.append(&mut self.pending_prompts);
            self.last_message = None;
            let history = self.history.clone();
            cx.defer(move |cx| history.update(cx, |history, cx| history.clear_rename(cx)));
        }
        let handle = self.app_state.read(cx).handle().clone();
        let current_file = match &target {
            SessionTarget::Current => self.current_file.clone(),
            SessionTarget::Existing(file) | SessionTarget::Requested(file) => {
                self.current_file = Some(file.clone());
                Some(file.clone())
            }
            SessionTarget::New | SessionTarget::Forked { .. } => {
                self.current_file = None;
                None
            }
        };
        if !matches!(&target, SessionTarget::Current) {
            self.parent_file = None;
        }
        let fallback_file = match &target {
            SessionTarget::Current
            | SessionTarget::Existing(_)
            | SessionTarget::Requested(_)
            | SessionTarget::Forked { .. } => fallback_file,
            SessionTarget::New => None,
        };
        let mut forked_draft = None;
        if let SessionTarget::Forked { draft, .. } = &mut target {
            forked_draft = draft.take();
        }
        let forked_composer = matches!(&target, SessionTarget::Forked { .. })
            .then(|| (self.window_handle, self.composer.clone()));
        self.generation = self.generation.wrapping_add(1);
        self.diagnostics_task = None;
        self.session = None;
        self.session_model = None;
        self.session_thinking = None;
        self.run = None;
        self.run_id = None;
        self.queue = app::AgentQueue::default();
        self.queue_recovering = false;
        self.queue_busy = false;
        self.queue_collapsed = false;
        self.viewport.read(cx).selection.clear();
        self.session_running = false;
        self.stopping = false;
        self.session_readonly = false;
        self.plugin_session = app::PluginSessionView::default();
        self.reset_plugin_assistant_state(cx);
        if let Some(cancel) = self.pending_send_cancel.take() {
            cancel.cancel();
        }
        self.pending_send_serial = None;
        self.pending_send_task = None;
        self.send_delay_task = None;
        self.composer.update(cx, |composer, cx| {
            composer.set_plugin_processing(false, cx);
        });
        self.rewind = None;
        self.clear_activity();
        self.clear_stale_run_error();
        self.opening = true;
        let generation = self.generation;
        let project_generation = self.project_generation;
        let transcript = self.transcript.clone();
        cx.spawn(async move |this, cx| {
            let opened = match target {
                SessionTarget::Current => match current_file {
                    Some(file) => handle.open_agent_session(Some(file)).await,
                    None => handle.open_agent_session(None).await,
                },
                SessionTarget::New => handle.create_agent_session().await,
                SessionTarget::Existing(file) | SessionTarget::Requested(file) => {
                    handle.open_agent_session(Some(file)).await
                }
                SessionTarget::Forked { session, .. } => Ok(session),
            };
            let session = match opened {
                Ok(session) => session,
                Err(error) => {
                    let fallback_file = fallback_file.clone();
                    let restored = this.update(cx, |panel, cx| {
                        if !panel.is_current_generation(generation, project_generation) {
                            return None;
                        }
                        panel.opening = false;
                        panel.current_file = fallback_file;
                        panel.parent_file = fallback_parent.clone();
                        panel.report_error(error, cx);
                        panel
                            .take_pending_drafts()
                            .or_else(|| forked_draft.as_ref().map(pending_from_fork))
                            .map(|draft| (panel.window_handle, panel.composer.clone(), draft))
                    });
                    match restored {
                        Ok(Some((window_handle, composer, draft))) => {
                            restore_draft(window_handle, &composer, draft, cx);
                        }
                        Ok(None) => {}
                        Err(update_error) => {
                            logging::warn!(reason = ?update_error, "agent panel released");
                        }
                    }
                    return;
                }
            };
            let (snapshot, mut events) = match handle.subscribe_agent_session(&session).await {
                Ok(value) => value,
                Err(error) => {
                    let fallback_file = fallback_file.clone();
                    let restored = this.update(cx, |panel, cx| {
                        if !panel.is_current_generation(generation, project_generation) {
                            return None;
                        }
                        panel.opening = false;
                        panel.current_file = fallback_file;
                        panel.parent_file = fallback_parent.clone();
                        panel.report_error(error, cx);
                        panel
                            .take_pending_drafts()
                            .or_else(|| forked_draft.as_ref().map(pending_from_fork))
                            .map(|draft| (panel.window_handle, panel.composer.clone(), draft))
                    });
                    match restored {
                        Ok(Some((window_handle, composer, draft))) => {
                            restore_draft(window_handle, &composer, draft, cx);
                        }
                        Ok(None) => {}
                        Err(update_error) => {
                            logging::warn!(reason = ?update_error, "agent panel released");
                        }
                    }
                    return;
                }
            };
            let assistant_messages = snapshot
                .messages
                .iter()
                .filter(|message| message.role == app::SessionMessageRole::Assistant)
                .map(|message| message.id.clone())
                .collect::<Vec<_>>();
            let accepted = this.update(cx, |panel, cx| {
                if !panel.is_current_generation(generation, project_generation) {
                    return None;
                }
                panel.session = Some(session.clone());
                panel.current_file = Some(session.file().clone());
                panel.parent_file = snapshot.parent_file.clone();
                panel.plugin_session = active_plugin_session(&handle, &snapshot.plugin_session);
                panel.refresh_plugin_audit(cx);
                panel.refresh_assistant_surfaces(cx);
                let approval_policy = panel.prefs.read(cx).agent_approval_policy();
                if let Err(error) =
                    handle.set_agent_session_approval_policy(&session, approval_policy)
                {
                    panel.report_error(error, cx);
                }
                if panel
                    .session_name_override
                    .as_ref()
                    .is_some_and(|(file, _)| file != session.file())
                {
                    panel.session_name_override = None;
                }
                let running = snapshot.running;
                panel.session_running = running;
                if running {
                    panel.set_waiting_activity(cx);
                }
                if !running
                    && let Some(
                        app::RunOutcome::Failed(error)
                        | app::RunOutcome::Limited(error)
                        | app::RunOutcome::ResultUnknown(error),
                    ) = snapshot.terminal.clone()
                {
                    panel.report_error(error.into(), cx);
                } else {
                    panel.retry_task = None;
                    panel.error = None;
                }
                panel.stopping = false;
                panel.run_id = snapshot.run_id.clone();
                panel.queue = snapshot.queue.clone();
                panel.queue_recovering = false;
                panel.queue_busy = false;
                panel.normalize_queue_collapse();
                panel.session_readonly = snapshot.readonly;
                let context_usage = snapshot.context_usage.clone();
                let session_context_limit = snapshot.session_context_limit;
                panel.session_model = match (snapshot.provider_id.clone(), snapshot.model_id.clone())
                {
                    (Some(provider_id), Some(model_id)) => Some((provider_id, model_id)),
                    _ => None,
                };
                panel.session_thinking = snapshot.thinking_level;
                let semantic = panel.app_state.read(cx).semantic_snapshot().cloned();
                panel.composer.update(cx, |composer, cx| {
                    composer.set_running(running, cx);
                    composer.set_stopping(false, cx);
                    composer.set_plugin_processing(false, cx);
                    composer.set_context_usage(context_usage, cx);
                    composer.set_session_context_limit(session_context_limit, cx);
                    composer.set_approval_policy(approval_policy, cx);
                    composer.set_semantic_snapshot(semantic.clone(), cx);
                });
                panel.restore_composer_selection(cx);
                let load = transcript.update(cx, |model, cx| {
                    model.set_semantic_snapshot(semantic, cx);
                    model.load_snapshot(snapshot, cx)
                });
                cx.notify();
                Some(load)
            });
            match accepted {
                Ok(Some(load)) => {
                    load.await;
                    let restored = this.update(cx, |panel, cx| {
                        if !panel.is_current_generation(generation, project_generation) {
                            return None;
                        }
                        panel.opening = false;
                        let draft = panel
                            .take_deferred_drafts()
                            .or_else(|| forked_draft.as_ref().map(pending_from_fork))
                            .map(|draft| (panel.window_handle, panel.composer.clone(), draft));
                        panel.recover_queued_prompts(cx);
                        panel.dispatch_pending_prompt(cx);
                        draft
                    });
                    match restored {
                        Ok(Some((window_handle, composer, draft))) => {
                            restore_draft(window_handle, &composer, draft, cx);
                        }
                        Ok(None) => {
                            if let Some((window_handle, composer)) = forked_composer.as_ref() {
                                focus_composer(*window_handle, composer, cx);
                            }
                        }
                        Err(error) => {
                            logging::warn!(
                                reason = ?error,
                                "agent panel released before pending prompt dispatch"
                            );
                        }
                    }
                }
                Ok(None) => return,
                Err(error) => {
                    logging::warn!(reason = ?error, "agent panel released before transcript load");
                    return;
                }
            }
            let diagnostics_transcript = transcript.clone();
            let diagnostics_session = session.clone();
            let diagnostics_handle = handle.clone();
            let diagnostics_panel = this.clone();
            let diagnostics_task = cx.spawn(async move |cx| {
                for message_id in assistant_messages {
                    let still_current = diagnostics_panel
                        .read_with(cx, |panel, _| {
                            panel.is_current_generation(generation, project_generation)
                        })
                        .unwrap_or(false);
                    if !still_current {
                        break;
                    }
                    match diagnostics_handle
                        .agent_reply_diagnostics(&diagnostics_session, &message_id)
                        .await
                    {
                        Ok(diagnostics) if !diagnostics.is_empty() => {
                            let still_current = diagnostics_panel
                                .read_with(cx, |panel, _| {
                                    panel.is_current_generation(generation, project_generation)
                                })
                                .unwrap_or(false);
                            if !still_current {
                                break;
                            }
                            let identifier = SharedString::from(message_id);
                            diagnostics_transcript.update(cx, |model, cx| {
                                model.set_reply_diagnostics(identifier, diagnostics, cx)
                            });
                        }
                        Ok(_) => {}
                        Err(error) => {
                            logging::debug!(
                                code = %error.code(),
                                "reply diagnostics unavailable"
                            );
                        }
                    }
                }
            });
            if let Err(error) = this.update(cx, |panel, _| {
                if panel.is_current_generation(generation, project_generation) {
                    panel.diagnostics_task = Some(diagnostics_task);
                }
            }) {
                logging::warn!(reason = ?error, "agent panel released before diagnostics task stored");
            }
            while let Some(delivery) = events.next().await {
                match delivery {
                    app::SessionDelivery::Event { event, .. } => {
                        let done = matches!(&event, app::AgentEvent::Done { .. });
                        let plugin_contexts_changed =
                            matches!(&event, app::AgentEvent::PluginContextsChanged);
                        let outcome = match &event {
                            app::AgentEvent::Done { outcome, .. } => Some(outcome.clone()),
                            _ => None,
                        };
                        let finished_run = match &event {
                            app::AgentEvent::Done { run_id, .. } => Some(run_id.clone()),
                            _ => None,
                        };
                        let queue = match &event {
                            app::AgentEvent::Queue(queue) => Some(queue.clone()),
                            _ => None,
                        };
                        let started_run = match &event {
                            app::AgentEvent::Session { run_id, .. } => Some(run_id.clone()),
                            _ => None,
                        };
                        let context_usage = match &event {
                            app::AgentEvent::Stats { context, .. } => Some(context.clone()),
                            _ => None,
                        };
                        let session_name = match &event {
                            app::AgentEvent::SessionInfoUpdated { name } => Some(name.clone()),
                            _ => None,
                        };
                        let prompt_decision = matches!(
                            &event,
                            app::AgentEvent::PromptDecision(_)
                        );
                        let retry_scheduled = match &event {
                            app::AgentEvent::RetryScheduled {
                                attempt,
                                attempts,
                                wait_ms,
                                error_code,
                            } => Some((*attempt, *attempts, *wait_ms, error_code.clone())),
                            _ => None,
                        };
                        let stream_started = matches!(
                            &event,
                            app::AgentEvent::Text { .. }
                                | app::AgentEvent::Thinking { .. }
                                | app::AgentEvent::Tool { .. }
                        );
                        let current = this.update(cx, |panel, cx| {
                            if !panel.is_current_generation(generation, project_generation) {
                                return false;
                            }
                            let stale_auto_title = session_name.is_some()
                                && panel.session_name_override.as_ref().is_some_and(
                                    |(file, _)| panel.current_file.as_ref() == Some(file),
                                );
                            if !stale_auto_title {
                                panel.transcript.update(cx, |model, cx| {
                                    model.push_stream_event(event, cx);
                                });
                            }
                            if let Some((attempt, attempts, wait_ms, error_code)) = retry_scheduled {
                                panel.schedule_retry_activity(
                                    attempt,
                                    attempts,
                                    wait_ms,
                                    error_code,
                                    cx,
                                );
                            } else if stream_started && panel.activity.is_some() {
                                panel.clear_activity();
                                cx.notify();
                            }
                            if !stale_auto_title
                                && let Some(name) = session_name
                                && let Some(file) = panel.current_file.clone()
                            {
                                panel.history.update(cx, |history, cx| {
                                    history.apply_session_name(
                                        &file,
                                        SharedString::from(name),
                                        cx,
                                    );
                                });
                            }
                            if let Some(queue) = queue {
                                if queue.revision > panel.queue.revision {
                                    panel.queue = queue;
                                    panel.normalize_queue_collapse();
                                    cx.notify();
                                }
                            }
                            if let Some(run_id) = started_run {
                                panel.run_id = Some(run_id);
                                if panel.rewind.take().is_some() {
                                    cx.notify();
                                }
                                if !panel.session_running {
                                    panel.session_running = true;
                                    panel.stopping = false;
                                    panel.composer.update(cx, |composer, cx| {
                                        composer.set_running(true, cx);
                                        composer.set_stopping(false, cx);
                                    });
                                }
                                if panel.activity.is_none() {
                                    panel.set_waiting_activity(cx);
                                }
                            }
                            if let Some(usage) = context_usage {
                                panel.composer.update(cx, |composer, cx| {
                                    composer.set_context_usage(usage, cx);
                                });
                            }
                            if let Some(outcome) = outcome {
                                let current_run = panel.run_id.as_ref();
                                if current_run.is_none()
                                    || current_run == finished_run.as_ref()
                                {
                                    panel.finished_turn = true;
                                    panel.finish_run(outcome, cx);
                                }
                            }
                            if done && panel.prompt_help_node().is_some() {
                                panel.refresh_prompt_help_session(cx);
                            }
                            if prompt_decision && panel.prompt_help_node().is_some() {
                                panel.refresh_prompt_help_session(cx);
                            }
                            true
                        });
                        match current {
                            Ok(true) => {}
                            Ok(false) => break,
                            Err(error) => {
                                logging::warn!(
                                    reason = ?error,
                                    "agent panel released before event"
                                );
                                return;
                            }
                        }
                        if done || plugin_contexts_changed {
                            match handle.subscribe_agent_session(&session).await {
                                Ok((snapshot, _stream)) => {
                                    if let Err(error) = this.update(cx, |panel, cx| {
                                        if !panel
                                            .is_current_generation(generation, project_generation)
                                        {
                                            return;
                                        }
                                        panel.plugin_session =
                                            active_plugin_session(&handle, &snapshot.plugin_session);
                                        panel.transcript.update(cx, |model, cx| {
                                            let streaming = snapshot
                                                .messages
                                                .iter()
                                                .any(|message| message.streaming);
                                            if done || !streaming {
                                                model.rebind_fork_entry_ids(&snapshot, cx);
                                            }
                                            model.sync_plugin_contexts(&snapshot, cx);
                                        });
                                        cx.notify();
                                    }) {
                                        logging::warn!(
                                            reason = ?error,
                                            "agent panel released before session sync"
                                        );
                                    }
                                }
                                Err(error) => logging::warn!(
                                    code = error.code().as_str(),
                                    "session snapshot unavailable"
                                ),
                            }
                        }
                    }
                    app::SessionDelivery::ResyncRequired => {
                        if let Err(error) = this.update(cx, |panel, cx| {
                            if !panel.is_current_generation(generation, project_generation) {
                                return;
                            }
                            panel.open_session(cx);
                        }) {
                            logging::warn!(reason = ?error, "agent panel released before resync");
                        }
                        break;
                    }
                    _ => {}
                }
            }
        })
        .detach();
    }

    fn take_pending_drafts(&mut self) -> Option<PendingDraft> {
        if self.pending_prompts.is_empty() && self.deferred_prompts.is_empty() {
            return None;
        }
        let pending = std::mem::take(&mut self.pending_prompts);
        let deferred = std::mem::take(&mut self.deferred_prompts);
        Some(merge_pending_drafts(
            pending
                .into_iter()
                .chain(deferred)
                .map(|prompt| prompt.message),
        ))
    }

    fn take_deferred_drafts(&mut self) -> Option<PendingDraft> {
        if self.deferred_prompts.is_empty() {
            return None;
        }
        Some(merge_pending_drafts(
            std::mem::take(&mut self.deferred_prompts)
                .into_iter()
                .map(|prompt| prompt.message),
        ))
    }

    fn queue_is_empty(&self) -> bool {
        self.queue.follow_up.is_empty() && self.pending_prompts.is_empty()
    }

    fn normalize_queue_collapse(&mut self) {
        if self.queue_is_empty() {
            self.queue_collapsed = false;
        }
    }

    fn enqueue_local(&mut self, message: LastMessage) {
        if self.queue_is_empty() {
            self.queue_collapsed = false;
        }
        let id = self.next_local_id;
        self.next_local_id = self.next_local_id.wrapping_add(1);
        self.pending_prompts.push_back(QueuedPrompt { id, message });
    }

    fn rewind_disabled_reason(&self, cx: &App) -> Option<SharedString> {
        if self.opening
            || self.session_running
            || self.stopping
            || self.run.is_some()
            || self.session.is_none()
        {
            return Some(SharedString::from(
                t!("agent.rewind.unavailable_running").into_owned(),
            ));
        }
        if self.queue_recovering
            || !self.queue.follow_up.is_empty()
            || !self.pending_prompts.is_empty()
            || !self.deferred_prompts.is_empty()
        {
            return Some(SharedString::from(
                t!("agent.rewind.unavailable_queue").into_owned(),
            ));
        }
        if self.composer.read(cx).has_real_input(cx) {
            return Some(SharedString::from(
                t!("agent.rewind.unavailable_draft").into_owned(),
            ));
        }
        None
    }

    fn begin_rewind(
        &mut self,
        request: RewindRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.rewind_disabled_reason(cx).is_some() {
            return;
        }
        let mentions = draft_mentions(&request.mentions);
        self.rewind = Some(RewindTarget {
            message_id: request.message_id,
            attachments: request.attachments,
        });
        self.error = None;
        self.composer.update(cx, |composer, cx| {
            composer.replace_draft(&request.text, mentions, window, cx);
        });
        cx.notify();
    }

    fn cancel_rewind(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.rewind.take().is_some() {
            self.composer.update(cx, |composer, cx| {
                composer.clear_draft(window, cx);
            });
            cx.notify();
        }
    }

    fn clear_activity(&mut self) {
        self.activity_ticker = self.activity_ticker.wrapping_add(1);
        self.activity = None;
    }

    fn set_waiting_activity(&mut self, cx: &mut Context<Self>) {
        self.activity_ticker = self.activity_ticker.wrapping_add(1);
        if !matches!(self.activity, Some(RunActivity::Waiting)) {
            self.activity = Some(RunActivity::Waiting);
            cx.notify();
        }
    }

    fn tick_retry_activity(&mut self) -> bool {
        let Some(RunActivity::Retrying { remaining, .. }) = self.activity.as_mut() else {
            return false;
        };
        *remaining = remaining.saturating_sub(1);
        *remaining > 0
    }

    fn schedule_retry_activity(
        &mut self,
        attempt: u32,
        attempts: u32,
        wait_ms: u64,
        error_code: String,
        cx: &mut Context<Self>,
    ) {
        let remaining = wait_ms.saturating_add(999) / 1_000;
        self.activity = Some(RunActivity::Retrying {
            attempt,
            attempts,
            remaining,
            error_code,
        });
        self.activity_ticker = self.activity_ticker.wrapping_add(1);
        let ticker = self.activity_ticker;
        if remaining > 0 {
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(RETRY_TICK).await;
                    let keep_going = match this.update(cx, |panel, cx| {
                        if panel.activity_ticker != ticker {
                            return false;
                        }
                        let keep_going = panel.tick_retry_activity();
                        cx.notify();
                        keep_going
                    }) {
                        Ok(keep_going) => keep_going,
                        Err(error) => {
                            logging::warn!(reason = ?error, "agent activity ticker released");
                            return;
                        }
                    };
                    if !keep_going {
                        return;
                    }
                }
            })
            .detach();
        }
        cx.notify();
    }

    fn finish_run(&mut self, outcome: app::RunOutcome, cx: &mut Context<Self>) {
        self.clear_stale_run_error();
        self.clear_activity();
        self.finish_stopping(cx);
        if let app::RunOutcome::Failed(error)
        | app::RunOutcome::Limited(error)
        | app::RunOutcome::ResultUnknown(error) = outcome
        {
            self.report_error(error.into(), cx);
        }
        if self.history_open {
            self.history.update(cx, |history, cx| history.refresh(cx));
        }
        self.recover_queued_prompts(cx);
        self.dispatch_pending_prompt(cx);
        self.refresh_plugin_audit(cx);
        cx.notify();
    }

    fn finish_stopping(&mut self, cx: &mut Context<Self>) {
        self.run = None;
        self.run_id = None;
        self.stopping = false;
        self.session_running = false;
        self.clear_activity();
        self.composer.update(cx, |composer, cx| {
            composer.set_running(false, cx);
            composer.set_stopping(false, cx);
        });
    }

    fn recover_queued_prompts(&mut self, cx: &mut Context<Self>) {
        if self.session_running || self.stopping {
            return;
        }
        if self.queue.steering.is_empty() && self.queue.follow_up.is_empty() {
            return;
        }
        let orphaned = self
            .queue
            .steering
            .iter()
            .chain(self.queue.follow_up.iter())
            .cloned()
            .collect::<Vec<_>>();
        let session = self.session.clone();
        let generation = self.generation;
        let project_generation = self.project_generation;
        let handle = self.app_state.read(cx).handle().clone();
        self.queue.steering.clear();
        self.queue.follow_up.clear();
        self.queue.run_id = None;
        self.queue_collapsed = false;
        self.queue_recovering = true;
        self.queue_busy = true;
        cx.spawn(async move |this, cx| {
            let mut reclaimed = Vec::new();
            let mut latest = None;
            if let Some(session) = session.as_ref() {
                match handle.agent_queue(session).await {
                    Ok(mut queue) => {
                        let candidates = queue
                            .steering
                            .iter()
                            .chain(queue.follow_up.iter())
                            .cloned()
                            .collect::<Vec<_>>();
                        let run_id = queue.run_id.clone();
                        for message in candidates {
                            let Some(run_id) = run_id.as_ref() else {
                                break;
                            };
                            match handle
                                .edit_agent_queue(
                                    session,
                                    app::QueueCommand::Take {
                                        run_id: run_id.clone(),
                                        message_id: message.id.clone(),
                                        revision: queue.revision,
                                    },
                                )
                                .await
                            {
                                Ok(outcome) => {
                                    queue = outcome.queue;
                                    reclaimed.push(message.content);
                                }
                                Err(error) => logging::warn!(
                                    code = error.code().as_str(),
                                    "orphaned queued message was not reclaimed"
                                ),
                            }
                        }
                        latest = handle.agent_queue(session).await.ok().or(Some(queue));
                    }
                    Err(error) => logging::warn!(
                        code = error.code().as_str(),
                        "session queue unavailable during recovery"
                    ),
                }
            }
            if latest.is_none() {
                reclaimed = orphaned
                    .into_iter()
                    .map(|message| message.content)
                    .collect();
            }
            if let Err(error) = this.update(cx, |panel, cx| {
                if !panel.is_current_generation(generation, project_generation) {
                    return;
                }
                if let Some(queue) = latest {
                    panel.queue = queue;
                }
                panel.queue_recovering = false;
                panel.queue_busy = false;
                for text in reclaimed {
                    panel.enqueue_local(LastMessage {
                        text,
                        mentions: Vec::new(),
                        selection: None,
                    });
                }
                panel.normalize_queue_collapse();
                panel.dispatch_pending_prompt(cx);
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "agent panel released before queue recovery");
            }
        })
        .detach();
    }

    fn dispatch_pending_prompt(&mut self, cx: &mut Context<Self>) {
        if self.opening
            || self.queue_recovering
            || self.session_running
            || self.stopping
            || self.run.is_some()
            || !self.queue.follow_up.is_empty()
        {
            return;
        }
        let Some(session) = self.session.clone() else {
            return;
        };
        let Some(prompt) = self.pending_prompts.pop_front() else {
            return;
        };
        self.normalize_queue_collapse();
        self.submit_message(session, prompt.message, cx);
    }

    pub(crate) fn focus_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.composer
            .update(cx, |composer, cx| composer.focus(window, cx));
    }

    pub fn insert_skill_command(
        &mut self,
        skill_name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = skill_command_text(skill_name);
        self.composer.update(cx, |composer, cx| {
            composer.insert_text(&text, window, cx);
        });
    }

    pub fn insert_reference_text(
        &mut self,
        reference: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.composer.update(cx, |composer, cx| {
            composer.insert_text(reference, window, cx);
        });
    }

    pub fn submit_external_prompt(&mut self, prompt: String, cx: &mut Context<Self>) {
        self.send(prompt, Vec::new(), None, cx);
    }

    pub(crate) fn snapshot_seed_references(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.history_open = false;
        self.parent_file = None;
        self.approvals.clear();
        self.questions.clear();
        self.plugin_session = app::PluginSessionView::default();
        let semantic = self.app_state.read(cx).semantic_snapshot().cloned();
        let default_label = semantic
            .as_ref()
            .and_then(|snapshot| reference_display_name(snapshot.core(), "@{linxiao}"))
            .unwrap_or_else(|| "linxiao".to_owned());
        let zh = rust_i18n::locale().starts_with("zh");
        let user_text = if zh {
            "检查镜头引用与跨画布范围。"
        } else {
            "Check shot references across canvases."
        };
        let assistant_text = if zh {
            "已核对 @{ep01-shot02#at=95%} 的画面构图与 @{linxiao} 的造型，并同步 @{poster} 的色调。@{shared-shot} 在多份分镜里都有记录，@{missing-shot} 暂未找到对应节点，@{rainy-night-inn-keeper} 的设定仍可继续引用。"
        } else {
            "I checked @{ep01-shot02#at=95%} against @{linxiao} and matched the palette of @{poster}. @{shared-shot} appears in several storyboards, @{missing-shot} could not be found, and @{rainy-night-inn-keeper} remains available for reference."
        };
        self.transcript.update(cx, |transcript, cx| {
            transcript.set_semantic_snapshot(semantic.clone(), cx);
            transcript.snapshot_show_references(user_text, assistant_text, cx);
        });
        self.composer.update(cx, |composer, cx| {
            composer.set_semantic_snapshot(semantic, cx);
            composer.set_value("", window, cx);
            composer.seed_default_mention("@{linxiao}", default_label, cx);
            composer.set_context_usage(
                Some(ContextUsage {
                    tokens: 18_240,
                    base_estimated: 18_240,
                    plugin_injected: 0,
                    context_window: 200_000,
                    model_context_window: 200_000,
                    session_context_limit: app::ContextLimit::Auto,
                    input_budget: 168_000,
                    compact_at: 152_000,
                    percent: 9.12,
                }),
                cx,
            );
            composer.set_running(false, cx);
            composer.set_plugin_processing(false, cx);
        });
        cx.notify();
    }

    pub(crate) fn snapshot_seed_conversation(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.history_open = false;
        self.parent_file = None;
        self.approvals.clear();
        self.questions.clear();
        self.question_focuses.clear();
        self.plugin_session = app::PluginSessionView::default();
        let semantic = self.app_state.read(cx).semantic_snapshot().cloned();
        let default_label = semantic
            .as_ref()
            .and_then(|snapshot| reference_display_name(snapshot.core(), "@{linxiao}"))
            .unwrap_or_else(|| "linxiao".to_owned());
        self.transcript.update(cx, |transcript, cx| {
            transcript.set_semantic_snapshot(semantic.clone(), cx);
            transcript.snapshot_show_conversation(
                "@{linxiao} 把客栈门口的雨夜镜头写成三格分镜，保持青色布衣和左眉疤。",
                "已按 @{linxiao} 的默认变体整理雨夜推门分镜。\n\n1. 全景：客栈木门在雨幕里半开，灯笼照亮湿漉漉的石阶。\n\n2. 中景：@{linxiao} 停在门槛外，左眉尾的浅疤被侧光勾出。\n\n3. 近景：手指推开木门，雨珠从袖口滑落。\n\n需要我把这三格写成 `nodes/shot.xml` 的 image-gen 节点吗？",
                cx,
            );
        });
        self.composer.update(cx, |composer, cx| {
            composer.set_semantic_snapshot(semantic, cx);
            composer.set_value("", window, cx);
            composer.seed_default_mention("@{linxiao}", default_label, cx);
            composer.set_context_usage(
                Some(ContextUsage {
                    tokens: 18_240,
                    base_estimated: 18_240,
                    plugin_injected: 0,
                    context_window: 200_000,
                    model_context_window: 200_000,
                    session_context_limit: app::ContextLimit::Auto,
                    input_budget: 168_000,
                    compact_at: 152_000,
                    percent: 9.12,
                }),
                cx,
            );
            composer.set_running(false, cx);
            composer.set_plugin_processing(false, cx);
        });
        cx.notify();
    }

    pub(crate) fn snapshot_seed_thinking_and_tools(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.history_open = false;
        self.parent_file = None;
        self.approvals.clear();
        self.questions.clear();
        self.question_focuses.clear();
        self.plugin_session = app::PluginSessionView::default();
        let semantic = self.app_state.read(cx).semantic_snapshot().cloned();
        let default_label = semantic
            .as_ref()
            .and_then(|snapshot| reference_display_name(snapshot.core(), "@{linxiao}"))
            .unwrap_or_else(|| "linxiao".to_owned());
        self.transcript.update(cx, |transcript, cx| {
            transcript.set_semantic_snapshot(semantic.clone(), cx);
            transcript.snapshot_show_thinking_and_tools(cx);
        });
        self.composer.update(cx, |composer, cx| {
            composer.set_semantic_snapshot(semantic, cx);
            composer.set_value("", window, cx);
            composer.seed_default_mention("@{linxiao}", default_label, cx);
            composer.set_context_usage(
                Some(ContextUsage {
                    tokens: 24_680,
                    base_estimated: 24_680,
                    plugin_injected: 0,
                    context_window: 200_000,
                    model_context_window: 200_000,
                    session_context_limit: app::ContextLimit::Auto,
                    input_budget: 168_000,
                    compact_at: 152_000,
                    percent: 12.34,
                }),
                cx,
            );
            composer.set_running(false, cx);
            composer.set_plugin_processing(false, cx);
        });
        cx.notify();
    }

    pub(crate) fn snapshot_seed_approval_and_question(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.snapshot_seed_approval(true, window, cx);
    }

    pub(crate) fn snapshot_seed_patch_approval(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.snapshot_seed_approval(false, window, cx);
    }

    fn snapshot_seed_approval(
        &mut self,
        include_command_and_question: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let zh = rust_i18n::locale().starts_with("zh");
        self.history_open = false;
        self.parent_file = None;
        self.questions.clear();
        self.question_answers = QuestionAnswers::default();
        self.question_drafts.clear();
        self.plugin_session = app::PluginSessionView::default();
        let semantic = self.app_state.read(cx).semantic_snapshot().cloned();
        let default_label = semantic
            .as_ref()
            .and_then(|snapshot| reference_display_name(snapshot.core(), "@{linxiao}"))
            .unwrap_or_else(|| "linxiao".to_owned());
        self.transcript.update(cx, |transcript, cx| {
            transcript.set_semantic_snapshot(semantic.clone(), cx);
            transcript.snapshot_show_approval_and_question(cx);
        });
        let localized = |zh_text: &str, en_text: &str| {
            if zh {
                zh_text.to_owned()
            } else {
                en_text.to_owned()
            }
        };
        let mut shot = app::PatchFileView::new("nodes/shot.xml", 4, 2);
        shot.change = app::PatchFileChange::Updated;
        shot.diff = vec![
            app::PatchDiffLine {
                kind: app::PatchDiffLineKind::Context,
                line: Some(12),
                text: "  <shot id=\"3\">".to_owned(),
                skipped: 0,
            },
            app::PatchDiffLine {
                kind: app::PatchDiffLineKind::Context,
                line: Some(13),
                text: "    <duration>6</duration>".to_owned(),
                skipped: 0,
            },
            app::PatchDiffLine {
                kind: app::PatchDiffLineKind::Context,
                line: Some(14),
                text: "    <prompt>".to_owned(),
                skipped: 0,
            },
            app::PatchDiffLine {
                kind: app::PatchDiffLineKind::Removed,
                line: Some(15),
                text: localized(
                    "      雨夜街道，霓虹灯下，一名女子独自走过斑马线。",
                    "      A woman walks alone across the crossing under neon lights in the rainy night.",
                ),
                skipped: 0,
            },
            app::PatchDiffLine {
                kind: app::PatchDiffLineKind::Added,
                line: Some(15),
                text: localized(
                    "      雨夜街道，霓虹灯在积水中倒映，一名撑黑伞的女子独自走过斑马线。",
                    "      A woman under a black umbrella crosses the rainy street as neon lights reflect in the puddles.",
                ),
                skipped: 0,
            },
            app::PatchDiffLine {
                kind: app::PatchDiffLineKind::Added,
                line: Some(16),
                text: localized(
                    "      镜头放慢，雨丝清晰可见。",
                    "      The camera slows, making every streak of rain visible.",
                ),
                skipped: 0,
            },
            app::PatchDiffLine {
                kind: app::PatchDiffLineKind::Context,
                line: Some(17),
                text: "    </prompt>".to_owned(),
                skipped: 0,
            },
            app::PatchDiffLine {
                kind: app::PatchDiffLineKind::Context,
                line: Some(18),
                text: "    <camera>".to_owned(),
                skipped: 0,
            },
            app::PatchDiffLine {
                kind: app::PatchDiffLineKind::Context,
                line: Some(19),
                text: localized(
                    "      <movement>缓推</movement>",
                    "      <movement>slow push</movement>",
                ),
                skipped: 0,
            },
            app::PatchDiffLine {
                kind: app::PatchDiffLineKind::Gap,
                line: None,
                text: String::new(),
                skipped: 20,
            },
            app::PatchDiffLine {
                kind: app::PatchDiffLineKind::Context,
                line: Some(40),
                text: "    <dialogue>".to_owned(),
                skipped: 0,
            },
            app::PatchDiffLine {
                kind: app::PatchDiffLineKind::Context,
                line: Some(41),
                text: localized(
                    "      <line speaker=\"旁白\">雨声渐大</line>",
                    "      <line speaker=\"voiceover\">The rain grows louder</line>",
                ),
                skipped: 0,
            },
            app::PatchDiffLine {
                kind: app::PatchDiffLineKind::Context,
                line: Some(42),
                text: localized(
                    "      <line speaker=\"旁白\">霓虹闪烁</line>",
                    "      <line speaker=\"voiceover\">Neon flickers</line>",
                ),
                skipped: 0,
            },
            app::PatchDiffLine {
                kind: app::PatchDiffLineKind::Removed,
                line: Some(42),
                text: localized("      （无）", "      (none)"),
                skipped: 0,
            },
            app::PatchDiffLine {
                kind: app::PatchDiffLineKind::Added,
                line: Some(43),
                text: localized(
                    "      她说：“今晚的雨，像是为这场告别准备的。”",
                    "      She says: \"Tonight's rain feels like it was saved for this goodbye.\"",
                ),
                skipped: 0,
            },
            app::PatchDiffLine {
                kind: app::PatchDiffLineKind::Added,
                line: Some(44),
                text: localized(
                    "      他把伞递了过去。",
                    "      He holds out his umbrella.",
                ),
                skipped: 0,
            },
            app::PatchDiffLine {
                kind: app::PatchDiffLineKind::Context,
                line: Some(45),
                text: "    </dialogue>".to_owned(),
                skipped: 0,
            },
            app::PatchDiffLine {
                kind: app::PatchDiffLineKind::Context,
                line: Some(46),
                text: "  </shot>".to_owned(),
                skipped: 0,
            },
        ];
        let mut script = app::PatchFileView::new("docs/script.md", 1, 1);
        script.change = app::PatchFileChange::Updated;
        script.diff = vec![
            app::PatchDiffLine {
                kind: app::PatchDiffLineKind::Context,
                line: Some(8),
                text: localized("### 第三场 · 雨夜街头", "### Scene 3 · Rainy night street"),
                skipped: 0,
            },
            app::PatchDiffLine {
                kind: app::PatchDiffLineKind::Context,
                line: Some(9),
                text: String::new(),
                skipped: 0,
            },
            app::PatchDiffLine {
                kind: app::PatchDiffLineKind::Removed,
                line: Some(10),
                text: localized(
                    "林夏冒雨穿过街道，头也不回。",
                    "Lin Xiao crosses the street in the rain without looking back.",
                ),
                skipped: 0,
            },
            app::PatchDiffLine {
                kind: app::PatchDiffLineKind::Added,
                line: Some(10),
                text: localized(
                    "林夏撑起黑伞走进雨夜，在霓虹下缓缓回头。",
                    "Lin Xiao opens a black umbrella, steps into the rainy night, and slowly turns back under the neon glow.",
                ),
                skipped: 0,
            },
            app::PatchDiffLine {
                kind: app::PatchDiffLineKind::Context,
                line: Some(11),
                text: localized(
                    "镜头跟随她的脚步，雨声渐强。",
                    "The camera follows her steps as the rain builds.",
                ),
                skipped: 0,
            },
        ];
        let mut notes = app::PatchFileView::new("docs/rain-night-notes.md", 4, 0);
        notes.change = app::PatchFileChange::Added;
        notes.diff = vec![
            app::PatchDiffLine {
                kind: app::PatchDiffLineKind::Added,
                line: Some(1),
                text: localized("# 雨夜镜头备注", "# Rainy night shot notes"),
                skipped: 0,
            },
            app::PatchDiffLine {
                kind: app::PatchDiffLineKind::Added,
                line: Some(2),
                text: String::new(),
                skipped: 0,
            },
            app::PatchDiffLine {
                kind: app::PatchDiffLineKind::Added,
                line: Some(3),
                text: localized(
                    "- 积水倒影需要保留霓虹色。",
                    "- Keep neon colors in the puddle reflections.",
                ),
                skipped: 0,
            },
            app::PatchDiffLine {
                kind: app::PatchDiffLineKind::Added,
                line: Some(4),
                text: localized(
                    "- 对白保持克制，不要解释告别。",
                    "- Keep the dialogue restrained; do not explain the goodbye.",
                ),
                skipped: 0,
            },
        ];
        let patch_approval =
            app::PatchApproval::new("snapshot-call-patch", vec![shot, script, notes]).with_reason(
                localized(
                    "更新雨夜分镜提示词并同步脚本文本",
                    "Update rainy night shot prompt and sync script text",
                ),
            );
        let mut approvals = vec![app::PendingApproval::for_snapshot(
            app::ApprovalId::from_host("snapshot-approval-patch"),
            app::ApprovalRequest::AgentPatch {
                approval: patch_approval,
            },
        )];
        if include_command_and_question {
            let command_approval = app::CommandApproval::new(
                "snapshot-call-cmd",
                vec![
                    "openflow-export".to_owned(),
                    "--check".to_owned(),
                    "nodes/shot.xml".to_owned(),
                ],
                "openflow-semantic-sample",
            )
            .with_reason(if zh {
                "执行镜头导出完整性校验"
            } else {
                "Run shot export integrity check"
            });
            approvals.push(app::PendingApproval::for_snapshot(
                app::ApprovalId::from_host("snapshot-approval-cmd"),
                app::ApprovalRequest::AgentCommand {
                    approval: command_approval,
                },
            ));
        }
        self.approvals = approvals;
        if include_command_and_question {
            let question_id = app::QuestionId::from_host("snapshot-question-1");
            let question_request = snapshot_structured_question_request(zh);
            self.questions = vec![app::PendingQuestion::for_snapshot(
                question_id.clone(),
                question_request,
            )];
            self.question_answers = QuestionAnswers::default();
            self.question_drafts.clear();
            let mut draft = QuestionDraft::default();
            draft.values.insert(
                "look".to_owned(),
                serde_json::Value::String("rain_coat".to_owned()),
            );
            draft.focused_option = Some(0);
            self.question_drafts.insert(question_id.clone(), draft);
            self.question_focuses.clear();
            self.question_focuses.insert(question_id, cx.focus_handle());
            self.viewport.update(cx, |_, cx| cx.notify());
        }
        self.composer.update(cx, |composer, cx| {
            composer.set_semantic_snapshot(semantic, cx);
            composer.set_value("", window, cx);
            composer.seed_default_mention("@{linxiao}", default_label, cx);
            composer.set_context_usage(
                Some(ContextUsage {
                    tokens: 21_400,
                    base_estimated: 21_400,
                    plugin_injected: 0,
                    context_window: 200_000,
                    model_context_window: 200_000,
                    session_context_limit: app::ContextLimit::Auto,
                    input_budget: 168_000,
                    compact_at: 152_000,
                    percent: 10.7,
                }),
                cx,
            );
            composer.set_running(true, cx);
            composer.set_plugin_processing(false, cx);
        });
        cx.notify();
    }

    pub(crate) fn snapshot_seed_structured_question(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.snapshot_seed_approval_and_question(window, cx);
        self.approvals.clear();
        cx.notify();
    }

    pub(crate) fn snapshot_seed_plugin_commands(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let zh = rust_i18n::locale().starts_with("zh");
        self.history_open = false;
        self.parent_file = None;
        self.approvals.clear();
        self.approval_answers = ApprovalAnswers::default();
        self.questions.clear();
        self.question_answers = QuestionAnswers::default();
        self.question_drafts.clear();
        self.question_focuses.clear();
        self.plugin_session = app::PluginSessionView::default();
        let semantic = self.app_state.read(cx).semantic_snapshot().cloned();
        self.transcript.update(cx, |transcript, cx| {
            transcript.set_semantic_snapshot(semantic.clone(), cx);
            transcript.snapshot_show_empty(cx);
        });
        let commands = vec![
            PluginCommand::new(
                "Prompt Kit",
                "prompt-kit",
                "mode",
                if zh { "切换模式" } else { "Switch mode" },
                if zh {
                    "在严谨与创意模式之间切换当前会话的写作风格"
                } else {
                    "Switch the current session between strict and creative writing modes"
                },
            ),
            PluginCommand::new(
                "Prompt Kit",
                "prompt-kit",
                "rewrite",
                if zh { "改写分镜" } else { "Rewrite storyboard" },
                if zh {
                    "按 Prompt Kit 的模板改写当前分镜文字"
                } else {
                    "Rewrite the current storyboard text with the Prompt Kit template"
                },
            ),
        ];
        let skills = vec![
            app::SkillEntry {
                name: "storyboard".to_owned(),
                display_name: if zh {
                    "分镜写作".to_owned()
                } else {
                    "Storyboard writing".to_owned()
                },
                description: if zh {
                    "把场景拆成可直接生成的镜头分镜".to_owned()
                } else {
                    "Break a scene into shot-by-shot storyboard panels".to_owned()
                },
                location: "builtin://storyboard/SKILL.md".to_owned(),
                disable_model_invocation: false,
                source: app::ResourceSource::Builtin,
            },
            app::SkillEntry {
                name: "continuity".to_owned(),
                display_name: if zh {
                    "连贯性检查".to_owned()
                } else {
                    "Continuity check".to_owned()
                },
                description: if zh {
                    "核对角色外观与场景设定是否一致".to_owned()
                } else {
                    "Check character and location details stay consistent".to_owned()
                },
                location: "builtin://continuity/SKILL.md".to_owned(),
                disable_model_invocation: false,
                source: app::ResourceSource::Builtin,
            },
        ];
        self.composer.update(cx, |composer, cx| {
            composer.set_semantic_snapshot(semantic, cx);
            composer.snapshot_configure_plugin_commands(commands, skills, cx);
            composer.set_value("", window, cx);
            composer.clear_pending_mentions(cx);
            composer.set_context_usage(
                Some(ContextUsage {
                    tokens: 18_240,
                    base_estimated: 18_240,
                    plugin_injected: 0,
                    context_window: 200_000,
                    model_context_window: 200_000,
                    session_context_limit: app::ContextLimit::Auto,
                    input_budget: 168_000,
                    compact_at: 152_000,
                    percent: 9.12,
                }),
                cx,
            );
            composer.set_running(false, cx);
            composer.set_plugin_processing(false, cx);
            composer.snapshot_open_slash_picker(window, cx);
        });
        cx.notify();
    }

    pub(crate) fn snapshot_seed_plugin_processing(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.snapshot_seed_conversation(window, cx);
        self.plugin_session = app::PluginSessionView::default();
        self.composer.update(cx, |composer, cx| {
            composer.set_value("", window, cx);
            composer.clear_pending_mentions(cx);
            composer.set_running(false, cx);
            composer.set_plugin_processing(true, cx);
        });
        cx.notify();
    }

    pub(crate) fn snapshot_seed_plugin_transcript(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.history_open = false;
        self.parent_file = None;
        self.approvals.clear();
        self.approval_answers = ApprovalAnswers::default();
        self.questions.clear();
        self.question_answers = QuestionAnswers::default();
        self.question_drafts.clear();
        self.question_focuses.clear();
        let semantic = self.app_state.read(cx).semantic_snapshot().cloned();
        let default_label = semantic
            .as_ref()
            .and_then(|snapshot| reference_display_name(snapshot.core(), "@{linxiao}"))
            .unwrap_or_else(|| "linxiao".to_owned());
        self.plugin_session = app::PluginSessionView {
            participants: vec![
                app::PluginSessionParticipant {
                    plugin_id: "example.assistant".to_owned(),
                    plugin_name: "Prompt Kit".to_owned(),
                },
                app::PluginSessionParticipant {
                    plugin_id: "example.notes".to_owned(),
                    plugin_name: "Scene Notes".to_owned(),
                },
            ],
            replace_all: Some(app::PluginSessionParticipant {
                plugin_id: "example.assistant".to_owned(),
                plugin_name: "Prompt Kit".to_owned(),
            }),
            dropped: vec![app::PluginPromptDropView {
                plugin_id: "example.style-guard".to_owned(),
                plugin_name: "Style Guard".to_owned(),
                reason: "budget".to_owned(),
            }],
        };
        self.transcript.update(cx, |transcript, cx| {
            transcript.set_semantic_snapshot(semantic.clone(), cx);
            transcript.snapshot_show_plugin_conversation(cx);
        });
        self.composer.update(cx, |composer, cx| {
            composer.set_semantic_snapshot(semantic, cx);
            composer.set_value("", window, cx);
            composer.seed_default_mention("@{linxiao}", default_label, cx);
            composer.set_context_usage(
                Some(ContextUsage {
                    tokens: 21_860,
                    base_estimated: 21_860,
                    plugin_injected: 0,
                    context_window: 200_000,
                    model_context_window: 200_000,
                    session_context_limit: app::ContextLimit::Auto,
                    input_budget: 168_000,
                    compact_at: 152_000,
                    percent: 10.93,
                }),
                cx,
            );
            composer.set_running(false, cx);
            composer.set_plugin_processing(false, cx);
        });
        cx.notify();
    }

    pub(crate) fn snapshot_seed_plugin_tool_approval(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let zh = rust_i18n::locale().starts_with("zh");
        self.history_open = false;
        self.parent_file = None;
        self.questions.clear();
        self.question_answers = QuestionAnswers::default();
        self.question_drafts.clear();
        self.question_focuses.clear();
        self.plugin_session = app::PluginSessionView::default();
        let semantic = self.app_state.read(cx).semantic_snapshot().cloned();
        let default_label = semantic
            .as_ref()
            .and_then(|snapshot| reference_display_name(snapshot.core(), "@{linxiao}"))
            .unwrap_or_else(|| "linxiao".to_owned());
        let user_text = if zh {
            "把 Prompt Kit 整理好的雨夜分镜备注写入分镜文件。"
        } else {
            "Write the rainy-night storyboard notes prepared by Prompt Kit into the storyboard files."
        };
        let assistant_text = if zh {
            "我会先确认写入分镜备注所需的插件工具调用。"
        } else {
            "I will first confirm the plugin tool call needed to write the storyboard notes."
        };
        self.transcript.update(cx, |transcript, cx| {
            transcript.set_semantic_snapshot(semantic.clone(), cx);
            transcript.snapshot_show_conversation(user_text, assistant_text, cx);
        });
        let scene = if zh { "雨夜客栈" } else { "Rainy inn" };
        let beats = if zh {
            ["推门", "回头", "雨声渐强"]
        } else {
            ["Door opens", "Turns back", "Rain builds"]
        };
        let style = if zh {
            "青色布衣，暖黄灯笼"
        } else {
            "Cyan linen robe, warm lantern light"
        };
        let arguments = serde_json::to_string_pretty(&serde_json::json!({
            "scene": scene,
            "beats": beats,
            "style": style,
        }))
        .unwrap_or_else(|_| "{}".to_owned());
        let approval = app::PluginToolApproval::new(
            "snapshot-call-plugin-tool",
            "example.assistant",
            "Prompt Kit",
            "update_storyboard_notes",
            arguments,
            app::ToolAccess::Mutating,
        );
        self.approvals = vec![app::PendingApproval::for_snapshot(
            app::ApprovalId::from_host("snapshot-approval-plugin-tool"),
            app::ApprovalRequest::AgentPluginTool { approval },
        )];
        self.approval_answers = ApprovalAnswers::default();
        self.composer.update(cx, |composer, cx| {
            composer.set_semantic_snapshot(semantic, cx);
            composer.set_value("", window, cx);
            composer.seed_default_mention("@{linxiao}", default_label, cx);
            composer.set_context_usage(
                Some(ContextUsage {
                    tokens: 21_400,
                    base_estimated: 21_400,
                    plugin_injected: 0,
                    context_window: 200_000,
                    model_context_window: 200_000,
                    session_context_limit: app::ContextLimit::Auto,
                    input_budget: 168_000,
                    compact_at: 152_000,
                    percent: 10.7,
                }),
                cx,
            );
            composer.set_running(true, cx);
            composer.set_plugin_processing(false, cx);
        });
        cx.notify();
    }

    pub(crate) fn snapshot_conversation_ready(&self, cx: &App) -> bool {
        self.transcript.read(cx).rows().len() > 1
    }

    pub fn refresh_templates(&mut self, cx: &mut Context<Self>) {
        self.load_templates(cx);
    }

    pub fn attach_template(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(entry) = self
            .templates
            .iter()
            .find(|entry| entry.id() == id)
            .cloned()
        {
            self.composer.update(cx, |composer, cx| {
                composer.attach_template(&entry, window, cx);
            });
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        let project_generation = self.project_generation;
        let id = id.to_owned();
        cx.spawn_in(window, async move |this, cx| {
            let Ok(document) = handle.read_template(&id).await else {
                return;
            };
            let entry = document.entry().clone();
            if let Err(error) = cx.update(|window, cx| {
                if let Some(panel) = this.upgrade() {
                    panel.update(cx, |panel, cx| {
                        if panel.project_generation != project_generation {
                            return;
                        }
                        panel.composer.update(cx, |composer, cx| {
                            composer.attach_template(&entry, window, cx);
                        });
                    });
                }
            }) {
                logging::warn!(reason = ?error, "agent panel template attach dropped");
            }
        })
        .detach();
    }

    fn load_skills(&mut self, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        let project_generation = self.project_generation;
        cx.spawn(async move |this, cx| {
            let result = handle.list_skills().await;
            if let Err(error) = this.update(cx, |panel, cx| {
                if panel.project_generation != project_generation {
                    return;
                }
                match result {
                    Ok(skills) => {
                        panel
                            .composer
                            .update(cx, |composer, cx| composer.set_skills(skills.clone(), cx));
                        panel
                            .transcript
                            .update(cx, |model, cx| model.set_skills(skills, cx));
                    }
                    Err(error) => logging::warn!(
                        code = error.code().as_str(),
                        "skill catalog unavailable for tool rows"
                    ),
                }
            }) {
                logging::warn!(reason = ?error, "agent panel released before skills loaded");
            }
        })
        .detach();
    }

    fn load_templates(&mut self, cx: &mut Context<Self>) {
        self.templates_generation = self.templates_generation.wrapping_add(1);
        let generation = self.templates_generation;
        let handle = self.app_state.read(cx).handle().clone();
        self.templates_task = Some(cx.spawn(async move |this, cx| {
            let Ok(templates) = handle.list_templates().await else {
                return;
            };
            if let Err(error) = this.update(cx, |panel, cx| {
                if panel.templates_generation != generation {
                    return;
                }
                panel.templates = templates.clone();
                panel
                    .composer
                    .update(cx, |composer, cx| composer.set_templates(templates, cx));
            }) {
                logging::warn!(reason = ?error, "agent panel released before templates loaded");
            }
        }));
    }

    fn query_mentions(
        &mut self,
        request_id: u64,
        scope: app::MentionScope,
        text: String,
        cx: &mut Context<Self>,
    ) {
        let handle = self.app_state.read(cx).handle().clone();
        self.mention_query_task = Some(cx.spawn(async move |this, cx| {
            let mut query = app::MentionQuery::new(scope).with_limit(20);
            if !text.trim().is_empty() {
                query = query.with_text(text);
            }
            let items = match handle.mention_candidates(query).await {
                Ok(page) => page.items().to_vec(),
                Err(error) => {
                    logging::warn!(
                        code = error.code().as_str(),
                        "mention candidates query failed"
                    );
                    Vec::new()
                }
            };
            if let Err(error) = this.update(cx, |panel, cx| {
                panel.composer.update(cx, |composer, cx| {
                    composer.apply_remote_mentions(request_id, items, cx);
                });
            }) {
                logging::warn!(reason = ?error, "agent panel released before mention query finished");
            }
        }));
    }

    pub fn jump_to_approval(&mut self, approval_id: &app::ApprovalId, cx: &mut Context<Self>) {
        if self
            .approvals
            .iter()
            .any(|approval| approval.id() == approval_id)
        {
            self.transcript
                .update(cx, |transcript, cx| transcript.jump_to_latest(cx));
            cx.notify();
        }
    }

    fn refresh_approvals(&mut self, cx: &mut Context<Self>) {
        self.approvals = self.app_state.read(cx).approvals().to_vec();
        self.approval_answers.retain(&self.approvals);
    }

    fn refresh_questions(&mut self, cx: &mut Context<Self>) {
        self.questions = self.app_state.read(cx).questions().to_vec();
        self.question_answers.retain(&self.questions);
        self.question_drafts
            .retain(|id, _| self.questions.iter().any(|question| question.id() == id));
        self.question_focuses
            .retain(|id, _| self.questions.iter().any(|question| question.id() == id));
        let focus_ids = self
            .questions
            .iter()
            .map(|question| question.id().clone())
            .collect::<Vec<_>>();
        for id in focus_ids {
            if !self.question_focuses.contains_key(&id) {
                self.question_focuses.insert(id.clone(), cx.focus_handle());
            }
            self.question_drafts.entry(id).or_default();
        }
        self.viewport.update(cx, |_, cx| cx.notify());
    }

    fn answer(
        &mut self,
        approval: app::PendingApproval,
        choice: ApprovalChoice,
        cx: &mut Context<Self>,
    ) {
        let id = approval.id().clone();
        if !self.approval_answers.begin(&id) {
            return;
        }
        cx.notify();
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            let result = match choice {
                ApprovalChoice::Decide(decision) => handle.answer_approval(id.clone(), decision),
                ApprovalChoice::AllowAllSandboxed => {
                    handle.approve_all_sandboxed_for_session(id.clone())
                }
            };
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    panel.finish_approval_answer(&id, choice, result, cx);
                });
            }
        })
        .detach();
    }

    fn finish_approval_answer(
        &mut self,
        id: &app::ApprovalId,
        choice: ApprovalChoice,
        result: Result<(), app::AppError>,
        cx: &mut Context<Self>,
    ) {
        let succeeded = result.is_ok();
        if let Some(error) = self.approval_answers.finish(id, result) {
            self.report_error(error, cx);
        }
        if succeeded {
            match choice {
                ApprovalChoice::Decide(_) => {}
                ApprovalChoice::AllowAllSandboxed => {
                    if let Some(session) = self.session.clone() {
                        let policy = self
                            .app_state
                            .read(cx)
                            .handle()
                            .agent_session_approval_policy(&session);
                        if policy == AgentApprovalPolicy::ApproveForMe {
                            self.prefs.update(cx, |prefs, cx| {
                                prefs.set_agent_approval_policy(policy, cx);
                            });
                            self.composer.update(cx, |composer, cx| {
                                composer.set_approval_policy(policy, cx);
                            });
                        }
                    }
                }
            }
        }
        cx.notify();
    }

    fn report_error(&mut self, error: app::AppError, cx: &mut Context<Self>) {
        self.retry_task = None;
        let retry_remaining = retry_seconds(&error);
        self.error = Some(ChatError {
            error,
            retry_remaining,
        });
        if retry_remaining.is_some() {
            self.retry_task = Some(retry_countdown(cx));
        }
        cx.notify();
    }

    fn dismiss_error(&mut self, cx: &mut Context<Self>) {
        self.retry_task = None;
        self.error = None;
        cx.notify();
    }

    fn clear_stale_run_error(&mut self) {
        let stale = self.error.as_ref().is_some_and(|chat_error| {
            matches!(
                chat_error.error.code().as_str(),
                "agent.run_active" | "agent.run_not_found"
            )
        });
        if stale {
            self.retry_task = None;
            self.error = None;
        }
    }

    fn refreshed_selection(
        &self,
        saved: Option<&app::ModelSelection>,
        cx: &App,
    ) -> Option<app::ModelSelection> {
        saved.map(|saved| {
            self.composer
                .read(cx)
                .refresh_selection(saved)
                .unwrap_or_else(|| saved.clone())
        })
    }

    fn retry(&mut self, cx: &mut Context<Self>) {
        let Some(last) = self.last_message.clone() else {
            return;
        };
        self.retry_task = None;
        self.error = None;
        let selection = self.refreshed_selection(last.selection.as_ref(), cx);
        self.send(last.text, last.mentions, selection, cx);
    }

    fn continue_limited_run(&mut self, cx: &mut Context<Self>) {
        let saved = self
            .last_message
            .as_ref()
            .and_then(|last| last.selection.as_ref());
        let fallback = self.refreshed_selection(saved, cx);
        let selection = self
            .composer
            .read(cx)
            .selection()
            .or(fallback)
            .or_else(|| self.default_selection.clone());
        let prompt = t!("agent.continue.prompt").into_owned();
        self.retry_task = None;
        self.error = None;
        self.send(prompt, Vec::new(), selection, cx);
    }

    fn locate_mention(&mut self, mention: app::AgentMention, cx: &mut Context<Self>) {
        cx.emit(LocateMention(mention));
    }

    fn open_reference_details(
        &mut self,
        source: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.composer.read(cx).input().cloned() else {
            return;
        };
        if editor.read(cx).is_composing() {
            return;
        }
        let Some(anchor) = editor.update(cx, |editor, cx| editor.track_reference(&source, cx))
        else {
            return;
        };
        let scope = self.app_state.read(cx).active_canvas_scope();
        self.reference_details.update(cx, |details, cx| {
            details.set_scope(scope, cx);
            details.open(source, ReferenceAnchor::tracking(anchor), window, cx);
        });
    }

    fn jump_from_chip(&mut self, source: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.composer.read(cx).input().cloned() else {
            return;
        };
        if editor.read(cx).is_composing() {
            return;
        }
        let scope = self.app_state.read(cx).active_canvas_scope();
        let resolution = self
            .app_state
            .read(cx)
            .semantic_snapshot()
            .map(|snapshot| snapshot.resolve_reference_in_scope(&scope, &source));
        if resolution.as_ref().is_some_and(|result| result.is_ok()) {
            self.jump_from_details(source, window, cx);
            return;
        }
        self.open_reference_details(source, window, cx);
    }

    fn edit_reference(
        &mut self,
        source: String,
        replacement: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.composer.read(cx).input().cloned() else {
            return;
        };
        match apply_reference_edit(&editor, &source, &replacement, window, cx) {
            Ok(true) => {}
            Ok(false) => return,
            Err(error) => {
                logging::warn!(reason = ?error, "composer reference edit refused");
                return;
            }
        }
        self.composer
            .update(cx, |composer, cx| composer.refresh_references(cx));
        let anchor = editor.update(cx, |editor, cx| editor.track_reference(&replacement, cx));
        match anchor {
            Some(anchor) => self.reference_details.update(cx, |details, cx| {
                details.retarget(replacement, Some(ReferenceAnchor::tracking(anchor)), cx);
            }),
            None => {
                self.close_reference_details(cx);
                self.restore_reference_focus_without_reveal(replacement, window, cx);
            }
        }
    }

    fn jump_from_details(&mut self, source: String, window: &mut Window, cx: &mut Context<Self>) {
        self.close_reference_details(cx);
        self.restore_reference_focus(source.clone(), window, cx);
        let scope = self.app_state.read(cx).active_canvas_scope();
        cx.emit(LocateReference::new(source, scope));
    }

    fn restore_reference_focus(
        &mut self,
        source: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.composer.read(cx).input().cloned() else {
            return;
        };
        editor.update(cx, |editor, cx| {
            editor.focus_reference(&source, window, cx);
        });
    }

    fn restore_reference_focus_without_reveal(
        &mut self,
        source: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.composer.read(cx).input().cloned() else {
            return;
        };
        editor.update(cx, |editor, cx| {
            if !editor.focus_reference_without_reveal(&source, window, cx) {
                editor.focus(window, cx);
            }
        });
    }

    fn clear_tracked_reference(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.composer.read(cx).input().cloned() else {
            return;
        };
        editor.update(cx, |editor, cx| editor.clear_tracked_reference(cx));
    }

    fn close_reference_details(&mut self, cx: &mut Context<Self>) {
        self.clear_tracked_reference(cx);
        self.reference_details
            .update(cx, |details, cx| details.close(cx));
    }

    fn prompt_help_node(&self) -> Option<app::SymbolId> {
        let file = self
            .session
            .as_ref()
            .map(|session| session.file())
            .or(self.current_file.as_ref())?;
        file.prompt_help_node()
            .and_then(|node| app::SymbolId::parse(node).ok())
    }

    fn refresh_prompt_help_session(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.session.clone() else {
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        let generation = self.generation;
        let project_generation = self.project_generation;
        cx.spawn(async move |this, cx| {
            let Ok((snapshot, _stream)) = handle.subscribe_agent_session(&session).await else {
                return;
            };
            let load = this.update(cx, |panel, cx| {
                if !panel.is_current_generation(generation, project_generation) {
                    return None;
                }
                Some(panel.transcript.update(cx, |model, cx| {
                    model.load_snapshot(snapshot, cx)
                }))
            });
            match load {
                Ok(Some(task)) => {
                    task.await;
                }
                Ok(None) => {}
                Err(error) => {
                    logging::warn!(reason = ?error, "agent panel released before prompt help snapshot");
                }
            }
        })
        .detach();
    }

    fn apply_prompt_proposal(&mut self, proposal: app::PromptProposal, cx: &mut Context<Self>) {
        let Some(session) = self.session.clone() else {
            return;
        };
        let call_id = proposal.call_id().to_owned();
        if self.transcript.read(cx).prompt_proposal_busy(&call_id) {
            return;
        }
        let node = proposal.node().clone();
        let live_prompt = {
            let state = self.app_state.read(cx);
            let snapshot = state.semantic_snapshot().cloned();
            live_prompt_for_node(
                &state,
                snapshot.as_deref().map(|snapshot| snapshot.core()),
                &node,
            )
        };
        let handle = self.app_state.read(cx).handle().clone();
        let generation = self.generation;
        let project_generation = self.project_generation;
        self.transcript.update(cx, |model, cx| {
            model.set_prompt_proposal_busy(call_id.clone(), true, cx);
        });
        cx.spawn(async move |this, cx| {
            let result = handle
                .accept_prompt_help_proposal(&session, node.clone(), call_id.clone(), live_prompt)
                .await;
            if let Err(error) = this.update(cx, |panel, cx| {
                if !panel.is_current_generation(generation, project_generation) {
                    return;
                }
                panel.transcript.update(cx, |model, cx| {
                    model.set_prompt_proposal_busy(call_id.clone(), false, cx);
                });
                match result {
                    Ok(_) => {
                        panel.app_state.update(cx, |state, cx| {
                            state.clear_prompt_draft(&node, cx);
                        });
                        panel.refresh_prompt_help_session(cx);
                    }
                    Err(error) => panel.report_error(error, cx),
                }
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "agent panel released before proposal apply");
            }
        })
        .detach();
    }

    fn discard_prompt_proposal(&mut self, proposal: app::PromptProposal, cx: &mut Context<Self>) {
        let Some(session) = self.session.clone() else {
            return;
        };
        let call_id = proposal.call_id().to_owned();
        if self.transcript.read(cx).prompt_proposal_busy(&call_id) {
            return;
        }
        let node = proposal.node().clone();
        let handle = self.app_state.read(cx).handle().clone();
        let generation = self.generation;
        let project_generation = self.project_generation;
        self.transcript.update(cx, |model, cx| {
            model.set_prompt_proposal_busy(call_id.clone(), true, cx);
        });
        cx.spawn(async move |this, cx| {
            let result = handle
                .discard_prompt_help_proposal(&session, node.clone(), call_id.clone())
                .await;
            if let Err(error) = this.update(cx, |panel, cx| {
                if !panel.is_current_generation(generation, project_generation) {
                    return;
                }
                panel.transcript.update(cx, |model, cx| {
                    model.set_prompt_proposal_busy(call_id.clone(), false, cx);
                });
                match result {
                    Ok(_) => panel.refresh_prompt_help_session(cx),
                    Err(error) => panel.report_error(error, cx),
                }
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "agent panel released before proposal discard");
            }
        })
        .detach();
    }

    fn refresh_plugin_commands(&mut self, cx: &mut Context<Self>) {
        let commands = self.app_state.read(cx).handle().assistant_commands();
        self.composer
            .update(cx, |composer, cx| composer.set_plugin_commands(commands, cx));
    }

    fn run_plugin_command(
        &mut self,
        short_name: String,
        name: String,
        args: String,
        cx: &mut Context<Self>,
    ) {
        let handle = self.app_state.read(cx).handle().clone();
        let session_id = self
            .session
            .as_ref()
            .map(|session| session.session_id().as_str().to_owned())
            .unwrap_or_default();
        let generation = self.generation;
        let project_generation = self.project_generation;
        let window_handle = self.window_handle;
        let composer = self.composer.clone();
        cx.spawn(async move |this, cx| {
            let result = handle
                .run_assistant_command(session_id, short_name, name, args)
                .await;
            let current = this
                .read_with(cx, |panel, _| {
                    panel.is_current_generation(generation, project_generation)
                })
                .unwrap_or(false);
            if let Err(error) = window_handle.update(cx, move |_, window, cx| {
                if current {
                    composer.update(cx, |composer, cx| {
                        composer.apply_plugin_command_result(result, window, cx);
                    });
                } else {
                    composer.update(cx, |composer, cx| composer.reset_command_state(cx));
                }
            }) {
                logging::warn!(
                    reason = ?error,
                    "agent panel released before plugin command result"
                );
            }
        })
        .detach();
    }

    fn finish_pending_send(&mut self, cx: &mut Context<Self>) {
        self.pending_send_serial = None;
        self.pending_send_cancel = None;
        self.send_delay_task = None;
        self.composer.update(cx, |composer, cx| {
            composer.set_plugin_processing(false, cx);
        });
    }

    fn cancel_pending_send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending_send_serial.take().is_none() {
            return;
        }
        if let Some(cancel) = self.pending_send_cancel.take() {
            cancel.cancel();
        }
        self.pending_send_task = None;
        self.send_delay_task = None;
        self.submit_serial = self.submit_serial.wrapping_add(1);
        self.session_running = false;
        self.clear_activity();
        let draft = self.last_message.take().map(|message| PendingDraft {
            text: message.text,
            mentions: message.mentions,
        });
        self.composer.update(cx, |composer, cx| {
            composer.set_plugin_processing(false, cx);
            composer.set_running(false, cx);
            if let Some(draft) = draft {
                composer.restore_draft(draft.text, draft.mentions, window, cx);
            }
        });
        cx.notify();
    }

    fn set_replace_all_contribution(
        &mut self,
        participant: app::PluginSessionParticipant,
        enabled: bool,
        cx: &mut Context<Self>,
    ) {
        let Ok(plugin) = app::PluginId::parse(&participant.plugin_id) else {
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        let generation = self.generation;
        let project_generation = self.project_generation;
        let window_handle = self.window_handle;
        if enabled {
            self.plugin_session.replace_all = Some(participant.clone());
        } else {
            self.plugin_session.replace_all = None;
        }
        cx.notify();
        cx.spawn(async move |this, cx| {
            match handle
                .set_plugin_assistant_contribution(
                    &plugin,
                    app::AssistantContribution::ReplaceAll,
                    enabled,
                )
                .await
            {
                Ok(_) => {
                    if !enabled {
                        let panel = this.clone();
                        let undo_participant = participant.clone();
                        if let Err(error) = window_handle.update(cx, move |_, window, cx| {
                            let message = t!(
                                "agent.plugin.replace_all_turned_off",
                                plugin = participant.plugin_name.as_str()
                            )
                            .into_owned();
                            Toast::success(message)
                                .action(t!("agent.plugin.undo").into_owned(), move |_, cx| {
                                    if let Some(panel) = panel.upgrade() {
                                        panel.update(cx, |panel, cx| {
                                            panel.set_replace_all_contribution(
                                                undo_participant.clone(),
                                                true,
                                                cx,
                                            );
                                        });
                                    }
                                })
                                .push(window, cx);
                        }) {
                            logging::warn!(
                                reason = ?error,
                                "agent panel released before replace-all toast"
                            );
                        }
                    }
                }
                Err(error) => {
                    if let Err(update) = this.update(cx, move |panel, cx| {
                        if !panel.is_current_generation(generation, project_generation) {
                            return;
                        }
                        if enabled {
                            panel.plugin_session.replace_all = None;
                        } else {
                            panel.plugin_session.replace_all = Some(participant);
                        }
                        panel.report_error(error, cx);
                        cx.notify();
                    }) {
                        logging::warn!(
                            reason = ?update,
                            "agent panel released before replace-all update"
                        );
                    }
                }
            }
        })
        .detach();
    }

    fn send(
        &mut self,
        text: String,
        mentions: Vec<PendingMention>,
        selection: Option<app::ModelSelection>,
        cx: &mut Context<Self>,
    ) {
        if text.trim().is_empty() && mentions.is_empty() {
            return;
        }
        let message = LastMessage {
            text,
            mentions,
            selection,
        };
        let Some(session) = self.session.clone() else {
            self.enqueue_local(message);
            if !self.opening {
                self.open_session(cx);
            }
            cx.notify();
            return;
        };
        if let Some(rewind) = self.rewind.take() {
            if self.session_running || self.stopping || self.opening || self.session_readonly {
                let window_handle = self.window_handle;
                let composer = self.composer.clone();
                let draft = PendingDraft {
                    text: message.text,
                    mentions: message.mentions,
                };
                cx.spawn(async move |_, cx| {
                    restore_draft(window_handle, &composer, draft, cx);
                })
                .detach();
                self.rewind = Some(rewind);
                return;
            }
            self.submit_rewind(session, rewind, message, cx);
            return;
        }
        let prompt_help = self.prompt_help_node().is_some();
        if self.session_running || self.stopping || self.queue_recovering || self.run.is_some() {
            if !prompt_help && message.mentions.is_empty() && !self.queue_recovering {
                self.enqueue_runtime(session, message, cx);
            } else {
                self.enqueue_local(message);
                cx.notify();
            }
            return;
        }
        self.submit_message(session, message, cx);
    }

    fn enqueue_runtime(
        &mut self,
        session: app::SessionHandle,
        message: LastMessage,
        cx: &mut Context<Self>,
    ) {
        if self.queue_is_empty() {
            self.queue_collapsed = false;
        }
        let handle = self.app_state.read(cx).handle().clone();
        let generation = self.generation;
        let project_generation = self.project_generation;
        let selection = self
            .refreshed_selection(message.selection.as_ref(), cx)
            .or_else(|| self.default_selection.clone());
        self.retry_task = None;
        self.error = None;
        let fallback_message = message.clone();
        cx.spawn(async move |this, cx| {
            let request = app::AgentMessage::new(
                session,
                app::UserMessage::new(message.text.clone()),
                app::RunOptions {
                    delivery: Some(app::DeliveryMode::FollowUp),
                    selection,
                },
            );
            match handle.send_agent_message(request).await {
                Ok(_) => {}
                Err(error) if error.code().as_str() == "agent.run_active" => {
                    if let Err(update) = this.update(cx, |panel, cx| {
                        if !panel.is_current_generation(generation, project_generation) {
                            return;
                        }
                        panel.enqueue_local(fallback_message);
                        panel.dispatch_pending_prompt(cx);
                        cx.notify();
                    }) {
                        logging::warn!(reason = ?update, "agent panel released before queued retry");
                    }
                }
                Err(error) => {
                    release_failed_prompt(
                        this,
                        &message,
                        Some(error),
                        generation,
                        project_generation,
                        None,
                        true,
                        cx,
                    );
                }
            }
        })
        .detach();
        cx.notify();
    }

    fn submit_rewind(
        &mut self,
        session: app::SessionHandle,
        rewind: RewindTarget,
        message: LastMessage,
        cx: &mut Context<Self>,
    ) {
        let handle = self.app_state.read(cx).handle().clone();
        let generation = self.generation;
        let project_generation = self.project_generation;
        let selection = self
            .refreshed_selection(message.selection.as_ref(), cx)
            .or_else(|| self.default_selection.clone());
        self.retry_task = None;
        self.error = None;
        self.last_message = Some(LastMessage {
            text: message.text.clone(),
            mentions: message.mentions.clone(),
            selection: selection.clone(),
        });
        self.session_running = true;
        self.finished_turn = false;
        self.submit_serial = self.submit_serial.wrapping_add(1);
        let submit_serial = self.submit_serial;
        let stop_generation = self.stop_generation;
        self.composer
            .update(cx, |composer, cx| composer.set_running(true, cx));
        self.set_waiting_activity(cx);
        let fallback_message = message.clone();
        cx.spawn(async move |this, cx| {
            let mut resolved = Vec::with_capacity(message.mentions.len());
            for item in &message.mentions {
                if let Some(mention) = item.restored.clone() {
                    resolved.push(mention);
                    continue;
                }
                let Some(reference) = item.reference.clone() else {
                    continue;
                };
                match handle.resolve_mention(reference).await {
                    Ok(mention) => resolved.push(mention),
                    Err(error) => {
                        release_failed_rewind(
                            this.clone(),
                            &rewind,
                            &message,
                            Some(error),
                            generation,
                            project_generation,
                            Some((submit_serial, stop_generation)),
                            cx,
                        );
                        return;
                    }
                }
            }
            match this.update(cx, |panel, _cx| {
                panel.is_current_generation(generation, project_generation)
                    && panel.stop_generation == stop_generation
                    && panel.submit_serial == submit_serial
            }) {
                Ok(true) => {}
                Ok(false) => {
                    release_failed_rewind(
                        this.clone(),
                        &rewind,
                        &message,
                        None,
                        generation,
                        project_generation,
                        Some((submit_serial, stop_generation)),
                        cx,
                    );
                    return;
                }
                Err(error) => {
                    logging::warn!(reason = ?error, "panel released after mention resolution");
                    return;
                }
            }
            let message_payload = app::UserMessage::new(message.text.clone())
                .with_mentions(resolved)
                .with_attachments(rewind.attachments.clone());
            let result = handle
                .apply_agent_command(
                    &session,
                    app::AgentCommand::Rewind {
                        message_id: rewind.message_id.clone(),
                        message: message_payload,
                        options: app::RunOptions {
                            delivery: None,
                            selection,
                        },
                    },
                )
                .await;
            match result {
                Ok(app::AgentCommandResult::Started(run)) => {
                    let mut pending_run = Some(run);
                    if let Err(error) = this.update(cx, |panel, _cx| {
                        let Some(run) = pending_run.take() else {
                            return;
                        };
                        if !panel.is_current_generation(generation, project_generation)
                            || panel.stop_generation != stop_generation
                            || panel.submit_serial != submit_serial
                            || (panel.finished_turn && !panel.session_running)
                        {
                            run.cancel();
                            return;
                        }
                        panel.run = Some(run);
                    }) {
                        if let Some(run) = pending_run.take() {
                            run.cancel();
                        }
                        logging::warn!(reason = ?error, "agent panel released after rewind");
                    }
                }
                Ok(_) => {
                    release_failed_rewind(
                        this.clone(),
                        &rewind,
                        &fallback_message,
                        Some(app::AppError::new(app::ErrorCode::from_static(
                            "agent.run_failed",
                        ))),
                        generation,
                        project_generation,
                        Some((submit_serial, stop_generation)),
                        cx,
                    );
                }
                Err(error) => {
                    release_failed_rewind(
                        this.clone(),
                        &rewind,
                        &fallback_message,
                        Some(error),
                        generation,
                        project_generation,
                        Some((submit_serial, stop_generation)),
                        cx,
                    );
                }
            }
        })
        .detach();
        cx.notify();
    }

    fn submit_message(
        &mut self,
        session: app::SessionHandle,
        message: LastMessage,
        cx: &mut Context<Self>,
    ) {
        let handle = self.app_state.read(cx).handle().clone();
        let generation = self.generation;
        let project_generation = self.project_generation;
        let selection = self
            .refreshed_selection(message.selection.as_ref(), cx)
            .or_else(|| self.default_selection.clone());
        self.retry_task = None;
        self.error = None;
        self.rewind = None;
        self.last_message = Some(LastMessage {
            text: message.text.clone(),
            mentions: message.mentions.clone(),
            selection: selection.clone(),
        });
        self.session_running = true;
        self.finished_turn = false;
        self.submit_serial = self.submit_serial.wrapping_add(1);
        let submit_serial = self.submit_serial;
        self.pending_send_serial = Some(submit_serial);
        let send_cancel = app::CancellationToken::new();
        self.pending_send_cancel = Some(send_cancel.clone());
        self.pending_send_task = None;
        self.send_delay_task = None;
        let prompt_help_node = self.prompt_help_node();
        let show_processing =
            prompt_help_node.is_none() && has_active_before_turn_plugin(&handle);
        self.composer.update(cx, |composer, cx| {
            composer.set_running(true, cx);
            composer.set_plugin_processing(false, cx);
        });
        self.set_waiting_activity(cx);
        let prompt_help_turn = prompt_help_node.map(|node| {
            let live_prompt = {
                let state = self.app_state.read(cx);
                let snapshot = state.semantic_snapshot().cloned();
                live_prompt_for_node(
                    &state,
                    snapshot.as_deref().map(|snapshot| snapshot.core()),
                    &node,
                )
            };
            app::PromptHelpTurn::new(node, live_prompt, app::PromptHelpIntent::Refine)
        });
        let fallback_message = message.clone();
        let stop_generation = self.stop_generation;
        let send_task = cx.spawn(async move |this, cx| {
            let mut resolved = Vec::with_capacity(message.mentions.len());
            for item in &message.mentions {
                if let Some(mention) = item.restored.clone() {
                    resolved.push(mention);
                    continue;
                }
                let Some(reference) = item.reference.clone() else {
                    continue;
                };
                match handle.resolve_mention(reference).await {
                    Ok(mention) => resolved.push(mention),
                    Err(error) => {
                        release_failed_prompt(
                            this.clone(),
                            &message,
                            Some(error),
                            generation,
                            project_generation,
                            Some((submit_serial, stop_generation)),
                            false,
                            cx,
                        );
                        return;
                    }
                }
            }
            match this.update(cx, |panel, _cx| {
                panel.is_current_generation(generation, project_generation)
                    && panel.stop_generation == stop_generation
                    && panel.submit_serial == submit_serial
            }) {
                Ok(true) => {}
                Ok(false) => {
                    release_failed_prompt(
                        this.clone(),
                        &message,
                        None,
                        generation,
                        project_generation,
                        Some((submit_serial, stop_generation)),
                        false,
                        cx,
                    );
                    return;
                }
                Err(error) => {
                    logging::warn!(reason = ?error, "panel released after mention resolution");
                    return;
                }
            }
            let mut request = app::AgentMessage::new(
                session,
                app::UserMessage::new(message.text.clone()).with_mentions(resolved),
                app::RunOptions {
                    delivery: None,
                    selection,
                },
            );
            if let Some(turn) = prompt_help_turn {
                request = request.with_prompt_help(turn);
            }
            match handle
                .send_agent_message_cancellable(request, send_cancel)
                .await
            {
                Ok(run) => {
                    let mut pending_run = Some(run);
                    if let Err(error) = this.update(cx, |panel, cx| {
                        let Some(run) = pending_run.take() else {
                            return;
                        };
                        if !panel.is_current_generation(generation, project_generation)
                            || panel.stop_generation != stop_generation
                            || panel.submit_serial != submit_serial
                            || (panel.finished_turn && !panel.session_running)
                        {
                            run.cancel();
                            return;
                        }
                        panel.run = Some(run);
                        panel.finish_pending_send(cx);
                    }) {
                        if let Some(run) = pending_run.take() {
                            run.cancel();
                        }
                        logging::warn!(reason = ?error, "agent panel released after send");
                    }
                }
                Err(error) if error.code().as_str() == "agent.run_active" => {
                    if let Err(update) = this.update(cx, |panel, cx| {
                        if !panel.is_current_generation(generation, project_generation)
                            || panel.submit_serial != submit_serial
                            || panel.stop_generation != stop_generation
                        {
                            return;
                        }
                        panel.last_message = None;
                        panel.session_running = true;
                        panel.finish_pending_send(cx);
                        panel.composer.update(cx, |composer, cx| {
                            composer.set_running(true, cx);
                        });
                        panel.enqueue_local(fallback_message);
                        panel.dispatch_pending_prompt(cx);
                        cx.notify();
                    }) {
                        logging::warn!(reason = ?update, "agent panel released before local retry");
                    }
                }
                Err(error) => {
                    release_failed_prompt(
                        this.clone(),
                        &message,
                        Some(error),
                        generation,
                        project_generation,
                        Some((submit_serial, stop_generation)),
                        false,
                        cx,
                    );
                }
            }
        });
        self.pending_send_task = Some(send_task);
        if show_processing {
            let send_serial = submit_serial;
            self.send_delay_task = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(PLUGIN_PROCESSING_DELAY).await;
                if let Err(error) = this.update(cx, |panel, cx| {
                    if panel.pending_send_serial == Some(send_serial) {
                        panel.composer.update(cx, |composer, cx| {
                            composer.set_plugin_processing(true, cx);
                        });
                        cx.notify();
                    }
                }) {
                    logging::warn!(reason = ?error, "agent panel released before plugin processing state");
                }
            }));
        }
    }

    fn set_session_context_limit(&mut self, limit: app::ContextLimit, cx: &mut Context<Self>) {
        let Some(session) = self.session.clone() else {
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        let generation = self.generation;
        let project_generation = self.project_generation;
        cx.spawn(async move |this, cx| {
            match handle
                .set_agent_session_context_limit(&session, limit)
                .await
            {
                Ok(snapshot) => {
                    let usage = snapshot.context_usage;
                    let session_limit = snapshot.session_context_limit;
                    if let Err(error) = this.update(cx, |panel, cx| {
                        if !panel.is_current_generation(generation, project_generation) {
                            return;
                        }
                        panel.composer.update(cx, |composer, cx| {
                            composer.set_context_usage(usage, cx);
                            composer.set_session_context_limit(session_limit, cx);
                        });
                        cx.notify();
                    }) {
                        logging::warn!(
                            reason = ?error,
                            "agent panel released before context limit update"
                        );
                    }
                }
                Err(error) => {
                    if let Err(update) = this.update(cx, |panel, cx| {
                        if !panel.is_current_generation(generation, project_generation) {
                            return;
                        }
                        panel.report_error(error, cx);
                        cx.notify();
                    }) {
                        logging::warn!(
                            reason = ?update,
                            "agent panel released before context limit error"
                        );
                    }
                }
            }
        })
        .detach();
    }

    fn compact_session(&mut self, cx: &mut Context<Self>) {
        if self.opening
            || self.run.is_some()
            || self.session_running
            || self.stopping
            || self.session_readonly
            || !self.has_session_content(cx)
        {
            return;
        }
        let Some(session) = self.session.clone() else {
            return;
        };
        let Some(selection) = self
            .composer
            .read(cx)
            .selection()
            .or_else(|| self.default_selection.clone())
        else {
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        let generation = self.generation;
        let project_generation = self.project_generation;
        let stop_generation = self.stop_generation;
        self.submit_serial = self.submit_serial.wrapping_add(1);
        let submit_serial = self.submit_serial;
        self.session_running = true;
        self.error = None;
        self.composer
            .update(cx, |composer, cx| composer.set_running(true, cx));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = handle
                .apply_agent_command(
                    &session,
                    app::AgentCommand::Compact {
                        instructions: None,
                        options: app::RunOptions::new(selection),
                    },
                )
                .await;
            match result {
                Ok(app::AgentCommandResult::Started(run)) => {
                    let mut pending_run = Some(run);
                    if let Err(error) = this.update(cx, |panel, cx| {
                        let Some(run) = pending_run.take() else {
                            return;
                        };
                        if !panel.is_current_generation(generation, project_generation)
                            || panel.stop_generation != stop_generation
                            || panel.submit_serial != submit_serial
                            || !panel.session_running
                        {
                            run.cancel();
                            return;
                        }
                        panel.run = Some(run);
                        cx.notify();
                    }) {
                        if let Some(run) = pending_run.take() {
                            run.cancel();
                        }
                        logging::warn!(
                            reason = ?error,
                            "agent panel released before compact start"
                        );
                    }
                }
                Ok(_) => {
                    if let Err(update) = this.update(cx, |panel, cx| {
                        if !panel.is_current_generation(generation, project_generation)
                            || panel.stop_generation != stop_generation
                            || panel.submit_serial != submit_serial
                            || !panel.session_running
                        {
                            return;
                        }
                        panel.finish_stopping(cx);
                        panel.report_error(
                            app::AppError::from(app::AgentError::CompactionFailed),
                            cx,
                        );
                        cx.notify();
                    }) {
                        logging::warn!(
                            reason = ?update,
                            "agent panel released before compact result"
                        );
                    }
                }
                Err(error) => {
                    if let Err(update) = this.update(cx, |panel, cx| {
                        if !panel.is_current_generation(generation, project_generation)
                            || panel.stop_generation != stop_generation
                            || panel.submit_serial != submit_serial
                            || !panel.session_running
                        {
                            return;
                        }
                        panel.finish_stopping(cx);
                        panel.report_error(error, cx);
                        cx.notify();
                    }) {
                        logging::warn!(
                            reason = ?update,
                            "agent panel released before compact error"
                        );
                    }
                }
            }
        })
        .detach();
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        if self.stopping || !self.session_running {
            return;
        }
        self.stop_generation = self.stop_generation.wrapping_add(1);
        let stop_generation = self.stop_generation;
        if let Some(run) = self.run.take() {
            run.cancel();
        } else if let Some(run_id) = self.run_id.clone() {
            let handle = self.app_state.read(cx).handle().clone();
            let generation = self.generation;
            let project_generation = self.project_generation;
            let expected_run_id = run_id.clone();
            cx.spawn(async move |this, cx| {
                if let Err(error) = handle.stop_agent_run(run_id).await {
                    if let Err(update) = this.update(cx, |panel, cx| {
                        if !panel.is_current_generation(generation, project_generation)
                            || !panel.stopping
                            || panel.stop_generation != stop_generation
                            || panel.run_id.as_ref() != Some(&expected_run_id)
                        {
                            return;
                        }
                        if error.code().as_str() == "agent.run_not_found" {
                            panel.finish_stopping(cx);
                            panel.recover_queued_prompts(cx);
                            panel.dispatch_pending_prompt(cx);
                        } else {
                            panel.stopping = false;
                            panel.composer.update(cx, |composer, cx| {
                                composer.set_stopping(false, cx);
                            });
                            panel.report_error(error, cx);
                        }
                        cx.notify();
                    }) {
                        logging::warn!(reason = ?update, "agent panel released before stop error");
                    }
                }
            })
            .detach();
        } else {
            self.finish_stopping(cx);
            self.recover_queued_prompts(cx);
            self.dispatch_pending_prompt(cx);
            cx.notify();
            return;
        }
        self.stopping = true;
        self.clear_stale_run_error();
        self.clear_activity();
        self.composer.update(cx, |composer, cx| {
            composer.set_stopping(true, cx);
        });
        cx.notify();
    }

    fn apply_queue_action(
        &mut self,
        target: QueueTarget,
        action: QueueAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            QueueAction::Steer => {
                let QueueTarget::Runtime(message_id) = target else {
                    return;
                };
                if self.stopping
                    || self.queue_busy
                    || !self.session_running
                    || self.queue.run_id.is_none()
                {
                    return;
                }
                let Some(session) = self.session.clone() else {
                    return;
                };
                let Some(run_id) = self.queue.run_id.clone() else {
                    return;
                };
                self.run_queue_command(
                    session,
                    app::QueueCommand::Steer {
                        run_id,
                        message_id,
                        revision: self.queue.revision,
                    },
                    false,
                    cx,
                );
            }
            QueueAction::Delete => match target {
                QueueTarget::Local(id) => {
                    self.pending_prompts.retain(|prompt| prompt.id != id);
                    self.normalize_queue_collapse();
                    cx.notify();
                }
                QueueTarget::Runtime(message_id) => {
                    if self.queue_busy {
                        return;
                    }
                    let Some(session) = self.session.clone() else {
                        return;
                    };
                    let Some(run_id) = self.queue.run_id.clone() else {
                        return;
                    };
                    self.run_queue_command(
                        session,
                        app::QueueCommand::Take {
                            run_id,
                            message_id,
                            revision: self.queue.revision,
                        },
                        false,
                        cx,
                    );
                }
            },
            QueueAction::Edit => {
                if self.composer.read(cx).has_content(cx) {
                    Toast::info(t!("agent.queue.edit_blocked").into_owned()).push(window, cx);
                    return;
                }
                match target {
                    QueueTarget::Local(id) => {
                        let Some(index) = self
                            .pending_prompts
                            .iter()
                            .position(|prompt| prompt.id == id)
                        else {
                            return;
                        };
                        let Some(prompt) = self.pending_prompts.remove(index) else {
                            return;
                        };
                        self.composer.update(cx, |composer, cx| {
                            composer.restore_draft(
                                prompt.message.text,
                                prompt.message.mentions,
                                window,
                                cx,
                            );
                        });
                        self.normalize_queue_collapse();
                        cx.notify();
                    }
                    QueueTarget::Runtime(message_id) => {
                        if self.queue_busy {
                            return;
                        }
                        let Some(session) = self.session.clone() else {
                            return;
                        };
                        let Some(run_id) = self.queue.run_id.clone() else {
                            return;
                        };
                        self.run_queue_command(
                            session,
                            app::QueueCommand::Take {
                                run_id,
                                message_id,
                                revision: self.queue.revision,
                            },
                            true,
                            cx,
                        );
                    }
                }
            }
        }
    }

    fn run_queue_command(
        &mut self,
        session: app::SessionHandle,
        command: app::QueueCommand,
        restore_text: bool,
        cx: &mut Context<Self>,
    ) {
        let handle = self.app_state.read(cx).handle().clone();
        let generation = self.generation;
        let project_generation = self.project_generation;
        self.queue_busy = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = handle.edit_agent_queue(&session, command).await;
            let restored = this.update(cx, |panel, cx| {
                if !panel.is_current_generation(generation, project_generation) {
                    return None;
                }
                panel.queue_busy = false;
                match result {
                    Ok(outcome) => {
                        if outcome.queue.revision > panel.queue.revision {
                            panel.queue = outcome.queue;
                            panel.normalize_queue_collapse();
                        }
                        cx.notify();
                        if restore_text {
                            outcome.message.map(|message| {
                                (panel.window_handle, panel.composer.clone(), message.content)
                            })
                        } else {
                            None
                        }
                    }
                    Err(error) => {
                        panel.report_error(error, cx);
                        None
                    }
                }
            });
            match restored {
                Ok(Some((window_handle, composer, text))) => restore_draft(
                    window_handle,
                    &composer,
                    PendingDraft {
                        text,
                        mentions: Vec::new(),
                    },
                    cx,
                ),
                Ok(None) => {}
                Err(error) => {
                    logging::warn!(reason = ?error, "agent panel released before queue action");
                }
            }
        })
        .detach();
    }

    fn clear_queue(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if self.queue_busy {
            return;
        }
        self.pending_prompts.clear();
        let runtime_ids = self
            .queue
            .follow_up
            .iter()
            .map(|message| message.id.clone())
            .collect::<Vec<_>>();
        if runtime_ids.is_empty() {
            self.normalize_queue_collapse();
            cx.notify();
            return;
        }
        let Some(session) = self.session.clone() else {
            self.normalize_queue_collapse();
            cx.notify();
            return;
        };
        let Some(run_id) = self.queue.run_id.clone() else {
            self.normalize_queue_collapse();
            cx.notify();
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        let generation = self.generation;
        let project_generation = self.project_generation;
        let mut revision = self.queue.revision;
        self.queue_busy = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let mut latest_queue = None;
            let mut failure = None;
            for message_id in runtime_ids {
                match handle
                    .edit_agent_queue(
                        &session,
                        app::QueueCommand::Take {
                            run_id: run_id.clone(),
                            message_id,
                            revision,
                        },
                    )
                    .await
                {
                    Ok(outcome) => {
                        revision = outcome.queue.revision;
                        latest_queue = Some(outcome.queue);
                    }
                    Err(error) => {
                        failure = Some(error);
                        break;
                    }
                }
            }
            if let Err(error) = this.update(cx, |panel, cx| {
                if !panel.is_current_generation(generation, project_generation) {
                    return;
                }
                panel.queue_busy = false;
                if let Some(queue) = latest_queue
                    && queue.revision > panel.queue.revision
                {
                    panel.queue = queue;
                }
                if let Some(error) = failure {
                    panel.report_error(error, cx);
                }
                panel.normalize_queue_collapse();
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "agent panel released before clearing the queue");
            }
        })
        .detach();
    }

    fn render_queue(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let total = self.queue.follow_up.len() + self.pending_prompts.len();
        if total == 0 {
            return None;
        }
        let theme = cx.global::<AppTheme>().clone();
        let collapsed = self.queue_collapsed;
        let toggle_label = SharedString::from(if collapsed {
            t!("agent.queue.expand").into_owned()
        } else {
            t!("agent.queue.collapse").into_owned()
        });
        let toggle = IconButton::new(
            "agent-queue-toggle",
            concept(if collapsed {
                Concept::Expand
            } else {
                Concept::Collapse
            }),
            toggle_label.clone(),
        )
        .with_size(Size::Small)
        .tooltip(toggle_label)
        .on_click(cx.listener(|panel, _, _, cx| {
            panel.queue_collapsed = !panel.queue_collapsed;
            cx.notify();
        }));
        let header_left = h_flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(theme.style.space.control_gap)
            .child(toggle)
            .child(
                typography(
                    div().flex_shrink_0(),
                    TypographyRole::Control,
                    Size::Small,
                    cx,
                )
                .text_color(theme.colors.text.primary)
                .child(t!("agent.queue.header", count = total).into_owned()),
            )
            .when(!collapsed, |row| {
                row.child(
                    typography(
                        div().flex_1().min_w_0().truncate(),
                        TypographyRole::Caption,
                        Size::Small,
                        cx,
                    )
                    .text_color(theme.colors.text.muted)
                    .child(t!("agent.queue.hint").into_owned()),
                )
            });
        let header = h_flex()
            .w_full()
            .min_w_0()
            .items_center()
            .justify_between()
            .gap(theme.style.space.control_gap)
            .child(header_left)
            .when(total >= 2, |row| {
                row.child(
                    action_button_sized("agent-queue-clear", !self.queue_busy, Size::Small, cx)
                        .ghost()
                        .label(t!("agent.queue.clear").into_owned())
                        .tooltip(t!("agent.queue.clear"))
                        .accessibility_label(t!("agent.queue.clear"))
                        .on_click(
                            cx.listener(|panel, _, window, cx| panel.clear_queue(window, cx)),
                        ),
                )
            });
        let mut position = 1usize;
        let mut rows = Vec::new();
        for message in &self.queue.follow_up {
            rows.push(self.render_queue_row(
                QueueTarget::Runtime(message.id.clone()),
                SharedString::from(message.content.clone()),
                false,
                false,
                position,
                cx,
            ));
            position = position.saturating_add(1);
        }
        for prompt in &self.pending_prompts {
            rows.push(self.render_queue_row(
                QueueTarget::Local(prompt.id),
                queued_preview(&prompt.message),
                true,
                !prompt.message.mentions.is_empty(),
                position,
                cx,
            ));
            position = position.saturating_add(1);
        }
        let mut tray = Surface::new()
            .variant(SurfaceVariant::Card)
            .padding(theme.style.space.control_gap)
            .w_full()
            .min_w_0()
            .gap(theme.style.space.control_gap)
            .child(header);
        if !collapsed {
            let max_height = theme.style.size_metrics(Size::Small).button_height * 5.0;
            tray = tray.child(
                v_flex()
                    .id("agent-queue-body")
                    .w_full()
                    .min_w_0()
                    .max_h(max_height)
                    .overflow_y_scroll()
                    .gap(theme.style.space.field_detail_gap)
                    .children(rows),
            );
        }
        Some(
            v_flex()
                .id("agent-message-queue")
                .flex_shrink_0()
                .px(theme.style.space.panel_padding)
                .pb(theme.style.space.control_gap)
                .aria_label(t!("agent.queue.label").into_owned())
                .child(tray)
                .into_any_element(),
        )
    }

    fn render_queue_row(
        &self,
        target: QueueTarget,
        text: SharedString,
        local: bool,
        local_only: bool,
        position: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>();
        let icon_color = theme.colors.text.muted;
        let text_color = theme.colors.text.primary;
        let key = match &target {
            QueueTarget::Local(id) => format!("local-{id}"),
            QueueTarget::Runtime(id) => id.clone(),
        };
        let can_act = !self.queue_busy;
        let can_delete = can_act && (local || self.queue.run_id.is_some());
        let can_steer = !local
            && can_act
            && self.session_running
            && !self.stopping
            && self.queue.run_id.is_some();
        let steer_reason = if local || local_only {
            Some(SharedString::from(t!("agent.queue.steer_local_disabled")))
        } else if !self.session_running || self.stopping || self.queue.run_id.is_none() {
            Some(SharedString::from(t!("agent.queue.steer_unavailable")))
        } else {
            None
        };
        let steer_tooltip = steer_reason
            .clone()
            .unwrap_or_else(|| SharedString::from(t!("agent.queue.steer_tooltip")));
        let steer_label = SharedString::from(t!("agent.composer.steer").into_owned());
        let steer_target = target.clone();
        let steer = action_button_sized(
            ElementId::Name(format!("agent-queue-steer-{key}").into()),
            can_steer,
            Size::Small,
            cx,
        )
        .ghost()
        .icon(concept(Concept::Forward))
        .when(can_steer, |button| button.label(steer_label.clone()))
        .accessibility_label(steer_label.clone())
        .tooltip(steer_tooltip.clone())
        .on_click(cx.listener(move |panel, _, window, cx| {
            panel.apply_queue_action(steer_target.clone(), QueueAction::Steer, window, cx);
        }));
        let steer = div()
            .id(ElementId::Name(
                format!("agent-queue-steer-why-{key}").into(),
            ))
            .tooltip(move |window, cx| Tooltip::new(steer_tooltip.clone()).build(window, cx))
            .child(steer)
            .into_any_element();
        let delete_target = target.clone();
        let delete = IconButton::new(
            ElementId::Name(format!("agent-queue-delete-{key}").into()),
            concept(Concept::Delete),
            t!("agent.queue.delete"),
        )
        .with_size(Size::Small)
        .tooltip(t!("agent.queue.delete"))
        .disabled(!can_delete)
        .on_click(cx.listener(move |panel, _, window, cx| {
            panel.apply_queue_action(delete_target.clone(), QueueAction::Delete, window, cx);
        }));
        let edit_target = target;
        let edit = IconButton::new(
            ElementId::Name(format!("agent-queue-edit-{key}").into()),
            concept(Concept::Edit),
            t!("agent.queue.edit"),
        )
        .with_size(Size::Small)
        .tooltip(t!("agent.queue.edit"))
        .disabled(!can_delete)
        .on_click(cx.listener(move |panel, _, window, cx| {
            panel.apply_queue_action(edit_target.clone(), QueueAction::Edit, window, cx);
        }));
        let badge_size =
            theme.style.size_metrics(Size::Small).button_height - theme.style.space.control_gap;
        let badge_background = if position == 1 {
            theme.colors.accent.subtle
        } else {
            theme.colors.surface.sunken
        };
        let badge_color = if position == 1 {
            theme.colors.accent.text
        } else {
            theme.colors.text.secondary
        };
        let badge = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .size(badge_size)
            .rounded(theme.style.radius.full)
            .bg(badge_background)
            .text_color(badge_color)
            .child(
                typography(div(), TypographyRole::Metadata, Size::Small, cx)
                    .text_color(badge_color)
                    .child(SharedString::from(position.to_string())),
            );
        let local_indicator = local_only.then(|| {
            let locals_tooltip = t!("agent.queue.steer_local_disabled").into_owned();
            div()
                .id(ElementId::Name(format!("agent-queue-local-{key}").into()))
                .flex_shrink_0()
                .flex()
                .items_center()
                .tooltip(move |window, cx| Tooltip::new(locals_tooltip.clone()).build(window, cx))
                .child(
                    Icon::new(concept(Concept::Attachment))
                        .with_size(Size::Small)
                        .text_color(icon_color),
                )
        });
        let text_tooltip = text.clone();
        let preview = single_line_queue_preview(&text);
        Row::new(ElementId::Name(format!("agent-queue-row-{key}").into()))
            .with_size(Size::Small)
            .leading(badge)
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(theme.style.space.control_gap)
                    .child(
                        typography(
                            div()
                                .id(ElementId::Name(format!("agent-queue-text-{key}").into()))
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .tooltip(move |window, cx| {
                                    Tooltip::new(text_tooltip.clone()).build(window, cx)
                                }),
                            TypographyRole::Control,
                            Size::Small,
                            cx,
                        )
                        .text_color(text_color)
                        .child(preview),
                    )
                    .when_some(local_indicator, |row, indicator| row.child(indicator)),
            )
            .trailing(
                h_flex()
                    .items_center()
                    .gap(theme.style.space.control_gap / 2.0)
                    .child(steer)
                    .child(edit)
                    .child(delete),
            )
            .into_any_element()
    }

    fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let name = header_title(
            self.session_name(cx),
            self.has_conversation_messages(cx),
            self.session_readonly,
            self.opening,
        );
        let file = self.current_file.clone();
        let renaming = file
            .as_ref()
            .and_then(|file| self.history.read(cx).renaming_input_for(file).cloned());
        let editing = renaming.is_some();
        let panel = cx.weak_entity();
        let rename_label = SharedString::from(t!("agent.history.rename"));
        let running = self.opening || self.run.is_some() || self.session_running;
        let can_rename = file.is_some()
            && !running
            && !self.session_readonly
            && renaming.is_none()
            && self.has_session_content(cx);
        let size = control_size(cx);
        let theme = cx.global::<AppTheme>();
        let rename_line_height = theme
            .style
            .typography(TypographyRole::PanelTitle, size)
            .line_height
            * crate::design::text_scale(cx);
        let rename_text_color = theme.colors.text.primary;
        PanelHeader::new("agent-header-title")
            .when_some(self.parent_file.clone(), |header, parent| {
                header.back(
                    "agent-subagent-back",
                    t!("agent.subagent.back"),
                    cx.listener(move |panel, _, _, cx| {
                        panel.history_open = false;
                        panel.open_target(SessionTarget::Existing(parent.clone()), cx);
                    }),
                )
            })
            .when_some(renaming, |header, input| {
                header.editor(
                    div()
                        .id("agent-header-rename")
                        .test_support()
                        .flex_1()
                        .min_w_0()
                        .on_action(cx.listener(|panel, _: &Escape, window, cx| {
                            panel.history.update(cx, |history, cx| {
                                history.cancel_rename(window, cx);
                            });
                            cx.stop_propagation();
                        }))
                        .on_key_down(|event: &KeyDownEvent, _, cx| {
                            if matches!(event.keystroke.key.as_str(), "enter" | "escape") {
                                cx.stop_propagation();
                            }
                        })
                        .child(
                            typography(
                                Input::new(&input)
                                    .aria_label(t!("agent.history.rename").into_owned())
                                    .appearance(false)
                                    .bordered(false)
                                    .focus_bordered(false)
                                    .with_size(size)
                                    .h(rename_line_height)
                                    .px_0()
                                    .py_0(),
                                TypographyRole::PanelTitle,
                                size,
                                cx,
                            )
                            .text_color(rename_text_color),
                        ),
                )
            })
            .when_some(name.filter(|_| !editing), |header, name| header.title(name))
            .when_some(self.render_sidebar_surface_toggles(cx), |header, toggles| {
                header.trailing(toggles)
            })
            .trailing(
                IconButton::new(
                    "agent-new-chat",
                    concept(Concept::Add),
                    t!("agent.new_chat"),
                )
                .on_click(cx.listener(|panel, _, window, cx| {
                    panel.new_chat(window, cx);
                })),
            )
            .trailing(
                IconButton::new(
                    "agent-history-button",
                    concept(Concept::History),
                    t!("agent.history"),
                )
                .on_click(cx.listener(|panel, _, window, cx| panel.open_history(window, cx))),
            )
            .trailing(
                IconButton::new(
                    "agent-session-menu",
                    concept(Concept::More),
                    t!("agent.transcript.menu"),
                )
                .dropdown_menu(move |menu, window, cx| {
                    let rename_panel = panel.clone();
                    AppMenu::new()
                        .item(
                            AppMenuItem::new(rename_label.clone())
                                .concept(Concept::Personalization)
                                .disabled(!can_rename)
                                .on_select(move |_, window, cx| {
                                    if let Err(error) =
                                        rename_panel.update(cx, |panel, cx| {
                                            panel.start_header_rename(window, cx);
                                        })
                                    {
                                        logging::warn!(
                                            reason = ?error,
                                            "agent panel released before header rename"
                                        );
                                    }
                                }),
                        )
                        .build_in(menu, window, cx)
                }),
            )
    }

    fn visible_approvals(&self) -> impl Iterator<Item = &app::PendingApproval> {
        self.approvals
            .iter()
            .filter(|approval| !self.approval_answers.answered(approval.id()))
    }

    fn next_approval(&self) -> Option<&app::PendingApproval> {
        self.visible_approvals()
            .find(|approval| !self.approval_answers.expired(approval.id()))
    }

    pub(crate) fn has_pending_approval(&self) -> bool {
        !self.history_open && self.next_approval().is_some()
    }

    fn visible_questions(&self) -> impl Iterator<Item = &app::PendingQuestion> {
        self.questions
            .iter()
            .filter(|question| !self.question_answers.answered(question.id()))
    }

    fn render_interactions(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let has_questions = self.visible_questions().next().is_some();
        let has_approvals = self.visible_approvals().next().is_some();
        if !has_questions && !has_approvals {
            return None;
        }
        let theme = cx.global::<AppTheme>().clone();
        let gap = theme.style.space.control_gap;
        let questions = self.visible_questions().cloned().collect::<Vec<_>>();
        let panel_height_state = window.use_keyed_state(
            ElementId::Name("agent-panel-height".into()),
            cx,
            |_, _| PanelLayoutHeight(None),
        );
        let panel_height = panel_height_state
            .read(cx)
            .0
            .unwrap_or_else(|| window.viewport_size().height);
        let composer_height = window
            .use_keyed_state(
                ElementId::Name("agent-composer-height".into()),
                cx,
                |_, _| ComposerLayoutHeight(None),
            )
            .read(cx)
            .0
            .unwrap_or(Pixels::ZERO);
        let max_height = (panel_height * INTERACTIONS_DOCK_MAX_FRACTION).min(
            (panel_height
                - theme.style.layout.panel_header_height
                - composer_height)
                .max(Pixels::ZERO),
        );
        let card_max_height = (max_height - gap).max(Pixels::ZERO);
        let next = self.next_approval().map(|approval| approval.id());
        let selection = self.viewport.read(cx).selection.clone();
        let question_cards = questions
            .into_iter()
            .map(|question| {
                self.render_question_card(&question, &selection, window, cx, card_max_height)
            })
            .collect::<Vec<_>>();
        let approval_cards = self
            .visible_approvals()
            .cloned()
            .collect::<Vec<_>>()
            .into_iter()
            .map(|approval| {
                let panel = cx.weak_entity();
                let expired = self.approval_answers.expired(approval.id());
                let primary = next == Some(approval.id());
                let approval_id = approval.id().clone();
                cards::render_approval_with_max_height(
                    &approval,
                    expired,
                    primary,
                    Some(&selection),
                    window,
                    cx,
                    Some(card_max_height),
                    move |action, _, cx| {
                        let choice = match action {
                            cards::ApprovalAction::Decide(decision) => {
                                ApprovalChoice::Decide(decision)
                            }
                            cards::ApprovalAction::AllowAllSandboxed => {
                                ApprovalChoice::AllowAllSandboxed
                            }
                        };
                        if let Err(error) = panel.update(cx, |panel, cx| {
                            let Some(approval) = panel
                                .approvals
                                .iter()
                                .find(|item| item.id() == &approval_id)
                                .cloned()
                            else {
                                return;
                            };
                            panel.answer(approval, choice, cx);
                        }) {
                            logging::warn!(
                                reason = ?error,
                                "agent panel released before decision"
                            );
                        }
                    },
                )
            })
            .collect::<Vec<_>>();
        Some(
            v_flex()
                .id("agent-pending-interactions")
                .max_h(max_height)
                .overflow_y_scroll()
                .gap(gap)
                .px(theme.style.space.control_gap)
                .pb(gap)
                .children(question_cards)
                .children(approval_cards)
                .into_any_element(),
        )
    }

    fn render_question_card(
        &self,
        question: &app::PendingQuestion,
        selection: &ChatTextSelectionHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
        card_max_height: Pixels,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let size = theme.style.default_size;
        let semantic = self.app_state.read(cx).semantic_snapshot().cloned();
        let scope = self.app_state.read(cx).active_canvas_scope();
        let core_snapshot = semantic.as_deref().map(|snapshot| snapshot.core());
        let request = question.request();
        let question_id = question.id().clone();
        let id_text = question_id.to_string();
        let card_metrics = window.use_keyed_state(
            ElementId::Name(format!("agent-question-card-metrics-{id_text}").into()),
            cx,
            |_, _| QuestionCardMetrics::default(),
        );
        let metrics_panel = cx.weak_entity();
        let expired = self.question_answers.expired(&question_id);
        let draft = self
            .question_drafts
            .get(&question_id)
            .cloned()
            .unwrap_or_default();
        let answer_placeholder = SharedString::from(t!("agent.question.answer_placeholder").into_owned());
        let other_placeholder = SharedString::from(t!("agent.question.other_placeholder").into_owned());
        let note_placeholder = SharedString::from(t!("agent.question.note_placeholder").into_owned());
        let mut text_inputs: HashMap<String, QuestionInput> = HashMap::new();
        if request.fields.is_empty() {
            let key = ElementId::Name(format!("agent-question-input-{id_text}-answer").into());
            let placeholder = answer_placeholder.clone();
            let state = window.use_keyed_state(key, cx, |window, cx| {
                TextareaState::new(window, cx).placeholder(placeholder)
            });
            text_inputs.insert(
                QUESTION_FREE_TEXT_FIELD.to_owned(),
                QuestionInput::Multi(state),
            );
        } else {
            for field in &request.fields {
                if QuestionDraft::is_switch(field) {
                    continue;
                }
                let field_id = format!("{id_text}-{}", field.field);
                if field_has_options(field) {
                    if QuestionDraft::custom_allowed(field) {
                        let key = ElementId::Name(
                            format!("agent-question-input-{field_id}-custom").into(),
                        );
                        let placeholder = field
                            .placeholder
                            .clone()
                            .filter(|placeholder| !placeholder.trim().is_empty())
                            .map(SharedString::from)
                            .unwrap_or_else(|| other_placeholder.clone());
                        let state = window.use_keyed_state(key, cx, |window, cx| {
                            InputState::new(window, cx).placeholder(placeholder)
                        });
                        text_inputs.insert(
                            question_custom_key(&field.field),
                            QuestionInput::Single(state),
                        );
                    }
                    if is_note_field(field) {
                        let key =
                            ElementId::Name(format!("agent-question-input-{field_id}-note").into());
                        let placeholder = note_placeholder.clone();
                        let state = window.use_keyed_state(key, cx, |window, cx| {
                            InputState::new(window, cx).placeholder(placeholder)
                        });
                        text_inputs.insert(
                            question_note_key(&field.field),
                            QuestionInput::Single(state),
                        );
                    }
                } else {
                    let placeholder = field
                        .placeholder
                        .clone()
                        .filter(|placeholder| !placeholder.trim().is_empty())
                        .map(SharedString::from)
                        .unwrap_or_else(|| answer_placeholder.clone());
                    let key = ElementId::Name(format!("agent-question-input-{field_id}").into());
                    if field_is_multiline(field) {
                        let state = window.use_keyed_state(key, cx, |window, cx| {
                            TextareaState::new(window, cx).placeholder(placeholder)
                        });
                        text_inputs
                            .insert(field.field.clone(), QuestionInput::Multi(state));
                    } else {
                        let state = window.use_keyed_state(key, cx, |window, cx| {
                            InputState::new(window, cx).placeholder(placeholder)
                        });
                        text_inputs
                            .insert(field.field.clone(), QuestionInput::Single(state));
                    }
                }
            }
        }
        let inputs = Rc::new(text_inputs);
        let text_values = read_question_text_values(inputs.as_ref(), cx);
        let multi_step = is_multi_step_question(request);
        let current_step = if multi_step {
            draft.step.min(request.fields.len().saturating_sub(1))
        } else {
            0
        };
        let active_option_field = if multi_step {
            request
                .fields
                .get(current_step)
                .filter(|field| field_has_options(field) || QuestionDraft::custom_allowed(field))
                .map(|_| current_step)
        } else {
            request
                .fields
                .iter()
                .position(|field| field_has_options(field) || QuestionDraft::custom_allowed(field))
        };
        let live_errors = draft
            .build_answer(request, &text_values)
            .err()
            .unwrap_or_default();
        let live_errors_by_field = live_errors
            .iter()
            .map(|error| (error.field.clone(), error.message.clone()))
            .collect::<HashMap<_, _>>();
        let invalid_fields = draft
            .field_errors
            .keys()
            .filter(|field| live_errors_by_field.contains_key(*field))
            .cloned()
            .collect::<HashSet<_>>();
        let card_focus = self.question_focuses.get(&question_id).cloned();
        let keyboard_focused = card_focus
            .as_ref()
            .is_some_and(|handle| handle.is_focused(window) && window.last_input_was_keyboard());
        let step_strip = multi_step.then(|| {
            let chips = request
                .fields
                .iter()
                .enumerate()
                .map(|(index, field)| {
                    let title = if !field.title.trim().is_empty() {
                        question_resolved_text(&field.title, core_snapshot, &scope).plain
                    } else {
                        t!(
                            "agent.question.step",
                            number = crate::format::integer(i64::try_from(index + 1).unwrap_or(i64::MAX))
                        )
                        .into_owned()
                    };
                    let is_current = index == current_step;
                    let is_invalid = invalid_fields.contains(&field.field);
                    let answered = draft.field_has_answer(field, &text_values);
                    let mut chip = FilterChip::new(
                        ElementId::Name(
                            format!("agent-question-step-{id_text}-{}", field.field).into(),
                        ),
                        SharedString::from(title),
                    )
                    .selected(is_current)
                    .disabled(expired)
                    .with_size(Size::Small);
                    if is_invalid {
                        chip = chip.leading(StatusDot::new(StatusTone::Danger));
                    } else if answered {
                        chip = chip.leading(
                            Icon::new(concept(Concept::Copied))
                                .with_size(Size::XSmall)
                                .text_color(theme.colors.accent.text),
                        );
                    }
                    let panel = cx.weak_entity();
                    let question_id = question_id.clone();
                    let request = question.request().clone();
                    let inputs = inputs.clone();
                    chip.on_click(move |_, window, cx| {
                        if let Err(error) = panel.update(cx, |panel, cx| {
                            panel.navigate_question_step(
                                &question_id,
                                &request,
                                index,
                                inputs.as_ref(),
                                window,
                                cx,
                            );
                        }) {
                            logging::warn!(reason = ?error, "agent panel released before question step");
                        }
                    })
                    .into_any_element()
                })
                .collect::<Vec<_>>();
            h_flex()
                .w_full()
                .min_w_0()
                .flex_wrap()
                .items_center()
                .gap(theme.style.space.control_gap)
                .children(chips)
                .into_any_element()
        });
        let mut field_elements = Vec::new();
        if request.fields.is_empty() {
            let free_text_error = live_errors_by_field
                .get(QUESTION_FREE_TEXT_FIELD)
                .filter(|_| draft.field_errors.contains_key(QUESTION_FREE_TEXT_FIELD))
                .cloned();
            if let Some(QuestionInput::Multi(state)) =
                inputs.get(QUESTION_FREE_TEXT_FIELD)
            {
                field_elements.push(
                    TextareaField::new(state)
                        .aria_label(t!("agent.question.answer_placeholder").into_owned())
                        .disabled(expired)
                        .invalid(free_text_error.is_some())
                        .min_h(theme.style.space.control_height * 3.)
                        .into_any_element(),
                );
            }
            if let Some(error) = free_text_error {
                field_elements.push(question_error_caption(
                    format!("agent-question-field-error-{id_text}-answer"),
                    error,
                    selection,
                    cx,
                ));
            }
        } else if multi_step {
            let field = &request.fields[current_step];
            let live_error = live_errors_by_field
                .get(&field.field)
                .filter(|_| draft.field_errors.contains_key(&field.field));
            field_elements.push(self.render_question_field(
                question,
                field,
                true,
                &draft,
                &inputs,
                &text_values,
                live_error,
                keyboard_focused,
                active_option_field == Some(current_step),
                selection,
                window,
                cx,
            ));
        } else {
            for (index, field) in request.fields.iter().enumerate() {
                let live_error = live_errors_by_field
                    .get(&field.field)
                    .filter(|_| draft.field_errors.contains_key(&field.field));
                field_elements.push(self.render_question_field(
                    question,
                    field,
                    false,
                    &draft,
                    &inputs,
                    &text_values,
                    live_error,
                    keyboard_focused,
                    active_option_field == Some(index),
                    selection,
                    window,
                    cx,
                ));
            }
        }
        let step_opacity = if multi_step {
            let current_field_name = request
                .fields
                .get(current_step)
                .map(|field| field.field.as_str())
                .unwrap_or_default();
            reveal_opacity(
                ElementId::Name(
                    format!("agent-question-step-reveal-{id_text}-{current_field_name}").into(),
                ),
                window,
                cx,
            )
        } else {
            1.
        };
        let fields_section = v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.control_gap)
            .opacity(step_opacity)
            .children(field_elements);
        let panel_skip = cx.weak_entity();
        let skip_question = question.clone();
        let skip = action_button_sized(
            ElementId::Name(format!("agent-question-skip-{id_text}").into()),
            !expired,
            Size::Small,
            cx,
        )
        .ghost()
        .label(t!("agent.question.skip").into_owned())
        .on_click(move |_, _, cx| {
            if let Err(error) = panel_skip.update(cx, |panel, cx| {
                panel.skip_question(skip_question.clone(), cx);
            }) {
                logging::warn!(reason = ?error, "agent panel released before question skip");
            }
        });
        let show_back = multi_step && current_step > 0;
        let back = show_back.then(|| {
            let panel = cx.weak_entity();
            let question_id = question_id.clone();
            let request = question.request().clone();
            let inputs = inputs.clone();
            action_button_sized(
                ElementId::Name(format!("agent-question-back-{id_text}").into()),
                !expired,
                Size::Small,
                cx,
            )
            .ghost()
            .label(t!("agent.question.back").into_owned())
            .on_click(move |_, window, cx| {
                if let Err(error) = panel.update(cx, |panel, cx| {
                    panel.navigate_question_step(
                        &question_id,
                        &request,
                        current_step.saturating_sub(1),
                        inputs.as_ref(),
                        window,
                        cx,
                    );
                }) {
                    logging::warn!(reason = ?error, "agent panel released before question back");
                }
            })
        });
        let last_step = !multi_step || current_step + 1 >= request.fields.len();
        let primary_id = if last_step {
            format!("agent-question-submit-{id_text}")
        } else {
            format!("agent-question-next-{id_text}")
        };
        let primary_label = if last_step {
            t!("agent.question.submit").into_owned()
        } else {
            t!("agent.question.next").into_owned()
        };
        let panel_primary = cx.weak_entity();
        let primary_question = question.clone();
        let primary_inputs = inputs.clone();
        let primary = action_button_sized(
            ElementId::Name(primary_id.into()),
            !expired,
            Size::Small,
            cx,
        )
        .primary()
        .label(primary_label)
            .on_click(move |_, window, cx| {
                if let Err(error) = panel_primary.update(cx, |panel, cx| {
                    panel.advance_or_submit_question(
                        &primary_question,
                        primary_inputs.as_ref(),
                        window,
                        cx,
                    );
                }) {
                    logging::warn!(reason = ?error, "agent panel released before question submit");
                }
            });
        let current_field = if multi_step {
            request.fields.get(current_step)
        } else if let Some(index) = active_option_field {
            request.fields.get(index)
        } else {
            None
        };
        let current_has_options = current_field.is_some_and(|field| {
            field_has_options(field) || QuestionDraft::custom_allowed(field)
        });
        let current_is_text = multi_step
            && current_field.is_some_and(|field| {
                !field_has_options(field) && !QuestionDraft::custom_allowed(field)
            });
        let current_custom_selected = current_field.is_some_and(|field| {
            QuestionDraft::custom_allowed(field)
                && draft.custom_selected(
                    field,
                    text_values
                        .get(&question_custom_key(&field.field))
                        .map(String::as_str)
                        .unwrap_or_default(),
                )
        });
        let current_text_entry = current_is_text || current_custom_selected;
        let mut hint_parts = Vec::new();
        if let Some(field) = current_field
            && current_has_options
            && !current_text_entry
        {
            let option_count = question_options(field).len();
            if option_count > 0 {
                hint_parts.push(
                    t!(
                        "agent.question.hint.choose",
                        count = crate::format::integer(
                            i64::try_from(option_count).unwrap_or(i64::MAX)
                        )
                    )
                    .into_owned(),
                );
            }
        }
        if multi_step {
            if current_text_entry {
                if last_step {
                    hint_parts.push(t!("agent.question.hint.text_submit").into_owned());
                } else {
                    hint_parts.push(t!("agent.question.hint.text_next").into_owned());
                }
            } else {
                if last_step {
                    hint_parts.push(t!("agent.question.hint.enter_submit").into_owned());
                } else {
                    hint_parts.push(t!("agent.question.hint.enter_next").into_owned());
                }
                hint_parts.push(t!("agent.question.hint.switch_question").into_owned());
            }
        } else if current_has_options && !current_text_entry {
            hint_parts.push(t!("agent.question.hint.enter_submit").into_owned());
        } else {
            hint_parts.push(t!("agent.question.hint.text_submit").into_owned());
        }
        let hint = hint_parts.join(" · ");
        let footer = v_flex()
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .border_t(theme.style.border.width)
            .border_color(theme.colors.border.subtle)
            .pt(theme.style.space.field_detail_gap)
            .gap(theme.style.space.field_detail_gap)
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(skip)
                    .child(div().flex_1())
                    .when_some(back, |row, back| row.child(back))
                    .child(primary),
            )
            .when(expired, |footer| {
                footer.child(
                    typography(div().min_w_0(), TypographyRole::Caption, size, cx)
                        .text_color(theme.colors.text.muted)
                        .child(SharedString::from(t!("agent.question.expired").into_owned())),
                )
            })
            .on_prepaint(prepaint_height_recorder(
                card_metrics.clone(),
                metrics_panel.clone(),
                |metrics| metrics.footer,
                |metrics, height| metrics.footer = Some(height),
            ));
        let question_markdown =
            readable_references_question_markdown(&request.question, core_snapshot, &scope);
        let question_source: Arc<str> = Arc::from(question_markdown);
        let has_intro =
            !request.title.trim().is_empty() || !request.question.trim().is_empty() || step_strip.is_some();
        let intro = has_intro.then(|| {
            v_flex()
                .w_full()
                .min_w_0()
                .gap(theme.style.space.field_detail_gap)
                .when(!request.title.trim().is_empty(), |intro| {
                    intro.child(render_question_reference_text(
                        ElementId::Name(format!("agent-question-title-{id_text}").into()),
                        &request.title,
                        TypographyRole::PanelTitle,
                        theme.colors.text.primary,
                        Some(selection),
                        core_snapshot,
                        &scope,
                        cx,
                    ))
                })
                .when(!request.question.trim().is_empty(), |intro| {
                    intro.child(render_markdown_block_with_selection(
                        ElementId::Name(format!("agent-question-body-{id_text}").into()),
                        &question_source,
                        false,
                        Some(selection),
                        cx,
                    ))
                })
                .when_some(step_strip, |intro, strip| intro.child(strip))
                .into_any_element()
        });
        let hint_caption = (!hint.is_empty()).then(|| {
            typography(div().min_w_0(), TypographyRole::Caption, size, cx)
                .text_color(theme.colors.text.muted)
                .child(SharedString::from(hint))
                .into_any_element()
        });
        let measured = *card_metrics.read(cx);
        let natural_height = question_card_natural_height(&theme, measured, draft.error.is_some());
        let overflowing = natural_height.is_some_and(|height| height > card_max_height);
        let scrollbar_gutter = question_scrollbar_gutter(&theme);
        let has_pending_scroll = draft.pending_scroll.is_some();
        let pending_panel = metrics_panel.clone();
        let pending_question_id = question_id.clone();
        let body_content = v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.field_detail_gap)
            .pr(scrollbar_gutter)
            .when_some(intro, |content, intro| content.child(intro))
            .child(fields_section)
            .when_some(hint_caption, |content, hint| content.child(hint))
            .on_prepaint(prepaint_height_recorder(
                card_metrics.clone(),
                metrics_panel.clone(),
                |metrics| metrics.content,
                |metrics, height| metrics.content = Some(height),
            ))
            .when(has_pending_scroll, move |content| {
                content.on_children_prepainted(move |_, window, cx| {
                    let panel = pending_panel.clone();
                    let question_id = pending_question_id.clone();
                    window.defer(cx, move |_, cx| {
                        if let Err(error) = panel.update(cx, |panel, cx| {
                            let pending = panel
                                .question_drafts
                                .get_mut(&question_id)
                                .and_then(|draft| draft.pending_scroll.take());
                            if let Some((field, option_index)) = pending {
                                panel.scroll_question_choice_into_view(
                                    &question_id,
                                    &field,
                                    option_index,
                                    cx,
                                );
                            }
                        }) {
                            logging::warn!(
                                reason = ?error,
                                "agent panel released before question scroll"
                            );
                        }
                    });
                })
            });
        let body_scroll_id = format!("agent-question-body-scroll-{id_text}");
        let body_scroll = draft.scroll.clone();
        let body_scrollbar = overflowing.then(|| {
            question_scrollbar(
                &body_scroll,
                ElementId::Name(format!("agent-question-body-scrollbar-{id_text}").into()),
                &theme,
            )
        });
        let body = div()
            .relative()
            .w_full()
            .min_w_0()
            .flex_auto()
            .min_h_0()
            .child(
                ScrollRegion::new(body_scroll_id)
                    .scroll_handle(body_scroll)
                    .header_edge(true)
                    .child(body_content),
            )
            .when_some(body_scrollbar, |body, scrollbar| body.child(scrollbar));
        let error_caption = draft.error.clone().map(|error| {
            div()
                .flex_shrink_0()
                .min_w_0()
                .child(styled_plain_text(
                    ElementId::Name(format!("agent-question-error-{id_text}").into()),
                    error,
                    TypographyRole::Caption,
                    theme.colors.status.danger,
                    Some(selection),
                    cx,
                ))
                .on_prepaint(prepaint_height_recorder(
                    card_metrics.clone(),
                    metrics_panel.clone(),
                    |metrics| metrics.error,
                    |metrics, height| metrics.error = Some(height),
                ))
                .into_any_element()
        });
        let card_height = natural_height.map_or(card_max_height, |height| height.min(card_max_height));
        let card_content = v_flex()
            .w_full()
            .min_w_0()
            .min_h_0()
            .flex_1()
            .py(theme.style.space.field_detail_gap)
            .gap(theme.style.space.field_detail_gap)
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .min_h_0()
                    .flex_1()
                    .pl(theme.style.space.control_gap)
                    .pr((theme.style.space.control_gap - scrollbar_gutter).max(Pixels::ZERO))
                    .child(body),
            )
            .when_some(error_caption, |card, error| {
                card.child(
                    v_flex()
                        .w_full()
                        .min_w_0()
                        .flex_shrink_0()
                        .px(theme.style.space.control_gap)
                        .child(error),
                )
            })
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .flex_shrink_0()
                    .px(theme.style.space.control_gap)
                    .child(footer),
            );
        let surface = Surface::new()
            .variant(SurfaceVariant::Raised)
            .flex_shrink_0()
            .min_h_0()
            .h(card_height)
            .max_h(card_max_height)
            .w_full()
            .min_w_0()
            .padding(Pixels::ZERO)
            .child(card_content);
        let key_panel = cx.weak_entity();
        let key_question = question.clone();
        let key_inputs = inputs.clone();
        let card_focus_ring = theme.focus_ring(FocusRingPlacement::Outset, theme.colors.surface.panel);
        div()
            .id(ElementId::Name(format!("agent-question-card-{id_text}").into()))
            .w_full()
            .min_w_0()
            .when_some(card_focus, |card, handle| {
                card.track_focus(&handle)
                    .tab_stop(true)
                    .rounded(theme.style.radius.md)
                    .focus_visible(move |style| style.shadow(card_focus_ring))
            })
            .capture_key_down(move |event, window, cx| {
                let handled = key_panel
                    .update(cx, |panel, cx| {
                        panel.handle_question_key(
                            &key_question,
                            key_inputs.as_ref(),
                            event,
                            window,
                            cx,
                        )
                    })
                    .unwrap_or(false);
                if handled {
                    cx.stop_propagation();
                }
            })
            .child(surface)
            .into_any_element()
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "The field renderer keeps its question, draft, inputs, focus state, selection and context explicit."
    )]
    fn render_question_field(
        &self,
        question: &app::PendingQuestion,
        field: &app::QuestionField,
        multi_step: bool,
        draft: &QuestionDraft,
        inputs: &Rc<HashMap<String, QuestionInput>>,
        text_values: &HashMap<String, String>,
        live_error: Option<&SharedString>,
        keyboard_focused: bool,
        active_option_field: bool,
        selection: &ChatTextSelectionHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let size = theme.style.default_size;
        let semantic = self.app_state.read(cx).semantic_snapshot().cloned();
        let scope = self.app_state.read(cx).active_canvas_scope();
        let core_snapshot = semantic.as_deref().map(|snapshot| snapshot.core());
        let question_id = question.id().clone();
        let id_text = question_id.to_string();
        let expired = self.question_answers.expired(&question_id);
        let field_id = format!("{id_text}-{}", field.field);
        let aria_label = question_field_aria_label(field);
        let mut column = v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.field_label_gap);
        let prompt = field
            .prompt
            .as_deref()
            .map(str::trim)
            .filter(|prompt| !prompt.is_empty())
            .map(str::to_owned);
        if QuestionDraft::is_switch(field) {
            if let Some(prompt) = prompt.as_deref() {
                column = column.child(render_question_reference_text(
                    ElementId::Name(format!("agent-question-prompt-{field_id}").into()),
                    prompt,
                    TypographyRole::Body,
                    theme.colors.text.primary,
                    Some(selection),
                    core_snapshot,
                    &scope,
                    cx,
                ));
            }
            let panel = cx.weak_entity();
            let field_key = field.field.clone();
            let question_id = question_id.clone();
            let switch = SwitchField::new(
                ElementId::Name(format!("agent-question-switch-{field_id}").into()),
                draft.switch(&field.field),
            )
            .label(SharedString::from(question_resolved_text(&field.title, core_snapshot, &scope).plain))
            .divider(false)
            .disabled(expired)
            .on_change(move |enabled, _, cx| {
                if let Err(error) = panel.update(cx, |panel, cx| {
                    let draft = panel
                        .question_drafts
                        .entry(question_id.clone())
                        .or_default();
                    draft.set_switch(&field_key, *enabled);
                    cx.notify();
                }) {
                    logging::warn!(reason = ?error, "agent panel released before switch");
                }
            });
            column = column.child(switch);
            if let Some(error) = live_error {
                column = column.child(question_error_caption(
                    format!("agent-question-field-error-{field_id}"),
                    error.clone(),
                    selection,
                    cx,
                ));
            }
            return column.into_any_element();
        }
        if !multi_step && !field.title.trim().is_empty() {
            column = column.child(
                h_flex()
                    .items_center()
                    .gap_1()
                    .child(
                        typography(div(), TypographyRole::FieldLabel, size, cx)
                            .text_color(theme.colors.text.primary)
                            .child(SharedString::from(
                                question_resolved_text(&field.title, core_snapshot, &scope).plain,
                            )),
                    )
                    .when(field.required, |row| {
                        row.child(
                            typography(div(), TypographyRole::Caption, size, cx)
                                .text_color(theme.colors.text.muted)
                                .child(t!("agent.question.required_mark").into_owned()),
                        )
                    }),
            );
        }
        if let Some(prompt) = prompt {
            column = column.child(render_question_reference_text(
                ElementId::Name(format!("agent-question-prompt-{field_id}").into()),
                &prompt,
                TypographyRole::Body,
                theme.colors.text.primary,
                Some(selection),
                core_snapshot,
                &scope,
                cx,
            ));
        }
        if !field_has_options(field) {
            let is_multiline = field_is_multiline(field);
            if is_multiline {
                if let Some(QuestionInput::Multi(state)) = inputs.get(&field.field) {
                    column = column.child(
                        TextareaField::new(state)
                            .aria_label(aria_label)
                            .disabled(expired)
                            .invalid(live_error.is_some())
                            .min_h(theme.style.space.control_height * 3.),
                    );
                }
            } else if let Some(QuestionInput::Single(state)) = inputs.get(&field.field) {
                column = column.child(
                    InputField::new(state)
                        .aria_label(aria_label)
                        .disabled(expired)
                        .invalid(live_error.is_some()),
                );
            }
            if let Some(error) = live_error {
                column = column.child(question_error_caption(
                    format!("agent-question-field-error-{field_id}"),
                    error.clone(),
                    selection,
                    cx,
                ));
            }
            return column.into_any_element();
        }
        let options = question_options(field);
        let multi = QuestionDraft::is_multi(field);
        let image_first = option_layout_is_image_first(&options);
        let options_have_media = options.iter().any(option_has_media);
        let grid = if image_first || options_have_media {
            let measured = window.use_keyed_state(
                ElementId::Name(
                    format!("agent-question-grid-width-{id_text}-{}", field.field).into(),
                ),
                cx,
                |_, _| QuestionGridWidth(None),
            );
            let width = measured.read(cx).0;
            let window_compact =
                WindowClass::from_width(window.viewport_size().width) == WindowClass::Compact;
            let columns = option_grid_columns(width, window_compact);
            let probe_state = measured.clone();
            let probe = container_query(move |size, window, cx| {
                if probe_state.read(cx).0 != Some(size.width) {
                    let width = size.width;
                    window.defer(cx, move |_, cx| {
                        probe_state.update(cx, |state, cx| {
                            if state.0 != Some(width) {
                                state.0 = Some(width);
                                cx.notify();
                            }
                        });
                    });
                }
                div()
            })
            .absolute()
            .top_0()
            .left_0()
            .w_full()
            .h_0()
            .into_any_element();
            Some((columns, width, probe))
        } else {
            None
        };
        let columns = grid.as_ref().map_or(1, |(columns, _, _)| *columns);
        let measured_width = grid.as_ref().and_then(|(_, width, _)| *width);
        let compact_media = options_have_media
            && !image_first
            && measured_width.map_or(true, |width| width < px(QUESTION_COMPACT_MEDIA_MAX_WIDTH));
        let grid_probe = grid.map(|(_, _, probe)| probe);
        let selected_values = draft.selected_options(&field.field);
        let custom_key = question_custom_key(&field.field);
        let custom_text = text_values.get(&custom_key).cloned().unwrap_or_default();
        let custom_selected = draft.custom_selected(field, &custom_text);
        let focused_index = draft.focused_option.unwrap_or(0);
        let scale = window.scale_factor();
        let mut option_cards = Vec::new();
        for (option_index, option) in options.iter().enumerate() {
            let label = question_option_label(option);
            let label_resolved = question_resolved_text(&label, core_snapshot, &scope);
            let description_resolved = option
                .description
                .as_deref()
                .map(str::trim)
                .filter(|description| !description.is_empty())
                .map(|description| question_resolved_text(description, core_snapshot, &scope));
            let selected = selected_values.iter().any(|value| value == &option.value);
            let effective_selected = if multi { selected } else { selected && !custom_selected };
            let media_item = option_media_item(&id_text, &field.field, option);
            let has_any_media = option_has_media(option);
            let media_missing = option.media_missing || (has_any_media && media_item.is_none());
            let mut card = OptionCard::new(
                ElementId::Name(
                    format!(
                        "agent-question-option-{id_text}-{}-choice-{}",
                        field.field, option.value
                    )
                    .into(),
                ),
                SharedString::from(label_resolved.plain.clone()),
            )
            .media_compact(compact_media)
            .multiple(multi)
            .selected(effective_selected)
            .disabled(expired)
            .image_first(image_first)
            .focused(
                keyboard_focused && active_option_field && focused_index == option_index,
            );
            if label_resolved.has_chips {
                let label_color = if effective_selected {
                    theme.colors.accent.text
                } else {
                    theme.colors.text.primary
                };
                let prefix = format!(
                    "agent-question-option-label-{id_text}-{}-{}",
                    field.field, option.value
                );
                card = card.label_content(render_question_reference_inline(
                    &prefix,
                    &label_resolved,
                    TypographyRole::Control,
                    true,
                    label_color,
                    size,
                    cx,
                ));
            }
            if let Some(description) = description_resolved {
                if description.has_chips {
                    let prefix = format!(
                        "agent-question-option-desc-{id_text}-{}-{}",
                        field.field, option.value
                    );
                    card = card.description_content(render_question_reference_inline(
                        &prefix,
                        &description,
                        TypographyRole::Body,
                        false,
                        theme.colors.text.secondary,
                        size,
                        cx,
                    ));
                } else {
                    card = card.description(SharedString::from(description.plain));
                }
            }
            if option.recommended {
                card = card.recommended(t!("agent.question.recommended").into_owned());
            }
            if let Some(item) = media_item {
                let request = option_media_request(&item, image_first, compact_media, scale, cx);
                let presentation = self
                    .viewport
                    .read(cx)
                    .thumbnails
                    .read(cx)
                    .presentation(&request);
                let frame = MediaFrame::new(
                    ElementId::Name(
                        format!(
                            "agent-question-media-frame-{id_text}-{}-{}",
                            field.field, option.value
                        )
                        .into(),
                    ),
                    item.source().clone(),
                )
                .asset_type(AssetType::Image)
                .fit(MediaFit::Cover)
                .fill_container()
                .presentation(presentation)
                .corner_radius(theme.style.radius.md)
                .show_state_icon(false)
                .show_state_copy(false);
                card = card.media(frame);
            } else if media_missing {
                card = card.media_missing(true);
            }
            let panel = cx.weak_entity();
            let click_question_id = question_id.clone();
            let field_clone = field.clone();
            let inputs_clone = inputs.clone();
            card = card.on_click(move |_, window, cx| {
                if let Err(error) = panel.update(cx, |panel, cx| {
                    panel.activate_question_choice(
                        &click_question_id,
                        &field_clone,
                        QuestionChoice::Option(option_index),
                        inputs_clone.as_ref(),
                        true,
                        window,
                        cx,
                    );
                }) {
                    logging::warn!(reason = ?error, "agent panel released before question option");
                }
            });
            let panel = cx.weak_entity();
            let hover_question_id = question_id.clone();
            let field_name = field.field.clone();
            card = card.on_hover_change(move |hovered, _, cx| {
                if let Err(error) = panel.update(cx, |panel, cx| {
                    let changed = panel
                        .question_drafts
                        .entry(hover_question_id.clone())
                        .or_default()
                        .update_hovered(&field_name, option_index, hovered);
                    if changed {
                        cx.notify();
                    }
                }) {
                    logging::warn!(reason = ?error, "agent panel released before question hover");
                }
            });
            let card = record_question_option_bounds(
                card,
                field.field.clone(),
                option_index,
                draft.option_bounds.clone(),
            );
            option_cards.push(card);
        }
        let options_body = if image_first && columns > 1 {
            div()
                .w_full()
                .min_w_0()
                .grid()
                .grid_cols(columns)
                .gap(theme.style.space.control_gap)
                .children(option_cards)
                .into_any_element()
        } else {
            v_flex()
                .w_full()
                .min_w_0()
                .gap(theme.style.space.control_gap)
                .children(option_cards)
                .into_any_element()
        };
        let mut option_group = v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.control_gap)
            .child(
                div()
                    .relative()
                    .w_full()
                    .min_w_0()
                    .child(options_body)
                    .when_some(grid_probe, |wrapper, probe| wrapper.child(probe)),
            );
        if QuestionDraft::custom_allowed(field) {
            let other_index = options.len();
            let other_label = t!("agent.question.other").into_owned();
            let reveal_id = ElementId::Name(
                format!("agent-question-other-reveal-{id_text}-{}", field.field).into(),
            );
            let reveal_height = question_reveal(
                (reveal_id.clone(), "height"),
                custom_selected,
                crate::motion::MotionChannel::Spatial,
                window,
                cx,
            );
            let reveal_fade = question_reveal(
                (reveal_id, "fade"),
                custom_selected,
                crate::motion::MotionChannel::Opacity,
                window,
                cx,
            );
            let mut other = OptionCard::new(
                ElementId::Name(
                    format!("agent-question-option-{id_text}-{}-other", field.field).into(),
                ),
                SharedString::from(other_label.clone()),
            )
            .multiple(multi)
            .leading_icon(Icon::new(concept(Concept::Edit)))
            .selected(custom_selected)
            .disabled(expired)
            .focused(
                keyboard_focused && active_option_field && focused_index == other_index,
            );
            if (custom_selected || reveal_height > 0.0)
                && let Some(QuestionInput::Single(state)) = inputs.get(&custom_key)
            {
                let input = InputField::new(state)
                    .aria_label(SharedString::from(other_label.clone()))
                    .disabled(expired || !custom_selected)
                    .invalid(live_error.is_some());
                let input = gpui_kit::base::MotionReveal::new(
                    ElementId::Name(
                        format!("agent-question-other-clip-{id_text}-{}", field.field).into(),
                    ),
                    reveal_height,
                    input.into_any_element(),
                );
                other = other.child(
                    div()
                        .id(ElementId::Name(
                            format!("agent-question-other-input-{id_text}-{}", field.field)
                                .into(),
                        ))
                        .w_full()
                        .min_w_0()
                        .opacity(reveal_fade)
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(input),
                );
            }
            let panel = cx.weak_entity();
            let click_question_id = question_id.clone();
            let field_clone = field.clone();
            let inputs_clone = inputs.clone();
            other = other.on_click(move |_, window, cx| {
                if let Err(error) = panel.update(cx, |panel, cx| {
                    panel.activate_question_choice(
                        &click_question_id,
                        &field_clone,
                        QuestionChoice::Other,
                        inputs_clone.as_ref(),
                        true,
                        window,
                        cx,
                    );
                }) {
                    logging::warn!(reason = ?error, "agent panel released before question option");
                }
            });
            let panel = cx.weak_entity();
            let hover_question_id = question_id.clone();
            let field_name = field.field.clone();
            other = other.on_hover_change(move |hovered, _, cx| {
                if let Err(error) = panel.update(cx, |panel, cx| {
                    let changed = panel
                        .question_drafts
                        .entry(hover_question_id.clone())
                        .or_default()
                        .update_hovered(&field_name, other_index, hovered);
                    if changed {
                        cx.notify();
                    }
                }) {
                    logging::warn!(reason = ?error, "agent panel released before question hover");
                }
            });
            let other = record_question_option_bounds(
                other,
                field.field.clone(),
                options.len(),
                draft.option_bounds.clone(),
            );
            option_group = option_group.child(other);
        }
        column = column.child(option_group);
        if let Some(error) = live_error {
            column = column.child(question_error_caption(
                format!("agent-question-field-error-{field_id}"),
                error.clone(),
                selection,
                cx,
            ));
        }
        if is_note_field(field) {
            let note_key = question_note_key(&field.field);
            let note_visible = draft.note_open(&field.field)
                || text_values
                    .get(&note_key)
                    .is_some_and(|value| !value.trim().is_empty());
            if note_visible {
                if let Some(QuestionInput::Single(state)) = inputs.get(&note_key) {
                    let input = InputField::new(state)
                        .aria_label(t!("agent.question.note_placeholder").into_owned())
                        .disabled(expired);
                    let opacity = reveal_opacity(
                        ElementId::Name(
                            format!("agent-question-note-reveal-{id_text}-{}", field.field)
                                .into(),
                        ),
                        window,
                        cx,
                    );
                    column =
                        column.child(div().w_full().min_w_0().opacity(opacity).child(input));
                }
            } else {
                let panel = cx.weak_entity();
                let question_id = question_id.clone();
                let field_name = field.field.clone();
                let inputs_clone = inputs.clone();
                column = column.child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .justify_start()
                        .child(
                            action_button(
                                ElementId::Name(
                                    format!("agent-question-note-add-{id_text}-{}", field.field)
                                        .into(),
                                ),
                                !expired,
                                cx,
                            )
                            .ghost()
                            .icon(Icon::new(concept(Concept::Add)))
                            .label(t!("agent.question.add_note").into_owned())
                            .on_click(move |_, window, cx| {
                                if let Err(error) = panel.update(cx, |panel, cx| {
                                    panel.toggle_question_note(
                                        &question_id,
                                        &field_name,
                                        inputs_clone.as_ref(),
                                        window,
                                        cx,
                                    );
                                }) {
                                    logging::warn!(
                                        reason = ?error,
                                        "agent panel released before question note"
                                    );
                                }
                            }),
                        ),
                );
            }
        }
        let hovered_index = draft
            .hovered_option
            .as_ref()
            .filter(|(hovered_field, _)| hovered_field == &field.field)
            .map(|(_, index)| *index);
        let preview_indices = if custom_selected {
            Vec::new()
        } else {
            options
                .iter()
                .enumerate()
                .filter(|(_, option)| {
                    selected_values
                        .iter()
                        .any(|value| value == &option.value)
                })
                .map(|(index, _)| index)
                .collect::<Vec<_>>()
        };
        let active_preview = preview_indices
            .iter()
            .find_map(|index| option_preview(&options, *index))
            .or_else(|| {
                if active_option_field {
                    draft
                        .focused_option
                        .or_else(|| keyboard_focused.then_some(0))
                        .and_then(|index| option_preview(&options, index))
                } else {
                    None
                }
            })
            .or_else(|| hovered_index.and_then(|index| option_preview(&options, index)));
        if let Some((preview_index, preview_source)) = active_preview
            && let Some(preview_option) = options.get(preview_index)
        {
            let option_label =
                question_resolved_text(&question_option_label(preview_option), core_snapshot, &scope)
                    .plain;
            let preview_value = preview_option.value.as_str();
            let preview_key = format!("{}:{preview_value}", field.field);
            let expanded = draft.preview_expanded.as_deref() == Some(preview_key.as_str());
            let preview_source =
                readable_references_question_markdown(preview_source, core_snapshot, &scope);
            let needs_clip = preview_needs_clip(&preview_source);
            let max_height = theme.style.space.control_height * 5.;
            let source: Arc<str> = Arc::from(preview_source);
            let markdown = render_markdown_block(
                ElementId::Name(
                    format!(
                        "agent-question-preview-md-{id_text}-{}-{preview_value}",
                        field.field
                    )
                    .into(),
                ),
                &source,
                false,
                cx,
            );
            let body = div()
                .w_full()
                .min_w_0()
                .when(!expanded && needs_clip, |body| {
                    body.max_h(max_height).overflow_hidden()
                })
                .child(markdown);
            let mut preview_surface = Surface::new()
                .variant(SurfaceVariant::Inset)
                .w_full()
                .min_w_0()
                .padding(theme.style.space.control_gap)
                .gap(theme.style.space.control_gap)
                .child(
                    typography(div().min_w_0(), TypographyRole::Caption, size, cx)
                        .text_color(theme.colors.text.secondary)
                        .child(
                            t!("agent.question.preview_caption", option = option_label)
                                .into_owned(),
                        ),
                )
                .child(body);
            if needs_clip {
                let panel = cx.weak_entity();
                let question_id = question_id.clone();
                let preview_key = preview_key.clone();
                preview_surface = preview_surface.child(
                    action_button_sized(
                        ElementId::Name(
                            format!(
                                "agent-question-preview-toggle-{id_text}-{}-{preview_value}",
                                field.field
                            )
                            .into(),
                        ),
                        !expired,
                        Size::Small,
                        cx,
                    )
                    .ghost()
                    .label(if expanded {
                        t!("agent.tool.show_less").into_owned()
                    } else {
                        t!("agent.tool.show_more").into_owned()
                    })
                    .on_click(move |_, _, cx| {
                        if let Err(error) = panel.update(cx, |panel, cx| {
                            let draft = panel
                                .question_drafts
                                .entry(question_id.clone())
                                .or_default();
                            if expanded {
                                draft.preview_expanded = None;
                            } else {
                                draft.preview_expanded = Some(preview_key.clone());
                            }
                            cx.notify();
                        }) {
                            logging::warn!(
                                reason = ?error,
                                "agent panel released before preview toggle"
                            );
                        }
                    }),
                );
            }
            let opacity = reveal_opacity(
                ElementId::Name(
                    format!(
                        "agent-question-preview-reveal-{id_text}-{}-{preview_value}",
                        field.field
                    )
                    .into(),
                ),
                window,
                cx,
            );
            column = column.child(div().w_full().min_w_0().opacity(opacity).child(preview_surface));
        }
        column.into_any_element()
    }

    fn scroll_question_choice_into_view(
        &self,
        question_id: &app::QuestionId,
        field: &str,
        option_index: usize,
        cx: &mut Context<Self>,
    ) {
        let Some(draft) = self.question_drafts.get(question_id) else {
            return;
        };
        let bounds = {
            let map = draft.option_bounds.borrow();
            let Some(bounds) = map
                .get(field)
                .and_then(|entries| entries.get(option_index).copied().flatten())
            else {
                return;
            };
            bounds
        };
        let viewport = draft.scroll.bounds();
        if viewport.size.height <= Pixels::ZERO || bounds.size.height <= Pixels::ZERO {
            return;
        }
        let margin = cx.global::<AppTheme>().style.space.field_detail_gap;
        let current = draft.scroll.offset();
        let max = draft.scroll.max_offset();
        let top_limit = viewport.top() + margin;
        let bottom_limit = viewport.bottom() - margin;
        let visible_height = bottom_limit - top_limit;
        if visible_height <= Pixels::ZERO {
            return;
        }
        let mut y = current.y;
        if bounds.size.height >= visible_height {
            y += top_limit - bounds.top();
        } else if bounds.top() < top_limit {
            y += top_limit - bounds.top();
        } else if bounds.bottom() > bottom_limit {
            y -= bounds.bottom() - bottom_limit;
        }
        let y = y.clamp(-max.y, Pixels::ZERO);
        if y == current.y {
            return;
        }
        let delta = y - current.y;
        draft.scroll.set_offset(gpui_kit::point(current.x, y));
        if let Some(entries) = draft.option_bounds.borrow_mut().get_mut(field) {
            for bounds in entries.iter_mut().flatten() {
                bounds.origin.y = bounds.origin.y + delta;
            }
        }
        cx.notify();
    }

    fn navigate_question_step(
        &mut self,
        question_id: &app::QuestionId,
        request: &app::QuestionRequest,
        target_step: usize,
        inputs: &HashMap<String, QuestionInput>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !is_multi_step_question(request) {
            return;
        }
        let count = request.fields.len();
        let target_step = target_step.min(count.saturating_sub(1));
        let field = &request.fields[target_step];
        let first_option = QuestionDraft::first_option_index(field);
        let focus_handle = self.question_focuses.get(question_id).cloned();
        {
            let draft = self.question_drafts.entry(question_id.clone()).or_default();
            draft.step = target_step;
            draft.focused_option = first_option;
            draft.hovered_option = None;
            draft.preview_expanded = None;
            draft
                .scroll
                .set_offset(gpui_kit::point(Pixels::ZERO, Pixels::ZERO));
            draft.pending_scroll = None;
            draft.option_bounds.borrow_mut().clear();
        }
        if first_option.is_some() {
            if let Some(handle) = focus_handle {
                handle.focus(window, cx);
            }
        } else {
            let key = field.field.clone();
            focus_question_input(inputs, &key, window, cx);
        }
        cx.notify();
    }

    fn activate_question_choice(
        &mut self,
        question_id: &app::QuestionId,
        field: &app::QuestionField,
        choice: QuestionChoice,
        inputs: &HashMap<String, QuestionInput>,
        move_focus_to_input: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let multi = QuestionDraft::is_multi(field);
        let options = question_options(field);
        let custom_key = question_custom_key(&field.field);
        let focus_handle = self.question_focuses.get(question_id).cloned();
        match choice {
            QuestionChoice::Option(index) => {
                let Some(option) = options.get(index) else {
                    return;
                };
                let value = option.value.clone();
                {
                    let draft = self.question_drafts.entry(question_id.clone()).or_default();
                    draft.select(field, &value);
                    draft.focused_option = Some(index);
                    draft.hovered_option = None;
                    draft.error = None;
                }
                if !multi && QuestionDraft::custom_allowed(field) {
                    clear_question_input(inputs, &custom_key, window, cx);
                }
                if let Some(handle) = focus_handle {
                    handle.focus(window, cx);
                }
            }
            QuestionChoice::Other => {
                let now_selected;
                {
                    let draft = self.question_drafts.entry(question_id.clone()).or_default();
                    now_selected = draft.activate_custom(field);
                    draft.focused_option = Some(options.len());
                    draft.hovered_option = None;
                    draft.error = None;
                }
                if now_selected {
                    if move_focus_to_input {
                        focus_question_input(inputs, &custom_key, window, cx);
                    } else if let Some(handle) = focus_handle {
                        handle.focus(window, cx);
                    }
                } else {
                    clear_question_input(inputs, &custom_key, window, cx);
                    if let Some(handle) = focus_handle {
                        handle.focus(window, cx);
                    }
                }
            }
        }
        let focus_index = match choice {
            QuestionChoice::Option(index) => index,
            QuestionChoice::Other => options.len(),
        };
        self.scroll_question_choice_into_view(question_id, &field.field, focus_index, cx);
        cx.notify();
    }

    fn toggle_question_note(
        &mut self,
        question_id: &app::QuestionId,
        field: &str,
        inputs: &HashMap<String, QuestionInput>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.question_drafts
            .entry(question_id.clone())
            .or_default()
            .reveal_note(field);
        let key = question_note_key(field);
        focus_question_input(inputs, &key, window, cx);
        cx.notify();
    }

    fn advance_or_submit_question(
        &mut self,
        question: &app::PendingQuestion,
        inputs: &HashMap<String, QuestionInput>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let request = question.request();
        if is_multi_step_question(request) {
            let current = self
                .question_drafts
                .get(question.id())
                .map(|draft| draft.step)
                .unwrap_or(0)
                .min(request.fields.len().saturating_sub(1));
            if current + 1 < request.fields.len() {
                self.navigate_question_step(
                    question.id(),
                    request,
                    current + 1,
                    inputs,
                    window,
                    cx,
                );
                return;
            }
        }
        let text_values = read_question_text_values(inputs, cx);
        self.submit_question(question.clone(), text_values, inputs, window, cx);
    }

    fn handle_question_key(
        &mut self,
        question: &app::PendingQuestion,
        inputs: &HashMap<String, QuestionInput>,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let request = question.request();
        let question_id = question.id();
        let key = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;
        if self.question_answers.expired(question_id) {
            return false;
        }
        if modifiers.secondary(cx) && !modifiers.alt && key == "enter" {
            self.advance_or_submit_question(question, inputs, window, cx);
            return true;
        }
        let Some(focus_handle) = self.question_focuses.get(question_id).cloned() else {
            return false;
        };
        if !focus_handle.is_focused(window) {
            return false;
        }
        if modifiers.secondary(cx) {
            return false;
        }
        let multi_step = is_multi_step_question(request);
        let current_step = if multi_step {
            self.question_drafts
                .get(question_id)
                .map(|draft| draft.step)
                .unwrap_or(0)
                .min(request.fields.len().saturating_sub(1))
        } else {
            0
        };
        if modifiers.alt && matches!(key, "left" | "right") && !modifiers.shift {
            if !multi_step {
                return false;
            }
            let target = if key == "left" {
                current_step.saturating_sub(1)
            } else {
                (current_step + 1).min(request.fields.len().saturating_sub(1))
            };
            self.navigate_question_step(question_id, request, target, inputs, window, cx);
            return true;
        }
        if key == "enter" && !modifiers.modified() {
            self.advance_or_submit_question(question, inputs, window, cx);
            return true;
        }
        let active_field_index = if multi_step {
            request
                .fields
                .get(current_step)
                .filter(|field| field_has_options(field) || QuestionDraft::custom_allowed(field))
                .map(|_| current_step)
        } else {
            request
                .fields
                .iter()
                .position(|field| field_has_options(field) || QuestionDraft::custom_allowed(field))
        };
        let Some(field_index) = active_field_index else {
            return false;
        };
        let field = &request.fields[field_index];
        let options = question_options(field);
        let row_count = options.len() + usize::from(QuestionDraft::custom_allowed(field));
        if row_count == 0 {
            return false;
        }
        let current_index = self
            .question_drafts
            .get(question_id)
            .and_then(|draft| draft.focused_option)
            .unwrap_or(0)
            .min(row_count.saturating_sub(1));
        match key {
            "up" | "down" if !modifiers.modified() => {
                let next = if key == "up" {
                    (current_index + row_count - 1) % row_count
                } else {
                    (current_index + 1) % row_count
                };
                {
                    let draft = self.question_drafts.entry(question_id.clone()).or_default();
                    draft.focused_option = Some(next);
                }
                self.scroll_question_choice_into_view(question_id, &field.field, next, cx);
                cx.notify();
                true
            }
            "space" if !modifiers.modified() => {
                let choice = if current_index < options.len() {
                    QuestionChoice::Option(current_index)
                } else {
                    QuestionChoice::Other
                };
                self.activate_question_choice(
                    question_id, field, choice, inputs, true, window, cx,
                );
                true
            }
            _ if !modifiers.modified()
                && key.chars().count() == 1
                && key.chars().next().is_some_and(|ch| ch.is_ascii_digit()) =>
            {
                let Some(digit) = key.chars().next().and_then(|ch| ch.to_digit(10)) else {
                    return false;
                };
                if digit == 0 {
                    return false;
                }
                let index = (digit as usize).saturating_sub(1);
                if index >= options.len() {
                    return false;
                }
                self.activate_question_choice(
                    question_id,
                    field,
                    QuestionChoice::Option(index),
                    inputs,
                    true,
                    window,
                    cx,
                );
                true
            }
            _ => false,
        }
    }

    fn submit_question(
        &mut self,
        question: app::PendingQuestion,
        text_values: HashMap<String, String>,
        inputs: &HashMap<String, QuestionInput>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = question.id().clone();
        let request = question.request().clone();
        let mut draft = self.question_drafts.get(&id).cloned().unwrap_or_default();
        let answer = match draft.build_answer(&request, &text_values) {
            Ok(answer) => answer,
            Err(errors) => {
                let first_field = errors.first().map(|error| error.field.clone());
                let mut messages = HashMap::new();
                for error in &errors {
                    messages.insert(error.field.clone(), error.message.clone());
                }
                let error_step = first_field
                    .as_deref()
                    .and_then(|field| {
                        request
                            .fields
                            .iter()
                            .position(|question_field| question_field.field == field)
                    });
                let mut focus_key = None;
                let mut focus_card = false;
                let mut scroll_target: Option<(String, usize)> = None;
                let previous_step = draft.step;
                if is_multi_step_question(&request) && !request.fields.is_empty() {
                    let step = error_step
                        .unwrap_or(draft.step)
                        .min(request.fields.len().saturating_sub(1));
                    draft.step = step;
                    draft.focused_option =
                        QuestionDraft::first_option_index(&request.fields[step]);
                    draft.hovered_option = None;
                    draft.preview_expanded = None;
                    if step != previous_step {
                        draft
                            .scroll
                            .set_offset(gpui_kit::point(Pixels::ZERO, Pixels::ZERO));
                        draft.option_bounds.borrow_mut().clear();
                    }
                }
                let step_changed = draft.step != previous_step;
                let target_field = error_step
                    .and_then(|index| request.fields.get(index))
                    .or_else(|| request.fields.get(draft.step));
                if let Some(field) = target_field {
                    let field_error = first_field.as_deref() == Some(field.field.as_str());
                    if field_error {
                        draft.focused_option = QuestionDraft::first_option_index(field);
                        if field_has_options(field) {
                            let custom_text = text_values
                                .get(&question_custom_key(&field.field))
                                .map(String::as_str)
                                .unwrap_or_default();
                            if QuestionDraft::custom_allowed(field)
                                && draft.custom_selected(field, custom_text)
                            {
                                focus_key = Some(question_custom_key(&field.field));
                                scroll_target = Some((
                                    field.field.clone(),
                                    question_options(field).len(),
                                ));
                            } else {
                                focus_card = true;
                                scroll_target = Some((
                                    field.field.clone(),
                                    draft.focused_option.unwrap_or(0),
                                ));
                            }
                        } else {
                            focus_key = Some(field.field.clone());
                        }
                    }
                } else if first_field.as_deref() == Some(QUESTION_FREE_TEXT_FIELD) {
                    focus_key = Some(QUESTION_FREE_TEXT_FIELD.to_owned());
                }
                draft.field_errors = messages;
                draft.error = None;
                draft.pending_scroll = if step_changed {
                    scroll_target.clone()
                } else {
                    None
                };
                self.question_drafts.insert(id.clone(), draft);
                let focus_handle = self.question_focuses.get(&id).cloned();
                if let Some(key) = focus_key {
                    focus_question_input(inputs, &key, window, cx);
                } else if focus_card && let Some(handle) = focus_handle {
                    handle.focus(window, cx);
                }
                if !step_changed && let Some((field_name, option_index)) = scroll_target {
                    self.scroll_question_choice_into_view(
                        &id,
                        &field_name,
                        option_index,
                        cx,
                    );
                }
                cx.notify();
                return;
            }
        };
        draft.error = None;
        draft.field_errors.clear();
        draft.pending_scroll = None;
        self.question_drafts.insert(id.clone(), draft);
        if !self.question_answers.begin(&id) {
            return;
        }
        cx.notify();
        let handle = self.app_state.read(cx).handle().clone();
        let result = handle.answer_question(id.clone(), answer);
        self.finish_question_answer(&id, result, cx);
    }

    fn skip_question(&mut self, question: app::PendingQuestion, cx: &mut Context<Self>) {
        let id = question.id().clone();
        if !self.question_answers.begin(&id) {
            return;
        }
        cx.notify();
        let handle = self.app_state.read(cx).handle().clone();
        let result = handle.skip_question(id.clone());
        self.finish_question_answer(&id, result, cx);
    }

    fn finish_question_answer(
        &mut self,
        id: &app::QuestionId,
        result: Result<(), app::AppError>,
        cx: &mut Context<Self>,
    ) {
        if let Some(error) = self.question_answers.finish(id, result) {
            self.report_error(error, cx);
        }
        cx.notify();
    }

    fn render_activity(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let activity = self.activity.as_ref()?;
        let theme = cx.global::<AppTheme>();
        let (icon, color, text) = match activity {
            RunActivity::Waiting => (
                Concept::Thinking,
                theme.colors.text.muted,
                t!("agent.activity.waiting").into_owned(),
            ),
            RunActivity::Retrying {
                attempt,
                attempts,
                remaining,
                error_code,
            } => {
                let reason = retry_reason_label(error_code);
                let text = if *remaining > 0 {
                    t!(
                        "agent.activity.retrying",
                        reason = reason.as_str(),
                        seconds = *remaining,
                        attempt = *attempt,
                        total = *attempts
                    )
                    .into_owned()
                } else {
                    t!(
                        "agent.activity.retrying_now",
                        reason = reason.as_str(),
                        attempt = *attempt,
                        total = *attempts
                    )
                    .into_owned()
                };
                (Concept::Retry, theme.colors.status.warning, text)
            }
        };
        Some(
            h_flex()
                .id("agent-activity-status")
                .w_full()
                .min_w_0()
                .px_3()
                .pb_2()
                .items_center()
                .gap_2()
                .child(
                    Icon::new(concept(icon))
                        .with_size(Size::Small)
                        .text_color(color),
                )
                .child(
                    typography(
                        div().min_w_0().flex_1(),
                        TypographyRole::Caption,
                        Size::Small,
                        cx,
                    )
                    .text_color(theme.colors.text.secondary)
                    .child(SharedString::from(text)),
                )
                .into_any_element(),
        )
    }

    fn render_rewind_banner(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.rewind.as_ref()?;
        let theme = cx.global::<AppTheme>();
        Some(
            h_flex()
                .id("agent-rewind-banner")
                .w_full()
                .min_w_0()
                .px_3()
                .pb_2()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    h_flex()
                        .min_w_0()
                        .flex_1()
                        .items_center()
                        .gap_2()
                        .child(
                            Icon::new(concept(Concept::Edit))
                                .with_size(Size::Small)
                                .text_color(theme.colors.text.secondary),
                        )
                        .child(
                            typography(
                                div().min_w_0().flex_1(),
                                TypographyRole::Caption,
                                Size::Small,
                                cx,
                            )
                            .text_color(theme.colors.text.secondary)
                            .child(t!("agent.rewind.banner").into_owned()),
                        ),
                )
                .child(
                    action_button_sized("agent-rewind-cancel", true, Size::Small, cx)
                        .ghost()
                        .label(t!("shell.action.cancel").into_owned())
                        .on_click(cx.listener(|panel, _, window, cx| {
                            panel.cancel_rewind(window, cx);
                        })),
                )
                .into_any_element(),
        )
    }

    fn render_sidebar_surface_toggles(&self, cx: &App) -> Option<AnyElement> {
        if self.sidebar_surfaces.is_empty() {
            return None;
        }
        let theme = cx.global::<AppTheme>();
        let mut row = h_flex()
            .items_center()
            .gap(theme.style.space.control_gap);
        for descriptor in &self.sidebar_surfaces {
            let Some(key) = surface_key_for_descriptor(descriptor, None) else {
                continue;
            };
            let selected = self.open_sidebar_surface.as_ref() == Some(&key);
            let label = if descriptor.title().is_empty() {
                SharedString::from(descriptor.plugin_name().to_owned())
            } else {
                SharedString::from(descriptor.title().to_owned())
            };
            let tooltip = if descriptor.plugin_name().is_empty() {
                label.clone()
            } else {
                let title: &str = label.as_ref();
                SharedString::from(
                    t!(
                        "agent.plugin.surface_action_tooltip",
                        title = title,
                        plugin = descriptor.plugin_name()
                    )
                    .into_owned(),
                )
            };
            let panel = self.self_weak.clone();
            let toggle_key = key.clone();
            let id = ElementId::Name(format!("agent-surface-sidebar-{}", key.token()).into());
            row = row.child(
                ToggleChip::new(id, label)
                    .selected(selected)
                    .with_size(Size::Small)
                    .tooltip(tooltip)
                    .on_change(move |_, _, cx| {
                        if let Some(panel) = panel.upgrade() {
                            panel.update(cx, |panel, cx| {
                                panel.toggle_sidebar_surface(toggle_key.clone(), cx);
                            });
                        }
                    }),
            );
        }
        Some(row.into_any_element())
    }

    fn surface_title(&self, key: &SurfaceKey) -> (SharedString, SharedString) {
        let descriptor = self
            .sidebar_surfaces
            .iter()
            .chain(self.composer_surfaces.iter())
            .chain(self.message_surfaces.iter())
            .find(|descriptor| surface_descriptor_matches_key(descriptor, key));
        match descriptor {
            Some(descriptor) => {
                let title = if descriptor.title().is_empty() {
                    SharedString::from(descriptor.plugin_name().to_owned())
                } else {
                    SharedString::from(descriptor.title().to_owned())
                };
                (
                    title,
                    SharedString::from(descriptor.plugin_name().to_owned()),
                )
            }
            None => (
                SharedString::from(key.plugin_id.as_str().to_owned()),
                SharedString::from(key.plugin_id.as_str().to_owned()),
            ),
        }
    }

    fn render_active_surfaces(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let mut keys = Vec::new();
        if let Some(key) = self.open_sidebar_surface.as_ref() {
            keys.push(key.clone());
        }
        if let Some(key) = self.open_message_surface.as_ref()
            && self.open_sidebar_surface.as_ref() != Some(key)
        {
            keys.push(key.clone());
        }
        if keys.is_empty() {
            return None;
        }
        let theme = cx.global::<AppTheme>().clone();
        let mut column = v_flex()
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .gap(theme.style.space.control_gap)
            .px(theme.style.space.panel_padding)
            .pt(theme.style.space.panel_padding);
        for key in &keys {
            column = column.child(self.render_surface_panel(key, window, cx));
        }
        Some(column.into_any_element())
    }

    fn render_surface_panel(
        &self,
        key: &SurfaceKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let size = theme.style.default_size;
        let (title, plugin_name) = self.surface_title(key);
        let token = key.token();
        let close_panel = self.self_weak.clone();
        let close_key = key.clone();
        let close = IconButton::new(
            ElementId::Name(format!("agent-plugin-surface-close-{token}").into()),
            concept(Concept::Close),
            t!("agent.plugin.surface_close"),
        )
        .with_size(Size::Small)
        .on_click(move |_, _, cx| {
            if let Some(panel) = close_panel.upgrade() {
                panel.update(cx, |panel, cx| panel.close_surface(&close_key, cx));
            }
        });
        let header = h_flex()
            .w_full()
            .min_w_0()
            .items_center()
            .gap(theme.style.space.control_gap)
            .child(
                Icon::new(concept(Concept::Plugins))
                    .with_size(Size::Small)
                    .text_color(theme.colors.text.secondary),
            )
            .child(
                typography(div().min_w_0().truncate(), TypographyRole::Control, size, cx)
                    .text_color(theme.colors.text.primary)
                    .child(title),
            )
            .when(!plugin_name.is_empty(), |row| {
                row.child(
                    typography(
                        div().flex_1().min_w_0().truncate(),
                        TypographyRole::Caption,
                        size,
                        cx,
                    )
                    .text_color(theme.colors.text.muted)
                    .child(SharedString::from(
                        t!(
                            "agent.plugin.surface_from",
                            plugin = plugin_name.as_str()
                        )
                        .into_owned(),
                    )),
                )
            })
            .child(div().ml_auto().child(close));
        div()
            .id(ElementId::Name(format!("agent-plugin-surface-{token}").into()))
            .w_full()
            .min_w_0()
            .child(
                Surface::new()
                    .variant(SurfaceVariant::Inset)
                    .padding(theme.style.space.panel_padding)
                    .child(
                        v_flex()
                            .w_full()
                            .min_w_0()
                            .gap(theme.style.space.control_gap)
                            .child(header)
                            .child(self.render_surface_body(key, window, cx)),
                    ),
            )
            .into_any_element()
    }

    fn render_surface_body(
        &self,
        key: &SurfaceKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let entry = self.surface_entries.get(key);
        if let Some(error) = entry.and_then(|entry| entry.error.clone()) {
            return self.render_surface_error(key, error, cx);
        }
        let loading = entry.is_none_or(|entry| {
            entry.loading
                || entry
                    .view
                    .as_ref()
                    .is_some_and(|view| view.busy() && view.tree().is_none())
        });
        if let Some(entry) = entry
            && let Some(view) = entry.view.as_ref()
        {
            if view.tree().is_none() {
                if let Some(error) = view.error() {
                    return self.render_surface_error(
                        key,
                        SharedString::from(error.to_owned()),
                        cx,
                    );
                }
                if loading || view.busy() {
                    return surface_loading_row(cx);
                }
                return surface_empty_caption(cx);
            }
            let mut column = v_flex()
                .w_full()
                .min_w_0()
                .gap(theme.style.space.control_gap);
            if let Some(error) = view.error() {
                column = column.child(
                    InlineAlert::new(
                        ElementId::Name(
                            format!("agent-plugin-surface-plugin-error-{}", key.token()).into(),
                        ),
                        SharedString::from(error.to_owned()),
                    )
                    .tone(StatusTone::Danger),
                );
            }
            if loading {
                column = column.child(surface_loading_row(cx));
            }
            if let Some(tree) = view.tree() {
                let enabled = !loading && !view.busy();
                let sink = surface_event_sink(self.self_weak.clone(), key.clone());
                let resolver = |label: &str| resolve_surface_label(label);
                column = column.child(plugin_ui::render_ui_tree(
                    &key.plugin_id,
                    tree,
                    view.revision(),
                    &entry.inputs,
                    enabled,
                    window,
                    cx,
                    &resolver,
                    sink,
                ));
            }
            return column.into_any_element();
        }
        if loading {
            surface_loading_row(cx)
        } else {
            surface_empty_caption(cx)
        }
    }

    fn render_surface_error(
        &self,
        key: &SurfaceKey,
        message: SharedString,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let token = key.token();
        let panel = self.self_weak.clone();
        let retry_key = key.clone();
        let retry = action_button(
            ElementId::Name(format!("agent-plugin-surface-retry-{token}").into()),
            true,
            cx,
        )
        .small()
        .label(t!("shell.action.retry").into_owned())
        .on_click(move |_, _, cx| {
            if let Some(panel) = panel.upgrade() {
                panel.update(cx, |panel, cx| {
                    panel.request_surface_render(retry_key.clone(), cx);
                });
            }
        });
        InlineAlert::new(
            ElementId::Name(format!("agent-plugin-surface-error-{token}").into()),
            message,
        )
        .tone(StatusTone::Danger)
        .title(t!("agent.plugin.surface_unavailable").into_owned())
        .action(retry)
        .into_any_element()
    }

    fn render_plugin_notices(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let session = &self.plugin_session;
        let applied_overlays = self
            .plugin_audit
            .overlays
            .iter()
            .filter(|overlay| overlay.applied)
            .collect::<Vec<_>>();
        let applied_params = self
            .plugin_audit
            .param_adjustments
            .iter()
            .filter(|adjustment| adjustment.applied)
            .collect::<Vec<_>>();
        let replays = self
            .plugin_audit
            .replays
            .iter()
            .filter(|replay| replay.outcome == "replayed")
            .collect::<Vec<_>>();
        let has_extra_usage = !self.plugin_audit.retries.is_empty()
            || self.plugin_audit.extra_input_tokens > 0
            || self.plugin_audit.extra_output_tokens > 0;
        if session.participants.is_empty()
            && session.replace_all.is_none()
            && session.dropped.is_empty()
            && applied_overlays.is_empty()
            && applied_params.is_empty()
            && replays.is_empty()
            && !has_extra_usage
        {
            return None;
        }
        let theme = cx.global::<AppTheme>();
        let size = theme.style.default_size;
        let mut column = v_flex()
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .gap(theme.style.space.control_gap)
            .px(theme.style.space.panel_padding)
            .pt(theme.style.space.panel_padding);
        if !session.participants.is_empty() {
            let names = session.participants.iter().map(|participant| {
                Tag::new()
                    .outline()
                    .with_size(Size::Small)
                    .child(SharedString::from(participant.plugin_name.clone()))
                    .into_any_element()
            });
            column = column.child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .flex_wrap()
                    .items_center()
                    .gap(theme.style.space.field_detail_gap)
                    .child(
                        Icon::new(concept(Concept::Plugins))
                            .with_size(Size::Small)
                            .text_color(theme.colors.text.secondary),
                    )
                    .child(
                        typography(div(), TypographyRole::Caption, size, cx)
                            .text_color(theme.colors.text.secondary)
                            .child(SharedString::from(
                                t!("agent.plugin.participants").into_owned(),
                            )),
                    )
                    .children(names),
            );
        }
        if let Some(provider) = session.replace_all.clone() {
            let provider_for_action = provider.clone();
            let action = action_button("agent-plugin-replace-all-off", true, cx)
                .small()
                .label(t!("agent.plugin.turn_off").into_owned())
                .on_click(cx.listener(move |panel, _, _, cx| {
                    panel.set_replace_all_contribution(provider_for_action.clone(), false, cx);
                }));
            column = column.child(
                InlineAlert::new(
                    "agent-plugin-replace-all-banner",
                    t!(
                        "agent.plugin.replace_all_banner",
                        plugin = provider.plugin_name.as_str()
                    )
                    .into_owned(),
                )
                .tone(StatusTone::Info)
                .action(action),
            );
        }
        for dropped in &session.dropped {
            column = column.child(
                InlineAlert::new(
                    ElementId::Name(
                        format!(
                            "agent-plugin-drop-{}-{}",
                            dropped.plugin_id, dropped.reason
                        )
                        .into(),
                    ),
                    plugin_drop_message(dropped),
                )
                .tone(StatusTone::Warning),
            );
        }
        for overlay in applied_overlays {
            let key = overlay_disclosure_key(overlay);
            let disclosure_id =
                ElementId::Name(format!("agent-plugin-overlay-{key}").into());
            let badge_id =
                ElementId::Name(format!("agent-plugin-overlay-badge-{key}").into());
            let label = SharedString::from(
                t!(
                    "agent.plugin.overlay_modified",
                    plugin = overlay.plugin_id.as_str()
                )
                .into_owned(),
            );
            let summary = h_flex()
                .w_full()
                .min_w_0()
                .items_center()
                .gap(theme.style.space.control_gap)
                .child(
                    StatusBadge::new(StatusTone::Info, label)
                        .variant(StatusBadgeVariant::Soft)
                        .id(badge_id),
                );
            let edits = crate::format::integer(
                i64::try_from(overlay.edits_count).unwrap_or(i64::MAX),
            );
            let inserted = crate::format::integer(
                i64::try_from(overlay.inserted_count).unwrap_or(i64::MAX),
            );
            let before = if overlay.tools_before.is_empty() {
                t!("agent.plugin.none").into_owned()
            } else {
                overlay.tools_before.join(", ")
            };
            let after = if overlay.tools_after.is_empty() {
                t!("agent.plugin.none").into_owned()
            } else {
                overlay.tools_after.join(", ")
            };
            let tools = t!(
                "agent.plugin.overlay_tools_transition",
                before = before.as_str(),
                after = after.as_str()
            )
            .into_owned();
            let dropped_tool_messages = if overlay.drop_tool_messages {
                t!("agent.plugin.yes").into_owned()
            } else {
                t!("agent.plugin.no").into_owned()
            };
            let repairs = if overlay.repairs.is_empty() {
                t!("agent.plugin.none").into_owned()
            } else {
                overlay.repairs.join(", ")
            };
            let base_digest = short_digest_text(overlay.base_sha256.as_ref());
            let effective_digest = short_digest_text(overlay.effective_sha256.as_ref());
            let details = v_flex()
                .w_full()
                .min_w_0()
                .gap(theme.style.space.control_gap)
                .pt(theme.style.space.control_gap)
                .child(plugin_audit_detail_row(
                    SharedString::from(t!("agent.plugin.overlay_edits").into_owned()),
                    SharedString::from(edits),
                    cx,
                ))
                .child(plugin_audit_detail_row(
                    SharedString::from(t!("agent.plugin.overlay_inserted").into_owned()),
                    SharedString::from(inserted),
                    cx,
                ))
                .child(plugin_audit_detail_row(
                    SharedString::from(t!("agent.plugin.overlay_tools").into_owned()),
                    SharedString::from(tools),
                    cx,
                ))
                .child(plugin_audit_detail_row(
                    SharedString::from(
                        t!("agent.plugin.overlay_drop_tool_messages").into_owned(),
                    ),
                    SharedString::from(dropped_tool_messages),
                    cx,
                ))
                .child(plugin_audit_detail_row(
                    SharedString::from(t!("agent.plugin.overlay_repairs").into_owned()),
                    SharedString::from(repairs),
                    cx,
                ))
                .child(plugin_audit_detail_row(
                    SharedString::from(
                        t!("agent.plugin.overlay_base_digest").into_owned(),
                    ),
                    base_digest,
                    cx,
                ))
                .child(plugin_audit_detail_row(
                    SharedString::from(
                        t!("agent.plugin.overlay_effective_digest").into_owned(),
                    ),
                    effective_digest,
                    cx,
                ));
            let expanded = self.expanded_overlays.contains(&key);
            let panel = self.self_weak.clone();
            let toggle_key = key.clone();
            column = column.child(
                Disclosure::new(disclosure_id)
                    .bordered(true)
                    .with_size(Size::Small)
                    .expanded(expanded)
                    .on_change(move |expanded, _, cx| {
                        if let Some(panel) = panel.upgrade() {
                            panel.update(cx, |panel, cx| {
                                if *expanded {
                                    panel.expanded_overlays.insert(toggle_key.clone());
                                } else {
                                    panel.expanded_overlays.remove(&toggle_key);
                                }
                                cx.notify();
                            });
                        }
                    })
                    .summary(summary)
                    .child(details),
            );
        }
        for adjustment in applied_params {
            let key = format!(
                "{}-{}-{}",
                adjustment.plugin_id, adjustment.request_id, adjustment.id
            );
            let label = SharedString::from(
                t!(
                    "agent.plugin.param_adjusted",
                    plugin = adjustment.plugin_id.as_str()
                )
                .into_owned(),
            );
            let requested = json_value_text(&adjustment.requested_value);
            let effective = json_value_text(&adjustment.effective_value);
            let mut detail = t!(
                "agent.plugin.param_detail",
                id = adjustment.id.as_str(),
                requested = requested.as_str(),
                effective = effective.as_str()
            )
            .into_owned();
            if adjustment.clamped {
                detail.push_str(" · ");
                detail.push_str(&t!("agent.plugin.param_clamped"));
            }
            column = column.child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .flex_wrap()
                    .items_center()
                    .gap(theme.style.space.control_gap)
                    .child(
                        StatusBadge::new(StatusTone::Info, label)
                            .variant(StatusBadgeVariant::Soft)
                            .id(ElementId::Name(
                                format!("agent-plugin-param-badge-{key}").into(),
                            )),
                    )
                    .child(
                        typography(
                            div().min_w_0().whitespace_normal(),
                            TypographyRole::Caption,
                            size,
                            cx,
                        )
                        .text_color(theme.colors.text.secondary)
                        .child(SharedString::from(detail)),
                    ),
            );
        }
        for replay in replays {
            let key = format!(
                "{}-{}-{}",
                replay.plugin_id, replay.request_id, replay.attempt
            );
            column = column.child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .flex_wrap()
                    .items_center()
                    .gap(theme.style.space.control_gap)
                    .child(
                        StatusBadge::new(
                            StatusTone::Info,
                            SharedString::from(t!("agent.plugin.replayed_badge").into_owned()),
                        )
                        .variant(StatusBadgeVariant::Soft)
                        .id(ElementId::Name(
                            format!("agent-plugin-replay-{key}").into(),
                        )),
                    )
                    .child(
                        typography(div().min_w_0(), TypographyRole::Caption, size, cx)
                            .text_color(theme.colors.text.muted)
                            .child(SharedString::from(replay.plugin_id.clone())),
                    ),
            );
        }
        if has_extra_usage {
            let input = crate::format::tokens(self.plugin_audit.extra_input_tokens);
            let output = crate::format::tokens(self.plugin_audit.extra_output_tokens);
            let retry_count = self.plugin_audit.retries.len();
            let label = SharedString::from(
                t!(
                    "agent.plugin.extra_usage",
                    count = retry_count,
                    input = input.as_str(),
                    output = output.as_str()
                )
                .into_owned(),
            );
            column = column.child(
                h_flex()
                    .id("agent-plugin-extra-usage")
                    .child(
                        StatusBadge::new(StatusTone::Warning, label)
                            .variant(StatusBadgeVariant::Soft)
                            .id("agent-plugin-extra-usage-badge"),
                    ),
            );
        }
        Some(column.into_any_element())
    }

    fn render_error(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let chat_error = self.error.as_ref()?;
        let localized = localize_error(&chat_error.error);
        let retry_wait = chat_error
            .retry_remaining
            .filter(|remaining| *remaining > 0);
        let tone = error_tone(&chat_error.error);
        let retry_label = retry_wait.map_or_else(
            || SharedString::from(t!("agent.retry.button").into_owned()),
            |seconds| {
                SharedString::from(t!("agent.retry.countdown", seconds = seconds).into_owned())
            },
        );
        let action = if chat_error.error.code().as_str() == "agent.turn_limit_reached"
            && !self.session_running
            && !self.session_readonly
        {
            Some(
                action_button("agent-error-continue", true, cx)
                    .label(SharedString::from(t!("agent.continue.button").into_owned()))
                    .on_click(cx.listener(|panel, _, _, cx| panel.continue_limited_run(cx))),
            )
        } else {
            (chat_error.error.retryable() && self.last_message.is_some()).then(|| {
                action_button("agent-error-retry", retry_wait.is_none(), cx)
                    .label(retry_label)
                    .on_click(cx.listener(|panel, _, _, cx| panel.retry(cx)))
            })
        };
        let selection = self.viewport.read(cx).selection.clone();
        let close: Box<dyn Fn(&ClickEvent, &mut Window, &mut App)> =
            Box::new(cx.listener(|panel, _: &ClickEvent, _, cx| panel.dismiss_error(cx)));
        let alert = selectable_alert(
            ElementId::Name("agent-error".into()),
            SharedString::from(localized.message),
            localized.external_quote.map(SharedString::from),
            tone,
            action,
            Some(close),
            Some(&selection),
            cx,
        );
        Some(div().px_3().pb_2().child(alert).into_any_element())
    }
}

fn overlay_disclosure_key(overlay: &app::PluginOverlayBadgeView) -> String {
    format!(
        "{}:{}:{}:{}",
        overlay.plugin_id, overlay.request_id, overlay.attempt, overlay.build
    )
}

fn surface_descriptor_matches_key(
    descriptor: &app::AssistantSurfaceDescriptor,
    key: &SurfaceKey,
) -> bool {
    descriptor.plugin_id() == key.plugin_id.as_str()
        && descriptor.surface_id() == key.surface_id.as_str()
        && descriptor.slot() == key.slot
}

fn json_value_text(value: &serde_json::Value) -> SharedString {
    SharedString::from(
        serde_json::to_string(value).unwrap_or_else(|_| "null".to_owned()),
    )
}

fn short_digest_text(digest: Option<&String>) -> SharedString {
    match digest {
        Some(digest) if !digest.is_empty() => {
            SharedString::from(digest.chars().take(12).collect::<String>())
        }
        _ => SharedString::from(t!("agent.plugin.none").into_owned()),
    }
}

fn plugin_audit_detail_row(
    label: SharedString,
    value: SharedString,
    cx: &App,
) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let size = theme.style.default_size;
    let gap = theme.style.space.control_gap * 2.;
    h_flex()
        .w_full()
        .min_w_0()
        .items_start()
        .justify_between()
        .gap(gap)
        .child(
            typography(div().min_w_0(), TypographyRole::Caption, size, cx)
                .text_color(theme.colors.text.muted)
                .child(label),
        )
        .child(
            typography(
                div().min_w_0().whitespace_normal(),
                TypographyRole::Metadata,
                size,
                cx,
            )
            .text_color(theme.colors.text.primary)
            .child(value),
        )
        .into_any_element()
}

fn plugin_drop_message(dropped: &app::PluginPromptDropView) -> String {
    let key = if dropped.reason == "failed" {
        "agent.plugin.prompt_dropped_failed"
    } else {
        "agent.plugin.prompt_dropped"
    };
    t!(key, plugin = dropped.plugin_name.as_str()).into_owned()
}

fn active_plugin_session(
    handle: &AppHandle,
    session: &app::PluginSessionView,
) -> app::PluginSessionView {
    let mut session = session.clone();
    if session
        .replace_all
        .as_ref()
        .is_some_and(|participant| !plugin_replace_all_active(handle, participant))
    {
        session.replace_all = None;
    }
    session
}

fn plugin_replace_all_active(
    handle: &AppHandle,
    participant: &app::PluginSessionParticipant,
) -> bool {
    let Ok(plugin) = app::PluginId::parse(&participant.plugin_id) else {
        return false;
    };
    let Ok(inventory) = handle.plugin_inventory() else {
        return false;
    };
    if !inventory
        .plugins()
        .iter()
        .any(|installed| installed.plugin() == &plugin && installed.enabled())
    {
        return false;
    }
    handle
        .plugin_assistant_view(&plugin)
        .is_ok_and(|view| {
            view.hook_status().is_active()
                && view.contributions().iter().any(|contribution| {
                    contribution.kind() == app::AssistantContribution::ReplaceAll
                        && contribution.enabled()
                })
        })
}

fn has_active_before_turn_plugin(handle: &AppHandle) -> bool {
    let Ok(inventory) = handle.plugin_inventory() else {
        return false;
    };
    inventory.plugins().iter().any(|plugin| {
        plugin.enabled()
            && handle
                .plugin_assistant_view(plugin.plugin())
                .is_ok_and(|view| {
                    view.hook_status().is_active()
                        && view.contributions().iter().any(|contribution| {
                            contribution.kind() == app::AssistantContribution::BeforeTurn
                                && contribution.enabled()
                        })
                })
    })
}

fn restore_draft(
    window_handle: AnyWindowHandle,
    composer: &Entity<Composer>,
    draft: PendingDraft,
    cx: &mut AsyncApp,
) {
    let composer = composer.clone();
    if let Err(error) = window_handle.update(cx, move |_, window, cx| {
        composer.update(cx, |composer, cx| {
            composer.restore_draft(draft.text, draft.mentions, window, cx);
        });
    }) {
        logging::warn!(reason = ?error, "agent panel released before draft restore");
    }
}

fn focus_composer(window_handle: AnyWindowHandle, composer: &Entity<Composer>, cx: &mut AsyncApp) {
    let composer = composer.clone();
    if let Err(error) = window_handle.update(cx, move |_, window, cx| {
        composer.update(cx, |composer, cx| composer.focus(window, cx));
    }) {
        logging::warn!(reason = ?error, "agent panel released before composer focus");
    }
}

fn release_failed_prompt(
    this: WeakEntity<AgentPanel>,
    message: &LastMessage,
    error: Option<app::AppError>,
    generation: u64,
    project_generation: u64,
    submit_guard: Option<(u64, u64)>,
    keeps_running: bool,
    cx: &mut AsyncApp,
) {
    let restored = this.update(cx, |panel, cx| {
        if !panel.is_current_generation(generation, project_generation) {
            return None;
        }
        if let Some((submit_serial, stop_generation)) = submit_guard
            && (panel.submit_serial != submit_serial || panel.stop_generation != stop_generation)
        {
            return None;
        }
        panel.finish_pending_send(cx);
        if !keeps_running {
            panel.last_message = None;
            panel.session_running = false;
            panel.clear_activity();
            panel
                .composer
                .update(cx, |composer, cx| composer.set_running(false, cx));
        }
        if let Some(error) = error {
            panel.report_error(error, cx);
        }
        Some((
            panel.window_handle,
            panel.composer.clone(),
            PendingDraft {
                text: message.text.clone(),
                mentions: message.mentions.clone(),
            },
        ))
    });
    match restored {
        Ok(Some((window_handle, composer, draft))) => {
            restore_draft(window_handle, &composer, draft, cx);
        }
        Ok(None) => {}
        Err(error) => logging::warn!(reason = ?error, "agent panel released after a failed send"),
    }
}

fn release_failed_rewind(
    this: WeakEntity<AgentPanel>,
    rewind: &RewindTarget,
    message: &LastMessage,
    error: Option<app::AppError>,
    generation: u64,
    project_generation: u64,
    submit_guard: Option<(u64, u64)>,
    cx: &mut AsyncApp,
) {
    let restored = this.update(cx, |panel, cx| {
        if !panel.is_current_generation(generation, project_generation) {
            return None;
        }
        if let Some((submit_serial, stop_generation)) = submit_guard
            && (panel.submit_serial != submit_serial || panel.stop_generation != stop_generation)
        {
            return None;
        }
        panel.finish_pending_send(cx);
        panel.last_message = None;
        panel.session_running = false;
        panel.rewind = Some(rewind.clone());
        panel.clear_activity();
        panel
            .composer
            .update(cx, |composer, cx| composer.set_running(false, cx));
        if let Some(error) = error {
            panel.report_error(error, cx);
        }
        cx.notify();
        Some((
            panel.window_handle,
            panel.composer.clone(),
            PendingDraft {
                text: message.text.clone(),
                mentions: message.mentions.clone(),
            },
        ))
    });
    match restored {
        Ok(Some((window_handle, composer, draft))) => {
            restore_draft(window_handle, &composer, draft, cx);
        }
        Ok(None) => {}
        Err(error) => logging::warn!(reason = ?error, "agent panel released after a failed rewind"),
    }
}

fn retry_reason_label(code: &str) -> String {
    let key = match code {
        "providers.server_error" => "agent.retry.reason.server",
        "providers.network" => "agent.retry.reason.network",
        "providers.rate_limited" => "agent.retry.reason.rate_limited",
        "providers.not_submitted" => "agent.retry.reason.not_submitted",
        _ => "agent.retry.reason.generic",
    };
    t!(key).into_owned()
}

fn retry_seconds(error: &app::AppError) -> Option<u64> {
    match error.params().get("retry_after_seconds") {
        Some(app::ParamValue::Integer(seconds)) if *seconds > 0 => {
            Some(u64::try_from(*seconds).unwrap_or(u64::MAX))
        }
        _ => None,
    }
}

fn retry_countdown(cx: &mut Context<AgentPanel>) -> Task<()> {
    cx.spawn(async move |this, cx| {
        loop {
            cx.background_executor().timer(RETRY_TICK).await;
            let keep_going = match this.update(cx, |panel, cx| {
                let Some(remaining) = panel
                    .error
                    .as_mut()
                    .and_then(|error| error.retry_remaining.as_mut())
                else {
                    return false;
                };
                let keep_going = tick_retry_remaining(remaining);
                cx.notify();
                keep_going
            }) {
                Ok(keep_going) => keep_going,
                Err(error) => {
                    logging::warn!(reason = ?error, "agent panel released before retry tick");
                    return;
                }
            };
            if !keep_going {
                return;
            }
        }
    })
}

fn tick_retry_remaining(remaining: &mut u64) -> bool {
    *remaining = remaining.saturating_sub(1);
    *remaining > 0
}

fn subagent_status_tone(status: app::SubAgentStatus) -> StatusTone {
    match status {
        app::SubAgentStatus::Running => StatusTone::Running,
        app::SubAgentStatus::Completed => StatusTone::Success,
        app::SubAgentStatus::Error => StatusTone::Danger,
        app::SubAgentStatus::Limited => StatusTone::Warning,
        app::SubAgentStatus::Cancelled => StatusTone::Neutral,
        app::SubAgentStatus::InputRequired => StatusTone::Warning,
    }
}

fn subagent_status_label(status: app::SubAgentStatus) -> SharedString {
    let key = match status {
        app::SubAgentStatus::Running => "agent.subagent.status.running",
        app::SubAgentStatus::Completed => "agent.subagent.status.completed",
        app::SubAgentStatus::Error => "agent.subagent.status.error",
        app::SubAgentStatus::Limited => "agent.subagent.status.limited",
        app::SubAgentStatus::Cancelled => "agent.subagent.status.cancelled",
        app::SubAgentStatus::InputRequired => "agent.subagent.status.input_required",
    };
    SharedString::from(t!(key).into_owned())
}

fn error_tone(error: &app::AppError) -> StatusTone {
    if matches!(
        error.code().as_str(),
        "agent.turn_limit_reached" | "agent.tool_loop_detected" | "agent.tool_result_unknown"
    ) {
        return StatusTone::Warning;
    }
    match ErrorClass::classify("agent.panel", error) {
        ErrorClass::Offline | ErrorClass::RateLimit => StatusTone::Warning,
        ErrorClass::ProviderAuth
        | ErrorClass::Server
        | ErrorClass::FilePermission
        | ErrorClass::MissingFile
        | ErrorClass::DiskSpace
        | ErrorClass::ExternalModification
        | ErrorClass::Program => StatusTone::Danger,
    }
}

fn session_title(session_name: Option<&SharedString>) -> Option<SharedString> {
    session_name.filter(|name| !name.trim().is_empty()).cloned()
}

fn header_title(
    session_name: Option<&SharedString>,
    has_messages: bool,
    readonly: bool,
    opening: bool,
) -> Option<SharedString> {
    if opening {
        return None;
    }
    if let Some(name) = session_title(session_name) {
        return Some(name);
    }
    if has_messages || readonly {
        Some(SharedString::from(t!("agent.history.untitled").into_owned()))
    } else {
        Some(SharedString::from(t!("agent.new_chat").into_owned()))
    }
}

fn message_group_id(entry_id: &SharedString) -> SharedString {
    SharedString::from(format!("agent-message-{entry_id}"))
}

#[expect(
    clippy::too_many_arguments,
    reason = "The action row keeps its message identity, alignment and reveal policy explicit at every call site."
)]
fn render_message_actions(
    group: SharedString,
    copy_id: ElementId,
    copy_text: impl Fn(&App) -> String + 'static,
    entry_id: SharedString,
    point: app::ForkPoint,
    rewind: Option<RewindAction>,
    align_end: bool,
    always: bool,
    streaming: bool,
    panel: &WeakEntity<AgentPanel>,
    cx: &App,
) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let height = crate::design::scaled(theme.style.size_metrics(Size::Small).button_height, cx);
    let fork_label = SharedString::from(t!("agent.message.fork").into_owned());
    let fork_panel = (*panel).clone();
    let fork_ready = entry_id.as_ref() != LIVE_ENTRY_ID;
    let mut copy = cards::copy_action(copy_id, copy_text);
    if !always {
        copy = copy.reveal_on_hover(group.clone());
    }
    let rewind_button = rewind.map(|rewind| {
        let label = SharedString::from(t!("agent.message.rewind").into_owned());
        let enabled =
            !streaming && rewind.entry_id.as_ref() != LIVE_ENTRY_ID && rewind.disabled_reason.is_none();
        let tooltip = rewind.disabled_reason.unwrap_or_else(|| label.clone());
        let rewind_panel = (*panel).clone();
        let request = RewindRequest {
            message_id: rewind.entry_id.to_string(),
            text: rewind.text,
            mentions: rewind.mentions,
            attachments: rewind.attachments,
        };
        let mut button = IconButton::new(
            ElementId::Name(format!("agent-rewind-{}", rewind.entry_id).into()),
            concept(Concept::Edit),
            label,
        )
        .with_size(Size::Small)
        .tooltip(tooltip)
        .disabled(!enabled)
        .on_click(move |_, window, cx| {
            if let Some(panel) = rewind_panel.upgrade() {
                panel.update(cx, |panel, cx| {
                    panel.begin_rewind(request.clone(), window, cx);
                });
            }
        });
        if !always {
            button = button.reveal_on_hover(group.clone());
        }
        button
    });
    let plugin_actions = panel
        .upgrade()
        .map(|panel| {
            let panel_state = panel.read(cx);
            panel_state
                .message_surfaces
                .iter()
                .filter_map(|descriptor| {
                    let key = surface_key_for_descriptor(descriptor, Some(entry_id.to_string()))?;
                    let label = if descriptor.title().is_empty() {
                        SharedString::from(descriptor.plugin_name().to_owned())
                    } else {
                        SharedString::from(descriptor.title().to_owned())
                    };
                    let title: &str = label.as_ref();
                    let tooltip = SharedString::from(
                        t!(
                            "agent.plugin.surface_action_tooltip",
                            title = title,
                            plugin = descriptor.plugin_name()
                        )
                        .into_owned(),
                    );
                    let active = panel_state.open_message_surface.as_ref() == Some(&key);
                    Some((key, active, label, tooltip))
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let plugin_buttons = plugin_actions
        .into_iter()
        .map(|(key, active, label, tooltip)| {
            let click_panel = (*panel).clone();
            let click_key = key.clone();
            let id =
                ElementId::Name(format!("agent-surface-action-{}-{entry_id}", key.token()).into());
            let mut button = IconButton::new(id, concept(Concept::Plugins), label)
                .with_size(Size::Small)
                .selected(active)
                .tooltip(tooltip)
                .on_click(move |_, _, cx| {
                    if let Some(panel) = click_panel.upgrade() {
                        panel.update(cx, |panel, cx| {
                            panel.toggle_message_surface(click_key.clone(), cx);
                        });
                    }
                });
            if !always {
                button = button.reveal_on_hover(group.clone());
            }
            button.into_any_element()
        })
        .collect::<Vec<_>>();
    let mut fork = IconButton::new(
        ElementId::Name(format!("agent-fork-{entry_id}").into()),
        concept(Concept::Fork),
        fork_label,
    )
    .with_size(Size::Small)
    .disabled(streaming || !fork_ready)
    .on_click(move |_, _, cx| {
        if let Some(panel) = fork_panel.upgrade() {
            panel.update(cx, |panel, cx| {
                panel.fork_from(entry_id.to_string(), point, cx)
            });
        }
    });
    if !always {
        fork = fork.reveal_on_hover(group);
    }
    h_flex()
        .w_full()
        .h(height)
        .items_center()
        .gap(theme.style.space.control_gap)
        .when(align_end, |row| row.justify_end())
        .child(copy)
        .when_some(rewind_button, |row, button| row.child(button))
        .child(fork)
        .children(plugin_buttons)
        .into_any_element()
}

fn assistant_copy_payload(rows: &[TranscriptRow], entry: &SharedString) -> String {
    let mut text = String::new();
    for row in rows {
        if let TranscriptRow::AssistantChunk {
            entry_id,
            source,
            sealed: true,
            ..
        } = row
            && entry_id == entry
        {
            text.push_str(source);
        }
    }
    text
}

fn fork_point_for(row: &TranscriptRow) -> Option<app::ForkPoint> {
    match row {
        TranscriptRow::UserMessage { .. } => Some(app::ForkPoint::Before),
        TranscriptRow::AssistantChunk { sealed: true, .. } => Some(app::ForkPoint::Through),
        TranscriptRow::AssistantChunk { sealed: false, .. }
        | TranscriptRow::Welcome
        | TranscriptRow::PluginContext { .. }
        | TranscriptRow::AssistantReferences { .. }
        | TranscriptRow::ThinkingCard { .. }
        | TranscriptRow::ThinkingDetailChunk { .. }
        | TranscriptRow::ToolCall { .. }
        | TranscriptRow::ToolDetailChunk { .. }
        | TranscriptRow::BrowserTurn { .. }
        | TranscriptRow::CommandCall { .. }
        | TranscriptRow::PlanChecklist { .. }
        | TranscriptRow::SubAgent { .. }
        | TranscriptRow::PromptProposal { .. }
        | TranscriptRow::StatusNotice { .. } => None,
    }
}

fn row_spacing(row: &TranscriptRow, next: Option<&TranscriptRow>, cx: &App) -> (Pixels, Pixels) {
    let theme = cx.global::<AppTheme>();
    let space = &theme.style.space;
    let action_height =
        crate::design::scaled(theme.style.size_metrics(Size::Small).button_height, cx);
    let next_top = |next: Option<&TranscriptRow>| match next {
        Some(TranscriptRow::Welcome) => space.panel_padding,
        Some(
            TranscriptRow::ThinkingCard { .. }
            | TranscriptRow::ToolCall { .. }
            | TranscriptRow::PromptProposal { .. },
        ) => space.control_gap,
        Some(
            TranscriptRow::ThinkingDetailChunk { .. } | TranscriptRow::ToolDetailChunk { .. },
        ) => Pixels::ZERO,
        _ => space.panel_padding,
    };
    match row {
        TranscriptRow::Welcome => (space.panel_padding, Pixels::ZERO),
        TranscriptRow::ThinkingCard { .. } | TranscriptRow::ToolCall { .. } => {
            (space.control_gap, Pixels::ZERO)
        }
        TranscriptRow::PromptProposal { .. } => (space.control_gap, space.control_gap),
        TranscriptRow::ThinkingDetailChunk { .. } | TranscriptRow::ToolDetailChunk { .. } => {
            let continues = matches!(
                next,
                Some(
                    TranscriptRow::ThinkingDetailChunk { .. }
                        | TranscriptRow::ToolDetailChunk { .. }
                )
            );
            (
                Pixels::ZERO,
                if continues {
                    Pixels::ZERO
                } else {
                    space.control_gap
                },
            )
        }
        TranscriptRow::UserMessage { .. } => (
            space.panel_padding,
            next.map_or(action_height, |next| {
                (action_height - next_top(Some(next))).max(Pixels::ZERO)
            }),
        ),
        TranscriptRow::AssistantChunk { .. } => (
            space.panel_padding,
            next.map_or(space.panel_padding, |next| {
                (action_height - next_top(Some(next))).max(Pixels::ZERO)
            }),
        ),
        _ => (space.panel_padding, space.panel_padding),
    }
}

fn row_element_id(row: &TranscriptRow) -> ElementId {
    match row {
        TranscriptRow::Welcome => ElementId::Name(SharedString::from("agent-welcome")),
        TranscriptRow::UserMessage { entry_id, .. } => ElementId::Name(entry_id.clone()),
        TranscriptRow::PluginContext { entry_id, .. } => ElementId::Name(entry_id.clone()),
        TranscriptRow::AssistantChunk {
            entry_id, chunk_ix, ..
        } => ElementId::named_usize(entry_id.clone(), *chunk_ix),
        TranscriptRow::AssistantReferences { message_id, .. } => {
            ElementId::Name(SharedString::from(format!("{message_id}-references")))
        }
        TranscriptRow::ThinkingCard { entry_id, .. } => ElementId::Name(entry_id.clone()),
        TranscriptRow::ThinkingDetailChunk {
            parent_entry_id,
            chunk_ix,
            ..
        } => ElementId::named_usize(
            SharedString::from(format!("{parent_entry_id}-thinking-detail")),
            *chunk_ix,
        ),
        TranscriptRow::ToolCall { entry_id, row, .. } => ElementId::Name(SharedString::from(
            format!("{entry_id}-tool-{}", row.call().id),
        )),
        TranscriptRow::ToolDetailChunk {
            parent_tool_id,
            chunk_ix,
            ..
        } => ElementId::named_usize(
            SharedString::from(format!("{parent_tool_id}-tool-detail")),
            *chunk_ix,
        ),
        TranscriptRow::BrowserTurn { turn_id, .. } => {
            ElementId::Name(SharedString::from(format!("agent-browser-{turn_id}")))
        }
        TranscriptRow::CommandCall { entry_id, .. } => {
            ElementId::Name(SharedString::from(format!("{entry_id}-command")))
        }
        TranscriptRow::PlanChecklist { checklist } => ElementId::Name(SharedString::from(format!(
            "agent-plan-{}-{}",
            checklist.items.len(),
            checklist.explanation.as_deref().unwrap_or_default()
        ))),
        TranscriptRow::SubAgent { view } => {
            ElementId::Name(SharedString::from(format!("agent-sub-{}", view.file)))
        }
        TranscriptRow::PromptProposal { proposal, .. } => ElementId::Name(SharedString::from(
            format!("agent-proposal-{}", proposal.call_id()),
        )),
        TranscriptRow::StatusNotice { code, .. } => {
            ElementId::Name(SharedString::from(format!("agent-status-{code}")))
        }
    }
}

fn surface_inset(cx: &App) -> Surface {
    let theme = cx.global::<AppTheme>();
    Surface::new()
        .variant(SurfaceVariant::Inset)
        .padding(theme.style.space.panel_padding)
        .gap(theme.style.space.control_gap)
}

fn render_empty_conversation(composer: &Entity<Composer>, cx: &App) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let size = theme.style.default_size;
    let brand_height = theme.style.space.control_height + theme.style.space.section_gap;
    let brand_width = brand_height * (4. / 3.);
    let brand_radius = theme.style.radius.md;
    let title = SharedString::from(t!("agent.welcome").into_owned());
    let description = SharedString::from(t!("agent.empty.description").into_owned());
    let suggestions = [
        ("agent.empty.suggestion.script", Concept::Generate),
        ("agent.empty.suggestion.scene", Concept::Scene),
        ("agent.empty.suggestion.review", Concept::Document),
    ];
    let brand_art = div()
        .flex_shrink_0()
        .w(brand_width)
        .h(brand_height)
        .rounded(brand_radius)
        .border(theme.style.border.width)
        .border_color(theme.colors.border.subtle)
        .overflow_hidden()
        .child(
            img(empty_art_path(EmptyArtScene::Agent, theme.mode))
                .object_fit(ObjectFit::Cover)
                .size_full()
                .rounded(brand_radius)
                .with_loading(move || {
                    art_fallback(AGENT_BRAND_ART_SEED, ArtTone::Soft, brand_radius)
                })
                .with_fallback(move || {
                    art_fallback(AGENT_BRAND_ART_SEED, ArtTone::Soft, brand_radius)
                })
                .id("agent-welcome-banner"),
        );
    let mut suggestion_rows = Vec::new();
    for (index, (key, icon)) in suggestions.into_iter().enumerate() {
        if index > 0 {
            suggestion_rows.push(
                div()
                    .w_full()
                    .h(theme.style.border.width)
                    .bg(theme.border_hairline())
                    .into_any_element(),
            );
        }
        let prompt = t!(key).into_owned();
        let composer = composer.clone();
        let label = SharedString::from(prompt.clone());
        let tooltip_label = label.clone();
        suggestion_rows.push(
            Row::new(ElementId::Name(format!("agent-suggestion-{key}").into()))
                .with_size(Size::Small)
                .multiline()
                .leading(
                    Icon::new(concept(icon))
                        .with_size(Size::Small)
                        .text_color(theme.colors.text.secondary),
                )
                .trailing(
                    Icon::new(suggestion_affordance())
                        .with_size(Size::Small)
                        .text_color(theme.colors.text.muted),
                )
                .on_click(move |_, window, cx| {
                    composer.update(cx, |composer, cx| {
                        composer.insert_text(&prompt, window, cx);
                    });
                })
                .child(
                    typography(
                        div()
                            .id(ElementId::Name(
                                format!("agent-suggestion-label-{key}").into(),
                            ))
                            .flex_1()
                            .min_w_0()
                            .whitespace_normal()
                            .tooltip(move |window, cx| {
                                Tooltip::new(tooltip_label.clone()).build(window, cx)
                            }),
                        TypographyRole::Control,
                        Size::Small,
                        cx,
                    )
                    .child(label),
                )
                .into_any_element(),
        );
    }
    let body = v_flex()
        .w_full()
        .min_w_0()
        .p(theme.style.space.panel_padding)
        .gap(theme.style.space.panel_padding)
        .child(
            h_flex()
                .w_full()
                .min_w_0()
                .items_center()
                .gap(theme.style.space.field_gap)
                .child(brand_art)
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap(theme.style.space.field_detail_gap)
                        .child(
                            typography(div().min_w_0(), TypographyRole::SectionTitle, size, cx)
                                .child(title),
                        )
                        .child(
                            typography(div().min_w_0(), TypographyRole::Body, size, cx)
                                .text_color(theme.colors.text.secondary)
                                .child(description),
                        ),
                ),
        )
        .child(
            Surface::new()
                .variant(SurfaceVariant::Inset)
                .padding(Pixels::ZERO)
                .w_full()
                .min_w_0()
                .children(suggestion_rows),
        );
    div()
        .id("agent-welcome-card")
        .test_support()
        .w_full()
        .min_w_0()
        .child(
            Surface::new()
                .variant(SurfaceVariant::Card)
                .w_full()
                .min_w_0()
                .padding(Pixels::ZERO)
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .overflow_hidden()
                        .rounded(theme.style.radius.card)
                        .child(BrandBackdrop::new().child(body)),
                ),
        )
        .into_any_element()
}

fn suggestion_affordance() -> IconName {
    concept(Concept::Expand)
}

fn plan_progress(
    checklist: &app::Checklist,
    row_index: usize,
    selection: Option<&ChatTextSelectionHandle>,
    cx: &App,
) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let key = checklist
        .items
        .iter()
        .map(|item| item.step.as_str())
        .collect::<Vec<_>>()
        .join("|");
    let stages = checklist
        .items
        .iter()
        .map(|item| SharedString::from(item.step.clone()))
        .collect::<Vec<_>>();
    let current = checklist
        .items
        .iter()
        .position(|item| item.status != app::ChecklistStatus::Completed)
        .unwrap_or(checklist.items.len());
    let mut card = surface_inset(cx).child(div().min_w_0().child(styled_plain_text(
        ElementId::Name(format!("agent-plan-title-{row_index}").into()),
        SharedString::from(t!("agent.plan").into_owned()),
        TypographyRole::Caption,
        theme.colors.text.secondary,
        selection,
        cx,
    )));
    if let Some(explanation) = checklist.explanation.as_ref() {
        card = card.child(div().min_w_0().child(styled_plain_text(
            ElementId::Name(format!("agent-plan-explanation-{row_index}").into()),
            SharedString::from(explanation.clone()),
            TypographyRole::Control,
            theme.colors.text.primary,
            selection,
            cx,
        )));
    }
    if !checklist.items.is_empty() {
        let rows = checklist
            .items
            .iter()
            .enumerate()
            .map(|(item_index, item)| {
                let tone = match item.status {
                    app::ChecklistStatus::Pending => StatusTone::Neutral,
                    app::ChecklistStatus::InProgress => StatusTone::Running,
                    app::ChecklistStatus::Completed => StatusTone::Success,
                    _ => StatusTone::Neutral,
                };
                let text_color = if matches!(item.status, app::ChecklistStatus::Pending) {
                    theme.colors.text.secondary
                } else {
                    theme.colors.text.primary
                };
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_start()
                    .gap_2()
                    .child(
                        Icon::new(status(tone))
                            .with_size(Size::Small)
                            .text_color(tone.color(theme)),
                    )
                    .child(div().min_w_0().flex_1().child(styled_plain_text(
                        ElementId::Name(format!("agent-plan-step-{row_index}-{item_index}").into()),
                        SharedString::from(item.step.clone()),
                        TypographyRole::Body,
                        text_color,
                        selection,
                        cx,
                    )))
                    .into_any_element()
            })
            .collect::<Vec<_>>();
        card = card.child(
            v_flex()
                .w_full()
                .min_w_0()
                .gap(theme.style.space.field_detail_gap)
                .children(rows),
        );
    }
    if !stages.is_empty() {
        card = card.child(
            StageProgress::new(ElementId::Name(
                format!("agent-plan-progress-{row_index}-{key}").into(),
            ))
            .stages(stages)
            .current(current, None),
        );
    }
    card.into_any_element()
}

#[derive(Clone, Copy)]
struct RowRenderContext<'a> {
    app_state: &'a Entity<AppState>,
    transcript: &'a Entity<TranscriptModel>,
    composer: &'a Entity<Composer>,
    thumbnails: &'a Entity<ThumbnailCache>,
    panel: &'a WeakEntity<AgentPanel>,
    app: &'a AppHandle,
    window: &'a Window,
    selection: &'a ChatTextSelectionHandle,
    row_index: usize,
    show_actions: bool,
    actions_always: bool,
    streaming: bool,
}

fn reference_click_handler(panel: &WeakEntity<AgentPanel>) -> Rc<ReferenceClick> {
    let panel = (*panel).clone();
    Rc::new(move |source, target_scope, ambiguous, window, cx| {
        if let Some(canvases) = ambiguous {
            let names = canvases
                .iter()
                .map(app::SymbolId::as_str)
                .collect::<Vec<_>>()
                .join(localized_list_separator());
            if let Some(first) = canvases.first() {
                Toast::info(
                    t!(
                        "agent.transcript.reference_ambiguous_opened",
                        canvas = first.as_str(),
                        canvases = names
                    )
                    .into_owned(),
                )
                .push(window, cx);
            }
        }
        if let Some(panel) = panel.upgrade() {
            panel.update(cx, |_, cx| {
                cx.emit(LocateReference::new(
                    source.to_owned(),
                    target_scope.clone(),
                ));
            });
        }
    })
}

fn render_row(row: &TranscriptRow, context: &RowRenderContext<'_>, cx: &App) -> AnyElement {
    let RowRenderContext {
        app_state,
        transcript,
        composer,
        thumbnails,
        panel,
        app,
        window,
        selection,
        row_index,
        show_actions,
        actions_always,
        streaming,
    } = *context;
    let theme = cx.global::<AppTheme>();
    let size = theme.style.default_size;
    let secondary = theme.colors.text.secondary;
    let muted = theme.colors.text.muted;
    let warning = theme.colors.status.warning;
    let danger = theme.colors.status.danger;
    let fork_point = fork_point_for(row);
    let stream_fade = theme.style.motion.normal;
    let stream_stagger = theme.style.motion.stagger_step;
    let action_height =
        crate::design::scaled(theme.style.size_metrics(Size::Small).button_height, cx);
    let snapshot = transcript
        .read(cx)
        .semantic_snapshot()
        .map(|snapshot| snapshot.core());
    match row {
        TranscriptRow::Welcome => render_empty_conversation(composer, cx),
        TranscriptRow::UserMessage {
            entry_id,
            view,
            steered,
            from_automation,
        } => {
            let rewind = panel.upgrade().and_then(|panel| {
                let panel = panel.read(cx);
                if panel.session_readonly
                    || panel.prompt_help_node().is_some()
                    || panel.session.is_none()
                    || view.delivery.is_some()
                    || view.automation.is_some()
                {
                    return None;
                }
                Some(RewindAction {
                    entry_id: entry_id.clone(),
                    text: view.content.clone(),
                    mentions: view.mentions.clone(),
                    attachments: view.attachments.clone(),
                    disabled_reason: panel.rewind_disabled_reason(cx),
                })
            });
            let actions = (show_actions && fork_point.is_some()).then(|| {
                render_message_actions(
                    message_group_id(entry_id),
                    ElementId::Name(format!("agent-copy-{}", view.id).into()),
                    {
                        let text = cards::user_message_copy_payload(view);
                        move |_| text.to_string()
                    },
                    entry_id.clone(),
                    fork_point.unwrap_or(app::ForkPoint::Before),
                    rewind,
                    true,
                    false,
                    streaming,
                    panel,
                    cx,
                )
            });
            let mut column = v_flex()
                .relative()
                .w_full()
                .min_w_0()
                .gap_1()
                .group(message_group_id(entry_id))
                .child({
                    let panel = (*panel).clone();
                    let on_mention = Rc::new(
                        move |mention: app::AgentMention, _: &mut Window, cx: &mut App| {
                            if let Some(panel) = panel.upgrade() {
                                panel.update(cx, |panel, cx| panel.locate_mention(mention, cx));
                            }
                        },
                    );
                    let rewrite = (!view.rewritten_by.is_empty()).then(|| cards::RewriteDisclosure {
                        expanded: transcript.read(cx).rewrite_expanded(entry_id.as_ref()),
                        transcript: transcript.downgrade(),
                        entry_id: entry_id.clone(),
                    });
                    cards::render_user_message_with_snapshot(
                        view,
                        thumbnails,
                        app,
                        Some(on_mention),
                        window.scale_factor(),
                        snapshot,
                        Some(selection),
                        rewrite,
                        cx,
                    )
                })
                .when(*steered, |card| {
                    card.child(
                        typography(div(), TypographyRole::Caption, size, cx)
                            .text_color(muted)
                            .child(t!("agent.composer.steer").into_owned()),
                    )
                })
                .when(*from_automation, |card| {
                    card.child(
                        typography(div(), TypographyRole::Caption, size, cx)
                            .text_color(muted)
                            .child(t!("agent.automations").into_owned()),
                    )
                });
            if let Some(actions) = actions {
                column = column
                    .pb(action_height)
                    .mb(-action_height)
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .bottom_0()
                            .child(actions),
                    );
            }
            column.into_any_element()
        }
        TranscriptRow::PluginContext { entry_id, view } => {
            let expanded = transcript.read(cx).plugin_context_expanded(&view.id);
            let weak = transcript.downgrade();
            cards::render_plugin_context(
                entry_id,
                view,
                expanded,
                &weak,
                Some(selection),
                cx,
            )
        }
        TranscriptRow::AssistantChunk {
            entry_id,
            chunk_ix,
            display,
            text_view,
            sealed,
            ..
        } => {
            let scope = app_state.read(cx).active_canvas_scope();
            let cached_references = transcript.read(cx).inline_references_for_scope(&scope);
            let reference_context = MarkdownReferenceContext::new(
                snapshot,
                &scope,
                Some(reference_click_handler(panel)),
            );
            let reference_context = match cached_references {
                Some(cached) => reference_context.with_inline_references(cached),
                None => reference_context,
            };
            let body = if *sealed || (snapshot.is_some() && has_inline_reference(display.as_ref())) {
                render_markdown_block_with_references(
                    ElementId::named_usize(
                        SharedString::from(format!("agent-md-{entry_id}")),
                        *chunk_ix,
                    ),
                    display,
                    false,
                    Some(selection),
                    Some(&reference_context),
                    cx,
                )
            } else {
                match text_view {
                    Some(view) => StreamingTextView::new(view)
                        .shared_code_block_highlighter(empty_code_block_highlighter())
                        .motion(
                            TextViewMotion::default()
                                .with_stream_fade(stream_fade)
                                .with_stream_fade_stagger(stream_stagger),
                        )
                        .into_any_element(),
                    None => render_markdown_block_with_references(
                        ElementId::named_usize(
                            SharedString::from(format!("agent-stream-md-{entry_id}")),
                            *chunk_ix,
                        ),
                        display,
                        false,
                        Some(selection),
                        Some(&reference_context),
                        cx,
                    ),
                }
            };
            let copy_group = message_group_id(entry_id);
            let mut column = v_flex()
                .relative()
                .w_full()
                .min_w_0()
                .group(copy_group.clone())
                .gap_1()
                .child(body);
            if show_actions {
                let actions = render_message_actions(
                    copy_group,
                    ElementId::named_usize(entry_id.clone(), *chunk_ix),
                    {
                        let transcript = transcript.clone();
                        let entry_id = entry_id.clone();
                        move |cx| assistant_copy_payload(transcript.read(cx).rows(), &entry_id)
                    },
                    entry_id.clone(),
                    fork_point.unwrap_or(app::ForkPoint::Through),
                    None,
                    false,
                    actions_always,
                    streaming,
                    panel,
                    cx,
                );
                if actions_always {
                    column = column.child(actions);
                } else {
                    column = column
                        .pb(action_height)
                        .mb(-action_height)
                        .child(
                            div()
                                .absolute()
                                .left_0()
                                .right_0()
                                .bottom_0()
                                .child(actions),
                        );
                }
            }
            column.into_any_element()
        }
        TranscriptRow::AssistantReferences {
            message_id,
            references,
        } => {
            let model = transcript.read(cx);
            let snapshot = model.semantic_snapshot().map(|snapshot| snapshot.core());
            let scope = app_state.read(cx).active_canvas_scope();
            let cached_canvases = model.reference_canvas_candidates(message_id);
            let diagnostics = model.reply_diagnostics(message_id);
            let chips = reference_chips_with_canvas_candidates(
                &format!("agent-reference-{message_id}"),
                references,
                snapshot,
                &scope,
                cached_canvases,
                Some(reference_click_handler(panel)),
            );
            let alerts = diagnostics.iter().enumerate().map(|(index, diagnostic)| {
                let tone = match diagnostic.severity() {
                    Some("error") => StatusTone::Danger,
                    Some("warning") => StatusTone::Warning,
                    Some(_) => StatusTone::Info,
                    None => StatusTone::Info,
                };
                selectable_alert(
                    ElementId::Name(format!("agent-diagnostic-{message_id}-{index}").into()),
                    SharedString::from(diagnostic_message(diagnostic.code())),
                    Some(SharedString::from(diagnostic.message().to_owned())),
                    tone,
                    None,
                    None,
                    Some(selection),
                    cx,
                )
            });
            v_flex()
                .min_w_0()
                .gap_1()
                .when_some(chips, |column, chips| {
                    column
                        .child(
                            typography(div(), TypographyRole::Caption, size, cx)
                                .text_color(muted)
                                .child(t!("agent.transcript.references").into_owned()),
                        )
                        .child(chips)
                })
                .children(alerts)
                .into_any_element()
        }
        TranscriptRow::ThinkingCard {
            entry_id,
            duration,
            streaming,
            expanded,
            ..
        } => {
            let weak = transcript.downgrade();
            cards::render_thinking_row(
                entry_id, *duration, *streaming, *expanded, &weak, window, cx,
            )
        }
        TranscriptRow::ThinkingDetailChunk {
            parent_entry_id,
            chunk_ix,
            content,
            show_more,
            show_less,
            ..
        } => {
            let weak = transcript.downgrade();
            cards::render_thinking_detail_chunk(
                parent_entry_id,
                *chunk_ix,
                content,
                *show_more,
                *show_less,
                &weak,
                Some(selection),
                cx,
            )
        }
        TranscriptRow::ToolCall { row, .. } => {
            let call = row.call();
            let expanded = transcript.read(cx).tool_expanded(&call.id);
            let weak = transcript.downgrade();
            let open_panel = (*panel).clone();
            let open_skill: cards::SkillOpenHandler = Rc::new(move |path, _, cx| {
                if let Some(panel) = open_panel.upgrade() {
                    panel.update(cx, |_, cx| cx.emit(OpenSkill(path.to_owned())));
                }
            });
            let plugin_rewrite = panel.upgrade().and_then(|panel_entity| {
                let (rewrite, show_rewritten) = {
                    let panel_state = panel_entity.read(cx);
                    let rewrite = panel_state
                        .plugin_audit
                        .tool_rewrites
                        .iter()
                        .rev()
                        .find(|rewrite| rewrite.tool_call_id == call.id)?
                        .clone();
                    (
                        rewrite,
                        panel_state.tool_rewrite_rewritten.contains(&call.id),
                    )
                };
                let toggle_panel = (*panel).clone();
                let tool_call_id = call.id.clone();
                let on_toggle: Rc<dyn Fn(&mut Window, &mut App)> =
                    Rc::new(move |_window, cx| {
                        if let Some(panel) = toggle_panel.upgrade() {
                            panel.update(cx, |panel, cx| {
                                panel.toggle_tool_rewrite(&tool_call_id, cx);
                            });
                        }
                    });
                Some(cards::ToolRewriteDisplay {
                    tool_call_id: call.id.clone(),
                    plugin_id: rewrite.plugin_id,
                    original_text: rewrite.original_text,
                    rewritten_text: rewrite.rewritten_text,
                    show_rewritten,
                    on_toggle,
                })
            });
            cards::render_tool_call(
                call,
                row.presentation(),
                expanded,
                &weak,
                Some(open_skill),
                Some(selection),
                plugin_rewrite,
                cx,
            )
        }
        TranscriptRow::ToolDetailChunk {
            parent_tool_id,
            chunk_ix,
            content,
            show_more,
            show_less,
            ..
        } => {
            let weak = transcript.downgrade();
            cards::render_tool_detail_chunk(
                parent_tool_id,
                *chunk_ix,
                content,
                *show_more,
                *show_less,
                &weak,
                Some(selection),
                cx,
            )
        }
        TranscriptRow::BrowserTurn { calls, .. } => h_flex()
            .gap_2()
            .items_center()
            .child(
                Icon::new(concept(Concept::Assistant))
                    .with_size(Size::Small)
                    .text_color(secondary),
            )
            .child(
                typography(div(), TypographyRole::Caption, size, cx)
                    .text_color(secondary)
                    .child(t!("agent.browser").into_owned()),
            )
            .child(
                typography(div(), TypographyRole::Metadata, size, cx)
                    .child(SharedString::from(calls.len().to_string())),
            )
            .into_any_element(),
        TranscriptRow::CommandCall {
            entry_id,
            command,
            cwd,
            unsandboxed,
            tail_lines,
            total_lines,
            ..
        } => cards::render_command_output(
            entry_id.as_ref(),
            command,
            cwd,
            *unsandboxed,
            tail_lines,
            *total_lines,
            Some(selection),
            cx,
        ),
        TranscriptRow::PlanChecklist { checklist } => {
            plan_progress(checklist, row_index, Some(selection), cx)
        }
        TranscriptRow::SubAgent { view } => {
            let click_panel = (*panel).clone();
            let file = view.file.clone();
            let status_label = subagent_status_label(view.status);
            let status_tone = subagent_status_tone(view.status);
            let trailing = h_flex()
                .items_center()
                .gap_1()
                .child(
                    typography(div(), TypographyRole::Caption, size, cx)
                        .text_color(muted)
                        .child(t!("agent.subagent.open").into_owned()),
                )
                .child(
                    Icon::new(concept(Concept::Expand))
                        .with_size(Size::Small)
                        .text_color(muted),
                )
                .into_any_element();
            Row::new(ElementId::Name(
                format!("agent-sub-row-{}", view.file).into(),
            ))
            .with_size(size)
            .multiline()
            .label(SharedString::from(view.name.clone()))
            .hide_label()
            .leading(
                Icon::new(concept(Concept::Assistant))
                    .with_size(Size::Small)
                    .text_color(secondary),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(theme.style.space.field_detail_gap)
                    .child(
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .items_center()
                            .gap_2()
                            .child(
                                typography(
                                    div().flex_1().min_w_0().truncate(),
                                    TypographyRole::Control,
                                    size,
                                    cx,
                                )
                                .text_color(theme.colors.text.primary)
                                .child(SharedString::from(view.name.clone())),
                            )
                            .child(
                                StatusBadge::new(status_tone, status_label)
                                    .variant(StatusBadgeVariant::Soft),
                            ),
                    )
                    .when(!view.task.trim().is_empty(), |column| {
                        column.child(
                            typography(
                                div().min_w_0().whitespace_normal(),
                                TypographyRole::Caption,
                                size,
                                cx,
                            )
                            .text_color(secondary)
                            .child(SharedString::from(view.task.clone())),
                        )
                    })
                    .when_some(
                        view.result
                            .clone()
                            .filter(|result| !result.trim().is_empty()),
                        |column, result| {
                            column.child(
                                typography(
                                    div().min_w_0().truncate(),
                                    TypographyRole::Caption,
                                    size,
                                    cx,
                                )
                                .text_color(muted)
                                .child(SharedString::from(result)),
                            )
                        },
                    ),
            )
            .trailing(trailing)
            .on_click(move |_, _, cx| {
                if let Some(panel) = click_panel.upgrade() {
                    panel.update(cx, |panel, cx| panel.open_subagent(file.clone(), cx));
                }
            })
            .into_any_element()
        }
        TranscriptRow::PromptProposal {
            proposal, expanded, ..
        } => {
            let call_id = proposal.call_id().to_owned();
            let target_name = proposal_node_name(snapshot, proposal.node());
            let state = app_state.read(cx);
            let prompt_snapshot = transcript.read(cx).semantic_snapshot().cloned();
            let live_prompt = live_prompt_for_node(
                &state,
                prompt_snapshot.as_ref().map(|snapshot| snapshot.core()),
                proposal.node(),
            );
            let locked = node_locked(state, proposal.node());
            let missing = node_missing(state, proposal.node());
            let busy = transcript.read(cx).prompt_proposal_busy(&call_id);
            let toggle_transcript = transcript.downgrade();
            let toggle_call = call_id.clone();
            let apply_panel = (*panel).clone();
            let discard_panel = (*panel).clone();
            let apply_proposal = proposal.clone();
            let discard_proposal = proposal.clone();
            let actions = PromptProposalCardActions {
                on_toggle: Rc::new(move |_, cx| {
                    if let Some(transcript) = toggle_transcript.upgrade() {
                        transcript.update(cx, |model, cx| {
                            model.toggle_prompt_proposal(&toggle_call, cx);
                        });
                    }
                }),
                on_apply: Rc::new(move |_, cx| {
                    if let Some(panel) = apply_panel.upgrade() {
                        panel.update(cx, |panel, cx| {
                            panel.apply_prompt_proposal(apply_proposal.clone(), cx);
                        });
                    }
                }),
                on_discard: Rc::new(move |_, cx| {
                    if let Some(panel) = discard_panel.upgrade() {
                        panel.update(cx, |panel, cx| {
                            panel.discard_prompt_proposal(discard_proposal.clone(), cx);
                        });
                    }
                }),
            };
            render_prompt_proposal_card(
                &call_id,
                proposal,
                *expanded,
                target_name,
                Some(live_prompt.as_str()),
                locked,
                missing,
                streaming,
                busy,
                actions,
                Some(selection),
                cx,
            )
        }
        TranscriptRow::StatusNotice { code, retryable } => {
            let message = crate::i18n::localize_code(code.as_ref(), &serde_json::Map::new());
            h_flex()
                .gap_2()
                .items_center()
                .child(
                    Icon::new(if *retryable {
                        status(StatusTone::Warning)
                    } else {
                        status(StatusTone::Danger)
                    })
                    .with_size(Size::Small)
                    .text_color(if *retryable { warning } else { danger }),
                )
                .child(div().min_w_0().child(styled_plain_text(
                    ElementId::Name(format!("agent-status-text-{code}-{row_index}").into()),
                    SharedString::from(message),
                    TypographyRole::Caption,
                    theme.colors.text.primary,
                    Some(selection),
                    cx,
                )))
                .into_any_element()
        }
    }
}

fn image_requests(transcript: &TranscriptModel, scale: f32) -> Vec<ThumbnailRequest> {
    let rows = transcript.rows();
    transcript
        .image_user_indices()
        .iter()
        .filter_map(|&index| match rows.get(index) {
            Some(TranscriptRow::UserMessage { view, .. }) => Some(view),
            _ => None,
        })
        .flat_map(|view| {
            cards::message_images(view)
                .into_iter()
                .map(|(_, item)| cards::message_image_request(&item, scale))
        })
        .collect()
}

fn sample_row_entrance(
    spec: Option<(SharedString, usize, Instant)>,
    window: &mut Window,
    cx: &mut App,
) -> (f32, Pixels) {
    let Some((entry_id, chunk_ix, start)) = spec else {
        return (1., Pixels::ZERO);
    };
    let motion = cx.global::<AppTheme>().style.motion;
    if !window.is_window_active()
        || cx
            .background_executor()
            .now()
            .saturating_duration_since(start)
            >= motion.fast
    {
        return (1., Pixels::ZERO);
    }
    let progress =
        gpui_kit::base::motion::Presence::new((entry_id, format!("entrance-{chunk_ix}")), true)
            .transition(crate::motion::transition_policy(
                crate::motion::MotionDuration::Fast,
                crate::motion::MotionEasing::Enter,
                crate::motion::MotionChannel::Opacity,
                cx,
            ))
            .sample(window, cx)
            .progress
            .clamp(0., 1.);
    (progress, motion.distance_short * (1. - progress))
}

impl Render for TranscriptViewportView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.selection.begin_frame();
        let transcript = self.transcript.clone();
        let composer = self.composer.clone();
        let thumbnails = self.thumbnails.clone();
        let app_state = self.app_state.clone();
        let handle = self.app_state.read(cx).handle().clone();
        let unread = self.transcript.read(cx).unread_while_scrolled_up();
        let panel = self.panel.clone();
        let selection = self.selection.clone();
        let running = panel.upgrade().is_some_and(|panel| {
            let state = panel.read(cx);
            state.opening || state.run.is_some() || state.session_running
        });
        let theme = cx.global::<AppTheme>();
        let surface = theme.colors.surface.panel;
        let padding = theme.style.space.panel_padding;
        let jump_label = if unread > 0 {
            SharedString::from(t!("agent.transcript.new_content", count = unread))
        } else {
            SharedString::from(t!("agent.composer.jump_latest"))
        };
        let scroller = self.transcript.read(cx).scroller().clone();
        let welcome_only = matches!(self.transcript.read(cx).rows(), [TranscriptRow::Welcome]);
        let row_style = if welcome_only {
            StyleRefinement::default().px(Pixels::ZERO).pb(Pixels::ZERO)
        } else {
            StyleRefinement::default().pb(px(0.))
        };
        let scrolled_up = scroller.read(cx).is_scrolled_up();
        let jump_button = scrolled_up.then(|| {
            let jump_size = theme.style.space.control_height - theme.style.space.control_gap;
            let jump_panel = scroller.clone();
            Button::new("agent-jump-latest")
                .with_size(Size::Size(jump_size))
                .icon(Icon::new(IconName::ArrowDown))
                .tooltip(jump_label.clone())
                .accessibility_label(jump_label.clone())
                .rounded(theme.style.radius.full)
                .border(theme.style.border.width)
                .border_color(theme.colors.border.default)
                .bg(theme.colors.surface.raised)
                .text_color(theme.colors.text.primary)
                .on_click(move |_, _, cx| {
                    jump_panel.update(cx, |state, cx| state.scroll_to_end(cx));
                })
        });
        let rows = MessageScroller::new("agent-transcript", scroller, {
            let transcript = transcript.clone();
            let composer = composer.clone();
            let thumbnails = thumbnails.clone();
            let handle = handle.clone();
            let panel = panel.clone();
            let app_state = app_state.clone();
            let selection = selection.clone();
            move |index, window, cx| {
                let (element_id, horizontal, top, bottom, entrance_spec, rendered) = {
                    let model = transcript.read(cx);
                    let Some(row) = model.rows().get(index) else {
                        return div().into_any_element();
                    };
                    let show_actions = match row {
                        TranscriptRow::UserMessage { .. } => true,
                        TranscriptRow::AssistantChunk { sealed: true, .. } => {
                            model.is_assistant_turn_tail(index)
                        }
                        TranscriptRow::AssistantChunk { sealed: false, .. }
                        | TranscriptRow::Welcome
                        | TranscriptRow::PluginContext { .. }
                        | TranscriptRow::AssistantReferences { .. }
                        | TranscriptRow::ThinkingCard { .. }
                        | TranscriptRow::ThinkingDetailChunk { .. }
                        | TranscriptRow::ToolCall { .. }
                        | TranscriptRow::ToolDetailChunk { .. }
                        | TranscriptRow::BrowserTurn { .. }
                        | TranscriptRow::CommandCall { .. }
                        | TranscriptRow::PlanChecklist { .. }
                        | TranscriptRow::SubAgent { .. }
                        | TranscriptRow::PromptProposal { .. }
                        | TranscriptRow::StatusNotice { .. } => false,
                    };
                    let actions_always = model.is_last_assistant_chunk(index);
                    let entrance_spec = match row {
                        TranscriptRow::AssistantChunk {
                            entry_id,
                            chunk_ix,
                            entered_at: Some(start),
                            ..
                        } => Some((entry_id.clone(), *chunk_ix, *start)),
                        _ => None,
                    };
                    let horizontal = padding;
                    let element_id = row_element_id(row);
                    let (top, bottom) = row_spacing(row, model.rows().get(index + 1), cx);
                    let rendered = render_row(
                        row,
                        &RowRenderContext {
                            app_state: &app_state,
                            transcript: &transcript,
                            composer: &composer,
                            thumbnails: &thumbnails,
                            panel: &panel,
                            app: &handle,
                            window: &*window,
                            selection: &selection,
                            row_index: index,
                            show_actions,
                            actions_always,
                            streaming: running,
                        },
                        cx,
                    );
                    (element_id, horizontal, top, bottom, entrance_spec, rendered)
                };
                let (opacity, offset) = sample_row_entrance(entrance_spec, window, cx);
                div()
                    .id(element_id)
                    .relative()
                    .top(offset)
                    .opacity(opacity)
                    .px(horizontal)
                    .pt(top)
                    .pb(bottom)
                    .min_w_0()
                    .child(rendered)
                    .into_any_element()
            }
        })
        .with_row_style(row_style)
        .scrollbar(true)
        .jump_button(false)
        .with_bottom_fade(surface)
        .flex_1()
        .min_h_0();

        let interest_transcript = self.transcript.clone();
        let interest_cache = self.thumbnails.clone();
        let interest_panel = self.panel.clone();
        let last_image_state = self.last_image_state.clone();
        v_flex()
            .relative()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .track_focus(&self.focus_handle)
            .key_context("AgentTranscript")
            .on_action(cx.listener(|this, _: &Copy, _window, cx| {
                let text = this.selection.selected_text();
                if text.is_empty() {
                    cx.propagate();
                    return;
                }
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            }))
            .on_children_prepainted(move |_, window, cx| {
                let model = interest_transcript.read(cx);
                let scale = window.scale_factor();
                let panel = interest_panel.upgrade();
                let question_key = panel.as_ref().map_or(0, |panel| {
                    let mut hasher = std::collections::hash_map::DefaultHasher::new();
                    for question in panel.read(cx).visible_questions() {
                        question.id().to_string().hash(&mut hasher);
                        for field in &question.request().fields {
                            for option in &field.options {
                                option.media.hash(&mut hasher);
                                option.media_path.hash(&mut hasher);
                                option.media_missing.hash(&mut hasher);
                            }
                        }
                    }
                    hasher.finish()
                });
                let key = (model.image_generation(), scale.to_bits(), question_key);
                if last_image_state.get() == key {
                    return;
                }
                last_image_state.set(key);
                let mut requests = image_requests(model, scale);
                if let Some(panel) = panel.as_ref() {
                    requests.extend(question_media_requests(panel.read(cx), scale, cx));
                }
                let cache = interest_cache.clone();
                window.defer(cx, move |window, cx| {
                    cache.update(cx, |cache, cx| {
                        cache.replace_interest(requests, Vec::new(), window, cx);
                    });
                });
            })
            .id("agent-transcript-viewport")
            .child(rows)
            .child(ChatSelectionEventLayer::new(self.selection.clone()))
            .when_some(jump_button, |column, button| {
                column.child(
                    div()
                        .absolute()
                        .right(theme.style.space.control_gap)
                        .bottom(theme.style.space.control_gap)
                        .child(button),
                )
            })
    }
}

impl Render for AgentPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let surface = theme.colors.surface.panel;
        if self.history_open {
            return v_flex()
                .size_full()
                .min_h_0()
                .min_w_0()
                .bg(surface)
                .child(self.history.clone())
                .into_any_element();
        }
        let panel_height = window.use_keyed_state(
            ElementId::Name("agent-panel-height".into()),
            cx,
            |_, _| PanelLayoutHeight(None),
        );
        let composer_height = window.use_keyed_state(
            ElementId::Name("agent-composer-height".into()),
            cx,
            |_, _| ComposerLayoutHeight(None),
        );
        let error = self.render_error(cx);
        let activity = self.render_activity(cx);
        let rewind = self.render_rewind_banner(cx);
        let queue = self.render_queue(cx);
        let plugin_notices = self.render_plugin_notices(cx);
        let active_surfaces = self.render_active_surfaces(window, cx);

        v_flex()
            .size_full()
            .min_h_0()
            .min_w_0()
            .bg(surface)
            .key_context("AgentPanel")
            .on_action(cx.listener(|panel, _: &NewChat, window, cx| panel.new_chat(window, cx)))
            .on_prepaint(move |bounds, window, cx| {
                let height = bounds.size.height;
                if panel_height.read(cx).0 == Some(height) {
                    return;
                }
                let panel_height = panel_height.clone();
                window.defer(cx, move |window, cx| {
                    panel_height.update(cx, |state, _| state.0 = Some(height));
                    window.refresh();
                });
            })
            .child(self.render_header(cx))
            .children(plugin_notices)
            .children(active_surfaces)
            .child(self.viewport.clone())
            .children(self.render_interactions(window, cx))
            .children(activity)
            .children(rewind)
            .children(error)
            .children(queue)
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .on_prepaint(move |bounds, window, cx| {
                        let height = bounds.size.height;
                        if composer_height.read(cx).0 == Some(height) {
                            return;
                        }
                        let composer_height = composer_height.clone();
                        window.defer(cx, move |window, cx| {
                            composer_height.update(cx, |state, _| state.0 = Some(height));
                            window.refresh();
                        });
                    })
                    .child(self.composer.clone()),
            )
            .child(self.reference_details.clone())
            .into_any_element()
    }
}

fn skill_command_text(skill_name: &str) -> String {
    format!("/skill:{skill_name} ")
}

fn migration_session_file(app_state: &Entity<AppState>, cx: &App) -> Option<app::SessionFile> {
    let state = app_state.read(cx).local_project_state()?;
    let session = state.migration_session()?;
    match app::SessionFile::parse(session) {
        Ok(file) => Some(file),
        Err(error) => {
            logging::debug!(error.code = %error.code(), "migration session file invalid");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use app::test_support::{ScriptedTextProvider, ScriptedTextStep, TestAppHarness, TextEvent};
    use app::{
        AppError, AppHandle, FinishReason, ModelConfig, ModelSelection, NewSemanticProject,
        ProjectLocation, Protocol, ProviderConfig, TextProviderChange,
    };
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AppContext as _, ElementId, SharedString, TestAppContext, VisualTestContext, px, size,
    };
    use theme::{AppTheme, StyleTheme, ThemePreference, ThemeRegistry};

    use super::{
        AgentPanel, ApprovalAnswers, ApprovalChoice, QUESTION_FREE_TEXT_FIELD,
        QUESTION_GRID_MIN_WIDTH, QuestionAnswers, QuestionDraft, QueueAction, QueueTarget,
        RewindRequest, RunActivity, TranscriptRow, error_tone, header_title, option_grid_columns,
        retry_reason_label, retry_seconds, single_line_queue_preview, suggestion_affordance,
        tick_retry_remaining,
    };
    use crate::agent::history_and_auto::{can_delete, can_fork};
    use crate::design::StatusTone;
    use crate::design::icons::{Concept, concept};
    use crate::perf::WorkloadCounters;
    use crate::state::{AppState, UiPreferences};

    struct PanelEnvironment {
        runtime: tokio::runtime::Runtime,
        harness: TestAppHarness,
        provider: Arc<ScriptedTextProvider>,
    }

    fn start_runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime")
    }

    fn pump(runtime: &tokio::runtime::Runtime) {
        runtime.block_on(async {
            tokio::time::sleep(Duration::from_millis(10)).await;
        });
    }

    fn wait_until(
        runtime: &tokio::runtime::Runtime,
        window: &mut VisualTestContext,
        label: &str,
        mut ready: impl FnMut(&mut VisualTestContext) -> bool,
    ) {
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            window.run_until_parked();
            if ready(window) {
                return;
            }
            assert!(Instant::now() < deadline, "{label} never became true");
            pump(runtime);
        }
    }

    fn install_test_theme(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
        });
    }

    fn install_text_provider(
        harness: &TestAppHarness,
        runtime: &tokio::runtime::Runtime,
        steps: usize,
    ) -> Arc<ScriptedTextProvider> {
        let provider = Arc::new(ScriptedTextProvider::new());
        for _ in 0..steps {
            provider.push_step(ScriptedTextStep::events(vec![
                TextEvent::TextDelta {
                    block_id: "block-1".to_owned(),
                    text: "reply".to_owned(),
                },
                TextEvent::Finished {
                    reason: FinishReason::Stop,
                },
            ]));
        }
        harness.install_text_provider(provider.clone());
        let handle = harness.handle();
        let config = ProviderConfig::new(
            "local-test",
            "https://example.com/v1".parse().expect("url"),
            Protocol::OpenAiCompletions,
        )
        .with_label("Local Test")
        .with_models(vec![ModelConfig::new("test-model", "Test Model")]);
        let settings = runtime.block_on(handle.settings()).expect("settings");
        runtime
            .block_on(handle.apply_text_provider_settings(
                settings.revision().clone(),
                TextProviderChange::Upsert {
                    config,
                    api_key: Some("test-key".to_owned()),
                },
            ))
            .expect("text provider settings");
        provider
    }

    fn create_project(
        handle: &AppHandle,
        runtime: &tokio::runtime::Runtime,
        name: &str,
    ) -> tempfile::TempDir {
        let directory = tempfile::tempdir().expect("project directory");
        runtime
            .block_on(handle.create_semantic_project(NewSemanticProject::new(
                directory.path().to_path_buf(),
                name,
            )))
            .expect("project created");
        directory
    }

    fn panel_environment() -> (PanelEnvironment, tempfile::TempDir) {
        let runtime = start_runtime();
        crate::state::runtime::install(runtime.handle().clone());
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        let handle = harness.handle();
        let directory = create_project(&handle, &runtime, "Agent");
        runtime
            .block_on(
                handle.open_semantic_project(ProjectLocation::new(directory.path().to_path_buf())),
            )
            .expect("project opened");
        let provider = install_text_provider(&harness, &runtime, 3);
        (
            PanelEnvironment {
                runtime,
                harness,
                provider,
            },
            directory,
        )
    }

    fn start_panel<'test>(
        cx: &'test mut TestAppContext,
        handle: &AppHandle,
    ) -> (gpui_kit::Entity<AgentPanel>, &'test mut VisualTestContext) {
        install_test_theme(cx);
        let app_state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
        start_panel_with_state(cx, handle, app_state)
    }

    fn start_panel_with_state<'test>(
        cx: &'test mut TestAppContext,
        handle: &AppHandle,
        app_state: gpui_kit::Entity<AppState>,
    ) -> (gpui_kit::Entity<AgentPanel>, &'test mut VisualTestContext) {
        install_test_theme(cx);
        let prefs = cx.update(|cx| cx.new(|cx| UiPreferences::new(handle.clone(), None, cx)));
        let counters = Arc::new(WorkloadCounters::new());
        cx.add_window_view(|window, cx| AgentPanel::new(app_state, prefs, counters, window, cx))
    }

    fn test_selection() -> ModelSelection {
        ModelSelection::new(
            "local-test",
            Protocol::OpenAiCompletions,
            "test-model",
            128_000,
            4_096,
        )
        .with_connection_revision("test-revision")
    }

    fn requests_contain(provider: &ScriptedTextProvider, needle: &str) -> bool {
        provider
            .recorded_requests()
            .iter()
            .any(|request| format!("{:?}", request.messages).contains(needle))
    }

    fn persist_session(
        runtime: &tokio::runtime::Runtime,
        handle: &AppHandle,
        session: &app::SessionHandle,
    ) {
        let task = runtime
            .block_on(handle.send_agent_message(app::AgentMessage::new(
                session.clone(),
                app::UserMessage::new("start"),
                app::RunOptions::new(test_selection()),
            )))
            .expect("send first message");
        let output = runtime
            .block_on(task.result())
            .expect("first message result");
        assert_eq!(output.outcome(), &app::RunOutcome::Completed);
    }

    #[test]
    fn skill_command_ends_with_a_space() {
        assert_eq!(super::skill_command_text("outline"), "/skill:outline ");
    }

    #[test]
    fn retry_seconds_reads_the_provider_delay() {
        let error = AppError::builder(app::ErrorCode::from_static("providers.rate_limited"))
            .retryable(true)
            .param("retry_after_seconds", 32_i64)
            .build();
        assert_eq!(retry_seconds(&error), Some(32));
        let without_delay =
            AppError::builder(app::ErrorCode::from_static("providers.rate_limited"))
                .retryable(true)
                .build();
        assert_eq!(retry_seconds(&without_delay), None);
    }

    #[test]
    fn retry_countdown_stops_at_zero() {
        let mut remaining = 2;
        assert!(tick_retry_remaining(&mut remaining));
        assert_eq!(remaining, 1);
        assert!(!tick_retry_remaining(&mut remaining));
        assert_eq!(remaining, 0);
        assert!(!tick_retry_remaining(&mut remaining));
        assert_eq!(remaining, 0);
    }

    #[test]
    fn queue_preview_collapses_leading_and_embedded_newlines() {
        assert_eq!(
            single_line_queue_preview("\n\n  first line\nsecond line\t\n  ").as_ref(),
            "first line second line"
        );
        assert_eq!(
            single_line_queue_preview("  keep words  ").as_ref(),
            "keep words"
        );
        assert_eq!(single_line_queue_preview("\r\n\t  \n").as_ref(), "");
        assert_eq!(single_line_queue_preview("").as_ref(), "");
    }

    #[test]
    fn pending_drafts_keep_every_queued_message() {
        let draft = super::merge_pending_drafts([
            super::LastMessage {
                text: "first".to_owned(),
                mentions: Vec::new(),
                selection: None,
            },
            super::LastMessage {
                text: "second".to_owned(),
                mentions: Vec::new(),
                selection: None,
            },
        ]);
        assert_eq!(draft.text, "first\n\nsecond");
        assert!(draft.mentions.is_empty());
    }

    #[test]
    fn pending_drafts_separate_only_real_text() {
        let mention = super::PendingMention {
            key: "node-1".to_owned(),
            label: "node".to_owned(),
            reference: None,
            template_kind: None,
            default_source: None,
            restored: None,
        };
        let draft = super::merge_pending_drafts([
            super::LastMessage {
                text: String::new(),
                mentions: vec![mention.clone()],
                selection: None,
            },
            super::LastMessage {
                text: "second".to_owned(),
                mentions: Vec::new(),
                selection: None,
            },
            super::LastMessage {
                text: "third".to_owned(),
                mentions: Vec::new(),
                selection: None,
            },
        ]);
        assert_eq!(draft.text, "second\n\nthird");
        assert_eq!(draft.mentions, vec![mention]);
    }

    #[test]
    fn offline_and_rate_limit_errors_use_the_warning_tone() {
        for code in [
            "providers.network",
            "providers.rate_limited",
            "agent.turn_limit_reached",
            "agent.tool_loop_detected",
            "agent.tool_result_unknown",
        ] {
            let error = AppError::builder(app::ErrorCode::from_static(code)).build();
            assert_eq!(error_tone(&error), StatusTone::Warning, "{code}");
        }
        for code in ["providers.unauthorized", "providers.server_error"] {
            let error = AppError::builder(app::ErrorCode::from_static(code)).build();
            assert_eq!(error_tone(&error), StatusTone::Danger, "{code}");
        }
    }

    fn patch_approval_provider() -> Arc<ScriptedTextProvider> {
        let patch = "*** Begin Patch\n*** Update File: notes.txt\n@@\n-initial line\n+patched line\n*** End Patch";
        let provider = Arc::new(ScriptedTextProvider::new());
        provider.push_step(ScriptedTextStep::events(vec![
            TextEvent::ToolCallStarted {
                block_id: "call-1".to_owned(),
                call_id: "call-1".to_owned(),
                name: "apply_patch".to_owned(),
            },
            TextEvent::ToolCallArguments {
                block_id: "call-1".to_owned(),
                delta: serde_json::json!({ "patch": patch }).to_string(),
            },
            TextEvent::ToolCallFinished {
                block_id: "call-1".to_owned(),
                call_id: "call-1".to_owned(),
                arguments: serde_json::json!({ "patch": patch }),
            },
            TextEvent::Finished {
                reason: FinishReason::ToolCalls,
            },
        ]));
        provider.push_step(ScriptedTextStep::events(vec![
            TextEvent::TextDelta {
                block_id: "block-2".to_owned(),
                text: "patched".to_owned(),
            },
            TextEvent::Finished {
                reason: FinishReason::Stop,
            },
        ]));
        provider
    }

    fn wait_for_patch_approval(
        runtime: &tokio::runtime::Runtime,
        window: &mut VisualTestContext,
        panel: &gpui_kit::Entity<AgentPanel>,
        directory: &tempfile::TempDir,
    ) -> app::PendingApproval {
        std::fs::write(directory.path().join("notes.txt"), "initial line\n").expect("notes");
        wait_until(runtime, window, "the initial session", |window| {
            window.update(|_, cx| panel.read(cx).session.is_some())
        });
        window.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.send(
                    "patch notes".to_owned(),
                    Vec::new(),
                    Some(test_selection()),
                    cx,
                );
            });
        });
        wait_until(runtime, window, "the approval card", |window| {
            window.update(|_, cx| !panel.read(cx).approvals.is_empty())
        });
        window
            .update(|_, cx| panel.read(cx).approvals.first().cloned())
            .expect("pending approval")
    }

    #[gpui_kit::test]
    fn answering_the_same_approval_twice_settles_the_card_without_an_error(
        cx: &mut TestAppContext,
    ) {
        let (environment, directory) = panel_environment();
        let PanelEnvironment {
            runtime, harness, ..
        } = environment;
        let handle = harness.handle();
        harness.install_text_provider(patch_approval_provider());
        let (panel, window) = start_panel(cx, &handle);
        let approval = wait_for_patch_approval(&runtime, window, &panel, &directory);
        let approval_id = approval.id().clone();
        window.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.answer(
                    approval.clone(),
                    ApprovalChoice::Decide(app::ApprovalDecision::Approve),
                    cx,
                );
                panel.answer(
                    approval,
                    ApprovalChoice::Decide(app::ApprovalDecision::Approve),
                    cx,
                );
            });
        });
        assert!(
            window.update(|_, cx| panel.read(cx).approval_answers.answered(&approval_id)),
            "an answered approval is hidden at once"
        );
        assert!(
            !window.update(|_, cx| panel.read(cx).approval_answers.expired(&approval_id)),
            "an answered approval is not expired"
        );
        wait_until(&runtime, window, "the patched file", |_| {
            std::fs::read_to_string(directory.path().join("notes.txt"))
                .is_ok_and(|text| text.contains("patched line"))
        });
        pump(&runtime);
        window.run_until_parked();
        assert!(
            window.update(|_, cx| panel.read(cx).error.is_none()),
            "a repeated answer must not surface agent.approval_invalid"
        );
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn approving_removes_the_card_immediately(cx: &mut TestAppContext) {
        let (environment, directory) = panel_environment();
        let PanelEnvironment {
            runtime, harness, ..
        } = environment;
        let handle = harness.handle();
        harness.install_text_provider(patch_approval_provider());
        let (panel, window) = start_panel(cx, &handle);
        let approval = wait_for_patch_approval(&runtime, window, &panel, &directory);
        window.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                assert_eq!(panel.visible_approvals().count(), 1);
                assert!(panel.has_pending_approval());
                panel.answer(
                    approval.clone(),
                    ApprovalChoice::Decide(app::ApprovalDecision::Approve),
                    cx,
                );
                assert_eq!(panel.visible_approvals().count(), 0);
                assert!(!panel.has_pending_approval());
                assert!(panel.approval_answers.answered(approval.id()));
            });
        });
        wait_until(&runtime, window, "the patched file", |_| {
            std::fs::read_to_string(directory.path().join("notes.txt"))
                .is_ok_and(|text| text.contains("patched line"))
        });
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn answering_an_expired_approval_marks_the_card_expired_instead_of_an_error(
        cx: &mut TestAppContext,
    ) {
        let (environment, directory) = panel_environment();
        let PanelEnvironment {
            runtime, harness, ..
        } = environment;
        let handle = harness.handle();
        harness.install_text_provider(patch_approval_provider());
        let (panel, window) = start_panel(cx, &handle);
        let approval = wait_for_patch_approval(&runtime, window, &panel, &directory);
        let approval_id = approval.id().clone();
        window.update(|_, cx| panel.update(cx, |panel, cx| panel.stop(cx)));
        wait_until(&runtime, window, "the cancelled approval", |window| {
            window.update(|_, cx| panel.read(cx).approvals.is_empty())
        });
        window.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.answer(
                    approval,
                    ApprovalChoice::Decide(app::ApprovalDecision::Approve),
                    cx,
                );
            });
        });
        wait_until(&runtime, window, "the late answer", |window| {
            window.update(|_, cx| panel.read(cx).approval_answers.expired(&approval_id))
        });
        assert!(
            window.update(|_, cx| panel.read(cx).error.is_none()),
            "a late answer must show the card as expired, not as a red error"
        );
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[test]
    fn a_failed_answer_restores_the_card_and_an_expiry_marks_it_expired() {
        let mut answers = ApprovalAnswers::default();
        let id = app::ApprovalId::from_host("approval");
        assert!(answers.begin(&id));
        let error = answers
            .finish(
                &id,
                Err(app::AppError::new(app::ErrorCode::from_static(
                    "app.invalid_approval_decision",
                ))),
            )
            .expect("a non-expiry error is reported");
        assert_eq!(error.code().as_str(), "app.invalid_approval_decision");
        assert!(!answers.answered(&id), "the card is shown again");
        assert!(!answers.expired(&id), "the card is not expired");

        assert!(answers.begin(&id));
        assert!(
            answers
                .finish(
                    &id,
                    Err(app::AppError::new(app::ErrorCode::from_static(
                        "agent.approval_invalid",
                    ))),
                )
                .is_none(),
            "an expiry is not reported as an error"
        );
        assert!(!answers.answered(&id));
        assert!(answers.expired(&id));
        assert!(!answers.begin(&id), "an expired card cannot be answered");
    }

    #[gpui_kit::test]
    fn auto_title_updates_the_header_and_history_live(cx: &mut TestAppContext) {
        let (environment, _directory) = panel_environment();
        let PanelEnvironment {
            runtime,
            harness,
            provider,
        } = environment;
        let handle = harness.handle();
        provider.push_title_step(ScriptedTextStep::events(vec![
            TextEvent::TextDelta {
                block_id: "title".to_owned(),
                text: "雨夜推门".to_owned(),
            },
            TextEvent::Finished {
                reason: FinishReason::Stop,
            },
        ]));
        let (panel, window) = start_panel(cx, &handle);
        wait_for_current_session(&runtime, window, &panel);
        let file = current_session_file(window, &panel);
        send_prompt(
            &runtime,
            window,
            &panel,
            &provider,
            "帮我写一个雨夜推门的镜头",
            1,
        );
        wait_until(&runtime, window, "the generated title header", |window| {
            window.update(|_, cx| {
                panel
                    .read(cx)
                    .session_name(cx)
                    .map(|name| name.as_ref() == "雨夜推门")
                    .unwrap_or(false)
            })
        });
        open_history(&runtime, window, &panel);
        wait_until(&runtime, window, "the generated history title", |window| {
            window.update(|_, cx| {
                let history = panel.read(cx).history_view().read(cx);
                history.is_loaded()
                    && history.sessions().iter().any(|session| {
                        session.file == file && session.name.as_deref() == Some("雨夜推门")
                    })
            })
        });
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn a_session_created_from_the_menu_sends_the_first_message(cx: &mut TestAppContext) {
        let (environment, _directory) = panel_environment();
        let PanelEnvironment {
            runtime,
            harness,
            provider,
        } = environment;
        let handle = harness.handle();
        let (panel, window) = start_panel(cx, &handle);
        let selection = test_selection();
        window.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.open_new_session(cx);
                panel.send("first message".to_owned(), Vec::new(), Some(selection), cx);
            });
        });
        wait_until(&runtime, window, "the first agent request", |_| {
            provider.recorded_requests().len() == 1
        });
        assert!(requests_contain(&provider, "first message"));
        assert!(window.update(|_, cx| panel.read(cx).error.is_none()));
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn retry_activity_tracks_attempt_and_clock(cx: &mut TestAppContext) {
        let (environment, _directory) = panel_environment();
        let PanelEnvironment {
            runtime,
            harness,
            provider: _,
        } = environment;
        let handle = harness.handle();
        let (panel, window) = start_panel(cx, &handle);
        wait_for_current_session(&runtime, window, &panel);
        window.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.schedule_retry_activity(
                    1,
                    3,
                    5_000,
                    "providers.server_error".to_owned(),
                    cx,
                );
            });
        });
        window.update(|_, cx| {
            let state = panel.read(cx);
            match state.activity.as_ref() {
                Some(RunActivity::Retrying {
                    attempt,
                    attempts,
                    remaining,
                    error_code,
                }) => {
                    assert_eq!(*attempt, 1);
                    assert_eq!(*attempts, 3);
                    assert_eq!(*remaining, 5);
                    assert_eq!(error_code, "providers.server_error");
                }
                _ => panic!("retrying activity"),
            }
            assert!(!retry_reason_label("providers.server_error").is_empty());
            assert!(panel.update(cx, |panel, _| panel.tick_retry_activity()));
            let state = panel.read(cx);
            assert!(matches!(
                state.activity,
                Some(RunActivity::Retrying { remaining: 4, .. })
            ));
            panel.update(cx, |panel, _| panel.clear_activity());
        });
        window.update(|_, cx| {
            assert!(panel.read(cx).activity.is_none());
            panel.update(cx, |panel, cx| panel.set_waiting_activity(cx));
            assert!(matches!(
                panel.read(cx).activity,
                Some(RunActivity::Waiting)
            ));
        });
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn rewinding_a_user_message_edits_in_place_and_replaces_the_tail(cx: &mut TestAppContext) {
        let (environment, _directory) = panel_environment();
        let PanelEnvironment {
            runtime,
            harness,
            provider,
        } = environment;
        let handle = harness.handle();
        let (panel, window) = start_panel(cx, &handle);
        wait_for_current_session(&runtime, window, &panel);
        send_prompt(
            &runtime,
            window,
            &panel,
            &provider,
            "first question",
            1,
        );
        let entry_id = window.update(|_, cx| {
            panel
                .read(cx)
                .transcript
                .read(cx)
                .rows()
                .iter()
                .find_map(|row| match row {
                    TranscriptRow::UserMessage { entry_id, .. } => Some(entry_id.to_string()),
                    _ => None,
                })
                .expect("user message row")
        });
        let request = RewindRequest {
            message_id: entry_id.clone(),
            text: "first question".to_owned(),
            mentions: Vec::new(),
            attachments: Vec::new(),
        };
        panel.update_in(window, |panel, window, cx| {
            panel.begin_rewind(request.clone(), window, cx);
        });
        window.update(|_, cx| {
            let panel = panel.read(cx);
            assert!(panel.rewind.is_some());
            assert_eq!(panel.composer.read(cx).text(cx), "first question");
        });
        panel.update_in(window, |panel, window, cx| {
            panel.cancel_rewind(window, cx);
        });
        let user_entry_id = entry_id.clone();
        window.update(|_, cx| {
            let panel = panel.read(cx);
            assert!(panel.rewind.is_none());
            assert_eq!(panel.composer.read(cx).text(cx), "");
            assert!(panel.transcript.read(cx).rows().iter().any(|row| {
                matches!(
                    row,
                    TranscriptRow::UserMessage { entry_id, .. }
                        if entry_id.as_ref() == user_entry_id.as_str()
                )
            }));
        });
        panel.update_in(window, |panel, window, cx| {
            panel.begin_rewind(request.clone(), window, cx);
        });
        panel.update_in(window, |panel, window, cx| {
            panel.composer.update(cx, |composer, cx| {
                composer.set_value("edited question", window, cx);
                composer.set_value("", window, cx);
            });
        });
        window.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.send(
                    "edited question".to_owned(),
                    Vec::new(),
                    Some(test_selection()),
                    cx,
                );
            });
        });
        wait_until(&runtime, window, "the rewound agent request", |_| {
            provider.recorded_requests().len() == 2
        });
        pump(&runtime);
        window.run_until_parked();
        wait_until(&runtime, window, "the rewound reply", |window| {
            window.update(|_, cx| {
                let panel = panel.read(cx);
                panel.run.is_none()
                    && !panel.session_running
                    && panel.transcript.read(cx).rows().iter().any(|row| {
                        matches!(row, TranscriptRow::AssistantChunk { .. })
                    })
            })
        });
        window.update(|_, cx| {
            let panel = panel.read(cx);
            assert!(panel.rewind.is_none());
            assert_eq!(panel.composer.read(cx).text(cx), "");
            let rows = panel.transcript.read(cx).rows();
            assert!(!rows.iter().any(|row| {
                matches!(row, TranscriptRow::UserMessage { view, .. } if view.content == "first question")
            }));
            assert!(rows.iter().any(|row| {
                matches!(row, TranscriptRow::UserMessage { view, .. } if view.content == "edited question")
            }));
        });
        let requests = provider.recorded_requests();
        let last = requests.last().expect("rewind request");
        let debug = format!("{:?}", last.messages);
        assert!(debug.contains("edited question"));
        assert!(!debug.contains("first question"));
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    fn wait_for_current_session(
        runtime: &tokio::runtime::Runtime,
        window: &mut VisualTestContext,
        panel: &gpui_kit::Entity<AgentPanel>,
    ) {
        wait_until(runtime, window, "the current session", |window| {
            window.update(|_, cx| {
                let panel = panel.read(cx);
                !panel.opening && panel.session.is_some()
            })
        });
    }

    fn send_prompt(
        runtime: &tokio::runtime::Runtime,
        window: &mut VisualTestContext,
        panel: &gpui_kit::Entity<AgentPanel>,
        provider: &ScriptedTextProvider,
        prompt: &str,
        request_count: usize,
    ) {
        let selection = test_selection();
        let prompt = prompt.to_owned();
        window.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.send(prompt.clone(), Vec::new(), Some(selection), cx);
            });
        });
        wait_until(runtime, window, "the agent request", |_| {
            provider.recorded_requests().len() == request_count
        });
        pump(runtime);
        window.run_until_parked();
        wait_until(runtime, window, "the agent reply", |window| {
            window.update(|_, cx| {
                let panel = panel.read(cx);
                panel.run.is_none()
                    && !panel.opening
                    && panel
                        .transcript
                        .read(cx)
                        .rows()
                        .iter()
                        .any(|row| matches!(row, TranscriptRow::AssistantChunk { .. }))
            })
        });
    }

    fn session_queue(
        runtime: &tokio::runtime::Runtime,
        handle: &AppHandle,
        session: &app::SessionHandle,
    ) -> app::AgentQueue {
        runtime
            .block_on(handle.subscribe_agent_session(session))
            .map(|(snapshot, _)| snapshot.queue)
            .unwrap_or_default()
    }

    fn current_session_file(
        window: &mut VisualTestContext,
        panel: &gpui_kit::Entity<AgentPanel>,
    ) -> app::SessionFile {
        window
            .update(|_, cx| {
                panel
                    .read(cx)
                    .session
                    .as_ref()
                    .map(|session| session.file().clone())
            })
            .expect("the current session")
    }

    fn seed_two_sessions(
        runtime: &tokio::runtime::Runtime,
        window: &mut VisualTestContext,
        panel: &gpui_kit::Entity<AgentPanel>,
        provider: &ScriptedTextProvider,
    ) -> (app::SessionFile, app::SessionFile) {
        wait_for_current_session(runtime, window, panel);
        send_prompt(runtime, window, panel, provider, "first question", 1);
        let first = current_session_file(window, panel);
        window.update(|_, cx| panel.update(cx, |panel, cx| panel.open_new_session(cx)));
        wait_until(runtime, window, "the next session", |window| {
            window.update(|_, cx| {
                let panel = panel.read(cx);
                !panel.opening
                    && panel
                        .session
                        .as_ref()
                        .is_some_and(|session| session.file() != &first)
            })
        });
        let second = current_session_file(window, panel);
        send_prompt(runtime, window, panel, provider, "second question", 2);
        (first, second)
    }

    fn open_history(
        runtime: &tokio::runtime::Runtime,
        window: &mut VisualTestContext,
        panel: &gpui_kit::Entity<AgentPanel>,
    ) {
        window.update(|window, cx| {
            panel.update(cx, |panel, cx| panel.open_history(window, cx));
        });
        wait_until(runtime, window, "the history list", |window| {
            window.update(|_, cx| {
                let panel = panel.read(cx);
                let history = panel.history_view().read(cx);
                panel.history_open() && history.is_loaded()
            })
        });
    }

    #[gpui_kit::test]
    fn history_lists_searches_and_opens_sessions(cx: &mut TestAppContext) {
        let (environment, _directory) = panel_environment();
        let PanelEnvironment {
            runtime,
            harness,
            provider,
        } = environment;
        let handle = harness.handle();
        let (panel, window) = start_panel(cx, &handle);
        let (first_file, second_file) = seed_two_sessions(&runtime, window, &panel, &provider);
        open_history(&runtime, window, &panel);
        let sessions =
            window.update(|_, cx| panel.read(cx).history_view().read(cx).sessions().to_vec());
        assert_eq!(sessions.len(), 2);
        let groups = window.update(|_, cx| panel.read(cx).history_view().read(cx).group_count(cx));
        assert_eq!(groups, 1);
        let first = sessions
            .iter()
            .find(|session| session.file == first_file)
            .expect("the first session");
        assert!(
            first
                .name
                .as_deref()
                .is_some_and(|name| name.contains("first question"))
        );
        let second = sessions
            .iter()
            .find(|session| session.file == second_file)
            .expect("the second session");
        assert!(
            second
                .name
                .as_deref()
                .is_some_and(|name| name.contains("second question"))
        );

        window.update(|window, cx| {
            let history = panel.read(cx).history_view().clone();
            history.update(cx, |history, cx| {
                history.set_search("first question", window, cx);
            });
        });
        let visible =
            window.update(|_, cx| panel.read(cx).history_view().read(cx).visible_sessions(cx));
        assert_eq!(visible.len(), 1);
        let visible_file = window.update(|_, cx| {
            panel.read(cx).history_view().read(cx).sessions()[visible[0]]
                .file
                .clone()
        });
        assert_eq!(visible_file, first_file);

        window.update(|window, cx| {
            let history = panel.read(cx).history_view().clone();
            history.update(cx, |history, cx| {
                history.set_search("", window, cx);
                let index = history
                    .sessions()
                    .iter()
                    .position(|session| session.file == first_file)
                    .expect("the first session row");
                history.open_row(index, cx);
            });
        });
        wait_until(&runtime, window, "the opened session", |window| {
            window.update(|_, cx| {
                let panel = panel.read(cx);
                !panel.history_open()
                    && panel
                        .session
                        .as_ref()
                        .is_some_and(|session| session.file() == &first_file)
            })
        });
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn history_renames_with_escape_restoring_and_enter_saving(cx: &mut TestAppContext) {
        let (environment, _directory) = panel_environment();
        let PanelEnvironment {
            runtime,
            harness,
            provider,
        } = environment;
        let handle = harness.handle();
        let (panel, window) = start_panel(cx, &handle);
        let (other_file, current_file) = seed_two_sessions(&runtime, window, &panel, &provider);
        open_history(&runtime, window, &panel);

        let original = window.update(|_, cx| {
            panel
                .read(cx)
                .history_view()
                .read(cx)
                .sessions()
                .iter()
                .find(|session| session.file == current_file)
                .and_then(|session| session.name.clone())
                .expect("the current session name")
        });
        let history_focus =
            window.update(|_, cx| panel.read(cx).history_view().read(cx).focus_handle());
        let search_focus = window.update(|_, cx| {
            panel
                .read(cx)
                .history_view()
                .read(cx)
                .search_focus_handle(cx)
        });
        window.update(|window, cx| {
            window.focus(&history_focus, cx);
            window.press("down", cx);
            window.focus(&search_focus, cx);
            window.press("f2", cx);
        });
        window.run_until_parked();
        window.update(|_, cx| {
            assert!(
                panel
                    .read(cx)
                    .history_view()
                    .read(cx)
                    .renaming_input()
                    .is_none(),
                "F2 belongs to the search field while it holds focus"
            );
        });
        window.update(|window, cx| {
            window.focus(&history_focus, cx);
            window.press("f2", cx);
        });
        window.run_until_parked();
        let input_id = format!("agent-history-rename-{current_file}");
        window.update(|window, cx| {
            let history = panel.read(cx).history_view().read(cx);
            let input = history.renaming_input().expect("the rename input");
            assert_eq!(input.read(cx).value().as_ref(), original.as_str());
            assert_eq!(input.read(cx).selected_range(), 0..original.len());
            assert!(window.try_find(input_id.clone()).is_some());
        });

        window.simulate_keystrokes("escape");
        window.run_until_parked();
        window.update(|window, cx| {
            let panel = panel.read(cx);
            let history = panel.history_view().read(cx);
            assert!(history.renaming_input().is_none());
            assert!(panel.history_open());
            assert!(
                history
                    .sessions()
                    .iter()
                    .find(|session| session.file == current_file)
                    .and_then(|session| session.name.as_deref())
                    == Some(original.as_str())
            );
            assert!(window.try_find(input_id.clone()).is_none());
        });

        window.update(|window, cx| window.press("f2", cx));
        window.update(|window, cx| window.render_frame(cx));
        window.run_until_parked();
        window.update(|window, cx| {
            window.input("Renamed from F2", cx);
            window.press("enter", cx);
        });
        wait_until(&runtime, window, "the renamed history row", |window| {
            window.update(|_, cx| {
                let history = panel.read(cx).history_view().read(cx);
                history
                    .sessions()
                    .iter()
                    .find(|session| session.file == current_file)
                    .and_then(|session| session.name.as_deref())
                    == Some("Renamed from F2")
            })
        });
        window.update(|window, cx| {
            let panel = panel.read(cx);
            assert!(panel.history_open());
            assert!(panel.history_view().read(cx).renaming_input().is_none());
            assert_eq!(
                panel.session_name_override().map(|name| name.as_ref()),
                Some("Renamed from F2")
            );
            assert!(window.try_find(input_id.clone()).is_none());
        });

        window.update(|_, cx| {
            let history = panel.read(cx).history_view().clone();
            history.update(cx, |history, cx| {
                let index = history
                    .sessions()
                    .iter()
                    .position(|session| session.file == other_file)
                    .expect("the other session row");
                history.open_row(index, cx);
            });
        });
        wait_until(&runtime, window, "the other session", |window| {
            window.update(|_, cx| {
                let panel = panel.read(cx);
                !panel.history_open()
                    && panel
                        .session
                        .as_ref()
                        .is_some_and(|session| session.file() == &other_file)
            })
        });
        window.update(|_, cx| {
            assert!(
                panel.read(cx).session_name_override().is_none(),
                "a rename of the previous session does not title the new one"
            );
        });
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn header_rename_saves_and_cancels_the_current_conversation_title(cx: &mut TestAppContext) {
        let (environment, _directory) = panel_environment();
        let PanelEnvironment {
            runtime,
            harness,
            provider,
        } = environment;
        let handle = harness.handle();
        let (panel, window) = start_panel(cx, &handle);
        let (_first, current) = seed_two_sessions(&runtime, window, &panel, &provider);
        open_history(&runtime, window, &panel);
        window.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.open_history_session(current.clone(), cx)
            });
        });
        wait_until(&runtime, window, "the reopened session title", |window| {
            window.update(|_, cx| {
                let panel = panel.read(cx);
                !panel.history_open()
                    && !panel.opening
                    && panel
                        .session
                        .as_ref()
                        .is_some_and(|session| session.file() == &current)
                    && panel.session_name(cx).is_some()
            })
        });
        let original = window
            .update(|_, cx| panel.read(cx).session_name(cx).map(|name| name.to_string()))
            .expect("the current session title");
        let input_id = "agent-header-rename";
        let begin_header_rename = |window: &mut VisualTestContext| {
            window.update(|window, cx| {
                panel.update(cx, |panel, cx| {
                    panel.start_header_rename(window, cx);
                });
                window.render_frame(cx);
            });
            window.run_until_parked();
        };

        begin_header_rename(window);
        window.update(|window, cx| {
            let history = panel.read(cx).history_view().read(cx);
            let input = history
                .renaming_input_for(&current)
                .expect("the header rename input");
            assert_eq!(input.read(cx).value().as_ref(), original.as_str());
            assert_eq!(input.read(cx).selected_range(), 0..original.len());
            assert!(window.try_find(input_id).is_some());
        });

        window.simulate_keystrokes("escape");
        window.run_until_parked();
        window.update(|window, cx| window.render_frame(cx));
        window.update(|window, cx| {
            let panel = panel.read(cx);
            assert!(panel.history_view().read(cx).renaming_input().is_none());
            assert!(panel.session_name_override().is_none());
            assert!(window.try_find(input_id).is_none());
        });

        begin_header_rename(window);
        window.update(|window, cx| window.press("enter", cx));
        window.run_until_parked();
        window.update(|_, cx| {
            let panel = panel.read(cx);
            assert!(
                panel.history_view().read(cx).renaming_input().is_none(),
                "an unchanged title cancels the rename"
            );
            assert!(panel.session_name_override().is_none());
        });

        begin_header_rename(window);
        window.update(|window, cx| {
            window.input("   ", cx);
            window.press("enter", cx);
        });
        window.run_until_parked();
        window.update(|_, cx| {
            let panel = panel.read(cx);
            assert!(
                panel.history_view().read(cx).renaming_input().is_none(),
                "a whitespace-only title cancels the rename"
            );
            assert!(panel.session_name_override().is_none());
        });

        begin_header_rename(window);
        window.update(|window, cx| {
            window.input("Renamed from the header", cx);
            window.press("enter", cx);
        });
        wait_until(&runtime, window, "the renamed header title", |window| {
            window.update(|_, cx| {
                panel
                    .read(cx)
                    .session_name_override()
                    .map(|name| name.as_ref())
                    == Some("Renamed from the header")
            })
        });
        window.update(|window, cx| window.render_frame(cx));
        window.update(|window, cx| {
            let panel = panel.read(cx);
            assert!(panel.history_view().read(cx).renaming_input().is_none());
            assert_eq!(
                panel.session_name(cx).map(|name| name.as_ref()),
                Some("Renamed from the header")
            );
            assert_eq!(
                panel
                    .history_view()
                    .read(cx)
                    .sessions()
                    .iter()
                    .find(|session| session.file == current)
                    .and_then(|session| session.name.as_deref()),
                Some("Renamed from the header")
            );
            assert!(window.try_find(input_id).is_none());
        });
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn history_forks_and_deletes_conversations(cx: &mut TestAppContext) {
        let (environment, _directory) = panel_environment();
        let PanelEnvironment {
            runtime,
            harness,
            provider,
        } = environment;
        let handle = harness.handle();
        let (panel, window) = start_panel(cx, &handle);
        let (first_file, second_file) = seed_two_sessions(&runtime, window, &panel, &provider);
        open_history(&runtime, window, &panel);
        let first_index = window.update(|_, cx| {
            panel
                .read(cx)
                .history_view()
                .read(cx)
                .sessions()
                .iter()
                .position(|session| session.file == first_file)
                .expect("the first session row")
        });
        window.update(|_, cx| {
            let history = panel.read(cx).history_view().clone();
            history.update(cx, |history, cx| history.fork_row(first_index, cx));
        });
        wait_until(&runtime, window, "the forked session", |window| {
            window.update(|_, cx| {
                let panel = panel.read(cx);
                !panel.history_open()
                    && panel.session.as_ref().is_some_and(|session| {
                        session.file() != &first_file && session.file() != &second_file
                    })
            })
        });
        let forked_file = current_session_file(window, &panel);
        let forked = window
            .update(|_, cx| panel.read(cx).session.clone())
            .expect("forked session");
        let (forked_snapshot, _) = runtime
            .block_on(handle.subscribe_agent_session(&forked))
            .expect("the forked session");
        assert_eq!(forked_snapshot.messages.len(), 2);

        open_history(&runtime, window, &panel);
        let first_index = window.update(|_, cx| {
            panel
                .read(cx)
                .history_view()
                .read(cx)
                .sessions()
                .iter()
                .position(|session| session.file == first_file)
                .expect("the first session row")
        });
        window.update(|_, cx| {
            let history = panel.read(cx).history_view().clone();
            history.update(cx, |history, cx| {
                history.confirm_delete_row(first_index, cx)
            });
        });
        wait_until(&runtime, window, "the deleted session", |window| {
            window.update(|_, cx| {
                let panel = panel.read(cx);
                let history = panel.history_view().read(cx);
                history.is_loaded()
                    && !history
                        .sessions()
                        .iter()
                        .any(|session| session.file == first_file)
                    && panel.current_file.as_ref() == Some(&forked_file)
            })
        });

        let forked_index = window.update(|_, cx| {
            panel
                .read(cx)
                .history_view()
                .read(cx)
                .sessions()
                .iter()
                .position(|session| session.file == forked_file)
                .expect("the forked session row")
        });
        window.update(|_, cx| {
            let history = panel.read(cx).history_view().clone();
            history.update(cx, |history, cx| {
                history.confirm_delete_row(forked_index, cx)
            });
        });
        wait_until(&runtime, window, "the new chat", |window| {
            window.update(|_, cx| {
                let panel = panel.read(cx);
                !panel.history_open()
                    && panel
                        .session
                        .as_ref()
                        .is_some_and(|session| session.file() != &forked_file)
            })
        });
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn history_marks_running_sessions_and_blocks_fork_and_delete(cx: &mut TestAppContext) {
        let (environment, directory) = panel_environment();
        let PanelEnvironment {
            runtime, harness, ..
        } = environment;
        let handle = harness.handle();
        harness.install_text_provider(patch_approval_provider());
        let (panel, window) = start_panel(cx, &handle);
        let _approval = wait_for_patch_approval(&runtime, window, &panel, &directory);
        let before = current_session_file(window, &panel);
        open_history(&runtime, window, &panel);
        let running_index = window.update(|_, cx| {
            let sessions = panel.read(cx).history_view().read(cx).sessions();
            let index = sessions
                .iter()
                .position(|session| session.running)
                .expect("the running session");
            assert!(!can_fork(&sessions[index]));
            assert!(!can_delete(&sessions[index]));
            index
        });
        window.update(|_, cx| {
            let history = panel.read(cx).history_view().clone();
            history.update(cx, |history, cx| history.fork_row(running_index, cx));
        });
        pump(&runtime);
        window.run_until_parked();
        let (history_open, sessions, current) = window.update(|_, cx| {
            let panel = panel.read(cx);
            (
                panel.history_open(),
                panel.history_view().read(cx).sessions().len(),
                panel.current_file.clone(),
            )
        });
        assert!(history_open);
        assert_eq!(sessions, 1);
        assert_eq!(current, Some(before));
        window.update(|_, cx| panel.update(cx, |panel, cx| panel.stop(cx)));
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn header_and_shortcut_start_empty_conversations(cx: &mut TestAppContext) {
        let (environment, _directory) = panel_environment();
        let PanelEnvironment {
            runtime, harness, ..
        } = environment;
        let handle = harness.handle();
        let (panel, window) = start_panel(cx, &handle);
        wait_for_current_session(&runtime, window, &panel);
        let first = current_session_file(window, &panel);

        window.update(|window, cx| window.click("agent-new-chat", cx));
        wait_until(&runtime, window, "a new chat from the header", |window| {
            window.update(|_, cx| {
                let panel = panel.read(cx);
                !panel.opening
                    && panel
                        .session
                        .as_ref()
                        .is_some_and(|session| session.file() != &first)
                    && matches!(panel.transcript.read(cx).rows(), [TranscriptRow::Welcome])
            })
        });
        let second = current_session_file(window, &panel);

        window.update(|window, cx| {
            panel.update(cx, |panel, cx| {
                panel
                    .composer
                    .update(cx, |composer, cx| composer.focus(window, cx));
            });
        });
        let shortcut = if cfg!(target_os = "macos") {
            "cmd-shift-n"
        } else {
            "ctrl-shift-n"
        };
        window.simulate_keystrokes(shortcut);
        wait_until(&runtime, window, "a new chat from the shortcut", |window| {
            window.update(|_, cx| {
                let panel = panel.read(cx);
                !panel.opening
                    && panel
                        .session
                        .as_ref()
                        .is_some_and(|session| session.file() != &second)
                    && matches!(panel.transcript.read(cx).rows(), [TranscriptRow::Welcome])
            })
        });
        let third = current_session_file(window, &panel);

        open_history(&runtime, window, &panel);
        window.update(|window, cx| window.click("agent-history-new-chat", cx));
        wait_until(&runtime, window, "a new chat from history", |window| {
            window.update(|_, cx| {
                let panel = panel.read(cx);
                !panel.history_open()
                    && !panel.opening
                    && panel
                        .session
                        .as_ref()
                        .is_some_and(|session| session.file() != &third)
                    && matches!(panel.transcript.read(cx).rows(), [TranscriptRow::Welcome])
            })
        });
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn history_escape_returns_to_the_chat(cx: &mut TestAppContext) {
        let (environment, _directory) = panel_environment();
        let PanelEnvironment {
            runtime, harness, ..
        } = environment;
        let handle = harness.handle();
        let (panel, window) = start_panel(cx, &handle);
        wait_for_current_session(&runtime, window, &panel);
        open_history(&runtime, window, &panel);
        window.update(|window, cx| {
            let focus = panel.read(cx).history_view().read(cx).focus_handle();
            window.focus(&focus, cx);
        });
        window.simulate_keystrokes("escape");
        wait_until(
            &runtime,
            window,
            "the chat after closing history",
            |window| window.update(|_, cx| !panel.read(cx).history_open()),
        );
        assert!(
            window.update(|_, cx| panel.read(cx).session.is_some()),
            "closing history keeps the current conversation"
        );
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn a_new_chat_leaves_a_running_conversation_running(cx: &mut TestAppContext) {
        let (environment, directory) = panel_environment();
        let PanelEnvironment {
            runtime, harness, ..
        } = environment;
        let handle = harness.handle();
        harness.install_text_provider(patch_approval_provider());
        let (panel, window) = start_panel(cx, &handle);
        let approval = wait_for_patch_approval(&runtime, window, &panel, &directory);
        let running_file = current_session_file(window, &panel);

        window.update(|window, cx| {
            panel.update(cx, |panel, cx| panel.new_chat(window, cx));
        });
        wait_until(&runtime, window, "the new empty chat", |window| {
            window.update(|_, cx| {
                let panel = panel.read(cx);
                !panel.opening
                    && panel
                        .session
                        .as_ref()
                        .is_some_and(|session| session.file() != &running_file)
                    && matches!(panel.transcript.read(cx).rows(), [TranscriptRow::Welcome])
            })
        });
        let sessions = runtime
            .block_on(handle.list_agent_sessions())
            .expect("listed sessions");
        let running = sessions
            .iter()
            .find(|session| session.file == running_file)
            .expect("the running session");
        assert!(running.running, "the previous conversation keeps running");

        window.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.answer(
                    approval,
                    ApprovalChoice::Decide(app::ApprovalDecision::Deny),
                    cx,
                );
            });
        });
        pump(&runtime);
        window.run_until_parked();
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn the_error_close_button_clears_the_banner(cx: &mut TestAppContext) {
        let (environment, _directory) = panel_environment();
        let PanelEnvironment {
            runtime, harness, ..
        } = environment;
        let handle = harness.handle();
        let (panel, window) = start_panel(cx, &handle);
        wait_for_current_session(&runtime, window, &panel);
        window.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.report_error(
                    AppError::builder(app::ErrorCode::from_static("agent.run_active")).build(),
                    cx,
                );
            });
        });
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        window.update(|window, cx| {
            window.click(
                ElementId::NamedChild(Arc::new(ElementId::from("agent-error")), "close".into()),
                cx,
            );
        });
        assert!(
            window.update(|_, cx| panel.read(cx).error.is_none()),
            "the close button dismisses the assistant error"
        );
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn a_run_active_error_clears_when_the_reply_finishes(cx: &mut TestAppContext) {
        let (environment, _directory) = panel_environment();
        let PanelEnvironment {
            runtime, harness, ..
        } = environment;
        let handle = harness.handle();
        let (panel, window) = start_panel(cx, &handle);
        wait_for_current_session(&runtime, window, &panel);
        window.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.send("hello".to_owned(), Vec::new(), Some(test_selection()), cx);
                panel.report_error(
                    AppError::builder(app::ErrorCode::from_static("agent.run_active")).build(),
                    cx,
                );
                assert!(panel.error.is_some());
            });
        });
        wait_until(&runtime, window, "the finished reply", |window| {
            window.update(|_, cx| {
                let panel = panel.read(cx);
                !panel.session_running
                    && panel.run.is_none()
                    && panel.error.is_none()
                    && panel
                        .transcript
                        .read(cx)
                        .rows()
                        .iter()
                        .any(|row| matches!(row, TranscriptRow::AssistantChunk { .. }))
            })
        });
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn enter_while_a_reply_runs_queues_a_follow_up(cx: &mut TestAppContext) {
        let (environment, directory) = panel_environment();
        let PanelEnvironment {
            runtime, harness, ..
        } = environment;
        let handle = harness.handle();
        harness.install_text_provider(patch_approval_provider());
        let (panel, window) = start_panel(cx, &handle);
        let approval = wait_for_patch_approval(&runtime, window, &panel, &directory);
        let session = window
            .update(|_, cx| panel.read(cx).session.clone())
            .expect("the running session");
        let composer = window.update(|_, cx| panel.read(cx).composer.clone());
        composer.update_in(window, |composer, window, cx| {
            composer.set_value("queued while running", window, cx);
            composer.focus(window, cx);
        });
        window.simulate_keystrokes("enter");
        wait_until(&runtime, window, "the queued follow-up", |_| {
            session_queue(&runtime, &handle, &session)
                .follow_up
                .iter()
                .any(|message| message.content.contains("queued while running"))
        });
        assert!(
            window.update(|_, cx| {
                let panel = panel.read(cx);
                panel.error.is_none() && panel.composer.read(cx).text(cx).is_empty()
            }),
            "Enter queues the message without an error and clears the composer"
        );
        window.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.answer(
                    approval,
                    ApprovalChoice::Decide(app::ApprovalDecision::Deny),
                    cx,
                );
            });
        });
        pump(&runtime);
        window.run_until_parked();
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn steering_a_queued_message_moves_it_into_the_run(cx: &mut TestAppContext) {
        let (environment, directory) = panel_environment();
        let PanelEnvironment {
            runtime, harness, ..
        } = environment;
        let handle = harness.handle();
        harness.install_text_provider(patch_approval_provider());
        let (panel, window) = start_panel(cx, &handle);
        let approval = wait_for_patch_approval(&runtime, window, &panel, &directory);
        let session = window
            .update(|_, cx| panel.read(cx).session.clone())
            .expect("the running session");
        window.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.send(
                    "queued for steering".to_owned(),
                    Vec::new(),
                    Some(test_selection()),
                    cx,
                );
            });
        });
        wait_until(&runtime, window, "the queued message", |window| {
            window.update(|_, cx| !panel.read(cx).queue.follow_up.is_empty())
        });
        let message_id = session_queue(&runtime, &handle, &session)
            .follow_up
            .first()
            .map(|message| message.id.clone())
            .expect("the queued message id");
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        window.update(|window, cx| {
            window.click(
                ElementId::Name(format!("agent-queue-steer-{message_id}").into()),
                cx,
            );
        });
        wait_until(&runtime, window, "the steered message", |_| {
            let queue = session_queue(&runtime, &handle, &session);
            queue.follow_up.is_empty()
                && queue
                    .steering
                    .iter()
                    .any(|message| message.content.contains("queued for steering"))
        });
        assert!(window.update(|_, cx| panel.read(cx).error.is_none()));
        window.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.answer(
                    approval,
                    ApprovalChoice::Decide(app::ApprovalDecision::Deny),
                    cx,
                );
            });
        });
        pump(&runtime);
        window.run_until_parked();
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn queued_messages_can_be_deleted_and_edited(cx: &mut TestAppContext) {
        let (environment, directory) = panel_environment();
        let PanelEnvironment {
            runtime, harness, ..
        } = environment;
        let handle = harness.handle();
        harness.install_text_provider(patch_approval_provider());
        let (panel, window) = start_panel(cx, &handle);
        let approval = wait_for_patch_approval(&runtime, window, &panel, &directory);
        let session = window
            .update(|_, cx| panel.read(cx).session.clone())
            .expect("the running session");
        window.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.send(
                    "delete me".to_owned(),
                    Vec::new(),
                    Some(test_selection()),
                    cx,
                );
                panel.send("edit me".to_owned(), Vec::new(), Some(test_selection()), cx);
            });
        });
        wait_until(&runtime, window, "the queued messages", |window| {
            window.update(|_, cx| panel.read(cx).queue.follow_up.len() == 2)
        });
        let queue = session_queue(&runtime, &handle, &session);
        let delete_id = queue
            .follow_up
            .iter()
            .find(|message| message.content == "delete me")
            .map(|message| message.id.clone())
            .expect("the delete message id");
        let edit_id = queue
            .follow_up
            .iter()
            .find(|message| message.content == "edit me")
            .map(|message| message.id.clone())
            .expect("the edit message id");
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        window.update(|window, cx| {
            window.click(
                ElementId::Name(format!("agent-queue-delete-{delete_id}").into()),
                cx,
            );
        });
        wait_until(&runtime, window, "the deleted message", |window| {
            window.update(|_, cx| {
                let panel = panel.read(cx);
                !panel.queue_busy
                    && panel.queue.follow_up.len() == 1
                    && panel
                        .queue
                        .follow_up
                        .iter()
                        .all(|message| message.content != "delete me")
            })
        });
        let composer = window.update(|_, cx| panel.read(cx).composer.clone());
        composer.update_in(window, |composer, window, cx| {
            composer.set_value("draft in the composer", window, cx);
        });
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        window.update(|window, cx| {
            window.click(
                ElementId::Name(format!("agent-queue-edit-{edit_id}").into()),
                cx,
            );
        });
        pump(&runtime);
        window.run_until_parked();
        assert!(
            session_queue(&runtime, &handle, &session)
                .follow_up
                .iter()
                .any(|message| message.content == "edit me"),
            "editing is refused while the composer holds a draft"
        );
        assert_eq!(
            window.update(|_, cx| panel.read(cx).composer.read(cx).text(cx)),
            "draft in the composer"
        );
        composer.update_in(window, |composer, window, cx| {
            composer.set_value("", window, cx);
        });
        window.update(|window, cx| {
            panel.update(cx, |panel, cx| {
                panel.apply_queue_action(
                    QueueTarget::Runtime(edit_id.clone()),
                    QueueAction::Edit,
                    window,
                    cx,
                );
            });
        });
        wait_until(&runtime, window, "the edited message", |window| {
            window.update(|_, cx| {
                let panel = panel.read(cx);
                panel.composer.read(cx).text(cx) == "edit me"
                    && panel.queue.follow_up.is_empty()
                    && !panel.queue_busy
            })
        });
        window.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.answer(
                    approval,
                    ApprovalChoice::Decide(app::ApprovalDecision::Deny),
                    cx,
                );
            });
        });
        pump(&runtime);
        window.run_until_parked();
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn a_mention_message_queues_locally_and_sends_after_the_run(cx: &mut TestAppContext) {
        let (environment, directory) = panel_environment();
        let PanelEnvironment {
            runtime, harness, ..
        } = environment;
        let handle = harness.handle();
        let provider = patch_approval_provider();
        harness.install_text_provider(provider.clone());
        let (panel, window) = start_panel(cx, &handle);
        let approval = wait_for_patch_approval(&runtime, window, &panel, &directory);
        let session = window
            .update(|_, cx| panel.read(cx).session.clone())
            .expect("the running session");
        let mentions = super::draft_mentions(&[app::AgentMention {
            id: "00000000-0000-0000-0000-000000000001".to_owned(),
            label: "Storyboard".to_owned(),
            source: app::MentionSource::Template {
                id: "storyboard".to_owned(),
                template_kind: "drafting".to_owned(),
            },
            data_type: "NODE".to_owned(),
            value: serde_json::Value::Null,
        }]);
        window.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.send(
                    "mention while running".to_owned(),
                    mentions,
                    Some(test_selection()),
                    cx,
                );
            });
        });
        assert!(
            window.update(|_, cx| {
                let panel = panel.read(cx);
                panel.error.is_none()
                    && panel
                        .pending_prompts
                        .iter()
                        .any(|prompt| prompt.message.text.contains("mention while running"))
            }),
            "a message with a mention waits in the local queue"
        );
        assert!(
            session_queue(&runtime, &handle, &session)
                .follow_up
                .is_empty()
        );
        window.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.answer(
                    approval,
                    ApprovalChoice::Decide(app::ApprovalDecision::Deny),
                    cx,
                );
            });
        });
        wait_until(&runtime, window, "the local queued message", |_| {
            requests_contain(&provider, "mention while running")
        });
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn stop_then_send_queues_until_the_run_ends(cx: &mut TestAppContext) {
        let (environment, directory) = panel_environment();
        let PanelEnvironment {
            runtime, harness, ..
        } = environment;
        let handle = harness.handle();
        let provider = patch_approval_provider();
        harness.install_text_provider(provider.clone());
        let (panel, window) = start_panel(cx, &handle);
        let _approval = wait_for_patch_approval(&runtime, window, &panel, &directory);
        window.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.stop(cx);
                assert!(panel.stopping, "the panel stays in the stopping state");
                panel.send(
                    "queued after stop".to_owned(),
                    Vec::new(),
                    Some(test_selection()),
                    cx,
                );
                assert!(
                    panel.session_running,
                    "sending after Stop does not make the panel look idle"
                );
                assert!(panel.error.is_none());
            });
        });
        wait_until(
            &runtime,
            window,
            "the message queued after Stop",
            |window| {
                !window.update(|_, cx| panel.read(cx).stopping)
                    && requests_contain(&provider, "queued after stop")
            },
        );
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn two_quick_sends_before_the_session_is_ready_deliver_both(cx: &mut TestAppContext) {
        let (environment, _directory) = panel_environment();
        let PanelEnvironment {
            runtime,
            harness,
            provider,
        } = environment;
        let handle = harness.handle();
        let (panel, window) = start_panel(cx, &handle);
        let selection = test_selection();
        window.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.open_new_session(cx);
                panel.send(
                    "first draft".to_owned(),
                    Vec::new(),
                    Some(selection.clone()),
                    cx,
                );
                panel.send("second draft".to_owned(), Vec::new(), Some(selection), cx);
            });
        });
        wait_until(&runtime, window, "both agent requests", |_| {
            provider.recorded_requests().len() == 2
        });
        assert!(requests_contain(&provider, "first draft"));
        assert!(requests_contain(&provider, "second draft"));
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn a_send_during_a_project_switch_targets_the_new_project_session(cx: &mut TestAppContext) {
        let (environment, _directory) = panel_environment();
        let PanelEnvironment {
            runtime,
            harness,
            provider,
        } = environment;
        let handle = harness.handle();
        let project = create_project(&handle, &runtime, "Next Project");
        let next_directory = std::fs::canonicalize(project.path()).expect("next project path");
        let (panel, window) = start_panel(cx, &handle);
        wait_until(&runtime, window, "the initial session", |window| {
            window.update(|_, cx| panel.read(cx).session.is_some())
        });
        runtime
            .block_on(handle.open_semantic_project(ProjectLocation::new(next_directory.clone())))
            .expect("project switched");
        wait_until(&runtime, window, "the project switch", |window| {
            window.update(|_, cx| {
                panel
                    .read(cx)
                    .app_state
                    .read(cx)
                    .project()
                    .and_then(|project| std::fs::canonicalize(project.directory()).ok())
                    .as_deref()
                    == Some(next_directory.as_path())
            })
        });
        let selection = test_selection();
        window.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.send("after switch".to_owned(), Vec::new(), Some(selection), cx);
            });
        });
        wait_until(&runtime, window, "the switched request", |_| {
            provider.recorded_requests().len() == 1
        });
        assert!(requests_contain(&provider, "after switch"));
        let session = window.update(|_, cx| panel.read(cx).session.clone());
        let session = session.expect("the new project session");
        let (snapshot, _) = runtime
            .block_on(handle.subscribe_agent_session(&session))
            .expect("the session belongs to the new project");
        assert!(snapshot.messages.iter().any(|message| {
            message.role == app::SessionMessageRole::User
                && message.content.contains("after switch")
        }));
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn a_session_requested_before_the_panel_opens_becomes_current(cx: &mut TestAppContext) {
        let (environment, _directory) = panel_environment();
        let PanelEnvironment {
            runtime, harness, ..
        } = environment;
        let handle = harness.handle();
        let requested = runtime
            .block_on(handle.create_agent_session())
            .expect("requested session");
        let requested_file = requested.file().clone();
        let app_state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
        cx.update(|cx| {
            app_state.update(cx, |state, cx| {
                state.open_agent_session(requested_file.clone(), cx);
            });
        });
        let (panel, window) = start_panel_with_state(cx, &handle, app_state);
        wait_until(&runtime, window, "the requested session", |window| {
            window.update(|_, cx| {
                let panel = panel.read(cx);
                panel.session.is_some() && panel.current_file.as_ref() == Some(&requested_file)
            })
        });
        let session = window
            .update(|_, cx| panel.read(cx).session.clone())
            .expect("the requested session opened");
        assert_eq!(session.file(), &requested_file);
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn a_session_requested_while_a_panel_open_is_in_flight_becomes_current(
        cx: &mut TestAppContext,
    ) {
        let (environment, _directory) = panel_environment();
        let PanelEnvironment {
            runtime, harness, ..
        } = environment;
        let handle = harness.handle();
        let (panel, window) = start_panel(cx, &handle);
        let requested = runtime
            .block_on(handle.create_agent_session())
            .expect("requested session");
        let requested_file = requested.file().clone();
        let app_state = window.update(|_, cx| panel.read(cx).app_state.clone());
        window.update(|_, cx| {
            panel.update(cx, |panel, cx| panel.open_session(cx));
            app_state.update(cx, |state, cx| {
                state.open_agent_session(requested_file.clone(), cx);
            });
        });
        wait_until(&runtime, window, "the requested session", |window| {
            window.update(|_, cx| {
                let panel = panel.read(cx);
                !panel.opening
                    && panel.session.is_some()
                    && panel.current_file.as_ref() == Some(&requested_file)
            })
        });
        let session = window
            .update(|_, cx| panel.read(cx).session.clone())
            .expect("the requested session opened");
        assert_eq!(session.file(), &requested_file);
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn an_interrupted_migration_session_reopens_when_its_project_opens(cx: &mut TestAppContext) {
        let (environment, directory) = panel_environment();
        let PanelEnvironment {
            runtime, harness, ..
        } = environment;
        let handle = harness.handle();
        let migration = runtime
            .block_on(handle.create_agent_session())
            .expect("migration session");
        persist_session(&runtime, &handle, &migration);
        let migration_file = migration.file().clone();
        let recorded_file = migration_file.clone();
        runtime
            .block_on(handle.update_local_project_state(move |state| {
                state.set_migration(Some("/legacy/source"), Some(recorded_file.as_str()));
                Ok(())
            }))
            .expect("migration recorded");
        let (panel, window) = start_panel(cx, &handle);
        wait_until(
            &runtime,
            window,
            "the recorded migration session",
            |window| {
                window.update(|_, cx| {
                    let panel = panel.read(cx);
                    panel.session.is_some() && panel.current_file.as_ref() == Some(&migration_file)
                })
            },
        );
        let next = create_project(&handle, &runtime, "Next Project");
        let next_directory = std::fs::canonicalize(next.path()).expect("next project path");
        runtime
            .block_on(handle.open_semantic_project(ProjectLocation::new(next_directory)))
            .expect("next project opened");
        wait_until(
            &runtime,
            window,
            "a fresh session for the normal project",
            |window| {
                window.update(|_, cx| {
                    let panel = panel.read(cx);
                    panel.session.is_some()
                        && panel
                            .current_file
                            .as_ref()
                            .is_some_and(|file| file != &migration_file)
                })
            },
        );
        let migration_directory =
            std::fs::canonicalize(directory.path()).expect("migration project path");
        runtime
            .block_on(handle.open_semantic_project(ProjectLocation::new(migration_directory)))
            .expect("migration project reopened");
        wait_until(
            &runtime,
            window,
            "the recorded migration session reopened",
            |window| {
                window.update(|_, cx| {
                    let panel = panel.read(cx);
                    panel.session.is_some() && panel.current_file.as_ref() == Some(&migration_file)
                })
            },
        );
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn a_completed_migration_reopens_with_a_fresh_session(cx: &mut TestAppContext) {
        let (environment, directory) = panel_environment();
        let PanelEnvironment {
            runtime, harness, ..
        } = environment;
        let handle = harness.handle();
        let migration = runtime
            .block_on(handle.create_agent_session())
            .expect("migration session");
        persist_session(&runtime, &handle, &migration);
        let migration_file = migration.file().clone();
        let recorded_file = migration_file.clone();
        runtime
            .block_on(handle.update_local_project_state(move |state| {
                state.set_migration(Some("/legacy/source"), Some(recorded_file.as_str()));
                Ok(())
            }))
            .expect("migration recorded");
        let (panel, window) = start_panel(cx, &handle);
        wait_until(
            &runtime,
            window,
            "the recorded migration session",
            |window| {
                window.update(|_, cx| {
                    let panel = panel.read(cx);
                    panel.session.is_some() && panel.current_file.as_ref() == Some(&migration_file)
                })
            },
        );
        runtime
            .block_on(handle.update_local_project_state(|state| {
                state.set_migration(None, None);
                Ok(())
            }))
            .expect("migration session cleared");
        let next = create_project(&handle, &runtime, "Next Project");
        let next_directory = std::fs::canonicalize(next.path()).expect("next project path");
        runtime
            .block_on(handle.open_semantic_project(ProjectLocation::new(next_directory)))
            .expect("next project opened");
        wait_until(
            &runtime,
            window,
            "a fresh session for the normal project",
            |window| {
                window.update(|_, cx| {
                    let panel = panel.read(cx);
                    panel.session.is_some()
                        && panel
                            .current_file
                            .as_ref()
                            .is_some_and(|file| file != &migration_file)
                })
            },
        );
        let migration_directory =
            std::fs::canonicalize(directory.path()).expect("migration project path");
        runtime
            .block_on(
                handle.open_semantic_project(ProjectLocation::new(migration_directory.clone())),
            )
            .expect("migration project reopened");
        wait_until(
            &runtime,
            window,
            "a fresh session for the completed migration",
            |window| {
                window.update(|_, cx| {
                    let panel = panel.read(cx);
                    let active = panel
                        .app_state
                        .read(cx)
                        .project()
                        .and_then(|project| std::fs::canonicalize(project.directory()).ok());
                    active.as_deref() == Some(migration_directory.as_path())
                        && panel.session.is_some()
                        && panel
                            .current_file
                            .as_ref()
                            .is_some_and(|file| file != &migration_file)
                })
            },
        );
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn a_draft_waiting_for_its_session_survives_a_project_switch(cx: &mut TestAppContext) {
        let (environment, directory) = panel_environment();
        let PanelEnvironment {
            runtime,
            harness,
            provider,
        } = environment;
        let handle = harness.handle();
        let _project = create_project(&handle, &runtime, "Next Project");
        let previous_directory =
            std::fs::canonicalize(directory.path()).expect("previous project path");
        let (panel, window) = start_panel(cx, &handle);
        window.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.send(
                    "draft from the first project".to_owned(),
                    Vec::new(),
                    Some(test_selection()),
                    cx,
                );
            });
        });
        runtime
            .block_on(handle.open_semantic_project(ProjectLocation::new(previous_directory)))
            .expect("project switched");
        wait_until(&runtime, window, "the returned draft", |window| {
            window.update(|_, cx| {
                panel.read(cx).composer.read(cx).text(cx) == "draft from the first project"
            })
        });
        assert!(provider.recorded_requests().is_empty());
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn a_message_the_app_refuses_returns_to_the_composer(cx: &mut TestAppContext) {
        let (environment, _directory) = panel_environment();
        let PanelEnvironment {
            runtime,
            harness,
            provider,
        } = environment;
        let handle = harness.handle();
        let (panel, window) = start_panel(cx, &handle);
        wait_until(&runtime, window, "the initial session", |window| {
            window.update(|_, cx| panel.read(cx).session.is_some())
        });
        let mention = crate::agent::composer::PendingMention {
            key: "asset:imports/missing.png".to_owned(),
            label: "missing.png".to_owned(),
            reference: Some(app::MentionCandidateRef::AssetFile {
                path: app::AssetPath::parse("imports/missing.png").expect("asset path"),
            }),
            template_kind: None,
            default_source: None,
            restored: None,
        };
        window.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.send(
                    "needs a missing asset".to_owned(),
                    vec![mention],
                    Some(test_selection()),
                    cx,
                );
            });
        });
        wait_until(&runtime, window, "the refused draft", |window| {
            window.update(|_, cx| {
                panel.read(cx).composer.read(cx).text(cx) == "needs a missing asset"
            })
        });
        assert!(window.update(|_, cx| panel.read(cx).error.is_some()));
        assert!(window.update(|_, cx| panel.read(cx).last_message.is_none()));
        assert!(provider.recorded_requests().is_empty());
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn a_streamed_tool_row_appears_without_reopening_the_panel(cx: &mut TestAppContext) {
        let _locale = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let (environment, _directory) = panel_environment();
        let PanelEnvironment {
            runtime, harness, ..
        } = environment;
        let handle = harness.handle();
        let (panel, window) = start_panel(cx, &handle);
        wait_until(&runtime, window, "the initial session", |window| {
            window.update(|_, cx| {
                panel.read(cx).session.is_some()
                    && !panel.read(cx).transcript.read(cx).rows().is_empty()
            })
        });
        let session_file = window
            .update(|_, cx| {
                panel
                    .read(cx)
                    .session
                    .as_ref()
                    .map(|session| session.file().clone())
            })
            .expect("the initial session file");
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            panel.update(cx, |panel, cx| {
                panel.transcript.update(cx, |model, cx| {
                    model.push_stream_event(
                        app::AgentEvent::Tool {
                            block_id: "call-1".to_owned(),
                            call: app::ToolCallView {
                                id: "call-1".to_owned(),
                                name: "read_skill".to_owned(),
                                arguments: serde_json::json!({"names": ["workflow"]}),
                                status: app::ToolStatus::Success,
                                result: Some(
                                    "{\"skills\":[{\"name\":\"workflow\",\"location\":\"builtin\",\"content\":\"# Workflow\"}],\"missing\":[]}"
                                        .to_owned(),
                                ),
                                question: None,
                            },
                        },
                        cx,
                    );
                });
            });
            window.draw(cx).clear(cx);
        });
        window.run_until_parked();
        window.update(|_, cx| {
            let panel = panel.read(cx);
            let rows = panel.transcript.read(cx).rows();
            assert!(
                matches!(rows.last(), Some(TranscriptRow::ToolCall { .. })),
                "the streamed tool row was not appended to the live transcript"
            );
            assert!(
                !rows.iter().any(|row| matches!(row, TranscriptRow::Welcome)),
                "the welcome row stayed above the first live tool row"
            );
            assert_eq!(
                panel.session.as_ref().map(|session| session.file()),
                Some(&session_file),
                "the tool row appeared without reopening the session"
            );
        });
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[test]
    fn assistant_copy_joins_only_the_requested_reply() {
        let chunk = |id: &str, index, source: &str| super::TranscriptRow::AssistantChunk {
            entry_id: id.to_owned().into(),
            chunk_ix: index,
            display: Arc::from("display"),
            text_view: None,
            source: source.to_owned().into(),
            sealed: true,
            entered_at: None,
        };
        let rows = [
            chunk("other", 0, "unrelated"),
            chunk("reply", 0, "@{name}\n"),
            super::TranscriptRow::Welcome,
            chunk("reply", 1, "正文"),
        ];
        assert_eq!(
            super::assistant_copy_payload(&rows, &"reply".into()),
            "@{name}\n正文"
        );
    }

    #[test]
    fn user_messages_fork_before_and_assistant_replies_through() {
        let user = super::TranscriptRow::UserMessage {
            entry_id: SharedString::from("user-1"),
            view: app::UserMessageView {
                id: "user-1".to_owned(),
                queue_id: None,
                content: "hello".to_owned(),
                attachments: Vec::new(),
                mentions: Vec::new(),
                delivery: None,
                automation: None,
                rewritten_by: Vec::new(),
                original: None,
            },
            steered: false,
            from_automation: false,
        };
        let assistant = super::TranscriptRow::AssistantChunk {
            entry_id: SharedString::from("assistant-1"),
            chunk_ix: 0,
            display: Arc::from("reply"),
            text_view: None,
            source: SharedString::from("reply"),
            sealed: true,
            entered_at: None,
        };
        assert!(matches!(
            super::fork_point_for(&user),
            Some(app::ForkPoint::Before)
        ));
        assert!(matches!(
            super::fork_point_for(&assistant),
            Some(app::ForkPoint::Through)
        ));
    }

    #[test]
    fn forked_mentions_become_removable_composer_chips() {
        let mentions = super::draft_mentions(&[app::AgentMention {
            id: "linxiao".to_owned(),
            label: "林霄".to_owned(),
            source: app::MentionSource::Asset {
                path: "imports/linxiao.png".to_owned(),
            },
            data_type: "IMAGE".to_owned(),
            value: serde_json::Value::Null,
        }]);
        assert_eq!(mentions.len(), 1);
        assert_eq!(mentions[0].key, "linxiao");
        assert_eq!(mentions[0].label, "林霄");
        assert!(mentions[0].reference.is_none());
        assert_eq!(
            mentions[0]
                .restored
                .as_ref()
                .map(|mention| mention.id.as_str()),
            Some("linxiao")
        );
    }

    #[test]
    fn header_title_distinguishes_new_loading_existing_untitled_and_titled_conversations() {
        let english = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        assert_eq!(
            header_title(None, false, false, false),
            Some(SharedString::from("New chat"))
        );
        assert_eq!(
            header_title(Some(&SharedString::from("  ")), false, false, false),
            Some(SharedString::from("New chat"))
        );
        assert_eq!(header_title(None, false, false, true), None);
        assert_eq!(
            header_title(None, false, true, false),
            Some(SharedString::from("Untitled conversation"))
        );
        assert_eq!(
            header_title(None, true, false, false),
            Some(SharedString::from("Untitled conversation"))
        );
        let name = SharedString::from("雨夜推门分镜");
        assert_eq!(
            header_title(Some(&name), false, false, false),
            Some(name.clone())
        );
        assert_eq!(
            header_title(Some(&name), false, true, false),
            Some(name.clone())
        );
        assert_eq!(header_title(Some(&name), false, false, true), None);
        drop(english);
        let chinese = crate::i18n::scope_locale(crate::i18n::LocalePreference::ZhCn, None);
        assert_eq!(
            header_title(None, false, false, false),
            Some(SharedString::from("新对话"))
        );
        assert_eq!(
            header_title(None, false, true, false),
            Some(SharedString::from("未命名对话"))
        );
        drop(chinese);
    }

    #[test]
    fn empty_state_suggestions_show_a_trailing_affordance() {
        assert!(suggestion_affordance() == concept(Concept::Expand));
    }

    #[gpui_kit::test]
    fn empty_conversation_suggestions_insert_into_the_composer(cx: &mut TestAppContext) {
        let _locale = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let (environment, _directory) = panel_environment();
        let PanelEnvironment {
            runtime,
            harness,
            provider,
        } = environment;
        let handle = harness.handle();
        let (panel, window) = start_panel(cx, &handle);
        wait_for_current_session(&runtime, window, &panel);
        wait_until(&runtime, window, "the empty conversation", |window| {
            window.update(|_, cx| {
                matches!(panel.read(cx).transcript.read(cx).rows(), [TranscriptRow::Welcome])
            })
        });
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        let (card, frame) = window.update(|window, _| {
            (
                window.find("agent-welcome-card").bounds(),
                window.find("agent-composer-frame").bounds(),
            )
        });
        assert!(
            (card.left() - frame.left()).abs() <= px(1.)
                && (card.right() - frame.right()).abs() <= px(1.),
            "the welcome card shares the composer frame's outside edges: {card:?} vs {frame:?}"
        );
        window.update(|window, cx| {
            window.click("agent-suggestion-agent.empty.suggestion.script", cx);
        });
        let text = window.update(|_, cx| panel.read(cx).composer.read(cx).text(cx));
        assert!(
            text.contains("Draft the first shot of this scene"),
            "the suggestion fills the composer: {text:?}"
        );
        assert!(
            provider.recorded_requests().is_empty(),
            "inserting a suggestion must not send the message"
        );
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn limited_and_result_unknown_outcomes_surface_visible_panel_errors(cx: &mut TestAppContext) {
        let _locale = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let (environment, _directory) = panel_environment();
        let PanelEnvironment {
            runtime, harness, ..
        } = environment;
        let handle = harness.handle();
        let (panel, window) = start_panel(cx, &handle);
        wait_until(&runtime, window, "the initial session", |window| {
            window.update(|_, cx| panel.read(cx).session.is_some())
        });
        let cases = [
            (
                app::RunOutcome::Limited(app::AgentError::TurnLimitReached),
                "agent.turn_limit_reached",
                StatusTone::Warning,
            ),
            (
                app::RunOutcome::Limited(app::AgentError::ToolLoopDetected),
                "agent.tool_loop_detected",
                StatusTone::Warning,
            ),
            (
                app::RunOutcome::ResultUnknown(app::AgentError::ToolResultUnknown(
                    "interrupted".to_owned(),
                )),
                "agent.tool_result_unknown",
                StatusTone::Warning,
            ),
            (
                app::RunOutcome::Limited(app::AgentError::ContextOverflow),
                "agent.context_overflow",
                StatusTone::Danger,
            ),
        ];
        for (outcome, expected_code, expected_tone) in cases {
            window.update(|_, cx| {
                panel.update(cx, |panel, cx| {
                    panel.finish_run(outcome, cx);
                    let chat_error = panel
                        .error
                        .as_ref()
                        .expect("terminal non-completed outcome must surface a panel error");
                    assert_eq!(chat_error.error.code().as_str(), expected_code);
                    assert_eq!(error_tone(&chat_error.error), expected_tone);
                    assert!(panel.render_error(cx).is_some());
                });
            });
        }
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[test]
    fn image_option_grid_falls_back_to_one_column_when_narrow() {
        assert_eq!(option_grid_columns(None, true), 1);
        assert_eq!(option_grid_columns(None, false), 2);
        assert_eq!(
            option_grid_columns(Some(px(QUESTION_GRID_MIN_WIDTH)), false),
            2
        );
        assert_eq!(
            option_grid_columns(Some(px(QUESTION_GRID_MIN_WIDTH - 1.)), false),
            1
        );
    }

    #[test]
    fn question_draft_builds_option_and_free_text_answers() {
        let request = app::QuestionRequest::new(
            app::RunId::new(),
            app::SessionHandle::for_snapshot(),
            "Review",
            "Proceed?",
        )
        .with_fields(vec![
            app::QuestionField {
                field: "decision".to_owned(),
                title: "Decision".to_owned(),
                field_type: "radio".to_owned(),
                options: vec![
                    app::QuestionOption::new("approve", ""),
                    app::QuestionOption::new("reject", ""),
                ],
                required: true,
                prompt: None,
                allow_custom: false,
                placeholder: None,
            },
            app::QuestionField {
                field: "feedback".to_owned(),
                title: "Feedback".to_owned(),
                field_type: "textarea".to_owned(),
                options: Vec::new(),
                required: false,
                prompt: None,
                allow_custom: false,
                placeholder: None,
            },
        ]);
        let mut draft = QuestionDraft::default();
        let mut texts = std::collections::HashMap::new();
        assert!(
            draft.answer(&request, &texts).is_err(),
            "a required option cannot be omitted"
        );
        draft.select(&request.fields[0], "approve");
        texts.insert("feedback".to_owned(), "Keep the cyan robe".to_owned());
        let answer = draft.answer(&request, &texts).expect("valid answer");
        assert_eq!(answer.values["decision"], serde_json::json!("approve"));
        assert_eq!(
            answer.values["feedback"],
            serde_json::json!("Keep the cyan robe")
        );
    }

    #[test]
    fn question_draft_builds_multi_switch_number_and_optional_answers() {
        let request = app::QuestionRequest::new(
            app::RunId::new(),
            app::SessionHandle::for_snapshot(),
            "Details",
            "Fill the details",
        )
        .with_fields(vec![
            app::QuestionField {
                field: "tags".to_owned(),
                title: "Tags".to_owned(),
                field_type: "checkbox".to_owned(),
                options: vec![
                    app::QuestionOption::new("a", "a"),
                    app::QuestionOption::new("b", "b"),
                ],
                required: true,
                prompt: None,
                allow_custom: false,
                placeholder: None,
            },
            app::QuestionField {
                field: "notify".to_owned(),
                title: "Notify".to_owned(),
                field_type: "switch".to_owned(),
                options: Vec::new(),
                required: false,
                prompt: None,
                allow_custom: false,
                placeholder: None,
            },
            app::QuestionField {
                field: "count".to_owned(),
                title: "Count".to_owned(),
                field_type: "inputNumber".to_owned(),
                options: Vec::new(),
                required: true,
                prompt: None,
                allow_custom: false,
                placeholder: None,
            },
            app::QuestionField {
                field: "note".to_owned(),
                title: "Note".to_owned(),
                field_type: "input".to_owned(),
                options: Vec::new(),
                required: false,
                prompt: None,
                allow_custom: false,
                placeholder: None,
            },
        ]);
        let mut draft = QuestionDraft::default();
        draft.select(&request.fields[0], "a");
        draft.select(&request.fields[0], "b");
        draft.select(&request.fields[0], "a");
        draft.set_switch("notify", true);
        let mut texts = std::collections::HashMap::new();
        texts.insert("count".to_owned(), "3".to_owned());
        let answer = draft.answer(&request, &texts).expect("valid details");
        assert_eq!(answer.values["tags"], serde_json::json!(["b"]));
        assert_eq!(answer.values["notify"], serde_json::json!(true));
        assert_eq!(answer.values["count"].as_f64(), Some(3.0));
        assert!(!answer.values.contains_key("note"));
        texts.insert("count".to_owned(), "three".to_owned());
        assert!(draft.answer(&request, &texts).is_err());
    }

    #[test]
    fn question_draft_builds_custom_note_confirm_and_multi_answers() {
        let request = app::QuestionRequest::new(
            app::RunId::new(),
            app::SessionHandle::for_snapshot(),
            "Structured",
            "Choose the look",
        )
        .with_fields(vec![
            app::QuestionField {
                field: "look".to_owned(),
                title: "Look".to_owned(),
                field_type: "radio".to_owned(),
                options: vec![
                    app::QuestionOption::new("rain_coat", "Rain coat"),
                    app::QuestionOption::new("robe", "Robe"),
                ],
                required: true,
                prompt: Some("Which look?".to_owned()),
                allow_custom: true,
                placeholder: None,
            },
            app::QuestionField {
                field: "details".to_owned(),
                title: "Details".to_owned(),
                field_type: "checkbox".to_owned(),
                options: vec![
                    app::QuestionOption::new("lantern", "Lantern"),
                    app::QuestionOption::new("puddles", "Puddles"),
                ],
                required: false,
                prompt: Some("Which details?".to_owned()),
                allow_custom: true,
                placeholder: None,
            },
            app::QuestionField {
                field: "confirm".to_owned(),
                title: "Confirm".to_owned(),
                field_type: "confirm".to_owned(),
                options: vec![
                    app::QuestionOption::new("yes", ""),
                    app::QuestionOption::new("no", ""),
                ],
                required: false,
                prompt: Some("Proceed?".to_owned()),
                allow_custom: false,
                placeholder: None,
            },
        ]);
        let mut texts = std::collections::HashMap::new();
        texts.insert("look.custom".to_owned(), "Silk hood".to_owned());
        texts.insert("look.note".to_owned(), "  Keep the collar  ".to_owned());
        texts.insert("details.custom".to_owned(), "Fog".to_owned());
        texts.insert("confirm.note".to_owned(), String::new());
        let draft = QuestionDraft::default();
        let answer = draft.answer(&request, &texts).expect("custom answer");
        assert!(!answer.values.contains_key("look"));
        assert_eq!(answer.values["look.custom"], serde_json::json!("Silk hood"));
        assert_eq!(answer.values["look.note"], serde_json::json!("Keep the collar"));
        assert_eq!(answer.values["details.custom"], serde_json::json!("Fog"));
        assert!(!answer.values.contains_key("confirm"));
        assert!(!answer.values.contains_key("confirm.note"));

        let empty_texts = std::collections::HashMap::new();
        let mut draft = QuestionDraft::default();
        assert!(draft.answer(&request, &empty_texts).is_err());
        draft.activate_custom(&request.fields[0]);
        assert!(draft.answer(&request, &empty_texts).is_err());
        draft.select(&request.fields[0], "robe");
        let answer = draft.answer(&request, &empty_texts).expect("regular answer");
        assert_eq!(answer.values["look"], serde_json::json!("robe"));
        assert!(!answer.values.contains_key("look.custom"));
        assert!(draft.custom_selected.is_empty());

        let mut multi_texts = std::collections::HashMap::new();
        multi_texts.insert("details.custom".to_owned(), "Fog".to_owned());
        draft.select(&request.fields[1], "lantern");
        draft.activate_custom(&request.fields[1]);
        let answer = draft.answer(&request, &multi_texts).expect("multi answer");
        assert_eq!(answer.values["details"], serde_json::json!(["lantern"]));
        assert_eq!(answer.values["details.custom"], serde_json::json!("Fog"));

        draft.select(&request.fields[2], "yes");
        let answer = draft.answer(&request, &multi_texts).expect("confirm answer");
        assert_eq!(answer.values["confirm"], serde_json::json!("yes"));
    }

    #[test]
    fn question_draft_builds_free_text_and_skip_answers() {
        let request = app::QuestionRequest::new(
            app::RunId::new(),
            app::SessionHandle::for_snapshot(),
            "Input",
            "Describe the scene",
        );
        let mut texts = std::collections::HashMap::new();
        let draft = QuestionDraft::default();
        assert!(draft.answer(&request, &texts).is_err());
        texts.insert(
            QUESTION_FREE_TEXT_FIELD.to_owned(),
            "  Rain on the inn door  ".to_owned(),
        );
        let answer = draft.answer(&request, &texts).expect("free text answer");
        assert_eq!(
            answer.values[QUESTION_FREE_TEXT_FIELD],
            serde_json::json!("Rain on the inn door")
        );
    }

    #[test]
    fn question_answers_restore_the_card_after_errors_and_mark_expiry() {
        let mut answers = QuestionAnswers::default();
        let id = app::QuestionId::from_host("question");
        assert!(answers.begin(&id));
        assert!(!answers.begin(&id));
        let error = answers
            .finish(
                &id,
                Err(app::AppError::new(app::ErrorCode::from_static(
                    "agent.question_invalid",
                ))),
            )
            .expect("a non-expiry error is reported");
        assert_eq!(error.code().as_str(), "agent.question_invalid");
        assert!(!answers.answered(&id));
        assert!(!answers.expired(&id));

        assert!(answers.begin(&id));
        assert!(
            answers
                .finish(
                    &id,
                    Err(app::AppError::new(app::ErrorCode::from_static(
                        "app.request_expired",
                    ))),
                )
                .is_none()
        );
        assert!(!answers.answered(&id));
        assert!(answers.expired(&id));
        assert!(!answers.begin(&id));
    }

    #[gpui_kit::test]
    fn question_card_number_keys_select_options(cx: &mut TestAppContext) {
        let _locale = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let (environment, _directory) = panel_environment();
        let PanelEnvironment {
            runtime, harness, ..
        } = environment;
        let handle = harness.handle();
        let (panel, window) = start_panel(cx, &handle);
        wait_for_current_session(&runtime, window, &panel);
        window.update(|window, cx| {
            panel.update(cx, |panel, cx| {
                panel.snapshot_seed_structured_question(window, cx);
            });
        });
        let question_id = app::QuestionId::from_host("snapshot-question-1");
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            let focus = panel
                .read(cx)
                .question_focuses
                .get(&question_id)
                .cloned()
                .expect("question focus handle");
            window.focus(&focus, cx);
            window.press("2", cx);
        });
        let draft = window.update(|_, cx| {
            panel
                .read(cx)
                .question_drafts
                .get(&question_id)
                .cloned()
                .expect("question draft")
        });
        assert_eq!(draft.values.get("look"), Some(&serde_json::json!("cyan_robe")));
        assert_eq!(draft.focused_option, Some(1));
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn question_card_keeps_first_option_clear_of_pinned_actions_with_a_stable_scrollbar_gutter(
        cx: &mut TestAppContext,
    ) {
        let _locale = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let (environment, _directory) = panel_environment();
        let PanelEnvironment {
            runtime, harness, ..
        } = environment;
        let handle = harness.handle();
        let (panel, window) = start_panel(cx, &handle);
        window.update(|_, cx| {
            let mut preference = ThemePreference::default();
            preference.style = StyleTheme::Tactile;
            theme::install(
                ThemeRegistry::with_builtins().resolve(&preference, None),
                cx,
            );
        });
        window.simulate_resize(size(px(312.), px(594.)));
        window.update(|window, cx| {
            panel.update(cx, |panel, cx| {
                panel.snapshot_seed_structured_question(window, cx);
            });
        });
        let question_id = app::QuestionId::from_host("snapshot-question-1");
        let settle = |window: &mut VisualTestContext| {
            for _ in 0..6 {
                window.update(|window, cx| {
                    window.draw(cx).clear(cx);
                });
                window.run_until_parked();
            }
        };
        settle(window);
        let first_option_is_visible = |window: &mut VisualTestContext| {
            window.update(|_, cx| {
                let draft = &panel.read(cx).question_drafts[&question_id];
                let options = draft.option_bounds.borrow();
                options
                    .get("look")
                    .and_then(|entries| entries.first().copied().flatten())
                    .is_some_and(|option| {
                        option.bottom() < draft.scroll.bounds().bottom() - px(2.)
                    })
            })
        };
        let mut panel_height = px(594.);
        while !first_option_is_visible(window) && panel_height < px(794.) {
            panel_height += px(20.);
            window.simulate_resize(size(px(312.), panel_height));
            settle(window);
        }
        let (option, viewport, max_offset, gutter) = window.update(|_, cx| {
            let draft = panel
                .read(cx)
                .question_drafts
                .get(&question_id)
                .cloned()
                .expect("question draft");
            let option = draft
                .option_bounds
                .borrow()
                .get("look")
                .and_then(|entries| entries.first().copied().flatten())
                .expect("first option bounds");
            (
                option,
                draft.scroll.bounds(),
                draft.scroll.max_offset(),
                cx.global::<AppTheme>().style.space.field_label_gap,
            )
        });
        let primary = window.update(|window, _| {
            window
                .find("agent-question-next-snapshot-question-1")
                .bounds()
        });
        assert!(
            max_offset.y > px(0.),
            "the narrow question body overflows and keeps its resting scrollbar"
        );
        assert!(
            option.right() <= viewport.right() - gutter,
            "the scrollbar gutter stays clear of the first option: {option:?} inside {viewport:?}"
        );
        assert!(
            option.bottom() < viewport.bottom() - px(2.),
            "the first option's full border clears the pinned actions: {option:?} inside {viewport:?}"
        );
        assert!(
            primary.top() >= viewport.bottom(),
            "the pinned action row stays below the scroll viewport: {primary:?} vs {viewport:?}"
        );
        assert!(
            (option.right() - (viewport.right() - gutter)).abs() <= px(0.5),
            "the reserved gutter sits beside the first option: {option:?} inside {viewport:?}"
        );
        let overflowing_option_width = option.size.width;

        window.simulate_resize(size(px(312.), px(1600.)));
        settle(window);
        let (option, viewport, max_offset) = window.update(|_, cx| {
            let draft = panel
                .read(cx)
                .question_drafts
                .get(&question_id)
                .cloned()
                .expect("question draft");
            let option = draft
                .option_bounds
                .borrow()
                .get("look")
                .and_then(|entries| entries.first().copied().flatten())
                .expect("first option bounds");
            (option, draft.scroll.bounds(), draft.scroll.max_offset())
        });
        assert!(
            max_offset.y == px(0.),
            "a fitting question body needs no scrolling: {max_offset:?} inside {viewport:?}"
        );
        assert!(
            (option.size.width - overflowing_option_width).abs() <= px(0.5),
            "the content width stays stable between overflowing and fitting bodies: {option:?} vs {overflowing_option_width:?}"
        );
        assert!(
            (option.right() - (viewport.right() - gutter)).abs() <= px(0.5),
            "the scrollbar gutter stays reserved beside the fitting content: {option:?} inside {viewport:?}"
        );
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn message_actions_render_as_icon_only_buttons(cx: &mut TestAppContext) {
        let _locale = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let (environment, _directory) = panel_environment();
        let PanelEnvironment {
            runtime, harness, ..
        } = environment;
        let handle = harness.handle();
        let (panel, window) = start_panel(cx, &handle);
        wait_for_current_session(&runtime, window, &panel);
        window.update(|window, cx| {
            panel.update(cx, |panel, cx| {
                panel.snapshot_seed_conversation(window, cx);
            });
        });
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        window.update(|window, _| {
            let copy_id = ElementId::named_usize(SharedString::from("snapshot-assistant-1"), 0);
            let copy = window.find(copy_id);
            assert_eq!(copy.label(), Some("Copy"));
            assert!(copy.bounds().size.width <= copy.bounds().size.height + px(1.));
            let fork = window.find("agent-fork-snapshot-assistant-1");
            assert_eq!(fork.label(), Some("Fork from here"));
            assert!(fork.bounds().size.width <= fork.bounds().size.height + px(1.));
        });
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn queue_tray_collapses_expands_and_clears_local_prompts(cx: &mut TestAppContext) {
        let (environment, _directory) = panel_environment();
        let PanelEnvironment {
            runtime, harness, ..
        } = environment;
        let handle = harness.handle();
        let (panel, window) = start_panel(cx, &handle);
        wait_for_current_session(&runtime, window, &panel);
        window.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.enqueue_local(super::LastMessage {
                    text: "first queued".to_owned(),
                    mentions: Vec::new(),
                    selection: None,
                });
                panel.enqueue_local(super::LastMessage {
                    text: "second queued".to_owned(),
                    mentions: Vec::new(),
                    selection: None,
                });
                cx.notify();
            });
        });
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        window.update(|window, cx| {
            assert!(window.try_find("agent-queue-toggle").is_some());
            assert!(window.try_find("agent-queue-clear").is_some());
            assert!(window.try_find("agent-queue-row-local-1").is_some());
            assert!(window.try_find("agent-queue-row-local-2").is_some());
            window.click("agent-queue-toggle", cx);
        });
        assert!(window.update(|_, cx| panel.read(cx).queue_collapsed));
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        window.update(|window, cx| {
            assert!(window.try_find("agent-queue-row-local-1").is_none());
            assert!(window.try_find("agent-queue-clear").is_some());
            window.click("agent-queue-toggle", cx);
        });
        assert!(!window.update(|_, cx| panel.read(cx).queue_collapsed));
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        window.update(|window, cx| {
            window.click("agent-queue-clear", cx);
        });
        assert!(window.update(|_, cx| panel.read(cx).pending_prompts.is_empty()));
        assert!(!window.update(|_, cx| panel.read(cx).queue_collapsed));
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        window.update(|window, _| {
            assert!(window.try_find("agent-queue-toggle").is_none());
            assert!(window.try_find("agent-queue-row-local-1").is_none());
        });
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn clearing_the_queue_removes_runtime_follow_ups_without_stopping_the_run(
        cx: &mut TestAppContext,
    ) {
        let (environment, directory) = panel_environment();
        let PanelEnvironment {
            runtime, harness, ..
        } = environment;
        let handle = harness.handle();
        harness.install_text_provider(patch_approval_provider());
        let (panel, window) = start_panel(cx, &handle);
        let approval = wait_for_patch_approval(&runtime, window, &panel, &directory);
        let session = window
            .update(|_, cx| panel.read(cx).session.clone())
            .expect("the running session");
        window.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.send(
                    "clear me first".to_owned(),
                    Vec::new(),
                    Some(test_selection()),
                    cx,
                );
                panel.send(
                    "clear me second".to_owned(),
                    Vec::new(),
                    Some(test_selection()),
                    cx,
                );
            });
        });
        wait_until(&runtime, window, "the queued messages", |window| {
            window.update(|_, cx| panel.read(cx).queue.follow_up.len() == 2)
        });
        window.update(|window, cx| {
            panel.update(cx, |panel, cx| panel.clear_queue(window, cx));
        });
        wait_until(&runtime, window, "the cleared queue", |window| {
            window.update(|_, cx| {
                let panel = panel.read(cx);
                !panel.queue_busy && panel.queue.follow_up.is_empty()
            })
        });
        assert!(
            window.update(|_, cx| {
                let panel = panel.read(cx);
                panel.session_running && !panel.approvals.is_empty()
            }),
            "clearing the queue does not stop the active run"
        );
        assert!(
            session_queue(&runtime, &handle, &session)
                .follow_up
                .is_empty()
        );
        window.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.answer(
                    approval,
                    ApprovalChoice::Decide(app::ApprovalDecision::Deny),
                    cx,
                );
            });
        });
        pump(&runtime);
        window.run_until_parked();
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn assistant_reference_chips_refresh_when_snapshot_and_canvas_change(
        cx: &mut TestAppContext,
    ) {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let (environment, _directory) = panel_environment();
        let PanelEnvironment {
            runtime, harness, ..
        } = environment;
        let handle = harness.handle();
        let (panel, window) = start_panel(cx, &handle);
        wait_for_current_session(&runtime, window, &panel);
        let app_state = window.update(|_, cx| panel.read(cx).app_state.clone());
        let initial_version = window.update(|_, cx| app_state.read(cx).semantic_snapshot_version());
        window.update(|_, cx| {
            let semantic = app_state.read(cx).semantic_snapshot().cloned();
            let transcript = panel.read(cx).transcript.clone();
            transcript.update(cx, |model, cx| {
                model.set_semantic_snapshot(semantic, cx);
                model.snapshot_show_references("Check the poster", "See @{poster}", cx);
            });
        });
        let chip_id = ElementId::Name("agent-reference-snapshot-assistant-1-poster".into());
        window.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(
                window.find(chip_id.clone()).label(),
                Some("Invalid reference poster")
            );
        });
        let poster_path =
            app::WorkspacePath::parse("canvases/scene01/nodes/poster.xml").expect("poster path");
        runtime
            .block_on(handle.write_project_file(
                &poster_path,
                r#"<image-gen id="poster" name="雨夜海报">
  <params provider="studio" model="image-preview" />
  <prompt>雨夜海报</prompt>
</image-gen>
"#,
                None,
            ))
            .expect("poster written");
        runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        wait_until(
            &runtime,
            window,
            "the updated reference snapshot",
            |window| {
                window.update(|_, cx| {
                    let version = app_state.read(cx).semantic_snapshot_version();
                    let transcript = panel.read(cx).transcript.read(cx);
                    version != initial_version
                        && transcript.semantic_snapshot_version() == version
                        && transcript
                            .reference_canvas_candidates("snapshot-assistant-1")
                            .is_some_and(|all| {
                                all.first().is_some_and(|candidates| !candidates.is_empty())
                            })
                })
            },
        );
        let cached = window.update(|_, cx| {
            panel
                .read(cx)
                .transcript
                .read(cx)
                .reference_canvas_candidates("snapshot-assistant-1")
                .and_then(|all| all.first())
                .map(|candidates| {
                    candidates
                        .iter()
                        .map(|id| id.as_str().to_owned())
                        .collect::<Vec<_>>()
                })
        });
        assert_eq!(cached, Some(vec!["scene01".to_owned()]));
        window.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(
                window.find(chip_id.clone()).label(),
                Some("scene01 / Generation 雨夜海报")
            );
        });
        let canvas_path =
            app::WorkspacePath::parse("canvases/scene01/canvas.json").expect("canvas path");
        window.update(|_, cx| {
            app_state.update(cx, |state, cx| {
                state.set_active_canvas(Some(canvas_path), cx);
            });
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find(chip_id).label(), Some("Generation 雨夜海报"));
        });
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[test]
    fn plugin_drop_warning_copy_distinguishes_failed_from_length_limit() {
        let _english = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let failed = app::PluginPromptDropView {
            plugin_id: "example.assistant".to_owned(),
            plugin_name: "Prompt Kit".to_owned(),
            reason: "failed".to_owned(),
        };
        let budget = app::PluginPromptDropView {
            plugin_id: "example.assistant".to_owned(),
            plugin_name: "Prompt Kit".to_owned(),
            reason: "plugin_limit".to_owned(),
        };
        assert_eq!(
            super::plugin_drop_message(&failed),
            "Prompt Kit's system prompt content could not be produced and was not applied"
        );
        assert_eq!(
            super::plugin_drop_message(&budget),
            "Prompt Kit's system prompt content was not applied because it exceeded the length limit"
        );
        drop(_english);
        let _chinese = crate::i18n::scope_locale(crate::i18n::LocalePreference::ZhCn, None);
        assert_eq!(
            super::plugin_drop_message(&failed),
            "Prompt Kit 的系统提示内容未能生成，本次未生效"
        );
        assert_eq!(
            super::plugin_drop_message(&budget),
            "Prompt Kit 的系统提示内容因超出长度上限未生效"
        );
    }

    #[gpui_kit::test]
    fn cancelling_plugin_processing_restores_the_draft_and_cancels_the_request(
        cx: &mut TestAppContext,
    ) {
        let (environment, _directory) = panel_environment();
        let PanelEnvironment {
            runtime, harness, ..
        } = environment;
        let handle = harness.handle();
        let (panel, window) = start_panel(cx, &handle);
        wait_for_current_session(&runtime, window, &panel);
        let cancel = app::CancellationToken::new();
        let panel_cancel = cancel.clone();
        window.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.pending_send_serial = Some(42);
                panel.pending_send_cancel = Some(panel_cancel);
                panel.last_message = Some(super::LastMessage {
                    text: "draft awaiting plugins".to_owned(),
                    mentions: Vec::new(),
                    selection: Some(test_selection()),
                });
                panel.session_running = true;
                panel.composer.update(cx, |composer, cx| {
                    composer.set_running(true, cx);
                    composer.set_plugin_processing(true, cx);
                });
            });
        });
        window.update(|window, cx| {
            panel.update(cx, |panel, cx| panel.cancel_pending_send(window, cx));
        });
        assert!(cancel.is_cancelled());
        window.update(|_, cx| {
            let panel = panel.read(cx);
            assert_eq!(
                panel.composer.read(cx).text(cx),
                "draft awaiting plugins"
            );
            assert!(!panel.session_running);
            assert!(panel.pending_send_serial.is_none());
            assert!(panel.pending_send_cancel.is_none());
            assert!(panel.last_message.is_none());
        });
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn plugin_rejected_send_restores_the_draft_and_shows_plugin_reason(
        cx: &mut TestAppContext,
    ) {
        let _english = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let (environment, _directory) = panel_environment();
        let PanelEnvironment {
            runtime, harness, ..
        } = environment;
        let handle = harness.handle();
        let (panel, window) = start_panel(cx, &handle);
        wait_for_current_session(&runtime, window, &panel);
        let message = super::LastMessage {
            text: "keep this draft".to_owned(),
            mentions: Vec::new(),
            selection: Some(test_selection()),
        };
        let error = AppError::from(app::AgentError::PluginRejected {
            plugin_id: "example.assistant".to_owned(),
            plugin_name: "Prompt Kit".to_owned(),
            reason: "contains a blocked phrase".to_owned(),
        });
        window.update(|window, cx| {
            let weak = panel.downgrade();
            let generation = panel.read(cx).generation;
            let project_generation = panel.read(cx).project_generation;
            panel.update(cx, |panel, cx| {
                panel.session_running = true;
                panel.last_message = Some(message.clone());
                panel.composer.update(cx, |composer, cx| {
                    composer.set_running(true, cx);
                });
            });
            cx.spawn(async move |cx| {
                super::release_failed_prompt(
                    weak,
                    &message,
                    Some(error),
                    generation,
                    project_generation,
                    None,
                    false,
                    cx,
                );
            })
            .detach();
            window.draw(cx).clear(cx);
        });
        window.run_until_parked();
        window.update(|_, cx| {
            let panel = panel.read(cx);
            assert_eq!(panel.composer.read(cx).text(cx), "keep this draft");
            assert!(!panel.session_running);
            let chat_error = panel.error.as_ref().expect("plugin rejection error");
            assert_eq!(
                crate::i18n::localize_error(&chat_error.error).message,
                "Prompt Kit declined to send: contains a blocked phrase"
            );
        });
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[test]
    fn surface_event_json_carries_revision_component_kind_and_value() {
        let draft = crate::plugin_ui::PluginUiEventDraft {
            component: app::UiId::parse("surface.save").expect("component id"),
            kind: app::UiEventKind::Commit,
            value: app::UiEventValue::Text("balanced".to_owned()),
        };
        let event: serde_json::Value =
            serde_json::from_str(&super::surface_event_json(7, &draft)).expect("event json");
        assert_eq!(
            event,
            serde_json::json!({
                "revision": 7,
                "id": "surface.save",
                "kind": "commit",
                "value": "balanced",
            })
        );
    }
}
