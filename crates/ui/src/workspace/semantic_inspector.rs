use std::cell::Cell;
use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::base::{ElementExt as _, Selectable as _, h_flex, v_flex};
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::description_list::{DescriptionItem, DescriptionList};
use gpui_kit::component::input::{Escape, InputEvent, InputState, TextareaState};
use gpui_kit::component::menu::DropdownMenu;
use gpui_kit::component::select::{SelectEvent, SelectState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::text::{TextView, TextViewStyle};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    Disableable as _, Icon, IndexPath, Sizable, Size, Size as ComponentSize, WindowExt as _,
};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use project_model::{
    BoundSlot, Diagnostic, DiagnosticCode, GenerationKind, SelectorValue, Severity, SlotSource,
    SlotTransform, SymbolId, completion_context,
};
use rich_text::{EditorEvent, RichTextEditor};
use rust_i18n::t;
use theme::{AppTheme, Elevation, FocusRingPlacement, TypographyRole};

use app::{CanvasDocument, CancellationToken, escape_xml_attribute, escape_xml_text};

use crate::canvas::candidate_strip::{
    CandidateStrip, ScratchEntityTarget, ScratchNewVariantTarget,
};
use crate::canvas::nodes::semantic::{
    CanvasMediaNode, SemanticCardStatus, SemanticInspectorTarget, media_asset_type,
};
use crate::agent::prompt_help::{PromptHelpBar, PromptHelpBarEvent, diff_change_summary, render_prompt_proposal_actions};
use crate::agent::tool_details::fence_for;
use crate::canvas::run_bar::{RunBar, outcome_reason};
use crate::design::dialog::AppDialogWindowExt;
use crate::design::reference_details::AttachedOverlay;

use crate::design::icons::{Concept, concept, status};
use crate::design::media::cache::{
    DecodeTier, ImageMetadata, ThumbnailCache, ThumbnailPresentation, ThumbnailRequest,
};
use crate::design::media::extract::{ExtractionService, semantic_thumbnail_presentation};
use crate::design::media::frame::{
    MediaBadge, MediaFit, MediaFrame, MediaItem, MediaSource, MediaState, type_label,
};
use crate::design::media::generation::GenerationStatus;
use crate::design::media::playback::{
    PlaybackKind, PlaybackOrigin, PlaybackSource, resolve_source_path, stop_current,
};
use crate::design::media::preview::{
    MediaPreview, open_playback_preview_dialog, preview_dialog_size, preview_display_size,
};

use crate::design::toast::Toast;
use crate::design::{
    AppDialog, AppMenu, AppMenuItem, CheckboxField, ColorSwatch, DialogActions, DialogSize,
    DialogVariant, Disclosure, EmptyState, EmptyStateVariant, Field, FieldRow, FilterChip,
    FormSection, HoldToConfirmButton, IconButton, InlineAlert, InputField, MentionAcceptance,
    MentionPicker, MentionState, NumberField, ReferenceAnchor, ReferenceDetails,
    ReferenceDetailsEvent, ScrollRegion, SearchField, SecondTicker, SegmentedControl,
    SegmentedItem, SelectField, SelectTrigger, StatusBadge, StatusDot, StatusTone, Surface,
    SurfaceVariant, SwitchField, TextareaField, action_button, action_button_sized, apply_mention,
    apply_reference_edit, check_menu_item, completion_with_recency_in_scope,
    contain_vertical_scroll, format_diagnostic, format_diagnostic_error, link_button,
    mention_page_size, mention_refinement_marker, persistent_scroll_handle, recent_mentions,
    record_recent_mention, canvas_image_candidates, reference_addresses, reference_at_offset,
    reference_catalog_in_scope, reopen_closed_chip_for_refinement_in_scope, typography,
    with_description_only, without_document_references,
};
use crate::settings::{SettingsChoice, choice_select, is_select_confirm};
use crate::state::app_state::MAX_QUEUED_GENERATIONS;
use crate::state::{AppState, ErrorCenter, UiPreferences};
use crate::workspace::semantic_library::{
    EntityCategory, LibraryEntry, LibraryEntryGroup, SemanticLibraryDrag,
    SemanticLibraryDragPreview, entries_from_snapshot, search_entries,
};
use crate::workspace::workspace::{InspectorBack, InspectorForward};

const DESCRIPTION_DEBOUNCE: Duration = Duration::from_millis(300);
const PREVIEW_DEBOUNCE: Duration = Duration::from_millis(250);
const TITLE_CARD_DEBOUNCE: Duration = Duration::from_millis(300);
const INSPECTOR_HISTORY_LIMIT: usize = 50;
const THUMBNAIL_BUDGET: usize = 33_554_432;
const MEDIA_THUMBNAIL_WIDTH: f32 = 144.;
const MEDIA_THUMBNAIL_ASPECT: f32 = 1.4;
const CARD_PREVIEW_WIDTH: f32 = 288.;
const CARD_PREVIEW_ASPECT: f32 = 1.4;
const TITLE_CARD_PREVIEW_WIDTH: f32 = 320.;
const LOCAL_TITLE_CARD_PROVIDER: &str = "openflow-local";
const LOCAL_TITLE_CARD_MODEL: &str = "title-card";
const TITLE_CARD_TEXT_PRESETS: [u32; 4] = [0xFFFFFF, 0xF5E6C8, 0xFFD166, 0x111111];
const TITLE_CARD_BACKGROUND_PRESETS: [u32; 4] = [0x000000, 0x1A1A1A, 0x3B2B20, 0x122033];
const SHORT_ENUMERATION_CHARS: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HistoryDirection {
    Back,
    Forward,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SemanticInspectorEvent {
    SendToAssistant {
        reference: String,
    },
    JumpToReference {
        source: String,
        scope: app::SymbolScope,
    },
    PreviewMedia {
        node: String,
    },
    GenerationNodeCreated {
        address: String,
        source_entity: Option<String>,
        source_variant: Option<String>,
    },
    ContinueScratchOnCanvas {
        node: app::NodeKey,
    },
    LocateOnCanvas {
        address: Option<String>,
        node: Option<String>,
    },
    OpenInAssistant {
        session: app::SessionFile,
        node: String,
    },
    OpenTrash,
    OpenFfmpegSettings,
}

#[derive(Clone, Debug)]
struct TitleCardPreviewError {
    code: String,
    message: SharedString,
    detail: Option<SharedString>,
}

#[derive(Clone, Debug, Default)]
struct TitleCardPreviewState {
    path: Option<PathBuf>,
    loading: bool,
    error: Option<TitleCardPreviewError>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TitleCardFieldKind {
    Color,
    Other,
}

enum PendingEdit {
    Name {
        name: String,
    },
    Aliases {
        aliases: Vec<String>,
    },
    Category {
        category: EntityCategory,
    },
    VariantName {
        variant: String,
        name: String,
    },
    Description {
        variant: String,
        description: String,
    },
    DeleteVariant {
        variant: String,
    },
    MediaOrder {
        variant: String,
        order: Vec<String>,
    },
}

#[derive(Clone, Debug)]
enum CanvasCardSelection {
    Media(Box<MediaCardSelection>),
    Scene(SceneCardSelection),
}

#[derive(Clone, Debug)]
struct MediaCardSelection {
    node: String,
    title: String,
    path: String,
    workspace_path: Option<app::WorkspacePath>,
    asset_type: app::AssetType,
    details: Option<app::MediaFileInfo>,
    loading: bool,
    error: Option<SharedString>,
    prompt_expanded: bool,
    generation: Option<MediaGenerationSource>,
}

#[derive(Clone, Debug)]
struct SceneCardSelection {
    title: String,
    src: String,
}

#[derive(Clone, Debug, PartialEq)]
struct MediaGenerationSource {
    provider: Option<String>,
    model: Option<String>,
    prompt: Option<String>,
    parameters: Vec<(String, String)>,
    generated_milliseconds: Option<u64>,
}

struct MediaInfoRow {
    label: &'static str,
    value: String,
}

fn media_info_rows(
    details: Option<&app::MediaFileInfo>,
    asset_type: app::AssetType,
    decoded_dimensions: Option<(u32, u32)>,
) -> Vec<MediaInfoRow> {
    let mut rows = vec![MediaInfoRow {
        label: "media.grid.type",
        value: type_label(asset_type).to_string(),
    }];
    let Some(details) = details else {
        return rows;
    };
    if let Some(mime_type) = details.mime_type() {
        rows.push(MediaInfoRow {
            label: "media.info.format",
            value: mime_type.to_owned(),
        });
    }
    if let Some(size) = details.size_bytes() {
        rows.push(MediaInfoRow {
            label: "media.grid.size",
            value: crate::format::size(size),
        });
    }
    if matches!(asset_type, app::AssetType::Image | app::AssetType::Video)
        && let Some((width, height)) = details.dimensions().or(decoded_dimensions)
    {
        rows.push(MediaInfoRow {
            label: "media.info.dimensions",
            value: crate::format::dimensions(width, height),
        });
    }
    if matches!(asset_type, app::AssetType::Video | app::AssetType::Audio)
        && let Some(duration) = details.duration_milliseconds()
    {
        rows.push(MediaInfoRow {
            label: "media.info.duration",
            value: crate::format::media_duration(Duration::from_millis(duration)),
        });
    }
    rows
}

fn media_warning(details: Option<&app::MediaFileInfo>) -> Option<SharedString> {
    let details = details?;
    Some(match details.error()? {
        app::MediaFactError::Missing => t!("workspace.inspector.media_missing").into(),
        app::MediaFactError::Unsupported => t!("media.frame.unsupported").into(),
        _ => t!("workspace.inspector.media_unreadable").into(),
    })
}

#[derive(Clone, Debug, PartialEq)]
struct GenerationModelChoice {
    provider: String,
    provider_label: String,
    model: String,
    model_label: String,
    kind: GenerationKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GenerationWarningKind {
    MissingModel,
    UnavailableModel,
}

#[derive(Clone, Debug)]
struct GenerationRunStatus {
    status: GenerationStatus,
    elapsed: Duration,
    progress: Option<f32>,
    stage: Option<SharedString>,
    cancellable: bool,
    cancelling: bool,
}

struct PendingGenerationRecipeSave {
    node_key: app::NodeKey,
    edit: Option<app::SemanticGenerationRecipeEdit>,
    expected: app::FileRevision,
}

impl GenerationRunStatus {
    fn label_key(&self) -> &'static str {
        match self.status {
            GenerationStatus::Queued => "media.generation.queued",
            _ => "media.generation.running",
        }
    }

    fn label(&self) -> SharedString {
        if self.cancelling {
            t!("tasks.action.cancelling").into_owned().into()
        } else {
            t!(self.label_key()).into_owned().into()
        }
    }

    fn banner_label(&self) -> SharedString {
        if self.cancelling {
            return t!("tasks.action.cancelling").into_owned().into();
        }
        match self.status {
            GenerationStatus::Queued => {
                t!("workspace.inspector.generation.queued").into_owned().into()
            }
            _ => t!("workspace.inspector.generation.running").into_owned().into(),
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
}

fn generation_warning_kind(
    provider: &str,
    model: &str,
    has_schema_error: bool,
) -> Option<GenerationWarningKind> {
    if provider.trim().is_empty() || model.trim().is_empty() {
        Some(GenerationWarningKind::MissingModel)
    } else if has_schema_error {
        Some(GenerationWarningKind::UnavailableModel)
    } else {
        None
    }
}

fn generation_provider_options(
    choices: &[GenerationModelChoice],
    kind: GenerationKind,
    current: &str,
) -> Vec<(String, String)> {
    let mut options: Vec<(String, String)> = Vec::new();
    for choice in choices.iter().filter(|choice| choice.kind == kind) {
        if options.iter().any(|(id, _)| id.as_str() == choice.provider) {
            continue;
        }
        options.push((choice.provider.clone(), choice.provider_label.clone()));
    }
    if !current.is_empty() && !options.iter().any(|(id, _)| id.as_str() == current) {
        options.push((
            current.to_owned(),
            t!(
                "workspace.inspector.generation.unavailable_choice",
                id = current
            )
            .into_owned(),
        ));
    }
    options
}

fn generation_model_options(
    choices: &[GenerationModelChoice],
    kind: GenerationKind,
    provider: &str,
    current: &str,
) -> Vec<(String, String)> {
    if provider.is_empty() {
        return Vec::new();
    }
    let mut options = choices
        .iter()
        .filter(|choice| choice.kind == kind && choice.provider == provider)
        .map(|choice| (choice.model.clone(), choice.model_label.clone()))
        .collect::<Vec<_>>();
    if !current.is_empty() && !options.iter().any(|(id, _)| id.as_str() == current) {
        options.push((
            current.to_owned(),
            t!(
                "workspace.inspector.generation.unavailable_choice",
                id = current
            )
            .into_owned(),
        ));
    }
    options
}

fn select_options_changed(
    cached: &[(String, String)],
    options: &[(String, String)],
    selected: Option<&str>,
    current: &str,
) -> bool {
    cached != options || selected != (!current.is_empty()).then_some(current)
}

fn local_title_card_model(provider: &str, model: &str) -> bool {
    provider.trim() == LOCAL_TITLE_CARD_PROVIDER && model.trim() == LOCAL_TITLE_CARD_MODEL
}

fn row_is_local_title_card(row: &app::SymbolRow) -> bool {
    row.generation_params().is_some_and(|params| {
        local_title_card_model(
            params.provider().unwrap_or_default(),
            params.model().unwrap_or_default(),
        )
    })
}

fn title_card_option_label(key: &str, value: &str) -> String {
    if key == "fps" {
        return crate::format::frame_rate(value.parse::<f64>().unwrap_or_default());
    }
    let lookup = format!(
        "title_card.option.{}.{}",
        key.replace('-', "_"),
        value.replace('-', "_")
    );
    let label = crate::i18n::localize_key(&lookup);
    if label == lookup || label.contains("translation missing") || label.trim().is_empty() {
        value.to_owned()
    } else {
        label
    }
}

fn title_card_aspect_ratio(value: &str) -> f32 {
    match value.trim() {
        "9:16" => 9. / 16.,
        "1:1" => 1.,
        "4:3" => 4. / 3.,
        "21:9" => 21. / 9.,
        "16:9" => 16. / 9.,
        _ => 16. / 9.,
    }
}

fn title_card_hex(value: u32) -> String {
    format!("#{value:06X}")
}

fn title_card_color_digits(value: &str) -> Option<&str> {
    let trimmed = value.trim();
    let digits = trimmed.strip_prefix('#').unwrap_or(trimmed);
    (digits.len() == 6 && digits.chars().all(|character| character.is_ascii_hexdigit()))
        .then_some(digits)
}

fn parse_title_card_color(value: &str) -> Option<Hsla> {
    let digits = title_card_color_digits(value)?;
    crate::state::preferences::parse_hex(digits).map(Into::into)
}

fn normalize_title_card_color(value: &str) -> Option<String> {
    let digits = title_card_color_digits(value)?;
    Some(format!("#{}", digits.to_ascii_uppercase()))
}

fn title_card_preview_error_opens_settings(code: &str) -> bool {
    matches!(
        code,
        "media.capability_unavailable" | "media.font_unavailable" | "media.drawtext_unavailable"
    )
}

fn title_card_field_label_key(key: &str) -> &'static str {
    match key {
        "prompt" => "title_card.field.prompt",
        "layout" => "title_card.field.layout",
        "font_size" => "title_card.field.font_size",
        "text_color" => "title_card.field.text_color",
        "text_style" => "title_card.field.text_style",
        "text_fade" => "title_card.field.text_fade",
        "font" => "title_card.field.font",
        "background" => "title_card.field.background",
        "fit" => "title_card.field.fit",
        "look" => "title_card.field.look",
        "background_color" => "title_card.field.background_color",
        "motion" => "title_card.field.motion",
        "duration" => "title_card.field.duration",
        "fade_in" => "title_card.field.fade_in",
        "fade_out" => "title_card.field.fade_out",
        "ratio" => "title_card.field.ratio",
        "resolution" => "title_card.field.resolution",
        "fps" => "title_card.field.fps",
        _ => "title_card.field.font",
    }
}

fn title_card_field_label(key: &str) -> SharedString {
    SharedString::from(
        t!(title_card_field_label_key(key))
            .into_owned(),
    )
}

fn title_card_labeled_field(
    key: &str,
    control: AnyElement,
    error: Option<SharedString>,
) -> AnyElement {
    let mut field = Field::new(title_card_field_label(key));
    if let Some(error) = error {
        field = field.error(Some(error));
    }
    field.child(control).into_any_element()
}

fn title_card_source_signature(snapshot: &app::SemanticSnapshot, row: &app::SymbolRow) -> u64 {
    let mut hasher = DefaultHasher::new();
    snapshot.text(row.file()).unwrap_or_default().hash(&mut hasher);
    hasher.finish()
}

struct ConflictState {
    file: String,
    latest: String,
    mine: String,
    pending: PendingEdit,
}

struct AddVariantState {
    input: Entity<InputState>,
    entity_kind: Option<app::EntityKind>,
    has_current_description: bool,
    error: Option<SharedString>,
    rejection_generation: u64,
    submitting: bool,
    copy_current_description: bool,
    _input_subscription: Subscription,
}

struct MediaRenameState {
    media_id: String,
    original_name: String,
    input: Entity<InputState>,
    _subscription: Subscription,
}

#[derive(Clone)]
struct SavedOrigin {
    generation: u64,
    origin_project: Option<PathBuf>,
    origin_selected: Option<String>,
}

fn set_add_variant_error(state: &Entity<AddVariantState>, key: &'static str, cx: &mut App) {
    let message: SharedString = t!(key).into();
    state.update(cx, |state, cx| {
        state.error = Some(message);
        state.rejection_generation = state.rejection_generation.saturating_add(1);
        cx.notify();
    });
}

fn variant_suggestions(kind: Option<app::EntityKind>) -> &'static [&'static str] {
    match kind {
        Some(app::EntityKind::Character) => &[
            "workspace.inspector.variant_suggestion.casual",
            "workspace.inspector.variant_suggestion.battle_worn",
            "workspace.inspector.variant_suggestion.formal",
            "workspace.inspector.variant_suggestion.young",
        ],
        Some(app::EntityKind::Location) => &[
            "workspace.inspector.variant_suggestion.day",
            "workspace.inspector.variant_suggestion.night",
            "workspace.inspector.variant_suggestion.rainy",
            "workspace.inspector.variant_suggestion.ruined",
        ],
        Some(app::EntityKind::Prop) => &[
            "workspace.inspector.variant_suggestion.intact",
            "workspace.inspector.variant_suggestion.damaged",
            "workspace.inspector.variant_suggestion.close_up",
        ],
        Some(app::EntityKind::Style) | Some(app::EntityKind::Other) => &[
            "workspace.inspector.variant_suggestion.alternate",
            "workspace.inspector.variant_suggestion.refined",
        ],
        _ => &[],
    }
}

fn variant_description_for_copy(copy_current: bool, current: Option<&str>) -> String {
    if copy_current {
        current.unwrap_or_default().to_owned()
    } else {
        String::new()
    }
}

enum DiffLine {
    Context(String),
    Removed(String),
    Added(String),
}

const DIFF_LINE_LIMIT: usize = 80;

fn line_diff(before: &str, after: &str) -> Vec<DiffLine> {
    let before_lines = before.lines().collect::<Vec<_>>();
    let after_lines = after.lines().collect::<Vec<_>>();
    let mut prefix = 0;
    while prefix < before_lines.len()
        && prefix < after_lines.len()
        && before_lines[prefix] == after_lines[prefix]
    {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < before_lines.len().saturating_sub(prefix)
        && suffix < after_lines.len().saturating_sub(prefix)
        && before_lines[before_lines.len() - suffix - 1]
            == after_lines[after_lines.len() - suffix - 1]
    {
        suffix += 1;
    }
    let mut lines = Vec::new();
    for line in &before_lines[..prefix] {
        lines.push(DiffLine::Context((*line).to_owned()));
    }
    for line in &before_lines[prefix..before_lines.len() - suffix] {
        lines.push(DiffLine::Removed((*line).to_owned()));
    }
    for line in &after_lines[prefix..after_lines.len() - suffix] {
        lines.push(DiffLine::Added((*line).to_owned()));
    }
    for line in &before_lines[before_lines.len() - suffix..] {
        lines.push(DiffLine::Context((*line).to_owned()));
    }
    if lines.len() > DIFF_LINE_LIMIT {
        lines.truncate(DIFF_LINE_LIMIT);
        lines.push(DiffLine::Context("…".to_owned()));
    }
    lines
}

const INPUT_THUMBNAIL_WIDTH: f32 = 56.0;
const INPUT_THUMBNAIL_ASPECT: f32 = 1.4;
const OUTPUT_THUMBNAIL_WIDTH: f32 = 240.0;
const OUTPUT_THUMBNAIL_ASPECT: f32 = 16.0 / 9.0;
const INPUT_PICKER_THUMBNAIL_WIDTH: f32 = 160.0;
const INPUT_PICKER_THUMBNAIL_ASPECT: f32 = 1.6;
const INPUT_PICKER_THUMBNAIL_LIMIT: usize = 60;
const INPUT_PICKER_THUMBNAIL_BUDGET: usize = 16_777_216;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FrameInputMode {
    Time,
    Frame,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FrameChoice {
    Last,
    First,
    Time,
    Frame,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct InputFrameEditor {
    key: String,
    role: String,
    base: String,
    mode: FrameInputMode,
}

struct ScratchGenerationState {
    entity: SymbolId,
    variant: SymbolId,
    session: String,
    node_key: app::NodeKey,
    recipe: GenerationRecipe,
    prompt_input: Entity<TextareaState>,
    params_input: Entity<TextareaState>,
    candidate_strip: Entity<CandidateStrip>,
    busy: bool,
    error: Option<SharedString>,
    schema: Option<app::SemanticModelSchema>,
    schema_inputs: BTreeMap<String, Entity<InputState>>,
    schema_subscriptions: Vec<Subscription>,
    incompatible_params: BTreeSet<String>,
    schema_loading: bool,
    schema_error: Option<SharedString>,
    schema_token: u64,
    schema_reset_pending: bool,
    advanced_params_expanded: bool,
    _params_subscription: Option<Subscription>,
}

pub struct SemanticInspector {
    app_state: Entity<AppState>,
    selected: Option<String>,
    canvas_card: Option<CanvasCardSelection>,
    pending_card: Option<SemanticInspectorTarget>,
    media_cache: BTreeMap<String, app::MediaFileInfo>,
    card_load: u64,
    card_cancel: Option<CancellationToken>,
    selected_variant: Option<String>,
    selected_media: BTreeSet<String>,
    media_rename: Option<MediaRenameState>,
    media_title_input: Entity<InputState>,
    media_title_saving: bool,
    media_title_generation: u64,
    canvas_media: Vec<CanvasMediaNode>,
    inspector_width: Option<Pixels>,
    window_handle: AnyWindowHandle,
    elapsed_ticker: SecondTicker,
    window_active: bool,
    name_input: Entity<InputState>,
    alias_input: Entity<InputState>,
    variant_name_input: Entity<InputState>,
    description_input: Entity<TextareaState>,
    rename_input: Entity<InputState>,
    relink_search: Entity<InputState>,
    provider_select: Entity<SelectState<Vec<SettingsChoice<String>>>>,
    model_select: Entity<SelectState<Vec<SettingsChoice<String>>>>,
    provider_select_options: Vec<(String, String)>,
    model_select_options: Vec<(String, String)>,
    generation_choices: Vec<GenerationModelChoice>,
    generation_choices_loading: bool,
    generation_choices_pending: bool,
    media_generation_choices_loaded: bool,
    generation_kind: Option<GenerationKind>,
    generation_params_expanded: bool,
    generation_advanced_params_expanded: bool,
    run_bar: Option<Entity<RunBar>>,
    params_input: Entity<TextareaState>,
    prompt_mention: MentionState,
    current_canvas: Option<Arc<CanvasDocument>>,
    prompt_editor: Option<Entity<RichTextEditor>>,
    prompt_editor_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    prompt_subscription: Option<Subscription>,
    prefs: Option<Entity<UiPreferences>>,
    prompt_help_bar: Option<Entity<PromptHelpBar>>,
    prompt_help_subscription: Option<Subscription>,
    prompt_help_observation: Option<Subscription>,
    proposal_diff_editor: Option<Entity<RichTextEditor>>,
    proposal_diff_visible: bool,
    programmatic_prompt: Option<String>,
    reference_details: Entity<ReferenceDetails>,
    generation_node: Option<String>,
    generation_recipe: Option<GenerationRecipe>,
    generation_preview: Option<GenerationPreview>,
    generation_preview_expanded: bool,
    prompt_editor_expanded: bool,
    generation_preview_load: u64,
    preview_timer: Option<Task<()>>,
    title_card_preview: Option<TitleCardPreviewState>,
    title_card_preview_cancel: Option<CancellationToken>,
    title_card_preview_generation: u64,
    title_card_refresh_token: u64,
    title_card_refresh_timer: Option<Task<()>>,
    title_card_source_signature: Option<u64>,
    title_card_preview_after_save: bool,
    title_card_preview_requests: u64,
    title_card_preview_request_seconds: f64,
    generation_schema: Option<app::SemanticModelSchema>,
    generation_param_inputs: BTreeMap<String, Entity<InputState>>,
    _generation_param_subscriptions: Vec<Subscription>,
    inputs_time_input: Entity<InputState>,
    inputs_frame_input: Entity<InputState>,
    inputs_frame_editor: Option<InputFrameEditor>,
    inputs_error: Option<SharedString>,
    pending_inputs_focus: Option<String>,
    generation_schema_loading: bool,
    generation_schema_error: Option<SharedString>,
    generation_busy: bool,
    generation_error: Option<SharedString>,
    generation_tokens: HashMap<app::SymbolId, u64>,
    queue_save_tokens: HashMap<app::SymbolId, u64>,
    next_generation_token: u64,
    generation_project: Option<(PathBuf, Option<String>)>,
    incompatible_params: BTreeSet<String>,
    thumbnails: Entity<ThumbnailCache>,
    extraction: Entity<ExtractionService>,
    media_preview_request: Option<ThumbnailRequest>,
    last_saved_name: String,
    last_saved_aliases: Vec<String>,
    last_saved_description: String,
    last_saved_variant_name: String,
    broken_references: Vec<app::BrokenSemanticReference>,
    relinking: Option<usize>,
    relink_group: Option<LibraryEntryGroup>,
    relink_target: Option<String>,
    relink_candidates: Vec<LibraryEntry>,
    conflict: Option<ConflictState>,
    conflict_compare: bool,
    pending_selection: Option<String>,
    pending_prompt_focus: Option<String>,
    project_id_expanded: bool,
    identity_expanded: bool,
    snapshot_version: Option<u64>,
    description_timer: Option<Task<()>>,
    description_source: Option<String>,
    updating_inputs: bool,
    renaming: bool,
    rename_error: Option<SharedString>,
    error: Option<SharedString>,
    saving: bool,
    save_generation: u64,
    media_generation: u64,
    generation_output_revision: u64,
    generation_sources: BTreeMap<String, (String, Option<String>)>,
    scratch_generation: Option<ScratchGenerationState>,
    next_scratch_schema_generation: u64,
    canvas_names: BTreeMap<app::SymbolId, String>,
    history_back: Vec<SemanticInspectorTarget>,
    history_forward: Vec<SemanticInspectorTarget>,
    pending_history: Option<HistoryDirection>,
    _thumbnails_subscription: Subscription,
    _run_bar_subscription: Option<Subscription>,
    _subscriptions: Vec<Subscription>,
}

impl SemanticInspector {
    pub fn new(app_state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let generation_project = app_state.read(cx).project().map(|project| {
            (
                project.directory().to_path_buf(),
                project.project_id().map(str::to_owned),
            )
        });
        let reference_details = cx.new(|cx| ReferenceDetails::new(app_state.clone(), cx));
        let reference_details_subscription = cx.subscribe_in(
            &reference_details,
            window,
            |inspector, _, event: &ReferenceDetailsEvent, window, cx| match event {
                ReferenceDetailsEvent::Jump { source } => {
                    inspector.jump_from_details(source.clone(), window, cx);
                }
                ReferenceDetailsEvent::Edit {
                    source,
                    replacement,
                } => {
                    inspector.edit_reference(source.clone(), replacement.clone(), window, cx);
                }
                ReferenceDetailsEvent::Dismissed {
                    source,
                    restore_focus: true,
                } => {
                    inspector.restore_reference_focus(source.clone(), window, cx);
                    inspector.clear_tracked_reference(cx);
                }
                ReferenceDetailsEvent::Dismissed {
                    restore_focus: false,
                    ..
                } => {
                    inspector.clear_tracked_reference(cx);
                }
                ReferenceDetailsEvent::AnchorLost { source } => {
                    inspector.restore_reference_focus_without_reveal(source.clone(), window, cx);
                    inspector.clear_tracked_reference(cx);
                }
            },
        );
        let name_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("workspace.inspector.name").into_owned())
        });
        let media_title_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("workspace.inspector.name").into_owned())
        });
        let alias_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("workspace.inspector.alias_placeholder").into_owned())
        });
        let variant_name_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("workspace.inspector.variant_name").into_owned())
        });
        let description_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(t!("workspace.inspector.description_placeholder").into_owned())
                .auto_grow(3, 8)
        });
        let rename_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("workspace.inspector.new_id_placeholder").into_owned())
        });
        let relink_search = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("workspace.inspector.relink_search").into_owned())
        });
        let provider_select: Entity<SelectState<Vec<SettingsChoice<String>>>> =
            choice_select(Vec::new(), None, window, cx);
        let model_select: Entity<SelectState<Vec<SettingsChoice<String>>>> =
            choice_select(Vec::new(), None, window, cx);
        let params_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(t!("workspace.inspector.generation.params_placeholder").into_owned())
                .auto_grow(3, 8)
        });
        let inputs_time_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("workspace.inspector.inputs.time_placeholder").into_owned())
        });
        let inputs_frame_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("workspace.inspector.inputs.frame_placeholder").into_owned())
        });
        let inputs_time_subscription = cx.subscribe_in(
            &inputs_time_input,
            window,
            |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => {
                    this.commit_inputs_frame_editor(FrameInputMode::Time, window, cx)
                }
                InputEvent::Change | InputEvent::Focus | InputEvent::Blur => cx.notify(),
            },
        );
        let inputs_frame_subscription = cx.subscribe_in(
            &inputs_frame_input,
            window,
            |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => {
                    this.commit_inputs_frame_editor(FrameInputMode::Frame, window, cx)
                }
                InputEvent::Change | InputEvent::Focus | InputEvent::Blur => cx.notify(),
            },
        );
        let name_subscription = cx.subscribe_in(
            &name_input,
            window,
            |this, _, event, window, cx| match event {
                InputEvent::Change | InputEvent::Focus => cx.notify(),
                InputEvent::Blur | InputEvent::PressEnter { .. } => this.commit_name(window, cx),
            },
        );
        let media_title_subscription = cx.subscribe_in(
            &media_title_input,
            window,
            |this, _, event, window, cx| match event {
                InputEvent::Change | InputEvent::Focus => cx.notify(),
                InputEvent::Blur | InputEvent::PressEnter { .. } => {
                    this.commit_media_title(window, cx)
                }
            },
        );
        let alias_subscription = cx.subscribe_in(
            &alias_input,
            window,
            |this, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => this.add_alias(window, cx),
                InputEvent::Change | InputEvent::Focus | InputEvent::Blur => cx.notify(),
            },
        );
        let variant_name_subscription = cx.subscribe_in(
            &variant_name_input,
            window,
            |this, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } | InputEvent::Blur => {
                    this.commit_variant_name(window, cx)
                }
                InputEvent::Change | InputEvent::Focus => cx.notify(),
            },
        );
        let description_subscription = cx.subscribe_in(
            &description_input,
            window,
            |this, _, event, window, cx| match event {
                InputEvent::Change => {
                    if !this.updating_inputs {
                        this.schedule_description_commit(window, cx);
                    }
                    cx.notify();
                }
                InputEvent::Blur => this.commit_description(window, cx),
                InputEvent::Focus | InputEvent::PressEnter { .. } => cx.notify(),
            },
        );
        let rename_subscription = cx.subscribe_in(
            &rename_input,
            window,
            |this, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => this.confirm_rename(window, cx),
                InputEvent::Change | InputEvent::Focus | InputEvent::Blur => cx.notify(),
            },
        );
        let relink_subscription = cx.subscribe_in(
            &relink_search,
            window,
            |this, _, event, _window, cx| match event {
                InputEvent::Change | InputEvent::Focus | InputEvent::Blur => {
                    this.relink_target = None;
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => cx.notify(),
            },
        );
        let provider_subscription = cx.subscribe_in(
            &provider_select,
            window,
            |this, _, event: &SelectEvent<Vec<SettingsChoice<String>>>, window, cx| {
                if let Some(provider) = is_select_confirm(event).cloned() {
                    if this.scratch_generation_selected(cx) {
                        this.select_scratch_provider(provider, window, cx);
                    } else {
                        this.select_generation_provider(provider, window, cx);
                    }
                }
            },
        );
        let model_subscription = cx.subscribe_in(
            &model_select,
            window,
            |this, _, event: &SelectEvent<Vec<SettingsChoice<String>>>, window, cx| {
                if let Some(model) = is_select_confirm(event).cloned() {
                    if this.scratch_generation_selected(cx) {
                        let provider = this
                            .scratch_generation
                            .as_ref()
                            .map(|state| state.recipe.provider().to_owned())
                            .unwrap_or_default();
                        this.select_scratch_model(provider, model, window, cx);
                    } else {
                        this.select_generation_model(model, window, cx);
                    }
                }
            },
        );
        let params_subscription = cx.subscribe_in(
            &params_input,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.on_saved_params_input_changed(window, cx);
                }
                cx.notify();
            },
        );
        let state_subscription = cx.subscribe_in(
            &app_state,
            window,
            |this, _, event: &crate::state::AppStateEvent, window, cx| match event {
                crate::state::AppStateEvent::ProjectChanged => {
                    let project = this.app_state.read(cx).project().map(|project| {
                        (
                            project.directory().to_path_buf(),
                            project.project_id().map(str::to_owned),
                        )
                    });
                    let project_changed = this.generation_project != project;
                    this.generation_project = project;
                    this.clear(window, cx);
                    this.clear_project_memory();
                    if project_changed {
                        this.generation_tokens.clear();
                        this.queue_save_tokens.clear();
                    }
                }
                crate::state::AppStateEvent::SnapshotReplaced => {
                    this.reset_thumbnails(cx);
                    this.sync_from_snapshot(window, cx);
                }
                crate::state::AppStateEvent::ExternalChange { path, .. } => {
                    this.media_file_changed(path.as_str(), window, cx);
                }
                crate::state::AppStateEvent::SettingsChanged
                | crate::state::AppStateEvent::CapabilitiesChanged
                | crate::state::AppStateEvent::LocalModelsChanged
                | crate::state::AppStateEvent::PluginsChanged
                | crate::state::AppStateEvent::PluginSettingsChanged { .. } => {
                    this.refresh_generation_choices(window, cx);
                }
                crate::state::AppStateEvent::TasksUpdated => {
                    this.sync_generation_ticker(cx);
                    this.refresh_selected_media_generation(cx);
                    cx.notify();
                }
                crate::state::AppStateEvent::ProjectsListChanged
                | crate::state::AppStateEvent::DocumentChanged
                | crate::state::AppStateEvent::PendingInteractionsUpdated
                | crate::state::AppStateEvent::RepositoryChanged
                | crate::state::AppStateEvent::TrashChanged
                | crate::state::AppStateEvent::PluginNodeStatusChanged { .. }
                | crate::state::AppStateEvent::UpdateChanged
                | crate::state::AppStateEvent::SessionOpenRequested
                | crate::state::AppStateEvent::OpenGenerationNode => {}
            },
        );
        let observed = cx.observe_in(&app_state, window, |this, _, window, cx| {
            let version = this.app_state.read(cx).semantic_snapshot_version();
            if version != this.snapshot_version {
                this.sync_from_snapshot(window, cx);
            }
        });
        let activation_subscription = cx.observe_window_activation(window, |this, window, cx| {
            this.set_window_active(window.is_window_active() && window.is_visible(), cx);
        });
        let visibility_subscription = cx.observe_window_visibility(window, |this, _, window, cx| {
            this.set_window_active(window.is_window_active() && window.is_visible(), cx);
        });
        let window_active = window.is_window_active() && window.is_visible();
        let handle = app_state.read(cx).handle().clone();
        let thumbnails = cx.new(|cx| ThumbnailCache::new(handle.clone(), THUMBNAIL_BUDGET, cx));
        let extraction = ExtractionService::ensure(cx, Some(handle));
        let thumbnails_subscription = cx.observe(&thumbnails, |_, _, cx| cx.notify());
        let extraction_subscription = cx.observe(&extraction, |_, _, cx| cx.notify());
        let mut inspector = Self {
            app_state,
            selected: None,
            canvas_card: None,
            pending_card: None,
            media_cache: BTreeMap::new(),
            card_load: 0,
            card_cancel: None,
            selected_variant: None,
            selected_media: BTreeSet::new(),
            media_rename: None,
            media_title_input,
            media_title_saving: false,
            media_title_generation: 0,
            canvas_media: Vec::new(),
            inspector_width: None,
            window_handle: window.window_handle(),
            elapsed_ticker: SecondTicker::new(),
            window_active,
            name_input,
            alias_input,
            variant_name_input,
            description_input,
            rename_input,
            relink_search,
            provider_select,
            model_select,
            provider_select_options: Vec::new(),
            model_select_options: Vec::new(),
            generation_choices: Vec::new(),
            generation_choices_loading: false,
            generation_choices_pending: false,
            media_generation_choices_loaded: false,
            generation_kind: None,
            generation_params_expanded: true,
            generation_advanced_params_expanded: false,
            run_bar: None,
            params_input,
            prompt_mention: MentionState::default(),
            current_canvas: None,
            prompt_editor: None,
            prompt_editor_bounds: Rc::new(Cell::new(None)),
            prompt_subscription: None,
            prefs: None,
            prompt_help_bar: None,
            prompt_help_subscription: None,
            prompt_help_observation: None,
            proposal_diff_editor: None,
            proposal_diff_visible: false,
            programmatic_prompt: None,
            reference_details,
            generation_node: None,
            generation_recipe: None,
            generation_preview: None,
            generation_preview_expanded: false,
            prompt_editor_expanded: false,
            generation_preview_load: 0,
            preview_timer: None,
            title_card_preview: None,
            title_card_preview_cancel: None,
            title_card_preview_generation: 0,
            title_card_refresh_token: 0,
            title_card_refresh_timer: None,
            title_card_source_signature: None,
            title_card_preview_after_save: false,
            title_card_preview_requests: 0,
            title_card_preview_request_seconds: 0.0,
            generation_schema: None,
            generation_param_inputs: BTreeMap::new(),
            _generation_param_subscriptions: Vec::new(),
            inputs_time_input,
            inputs_frame_input,
            inputs_frame_editor: None,
            inputs_error: None,
            pending_inputs_focus: None,
            generation_schema_loading: false,
            generation_schema_error: None,
            generation_busy: false,
            generation_error: None,
            generation_tokens: HashMap::new(),
            queue_save_tokens: HashMap::new(),
            next_generation_token: 0,
            generation_project,
            incompatible_params: BTreeSet::new(),
            thumbnails,
            extraction,
            media_preview_request: None,
            last_saved_name: String::new(),
            last_saved_aliases: Vec::new(),
            last_saved_description: String::new(),
            last_saved_variant_name: String::new(),
            broken_references: Vec::new(),
            relinking: None,
            relink_group: None,
            relink_target: None,
            relink_candidates: Vec::new(),
            conflict: None,
            conflict_compare: false,
            pending_selection: None,
            pending_prompt_focus: None,
            project_id_expanded: false,
            identity_expanded: false,
            snapshot_version: None,
            description_timer: None,
            description_source: None,
            updating_inputs: false,
            renaming: false,
            rename_error: None,
            error: None,
            saving: false,
            save_generation: 0,
            media_generation: 0,
            generation_output_revision: 0,
            generation_sources: BTreeMap::new(),
            scratch_generation: None,
            next_scratch_schema_generation: 0,
            canvas_names: BTreeMap::new(),
            history_back: Vec::new(),
            history_forward: Vec::new(),
            pending_history: None,
            _thumbnails_subscription: thumbnails_subscription,
            _run_bar_subscription: None,
            _subscriptions: vec![
                extraction_subscription,
                media_title_subscription,
                name_subscription,
                alias_subscription,
                variant_name_subscription,
                description_subscription,
                rename_subscription,
                relink_subscription,
                provider_subscription,
                model_subscription,
                params_subscription,
                inputs_time_subscription,
                inputs_frame_subscription,
                state_subscription,
                observed,
                activation_subscription,
                visibility_subscription,
                reference_details_subscription,
            ],
        };
        inspector
            ._subscriptions
            .push(cx.on_release(|inspector, _| inspector.elapsed_ticker.stop()));
        inspector.sync_generation_ticker(cx);
        inspector.refresh_generation_choices(window, cx);
        inspector
    }

    pub fn set_preferences(&mut self, prefs: Entity<UiPreferences>) {
        self.prefs = Some(prefs);
    }

    pub(crate) fn refresh_prompt_help_session(&mut self, cx: &mut Context<Self>) {
        if let Some(bar) = self.prompt_help_bar.clone() {
            bar.update(cx, |bar, cx| bar.refresh_session(cx));
        }
    }

    fn clear_node_prompt_draft(&mut self, node: &app::SymbolId, cx: &mut Context<Self>) {
        self.app_state.update(cx, |state, cx| {
            state.clear_prompt_draft(node, cx);
        });
    }

    fn close_prompt_help(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        self.prompt_help_subscription = None;
        self.prompt_help_observation = None;
        self.prompt_help_bar = None;
        self.proposal_diff_editor = None;
        self.proposal_diff_visible = false;
        if let Some(window) = window
            && let Some(editor) = self.prompt_editor.clone()
        {
            editor.update(cx, |editor, cx| editor.focus(window, cx));
        }
        cx.notify();
    }

    fn toggle_prompt_help(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_title_card_recipe() {
            return;
        }
        if self.prompt_help_bar.is_some() {
            self.close_prompt_help(Some(window), cx);
            return;
        }
        let Some(node) = self.generation_node_id() else {
            return;
        };
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned() else {
            return;
        };
        let Some(row) = self.row_for_scope(&snapshot, node.as_str(), cx).cloned() else {
            return;
        };
        if row.generation_locked() {
            return;
        }
        let node_name = row.display_name().to_owned();
        let live_prompt = self
            .prompt_editor
            .as_ref()
            .map(|editor| editor.read(cx).source_text().to_owned())
            .or_else(|| self.generation_recipe.as_ref().map(|recipe| recipe.prompt().to_owned()))
            .unwrap_or_default();
        let canvas = self.current_canvas.clone();
        let app_state = self.app_state.clone();
        let prefs = self.prefs.clone();
        let bar_node = node.clone();
        let bar_scope = row.scope().clone();
        let bar = cx.new(|cx| {
            PromptHelpBar::new(
                app_state,
                prefs,
                bar_node,
                bar_scope,
                node_name,
                live_prompt,
                canvas,
                window,
                cx,
            )
        });
        let subscription = cx.subscribe_in(
            &bar,
            window,
            |inspector, _bar, event: &PromptHelpBarEvent, window, cx| match event {
                PromptHelpBarEvent::DiffChanged {
                    display,
                    focus_live_editor,
                } => {
                    inspector.sync_prompt_proposal_diff(display.clone(), window, cx);
                    if *focus_live_editor
                        && inspector.proposal_diff_editor.is_none()
                        && let Some(editor) = inspector.prompt_editor.clone()
                    {
                        editor.update(cx, |editor, cx| editor.focus(window, cx));
                    }
                    cx.notify();
                }
                PromptHelpBarEvent::Accepted { node, prompt } => {
                    if inspector.generation_node_id().as_ref() == Some(node) {
                        if let Some(editor) = inspector.prompt_editor.clone() {
                            inspector.programmatic_prompt = Some(prompt.clone());
                            if let Err(error) = editor.update(cx, |editor, cx| {
                                editor.set_source_text(prompt, window, cx)
                            }) {
                                inspector.programmatic_prompt = None;
                                logging::warn!(reason = ?error, "prompt help accepted prompt sync refused");
                            }
                        }
                        inspector.clear_node_prompt_draft(node, cx);
                        inspector.refresh_live_preview_if_expanded(window, cx);
                    }
                    inspector.sync_prompt_proposal_diff(None, window, cx);
                    cx.notify();
                }
                PromptHelpBarEvent::OpenInAssistant { session, node } => {
                    cx.emit(SemanticInspectorEvent::OpenInAssistant {
                        session: session.clone(),
                        node: node.clone(),
                    });
                }
                PromptHelpBarEvent::CloseRequested => {
                    inspector.close_prompt_help(Some(window), cx);
                }
            },
        );
        let observation = cx.observe(&bar, |_, _, cx| cx.notify());
        self.prompt_help_bar = Some(bar.clone());
        self.prompt_help_subscription = Some(subscription);
        self.prompt_help_observation = Some(observation);
        self.proposal_diff_editor = None;
        self.proposal_diff_visible = false;
        bar.update(cx, |bar, cx| bar.connect(cx));
        bar.update(cx, |bar, cx| bar.focus(window, cx));
        cx.notify();
    }

    fn sync_prompt_proposal_diff(
        &mut self,
        display: Option<crate::agent::prompt_help::ProposalDiffDisplay>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(display) = display else {
            self.proposal_diff_editor = None;
            self.proposal_diff_visible = false;
            return;
        };
        let snapshot = self.app_state.read(cx).semantic_snapshot().cloned();
        let editor = match self.proposal_diff_editor.clone() {
            Some(editor) => editor,
            None => {
                let editor = match RichTextEditor::open(&display.source, window, cx) {
                    Ok(editor) => editor,
                    Err(error) => {
                        logging::warn!(reason = ?error, "proposal diff editor refused");
                        return;
                    }
                };
                editor.update(cx, |editor, cx| {
                    editor.set_paragraph_gap(gpui_kit::rems(0.), cx);
                    editor.set_read_only(true, cx);
                });
                self.proposal_diff_editor = Some(editor.clone());
                editor
            }
        };
        let sources = reference_addresses(&display.source);
        let scope = self.generation_node_scope(cx);
        let canvas = match &scope {
            app::SymbolScope::Canvas(canvas) => self
                .current_canvas
                .as_deref()
                .filter(|document| document.id() == canvas.as_str()),
            _ => None,
        };
        let catalog = snapshot
            .as_ref()
            .map(|snapshot| reference_catalog_in_scope(snapshot.core(), &scope, &sources, canvas))
            .unwrap_or_default();
        let project_id = snapshot
            .as_ref()
            .map(|snapshot| snapshot.project_id().to_owned());
        editor.update(cx, |editor, cx| {
            if editor.source_text() != display.source.as_str()
                && let Err(error) = editor.set_source_text(&display.source, window, cx)
            {
                logging::warn!(reason = ?error, "proposal diff source refused");
            }
            editor.set_read_only(true, cx);
            editor.set_reference_project(project_id);
            editor.set_references(catalog, cx);
            editor.set_source_highlights(display.highlights, cx);
        });
        self.proposal_diff_visible = true;
    }

    pub fn select(
        &mut self,
        address: impl Into<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_target(
            SemanticInspectorTarget::Address(address.into()),
            window,
            cx,
        );
    }

    pub fn select_target(
        &mut self,
        target: SemanticInspectorTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_target(target, window, cx);
    }

    pub fn open_target(
        &mut self,
        target: SemanticInspectorTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.current_target().as_ref() == Some(&target) {
            return;
        }
        if self.conflict.is_some() {
            return;
        }
        self.pending_history = None;
        self.apply_generation_edits(window, cx);
        self.switch_target(target, window, cx);
    }

    fn switch_target(
        &mut self,
        target: SemanticInspectorTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match target {
            SemanticInspectorTarget::Address(address) => {
                self.select_address(address, window, cx);
            }
            target => self.select_card(target, window, cx),
        }
    }

    fn select_address(
        &mut self,
        address: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pending_card = None;
        if self.selected.as_deref() == Some(address.as_str()) {
            return;
        }
        if self.conflict.is_some() {
            return;
        }
        if self.description_dirty(cx) {
            self.pending_selection = Some(address);
            self.commit_description(window, cx);
            return;
        }
        self.select_now(address, window, cx);
    }

    fn select_card(
        &mut self,
        target: SemanticInspectorTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.conflict.is_some() {
            return;
        }
        if self.description_dirty(cx) {
            self.pending_selection = None;
            self.pending_card = Some(target);
            self.commit_description(window, cx);
            return;
        }
        self.select_card_now(target, window, cx);
    }

    fn select_card_now(
        &mut self,
        target: SemanticInspectorTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let SemanticInspectorTarget::Address(address) = target {
            self.select_now(address, window, cx);
            return;
        }
        self.cleanup_scratch_generation(cx);
        self.record_history_switch(&target);
        self.save_generation = self.save_generation.wrapping_add(1);
        self.generation_preview_load = self.generation_preview_load.wrapping_add(1);
        self.saving = false;
        self.generation_busy = false;
        self.cancel_card_load();
        self.pending_card = None;
        self.pending_selection = None;
        if let Some(node) = self.generation_node_id() {
            self.clear_node_prompt_draft(&node, cx);
        }
        self.close_prompt_help(None, cx);
        self.selected = None;
        self.selected_variant = None;
        self.selected_media.clear();
        self.media_rename = None;
        self.relinking = None;
        self.relink_group = None;
        self.relink_target = None;
        self.conflict = None;
        self.conflict_compare = false;
        self.error = None;
        self.renaming = false;
        self.rename_error = None;
        self.identity_expanded = false;
        self.generation_preview = None;
        self.generation_preview_expanded = false;
        self.last_saved_name.clear();
        self.last_saved_aliases.clear();
        self.last_saved_description.clear();
        self.last_saved_variant_name.clear();
        self.media_title_saving = false;
        self.media_title_generation = self.media_title_generation.wrapping_add(1);
        self.name_input.update(cx, |input, cx| {
            input.set_value("", window, cx);
        });
        self.alias_input.update(cx, |input, cx| {
            input.set_value("", window, cx);
        });
        self.rename_input.update(cx, |input, cx| {
            input.set_value("", window, cx);
        });
        self.set_description("", window, cx);
        match target {
            SemanticInspectorTarget::Media { node, title, path } => {
                let workspace_path = app::WorkspacePath::parse(&path).ok();
                let asset_type = media_asset_type(&path);
                let generation = workspace_path
                    .as_ref()
                    .and_then(|path| generation_source_for_media(self.app_state.read(cx), path));
                let cached = self.media_cache.get(&path).cloned();
                self.media_title_input.update(cx, |input, cx| {
                    input.set_value(title.clone(), window, cx);
                });
                let card = MediaCardSelection {
                    node,
                    title,
                    path,
                    workspace_path: workspace_path.clone(),
                    asset_type,
                    details: cached.clone(),
                    loading: workspace_path.is_some() && cached.is_none(),
                    error: None,
                    prompt_expanded: false,
                    generation,
                };
                self.canvas_card = Some(CanvasCardSelection::Media(Box::new(card)));
                if let Some(path) = workspace_path {
                    self.load_media_details(path, cached, window, cx);
                }
                self.snapshot_version = self.app_state.read(cx).semantic_snapshot_version();
            }
            SemanticInspectorTarget::Scene { title, src } => {
                self.canvas_card = Some(CanvasCardSelection::Scene(SceneCardSelection {
                    title,
                    src,
                }));
                self.card_load = self.card_load.wrapping_add(1);
                self.snapshot_version = self.app_state.read(cx).semantic_snapshot_version();
            }
            SemanticInspectorTarget::Address(_) => return,
        }
        self.sync_generation_ticker(cx);
        cx.notify();
    }

    fn current_target(&self) -> Option<SemanticInspectorTarget> {
        match &self.canvas_card {
            Some(CanvasCardSelection::Media(card)) => Some(SemanticInspectorTarget::Media {
                node: card.node.clone(),
                title: card.title.clone(),
                path: card.path.clone(),
            }),
            Some(CanvasCardSelection::Scene(card)) => Some(SemanticInspectorTarget::Scene {
                title: card.title.clone(),
                src: card.src.clone(),
            }),
            None => self
                .selected
                .clone()
                .map(SemanticInspectorTarget::Address),
        }
    }

    fn record_history_switch(&mut self, target: &SemanticInspectorTarget) {
        let previous = self.current_target();
        if previous.as_ref() == Some(target) {
            self.pending_history = None;
            return;
        }
        match self.pending_history.take() {
            Some(HistoryDirection::Back) => {
                if let Some(index) = self
                    .history_back
                    .iter()
                    .rposition(|entry| entry == target)
                {
                    self.history_back.truncate(index);
                }
                if let Some(previous) = previous {
                    push_history_entry(&mut self.history_forward, previous);
                }
            }
            Some(HistoryDirection::Forward) => {
                if let Some(index) = self
                    .history_forward
                    .iter()
                    .rposition(|entry| entry == target)
                {
                    self.history_forward.truncate(index);
                }
                if let Some(previous) = previous {
                    push_history_entry(&mut self.history_back, previous);
                }
            }
            None => {
                if let Some(previous) = previous {
                    push_history_entry(&mut self.history_back, previous);
                }
                self.history_forward.clear();
            }
        }
    }

    fn navigate_history(
        &mut self,
        direction: HistoryDirection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.conflict.is_some() {
            return;
        }
        let snapshot = self.app_state.read(cx).semantic_snapshot().cloned();
        let target = match direction {
            HistoryDirection::Back => {
                nearest_valid_history_target(&self.history_back, snapshot.as_deref()).cloned()
            }
            HistoryDirection::Forward => {
                nearest_valid_history_target(&self.history_forward, snapshot.as_deref()).cloned()
            }
        };
        let Some(target) = target else {
            return;
        };
        if self.current_target().as_ref() == Some(&target) {
            return;
        }
        self.pending_history = Some(direction);
        self.apply_generation_edits(window, cx);
        self.switch_target(target, window, cx);
        cx.notify();
    }

    pub fn go_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.navigate_history(HistoryDirection::Back, window, cx);
    }

    pub fn go_forward(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.navigate_history(HistoryDirection::Forward, window, cx);
    }

    pub(crate) fn clear_project_memory(&mut self) {
        self.history_back.clear();
        self.history_forward.clear();
        self.pending_history = None;
        self.generation_sources.clear();
        self.canvas_names.clear();
    }

    pub fn remember_generation_source(
        &mut self,
        node: String,
        source_entity: Option<String>,
        source_variant: Option<String>,
    ) {
        if let Some(source_entity) = source_entity {
            self.generation_sources
                .insert(node, (source_entity, source_variant));
        }
    }

    fn generation_source_target(
        &self,
        row: &app::SymbolRow,
        snapshot: &app::SemanticSnapshot,
        cx: &App,
    ) -> Option<SemanticInspectorTarget> {
        if let Some((entity, variant)) = self.generation_sources.get(row.root().as_str()) {
            let target = variant
                .as_deref()
                .filter(|variant| *variant != "default")
                .map(|variant| format!("{entity}/{variant}"))
                .filter(|address| snapshot.resolve_row(address).is_some())
                .unwrap_or_else(|| entity.clone());
            if snapshot.resolve_row(&target).is_some() {
                return Some(SemanticInspectorTarget::Address(target));
            }
        }
        let prompt = self
            .prompt_editor
            .as_ref()
            .map(|editor| editor.read(cx).source_text().to_owned())
            .or_else(|| row.generation_prompt().map(str::to_owned))?;
        for source in reference_addresses(&prompt) {
            let Ok(resolved) = snapshot.resolve_reference(&source) else {
                continue;
            };
            match resolved.category() {
                app::SymbolCategory::Entity | app::SymbolCategory::Variant => {
                    let address = resolved.address();
                    if snapshot.resolve_row(address).is_some() {
                        return Some(SemanticInspectorTarget::Address(address.to_owned()));
                    }
                    if let Some(root) = resolved
                        .source_symbol()
                        .map(|symbol| symbol.as_str())
                        .filter(|root| snapshot.resolve_row(root).is_some())
                    {
                        return Some(SemanticInspectorTarget::Address(root.to_owned()));
                    }
                }
                app::SymbolCategory::Project
                | app::SymbolCategory::Media
                | app::SymbolCategory::GenerationNode
                | app::SymbolCategory::Document
                | app::SymbolCategory::Section
                | app::SymbolCategory::TimeMarker => {}
                _ => {}
            }
        }
        None
    }

    fn refresh_media_card(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh_selected_media_generation(cx);
        let Some(CanvasCardSelection::Media(card)) = &mut self.canvas_card else {
            return;
        };
        let Some(path) = card.workspace_path.clone() else {
            cx.notify();
            return;
        };
        let cached = card.details.clone();
        self.load_media_details(path, cached, window, cx);
        cx.notify();
    }

    fn refresh_selected_media_generation(&mut self, cx: &mut Context<Self>) {
        let Some(CanvasCardSelection::Media(card)) = &mut self.canvas_card else {
            return;
        };
        let Some(path) = card.workspace_path.as_ref() else {
            return;
        };
        let next = generation_source_for_media(self.app_state.read(cx), path);
        if card.generation != next {
            card.generation = next;
            cx.notify();
        }
    }

    fn load_media_details(
        &mut self,
        path: app::WorkspacePath,
        cached: Option<app::MediaFileInfo>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(cancel) = self.card_cancel.take() {
            cancel.cancel();
        }
        let cancel = CancellationToken::new();
        self.card_cancel = Some(cancel.clone());
        self.card_load = self.card_load.wrapping_add(1);
        let token = self.card_load;
        let handle = self.app_state.read(cx).handle().clone();
        let known_revision = cached.and_then(|details| details.revision().cloned());
        cx.spawn_in(window, async move |this, cx| {
            let result = handle
                .inspect_media_file(&path, known_revision, cancel)
                .await;
            let Some(this) = this.upgrade() else {
                return;
            };
            if let Err(error) = this.update_in(cx, |inspector, window, cx| {
                if inspector.card_load != token {
                    return;
                }
                let Some(CanvasCardSelection::Media(card)) = &mut inspector.canvas_card else {
                    return;
                };
                if card.path != path.as_str() {
                    return;
                }
                match result {
                    Ok(Some(info)) => {
                        inspector
                            .media_cache
                            .insert(card.path.clone(), info.clone());
                        card.details = Some(info);
                        card.loading = false;
                        card.error = None;
                    }
                    Ok(None) => {}
                    Err(error) => {
                        card.loading = false;
                        card.error = Some(crate::i18n::localize_error(&error).message.into());
                    }
                }
                window.refresh();
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "inspector media details update failed");
            }
        })
        .detach();
    }

    fn cancel_card_load(&mut self) {
        if let Some(cancel) = self.card_cancel.take() {
            cancel.cancel();
        }
    }

    fn selected_generation_output_path(&self, cx: &App) -> Option<String> {
        let address = self.selected.as_deref()?;
        let snapshot = self.app_state.read(cx).semantic_snapshot()?;
        let row = self.row_for_scope(snapshot, address, cx)?;
        let key = app::NodeKey::new(row.scope().clone(), row.root().clone());
        let (output, _) = snapshot.core().output_media_in(&key)?;
        Some(workspace_media_path(output))
    }

    fn media_file_changed(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_generation_output_path(cx).as_deref() == Some(path) {
            self.generation_output_revision = self.generation_output_revision.wrapping_add(1);
            cx.notify();
        }
        let Some(CanvasCardSelection::Media(card)) = &self.canvas_card else {
            return;
        };
        if card.path != path {
            return;
        }
        let Some(workspace_path) = card.workspace_path.clone() else {
            return;
        };
        self.media_cache.remove(path);
        if let Some(CanvasCardSelection::Media(card)) = &mut self.canvas_card {
            card.loading = true;
            card.error = None;
        }
        self.load_media_details(workspace_path, None, window, cx);
    }

    fn reveal_workspace_media(
        &mut self,
        path: app::WorkspacePath,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn_in(window, async move |_this, cx| {
            if let Err(error) = handle.reveal_project_entry(&path).await
                && let Err(report) = cx.update(|_, cx| {
                    ErrorCenter::report("workspace.inspector.reveal_media", error, cx);
                })
            {
                logging::warn!(reason = ?report, "media reveal error window unavailable");
            }
        })
        .detach();
    }

    fn reveal_selected_media(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(CanvasCardSelection::Media(card)) = &self.canvas_card else {
            return;
        };
        let Some(path) = card.workspace_path.clone() else {
            return;
        };
        self.reveal_workspace_media(path, window, cx);
    }

    fn preview_selected_media(&mut self, cx: &mut Context<Self>) {
        let Some(CanvasCardSelection::Media(card)) = &self.canvas_card else {
            return;
        };
        cx.emit(SemanticInspectorEvent::PreviewMedia {
            node: card.node.clone(),
        });
    }

    fn select_now(&mut self, address: String, window: &mut Window, cx: &mut Context<Self>) {
        let snapshot = self.app_state.read(cx).semantic_snapshot().cloned();
        let variant = snapshot
            .as_ref()
            .and_then(|snapshot| variant_selection(snapshot, &address));
        let selected_row = snapshot
            .as_ref()
            .and_then(|snapshot| self.row_for_scope(snapshot, &address, cx));
        let keep_scratch = self.scratch_generation.as_ref().is_some_and(|state| {
            selected_row.is_some_and(|row| {
                row.category() == app::SymbolCategory::Entity
                    && row.root() == &state.entity
                    && variant
                        .as_deref()
                        .and_then(|variant| SymbolId::parse(variant).ok())
                        .as_ref()
                        == Some(&state.variant)
            })
        });
        if !keep_scratch {
            self.cleanup_scratch_generation(cx);
        }
        self.record_history_switch(&SemanticInspectorTarget::Address(address.clone()));
        self.save_generation = self.save_generation.wrapping_add(1);
        self.generation_preview_load = self.generation_preview_load.wrapping_add(1);
        self.saving = false;
        self.generation_busy = false;
        self.cancel_card_load();
        self.canvas_card = None;
        self.pending_card = None;
        self.pending_selection = None;
        self.project_id_expanded = false;
        self.identity_expanded = false;
        self.generation_advanced_params_expanded = false;
        self.generation_preview = None;
        self.generation_preview_expanded = false;
        self.selected = Some(address);
        self.selected_variant = variant;
        self.selected_media.clear();
        self.media_rename = None;
        self.media_title_saving = false;
        self.media_title_generation = self.media_title_generation.wrapping_add(1);
        self.relinking = None;
        self.relink_group = None;
        self.relink_target = None;
        self.conflict = None;
        self.conflict_compare = false;
        self.error = None;
        self.renaming = false;
        self.rename_error = None;
        self.sync_from_snapshot(window, cx);
        self.sync_generation_ticker(cx);
        cx.notify();
    }

    fn description_dirty(&self, cx: &App) -> bool {
        self.selected.is_some()
            && self.selected_variant.is_some()
            && !self.updating_inputs
            && self.description_input.read(cx).value().to_string().trim()
                != self.last_saved_description.trim()
    }

    pub fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cleanup_scratch_generation(cx);
        if let Some(node) = self.generation_node_id() {
            self.clear_node_prompt_draft(&node, cx);
        }
        self.close_prompt_help(None, cx);
        self.save_generation = self.save_generation.wrapping_add(1);
        self.saving = false;
        self.cancel_card_load();
        self.selected = None;
        self.canvas_card = None;
        self.pending_card = None;
        self.media_cache.clear();
        self.card_load = self.card_load.wrapping_add(1);
        self.selected_variant = None;
        self.selected_media.clear();
        self.media_rename = None;
        self.media_title_saving = false;
        self.media_title_generation = self.media_title_generation.wrapping_add(1);
        self.broken_references.clear();
        self.relinking = None;
        self.relink_group = None;
        self.relink_target = None;
        self.conflict = None;
        self.conflict_compare = false;
        self.pending_selection = None;
        self.pending_history = None;
        self.project_id_expanded = false;
        self.identity_expanded = false;
        self.generation_preview_expanded = false;
        self.last_saved_name.clear();
        self.last_saved_aliases.clear();
        self.last_saved_description.clear();
        self.description_source = None;
        self.last_saved_variant_name.clear();
        self.reset_generation_form();
        self.error = None;
        self.renaming = false;
        self.rename_error = None;
        self.name_input.update(cx, |input, cx| {
            input.set_value("", window, cx);
        });
        self.alias_input.update(cx, |input, cx| {
            input.set_value("", window, cx);
        });
        self.rename_input.update(cx, |input, cx| {
            input.set_value("", window, cx);
        });
        self.set_description("", window, cx);
        self.reset_thumbnails(cx);
        self.sync_generation_ticker(cx);
        cx.notify();
    }

    fn reset_thumbnails(&mut self, cx: &mut Context<Self>) {
        self.media_preview_request = None;
        self.thumbnails.update(cx, |cache, cx| cache.clear(cx));
    }

    fn reset_generation_form(&mut self) {
        self.generation_preview_load = self.generation_preview_load.wrapping_add(1);
        self.preview_timer = None;
        self.clear_title_card_preview();
        self.generation_node = None;
        self.generation_recipe = None;
        self.generation_preview = None;
        self.generation_preview_expanded = false;
        self.prompt_editor_expanded = false;
        self.generation_schema = None;
        self.generation_param_inputs.clear();
        self._generation_param_subscriptions.clear();
        self.generation_schema_loading = false;
        self.generation_schema_error = None;
        self.generation_busy = false;
        self.generation_error = None;
        self.generation_kind = None;
        self.generation_params_expanded = true;
        self.generation_advanced_params_expanded = false;
        self.incompatible_params.clear();
        self.inputs_frame_editor = None;
        self.inputs_error = None;
        self.pending_inputs_focus = None;
        self.prompt_mention.clear();
        self.prompt_editor = None;
        self.prompt_editor_bounds.set(None);
        self.prompt_subscription = None;
        self.prompt_help_bar = None;
        self.prompt_help_subscription = None;
        self.prompt_help_observation = None;
        self.proposal_diff_editor = None;
        self.proposal_diff_visible = false;
        self.programmatic_prompt = None;
    }

    pub fn selected_address(&self) -> Option<&str> {
        self.selected.as_deref()
    }

    pub fn has_selection(&self) -> bool {
        self.selected.is_some() || self.canvas_card.is_some()
    }

    pub fn selected_variant(&self) -> Option<&str> {
        self.selected_variant.as_deref()
    }

    pub fn set_current_canvas(
        &mut self,
        canvas: Option<Arc<CanvasDocument>>,
        cx: &mut Context<Self>,
    ) {
        let unchanged = match (&self.current_canvas, &canvas) {
            (Some(current), Some(next)) => Arc::ptr_eq(current, next),
            (None, None) => true,
            _ => false,
        };
        if unchanged {
            return;
        }
        if let Some(document) = canvas.as_deref() {
            if let Ok(id) = app::SymbolId::parse(document.id()) {
                self.canvas_names
                    .insert(id, document.name().to_owned());
            }
        }
        self.current_canvas = canvas;
        if let Some(bar) = self.prompt_help_bar.clone() {
            let canvas = self.current_canvas.clone();
            bar.update(cx, |bar, cx| bar.set_canvas(canvas, cx));
        }
        if self.prompt_editor.is_some() {
            self.refresh_generation_references(cx);
            self.refresh_prompt_mention(cx);
            cx.notify();
        }
    }

    pub fn set_run_bar(&mut self, run_bar: Option<Entity<RunBar>>, cx: &mut Context<Self>) {
        let current = self.run_bar.as_ref().map(|run_bar| run_bar.entity_id());
        let next = run_bar.as_ref().map(|run_bar| run_bar.entity_id());
        if current == next {
            return;
        }
        self._run_bar_subscription = run_bar
            .as_ref()
            .map(|run_bar| cx.observe(run_bar, |_, _, cx| cx.notify()));
        self.run_bar = run_bar;
        cx.notify();
    }

    pub fn set_canvas_media(&mut self, media: Vec<CanvasMediaNode>, cx: &mut Context<Self>) {
        if self.canvas_media == media {
            return;
        }
        self.canvas_media = media;
        let mut title = None;
        if let Some(CanvasCardSelection::Media(card)) = &mut self.canvas_card
            && let Some(node) = self
                .canvas_media
                .iter()
                .find(|node| node.node() == card.node)
        {
            card.title = node.title().to_owned();
            if !self.media_title_saving {
                title = Some(card.title.clone());
            }
        }
        if let Some(title) = title {
            let input = self.media_title_input.clone();
            let window_handle = self.window_handle;
            cx.spawn(async move |_this, cx| {
                if let Err(error) = window_handle.update(cx, |_, window, cx| {
                    let focused = input.read(cx).focus_handle(cx).is_focused(window);
                    if !focused && input.read(cx).value() != title {
                        input.update(cx, |input, cx| input.set_value(title.clone(), window, cx));
                    }
                }) {
                    logging::warn!(reason = ?error, "inspector media title window unavailable");
                }
            })
            .detach();
        }
        self.refresh_generation_references(cx);
        cx.notify();
    }

    fn cancel_media_title(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.media_title_saving {
            return;
        }
        let Some(CanvasCardSelection::Media(card)) = &self.canvas_card else {
            return;
        };
        let title = card.title.clone();
        self.media_title_input.update(cx, |input, cx| {
            input.set_value(title, window, cx);
        });
        cx.notify();
    }

    fn commit_media_title(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.media_title_saving {
            return;
        }
        let Some(CanvasCardSelection::Media(card)) = &self.canvas_card else {
            return;
        };
        let node = card.node.clone();
        let path = card.path.clone();
        let current_title = card.title.clone();
        let filename = self
            .canvas_media
            .iter()
            .find(|media| media.node() == node)
            .map(|media| media.filename().to_owned())
            .unwrap_or_else(|| path.rsplit('/').next().unwrap_or(path.as_str()).to_owned());
        let input = self.media_title_input.read(cx).value().trim().to_owned();
        let next_title = if input.is_empty() {
            filename
        } else {
            input.clone()
        };
        if next_title == current_title.trim() {
            if self.media_title_input.read(cx).value() != current_title {
                self.media_title_input.update(cx, |input, cx| {
                    input.set_value(current_title, window, cx);
                });
                cx.notify();
            }
            return;
        }
        self.media_title_input.update(cx, |state, cx| {
            state.set_value(next_title.clone(), window, cx);
        });
        let Some(canvas) = self.app_state.read(cx).active_canvas() else {
            self.cancel_media_title(window, cx);
            return;
        };
        let Ok(node_id) = app::NodeId::parse(&node) else {
            self.cancel_media_title(window, cx);
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        self.media_title_saving = true;
        self.media_title_generation = self.media_title_generation.wrapping_add(1);
        let generation = self.media_title_generation;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = handle
                .rename_media_node_label(canvas, node_id, input, CancellationToken::new())
                .await;
            if let Err(error) = this.update_in(cx, |inspector, window, cx| {
                if inspector.media_title_generation != generation {
                    return;
                }
                let current = inspector
                    .canvas_card
                    .as_ref()
                    .and_then(|card| match card {
                        CanvasCardSelection::Media(card)
                            if card.node == node && card.path == path =>
                        {
                            Some(card.title.clone())
                        }
                        _ => None,
                    });
                inspector.media_title_saving = false;
                let Some(title) = current else {
                    cx.notify();
                    return;
                };
                match result {
                    Ok(_) => {
                        if let Some(CanvasCardSelection::Media(card)) =
                            &mut inspector.canvas_card
                        {
                            card.title = next_title.clone();
                        }
                        inspector.media_title_input.update(cx, |state, cx| {
                            state.set_value(next_title.clone(), window, cx);
                        });
                        Toast::success(t!(
                            "workspace.inspector.media_renamed",
                            name = next_title
                        ))
                        .push(window, cx);
                    }
                    Err(error) => {
                        inspector.media_title_input.update(cx, |state, cx| {
                            state.set_value(title, window, cx);
                        });
                        ErrorCenter::report("workspace.inspector.rename_media", error, cx);
                    }
                }
                window.refresh();
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "inspector media rename update failed");
            }
        })
        .detach();
    }

    pub fn focus_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.name_input
            .update(cx, |input, cx| input.focus_handle(cx).focus(window, cx));
        cx.notify();
    }

    pub fn request_prompt_focus(
        &mut self,
        address: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pending_prompt_focus = Some(address.clone());
        if self.selected.as_deref() == Some(address.as_str())
            && let Some(editor) = self.prompt_editor.clone()
        {
            self.pending_prompt_focus = None;
            editor.update(cx, |editor, cx| editor.focus_handle(cx).focus(window, cx));
        }
        cx.notify();
    }

    pub fn request_inputs_focus(
        &mut self,
        address: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pending_inputs_focus = Some(address);
        self.open_pending_inputs_focus(window, cx);
        cx.notify();
    }

    fn open_pending_inputs_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(address) = self.pending_inputs_focus.clone() else {
            return;
        };
        if self.selected.as_deref() != Some(address.as_str()) {
            return;
        }
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned() else {
            return;
        };
        let Some(row) = self.row_for_scope(&snapshot, &address, cx).cloned() else {
            return;
        };
        let bindings = generation_input_bindings(&snapshot, &row);
        let Some(binding) = bindings.iter().find(|binding| {
            matches!(binding.role(), "first-frame" | "last-frame")
                && binding_target_is_video(&snapshot, row.scope(), binding.target())
        }) else {
            return;
        };
        let base = target_base_address(binding.target());
        let (mode, value) = match app::Target::parse(binding.target())
            .ok()
            .and_then(|target| target.selector())
        {
            Some(SelectorValue::Frame(index)) => (FrameInputMode::Frame, index.get().to_string()),
            Some(SelectorValue::Time(time)) => {
                (FrameInputMode::Time, time_editor_value(time.get()))
            }
            _ => (FrameInputMode::Time, "2.5s".to_owned()),
        };
        self.pending_inputs_focus = None;
        self.open_frame_editor(binding.role(), &base, mode, Some(value), window, cx);
    }

    fn try_consume_pending_prompt_focus(
        &mut self,
        address: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let should_focus = self
            .pending_prompt_focus
            .as_deref()
            .is_some_and(|pending| pending == address);
        if should_focus && let Some(editor) = self.prompt_editor.clone() {
            self.pending_prompt_focus = None;
            editor.update(cx, |editor, cx| editor.focus_handle(cx).focus(window, cx));
        }
    }

    fn scratch_entity_target(
        snapshot: &app::SemanticSnapshot,
        entity: &SymbolId,
        variant: &SymbolId,
    ) -> Option<ScratchEntityTarget> {
        let global = app::SymbolScope::Global;
        let entity_row = snapshot.resolve_row_in_scope(&global, entity.as_str())?;
        let entity_name = entity_row.display_name();
        let display_label = if variant.as_str() == "default" {
            entity_name.to_owned()
        } else {
            let variant_address = format!("{}/{}", entity.as_str(), variant.as_str());
            let variant_name = snapshot
                .resolve_row_in_scope(&global, &variant_address)
                .map(|row| row.display_name())
                .unwrap_or(variant.as_str());
            format!("{entity_name} · {variant_name}")
        };
        let taken = variants(snapshot, entity.as_str())
            .into_iter()
            .map(|(id, _)| id)
            .collect::<BTreeSet<_>>();
        let new_variant_id = unique_id("generated", "variant", &taken);
        let new_variant_id = SymbolId::parse(&new_variant_id).ok()?;
        let new_variant_name =
            t!("workspace.inspector.scratch_generation.new_variant_name").into_owned();
        Some(ScratchEntityTarget {
            entity: entity.clone(),
            variant: variant.clone(),
            display_label,
            new_variant: Some(ScratchNewVariantTarget {
                variant: new_variant_id,
                display_label: format!("{entity_name} · {new_variant_name}"),
                name: new_variant_name,
            }),
        })
    }

    fn cancel_scratch_task(&mut self, state: &ScratchGenerationState, cx: &mut Context<Self>) {
        let task = self
            .app_state
            .read(cx)
            .active_generation_task_id(state.node_key.id())
            .cloned();
        if let Some(task) = task {
            let handle = self.app_state.read(cx).handle().clone();
            if let Err(error) = handle.cancel(&task) {
                logging::warn!(
                    error.code = %error.code(),
                    "inspector scratch task cancel failed"
                );
            }
        }
    }

    fn cleanup_scratch_generation(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.scratch_generation.take() else {
            return;
        };
        self.sync_generation_ticker(cx);
        self.cancel_scratch_task(&state, cx);
        let handle = self.app_state.read(cx).handle().clone();
        if handle.project_epoch().is_err() {
            return;
        }
        let session = state.session;
        cx.spawn(async move |_this, _cx| {
            if let Err(error) = handle
                .delete_scratch_session(session, Default::default())
                .await
                && error.code().as_str() != "project_model.stale_plan"
            {
                logging::warn!(
                    error.code = %error.code(),
                    "inspector scratch cleanup failed"
                );
            }
        })
        .detach();
    }

    fn attach_scratch_generation(
        &mut self,
        entity: SymbolId,
        variant: SymbolId,
        session: String,
        node_key: app::NodeKey,
        recipe: GenerationRecipe,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prompt_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(
                    t!("workspace.inspector.scratch_generation.prompt_placeholder").into_owned(),
                )
                .auto_grow(3, 8)
        });
        prompt_input.update(cx, |input, cx| {
            input.set_value(recipe.prompt().to_owned(), window, cx);
        });
        let params_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(t!("workspace.inspector.generation.params_placeholder").into_owned())
                .auto_grow(2, 4)
        });
        params_input.update(cx, |input, cx| {
            input.set_value(recipe.params_text(), window, cx);
        });
        let params_subscription = cx.subscribe_in(
            &params_input,
            window,
            |inspector, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    inspector.on_scratch_params_input_changed(window, cx);
                }
                cx.notify();
            },
        );
        let app_state = self.app_state.clone();
        let candidate_strip =
            cx.new(|cx| CandidateStrip::new(app_state, node_key.clone(), cx));
        let target = self
            .app_state
            .read(cx)
            .semantic_snapshot()
            .and_then(|snapshot| Self::scratch_entity_target(&snapshot, &entity, &variant));
        let inspector_weak = cx.weak_entity();
        candidate_strip.update(cx, |strip, cx| {
            strip.set_source_entity_hint(Some((entity.clone(), variant.clone())), cx);
            strip.set_scratch_entity_target(target, cx);
            strip.set_open_trash_handler(
                move |_, cx| {
                    if let Some(inspector) = inspector_weak.upgrade() {
                        inspector.update(cx, |_, cx| {
                            cx.emit(SemanticInspectorEvent::OpenTrash);
                        });
                    }
                },
                cx,
            );
        });
        self.scratch_generation = Some(ScratchGenerationState {
            entity,
            variant,
            session,
            node_key,
            recipe,
            prompt_input,
            params_input,
            candidate_strip,
            busy: false,
            error: None,
            schema: None,
            schema_inputs: BTreeMap::new(),
            schema_subscriptions: Vec::new(),
            incompatible_params: BTreeSet::new(),
            schema_loading: false,
            schema_error: None,
            schema_token: 0,
            schema_reset_pending: false,
            advanced_params_expanded: false,
            _params_subscription: Some(params_subscription),
        });
        self.sync_scratch_generation_selects(window, cx);
        self.refresh_scratch_generation_schema(false, window, cx);
        self.sync_generation_ticker(cx);
    }

    fn generate_image_for_selected_entity(
        &mut self,
        include_default_primary_ref: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.saving {
            return;
        }
        if self.description_dirty(cx) {
            self.commit_description(window, cx);
        }
        let handle = self.app_state.read(cx).handle().clone();
        let Ok(epoch) = handle.project_epoch() else {
            return;
        };
        let Ok(snapshot) = handle.semantic_snapshot() else {
            return;
        };
        let Some(selected) = self.selected.clone() else {
            return;
        };
        let Some(row) = self.row_for_scope(&snapshot, &selected, cx) else {
            return;
        };
        if row.category() != app::SymbolCategory::Entity
            || row.entity_kind() == Some(app::EntityKind::Voice)
        {
            return;
        }
        let entity_id = row.root().clone();
        let variant_str = self
            .selected_variant
            .clone()
            .unwrap_or_else(|| "default".to_owned());
        let Ok(variant_id) = SymbolId::parse(&variant_str) else {
            return;
        };
        if self
            .scratch_generation
            .as_ref()
            .is_some_and(|state| state.entity == entity_id && state.variant == variant_id)
        {
            return;
        }
        self.cleanup_scratch_generation(cx);
        let desc_ref = if variant_str == "default" {
            format!("@{{{}#desc}}", entity_id.as_str())
        } else {
            format!("@{{{}/{}#desc}}", entity_id.as_str(), variant_id.as_str())
        };
        let model = snapshot
            .manifest()
            .model_defaults()
            .get(app::ModelTask::Image)
            .map(|selection| {
                app::SemanticGenerationModel::explicit(selection.provider(), selection.model())
            })
            .or_else(|| {
                self.generation_choices
                    .iter()
                    .find(|choice| choice.kind == GenerationKind::Image)
                    .map(|choice| {
                        app::SemanticGenerationModel::explicit(
                            choice.provider.clone(),
                            choice.model.clone(),
                        )
                    })
            })
            .unwrap_or(app::SemanticGenerationModel::Inherit);
        let mut request = app::SemanticGenerationNodeRequest::new(
            epoch,
            format!(
                "{} {}",
                row.display_name(),
                t!("canvas.semantic.generation.image")
            ),
            GenerationKind::Image,
        )
        .with_model(model)
        .with_prompt(desc_ref)
        .with_source_entity(entity_id.clone(), variant_id.clone());
        if include_default_primary_ref && variant_str != "default" {
            request = request.with_input(app::InputBinding::new(
                "reference-image",
                format!("{}/default#image", entity_id.as_str()),
            ));
        }
        let session = app::SessionId::new().as_str().to_owned();
        let origin = self.saved_origin(cx);
        self.saving = true;
        self.error = None;
        cx.notify();
        let session_for_cleanup = session.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = async {
                let receipt = handle
                    .create_generation_node(
                        request,
                        app::SemanticNodeTarget::scratch(session.clone()),
                        None,
                        Default::default(),
                    )
                    .await?;
                let snapshot = handle.semantic_snapshot()?;
                let recipe = snapshot
                    .core()
                    .row_in_scope(receipt.key().scope(), receipt.id().as_str())
                    .and_then(GenerationRecipe::from_row)
                    .ok_or_else(|| {
                        app::AppError::builder(app::ErrorCode::from_static(
                            "project_model.invalid_schema",
                        ))
                        .build()
                    })?;
                Ok((receipt, recipe))
            }
            .await;
            if let Err(error) = this.update_in(cx, |inspector, window, cx| {
                if !inspector.origin_matches(&origin, cx) {
                    let handle = inspector.app_state.read(cx).handle().clone();
                    if result.is_ok() {
                        cx.spawn(async move |_this, _cx| {
                            if let Err(error) = handle
                                .delete_scratch_session(
                                    session_for_cleanup,
                                    Default::default(),
                                )
                                .await
                            {
                                logging::warn!(
                                    error.code = %error.code(),
                                    "inspector scratch abandon cleanup failed"
                                );
                            }
                        })
                        .detach();
                    }
                    return;
                }
                inspector.saving = false;
                match result {
                    Ok((receipt, recipe)) => {
                        inspector.attach_scratch_generation(
                            entity_id.clone(),
                            variant_id.clone(),
                            session.clone(),
                            receipt.key().clone(),
                            recipe,
                            window,
                            cx,
                        );
                        inspector.regenerate_scratch_generation(window, cx);
                    }
                    Err(error) => {
                        inspector.error = Some(crate::i18n::localize_error(&error).message.into());
                    }
                }
                window.refresh();
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "inspector scratch generation create update failed");
            }
        })
        .detach();
    }

    fn scratch_generation_selected(&self, cx: &App) -> bool {
        let Some(state) = self.scratch_generation.as_ref() else {
            return false;
        };
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot() else {
            return false;
        };
        let Some(address) = self.selected.as_deref() else {
            return false;
        };
        let Some(row) = self.row_for_scope(snapshot, address, cx) else {
            return false;
        };
        let selected_variant = self
            .selected_variant
            .as_deref()
            .and_then(|variant| SymbolId::parse(variant).ok());
        row.category() == app::SymbolCategory::Entity
            && row.root() == &state.entity
            && selected_variant.as_ref() == Some(&state.variant)
    }

    fn select_scratch_provider(
        &mut self,
        provider: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(current_provider) = self
            .scratch_generation
            .as_ref()
            .map(|state| state.recipe.provider().to_owned())
        else {
            return;
        };
        if provider == current_provider {
            return;
        }
        let model = generation_model_options(
            &self.generation_choices,
            GenerationKind::Image,
            &provider,
            "",
        )
        .into_iter()
        .next()
        .map(|(model, _)| model)
        .unwrap_or_default();
        self.apply_scratch_model_choice(provider, model, window, cx);
    }

    fn select_scratch_model(
        &mut self,
        provider: String,
        model: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((current_provider, current_model)) =
            self.scratch_generation.as_ref().map(|state| {
                (
                    state.recipe.provider().to_owned(),
                    state.recipe.model().to_owned(),
                )
            })
        else {
            return;
        };
        if current_provider == provider && current_model == model {
            return;
        }
        self.apply_scratch_model_choice(provider, model, window, cx);
    }

    fn apply_scratch_model_choice(
        &mut self,
        provider: String,
        model: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.saving {
            return;
        }
        {
            let Some(state) = self.scratch_generation.as_mut() else {
                return;
            };
            state.recipe = state.recipe.with_model(&provider, &model);
            state.schema = None;
            state.schema_inputs.clear();
            state.schema_subscriptions.clear();
            state.incompatible_params.clear();
            state.schema_error = None;
            state.schema_loading = false;
            state.schema_reset_pending = false;
            state.error = None;
        }
        self.sync_scratch_generation_selects(window, cx);
        self.refresh_scratch_generation_schema(true, window, cx);
        cx.notify();
    }

    fn sync_scratch_generation_selects(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((provider, model)) = self.scratch_generation.as_ref().map(|state| {
            (
                state.recipe.provider().to_owned(),
                state.recipe.model().to_owned(),
            )
        }) else {
            return;
        };
        let kind = GenerationKind::Image;
        let provider_options = generation_provider_options(&self.generation_choices, kind, &provider);
        let provider_index = provider_options
            .iter()
            .position(|(id, _)| id.as_str() == provider.as_str())
            .map(|index| IndexPath::default().row(index));
        let selected_provider = self.provider_select.read(cx).selected_value().cloned();
        let provider_changed = select_options_changed(
            &self.provider_select_options,
            &provider_options,
            selected_provider.as_deref(),
            &provider,
        );
        if provider_changed {
            self.provider_select_options = provider_options.clone();
            let provider_choices = provider_options
                .into_iter()
                .map(|(id, label)| SettingsChoice::new(label, id))
                .collect::<Vec<_>>();
            self.provider_select.update(cx, |select, cx| {
                select.set_items(provider_choices, window, cx);
                select.set_selected_index(provider_index, window, cx);
            });
        }
        let model_options = generation_model_options(&self.generation_choices, kind, &provider, &model);
        let model_index = model_options
            .iter()
            .position(|(id, _)| id.as_str() == model.as_str())
            .map(|index| IndexPath::default().row(index));
        let selected_model = self.model_select.read(cx).selected_value().cloned();
        let model_changed = select_options_changed(
            &self.model_select_options,
            &model_options,
            selected_model.as_deref(),
            &model,
        );
        if model_changed {
            self.model_select_options = model_options.clone();
            let model_choices = model_options
                .into_iter()
                .map(|(id, label)| SettingsChoice::new(label, id))
                .collect::<Vec<_>>();
            self.model_select.update(cx, |select, cx| {
                select.set_items(model_choices, window, cx);
                select.set_selected_index(model_index, window, cx);
            });
        }
    }

    fn refresh_scratch_generation_schema(
        &mut self,
        reset_unsupported: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((node_key, provider, model, entity, variant)) =
            self.scratch_generation.as_ref().map(|state| {
                (
                    state.node_key.clone(),
                    state.recipe.provider().to_owned(),
                    state.recipe.model().to_owned(),
                    state.entity.clone(),
                    state.variant.clone(),
                )
            })
        else {
            return;
        };
        let has_node = self
            .app_state
            .read(cx)
            .handle()
            .semantic_snapshot()
            .ok()
            .is_some_and(|snapshot| {
                snapshot
                    .core()
                    .row_in_scope(node_key.scope(), node_key.id().as_str())
                    .is_some()
            });
        if !has_node || provider.trim().is_empty() || model.trim().is_empty() {
            let next_token = self.next_scratch_schema_generation.wrapping_add(1);
            if let Some(state) = self.scratch_generation.as_mut() {
                state.schema_token = next_token;
                state.schema = None;
                state.schema_inputs.clear();
                state.schema_subscriptions.clear();
                state.incompatible_params.clear();
                state.schema_loading = false;
                state.schema_error = None;
                state.schema_reset_pending = false;
            }
            self.next_scratch_schema_generation = next_token;
            return;
        }
        let next_token = self.next_scratch_schema_generation.wrapping_add(1);
        {
            let Some(state) = self.scratch_generation.as_mut() else {
                return;
            };
            if !reset_unsupported
                && state.schema_loading
                && state.recipe.provider() == provider.as_str()
                && state.recipe.model() == model.as_str()
            {
                return;
            }
            if !reset_unsupported
                && (state.schema_error.is_some()
                    || state.schema.as_ref().is_some_and(|schema| {
                        schema.provider() == provider.as_str()
                            && schema.model() == model.as_str()
                    }))
            {
                return;
            }
            state.schema_token = next_token;
            state.schema = None;
            state.schema_inputs.clear();
            state.schema_subscriptions.clear();
            state.incompatible_params.clear();
            state.schema_loading = true;
            state.schema_error = None;
            state.schema_reset_pending = reset_unsupported;
        }
        self.next_scratch_schema_generation = next_token;
        let token = next_token;
        let handle = self.app_state.read(cx).handle().clone();
        let request_provider = provider.clone();
        let request_model = model.clone();
        let receiver = crate::state::runtime::spawn(async move {
            handle
                .semantic_model_schema_for(node_key, request_provider, request_model)
                .await
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = match receiver.await {
                Ok(result) => result,
                Err(_) => Err(crate::state::runtime::runtime_unavailable()),
            };
            if let Err(report) = this.update_in(cx, |inspector, window, cx| {
                let mut notice: Option<SharedString> = None;
                let matched = {
                    let Some(state) = inspector.scratch_generation.as_mut() else {
                        return;
                    };
                    if state.schema_token != token
                        || state.entity != entity
                        || state.variant != variant
                    {
                        return;
                    }
                    state.schema_loading = false;
                    match result {
                        Ok(schema) => {
                            if reset_unsupported {
                                let raw = state.params_input.read(cx).value().to_string();
                                let base = state
                                    .recipe
                                    .clone()
                                    .with_params(parse_parameter_lines(&raw));
                                let (next, changes) =
                                    reset_parameters_for_schema(&base, &schema);
                                state.recipe = next;
                                if !changes.is_empty() {
                                    let text = state.recipe.params_text();
                                    state.params_input.update(cx, |input, cx| {
                                        input.set_value(text, window, cx);
                                    });
                                    notice = parameter_reset_notice(&changes);
                                }
                            }
                            state.schema = Some(schema);
                            state.schema_error = None;
                            state.schema_reset_pending = false;
                            true
                        }
                        Err(error) => {
                            state.schema = None;
                            state.schema_inputs.clear();
                            state.schema_subscriptions.clear();
                            state.incompatible_params.clear();
                            state.schema_error = Some(generation_error_text(&error));
                            state.schema_reset_pending = false;
                            false
                        }
                    }
                };
                if matched {
                    inspector.rebuild_scratch_schema_inputs(window, cx);
                }
                if let Some(notice) = notice {
                    Toast::info(notice).push(window, cx);
                }
                window.refresh();
                cx.notify();
            }) {
                logging::warn!(reason = ?report, "scratch generation schema update failed");
            }
        })
        .detach();
    }

    fn rebuild_scratch_schema_inputs(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(schema) = self
            .scratch_generation
            .as_ref()
            .and_then(|state| state.schema.clone())
        else {
            return;
        };
        let raw_text = self
            .scratch_generation
            .as_ref()
            .map(|state| state.params_input.read(cx).value().to_string())
            .unwrap_or_default();
        let recipe = self
            .scratch_generation
            .as_ref()
            .map(|state| state.recipe.clone())
            .unwrap_or_else(|| GenerationRecipe::new(schema.provider(), schema.model()));
        let parsed = parse_parameter_lines(&raw_text);
        let mut inputs = BTreeMap::new();
        let mut subscriptions = Vec::new();
        for field in schema.parameters() {
            let current = parsed
                .iter()
                .rev()
                .find(|(name, _)| name == field.key())
                .map(|(_, value)| value.clone())
                .or_else(|| {
                    recipe
                        .params
                        .iter()
                        .find(|(name, _)| name == field.key())
                        .map(|(_, value)| value.clone())
                })
                .or_else(|| field.default_value().map(str::to_owned))
                .unwrap_or_default();
            let placeholder = schema_placeholder(field);
            let input = cx.new(|cx| {
                let mut input = InputState::new(window, cx).placeholder(placeholder);
                input.set_value(current.clone(), window, cx);
                input
            });
            let subscription = cx.subscribe_in(
                &input,
                window,
                |inspector, _, event, window, cx| {
                    if matches!(event, InputEvent::Change) {
                        inspector.on_scratch_schema_input_changed(window, cx);
                    }
                    cx.notify();
                },
            );
            subscriptions.push(subscription);
            inputs.insert(field.key().to_owned(), input);
        }
        let unknown = if raw_text.trim().is_empty() {
            recipe
                .params
                .iter()
                .filter(|(name, _)| {
                    schema
                        .parameters()
                        .iter()
                        .all(|field| field.key() != name.as_str())
                        && !matches!(name.as_str(), "provider" | "model")
                })
                .cloned()
                .collect::<Vec<_>>()
        } else {
            unknown_parameter_entries(&schema, &raw_text)
        };
        let has_unknown = !unknown.is_empty();
        let mut entries = schema_parameter_entries(&schema, &inputs, cx);
        entries.extend(unknown);
        let canonical = format_parameter_entries(&entries);
        let Some(state) = self.scratch_generation.as_mut() else {
            return;
        };
        if has_unknown {
            state.advanced_params_expanded = true;
        }
        let params_focused = state.params_input.read(cx).focus_handle(cx).is_focused(window);
        state.schema_inputs = inputs;
        state.schema_subscriptions = subscriptions;
        if !params_focused {
            state.params_input.update(cx, |input, cx| {
                input.set_value(canonical.clone(), window, cx);
            });
        }
        let raw = state.params_input.read(cx).value().to_string();
        state.incompatible_params =
            incompatible_parameter_names(&schema, &state.schema_inputs, &raw, cx);
    }

    fn on_scratch_schema_input_changed(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(schema) = self
            .scratch_generation
            .as_ref()
            .and_then(|state| state.schema.clone())
        else {
            return;
        };
        let Some(state) = self.scratch_generation.as_mut() else {
            return;
        };
        let raw = state.params_input.read(cx).value().to_string();
        let unknown = unknown_parameter_entries(&schema, &raw);
        let mut entries = schema_parameter_entries(&schema, &state.schema_inputs, cx);
        entries.extend(unknown);
        let canonical = format_parameter_entries(&entries);
        if state.params_input.read(cx).value().to_string() != canonical {
            state.params_input.update(cx, |input, cx| {
                input.set_value(canonical.clone(), window, cx);
            });
        }
        let raw = state.params_input.read(cx).value().to_string();
        state.incompatible_params =
            incompatible_parameter_names(&schema, &state.schema_inputs, &raw, cx);
    }

    fn on_scratch_params_input_changed(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(schema) = self
            .scratch_generation
            .as_ref()
            .and_then(|state| state.schema.clone())
        else {
            return;
        };
        let raw = self
            .scratch_generation
            .as_ref()
            .map(|state| state.params_input.read(cx).value().to_string())
            .unwrap_or_default();
        let parsed = parse_parameter_lines(&raw);
        let Some(state) = self.scratch_generation.as_mut() else {
            return;
        };
        let inputs = state.schema_inputs.clone();
        for field in schema.parameters() {
            let value = parsed
                .iter()
                .rev()
                .find(|(name, _)| name == field.key())
                .map(|(_, value)| value.clone())
                .unwrap_or_default();
            if let Some(input) = inputs.get(field.key())
                && input.read(cx).value().trim().to_owned() != value
            {
                input.update(cx, |input, cx| input.set_value(value, window, cx));
            }
        }
        let raw = state.params_input.read(cx).value().to_string();
        state.incompatible_params =
            incompatible_parameter_names(&schema, &state.schema_inputs, &raw, cx);
    }

    fn scratch_schema_params(&self, cx: &App) -> Vec<(String, String)> {
        let Some(state) = self.scratch_generation.as_ref() else {
            return Vec::new();
        };
        let Some(schema) = state.schema.as_ref() else {
            let text = state.params_input.read(cx).value().to_string();
            return parse_parameter_lines(&text);
        };
        let mut params = schema_parameter_entries(schema, &state.schema_inputs, cx);
        let raw = state.params_input.read(cx).value().to_string();
        params.extend(unknown_parameter_entries(schema, &raw));
        params.retain(|(name, _)| !matches!(name.as_str(), "provider" | "model"));
        params
    }

    fn fix_scratch_incompatible_params(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(schema) = self
            .scratch_generation
            .as_ref()
            .and_then(|state| state.schema.clone())
        else {
            return;
        };
        let incompatible = self
            .scratch_generation
            .as_ref()
            .map(|state| state.incompatible_params.clone())
            .unwrap_or_default();
        if incompatible.is_empty() {
            return;
        }
        let Some(state) = self.scratch_generation.as_mut() else {
            return;
        };
        for field in schema.parameters() {
            if !incompatible.contains(field.key()) {
                continue;
            }
            if let Some(input) = state.schema_inputs.get(field.key()).cloned() {
                let value = field.default_value().unwrap_or_default().to_owned();
                input.update(cx, |input, cx| input.set_value(value, window, cx));
            }
        }
        let raw = state.params_input.read(cx).value().to_string();
        let unknown = unknown_parameter_entries(&schema, &raw)
            .into_iter()
            .filter(|(name, _)| !incompatible.contains(name))
            .collect::<Vec<_>>();
        let mut entries = schema_parameter_entries(&schema, &state.schema_inputs, cx);
        entries.extend(unknown);
        let text = format_parameter_entries(&entries);
        state.params_input.update(cx, |input, cx| {
            input.set_value(text.clone(), window, cx);
        });
        state.recipe = state.recipe.clone().with_params(entries);
        state.incompatible_params =
            incompatible_parameter_names(&schema, &state.schema_inputs, &text, cx);
        cx.notify();
    }

    fn scratch_generation_status(&self, cx: &App) -> Option<GenerationRunStatus> {
        let node = self.scratch_generation.as_ref()?.node_key.id().clone();
        let state = self.app_state.read(cx);
        if let Some(snapshot) = state.active_generation_task(&node) {
            let status = match snapshot.state() {
                app::TaskState::Queued => GenerationStatus::Queued,
                app::TaskState::Running => GenerationStatus::Running,
                _ => GenerationStatus::Running,
            };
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
            let cancelling = snapshot.cancellation_requested();
            return Some(GenerationRunStatus {
                status,
                elapsed: snapshot.elapsed(cx.background_executor().now()),
                progress,
                stage,
                cancellable: !cancelling,
                cancelling,
            });
        }
        if state.node_is_starting_generation(&node) || state.node_is_generating(&node) {
            return Some(GenerationRunStatus {
                status: GenerationStatus::Queued,
                elapsed: Duration::ZERO,
                progress: None,
                stage: None,
                cancellable: false,
                cancelling: false,
            });
        }
        None
    }

    fn scratch_generation_selection_unavailable(&self) -> bool {
        let Some(state) = self.scratch_generation.as_ref() else {
            return false;
        };
        let provider = state.recipe.provider();
        let model = state.recipe.model();
        !provider.trim().is_empty()
            && !model.trim().is_empty()
            && self.media_generation_choices_loaded
            && !self.generation_choices_loading
            && !self.generation_choices_pending
            && !self.generation_choices.iter().any(|choice| {
                choice.kind == GenerationKind::Image
                    && choice.provider.as_str() == provider
                    && choice.model.as_str() == model
            })
    }

    fn regenerate_scratch_generation(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.saving {
            return;
        }
        if self
            .scratch_generation
            .as_ref()
            .is_some_and(|state| state.schema_reset_pending)
        {
            return;
        }
        if self.scratch_generation.as_ref().is_some_and(|state| {
            state.recipe.provider().trim().is_empty() || state.recipe.model().trim().is_empty()
        }) {
            if let Some(state) = self.scratch_generation.as_mut() {
                state.error = Some(
                    t!("workspace.inspector.missing_default_model_title")
                        .into_owned()
                        .into(),
                );
            }
            cx.notify();
            return;
        }
        if self.scratch_generation_selection_unavailable() {
            if let Some(state) = self.scratch_generation.as_mut() {
                state.error = Some(
                    t!("semantic_diagnostics.project_model.model_unavailable")
                        .into_owned()
                        .into(),
                );
            }
            cx.notify();
            return;
        }
        let Some(state) = self.scratch_generation.as_ref() else {
            return;
        };
        let node_key = state.node_key.clone();
        let node_id = node_key.id().clone();
        if state.busy || self.app_state.read(cx).node_is_generating(&node_id) {
            return;
        }
        let prompt = state.prompt_input.read(cx).value().to_string();
        let params = self.scratch_schema_params(cx);
        let current = state.recipe.clone();
        let next = current.clone().with_prompt(&prompt).with_params(params);
        let baseline = self
            .app_state
            .read(cx)
            .semantic_snapshot()
            .and_then(|snapshot| {
                snapshot
                    .core()
                    .row_in_scope(node_key.scope(), node_key.id().as_str())
                    .and_then(GenerationRecipe::from_row)
            });
        let edit = generation_recipe_edit(baseline.as_ref().unwrap_or(&current), &next);
        let expected = self
            .app_state
            .read(cx)
            .semantic_snapshot()
            .and_then(|snapshot| {
                snapshot
                    .core()
                    .row_in_scope(node_key.scope(), node_key.id().as_str())
                    .and_then(|row| snapshot.text(row.file()))
                    .map(|source| app::FileRevision::from_bytes(source.as_bytes()))
            });
        if edit.is_some() && expected.is_none() {
            if let Some(state) = self.scratch_generation.as_mut() {
                state.error =
                    Some(t!("workspace.inspector.generation.project_unavailable").into());
            }
            cx.notify();
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        if let Some(state) = self.scratch_generation.as_mut() {
            state.recipe = next;
            state.busy = true;
            state.error = None;
        }
        self.app_state.update(cx, |state, cx| {
            state.begin_generation_start(node_id.clone(), cx);
        });
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            if let (Some(edit), Some(expected)) = (edit, expected)
                && let Err(error) = handle
                    .update_semantic_generation_recipe(node_key.clone(), edit, expected)
                    .await
            {
                if let Err(report) = this.update_in(cx, |inspector, window, cx| {
                    inspector.app_state.update(cx, |state, cx| {
                        state.end_generation_start(&node_id, cx);
                    });
                    if let Some(state) = inspector
                        .scratch_generation
                        .as_mut()
                        .filter(|state| state.node_key == node_key)
                    {
                        state.busy = false;
                        state.error = Some(generation_error_text(&error));
                    }
                    window.refresh();
                    cx.notify();
                }) {
                    logging::warn!(reason = ?report, "inspector scratch recipe update failed");
                }
                return;
            }
            let quote = crate::state::runtime::run_task(handle.plan_semantic_node(node_key.clone()))
                .await
                .unwrap_or_else(|_| Err(crate::state::runtime::runtime_unavailable()));
            let quote = match quote {
                Ok(quote) => quote,
                Err(error) => {
                    if let Err(report) = this.update_in(cx, |inspector, window, cx| {
                        inspector.app_state.update(cx, |state, cx| {
                            state.end_generation_start(&node_id, cx);
                        });
                        if let Some(state) = inspector
                            .scratch_generation
                            .as_mut()
                            .filter(|state| state.node_key == node_key)
                        {
                            state.busy = false;
                            state.error = Some(generation_error_text(&error));
                        }
                        window.refresh();
                        cx.notify();
                    }) {
                        logging::warn!(reason = ?report, "inspector scratch plan update failed");
                    }
                    return;
                }
            };
            if let Some(message) = plan_blocking_error(&quote) {
                if let Err(report) = this.update_in(cx, move |inspector, window, cx| {
                    inspector.app_state.update(cx, |state, cx| {
                        state.end_generation_start(&node_id, cx);
                    });
                    if let Some(state) = inspector
                        .scratch_generation
                        .as_mut()
                        .filter(|state| state.node_key == node_key)
                    {
                        state.busy = false;
                        state.error = Some(message);
                    }
                    window.refresh();
                    cx.notify();
                }) {
                    logging::warn!(
                        reason = ?report,
                        "inspector scratch plan blocked update failed"
                    );
                }
                return;
            }
            let task = match handle.run_semantic_plan(quote, app::CascadeMode::Single) {
                Ok(task) => task,
                Err(error) => {
                    if let Err(report) = this.update_in(cx, |inspector, window, cx| {
                        inspector.app_state.update(cx, |state, cx| {
                            state.end_generation_start(&node_id, cx);
                        });
                        if let Some(state) = inspector
                            .scratch_generation
                            .as_mut()
                            .filter(|state| state.node_key == node_key)
                        {
                            state.busy = false;
                            state.error = Some(generation_error_text(&error));
                        }
                        window.refresh();
                        cx.notify();
                    }) {
                        logging::warn!(reason = ?report, "inspector scratch run update failed");
                    }
                    return;
                }
            };
            let task_id = task.id().clone();
            if let Err(report) = this.update_in(cx, |inspector, _window, cx| {
                if let Some(state) = inspector
                    .scratch_generation
                    .as_mut()
                    .filter(|state| state.node_key == node_key)
                {
                    state.busy = false;
                }
                inspector.app_state.update(cx, |state, cx| {
                    state.end_generation_start(&node_id, cx);
                    state.register_generation_task(node_id.clone(), task_id.clone(), cx);
                });
                cx.notify();
            }) {
                logging::warn!(reason = ?report, "inspector scratch running update failed");
            }
            let result = crate::state::runtime::run_task(Ok(task))
                .await
                .unwrap_or_else(|_| Err(crate::state::runtime::runtime_unavailable()));
            if let Err(report) = this.update_in(cx, |inspector, window, cx| {
                inspector.app_state.update(cx, |state, cx| {
                    state.end_generation_start(&node_id, cx);
                    state.clear_generation_task(&node_id, &task_id, cx);
                });
                if let Some(state) = inspector
                    .scratch_generation
                    .as_mut()
                    .filter(|state| state.node_key == node_key)
                {
                    state.busy = false;
                    let strip = state.candidate_strip.clone();
                    match &result {
                        Ok(summary) => {
                            state.error = generation_summary_error(summary, &node_id);
                        }
                        Err(error) => {
                            state.error = Some(generation_error_text(error));
                        }
                    }
                    strip.update(cx, |strip, cx| strip.refresh(cx));
                }
                window.refresh();
                cx.notify();
            }) {
                logging::warn!(reason = ?report, "inspector scratch result update failed");
            }
        })
        .detach();
    }

    pub fn snapshot_seed_scratch_generation(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned() else {
            return;
        };
        let Some(selected) = self.selected.clone() else {
            return;
        };
        let Some(row) = self.row_for_scope(&snapshot, &selected, cx) else {
            return;
        };
        if row.category() != app::SymbolCategory::Entity {
            return;
        }
        let entity = row.root().clone();
        let Ok(variant) = SymbolId::parse(
            self.selected_variant
                .as_deref()
                .unwrap_or("default"),
        ) else {
            return;
        };
        let Ok(node_id) = SymbolId::parse("draft") else {
            return;
        };
        let Ok(session_scope) = project_model::SymbolScope::scratch("snapshot-inspector") else {
            return;
        };
        let node_key = app::NodeKey::new(session_scope, node_id);
        let recipe = GenerationRecipe::new("snapshot-media", "snapshot-image")
            .with_params(vec![("aspect-ratio".to_owned(), "16:9".to_owned())])
            .with_prompt(&format!(
                "@{{{}/{}#desc}} 雨夜回眸，电影剧照",
                entity.as_str(),
                variant.as_str()
            ));
        self.attach_scratch_generation(
            entity,
            variant,
            "snapshot-inspector".to_owned(),
            node_key,
            recipe,
            window,
            cx,
        );
        cx.notify();
    }

    pub(crate) fn scratch_generation_moved(&mut self, cx: &mut Context<Self>) {
        self.scratch_generation = None;
        self.sync_generation_ticker(cx);
    }

    pub(crate) fn scratch_generation_failed(
        &mut self,
        error: &app::AppError,
        cx: &mut Context<Self>,
    ) {
        if let Some(state) = self.scratch_generation.as_mut() {
            state.error = Some(crate::i18n::localize_error(error).message.into());
        }
        cx.notify();
    }

    pub(crate) fn generation_node_create_succeeded(
        &mut self,
        address: String,
        source_entity: Option<String>,
        source_variant: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.saving = false;
        self.error = None;
        self.remember_generation_source(address, source_entity, source_variant);
        cx.notify();
    }

    fn save_adopted_output_to_entity(
        &mut self,
        entity_id: SymbolId,
        variant_id: SymbolId,
        placement: app::EntityMediaPlacement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.saving {
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        let Ok(epoch) = handle.project_epoch() else {
            return;
        };
        let Ok(snapshot) = handle.semantic_snapshot() else {
            return;
        };
        let Some(node_address) = self.selected.clone() else {
            return;
        };
        let Ok(node_id) = SymbolId::parse(&node_address) else {
            return;
        };
        let node_key = self.generation_node_key(&node_id, cx);
        if snapshot.core().output_media_in(&node_key).is_none() {
            return;
        }
        let Some(entity_row) = snapshot.resolve_row(entity_id.as_str()) else {
            return;
        };
        let entity_file = entity_row.file().to_owned();
        self.saving = true;
        self.generation_error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = async {
                let result_path =
                    crate::state::app_state::result_path_for_node(&node_key, "json")?;
                let result_bytes = handle.read_project_file(&result_path).await?;
                let result_revision = app::FileRevision::from_bytes(&result_bytes);
                let entity_path = app::WorkspacePath::parse(&entity_file)?;
                let entity_bytes = handle.read_project_file(&entity_path).await?;
                let entity_revision = app::FileRevision::from_bytes(&entity_bytes);
                let target = app::EntityMediaTarget::new(
                    entity_id.clone(),
                    variant_id.clone(),
                    entity_revision,
                    placement,
                );
                let source = app::EntityImageSource::adopted_output(node_key, result_revision);
                let request = app::SaveEntityImageRequest::new(epoch, source, target);
                handle.save_entity_image(request, Default::default()).await
            }
            .await;
            if let Err(error) = this.update_in(cx, |inspector, window, cx| {
                inspector.saving = false;
                match result {
                    Ok(_) => {
                        Toast::success(t!("node.candidate.saved_to_entity").into_owned())
                            .push(window, cx);
                    }
                    Err(error) => {
                        inspector.generation_error =
                            Some(crate::i18n::localize_error(&error).message.into());
                    }
                }
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "save adopted output to entity update failed");
            }
        })
        .detach();
    }

    pub fn edit_name(
        &mut self,
        name: impl Into<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.name_input.update(cx, |input, cx| {
            input.set_value(name.into(), window, cx);
        });
        self.commit_name(window, cx);
    }

    pub fn add_alias_value(
        &mut self,
        alias: impl Into<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.alias_input.update(cx, |input, cx| {
            input.set_value(alias.into(), window, cx);
        });
        self.add_alias(window, cx);
    }

    pub fn set_category_value(
        &mut self,
        category: EntityCategory,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_category(category, window, cx);
    }

    pub fn begin_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.selected_row(cx) else {
            return;
        };
        self.renaming = true;
        self.rename_error = None;
        self.rename_input.update(cx, |input, cx| {
            input.set_value(row.root().as_str().to_owned(), window, cx);
        });
        cx.notify();
        self.rename_input
            .update(cx, |input, cx| input.focus_handle(cx).focus(window, cx));
    }

    pub fn cancel_rename(&mut self, cx: &mut Context<Self>) {
        self.renaming = false;
        self.rename_error = None;
        cx.notify();
    }

    pub fn rename_to(&mut self, new_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.renaming = true;
        self.rename_input.update(cx, |input, cx| {
            input.set_value(new_id.to_owned(), window, cx);
        });
        self.confirm_rename(window, cx);
    }

    pub fn edit_variant_name(
        &mut self,
        name: impl Into<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.variant_name_input.update(cx, |input, cx| {
            input.set_value(name.into(), window, cx);
        });
        self.commit_variant_name(window, cx);
    }

    pub fn edit_description(
        &mut self,
        description: impl Into<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_description(&description.into(), window, cx);
        self.commit_description(window, cx);
    }

    pub fn last_error(&self) -> Option<&SharedString> {
        self.error.as_ref().or(self.rename_error.as_ref())
    }

    pub fn is_saving(&self) -> bool {
        self.saving
    }

    fn save_state(&self, cx: &App) -> Option<(String, Hsla)> {
        let theme = cx.global::<AppTheme>();
        if self.conflict.is_some() {
            Some((
                t!("workspace.inspector.modified_by_assistant").into_owned(),
                theme.colors.status.warning,
            ))
        } else if self.saving {
            Some((
                t!("workspace.inspector.saving").into_owned(),
                theme.colors.text.muted,
            ))
        } else if self.description_dirty(cx) {
            Some((
                t!("workspace.inspector.unsaved").into_owned(),
                theme.colors.status.warning,
            ))
        } else {
            None
        }
    }

    pub fn generation_recipe(&self) -> Option<&GenerationRecipe> {
        self.generation_recipe.as_ref()
    }

    pub fn generation_incompatible_params(&self) -> &BTreeSet<String> {
        &self.incompatible_params
    }

    pub fn generation_preview(&self) -> Option<&GenerationPreview> {
        self.generation_preview.as_ref()
    }

    pub fn generation_preview_expanded(&self) -> bool {
        self.generation_preview_expanded
    }

    pub fn generation_schema(&self) -> Option<&app::SemanticModelSchema> {
        self.generation_schema.as_ref()
    }

    pub fn generation_parameter_value(&self, key: &str, cx: &App) -> Option<String> {
        self.generation_param_inputs
            .get(key)
            .map(|input| input.read(cx).value().to_string())
    }

    pub fn title_card_preview_requests(&self) -> u64 {
        self.title_card_preview_requests
    }

    pub fn title_card_preview_loading(&self) -> bool {
        self.title_card_preview
            .as_ref()
            .is_some_and(|preview| preview.loading)
    }

    pub fn title_card_preview_error_code(&self) -> Option<&str> {
        self.title_card_preview
            .as_ref()
            .and_then(|preview| preview.error.as_ref())
            .map(|error| error.code.as_str())
    }

    pub fn title_card_preview_request_seconds(&self) -> f64 {
        self.title_card_preview_request_seconds
    }

    pub fn title_card_preview_path(&self) -> Option<&Path> {
        self.title_card_preview
            .as_ref()
            .and_then(|preview| preview.path.as_deref())
    }

    pub fn title_card_preview_frame_ready(&self, window: &Window, cx: &App) -> bool {
        let Some(request) = self.title_card_preview_request(window, cx) else {
            return false;
        };
        self.thumbnails
            .read(cx)
            .presentation(&request)
            .image()
            .is_some()
    }

    pub fn generation_prompt_focused(&self, window: &Window, cx: &App) -> bool {
        self.prompt_editor
            .as_ref()
            .is_some_and(|editor| editor.read(cx).focus_handle(cx).is_focused(window))
    }

    pub fn render_selected_generation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.generate_selected(window, cx);
    }

    pub fn apply_title_card_preview_error(
        &mut self,
        error: &app::AppError,
        cx: &mut Context<Self>,
    ) {
        self.cancel_title_card_preview_request();
        let localized = crate::i18n::localize_error(error);
        let state = self.title_card_preview.get_or_insert_with(TitleCardPreviewState::default);
        state.loading = false;
        state.error = Some(TitleCardPreviewError {
            code: localized.code,
            message: SharedString::from(localized.message),
            detail: localized.external_quote.map(SharedString::from),
        });
        cx.notify();
    }

    fn is_title_card_recipe(&self) -> bool {
        self.generation_recipe.as_ref().is_some_and(|recipe| {
            local_title_card_model(recipe.provider(), recipe.model())
        })
    }

    fn title_card_schema_field(&self, key: &str) -> Option<&app::SemanticModelParameter> {
        self.generation_schema
            .as_ref()?
            .parameters()
            .iter()
            .find(|field| field.key() == key)
    }

    fn title_card_input(&self, key: &str) -> Option<Entity<InputState>> {
        self.generation_param_inputs.get(key).cloned()
    }

    fn title_card_current_value(&self, key: &str, cx: &App) -> String {
        if let Some(input) = self.generation_param_inputs.get(key) {
            return input.read(cx).value().trim().to_owned();
        }
        if let Some((_, value)) = self
            .generation_recipe
            .as_ref()
            .and_then(|recipe| recipe.params().iter().find(|(name, _)| name == key))
        {
            return value.clone();
        }
        if key == "ratio" {
            return self.title_card_default_ratio(cx);
        }
        self.title_card_schema_field(key)
            .and_then(|field| field.default_value())
            .unwrap_or_default()
            .to_owned()
    }

    fn title_card_default_ratio(&self, cx: &App) -> String {
        self.app_state
            .read(cx)
            .semantic_snapshot()
            .map(|snapshot| {
                snapshot
                    .manifest()
                    .creative_defaults()
                    .aspect_ratio()
                    .to_owned()
            })
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| "16:9".to_owned())
    }

    fn title_card_ratio_value(&self, cx: &App) -> String {
        let value = self.title_card_current_value("ratio", cx);
        if value.is_empty() {
            self.title_card_default_ratio(cx)
        } else {
            value
        }
    }

    fn title_card_aspect(&self, cx: &App) -> f32 {
        title_card_aspect_ratio(&self.title_card_ratio_value(cx))
    }

    fn title_card_preview_at_seconds(&self, cx: &App) -> f64 {
        let duration = self
            .title_card_current_value("duration", cx)
            .parse::<f64>()
            .ok()
            .filter(|value| value.is_finite() && *value > 0.0)
            .unwrap_or(5.0);
        (duration / 2.0).min(1.0)
    }

    fn title_card_field_error(
        &self,
        key: &str,
        value: &str,
        error_kind: TitleCardFieldKind,
        cx: &App,
    ) -> Option<SharedString> {
        if error_kind == TitleCardFieldKind::Color && normalize_title_card_color(value).is_none() {
            return Some(SharedString::from(
                t!("title_card.color.invalid").into_owned(),
            ));
        }
        let field = self.title_card_schema_field(key)?;
        (!parameter_value_compatible(field, value))
            .then(|| SharedString::from(parameter_invalid_message(field, value)))
    }

    fn title_card_values_valid(&self, cx: &App) -> bool {
        let Some(schema) = self.generation_schema.as_ref() else {
            return true;
        };
        for field in schema.parameters() {
            let Some(input) = self.generation_param_inputs.get(field.key()) else {
                continue;
            };
            let value = input.read(cx).value();
            if matches!(field.key(), "text_color" | "background_color")
                && normalize_title_card_color(&value).is_none()
            {
                return false;
            }
            if !parameter_value_compatible(field, &value) {
                return false;
            }
        }
        true
    }

    fn title_card_preview_request(
        &self,
        window: &Window,
        cx: &App,
    ) -> Option<ThumbnailRequest> {
        let path = self.title_card_preview.as_ref()?.path.as_ref()?.clone();
        if self
            .title_card_preview
            .as_ref()
            .is_some_and(|preview| preview.error.is_some())
        {
            return None;
        }
        let node = self.generation_node.as_deref().unwrap_or_default();
        let item = MediaItem::new(
            SharedString::from(format!("semantic-title-card-preview-{node}")),
            SharedString::from(t!("title_card.preview.label").into_owned()),
            app::AssetType::Image,
            MediaSource::LocalFile(path),
        );
        let aspect = self.title_card_aspect(cx);
        Some(ThumbnailRequest::new(
            item,
            gpui_kit::Size {
                width: px(TITLE_CARD_PREVIEW_WIDTH),
                height: px(TITLE_CARD_PREVIEW_WIDTH / aspect.max(0.01)),
            },
            window.scale_factor(),
            MediaFit::Contain,
            DecodeTier::Thumbnail,
        ))
    }

    fn cancel_title_card_preview_request(&mut self) {
        if let Some(cancel) = self.title_card_preview_cancel.take() {
            cancel.cancel();
        }
        self.title_card_preview_generation = self.title_card_preview_generation.wrapping_add(1);
    }

    fn clear_title_card_preview(&mut self) {
        self.cancel_title_card_preview_request();
        self.title_card_preview = None;
        self.title_card_refresh_token = self.title_card_refresh_token.wrapping_add(1);
        self.title_card_refresh_timer = None;
        self.title_card_source_signature = None;
        self.title_card_preview_after_save = false;
    }

    fn schedule_title_card_refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.title_card_refresh_token = self.title_card_refresh_token.wrapping_add(1);
        let token = self.title_card_refresh_token;
        let task = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(TITLE_CARD_DEBOUNCE).await;
            if let Err(error) = this.update_in(cx, |inspector, window, cx| {
                if inspector.title_card_refresh_token != token {
                    return;
                }
                inspector.title_card_after_debounce(window, cx);
            }) {
                logging::debug!(reason = ?error, "title card refresh debounce dropped");
            }
        });
        self.title_card_refresh_timer = Some(task);
    }

    fn title_card_after_debounce(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_title_card_recipe() || self.generation_node.is_none() {
            return;
        }
        if !self.title_card_values_valid(cx) {
            return;
        }
        if self.generation_recipe_dirty(cx) {
            if self.saving || self.generation_busy {
                self.schedule_title_card_refresh(window, cx);
                return;
            }
            self.title_card_refresh_timer = None;
            self.apply_generation_edits(window, cx);
        } else {
            self.title_card_refresh_timer = None;
            self.request_title_card_preview(window, cx);
        }
    }

    fn title_card_parameter_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_title_card_recipe() {
            return;
        }
        self.schedule_title_card_refresh(window, cx);
        cx.notify();
    }

    fn sync_title_card_preview_state(
        &mut self,
        node_changed: bool,
        source_signature: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.is_title_card_recipe() {
            if self.title_card_preview.is_some()
                || self.title_card_source_signature.is_some()
                || self.title_card_preview_cancel.is_some()
            {
                self.clear_title_card_preview();
            }
            return;
        }
        let signature_changed = self.title_card_source_signature != Some(source_signature);
        if node_changed {
            self.clear_title_card_preview();
            self.title_card_source_signature = Some(source_signature);
            self.request_title_card_preview(window, cx);
            return;
        }
        if !signature_changed {
            return;
        }
        self.title_card_source_signature = Some(source_signature);
        if std::mem::take(&mut self.title_card_preview_after_save) {
            self.request_title_card_preview(window, cx);
        } else {
            self.schedule_title_card_refresh(window, cx);
        }
    }

    fn request_title_card_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(node_address) = self.generation_node.clone() else {
            return;
        };
        let Ok(node) = app::SymbolId::parse(&node_address) else {
            return;
        };
        let node_key = self.app_state.read(cx).node_key(&node);
        let at_seconds = self.title_card_preview_at_seconds(cx);
        self.title_card_preview_request_seconds = at_seconds;
        if let Some(cancel) = self.title_card_preview_cancel.take() {
            cancel.cancel();
        }
        let cancel = CancellationToken::new();
        self.title_card_preview_cancel = Some(cancel.clone());
        self.title_card_preview_generation =
            self.title_card_preview_generation.wrapping_add(1);
        let generation = self.title_card_preview_generation;
        self.title_card_preview_requests = self.title_card_preview_requests.wrapping_add(1);
        let state = self
            .title_card_preview
            .get_or_insert_with(TitleCardPreviewState::default);
        state.loading = true;
        state.error = None;
        let handle = self.app_state.read(cx).handle().clone();
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = handle
                .render_title_card_preview(node_key, at_seconds, cancel)
                .await;
            if let Err(error) = this.update_in(cx, |inspector, _window, cx| {
                if inspector.title_card_preview_generation != generation
                    || inspector.generation_node.as_deref() != Some(node_address.as_str())
                {
                    return;
                }
                inspector.title_card_preview_cancel = None;
                match result {
                    Ok(path) => {
                        let state = inspector
                            .title_card_preview
                            .get_or_insert_with(TitleCardPreviewState::default);
                        state.path = Some(path);
                        state.loading = false;
                        state.error = None;
                        cx.notify();
                    }
                    Err(error) => {
                        if error.code().as_str() == "app.cancelled" {
                            if let Some(state) = inspector.title_card_preview.as_mut() {
                                state.loading = false;
                            }
                            cx.notify();
                        } else {
                            inspector.apply_title_card_preview_error(&error, cx);
                        }
                    }
                }
            }) {
                logging::debug!(reason = ?error, "title card preview update dropped");
            }
        })
        .detach();
    }

    pub fn reference_count_for_selected(&self, cx: &App) -> usize {
        let Some(address) = self.selected.as_deref() else {
            return 0;
        };
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot() else {
            return 0;
        };
        reference_count(snapshot, address)
    }

    pub fn send_to_assistant(&mut self, cx: &mut Context<Self>) {
        let Some(address) = self.selected.clone() else {
            return;
        };
        cx.emit(SemanticInspectorEvent::SendToAssistant {
            reference: format!("@{{{address}}}"),
        });
    }

    pub fn locate_selected(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(address) = self.selected.clone() else {
            return;
        };
        cx.emit(SemanticInspectorEvent::LocateOnCanvas {
            address: Some(address),
            node: None,
        });
    }

    fn locate_canvas_card(&mut self, cx: &mut Context<Self>) {
        match &self.canvas_card {
            Some(CanvasCardSelection::Media(card)) => {
                cx.emit(SemanticInspectorEvent::LocateOnCanvas {
                    address: None,
                    node: Some(card.node.clone()),
                });
            }
            Some(CanvasCardSelection::Scene(card)) => {
                cx.emit(SemanticInspectorEvent::LocateOnCanvas {
                    address: Some(card.src.clone()),
                    node: None,
                });
            }
            None => {}
        }
    }

    pub fn selected_drag(&self, cx: &App) -> Option<SemanticLibraryDrag> {
        let address = self.selected.as_deref()?;
        let snapshot = self.app_state.read(cx).semantic_snapshot()?;
        let row = snapshot.resolve_row(address)?;
        let group = match row.category() {
            app::SymbolCategory::Entity => LibraryEntryGroup::Entity,
            app::SymbolCategory::Document => LibraryEntryGroup::Document,
            app::SymbolCategory::Project
            | app::SymbolCategory::Variant
            | app::SymbolCategory::Media
            | app::SymbolCategory::Section
            | app::SymbolCategory::TimeMarker
            | app::SymbolCategory::GenerationNode => return None,
            _ => return None,
        };
        Some(SemanticLibraryDrag::single(
            row.address(),
            row.display_name(),
            group,
        ))
    }

    pub fn begin_relink(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(reference) = self.broken_references.get(index) else {
            return;
        };
        self.relinking = Some(index);
        self.relink_target = None;
        self.relink_candidates = match self.app_state.read(cx).semantic_snapshot() {
            Some(snapshot) => entries_from_snapshot(snapshot)
                .into_iter()
                .filter(|entry| Some(entry.address()) != self.selected.as_deref())
                .collect(),
            None => Vec::new(),
        };
        self.relink_group = match reference.owner_category() {
            app::SymbolCategory::Entity => Some(LibraryEntryGroup::Entity),
            app::SymbolCategory::Document => Some(LibraryEntryGroup::Document),
            app::SymbolCategory::Project
            | app::SymbolCategory::Variant
            | app::SymbolCategory::Media
            | app::SymbolCategory::Section
            | app::SymbolCategory::TimeMarker
            | app::SymbolCategory::GenerationNode => None,
            _ => None,
        };
        self.relink_search
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.relink_search
            .update(cx, |input, cx| input.focus_handle(cx).focus(window, cx));
        cx.notify();
    }

    fn cancel_relink(&mut self, cx: &mut Context<Self>) {
        self.relinking = None;
        self.relink_target = None;
        cx.notify();
    }

    fn set_relink_group(&mut self, group: Option<LibraryEntryGroup>, cx: &mut Context<Self>) {
        if self.relink_group != group {
            self.relink_group = group;
            self.relink_target = None;
            cx.notify();
        }
    }

    pub fn choose_relink_target(&mut self, address: String, cx: &mut Context<Self>) {
        self.relink_target = Some(address);
        cx.notify();
    }

    pub fn apply_relink(
        &mut self,
        scope: app::SemanticRelinkScope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(index), Some(target)) = (self.relinking, self.relink_target.as_deref()) else {
            return;
        };
        let Some(reference) = self.broken_references.get(index).cloned() else {
            self.relinking = None;
            return;
        };
        let Ok(to) = app::SymbolId::parse(target) else {
            self.error = Some(t!("workspace.inspector.invalid_id").into());
            cx.notify();
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        let request = app::SemanticRelinkRequest::new(
            reference.path().clone(),
            reference.revision().clone(),
            reference.range().clone(),
            reference.expected().to_owned(),
            to,
        )
        .with_scope(scope);
        self.save_generation = self.save_generation.wrapping_add(1);
        let generation = self.save_generation;
        let origin_project = self
            .app_state
            .read(cx)
            .project()
            .map(|project| project.directory().to_path_buf());
        let origin_selected = self.selected.clone();
        self.saving = true;
        self.error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = handle
                .relink_semantic_reference(request, Default::default())
                .await;
            if let Err(error) = this.update_in(cx, |inspector, window, cx| {
                let current_project = inspector
                    .app_state
                    .read(cx)
                    .project()
                    .map(|project| project.directory().to_path_buf());
                if inspector.save_generation != generation
                    || current_project != origin_project
                    || inspector.selected != origin_selected
                {
                    return;
                }
                inspector.saving = false;
                match result {
                    Ok(_) => {
                        inspector.relinking = None;
                        inspector.relink_target = None;
                        inspector.error = None;
                    }
                    Err(error) => {
                        inspector.error = Some(crate::i18n::localize_error(&error).message.into());
                    }
                }
                window.refresh();
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "inspector relink update failed");
            }
        })
        .detach();
    }

    pub fn select_media(&mut self, media_id: &str, extend: bool, cx: &mut Context<Self>) {
        if extend {
            if !self.selected_media.remove(media_id) {
                self.selected_media.insert(media_id.to_owned());
            }
        } else {
            self.selected_media.clear();
            self.selected_media.insert(media_id.to_owned());
        }
        cx.notify();
    }

    pub fn clear_media_selection(&mut self, cx: &mut Context<Self>) {
        if !self.selected_media.is_empty() {
            self.selected_media.clear();
            cx.notify();
        }
    }

    fn move_media_before(
        &mut self,
        dragged: &str,
        target: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let order = self.media_ids(cx);
        let Some(dragged_index) = order.iter().position(|id| id == dragged) else {
            return;
        };
        let Some(target_index) = order.iter().position(|id| id == target) else {
            return;
        };
        if dragged == target {
            return;
        }
        let mut next = order
            .iter()
            .filter(|id| id.as_str() != dragged)
            .cloned()
            .collect::<Vec<_>>();
        if let Some(index) = next.iter().position(|id| id == target) {
            let insertion = if dragged_index < target_index {
                index + 1
            } else {
                index
            };
            next.insert(insertion.min(next.len()), dragged.to_owned());
            self.reorder_media(next, window, cx);
        }
    }

    pub fn move_selected_media(
        &mut self,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let order = self.media_ids(cx);
        let mut selected = self
            .selected_media
            .iter()
            .filter_map(|id| order.iter().position(|candidate| candidate == id))
            .collect::<Vec<_>>();
        selected.sort_unstable();
        let (Some(first), Some(last)) = (selected.first().copied(), selected.last().copied())
        else {
            return;
        };
        let block = order
            .iter()
            .filter(|id| self.selected_media.contains(*id))
            .cloned()
            .collect::<Vec<_>>();
        let mut remaining = order
            .iter()
            .filter(|id| !self.selected_media.contains(*id))
            .cloned()
            .collect::<Vec<_>>();
        let insertion = if delta < 0 {
            if first == 0 {
                return;
            }
            first - 1
        } else {
            if last + 1 >= order.len() {
                return;
            }
            last + 1 - block.len()
        };
        let insertion = insertion.min(remaining.len());
        remaining.splice(insertion..insertion, block);
        self.reorder_media(remaining, window, cx);
    }

    pub fn set_primary_media(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let order = self.media_ids(cx);
        let block = order
            .iter()
            .filter(|id| self.selected_media.contains(*id))
            .cloned()
            .collect::<Vec<_>>();
        if block.is_empty() {
            return;
        }
        let mut next = block;
        next.extend(
            order
                .into_iter()
                .filter(|id| !self.selected_media.contains(id)),
        );
        self.reorder_media(next, window, cx);
    }

    pub fn set_primary_media_for(
        &mut self,
        media_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let order = self.media_ids(cx);
        let Some(index) = order.iter().position(|id| id == media_id) else {
            return;
        };
        if index == 0 {
            return;
        }
        let mut next = Vec::with_capacity(order.len());
        next.push(media_id.to_owned());
        next.extend(order.into_iter().filter(|id| id.as_str() != media_id));
        self.reorder_media(next, window, cx);
    }

    pub fn delete_selected_media(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let media_ids = self.selected_media.iter().cloned().collect::<Vec<_>>();
        self.delete_media(media_ids, window, cx);
    }

    pub fn delete_media(
        &mut self,
        media_ids: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.saving || self.conflict.is_some() || media_ids.is_empty() {
            return;
        }
        let Some(address) = self.selected.clone() else {
            return;
        };
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned() else {
            return;
        };
        let Some(variant) = self.selected_media_variant(&snapshot, &address) else {
            return;
        };
        let Some(row) = self.row_for_scope(&snapshot, &address, cx).cloned() else {
            return;
        };
        let Some(source) = snapshot.text(row.file()).map(str::to_owned) else {
            self.error = Some(t!("workspace.inspector.media_source_unavailable").into());
            cx.notify();
            return;
        };
        let Ok(variant_id) = SymbolId::parse(&variant) else {
            return;
        };
        let mut media_symbols = Vec::with_capacity(media_ids.len());
        for media_id in &media_ids {
            let Ok(symbol) = SymbolId::parse(media_id) else {
                self.error = Some(t!("workspace.inspector.invalid_id").into());
                cx.notify();
                return;
            };
            media_symbols.push(symbol);
        }
        let revision = app::FileRevision::from_bytes(source.as_bytes());
        let handle = self.app_state.read(cx).handle().clone();
        let epoch = match handle.project_epoch() {
            Ok(epoch) => epoch,
            Err(error) => {
                ErrorCenter::report("workspace.inspector.delete_media", error, cx);
                cx.notify();
                return;
            }
        };
        let entity = row.root().clone();
        let origin = self.saved_origin(cx);
        let deleted_ids = media_ids.iter().cloned().collect::<BTreeSet<_>>();
        let deleted_count = media_ids.len();
        let undo_handle = handle.clone();
        self.saving = true;
        self.error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = handle
                .delete_entity_media(epoch, entity, variant_id, media_symbols, revision)
                .await;
            if let Err(error) = this.update_in(cx, |inspector, window, cx| {
                if !inspector.origin_matches(&origin, cx) {
                    return;
                }
                inspector.saving = false;
                match result {
                    Ok(receipt) => {
                        for media_id in &deleted_ids {
                            inspector.selected_media.remove(media_id);
                        }
                        if inspector
                            .media_rename
                            .as_ref()
                            .is_some_and(|rename| deleted_ids.contains(&rename.media_id))
                        {
                            inspector.media_rename = None;
                        }
                        inspector.error = None;
                        let trashed = receipt.trashed_files().len();
                        let retained = receipt.retained_files().len();
                        let message = if trashed > 0 && retained > 0 {
                            t!(
                                "workspace.inspector.media_deleted_mixed",
                                count = deleted_count,
                                trashed = trashed,
                                retained = retained
                            )
                            .into_owned()
                        } else if trashed > 0 {
                            t!(
                                "workspace.inspector.media_deleted_trashed",
                                count = deleted_count
                            )
                            .into_owned()
                        } else if retained > 0 {
                            t!(
                                "workspace.inspector.media_deleted_retained",
                                count = deleted_count
                            )
                            .into_owned()
                        } else {
                            t!(
                                "workspace.inspector.media_deleted_no_files",
                                count = deleted_count
                            )
                            .into_owned()
                        };
                        Toast::success(message)
                            .action(t!("workspace.inspector.undo"), move |_, cx| {
                                let handle = undo_handle.clone();
                                cx.spawn(async move |cx| {
                                    if let Err(error) = handle.undo_project().await {
                                        cx.update(|cx| {
                                            ErrorCenter::report(
                                                "workspace.inspector.undo",
                                                error,
                                                cx,
                                            );
                                        });
                                    }
                                })
                                .detach();
                            })
                            .push(window, cx);
                    }
                    Err(error) => {
                        inspector.error =
                            Some(crate::i18n::localize_error(&error).message.into());
                    }
                }
                window.refresh();
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "inspector delete media update failed");
            }
        })
        .detach();
    }

    fn media_ids(&self, cx: &App) -> Vec<String> {
        let (Some(snapshot), Some(address), Some(variant)) = (
            self.app_state.read(cx).semantic_snapshot(),
            self.selected.as_deref(),
            self.selected_variant.as_deref(),
        ) else {
            return Vec::new();
        };
        media_rows(snapshot, address, variant)
            .into_iter()
            .map(|media| media.id)
            .collect()
    }

    fn reorder_media(&mut self, order: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving || self.conflict.is_some() {
            return;
        }
        if self.media_ids(cx) == order {
            return;
        }
        let Some(variant) = self.selected_variant.clone() else {
            return;
        };
        let Some(row) = self.selected_row(cx) else {
            return;
        };
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned() else {
            return;
        };
        let Some(source) = snapshot.text(row.file()).map(str::to_owned) else {
            return;
        };
        let Some((range, replacement)) = media_reorder_replacement(&source, &variant, &order)
        else {
            self.error = Some(t!("workspace.inspector.media_order_unavailable").into());
            cx.notify();
            return;
        };
        let Some(expected) = source.get(range.clone()).map(str::to_owned) else {
            return;
        };
        self.commit_patch(
            row.file(),
            range,
            expected,
            replacement,
            PendingEdit::MediaOrder {
                variant: variant.clone(),
                order,
            },
            window,
            cx,
        );
    }

    pub fn restore_media(
        &mut self,
        media_id: &str,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.saving {
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        let media_id = media_id.to_owned();
        let path = path.to_owned();
        self.saving = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = async {
                let page = handle
                    .project_trash(app::TrashQuery::new())?
                    .result()
                    .await?;
                let entry = page
                    .entries()
                    .iter()
                    .find(|entry| entry.original_path().as_str() == path)
                    .ok_or_else(|| {
                        app::AppError::new(app::ErrorCode::from_static("app.media_purged"))
                    })?;
                handle.restore_trashed_media(entry.id().clone()).await
            }
            .await;
            if let Err(error) = this.update_in(cx, |inspector, window, cx| {
                inspector.saving = false;
                match result {
                    Ok(_) => {
                        inspector.media_generation = inspector.media_generation.wrapping_add(1);
                        inspector.error = None;
                    }
                    Err(error) => {
                        inspector.error = Some(crate::i18n::localize_error(&error).message.into());
                    }
                }
                window.refresh();
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "inspector restore update failed");
            }
        })
        .detach();
        if self.selected_media.contains(&media_id) {
            cx.notify();
        }
    }

    pub fn replace_media(&mut self, media_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let Some(row) = self.selected_row(cx) else {
            return;
        };
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned() else {
            return;
        };
        let Some(source) = snapshot.text(row.file()).map(str::to_owned) else {
            return;
        };
        let Some(variant) = self.selected_variant.clone().or_else(|| {
            self.selected
                .as_deref()
                .and_then(|address| default_variant(&snapshot, address))
        }) else {
            self.error = Some(t!("workspace.inspector.media_source_unavailable").into());
            cx.notify();
            return;
        };
        let Some((range, expected)) = media_source_attribute(&source, &variant, media_id) else {
            self.error = Some(t!("workspace.inspector.media_source_unavailable").into());
            cx.notify();
            return;
        };
        let file = row.file().to_owned();
        let revision = app::FileRevision::from_bytes(source.as_bytes());
        let handle = self.app_state.read(cx).handle().clone();
        let media_id = media_id.to_owned();
        self.saving = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = async {
                let Some(path) = handle.select_file().await? else {
                    return Ok(None);
                };
                let attachment = handle.import_attachment(path).await?;
                let attachment_path = app::WorkspacePath::parse(attachment.path())?;
                let bytes = handle.read_project_file(&attachment_path).await?;
                let attachment_revision = app::FileRevision::from_bytes(&bytes);
                let extension = attachment
                    .path()
                    .rsplit_once('.')
                    .map(|(_, extension)| extension.to_owned())
                    .unwrap_or_else(|| "png".to_owned());
                let target = app::WorkspacePath::parse(&format!(
                    "media/imports/{}-{}-{}.{extension}",
                    row.root().as_str(),
                    variant,
                    media_id
                ))?;
                let epoch = handle.project_epoch()?;
                let path = app::WorkspacePath::parse(&file)?;
                let transaction = app::ProjectTransaction::new(epoch)
                    .with_patch(app::ProjectPatch::move_file(
                        attachment_path,
                        target.clone(),
                        attachment_revision,
                    ))
                    .with_patch(app::ProjectPatch::text(
                        path,
                        revision,
                        range,
                        expected,
                        escape_xml_attribute(target.as_str()),
                    ));
                handle
                    .commit_project_edit(transaction, Default::default())
                    .await?;
                Ok(Some(()))
            }
            .await;
            if let Err(error) = this.update_in(cx, |inspector, window, cx| {
                inspector.saving = false;
                match result {
                    Ok(Some(())) => {
                        inspector.media_generation = inspector.media_generation.wrapping_add(1);
                        inspector.error = None;
                    }
                    Ok(None) => {}
                    Err(error) => {
                        inspector.error = Some(crate::i18n::localize_error(&error).message.into());
                    }
                }
                window.refresh();
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "inspector replace update failed");
            }
        })
        .detach();
    }

    fn add_media(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let Some(row) = self.selected_row(cx) else {
            self.error = Some(t!("workspace.inspector.diagnostic_project_unavailable").into());
            cx.notify();
            return;
        };
        let address = match row.category() {
            app::SymbolCategory::Entity | app::SymbolCategory::Variant => {
                row.root().as_str().to_owned()
            }
            _ => return,
        };
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned() else {
            self.error = Some(t!("workspace.inspector.diagnostic_project_unavailable").into());
            cx.notify();
            return;
        };
        let Some(source) = snapshot.text(row.file()).map(str::to_owned) else {
            self.error = Some(t!("workspace.inspector.diagnostic_source_unavailable").into());
            cx.notify();
            return;
        };
        let Some(variant) = self
            .selected_variant
            .clone()
            .or_else(|| default_variant(&snapshot, &address))
        else {
            self.error = Some(t!("workspace.inspector.variant_unavailable").into());
            cx.notify();
            return;
        };
        if variant_element(&source, &variant).is_none() {
            self.error = Some(t!("workspace.inspector.variant_unavailable").into());
            cx.notify();
            return;
        }
        let Ok(entity_path) = app::WorkspacePath::parse(row.file()) else {
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        let Ok(epoch) = handle.project_epoch() else {
            self.error = Some(t!("workspace.inspector.diagnostic_project_unavailable").into());
            cx.notify();
            return;
        };
        let revision = app::FileRevision::from_bytes(source.as_bytes());
        let root = address;
        self.save_generation = self.save_generation.wrapping_add(1);
        let generation = self.save_generation;
        let origin_project = self
            .app_state
            .read(cx)
            .project()
            .map(|project| project.directory().to_path_buf());
        let origin_selected = self.selected.clone();
        self.saving = true;
        self.error = None;
        window.refresh();
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result: Result<Option<()>, SharedString> = async {
                let Some(paths) = handle.select_files().await.map_err(|error| {
                    SharedString::from(crate::i18n::localize_error(&error).message)
                })?
                else {
                    return Ok(None);
                };
                if paths.is_empty() {
                    return Ok(None);
                }
                let mut selected = Vec::new();
                for image_path in paths {
                    let Some(extension) = image_extension(&image_path) else {
                        let name = image_path
                            .file_name()
                            .and_then(|name| name.to_str())
                            .unwrap_or("?")
                            .to_owned();
                        return Err(SharedString::from(t!(
                            "workspace.inspector.add_media_invalid",
                            name = name
                        )));
                    };
                    selected.push((image_path, extension));
                }
                let mut taken = media_elements(&source, &variant)
                    .into_iter()
                    .map(|(id, _)| id)
                    .collect::<BTreeSet<_>>();
                let mut moves = Vec::new();
                let mut entries = Vec::new();
                for (image_path, extension) in selected {
                    let name = media_display_name(&image_path);
                    let media_id = unique_id(&slugify(&name), "image", &taken);
                    taken.insert(media_id.clone());
                    let attachment =
                        handle
                            .import_attachment(image_path)
                            .await
                            .map_err(|error| {
                                SharedString::from(crate::i18n::localize_error(&error).message)
                            })?;
                    let attachment_path =
                        app::WorkspacePath::parse(attachment.path()).map_err(|error| {
                            SharedString::from(
                                crate::i18n::localize_error(&app::AppError::from(error)).message,
                            )
                        })?;
                    let bytes =
                        handle
                            .read_project_file(&attachment_path)
                            .await
                            .map_err(|error| {
                                SharedString::from(crate::i18n::localize_error(&error).message)
                            })?;
                    let attachment_revision = app::FileRevision::from_bytes(&bytes);
                    let target = app::WorkspacePath::parse(&media_path(
                        &root, &variant, &media_id, &extension,
                    ))
                    .map_err(|error| {
                        SharedString::from(
                            crate::i18n::localize_error(&app::AppError::from(error)).message,
                        )
                    })?;
                    moves.push((attachment_path, attachment_revision, target.clone()));
                    entries.push((media_id, target.as_str().to_owned(), name));
                }
                let Some((range, replacement)) = media_insertion(&source, &variant, &entries)
                else {
                    return Err(SharedString::from(t!(
                        "workspace.inspector.media_insert_unavailable"
                    )));
                };
                let expected = match source.get(range.clone()) {
                    Some(expected) => expected.to_owned(),
                    None => {
                        return Err(SharedString::from(t!(
                            "workspace.inspector.media_insert_unavailable"
                        )));
                    }
                };
                let mut transaction = app::ProjectTransaction::new(epoch);
                for (attachment, attachment_revision, target) in moves {
                    transaction = transaction.with_patch(app::ProjectPatch::move_file(
                        attachment,
                        target,
                        attachment_revision,
                    ));
                }
                transaction = transaction.with_patch(app::ProjectPatch::text(
                    entity_path,
                    revision,
                    range,
                    expected,
                    replacement,
                ));
                handle
                    .commit_project_edit(transaction, Default::default())
                    .await
                    .map_err(|error| {
                        SharedString::from(crate::i18n::localize_error(&error).message)
                    })?;
                Ok(Some(()))
            }
            .await;
            if let Err(error) = this.update_in(cx, |inspector, window, cx| {
                let current_project = inspector
                    .app_state
                    .read(cx)
                    .project()
                    .map(|project| project.directory().to_path_buf());
                if inspector.save_generation != generation
                    || current_project != origin_project
                    || inspector.selected != origin_selected
                {
                    return;
                }
                inspector.saving = false;
                match result {
                    Ok(Some(())) => {
                        inspector.media_generation = inspector.media_generation.wrapping_add(1);
                        inspector.error = None;
                    }
                    Ok(None) => {}
                    Err(error) => inspector.error = Some(error),
                }
                window.refresh();
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "inspector add media update failed");
            }
        })
        .detach();
    }

    fn sync_from_snapshot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let snapshot = self.app_state.read(cx).semantic_snapshot().cloned();
        self.snapshot_version = snapshot.as_ref().map(|snapshot| snapshot.version());
        if matches!(&self.canvas_card, Some(CanvasCardSelection::Media(_))) {
            self.refresh_media_card(window, cx);
            return;
        }
        let Some(address) = self.selected.clone() else {
            return;
        };
        let Some(snapshot) = snapshot else {
            return;
        };
        let Some(row) = self.row_for_scope(&snapshot, &address, cx).cloned() else {
            return;
        };
        let name = row.display_name().to_owned();
        let aliases = row.aliases().to_vec();
        let variant = self
            .selected_variant
            .clone()
            .filter(|variant| variant_exists(&snapshot, &address, variant))
            .or_else(|| default_variant(&snapshot, &address));
        self.selected_variant = variant.clone();
        let focused = self.name_input.read(cx).focus_handle(cx).is_focused(window);
        if !focused && self.name_input.read(cx).value() != name {
            self.name_input.update(cx, |input, cx| {
                input.set_value(name.clone(), window, cx);
            });
        }
        self.last_saved_name = name;
        self.last_saved_aliases = aliases;
        let handle = self.app_state.read(cx).handle().clone();
        match handle.broken_semantic_references(&address) {
            Ok(references) => self.broken_references = references,
            Err(error) => {
                logging::warn!(reason = ?error, "inspector broken references failed");
                self.broken_references.clear();
            }
        }
        if self.relinking.is_some() {
            self.relink_candidates = entries_from_snapshot(&snapshot)
                .into_iter()
                .filter(|entry| Some(entry.address()) != self.selected.as_deref())
                .collect();
        }
        if let Some(index) = self.relinking
            && index >= self.broken_references.len()
        {
            self.relinking = None;
            self.relink_target = None;
        }
        self.sync_variant_inputs(&snapshot, &address, variant.as_deref(), window, cx);
        self.sync_generation_inputs(&snapshot, &address, window, cx);
        if self.scratch_generation.is_some() && self.scratch_generation_selected(cx) {
            self.refresh_scratch_generation_schema(false, window, cx);
        }
        self.open_pending_inputs_focus(window, cx);
        self.sync_generation_ticker(cx);
        cx.notify();
    }

    fn sync_variant_inputs(
        &mut self,
        snapshot: &app::SemanticSnapshot,
        address: &str,
        variant: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let variant_name = variant
            .and_then(|variant| {
                variants(snapshot, address)
                    .into_iter()
                    .find(|(id, _)| id == variant)
                    .map(|(_, name)| name)
            })
            .unwrap_or_default();
        let description = variant
            .and_then(|variant| variant_description(snapshot, address, variant))
            .unwrap_or_default();
        let source_text = snapshot
            .resolve_row(address)
            .and_then(|row| snapshot.text(row.file()))
            .map(str::to_owned);
        let variant_focused = self
            .variant_name_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window);
        if !variant_focused && self.variant_name_input.read(cx).value() != variant_name {
            self.variant_name_input.update(cx, |input, cx| {
                input.set_value(variant_name.clone(), window, cx);
            });
        }
        let description_focused = self
            .description_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window);
        if !description_focused {
            if self.description_input.read(cx).value().as_ref() != description {
                self.set_description(&description, window, cx);
            }
            self.last_saved_description = description;
            if let Some(source) = source_text.as_ref() {
                self.description_source = Some(source.clone());
            }
        } else if description == self.last_saved_description
            && let Some(source) = source_text.as_ref()
        {
            self.description_source = Some(source.clone());
        }
        self.last_saved_variant_name = variant_name;
    }

    fn set_description(&mut self, value: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.updating_inputs = true;
        self.description_input.update(cx, |input, cx| {
            input.set_value(value.to_owned(), window, cx);
        });
        self.updating_inputs = false;
    }

    fn row_for_scope<'a>(
        &self,
        snapshot: &'a app::SemanticSnapshot,
        address: &str,
        cx: &App,
    ) -> Option<&'a app::SymbolRow> {
        if snapshot.row(address).is_none()
            && let Some(state) = self.scratch_generation.as_ref()
            && let Some(row) = snapshot
                .core()
                .row_in_scope(state.node_key.scope(), address)
        {
            return Some(row);
        }
        let active = self.app_state.read(cx).active_canvas_scope();
        if !active.is_global()
            && let Some(row) = snapshot.core().row_in_scope(&active, address)
        {
            return Some(row);
        }
        snapshot.resolve_row(address)
    }

    fn selected_scope(&self, cx: &App) -> app::SymbolScope {
        let Some(address) = self.selected.as_deref() else {
            return app::SymbolScope::Global;
        };
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot() else {
            return app::SymbolScope::Global;
        };
        self.row_for_scope(snapshot, address, cx)
            .map(|row| row.scope().clone())
            .unwrap_or(app::SymbolScope::Global)
    }

    fn scope_label(&self, scope: &app::SymbolScope) -> Option<SharedString> {
        match scope {
            app::SymbolScope::Global => None,
            app::SymbolScope::Canvas(canvas) => {
                let name = self
                    .canvas_names
                    .get(canvas)
                    .map(String::as_str)
                    .unwrap_or(canvas.as_str());
                Some(SharedString::from(
                    t!("workspace.inspector.scope_canvas", name = name).into_owned(),
                ))
            }
            app::SymbolScope::Scratch(session) => Some(SharedString::from(
                t!(
                    "workspace.inspector.scope_scratch",
                    name = session.as_str()
                )
                .into_owned(),
            )),
            _ => None,
        }
    }

    fn selected_row(&self, cx: &App) -> Option<app::SymbolRow> {
        let address = self.selected.as_deref()?;
        let snapshot = self.app_state.read(cx).semantic_snapshot()?;
        self.row_for_scope(snapshot, address, cx).cloned()
    }

    fn selected_media_variant(
        &self,
        snapshot: &app::SemanticSnapshot,
        address: &str,
    ) -> Option<String> {
        self.selected_variant
            .clone()
            .filter(|variant| variant_exists(snapshot, address, variant))
            .or_else(|| default_variant(snapshot, address))
    }

    fn saved_origin(&mut self, cx: &App) -> SavedOrigin {
        self.save_generation = self.save_generation.wrapping_add(1);
        SavedOrigin {
            generation: self.save_generation,
            origin_project: self
                .app_state
                .read(cx)
                .project()
                .map(|project| project.directory().to_path_buf()),
            origin_selected: self.selected.clone(),
        }
    }

    fn origin_matches(&self, origin: &SavedOrigin, cx: &App) -> bool {
        let current_project = self
            .app_state
            .read(cx)
            .project()
            .map(|project| project.directory().to_path_buf());
        self.save_generation == origin.generation
            && current_project == origin.origin_project
            && self.selected == origin.origin_selected
    }

    fn media_reference_for_media(&self, media: &MediaEntry, cx: &App) -> Option<String> {
        let address = self.selected.as_deref()?;
        let snapshot = self.app_state.read(cx).semantic_snapshot()?;
        let row = snapshot.resolve_row(address)?;
        let variant = self.selected_media_variant(snapshot, address)?;
        let media_address = format!("{}/{}/{}", row.root().as_str(), variant, media.id);
        if snapshot
            .resolve_row(&media_address)
            .is_none_or(|row| row.category() != app::SymbolCategory::Media)
        {
            return None;
        }
        Some(media_reference(row.root().as_str(), &variant, &media.id))
    }

    fn begin_media_rename(
        &mut self,
        media_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.saving {
            return;
        }
        let Some(address) = self.selected.clone() else {
            return;
        };
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned() else {
            return;
        };
        let Some(variant) = self.selected_media_variant(&snapshot, &address) else {
            return;
        };
        let Some(media) = media_rows(&snapshot, &address, &variant)
            .into_iter()
            .find(|media| media.id == media_id)
        else {
            return;
        };
        let original_name = media.name;
        let input = cx.new(|cx| {
            InputState::new(window, cx).default_value(original_name.clone())
        });
        let range = 0..original_name.len();
        input.update(cx, |input, cx| input.set_selected_range(range, cx));
        let focus = input.read(cx).focus_handle(cx);
        let subscription = cx.subscribe_in(
            &input,
            window,
            |this, _, event, window, cx| match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } | InputEvent::Blur => {
                    this.commit_media_rename(window, cx)
                }
                InputEvent::Focus => cx.notify(),
            },
        );
        self.media_rename = Some(MediaRenameState {
            media_id: media_id.to_owned(),
            original_name,
            input,
            _subscription: subscription,
        });
        window.focus(&focus, cx);
        cx.notify();
    }

    fn cancel_media_rename(&mut self, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        if self.media_rename.take().is_some() {
            cx.notify();
        }
    }

    fn commit_media_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let Some(rename) = self.media_rename.as_ref() else {
            return;
        };
        let media_id = rename.media_id.clone();
        let original_name = rename.original_name.clone();
        let input = rename.input.clone();
        let name = input.read(cx).value().trim().to_owned();
        if name.is_empty() || name == original_name.trim() {
            self.media_rename = None;
            cx.notify();
            return;
        }
        let Some(address) = self.selected.clone() else {
            self.media_rename = None;
            cx.notify();
            return;
        };
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned() else {
            self.media_rename = None;
            cx.notify();
            return;
        };
        let Some(variant) = self.selected_media_variant(&snapshot, &address) else {
            self.media_rename = None;
            cx.notify();
            return;
        };
        let Some(row) = snapshot.resolve_row(&address) else {
            self.media_rename = None;
            cx.notify();
            return;
        };
        let Some(source) = snapshot.text(row.file()).map(str::to_owned) else {
            self.media_rename = None;
            cx.notify();
            return;
        };
        let (Ok(variant_id), Ok(media_symbol)) = (
            SymbolId::parse(&variant),
            SymbolId::parse(&media_id),
        ) else {
            self.media_rename = None;
            cx.notify();
            return;
        };
        let revision = app::FileRevision::from_bytes(source.as_bytes());
        let handle = self.app_state.read(cx).handle().clone();
        let epoch = match handle.project_epoch() {
            Ok(epoch) => epoch,
            Err(error) => {
                self.media_rename = None;
                ErrorCenter::report("workspace.inspector.rename_media", error, cx);
                cx.notify();
                return;
            }
        };
        let entity = row.root().clone();
        let origin = self.saved_origin(cx);
        self.saving = true;
        self.error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = handle
                .rename_entity_media(
                    epoch,
                    entity,
                    variant_id,
                    media_symbol,
                    name.clone(),
                    revision,
                )
                .await;
            if let Err(error) = this.update_in(cx, |inspector, window, cx| {
                if !inspector.origin_matches(&origin, cx) {
                    return;
                }
                inspector.saving = false;
                inspector.media_rename = None;
                match result {
                    Ok(_) => {
                        inspector.error = None;
                        Toast::success(t!(
                            "workspace.inspector.media_renamed",
                            name = name.clone()
                        ))
                        .push(window, cx);
                    }
                    Err(error) => {
                        ErrorCenter::report("workspace.inspector.rename_media", error, cx);
                    }
                }
                window.refresh();
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "inspector rename media update failed");
            }
        })
        .detach();
    }

    fn commit_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving || self.selected.is_none() {
            return;
        }
        let Some(row) = self.selected_row(cx) else {
            return;
        };
        let name = self.name_input.read(cx).value().trim().to_owned();
        if name == self.last_saved_name {
            return;
        }
        if let Some(message) = validate_name(&name) {
            self.error = Some(SharedString::from(t!(message).into_owned()));
            cx.notify();
            return;
        }
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned() else {
            return;
        };
        let Some(source) = snapshot.text(row.file()).map(str::to_owned) else {
            self.error = Some(t!("workspace.inspector.diagnostic_source_unavailable").into());
            cx.notify();
            return;
        };
        let Some(range) = entity_name_value_range(&source) else {
            self.error = Some(t!("workspace.inspector.diagnostic_name_unavailable").into());
            cx.notify();
            return;
        };
        let Some(expected) = source.get(range.clone()).map(str::to_owned) else {
            return;
        };
        let replacement = escape_xml_attribute(&name);
        self.commit_patch(
            row.file(),
            range,
            expected,
            replacement,
            PendingEdit::Name { name },
            window,
            cx,
        );
    }

    fn add_alias(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving || self.selected.is_none() {
            return;
        }
        let Some(row) = self.selected_row(cx) else {
            return;
        };
        let alias = self.alias_input.read(cx).value().trim().to_owned();
        if let Some(message) = validate_alias(&self.last_saved_aliases, &alias) {
            self.error = Some(SharedString::from(t!(message).into_owned()));
            cx.notify();
            return;
        }
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned() else {
            return;
        };
        let Some(source) = snapshot.text(row.file()).map(str::to_owned) else {
            self.error = Some(t!("workspace.inspector.diagnostic_source_unavailable").into());
            cx.notify();
            return;
        };
        let mut aliases = self.last_saved_aliases.clone();
        aliases.push(alias);
        let Some((range, replacement)) = alias_replacement(&source, &aliases) else {
            self.error = Some(t!("workspace.inspector.diagnostic_alias_unavailable").into());
            cx.notify();
            return;
        };
        let Some(expected) = source.get(range.clone()).map(str::to_owned) else {
            return;
        };
        self.commit_patch(
            row.file(),
            range,
            expected,
            replacement,
            PendingEdit::Aliases { aliases },
            window,
            cx,
        );
        self.alias_input.update(cx, |input, cx| {
            input.set_value("", window, cx);
        });
    }

    fn remove_alias(&mut self, alias: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let Some(row) = self.selected_row(cx) else {
            return;
        };
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned() else {
            return;
        };
        let Some(source) = snapshot.text(row.file()).map(str::to_owned) else {
            return;
        };
        let aliases = self
            .last_saved_aliases
            .iter()
            .filter(|existing| existing.as_str() != alias)
            .cloned()
            .collect::<Vec<_>>();
        let Some((range, replacement)) = alias_replacement(&source, &aliases) else {
            return;
        };
        let Some(expected) = source.get(range.clone()).map(str::to_owned) else {
            return;
        };
        self.commit_patch(
            row.file(),
            range,
            expected,
            replacement,
            PendingEdit::Aliases { aliases },
            window,
            cx,
        );
    }

    fn commit_category(
        &mut self,
        category: EntityCategory,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.saving {
            return;
        }
        let Some(row) = self.selected_row(cx) else {
            return;
        };
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned() else {
            return;
        };
        let Some(source) = snapshot.text(row.file()).map(str::to_owned) else {
            return;
        };
        let Some(range) = entity_attribute_value_range(&source, "kind") else {
            self.error = Some(t!("workspace.inspector.category_unavailable").into());
            cx.notify();
            return;
        };
        let Some(expected) = source.get(range.clone()).map(str::to_owned) else {
            return;
        };
        self.commit_patch(
            row.file(),
            range,
            expected,
            escape_xml_attribute(category.as_str()),
            PendingEdit::Category { category },
            window,
            cx,
        );
    }

    fn commit_variant_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let Some(variant) = self.selected_variant.clone() else {
            return;
        };
        let Some(row) = self.selected_row(cx) else {
            return;
        };
        let name = self.variant_name_input.read(cx).value().trim().to_owned();
        if name == self.last_saved_variant_name {
            return;
        }
        if let Some(message) = validate_name(&name) {
            self.error = Some(SharedString::from(t!(message).into_owned()));
            cx.notify();
            return;
        }
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned() else {
            return;
        };
        let Some(source) = snapshot.text(row.file()).map(str::to_owned) else {
            return;
        };
        let Some((range, expected)) = variant_name_attribute(&source, &variant) else {
            self.error = Some(t!("workspace.inspector.variant_unavailable").into());
            cx.notify();
            return;
        };
        self.commit_patch(
            row.file(),
            range,
            expected,
            escape_xml_attribute(&name),
            PendingEdit::VariantName { variant, name },
            window,
            cx,
        );
    }

    fn schedule_description_commit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.description_timer = None;
        let task = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(DESCRIPTION_DEBOUNCE).await;
            if let Err(error) = this.update_in(cx, |inspector, window, cx| {
                inspector.commit_description(window, cx);
            }) {
                logging::warn!(reason = ?error, "inspector description timer update failed");
            }
        });
        self.description_timer = Some(task);
    }

    fn commit_description(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let Some(variant) = self.selected_variant.clone() else {
            return;
        };
        if self.description_input.read(cx).value().to_string().trim()
            == self.last_saved_description.trim()
        {
            self.finish_pending_selection(window, cx);
            return;
        }
        let Some(row) = self.selected_row(cx) else {
            return;
        };
        let Some(snapshot) = self.app_state.read(cx).handle().semantic_snapshot().ok() else {
            return;
        };
        let Some(source) = snapshot.text(row.file()).map(str::to_owned) else {
            return;
        };
        let description = self
            .description_input
            .read(cx)
            .value()
            .to_string()
            .trim()
            .to_owned();
        let Some((range, replacement)) = description_replacement(&source, &variant, &description)
        else {
            self.error = Some(t!("workspace.inspector.variant_unavailable").into());
            cx.notify();
            return;
        };
        let Some(expected) = source.get(range.clone()).map(str::to_owned) else {
            return;
        };
        let revision = self
            .description_source
            .as_ref()
            .map(|source| app::FileRevision::from_bytes(source.as_bytes()));
        self.commit_patch_at(
            row.file(),
            range,
            expected,
            replacement,
            PendingEdit::Description {
                variant,
                description,
            },
            revision,
            window,
            cx,
        );
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "The inspector commits one text patch with the state it updates."
    )]
    fn commit_patch(
        &mut self,
        file: &str,
        range: Range<usize>,
        expected: String,
        replacement: String,
        pending: PendingEdit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_patch_at(
            file,
            range,
            expected,
            replacement,
            pending,
            None,
            window,
            cx,
        );
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "The inspector commits one text patch with the state it updates."
    )]
    fn commit_patch_at(
        &mut self,
        file: &str,
        range: Range<usize>,
        expected: String,
        replacement: String,
        pending: PendingEdit,
        revision: Option<app::FileRevision>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.conflict.is_some() {
            return;
        }
        let Some(snapshot) = self.app_state.read(cx).handle().semantic_snapshot().ok() else {
            return;
        };
        let Some(source) = snapshot.text(file).map(str::to_owned) else {
            return;
        };
        let revision = revision.unwrap_or_else(|| app::FileRevision::from_bytes(source.as_bytes()));
        self.commit_text_patch(
            file.to_owned(),
            revision,
            range,
            source,
            expected,
            replacement,
            pending,
            window,
            cx,
        );
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "The inspector commits one text patch with the state it updates."
    )]
    fn commit_text_patch(
        &mut self,
        file: String,
        revision: app::FileRevision,
        range: Range<usize>,
        source: String,
        expected: String,
        replacement: String,
        pending: PendingEdit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let handle = self.app_state.read(cx).handle().clone();
        let path = match app::WorkspacePath::parse(&file) {
            Ok(path) => path,
            Err(error) => {
                ErrorCenter::report("workspace.inspector", error.into(), cx);
                return;
            }
        };
        let Ok(epoch) = handle.project_epoch() else {
            self.error = Some(t!("workspace.inspector.diagnostic_project_unavailable").into());
            cx.notify();
            return;
        };
        let mine = apply_local_edit(&source, range.clone(), &replacement);
        let path_for_read = path.clone();
        let transaction = app::ProjectTransaction::new(epoch).with_patch(app::ProjectPatch::text(
            path,
            revision,
            range,
            expected,
            replacement,
        ));
        self.save_generation = self.save_generation.wrapping_add(1);
        let generation = self.save_generation;
        let origin_project = self
            .app_state
            .read(cx)
            .project()
            .map(|project| project.directory().to_path_buf());
        let origin_selected = self.selected.clone();
        self.saving = true;
        self.error = None;
        window.refresh();
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = handle
                .commit_project_edit(transaction, Default::default())
                .await;
            let latest = match &result {
                Err(error) if is_revision_conflict(error) => handle
                    .read_project_file(&path_for_read)
                    .await
                    .ok()
                    .and_then(|bytes| String::from_utf8(bytes).ok()),
                Err(_) | Ok(_) => None,
            };
            if let Err(error) = this.update_in(cx, |inspector, window, cx| {
                let current_project = inspector
                    .app_state
                    .read(cx)
                    .project()
                    .map(|project| project.directory().to_path_buf());
                if inspector.save_generation != generation
                    || current_project != origin_project
                    || inspector.selected != origin_selected
                {
                    return;
                }
                inspector.saving = false;
                match result {
                    Ok(_) => {
                        inspector.conflict = None;
                        inspector.conflict_compare = false;
                        inspector.apply_pending(pending, &mine);
                        inspector.finish_pending_selection(window, cx);
                    }
                    Err(error) => match latest {
                        Some(latest) => {
                            inspector.enter_conflict(file, latest, mine, pending);
                        }
                        None => {
                            inspector.pending_selection = None;
                            inspector.pending_card = None;
                            inspector.pending_history = None;
                            inspector.error =
                                Some(crate::i18n::localize_error(&error).message.into());
                        }
                    },
                }
                window.refresh();
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "inspector update failed");
            }
        })
        .detach();
    }

    fn apply_pending(&mut self, pending: PendingEdit, source: &str) {
        match pending {
            PendingEdit::Name { name } => {
                self.last_saved_name = name;
            }
            PendingEdit::Aliases { aliases } => {
                self.last_saved_aliases = aliases;
            }
            PendingEdit::VariantName { name, .. } => {
                self.last_saved_variant_name = name;
            }
            PendingEdit::Description { description, .. } => {
                self.last_saved_description = description;
                self.description_source = Some(source.to_owned());
            }
            PendingEdit::Category { .. }
            | PendingEdit::DeleteVariant { .. }
            | PendingEdit::MediaOrder { .. } => {}
        }
    }

    fn finish_pending_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        if self.description_dirty(cx) {
            if self.pending_selection.is_some() {
                self.commit_description(window, cx);
            } else {
                self.schedule_description_commit(window, cx);
            }
            return;
        }
        if let Some(address) = self.pending_selection.take() {
            self.select_now(address, window, cx);
        } else if let Some(target) = self.pending_card.take() {
            self.select_card_now(target, window, cx);
        }
    }

    fn enter_conflict(&mut self, file: String, latest: String, mine: String, pending: PendingEdit) {
        self.pending_selection = None;
        self.pending_history = None;
        self.conflict = Some(ConflictState {
            file,
            latest,
            mine,
            pending,
        });
        self.conflict_compare = false;
    }

    fn keep_conflict_mine(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(conflict) = self.conflict.take() else {
            return;
        };
        let Some((range, expected, replacement)) =
            pending_replacement(&conflict.latest, &conflict.pending)
        else {
            self.error = Some(t!("workspace.inspector.conflict_unavailable").into());
            self.conflict = Some(conflict);
            cx.notify();
            return;
        };
        let revision = app::FileRevision::from_bytes(conflict.latest.as_bytes());
        self.commit_text_patch(
            conflict.file.clone(),
            revision,
            range,
            conflict.latest.clone(),
            expected,
            replacement,
            conflict.pending,
            window,
            cx,
        );
    }

    fn take_conflict_disk(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.conflict = None;
        self.conflict_compare = false;
        self.pending_selection = None;
        self.pending_card = None;
        self.pending_history = None;
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = handle.refresh_semantic_snapshot().await;
            if let Err(error) = this.update_in(cx, |inspector, window, cx| {
                match result {
                    Ok(_) => inspector.sync_from_snapshot(window, cx),
                    Err(error) => {
                        inspector.error = Some(crate::i18n::localize_error(&error).message.into());
                    }
                }
                window.refresh();
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "inspector conflict reload failed");
            }
        })
        .detach();
    }

    fn select_variant(&mut self, variant: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_variant.as_deref() != Some(variant.as_str()) {
            let keep_scratch = SymbolId::parse(&variant)
                .ok()
                .is_some_and(|variant| {
                    self.scratch_generation
                        .as_ref()
                        .is_some_and(|state| state.variant == variant)
                });
            if !keep_scratch {
                self.cleanup_scratch_generation(cx);
            }
            self.selected_variant = Some(variant);
            self.selected_media.clear();
            self.media_rename = None;
            let snapshot = self.app_state.read(cx).semantic_snapshot().cloned();
            let selected_variant = self.selected_variant.clone();
            if let (Some(snapshot), Some(address)) = (snapshot, self.selected.clone()) {
                self.sync_variant_inputs(
                    &snapshot,
                    &address,
                    selected_variant.as_deref(),
                    window,
                    cx,
                );
            }
            cx.notify();
        }
    }

    fn confirm_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving || !self.renaming {
            return;
        }
        let Some(address) = self.selected.clone() else {
            return;
        };
        let value = self.rename_input.read(cx).value().trim().to_owned();
        let new_id = match app::SymbolId::parse(&value) {
            Ok(id) => id,
            Err(_) => {
                self.rename_error = Some(t!("workspace.inspector.invalid_id").into());
                cx.notify();
                return;
            }
        };
        if new_id.as_str() == address {
            self.renaming = false;
            cx.notify();
            return;
        }
        let Ok(target) = app::Target::parse(&address) else {
            self.rename_error = Some(t!("workspace.inspector.missing").into());
            cx.notify();
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        let from = app::RenameSubject::Reference(target);
        let renamed_to = new_id.as_str().to_owned();
        self.save_generation = self.save_generation.wrapping_add(1);
        let generation = self.save_generation;
        let origin_project = self
            .app_state
            .read(cx)
            .project()
            .map(|project| project.directory().to_path_buf());
        let origin_selected = self.selected.clone();
        self.saving = true;
        self.rename_error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = handle.rename_symbol(from, new_id, Default::default()).await;
            if let Err(error) = this.update_in(cx, |inspector, window, cx| {
                let current_project = inspector
                    .app_state
                    .read(cx)
                    .project()
                    .map(|project| project.directory().to_path_buf());
                if inspector.save_generation != generation
                    || current_project != origin_project
                    || inspector.selected != origin_selected
                {
                    return;
                }
                inspector.saving = false;
                match result {
                    Ok(_) => {
                        inspector.renaming = false;
                        inspector.rename_error = None;
                        inspector.selected = Some(renamed_to.clone());
                        inspector.selected_variant = None;
                    }
                    Err(error) => {
                        inspector.rename_error =
                            Some(crate::i18n::localize_error(&error).message.into());
                    }
                }
                window.refresh();
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "inspector rename update failed");
            }
        })
        .detach();
    }

    fn delete_variant(&mut self, variant: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving || variant == "default" {
            return;
        }
        let Some(row) = self.selected_row(cx) else {
            return;
        };
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned() else {
            return;
        };
        let Some(source) = snapshot.text(row.file()).map(str::to_owned) else {
            return;
        };
        let Some(range) = variant_element_range(&source, &variant) else {
            return;
        };
        let Some(expected) = source.get(range.clone()).map(str::to_owned) else {
            return;
        };
        self.commit_patch(
            row.file(),
            range,
            expected,
            String::new(),
            PendingEdit::DeleteVariant {
                variant: variant.clone(),
            },
            window,
            cx,
        );
        self.selected_media.clear();
    }

    fn open_add_variant(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let Some(address) = self.selected.clone() else {
            return;
        };
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned() else {
            self.error = Some(t!("workspace.inspector.diagnostic_project_unavailable").into());
            cx.notify();
            return;
        };
        let Some(row) = snapshot.resolve_row(&address).cloned() else {
            self.error = Some(t!("workspace.inspector.diagnostic_project_unavailable").into());
            cx.notify();
            return;
        };
        match row.category() {
            app::SymbolCategory::Entity | app::SymbolCategory::Variant => {}
            _ => return,
        }
        let Some(source) = snapshot.text(row.file()) else {
            self.error = Some(t!("workspace.inspector.diagnostic_source_unavailable").into());
            cx.notify();
            return;
        };
        if source.find("</entity>").is_none() {
            self.error = Some(t!("workspace.inspector.variant_unavailable").into());
            cx.notify();
            return;
        }
        let entity_kind = row
            .entity_kind()
            .or_else(|| snapshot.resolve_row(row.root().as_str()).and_then(|root| root.entity_kind()));
        let current_variant = self
            .selected_variant
            .clone()
            .filter(|variant| variant_exists(&snapshot, &address, variant))
            .or_else(|| default_variant(&snapshot, &address));
        let has_current_description = current_variant
            .as_deref()
            .and_then(|variant| variant_description(&snapshot, &address, variant))
            .is_some_and(|description| !description.trim().is_empty());
        let inspector = cx.weak_entity();
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("workspace.inspector.variant_name").into_owned())
        });
        let submit_inspector = inspector.clone();
        let state = cx.new(|cx| {
            let input_subscription = cx.subscribe_in(
                &input,
                window,
                move |state: &mut AddVariantState, _, event, window, cx| match event {
                    InputEvent::PressEnter { .. } => {
                        if state.submitting {
                            return;
                        }
                        let name = state.input.read(cx).value().trim().to_owned();
                        if name.is_empty() {
                            return;
                        }
                        let Some(inspector) = submit_inspector.upgrade() else {
                            return;
                        };
                        let dialog_state = cx.entity();
                        window.defer(cx, move |window, cx| {
                            inspector.update(cx, |inspector, cx| {
                                inspector.add_variant(name, dialog_state, window, cx);
                            });
                        });
                    }
                    InputEvent::Change => {
                        window.refresh();
                        cx.notify();
                    }
                    _ => {}
                },
            );
            AddVariantState {
                input,
                entity_kind,
                has_current_description,
                error: None,
                rejection_generation: 0,
                submitting: false,
                copy_current_description: has_current_description,
                _input_subscription: input_subscription,
            }
        });
        let focus = state.clone();
        window.on_next_frame(move |window, cx| {
            let input = focus.read(cx).input.read(cx).focus_handle(cx);
            window.focus(&input, cx);
        });
        let dialog_state = state.clone();
        window.open_app_dialog(cx, move |_, cx| {
            let (submitting, empty) = {
                let state = dialog_state.read(cx);
                (
                    state.submitting,
                    state.input.read(cx).value().trim().is_empty(),
                )
            };
            let confirm_state = dialog_state.clone();
            let confirm_inspector = inspector.clone();
            AppDialog::new("semantic-inspector-add-variant")
                .size(DialogSize::Small)
                .title(t!("workspace.inspector.add_variant"))
                .actions(
                    DialogActions::new()
                        .cancel(t!("shell.action.cancel"))
                        .primary(t!("workspace.inspector.add_variant"))
                        .primary_disabled(submitting || empty),
                )
                .child(dialog_state.clone())
                .on_confirm(move |_, window, cx| {
                    let Some(inspector) = confirm_inspector.upgrade() else {
                        return true;
                    };
                    let name = confirm_state
                        .read(cx)
                        .input
                        .read(cx)
                        .value()
                        .trim()
                        .to_owned();
                    inspector.update(cx, |inspector, cx| {
                        inspector.add_variant(name, confirm_state.clone(), window, cx);
                    });
                    false
                })
        });
    }

    fn add_variant(
        &mut self,
        name: String,
        state: Entity<AddVariantState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.saving {
            return;
        }
        let Some(row) = self.selected_row(cx) else {
            set_add_variant_error(
                &state,
                "workspace.inspector.diagnostic_project_unavailable",
                cx,
            );
            return;
        };
        let address = match row.category() {
            app::SymbolCategory::Entity | app::SymbolCategory::Variant => {
                row.root().as_str().to_owned()
            }
            _ => {
                set_add_variant_error(&state, "workspace.inspector.variant_unavailable", cx);
                return;
            }
        };
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned() else {
            set_add_variant_error(
                &state,
                "workspace.inspector.diagnostic_project_unavailable",
                cx,
            );
            return;
        };
        let Some(source) = snapshot.text(row.file()).map(str::to_owned) else {
            set_add_variant_error(
                &state,
                "workspace.inspector.diagnostic_source_unavailable",
                cx,
            );
            return;
        };
        let variants = variants(&snapshot, &address);
        if let Some(key) = variant_name_error(&variants, &name) {
            set_add_variant_error(&state, key, cx);
            return;
        }
        let taken = variants
            .iter()
            .map(|(id, _)| id.clone())
            .collect::<BTreeSet<_>>();
        let variant = unique_id(&slugify(&name), "variant", &taken);
        let current_variant = self
            .selected_variant
            .clone()
            .filter(|variant| variant_exists(&snapshot, &address, variant))
            .or_else(|| default_variant(&snapshot, &address));
        let current_description = current_variant
            .as_deref()
            .and_then(|variant| variant_description(&snapshot, &address, variant));
        let description = variant_description_for_copy(
            state.read(cx).copy_current_description,
            current_description.as_deref(),
        );
        let Some((range, replacement)) =
            variant_insertion(&source, &variant, &name, &description)
        else {
            set_add_variant_error(&state, "workspace.inspector.variant_unavailable", cx);
            return;
        };
        let expected = match source.get(range.clone()) {
            Some(expected) => expected.to_owned(),
            None => {
                set_add_variant_error(&state, "workspace.inspector.variant_unavailable", cx);
                return;
            }
        };
        let Ok(path) = app::WorkspacePath::parse(row.file()) else {
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        let Ok(epoch) = handle.project_epoch() else {
            set_add_variant_error(
                &state,
                "workspace.inspector.diagnostic_project_unavailable",
                cx,
            );
            return;
        };
        let revision = app::FileRevision::from_bytes(source.as_bytes());
        self.saving = true;
        self.error = None;
        state.update(cx, |state, cx| {
            state.submitting = true;
            state.error = None;
            cx.notify();
        });
        window.refresh();
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let transaction = app::ProjectTransaction::new(epoch).with_patch(
                app::ProjectPatch::text(path, revision, range, expected, replacement),
            );
            let result = handle
                .commit_project_edit(transaction, Default::default())
                .await;
            if let Err(error) = this.update_in(cx, |inspector, window, cx| {
                inspector.saving = false;
                match &result {
                    Ok(_) => {
                        state.update(cx, |state, cx| {
                            state.submitting = false;
                            state.error = None;
                            cx.notify();
                        });
                        window.close_dialog(cx);
                        if let Ok(snapshot) = handle.semantic_snapshot()
                            && variant_exists(&snapshot, &address, &variant)
                        {
                            inspector.selected_variant = Some(variant.clone());
                            inspector.selected_media.clear();
                            inspector.sync_variant_inputs(
                                &snapshot,
                                &address,
                                Some(&variant),
                                window,
                                cx,
                            );
                        }
                    }
                    Err(error) => {
                        let message: SharedString =
                            crate::i18n::localize_error(error).message.into();
                        inspector.error = Some(message.clone());
                        state.update(cx, |state, cx| {
                            state.submitting = false;
                            state.error = Some(message);
                            state.rejection_generation =
                                state.rejection_generation.saturating_add(1);
                            cx.notify();
                        });
                    }
                }
                window.refresh();
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "inspector add variant update failed");
            }
        })
        .detach();
    }

    fn delete_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let Some(row) = self.selected_row(cx) else {
            return;
        };
        let symbol = app::NodeKey::new(row.scope().clone(), row.root().clone());
        let cascade_delete = self
            .app_state
            .read(cx)
            .semantic_snapshot()
            .and_then(|snapshot| {
                snapshot
                    .core()
                    .row_in_scope(symbol.scope(), symbol.id().as_str())
                    .cloned()
            })
            .is_some_and(|root| match root.category() {
                app::SymbolCategory::Entity | app::SymbolCategory::GenerationNode => true,
                app::SymbolCategory::Project
                | app::SymbolCategory::Variant
                | app::SymbolCategory::Media
                | app::SymbolCategory::Document
                | app::SymbolCategory::Section
                | app::SymbolCategory::TimeMarker => false,
                _ => false,
            });
        if !cascade_delete {
            self.delete_selected_file(row, window, cx);
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        let epoch = match handle.project_epoch() {
            Ok(epoch) => epoch,
            Err(error) => {
                self.error = Some(crate::i18n::localize_error(&error).message.into());
                cx.notify();
                return;
            }
        };
        let origin = self.saved_origin(cx);
        self.saving = true;
        self.error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = handle.semantic_symbol_delete_impact(&symbol).await;
            if let Err(error) = this.update_in(cx, |inspector, window, cx| {
                if !inspector.origin_matches(&origin, cx) {
                    return;
                }
                inspector.saving = false;
                match result {
                    Ok(impact) => {
                        inspector.open_delete_impact_dialog(
                            impact,
                            epoch,
                            handle.clone(),
                            origin,
                            window,
                            cx,
                        );
                    }
                    Err(error) => {
                        inspector.error =
                            Some(crate::i18n::localize_error(&error).message.into());
                    }
                }
                window.refresh();
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "inspector delete impact update failed");
            }
        })
        .detach();
    }

    fn delete_selected_file(
        &mut self,
        row: app::SymbolRow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned() else {
            return;
        };
        let Some(source) = snapshot.text(row.file()).map(str::to_owned) else {
            return;
        };
        let Ok(path) = app::WorkspacePath::parse(row.file()) else {
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        let epoch = match handle.project_epoch() {
            Ok(epoch) => epoch,
            Err(error) => {
                self.error = Some(crate::i18n::localize_error(&error).message.into());
                cx.notify();
                return;
            }
        };
        let revision = app::FileRevision::from_bytes(source.as_bytes());
        let transaction = app::ProjectTransaction::new(epoch)
            .with_patch(app::ProjectPatch::delete(path, revision));
        let name = row.display_name().to_owned();
        let origin = self.saved_origin(cx);
        self.saving = true;
        self.error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = handle
                .commit_project_edit(transaction, Default::default())
                .await;
            if let Err(error) = this.update_in(cx, |inspector, window, cx| {
                if !inspector.origin_matches(&origin, cx) {
                    return;
                }
                inspector.saving = false;
                match result {
                    Ok(_) => {
                        inspector.finish_symbol_delete(&name, handle, window, cx);
                    }
                    Err(error) => {
                        inspector.error =
                            Some(crate::i18n::localize_error(&error).message.into());
                    }
                }
                window.refresh();
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "inspector delete update failed");
            }
        })
        .detach();
    }

    fn finish_symbol_delete(
        &mut self,
        name: &str,
        handle: app::AppHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected = None;
        self.selected_variant = None;
        self.selected_media.clear();
        self.media_rename = None;
        self.renaming = false;
        self.rename_error = None;
        self.last_saved_name.clear();
        self.last_saved_aliases.clear();
        self.last_saved_description.clear();
        self.last_saved_variant_name.clear();
        Toast::success(t!("workspace.inspector.deleted", name = name.to_owned()))
            .action(t!("workspace.inspector.undo"), move |_, cx| {
                let handle = handle.clone();
                cx.spawn(async move |cx| {
                    if let Err(error) = handle.undo_project().await {
                        cx.update(|cx| {
                            ErrorCenter::report("workspace.inspector.undo", error, cx);
                        });
                    }
                })
                .detach();
            })
            .push(window, cx);
    }

    fn open_delete_impact_dialog(
        &mut self,
        impact: app::SemanticSymbolDeleteImpact,
        epoch: app::ProjectEpoch,
        handle: app::AppHandle,
        origin: SavedOrigin,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let panel = cx.weak_entity();
        let symbol = impact.key().clone();
        let display_name = impact.display_name().to_owned();
        let reference_count = impact.reference_count();
        window.open_app_dialog(cx, move |_, cx| {
            let panel = panel.clone();
            let symbol = symbol.clone();
            let epoch = epoch.clone();
            let handle = handle.clone();
            let origin = origin.clone();
            let display_name = display_name.clone();
            let title_name = display_name.clone();
            let size = cx.global::<AppTheme>().style.default_size;
            let references = crate::format::integer(reference_count as i64);
            AppDialog::new("semantic-inspector-delete-symbol")
                .variant(DialogVariant::Destructive)
                .size(DialogSize::Small)
                .title(t!(
                    "workspace.inspector.delete_confirm_title",
                    name = title_name
                ))
                .actions(
                    DialogActions::new()
                        .cancel(t!("shell.action.cancel"))
                        .primary(t!("workspace.inspector.delete_confirm_action")),
                )
                .child(
                    v_flex()
                        .w_full()
                        .min_w_0()
                        .gap_1()
                        .child(
                            typography(div(), TypographyRole::Body, size, cx).child(t!(
                                "workspace.inspector.delete_confirm_references",
                                count = references
                            )),
                        )
                        .child(
                            typography(div(), TypographyRole::Caption, size, cx)
                                .text_color(cx.global::<AppTheme>().colors.text.muted)
                                .child(t!("workspace.inspector.delete_confirm_hint")),
                        ),
                )
                .on_confirm(move |_, window, cx| {
                    if let Some(panel) = panel.upgrade() {
                        let symbol = symbol.clone();
                        let epoch = epoch.clone();
                        let handle = handle.clone();
                        let origin = origin.clone();
                        let display_name = display_name.clone();
                        panel.update(cx, |inspector, cx| {
                            inspector.delete_symbol_permanently(
                                symbol,
                                epoch,
                                handle,
                                origin,
                                display_name,
                                window,
                                cx,
                            );
                        });
                    }
                    true
                })
        });
    }

    fn delete_symbol_permanently(
        &mut self,
        symbol: app::NodeKey,
        epoch: app::ProjectEpoch,
        handle: app::AppHandle,
        origin: SavedOrigin,
        display_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.saving || !self.origin_matches(&origin, cx) {
            return;
        }
        self.saving = true;
        self.error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = handle
                .delete_semantic_symbol_permanently(
                    epoch,
                    symbol,
                    CancellationToken::new(),
                )
                .await;
            if let Err(error) = this.update_in(cx, |inspector, window, cx| {
                if !inspector.origin_matches(&origin, cx) {
                    return;
                }
                inspector.saving = false;
                match result {
                    Ok(_) => {
                        inspector.finish_symbol_delete(&display_name, handle, window, cx);
                    }
                    Err(error) => {
                        inspector.error =
                            Some(crate::i18n::localize_error(&error).message.into());
                    }
                }
                window.refresh();
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "inspector delete update failed");
            }
        })
        .detach();
    }
}

fn is_revision_conflict(error: &app::AppError) -> bool {
    matches!(
        error.code().as_str(),
        "project_model.revision_conflict" | "workspace.revision_conflict"
    )
}

fn apply_local_edit(source: &str, range: Range<usize>, replacement: &str) -> String {
    if range.start > range.end || source.get(range.clone()).is_none() {
        return source.to_owned();
    }
    let mut updated = String::with_capacity(source.len() + replacement.len());
    updated.push_str(&source[..range.start]);
    updated.push_str(replacement);
    updated.push_str(&source[range.end..]);
    updated
}

fn pending_replacement(
    source: &str,
    pending: &PendingEdit,
) -> Option<(Range<usize>, String, String)> {
    let (range, replacement) = match pending {
        PendingEdit::Name { name } => {
            (entity_name_value_range(source)?, escape_xml_attribute(name))
        }
        PendingEdit::Aliases { aliases } => alias_replacement(source, aliases)?,
        PendingEdit::Category { category } => (
            entity_attribute_value_range(source, "kind")?,
            escape_xml_attribute(category.as_str()),
        ),
        PendingEdit::VariantName { variant, name } => {
            let (range, _) = variant_name_attribute(source, variant)?;
            (range, escape_xml_attribute(name))
        }
        PendingEdit::Description {
            variant,
            description,
        } => description_replacement(source, variant, description)?,
        PendingEdit::DeleteVariant { variant } => {
            (variant_element_range(source, variant)?, String::new())
        }
        PendingEdit::MediaOrder { variant, order } => {
            media_reorder_replacement(source, variant, order)?
        }
    };
    let expected = source.get(range.clone())?.to_owned();
    Some((range, expected, replacement))
}

fn entity_kind_label(row: &app::SymbolRow) -> SharedString {
    match row.category() {
        app::SymbolCategory::Entity => {
            EntityCategory::from_kind(row.entity_kind().map(|kind| kind.as_str())).label()
        }
        app::SymbolCategory::Document => t!("workspace.library.kind.document").into(),
        app::SymbolCategory::Project
        | app::SymbolCategory::Variant
        | app::SymbolCategory::Media
        | app::SymbolCategory::Section
        | app::SymbolCategory::TimeMarker
        | app::SymbolCategory::GenerationNode => t!("workspace.inspector.kind.other").into(),
        _ => t!("workspace.inspector.kind.other").into(),
    }
}

fn generation_status_label(
    row: &app::SymbolRow,
    snapshot: &app::SemanticSnapshot,
) -> Option<(StatusTone, &'static str)> {
    if row.generation_locked() {
        return Some((StatusTone::Warning, "canvas.semantic.status.locked"));
    }
    let key = app::NodeKey::new(row.scope().clone(), row.root().clone());
    let status = SemanticCardStatus::from_node_state(snapshot.core().node_state_in(&key));
    match status {
        SemanticCardStatus::Missing | SemanticCardStatus::Invalid => {
            status.label_key().map(|key| (status.tone(), key))
        }
        SemanticCardStatus::Neutral | SemanticCardStatus::Ready => None,
    }
}

fn generation_action_key(row: &app::SymbolRow) -> &'static str {
    match row.generation_kind() {
        Some(GenerationKind::Video) => "workspace.inspector.generation.generate_video",
        Some(GenerationKind::Audio) => "workspace.inspector.generation.generate_audio",
        Some(GenerationKind::Text) => "workspace.inspector.generation.generate_text",
        _ => "workspace.inspector.generation.generate_image",
    }
}

fn category_concept(row: &app::SymbolRow) -> Concept {
    if row.category() == app::SymbolCategory::GenerationNode {
        return match row.generation_kind() {
            Some(GenerationKind::Text) => Concept::Document,
            Some(GenerationKind::Image) => Concept::Image,
            Some(GenerationKind::Video) => Concept::Video,
            Some(GenerationKind::Audio) => Concept::Audio,
            Some(_) | None => Concept::Generate,
        };
    }
    match EntityCategory::from_kind(row.entity_kind().map(|kind| kind.as_str())) {
        EntityCategory::Character => Concept::Personalization,
        EntityCategory::Location => Concept::Scene,
        EntityCategory::Prop => Concept::AssetLibrary,
        EntityCategory::Style => Concept::Appearance,
        EntityCategory::Voice => Concept::Audio,
        EntityCategory::Other => Concept::Projects,
    }
}

fn default_variant(snapshot: &app::SemanticSnapshot, address: &str) -> Option<String> {
    variants(snapshot, address)
        .into_iter()
        .next()
        .map(|(variant, _)| variant)
}

fn variant_selection(snapshot: &app::SemanticSnapshot, address: &str) -> Option<String> {
    match snapshot.resolve_row(address) {
        Some(row) if row.category() == app::SymbolCategory::Variant => row
            .members()
            .first()
            .map(|variant| variant.as_str().to_owned()),
        Some(_) | None => default_variant(snapshot, address),
    }
}

fn variant_exists(snapshot: &app::SemanticSnapshot, address: &str, variant: &str) -> bool {
    variants(snapshot, address)
        .iter()
        .any(|(id, _)| id == variant)
}

fn variants(snapshot: &app::SemanticSnapshot, address: &str) -> Vec<(String, String)> {
    let Some(root) = snapshot.resolve_row(address) else {
        return Vec::new();
    };
    let mut variants = snapshot
        .core()
        .symbols()
        .filter(|row| row.category() == app::SymbolCategory::Variant && row.root() == root.root())
        .filter_map(|row| {
            row.members().first().map(|variant| {
                (
                    variant.as_str().to_owned(),
                    row.display_name().to_owned(),
                    row.definition().start,
                )
            })
        })
        .collect::<Vec<_>>();
    variants.sort_by(|left, right| {
        (left.0 != "default")
            .cmp(&(right.0 != "default"))
            .then_with(|| left.2.cmp(&right.2))
    });
    variants
        .into_iter()
        .map(|(id, name, _)| (id, name))
        .collect()
}

fn variant_description(
    snapshot: &app::SemanticSnapshot,
    address: &str,
    variant: &str,
) -> Option<String> {
    let root = snapshot.resolve_row(address)?;
    snapshot
        .core()
        .symbols()
        .find(|row| {
            row.category() == app::SymbolCategory::Variant
                && row.root() == root.root()
                && row
                    .members()
                    .first()
                    .is_some_and(|id| id.as_str() == variant)
        })
        .and_then(|row| {
            row.description()
                .or_else(|| row.summary())
                .map(str::to_owned)
        })
}

struct MediaEntry {
    id: String,
    name: String,
    source: String,
}

fn media_rows(snapshot: &app::SemanticSnapshot, address: &str, variant: &str) -> Vec<MediaEntry> {
    let Some(root) = snapshot.resolve_row(address) else {
        return Vec::new();
    };
    let mut rows = snapshot
        .core()
        .symbols()
        .filter(|row| row.category() == app::SymbolCategory::Media && row.root() == root.root())
        .filter(|row| {
            row.members()
                .first()
                .is_some_and(|id| id.as_str() == variant)
        })
        .filter_map(|row| {
            let source = row.media_source()?.to_owned();
            let id = row
                .members()
                .get(1)
                .map(|id| id.as_str().to_owned())
                .unwrap_or_default();
            Some((
                row.definition().start,
                MediaEntry {
                    name: row.display_name().to_owned(),
                    id,
                    source,
                },
            ))
        })
        .collect::<Vec<_>>();
    rows.sort_by_key(|(position, _)| *position);
    rows.into_iter().map(|(_, row)| row).collect()
}

fn media_reference(root: &str, variant: &str, media_id: &str) -> String {
    format!("@{{{root}/{variant}/{media_id}}}")
}

fn media_primary_badge_label(is_default_variant: bool) -> SharedString {
    if is_default_variant {
        t!("workspace.inspector.cover_media").into()
    } else {
        t!("workspace.inspector.primary_media").into()
    }
}

fn media_set_primary_label(is_default_variant: bool) -> SharedString {
    if is_default_variant {
        t!("workspace.inspector.set_cover_media").into()
    } else {
        t!("workspace.inspector.set_primary_media").into()
    }
}

fn generation_input_bindings(
    snapshot: &app::SemanticSnapshot,
    row: &app::SymbolRow,
) -> Vec<app::InputBinding> {
    let Some(text) = snapshot.text(row.file()) else {
        return Vec::new();
    };
    project_model::parse_generation_node(text, row.revision())
        .value()
        .map(|node| node.inputs().to_vec())
        .unwrap_or_default()
}

fn canonical_target(target: &str) -> String {
    app::Target::parse(target)
        .map(|target| target.as_str().to_owned())
        .unwrap_or_else(|_| target.to_owned())
}

#[derive(Clone, Debug)]
struct ResolvedMediaLabel {
    name: String,
    filename: String,
    display: String,
}

impl ResolvedMediaLabel {
    fn new(name: Option<&str>, filename: String) -> Self {
        let name = name
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| filename.clone());
        let display = if name != filename {
            format!("{name} · {filename}")
        } else {
            name.clone()
        };
        Self {
            name,
            filename,
            display,
        }
    }
}

fn normalized_media_key(path: &str) -> &str {
    path.strip_prefix("media/").unwrap_or(path)
}

fn workspace_media_path(path: &str) -> String {
    if path.starts_with("media/") {
        path.to_owned()
    } else {
        format!("media/{path}")
    }
}

fn media_filename(path: &str) -> String {
    normalized_media_key(path)
        .rsplit('/')
        .next()
        .unwrap_or(path)
        .to_owned()
}

fn resolve_media_label(
    canvas_media: &[CanvasMediaNode],
    snapshot: Option<&app::SemanticSnapshot>,
    path: &str,
) -> ResolvedMediaLabel {
    let key = normalized_media_key(path);
    if let Some(node) = canvas_media
        .iter()
        .find(|node| normalized_media_key(node.path().as_str()) == key)
    {
        return ResolvedMediaLabel::new(Some(node.title()), node.filename().to_owned());
    }
    if let Some(snapshot) = snapshot
        && let Some(row) = snapshot.symbols().find(|row| {
            row.category() == app::SymbolCategory::Media
                && row
                    .media_source()
                    .is_some_and(|source| normalized_media_key(source) == key)
        })
    {
        let filename = row
            .media_source()
            .map(media_filename)
            .unwrap_or_else(|| media_filename(path));
        return ResolvedMediaLabel::new(Some(row.display_name()), filename);
    }
    ResolvedMediaLabel::new(None, media_filename(path))
}

fn target_base_address(target: &str) -> String {
    app::Target::parse(target)
        .map(|target| target.address_text())
        .unwrap_or_else(|_| target.split('#').next().unwrap_or(target).to_owned())
}

fn binding_target_is_video(
    snapshot: &app::SemanticSnapshot,
    scope: &app::SymbolScope,
    target: &str,
) -> bool {
    let base = target_base_address(target);
    if let Ok(resolved) = snapshot.resolve_reference_in_scope(scope, &base) {
        if resolved
            .media()
            .is_some_and(|media| media.media_type() == project_model::MediaType::Video)
        {
            return true;
        }
        if resolved.generation_kind() == Some(GenerationKind::Video) {
            return true;
        }
    }
    app::Target::parse(target)
        .ok()
        .and_then(|target| target.media_path().map(media_asset_type))
        .is_some_and(|asset| asset == app::AssetType::Video)
}

fn input_role_label_key(role: &str) -> &'static str {
    match role {
        "first-frame" => "canvas.semantic.role.first_frame",
        "last-frame" => "canvas.semantic.role.last_frame",
        "reference-image" => "canvas.semantic.role.reference_image",
        "style-reference" => "canvas.semantic.role.style_reference",
        "inpaint-mask" => "canvas.semantic.role.inpaint_mask",
        "control-depth" => "canvas.semantic.role.control_depth",
        "control-pose" => "canvas.semantic.role.control_pose",
        "reference-video" => "canvas.semantic.role.reference_video",
        "voice-reference" => "canvas.semantic.role.voice_reference",
        "audio-reference" => "canvas.semantic.role.audio_reference",
        "background-audio" => "canvas.semantic.role.background_audio",
        "lip-sync-audio" => "canvas.semantic.role.lip_sync_audio",
        "system-context" => "canvas.semantic.role.system_context",
        "sequence" => "canvas.semantic.role.sequence",
        "attachment" => "canvas.semantic.role.attachment",
        _ => "canvas.semantic.role.attachment",
    }
}

fn input_role_label(role: &str) -> String {
    t!(input_role_label_key(role)).into_owned()
}

fn time_editor_value(milliseconds: u64) -> String {
    let seconds = milliseconds / 1000;
    let remainder = milliseconds % 1000;
    if remainder == 0 {
        return format!("{seconds}s");
    }
    let digits = format!("{remainder:03}");
    format!("{seconds}.{}s", digits.trim_end_matches('0'))
}

fn ratio_percent_text(basis_points: u64) -> String {
    let whole = basis_points / 100;
    let remainder = basis_points % 100;
    if remainder == 0 {
        return format!("{whole}%");
    }
    let digits = format!("{remainder:02}");
    format!("{whole}.{}%", digits.trim_end_matches('0'))
}

fn preview_slot_transform_badge(slot: &BoundSlot) -> Option<String> {
    let selector = match slot.source() {
        SlotSource::Media { selector, .. } => *selector,
        _ => None,
    };
    match slot.transform() {
        SlotTransform::FirstFrame => {
            Some(t!("workspace.inspector.generation.transform.first_frame").into_owned())
        }
        SlotTransform::LastFrame => {
            Some(t!("workspace.inspector.generation.transform.last_frame").into_owned())
        }
        SlotTransform::Time => match selector {
            Some(SelectorValue::Time(time)) => Some(time_editor_value(time.get())),
            _ => None,
        },
        SlotTransform::Frame => match selector {
            Some(SelectorValue::Frame(index)) => Some(
                t!(
                    "workspace.inspector.generation.transform.frame",
                    index = index.get()
                )
                .into_owned(),
            ),
            _ => None,
        },
        SlotTransform::Ratio => match selector {
            Some(SelectorValue::Ratio(ratio)) => Some(ratio_percent_text(ratio.get())),
            _ => None,
        },
        SlotTransform::Whole | SlotTransform::Range => None,
        _ => None,
    }
}

fn preview_slot_source_details(
    source: &SlotSource,
    snapshot: Option<&app::SemanticSnapshot>,
    canvas_media: &[CanvasMediaNode],
) -> (String, Option<String>, Option<String>) {
    match source {
        SlotSource::Media { path, .. } => {
            let label = resolve_media_label(canvas_media, snapshot, path);
            let jump = app::Target::media(path.clone()).as_braced();
            let thumbnail = matches!(
                media_asset_type(path),
                app::AssetType::Image | app::AssetType::Video
            )
            .then(|| workspace_media_path(path));
            (label.display, Some(jump), thumbnail)
        }
        SlotSource::TextOutput { node } => {
            let display = snapshot
                .and_then(|snapshot| snapshot.resolve_row(node.as_str()))
                .map(|row| row.display_name().to_owned())
                .unwrap_or_else(|| node.as_str().to_owned());
            (display, Some(format!("@{{{}}}", node.as_str())), None)
        }
        SlotSource::Marker { address } => {
            let display = snapshot
                .and_then(|snapshot| snapshot.resolve_reference(address).ok())
                .map(|resolved| resolved.display_name().to_owned())
                .unwrap_or_else(|| address.clone());
            (display, Some(format!("@{{{address}}}")), None)
        }
        SlotSource::PendingUpstream { node, display_name } => (
            display_name.clone(),
            Some(format!("@{{{}}}", node.as_str())),
            None,
        ),
        _ => (source.identity(), None, None),
    }
}

fn input_primary_image_path(
    snapshot: &app::SemanticSnapshot,
    scope: &app::SymbolScope,
    target: &str,
) -> Option<String> {
    let canonical = canonical_target(target);
    if let Ok(resolved) = snapshot.resolve_reference_in_scope(scope, &canonical) {
        if let Some(media) = resolved.media() {
            return matches!(
                media.media_type(),
                project_model::MediaType::Image | project_model::MediaType::Video
            )
            .then(|| workspace_media_path(media.path()));
        }
    }
    if let Some(path) = app::Target::parse(&canonical)
        .ok()
        .and_then(|target| target.media_path().map(str::to_owned))
    {
        return matches!(
            media_asset_type(&path),
            app::AssetType::Image | app::AssetType::Video
        )
        .then(|| workspace_media_path(&path));
    }
    let base = target_base_address(target);
    let parsed = app::Target::parse(&base).ok()?;
    let root = parsed.root()?;
    let variant = parsed
        .members()
        .first()
        .map(|member| member.as_str().to_owned());
    let media_rows = snapshot
        .symbols()
        .filter(|row| {
            (row.scope() == scope || row.scope().is_global())
                && row.category() == app::SymbolCategory::Media
                && row.root() == root
                && matches!(
                    row.media_type(),
                    Some(project_model::MediaType::Image | project_model::MediaType::Video)
                )
        })
        .collect::<Vec<_>>();
    let selected = match variant {
        Some(variant) => media_rows
            .iter()
            .find(|row| {
                row.members()
                    .first()
                    .is_some_and(|member| member.as_str() == variant.as_str())
            })
            .copied(),
        None => media_rows
            .iter()
            .find(|row| {
                row.members()
                    .first()
                    .is_some_and(|member| member.is_base_variant())
            })
            .copied()
            .or_else(|| media_rows.first().copied()),
    }?;
    selected.media_source().map(workspace_media_path)
}

fn input_target_media_label(
    canvas_media: &[CanvasMediaNode],
    snapshot: &app::SemanticSnapshot,
    scope: &app::SymbolScope,
    target: &str,
) -> Option<ResolvedMediaLabel> {
    let canonical = canonical_target(target);
    if let Ok(parsed) = app::Target::parse(&canonical)
        && let Some(path) = parsed.media_path()
    {
        return Some(resolve_media_label(
            canvas_media,
            Some(snapshot),
            path,
        ));
    }
    let resolved = snapshot.resolve_reference_in_scope(scope, &canonical).ok()?;
    if resolved.category() != app::SymbolCategory::Media {
        return None;
    }
    let media = resolved.media()?;
    Some(resolve_media_label(
        canvas_media,
        Some(snapshot),
        media.path(),
    ))
}

fn input_target_display_name(
    canvas_media: &[CanvasMediaNode],
    snapshot: &app::SemanticSnapshot,
    scope: &app::SymbolScope,
    target: &str,
) -> String {
    if let Some(label) = input_target_media_label(canvas_media, snapshot, scope, target) {
        return label.display;
    }
    let canonical = canonical_target(target);
    if let Ok(resolved) = snapshot.resolve_reference_in_scope(scope, &canonical) {
        return resolved.display_name().to_owned();
    }
    let base = target_base_address(target);
    if let Some(row) = snapshot.resolve_row_in_scope(scope, &base) {
        return row.display_name().to_owned();
    }
    base.rsplit('/').next().unwrap_or(base.as_str()).to_owned()
}

fn placeholder_thumbnail(icon: Concept, width: f32, aspect: f32, cx: &App) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    div()
        .w(px(width))
        .h(px(width / aspect))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .border_1()
        .border_color(theme.colors.border.subtle)
        .rounded(theme.style.radius.sm)
        .overflow_hidden()
        .bg(theme.colors.surface.sunken)
        .child(
            Icon::new(concept(icon))
                .with_size(Size::Small)
                .text_color(theme.colors.text.muted),
        )
        .into_any_element()
}

fn preview_slot_concept(role: &str, pending: bool, has_transform: bool) -> Concept {
    if pending {
        Concept::Generate
    } else if role == "sequence" {
        Concept::Canvas
    } else if role == "reference-video" || has_transform {
        Concept::Video
    } else if matches!(
        role,
        "voice-reference" | "audio-reference" | "background-audio" | "lip-sync-audio"
    ) {
        Concept::Audio
    } else if matches!(
        role,
        "first-frame"
            | "last-frame"
            | "reference-image"
            | "style-reference"
            | "inpaint-mask"
            | "control-depth"
            | "control-pose"
    ) {
        Concept::Image
    } else {
        Concept::Attachment
    }
}

fn compiled_prompt_text_view_style(cx: &App) -> TextViewStyle {
    let theme = cx.global::<AppTheme>();
    TextViewStyle::default().code_block(
        StyleRefinement::default()
            .border_0()
            .p(Pixels::ZERO)
            .bg(theme.transparent())
            .text_color(theme.colors.text.secondary),
    )
}

fn fenced_markdown(text: &str) -> String {
    let fence = fence_for(text);
    format!("{fence}\n{text}\n{fence}")
}

#[derive(Clone)]
struct GenerationOutputMedia {
    item: MediaItem,
    path: app::WorkspacePath,
    asset_type: app::AssetType,
}

fn generation_output_media(
    row: &app::SymbolRow,
    snapshot: &app::SemanticSnapshot,
    revision: u64,
) -> Option<GenerationOutputMedia> {
    let key = app::NodeKey::new(row.scope().clone(), row.root().clone());
    let (output, _) = snapshot.core().output_media_in(&key)?;
    let workspace = workspace_media_path(output);
    let path = app::WorkspacePath::parse(&workspace).ok()?;
    let label = media_filename(&workspace);
    let asset_type = image_asset_type(&workspace);
    let item = MediaItem::new(
        SharedString::from(format!(
            "semantic-generation-output-{}-{workspace}",
            row.root().as_str()
        )),
        SharedString::from(label),
        asset_type,
        MediaSource::ProjectFile(path.clone()),
    )
    .revision(revision);
    Some(GenerationOutputMedia {
        item,
        path,
        asset_type,
    })
}

fn generation_output_thumbnail_request(
    output: &GenerationOutputMedia,
    window: &Window,
) -> Option<ThumbnailRequest> {
    matches!(
        output.asset_type,
        app::AssetType::Image | app::AssetType::Video
    )
    .then(|| {
        ThumbnailRequest::new(
            output.item.clone(),
            gpui_kit::Size {
                width: px(OUTPUT_THUMBNAIL_WIDTH),
                height: px(OUTPUT_THUMBNAIL_WIDTH / OUTPUT_THUMBNAIL_ASPECT),
            },
            window.scale_factor(),
            MediaFit::Cover,
            DecodeTier::Thumbnail,
        )
    })
}

fn semantic_thumbnail_request(
    id: &str,
    label: &str,
    path: &str,
    width: f32,
    aspect: f32,
    window: &Window,
) -> Option<ThumbnailRequest> {
    let workspace_path = app::WorkspacePath::parse(path).ok()?;
    let item = MediaItem::new(
        SharedString::from(id.to_owned()),
        SharedString::from(label.to_owned()),
        image_asset_type(path),
        MediaSource::ProjectFile(workspace_path),
    );
    Some(ThumbnailRequest::new(
        item,
        gpui_kit::Size {
            width: px(width),
            height: px(width / aspect),
        },
        window.scale_factor(),
        MediaFit::Cover,
        DecodeTier::Thumbnail,
    ))
}

fn exclusive_counterpart(
    schema: &app::SemanticModelSchema,
    role: app::ReferenceRole,
) -> Option<String> {
    for pair in schema.exclusive_role_groups() {
        let labels = if pair.left.iter().any(|candidate| *candidate == role) {
            pair.right
                .iter()
                .map(|candidate| input_role_label(candidate.as_str()))
                .collect::<Vec<_>>()
        } else if pair.right.iter().any(|candidate| *candidate == role) {
            pair.left
                .iter()
                .map(|candidate| input_role_label(candidate.as_str()))
                .collect::<Vec<_>>()
        } else {
            continue;
        };
        if !labels.is_empty() {
            return Some(labels.join(" / "));
        }
    }
    None
}

fn generation_capability_tags(schema: &app::SemanticModelSchema) -> Vec<String> {
    let mut tags = Vec::new();
    let has_first = schema
        .input_roles()
        .iter()
        .any(|spec| matches!(spec.role, app::ReferenceRole::FirstFrame));
    let has_last = schema
        .input_roles()
        .iter()
        .any(|spec| matches!(spec.role, app::ReferenceRole::LastFrame));
    if has_first || has_last {
        let mut parts = Vec::new();
        if has_first {
            parts.push(t!("canvas.semantic.role.first_frame").into_owned());
        }
        if has_last {
            parts.push(t!("canvas.semantic.role.last_frame").into_owned());
        }
        tags.push(parts.join(" · "));
    }
    for spec in schema.input_roles() {
        if matches!(
            spec.role,
            app::ReferenceRole::FirstFrame | app::ReferenceRole::LastFrame
        ) {
            continue;
        }
        let role_label = input_role_label(spec.role.as_str());
        let mut tag = if spec.maximum > 1 {
            t!(
                "workspace.inspector.inputs.capability_limit",
                role = role_label.clone(),
                max = spec.maximum
            )
            .into_owned()
        } else {
            role_label
        };
        if let Some(others) = exclusive_counterpart(schema, spec.role) {
            tag.push_str(
                &t!(
                    "workspace.inspector.inputs.capability_excludes",
                    roles = others
                )
                .into_owned(),
            );
        }
        tags.push(tag);
    }
    tags
}

fn generation_input_warnings(
    bindings: &[app::InputBinding],
    schema: &app::SemanticModelSchema,
) -> Vec<String> {
    let mut warnings = Vec::new();
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for binding in bindings {
        let role = binding.role();
        if role == "sequence" {
            continue;
        }
        if schema
            .input_roles()
            .iter()
            .any(|spec| spec.role.as_str() == role)
        {
            *counts.entry(role.to_owned()).or_default() += 1;
        } else {
            let message = t!(
                "workspace.inspector.inputs.unsupported",
                role = input_role_label(role)
            )
            .into_owned();
            if !warnings.contains(&message) {
                warnings.push(message);
            }
        }
    }
    for spec in schema.input_roles() {
        let count = counts.get(spec.role.as_str()).copied().unwrap_or_default();
        if count > usize::from(spec.maximum) {
            warnings.push(
                t!(
                    "workspace.inspector.inputs.over_limit",
                    role = input_role_label(spec.role.as_str()),
                    max = spec.maximum
                )
                .into_owned(),
            );
        }
    }
    for pair in schema.exclusive_role_groups() {
        let left = pair
            .left
            .iter()
            .find(|role| counts.get(role.as_str()).copied().unwrap_or_default() > 0);
        let right = pair
            .right
            .iter()
            .find(|role| counts.get(role.as_str()).copied().unwrap_or_default() > 0);
        if let (Some(left), Some(right)) = (left, right) {
            warnings.push(
                t!(
                    "workspace.inspector.inputs.mutually_exclusive",
                    left = input_role_label(left.as_str()),
                    right = input_role_label(right.as_str())
                )
                .into_owned(),
            );
        }
    }
    warnings
}

fn input_roles_for_generation(kind: GenerationKind) -> &'static [&'static str] {
    match kind {
        GenerationKind::Video => &[
            "first-frame",
            "last-frame",
            "reference-image",
            "style-reference",
            "reference-video",
            "audio-reference",
            "lip-sync-audio",
        ],
        GenerationKind::Image => &[
            "reference-image",
            "style-reference",
            "inpaint-mask",
            "control-depth",
            "control-pose",
        ],
        GenerationKind::Audio => &[
            "voice-reference",
            "audio-reference",
            "background-audio",
            "lip-sync-audio",
        ],
        GenerationKind::Text => &["system-context", "attachment"],
        _ => &["attachment"],
    }
}

fn input_role_supported_by_schema(role: &str, schema: Option<&app::SemanticModelSchema>) -> bool {
    if role == "sequence" || schema.is_none() {
        return true;
    }
    schema.is_some_and(|schema| {
        schema
            .input_roles()
            .iter()
            .any(|spec| spec.role.as_str() == role)
    })
}

fn node_kind_allows_role(kind: GenerationKind, role: &str) -> bool {
    match role {
        "sequence" => kind == GenerationKind::Video,
        "first-frame" | "last-frame" | "reference-image" | "style-reference" | "inpaint-mask"
        | "control-depth" | "control-pose" => {
            matches!(kind, GenerationKind::Image | GenerationKind::Video)
        }
        "reference-video" => kind == GenerationKind::Video,
        "voice-reference" | "audio-reference" | "background-audio" | "lip-sync-audio" => {
            kind == GenerationKind::Audio
        }
        "system-context" => kind == GenerationKind::Text,
        _ => true,
    }
}

fn entity_allows_role(snapshot: &app::SemanticSnapshot, row: &app::SymbolRow, role: &str) -> bool {
    if role == "sequence" || role == "system-context" {
        return false;
    }
    let is_voice = row.entity_kind().or_else(|| {
        snapshot
            .resolve_row(row.root().as_str())
            .and_then(|root| root.entity_kind())
    }) == Some(app::EntityKind::Voice);
    if matches!(
        role,
        "voice-reference" | "audio-reference" | "background-audio" | "lip-sync-audio"
    ) {
        is_voice
    } else {
        !is_voice
    }
}

fn media_allows_role(media_type: Option<project_model::MediaType>, role: &str) -> bool {
    match role {
        "first-frame" | "last-frame" => matches!(
            media_type,
            Some(project_model::MediaType::Image | project_model::MediaType::Video)
        ),
        "reference-image" | "style-reference" | "inpaint-mask" | "control-depth"
        | "control-pose" => media_type == Some(project_model::MediaType::Image),
        "reference-video" | "sequence" => media_type == Some(project_model::MediaType::Video),
        "voice-reference" | "audio-reference" | "background-audio" | "lip-sync-audio" => {
            media_type == Some(project_model::MediaType::Audio)
        }
        _ => false,
    }
}

fn is_multi_select_role(role: &str) -> bool {
    matches!(
        role,
        "reference-image"
            | "style-reference"
            | "reference-video"
            | "audio-reference"
            | "sequence"
            | "system-context"
            | "attachment"
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InputCandidateSource {
    Entity,
    CanvasMedia,
    GenerationNode,
    ProjectMedia,
}

const INPUT_PICKER_SOURCES: [InputCandidateSource; 4] = [
    InputCandidateSource::Entity,
    InputCandidateSource::CanvasMedia,
    InputCandidateSource::GenerationNode,
    InputCandidateSource::ProjectMedia,
];

fn input_candidate_source_key(source: InputCandidateSource) -> &'static str {
    match source {
        InputCandidateSource::Entity => "entity",
        InputCandidateSource::CanvasMedia => "canvas",
        InputCandidateSource::GenerationNode => "node",
        InputCandidateSource::ProjectMedia => "media",
    }
}

fn input_candidate_source_label(source: InputCandidateSource) -> String {
    match source {
        InputCandidateSource::Entity => {
            t!("workspace.inspector.inputs.picker_filter_entities").into_owned()
        }
        InputCandidateSource::CanvasMedia => {
            t!("workspace.inspector.inputs.picker_filter_canvas").into_owned()
        }
        InputCandidateSource::GenerationNode => {
            t!("workspace.inspector.inputs.picker_filter_nodes").into_owned()
        }
        InputCandidateSource::ProjectMedia => {
            t!("workspace.inspector.inputs.picker_filter_media").into_owned()
        }
    }
}

fn compact_candidate_title(title: &str) -> String {
    let trimmed = title.trim();
    let (stem, extension) = match trimmed.rsplit_once('.') {
        Some((stem, extension))
            if !extension.is_empty()
                && extension.chars().count() <= 8
                && extension
                    .chars()
                    .all(|character| character.is_ascii_alphanumeric()) =>
        {
            (stem, Some(extension))
        }
        _ => (trimmed, None),
    };
    let hash_like = stem.chars().count() >= 24
        && stem
            .chars()
            .all(|character| character.is_ascii_hexdigit() || character == '-' || character == '_');
    if !hash_like {
        return trimmed.to_owned();
    }
    let prefix = stem.chars().take(8).collect::<String>();
    match extension {
        Some(extension) => format!("{prefix}….{extension}"),
        None => format!("{prefix}…"),
    }
}

fn media_extension_label(
    filename: &str,
    media_type: Option<project_model::MediaType>,
) -> String {
    if let Some((_, extension)) = filename.rsplit_once('.')
        && !extension.is_empty()
        && extension.chars().count() <= 8
        && extension
            .chars()
            .all(|character| character.is_ascii_alphanumeric())
    {
        return extension.to_ascii_uppercase();
    }
    match media_type {
        Some(project_model::MediaType::Image) => t!("media.type.image").into_owned(),
        Some(project_model::MediaType::Video) => t!("media.type.video").into_owned(),
        Some(project_model::MediaType::Audio) => t!("media.type.audio").into_owned(),
        _ => t!("media.type.other").into_owned(),
    }
}

fn media_candidate_concept(media_type: Option<project_model::MediaType>) -> Concept {
    match media_type {
        Some(project_model::MediaType::Image) => Concept::Image,
        Some(project_model::MediaType::Video) => Concept::Video,
        Some(project_model::MediaType::Audio) => Concept::Audio,
        _ => Concept::Document,
    }
}

fn generation_node_candidate_concept(kind: GenerationKind) -> Concept {
    match kind {
        GenerationKind::Image => Concept::Image,
        GenerationKind::Video => Concept::Video,
        GenerationKind::Audio => Concept::Audio,
        GenerationKind::Text => Concept::Document,
        _ => Concept::Document,
    }
}

fn candidate_entity_kind_label(
    snapshot: &app::SemanticSnapshot,
    symbol: &app::SymbolRow,
) -> String {
    let kind = symbol.entity_kind().or_else(|| {
        snapshot
            .resolve_row(symbol.root().as_str())
            .and_then(|row| row.entity_kind())
    });
    EntityCategory::from_kind(kind.map(|kind| kind.as_str()))
        .label()
        .to_string()
}

fn candidate_search_text(parts: &[&str]) -> String {
    parts
        .iter()
        .filter(|part| !part.trim().is_empty())
        .map(|part| part.trim().to_lowercase())
        .collect::<Vec<_>>()
        .join("\n")
}

fn input_picker_thumbnail_id(candidate: &AddInputCandidate) -> String {
    format!(
        "semantic-input-picker-thumb-{}",
        candidate
            .thumbnail_id
            .as_deref()
            .unwrap_or(candidate.target.as_str())
    )
}

fn input_picker_card_id(candidate: &AddInputCandidate) -> String {
    format!(
        "generation-input-picker-card-{}",
        candidate
            .thumbnail_id
            .as_deref()
            .unwrap_or(candidate.target.as_str())
    )
}

#[derive(Clone, Debug)]
struct AddInputCandidate {
    label: String,
    target: String,
    name: Option<String>,
    filename: Option<String>,
    thumbnail_path: Option<String>,
    thumbnail_id: Option<String>,
    title: String,
    subtitle: String,
    search_text: String,
    source: InputCandidateSource,
    media_icon: Concept,
}

fn add_input_menu_entries(
    snapshot: &app::SemanticSnapshot,
    row: &app::SymbolRow,
    schema: Option<&app::SemanticModelSchema>,
    canvas_media: &[CanvasMediaNode],
) -> Vec<(String, String, Vec<AddInputCandidate>)> {
    let kind = row.generation_kind().unwrap_or(GenerationKind::Text);
    add_input_menu_entries_for_roles(
        snapshot,
        row,
        schema,
        canvas_media,
        input_roles_for_generation(kind),
    )
}

fn add_input_menu_entries_for_roles(
    snapshot: &app::SemanticSnapshot,
    row: &app::SymbolRow,
    schema: Option<&app::SemanticModelSchema>,
    canvas_media: &[CanvasMediaNode],
    roles: &[&str],
) -> Vec<(String, String, Vec<AddInputCandidate>)> {
    let mut entries = Vec::new();
    for role in roles {
        if !input_role_supported_by_schema(role, schema) {
            continue;
        }
        let mut candidates: Vec<AddInputCandidate> = Vec::new();
        let mut seen_media: BTreeSet<String> = snapshot
            .symbols()
            .filter(|symbol| {
                symbol.category() == app::SymbolCategory::Media
                    && media_allows_role(symbol.media_type(), role)
            })
            .filter_map(|symbol| {
                symbol
                    .media_source()
                    .map(|source| normalized_media_key(source).to_owned())
            })
            .collect();
        for node in snapshot.core().generation_nodes() {
            if node.root().as_str() == row.root().as_str() {
                continue;
            }
            let node_kind = node.generation_kind().unwrap_or(GenerationKind::Text);
            if !node_kind_allows_role(node_kind, role) {
                continue;
            }
            let target = node.address().to_owned();
            if candidates.iter().any(|existing| existing.target == target) {
                continue;
            }
            let display_name = node.display_name();
            let title_source = if display_name.trim().is_empty() {
                target.as_str()
            } else {
                display_name
            };
            let title = compact_candidate_title(title_source);
            let subtitle = t!("workspace.inspector.inputs.picker_source_node").into_owned();
            let thumbnail_path = input_primary_image_path(snapshot, node.scope(), &target);
            let aliases = node.aliases().join(" ");
            let search_text = candidate_search_text(&[
                title.as_str(),
                subtitle.as_str(),
                target.as_str(),
                display_name,
                node.root().as_str(),
                aliases.as_str(),
            ]);
            candidates.push(AddInputCandidate {
                label: t!(
                    "workspace.inspector.inputs.from_node",
                    name = node.display_name()
                )
                .into_owned(),
                target,
                name: None,
                filename: None,
                thumbnail_path,
                thumbnail_id: None,
                title,
                subtitle,
                search_text,
                source: InputCandidateSource::GenerationNode,
                media_icon: generation_node_candidate_concept(node_kind),
            });
        }
        for node in canvas_media {
            if !media_allows_role(Some(node.media_type()), role) {
                continue;
            }
            let key = normalized_media_key(node.path().as_str());
            let target = canonical_target(node.address());
            if candidates
                .iter()
                .any(|existing| existing.target == target)
                || !seen_media.insert(key.to_owned())
            {
                continue;
            }
            let label = resolve_media_label(canvas_media, Some(snapshot), node.path().as_str());
            let title_source = if label.name.trim().is_empty() {
                label.filename.as_str()
            } else {
                label.name.as_str()
            };
            let title = compact_candidate_title(title_source);
            let subtitle = format!(
                "{} · {}",
                t!("workspace.inspector.inputs.picker_source_canvas"),
                media_extension_label(&label.filename, Some(node.media_type()))
            );
            let thumbnail_path = matches!(
                node.media_type(),
                project_model::MediaType::Image | project_model::MediaType::Video
            )
            .then(|| workspace_media_path(node.path().as_str()));
            let search_text = candidate_search_text(&[
                title.as_str(),
                subtitle.as_str(),
                target.as_str(),
                label.filename.as_str(),
                label.display.as_str(),
                node.title(),
                node.filename(),
                node.path().as_str(),
                node.node(),
            ]);
            candidates.push(AddInputCandidate {
                label: t!(
                    "workspace.inspector.inputs.from_media",
                    name = label.name
                )
                .into_owned(),
                target,
                name: Some(label.name),
                filename: Some(label.filename),
                thumbnail_path,
                thumbnail_id: Some(node.node().to_owned()),
                title,
                subtitle,
                search_text,
                source: InputCandidateSource::CanvasMedia,
                media_icon: media_candidate_concept(Some(node.media_type())),
            });
        }
        for symbol in snapshot.symbols() {
            if !matches!(
                symbol.category(),
                app::SymbolCategory::Entity | app::SymbolCategory::Variant
            ) || !entity_allows_role(snapshot, symbol, role)
            {
                continue;
            }
            let target = symbol.address().to_owned();
            if candidates.iter().any(|existing| existing.target == target) {
                continue;
            }
            let display_name = symbol.display_name();
            let title_source = if display_name.trim().is_empty() {
                target.as_str()
            } else {
                display_name
            };
            let title = compact_candidate_title(title_source);
            let kind_label = candidate_entity_kind_label(snapshot, symbol);
            let subtitle = match symbol.category() {
                app::SymbolCategory::Entity => {
                    let default_variant = variants(snapshot, symbol.address())
                        .into_iter()
                        .next()
                        .map(|(_, name)| name)
                        .filter(|name| !name.is_empty() && name != display_name);
                    match default_variant {
                        Some(variant) => format!("{kind_label} · {variant}"),
                        None => kind_label,
                    }
                }
                app::SymbolCategory::Variant => {
                    let entity_name = snapshot
                        .resolve_row(symbol.root().as_str())
                        .map(|row| row.display_name())
                        .unwrap_or_default();
                    if entity_name.is_empty() || entity_name == display_name {
                        kind_label
                    } else {
                        format!("{kind_label} · {entity_name}")
                    }
                }
                _ => kind_label,
            };
            let thumbnail_path = input_primary_image_path(snapshot, symbol.scope(), &target);
            let aliases = symbol.aliases().join(" ");
            let root_name = snapshot
                .resolve_row(symbol.root().as_str())
                .map(|row| row.display_name())
                .unwrap_or_default();
            let search_text = candidate_search_text(&[
                title.as_str(),
                subtitle.as_str(),
                target.as_str(),
                display_name,
                aliases.as_str(),
                root_name,
                symbol.root().as_str(),
            ]);
            candidates.push(AddInputCandidate {
                label: t!(
                    "workspace.inspector.inputs.from_entity",
                    name = symbol.display_name()
                )
                .into_owned(),
                target,
                name: None,
                filename: None,
                thumbnail_path,
                thumbnail_id: None,
                title,
                subtitle,
                search_text,
                source: InputCandidateSource::Entity,
                media_icon: category_concept(symbol),
            });
        }
        for symbol in snapshot.symbols() {
            if symbol.category() != app::SymbolCategory::Media
                || !media_allows_role(symbol.media_type(), role)
            {
                continue;
            }
            let target = symbol.address().to_owned();
            if candidates.iter().any(|existing| existing.target == target) {
                continue;
            }
            let source_path = symbol.media_source();
            let filename = source_path.map(media_filename);
            let display_name = symbol.display_name();
            let title_source = if display_name.trim().is_empty() {
                filename.as_deref().unwrap_or_default()
            } else {
                display_name
            };
            let title = compact_candidate_title(title_source);
            let subtitle = format!(
                "{} · {}",
                t!("workspace.inspector.inputs.picker_source_media"),
                media_extension_label(filename.as_deref().unwrap_or_default(), symbol.media_type())
            );
            let thumbnail_path = matches!(
                symbol.media_type(),
                Some(project_model::MediaType::Image | project_model::MediaType::Video)
            )
            .then(|| source_path.map(workspace_media_path))
            .flatten();
            let aliases = symbol.aliases().join(" ");
            let search_text = candidate_search_text(&[
                title.as_str(),
                subtitle.as_str(),
                target.as_str(),
                display_name,
                filename.as_deref().unwrap_or_default(),
                source_path.unwrap_or_default(),
                aliases.as_str(),
                symbol.root().as_str(),
            ]);
            candidates.push(AddInputCandidate {
                label: t!(
                    "workspace.inspector.inputs.from_media",
                    name = symbol.display_name()
                )
                .into_owned(),
                target,
                name: Some(symbol.display_name().to_owned()),
                filename,
                thumbnail_path,
                thumbnail_id: None,
                title,
                subtitle,
                search_text,
                source: InputCandidateSource::ProjectMedia,
                media_icon: media_candidate_concept(symbol.media_type()),
            });
        }
        entries.push((input_role_label(role), (*role).to_owned(), candidates));
    }
    entries
}

fn input_picker_filtered_candidates<'a>(
    candidates: &'a [AddInputCandidate],
    query: &str,
    source: Option<InputCandidateSource>,
) -> Vec<&'a AddInputCandidate> {
    let query = query.trim().to_lowercase();
    candidates
        .iter()
        .filter(|candidate| source.is_none_or(|source| candidate.source == source))
        .filter(|candidate| query.is_empty() || candidate.search_text.contains(&query))
        .collect()
}

fn input_picker_bound_targets(
    snapshot: &app::SemanticSnapshot,
    row: &app::SymbolRow,
    role: &str,
) -> BTreeSet<String> {
    generation_input_bindings(snapshot, row)
        .into_iter()
        .filter(|binding| binding.role() == role)
        .map(|binding| canonical_target(binding.target()))
        .collect()
}

fn input_picker_placeholder(icon: Concept, aspect: f32, cx: &App) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    div()
        .w_full()
        .aspect_ratio(aspect)
        .flex()
        .items_center()
        .justify_center()
        .border_1()
        .border_color(theme.colors.border.subtle)
        .rounded(theme.style.radius.sm)
        .overflow_hidden()
        .bg(theme.colors.surface.sunken)
        .child(
            Icon::new(concept(icon))
                .with_size(theme.style.size_metrics(Size::Medium).icon)
                .text_color(theme.colors.text.muted),
        )
        .into_any_element()
}

struct InputPickerDialogState {
    inspector: WeakEntity<SemanticInspector>,
    snapshot: Arc<app::SemanticSnapshot>,
    row: app::SymbolRow,
    role_entries: Vec<(String, String, Vec<AddInputCandidate>)>,
    role: String,
    bound_targets: BTreeSet<String>,
    search: Entity<InputState>,
    source_filter: Option<InputCandidateSource>,
    selected_targets: Vec<String>,
    thumbnails: Entity<ThumbnailCache>,
    extraction: Entity<ExtractionService>,
    _search_subscription: Subscription,
    _thumbnails_subscription: Subscription,
    _extraction_subscription: Subscription,
}

impl InputPickerDialogState {
    #[expect(
        clippy::too_many_arguments,
        reason = "Dialog state construction threads the picker snapshot, search subscription, isolated thumbnail cache and parent inspector."
    )]
    fn new(
        inspector: WeakEntity<SemanticInspector>,
        snapshot: Arc<app::SemanticSnapshot>,
        row: app::SymbolRow,
        schema: Option<app::SemanticModelSchema>,
        canvas_media: &[CanvasMediaNode],
        role: String,
        search: Entity<InputState>,
        app_handle: app::AppHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let role_entries = if role == "sequence" {
            add_input_menu_entries_for_roles(
                &snapshot,
                &row,
                schema.as_ref(),
                canvas_media,
                &["sequence"],
            )
        } else {
            add_input_menu_entries(&snapshot, &row, schema.as_ref(), canvas_media)
        };
        let role = if role_entries.iter().any(|(_, id, _)| id == &role) {
            role
        } else {
            role_entries
                .first()
                .map(|(_, id, _)| id.clone())
                .unwrap_or(role)
        };
        let bound_targets = input_picker_bound_targets(&snapshot, &row, &role);
        let search_subscription = cx.subscribe_in(
            &search,
            window,
            |state: &mut InputPickerDialogState, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    state.refresh_thumbnail_interest(window, cx);
                    cx.notify();
                }
                InputEvent::Focus | InputEvent::Blur => cx.notify(),
                InputEvent::PressEnter { .. } => {}
            },
        );
        let thumbnails = cx.new(|cx| {
            ThumbnailCache::new(app_handle.clone(), INPUT_PICKER_THUMBNAIL_BUDGET, cx)
        });
        let extraction = ExtractionService::ensure(cx, Some(app_handle));
        let thumbnails_subscription = cx.observe(&thumbnails, |_, _, cx| cx.notify());
        let extraction_subscription = cx.observe(&extraction, |_, _, cx| cx.notify());
        Self {
            inspector,
            snapshot,
            row,
            role_entries,
            role,
            bound_targets,
            search,
            source_filter: None,
            selected_targets: Vec::new(),
            thumbnails,
            extraction,
            _search_subscription: search_subscription,
            _thumbnails_subscription: thumbnails_subscription,
            _extraction_subscription: extraction_subscription,
        }
    }

    fn current_role_label(&self) -> String {
        self.role_entries
            .iter()
            .find(|(_, id, _)| id == &self.role)
            .map(|(label, _, _)| label.clone())
            .unwrap_or_else(|| input_role_label(&self.role))
    }

    fn current_candidates(&self) -> &[AddInputCandidate] {
        self.role_entries
            .iter()
            .find(|(_, id, _)| id == &self.role)
            .map(|(_, _, candidates)| candidates.as_slice())
            .unwrap_or(&[])
    }

    fn switch_role(&mut self, role: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.role == role {
            return;
        }
        self.role = role;
        self.selected_targets.clear();
        self.source_filter = None;
        self.bound_targets = input_picker_bound_targets(&self.snapshot, &self.row, &self.role);
        self.refresh_thumbnail_interest(window, cx);
        cx.notify();
    }

    fn set_source_filter(
        &mut self,
        source: Option<InputCandidateSource>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.source_filter == source {
            return;
        }
        self.source_filter = source;
        self.refresh_thumbnail_interest(window, cx);
        cx.notify();
    }

    fn refresh_thumbnail_interest(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.search.read(cx).value().trim().to_lowercase();
        let filtered = input_picker_filtered_candidates(
            self.current_candidates(),
            &query,
            self.source_filter,
        );
        let mut requests = Vec::new();
        for candidate in filtered {
            if requests.len() >= INPUT_PICKER_THUMBNAIL_LIMIT {
                break;
            }
            let Some(path) = candidate.thumbnail_path.as_deref() else {
                continue;
            };
            let id = input_picker_thumbnail_id(candidate);
            if let Some(request) = semantic_thumbnail_request(
                &id,
                &candidate.title,
                path,
                INPUT_PICKER_THUMBNAIL_WIDTH,
                INPUT_PICKER_THUMBNAIL_ASPECT,
                window,
            ) {
                requests.push(request);
            }
        }
        let video_items: Vec<MediaItem> = requests
            .iter()
            .filter(|request| request.item.asset_type() == app::AssetType::Video)
            .map(|request| request.item.clone())
            .collect();
        let active_ids = video_items
            .iter()
            .map(|item| item.id().clone())
            .collect();
        self.extraction.update(cx, |extraction, cx| {
            extraction.set_active("semantic-input-picker", active_ids, cx);
            extraction.request_items(&video_items, cx);
        });
        self.thumbnails.update(cx, |cache, cx| {
            cache.replace_interest(requests, Vec::new(), window, cx);
        });
    }

    fn toggle_selected_target(&mut self, target: &str) {
        let canonical = canonical_target(target);
        if let Some(index) = self
            .selected_targets
            .iter()
            .position(|selected| canonical_target(selected) == canonical)
        {
            self.selected_targets.remove(index);
        } else {
            self.selected_targets.push(canonical);
        }
    }

    fn handle_candidate_click(
        &mut self,
        target: String,
        double_click: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !is_multi_select_role(&self.role) {
            if let Some(inspector) = self.inspector.upgrade() {
                let role = self.role.clone();
                inspector.update(cx, |inspector, cx| {
                    inspector.bind_generation_input(role, target, window, cx);
                });
            }
            window.close_dialog(cx);
            return;
        }
        if double_click {
            let canonical = canonical_target(&target);
            let mut targets = self.selected_targets.clone();
            if !targets
                .iter()
                .any(|selected| canonical_target(selected) == canonical)
            {
                targets.push(target);
            }
            if let Some(inspector) = self.inspector.upgrade() {
                let role = self.role.clone();
                inspector.update(cx, |inspector, cx| {
                    inspector.bind_generation_inputs(role, targets, window, cx);
                });
            }
            window.close_dialog(cx);
            return;
        }
        self.toggle_selected_target(&target);
        cx.notify();
    }
}

impl Render for InputPickerDialogState {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let role = self.role.clone();
        let multi = is_multi_select_role(&role);
        let query = self.search.read(cx).value().trim().to_lowercase();
        let all_candidates = self.current_candidates().to_vec();
        let filtered =
            input_picker_filtered_candidates(&all_candidates, &query, self.source_filter);
        let role_options = self
            .role_entries
            .iter()
            .map(|(label, id, _)| (id.clone(), label.clone()))
            .collect::<Vec<_>>();
        let mut content = v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.control_gap);
        if role != "sequence" && role_options.len() > 1 {
            content = content.child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .flex_wrap()
                    .items_center()
                    .gap(theme.style.space.control_gap)
                    .children(role_options.into_iter().map(|(role_id, role_label)| {
                        let selected = role_id == role;
                        let role_for = role_id.clone();
                        FilterChip::new(
                            SharedString::from(format!("generation-input-picker-role-{role_id}")),
                            SharedString::from(role_label),
                        )
                        .with_size(Size::Small)
                        .selected(selected)
                        .on_click(cx.listener(move |state, _, window, cx| {
                            state.switch_role(role_for.clone(), window, cx);
                        }))
                        .into_any_element()
                    })),
            );
        }
        content = content.child(
            InputField::new(&self.search)
                .id("generation-input-picker-search")
                .cleanable(true)
                .aria_label(t!("workspace.inspector.inputs.picker_search").into_owned())
                .prefix(
                    Icon::new(concept(Concept::Search))
                        .with_size(Size::Small)
                        .text_color(theme.colors.text.muted),
                )
                .w_full(),
        );
        let mut counts = [0usize; 4];
        for candidate in &all_candidates {
            let index = match candidate.source {
                InputCandidateSource::Entity => 0,
                InputCandidateSource::CanvasMedia => 1,
                InputCandidateSource::GenerationNode => 2,
                InputCandidateSource::ProjectMedia => 3,
            };
            counts[index] += 1;
        }
        let mut source_chips = vec![
            FilterChip::new(
                "generation-input-picker-source-all",
                SharedString::from(format!(
                    "{} ({})",
                    t!("workspace.inspector.inputs.picker_filter_all"),
                    crate::format::integer(all_candidates.len() as i64)
                )),
            )
            .with_size(Size::Small)
            .selected(self.source_filter.is_none())
            .on_click(cx.listener(|state, _, window, cx| {
                state.set_source_filter(None, window, cx);
            }))
            .into_any_element(),
        ];
        for (index, source) in INPUT_PICKER_SOURCES.into_iter().enumerate() {
            let count = counts[index];
            if count == 0 {
                continue;
            }
            source_chips.push(
                FilterChip::new(
                    SharedString::from(format!(
                        "generation-input-picker-source-{}",
                        input_candidate_source_key(source)
                    )),
                    SharedString::from(format!(
                        "{} ({})",
                        input_candidate_source_label(source),
                        crate::format::integer(count as i64)
                    )),
                )
                .with_size(Size::Small)
                .selected(self.source_filter == Some(source))
                .on_click(cx.listener(move |state, _, window, cx| {
                    state.set_source_filter(Some(source), window, cx);
                }))
                .into_any_element(),
            );
        }
        content = content.child(
            h_flex()
                .w_full()
                .min_w_0()
                .flex_wrap()
                .items_center()
                .gap(theme.style.space.control_gap)
                .children(source_chips),
        );
        if filtered.is_empty() {
            content = content.child(
                div()
                    .w_full()
                    .min_w_0()
                    .py(theme.style.space.section_gap)
                    .flex()
                    .justify_center()
                    .child(
                        typography(div(), TypographyRole::Caption, Size::Small, cx)
                            .text_color(theme.colors.text.muted)
                            .child(t!("workspace.inspector.inputs.picker_empty")),
                    ),
            );
        } else {
            let mut cards = Vec::with_capacity(filtered.len());
            for candidate in filtered {
                let canonical = canonical_target(&candidate.target);
                let selected = multi
                    && self
                        .selected_targets
                        .iter()
                        .any(|target| canonical_target(target) == canonical);
                let already_added = self.bound_targets.contains(&canonical);
                let thumbnail_id = input_picker_thumbnail_id(candidate);
                let thumbnail = match candidate.thumbnail_path.as_deref() {
                    Some(path) => {
                        let request = semantic_thumbnail_request(
                            &thumbnail_id,
                            &candidate.title,
                            path,
                            INPUT_PICKER_THUMBNAIL_WIDTH,
                            INPUT_PICKER_THUMBNAIL_ASPECT,
                            window,
                        );
                        let presentation = request.as_ref().map(|request| {
                            semantic_thumbnail_presentation(
                                request,
                                &self.thumbnails,
                                &self.extraction,
                                cx,
                            )
                        });
                        match app::WorkspacePath::parse(path) {
                            Ok(workspace_path) => div()
                                .w_full()
                                .min_w_0()
                                .border_1()
                                .border_color(theme.colors.border.subtle)
                                .rounded(theme.style.radius.sm)
                                .overflow_hidden()
                                .child(
                                    MediaFrame::new(
                                        SharedString::from(thumbnail_id.clone()),
                                        MediaSource::ProjectFile(workspace_path),
                                    )
                                    .asset_type(image_asset_type(path))
                                    .fit(MediaFit::Cover)
                                    .aspect(Some(INPUT_PICKER_THUMBNAIL_ASPECT))
                                    .when_some(presentation, |frame, presentation| {
                                        frame.presentation(presentation)
                                    }),
                                )
                                .into_any_element(),
                            Err(_) => input_picker_placeholder(
                                candidate.media_icon,
                                INPUT_PICKER_THUMBNAIL_ASPECT,
                                cx,
                            ),
                        }
                    }
                    None => input_picker_placeholder(
                        candidate.media_icon,
                        INPUT_PICKER_THUMBNAIL_ASPECT,
                        cx,
                    ),
                };
                let badge = if selected {
                    Some(
                        div()
                            .absolute()
                            .top(theme.style.space.field_detail_gap)
                            .right(theme.style.space.field_detail_gap)
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(theme.style.radius.full)
                            .bg(theme.colors.accent.default)
                            .p(theme.style.space.field_detail_gap)
                            .child(
                                Icon::new(concept(Concept::Copied))
                                    .with_size(Size::Small)
                                    .text_color(theme.colors.text.on_accent),
                            )
                            .into_any_element(),
                    )
                } else if already_added {
                    Some(
                        div()
                            .absolute()
                            .top(theme.style.space.field_detail_gap)
                            .right(theme.style.space.field_detail_gap)
                            .flex()
                            .items_center()
                            .gap(theme.style.space.field_detail_gap)
                            .rounded(theme.style.radius.full)
                            .bg(theme.colors.surface.raised)
                            .border(theme.style.border.width)
                            .border_color(theme.colors.border.default)
                            .px(theme.style.space.control_gap)
                            .py(theme.style.space.field_detail_gap)
                            .child(
                                Icon::new(concept(Concept::Copied))
                                    .with_size(Size::Small)
                                    .text_color(theme.colors.text.secondary),
                            )
                            .child(
                                typography(div(), TypographyRole::Caption, Size::Small, cx)
                                    .text_color(theme.colors.text.secondary)
                                    .child(t!("workspace.inspector.inputs.picker_added")),
                            )
                            .into_any_element(),
                    )
                } else {
                    None
                };
                let preview = div()
                    .relative()
                    .w_full()
                    .min_w_0()
                    .child(thumbnail)
                    .when_some(badge, |preview, badge| preview.child(badge));
                let target_for = candidate.target.clone();
                let on_click = cx.listener(
                    move |state: &mut InputPickerDialogState,
                          event: &ClickEvent,
                          window: &mut Window,
                          cx: &mut Context<InputPickerDialogState>| {
                        state.handle_candidate_click(
                            target_for.clone(),
                            event.click_count() >= 2,
                            window,
                            cx,
                        );
                    },
                );
                let card = Surface::new()
                    .variant(SurfaceVariant::Card)
                    .padding(theme.style.space.control_gap)
                    .w_full()
                    .min_w_0()
                    .overflow_hidden()
                    .gap(theme.style.space.field_detail_gap)
                    .interactive(SharedString::from(input_picker_card_id(candidate)))
                    .selected(selected)
                    .on_click(on_click)
                    .child(preview)
                    .child(
                        typography(
                            div().w_full().min_w_0().truncate(),
                            TypographyRole::Control,
                            Size::Small,
                            cx,
                        )
                        .text_color(theme.colors.text.primary)
                        .child(SharedString::from(candidate.title.clone())),
                    )
                    .child(
                        typography(
                            div().w_full().min_w_0().truncate(),
                            TypographyRole::Caption,
                            Size::Small,
                            cx,
                        )
                        .text_color(theme.colors.text.muted)
                        .child(SharedString::from(candidate.subtitle.clone())),
                    );
                let mut tooltip_lines = vec![candidate.title.clone()];
                if let Some(name) = candidate.name.as_deref()
                    && name != candidate.title
                    && compact_candidate_title(name) == name
                {
                    tooltip_lines.push(name.to_owned());
                }
                if let Some(filename) = candidate.filename.as_deref()
                    && filename != candidate.title
                {
                    tooltip_lines.push(filename.to_owned());
                }
                tooltip_lines.push(candidate.target.clone());
                if already_added {
                    tooltip_lines.push(t!("workspace.inspector.inputs.picker_added").into_owned());
                }
                let tooltip_text = tooltip_lines.join("\n");
                let card_wrapper = div()
                    .id(SharedString::from(format!(
                        "generation-input-picker-card-wrap-{}",
                        candidate
                            .thumbnail_id
                            .as_deref()
                            .unwrap_or(candidate.target.as_str())
                    )))
                    .w_full()
                    .min_w_0()
                    .aria_label(SharedString::from(candidate.label.clone()))
                    .tooltip(move |window, cx| {
                        Tooltip::new(SharedString::from(tooltip_text.clone())).build(window, cx)
                    })
                    .child(card)
                    .into_any_element();
                cards.push(card_wrapper);
            }
            let grid_max_height =
                (window.viewport_size().height * 0.4).min(theme.style.layout.dialog_lg);
            let scroll = persistent_scroll_handle(
                ElementId::from(format!("generation-input-picker-grid-scroll-{role}")),
                window,
                cx,
            );
            content = content.child(
                div()
                    .id("generation-input-picker-grid-scroll")
                    .w_full()
                    .min_w_0()
                    .max_h(grid_max_height)
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .on_scroll({
                        let scroll = scroll.clone();
                        move |event, window, cx| {
                            contain_vertical_scroll(&scroll, event, window, cx)
                        }
                    })
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .grid()
                            .grid_cols(3)
                            .gap(theme.style.space.control_gap)
                            .children(cards),
                    ),
            );
        }
        if multi {
            content = content.child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .justify_end()
                    .child(
                        typography(div(), TypographyRole::Caption, Size::Small, cx)
                            .text_color(theme.colors.text.secondary)
                            .child(SharedString::from(
                                t!(
                                    "workspace.inspector.inputs.picker_selected",
                                    count = crate::format::integer(
                                        self.selected_targets.len() as i64
                                    )
                                )
                                .into_owned(),
                            )),
                    ),
            );
        }
        content
    }
}

fn reference_count(snapshot: &app::SemanticSnapshot, address: &str) -> usize {
    app::Target::parse(address)
        .map(|target| snapshot.references(&target).len())
        .unwrap_or_default()
}

impl Render for AddVariantState {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let suggestions = variant_suggestions(self.entity_kind);
        let state = cx.weak_entity();
        let copy_state = state.clone();
        let copy_checkbox = CheckboxField::new(
            "semantic-inspector-add-variant-copy-description",
            self.copy_current_description,
        )
        .with_size(Size::Small)
        .label(t!("workspace.inspector.variant_copy_description").into_owned())
        .disabled(self.submitting || !self.has_current_description)
        .on_change(move |checked, _, cx| {
            if let Some(state) = copy_state.upgrade() {
                state.update(cx, |state, cx| {
                    state.copy_current_description = *checked;
                    cx.notify();
                });
            }
        });
        let copy_checkbox = if self.has_current_description {
            copy_checkbox
        } else {
            copy_checkbox.tooltip(
                t!("workspace.inspector.variant_copy_description_unavailable").into_owned(),
            )
        };
        v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.control_gap)
            .child(
                Field::new(t!("workspace.inspector.variant_name"))
                    .id("semantic-inspector-add-variant-name")
                    .rejection_generation(self.rejection_generation)
                    .error(self.error.clone())
                    .child(
                        InputField::new(&self.input)
                            .invalid(self.error.is_some())
                            .disabled(self.submitting)
                            .aria_label(t!("workspace.inspector.variant_name").into_owned())
                            .w_full(),
                    ),
            )
            .when(!suggestions.is_empty(), |form| {
                form.child(
                    v_flex()
                        .w_full()
                        .min_w_0()
                        .gap_1()
                        .child(
                            typography(div(), TypographyRole::Caption, Size::Small, cx)
                                .text_color(theme.colors.text.muted)
                                .child(t!("workspace.inspector.variant_suggestions")),
                        )
                        .child(
                            h_flex()
                                .w_full()
                                .min_w_0()
                                .flex_wrap()
                                .items_center()
                                .gap_1()
                                .children(suggestions.iter().map(|key| {
                                    let key = *key;
                                    let label = t!(key).into_owned();
                                    let value = label.clone();
                                    let state = state.clone();
                                    let short = key.rsplit('.').next().unwrap_or(key);
                                    FilterChip::new(
                                        SharedString::from(format!(
                                            "semantic-inspector-add-variant-suggestion-{short}"
                                        )),
                                        SharedString::from(label),
                                    )
                                    .with_size(Size::Small)
                                    .disabled(self.submitting)
                                    .on_click(move |_, window, cx| {
                                        if let Some(state) = state.upgrade() {
                                            state.update(cx, |state, cx| {
                                                state.error = None;
                                                state.input.update(cx, |input, cx| {
                                                    input.set_value(value.clone(), window, cx);
                                                });
                                                cx.notify();
                                            });
                                            let focus =
                                                state.read(cx).input.read(cx).focus_handle(cx);
                                            window.focus(&focus, cx);
                                        }
                                    })
                                })),
                        ),
                )
            })
            .child(copy_checkbox)
    }
}

fn generation_source_for_media(
    app_state: &AppState,
    path: &app::WorkspacePath,
) -> Option<MediaGenerationSource> {
    let snapshot = app_state.semantic_snapshot()?;
    let target = path
        .as_str()
        .strip_prefix("media/")
        .unwrap_or(path.as_str());
    for row in snapshot.core().generation_nodes() {
        let key = app::NodeKey::new(row.scope().clone(), row.root().clone());
        let Some((output, _)) = snapshot.core().output_media_in(&key) else {
            continue;
        };
        let output = output.strip_prefix("media/").unwrap_or(output);
        if output != target {
            continue;
        }
        let params = row.generation_params();
        let provider = params
            .and_then(|params| params.provider())
            .map(str::to_owned);
        let model = params.and_then(|params| params.model()).map(str::to_owned);
        let parameters = params
            .map(|params| {
                params
                    .attributes()
                    .iter()
                    .filter(|(name, _)| name.as_str() != "provider" && name.as_str() != "model")
                    .map(|(name, value)| (name.clone(), value.clone()))
                    .collect()
            })
            .unwrap_or_default();
        let node_key = app::NodeKey::new(row.scope().clone(), row.root().clone());
        let generated_milliseconds = app_state.semantic_candidates(&node_key).and_then(|takes| {
            takes.iter().find_map(|take| {
                let candidate = take.media_path()?;
                let candidate = candidate.strip_prefix("media/").unwrap_or(candidate);
                (candidate == target).then(|| take.created_at_milliseconds())
            })
        });
        return Some(MediaGenerationSource {
            provider,
            model,
            prompt: row.generation_prompt().map(str::to_owned),
            parameters,
            generated_milliseconds,
        });
    }
    None
}

impl gpui_kit::EventEmitter<SemanticInspectorEvent> for SemanticInspector {}

impl Render for SemanticInspector {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let size = theme.style.default_size;
        let narrow_panel = self.inspector_width.is_some_and(|width| width < px(380.));
        if let Some(card) = self.canvas_card.clone() {
            return self.render_canvas_card(card, window, cx);
        }
        let snapshot = self.app_state.read(cx).semantic_snapshot().cloned();
        let Some(snapshot) = snapshot else {
            return no_selection(cx);
        };
        let Some(address) = self.selected.clone() else {
            return no_selection(cx);
        };
        let Some(row) = self.row_for_scope(&snapshot, &address, cx).cloned() else {
            return v_flex()
                .id("semantic-inspector")
                .test_support()
                .size_full()
                .bg(theme.colors.surface.panel)
                .px(theme.style.layout.inspector_padding)
                .pt(theme.style.layout.inspector_padding)
                .pb(theme.style.layout.section_gap)
                .child(
                    InlineAlert::new(
                        "semantic-inspector-missing",
                        t!("workspace.inspector.missing"),
                    )
                    .tone(StatusTone::Warning)
                    .detail(address),
                )
                .into_any_element();
        };
        let variants = variants(&snapshot, &address);
        let selected_variant = self
            .selected_variant
            .clone()
            .filter(|variant| variants.iter().any(|(id, _)| id == variant))
            .or_else(|| variants.first().map(|(id, _)| id.clone()));
        let selected_variant_name = variants
            .iter()
            .find(|(id, _)| Some(id) == selected_variant.as_ref())
            .map(|(_, name)| name.clone());
        let media = selected_variant
            .as_deref()
            .map(|variant| media_rows(&snapshot, &address, variant))
            .unwrap_or_default();
        let diagnostics = snapshot.diagnostics(row.file());
        let references = reference_count(&snapshot, &address);
        let alias_chips = self
            .last_saved_aliases
            .iter()
            .map(|alias| {
                let alias_name = alias.clone();
                let remove = alias.clone();
                h_flex()
                    .items_center()
                    .gap_1()
                    .rounded(theme.style.radius.sm)
                    .bg(theme.colors.surface.sunken)
                    .px_2()
                    .py_1()
                    .child(
                        typography(div(), TypographyRole::Caption, size, cx)
                            .text_color(theme.colors.text.secondary)
                            .child(alias_name),
                    )
                    .child(
                        IconButton::new(
                            format!("semantic-alias-remove-{alias}"),
                            Icon::new(concept(Concept::Close)),
                            t!("workspace.inspector.remove_alias", name = alias),
                        )
                        .disabled(self.saving)
                        .with_size(Size::Small)
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.remove_alias(&remove, window, cx);
                            },
                        )),
                    )
                    .into_any_element()
            })
            .collect::<Vec<_>>();
        let variant_strip = {
            let mut strip = h_flex()
                .w_full()
                .min_w_0()
                .flex_wrap()
                .items_center()
                .gap_1();
            for (id, name) in &variants {
                let label = if id == "default" {
                    t!("workspace.inspector.base_variant", name = name).into_owned()
                } else {
                    name.clone()
                };
                let selected = selected_variant.as_deref() == Some(id.as_str());
                let select_id = id.clone();
                strip = strip.child(
                    FilterChip::new(
                        SharedString::from(format!("semantic-inspector-variant-{id}")),
                        SharedString::from(label),
                    )
                    .with_size(Size::Small)
                    .selected(selected)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.select_variant(select_id.clone(), window, cx);
                    })),
                );
            }
            strip.child(
                action_button_sized(
                    "semantic-inspector-add-variant",
                    !self.saving,
                    Size::Small,
                    cx,
                )
                .ghost()
                .icon(Icon::new(concept(Concept::Add)))
                .label(t!("workspace.inspector.add_variant"))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.open_add_variant(window, cx);
                })),
            )
        };
        let is_generation = row.category() == app::SymbolCategory::GenerationNode;
        let is_entity = row.category() == app::SymbolCategory::Entity;
        let category = if is_generation {
            SharedString::from(t!(generation_output_key(&row)).into_owned())
        } else {
            entity_kind_label(&row)
        };
        let scope_tag = self.scope_label(row.scope());
        let category_editor = is_entity.then(|| {
            let category_value =
                EntityCategory::from_kind(row.entity_kind().map(|kind| kind.as_str()));
            SelectTrigger::new("semantic-inspector-category")
                .with_size(theme.style.default_size)
                .disabled(self.saving)
                .accessibility_label(t!("workspace.inspector.category").into_owned())
                .label(category.clone())
                .dropdown_menu({
                    let panel = cx.entity().downgrade();
                    move |menu, _, cx| {
                        EntityCategory::all().into_iter().fold(menu, |menu, kind| {
                            let panel = panel.clone();
                            menu.item(
                                check_menu_item(kind.label(), kind == category_value, None, cx)
                                    .on_click(move |_, window, cx| {
                                        if let Some(panel) = panel.upgrade() {
                                            panel.update(cx, |inspector, cx| {
                                                inspector.set_category_value(kind, window, cx);
                                            });
                                        }
                                    }),
                            )
                        })
                    }
                })
                .into_any_element()
        });
        let selected_media = self.selected_media.clone();
        let media_count = media.len();
        let is_default_variant = selected_variant.as_deref() == Some("default");
        let media_cards = media
            .iter()
            .enumerate()
            .map(|(index, media)| {
                self.media_card(
                    media,
                    index,
                    media_count,
                    &selected_media,
                    is_default_variant,
                    window,
                    cx,
                )
            })
            .collect::<Vec<_>>();
        let media_selection = if self.selected_media.is_empty() {
            None
        } else {
            let positions = media
                .iter()
                .enumerate()
                .filter(|(_, media)| self.selected_media.contains(&media.id))
                .map(|(index, _)| index)
                .collect::<Vec<_>>();
            let can_up = positions.first().is_some_and(|index| *index > 0);
            let can_down = positions
                .last()
                .is_some_and(|index| index + 1 < media.len());
            let count = self.selected_media.len();
            let bar = h_flex()
                .w_full()
                .min_w_0()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_1()
                .child(
                    typography(div(), TypographyRole::Caption, Size::Small, cx)
                        .text_color(theme.colors.text.secondary)
                        .child(t!("workspace.inspector.media_selected", count = count)),
                )
                .child(
                    h_flex()
                        .min_w_0()
                        .flex_wrap()
                        .items_center()
                        .gap_1()
                        .child(
                            action_button_sized(
                                "semantic-media-selection-deselect",
                                true,
                                Size::Small,
                                cx,
                            )
                                .ghost()
                                .label(t!("workspace.inspector.media_deselect"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.clear_media_selection(cx);
                                })),
                        )
                        .child(
                            action_button_sized(
                                "semantic-media-selection-up",
                                can_up,
                                Size::Small,
                                cx,
                            )
                                .ghost()
                                .label(t!("workspace.inspector.media_move_up"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.move_selected_media(-1, window, cx);
                                })),
                        )
                        .child(
                            action_button_sized(
                                "semantic-media-selection-down",
                                can_down,
                                Size::Small,
                                cx,
                            )
                                .ghost()
                                .label(t!("workspace.inspector.media_move_down"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.move_selected_media(1, window, cx);
                                })),
                        )
                        .when(positions.first().is_some_and(|index| *index > 0), |row| {
                            row.child(
                                action_button_sized(
                                    "semantic-media-selection-primary",
                                    !self.saving,
                                    Size::Small,
                                    cx,
                                )
                                    .ghost()
                                    .label(media_set_primary_label(is_default_variant))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.set_primary_media(window, cx);
                                    })),
                            )
                        })
                        .child(
                            action_button_sized(
                                "semantic-media-selection-delete",
                                !self.saving,
                                Size::Small,
                                cx,
                            )
                                .ghost()
                                .icon(Icon::new(concept(Concept::Delete)))
                                .label(t!("workspace.inspector.media_delete"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.delete_selected_media(window, cx);
                                })),
                        ),
                );
            Some(bar)
        };
        let media_list = if media_cards.is_empty() {
            typography(div(), TypographyRole::Caption, size, cx)
                .text_color(theme.colors.text.muted)
                .child(t!("workspace.inspector.no_media"))
                .into_any_element()
        } else {
            v_flex()
                .w_full()
                .gap_2()
                .when_some(media_selection, |list, bar| list.child(bar))
                .child(
                    div()
                        .grid()
                        .grid_cols(if narrow_panel { 1 } else { 2 })
                        .w_full()
                        .gap_2()
                        .children(media_cards),
                )
                .into_any_element()
        };
        let media_add = action_button("semantic-inspector-add-media", !self.saving, cx)
            .label(t!("workspace.inspector.add_media"))
            .on_click(cx.listener(|this, _, window, cx| {
                this.add_media(window, cx);
            }));
        let diagnostics_view = h_flex()
            .w_full()
            .flex_col()
            .gap_1()
            .children(diagnostics.iter().map(|diagnostic| {
                let detail = diagnostic
                    .expected()
                    .map(str::to_owned)
                    .or_else(|| diagnostic.field().map(str::to_owned));
                InlineAlert::new(
                    SharedString::from(format!(
                        "semantic-inspector-diagnostic-{}-{}",
                        diagnostic.code().as_str(),
                        diagnostic.range().start
                    )),
                    t!(
                        "workspace.inspector.diagnostic",
                        code = diagnostic.code().as_str()
                    ),
                )
                .tone(if diagnostic.has_error() {
                    StatusTone::Danger
                } else {
                    StatusTone::Warning
                })
                .when_some(detail, |alert, detail| alert.detail(detail))
                .into_any_element()
            }))
            .into_any_element();
        let relink_candidates = if self.relinking.is_some() {
            let filtered = self
                .relink_candidates
                .iter()
                .filter(|entry| self.relink_group.is_none_or(|group| entry.group() == group))
                .cloned()
                .collect::<Vec<_>>();
            let query = self.relink_search.read(cx).value().to_owned();
            search_entries(&filtered, &query)
                .into_iter()
                .filter_map(|index| filtered.get(index).cloned())
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        let relink_target_label = self.relink_target.as_deref().and_then(|target| {
            self.relink_candidates
                .iter()
                .find(|entry| entry.address() == target)
                .map(|entry| (entry.name().to_owned(), entry.id().to_owned()))
        });
        let mut relink_panel = self.relinking.map(|_| {
            let group_chip =
                |id: &'static str, group: Option<LibraryEntryGroup>, label: SharedString| {
                    let active = self.relink_group == group;
                    let mut button =
                        action_button_sized(id, true, Size::Small, cx).label(label);
                    button = if active {
                        button.secondary()
                    } else {
                        button.ghost()
                    };
                    button
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set_relink_group(group, cx);
                        }))
                        .into_any_element()
                };
            let candidate_rows = relink_candidates
                .iter()
                .take(12)
                .map(|entry| {
                    let selected = self.relink_target.as_deref() == Some(entry.address());
                    let address = entry.address().to_owned();
                    Surface::new()
                        .variant(SurfaceVariant::Inset)
                        .padding(theme.style.space.control_gap)
                        .interactive(SharedString::from(format!(
                            "semantic-relink-candidate-{}",
                            entry.address()
                        )))
                        .selected(selected)
                        .w_full()
                        .min_w_0()
                        .child(
                            v_flex()
                                .min_w_0()
                                .child(
                                    typography(div().truncate(), TypographyRole::Body, size, cx)
                                        .child(entry.name().to_owned()),
                                )
                                .child(
                                    typography(
                                        div().truncate(),
                                        TypographyRole::Caption,
                                        Size::Small,
                                        cx,
                                    )
                                    .text_color(theme.colors.text.muted)
                                    .child(format!(
                                        "{} · {}",
                                        entry.id(),
                                        entry.category_label()
                                    )),
                                ),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.choose_relink_target(address.clone(), cx);
                        }))
                        .into_any_element()
                })
                .collect::<Vec<_>>();
            v_flex()
                .w_full()
                .min_w_0()
                .gap_2()
                .p(theme.style.space.control_gap)
                .rounded(theme.style.radius.md)
                .bg(theme.colors.surface.sunken)
                .child(
                    v_flex()
                        .w_full()
                        .min_w_0()
                        .gap_1()
                        .child(
                            div().w_full().min_w_0().child(
                                SearchField::new(&self.relink_search).with_size(Size::Small),
                            ),
                        )
                        .child(
                            h_flex()
                                .w_full()
                                .min_w_0()
                                .flex_wrap()
                                .gap_1()
                                .child(group_chip(
                                    "semantic-relink-group-all",
                                    None,
                                    t!("workspace.library.filter.all").into_owned().into(),
                                ))
                                .child(group_chip(
                                    "semantic-relink-group-entities",
                                    Some(LibraryEntryGroup::Entity),
                                    t!("workspace.inspector.relink_group_entities")
                                        .into_owned()
                                        .into(),
                                ))
                                .child(group_chip(
                                    "semantic-relink-group-docs",
                                    Some(LibraryEntryGroup::Document),
                                    t!("workspace.inspector.relink_group_docs")
                                        .into_owned()
                                        .into(),
                                )),
                        ),
                )
                .when(candidate_rows.is_empty(), |panel| {
                    panel.child(
                        typography(div(), TypographyRole::Caption, Size::Small, cx)
                            .text_color(theme.colors.text.muted)
                            .child(t!("workspace.inspector.relink_no_candidates")),
                    )
                })
                .children(candidate_rows)
                .when_some(relink_target_label, |panel, (name, id)| {
                    panel
                        .child(
                            typography(div(), TypographyRole::Caption, Size::Small, cx)
                                .text_color(theme.colors.text.secondary)
                                .child(t!(
                                    "workspace.inspector.relink_target",
                                    name = name,
                                    id = id
                                )),
                        )
                        .child(
                            h_flex()
                                .flex_wrap()
                                .gap_1()
                                .child(
                                    action_button("semantic-relink-card", !self.saving, cx)
                                        .label(t!("workspace.inspector.relink_card"))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.apply_relink(
                                                app::SemanticRelinkScope::Card,
                                                window,
                                                cx,
                                            );
                                        })),
                                )
                                .child(
                                    action_button("semantic-relink-all", !self.saving, cx)
                                        .label(t!("workspace.inspector.relink_all"))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.apply_relink(
                                                app::SemanticRelinkScope::AllReferences,
                                                window,
                                                cx,
                                            );
                                        })),
                                )
                                .child(
                                    action_button("semantic-relink-cancel", true, cx)
                                        .ghost()
                                        .label(t!("workspace.inspector.relink_cancel"))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.cancel_relink(cx);
                                        })),
                                ),
                        )
                })
                .into_any_element()
        });
        let broken_links = if self.broken_references.is_empty() {
            None
        } else {
            Some(
                v_flex().w_full().min_w_0().gap_2().children(
                    self.broken_references
                        .iter()
                        .enumerate()
                        .map(|(index, reference)| {
                            let active = self.relinking == Some(index);
                            v_flex()
                                .w_full()
                                .min_w_0()
                                .gap_1()
                                .child(
                                    h_flex()
                                        .w_full()
                                        .items_center()
                                        .gap_2()
                                        .child(
                                            typography(
                                                div().flex_1().min_w_0().truncate(),
                                                TypographyRole::Code,
                                                Size::Small,
                                                cx,
                                            )
                                            .text_color(theme.colors.status.warning)
                                            .child(reference.braced().to_owned()),
                                        )
                                        .child(
                                            action_button_sized(
                                                SharedString::from(format!(
                                                    "semantic-relink-{index}"
                                                )),
                                                !self.saving,
                                                Size::Small,
                                                cx,
                                            )
                                            .label(t!("workspace.inspector.relink"))
                                            .on_click(
                                                cx.listener(move |this, _, window, cx| {
                                                    this.begin_relink(index, window, cx);
                                                }),
                                            ),
                                        ),
                                )
                                .when(active, |row| {
                                    row.when_some(relink_panel.take(), |row, panel| {
                                        row.child(panel)
                                    })
                                })
                                .into_any_element()
                        }),
                ),
            )
        };
        let variant_name = selected_variant_name.unwrap_or_default();
        let has_variant = selected_variant.is_some();
        let selected_variant_value = selected_variant.clone().unwrap_or_default();
        let is_base_variant = selected_variant_value == "default";
        let variant_delete = (!is_base_variant && has_variant).then(|| {
            let variant = selected_variant_value.clone();
            let panel = cx.entity().downgrade();
            HoldToConfirmButton::new(
                "semantic-inspector-delete-variant",
                t!(
                    "workspace.inspector.delete_variant",
                    name = variant_name.clone()
                ),
            )
            .on_confirm(move |window, cx| {
                if let Some(panel) = panel.upgrade() {
                    let variant = variant.clone();
                    panel.update(cx, |inspector, cx| {
                        inspector.delete_variant(variant, window, cx);
                    });
                }
            })
            .into_any_element()
        });
        let id_row = if self.renaming {
            v_flex()
                .w_full()
                .min_w_0()
                .gap_1()
                .child(
                    InputField::new(&self.rename_input)
                        .disabled(self.saving)
                        .aria_label(t!("workspace.inspector.new_id").into_owned())
                        .w_full(),
                )
                .child(
                    typography(div(), TypographyRole::Caption, Size::Small, cx)
                        .text_color(theme.colors.text.muted)
                        .child(t!(
                            "workspace.inspector.rename_preview",
                            count = references,
                            file = row.file()
                        )),
                )
                .child(
                    h_flex()
                        .gap_1()
                        .child(
                            action_button("semantic-inspector-rename-confirm", !self.saving, cx)
                                .label(t!("workspace.inspector.rename_confirm"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.confirm_rename(window, cx);
                                })),
                        )
                        .child(
                            action_button("semantic-inspector-rename-cancel", !self.saving, cx)
                                .label(t!("workspace.inspector.rename_cancel"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.cancel_rename(cx);
                                })),
                        ),
                )
                .when_some(self.rename_error.clone(), |panel, error| {
                    panel.child(
                        typography(div(), TypographyRole::Caption, Size::Small, cx)
                            .text_color(theme.colors.status.danger)
                            .child(error),
                    )
                })
                .into_any_element()
        } else {
            h_flex()
                .w_full()
                .min_w_0()
                .items_center()
                .gap_2()
                .child(
                    typography(
                        div().flex_1().min_w_0().truncate(),
                        TypographyRole::Code,
                        size,
                        cx,
                    )
                    .text_color(theme.colors.text.muted)
                    .child(row.root().as_str().to_owned()),
                )
                .child(
                    IconButton::new(
                        format!("semantic-inspector-copy-id-{}", row.root().as_str()),
                        concept(Concept::Copy),
                        t!("workspace.inspector.copy_id"),
                    )
                    .with_size(Size::Small)
                    .confirming(concept(Concept::Copied))
                    .on_click({
                        let id = row.root().as_str().to_owned();
                        move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(id.clone()));
                        }
                    }),
                )
                .child(
                    action_button_sized(
                        "semantic-inspector-rename",
                        !self.saving,
                        Size::Small,
                        cx,
                    )
                        .label(t!("workspace.inspector.rename_id"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.begin_rename(window, cx);
                        })),
                )
                .into_any_element()
        };
        let generation_interests = if is_generation {
            self.generation_thumbnail_requests(&row, &snapshot, window, cx)
        } else {
            Vec::new()
        };
        let generation_audio_output = is_generation
            .then(|| generation_output_media(&row, &snapshot, self.generation_output_revision))
            .flatten()
            .map(|output| output.item)
            .filter(|item| item.asset_type() == app::AssetType::Audio);
        let media_interests = media
            .iter()
            .filter_map(|media| self.media_request(media, window))
            .chain(self.media_preview_request.iter().cloned())
            .chain(generation_interests)
            .collect::<Vec<_>>();
        let interest_cache = self.thumbnails.clone();
        let interest_extraction = self.extraction.clone();
        let inspector_weak = cx.weak_entity();
        let save_state = self.save_state(cx);
        let conflict_view = self.conflict.as_ref().map(|conflict| {
            let compare_label = if self.conflict_compare {
                t!("workspace.inspector.hide_comparison")
            } else {
                t!("workspace.inspector.compare")
            };
            let comparison =
                self.conflict_compare.then(|| {
                    v_flex()
                        .w_full()
                        .min_w_0()
                        .gap_1()
                        .rounded(theme.style.radius.sm)
                        .bg(theme.colors.surface.sunken)
                        .p(theme.style.space.control_gap)
                        .children(line_diff(&conflict.mine, &conflict.latest).into_iter().map(
                            |line| {
                                let (text, color) = match line {
                                    DiffLine::Context(text) => (text, theme.colors.text.muted),
                                    DiffLine::Removed(text) => (text, theme.colors.status.danger),
                                    DiffLine::Added(text) => (text, theme.colors.status.success),
                                };
                                typography(div().w_full(), TypographyRole::Code, Size::Small, cx)
                                    .text_color(color)
                                    .child(text)
                                    .into_any_element()
                            },
                        ))
                        .into_any_element()
                });
            v_flex()
                .w_full()
                .min_w_0()
                .gap_1()
                .child(
                    InlineAlert::new(
                        "semantic-inspector-conflict",
                        t!("workspace.inspector.conflict_title"),
                    )
                    .tone(StatusTone::Warning)
                    .detail(t!(
                        "workspace.inspector.conflict_file",
                        file = conflict.file.clone()
                    )),
                )
                .child(
                    h_flex()
                        .flex_wrap()
                        .gap_1()
                        .child(
                            action_button("semantic-conflict-compare", true, cx)
                                .ghost()
                                .label(compare_label)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.conflict_compare = !this.conflict_compare;
                                    cx.notify();
                                })),
                        )
                        .child(
                            action_button("semantic-conflict-keep", !self.saving, cx)
                                .label(t!("workspace.inspector.keep_mine"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.keep_conflict_mine(window, cx);
                                })),
                        )
                        .child(
                            action_button("semantic-conflict-disk", true, cx)
                                .label(t!("workspace.inspector.take_disk"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.take_conflict_disk(window, cx);
                                })),
                        ),
                )
                .when_some(comparison, |panel, comparison| panel.child(comparison))
                .into_any_element()
        });
        let title_drag = self.selected_drag(cx);
        let editable_name = is_generation || is_entity;
        let generation_state = if let Some(active) = is_generation
            .then(|| self.active_generation_status(cx))
            .flatten()
        {
            Some((StatusTone::Running, active.label()))
        } else if is_generation {
            generation_status_label(&row, &snapshot).map(|(tone, key)| {
                (tone, SharedString::from(t!(key).into_owned()))
            })
        } else {
            None
        };
        let generation_output = snapshot.core().output_media_in(&app::NodeKey::new(row.scope().clone(), row.root().clone())).is_some();
        let header_actions = h_flex()
            .items_center()
            .gap_1()
            .child(
                IconButton::new(
                    "semantic-inspector-locate",
                    Icon::new(concept(Concept::Focus)),
                    t!("workspace.inspector.locate"),
                )
                .with_size(Size::Small)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.locate_selected(window, cx);
                })),
            )
            .child(
                IconButton::new(
                    "semantic-inspector-send-assistant",
                    Icon::new(concept(Concept::Assistant)),
                    t!("workspace.inspector.send_to_assistant"),
                )
                .with_size(Size::Small)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.send_to_assistant(cx);
                })),
            );
        let drag_icon = |drag: &Option<SemanticLibraryDrag>| -> AnyElement {
            let drag = drag.clone();
            div()
                .id("semantic-inspector-drag-handle")
                .test_support()
                .flex_shrink_0()
                .when_some(drag, |handle, payload| {
                    handle.on_drag(payload, |value: &SemanticLibraryDrag, _, _, cx| {
                        cx.new(|_| SemanticLibraryDragPreview::new(value.name().to_owned()))
                    })
                })
                .child(
                    Icon::new(concept(category_concept(&row)))
                        .with_size(Size::Small)
                        .text_color(theme.colors.text.secondary)
                        .flex_shrink_0(),
                )
                .into_any_element()
        };
        let drag_tag = |drag: &Option<SemanticLibraryDrag>| -> AnyElement {
            let drag = drag.clone();
            div()
                .id("semantic-inspector-type-drag-handle")
                .test_support()
                .flex_shrink_0()
                .when_some(drag, |tag, payload| {
                    tag.on_drag(payload, |value: &SemanticLibraryDrag, _, _, cx| {
                        cx.new(|_| SemanticLibraryDragPreview::new(value.name().to_owned()))
                    })
                })
                .child(
                    Tag::new()
                        .outline()
                        .with_size(Size::Small)
                        .flex_shrink_0()
                        .child(category.clone()),
                )
                .into_any_element()
        };
        let header_navigation = self.navigation_controls(Some(snapshot.as_ref()), cx);
        let header_two_row =
            editable_name && self.inspector_width.is_some_and(|width| width < px(430.));
        let header = if header_two_row {
            let input = div()
                .flex_1()
                .min_w_0()
                .child(
                    InputField::new(&self.name_input)
                        .id("semantic-inspector-name")
                        .disabled(self.saving)
                        .aria_label(t!("workspace.inspector.name").into_owned())
                        .w_full(),
                );
            v_flex()
                .id("semantic-inspector-header")
                .test_support()
                .w_full()
                .min_w_0()
                .flex_shrink_0()
                .gap(theme.style.space.control_gap)
                .px(theme.style.layout.inspector_padding)
                .py(theme.style.space.control_gap)
                .border_b(theme.style.border.divider_width)
                .border_color(theme.border_hairline())
                .child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(header_navigation)
                        .child(drag_icon(&title_drag))
                        .child(drag_tag(&title_drag))
                        .when_some(scope_tag.clone(), |row, scope| {
                            row.child(
                                Tag::new()
                                    .outline()
                                    .with_size(Size::Small)
                                    .flex_shrink_0()
                                    .child(scope),
                            )
                        })
                        .child(div().flex_1())
                        .when_some(generation_state.clone(), |row, (tone, label)| {
                            row.child(StatusBadge::new(tone, label))
                        })
                        .child(header_actions),
                )
                .child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .items_center()
                        .gap_2()
                        .child(input)
                        .when_some(save_state.clone(), |row, (label, color)| {
                            row.child(
                                typography(div(), TypographyRole::Caption, Size::Small, cx)
                                    .text_color(color)
                                    .flex_shrink_0()
                                    .child(label),
                            )
                        }),
                )
        } else {
            let header_group = if editable_name {
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_2()
                    .child(drag_icon(&title_drag))
                    .child(
                        div().flex_1().min_w_0().child(
                            InputField::new(&self.name_input)
                                .id("semantic-inspector-name")
                                .disabled(self.saving)
                                .aria_label(t!("workspace.inspector.name").into_owned())
                                .w_full(),
                        ),
                    )
                    .child(drag_tag(&title_drag))
                    .when_some(scope_tag.clone(), |row, scope| {
                        row.child(
                            Tag::new()
                                .outline()
                                .with_size(Size::Small)
                                .flex_shrink_0()
                                .child(scope),
                        )
                    })
                    .into_any_element()
            } else {
                let title = row.display_name().to_owned();
                let title_tooltip = title.clone();
                h_flex()
                    .id("semantic-inspector-drag-handle")
                    .test_support()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_2()
                    .tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(title_tooltip.clone())
                            .build(window, cx)
                    })
                    .when_some(title_drag.clone(), |group, payload| {
                        group.on_drag(payload, |value: &SemanticLibraryDrag, _, _, cx| {
                            cx.new(|_| SemanticLibraryDragPreview::new(value.name().to_owned()))
                        })
                    })
                    .child(
                        Icon::new(concept(category_concept(&row)))
                            .with_size(Size::Small)
                            .text_color(theme.colors.text.secondary)
                            .flex_shrink_0(),
                    )
                    .child(
                        typography(
                            div().flex_1().min_w_0().truncate(),
                            TypographyRole::SectionTitle,
                            size,
                            cx,
                        )
                        .text_color(theme.colors.text.primary)
                        .child(title),
                    )
                    .child(
                        Tag::new()
                            .outline()
                            .with_size(Size::Small)
                            .flex_shrink_0()
                            .child(category.clone()),
                    )
                    .into_any_element()
            };
            h_flex()
                .id("semantic-inspector-header")
                .test_support()
                .w_full()
                .min_w_0()
                .flex_shrink_0()
                .items_center()
                .gap_2()
                .px(theme.style.layout.inspector_padding)
                .py(theme.style.space.control_gap)
                .border_b(theme.style.border.divider_width)
                .border_color(theme.border_hairline())
                .child(header_navigation)
                .child(header_group)
                .when_some(generation_state, |row, (tone, label)| {
                    row.child(StatusBadge::new(tone, label))
                })
                .when_some(save_state.clone(), |row, (label, color)| {
                    row.child(
                        typography(div(), TypographyRole::Caption, Size::Small, cx)
                            .text_color(color)
                            .flex_shrink_0()
                            .child(label),
                    )
                })
                .child(header_actions)
        };
        let id_details = Disclosure::new("semantic-inspector-id-details")
            .with_size(Size::Small)
            .expanded(self.project_id_expanded)
            .summary(
                typography(div(), TypographyRole::Caption, Size::Small, cx)
                    .text_color(theme.colors.text.secondary)
                    .child(t!("workspace.inspector.id_details")),
            )
            .on_change(cx.listener(|this, expanded, window, cx| {
                this.project_id_expanded = *expanded;
                window.refresh();
                cx.notify();
            }))
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap_1()
                    .child(
                        typography(div(), TypographyRole::Caption, Size::Small, cx)
                            .text_color(theme.colors.text.secondary)
                            .child(t!("workspace.inspector.id_hint")),
                    )
                    .child(
                        typography(div().truncate(), TypographyRole::Caption, Size::Small, cx)
                            .text_color(theme.colors.text.muted)
                            .child(t!(
                                "workspace.inspector.project_id",
                                id = snapshot.project_id()
                            )),
                    ),
            );
        let variant_field = has_variant.then(|| {
            Field::new(t!("workspace.inspector.variant_name"))
                .description(t!("workspace.inspector.variant_name_hint"))
                .child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            div().flex_1().min_w_0().child(
                                InputField::new(&self.variant_name_input)
                                    .disabled(self.saving)
                                    .aria_label(t!("workspace.inspector.variant_name").into_owned())
                                    .w_full(),
                            ),
                        )
                        .when_some(variant_delete, |row, delete| row.child(delete)),
                )
        });
        let aliases_field = Field::new(t!("workspace.inspector.aliases"))
            .description(t!("workspace.inspector.aliases_hint"))
            .child(
                v_flex()
                    .w_full()
                    .gap_1()
                    .child(h_flex().flex_wrap().gap_1().children(alias_chips))
                    .child(
                        InputField::new(&self.alias_input)
                            .disabled(self.saving)
                            .aria_label(t!("workspace.inspector.add_alias").into_owned())
                            .w_full(),
                    ),
            );
        let delete_action = {
            let panel = cx.entity().downgrade();
            let name = row.display_name().to_owned();
            HoldToConfirmButton::new(
                "semantic-inspector-delete",
                t!(
                    "workspace.inspector.delete_object",
                    name = name,
                    count = references
                ),
            )
            .on_confirm(move |window, cx| {
                if let Some(panel) = panel.upgrade() {
                    panel.update(cx, |inspector, cx| {
                        inspector.delete_selected(window, cx);
                    });
                }
            })
        };
        let identity = Disclosure::new("semantic-inspector-identity-advanced")
            .with_size(size)
            .expanded(self.identity_expanded)
            .summary(
                typography(div(), TypographyRole::Caption, size, cx)
                    .text_color(theme.colors.text.secondary)
                    .child(t!("workspace.inspector.identity_advanced")),
            )
            .on_change(cx.listener(|this, expanded, window, cx| {
                this.identity_expanded = *expanded;
                window.refresh();
                cx.notify();
            }))
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap(theme.style.space.section_gap)
                    .child(
                        Field::new(t!("workspace.inspector.id")).child(
                            v_flex()
                                .w_full()
                                .min_w_0()
                                .gap_1()
                                .child(id_row)
                                .child(id_details),
                        ),
                    )
                    .when_some(variant_field, |panel, field| panel.child(field))
                    .when_some(category_editor, |panel, editor| {
                        panel.child(Field::new(t!("workspace.inspector.category")).child(editor))
                    })
                    .child(aliases_field)
                    .child(
                        typography(div(), TypographyRole::Caption, size, cx)
                            .text_color(theme.colors.text.secondary)
                            .child(t!(
                                "workspace.inspector.reference_count",
                                count = references
                            )),
                    )
                    .when(!diagnostics.is_empty(), |panel| {
                        panel.child(
                            Field::new(t!("workspace.inspector.diagnostics"))
                                .child(diagnostics_view),
                        )
                    })
                    .child(delete_action),
            );
        let variant_header = has_variant.then(|| {
            v_flex()
                .w_full()
                .min_w_0()
                .gap(theme.style.space.control_gap)
                .child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .items_center()
                        .justify_between()
                        .gap(theme.style.space.control_gap)
                        .child(
                            typography(div(), TypographyRole::Caption, size, cx)
                                .flex_shrink_0()
                                .text_color(theme.colors.text.muted)
                                .child(t!("workspace.inspector.variants_label")),
                        )
                        .child(
                            typography(
                                div().min_w_0().truncate(),
                                TypographyRole::Caption,
                                size,
                                cx,
                            )
                            .text_color(theme.colors.text.muted)
                            .child(t!(
                                "workspace.inspector.variant_id",
                                id = selected_variant_value.clone()
                            )),
                        ),
                )
                .child(variant_strip)
        });
        let scratch_selected = self.scratch_generation.as_ref().is_some_and(|state| {
            state.entity.as_str() == row.root().as_str()
                && state.variant.as_str() == selected_variant_value
        });
        let entity_generate = (!scratch_selected && has_variant)
            .then(|| {
                let kind = row.entity_kind()?;
                if kind == app::EntityKind::Voice {
                    return None;
                }
                let label = match kind {
                    app::EntityKind::Character => {
                        t!("workspace.inspector.entity_generate_character")
                    }
                    app::EntityKind::Location => t!("workspace.inspector.entity_generate_location"),
                    app::EntityKind::Prop => t!("workspace.inspector.entity_generate_prop"),
                    app::EntityKind::Style => t!("workspace.inspector.entity_generate_style"),
                    _ => t!("workspace.inspector.entity_generate_other"),
                };
                let is_non_default = self
                    .selected_variant
                    .as_deref()
                    .is_some_and(|variant| variant != "default");
                let default_has_primary = snapshot
                    .resolve_row(&format!("{}/default", row.root().as_str()))
                    .and_then(|default_row| default_row.media_source())
                    .is_some();
                Some((label, is_non_default && default_has_primary))
            })
            .flatten()
            .map(|(label, show_ref_menu)| {
                if show_ref_menu {
                    let inspector_weak = cx.weak_entity();
                    let with_ref = inspector_weak.clone();
                    let desc_only = inspector_weak;
                    SelectTrigger::new("semantic-inspector-entity-generate-image")
                        .disabled(self.saving)
                        .label(label)
                        .dropdown_menu(move |menu, _, cx| {
                            let with_ref = with_ref.clone();
                            let desc_only = desc_only.clone();
                            menu.item(
                                check_menu_item(
                                    t!("workspace.inspector.entity_generate_with_default_ref"),
                                    false,
                                    None,
                                    cx,
                                )
                                .on_click(move |_, window, cx| {
                                    if let Some(inspector) = with_ref.upgrade() {
                                        inspector.update(cx, |inspector, cx| {
                                            inspector.generate_image_for_selected_entity(
                                                true, window, cx,
                                            );
                                        });
                                    }
                                }),
                            )
                            .item(
                                check_menu_item(
                                    t!("workspace.inspector.entity_generate_desc_only"),
                                    false,
                                    None,
                                    cx,
                                )
                                .on_click(move |_, window, cx| {
                                    if let Some(inspector) = desc_only.upgrade() {
                                        inspector.update(cx, |inspector, cx| {
                                            inspector.generate_image_for_selected_entity(
                                                false, window, cx,
                                            );
                                        });
                                    }
                                }),
                            )
                        })
                        .into_any_element()
                } else {
                    action_button("semantic-inspector-entity-generate-image", !self.saving, cx)
                        .label(label)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.generate_image_for_selected_entity(false, window, cx);
                        }))
                        .into_any_element()
                }
            });
        let media_section = is_entity.then(|| {
            Field::new(t!("workspace.inspector.media"))
                .description(t!("workspace.inspector.media_formats"))
                .child(
                    v_flex()
                        .w_full()
                        .min_w_0()
                        .gap_2()
                        .when(has_variant, |column| {
                            column.child(
                                h_flex()
                                    .w_full()
                                    .min_w_0()
                                    .flex_wrap()
                                    .items_center()
                                    .justify_end()
                                    .gap(theme.style.space.control_gap)
                                    .when_some(entity_generate, |row, button| row.child(button))
                                    .child(media_add),
                            )
                        })
                        .child(media_list),
                )
        });
        let description_field = has_variant.then(|| {
            Field::new(t!("workspace.inspector.description")).child(
                TextareaField::new(&self.description_input)
                    .disabled(self.saving)
                    .w_full(),
            )
        });
        let document_summary = (!is_generation && !is_entity)
            .then(|| row.summary().or_else(|| row.description()))
            .flatten()
            .map(|text| {
                Field::new(t!("workspace.inspector.summary")).child(
                    typography(div(), TypographyRole::Body, size, cx)
                        .text_color(theme.colors.text.secondary)
                        .child(text.to_owned()),
                )
            });
        let mut body = v_flex()
            .on_children_prepainted(move |_, window, cx| {
                let audio_metadata_pending = generation_audio_output.as_ref().is_some_and(|item| {
                    !interest_extraction.read(cx).metadata_requested(item)
                });
                if !audio_metadata_pending
                    && interest_cache
                        .read(cx)
                        .matches_interest(&media_interests, &[])
                {
                    return;
                }
                let interest_cache = interest_cache.clone();
                let interest_extraction = interest_extraction.clone();
                let cache_id = interest_cache.entity_id();
                let extraction_id = interest_extraction.entity_id();
                let media_interests = media_interests.clone();
                let generation_audio_output = generation_audio_output.clone();
                let inspector = inspector_weak.clone();
                window.defer(cx, move |window, cx| {
                    let still_current = inspector
                        .read_with(cx, |inspector, _| {
                            inspector.thumbnails.entity_id() == cache_id
                                && inspector.extraction.entity_id() == extraction_id
                        })
                        .unwrap_or(false);
                    if !still_current {
                        return;
                    }
                    let video_items: Vec<MediaItem> = media_interests
                        .iter()
                        .filter(|request| request.item.asset_type() == app::AssetType::Video)
                        .map(|request| request.item.clone())
                        .collect();
                    let active_ids = video_items
                        .iter()
                        .map(|item| item.id().clone())
                        .chain(
                            generation_audio_output
                                .iter()
                                .map(|item| item.id().clone()),
                        )
                        .collect();
                    interest_cache.update(cx, |cache, cx| {
                        cache.replace_interest(media_interests, Vec::new(), window, cx);
                    });
                    interest_extraction.update(cx, |extraction, cx| {
                        extraction.set_active("semantic-inspector", active_ids, cx);
                        extraction.request_items(&video_items, cx);
                        if let Some(item) = generation_audio_output.clone() {
                            extraction.request_metadata(item, cx);
                        }
                    });
                });
            })
            .id("semantic-inspector")
            .test_support()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.section_gap);
        if let Some(conflict) = conflict_view {
            body = body.child(conflict);
        }
        if let Some(links) = broken_links {
            body = body.child(Field::new(t!("workspace.inspector.broken_links")).child(links));
        }
        if let Some(error) = self.error.clone() {
            body = body.child(
                InlineAlert::new("semantic-inspector-error", error).tone(StatusTone::Danger),
            );
        }
        if is_generation {
            body = body.child(self.generation_form(&row, &snapshot, window, cx));
        } else if is_entity {
            if let Some(header) = variant_header {
                body = body.child(header);
            }
            if let Some(media) = media_section {
                body = body.child(media);
            }
            if let Some(description) = description_field {
                body = body.child(description);
            }
            if scratch_selected {
                body = body.child(self.scratch_generation_section(window, cx));
            }
        } else if let Some(summary) = document_summary {
            body = body.child(summary);
        }
        body = body.child(identity);
        let footer = is_generation
            .then(|| self.generation_footer(&row, &snapshot, generation_output, window, cx));
        let width_probe = inspector_width_probe(cx.weak_entity(), self.inspector_width);
        v_flex()
            .relative()
            .size_full()
            .min_h_0()
            .bg(theme.colors.surface.panel)
            .child(width_probe)
            .child(header)
            .child(
                div().flex_1().min_h_0().w_full().child(
                    ScrollRegion::new("semantic-inspector-scroll")
                        .restore_key("semantic-inspector-scroll")
                        .scrollbar(true)
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .px(theme.style.layout.inspector_padding)
                                .pt(theme.style.layout.inspector_padding)
                                .pb(theme.style.layout.section_gap)
                                .child(body),
                        ),
                ),
            )
            .when_some(footer, |panel, footer| panel.child(footer))
            .child(self.reference_details.clone())
            .into_any_element()
    }
}

impl SemanticInspector {
    fn generation_footer(
        &self,
        row: &app::SymbolRow,
        _snapshot: &app::SemanticSnapshot,
        has_output: bool,
        _window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let active_generation = self.active_generation_status(cx);
        let running = active_generation.is_some() || self.generation_run_active(cx);
        let cancellable = active_generation
            .as_ref()
            .is_none_or(|status| status.cancellable);
        let cancelling = active_generation
            .as_ref()
            .is_some_and(|status| status.cancelling);
        let configured = self.generation_recipe_configured();
        let queued_count = self
            .generation_node_id()
            .map_or(0, |node| self.app_state.read(cx).queued_generation_count(&node));
        let direct_generation = active_generation.is_some()
            && self.generation_task_active(cx)
            && !self.run_bar_active(cx);
        let can_generate = !self.saving && !self.generation_busy && !running && configured;
        let can_queue_again = direct_generation
            && !self.saving
            && !self.generation_busy
            && !cancelling
            && configured
            && queued_count < MAX_QUEUED_GENERATIONS;
        let has_image_output = has_output && row.generation_kind() == Some(GenerationKind::Image);
        let preview = action_button(
            "generation-header-preview",
            !self.saving && !self.generation_busy,
            cx,
        )
        .label(if self.generation_preview_expanded {
            t!("workspace.inspector.generation.hide_preview").into_owned()
        } else {
            t!("workspace.inspector.generation.preview").into_owned()
        })
        .on_click(cx.listener(|inspector, _, window, cx| {
            inspector.toggle_preview_generation(window, cx);
        }));
        let save_to_entity = has_image_output.then(|| {
            let inspector_weak = cx.weak_entity();
            let targets_state = self.app_state.clone();
            SelectTrigger::new("generation-save-adopted-to-entity")
                .disabled(self.saving || self.generation_busy)
                .label(t!("workspace.inspector.save_adopted_to_entity"))
            .dropdown_menu(move |menu, _, cx| {
                crate::canvas::candidate_strip::entity_save_targets(&targets_state, cx)
                    .into_iter()
                    .fold(menu, |menu, target| {
                        let inspector = inspector_weak.clone();
                        menu.item(
                            check_menu_item(target.display_label.clone(), false, None, cx)
                                .on_click(move |_, window, cx| {
                                    if let Some(inspector) = inspector.upgrade() {
                                        inspector.update(cx, |inspector, cx| {
                                            inspector.save_adopted_output_to_entity(
                                                target.entity.clone(),
                                                target.variant.clone(),
                                                app::EntityMediaPlacement::Append,
                                                window,
                                                cx,
                                            );
                                        });
                                    }
                                }),
                        )
                    })
            })
        });
        let generate_label = if self.is_title_card_recipe() || row_is_local_title_card(row) {
            t!("title_card.action.render").into_owned()
        } else {
            t!(generation_action_key(row)).into_owned()
        };
        let mut generate = action_button("generation-generate", can_generate, cx)
            .primary()
            .label(generate_label);
        if !configured {
            generate =
                generate.tooltip(t!("workspace.inspector.missing_default_model_body").into_owned());
        } else if self.saving || self.generation_busy {
            generate = generate.tooltip(t!("workspace.inspector.generation.saving").into_owned());
        }
        let queue_again = action_button("generation-queue-again", can_queue_again, cx)
            .outline()
            .label(t!("workspace.inspector.generation.queue_again"))
            .tooltip(t!("workspace.inspector.generation.queue_again_tooltip").into_owned())
            .on_click(cx.listener(|inspector, _, window, cx| {
                inspector.queue_again_selected(window, cx);
            }));
        let trailing = if running {
            h_flex()
                .items_center()
                .gap(theme.style.space.control_gap)
                .when(direct_generation, |row| row.child(queue_again))
                .child(
                    action_button("generation-cancel-run", cancellable, cx)
                        .danger()
                        .label(if cancelling {
                            t!("tasks.action.cancelling").into_owned()
                        } else {
                            t!("workspace.inspector.generation.cancel").into_owned()
                        })
                        .when(!cancellable, |button| {
                            button.tooltip(
                                if cancelling {
                                    t!("tasks.action.cancelling").into_owned()
                                } else {
                                    t!("workspace.inspector.generation.cancel_unavailable")
                                        .into_owned()
                                },
                            )
                        })
                        .on_click(cx.listener(|inspector, _, _, cx| {
                            inspector.cancel_generation_run(cx);
                        })),
                )
                .into_any_element()
        } else {
            generate
                .on_click(cx.listener(|inspector, _, window, cx| {
                    inspector.generate_selected(window, cx);
                }))
                .into_any_element()
        };
        h_flex()
            .id("semantic-inspector-generation-footer")
            .test_support()
            .w_full()
            .flex_shrink_0()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .px(theme.style.layout.inspector_padding)
            .py(theme.style.space.control_gap)
            .border_t(theme.style.border.divider_width)
            .border_color(theme.border_hairline())
            .bg(theme.colors.surface.panel)
            .child(
                h_flex()
                    .min_w_0()
                    .flex_wrap()
                    .items_center()
                    .gap(theme.style.space.control_gap)
                    .when_some(active_generation, |row, status| {
                        row.child(StatusDot::new(StatusTone::Running))
                            .child(
                                typography(div(), TypographyRole::Caption, Size::Small, cx)
                                    .text_color(theme.colors.text.secondary)
                                    .child(status.banner_label()),
                            )
                            .when_some(status.detail(), |row, detail| {
                                row.child(
                                    typography(
                                        div(),
                                        TypographyRole::Caption,
                                        Size::Small,
                                        cx,
                                    )
                                    .text_color(theme.colors.text.muted)
                                    .child(detail),
                                )
                            })
                    })
                    .when(queued_count > 0, |row| {
                        row.child(
                            typography(div(), TypographyRole::Caption, Size::Small, cx)
                                .text_color(theme.colors.text.secondary)
                                .child(SharedString::from(
                                    crate::i18n::localize_count(
                                        "workspace.inspector.generation.queued_count",
                                        queued_count,
                                    ),
                                )),
                        )
                    })
                    .when(
                        !running && has_output && !self.is_title_card_recipe(),
                        |row| row.child(preview),
                    )
                    .when_some(save_to_entity, |row, menu| row.child(menu)),
            )
            .child(trailing)
            .into_any_element()
    }

    fn open_frame_editor(
        &mut self,
        role: &str,
        base: &str,
        mode: FrameInputMode,
        value: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = format!("{role}:{base}");
        let input = match mode {
            FrameInputMode::Time => self.inputs_time_input.clone(),
            FrameInputMode::Frame => self.inputs_frame_input.clone(),
        };
        input.update(cx, |input, cx| {
            input.set_value(value.unwrap_or_default(), window, cx);
        });
        self.inputs_frame_editor = Some(InputFrameEditor {
            key,
            role: role.to_owned(),
            base: base.to_owned(),
            mode,
        });
        self.inputs_error = None;
        input.update(cx, |input, cx| {
            input.focus_handle(cx).focus(window, cx);
        });
        cx.notify();
    }

    fn close_inputs_frame_editor(&mut self, base: &str) {
        if self
            .inputs_frame_editor
            .as_ref()
            .is_some_and(|editor| editor.base == base)
        {
            self.inputs_frame_editor = None;
        }
    }

    fn switch_input_frame(
        &mut self,
        role: String,
        base: String,
        target: String,
        choice: FrameChoice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let parsed = app::Target::parse(&target).ok();
        let selector = parsed.as_ref().and_then(|target| target.selector());
        let old_target = canonical_target(&target);
        let frame_role = if role == "last-frame" {
            "last-frame"
        } else {
            "first-frame"
        };
        match choice {
            FrameChoice::Last | FrameChoice::First => {
                self.close_inputs_frame_editor(&base);
                let selector = if choice == FrameChoice::Last {
                    "last"
                } else {
                    "first"
                };
                let new_target = format!("{base}#{selector}");
                if role.as_str() != frame_role || old_target != new_target {
                    if let Some(node) = self.generation_node_id() {
                        self.replace_generation_input(
                            node,
                            role,
                            old_target,
                            frame_role.to_owned(),
                            new_target,
                            window,
                            cx,
                        );
                    }
                }
                cx.notify();
            }
            FrameChoice::Time => {
                let already_time =
                    role.as_str() == frame_role && matches!(selector, Some(SelectorValue::Time(_)));
                if already_time {
                    let value = match selector {
                        Some(SelectorValue::Time(time)) => time_editor_value(time.get()),
                        _ => "2.5s".to_owned(),
                    };
                    self.open_frame_editor(
                        frame_role,
                        &base,
                        FrameInputMode::Time,
                        Some(value),
                        window,
                        cx,
                    );
                } else {
                    let new_target = format!("{base}#t=2.5s");
                    if let Some(node) = self.generation_node_id() {
                        self.replace_generation_input(
                            node,
                            role,
                            old_target,
                            frame_role.to_owned(),
                            new_target,
                            window,
                            cx,
                        );
                    }
                    self.open_frame_editor(
                        frame_role,
                        &base,
                        FrameInputMode::Time,
                        Some("2.5s".to_owned()),
                        window,
                        cx,
                    );
                }
            }
            FrameChoice::Frame => {
                let already_frame = role.as_str() == frame_role
                    && matches!(selector, Some(SelectorValue::Frame(_)));
                if already_frame {
                    let value = match selector {
                        Some(SelectorValue::Frame(index)) => index.get().to_string(),
                        _ => "24".to_owned(),
                    };
                    self.open_frame_editor(
                        frame_role,
                        &base,
                        FrameInputMode::Frame,
                        Some(value),
                        window,
                        cx,
                    );
                } else {
                    let new_target = format!("{base}#f=24");
                    if let Some(node) = self.generation_node_id() {
                        self.replace_generation_input(
                            node,
                            role,
                            old_target,
                            frame_role.to_owned(),
                            new_target,
                            window,
                            cx,
                        );
                    }
                    self.open_frame_editor(
                        frame_role,
                        &base,
                        FrameInputMode::Frame,
                        Some("24".to_owned()),
                        window,
                        cx,
                    );
                }
            }
        }
    }

    fn commit_inputs_frame_editor(
        &mut self,
        mode: FrameInputMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.saving {
            return;
        }
        let Some(editor) = self.inputs_frame_editor.clone() else {
            return;
        };
        if editor.mode != mode {
            return;
        }
        let value = match mode {
            FrameInputMode::Time => self.inputs_time_input.read(cx).value().trim().to_owned(),
            FrameInputMode::Frame => self.inputs_frame_input.read(cx).value().trim().to_owned(),
        };
        if value.is_empty() {
            self.inputs_frame_editor = None;
            cx.notify();
            return;
        }
        let target_text = match mode {
            FrameInputMode::Time => format!("{}#t={}", editor.base, value),
            FrameInputMode::Frame => format!("{}#f={}", editor.base, value),
        };
        let Ok(parsed) = app::Target::parse(&target_text) else {
            self.inputs_error = Some(
                t!("workspace.inspector.inputs.invalid_value")
                    .into_owned()
                    .into(),
            );
            cx.notify();
            return;
        };
        let Some(node) = self.generation_node_id() else {
            return;
        };
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned() else {
            self.inputs_error = Some(
                t!("workspace.inspector.generation.project_unavailable")
                    .into_owned()
                    .into(),
            );
            cx.notify();
            return;
        };
        let bindings = self
            .row_for_scope(&snapshot, node.as_str(), cx)
            .map(|row| generation_input_bindings(&snapshot, row))
            .unwrap_or_default();
        let Some(binding) = bindings.iter().find(|binding| {
            binding.role() == editor.role.as_str()
                && target_base_address(binding.target()) == editor.base
        }) else {
            self.inputs_frame_editor = None;
            cx.notify();
            return;
        };
        let old_role = binding.role().to_owned();
        let old_target = canonical_target(binding.target());
        if old_target == parsed.as_str() {
            self.inputs_frame_editor = None;
            cx.notify();
            return;
        }
        self.inputs_frame_editor = None;
        self.replace_generation_input(
            node,
            old_role,
            old_target,
            editor.role,
            target_text,
            window,
            cx,
        );
    }

    fn replace_generation_input(
        &mut self,
        node: SymbolId,
        old_role: String,
        old_target: String,
        new_role: String,
        new_target: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if old_role == new_role && canonical_target(&old_target) == canonical_target(&new_target) {
            return;
        }
        let node = self.generation_node_key(&node, cx);
        let handle = self.app_state.read(cx).handle().clone();
        self.saving = true;
        self.inputs_error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = async {
                let removal = app::SemanticInputRemoval::new(
                    node.clone(),
                    vec![old_role],
                    canonical_target(&old_target),
                );
                handle
                    .remove_semantic_generation_inputs(vec![removal], Default::default())
                    .await?;
                let request = app::SemanticInputBindingRequest::new(node, new_role, new_target);
                handle
                    .bind_semantic_generation_input(request, Default::default())
                    .await?;
                Ok::<(), app::AppError>(())
            }
            .await;
            if let Err(error) = this.update_in(cx, |inspector, window, cx| {
                inspector.saving = false;
                match result {
                    Ok(()) => {
                        inspector.inputs_error = None;
                        inspector.sync_from_snapshot(window, cx);
                        inspector.refresh_preview_if_needed(window, cx);
                    }
                    Err(error) => {
                        inspector.inputs_error = Some(generation_error_text(&error));
                    }
                }
                window.refresh();
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "generation input replace update failed");
            }
        })
        .detach();
    }

    fn bind_generation_input(
        &mut self,
        role: String,
        target: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.bind_generation_inputs(role, vec![target], window, cx);
    }

    fn bind_generation_inputs(
        &mut self,
        role: String,
        targets: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(node) = self.generation_node_id() else {
            return;
        };
        let node = self.generation_node_key(&node, cx);
        let mut unique_targets: Vec<String> = Vec::with_capacity(targets.len());
        for target in targets {
            let canonical = canonical_target(&target);
            if !unique_targets.iter().any(|existing| existing == &canonical) {
                unique_targets.push(canonical);
            }
        }
        if unique_targets.is_empty() {
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        self.saving = true;
        self.inputs_error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let mut result: Result<(), app::AppError> = Ok(());
            for target in unique_targets {
                let request =
                    app::SemanticInputBindingRequest::new(node.clone(), role.clone(), target);
                match handle
                    .bind_semantic_generation_input(request, Default::default())
                    .await
                {
                    Ok(_) => {}
                    Err(error) => {
                        result = Err(error);
                        break;
                    }
                }
            }
            if let Err(error) = this.update_in(cx, |inspector, window, cx| {
                inspector.saving = false;
                match result {
                    Ok(()) => {
                        inspector.inputs_error = None;
                    }
                    Err(error) => {
                        inspector.inputs_error = Some(generation_error_text(&error));
                    }
                }
                inspector.sync_from_snapshot(window, cx);
                inspector.refresh_preview_if_needed(window, cx);
                window.refresh();
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "generation input bind update failed");
            }
        })
        .detach();
    }

    fn remove_generation_input(
        &mut self,
        role: String,
        target: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(node) = self.generation_node_id() else {
            return;
        };
        let node = self.generation_node_key(&node, cx);
        let base = target_base_address(&target);
        self.close_inputs_frame_editor(&base);
        let handle = self.app_state.read(cx).handle().clone();
        self.saving = true;
        self.inputs_error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let removal =
                app::SemanticInputRemoval::new(node, vec![role], canonical_target(&target));
            let result = handle
                .remove_semantic_generation_inputs(vec![removal], Default::default())
                .await;
            if let Err(error) = this.update_in(cx, |inspector, window, cx| {
                inspector.saving = false;
                match result {
                    Ok(_) => {
                        inspector.inputs_error = None;
                        inspector.sync_from_snapshot(window, cx);
                        inspector.refresh_preview_if_needed(window, cx);
                    }
                    Err(error) => {
                        inspector.inputs_error = Some(generation_error_text(&error));
                    }
                }
                window.refresh();
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "generation input remove update failed");
            }
        })
        .detach();
    }

    fn sync_generation_inputs(
        &mut self,
        snapshot: &app::SemanticSnapshot,
        address: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(row) = self.row_for_scope(snapshot, address, cx).cloned() else {
            return;
        };
        if row.category() != app::SymbolCategory::GenerationNode {
            if let Some(node) = self.generation_node_id() {
                self.clear_node_prompt_draft(&node, cx);
            }
            self.close_prompt_help(None, cx);
            self.reset_generation_form();
            return;
        }
        self.generation_kind = row.generation_kind();
        let source_signature = title_card_source_signature(snapshot, &row);
        let Some(recipe) = GenerationRecipe::from_row(&row) else {
            if let Some(node) = self.generation_node_id() {
                self.clear_node_prompt_draft(&node, cx);
            }
            self.close_prompt_help(None, cx);
            self.reset_generation_form();
            self.generation_node = Some(address.to_owned());
            self.generation_error = Some(
                t!("workspace.inspector.generation.parse_failed")
                    .into_owned()
                    .into(),
            );
            return;
        };
        let node_changed = self.generation_node.as_deref() != Some(address);
        if node_changed {
            if let Some(node) = self.generation_node_id() {
                self.clear_node_prompt_draft(&node, cx);
            }
            self.close_prompt_help(None, cx);
            self.programmatic_prompt = None;
            if self.pending_inputs_focus.as_deref() != Some(address) {
                self.pending_inputs_focus = None;
            }
            self.prompt_mention.clear();
            self.close_reference_details(cx);
            self.generation_preview_load = self.generation_preview_load.wrapping_add(1);
            self.preview_timer = None;
            self.generation_preview = None;
            self.generation_preview_expanded = false;
            self.incompatible_params.clear();
            self.generation_error = None;
            self.inputs_frame_editor = None;
            self.inputs_error = None;
            self.generation_params_expanded = true;
            self.generation_advanced_params_expanded = false;
            self.generation_node = Some(address.to_owned());
            let editor = match RichTextEditor::open(&recipe.prompt, window, cx) {
                Ok(editor) => editor,
                Err(error) => {
                    logging::warn!(reason = ?error, "generation prompt editor refused");
                    self.prompt_editor = None;
                    self.prompt_subscription = None;
                    self.generation_recipe = Some(recipe);
                    self.sync_generation_fields(window, cx);
                    self.sync_title_card_preview_state(
                        node_changed,
                        source_signature,
                        window,
                        cx,
                    );
                    return;
                }
            };
            self.prompt_subscription = Some(cx.subscribe_in(
                &editor,
                window,
                |inspector, editor, event: &EditorEvent, window, cx| match event {
                    EditorEvent::Changed => {
                        let text = editor.read(cx).source_text().to_owned();
                        let programmatic = inspector.programmatic_prompt.as_deref()
                            == Some(text.as_str());
                        if !programmatic
                            && inspector.generation_preview.is_some()
                            && inspector.generation_preview_expanded
                        {
                            inspector.generation_preview_load =
                                inspector.generation_preview_load.wrapping_add(1);
                            let load = inspector.generation_preview_load;
                            let task = cx.spawn_in(window, async move |this, cx| {
                                cx.background_executor().timer(PREVIEW_DEBOUNCE).await;
                                if let Err(error) = this.update_in(cx, |inspector, window, cx| {
                                    if inspector.generation_preview_load == load
                                        && inspector.generation_preview.is_some()
                                        && inspector.generation_preview_expanded
                                    {
                                        inspector.refresh_preview_if_needed(window, cx);
                                    }
                                }) {
                                    logging::debug!(
                                        reason = ?error,
                                        "generation preview debounce update dropped"
                                    );
                                }
                            });
                            inspector.preview_timer = Some(task);
                        }
                        if inspector.is_title_card_recipe() && !programmatic {
                            inspector.schedule_title_card_refresh(window, cx);
                        }
                        let panel = cx.weak_entity();
                        cx.defer(move |cx| {
                            if let Some(panel) = panel.upgrade() {
                                panel.update(cx, |inspector, cx| {
                                    inspector.refresh_prompt_mention(cx);
                                    let programmatic = inspector.programmatic_prompt.as_deref()
                                        == Some(text.as_str());
                                    if programmatic {
                                        inspector.programmatic_prompt = None;
                                    } else if let Some(node) = inspector.generation_node_id() {
                                        inspector.app_state.update(cx, |state, cx| {
                                            state.set_prompt_draft(node.clone(), text.clone(), cx);
                                        });
                                        if let Some(bar) = inspector.prompt_help_bar.clone() {
                                            bar.update(cx, |bar, cx| {
                                                bar.set_live_prompt(text.clone(), cx);
                                            });
                                        }
                                    }
                                    cx.notify();
                                });
                            }
                        });
                    }
                    EditorEvent::ReferenceActivated(source) => {
                        inspector.open_reference_details(editor, source.clone(), window, cx);
                    }
                    EditorEvent::ReferenceJumpRequested(source) => {
                        inspector.jump_from_chip(editor, source.clone(), window, cx);
                    }
                    EditorEvent::PasteRequested { text, .. } => {
                        if let Some(text) = text.as_ref().filter(|text| !text.is_empty()) {
                            let editor = editor.clone();
                            let text = text.clone();
                            window.defer(cx, move |window, cx| {
                                if let Err(error) = editor.update(cx, |editor, cx| {
                                    editor.insert_pasted_text(&text, window, cx)
                                }) {
                                    logging::warn!(
                                        reason = ?error,
                                        "generation prompt paste refused"
                                    );
                                }
                            });
                        }
                    }
                    EditorEvent::LinkActivated(_) | EditorEvent::ImageRequested(_) => {}
                    _ => {}
                },
            ));
            let caret_bounds = editor.read(cx).tracked_caret_bounds();
            let weak = cx.weak_entity();
            caret_bounds.on_change(move |cx| {
                if let Some(inspector) = weak.upgrade()
                    && inspector.read(cx).prompt_mention.is_active()
                {
                    cx.notify(inspector.entity_id());
                }
            });
            self.prompt_editor_bounds.set(None);
            self.prompt_editor = Some(editor);
        } else if let Some(editor) = self.prompt_editor.clone() {
            let focused = editor.read(cx).focus_handle(cx).is_focused(window);
            let current = editor.read(cx).source_text().to_owned();
            if current != recipe.prompt {
                let has_draft = app::SymbolId::parse(address)
                    .ok()
                    .is_some_and(|node| {
                        self.app_state
                            .read(cx)
                            .prompt_draft(&node)
                            .is_some_and(|draft| draft == current.as_str())
                    });
                if !focused && !has_draft {
                    self.programmatic_prompt = Some(recipe.prompt.clone());
                    if let Err(error) = editor.update(cx, |editor, cx| {
                        editor.set_source_text(&recipe.prompt, window, cx)
                    }) {
                        self.programmatic_prompt = None;
                        logging::warn!(reason = ?error, "generation prompt reset refused");
                    } else {
                        if let Ok(node) = app::SymbolId::parse(address) {
                            self.clear_node_prompt_draft(&node, cx);
                        }
                        if let Some(bar) = self.prompt_help_bar.clone() {
                            bar.update(cx, |bar, cx| {
                                bar.set_live_prompt(recipe.prompt.clone(), cx);
                                bar.refresh_session(cx);
                            });
                        }
                    }
                }
            } else if let Ok(node) = app::SymbolId::parse(address) {
                self.clear_node_prompt_draft(&node, cx);
            }
        }
        self.generation_recipe = Some(recipe);
        if node_changed {
            let params_text = self
                .generation_recipe
                .as_ref()
                .map(GenerationRecipe::params_text)
                .unwrap_or_default();
            self.params_input.update(cx, |input, cx| {
                input.set_value(params_text, window, cx);
            });
        }
        self.sync_generation_fields(window, cx);
        self.refresh_generation_references(cx);
        if let Some(node_address) = self.generation_node.clone() {
            self.try_consume_pending_prompt_focus(&node_address, window, cx);
        }
        if node_changed
            && self.generation_schema.as_ref().is_some_and(|schema| {
                self.generation_recipe.as_ref().is_some_and(|recipe| {
                    schema.provider() == recipe.provider && schema.model() == recipe.model
                })
            })
        {
            self.rebuild_schema_inputs(window, cx);
        }
        self.refresh_generation_schema(window, cx);
        self.sync_title_card_preview_state(node_changed, source_signature, window, cx);
    }

    fn refresh_generation_schema(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(node) = self.generation_node_id() else {
            return;
        };
        let Some(recipe) = self.generation_recipe.as_ref() else {
            return;
        };
        if self.generation_schema_loading {
            return;
        }
        if self.generation_schema.as_ref().is_some_and(|schema| {
            schema.provider() == recipe.provider && schema.model() == recipe.model
        }) {
            return;
        }
        let node_address = self.generation_node.clone();
        let provider = recipe.provider.clone();
        let model = recipe.model.clone();
        if self.generation_schema.is_some() {
            self.generation_schema = None;
            self.generation_param_inputs.clear();
            self._generation_param_subscriptions.clear();
            self.incompatible_params.clear();
        }
        let node_key = self.generation_node_key(&node, cx);
        let handle = self.app_state.read(cx).handle().clone();
        self.generation_schema_loading = true;
        self.generation_schema_error = None;
        cx.notify();
        let receiver = crate::state::runtime::spawn(async move {
            handle.semantic_model_schema(node_key).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = match receiver.await {
                Ok(result) => result,
                Err(_) => Err(crate::state::runtime::runtime_unavailable()),
            };
            if let Err(error) = this.update_in(cx, |inspector, window, cx| {
                inspector.generation_schema_loading = false;
                let still_current = inspector.generation_node == node_address
                    && inspector
                        .generation_recipe
                        .as_ref()
                        .is_some_and(|recipe| recipe.provider == provider && recipe.model == model);
                if !still_current {
                    inspector.refresh_generation_schema(window, cx);
                    return;
                }
                match result {
                    Ok(schema) => {
                        inspector.generation_schema = Some(schema);
                        inspector.generation_schema_error = None;
                        inspector.rebuild_schema_inputs(window, cx);
                    }
                    Err(error) => {
                        inspector.generation_schema = None;
                        inspector.generation_param_inputs.clear();
                        inspector._generation_param_subscriptions.clear();
                        inspector.generation_schema_error = Some(generation_error_text(&error));
                    }
                }
                window.refresh();
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "generation schema update failed");
            }
        })
        .detach();
    }

    fn rebuild_schema_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(schema) = self.generation_schema.clone() else {
            return;
        };
        let recipe = self
            .generation_recipe
            .clone()
            .unwrap_or_else(|| GenerationRecipe::new(schema.provider(), schema.model()));
        if !schema.parameters().is_empty() {
            self.generation_params_expanded = true;
        }
        let title_card_ratio_default =
            local_title_card_model(schema.provider(), schema.model())
                .then(|| self.title_card_default_ratio(cx));
        let raw_text = self.params_input.read(cx).value().to_string();
        let parsed = parse_parameter_lines(&raw_text);
        let mut inputs = BTreeMap::new();
        let mut subscriptions = Vec::new();
        for field in schema.parameters() {
            let current = parsed
                .iter()
                .rev()
                .find(|(name, _)| name == field.key())
                .map(|(_, value)| value.clone())
                .or_else(|| {
                    recipe
                        .params
                        .iter()
                        .find(|(name, _)| name == field.key())
                        .map(|(_, value)| value.clone())
                })
                .or_else(|| {
                    if field.key() == "ratio" {
                        title_card_ratio_default
                            .clone()
                            .filter(|value| {
                                let allowed = field.allowed_values();
                                allowed.is_empty()
                                    || allowed.iter().any(|option| option == value)
                            })
                    } else {
                        None
                    }
                })
                .or_else(|| field.default_value().map(str::to_owned))
                .unwrap_or_default();
            let placeholder = if local_title_card_model(schema.provider(), schema.model())
                && field.key() == "font"
            {
                t!("title_card.field.font_placeholder").into_owned()
            } else {
                schema_placeholder(field)
            };
            let input = cx.new(|cx| {
                let mut input = InputState::new(window, cx).placeholder(placeholder);
                input.set_value(current.clone(), window, cx);
                input
            });
            let subscription = cx.subscribe_in(
                &input,
                window,
                |inspector, _, event, window, cx| {
                    if matches!(event, InputEvent::Change) {
                        inspector.on_saved_schema_input_changed(window, cx);
                        if inspector.is_title_card_recipe() {
                            inspector.schedule_title_card_refresh(window, cx);
                        }
                        cx.notify();
                    }
                },
            );
            subscriptions.push(subscription);
            inputs.insert(field.key().to_owned(), input);
        }
        let unknown = if raw_text.trim().is_empty() {
            recipe
                .params
                .iter()
                .filter(|(name, _)| {
                    schema
                        .parameters()
                        .iter()
                        .all(|field| field.key() != name.as_str())
                        && !matches!(name.as_str(), "provider" | "model")
                })
                .cloned()
                .collect::<Vec<_>>()
        } else {
            unknown_parameter_entries(&schema, &raw_text)
        };
        let has_unknown = !unknown.is_empty();
        let mut entries = schema_parameter_entries(&schema, &inputs, cx);
        entries.extend(unknown);
        let canonical = format_parameter_entries(&entries);
        if has_unknown {
            self.generation_advanced_params_expanded = true;
        }
        let params_focused = self
            .params_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window);
        self.generation_param_inputs = inputs;
        self._generation_param_subscriptions = subscriptions;
        if !params_focused {
            self.params_input.update(cx, |input, cx| {
                input.set_value(canonical.clone(), window, cx);
            });
        }
        let raw = self.params_input.read(cx).value().to_string();
        self.incompatible_params =
            incompatible_parameter_names(&schema, &self.generation_param_inputs, &raw, cx);
    }

    fn schema_params(&self, cx: &App) -> Vec<(String, String)> {
        let Some(schema) = self.generation_schema.as_ref() else {
            let text = self.params_input.read(cx).value().to_string();
            return parse_parameter_lines(&text);
        };
        let mut params = schema_parameter_entries(schema, &self.generation_param_inputs, cx);
        let raw = self.params_input.read(cx).value().to_string();
        params.extend(unknown_parameter_entries(schema, &raw));
        params.retain(|(name, _)| !matches!(name.as_str(), "provider" | "model"));
        params
    }

    fn on_saved_schema_input_changed(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(schema) = self.generation_schema.clone() else {
            return;
        };
        let raw = self.params_input.read(cx).value().to_string();
        let unknown = unknown_parameter_entries(&schema, &raw);
        let mut entries = schema_parameter_entries(&schema, &self.generation_param_inputs, cx);
        entries.extend(unknown);
        let canonical = format_parameter_entries(&entries);
        if self.params_input.read(cx).value().to_string() != canonical {
            self.params_input.update(cx, |input, cx| {
                input.set_value(canonical.clone(), window, cx);
            });
        }
        let raw = self.params_input.read(cx).value().to_string();
        self.incompatible_params =
            incompatible_parameter_names(&schema, &self.generation_param_inputs, &raw, cx);
    }

    fn on_saved_params_input_changed(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(schema) = self.generation_schema.clone() else {
            return;
        };
        let raw = self.params_input.read(cx).value().to_string();
        let parsed = parse_parameter_lines(&raw);
        let inputs = self
            .generation_param_inputs
            .iter()
            .map(|(key, input)| (key.clone(), input.clone()))
            .collect::<Vec<_>>();
        for field in schema.parameters() {
            let value = parsed
                .iter()
                .rev()
                .find(|(name, _)| name == field.key())
                .map(|(_, value)| value.clone())
                .unwrap_or_default();
            if let Some((_, input)) = inputs.iter().find(|(key, _)| key == field.key())
                && input.read(cx).value().trim().to_owned() != value
            {
                input.update(cx, |input, cx| input.set_value(value, window, cx));
            }
        }
        let raw = self.params_input.read(cx).value().to_string();
        self.incompatible_params =
            incompatible_parameter_names(&schema, &self.generation_param_inputs, &raw, cx);
    }

    fn sync_generation_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(recipe) = self.generation_recipe.clone() else {
            return;
        };
        let params_focused = self
            .params_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window);
        if !params_focused {
            self.params_input.update(cx, |input, cx| {
                input.set_value(recipe.params_text(), window, cx);
            });
        }
        self.sync_generation_selects(&recipe.provider, &recipe.model, window, cx);
    }

    fn sync_generation_selects(
        &mut self,
        provider: &str,
        model: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let kind = self.generation_kind.unwrap_or(GenerationKind::Image);
        let provider_options =
            generation_provider_options(&self.generation_choices, kind, provider);
        let provider_index = provider_options
            .iter()
            .position(|(id, _)| id.as_str() == provider)
            .map(|index| IndexPath::default().row(index));
        let selected_provider = self.provider_select.read(cx).selected_value().cloned();
        let provider_changed = select_options_changed(
            &self.provider_select_options,
            &provider_options,
            selected_provider.as_deref(),
            provider,
        );
        if provider_changed {
            self.provider_select_options = provider_options.clone();
            let provider_choices = provider_options
                .into_iter()
                .map(|(id, label)| SettingsChoice::new(label, id))
                .collect::<Vec<_>>();
            self.provider_select.update(cx, |select, cx| {
                select.set_items(provider_choices, window, cx);
                select.set_selected_index(provider_index, window, cx);
            });
        }
        let model_options =
            generation_model_options(&self.generation_choices, kind, provider, model);
        let model_index = model_options
            .iter()
            .position(|(id, _)| id.as_str() == model)
            .map(|index| IndexPath::default().row(index));
        let selected_model = self.model_select.read(cx).selected_value().cloned();
        let model_changed = select_options_changed(
            &self.model_select_options,
            &model_options,
            selected_model.as_deref(),
            model,
        );
        if model_changed {
            self.model_select_options = model_options.clone();
            let model_choices = model_options
                .into_iter()
                .map(|(id, label)| SettingsChoice::new(label, id))
                .collect::<Vec<_>>();
            self.model_select.update(cx, |select, cx| {
                select.set_items(model_choices, window, cx);
                select.set_selected_index(model_index, window, cx);
            });
        }
    }

    fn refresh_generation_choices(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.generation_choices_loading {
            self.generation_choices_pending = true;
            return;
        }
        self.generation_choices_loading = true;
        cx.notify();
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn_in(window, async move |this, cx| {
            let media = handle.media_provider_settings().await;
            let text = handle.text_model_choices().await;
            let text_providers = handle.text_provider_settings().await;
            if let Err(error) = this.update_in(cx, |inspector, window, cx| {
                inspector.apply_generation_choices(media, text, text_providers, window, cx);
            }) {
                logging::warn!(reason = ?error, "generation model choices update failed");
            }
        })
        .detach();
    }

    fn apply_generation_choices(
        &mut self,
        media: Result<app::MediaProviderSettings, app::AppError>,
        text: Result<Vec<app::TextModelChoice>, app::AppError>,
        text_providers: Result<app::TextProviderSettings, app::AppError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.generation_choices_loading = false;
        if std::mem::take(&mut self.generation_choices_pending) {
            self.refresh_generation_choices(window, cx);
            return;
        }
        let media_loaded = media.is_ok();
        let mut choices = Vec::new();
        match media {
            Ok(media) => {
                for provider in media.providers().iter().filter(|entry| entry.is_ready()) {
                    let descriptor = provider.descriptor();
                    for model in &descriptor.models {
                        let kind = match model.model_type {
                            app::ProviderModelType::Image => GenerationKind::Image,
                            app::ProviderModelType::Video => GenerationKind::Video,
                            app::ProviderModelType::Audio => GenerationKind::Audio,
                            app::ProviderModelType::Text => continue,
                            _ => continue,
                        };
                        choices.push(GenerationModelChoice {
                            provider: descriptor.id.clone(),
                            provider_label: crate::i18n::provider_display_name(
                                &descriptor.id,
                                &descriptor.label,
                            ),
                            model: model.id.clone(),
                            model_label: crate::i18n::model_display_name(
                                &descriptor.id,
                                &model.id,
                                &model.label,
                            ),
                            kind,
                        });
                    }
                }
            }
            Err(error) => {
                logging::warn!(
                    error.code = %error.code(),
                    "media model choices unavailable"
                );
            }
        }
        let text_provider_labels = match text_providers {
            Ok(settings) => settings
                .providers()
                .iter()
                .map(|entry| (entry.config().id.clone(), entry.config().label.clone()))
                .collect::<BTreeMap<_, _>>(),
            Err(error) => {
                logging::warn!(
                    error.code = %error.code(),
                    "text provider choices unavailable"
                );
                BTreeMap::new()
            }
        };
        match text {
            Ok(text) => {
                for choice in text {
                    let provider = choice.selection().provider_id.clone();
                    let label = text_provider_labels
                        .get(&provider)
                        .cloned()
                        .unwrap_or_else(|| {
                            choice
                                .label()
                                .split(" · ")
                                .next()
                                .unwrap_or(provider.as_str())
                                .to_owned()
                        });
                    let model = choice.selection().model_id.clone();
                    let model_label = choice
                        .label()
                        .split(" · ")
                        .nth(1)
                        .unwrap_or(model.as_str())
                        .to_owned();
                    choices.push(GenerationModelChoice {
                        provider: provider.clone(),
                        provider_label: label,
                        model,
                        model_label,
                        kind: GenerationKind::Text,
                    });
                }
            }
            Err(error) => {
                logging::warn!(
                    error.code = %error.code(),
                    "text model choices unavailable"
                );
            }
        }
        self.generation_choices = choices;
        self.media_generation_choices_loaded = media_loaded;
        if let Some(recipe) = self.generation_recipe.clone() {
            self.sync_generation_selects(&recipe.provider, &recipe.model, window, cx);
        }
        if self.scratch_generation.is_some() && self.generation_recipe.is_none() {
            self.sync_scratch_generation_selects(window, cx);
        }
        cx.notify();
    }

    fn select_generation_provider(
        &mut self,
        provider: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(recipe) = self.generation_recipe.clone() else {
            return;
        };
        if provider == recipe.provider {
            return;
        }
        let kind = self.generation_kind.unwrap_or(GenerationKind::Image);
        let model = generation_model_options(&self.generation_choices, kind, &provider, "")
            .into_iter()
            .next()
            .map(|(model, _)| model)
            .unwrap_or_default();
        self.apply_generation_model_choice(provider, model, window, cx);
    }

    fn select_generation_model(
        &mut self,
        model: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(recipe) = self.generation_recipe.clone() else {
            return;
        };
        if model == recipe.model {
            return;
        }
        self.apply_generation_model_choice(recipe.provider, model, window, cx);
    }

    fn apply_generation_model_choice(
        &mut self,
        provider: String,
        model: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.saving || self.generation_busy {
            return;
        }
        let Some(recipe) = self.generation_recipe.clone() else {
            return;
        };
        let next = recipe.with_model(&provider, &model);
        if next == recipe {
            self.sync_generation_selects(&provider, &model, window, cx);
            return;
        }
        let Some(node) = self.generation_node_id() else {
            return;
        };
        let node_address = self.generation_node.clone();
        let node_key = self.generation_node_key(&node, cx);
        let handle = self.app_state.read(cx).handle().clone();
        self.generation_schema = None;
        self.generation_schema_error = None;
        self.generation_param_inputs.clear();
        self._generation_param_subscriptions.clear();
        self.incompatible_params.clear();
        self.generation_error = None;
        self.saving = true;
        self.generation_busy = true;
        self.sync_generation_selects(&provider, &model, window, cx);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let schema = handle
                .semantic_model_schema_for(node_key, provider.clone(), model.clone())
                .await
                .ok();
            if let Err(report) = this.update_in(cx, |inspector, window, cx| {
                if inspector.generation_node != node_address {
                    inspector.saving = false;
                    inspector.generation_busy = false;
                    return;
                }
                let Some(current) = inspector.generation_recipe.clone() else {
                    inspector.saving = false;
                    inspector.generation_busy = false;
                    return;
                };
                if current.provider != recipe.provider || current.model != recipe.model {
                    inspector.saving = false;
                    inspector.generation_busy = false;
                    return;
                }
                inspector.saving = false;
                inspector.generation_busy = false;
                let switched = current.with_model(&provider, &model);
                let (next, notice) = match schema {
                    Some(schema) => {
                        let (next, changes) = reset_parameters_for_schema(&switched, &schema);
                        (next, parameter_reset_notice(&changes))
                    }
                    None => (switched, None),
                };
                inspector.commit_generation_recipe_with_notice(next, notice, window, cx);
            }) {
                logging::warn!(reason = ?report, "generation model switch update failed");
            }
        })
        .detach();
    }

    fn earliest_generation_start(&self, cx: &App) -> Option<Instant> {
        if !self.window_active || self.canvas_card.is_some() || self.selected.is_none() {
            return None;
        }
        let now = cx.background_executor().now();
        let state = self.app_state.read(cx);
        let generation_node = self.generation_node_id();
        let scratch_node = self
            .scratch_generation
            .as_ref()
            .map(|scratch| scratch.node_key.id().clone());
        generation_node
            .into_iter()
            .chain(scratch_node)
            .filter_map(|node| {
                let snapshot = state.active_generation_task(&node)?;
                matches!(snapshot.state(), app::TaskState::Running)
                    .then(|| now.checked_sub(snapshot.elapsed(now)).unwrap_or(now))
            })
            .min()
    }

    fn refresh_generation_elapsed(&mut self, cx: &mut Context<Self>) -> Option<Instant> {
        let earliest_start = self.earliest_generation_start(cx);
        if earliest_start.is_some() {
            cx.notify();
        }
        earliest_start
    }

    fn sync_generation_ticker(&mut self, cx: &mut Context<Self>) {
        let earliest_start = self.earliest_generation_start(cx);
        let ticker = self.elapsed_ticker.clone();
        ticker.sync(earliest_start, cx, |inspector, cx| {
            inspector.refresh_generation_elapsed(cx)
        });
    }

    fn set_window_active(&mut self, active: bool, cx: &mut Context<Self>) {
        if self.window_active == active {
            return;
        }
        self.window_active = active;
        self.sync_generation_ticker(cx);
        if active {
            cx.notify();
        }
    }

    fn generation_task_active(&self, cx: &App) -> bool {
        self.generation_node_id()
            .is_some_and(|node| self.app_state.read(cx).node_is_generating(&node))
    }

    fn run_bar_active(&self, cx: &App) -> bool {
        let Some(node) = self.generation_node_id() else {
            return false;
        };
        self.run_bar
            .as_ref()
            .is_some_and(|run_bar| run_bar.read(cx).node_is_active(&node))
    }

    fn generation_run_active(&self, cx: &App) -> bool {
        self.generation_task_active(cx) || self.run_bar_active(cx)
    }

    fn active_generation_status(&self, cx: &App) -> Option<GenerationRunStatus> {
        let node = self.generation_node_id()?;
        let state = self.app_state.read(cx);
        if let Some(snapshot) = state.active_generation_task(&node) {
            let status = match snapshot.state() {
                app::TaskState::Queued => GenerationStatus::Queued,
                app::TaskState::Running => GenerationStatus::Running,
                _ => GenerationStatus::Running,
            };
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
            let cancelling = snapshot.cancellation_requested();
            return Some(GenerationRunStatus {
                status,
                elapsed: snapshot.elapsed(cx.background_executor().now()),
                progress,
                stage,
                cancellable: !cancelling,
                cancelling,
            });
        }
        if state.node_is_starting_generation(&node) {
            return Some(GenerationRunStatus {
                status: GenerationStatus::Queued,
                elapsed: Duration::ZERO,
                progress: None,
                stage: None,
                cancellable: true,
                cancelling: false,
            });
        }
        if state.node_is_generating(&node) {
            return Some(GenerationRunStatus {
                status: GenerationStatus::Queued,
                elapsed: Duration::ZERO,
                progress: None,
                stage: None,
                cancellable: true,
                cancelling: false,
            });
        }
        self.run_bar
            .as_ref()
            .is_some_and(|run_bar| run_bar.read(cx).node_is_generating(&node))
            .then(|| GenerationRunStatus {
                status: GenerationStatus::Running,
                elapsed: Duration::ZERO,
                progress: None,
                stage: None,
                cancellable: true,
                cancelling: false,
            })
    }

    fn cancel_generation_run(&mut self, cx: &mut Context<Self>) {
        let node = self.generation_node_id();
        let task = node.as_ref().and_then(|node| {
            self.app_state
                .read(cx)
                .active_generation_task_id(node)
                .cloned()
        });
        if let Some(task) = task {
            if let Some(node) = node.as_ref() {
                self.queue_save_tokens.remove(node);
                self.app_state.update(cx, |state, cx| {
                    state.clear_queued_generations(node, cx);
                });
            }
            let handle = self.app_state.read(cx).handle().clone();
            if let Err(error) = handle.cancel(&task) {
                self.generation_error = Some(crate::i18n::localize_error(&error).message.into());
            }
            cx.notify();
            return;
        }
        if let Some(node) = node.as_ref() {
            let node = node.clone();
            self.generation_tokens.remove(&node);
            self.queue_save_tokens.remove(&node);
            self.app_state.update(cx, |state, cx| {
                state.end_generation_start(&node, cx);
                state.clear_queued_generations(&node, cx);
            });
            if self.selected_generation_node_matches(&node) {
                self.generation_busy = false;
                self.saving = false;
            }
        }
        if self.run_bar_active(cx)
            && let Some(run_bar) = self.run_bar.clone()
        {
            run_bar.update(cx, |run_bar, cx| run_bar.cancel(cx));
        }
        cx.notify();
    }

    fn generation_recipe_configured(&self) -> bool {
        self.generation_recipe.as_ref().is_some_and(|recipe| {
            !recipe.provider.trim().is_empty() && !recipe.model.trim().is_empty()
        })
    }

    fn begin_generation_token(&mut self, node: &app::SymbolId) -> u64 {
        self.next_generation_token = self.next_generation_token.wrapping_add(1);
        let token = self.next_generation_token;
        self.generation_tokens.insert(node.clone(), token);
        token
    }

    fn generation_token_current(&self, node: &app::SymbolId, token: u64) -> bool {
        self.generation_tokens.get(node) == Some(&token)
    }

    fn begin_queue_save_token(&mut self, node: &app::SymbolId) -> u64 {
        self.next_generation_token = self.next_generation_token.wrapping_add(1);
        let token = self.next_generation_token;
        self.queue_save_tokens.insert(node.clone(), token);
        token
    }

    fn take_queue_save_token(&mut self, node: &app::SymbolId, token: u64) -> bool {
        if self.queue_save_tokens.get(node) == Some(&token) {
            self.queue_save_tokens.remove(node);
            true
        } else {
            false
        }
    }

    fn selected_generation_node_matches(&self, node: &app::SymbolId) -> bool {
        self.generation_node_id().as_ref() == Some(node)
    }

    fn pending_generation_recipe_save(
        &self,
        node: &app::SymbolId,
        cx: &App,
    ) -> Option<PendingGenerationRecipeSave> {
        let current = self.generation_recipe.clone()?;
        let snapshot = self.app_state.read(cx).semantic_snapshot().cloned()?;
        let node_key = self.generation_node_key(node, cx);
        let row = snapshot
            .core()
            .row_in_scope(node_key.scope(), node_key.id().as_str())?;
        let source = snapshot.text(row.file())?;
        let params = self.schema_params(cx);
        let mut next = current.with_params(params);
        if let Some(editor) = self.prompt_editor.as_ref() {
            next = next.with_prompt(editor.read(cx).source_text());
        }
        let edit = generation_recipe_edit(&current, &next);
        let expected = app::FileRevision::from_bytes(source.as_bytes());
        Some(PendingGenerationRecipeSave {
            node_key,
            edit,
            expected,
        })
    }

    fn generate_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving || self.generation_busy || self.generation_run_active(cx) {
            return;
        }
        let Some(node) = self.generation_node_id() else {
            return;
        };
        if self.queue_save_tokens.contains_key(&node) {
            return;
        }
        if !self.generation_recipe_configured() {
            self.generation_error = Some(
                t!("workspace.inspector.missing_default_model_title")
                    .into_owned()
                    .into(),
            );
            cx.notify();
            return;
        }
        let Some(save) = self.pending_generation_recipe_save(&node, cx) else {
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        let token = self.begin_generation_token(&node);
        self.generation_busy = true;
        self.saving = true;
        self.generation_error = None;
        self.app_state.update(cx, |state, cx| {
            state.begin_generation_start(node.clone(), cx);
        });
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            if let Some(edit) = save.edit
                && let Err(error) = handle
                    .update_semantic_generation_recipe(save.node_key, edit, save.expected)
                    .await
            {
                if let Err(report) = this.update_in(cx, |inspector, window, cx| {
                    if !inspector.generation_token_current(&node, token) {
                        return;
                    }
                    let message = generation_error_text(&error);
                    inspector.fail_single_generation(&node, message, false, window, cx);
                }) {
                    logging::warn!(reason = ?report, "generation save error update failed");
                }
                return;
            }
            if let Err(report) = this.update_in(cx, |inspector, window, cx| {
                if !inspector.generation_token_current(&node, token) {
                    return;
                }
                inspector.plan_single_node_generation(node.clone(), false, token, window, cx);
                cx.notify();
            }) {
                logging::warn!(reason = ?report, "generation plan start update failed");
            }
        })
        .detach();
    }

    fn queue_again_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving || self.generation_busy {
            return;
        }
        let Some(node) = self.generation_node_id() else {
            return;
        };
        if self.queue_save_tokens.contains_key(&node) {
            return;
        }
        if !self.generation_recipe_configured() {
            self.generation_error = Some(
                t!("workspace.inspector.missing_default_model_title")
                    .into_owned()
                    .into(),
            );
            cx.notify();
            return;
        }
        let Some(save) = self.pending_generation_recipe_save(&node, cx) else {
            return;
        };
        let Some(edit) = save.edit else {
            self.enqueue_generation_for_node(node, window, cx);
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        let token = self.begin_queue_save_token(&node);
        self.generation_busy = true;
        self.saving = true;
        self.generation_error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = handle
                .update_semantic_generation_recipe(save.node_key, edit, save.expected)
                .await;
            if let Err(report) = this.update_in(cx, |inspector, window, cx| {
                if !inspector.take_queue_save_token(&node, token) {
                    return;
                }
                if inspector.selected_generation_node_matches(&node) {
                    inspector.generation_busy = false;
                    inspector.saving = false;
                }
                match result {
                    Ok(_) => {
                        inspector.enqueue_generation_for_node(node.clone(), window, cx);
                    }
                    Err(error) => {
                        let message = generation_error_text(&error);
                        if inspector.selected_generation_node_matches(&node) {
                            inspector.generation_error = Some(message.clone());
                        }
                        Toast::error(message).push(window, cx);
                        inspector.resume_queued_generation(node.clone(), window, cx);
                        window.refresh();
                        cx.notify();
                    }
                }
                cx.notify();
            }) {
                logging::warn!(reason = ?report, "queued generation save update failed");
            }
        })
        .detach();
    }

    fn enqueue_generation_for_node(
        &mut self,
        node: app::SymbolId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.app_state.update(cx, |state, cx| {
            state.enqueue_generation(node.clone(), cx);
        });
        if !self.app_state.read(cx).node_is_generating(&node) {
            self.resume_queued_generation(node, window, cx);
        }
        cx.notify();
    }

    fn plan_single_node_generation(
        &mut self,
        node: app::SymbolId,
        queued: bool,
        token: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let handle = self.app_state.read(cx).handle().clone();
        let node_key = self.generation_node_key(&node, cx);
        cx.spawn_in(window, async move |this, cx| {
            let quote = crate::state::runtime::run_task(handle.plan_semantic_node(node_key.clone()))
                .await
                .unwrap_or_else(|_| Err(crate::state::runtime::runtime_unavailable()));
            let quote = match quote {
                Ok(quote) => quote,
                Err(error) => {
                    if let Err(report) = this.update_in(cx, |inspector, window, cx| {
                        if !inspector.generation_token_current(&node, token) {
                            return;
                        }
                        let message = generation_error_text(&error);
                        inspector.fail_single_generation(&node, message, false, window, cx);
                    }) {
                        logging::warn!(reason = ?report, "generation plan error update failed");
                    }
                    return;
                }
            };
            if let Some(message) = plan_blocking_error(&quote) {
                if let Err(report) = this.update_in(cx, |inspector, window, cx| {
                    if !inspector.generation_token_current(&node, token) {
                        return;
                    }
                    inspector.fail_single_generation(&node, message, true, window, cx);
                }) {
                    logging::warn!(reason = ?report, "generation blocked update failed");
                }
                return;
            }
            let scheduled = quote
                .layers()
                .iter()
                .flatten()
                .any(|key| key.id() == &node);
            if !scheduled {
                if let Err(report) = this.update_in(cx, |inspector, window, cx| {
                    if !inspector.generation_token_current(&node, token) {
                        return;
                    }
                    let message: SharedString = t!("workspace.inspector.generation.locked")
                        .into_owned()
                        .into();
                    inspector.fail_single_generation(&node, message, false, window, cx);
                }) {
                    logging::warn!(reason = ?report, "generation locked update failed");
                }
                return;
            }
            if let Err(report) = this.update_in(cx, |inspector, window, cx| {
                if !inspector.generation_token_current(&node, token) {
                    return;
                }
                if queued {
                    inspector.start_queued_single_generation(
                        node.clone(),
                        quote,
                        token,
                        window,
                        cx,
                    );
                } else {
                    inspector.start_single_generation(node.clone(), quote, token, window, cx);
                }
                cx.notify();
            }) {
                logging::warn!(reason = ?report, "generation start update failed");
            }
        })
        .detach();
    }

    fn start_single_generation(
        &mut self,
        node: app::SymbolId,
        quote: app::RunQuote,
        token: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selected_generation_node_matches(&node) {
            self.generation_busy = true;
            self.saving = false;
            self.generation_error = None;
        }
        self.app_state.update(cx, |state, cx| {
            state.begin_generation_start(node.clone(), cx);
        });
        cx.notify();
        self.run_single_node_generation(node, quote, token, window, cx);
    }

    fn start_queued_single_generation(
        &mut self,
        node: app::SymbolId,
        quote: app::RunQuote,
        token: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selected_generation_node_matches(&node) {
            self.generation_error = None;
        }
        self.app_state.update(cx, |state, cx| {
            state.begin_generation_start(node.clone(), cx);
        });
        cx.notify();
        self.run_single_node_generation(node, quote, token, window, cx);
    }

    fn run_single_node_generation(
        &mut self,
        node: app::SymbolId,
        quote: app::RunQuote,
        token: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn_in(window, async move |this, cx| {
            let task = match handle.run_semantic_plan(quote, app::CascadeMode::Single) {
                Ok(task) => task,
                Err(error) => {
                    if let Err(report) = this.update_in(cx, |inspector, window, cx| {
                        if !inspector.generation_token_current(&node, token) {
                            return;
                        }
                        let message = generation_error_text(&error);
                        inspector.fail_single_generation(&node, message, false, window, cx);
                    }) {
                        logging::warn!(
                            reason = ?report,
                            "generation start error update failed"
                        );
                    }
                    return;
                }
            };
            let task_id = task.id().clone();
            if let Err(report) = this.update_in(cx, |inspector, _window, cx| {
                if !inspector.generation_token_current(&node, token) {
                    let handle = inspector.app_state.read(cx).handle().clone();
                    if let Err(error) = handle.cancel(&task_id) {
                        logging::warn!(
                            reason = ?error,
                            "cancelled generation task could not be cancelled"
                        );
                    }
                    cx.notify();
                    return;
                }
                if inspector.selected_generation_node_matches(&node)
                    && !inspector.queue_save_tokens.contains_key(&node)
                {
                    inspector.generation_busy = false;
                    inspector.saving = false;
                }
                inspector.app_state.update(cx, |state, cx| {
                    state.register_generation_task(node.clone(), task_id.clone(), cx);
                });
                cx.notify();
            }) {
                logging::warn!(reason = ?report, "generation running update failed");
            }
            let result = crate::state::runtime::run_task(Ok(task))
                .await
                .unwrap_or_else(|_| Err(crate::state::runtime::runtime_unavailable()));
            if let Err(report) = this.update_in(cx, |inspector, window, cx| {
                inspector.complete_single_generation(node, task_id, token, result, window, cx);
            }) {
                logging::warn!(reason = ?report, "generation result update failed");
            }
        })
        .detach();
    }

    fn complete_single_generation(
        &mut self,
        node: app::SymbolId,
        task_id: app::TaskId,
        token: u64,
        result: Result<app::RunSummary, app::AppError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.app_state.update(cx, |state, cx| {
            state.clear_generation_task(&node, &task_id, cx);
        });
        if !self.generation_token_current(&node, token) {
            self.resume_queued_generation(node, window, cx);
            window.refresh();
            cx.notify();
            return;
        }
        self.generation_tokens.remove(&node);
        let selected = self.selected_generation_node_matches(&node);
        if selected && !self.queue_save_tokens.contains_key(&node) {
            self.generation_busy = false;
            self.saving = false;
        }
        match &result {
            Ok(summary) => {
                if selected {
                    self.sync_from_snapshot(window, cx);
                    match generation_summary_error(summary, &node) {
                        Some(message) => {
                            self.generation_error = Some(message.clone());
                            Toast::error(message).push(window, cx);
                        }
                        None => self.generation_error = None,
                    }
                } else if let Some(message) = generation_summary_error(summary, &node) {
                    Toast::error(message).push(window, cx);
                }
            }
            Err(error) if error.code().as_str() == "app.cancelled" => {
                if selected {
                    self.generation_error = None;
                }
            }
            Err(error) => {
                let message = generation_error_text(error);
                if selected {
                    self.generation_error = Some(message.clone());
                }
                Toast::error(message).push(window, cx);
            }
        }
        if !self.queue_save_tokens.contains_key(&node) {
            self.resume_queued_generation(node, window, cx);
        }
        window.refresh();
        cx.notify();
    }

    fn fail_single_generation(
        &mut self,
        node: &app::SymbolId,
        message: SharedString,
        sync_snapshot: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.generation_tokens.remove(node);
        self.queue_save_tokens.remove(node);
        let selected = self.selected_generation_node_matches(node);
        self.app_state.update(cx, |state, cx| {
            state.end_generation_start(node, cx);
            state.clear_queued_generations(node, cx);
        });
        if selected {
            self.generation_busy = false;
            self.saving = false;
            if sync_snapshot {
                self.sync_from_snapshot(window, cx);
            }
            self.generation_error = Some(message.clone());
        }
        Toast::error(message).push(window, cx);
        window.refresh();
        cx.notify();
    }

    fn resume_queued_generation(
        &mut self,
        node: app::SymbolId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.generation_tokens.contains_key(&node)
            || self.app_state.read(cx).node_is_generating(&node)
        {
            return;
        }
        let queued = self.app_state.update(cx, |state, cx| {
            state.take_queued_generation(&node, cx)
        });
        if !queued {
            return;
        }
        let token = self.begin_generation_token(&node);
        self.app_state.update(cx, |state, cx| {
            state.begin_generation_start(node.clone(), cx);
        });
        self.plan_single_node_generation(node, true, token, window, cx);
    }

    fn refresh_generation_references(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.prompt_editor.clone() else {
            return;
        };
        let snapshot = self.app_state.read(cx).semantic_snapshot().cloned();
        let Some(snapshot) = snapshot else {
            return;
        };
        let project_id = self
            .app_state
            .read(cx)
            .project()
            .and_then(|project| project.project_id().map(str::to_owned));
        let sources = reference_addresses(editor.read(cx).source_text());
        let scope = self.generation_node_scope(cx);
        let canvas = match &scope {
            app::SymbolScope::Canvas(canvas) => self
                .current_canvas
                .as_deref()
                .filter(|document| document.id() == canvas.as_str()),
            _ => None,
        };
        let catalog = reference_catalog_in_scope(snapshot.core(), &scope, &sources, canvas);
        editor.update(cx, |editor, cx| {
            editor.set_reference_project(project_id);
            editor.set_references(catalog, cx);
        });
    }

    fn generation_node_id(&self) -> Option<app::SymbolId> {
        self.generation_node
            .as_deref()
            .and_then(|node| app::SymbolId::parse(node).ok())
    }

    fn generation_node_key(&self, node: &app::SymbolId, cx: &App) -> app::NodeKey {
        if let Some(state) = self.scratch_generation.as_ref()
            && state.node_key.id() == node
        {
            return state.node_key.clone();
        }
        if let Some(row) = self.selected_row(cx)
            && row.root() == node
            && row.category() == app::SymbolCategory::GenerationNode
        {
            return app::NodeKey::new(row.scope().clone(), node.clone());
        }
        self.app_state.read(cx).node_key(node)
    }

    fn generation_recipe_dirty(&self, cx: &App) -> bool {
        let Some(recipe) = self.generation_recipe.as_ref() else {
            return false;
        };
        let mut next = recipe.clone().with_params(self.schema_params(cx));
        if let Some(editor) = self.prompt_editor.as_ref() {
            next = next.with_prompt(editor.read(cx).source_text());
        }
        next != *recipe
    }

    fn apply_generation_edits(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving || self.generation_busy {
            return;
        }
        let Some(recipe) = self.generation_recipe.clone() else {
            return;
        };
        let params = self.schema_params(cx);
        let mut next = recipe.with_params(params);
        if let Some(editor) = self.prompt_editor.as_ref() {
            next = next.with_prompt(editor.read(cx).source_text());
        }
        if next == recipe {
            return;
        }
        self.prompt_mention.clear();
        if self.is_title_card_recipe() {
            self.title_card_refresh_token = self.title_card_refresh_token.wrapping_add(1);
            self.title_card_refresh_timer = None;
        }
        self.commit_generation_recipe(next, window, cx);
    }

    fn fix_incompatible_params(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(recipe) = self.generation_recipe.clone() else {
            return;
        };
        if self.incompatible_params.is_empty() {
            return;
        }
        if let Some(schema) = self.generation_schema.clone() {
            for field in schema.parameters() {
                if !self.incompatible_params.contains(field.key()) {
                    continue;
                }
                let Some(input) = self.generation_param_inputs.get(field.key()).cloned() else {
                    continue;
                };
                let value = field.default_value().unwrap_or_default().to_owned();
                input.update(cx, |input, cx| {
                    input.set_value(value, window, cx);
                });
            }
            let raw = self.params_input.read(cx).value().to_string();
            let unknown = unknown_parameter_entries(&schema, &raw)
                .into_iter()
                .filter(|(name, _)| !self.incompatible_params.contains(name))
                .collect::<Vec<_>>();
            let mut params = schema_parameter_entries(&schema, &self.generation_param_inputs, cx);
            params.extend(unknown);
            let text = format_parameter_entries(&params);
            self.params_input.update(cx, |input, cx| {
                input.set_value(text.clone(), window, cx);
            });
            self.incompatible_params =
                incompatible_parameter_names(&schema, &self.generation_param_inputs, &text, cx);
            self.commit_generation_recipe(recipe.with_params(params), window, cx);
            return;
        }
        let raw = self.params_input.read(cx).value().to_string();
        let params = parse_parameter_lines(&raw)
            .into_iter()
            .filter(|(name, _)| !self.incompatible_params.contains(name))
            .collect::<Vec<_>>();
        let text = format_parameter_entries(&params);
        self.params_input.update(cx, |input, cx| {
            input.set_value(text.clone(), window, cx);
        });
        self.incompatible_params.clear();
        self.commit_generation_recipe(recipe.with_params(params), window, cx);
    }

    fn commit_generation_recipe(
        &mut self,
        recipe: GenerationRecipe,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_generation_recipe_with_notice(recipe, None, window, cx);
    }

    fn commit_generation_recipe_with_notice(
        &mut self,
        recipe: GenerationRecipe,
        notice: Option<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(node) = self.generation_node_id() else {
            return;
        };
        let Some(current) = self.generation_recipe.clone() else {
            return;
        };
        let snapshot = self.app_state.read(cx).semantic_snapshot().cloned();
        let Some(snapshot) = snapshot else {
            self.generation_error = Some(
                t!("workspace.inspector.generation.project_unavailable")
                    .into_owned()
                    .into(),
            );
            cx.notify();
            return;
        };
        let node_key = self.generation_node_key(&node, cx);
        let Some(row) = snapshot
            .core()
            .row_in_scope(node_key.scope(), node_key.id().as_str())
        else {
            return;
        };
        let Some(source) = snapshot.text(row.file()) else {
            return;
        };
        let Some(edit) = generation_recipe_edit(&current, &recipe) else {
            return;
        };
        let title_card = local_title_card_model(recipe.provider(), recipe.model());
        if title_card {
            self.title_card_preview_after_save = true;
        }
        let expected = app::FileRevision::from_bytes(source.as_bytes());
        let handle = self.app_state.read(cx).handle().clone();
        self.generation_busy = true;
        self.generation_error = None;
        self.saving = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = handle
                .update_semantic_generation_recipe(node_key, edit, expected)
                .await;
            if let Err(error) = this.update_in(cx, |inspector, window, cx| {
                inspector.generation_busy = false;
                inspector.saving = false;
                match result {
                    Ok(_) => {
                        inspector.sync_from_snapshot(window, cx);
                        inspector.refresh_preview_if_needed(window, cx);
                        if let Some(notice) = notice {
                            Toast::info(notice).push(window, cx);
                        }
                    }
                    Err(error) => {
                        if title_card {
                            inspector.title_card_preview_after_save = false;
                        }
                        inspector.generation_error = Some(generation_error_text(&error));
                        inspector.sync_generation_fields(window, cx);
                    }
                }
                window.refresh();
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "generation recipe update failed");
            }
        })
        .detach();
    }

    pub fn toggle_preview_generation(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.generation_preview_expanded {
            self.generation_preview_expanded = false;
            cx.notify();
        } else {
            self.generation_preview_expanded = true;
            self.preview_generation(window, cx);
        }
    }

    fn refresh_preview_if_needed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.request_preview_generation(true, window, cx);
    }

    fn refresh_live_preview_if_expanded(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.generation_preview.is_some() && self.generation_preview_expanded {
            self.preview_timer = None;
            self.refresh_preview_if_needed(window, cx);
        }
    }

    fn preview_generation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.request_preview_generation(false, window, cx);
    }

    fn request_preview_generation(
        &mut self,
        auto: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(node_address) = self.generation_node.clone() else {
            return;
        };
        let Ok(node) = app::SymbolId::parse(&node_address) else {
            return;
        };
        let node_key = self.generation_node_key(&node, cx);
        let project_id = self
            .app_state
            .read(cx)
            .project()
            .and_then(|project| project.project_id().map(str::to_owned));
        let handle = self.app_state.read(cx).handle().clone();
        let snapshot = self.app_state.read(cx).semantic_snapshot().cloned();
        let live_prompt = self
            .prompt_editor
            .as_ref()
            .map(|editor| editor.read(cx).source_text().to_owned());
        let saved_prompt = self
            .generation_recipe
            .as_ref()
            .map(|recipe| recipe.prompt.clone());
        let prompt_override = live_prompt
            .filter(|prompt| saved_prompt.as_deref() != Some(prompt.as_str()));
        let canvas_media = self.canvas_media.clone();
        let had_preview = self.generation_preview.is_some();
        self.generation_preview_load = self.generation_preview_load.wrapping_add(1);
        let load = self.generation_preview_load;
        if !auto {
            self.generation_preview_expanded = true;
            self.generation_preview = Some(GenerationPreview::Pending(0));
        } else if had_preview {
            self.generation_preview = Some(GenerationPreview::Pending(0));
        }
        self.generation_error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let start = match prompt_override {
                Some(prompt) => {
                    handle.preview_compilation_for_prompt(node_key.clone(), prompt)
                }
                None => handle.preview_compilation(node_key.clone()),
            };
            let receiver = crate::state::runtime::run_task(start);
            let result = receiver
                .await
                .unwrap_or_else(|_| Err(crate::state::runtime::runtime_unavailable()));
            if let Err(error) = this.update_in(cx, |inspector, window, cx| {
                let same_node = inspector.generation_node.as_deref() == Some(node_address.as_str());
                let same_project = inspector
                    .app_state
                    .read(cx)
                    .project()
                    .and_then(|project| project.project_id().map(str::to_owned))
                    == project_id;
                if inspector.generation_preview_load != load || !same_node || !same_project {
                    return;
                }
                let show = had_preview || !auto;
                match result {
                    Ok(app::CompileResult::Pending(requests)) => {
                        inspector.incompatible_params.clear();
                        inspector.generation_preview = show
                            .then(|| GenerationPreview::Pending(requests.len()));
                    }
                    Ok(app::CompileResult::Invalid(diagnostics)) => {
                        inspector.apply_generation_diagnostics(&diagnostics);
                        inspector.generation_preview =
                            Some(GenerationPreview::Invalid(diagnostics));
                        inspector.generation_preview_expanded = true;
                    }
                    Ok(app::CompileResult::Ready(plan)) => {
                        inspector.incompatible_params.clear();
                        if !show {
                            inspector.generation_preview = None;
                        } else {
                            let compiled = app::compiled_prompt(&plan);
                            inspector.generation_preview = Some(GenerationPreview::Ready {
                                fingerprint: plan.fingerprint().to_owned(),
                                content_bound: plan.content_bound(),
                                prompt_text: compiled.text().to_owned(),
                                slots: plan
                                    .slots()
                                    .iter()
                                    .enumerate()
                                    .map(|(index, slot)| {
                                        let role = slot.role().as_str().to_owned();
                                        let transform = preview_slot_transform_badge(slot);
                                        match slot.source().pending_upstream() {
                                            Some((node, display_name)) => GenerationPreviewSlot {
                                                role,
                                                source: display_name.to_owned(),
                                                pending: true,
                                                upstream_reference: Some(format!(
                                                    "@{{{}}}",
                                                    node.as_str()
                                                )),
                                                transform,
                                                thumbnail_path: None,
                                                jump_source: Some(format!(
                                                    "@{{{}}}",
                                                    node.as_str()
                                                )),
                                                index,
                                            },
                                            None => {
                                                let (source, jump_source, thumbnail_path) =
                                                    preview_slot_source_details(
                                                        slot.source(),
                                                        snapshot.as_deref(),
                                                        &canvas_media,
                                                    );
                                                GenerationPreviewSlot {
                                                    role,
                                                    source,
                                                    pending: false,
                                                    upstream_reference: None,
                                                    transform,
                                                    thumbnail_path,
                                                    jump_source,
                                                    index,
                                                }
                                            }
                                        }
                                    })
                                    .collect(),
                                diagnostics: plan.diagnostics().to_vec(),
                            });
                        }
                    }
                    Err(error) => {
                        inspector.generation_preview = None;
                        inspector.generation_preview_expanded = false;
                        inspector.generation_error = Some(generation_error_text(&error));
                    }
                    Ok(_) => {
                        inspector.generation_preview = None;
                        inspector.generation_preview_expanded = false;
                    }
                }
                window.refresh();
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "generation preview update failed");
            }
        })
        .detach();
    }

    fn apply_generation_diagnostics(&mut self, diagnostics: &[app::Diagnostic]) {
        self.incompatible_params.clear();
        for diagnostic in diagnostics {
            if let Some(field) = diagnostic.field()
                && self
                    .generation_recipe
                    .as_ref()
                    .is_some_and(|recipe| recipe.params.iter().any(|(name, _)| name == field))
            {
                self.incompatible_params.insert(field.to_owned());
            }
        }
    }

    fn generation_node_scope(&self, cx: &App) -> app::SymbolScope {
        let selected = self.selected_scope(cx);
        if !selected.is_global() {
            return selected;
        }
        self.generation_node_id()
            .map(|node| self.generation_node_key(&node, cx).scope().clone())
            .unwrap_or(app::SymbolScope::Global)
    }

    fn refresh_prompt_mention(&mut self, cx: &mut Context<Self>) {
        if self.is_title_card_recipe() {
            self.prompt_mention.clear();
            return;
        }
        let Some(editor) = self.prompt_editor.clone() else {
            self.prompt_mention.clear();
            return;
        };
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned() else {
            self.prompt_mention.clear();
            return;
        };
        let Some(caret) = editor.read(cx).caret_source() else {
            self.prompt_mention.clear();
            return;
        };
        if caret.in_code() {
            self.prompt_mention.clear();
            return;
        }
        let recency = recent_mentions(snapshot.project_id());
        let scope = self.generation_node_scope(cx);
        let result = completion_with_recency_in_scope(
            snapshot.core(),
            &scope,
            caret.text(),
            caret.offset(),
            &recency,
        );
        let context = completion_context(caret.text(), caret.offset());
        let candidates = if self.generation_kind == Some(GenerationKind::Text) {
            result.candidates().to_vec()
        } else {
            without_document_references(result.candidates().to_vec())
        };
        let mut candidates = with_description_only(snapshot.core(), candidates);
        if let Some(context) = context.as_ref()
            && !context.body().contains('/')
            && !context.body().contains('#')
        {
            let canvas = match &scope {
                app::SymbolScope::Canvas(canvas) => self
                    .current_canvas
                    .as_deref()
                    .filter(|document| document.id() == canvas.as_str()),
                _ => None,
            };
            let canvas_images = canvas_image_candidates(canvas, context.body());
            if !canvas_images.is_empty() {
                let mut combined = canvas_images;
                combined.extend(candidates);
                candidates = combined;
            }
        }
        if candidates.is_empty() {
            self.prompt_mention.clear();
        } else {
            let range = context
                .as_ref()
                .map(|context| context.range().clone())
                .unwrap_or_else(|| result.range().clone());
            self.prompt_mention.refresh_with_navigation(
                candidates,
                range,
                result.breadcrumb().cloned(),
                result.step_back(),
                result.can_step_back_on_left(),
            );
        }
    }

    fn apply_prompt_mention(
        &mut self,
        acceptance: MentionAcceptance,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.prompt_editor.clone() else {
            return;
        };
        if let Some(address) = acceptance.address()
            && let Some(project_id) = self
                .app_state
                .read(cx)
                .semantic_snapshot()
                .map(|snapshot| snapshot.project_id().to_owned())
        {
            record_recent_mention(&project_id, address);
        }
        if let Err(error) = apply_mention(&editor, &acceptance, window, cx) {
            logging::warn!(reason = ?error, "generation reference insertion refused");
        }
        self.refresh_generation_references(cx);
        self.refresh_prompt_mention(cx);
        self.refresh_live_preview_if_expanded(window, cx);
        cx.notify();
    }

    fn open_reference_details(
        &mut self,
        editor: &Entity<RichTextEditor>,
        source: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if editor.read(cx).is_composing() {
            return;
        }
        let Some(anchor) = editor.update(cx, |editor, cx| editor.track_reference(&source, cx))
        else {
            return;
        };
        let scope = self.selected_scope(cx);
        self.reference_details.update(cx, |details, cx| {
            details.set_scope(scope, cx);
            details.open(source, ReferenceAnchor::tracking(anchor), window, cx);
        });
    }

    fn jump_from_chip(
        &mut self,
        editor: &Entity<RichTextEditor>,
        source: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if editor.read(cx).is_composing() {
            return;
        }
        let scope = self.selected_scope(cx);
        let resolution = self
            .app_state
            .read(cx)
            .semantic_snapshot()
            .map(|snapshot| snapshot.resolve_reference_in_scope(&scope, &source));
        if resolution.as_ref().is_some_and(|result| result.is_ok()) {
            self.jump_from_details(source, window, cx);
            return;
        }
        self.open_reference_details(editor, source, window, cx);
    }

    fn edit_reference(
        &mut self,
        source: String,
        replacement: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.prompt_editor.clone() else {
            return;
        };
        match apply_reference_edit(&editor, &source, &replacement, window, cx) {
            Ok(true) => {}
            Ok(false) => return,
            Err(error) => {
                logging::warn!(reason = ?error, "generation reference edit refused");
                return;
            }
        }
        self.refresh_generation_references(cx);
        self.refresh_live_preview_if_expanded(window, cx);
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
        if self
            .prompt_editor
            .as_ref()
            .is_some_and(|editor| editor.read(cx).is_composing())
        {
            return;
        }
        self.apply_generation_edits(window, cx);
        self.close_reference_details(cx);
        self.restore_reference_focus(source.clone(), window, cx);
        let scope = self.selected_scope(cx);
        cx.emit(SemanticInspectorEvent::JumpToReference { source, scope });
    }

    fn restore_reference_focus(
        &mut self,
        source: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.prompt_editor.clone() else {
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
        let Some(editor) = self.prompt_editor.clone() else {
            return;
        };
        editor.update(cx, |editor, cx| {
            if !editor.focus_reference_without_reveal(&source, window, cx) {
                editor.focus(window, cx);
            }
        });
    }

    fn clear_tracked_reference(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.prompt_editor.clone() else {
            return;
        };
        editor.update(cx, |editor, cx| editor.clear_tracked_reference(cx));
    }

    fn close_reference_details(&mut self, cx: &mut Context<Self>) {
        self.clear_tracked_reference(cx);
        self.reference_details
            .update(cx, |details, cx| details.close(cx));
    }

    fn handle_prompt_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self
            .prompt_editor
            .as_ref()
            .is_some_and(|editor| editor.read(cx).is_composing())
        {
            return false;
        }
        let key = event.keystroke.key.as_str();
        let shift = event.keystroke.modifiers.shift;
        let command = if cfg!(target_os = "macos") {
            event.keystroke.modifiers.platform
        } else {
            event.keystroke.modifiers.control
        };
        let diff_focused = self.proposal_diff_visible
            && self.proposal_diff_editor.as_ref().is_some_and(|editor| {
                editor.read(cx).focus_handle(cx).is_focused(window)
            });
        if diff_focused && key == "escape" {
            self.close_prompt_help(Some(window), cx);
            return true;
        }
        if diff_focused && command && key == "enter" && !shift {
            if let Some(bar) = self.prompt_help_bar.clone() {
                bar.update(cx, |bar, cx| bar.accept(window, cx));
            }
            return true;
        }
        if self.prompt_mention.is_active() {
            if key == "up" {
                self.prompt_mention.move_up();
                cx.notify();
                return true;
            }
            if key == "down" {
                self.prompt_mention.move_down();
                cx.notify();
                return true;
            }
            if key == "pageup" {
                self.prompt_mention
                    .move_page_up(mention_page_size(window, cx));
                cx.notify();
                return true;
            }
            if key == "pagedown" {
                self.prompt_mention
                    .move_page_down(mention_page_size(window, cx));
                cx.notify();
                return true;
            }
            if key == "home" {
                self.prompt_mention.move_to_first();
                cx.notify();
                return true;
            }
            if key == "end" {
                self.prompt_mention.move_to_last();
                cx.notify();
                return true;
            }
            if key == "enter" || key == "tab" {
                if let Some(acceptance) = self.prompt_mention.acceptance() {
                    self.apply_prompt_mention(acceptance, window, cx);
                }
                return true;
            }
            if key == "escape" {
                if let Some(acceptance) = self.prompt_mention.escape_restore() {
                    self.apply_prompt_mention(acceptance, window, cx);
                }
                self.prompt_mention.clear();
                cx.notify();
                return true;
            }
            if key == "right" {
                if let Some(acceptance) = self.prompt_mention.refinement('/') {
                    self.apply_prompt_mention(acceptance, window, cx);
                    return true;
                }
                return false;
            }
            if key == "left" {
                if self.prompt_mention.can_step_back_on_left()
                    && let Some(acceptance) = self.prompt_mention.step_back()
                {
                    self.apply_prompt_mention(acceptance, window, cx);
                    return true;
                }
                return false;
            }
            if let Some(marker) = mention_refinement_marker(key, shift) {
                if let Some(acceptance) = self.prompt_mention.refinement(marker) {
                    self.apply_prompt_mention(acceptance, window, cx);
                }
                return true;
            }
        } else if let Some(marker) = mention_refinement_marker(key, shift) {
            let caret = self
                .prompt_editor
                .as_ref()
                .and_then(|editor| editor.read(cx).caret_source());
            let snapshot = self.app_state.read(cx).semantic_snapshot().cloned();
            if let (Some(caret), Some(snapshot)) = (caret, snapshot)
                && !caret.in_code()
                && let Some(reopened) = reopen_closed_chip_for_refinement_in_scope(
                    snapshot.core(),
                    &self.generation_node_scope(cx),
                    caret.text(),
                    caret.offset(),
                    marker,
                )
            {
                self.prompt_mention.set_reopen_restore(
                    reopened.restore_start(),
                    reopened.restore_text().to_owned(),
                );
                let acceptance = reopened.acceptance().clone();
                self.apply_prompt_mention(acceptance, window, cx);
                return true;
            }
        }
        if command && key == "enter" && !event.keystroke.modifiers.shift {
            self.apply_generation_edits(window, cx);
            return true;
        }
        false
    }
}

fn generation_output_key(row: &app::SymbolRow) -> &'static str {
    match row.generation_kind() {
        Some(GenerationKind::Text) => "canvas.semantic.generation.text",
        Some(GenerationKind::Image) => "canvas.semantic.generation.image",
        Some(GenerationKind::Video) => "canvas.semantic.generation.video",
        Some(GenerationKind::Audio) => "canvas.semantic.generation.audio",
        Some(_) | None => "canvas.semantic.generation.text",
    }
}

fn generation_error_text(error: &app::AppError) -> SharedString {
    let code = error.code().as_str();
    if code.starts_with("project_model.") {
        SharedString::from(format_diagnostic_error(error))
    } else {
        SharedString::from(crate::i18n::localize_error(error).message)
    }
}

fn generation_summary_error(
    summary: &app::RunSummary,
    node: &SymbolId,
) -> Option<SharedString> {
    let outcome = summary
        .outcomes()
        .iter()
        .find(|outcome| outcome.node().id() == node)
        .or_else(|| {
            summary.outcomes().iter().find(|outcome| {
                !matches!(
                    outcome.disposition(),
                    app::RunDisposition::Ready
                        | app::RunDisposition::Adopted
                        | app::RunDisposition::Locked
                )
            })
        })?;
    generation_outcome_error(outcome.disposition(), outcome.diagnostics())
}

fn generation_outcome_error(
    disposition: app::RunDisposition,
    diagnostics: &[app::Diagnostic],
) -> Option<SharedString> {
    match disposition {
        app::RunDisposition::Failed => Some(
            outcome_reason(disposition, diagnostics)
                .unwrap_or_else(|| t!("node.run_bar.outcome.failed").into_owned().into()),
        ),
        app::RunDisposition::ResultUnknown => Some(
            outcome_reason(disposition, diagnostics)
                .unwrap_or_else(|| t!("node.run_bar.outcome.unknown").into_owned().into()),
        ),
        app::RunDisposition::Blocked => Some(
            outcome_reason(disposition, diagnostics)
                .unwrap_or_else(|| t!("node.run_bar.outcome.blocked_reason").into_owned().into()),
        ),
        app::RunDisposition::Ready
        | app::RunDisposition::Adopted
        | app::RunDisposition::Locked
        | app::RunDisposition::Cancelled => None,
        _ => None,
    }
}

fn plan_blocking_error(quote: &app::RunQuote) -> Option<SharedString> {
    let messages = quote
        .entries()
        .iter()
        .filter(|entry| !matches!(entry.quote(), app::RunQuoteState::PendingUpstream))
        .flat_map(|entry| entry.diagnostics())
        .filter(|diagnostic| diagnostic.has_error())
        .map(format_diagnostic)
        .filter(|message| !message.is_empty())
        .collect::<Vec<_>>();
    (!messages.is_empty()).then(|| SharedString::from(messages.join(" · ")))
}

fn localized_list_separator() -> &'static str {
    if rust_i18n::locale().starts_with("zh") {
        "、"
    } else {
        ", "
    }
}

fn format_parameter_bound(value: f64, integer: bool) -> String {
    if integer || value.fract() == 0.0 {
        crate::format::integer(value.round() as i64)
    } else {
        value.to_string()
    }
}

fn parameter_expected_text(field: &app::SemanticModelParameter) -> Option<String> {
    if !field.allowed_values().is_empty() {
        return Some(field.allowed_values().join(localized_list_separator()));
    }
    let minimum = field.minimum();
    let maximum = field.maximum();
    if minimum.is_some() || maximum.is_some() {
        let integer = field.value_type() == app::SemanticModelParameterType::Integer;
        return match (minimum, maximum) {
            (Some(minimum), Some(maximum)) => Some(format!(
                "{}–{}",
                format_parameter_bound(minimum, integer),
                format_parameter_bound(maximum, integer)
            )),
            (Some(minimum), None) => Some(format!(
                "≥{}",
                format_parameter_bound(minimum, integer)
            )),
            (None, Some(maximum)) => Some(format!(
                "≤{}",
                format_parameter_bound(maximum, integer)
            )),
            (None, None) => None,
        };
    }
    if field.value_type() == app::SemanticModelParameterType::Boolean {
        return Some(["true", "false"].join(localized_list_separator()));
    }
    field.maximum_characters().map(|maximum| {
        t!(
            "workspace.inspector.generation.max_characters",
            count = crate::format::integer(maximum as i64)
        )
        .into_owned()
    })
}

fn parameter_display_label(label: Option<&str>, key: &str) -> String {
    label
        .map(str::trim)
        .filter(|label| !label.is_empty())
        .map(str::to_owned)
        .or_else(|| crate::i18n::parameter_label(key))
        .unwrap_or_else(|| key.to_owned())
}

fn parameter_invalid_message(field: &app::SemanticModelParameter, value: &str) -> String {
    let value = value.trim();
    let label = parameter_display_label(field.label(), field.key());
    if value.is_empty() && field.required() {
        let diagnostic = Diagnostic::new(
            DiagnosticCode::new("providers.parameter_missing"),
            Severity::Error,
            0..0,
            String::new(),
        )
        .with_field(field.key())
        .with_label(label);
        return format_diagnostic(&diagnostic);
    }
    let mut diagnostic = Diagnostic::new(
        DiagnosticCode::new("providers.parameter_invalid"),
        Severity::Error,
        0..0,
        String::new(),
    )
    .with_field(field.key())
    .with_label(label)
    .with_value(value);
    if !field.allowed_values().is_empty() {
        diagnostic = diagnostic.with_allowed_values(field.allowed_values().to_vec());
    }
    if let Some(expected) = parameter_expected_text(field) {
        diagnostic = diagnostic.with_expected(expected);
    }
    format_diagnostic(&diagnostic)
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ParameterReset {
    Changed {
        parameter: String,
        old_value: String,
        new_value: String,
    },
    Removed {
        parameter: String,
        old_value: String,
    },
}

fn reset_parameters_for_schema(
    recipe: &GenerationRecipe,
    schema: &app::SemanticModelSchema,
) -> (GenerationRecipe, Vec<ParameterReset>) {
    let mut params = Vec::with_capacity(recipe.params().len());
    let mut changes = Vec::new();
    for (key, value) in recipe.params() {
        let Some(field) = schema
            .parameters()
            .iter()
            .find(|field| field.key() == key)
        else {
            params.push((key.clone(), value.clone()));
            continue;
        };
        if parameter_value_compatible(field, value) {
            params.push((key.clone(), value.clone()));
            continue;
        }
        if let Some(default) = field.default_value() {
            if default != value {
                params.push((key.clone(), default.to_owned()));
                changes.push(ParameterReset::Changed {
                    parameter: parameter_display_label(field.label(), field.key()),
                    old_value: value.clone(),
                    new_value: default.to_owned(),
                });
            } else {
                params.push((key.clone(), value.clone()));
            }
        } else {
            changes.push(ParameterReset::Removed {
                parameter: parameter_display_label(field.label(), field.key()),
                old_value: value.clone(),
            });
        }
    }
    (recipe.with_params(params), changes)
}

fn parameter_reset_notice(changes: &[ParameterReset]) -> Option<SharedString> {
    if changes.is_empty() {
        return None;
    }
    let changes = changes
        .iter()
        .map(|change| match change {
            ParameterReset::Changed {
                parameter,
                old_value,
                new_value,
            } => t!(
                "workspace.inspector.generation.params_reset_set",
                parameter = parameter.clone(),
                old = old_value.clone(),
                new = new_value.clone()
            )
            .into_owned(),
            ParameterReset::Removed {
                parameter,
                old_value,
            } => t!(
                "workspace.inspector.generation.params_reset_removed",
                parameter = parameter.clone(),
                old = old_value.clone()
            )
            .into_owned(),
        })
        .collect::<Vec<_>>()
        .join(" · ");
    Some(SharedString::from(
        t!("workspace.inspector.generation.params_reset", changes = changes).into_owned(),
    ))
}

fn diagnostic_reference(
    snapshot: &app::SemanticSnapshot,
    row: &app::SymbolRow,
    diagnostic: &app::Diagnostic,
) -> Option<String> {
    let start = diagnostic.range().start;
    let prompt_range = row.generation_prompt_range(start)?;
    let offset = start.checked_sub(prompt_range.start)?;
    let text = snapshot.text(row.file())?;
    let prompt = text.get(prompt_range.clone())?;
    let source = reference_at_offset(prompt, offset)?;
    snapshot
        .resolve_reference_in_scope(row.scope(), &source)
        .is_ok()
        .then_some(source)
}

fn pending_upstream_reference(
    slots: &[GenerationPreviewSlot],
    diagnostic: &app::Diagnostic,
) -> Option<String> {
    let code = diagnostic.code().as_str();
    if code != "upstream_output_pending" && code != "project_model.upstream_output_pending" {
        return None;
    }
    let field = diagnostic.field()?;
    let expected = diagnostic.expected();
    slots
        .iter()
        .filter(|slot| slot.pending && slot.source.as_str() == field)
        .find(|slot| match expected {
            Some(role) => slot.role.as_str() == role,
            None => true,
        })
        .and_then(|slot| slot.upstream_reference.clone())
}

impl SemanticInspector {
    fn generation_thumbnail_requests(
        &self,
        row: &app::SymbolRow,
        snapshot: &app::SemanticSnapshot,
        window: &Window,
        cx: &App,
    ) -> Vec<ThumbnailRequest> {
        let mut requests = Vec::new();
        if self.is_title_card_recipe()
            && let Some(request) = self.title_card_preview_request(window, cx)
        {
            requests.push(request);
        }
        for (index, binding) in generation_input_bindings(snapshot, row).iter().enumerate() {
            let Some(path) = input_primary_image_path(snapshot, row.scope(), binding.target())
            else {
                continue;
            };
            let label = input_target_display_name(
                &self.canvas_media,
                snapshot,
                row.scope(),
                binding.target(),
            );
            if let Some(request) = semantic_thumbnail_request(
                &format!(
                    "semantic-input-thumb-{}-{index}-{path}",
                    row.root().as_str()
                ),
                &label,
                &path,
                INPUT_THUMBNAIL_WIDTH,
                INPUT_THUMBNAIL_ASPECT,
                window,
            ) {
                requests.push(request);
            }
        }
        if let Some(GenerationPreview::Ready { slots, .. }) = self.generation_preview.as_ref() {
            for slot in slots {
                let Some(path) = slot.thumbnail_path.as_deref() else {
                    continue;
                };
                if let Some(request) = semantic_thumbnail_request(
                    &format!(
                        "semantic-preview-thumb-{}-{}-{path}",
                        row.root().as_str(),
                        slot.index
                    ),
                    &slot.source,
                    path,
                    INPUT_THUMBNAIL_WIDTH,
                    INPUT_THUMBNAIL_ASPECT,
                    window,
                ) {
                    requests.push(request);
                }
            }
        }
        if let Some(output) =
            generation_output_media(row, snapshot, self.generation_output_revision)
            && let Some(request) = generation_output_thumbnail_request(&output, window)
        {
            requests.push(request);
        }
        requests
    }

    fn local_thumbnail(
        &self,
        id: String,
        label: String,
        path: &str,
        width: f32,
        aspect: f32,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>();
        let request = semantic_thumbnail_request(&id, &label, path, width, aspect, window);
        let presentation = request.as_ref().map(|request| {
            semantic_thumbnail_presentation(request, &self.thumbnails, &self.extraction, cx)
        });
        let asset_type = image_asset_type(path);
        match app::WorkspacePath::parse(path) {
            Ok(workspace_path) => div()
                .w(px(width))
                .flex_shrink_0()
                .border_1()
                .border_color(theme.colors.border.subtle)
                .rounded(theme.style.radius.sm)
                .overflow_hidden()
                .child(
                    MediaFrame::new(
                        SharedString::from(id),
                        MediaSource::ProjectFile(workspace_path),
                    )
                    .asset_type(asset_type)
                    .fit(MediaFit::Cover)
                    .aspect(Some(aspect))
                    .when(asset_type == app::AssetType::Video, |frame| {
                        frame.show_state_copy(false)
                    })
                    .when_some(presentation, |frame, presentation| {
                        frame.presentation(presentation)
                    }),
                )
                .into_any_element(),
            Err(_) => placeholder_thumbnail(Concept::Image, width, aspect, cx),
        }
    }

    fn generation_input_row(
        &self,
        row: &app::SymbolRow,
        snapshot: &app::SemanticSnapshot,
        index: usize,
        binding: &app::InputBinding,
        role_label_override: Option<&str>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let enabled = !self.saving && !self.generation_busy;
        let role = binding.role().to_owned();
        let role_label = role_label_override
            .map(str::to_owned)
            .unwrap_or_else(|| input_role_label(&role));
        let target = binding.target().to_owned();
        let canonical = canonical_target(&target);
        let base = target_base_address(&target);
        let key = format!("{role}:{base}");
        let display_name =
            input_target_display_name(&self.canvas_media, snapshot, row.scope(), &target);
        let resolved = snapshot
            .resolve_reference_in_scope(row.scope(), &canonical)
            .ok();
        let image_path = input_primary_image_path(snapshot, row.scope(), &target);
        let video_target = binding_target_is_video(snapshot, row.scope(), &target);
        let pending = resolved.as_ref().is_none_or(|resolved| {
            resolved.media().is_none() && resolved.generation_kind().is_some()
        });
        let concept_icon = if pending {
            Concept::Generate
        } else {
            match resolved
                .as_ref()
                .and_then(|resolved| resolved.media())
                .map(|media| media.media_type())
            {
                Some(project_model::MediaType::Video) => Concept::Video,
                Some(project_model::MediaType::Audio) => Concept::Audio,
                Some(project_model::MediaType::Image) => Concept::Image,
                _ => Concept::Attachment,
            }
        };
        let thumbnail = match image_path.as_deref() {
            Some(path) => self.local_thumbnail(
                format!(
                    "semantic-input-thumb-{}-{index}-{path}",
                    row.root().as_str()
                ),
                display_name.clone(),
                path,
                INPUT_THUMBNAIL_WIDTH,
                INPUT_THUMBNAIL_ASPECT,
                window,
                cx,
            ),
            None => placeholder_thumbnail(
                concept_icon,
                INPUT_THUMBNAIL_WIDTH,
                INPUT_THUMBNAIL_ASPECT,
                cx,
            ),
        };
        let jump_source = format!("@{{{canonical}}}");
        let jump_scope = row.scope().clone();
        let jump = IconButton::new(
            SharedString::from(format!("generation-input-jump-{role}-{canonical}")),
            Icon::new(concept(Concept::Focus)),
            t!("doc.reference.jump"),
        )
        .disabled(self.saving)
        .with_size(Size::Small)
        .on_click(cx.listener(move |_inspector, _, _window, cx| {
            cx.emit(SemanticInspectorEvent::JumpToReference {
                source: jump_source.clone(),
                scope: jump_scope.clone(),
            });
        }));
        let remove = IconButton::new(
            SharedString::from(format!("generation-input-remove-{role}-{canonical}")),
            Icon::new(concept(Concept::Close)),
            t!("workspace.inspector.inputs.remove"),
        )
        .disabled(self.saving)
        .with_size(Size::Small)
        .on_click({
            let role = role.clone();
            let target = target.clone();
            cx.listener(move |inspector, _, window, cx| {
                inspector.remove_generation_input(role.clone(), target.clone(), window, cx);
            })
        });
        let header = h_flex()
            .w_full()
            .min_w_0()
            .items_center()
            .gap_2()
            .child(thumbnail)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(
                        h_flex()
                            .min_w_0()
                            .items_center()
                            .gap_1()
                            .child(
                                Tag::new()
                                    .outline()
                                    .with_size(Size::XSmall)
                                    .child(SharedString::from(role_label)),
                            )
                            .child(
                                typography(
                                    div().truncate(),
                                    TypographyRole::Metadata,
                                    Size::Small,
                                    cx,
                                )
                                .child(SharedString::from(display_name)),
                            ),
                    )
                    .child(
                        typography(
                            div().truncate(),
                            TypographyRole::Caption,
                            theme.style.default_size,
                            cx,
                        )
                            .text_color(theme.colors.text.muted)
                            .child(SharedString::from(canonical.clone())),
                    ),
            )
            .child(jump)
            .child(remove);
        let frame_selector = video_target.then(|| {
            let selector = app::Target::parse(&target)
                .ok()
                .and_then(|target| target.selector());
            let active = match selector {
                Some(SelectorValue::Last) => Some(FrameChoice::Last),
                Some(SelectorValue::First) => Some(FrameChoice::First),
                Some(SelectorValue::Time(_)) => Some(FrameChoice::Time),
                Some(SelectorValue::Frame(_)) => Some(FrameChoice::Frame),
                _ if role == "first-frame" => Some(FrameChoice::First),
                _ if role == "last-frame" => Some(FrameChoice::Last),
                _ => None,
            };
            let choices = [
                (FrameChoice::Last, "workspace.inspector.inputs.frame.last"),
                (FrameChoice::First, "workspace.inspector.inputs.frame.first"),
                (FrameChoice::Time, "workspace.inspector.inputs.frame.time"),
                (FrameChoice::Frame, "workspace.inspector.inputs.frame.frame"),
            ];
            let active_label = choices
                .iter()
                .copied()
                .find(|(choice, _)| active == Some(*choice))
                .map(|(_, label_key)| t!(label_key).into_owned())
                .unwrap_or_else(|| {
                    t!("workspace.inspector.inputs.frame.mode_label").into_owned()
                });
            let panel = cx.weak_entity();
            let role_for_menu = role.clone();
            let base_for_menu = base.clone();
            let target_for_menu = canonical.clone();
            let trigger = SelectTrigger::new(SharedString::from(format!(
                "generation-input-frame-{role}-{canonical}"
            )))
            .with_size(Size::Small)
            .disabled(!enabled)
            .label(SharedString::from(active_label))
            .dropdown_menu(move |menu, _, cx| {
                choices
                    .iter()
                    .copied()
                    .fold(menu, |menu, (choice, label_key)| {
                        let panel = panel.clone();
                        let role_for = role_for_menu.clone();
                        let base_for = base_for_menu.clone();
                        let target_for = target_for_menu.clone();
                        menu.item(
                            check_menu_item(t!(label_key), active == Some(choice), None, cx)
                                .on_click(move |_, window, cx| {
                                    if let Some(panel) = panel.upgrade() {
                                        panel.update(cx, |inspector, cx| {
                                            inspector.switch_input_frame(
                                                role_for.clone(),
                                                base_for.clone(),
                                                target_for.clone(),
                                                choice,
                                                window,
                                                cx,
                                            );
                                        });
                                    }
                                }),
                        )
                    })
            });
            let mut row = h_flex()
                .id(SharedString::from(format!(
                    "generation-input-frame-row-{role}-{canonical}"
                )))
                .test_support()
                .w_full()
                .min_w_0()
                .items_center()
                .gap_2()
                .child(trigger);
            if let Some(editor) = self
                .inputs_frame_editor
                .as_ref()
                .filter(|editor| editor.key == key)
            {
                let input = match editor.mode {
                    FrameInputMode::Time => &self.inputs_time_input,
                    FrameInputMode::Frame => &self.inputs_frame_input,
                };
                let aria_key = match editor.mode {
                    FrameInputMode::Time => "workspace.inspector.inputs.frame.time",
                    FrameInputMode::Frame => "workspace.inspector.inputs.frame.frame",
                };
                row = row.child(
                    InputField::new(input)
                        .invalid(self.inputs_error.is_some())
                        .disabled(!enabled)
                        .aria_label(t!(aria_key).into_owned())
                        .with_size(ComponentSize::Small)
                        .flex_1()
                        .min_w_0(),
                );
            } else if let Some((value, choice)) = match selector {
                Some(SelectorValue::Time(time)) => {
                    Some((time_editor_value(time.get()), FrameChoice::Time))
                }
                Some(SelectorValue::Frame(index)) => Some((
                    t!(
                        "workspace.inspector.generation.transform.frame",
                        index = index.get()
                    )
                    .into_owned(),
                    FrameChoice::Frame,
                )),
                _ => None,
            } {
                let role_for = role.clone();
                let base_for = base.clone();
                let target_for = canonical.clone();
                row = row.child(
                    action_button_sized(
                        SharedString::from(format!(
                            "generation-input-frame-value-{role}-{canonical}"
                        )),
                        enabled,
                        Size::Small,
                        cx,
                    )
                    .ghost()
                    .label(SharedString::from(value))
                    .on_click(cx.listener(move |inspector, _, window, cx| {
                        inspector.switch_input_frame(
                            role_for.clone(),
                            base_for.clone(),
                            target_for.clone(),
                            choice,
                            window,
                            cx,
                        );
                    })),
                );
            }
            row.into_any_element()
        });
        Surface::new()
            .variant(SurfaceVariant::Inset)
            .padding(theme.style.space.control_gap)
            .w_full()
            .min_w_0()
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap_1()
                    .child(header)
                    .when_some(frame_selector, |panel, selector| panel.child(selector)),
            )
            .into_any_element()
    }

    fn generation_inputs_panel(
        &self,
        row: &app::SymbolRow,
        snapshot: &app::SemanticSnapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let enabled = !self.saving && !self.generation_busy;
        let all_bindings = generation_input_bindings(snapshot, row);
        let bindings = all_bindings
            .iter()
            .filter(|binding| binding.role() != "sequence")
            .cloned()
            .collect::<Vec<_>>();
        let indexed_bindings = all_bindings
            .iter()
            .enumerate()
            .filter(|(_, binding)| binding.role() != "sequence")
            .collect::<Vec<_>>();
        let mut panel = v_flex()
            .id("generation-inputs-panel")
            .test_support()
            .w_full()
            .min_w_0()
            .gap_1();
        if let Some(schema) = self.generation_schema.as_ref() {
            let tags = generation_capability_tags(schema);
            if !tags.is_empty() {
                panel = panel.child(h_flex().w_full().min_w_0().flex_wrap().gap_1().children(
                    tags.into_iter().map(|tag| {
                        Tag::new()
                            .outline()
                            .with_size(Size::XSmall)
                            .child(SharedString::from(tag))
                            .into_any_element()
                    }),
                ));
            }
            let warnings = generation_input_warnings(&bindings, schema);
            if !warnings.is_empty() {
                panel = panel.child(
                    InlineAlert::new(
                        "generation-inputs-warning",
                        t!("workspace.inspector.inputs.warning_title"),
                    )
                    .tone(StatusTone::Warning)
                    .detail(SharedString::from(warnings.join(" "))),
                );
            }
        }
        if let Some(error) = self.inputs_error.clone() {
            panel = panel
                .child(InlineAlert::new("generation-inputs-error", error).tone(StatusTone::Danger));
        }
        if bindings.is_empty() {
            panel = panel.child(
                typography(div(), TypographyRole::Caption, ComponentSize::Small, cx)
                    .text_color(theme.colors.text.muted)
                    .child(t!("workspace.inspector.inputs.empty")),
            );
        } else {
            for (index, binding) in indexed_bindings {
                panel = panel
                    .child(self.generation_input_row(
                        row,
                        snapshot,
                        index,
                        binding,
                        None,
                        window,
                        cx,
                    ));
            }
        }
        let kind = row.generation_kind().unwrap_or(GenerationKind::Text);
        let roles = input_roles_for_generation(kind)
            .iter()
            .copied()
            .filter(|role| {
                input_role_supported_by_schema(role, self.generation_schema.as_ref())
            })
            .map(|role| (input_role_label(role), role.to_owned()))
            .collect::<Vec<_>>();
        let add_panel = cx.weak_entity();
        let add_button = SelectTrigger::new("generation-add-input")
            .disabled(!enabled)
            .label(t!("workspace.inspector.inputs.add"))
            .dropdown_menu(move |menu, window, cx| {
                let mut app_menu = AppMenu::new();
                for (role_label, role_id) in &roles {
                    let panel = add_panel.clone();
                    let role_for = role_id.clone();
                    let label = SharedString::from(role_label.clone());
                    app_menu = app_menu.item(
                        AppMenuItem::new(label.clone())
                            .accessibility_label(label)
                            .on_select(move |_, window, cx| {
                                if let Some(panel) = panel.upgrade() {
                                    panel.update(cx, |inspector, cx| {
                                        inspector.open_input_picker_dialog(
                                            role_for.clone(),
                                            window,
                                            cx,
                                        );
                                    });
                                }
                            }),
                    );
                }
                app_menu.build_in(menu, window, cx)
            });
        panel = panel.child(h_flex().w_full().min_w_0().child(add_button));
        panel.into_any_element()
    }

    fn generation_sequence_panel(
        &self,
        row: &app::SymbolRow,
        snapshot: &app::SemanticSnapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let theme = cx.global::<AppTheme>().clone();
        let enabled = !self.saving && !self.generation_busy;
        let bindings = generation_input_bindings(snapshot, row);
        let sequence_bindings = bindings
            .into_iter()
            .enumerate()
            .filter(|(_, binding)| binding.role() == "sequence")
            .collect::<Vec<_>>();
        let is_video = row.generation_kind() == Some(GenerationKind::Video);
        if !is_video && sequence_bindings.is_empty() {
            return None;
        }
        let mut panel = v_flex()
            .id("generation-sequence-panel")
            .test_support()
            .w_full()
            .min_w_0()
            .gap_1()
            .child(
                typography(div(), TypographyRole::Caption, ComponentSize::Small, cx)
                    .text_color(theme.colors.text.muted)
                    .child(t!("workspace.inspector.sequence.hint")),
            );
        for (index, binding) in &sequence_bindings {
            panel = panel.child(self.generation_sequence_row(
                row, snapshot, *index, binding, window, cx,
            ));
        }
        let add_button = action_button_sized("generation-add-sequence", enabled, Size::Small, cx)
            .label(t!("workspace.inspector.sequence.add"))
            .on_click(cx.listener(move |inspector, _, window, cx| {
                inspector.open_input_picker_dialog("sequence".to_owned(), window, cx);
            }));
        panel = panel.child(h_flex().w_full().min_w_0().child(add_button));
        Some(panel.into_any_element())
    }

    fn generation_sequence_row(
        &self,
        row: &app::SymbolRow,
        snapshot: &app::SemanticSnapshot,
        index: usize,
        binding: &app::InputBinding,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let role = binding.role().to_owned();
        let target = binding.target().to_owned();
        let canonical = canonical_target(&target);
        let display_name =
            input_target_display_name(&self.canvas_media, snapshot, row.scope(), &target);
        let resolved = snapshot
            .resolve_reference_in_scope(row.scope(), &canonical)
            .ok();
        let image_path = input_primary_image_path(snapshot, row.scope(), &target);
        let pending = resolved.as_ref().is_none_or(|resolved| {
            resolved.media().is_none() && resolved.generation_kind().is_some()
        });
        let concept_icon = if pending {
            Concept::Generate
        } else {
            Concept::Video
        };
        let thumbnail = match image_path.as_deref() {
            Some(path) => self.local_thumbnail(
                format!(
                    "semantic-input-thumb-{}-{index}-{path}",
                    row.root().as_str()
                ),
                display_name.clone(),
                path,
                INPUT_THUMBNAIL_WIDTH,
                INPUT_THUMBNAIL_ASPECT,
                window,
                cx,
            ),
            None => placeholder_thumbnail(
                concept_icon,
                INPUT_THUMBNAIL_WIDTH,
                INPUT_THUMBNAIL_ASPECT,
                cx,
            ),
        };
        let jump_source = format!("@{{{canonical}}}");
        let jump_scope = row.scope().clone();
        let jump = IconButton::new(
            SharedString::from(format!("generation-sequence-jump-{role}-{canonical}")),
            Icon::new(concept(Concept::Focus)),
            t!("doc.reference.jump"),
        )
        .disabled(self.saving)
        .with_size(Size::Small)
        .on_click(cx.listener(move |_inspector, _, _window, cx| {
            cx.emit(SemanticInspectorEvent::JumpToReference {
                source: jump_source.clone(),
                scope: jump_scope.clone(),
            });
        }));
        let remove = IconButton::new(
            SharedString::from(format!("generation-sequence-remove-{role}-{canonical}")),
            Icon::new(concept(Concept::Close)),
            t!("workspace.inspector.sequence.remove"),
        )
        .disabled(self.saving)
        .with_size(Size::Small)
        .on_click({
            let role = role.clone();
            let target = target.clone();
            cx.listener(move |inspector, _, window, cx| {
                inspector.remove_generation_input(role.clone(), target.clone(), window, cx);
            })
        });
        Surface::new()
            .variant(SurfaceVariant::Inset)
            .padding(theme.style.space.control_gap)
            .w_full()
            .min_w_0()
            .child(
                h_flex()
                    .id(SharedString::from(format!(
                        "generation-sequence-row-{role}-{canonical}"
                    )))
                    .test_support()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .gap_2()
                    .child(thumbnail)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                typography(
                                    div().truncate(),
                                    TypographyRole::Metadata,
                                    Size::Small,
                                    cx,
                                )
                                .child(SharedString::from(display_name)),
                            )
                            .child(
                                typography(
                                    div().truncate(),
                                    TypographyRole::Caption,
                                    theme.style.default_size,
                                    cx,
                                )
                                .text_color(theme.colors.text.muted)
                                .child(SharedString::from(canonical.clone())),
                            ),
                    )
                    .child(jump)
                    .child(remove),
            )
            .into_any_element()
    }

    fn open_input_picker_dialog(
        &mut self,
        role_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned() else {
            return;
        };
        let Some(address) = self.selected.clone() else {
            return;
        };
        let Some(row) = self.row_for_scope(&snapshot, &address, cx).cloned() else {
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        let dialog_inspector = cx.weak_entity();
        let confirm_inspector = dialog_inspector.clone();
        let schema = self.generation_schema.clone();
        let canvas_media = self.canvas_media.clone();
        let search = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("workspace.inspector.inputs.picker_search").into_owned())
        });
        let dialog = cx.new(|cx| {
            InputPickerDialogState::new(
                dialog_inspector,
                snapshot,
                row,
                schema,
                &canvas_media,
                role_id,
                search,
                handle,
                window,
                cx,
            )
        });
        dialog.update(cx, |state, cx| {
            state.refresh_thumbnail_interest(window, cx);
        });
        let focus = dialog.clone();
        window.on_next_frame(move |window, cx| {
            let input = focus.read(cx).search.read(cx).focus_handle(cx);
            window.focus(&input, cx);
        });
        let dialog_state = dialog.clone();
        window.open_app_dialog(cx, move |_, cx| {
            let (title, multi, selected_count) = {
                let state = dialog_state.read(cx);
                let title = if state.role == "sequence" {
                    t!("workspace.inspector.sequence.picker_title").into_owned()
                } else if state.role == "first-frame"
                    && state
                        .inspector
                        .upgrade()
                        .is_some_and(|inspector| inspector.read(cx).is_title_card_recipe())
                {
                    t!("title_card.add_background_title").into_owned()
                } else {
                    t!(
                        "workspace.inspector.inputs.picker_title",
                        role = state.current_role_label()
                    )
                    .into_owned()
                };
                (
                    title,
                    is_multi_select_role(&state.role),
                    state.selected_targets.len(),
                )
            };
            let mut actions = DialogActions::new().cancel(t!("shell.action.cancel"));
            if multi {
                actions = actions
                    .primary(SharedString::from(
                        t!(
                            "workspace.inspector.inputs.picker_add",
                            count = crate::format::integer(selected_count as i64)
                        )
                        .into_owned(),
                    ))
                    .primary_disabled(selected_count == 0);
            }
            let confirm_state = dialog_state.clone();
            let confirm_inspector = confirm_inspector.clone();
            AppDialog::new("generation-input-picker")
                .size(DialogSize::Large)
                .title(title)
                .actions(actions)
                .child(dialog_state.clone())
                .on_confirm(move |_, window, cx| {
                    let Some(inspector) = confirm_inspector.upgrade() else {
                        return true;
                    };
                    let (role, targets) = {
                        let state = confirm_state.read(cx);
                        (state.role.clone(), state.selected_targets.clone())
                    };
                    if targets.is_empty() {
                        return true;
                    }
                    inspector.update(cx, |inspector, cx| {
                        inspector.bind_generation_inputs(role, targets, window, cx);
                    });
                    true
                })
        });
    }

    fn generation_running_banner(
        &self,
        status: &GenerationRunStatus,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let detail = status.detail();
        let cancel = action_button("generation-banner-cancel", status.cancellable, cx)
            .danger()
            .label(if status.cancelling {
                t!("tasks.action.cancelling").into_owned()
            } else {
                t!("workspace.inspector.generation.cancel").into_owned()
            })
            .when(!status.cancellable, |button| {
                button.tooltip(
                    if status.cancelling {
                        t!("tasks.action.cancelling").into_owned()
                    } else {
                        t!("workspace.inspector.generation.cancel_unavailable").into_owned()
                    },
                )
            })
            .on_click(cx.listener(|inspector, _, _, cx| {
                inspector.cancel_generation_run(cx);
            }));
        div()
            .id("generation-running-banner")
            .test_support()
            .w_full()
            .min_w_0()
            .child(
                Surface::new()
                    .variant(SurfaceVariant::Inset)
                    .padding(theme.style.space.control_gap)
                    .w_full()
                    .min_w_0()
                    .child(
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .items_center()
                            .justify_between()
                            .gap(theme.style.space.control_gap)
                            .child(
                                h_flex()
                                    .min_w_0()
                                    .items_center()
                                    .gap(theme.style.space.control_gap)
                                    .child(StatusDot::new(StatusTone::Running))
                                    .child(
                                        v_flex()
                                            .min_w_0()
                                            .gap_1()
                                            .child(
                                                typography(
                                                    div(),
                                                    TypographyRole::Body,
                                                    ComponentSize::Small,
                                                    cx,
                                                )
                                                .text_color(theme.colors.text.primary)
                                                .child(status.banner_label()),
                                            )
                                            .when_some(detail, |column, detail| {
                                                column.child(
                                                    typography(
                                                        div(),
                                                        TypographyRole::Caption,
                                                        ComponentSize::Small,
                                                        cx,
                                                    )
                                                    .text_color(theme.colors.text.muted)
                                                    .child(detail),
                                                )
                                            }),
                                    ),
                            )
                            .child(cancel),
                    ),
            )
            .into_any_element()
    }

    fn scratch_generation_section(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let snapshot = self.app_state.read(cx).semantic_snapshot().cloned();
        let selected_root = self.selected.as_deref().and_then(|address| {
            snapshot.as_ref().and_then(|snapshot| {
                self.row_for_scope(snapshot, address, cx)
                    .map(|row| row.root().clone())
            })
        });
        let selected_variant = self
            .selected_variant
            .as_deref()
            .and_then(|variant| SymbolId::parse(variant).ok());
        let Some(state) = self.scratch_generation.as_ref().filter(|state| {
            selected_root.as_ref() == Some(&state.entity)
                && selected_variant.as_ref() == Some(&state.variant)
        }) else {
            return div().into_any_element();
        };
        let running = self.scratch_generation_status(cx);
        let active = state.busy || running.is_some();
        let has_canvas = self.current_canvas.is_some();
        let configured = !state.recipe.provider().trim().is_empty()
            && !state.recipe.model().trim().is_empty();
        let schema_reset_pending = state.schema_reset_pending;
        let selection_unavailable = self.scratch_generation_selection_unavailable();
        let regenerate_enabled = !self.saving
            && !active
            && configured
            && !schema_reset_pending
            && !selection_unavailable;
        let busy_tooltip = SharedString::from(
            t!("workspace.inspector.scratch_generation.busy_tooltip").into_owned(),
        );
        let regenerate_disabled_reason = if self.saving || active {
            Some(busy_tooltip.clone())
        } else if schema_reset_pending {
            Some(SharedString::from(
                t!("workspace.inspector.generation.schema_loading").into_owned(),
            ))
        } else if !configured {
            Some(SharedString::from(
                t!("workspace.inspector.missing_default_model_body").into_owned(),
            ))
        } else if selection_unavailable {
            Some(SharedString::from(
                t!("semantic_diagnostics.project_model.model_unavailable").into_owned(),
            ))
        } else {
            None
        };
        let mut regenerate = action_button_sized(
            "scratch-generation-regenerate",
            regenerate_enabled,
            ComponentSize::Small,
            cx,
        )
        .primary()
        .label(t!("workspace.inspector.scratch_generation.regenerate"))
        .on_click(cx.listener(|inspector, _, window, cx| {
            inspector.regenerate_scratch_generation(window, cx);
        }));
        if let Some(reason) = regenerate_disabled_reason.clone() {
            regenerate = regenerate.tooltip(reason);
        }
        let continue_node = state.node_key.clone();
        let mut continue_button = action_button_sized(
            "scratch-generation-continue",
            has_canvas && !self.saving && !active,
            ComponentSize::Small,
            cx,
        )
        .label(t!("workspace.inspector.scratch_generation.continue_on_canvas"))
        .on_click(cx.listener(move |_inspector, _, _, cx| {
            cx.emit(SemanticInspectorEvent::ContinueScratchOnCanvas {
                node: continue_node.clone(),
            });
        }));
        let continue_tooltip: Option<SharedString> = if !has_canvas {
            Some(SharedString::from(
                t!("workspace.inspector.scratch_generation.no_canvas_tooltip").into_owned(),
            ))
        } else if self.saving || active {
            Some(busy_tooltip.clone())
        } else {
            None
        };
        if let Some(tooltip) = continue_tooltip {
            continue_button = continue_button.tooltip(tooltip);
        }
        let mut retry = action_button_sized(
            "scratch-generation-retry",
            regenerate_enabled,
            ComponentSize::Small,
            cx,
        )
        .label(t!("workspace.inspector.scratch_generation.retry"))
        .on_click(cx.listener(|inspector, _, window, cx| {
            inspector.regenerate_scratch_generation(window, cx);
        }));
        if let Some(reason) = regenerate_disabled_reason.clone() {
            retry = retry.tooltip(reason);
        }
        let detail = running.as_ref().and_then(GenerationRunStatus::detail);
        let running_label = running.as_ref().map(GenerationRunStatus::banner_label);
        let status = running_label.map(|label| {
            h_flex()
                .w_full()
                .min_w_0()
                .items_center()
                .gap(theme.style.space.control_gap)
                .child(StatusDot::new(StatusTone::Running))
                .child(
                    v_flex()
                        .min_w_0()
                        .gap_1()
                        .child(
                            typography(
                                div(),
                                TypographyRole::Body,
                                ComponentSize::Small,
                                cx,
                            )
                            .text_color(theme.colors.text.primary)
                            .child(label),
                        )
                        .when_some(detail, |column, detail| {
                            column.child(
                                typography(
                                    div(),
                                    TypographyRole::Caption,
                                    ComponentSize::Small,
                                    cx,
                                )
                                .text_color(theme.colors.text.muted)
                                .child(detail),
                            )
                        }),
                )
                .into_any_element()
        });
        let error = state.error.clone().map(|error| {
            InlineAlert::new("scratch-generation-error", error)
                .tone(StatusTone::Danger)
                .action(retry)
                .into_any_element()
        });
        let recipe_warning = generation_warning_kind(
            state.recipe.provider(),
            state.recipe.model(),
            state.schema_error.is_some(),
        );
        let missing_warning = recipe_warning == Some(GenerationWarningKind::MissingModel);
        let unavailable_warning = (recipe_warning == Some(GenerationWarningKind::UnavailableModel))
            .then(|| state.schema_error.clone())
            .flatten();
        let provider_placeholder = if self.generation_choices_loading {
            t!("workspace.inspector.generation.models_loading").into_owned()
        } else {
            t!("workspace.inspector.generation.provider_placeholder").into_owned()
        };
        let model_placeholder = if self.generation_choices_loading {
            t!("workspace.inspector.generation.models_loading").into_owned()
        } else {
            t!("workspace.inspector.generation.model_placeholder").into_owned()
        };
        let select_enabled = !self.saving && !self.generation_choices_loading;
        let model_enabled =
            select_enabled && !state.recipe.provider().trim().is_empty();
        let strip = state.candidate_strip.clone();
        let prompt_input = state.prompt_input.clone();
        let params_input = state.params_input.clone();
        let params_content = self.generation_params_content(
            state.schema.as_ref(),
            state.schema_loading,
            &state.schema_inputs,
            &params_input,
            &state.incompatible_params,
            ParameterFormTarget::Scratch,
            state.advanced_params_expanded,
            self.saving,
            window,
            cx,
        );
        Field::new(t!("workspace.inspector.scratch_generation.title"))
            .description(t!("workspace.inspector.scratch_generation.hint"))
            .child(
                v_flex()
                    .id("semantic-scratch-generation")
                    .test_support()
                    .w_full()
                    .min_w_0()
                    .gap(theme.style.space.field_gap)
                    .child(
                        Field::new(t!("workspace.inspector.generation.prompt")).child(
                            TextareaField::new(&prompt_input)
                                .aria_label(
                                    t!("workspace.inspector.generation.prompt").into_owned(),
                                )
                                .w_full(),
                        ),
                    )
                    .child(
                        v_flex()
                            .w_full()
                            .min_w_0()
                            .gap(theme.style.space.field_gap)
                            .child(
                                Field::new(t!("workspace.inspector.generation.provider")).child(
                                    div()
                                        .id("scratch-generation-provider")
                                        .test_support()
                                        .w_full()
                                        .min_w_0()
                                        .child(
                                            SelectField::new(&self.provider_select)
                                                .placeholder(provider_placeholder)
                                                .accessibility_label(
                                                    t!("workspace.inspector.generation.provider")
                                                        .into_owned(),
                                                )
                                                .disabled(!select_enabled)
                                                .w_full(),
                                        ),
                                ),
                            )
                            .child(
                                Field::new(t!("workspace.inspector.generation.model")).child(
                                    div()
                                        .id("scratch-generation-model")
                                        .test_support()
                                        .w_full()
                                        .min_w_0()
                                        .child(
                                            SelectField::new(&self.model_select)
                                                .placeholder(model_placeholder)
                                                .accessibility_label(
                                                    t!("workspace.inspector.generation.model")
                                                        .into_owned(),
                                                )
                                                .disabled(!model_enabled)
                                                .w_full(),
                                        ),
                                ),
                            )
                            .when(missing_warning, |panel| {
                                panel.child(
                                    InlineAlert::new(
                                        "scratch-generation-missing-default-model",
                                        t!("workspace.inspector.missing_default_model_title"),
                                    )
                                    .tone(StatusTone::Warning)
                                    .detail(t!("workspace.inspector.missing_default_model_body")),
                                )
                            })
                            .when_some(unavailable_warning, |panel, error| {
                                panel.child(
                                    InlineAlert::new("scratch-generation-schema-error", error)
                                        .tone(StatusTone::Warning),
                                )
                            })
                            .child(
                                Field::new(t!("workspace.inspector.generation.params"))
                                    .child(params_content),
                            ),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .flex_wrap()
                            .items_center()
                            .justify_end()
                            .gap(theme.style.space.control_gap)
                            .child(continue_button)
                            .child(regenerate),
                    )
                    .when_some(status, |panel, status| panel.child(status))
                    .when_some(error, |panel, error| panel.child(error))
                    .child(strip),
            )
            .into_any_element()
    }

    fn open_generation_output_playback(
        &mut self,
        item: MediaItem,
        dialog_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let handle = self.app_state.read(cx).handle().clone();
        let source = item.source().clone();
        let title = item.label().clone();
        let asset_type = item.asset_type();
        cx.spawn_in(window, async move |_this, cx| {
            let Some(path) = resolve_source_path(Some(&handle), &source).await else {
                if let Err(error) = cx.update(|window, cx| {
                    Toast::error(t!("canvas.semantic.preview_unavailable").into_owned())
                        .push(window, cx);
                }) {
                    logging::debug!(reason = %error, "inspector playback preview dropped");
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
                logging::debug!(reason = %error, "inspector playback preview dropped");
            }
        })
        .detach();
    }

    fn generation_output_block(
        &self,
        row: &app::SymbolRow,
        output: GenerationOutputMedia,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let size = theme.style.default_size;
        let request = generation_output_thumbnail_request(&output, window);
        let presentation = request.as_ref().map(|request| {
            semantic_thumbnail_presentation(request, &self.thumbnails, &self.extraction, cx)
        });
        let duration = self.extraction.read(cx).duration(&output.item);
        let aspect = presentation
            .as_ref()
            .and_then(ThumbnailPresentation::image_metadata)
            .and_then(ImageMetadata::oriented_size)
            .map(|size| size.width / size.height)
            .filter(|aspect| aspect.is_finite() && *aspect > 0.)
            .map(|aspect| aspect.clamp(0.5, 2.0))
            .unwrap_or(OUTPUT_THUMBNAIL_ASPECT);
        let image_preview = if output.asset_type == app::AssetType::Image {
            request.as_ref().map(|request| {
                let metadata = presentation
                    .as_ref()
                    .and_then(ThumbnailPresentation::image_metadata);
                let natural = metadata.and_then(ImageMetadata::oriented_size);
                let display = natural
                    .map(|natural| preview_display_size(natural, window.viewport_size(), &theme))
                    .unwrap_or(gpui_kit::Size {
                        width: px(640.),
                        height: px(360.),
                    });
                let mut preview_request = request.clone();
                preview_request.frame = display;
                preview_request.fit = MediaFit::Contain;
                preview_request.tier = DecodeTier::Viewer;
                MediaPreviewOpen {
                    id: SharedString::from(format!(
                        "semantic-output-{}",
                        row.root().as_str()
                    )),
                    name: output.item.label().clone(),
                    request: preview_request,
                    display,
                    dimensions: metadata
                        .map(ImageMetadata::dimensions)
                        .unwrap_or((0, 0)),
                }
            })
        } else {
            None
        };
        let visual = match output.asset_type {
            app::AssetType::Audio => h_flex()
                .w_full()
                .min_w_0()
                .items_center()
                .gap(theme.style.space.control_gap)
                .child(
                    Icon::new(concept(Concept::Audio))
                        .with_size(Size::Small)
                        .text_color(theme.colors.text.secondary),
                )
                .child(
                    typography(
                        div().flex_1().min_w_0().truncate(),
                        TypographyRole::Body,
                        size,
                        cx,
                    )
                    .child(output.item.label().clone()),
                )
                .when_some(duration, |row, duration| {
                    row.child(
                        typography(div(), TypographyRole::Metadata, size, cx)
                            .text_color(theme.colors.text.secondary)
                            .child(crate::format::media_duration(duration)),
                    )
                })
                .into_any_element(),
            app::AssetType::Image | app::AssetType::Video => {
                let has_poster = presentation
                    .as_ref()
                    .and_then(ThumbnailPresentation::image)
                    .is_some();
                let frame = MediaFrame::new(
                    output.item.id().clone(),
                    output.item.source().clone(),
                )
                .asset_type(output.asset_type)
                .fit(MediaFit::Contain)
                .fill_container()
                .show_state_copy(false)
                .when(
                    output.asset_type == app::AssetType::Video && !has_poster,
                    |frame| frame.show_state_icon(false),
                )
                .when_some(presentation.clone(), MediaFrame::presentation)
                .when(output.asset_type == app::AssetType::Video, |frame| {
                    frame.when_some(duration, |frame, duration| {
                        frame.badge(MediaBadge::Duration(duration))
                    })
                });
                let visual = div()
                    .relative()
                    .w_full()
                    .aspect_ratio(aspect)
                    .overflow_hidden()
                    .rounded(theme.style.radius.sm)
                    .bg(theme.colors.surface.sunken)
                    .child(frame);
                if output.asset_type == app::AssetType::Video {
                    visual
                        .child(
                            div()
                                .absolute()
                                .inset_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .size(px(36.))
                                        .rounded(theme.style.radius.full)
                                        .bg(theme.colors.surface.node.opacity(0.84))
                                        .border(theme.style.border.width)
                                        .border_color(theme.colors.border.default)
                                        .child(
                                            Icon::new(concept(Concept::Run))
                                                .size(px(16.))
                                                .text_color(theme.colors.text.primary),
                                        ),
                                ),
                        )
                        .into_any_element()
                } else {
                    visual.into_any_element()
                }
            }
            _ => div().into_any_element(),
        };
        let click_panel = cx.weak_entity();
        let click_item = output.item.clone();
        let click_dialog = format!("semantic-output-preview-{}", row.root().as_str());
        let click_output = output.clone();
        let card = Surface::new()
            .variant(SurfaceVariant::Card)
            .padding(theme.style.space.control_gap)
            .interactive(SharedString::from(format!(
                "semantic-generation-output-card-{}",
                row.root().as_str()
            )))
            .min_w_0()
            .on_click(move |_, window, cx| {
                let Some(panel) = click_panel.upgrade() else {
                    return;
                };
                match click_output.asset_type {
                    app::AssetType::Image => {
                        if let Some(preview) = image_preview.clone() {
                            panel.update(cx, |inspector, cx| {
                                inspector.open_media_preview(preview, window, cx);
                            });
                        }
                    }
                    app::AssetType::Video | app::AssetType::Audio => {
                        panel.update(cx, |inspector, cx| {
                            inspector.open_generation_output_playback(
                                click_item.clone(),
                                click_dialog.clone(),
                                window,
                                cx,
                            );
                        });
                    }
                    _ => {}
                }
            })
            .child(visual);
        let reveal_path = output.path.clone();
        let reveal = action_button_sized(
            SharedString::from(format!(
                "semantic-generation-output-reveal-{}",
                row.root().as_str()
            )),
            true,
            Size::Small,
            cx,
        )
        .ghost()
        .label(t!(reveal_label_key()))
        .on_click(cx.listener(move |inspector, _, window, cx| {
            inspector.reveal_workspace_media(reveal_path.clone(), window, cx);
        }));
        Field::new(t!("workspace.inspector.generation.output"))
            .child(
                v_flex()
                    .id("semantic-generation-output")
                    .test_support()
                    .w_full()
                    .min_w_0()
                    .gap(theme.style.space.control_gap)
                    .child(card)
                    .child(h_flex().w_full().justify_end().child(reveal)),
            )
            .into_any_element()
    }

    fn generation_form(
        &self,
        row: &app::SymbolRow,
        snapshot: &app::SemanticSnapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let size = theme.style.default_size;
        let title_card_model = self.is_title_card_recipe();
        let running_banner = self
            .active_generation_status(cx)
            .map(|status| self.generation_running_banner(&status, cx));
        let source_link = self
            .generation_source_target(row, snapshot, cx)
            .and_then(|target| {
                let SemanticInspectorTarget::Address(address) = target else {
                    return None;
                };
                let name = target_entity_name(&address, snapshot);
                let address_for_click = address.clone();
                Some(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .items_center()
                        .child(
                            link_button(
                                "generation-source-entity",
                                !self.saving && !self.generation_busy,
                                cx,
                            )
                            .label(t!(
                                "workspace.inspector.generation.for_entity",
                                name = name
                            ))
                            .on_click(cx.listener(move |inspector, _, window, cx| {
                                inspector.open_target(
                                    SemanticInspectorTarget::Address(
                                        address_for_click.clone(),
                                    ),
                                    window,
                                    cx,
                                );
                            })),
                        )
                        .into_any_element(),
                )
            });
        let output_block = generation_output_media(row, snapshot, self.generation_output_revision)
            .map(|output| self.generation_output_block(row, output, window, cx));
        let inputs_panel = self.generation_inputs_panel(row, snapshot, window, cx);
        let sequence_panel = self.generation_sequence_panel(row, snapshot, window, cx);
        let proposal_actions = self
            .prompt_help_bar
            .as_ref()
            .and_then(|bar| render_prompt_proposal_actions(bar, cx));
        let showing_diff = self.proposal_diff_visible && self.proposal_diff_editor.is_some();
        let picker = (!showing_diff && self.prompt_mention.is_active())
            .then(|| {
                let panel = cx.weak_entity();
                let drill_panel = cx.weak_entity();
                let back_panel = cx.weak_entity();
                MentionPicker::new("generation-prompt-mention", &self.prompt_mention)
                    .on_pick(move |index, window, cx| {
                        if let Some(panel) = panel.upgrade() {
                            let acceptance = panel.update(cx, |inspector, _cx| {
                                inspector.prompt_mention.select(index);
                                inspector.prompt_mention.acceptance()
                            });
                            if let Some(acceptance) = acceptance {
                                panel.update(cx, |inspector, cx| {
                                    inspector.apply_prompt_mention(acceptance, window, cx);
                                });
                            }
                        }
                    })
                    .on_drill(move |index, window, cx| {
                        if let Some(panel) = drill_panel.upgrade() {
                            panel.update(cx, |inspector, cx| {
                                if let Some(acceptance) =
                                    inspector.prompt_mention.refinement_at(index, '/')
                                {
                                    inspector.apply_prompt_mention(acceptance, window, cx);
                                }
                            });
                        }
                    })
                    .on_back(move |window, cx| {
                        if let Some(panel) = back_panel.upgrade() {
                            panel.update(cx, |inspector, cx| {
                                if let Some(acceptance) = inspector.prompt_mention.step_back() {
                                    inspector.apply_prompt_mention(acceptance, window, cx);
                                }
                            });
                        }
                    })
            })
            .and_then(|picker| {
                let editor = self.prompt_editor.as_ref()?;
                let anchor = ReferenceAnchor::tracking_with_fallback(
                    editor.read(cx).tracked_caret_bounds(),
                    self.prompt_editor_bounds.get(),
                );
                Some(
                    deferred(
                        AttachedOverlay::new(
                            anchor,
                            None,
                            theme.style.space.panel_padding,
                            theme.style.space.control_gap,
                        )
                        .child(
                            div()
                                .id("generation-prompt-mention-overlay")
                                .test_support()
                                .w(theme.style.layout.popover_width)
                                .max_w(theme.style.layout.popover_width)
                                .min_w_0()
                                .occlude()
                                .child(picker),
                        ),
                    )
                    .into_any_element(),
                )
            });
        let prompt_focused = if showing_diff {
            self.proposal_diff_editor
                .as_ref()
                .is_some_and(|editor| editor.read(cx).focus_handle(cx).is_focused(window))
        } else {
            self.prompt_editor
                .as_ref()
                .is_some_and(|editor| editor.read(cx).focus_handle(cx).is_focused(window))
        };
        let diff_summary = self
            .prompt_help_bar
            .as_ref()
            .and_then(|bar| bar.read(cx).proposal_summary_text());
        let diff_counts = self.prompt_help_bar.as_ref().and_then(|bar| {
            let display = bar.read(cx).proposal_diff_display()?;
            Some(diff_change_summary(&display))
        });
        let prompt_height = theme.style.size_metrics(ComponentSize::Medium).input_height
            * if self.prompt_editor_expanded { 8. } else { 4. };
        let editor = if showing_diff {
            self.proposal_diff_editor.clone().map(|editor| {
                let header = h_flex()
                    .w_full()
                    .min_w_0()
                    .flex_shrink_0()
                    .items_center()
                    .gap_2()
                    .child(
                        typography(div(), TypographyRole::Caption, ComponentSize::Small, cx)
                            .text_color(theme.colors.text.secondary)
                            .child(t!("prompt_help.proposed_caption").into_owned()),
                    )
                    .when_some(diff_counts, |row, counts| {
                        row.child(
                            typography(div().flex_shrink_0(), TypographyRole::Caption, ComponentSize::Small, cx)
                                .text_color(theme.colors.text.muted)
                                .child(counts),
                        )
                    })
                    .when_some(diff_summary, |row, summary| {
                        row.child(
                            typography(
                                div().flex_1().min_w_0().truncate(),
                                TypographyRole::Metadata,
                                ComponentSize::Small,
                                cx,
                            )
                            .text_color(theme.colors.text.muted)
                            .child(SharedString::from(summary)),
                        )
                    });
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .h(prompt_height)
                    .rounded(theme.style.radius.md)
                    .bg(theme.colors.surface.sunken)
                    .p_2()
                    .border(theme.style.border.control_width)
                    .border_color(if prompt_focused {
                        theme.colors.border.focus
                    } else {
                        theme.colors.border.default
                    })
                    .when(prompt_focused, |frame| {
                        frame.shadow(
                            theme.focus_ring(FocusRingPlacement::Inset, theme.colors.surface.sunken),
                        )
                    })
                    .overflow_hidden()
                    .child(header)
                    .child(div().flex_1().min_h_0().w_full().min_w_0().child(editor))
                    .into_any_element()
            })
        } else {
            self.prompt_editor.clone().map(|editor| {
                let prompt_bounds = self.prompt_editor_bounds.clone();
                let prompt_bounds_owner = cx.weak_entity();
                let prompt_empty = editor.read(cx).source_text().is_empty();
                div()
                    .w_full()
                    .min_w_0()
                    .relative()
                    .flex()
                    .flex_col()
                    .h(prompt_height)
                    .rounded(theme.style.radius.md)
                    .bg(theme.colors.surface.sunken)
                    .p_2()
                    .border(theme.style.border.control_width)
                    .border_color(if prompt_focused {
                        theme.colors.border.focus
                    } else {
                        theme.colors.border.default
                    })
                    .when(prompt_focused, |frame| {
                        frame.shadow(
                            theme.focus_ring(FocusRingPlacement::Inset, theme.colors.surface.sunken),
                        )
                    })
                    .overflow_hidden()
                    .child(editor)
                    .when(title_card_model && prompt_empty, |frame| {
                        frame.child(
                            div()
                                .id("title-card-text-placeholder")
                                .absolute()
                                .top(theme.style.space.control_gap)
                                .left(theme.style.space.control_gap)
                                .right(theme.style.space.control_gap)
                                .child(
                                    typography(
                                        div().whitespace_normal(),
                                        TypographyRole::Body,
                                        ComponentSize::Medium,
                                        cx,
                                    )
                                    .text_color(theme.colors.text.muted)
                                    .child(t!("title_card.field.prompt_placeholder")),
                                )
                                .on_click(cx.listener(|inspector, _, window, cx| {
                                    if let Some(editor) = inspector.prompt_editor.clone() {
                                        editor.update(cx, |editor, cx| {
                                            editor.focus(window, cx);
                                        });
                                    }
                                })),
                        )
                    })
                    .on_prepaint(move |bounds, window, cx| {
                        if prompt_bounds.replace(Some(bounds)) == Some(bounds) {
                            return;
                        }
                        window.defer(cx, move |_, cx| {
                            if let Some(inspector) = prompt_bounds_owner.upgrade()
                                && inspector.read(cx).prompt_mention.is_active()
                            {
                                cx.notify(inspector.entity_id());
                            }
                        });
                    })
                    .into_any_element()
            })
        };
        let (prompt_editor_element, title_card_editor_element) = if title_card_model {
            (None, editor)
        } else {
            (editor, None)
        };
        let recipe_warning = self
            .generation_recipe
            .as_ref()
            .map(|recipe| {
                generation_warning_kind(
                    &recipe.provider,
                    &recipe.model,
                    self.generation_schema_error.is_some(),
                )
            })
            .flatten();
        let model_unavailable_warning =
            recipe_warning == Some(GenerationWarningKind::UnavailableModel);
        let preview = self.generation_preview.as_ref().map(|preview| {
            let diagnostics = preview
                .diagnostics()
                .iter()
                .filter(|diagnostic| {
                    let code = diagnostic.code().as_str();
                    !(model_unavailable_warning
                        && (code == "model_unavailable"
                            || code == "project_model.model_unavailable"))
                })
                .cloned()
                .collect::<Vec<_>>();
            let preview_slots = match preview {
                GenerationPreview::Ready { slots, .. } => Some(slots.as_slice()),
                GenerationPreview::Pending(_) | GenerationPreview::Invalid(_) => None,
            };
            let jump_sources = diagnostics
                .iter()
                .map(|diagnostic| {
                    diagnostic_reference(snapshot, row, diagnostic).or_else(|| {
                        preview_slots
                            .and_then(|slots| pending_upstream_reference(slots, diagnostic))
                    })
                })
                .collect::<Vec<_>>();
            let status = match preview {
                GenerationPreview::Pending(count) => t!(
                    "workspace.inspector.generation.preview_pending",
                    count = crate::format::integer(*count as i64)
                )
                .into_owned(),
                GenerationPreview::Invalid(diagnostics) => t!(
                    "workspace.inspector.generation.preview_invalid_count",
                    count = crate::format::integer(diagnostics.len() as i64)
                )
                .into_owned(),
                GenerationPreview::Ready {
                    fingerprint,
                    content_bound,
                    slots,
                    ..
                } => t!(
                    "workspace.inspector.generation.preview_ready",
                    fingerprint = fingerprint.clone(),
                    slots = crate::format::integer(slots.len() as i64),
                    bound = if *content_bound {
                        t!("workspace.inspector.generation.bound").into_owned()
                    } else {
                        t!("workspace.inspector.generation.unbound").into_owned()
                    }
                )
                .into_owned(),
            };
            let header_actions = h_flex()
                .id("generation-preview-header-actions")
                .flex_shrink_0()
                .items_center()
                .gap_1()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(
                    IconButton::new(
                        "generation-preview-refresh",
                        Icon::new(concept(Concept::Retry)),
                        t!("workspace.inspector.generation.refresh_preview"),
                    )
                    .disabled(self.saving || self.generation_busy)
                    .with_size(Size::Small)
                    .on_click(cx.listener(|inspector, _, window, cx| {
                        inspector.preview_generation(window, cx);
                    })),
                )
                .child(
                    IconButton::new(
                        "generation-preview-close",
                        Icon::new(concept(Concept::Close)),
                        t!("workspace.inspector.generation.close_preview"),
                    )
                    .with_size(Size::Small)
                    .on_click(cx.listener(|inspector, _, _, cx| {
                        inspector.generation_preview_load =
                            inspector.generation_preview_load.wrapping_add(1);
                        inspector.generation_preview = None;
                        inspector.generation_preview_expanded = false;
                        cx.notify();
                    })),
                );
            let summary = h_flex()
                .w_full()
                .min_w_0()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    typography(
                        div().flex_1().min_w_0().truncate(),
                        TypographyRole::Caption,
                        ComponentSize::Small,
                        cx,
                    )
                    .text_color(theme.colors.text.secondary)
                    .child(status),
                )
                .child(header_actions);
            let body = v_flex()
                .w_full()
                .min_w_0()
                .gap_1()
                .when_some(
                    match preview {
                        GenerationPreview::Ready { prompt_text, .. } => Some(prompt_text.clone()),
                        GenerationPreview::Pending(_) | GenerationPreview::Invalid(_) => None,
                    },
                    |panel, prompt_text| {
                        let prompt_id =
                            format!("generation-compiled-prompt-{}", row.root().as_str());
                        let scroll = persistent_scroll_handle(
                            format!(
                                "generation-compiled-prompt-scroll-handle-{}",
                                row.root().as_str()
                            ),
                            window,
                            cx,
                        );
                        let copy_text = prompt_text.clone();
                        panel.child(
                            v_flex()
                                .w_full()
                                .min_w_0()
                                .gap_1()
                                .child(
                                    h_flex()
                                        .w_full()
                                        .min_w_0()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .child(
                                            typography(
                                                div(),
                                                TypographyRole::Caption,
                                                ComponentSize::Small,
                                                cx,
                                            )
                                            .text_color(theme.colors.text.muted)
                                            .child(t!(
                                                "workspace.inspector.generation.compiled_prompt"
                                            )),
                                        )
                                        .child(
                                            IconButton::new(
                                                "generation-preview-copy-compiled-prompt",
                                                concept(Concept::Copy),
                                                t!(
                                                    "workspace.inspector.generation.copy_compiled_prompt"
                                                ),
                                            )
                                            .with_size(Size::Small)
                                            .confirming(concept(Concept::Copied))
                                            .on_click(move |_, _, cx| {
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    copy_text.clone(),
                                                ));
                                            }),
                                        ),
                                )
                                .child(
                                    Surface::new()
                                        .variant(SurfaceVariant::Inset)
                                        .w_full()
                                        .min_w_0()
                                        .child(
                                            div()
                                                .id(format!(
                                                    "generation-compiled-prompt-scroll-{}",
                                                    row.root().as_str()
                                                ))
                                                .test_support()
                                                .w_full()
                                                .min_w_0()
                                                .max_h(theme.style.space.panel_padding * 10.)
                                                .overflow_y_scroll()
                                                .track_scroll(&scroll)
                                                .on_scroll({
                                                    let scroll = scroll.clone();
                                                    move |event, window, cx| {
                                                        contain_vertical_scroll(
                                                            &scroll, event, window, cx,
                                                        )
                                                    }
                                                })
                                                .child(
                                                    TextView::markdown(
                                                        prompt_id,
                                                        fenced_markdown(&prompt_text),
                                                    )
                                                    .selectable(true)
                                                    .style(compiled_prompt_text_view_style(cx))
                                                    .w_full()
                                                    .min_w_0(),
                                                ),
                                        ),
                                ),
                        )
                    },
                )
                .children(
                    diagnostics
                        .iter()
                        .zip(jump_sources)
                        .map(|(diagnostic, jump_source)| {
                            let detail = diagnostic
                                .expected()
                                .map(str::to_owned)
                                .or_else(|| diagnostic.field().map(str::to_owned));
                            let diagnostic_id = SharedString::from(format!(
                                "generation-preview-{}-{}",
                                diagnostic.code().as_str(),
                                diagnostic.range().start
                            ));
                            InlineAlert::new(diagnostic_id.clone(), format_diagnostic(diagnostic))
                                .tone(if diagnostic.has_error() {
                                    StatusTone::Danger
                                } else {
                                    StatusTone::Warning
                                })
                            .when_some(detail, |alert, detail| alert.detail(detail))
                            .when_some(jump_source, |alert, source| {
                                alert.action(
                                    action_button(
                                        SharedString::from(format!("{diagnostic_id}-jump")),
                                        true,
                                        cx,
                                    )
                                    .label(t!("doc.reference.jump"))
                                    .on_click(cx.listener(
                                        move |inspector, _, window, cx| {
                                            inspector.jump_from_details(source.clone(), window, cx);
                                        },
                                    )),
                                )
                            })
                            .into_any_element()
                        }),
                )
                .when_some(
                    match preview {
                        GenerationPreview::Ready { slots, .. } => {
                            (!slots.is_empty()).then(|| slots.clone())
                        }
                        GenerationPreview::Pending(_) | GenerationPreview::Invalid(_) => None,
                    },
                    |panel, slots| {
                        panel.child(
                            v_flex()
                                .w_full()
                                .min_w_0()
                                .gap_1()
                                .child(
                                    typography(
                                        div(),
                                        TypographyRole::Caption,
                                        ComponentSize::Small,
                                        cx,
                                    )
                                    .text_color(theme.colors.text.muted)
                                    .child(t!("workspace.inspector.generation.slots_title")),
                                )
                                .children(slots.into_iter().map(|slot| {
                                    let role_label = input_role_label(&slot.role);
                                    let concept_icon = preview_slot_concept(
                                        &slot.role,
                                        slot.pending,
                                        slot.transform.is_some(),
                                    );
                                    let thumbnail = match slot.thumbnail_path.as_deref() {
                                        Some(path) => self.local_thumbnail(
                                            format!(
                                                "semantic-preview-thumb-{}-{}-{path}",
                                                row.root().as_str(),
                                                slot.index
                                            ),
                                            slot.source.clone(),
                                            path,
                                            INPUT_THUMBNAIL_WIDTH,
                                            INPUT_THUMBNAIL_ASPECT,
                                            window,
                                            cx,
                                        ),
                                        None => placeholder_thumbnail(
                                            concept_icon,
                                            INPUT_THUMBNAIL_WIDTH,
                                            INPUT_THUMBNAIL_ASPECT,
                                            cx,
                                        ),
                                    };
                                    let jump = slot.jump_source.clone().map(|source| {
                                        action_button_sized(
                                            SharedString::from(format!(
                                                "generation-preview-jump-{}-{}",
                                                row.root().as_str(),
                                                slot.index
                                            )),
                                            true,
                                            Size::Small,
                                            cx,
                                        )
                                        .ghost()
                                        .label(t!("doc.reference.jump"))
                                        .on_click({
                                            let jump_scope = row.scope().clone();
                                            cx.listener(move |_inspector, _, _window, cx| {
                                                cx.emit(SemanticInspectorEvent::JumpToReference {
                                                    source: source.clone(),
                                                    scope: jump_scope.clone(),
                                                });
                                            })
                                        })
                                        .into_any_element()
                                    });
                                    Surface::new()
                                        .variant(SurfaceVariant::Inset)
                                        .padding(theme.style.space.control_gap)
                                        .w_full()
                                        .min_w_0()
                                        .child(
                                            h_flex()
                                                .w_full()
                                                .min_w_0()
                                                .items_center()
                                                .gap_2()
                                                .child(thumbnail)
                                                .child(
                                                    v_flex()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .gap_1()
                                                        .child(
                                                            h_flex()
                                                                .items_center()
                                                                .flex_wrap()
                                                                .gap_1()
                                                                .child(
                                                                    Tag::new()
                                                                        .outline()
                                                                        .with_size(Size::XSmall)
                                                                        .child(SharedString::from(
                                                                            role_label,
                                                                        )),
                                                                )
                                                                .when_some(
                                                                    slot.transform.clone(),
                                                                    |row, transform| {
                                                                        row.child(
                                                                            Tag::new()
                                                                                .with_size(
                                                                                    Size::XSmall,
                                                                                )
                                                                                .child(
                                                                                    SharedString::from(
                                                                                        transform,
                                                                                    ),
                                                                                ),
                                                                        )
                                                                    },
                                                                )
                                                                .when(slot.pending, |row| {
                                                                    row.child(
                                                                        Tag::new()
                                                                            .with_size(
                                                                                Size::XSmall,
                                                                            )
                                                                            .child(
                                                                                SharedString::from(
                                                                                    t!(
                                                                                        "workspace.inspector.generation.slot_pending"
                                                                                    )
                                                                                    .into_owned(),
                                                                                ),
                                                                            ),
                                                                    )
                                                                }),
                                                        )
                                                        .child(
                                                            typography(
                                                                div().truncate(),
                                                                TypographyRole::Metadata,
                                                                Size::Small,
                                                                cx,
                                                            )
                                                            .child(SharedString::from(
                                                                slot.source.clone(),
                                                            )),
                                                        ),
                                                )
                                                .when_some(jump, |row, jump| row.child(jump)),
                                        )
                                        .into_any_element()
                                })),
                        )
                    },
                );
            Disclosure::new("semantic-generation-compile-preview")
                .with_size(ComponentSize::Small)
                .expanded(self.generation_preview_expanded)
                .summary(summary)
                .on_change(cx.listener(|inspector, expanded, window, cx| {
                    if *expanded {
                        inspector.generation_preview_expanded = true;
                        inspector.preview_generation(window, cx);
                    } else {
                        inspector.generation_preview_expanded = false;
                        window.refresh();
                        cx.notify();
                    }
                }))
                .child(body)
                .into_any_element()
        });
        let warning = recipe_warning;
        let missing_warning = warning == Some(GenerationWarningKind::MissingModel);
        let unavailable_warning = if model_unavailable_warning {
            self.generation_schema_error.clone()
        } else {
            None
        };
        let provider_placeholder = if self.generation_choices_loading {
            t!("workspace.inspector.generation.models_loading").into_owned()
        } else {
            t!("workspace.inspector.generation.provider_placeholder").into_owned()
        };
        let model_placeholder = if self.generation_choices_loading {
            t!("workspace.inspector.generation.models_loading").into_owned()
        } else {
            t!("workspace.inspector.generation.model_placeholder").into_owned()
        };
        let select_enabled =
            !self.saving && !self.generation_busy && !self.generation_choices_loading;
        let schema_count = self
            .generation_schema
            .as_ref()
            .map(|schema| schema.parameters().len())
            .filter(|count| *count > 0);
        let prompt_hint = t!(
            "workspace.inspector.generation.prompt_hint_short",
            shortcut = crate::platform::enter_shortcut_label()
        )
        .into_owned();
        let recipe_dirty = self.generation_recipe_dirty(cx);
        let params_body = if title_card_model {
            self.title_card_params_body(
                row,
                snapshot,
                title_card_editor_element,
                window,
                cx,
            )
        } else {
            self.generation_params_content(
                self.generation_schema.as_ref(),
                self.generation_schema_loading,
                &self.generation_param_inputs,
                &self.params_input,
                &self.incompatible_params,
                ParameterFormTarget::Saved,
                self.generation_advanced_params_expanded,
                self.saving,
                window,
                cx,
            )
        };
        v_flex()
            .id("semantic-generation-form")
            .test_support()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.section_gap)
            .when_some(running_banner, |panel, banner| panel.child(banner))
            .when_some(source_link, |panel, link| panel.child(link))
            .when_some(output_block, |panel, output| panel.child(output))
            .when(!title_card_model, |panel| {
                panel.child(
                Field::new(t!("workspace.inspector.generation.prompt")).child(
                    v_flex()
                        .w_full()
                        .min_w_0()
                        .gap_1()
                        .capture_key_down(cx.listener(
                            |inspector, event: &KeyDownEvent, window, cx| {
                                if inspector.handle_prompt_key(event, window, cx) {
                                    cx.stop_propagation();
                                }
                            },
                        ))
                        .when_some(prompt_editor_element, |panel, editor| panel.child(editor))
                        .when_some(picker, |panel, picker| panel.child(picker))
                        .when_some(proposal_actions, |panel, actions| panel.child(actions))
                        .child(
                            v_flex()
                                .w_full()
                                .min_w_0()
                                .gap(theme.style.space.control_gap)
                                .child(
                                    typography(
                                        div().w_full(),
                                        TypographyRole::Caption,
                                        ComponentSize::Small,
                                        cx,
                                    )
                                    .text_color(theme.colors.text.muted)
                                    .child(prompt_hint),
                                )
                                .child(
                                    h_flex()
                                        .w_full()
                                        .min_w_0()
                                        .flex_wrap()
                                        .items_center()
                                        .justify_end()
                                        .gap(theme.style.space.control_gap)
                                        .child(
                                            action_button(
                                                "generation-toggle-prompt-height",
                                                !self.saving,
                                                cx,
                                            )
                                            .ghost()
                                            .label(if self.prompt_editor_expanded {
                                                t!("workspace.inspector.generation.collapse_prompt")
                                                    .into_owned()
                                            } else {
                                                t!("workspace.inspector.generation.expand_prompt")
                                                    .into_owned()
                                            })
                                            .on_click(cx.listener(
                                                |inspector, _, window, cx| {
                                                    inspector.prompt_editor_expanded =
                                                        !inspector.prompt_editor_expanded;
                                                    window.refresh();
                                                    cx.notify();
                                                },
                                            )),
                                        )
                                        .child({
                                            let ai_help_open = self.prompt_help_bar.is_some();
                                            let ai_help_enabled = !row.generation_locked()
                                                && !self.saving
                                                && !self.generation_busy;
                                            let reason = if row.generation_locked() {
                                                Some(SharedString::from(
                                                    t!("workspace.inspector.prompt_help.locked_reason")
                                                        .into_owned(),
                                                ))
                                            } else if self.saving || self.generation_busy {
                                                Some(SharedString::from(
                                                    t!("workspace.inspector.prompt_help.busy_reason")
                                                        .into_owned(),
                                                ))
                                            } else {
                                                None
                                            };
                                            let mut button = action_button_sized(
                                                "generation-ai-help",
                                                ai_help_enabled,
                                                Size::Small,
                                                cx,
                                            )
                                            .label(
                                                t!("workspace.inspector.prompt_help.action")
                                                    .into_owned(),
                                            )
                                            .aria_expanded(ai_help_open)
                                            .on_click(cx.listener(
                                                |inspector, _, window, cx| {
                                                    inspector.toggle_prompt_help(window, cx);
                                                },
                                            ));
                                            button = if ai_help_open {
                                                button.secondary()
                                            } else {
                                                button.ghost()
                                            };
                                            if let Some(reason) = reason {
                                                button = button.tooltip(reason);
                                            }
                                            button
                                        })
                                        .child({
                                            let mut save = action_button_sized(
                                                "generation-apply-recipe",
                                                !self.saving && !self.generation_busy,
                                                Size::Small,
                                                cx,
                                            )
                                            .label(t!("workspace.inspector.generation.apply"))
                                            .on_click(
                                                cx.listener(|inspector, _, window, cx| {
                                                    inspector.apply_generation_edits(window, cx);
                                                }),
                                            );
                                            if recipe_dirty {
                                                save = save.primary();
                                            }
                                            save
                                        })
                                        .child(
                                            action_button_sized(
                                                "generation-preview",
                                                !self.saving && !self.generation_busy,
                                                Size::Small,
                                                cx,
                                            )
                                            .label(if self.generation_preview_expanded {
                                                t!("workspace.inspector.generation.hide_preview")
                                                    .into_owned()
                                            } else {
                                                t!("workspace.inspector.generation.preview")
                                                    .into_owned()
                                            })
                                            .on_click(
                                                cx.listener(|inspector, _, window, cx| {
                                                    inspector.toggle_preview_generation(window, cx);
                                                }),
                                            ),
                                        ),
                                ),
                        )
                        .when_some(self.prompt_help_bar.clone(), |panel, bar| panel.child(bar))
                        .when_some(preview, |panel, preview| panel.child(preview)),
                ),
            )
            })
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap(theme.style.space.field_gap)
                    .child({
                        let provider_tip = SharedString::from(
                            self.generation_recipe
                                .as_ref()
                                .map(|recipe| recipe.provider.clone())
                                .unwrap_or_default(),
                        );
                        Field::new(t!("workspace.inspector.generation.provider")).child(
                            div()
                                .id("generation-provider-field")
                                .w_full()
                                .when(!provider_tip.is_empty(), move |field| {
                                    field.tooltip(move |window, cx| {
                                        Tooltip::new(provider_tip.clone()).build(window, cx)
                                    })
                                })
                                .child(
                                    SelectField::new(&self.provider_select)
                                        .placeholder(provider_placeholder)
                                        .accessibility_label(
                                            t!("workspace.inspector.generation.provider")
                                                .into_owned(),
                                        )
                                        .disabled(!select_enabled)
                                        .w_full(),
                                ),
                        )
                    })
                    .child({
                        let model_tip = SharedString::from(
                            self.generation_recipe
                                .as_ref()
                                .map(|recipe| recipe.model.clone())
                                .unwrap_or_default(),
                        );
                        Field::new(t!("workspace.inspector.generation.model")).child(
                            div()
                                .id("generation-model-field")
                                .w_full()
                                .when(!model_tip.is_empty(), move |field| {
                                    field.tooltip(move |window, cx| {
                                        Tooltip::new(model_tip.clone()).build(window, cx)
                                    })
                                })
                                .child(
                                    SelectField::new(&self.model_select)
                                        .placeholder(model_placeholder)
                                        .accessibility_label(
                                            t!("workspace.inspector.generation.model")
                                                .into_owned(),
                                        )
                                        .disabled(
                                            !(select_enabled
                                                && self
                                                    .generation_recipe
                                                    .as_ref()
                                                    .is_some_and(|recipe| {
                                                        !recipe.provider.trim().is_empty()
                                                    })),
                                        )
                                        .w_full(),
                                ),
                        )
                    })
                    .when(missing_warning, |panel| {
                        panel.child(
                            InlineAlert::new(
                                "generation-missing-default-model",
                                t!("workspace.inspector.missing_default_model_title"),
                            )
                            .tone(StatusTone::Warning)
                            .detail(t!("workspace.inspector.missing_default_model_body")),
                        )
                    })
                    .when_some(unavailable_warning, |panel, error| {
                        panel.child(
                            InlineAlert::new("generation-schema-error", error)
                                .tone(StatusTone::Warning),
                        )
                    }),
            )
            .when(!title_card_model, |panel| {
                panel.child(Field::new(t!("workspace.inspector.inputs.title")).child(inputs_panel))
            })
            .when_some(sequence_panel, |panel, sequence_panel| {
                panel.child(
                    Field::new(t!("workspace.inspector.sequence.title"))
                        .child(sequence_panel),
                )
            })
            .child(
                Disclosure::new("semantic-generation-params")
                    .with_size(size)
                    .expanded(self.generation_params_expanded)
                    .summary(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                typography(div(), TypographyRole::Caption, size, cx)
                                    .text_color(theme.colors.text.secondary)
                                    .child(t!("workspace.inspector.generation.params")),
                            )
                            .when_some(schema_count, |row, count| {
                                row.child(
                                    typography(
                                        div(),
                                        TypographyRole::Caption,
                                        ComponentSize::Small,
                                        cx,
                                    )
                                    .text_color(theme.colors.text.muted)
                                    .child(crate::format::integer(count as i64)),
                                )
                            }),
                    )
                    .on_change(cx.listener(|inspector, expanded, window, cx| {
                        inspector.generation_params_expanded = *expanded;
                        window.refresh();
                        cx.notify();
                    }))
                    .child(params_body),
            )
            .when(self.generation_busy, |panel| {
                panel.child(
                    typography(div(), TypographyRole::Caption, ComponentSize::Small, cx)
                        .text_color(theme.colors.text.muted)
                        .child(t!("workspace.inspector.generation.saving")),
                )
            })
            .when_some(self.generation_error.clone(), |panel, error| {
                panel.child(
                    InlineAlert::new("generation-recipe-error", error).tone(StatusTone::Danger),
                )
            })
            .into_any_element()
    }

    fn title_card_preview_section(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let aspect = self.title_card_aspect(cx);
        let state = self.title_card_preview.clone().unwrap_or_default();
        if let Some(error) = state.error.as_ref() {
            return self.title_card_preview_error_frame(error, cx);
        }
        let mut container = div()
            .id("title-card-preview")
            .test_support()
            .relative()
            .w_full()
            .min_w_0()
            .min_h(theme.style.space.row_height * 4.)
            .rounded(theme.style.radius.md)
            .overflow_hidden()
            .border(theme.style.border.width)
            .border_color(theme.colors.border.subtle)
            .bg(theme.colors.surface.sunken);
        let frame = if let Some(path) = state.path.as_ref() {
            let request = self.title_card_preview_request(window, cx);
            let presentation = request.as_ref().map(|request| {
                semantic_thumbnail_presentation(request, &self.thumbnails, &self.extraction, cx)
            });
            let media = MediaFrame::new(
                SharedString::from("title-card-preview-frame"),
                MediaSource::LocalFile(path.clone()),
            )
            .asset_type(app::AssetType::Image)
            .fit(MediaFit::Contain)
            .aspect(Some(aspect))
            .show_state_copy(false)
            .show_state_icon(false)
            .when_some(presentation, |frame, presentation| {
                frame.presentation(presentation)
            });
            div()
                .w_full()
                .min_w_0()
                .when(state.loading, |frame| {
                    frame.opacity(theme.style.disabled_opacity())
                })
                .child(media)
                .into_any_element()
        } else {
            MediaFrame::new(
                SharedString::from("title-card-preview-placeholder"),
                MediaSource::Placeholder(MediaState::Loading),
            )
            .asset_type(app::AssetType::Image)
            .fit(MediaFit::Contain)
            .aspect(Some(aspect))
            .show_state_copy(false)
            .show_state_icon(false)
            .into_any_element()
        };
        container = container.child(frame);
        if state.loading {
            container = container.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Spinner::new()),
            );
            container = container.child(
                div()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .right_0()
                    .flex()
                    .justify_center()
                    .pb(theme.style.space.control_gap)
                    .child({
                        let loading_key = if state.path.is_some() {
                            "title_card.preview.updating"
                        } else {
                            "title_card.preview.loading"
                        };
                        typography(div(), TypographyRole::Caption, ComponentSize::Small, cx)
                            .text_color(theme.colors.text.secondary)
                            .child(t!(loading_key))
                    }),
            );
        } else if state.path.is_none() {
            container = container.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        typography(div(), TypographyRole::Caption, ComponentSize::Small, cx)
                            .text_color(theme.colors.text.muted)
                            .child(t!("title_card.preview.empty")),
                    ),
            );
        }
        container.into_any_element()
    }

    fn title_card_preview_error_frame(
        &self,
        error: &TitleCardPreviewError,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let mut actions = h_flex()
            .flex_wrap()
            .items_center()
            .justify_center()
            .gap(theme.style.space.control_gap);
        if title_card_preview_error_opens_settings(&error.code) {
            actions = actions.child(
                action_button_sized(
                    "title-card-preview-settings",
                    true,
                    ComponentSize::Small,
                    cx,
                )
                .label(t!("title_card.preview.open_settings"))
                .on_click(cx.listener(|_, _, _, cx| {
                    cx.emit(SemanticInspectorEvent::OpenFfmpegSettings);
                })),
            );
        }
        actions = actions.child(
            action_button_sized("title-card-preview-retry", true, ComponentSize::Small, cx)
                .label(t!("title_card.preview.retry"))
                .primary()
                .on_click(cx.listener(|inspector, _, window, cx| {
                    inspector.request_title_card_preview(window, cx);
                })),
        );
        div()
            .id("title-card-preview")
            .test_support()
            .w_full()
            .min_w_0()
            .min_h(theme.style.space.row_height * 4.)
            .rounded(theme.style.radius.md)
            .overflow_hidden()
            .border(theme.style.border.width)
            .border_color(theme.colors.border.subtle)
            .bg(theme.colors.surface.sunken)
            .flex()
            .items_center()
            .justify_center()
            .p(theme.style.space.control_gap)
            .child(
                v_flex()
                    .id("title-card-preview-error")
                    .test_support()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .justify_center()
                    .gap(theme.style.space.field_detail_gap)
                    .max_w_full()
                    .child(
                        Icon::new(status(StatusTone::Warning))
                            .with_size(Size::Small)
                            .text_color(theme.colors.status.warning),
                    )
                    .child(
                        typography(
                            div().w_full().text_center(),
                            TypographyRole::Control,
                            ComponentSize::Small,
                            cx,
                        )
                        .text_color(theme.colors.text.primary)
                        .child(t!("title_card.preview.error_title")),
                    )
                    .child(
                        typography(
                            div().w_full().text_center(),
                            TypographyRole::Caption,
                            ComponentSize::Small,
                            cx,
                        )
                        .text_color(theme.colors.text.secondary)
                        .child(error.message.clone()),
                    )
                    .when_some(error.detail.clone(), |column, detail| {
                        column.child(
                            typography(
                                div().w_full().text_center(),
                                TypographyRole::Caption,
                                ComponentSize::Small,
                                cx,
                            )
                            .text_color(theme.colors.text.muted)
                            .child(SharedString::from(format!("\"{}\"", detail))),
                        )
                    })
                    .child(actions),
            )
            .into_any_element()
    }

    fn title_card_control_error(&self, key: &str, cx: &App) -> Option<SharedString> {
        let value = self.title_card_current_value(key, cx);
        let kind = if matches!(key, "text_color" | "background_color") {
            TitleCardFieldKind::Color
        } else {
            TitleCardFieldKind::Other
        };
        self.title_card_field_error(key, &value, kind, cx)
    }

    fn title_card_options(&self, key: &str, defaults: &[&str]) -> Vec<String> {
        if let Some(field) = self.title_card_schema_field(key)
            && !field.allowed_values().is_empty()
        {
            return field.allowed_values().to_vec();
        }
        defaults.iter().map(|value| (*value).to_owned()).collect()
    }

    fn title_card_selected_value(
        &self,
        key: &str,
        options: &[String],
        cx: &App,
    ) -> String {
        let current = self
            .generation_param_inputs
            .get(key)
            .map(|input| input.read(cx).value().trim().to_owned())
            .unwrap_or_default();
        if !current.is_empty() {
            return current;
        }
        let fallback = if key == "ratio" {
            Some(self.title_card_default_ratio(cx))
        } else {
            self.title_card_schema_field(key)
                .and_then(|field| field.default_value())
                .map(str::to_owned)
        };
        fallback
            .filter(|value| options.iter().any(|option| option == value))
            .or_else(|| options.first().cloned())
            .unwrap_or_default()
    }

    fn title_card_segmented_control(
        &self,
        key: &str,
        defaults: &[&str],
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let input = self.title_card_input(key)?;
        let options = self.title_card_options(key, defaults);
        let selected = self.title_card_selected_value(key, &options, cx);
        let id = format!("title-card-param-{key}");
        let mut control = SegmentedControl::new(
            SharedString::from(format!("{id}-segmented-control")),
            selected,
        )
        .with_size(ComponentSize::Small)
        .full_width(true);
        for value in &options {
            control = control.item(
                SegmentedItem::text(
                    value.clone(),
                    SharedString::from(title_card_option_label(key, value)),
                )
                .id(SharedString::from(format!("{id}-option-{value}"))),
            );
        }
        let panel = cx.weak_entity();
        let input_for_change = input.clone();
        let control = control.disabled(!enabled).on_change(move |value, window, cx| {
            input_for_change.update(cx, |input, cx| {
                input.set_value(value.clone(), window, cx);
            });
            if let Some(panel) = panel.upgrade() {
                panel.update(cx, |inspector, cx| {
                    inspector.title_card_parameter_changed(window, cx);
                });
            }
        });
        Some(
            div()
                .id(SharedString::from(id))
                .test_support()
                .w_full()
                .min_w_0()
                .child(control)
                .into_any_element(),
        )
    }

    fn title_card_menu_control(
        &self,
        key: &str,
        defaults: &[&str],
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let input = self.title_card_input(key)?;
        let options = self.title_card_options(key, defaults);
        let current = self.title_card_selected_value(key, &options, cx);
        let id = format!("title-card-param-{key}");
        let key_for_menu = key.to_owned();
        let current_for_menu = current.clone();
        let panel = cx.weak_entity();
        let input_for_menu = input.clone();
        let control = SelectTrigger::new(SharedString::from(format!("{id}-trigger")))
            .with_size(ComponentSize::Small)
            .disabled(!enabled)
            .accessibility_label(title_card_field_label(key))
            .label(SharedString::from(title_card_option_label(key, &current)))
            .w_full()
            .dropdown_menu(move |menu, _, cx| {
                let key = key_for_menu.clone();
                options.iter().fold(menu, |menu, value| {
                    let selected = value == &current_for_menu;
                    let input = input_for_menu.clone();
                    let panel = panel.clone();
                    let value_for_click = value.clone();
                    let key_for_label = key.clone();
                    menu.item(
                        check_menu_item(
                            title_card_option_label(&key_for_label, value),
                            selected,
                            None,
                            cx,
                        )
                        .on_click(move |_, window, cx| {
                            input.update(cx, |input, cx| {
                                input.set_value(value_for_click.clone(), window, cx);
                            });
                            if let Some(panel) = panel.upgrade() {
                                panel.update(cx, |inspector, cx| {
                                    inspector.title_card_parameter_changed(window, cx);
                                });
                            }
                        }),
                    )
                })
            });
        Some(
            div()
                .id(SharedString::from(id))
                .test_support()
                .w_full()
                .min_w_0()
                .child(control)
                .into_any_element(),
        )
    }

    fn title_card_number_control(
        &self,
        key: &str,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let input = self.title_card_input(key)?;
        let error = self.title_card_control_error(key, cx);
        let control = NumberField::new(&input)
            .with_size(ComponentSize::Small)
            .suffix(SharedString::from(t!("title_card.unit.seconds").into_owned()))
            .invalid(error.is_some())
            .aria_label(title_card_field_label(key))
            .disabled(!enabled)
            .w_full();
        Some(
            div()
                .id(SharedString::from(format!("title-card-param-{key}")))
                .test_support()
                .w_full()
                .min_w_0()
                .child(control)
                .into_any_element(),
        )
    }

    fn title_card_switch_control(
        &self,
        key: &str,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let input = self.title_card_input(key)?;
        let checked = input.read(cx).value().trim() == "true";
        let panel = cx.weak_entity();
        let input_for_change = input.clone();
        let id = format!("title-card-param-{key}");
        let label = title_card_field_label(key);
        let control = SwitchField::new(SharedString::from(format!("{id}-switch")), checked)
            .label(label.clone())
            .description(t!("title_card.field.text_fade_hint").into_owned())
            .accessibility_label(label)
            .with_size(ComponentSize::Small)
            .divider(false)
            .disabled(!enabled)
            .on_change(move |checked, window, cx| {
                input_for_change.update(cx, |input, cx| {
                    input.set_value(if *checked { "true" } else { "false" }, window, cx);
                });
                if let Some(panel) = panel.upgrade() {
                    panel.update(cx, |inspector, cx| {
                        inspector.title_card_parameter_changed(window, cx);
                    });
                }
            });
        Some(
            div()
                .id(SharedString::from(id))
                .test_support()
                .w_full()
                .min_w_0()
                .child(control)
                .into_any_element(),
        )
    }

    fn title_card_color_control(
        &self,
        key: &str,
        presets: &[u32],
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let theme = cx.global::<AppTheme>().clone();
        let input = self.title_card_input(key)?;
        let error = self.title_card_control_error(key, cx);
        let label = title_card_field_label(key);
        let raw = input.read(cx).value().trim().to_owned();
        let preview_color =
            parse_title_card_color(&raw).unwrap_or(theme.colors.border.default);
        let id = format!("title-card-param-{key}");
        let panel = cx.weak_entity();
        let preview = ColorSwatch::new(
            SharedString::from(format!("{id}-preview")),
            preview_color,
            label.clone(),
        )
        .preview_only(true)
        .with_size(ComponentSize::Small);
        let hex_input = InputField::new(&input)
            .with_size(ComponentSize::Small)
            .invalid(error.is_some())
            .disabled(!enabled)
            .aria_label(label)
            .w_full();
        let mut preset_row = h_flex()
            .w_full()
            .min_w_0()
            .flex_wrap()
            .items_center()
            .gap(theme.style.space.control_gap);
        for (index, value) in presets.iter().copied().enumerate() {
            let hex = title_card_hex(value);
            let swatch_color =
                parse_title_card_color(&hex).unwrap_or(theme.colors.border.default);
            let selected = normalize_title_card_color(&raw)
                .is_some_and(|current| current.eq_ignore_ascii_case(&hex));
            let aria_label = SharedString::from(
                t!("title_card.swatch.use", color = hex.clone()).into_owned(),
            );
            let input_for_click = input.clone();
            let panel = panel.clone();
            let hex_for_click = hex.clone();
            preset_row = preset_row.child(
                ColorSwatch::new(
                    SharedString::from(format!("{id}-preset-{index}")),
                    swatch_color,
                    aria_label,
                )
                .with_size(ComponentSize::Small)
                .selected(selected)
                .disabled(!enabled)
                .on_click(move |_, window, cx| {
                    input_for_click.update(cx, |input, cx| {
                        input.set_value(hex_for_click.clone(), window, cx);
                    });
                    if let Some(panel) = panel.upgrade() {
                        panel.update(cx, |inspector, cx| {
                            inspector.title_card_parameter_changed(window, cx);
                        });
                    }
                }),
            );
        }
        Some(
            div()
                .id(SharedString::from(format!("title-card-param-{key}")))
                .test_support()
                .w_full()
                .min_w_0()
                .child(
                    v_flex()
                        .w_full()
                        .min_w_0()
                        .gap(theme.style.space.field_detail_gap)
                        .child(
                            h_flex()
                                .w_full()
                                .min_w_0()
                                .items_center()
                                .gap(theme.style.space.control_gap)
                                .child(preview)
                                .child(div().flex_1().min_w_0().child(hex_input)),
                        )
                        .child(preset_row),
                )
                .into_any_element(),
        )
    }

    fn title_card_font_control(
        &self,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let input = self.title_card_input("font")?;
        let error = self.title_card_control_error("font", cx);
        let label = title_card_field_label("font");
        let control = InputField::new(&input)
            .with_size(ComponentSize::Small)
            .invalid(error.is_some())
            .disabled(!enabled)
            .aria_label(label)
            .w_full();
        Some(
            div()
                .id("title-card-param-font")
                .test_support()
                .w_full()
                .min_w_0()
                .child(control)
                .into_any_element(),
        )
    }

    fn title_card_picture_section(
        &self,
        row: &app::SymbolRow,
        snapshot: &app::SemanticSnapshot,
        enabled: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let bindings = generation_input_bindings(snapshot, row);
        let first_frame_index = bindings
            .iter()
            .position(|binding| binding.role() == "first-frame");
        let mut items = Vec::new();
        if let Some(index) = first_frame_index
            && let Some(binding) = bindings.get(index)
        {
            let background_label = t!("title_card.field.background").into_owned();
            items.push(self.generation_input_row(
                row,
                snapshot,
                index,
                binding,
                Some(background_label.as_str()),
                window,
                cx,
            ));
        } else {
            let add_button = action_button_sized(
                "title-card-add-background",
                enabled,
                ComponentSize::Small,
                cx,
            )
            .label(t!("title_card.field.add_background"))
            .on_click(cx.listener(|inspector, _, window, cx| {
                inspector.open_input_picker_dialog("first-frame".to_owned(), window, cx);
            }));
            let empty_slot = Surface::new()
                .variant(SurfaceVariant::Inset)
                .padding(theme.style.space.control_gap)
                .w_full()
                .min_w_0()
                .child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .items_center()
                        .gap(theme.style.space.control_gap)
                        .child(
                            Icon::new(concept(Concept::Image))
                                .with_size(Size::Small)
                                .text_color(theme.colors.text.muted),
                        )
                        .child(
                            typography(
                                div().flex_1().min_w_0().whitespace_normal(),
                                TypographyRole::Caption,
                                ComponentSize::Small,
                                cx,
                            )
                            .text_color(theme.colors.text.muted)
                            .child(t!("title_card.field.background_empty")),
                        )
                        .child(add_button),
                )
                .into_any_element();
            items.push(title_card_labeled_field("background", empty_slot, None));
        }
        if let Some(control) = self.title_card_segmented_control(
            "fit",
            &["cover", "contain"],
            enabled,
            cx,
        ) {
            items.push(title_card_labeled_field(
                "fit",
                control,
                self.title_card_control_error("fit", cx),
            ));
        }
        if let Some(control) = self.title_card_segmented_control(
            "look",
            &["none", "dim", "mono", "sepia", "blur"],
            enabled,
            cx,
        ) {
            items.push(title_card_labeled_field(
                "look",
                control,
                self.title_card_control_error("look", cx),
            ));
        }
        if let Some(control) = self.title_card_color_control(
            "background_color",
            &TITLE_CARD_BACKGROUND_PRESETS,
            enabled,
            cx,
        ) {
            items.push(title_card_labeled_field(
                "background_color",
                control,
                self.title_card_control_error("background_color", cx),
            ));
        }
        if let Some(control) = self.title_card_segmented_control(
            "motion",
            &["static", "push-in", "pull-out", "pan-left", "pan-right"],
            enabled,
            cx,
        ) {
            items.push(title_card_labeled_field(
                "motion",
                control,
                self.title_card_control_error("motion", cx),
            ));
        }
        let mut section = FormSection::new("title-card-group-picture")
            .title(t!("title_card.section.picture").into_owned());
        for item in items {
            section = section.child(item);
        }
        section.into_any_element()
    }

    fn title_card_params_body(
        &self,
        row: &app::SymbolRow,
        snapshot: &app::SemanticSnapshot,
        editor: Option<AnyElement>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let enabled = !self.saving && !self.generation_busy;
        let preview = self.title_card_preview_section(window, cx);

        let mut text_items = Vec::new();
        if let Some(editor) = editor {
            let mut save = action_button_sized(
                "title-card-save",
                !self.saving && !self.generation_busy,
                ComponentSize::Small,
                cx,
            )
            .label(t!("title_card.action.save"))
            .on_click(cx.listener(|inspector, _, window, cx| {
                inspector.apply_generation_edits(window, cx);
            }));
            if self.generation_recipe_dirty(cx) {
                save = save.primary();
            }
            let controls = v_flex()
                .w_full()
                .min_w_0()
                .gap(theme.style.space.control_gap)
                .capture_key_down(cx.listener(
                    |inspector, event: &KeyDownEvent, window, cx| {
                        if inspector.handle_prompt_key(event, window, cx) {
                            cx.stop_propagation();
                        }
                    },
                ))
                .child(editor)
                .child(h_flex().w_full().min_w_0().justify_end().child(save));
            text_items.push(
                Field::new(title_card_field_label("prompt"))
                    .description(t!("title_card.field.prompt_hint").into_owned())
                    .child(
                        div()
                            .id("title-card-text-field")
                            .test_support()
                            .w_full()
                            .min_w_0()
                            .child(controls),
                    )
                    .into_any_element(),
            );
        }
        if let Some(control) = self.title_card_segmented_control(
            "layout",
            &["center", "lower-third", "top-left", "bottom-left", "none"],
            enabled,
            cx,
        ) {
            text_items.push(title_card_labeled_field(
                "layout",
                control,
                self.title_card_control_error("layout", cx),
            ));
        }
        if let Some(control) = self.title_card_menu_control(
            "font_size",
            &["small", "medium", "large", "xlarge"],
            enabled,
            cx,
        ) {
            text_items.push(title_card_labeled_field(
                "font_size",
                control,
                self.title_card_control_error("font_size", cx),
            ));
        }
        if let Some(control) = self.title_card_color_control(
            "text_color",
            &TITLE_CARD_TEXT_PRESETS,
            enabled,
            cx,
        ) {
            text_items.push(title_card_labeled_field(
                "text_color",
                control,
                self.title_card_control_error("text_color", cx),
            ));
        }
        if let Some(control) = self.title_card_segmented_control(
            "text_style",
            &["plain", "shadow", "box"],
            enabled,
            cx,
        ) {
            text_items.push(title_card_labeled_field(
                "text_style",
                control,
                self.title_card_control_error("text_style", cx),
            ));
        }
        if let Some(control) = self.title_card_switch_control("text_fade", enabled, cx) {
            text_items.push(control);
        }
        if let Some(control) = self.title_card_font_control(enabled, cx) {
            text_items.push(title_card_labeled_field(
                "font",
                control,
                self.title_card_control_error("font", cx),
            ));
        }
        let mut text_section = FormSection::new("title-card-group-text")
            .title(t!("title_card.section.text").into_owned());
        for item in text_items {
            text_section = text_section.child(item);
        }

        let picture_section = self.title_card_picture_section(row, snapshot, enabled, window, cx);

        let mut timing_items = Vec::new();
        if let Some(control) = self.title_card_number_control("duration", enabled, cx) {
            timing_items.push(title_card_labeled_field(
                "duration",
                control,
                self.title_card_control_error("duration", cx),
            ));
        }
        let mut fade_items = Vec::new();
        if let Some(control) = self.title_card_number_control("fade_in", enabled, cx) {
            fade_items.push(title_card_labeled_field(
                "fade_in",
                control,
                self.title_card_control_error("fade_in", cx),
            ));
        }
        if let Some(control) = self.title_card_number_control("fade_out", enabled, cx) {
            fade_items.push(title_card_labeled_field(
                "fade_out",
                control,
                self.title_card_control_error("fade_out", cx),
            ));
        }
        if !fade_items.is_empty() {
            let mut row = FieldRow::new();
            for item in fade_items {
                row = row.child(item);
            }
            timing_items.push(row.into_any_element());
        }
        let mut timing_section = FormSection::new("title-card-group-timing")
            .title(t!("title_card.section.timing").into_owned());
        for item in timing_items {
            timing_section = timing_section.child(item);
        }

        let mut output_items = Vec::new();
        if let Some(control) = self.title_card_menu_control(
            "ratio",
            &["16:9", "9:16", "1:1", "4:3", "21:9"],
            enabled,
            cx,
        ) {
            output_items.push(title_card_labeled_field(
                "ratio",
                control,
                self.title_card_control_error("ratio", cx),
            ));
        }
        let mut size_items = Vec::new();
        if let Some(control) =
            self.title_card_menu_control("resolution", &["720p", "1080p", "4k"], enabled, cx)
        {
            size_items.push(title_card_labeled_field(
                "resolution",
                control,
                self.title_card_control_error("resolution", cx),
            ));
        }
        if let Some(control) =
            self.title_card_menu_control("fps", &["24", "25", "30"], enabled, cx)
        {
            size_items.push(title_card_labeled_field(
                "fps",
                control,
                self.title_card_control_error("fps", cx),
            ));
        }
        if !size_items.is_empty() {
            let mut row = FieldRow::new();
            for item in size_items {
                row = row.child(item);
            }
            output_items.push(row.into_any_element());
        }
        let mut output_section = FormSection::new("title-card-group-output")
            .title(t!("title_card.section.output").into_owned());
        for item in output_items {
            output_section = output_section.child(item);
        }

        v_flex()
            .id("title-card-parameters")
            .test_support()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.section_gap)
            .child(preview)
            .child(text_section)
            .child(picture_section)
            .child(timing_section)
            .child(output_section)
            .into_any_element()
    }

    fn generation_params_content(
        &self,
        schema: Option<&app::SemanticModelSchema>,
        schema_loading: bool,
        inputs: &BTreeMap<String, Entity<InputState>>,
        raw_input: &Entity<TextareaState>,
        incompatible: &BTreeSet<String>,
        target: ParameterFormTarget,
        advanced_expanded: bool,
        disabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let show_schema_fields = schema.is_some_and(|schema| !schema.parameters().is_empty());
        let id_prefix = match target {
            ParameterFormTarget::Saved => "semantic-generation-param",
            ParameterFormTarget::Scratch => "semantic-scratch-generation-param",
        };
        let advanced_label = SharedString::from(if show_schema_fields {
            t!("workspace.inspector.generation.advanced_params").into_owned()
        } else {
            t!("workspace.inspector.generation.params").into_owned()
        });
        let hint = SharedString::from(t!("workspace.inspector.generation.params_hint").into_owned());
        let freeform_id = match target {
            ParameterFormTarget::Saved => "semantic-generation-params-freeform",
            ParameterFormTarget::Scratch => "semantic-scratch-generation-params-freeform",
        };
        let freeform = v_flex()
            .id(freeform_id)
            .test_support()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.field_detail_gap)
            .child(
                TextareaField::new(raw_input)
                    .disabled(disabled)
                    .aria_label(advanced_label.clone())
                    .w_full(),
            )
            .child(
                typography(div(), TypographyRole::Caption, ComponentSize::Small, cx)
                    .text_color(theme.colors.text.muted)
                    .child(hint),
            )
            .into_any_element();
        let mut panel = v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.field_gap);
        if schema_loading {
            panel = panel.child(
                typography(div(), TypographyRole::Caption, ComponentSize::Small, cx)
                    .text_color(theme.colors.text.muted)
                    .child(t!("workspace.inspector.generation.schema_loading")),
            );
        }
        if show_schema_fields {
            if let Some(schema) = schema {
                let rows = schema
                    .parameters()
                    .iter()
                    .map(|field| {
                        let input = inputs.get(field.key()).cloned();
                        let incompatible_field = incompatible.contains(field.key());
                        let current = input
                            .as_ref()
                            .map(|input| input.read(cx).value().trim().to_owned())
                            .unwrap_or_else(|| {
                                field.default_value().unwrap_or_default().to_owned()
                            });
                        let invalid_value = !parameter_value_compatible(field, &current);
                        let error_message = invalid_value
                            .then(|| SharedString::from(parameter_invalid_message(field, &current)));
                        let control_kind =
                            parameter_control(field.value_type(), field.allowed_values());
                        let details = schema_details(field, control_kind);
                        let row_id =
                            SharedString::from(format!("{id_prefix}-{}", field.key()));
                        let error_id =
                            SharedString::from(format!("{id_prefix}-{}-error", field.key()));
                        let label = typography(
                            div(),
                            TypographyRole::Control,
                            ComponentSize::Small,
                            cx,
                        )
                        .child(SharedString::from(parameter_display_label(
                            field.label(),
                            field.key(),
                        )));
                        let details_view = (!details.is_empty()).then(|| {
                            typography(
                                div(),
                                TypographyRole::Caption,
                                ComponentSize::Small,
                                cx,
                            )
                            .text_color(if incompatible_field {
                                theme.colors.status.warning
                            } else {
                                theme.colors.text.muted
                            })
                            .child(SharedString::from(details))
                        });
                        let error_view = error_message.map(|message| {
                            let accessible = message.clone();
                            typography(
                                div(),
                                TypographyRole::Caption,
                                ComponentSize::Small,
                                cx,
                            )
                            .id(error_id)
                            .test_support()
                            .aria_label(accessible)
                            .text_color(theme.colors.status.danger)
                            .child(message)
                        });
                        let control = input.map(|input| {
                            self.generation_parameter_control(
                                field,
                                input,
                                invalid_value,
                                disabled,
                                id_prefix,
                                target,
                                window,
                                cx,
                            )
                        });
                        let header = v_flex()
                            .min_w_0()
                            .gap(theme.style.space.field_detail_gap)
                            .when(control_kind != ParameterControl::Input, |column| {
                                column.flex_1()
                            })
                            .child(label)
                            .when_some(details_view, |column, details| column.child(details));
                        let row = if control_kind == ParameterControl::Input {
                            v_flex()
                                .w_full()
                                .min_w_0()
                                .gap(theme.style.space.field_label_gap)
                                .child(header)
                                .when_some(control, |column, control| column.child(control))
                                .into_any_element()
                        } else {
                            h_flex()
                                .w_full()
                                .min_w_0()
                                .min_h(theme.style.space.row_height)
                                .flex_wrap()
                                .items_center()
                                .justify_between()
                                .gap(theme.style.space.control_gap)
                                .child(header)
                                .when_some(control, |row, control| {
                                    row.child(div().flex_shrink_0().child(control))
                                })
                                .into_any_element()
                        };
                        v_flex()
                            .id(row_id)
                            .test_support()
                            .w_full()
                            .min_w_0()
                            .gap(theme.style.space.field_detail_gap)
                            .child(row)
                            .when_some(error_view, |column, error| column.child(error))
                            .into_any_element()
                    })
                    .collect::<Vec<_>>();
                panel = panel.children(rows);
                let advanced_id = match target {
                    ParameterFormTarget::Saved => "semantic-generation-params-advanced",
                    ParameterFormTarget::Scratch => "semantic-scratch-generation-params-advanced",
                };
                let advanced_summary = typography(
                    div(),
                    TypographyRole::Caption,
                    ComponentSize::Small,
                    cx,
                )
                .text_color(theme.colors.text.secondary)
                .child(t!("workspace.inspector.generation.advanced_params"));
                panel = panel.child(
                    Disclosure::new(advanced_id)
                        .with_size(ComponentSize::Small)
                        .expanded(advanced_expanded)
                        .summary(advanced_summary)
                        .on_change(cx.listener(move |inspector, expanded, window, cx| {
                            match target {
                                ParameterFormTarget::Saved => {
                                    inspector.generation_advanced_params_expanded = *expanded;
                                }
                                ParameterFormTarget::Scratch => {
                                    if let Some(state) = inspector.scratch_generation.as_mut() {
                                        state.advanced_params_expanded = *expanded;
                                    }
                                }
                            }
                            window.refresh();
                            cx.notify();
                        }))
                        .child(freeform),
                );
            }
        } else {
            panel = panel.child(freeform);
        }
        if !incompatible.is_empty() {
            let fields = incompatible
                .iter()
                .cloned()
                .collect::<Vec<_>>()
                .join(", ");
            let fix_id = match target {
                ParameterFormTarget::Saved => "generation-fix-params",
                ParameterFormTarget::Scratch => "scratch-generation-fix-params",
            };
            panel = panel.child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_1()
                    .child(
                        typography(
                            div().flex_1().min_w_0(),
                            TypographyRole::Caption,
                            ComponentSize::Small,
                            cx,
                        )
                        .text_color(theme.colors.status.warning)
                        .child(t!(
                            "workspace.inspector.generation.incompatible",
                            fields = fields
                        )),
                    )
                    .child(
                        action_button(fix_id, !disabled, cx)
                            .label(t!("workspace.inspector.generation.fix"))
                            .on_click(cx.listener(move |inspector, _, window, cx| {
                                match target {
                                    ParameterFormTarget::Saved => {
                                        inspector.fix_incompatible_params(window, cx);
                                    }
                                    ParameterFormTarget::Scratch => {
                                        inspector.fix_scratch_incompatible_params(window, cx);
                                    }
                                }
                            })),
                    ),
            );
        }
        panel.into_any_element()
    }

    fn generation_parameter_control(
        &self,
        field: &app::SemanticModelParameter,
        input: Entity<InputState>,
        invalid: bool,
        disabled: bool,
        id_prefix: &str,
        target: ParameterFormTarget,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let enabled = !disabled;
        let key = field.key().to_owned();
        let control_id =
            |suffix: &str| SharedString::from(format!("{id_prefix}-{key}-{suffix}"));
        match parameter_control(field.value_type(), field.allowed_values()) {
            ParameterControl::Fixed => {
                let stored = input.read(cx).value().to_string();
                let value = if stored.trim().is_empty() {
                    field.allowed_values().first().cloned().unwrap_or_default()
                } else {
                    stored
                };
                div()
                    .id(control_id("fixed"))
                    .test_support()
                    .child(
                        typography(div(), TypographyRole::Caption, ComponentSize::Small, cx)
                            .text_color(if invalid {
                                theme.colors.status.danger
                            } else {
                                theme.colors.text.muted
                            })
                            .child(t!(
                                "workspace.inspector.generation.fixed_value",
                                value = value
                            )),
                    )
                    .into_any_element()
            }
            ParameterControl::Switch => {
                let checked = input.read(cx).value().trim() == "true";
                let panel = cx.weak_entity();
                let input_for_change = input.clone();
                div()
                    .id(control_id("switch"))
                    .test_support()
                    .child(
                        SwitchField::new(control_id("switch-control"), checked)
                            .accessibility_label(key.clone())
                            .with_size(Size::Small)
                            .divider(false)
                            .disabled(!enabled)
                            .on_change(move |checked, window, cx| {
                                input_for_change.update(cx, |input, cx| {
                                    input.set_value(
                                        if *checked { "true" } else { "false" },
                                        window,
                                        cx,
                                    );
                                });
                                if let Some(panel) = panel.upgrade() {
                                    panel.update(cx, |inspector, cx| {
                                        inspector.after_parameter_control_changed(
                                            target, window, cx,
                                        );
                                        cx.notify();
                                    });
                                }
                            }),
                    )
                    .into_any_element()
            }
            ParameterControl::Segmented => {
                let selected = input.read(cx).value().to_string();
                let panel = cx.weak_entity();
                let input_for_change = input.clone();
                let mut control = SegmentedControl::new(control_id("segmented-control"), selected)
                    .with_size(Size::Small);
                for value in field.allowed_values() {
                    control = control.item(
                        SegmentedItem::text(value.clone(), value.clone())
                            .id(control_id(&format!("option-{value}"))),
                    );
                }
                div()
                    .id(control_id("segmented"))
                    .test_support()
                    .child(
                        control
                            .disabled(!enabled)
                            .on_change(move |value, window, cx| {
                                input_for_change.update(cx, |input, cx| {
                                    input.set_value(value.clone(), window, cx);
                                });
                                if let Some(panel) = panel.upgrade() {
                                    panel.update(cx, |inspector, cx| {
                                        inspector.after_parameter_control_changed(
                                            target, window, cx,
                                        );
                                        cx.notify();
                                    });
                                }
                            }),
                    )
                    .into_any_element()
            }
            ParameterControl::Menu => {
                let current = input.read(cx).value().to_string();
                let label = if current.trim().is_empty() {
                    schema_placeholder(field)
                } else {
                    current.clone()
                };
                let panel = cx.weak_entity();
                let input_for_menu = input.clone();
                let allowed = field.allowed_values().to_vec();
                div()
                    .id(control_id("menu"))
                    .test_support()
                    .child(
                        SelectTrigger::new(control_id("menu-trigger"))
                            .with_size(Size::Small)
                            .disabled(!enabled)
                            .invalid(invalid)
                            .label(SharedString::from(label))
                            .dropdown_menu(move |menu, _, cx| {
                                allowed.iter().fold(menu, |menu, value| {
                                    let selected = value == &current;
                                    let input = input_for_menu.clone();
                                    let panel = panel.clone();
                                    let value_for_click = value.clone();
                                    menu.item(
                                        check_menu_item(value.clone(), selected, None, cx)
                                            .on_click(move |_, window, cx| {
                                                input.update(cx, |input, cx| {
                                                    input.set_value(
                                                        value_for_click.clone(),
                                                        window,
                                                        cx,
                                                    );
                                                });
                                                if let Some(panel) = panel.upgrade() {
                                                    panel.update(cx, |inspector, cx| {
                                                        inspector.after_parameter_control_changed(
                                                            target, window, cx,
                                                        );
                                                        cx.notify();
                                                    });
                                                }
                                            }),
                                    )
                                })
                            }),
                    )
                    .into_any_element()
            }
            ParameterControl::Input => InputField::new(&input)
                .invalid(invalid)
                .disabled(!enabled)
                .aria_label(SharedString::from(key.clone()))
                .w_full()
                .into_any_element(),
        }
    }

    fn after_parameter_control_changed(
        &mut self,
        target: ParameterFormTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match target {
            ParameterFormTarget::Saved => self.on_saved_schema_input_changed(window, cx),
            ParameterFormTarget::Scratch => self.on_scratch_schema_input_changed(window, cx),
        }
    }
}

impl SemanticInspector {
    fn media_identity(&self, media: &MediaEntry) -> String {
        format!(
            "{}-{}-{}-{}",
            self.selected.as_deref().unwrap_or_default(),
            self.selected_variant.as_deref().unwrap_or_default(),
            media.id,
            media.source
        )
    }

    fn media_request(&self, media: &MediaEntry, window: &Window) -> Option<ThumbnailRequest> {
        let path = app::WorkspacePath::parse(&media.source).ok()?;
        Some(ThumbnailRequest::new(
            MediaItem::new(
                SharedString::from(format!(
                    "semantic-inspector-media-{}",
                    self.media_identity(media)
                )),
                media.name.clone(),
                image_asset_type(&media.source),
                MediaSource::ProjectFile(path),
            )
            .revision(self.media_generation),
            gpui_kit::Size {
                width: px(MEDIA_THUMBNAIL_WIDTH),
                height: px(MEDIA_THUMBNAIL_WIDTH / MEDIA_THUMBNAIL_ASPECT),
            },
            window.scale_factor(),
            MediaFit::Cover,
            DecodeTier::Thumbnail,
        ))
    }

    fn media_card(
        &self,
        media: &MediaEntry,
        index: usize,
        total: usize,
        selected_media: &BTreeSet<String>,
        is_default_variant: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let source = app::WorkspacePath::parse(&media.source).ok();
        let identity = self.media_identity(media);
        let request = self.media_request(media, window);
        let presentation = request.as_ref().map(|request| {
            semantic_thumbnail_presentation(request, &self.thumbnails, &self.extraction, cx)
        });
        let missing = presentation
            .as_ref()
            .map(|presentation| presentation.state() == &MediaState::Missing)
            .unwrap_or(false);
        let selected = selected_media.contains(&media.id);
        let preview = presentation.as_ref().and_then(|presentation| {
            let metadata = presentation.image_metadata()?;
            let natural = metadata.oriented_size()?;
            let display = preview_display_size(natural, window.viewport_size(), &theme);
            let mut request = request.as_ref()?.clone();
            request.frame = display;
            request.fit = MediaFit::Contain;
            request.tier = DecodeTier::Viewer;
            Some(MediaPreviewOpen {
                id: SharedString::from(media.id.clone()),
                name: SharedString::from(media.name.clone()),
                request,
                display,
                dimensions: metadata.dimensions(),
            })
        });
        let media_id = media.id.clone();
        let panel = cx.entity();
        let menu_panel = panel.downgrade();
        let menu_id = media.id.clone();
        let copy_reference = self.media_reference_for_media(media, cx);
        let saving = self.saving;
        let menu = IconButton::new(
            SharedString::from(format!("semantic-media-menu-{identity}")),
            Icon::new(concept(Concept::More)),
            t!("workspace.inspector.media_actions"),
        )
        .disabled(self.saving)
        .with_size(Size::Small)
        .dropdown_menu(move |menu, _, cx| {
            let mut menu = menu;
            let panel = menu_panel.clone();
            let id = menu_id.clone();
            menu = menu.item(
                check_menu_item(
                    t!("workspace.inspector.media_rename"),
                    false,
                    Some(Icon::new(concept(Concept::Edit))),
                    cx,
                )
                .on_click(move |_, window, cx| {
                    if let Some(panel) = panel.upgrade() {
                        let id = id.clone();
                        panel.update(cx, |inspector, cx| {
                            inspector.begin_media_rename(&id, window, cx);
                        });
                    }
                }),
            );
            if let Some(reference) = copy_reference.as_ref() {
                let reference = reference.clone();
                menu = menu.item(
                    check_menu_item(
                        t!("workspace.inspector.copy_reference"),
                        false,
                        Some(Icon::new(concept(Concept::Copy))),
                        cx,
                    )
                    .on_click(move |_, window, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(reference.clone()));
                        Toast::success(t!(
                            "workspace.inspector.media_reference_copied",
                            reference = reference.clone()
                        ))
                        .push(window, cx);
                    }),
                );
            }
            if index > 0 {
                let panel = menu_panel.clone();
                let id = menu_id.clone();
                menu = menu.item(
                    check_menu_item(t!("workspace.inspector.media_move_up"), false, None, cx)
                        .on_click(move |_, window, cx| {
                            if let Some(panel) = panel.upgrade() {
                                let id = id.clone();
                                panel.update(cx, |inspector, cx| {
                                    inspector.selected_media.clear();
                                    inspector.selected_media.insert(id);
                                    inspector.move_selected_media(-1, window, cx);
                                });
                            }
                        }),
                );
            }
            if index + 1 < total {
                let panel = menu_panel.clone();
                let id = menu_id.clone();
                menu = menu.item(
                    check_menu_item(t!("workspace.inspector.media_move_down"), false, None, cx)
                        .on_click(move |_, window, cx| {
                            if let Some(panel) = panel.upgrade() {
                                let id = id.clone();
                                panel.update(cx, |inspector, cx| {
                                    inspector.selected_media.clear();
                                    inspector.selected_media.insert(id);
                                    inspector.move_selected_media(1, window, cx);
                                });
                            }
                        }),
                );
            }
            if index > 0 {
                let panel = menu_panel.clone();
                let id = menu_id.clone();
                let label = media_set_primary_label(is_default_variant);
                menu = menu.item(
                    check_menu_item(label, false, None, cx).on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        if let Some(panel) = panel.upgrade() {
                            let id = id.clone();
                            panel.update(cx, |inspector, cx| {
                                inspector.set_primary_media_for(&id, window, cx);
                            });
                        }
                    }),
                );
            }
            let delete_panel = menu_panel.clone();
            let delete_id = menu_id.clone();
            menu = menu.separator();
            menu = AppMenu::new()
                .item(
                    AppMenuItem::new(t!("workspace.inspector.media_delete"))
                        .concept(Concept::Delete)
                        .danger()
                        .disabled(saving)
                        .on_select(move |_, window, cx| {
                            cx.stop_propagation();
                            if let Some(panel) = delete_panel.upgrade() {
                                let id = delete_id.clone();
                                panel.update(cx, |inspector, cx| {
                                    inspector.delete_media(vec![id], window, cx);
                                });
                            }
                        }),
                )
                .build(menu);
            menu
        });
        let thumbnail = match source {
            Some(path) => MediaFrame::new(
                SharedString::from(format!("semantic-inspector-frame-{identity}")),
                MediaSource::ProjectFile(path),
            )
            .asset_type(image_asset_type(&media.source))
            .fit(MediaFit::Cover)
            .aspect(Some(MEDIA_THUMBNAIL_ASPECT))
            .when_some(presentation, |frame, presentation| {
                frame.presentation(presentation)
            })
            .into_any_element(),
            None => div()
                .w_full()
                .aspect_ratio(MEDIA_THUMBNAIL_ASPECT)
                .rounded(theme.style.radius.md)
                .bg(theme.colors.surface.sunken)
                .into_any_element(),
        };
        let restore = missing.then(|| {
            let panel = panel.clone();
            let media_id = media_id.clone();
            let path = media.source.clone();
            action_button_sized(
                SharedString::from(format!("semantic-media-restore-{identity}")),
                !self.saving,
                Size::Small,
                cx,
            )
            .label(t!("workspace.inspector.restore_media"))
            .on_click(move |_, window, cx| {
                let media_id = media_id.clone();
                let path = path.clone();
                panel.update(cx, |inspector, cx| {
                    inspector.restore_media(&media_id, &path, window, cx);
                });
            })
            .into_any_element()
        });
        let replace = missing.then(|| {
            let panel = panel.clone();
            let media_id = media_id.clone();
            action_button_sized(
                SharedString::from(format!("semantic-media-replace-{identity}")),
                !self.saving,
                Size::Small,
                cx,
            )
            .label(t!("workspace.inspector.replace_media"))
            .on_click(move |_, window, cx| {
                let media_id = media_id.clone();
                panel.update(cx, |inspector, cx| {
                    inspector.replace_media(&media_id, window, cx);
                });
            })
            .into_any_element()
        });
        let primary = index == 0;
        let name_display = if let Some(input) = self
            .media_rename
            .as_ref()
            .filter(|rename| rename.media_id == media.id)
            .map(|rename| rename.input.clone())
        {
            div()
                .id(SharedString::from(format!("semantic-media-rename-{identity}")))
                .test_support()
                .flex_1()
                .min_w_0()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(|_, _, cx| cx.stop_propagation())
                .on_action(cx.listener(|this, _: &Escape, _window, cx| {
                    this.cancel_media_rename(cx);
                    cx.stop_propagation();
                }))
                .on_key_down(|event: &KeyDownEvent, _, cx| {
                    if matches!(event.keystroke.key.as_str(), "enter" | "escape") {
                        cx.stop_propagation();
                    }
                })
                .child(
                    InputField::new(&input)
                        .disabled(self.saving)
                        .aria_label(t!("workspace.inspector.media_rename").into_owned())
                        .with_size(Size::Small)
                        .w_full(),
                )
                .into_any_element()
        } else {
            let media_id_for_name = media.id.clone();
            let name_tooltip = media.name.clone();
            div()
                .id(SharedString::from(format!("semantic-media-name-{identity}")))
                .test_support()
                .flex_1()
                .min_w_0()
                .tooltip(move |window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(name_tooltip.clone())
                        .build(window, cx)
                })
                .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                    cx.stop_propagation();
                    if event.click_count() >= 2 {
                        this.begin_media_rename(&media_id_for_name, window, cx);
                    }
                }))
                .child(
                    typography(div().truncate(), TypographyRole::Caption, Size::Small, cx)
                        .child(media.name.clone()),
                )
                .into_any_element()
        };
        let set_primary_button = (index > 0).then(|| {
            let panel = panel.clone();
            let media_id = media_id.clone();
            action_button_sized(
                SharedString::from(format!("semantic-media-set-primary-{identity}")),
                !self.saving,
                Size::Small,
                cx,
            )
            .ghost()
            .label(media_set_primary_label(is_default_variant))
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                let media_id = media_id.clone();
                panel.update(cx, |inspector, cx| {
                    inspector.set_primary_media_for(&media_id, window, cx);
                });
            })
            .into_any_element()
        });
        let delete_button = {
            let panel = panel.clone();
            let media_id = media_id.clone();
            IconButton::new(
                SharedString::from(format!("semantic-media-delete-{identity}")),
                Icon::new(concept(Concept::Delete)),
                t!("workspace.inspector.media_delete"),
            )
            .tooltip(t!("workspace.inspector.media_delete"))
            .disabled(self.saving)
            .with_size(Size::Small)
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                let media_id = media_id.clone();
                panel.update(cx, |inspector, cx| {
                    inspector.delete_media(vec![media_id], window, cx);
                });
            })
            .into_any_element()
        };
        let card_panel = panel.clone();
        let card_id = media.id.clone();
        let card = Surface::new()
            .variant(SurfaceVariant::Card)
            .padding(theme.style.space.control_gap)
            .interactive(SharedString::from(format!(
                "semantic-media-card-{identity}"
            )))
            .selected(selected)
            .min_w_0()
            .gap_1()
            .child(thumbnail)
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_1()
                    .child(name_display)
                    .when(primary, |row| {
                        row.child(
                            typography(div(), TypographyRole::Caption, Size::Small, cx)
                                .flex_shrink_0()
                                .text_color(theme.colors.accent.text)
                                .child(media_primary_badge_label(is_default_variant)),
                        )
                    }),
            )
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .justify_between()
                    .gap_1()
                    .child({
                        let path_tooltip = media.source.clone();
                        let path_budget = if self
                            .inspector_width
                            .is_some_and(|width| width < px(380.))
                        {
                            32
                        } else {
                            24
                        };
                        div()
                            .id(SharedString::from(format!("semantic-media-path-{identity}")))
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .tooltip(move |window, cx| {
                                gpui_kit::component::tooltip::Tooltip::new(path_tooltip.clone())
                                    .build(window, cx)
                            })
                            .child(
                                typography(
                                    div().truncate(),
                                    TypographyRole::Caption,
                                    Size::Small,
                                    cx,
                                )
                                .text_color(theme.colors.text.muted)
                                .child(SharedString::from(compact_path(
                                    &media.source,
                                    path_budget,
                                ))),
                            )
                    })
                    .child(menu),
            )
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .flex_wrap()
                    .items_center()
                    .justify_end()
                    .gap_1()
                    .when_some(set_primary_button, |row, button| row.child(button))
                    .child(delete_button),
            )
            .when(missing, |card| {
                card.child(
                    InlineAlert::new(
                        SharedString::from(format!("semantic-media-missing-{identity}")),
                        t!("workspace.inspector.media_missing"),
                    )
                    .tone(StatusTone::Warning)
                    .detail(media.source.clone()),
                )
                .child(
                    h_flex()
                        .gap_1()
                        .when_some(restore, |row, restore| row.child(restore))
                        .when_some(replace, |row, replace| row.child(replace)),
                )
            })
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                let extend = event.modifiers().secondary(cx) || event.modifiers().shift;
                if !extend && let Some(preview) = preview.clone() {
                    this.open_media_preview(preview, window, cx);
                } else {
                    this.select_media(&card_id, extend, cx);
                }
            }));
        let drag_entry_panel = card_panel.clone();
        let drag_target = media.id.clone();
        let payload = MediaDrag {
            id: media.id.clone(),
            name: media.name.clone(),
        };
        div()
            .id(SharedString::from(format!(
                "semantic-media-drag-{identity}"
            )))
            .w_full()
            .min_w_0()
            .child(card)
            .on_drag(payload, move |value: &MediaDrag, _, _, cx| {
                cx.new(|_| MediaDragPreview {
                    name: value.name.clone(),
                })
            })
            .on_drop(move |value: &MediaDrag, window, cx| {
                drag_entry_panel.update(cx, |inspector, cx| {
                    inspector.move_media_before(&value.id, &drag_target, window, cx);
                });
            })
            .into_any_element()
    }

    fn open_media_preview(
        &mut self,
        preview: MediaPreviewOpen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        stop_current(cx);
        let theme = cx.global::<AppTheme>().clone();
        let MediaPreviewOpen {
            id,
            name,
            request,
            display,
            dimensions,
        } = preview;
        let title = if dimensions.0 > 0 && dimensions.1 > 0 {
            SharedString::from(format!(
                "{} · {}",
                name,
                crate::format::dimensions(dimensions.0, dimensions.1)
            ))
        } else {
            name.clone()
        };
        let dialog_size = preview_dialog_size(display, window.viewport_size(), &theme);
        let max_height = dialog_size.height;
        let thumbnails = self.thumbnails.clone();
        let preview_view = cx.new(|cx| MediaPreview::new(thumbnails, request.clone(), display, cx));
        let panel = cx.weak_entity();
        self.media_preview_request = Some(request);
        let dialog_id = SharedString::from(format!("semantic-media-preview-{id}"));
        window.open_app_dialog(cx, move |_, _| {
            AppDialog::new(dialog_id.clone())
                .title(title.clone())
                .width(dialog_size.width)
                .max_h(max_height)
                .actions(
                    DialogActions::new()
                        .cancel(SharedString::from(t!("shell.action.close").into_owned())),
                )
                .child(preview_view.clone())
                .on_cancel({
                    let panel = panel.clone();
                    move |_, _, cx| {
                        if let Some(panel) = panel.upgrade() {
                            panel.update(cx, |inspector, cx| {
                                inspector.media_preview_request = None;
                                cx.notify();
                            });
                        }
                    }
                })
        });
        cx.notify();
    }
}

#[derive(Clone)]
struct MediaPreviewOpen {
    id: SharedString,
    name: SharedString,
    request: ThumbnailRequest,
    display: gpui_kit::Size<Pixels>,
    dimensions: (u32, u32),
}

struct MediaDrag {
    id: String,
    name: String,
}

struct MediaDragPreview {
    name: String,
}

impl Render for MediaDragPreview {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        div()
            .px_3()
            .py_1p5()
            .rounded(theme.style.radius.md)
            .bg(theme.colors.surface.raised)
            .shadow(theme.floating_shadow(Elevation::Popover))
            .child(
                typography(div(), TypographyRole::Control, theme.style.default_size, cx)
                    .text_color(theme.colors.text.primary)
                    .child(self.name.clone()),
            )
    }
}

fn image_asset_type(source: &str) -> app::AssetType {
    let extension = source
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase())
        .unwrap_or_default();
    match extension.as_str() {
        "mp4" | "mov" | "mkv" | "webm" | "avi" | "m4v" => app::AssetType::Video,
        "mp3" | "wav" | "flac" | "ogg" | "m4a" | "aac" | "opus" | "weba" => app::AssetType::Audio,
        _ => app::AssetType::Image,
    }
}

fn reveal_label_key() -> &'static str {
    if cfg!(target_os = "macos") {
        "projects.action.reveal"
    } else if cfg!(target_os = "windows") {
        "projects.action.reveal_windows"
    } else {
        "projects.action.reveal_generic"
    }
}

fn push_history_entry(stack: &mut Vec<SemanticInspectorTarget>, target: SemanticInspectorTarget) {
    stack.push(target);
    if stack.len() > INSPECTOR_HISTORY_LIMIT {
        stack.remove(0);
    }
}

fn target_exists_in_snapshot(
    target: &SemanticInspectorTarget,
    snapshot: Option<&app::SemanticSnapshot>,
) -> bool {
    match target {
        SemanticInspectorTarget::Address(address) => {
            snapshot.is_some_and(|snapshot| snapshot.resolve_row(address).is_some())
        }
        SemanticInspectorTarget::Media { .. } | SemanticInspectorTarget::Scene { .. } => true,
    }
}

fn nearest_valid_history_target<'a>(
    stack: &'a [SemanticInspectorTarget],
    snapshot: Option<&app::SemanticSnapshot>,
) -> Option<&'a SemanticInspectorTarget> {
    stack
        .iter()
        .rev()
        .find(|target| target_exists_in_snapshot(target, snapshot))
}

fn target_display_name(
    target: &SemanticInspectorTarget,
    snapshot: Option<&app::SemanticSnapshot>,
) -> String {
    match target {
        SemanticInspectorTarget::Address(address) => snapshot
            .and_then(|snapshot| {
                snapshot
                    .resolve_reference(&format!("@{{{address}}}"))
                    .ok()
                    .map(|resolved| resolved.display_path().to_owned())
            })
            .or_else(|| {
                snapshot
                    .and_then(|snapshot| snapshot.resolve_row(address))
                    .map(|row| row.display_name().to_owned())
            })
            .unwrap_or_else(|| address.clone()),
        SemanticInspectorTarget::Media { title, .. } | SemanticInspectorTarget::Scene { title, .. } => {
            title.clone()
        }
    }
}

fn target_entity_name(address: &str, snapshot: &app::SemanticSnapshot) -> String {
    let Some(row) = snapshot.resolve_row(address) else {
        return address.to_owned();
    };
    let row = if row.category() == app::SymbolCategory::Variant {
        snapshot.resolve_row(row.root().as_str()).unwrap_or(row)
    } else {
        row
    };
    row.display_name().to_owned()
}

fn inspector_width_probe(
    inspector: WeakEntity<SemanticInspector>,
    known: Option<Pixels>,
) -> AnyElement {
    container_query(move |size, window, cx| {
        if known != Some(size.width) {
            let width = size.width;
            if let Some(inspector) = inspector.upgrade() {
                window.defer(cx, move |_, cx| {
                    inspector.update(cx, |inspector, cx| {
                        if inspector.inspector_width != Some(width) {
                            inspector.inspector_width = Some(width);
                            cx.notify();
                        }
                    });
                });
            }
        }
        div()
    })
    .absolute()
    .top_0()
    .left_0()
    .w_full()
    .h_0()
    .into_any_element()
}

fn no_selection(cx: &mut Context<SemanticInspector>) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let layout = theme.style.layout;
    v_flex()
        .id("semantic-inspector")
        .test_support()
        .size_full()
        .bg(theme.colors.surface.panel)
        .px(layout.inspector_padding)
        .pt(layout.inspector_padding)
        .pb(layout.section_gap)
        .child(
            EmptyState::new(
                "semantic-inspector-empty",
                Icon::new(concept(Concept::Inspector)),
                t!("workspace.inspector.empty_title"),
            )
            .variant(empty_state_variant(true))
            .description(t!("workspace.inspector.empty_body")),
        )
        .into_any_element()
}

fn empty_state_variant(full_height: bool) -> EmptyStateVariant {
    if full_height {
        EmptyStateVariant::Page
    } else {
        EmptyStateVariant::Inline
    }
}

fn validate_name(name: &str) -> Option<&'static str> {
    if name.is_empty() {
        return Some("workspace.inspector.name_required");
    }
    if name.chars().any(char::is_control) {
        return Some("workspace.inspector.invalid_text");
    }
    None
}

fn validate_alias(existing: &[String], alias: &str) -> Option<&'static str> {
    if alias.is_empty() {
        return Some("workspace.inspector.alias_required");
    }
    if alias.chars().any(char::is_control) || alias.chars().count() > 64 {
        return Some("workspace.inspector.alias_invalid");
    }
    if existing.len() >= 8 {
        return Some("workspace.inspector.alias_limit");
    }
    let normalized = alias.to_lowercase();
    if existing
        .iter()
        .any(|value| value.trim().to_lowercase() == normalized)
    {
        return Some("workspace.inspector.alias_duplicate");
    }
    None
}

fn slugify(value: &str) -> String {
    let mut slug = String::new();
    for character in value.chars() {
        if character.is_ascii_alphanumeric() {
            slug.push(character.to_ascii_lowercase());
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    slug.trim_end_matches('-').to_owned()
}

fn unique_id(base: &str, fallback: &str, taken: &BTreeSet<String>) -> String {
    let base = if base.is_empty() { fallback } else { base };
    let base = if base
        .chars()
        .next()
        .is_some_and(|character| character.is_ascii_lowercase())
    {
        base.to_owned()
    } else {
        format!("{fallback}-{base}")
    };
    let available =
        |candidate: &str| candidate != SymbolId::DEFAULT_VARIANT && !taken.contains(candidate);
    let base = id_prefix(&base, SymbolId::MAX_BYTES);
    if available(base) {
        return base.to_owned();
    }
    let mut index = 2_u32;
    loop {
        let suffix = format!("-{index}");
        let candidate = format!(
            "{}{suffix}",
            id_prefix(base, SymbolId::MAX_BYTES.saturating_sub(suffix.len()))
        );
        if available(&candidate) {
            return candidate;
        }
        index += 1;
    }
}

fn id_prefix(value: &str, max_bytes: usize) -> &str {
    let mut end = max_bytes.min(value.len());
    while !value.is_char_boundary(end) {
        end -= 1;
    }
    &value[..end]
}

fn variant_name_error(variants: &[(String, String)], name: &str) -> Option<&'static str> {
    if name.is_empty() {
        return Some("workspace.inspector.variant_name_required");
    }
    if name.chars().any(char::is_control) {
        return Some("workspace.inspector.invalid_text");
    }
    if variants
        .iter()
        .any(|(_, existing)| existing.trim().eq_ignore_ascii_case(name))
    {
        return Some("workspace.inspector.variant_name_duplicate");
    }
    None
}

fn image_extension(path: &Path) -> Option<String> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    match extension.as_str() {
        "png" | "jpg" | "jpeg" | "webp" | "avif" | "gif" => Some(extension),
        _ => None,
    }
}

fn compact_path(path: &str, max_chars: usize) -> String {
    if path.chars().count() <= max_chars {
        return path.to_owned();
    }
    let Some((_, file_name)) = path.rsplit_once('/') else {
        return path.to_owned();
    };
    let suffix = format!("…/{file_name}");
    if suffix.chars().count() > max_chars {
        return suffix;
    }
    let mut segments = path.split('/').collect::<Vec<_>>();
    segments.pop();
    let mut tail = file_name.to_owned();
    for segment in segments.into_iter().rev() {
        let candidate = format!("{segment}/{tail}");
        let with_ellipsis = format!("…/{candidate}");
        if with_ellipsis.chars().count() <= max_chars {
            tail = candidate;
        } else {
            break;
        }
    }
    format!("…/{tail}")
}

fn media_display_name(path: &Path) -> String {
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or_default();
    let cleaned = stem
        .chars()
        .filter(|character| !character.is_control())
        .collect::<String>();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "Image".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn media_path(root: &str, variant: &str, media_id: &str, extension: &str) -> String {
    format!("media/imports/{root}-{variant}-{media_id}.{extension}")
}

fn line_indent(source: &str, position: usize) -> Option<String> {
    let line_start = source
        .get(..position)?
        .rfind('\n')
        .map(|offset| offset + 1)
        .unwrap_or(0);
    let prefix = source.get(line_start..position)?;
    prefix
        .chars()
        .all(|character| character == ' ' || character == '\t')
        .then(|| prefix.to_owned())
}

fn element_line_indent(source: &str, marker: &str) -> Option<String> {
    line_indent(source, source.find(marker)?)
}

fn find_tag_end(source: &str, start: usize, limit: usize) -> Option<usize> {
    let bytes = source.as_bytes().get(start..limit)?;
    let mut quote: Option<u8> = None;
    for (offset, byte) in bytes.iter().copied().enumerate() {
        match quote {
            Some(active) if byte == active => quote = None,
            Some(_) => {}
            None if byte == b'"' || byte == b'\'' => quote = Some(byte),
            None if byte == b'>' => return Some(start + offset + 1),
            None => {}
        }
    }
    None
}

fn opening_tag_end(source: &str) -> Option<usize> {
    let start = source.find("<entity")?;
    find_tag_end(source, start, source.len())
}

fn attribute_value_range(
    source: &str,
    tag_start: usize,
    tag_end: usize,
    attribute: &str,
) -> Option<Range<usize>> {
    let tag = source.get(tag_start..tag_end)?;
    let mut search_from = 0;
    while let Some(offset) = tag.get(search_from..)?.find(attribute) {
        let position = search_from + offset;
        let before_ok = position == 0
            || tag
                .as_bytes()
                .get(position - 1)
                .is_some_and(|byte| byte.is_ascii_whitespace());
        let after_position = position + attribute.len();
        let after_ok = tag
            .as_bytes()
            .get(after_position)
            .is_some_and(|byte| byte.is_ascii_whitespace() || *byte == b'=');
        if !before_ok || !after_ok {
            search_from = after_position;
            continue;
        }
        let mut cursor = after_position;
        while tag
            .as_bytes()
            .get(cursor)
            .is_some_and(u8::is_ascii_whitespace)
        {
            cursor += 1;
        }
        if tag.as_bytes().get(cursor) != Some(&b'=') {
            search_from = after_position;
            continue;
        }
        cursor += 1;
        while tag
            .as_bytes()
            .get(cursor)
            .is_some_and(u8::is_ascii_whitespace)
        {
            cursor += 1;
        }
        let quote = *tag.as_bytes().get(cursor)?;
        if quote != b'"' && quote != b'\'' {
            search_from = after_position;
            continue;
        }
        cursor += 1;
        let value_start = tag_start + cursor;
        let value_end = source.get(value_start..)?.find(quote as char)? + value_start;
        return Some(value_start..value_end);
    }
    None
}

fn entity_attribute_value_range(source: &str, attribute: &str) -> Option<Range<usize>> {
    let start = source.find("<entity")?;
    let end = opening_tag_end(source)?;
    attribute_value_range(source, start, end, attribute)
}

pub fn entity_name_value_range(source: &str) -> Option<Range<usize>> {
    entity_attribute_value_range(source, "name")
}

fn variant_element(source: &str, variant: &str) -> Option<(usize, usize, usize)> {
    let mut search_from = 0;
    while let Some(offset) = source.get(search_from..)?.find("<variant") {
        let start = search_from + offset;
        let open_end = find_tag_end(source, start, source.len())?;
        let id_range = attribute_value_range(source, start, open_end, "id")?;
        if source.get(id_range)? == variant {
            let close_start = source
                .get(open_end..)?
                .find("</variant>")
                .map(|offset| open_end + offset)?;
            let close_end = close_start + "</variant>".len();
            return Some((start, open_end, close_end));
        }
        search_from = open_end;
    }
    None
}

fn variant_name_attribute(source: &str, variant: &str) -> Option<(Range<usize>, String)> {
    let (start, open_end, _) = variant_element(source, variant)?;
    let range = attribute_value_range(source, start, open_end, "name")?;
    let expected = source.get(range.clone())?.to_owned();
    Some((range, expected))
}

fn description_replacement(
    source: &str,
    variant: &str,
    description: &str,
) -> Option<(Range<usize>, String)> {
    let (_, open_end, close_end) = variant_element(source, variant)?;
    let close_start = close_end - "</variant>".len();
    let body = source.get(open_end..close_start)?;
    if let Some(offset) = body.find("<desc") {
        let start = open_end + offset;
        let tag_end = find_tag_end(source, start, source.len())?;
        let self_closing = source.get(start..tag_end)?.trim_end().ends_with("/>");
        if self_closing {
            let replacement = if description.is_empty() {
                "<desc />".to_owned()
            } else {
                format!("<desc>{}</desc>", escape_xml_text(description))
            };
            return Some((start..tag_end, replacement));
        }
        let inner_start = tag_end;
        let inner_end = source
            .get(inner_start..)?
            .find("</desc>")
            .map(|offset| inner_start + offset)?;
        let end = inner_end + "</desc>".len();
        let replacement = if description.is_empty() {
            "<desc />".to_owned()
        } else {
            format!("<desc>{}</desc>", escape_xml_text(description))
        };
        return Some((start..end, replacement));
    }
    let indent = source
        .get(open_end..close_start)?
        .lines()
        .next()
        .map(|line| {
            line.chars()
                .take_while(|character| *character == ' ' || *character == '\t')
                .collect::<String>()
        })
        .unwrap_or_default();
    let element = if description.is_empty() {
        "<desc />".to_owned()
    } else {
        format!("<desc>{}</desc>", escape_xml_text(description))
    };
    let replacement = format!("\n{indent}{element}");
    Some((close_start..close_start, replacement))
}

fn variant_element_range(source: &str, variant: &str) -> Option<Range<usize>> {
    let (start, _, close_end) = variant_element(source, variant)?;
    let mut end = close_end;
    if source
        .get(close_end..)
        .is_some_and(|rest| rest.starts_with('\n'))
    {
        end += 1;
    }
    let line_start = source
        .get(..start)?
        .rfind('\n')
        .map(|offset| offset + 1)
        .unwrap_or(0);
    let start = if source
        .get(line_start..start)?
        .chars()
        .all(char::is_whitespace)
    {
        line_start
    } else {
        start
    };
    Some(start..end)
}

fn variant_insertion(
    source: &str,
    variant: &str,
    name: &str,
    description: &str,
) -> Option<(Range<usize>, String)> {
    let close_start = source.find("</entity>")?;
    let close_indent = line_indent(source, close_start).unwrap_or_default();
    let variant_indent =
        element_line_indent(source, "<variant").unwrap_or_else(|| format!("{close_indent}  "));
    let desc_indent =
        element_line_indent(source, "<desc").unwrap_or_else(|| format!("{variant_indent}  "));
    let desc = if description.is_empty() {
        "<desc />".to_owned()
    } else {
        format!("<desc>{}</desc>", escape_xml_text(description))
    };
    let element = format!(
        "<variant id=\"{}\" name=\"{}\">\n{desc_indent}{desc}\n{variant_indent}</variant>",
        escape_xml_attribute(variant),
        escape_xml_attribute(name)
    );
    let close_line_start = source
        .get(..close_start)?
        .rfind('\n')
        .map(|offset| offset + 1)
        .unwrap_or(0);
    if source
        .get(close_line_start..close_start)?
        .chars()
        .all(char::is_whitespace)
    {
        Some((
            close_line_start..close_line_start,
            format!("{variant_indent}{element}\n"),
        ))
    } else {
        Some((
            close_start..close_start,
            format!("\n{variant_indent}{element}"),
        ))
    }
}

fn media_elements(source: &str, variant: &str) -> Vec<(String, Range<usize>)> {
    let Some((_, open_end, close_end)) = variant_element(source, variant) else {
        return Vec::new();
    };
    let close_start = close_end.saturating_sub("</variant>".len());
    let mut elements = Vec::new();
    let mut cursor = open_end;
    while cursor < close_start {
        let Some(offset) = source
            .get(cursor..close_start)
            .and_then(|rest| rest.find("<media"))
        else {
            break;
        };
        let start = cursor + offset;
        let Some(tag_end) = find_tag_end(source, start, close_start) else {
            break;
        };
        let end = if source
            .get(start..tag_end)
            .is_some_and(|tag| tag.trim_end().ends_with("/>"))
        {
            tag_end
        } else {
            let Some(close_offset) = source
                .get(tag_end..close_start)
                .and_then(|rest| rest.find("</media>"))
            else {
                break;
            };
            tag_end + close_offset + "</media>".len()
        };
        let id = attribute_value_range(source, start, tag_end, "id")
            .and_then(|range| source.get(range))
            .map(str::to_owned)
            .unwrap_or_default();
        elements.push((id, start..end));
        cursor = end;
    }
    elements
}

fn media_element(id: &str, source: &str, name: &str) -> String {
    format!(
        "<media id=\"{}\" src=\"{}\" name=\"{}\" />",
        escape_xml_attribute(id),
        escape_xml_attribute(source),
        escape_xml_attribute(name)
    )
}

fn media_insertion(
    source: &str,
    variant: &str,
    media: &[(String, String, String)],
) -> Option<(Range<usize>, String)> {
    let elements = media
        .iter()
        .map(|(id, source, name)| media_element(id, source, name))
        .collect::<Vec<_>>();
    if elements.is_empty() {
        return None;
    }
    let (_, open_end, close_end) = variant_element(source, variant)?;
    let close_start = close_end.saturating_sub("</variant>".len());
    let body = source.get(open_end..close_start)?;
    if !body.contains('\n') {
        let separator = if source
            .get(..close_start)?
            .chars()
            .last()
            .is_some_and(char::is_whitespace)
        {
            ""
        } else {
            " "
        };
        return Some((
            close_start..close_start,
            format!("{separator}{}", elements.join(" ")),
        ));
    }
    let existing_indent = media_elements(source, variant)
        .last()
        .and_then(|(_, range)| line_indent(source, range.start))
        .or_else(|| element_line_indent(source, "<desc"))
        .unwrap_or_default();
    let close_indent = line_indent(source, close_start).unwrap_or_default();
    let media_indent = if existing_indent.is_empty() {
        format!("{close_indent}  ")
    } else {
        existing_indent
    };
    let close_line_start = source
        .get(..close_start)?
        .rfind('\n')
        .map(|offset| offset + 1)
        .unwrap_or(open_end);
    if source
        .get(close_line_start..close_start)?
        .chars()
        .all(char::is_whitespace)
    {
        let replacement = elements
            .iter()
            .map(|element| format!("{media_indent}{element}\n"))
            .collect::<String>();
        Some((close_line_start..close_line_start, replacement))
    } else {
        let separator = if source
            .get(..close_start)?
            .chars()
            .last()
            .is_some_and(char::is_whitespace)
        {
            ""
        } else {
            " "
        };
        Some((
            close_start..close_start,
            format!("{separator}{}", elements.join(" ")),
        ))
    }
}

fn media_reorder_replacement(
    source: &str,
    variant: &str,
    order: &[String],
) -> Option<(Range<usize>, String)> {
    project_model::reorder_entity_variant_media_span(source, variant, order)
}

fn media_source_attribute(
    source: &str,
    variant: &str,
    media_id: &str,
) -> Option<(Range<usize>, String)> {
    let (_, open_end, close_end) = variant_element(source, variant)?;
    let close_start = close_end.saturating_sub("</variant>".len());
    let mut search_from = open_end;
    while search_from < close_start {
        let Some(offset) = source.get(search_from..close_start)?.find("<media") else {
            break;
        };
        let start = search_from + offset;
        let open_end = find_tag_end(source, start, close_start)?;
        if let Some(id_range) = attribute_value_range(source, start, open_end, "id")
            && source.get(id_range)? == media_id
        {
            let range = attribute_value_range(source, start, open_end, "src")?;
            let expected = source.get(range.clone())?.to_owned();
            return Some((range, expected));
        }
        search_from = open_end;
    }
    None
}

pub fn alias_replacement(source: &str, aliases: &[String]) -> Option<(Range<usize>, String)> {
    let open_end = opening_tag_end(source)?;
    let boundary = ["<summary", "<variant", "<desc"]
        .iter()
        .filter_map(|marker| {
            source
                .get(open_end..)?
                .find(marker)
                .map(|offset| open_end + offset)
        })
        .min()
        .unwrap_or(source.len());
    let section = source.get(open_end..boundary)?;
    let mut ranges = Vec::new();
    let mut cursor = 0;
    while let Some(offset) = section.get(cursor..)?.find("<alias") {
        let start = cursor + offset;
        let close = section.get(start..)?.find("</alias>")? + start + "</alias>".len();
        ranges.push(start..close);
        cursor = close;
    }
    let elements = aliases
        .iter()
        .map(|alias| format!("<alias>{}</alias>", escape_xml_text(alias)))
        .collect::<Vec<_>>();
    let Some(first) = ranges.first() else {
        let mut insert_at = open_end;
        let mut after_newline = false;
        if source
            .get(insert_at..)
            .is_some_and(|rest| rest.starts_with("\r\n"))
        {
            insert_at += 2;
            after_newline = true;
        } else if source
            .get(insert_at..)
            .is_some_and(|rest| rest.starts_with('\n'))
        {
            insert_at += 1;
            after_newline = true;
        }
        let replacement = if elements.is_empty() {
            String::new()
        } else if after_newline {
            format!("  {}\n", elements.join("\n  "))
        } else {
            format!("\n  {}\n", elements.join("\n  "))
        };
        return Some((insert_at..insert_at, replacement));
    };
    let last = ranges.last()?;
    let first_start = first.start;
    let same_line = !source
        .get(open_end..open_end + first_start)
        .is_some_and(|between| between.contains('\n'));
    if same_line {
        let replacement = elements.join("");
        return Some((open_end + first_start..open_end + last.end, replacement));
    }
    let line_start = source
        .get(..open_end + first_start)?
        .rfind('\n')
        .map(|offset| offset + 1)
        .unwrap_or(open_end);
    let absolute_last_end = open_end + last.end;
    let line_end = source
        .get(absolute_last_end..)?
        .find('\n')
        .map(|offset| absolute_last_end + offset + 1)
        .unwrap_or(source.len());
    let prefix_is_whitespace = source
        .get(line_start..open_end + first_start)?
        .chars()
        .all(char::is_whitespace);
    let suffix_end = source
        .get(absolute_last_end..)?
        .find('\n')
        .map(|offset| absolute_last_end + offset)
        .unwrap_or(source.len());
    let suffix_is_whitespace = source
        .get(absolute_last_end..suffix_end)?
        .chars()
        .all(char::is_whitespace);
    if !prefix_is_whitespace || !suffix_is_whitespace {
        let replacement = elements.join("");
        return Some((open_end + first_start..open_end + last.end, replacement));
    }
    let indent = source
        .get(line_start..open_end + first_start)?
        .chars()
        .take_while(|character| *character == ' ' || *character == '\t')
        .collect::<String>();
    let replacement = if elements.is_empty() {
        String::new()
    } else {
        elements
            .iter()
            .map(|element| format!("{indent}{element}\n"))
            .collect::<String>()
    };
    Some((line_start..line_end, replacement))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ParameterControl {
    Fixed,
    Switch,
    Segmented,
    Menu,
    Input,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ParameterFormTarget {
    Saved,
    Scratch,
}

fn is_short_enumeration_value(value: &str) -> bool {
    !value.is_empty()
        && value.chars().count() <= SHORT_ENUMERATION_CHARS
        && !value.chars().any(char::is_whitespace)
}

fn parameter_control(
    value_type: app::SemanticModelParameterType,
    allowed_values: &[String],
) -> ParameterControl {
    if allowed_values.len() == 1 {
        return ParameterControl::Fixed;
    }
    match value_type {
        app::SemanticModelParameterType::Boolean => ParameterControl::Switch,
        app::SemanticModelParameterType::Enumeration => {
            if matches!(allowed_values.len(), 2..=3)
                && allowed_values
                    .iter()
                    .all(|value| is_short_enumeration_value(value))
            {
                ParameterControl::Segmented
            } else {
                ParameterControl::Menu
            }
        }
        app::SemanticModelParameterType::Integer
        | app::SemanticModelParameterType::Number
        | app::SemanticModelParameterType::Text => ParameterControl::Input,
        _ => ParameterControl::Input,
    }
}

fn schema_details(field: &app::SemanticModelParameter, control: ParameterControl) -> String {
    let mut details = Vec::new();
    if field.required() {
        details.push(t!("workspace.inspector.generation.required").into_owned());
    }
    if control != ParameterControl::Fixed
        && let Some(default) = field.default_value()
    {
        details.push(
            t!(
                "workspace.inspector.generation.default_value",
                value = default.to_owned()
            )
            .into_owned(),
        );
    }
    if field.allowed_values().len() > 1 {
        details.push(
            t!(
                "workspace.inspector.generation.allowed_values",
                values = field.allowed_values().join(" | ")
            )
            .into_owned(),
        );
    }
    if field.minimum().is_some() || field.maximum().is_some() {
        details.push(
            t!(
                "workspace.inspector.generation.range",
                minimum = field
                    .minimum()
                    .map(|value| crate::format::integer(value.round() as i64))
                    .unwrap_or_else(|| "—".to_owned()),
                maximum = field
                    .maximum()
                    .map(|value| crate::format::integer(value.round() as i64))
                    .unwrap_or_else(|| "—".to_owned())
            )
            .into_owned(),
        );
    }
    if let Some(maximum) = field.maximum_characters() {
        details.push(
            t!(
                "workspace.inspector.generation.max_characters",
                count = crate::format::integer(maximum as i64)
            )
            .into_owned(),
        );
    }
    details.join(" · ")
}

fn parameter_value_compatible(field: &app::SemanticModelParameter, value: &str) -> bool {
    let value = value.trim();
    if value.is_empty() {
        return !field.required();
    }
    match field.value_type() {
        app::SemanticModelParameterType::Integer => value.parse::<i64>().is_ok_and(|number| {
            field
                .minimum()
                .is_none_or(|minimum| number as f64 >= minimum)
                && field
                    .maximum()
                    .is_none_or(|maximum| number as f64 <= maximum)
        }),
        app::SemanticModelParameterType::Number => value.parse::<f64>().is_ok_and(|number| {
            number.is_finite()
                && field.minimum().is_none_or(|minimum| number >= minimum)
                && field.maximum().is_none_or(|maximum| number <= maximum)
        }),
        app::SemanticModelParameterType::Boolean => matches!(value, "true" | "false"),
        app::SemanticModelParameterType::Text => field
            .maximum_characters()
            .is_none_or(|maximum| value.chars().count() <= maximum),
        app::SemanticModelParameterType::Enumeration => field
            .allowed_values()
            .iter()
            .any(|allowed| allowed == value),
        _ => true,
    }
}

fn format_parameter_entries(entries: &[(String, String)]) -> String {
    entries
        .iter()
        .map(|(name, value)| format!("{name}={value}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn schema_parameter_entries(
    schema: &app::SemanticModelSchema,
    inputs: &BTreeMap<String, Entity<InputState>>,
    cx: &App,
) -> Vec<(String, String)> {
    schema
        .parameters()
        .iter()
        .filter_map(|field| {
            let input = inputs.get(field.key())?;
            let value = input.read(cx).value().trim().to_owned();
            (!value.is_empty()).then(|| (field.key().to_owned(), value))
        })
        .collect()
}

fn unknown_parameter_entries(
    schema: &app::SemanticModelSchema,
    raw_text: &str,
) -> Vec<(String, String)> {
    parse_parameter_lines(raw_text)
        .into_iter()
        .filter(|(name, _)| {
            schema.parameters().iter().all(|field| field.key() != name.as_str())
                && !matches!(name.as_str(), "provider" | "model")
        })
        .collect()
}

fn incompatible_parameter_names(
    schema: &app::SemanticModelSchema,
    inputs: &BTreeMap<String, Entity<InputState>>,
    raw_text: &str,
    cx: &App,
) -> BTreeSet<String> {
    let mut incompatible = BTreeSet::new();
    for field in schema.parameters() {
        let current = inputs
            .get(field.key())
            .map(|input| input.read(cx).value().trim().to_owned())
            .unwrap_or_else(|| field.default_value().unwrap_or_default().to_owned());
        if !parameter_value_compatible(field, &current) {
            incompatible.insert(field.key().to_owned());
        }
    }
    if !schema.allow_unknown_parameters() {
        for (name, _) in parse_parameter_lines(raw_text) {
            if schema.parameters().iter().all(|field| field.key() != name.as_str()) {
                incompatible.insert(name);
            }
        }
    }
    incompatible
}

fn schema_placeholder(field: &app::SemanticModelParameter) -> String {
    if !field.allowed_values().is_empty() {
        return field.allowed_values().join(" | ");
    }
    if let Some(default) = field.default_value() {
        return default.to_owned();
    }
    match field.value_type() {
        app::SemanticModelParameterType::Integer | app::SemanticModelParameterType::Number => {
            match (field.minimum(), field.maximum()) {
                (Some(minimum), Some(maximum)) => format!("{minimum} – {maximum}"),
                (Some(minimum), None) => format!("≥ {minimum}"),
                (None, Some(maximum)) => format!("≤ {maximum}"),
                (None, None) => String::new(),
            }
        }
        app::SemanticModelParameterType::Boolean => "true | false".to_owned(),
        app::SemanticModelParameterType::Text
        | app::SemanticModelParameterType::Enumeration
        | _ => String::new(),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GenerationRecipe {
    provider: String,
    model: String,
    params: Vec<(String, String)>,
    prompt: String,
}

impl GenerationRecipe {
    fn from_row(row: &app::SymbolRow) -> Option<Self> {
        let params = row.generation_params()?;
        let prompt = row.generation_prompt()?;
        Some(Self {
            provider: params.provider().unwrap_or_default().to_owned(),
            model: params.model().unwrap_or_default().to_owned(),
            params: params
                .attributes()
                .iter()
                .filter(|(name, _)| !matches!(name.as_str(), "provider" | "model"))
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect(),
            prompt: prompt.to_owned(),
        })
    }

    pub fn new(provider: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            provider: provider.into(),
            model: model.into(),
            params: Vec::new(),
            prompt: String::new(),
        }
    }

    pub fn provider(&self) -> &str {
        &self.provider
    }

    pub fn model(&self) -> &str {
        &self.model
    }

    pub fn params(&self) -> &[(String, String)] {
        &self.params
    }

    pub fn prompt(&self) -> &str {
        &self.prompt
    }

    pub fn params_text(&self) -> String {
        format_parameter_entries(&self.params)
    }

    pub fn with_model(&self, provider: &str, model: &str) -> Self {
        let mut next = self.clone();
        next.provider = provider.trim().to_owned();
        next.model = model.trim().to_owned();
        next
    }

    pub fn with_prompt(&self, prompt: &str) -> Self {
        let mut next = self.clone();
        next.prompt = prompt.to_owned();
        next
    }

    pub fn with_params_text(&self, text: &str) -> Self {
        let mut next = self.clone();
        next.params = parse_parameter_lines(text);
        next
    }

    pub fn with_params(&self, params: Vec<(String, String)>) -> Self {
        let mut next = self.clone();
        next.params = params;
        next
    }

    pub fn without_params(&self, names: &BTreeSet<String>) -> Self {
        let mut next = self.clone();
        next.params.retain(|(name, _)| !names.contains(name));
        next
    }
}

fn generation_recipe_edit(
    current: &GenerationRecipe,
    recipe: &GenerationRecipe,
) -> Option<app::SemanticGenerationRecipeEdit> {
    let mut edit = app::SemanticGenerationRecipeEdit::new();
    let mut changed = false;
    if recipe.provider() != current.provider() || recipe.model() != current.model() {
        changed = true;
        edit = if recipe.provider().is_empty() && recipe.model().is_empty() {
            edit.with_model(app::SemanticGenerationModel::Inherit)
        } else {
            edit.with_model(app::SemanticGenerationModel::explicit(
                recipe.provider(),
                recipe.model(),
            ))
        };
    }
    for (name, value) in recipe.params() {
        let unchanged = current
            .params()
            .iter()
            .any(|(existing, existing_value)| existing == name && existing_value == value);
        if !unchanged {
            changed = true;
            edit = edit.with_parameter(name.clone(), value.clone());
        }
    }
    for (name, _) in current.params() {
        if !recipe.params().iter().any(|(existing, _)| existing == name) {
            changed = true;
            edit = edit.without_parameter(name.clone());
        }
    }
    if recipe.prompt() != current.prompt() {
        changed = true;
        edit = edit.with_prompt(recipe.prompt());
    }
    changed.then_some(edit)
}

pub fn parse_parameter_lines(text: &str) -> Vec<(String, String)> {
    let mut params: Vec<(String, String)> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Some((name, value)) = line.split_once('=') else {
            continue;
        };
        let name = name.trim();
        if name.is_empty()
            || matches!(name, "provider" | "model")
            || !name.chars().all(|character| {
                character.is_ascii_alphanumeric() || matches!(character, '-' | '_')
            })
        {
            continue;
        }
        let value = value.trim();
        if let Some(existing) = params.iter_mut().find(|(existing, _)| existing == name) {
            existing.1 = value.to_owned();
        } else {
            params.push((name.to_owned(), value.to_owned()));
        }
    }
    params
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GenerationPreviewSlot {
    role: String,
    source: String,
    pending: bool,
    upstream_reference: Option<String>,
    transform: Option<String>,
    thumbnail_path: Option<String>,
    jump_source: Option<String>,
    index: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GenerationPreview {
    Pending(usize),
    Invalid(Vec<app::Diagnostic>),
    Ready {
        fingerprint: String,
        content_bound: bool,
        prompt_text: String,
        slots: Vec<GenerationPreviewSlot>,
        diagnostics: Vec<app::Diagnostic>,
    },
}

impl GenerationPreview {
    fn diagnostics(&self) -> &[app::Diagnostic] {
        match self {
            Self::Pending(_) => &[],
            Self::Invalid(diagnostics) => diagnostics,
            Self::Ready { diagnostics, .. } => diagnostics,
        }
    }
}

fn card_info_label(text: impl Into<SharedString>, size: Size, cx: &App) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    typography(div(), TypographyRole::Caption, size, cx)
        .text_color(theme.colors.text.secondary)
        .child(text.into())
        .into_any_element()
}

fn card_info_value(text: impl Into<SharedString>, size: Size, cx: &App) -> AnyElement {
    typography(
        div().min_w_0().truncate(),
        TypographyRole::Metadata,
        size,
        cx,
    )
    .text_color(cx.global::<AppTheme>().colors.text.primary)
    .child(text.into())
    .into_any_element()
}

fn card_copyable_value(
    path: SharedString,
    id: ElementId,
    size: Size,
    max_chars: usize,
    cx: &App,
) -> AnyElement {
    let tooltip = path.clone();
    let display = SharedString::from(compact_path(&path, max_chars));
    let copy = IconButton::new(
        ElementId::NamedChild(std::sync::Arc::new(id.clone()), "copy".into()),
        concept(Concept::Copy),
        t!("workspace.inspector.copy_path").into_owned(),
    )
    .with_size(Size::Small)
    .confirming(concept(Concept::Copied))
    .on_click({
        let path = path.clone();
        move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(path.to_string()))
    });
    h_flex()
        .w_full()
        .min_w_0()
        .gap(cx.global::<AppTheme>().style.space.control_gap)
        .child(
            div()
                .id(ElementId::NamedChild(
                    std::sync::Arc::new(id),
                    "value".into(),
                ))
                .flex_1()
                .min_w_0()
                .tooltip(move |window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(tooltip.clone()).build(window, cx)
                })
                .child(card_info_value(display, size, cx)),
        )
        .child(copy)
        .into_any_element()
}

impl SemanticInspector {
    fn navigation_controls(
        &self,
        snapshot: Option<&app::SemanticSnapshot>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let back_target = nearest_valid_history_target(&self.history_back, snapshot);
        let forward_target = nearest_valid_history_target(&self.history_forward, snapshot);
        let back_label = match back_target {
            Some(target) => t!(
                "workspace.inspector.back_with",
                name = target_display_name(target, snapshot)
            )
            .into_owned(),
            None => t!("workspace.inspector.back").into_owned(),
        };
        let forward_label = match forward_target {
            Some(target) => t!(
                "workspace.inspector.forward_with",
                name = target_display_name(target, snapshot)
            )
            .into_owned(),
            None => t!("workspace.inspector.forward").into_owned(),
        };
        h_flex()
            .flex_shrink_0()
            .items_center()
            .gap_1()
            .child(
                IconButton::new(
                    "semantic-inspector-back",
                    Icon::new(concept(Concept::Back)),
                    SharedString::from(back_label),
                )
                .with_size(Size::Small)
                .shortcut(&InspectorBack)
                .disabled(back_target.is_none())
                .on_click(cx.listener(|this, _, window, cx| {
                    this.go_back(window, cx);
                })),
            )
            .child(
                IconButton::new(
                    "semantic-inspector-forward",
                    Icon::new(concept(Concept::Forward)),
                    SharedString::from(forward_label),
                )
                .with_size(Size::Small)
                .shortcut(&InspectorForward)
                .disabled(forward_target.is_none())
                .on_click(cx.listener(|this, _, window, cx| {
                    this.go_forward(window, cx);
                })),
            )
            .into_any_element()
    }

    fn render_canvas_card(
        &mut self,
        card: CanvasCardSelection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match card {
            CanvasCardSelection::Media(card) => self.render_media_card(*card, window, cx),
            CanvasCardSelection::Scene(card) => self.render_scene_card(card, cx),
        }
    }

    fn card_media_request(
        &self,
        card: &MediaCardSelection,
        window: &Window,
    ) -> Option<ThumbnailRequest> {
        let path = card.workspace_path.clone()?;
        let item = MediaItem::new(
            SharedString::from(format!("semantic-inspector-card-{}", card.node)),
            card.title.clone(),
            card.asset_type,
            MediaSource::ProjectFile(path),
        )
        .revision(self.card_load);
        Some(ThumbnailRequest::new(
            item,
            gpui_kit::Size {
                width: px(CARD_PREVIEW_WIDTH),
                height: px(CARD_PREVIEW_WIDTH / CARD_PREVIEW_ASPECT),
            },
            window.scale_factor(),
            MediaFit::Contain,
            DecodeTier::Thumbnail,
        ))
    }

    fn render_media_card(
        &mut self,
        card: MediaCardSelection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let size = theme.style.default_size;
        let snapshot = self.app_state.read(cx).semantic_snapshot().cloned();
        let header_navigation = self.navigation_controls(snapshot.as_deref(), cx);
        let request = self.card_media_request(&card, window);
        let presentation = request.as_ref().map(|request| {
            semantic_thumbnail_presentation(request, &self.thumbnails, &self.extraction, cx)
        });
        let decoded_dimensions = presentation
            .as_ref()
            .and_then(|presentation| presentation.image_metadata())
            .map(|metadata| metadata.dimensions());
        let state = card
            .details
            .as_ref()
            .and_then(app::MediaFileInfo::error)
            .map(|error| match error {
                app::MediaFactError::Missing => MediaState::Missing,
                _ => MediaState::Broken,
            });
        let source = card.workspace_path.clone().map_or_else(
            || MediaSource::Placeholder(MediaState::Missing),
            MediaSource::ProjectFile,
        );
        let preview_focus_ring =
            theme.focus_ring(FocusRingPlacement::Outset, theme.colors.surface.panel);
        let preview = div()
            .id("semantic-inspector-card-preview")
            .w_full()
            .when(card.workspace_path.is_some(), |preview| {
                preview
                    .role(Role::Button)
                    .tab_index(0)
                    .aria_label(t!("assets.action.preview").into_owned())
                    .focus_visible(move |style| style.shadow(preview_focus_ring))
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                        if event.keystroke.key == "enter" || event.keystroke.key == "space" {
                            this.preview_selected_media(cx);
                            cx.stop_propagation();
                        }
                    }))
                    .on_click(cx.listener(|this, _, _, cx| this.preview_selected_media(cx)))
            })
            .child(
                MediaFrame::new(
                    SharedString::from(format!("semantic-inspector-card-frame-{}", card.node)),
                    source,
                )
                .asset_type(card.asset_type)
                .fit(MediaFit::Contain)
                .aspect(Some(CARD_PREVIEW_ASPECT))
                .when_some(presentation.clone(), |frame, presentation| {
                    frame.presentation(presentation)
                })
                .when_some(state, |frame, state| frame.state(state)),
            );
        let mut rows = vec![
            DescriptionItem::new(card_info_label(t!("media.info.filename"), size, cx)).value(
                card_info_value(
                    card.path
                        .rsplit('/')
                        .next()
                        .map_or_else(|| card.title.to_string(), str::to_owned),
                    size,
                    cx,
                ),
            ),
            DescriptionItem::new(card_info_label(t!("media.info.path"), size, cx)).value(
                card_copyable_value(
                    SharedString::from(card.path.clone()),
                    ElementId::Name("semantic-inspector-media-path".into()),
                    size,
                    if self.inspector_width.is_some_and(|width| width < px(380.)) {
                        20
                    } else {
                        34
                    },
                    cx,
                ),
            ),
        ];
        for row in media_info_rows(card.details.as_ref(), card.asset_type, decoded_dimensions) {
            rows.push(
                DescriptionItem::new(card_info_label(t!(row.label), size, cx))
                    .value(card_info_value(row.value, size, cx)),
            );
        }
        rows.push(
            DescriptionItem::new(card_info_label(
                t!("workspace.inspector.media.source"),
                size,
                cx,
            ))
            .value(card_info_value(
                if card.generation.is_some() {
                    t!("workspace.inspector.media.generated").into_owned()
                } else {
                    t!("workspace.inspector.media.imported").into_owned()
                },
                size,
                cx,
            )),
        );
        let mut prompt_item = None;
        if let Some(generation) = card.generation.as_ref() {
            if let Some(provider) = generation.provider.as_deref() {
                rows.push(
                    DescriptionItem::new(card_info_label(
                        t!("workspace.inspector.media.provider"),
                        size,
                        cx,
                    ))
                    .value(card_info_value(provider, size, cx)),
                );
            }
            if let Some(model) = generation.model.as_deref() {
                rows.push(
                    DescriptionItem::new(card_info_label(t!("media.info.model"), size, cx))
                        .value(card_info_value(model, size, cx)),
                );
            }
            if let Some(prompt) = generation.prompt.as_deref() {
                prompt_item = Some(Self::media_prompt_row(
                    SharedString::from(prompt),
                    card.prompt_expanded,
                    size,
                    cx,
                ));
            }
            if !generation.parameters.is_empty() {
                let parameters = generation
                    .parameters
                    .iter()
                    .map(|(name, value)| format!("{name}: {value}"))
                    .collect::<Vec<_>>()
                    .join(" · ");
                rows.push(
                    DescriptionItem::new(card_info_label(t!("media.info.parameters"), size, cx))
                        .value(card_info_value(parameters, size, cx)),
                );
            }
            let generated = generation.generated_milliseconds.or_else(|| {
                card.details
                    .as_ref()
                    .and_then(app::MediaFileInfo::modified_milliseconds)
            });
            if let Some(generated) = generated {
                rows.push(
                    DescriptionItem::new(card_info_label(t!("media.info.generated"), size, cx))
                        .value(card_info_value(
                            crate::format::date_time(
                                generated,
                                crate::snapshot::snapshot_now_millis(),
                            ),
                            size,
                            cx,
                        )),
                );
            }
        }
        let warning = media_warning(card.details.as_ref())
            .or_else(|| {
                presentation
                    .as_ref()
                    .and_then(|presentation| match presentation.state() {
                        MediaState::Missing => Some(t!("workspace.inspector.media_missing").into()),
                        MediaState::Broken | MediaState::Unsupported(_) => {
                            Some(t!("workspace.inspector.media_unreadable").into())
                        }
                        MediaState::Loading
                        | MediaState::Ready
                        | MediaState::PosterUnavailable
                        | MediaState::TooLarge
                        | MediaState::NoPermission
                        | MediaState::RemoteBlocked => None,
                    })
            })
            .or_else(|| {
                card.workspace_path
                    .is_none()
                    .then(|| t!("workspace.inspector.media_missing").into())
            });
        let reveal = card.workspace_path.is_some()
            && card
                .details
                .as_ref()
                .is_none_or(|details| details.error().is_none());
        let interests = request.into_iter().collect::<Vec<_>>();
        let cache = self.thumbnails.clone();
        let card_extraction = self.extraction.clone();
        let cache_id = cache.entity_id();
        let inspector = cx.weak_entity();
        let media_icon = Icon::new(concept(match card.asset_type {
            app::AssetType::Image => Concept::Image,
            app::AssetType::Video => Concept::Video,
            app::AssetType::Audio => Concept::Audio,
            _ => Concept::Document,
        }))
        .with_size(Size::Small)
        .text_color(theme.colors.text.secondary)
        .flex_shrink_0();
        let media_tag = Tag::new()
            .outline()
            .with_size(Size::Small)
            .flex_shrink_0()
            .child(t!("canvas.semantic.card.media"));
        let media_title = div()
            .id("semantic-inspector-media-title")
            .test_support()
            .flex_1()
            .min_w_0()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(|_, _, cx| cx.stop_propagation())
            .on_action(cx.listener(|this, _: &Escape, window, cx| {
                this.cancel_media_title(window, cx);
                cx.stop_propagation();
            }))
            .on_key_down(|event: &KeyDownEvent, _, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "escape") {
                    cx.stop_propagation();
                }
            })
            .child(
                InputField::new(&self.media_title_input)
                    .disabled(self.media_title_saving)
                    .aria_label(t!("workspace.inspector.media_rename").into_owned())
                    .with_size(Size::Small)
                    .w_full(),
            );
        let media_locate = IconButton::new(
            "semantic-inspector-locate",
            Icon::new(concept(Concept::Focus)),
            t!("workspace.inspector.locate"),
        )
        .with_size(Size::Small)
        .on_click(cx.listener(|this, _, _, cx| {
            this.locate_canvas_card(cx);
        }));
        let header = if self.inspector_width.is_some_and(|width| width < px(380.)) {
            v_flex()
                .id("semantic-inspector-header")
                .test_support()
                .w_full()
                .min_w_0()
                .flex_shrink_0()
                .gap(theme.style.space.control_gap)
                .px(theme.style.layout.inspector_padding)
                .py(theme.style.space.control_gap)
                .border_b(theme.style.border.divider_width)
                .border_color(theme.border_hairline())
                .child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .items_center()
                        .gap_2()
                        .child(header_navigation)
                        .child(media_icon)
                        .child(div().flex_1())
                        .child(media_tag)
                        .child(media_locate),
                )
                .child(h_flex().w_full().min_w_0().child(media_title))
        } else {
            h_flex()
                .id("semantic-inspector-header")
                .test_support()
                .w_full()
                .min_w_0()
                .flex_shrink_0()
                .items_center()
                .gap_2()
                .px(theme.style.layout.inspector_padding)
                .py(theme.style.space.control_gap)
                .border_b(theme.style.border.divider_width)
                .border_color(theme.border_hairline())
                .child(header_navigation)
                .child(media_icon)
                .child(media_title)
                .child(media_tag)
                .child(media_locate)
        };
        let panel = v_flex()
            .on_children_prepainted(move |_, window, cx| {
                if cache.read(cx).matches_interest(&interests, &[]) {
                    return;
                }
                let cache = cache.clone();
                let card_extraction = card_extraction.clone();
                let interests = interests.clone();
                let inspector = inspector.clone();
                window.defer(cx, move |window, cx| {
                    let still_current = inspector
                        .read_with(cx, |inspector, _| {
                            inspector.thumbnails.entity_id() == cache_id
                        })
                        .unwrap_or(false);
                    if !still_current {
                        return;
                    }
                    let video_items: Vec<MediaItem> = interests
                        .iter()
                        .filter(|request| request.item.asset_type() == app::AssetType::Video)
                        .map(|request| request.item.clone())
                        .collect();
                    let active_ids = video_items
                        .iter()
                        .map(|item| item.id().clone())
                        .collect();
                    cache.update(cx, |cache, cx| {
                        cache.replace_interest(interests, Vec::new(), window, cx);
                    });
                    card_extraction.update(cx, |extraction, cx| {
                        extraction.set_active("semantic-inspector-card", active_ids, cx);
                        extraction.request_items(&video_items, cx);
                    });
                });
            })
            .id("semantic-inspector")
            .w_full()
            .min_w_0()
            .gap(theme.style.space.section_gap)
            .child(preview)
            .when_some(prompt_item, |panel, item| {
                panel.child(
                    DescriptionList::horizontal()
                        .columns(1)
                        .bordered(false)
                        .label_width(px(88.))
                        .with_size(size)
                        .child(item),
                )
            })
            .child(
                DescriptionList::horizontal()
                    .columns(1)
                    .bordered(false)
                    .label_width(px(88.))
                    .with_size(size)
                    .children(rows),
            )
            .when_some(warning, |panel, warning| {
                panel.child(
                    InlineAlert::new("semantic-inspector-media-warning", warning)
                        .tone(StatusTone::Warning)
                        .detail(card.path.clone()),
                )
            })
            .when_some(card.error.clone(), |panel, error| {
                panel.child(
                    InlineAlert::new("semantic-inspector-media-error", error)
                        .tone(StatusTone::Danger),
                )
            })
            .when(card.loading, |panel| {
                panel.child(
                    typography(div(), TypographyRole::Caption, size, cx)
                        .text_color(theme.colors.text.muted)
                        .child(t!("workspace.inspector.media.loading")),
                )
            })
            .when(reveal, |panel| {
                panel.child(
                    action_button("semantic-inspector-reveal-media", true, cx)
                        .label(t!("media.viewer.reveal"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.reveal_selected_media(window, cx);
                        })),
                )
            });
        let width_probe = inspector_width_probe(cx.weak_entity(), self.inspector_width);
        v_flex()
            .relative()
            .size_full()
            .min_h_0()
            .bg(theme.colors.surface.panel)
            .child(width_probe)
            .child(header)
            .child(
                div().flex_1().min_h_0().w_full().child(
                    ScrollRegion::new("semantic-inspector-scroll").child(
                        v_flex()
                            .w_full()
                            .min_w_0()
                            .px(theme.style.layout.inspector_padding)
                            .pt(theme.style.layout.inspector_padding)
                            .pb(theme.style.layout.section_gap)
                            .child(panel),
                    ),
                ),
            )
            .into_any_element()
    }

    fn media_prompt_row(
        prompt: SharedString,
        expanded: bool,
        size: Size,
        cx: &mut Context<Self>,
    ) -> DescriptionItem {
        let theme = cx.global::<AppTheme>().clone();
        let wrapped = crate::design::wrap_text(
            &prompt,
            TypographyRole::Body,
            size,
            px(CARD_PREVIEW_WIDTH),
            cx,
        );
        let limit = if expanded { usize::MAX } else { 4 };
        let (text, clipped) = crate::design::media::info::clip_lines(&wrapped, limit);
        let content = typography(div().min_w_0(), TypographyRole::Body, size, cx)
            .text_color(theme.colors.text.primary)
            .child(SharedString::from(text))
            .into_any_element();
        let copy = IconButton::new(
            "semantic-inspector-copy-prompt",
            concept(Concept::Copy),
            t!("media.info.copy").into_owned(),
        )
        .with_size(Size::Small)
        .confirming(concept(Concept::Copied))
        .on_click({
            let prompt = prompt.clone();
            move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(prompt.to_string()));
            }
        });
        let toggle = (clipped || expanded).then(|| {
            action_button_sized("semantic-inspector-toggle-prompt", true, Size::Small, cx)
                .ghost()
                .label(if expanded {
                    t!("media.info.collapse").into_owned()
                } else {
                    t!("media.info.expand").into_owned()
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(CanvasCardSelection::Media(card)) = &mut this.canvas_card {
                        card.prompt_expanded = !card.prompt_expanded;
                    }
                    cx.notify();
                }))
        });
        DescriptionItem::new(card_info_label(t!("media.info.prompt"), size, cx)).value(
            v_flex()
                .w_full()
                .min_w_0()
                .gap(theme.style.space.control_gap)
                .child(content)
                .child(
                    h_flex()
                        .w_full()
                        .gap(theme.style.space.control_gap)
                        .child(copy)
                        .when_some(toggle, |row, toggle| row.child(toggle)),
                )
                .into_any_element(),
        )
    }

    fn render_scene_card(&self, card: SceneCardSelection, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let size = theme.style.default_size;
        let snapshot = self.app_state.read(cx).semantic_snapshot().cloned();
        let header_navigation = self.navigation_controls(snapshot.as_deref(), cx);
        let rows = vec![
            DescriptionItem::new(card_info_label(t!("workspace.inspector.name"), size, cx))
                .value(card_info_value(card.title.clone(), size, cx)),
            DescriptionItem::new(card_info_label(t!("media.info.path"), size, cx)).value(
                card_copyable_value(
                    SharedString::from(card.src.clone()),
                    ElementId::Name("semantic-inspector-scene-path".into()),
                    size,
                    if self.inspector_width.is_some_and(|width| width < px(380.)) {
                        20
                    } else {
                        34
                    },
                    cx,
                ),
            ),
        ];
        let scene_icon = Icon::new(concept(Concept::Scene))
            .with_size(Size::Small)
            .text_color(theme.colors.text.secondary)
            .flex_shrink_0();
        let scene_tag = Tag::new()
            .outline()
            .with_size(Size::Small)
            .flex_shrink_0()
            .child(t!("canvas.semantic.card.previz"));
        let scene_locate = IconButton::new(
            "semantic-inspector-locate",
            Icon::new(concept(Concept::Focus)),
            t!("workspace.inspector.locate"),
        )
        .with_size(Size::Small)
        .on_click(cx.listener(|this, _, _, cx| {
            this.locate_canvas_card(cx);
        }));
        let title_tooltip = card.title.clone();
        let scene_title = div()
            .id("semantic-inspector-scene-title")
            .test_support()
            .flex_1()
            .min_w_0()
            .truncate()
            .tooltip(move |window, cx| {
                gpui_kit::component::tooltip::Tooltip::new(title_tooltip.clone())
                    .build(window, cx)
            })
            .child(
                typography(
                    div().truncate(),
                    TypographyRole::SectionTitle,
                    size,
                    cx,
                )
                .text_color(theme.colors.text.primary)
                .child(card.title.clone()),
            );
        let header = if self.inspector_width.is_some_and(|width| width < px(380.)) {
            v_flex()
                .id("semantic-inspector-header")
                .test_support()
                .w_full()
                .min_w_0()
                .flex_shrink_0()
                .gap(theme.style.space.control_gap)
                .px(theme.style.layout.inspector_padding)
                .py(theme.style.space.control_gap)
                .border_b(theme.style.border.divider_width)
                .border_color(theme.border_hairline())
                .child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .items_center()
                        .gap_2()
                        .child(header_navigation)
                        .child(scene_icon)
                        .child(div().flex_1())
                        .child(scene_tag)
                        .child(scene_locate),
                )
                .child(h_flex().w_full().min_w_0().child(scene_title))
        } else {
            h_flex()
                .id("semantic-inspector-header")
                .test_support()
                .w_full()
                .min_w_0()
                .flex_shrink_0()
                .items_center()
                .gap_2()
                .px(theme.style.layout.inspector_padding)
                .py(theme.style.space.control_gap)
                .border_b(theme.style.border.divider_width)
                .border_color(theme.border_hairline())
                .child(header_navigation)
                .child(scene_icon)
                .child(scene_title)
                .child(scene_tag)
                .child(scene_locate)
        };
        let width_probe = inspector_width_probe(cx.weak_entity(), self.inspector_width);
        v_flex()
            .relative()
            .size_full()
            .min_h_0()
            .bg(theme.colors.surface.panel)
            .child(width_probe)
            .child(header)
            .child(
                div().flex_1().min_h_0().w_full().child(
                    ScrollRegion::new("semantic-inspector-scroll").child(
                        v_flex()
                            .id("semantic-inspector")
                            .test_support()
                            .w_full()
                            .min_w_0()
                            .px(theme.style.layout.inspector_padding)
                            .pt(theme.style.layout.inspector_padding)
                            .pb(theme.style.layout.section_gap)
                            .gap(theme.style.space.section_gap)
                            .child(
                                DescriptionList::horizontal()
                                    .columns(1)
                                    .bordered(false)
                                    .label_width(px(88.))
                                    .with_size(size)
                                    .children(rows),
                            )
                            .child(
                                InlineAlert::new(
                                    "semantic-inspector-scene-unavailable",
                                    t!("canvas.semantic.scene_unavailable"),
                                )
                                .tone(StatusTone::Warning),
                            ),
                    ),
                ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use std::sync::Arc;

    use app::{
        CanvasDocument, CanvasNode, CanvasNodeData, GeneratedMedia, MediaContent, MediaNodeKind,
        MediaSource, MediaType, NodeId, Point, GenerationKind, ProviderDescriptor, ProviderModel,
        ProviderModelType, RunDisposition, SemanticModelParameterType, Target, WorkspacePath,
    };
    use app::test_support::{
        ScriptedMediaProvider, ScriptedTextProvider, ScriptedTextStep, TextEvent,
    };
    use app::{FinishReason, ModelConfig, ProviderConfig, Protocol, TextProviderChange};
    use project_model::{Diagnostic, DiagnosticCode, DiagnosticError, Severity, SymbolId};

    use super::{
        AppState, CanvasCardSelection, DiffLine, GenerationModelChoice, GenerationPreview,
        GenerationWarningKind, INPUT_THUMBNAIL_ASPECT, INPUT_THUMBNAIL_WIDTH, InputCandidateSource,
        MediaCardSelection, MediaState, ParameterControl, PendingEdit, ResolvedMediaLabel,
        SemanticInspector, SemanticInspectorEvent, ThumbnailRequest, add_input_menu_entries,
        alias_replacement, canvas_image_candidates, compact_candidate_title, compact_path,
        description_replacement, empty_state_variant, entity_name_value_range, fenced_markdown,
        generation_model_options, generation_outcome_error, generation_provider_options,
        generation_warning_kind, image_extension, input_picker_filtered_candidates,
        input_primary_image_path, input_target_display_name, is_multi_select_role, line_diff,
        media_display_name, media_element, media_filename, media_info_rows, media_insertion,
        media_path, media_primary_badge_label, media_reference, media_reorder_replacement,
        media_rows, media_set_primary_label, media_warning, normalized_media_key,
        parameter_control, parse_parameter_lines, pending_replacement,
        preview_slot_source_details, resolve_media_label, select_options_changed,
        semantic_thumbnail_presentation, semantic_thumbnail_request, slugify, unique_id,
        variant_description_for_copy, input_roles_for_generation, variant_element_range, variant_insertion,
        variant_name_attribute, variant_name_error, variant_suggestions, workspace_media_path,
    };
    use crate::canvas::nodes::semantic::CanvasMediaNode;
    use crate::canvas::nodes::semantic::SemanticInspectorTarget;
    use crate::design::EmptyStateVariant;
    use gpui_kit::base::test_support::texts;
    use gpui_kit::component::WindowExt as _;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AppContext as _, Focusable as _, Modifiers, MouseButton, ScrollDelta, ScrollEvent, point,
        px, size,
    };
    use std::collections::BTreeSet;
    use std::path::Path;
    use std::time::Duration;

    #[test]
    fn name_attribute_range_targets_the_value_only() {
        let source = "<entity id=\"a\" kind=\"character\" name=\"Lin &amp; Xiao\">\n</entity>";
        let range = entity_name_value_range(source).expect("name range");
        assert_eq!(&source[range], "Lin &amp; Xiao");
    }

    #[test]
    fn alias_replacement_inserts_replaces_and_removes_root_aliases() {
        let empty =
            "<entity id=\"a\" kind=\"character\" name=\"A\">\n  <summary>S</summary>\n</entity>";
        let (range, replacement) = alias_replacement(empty, &["One".to_owned()]).expect("insert");
        assert_eq!(&empty[range.clone()], "");
        assert_eq!(replacement, "  <alias>One</alias>\n");
        let updated = format!(
            "{}{}{}",
            &empty[..range.start],
            replacement,
            &empty[range.end..]
        );
        assert!(updated.contains("<alias>One</alias>"));
        let (range, replacement) =
            alias_replacement(&updated, &["Two".to_owned()]).expect("replace");
        assert_eq!(&updated[range], "  <alias>One</alias>\n");
        assert_eq!(replacement, "  <alias>Two</alias>\n");
        let (range, replacement) = alias_replacement(&updated, &[]).expect("remove");
        assert_eq!(&updated[range], "  <alias>One</alias>\n");
        assert_eq!(replacement, "");
    }

    #[test]
    fn alias_replacement_never_removes_a_following_variant() {
        let source = "<entity id=\"a\" kind=\"character\" name=\"A\">\n  <alias>One</alias><variant id=\"default\" name=\"B\"><desc /></variant>\n</entity>";
        let (range, replacement) = alias_replacement(source, &[]).expect("remove");
        let updated = format!(
            "{}{}{}",
            &source[..range.start],
            replacement,
            &source[range.end..]
        );
        assert!(updated.contains("<variant id=\"default\""));
        assert!(!updated.contains("<alias>One</alias>"));
    }

    #[test]
    fn alias_replacement_keeps_variant_aliases_untouched() {
        let source = "<entity id=\"a\" kind=\"character\" name=\"A\">\n  <variant id=\"default\" name=\"B\">\n    <alias>Inner</alias>\n  </variant>\n</entity>";
        let (_, replacement) = alias_replacement(source, &["Outer".to_owned()]).expect("insert");
        assert!(replacement.contains("Outer"));
        assert!(!replacement.contains("Inner"));
    }

    #[test]
    fn description_replacement_edits_the_selected_variant_only() {
        let source = "<entity id=\"a\" kind=\"character\" name=\"A\">\n  <variant id=\"default\" name=\"Base\">\n    <desc>Old</desc>\n  </variant>\n  <variant id=\"alt\" name=\"Alt\">\n    <desc>Keep</desc>\n  </variant>\n</entity>";
        let (range, replacement) =
            description_replacement(source, "default", "New").expect("description");
        let updated = format!(
            "{}{}{}",
            &source[..range.start],
            replacement,
            &source[range.end..]
        );
        assert!(updated.contains("<desc>New</desc>"));
        assert!(updated.contains("<desc>Keep</desc>"));
    }

    #[test]
    fn media_reorder_moves_the_requested_element_first() {
        let source = "<entity id=\"a\" kind=\"character\" name=\"A\">\n  <variant id=\"default\" name=\"Base\">\n    <desc />\n    <media id=\"primary\" src=\"media/imports/a.png\" name=\"A\" />\n    <media id=\"costume\" src=\"media/imports/b.png\" name=\"B\" />\n  </variant>\n</entity>";
        let order = vec!["costume".to_owned(), "primary".to_owned()];
        let (range, replacement) =
            media_reorder_replacement(source, "default", &order).expect("reorder");
        let updated = format!(
            "{}{}{}",
            &source[..range.start],
            replacement,
            &source[range.end..]
        );
        let costume = updated.find("id=\"costume\"").expect("costume");
        let primary = updated.find("id=\"primary\"").expect("primary");
        assert!(costume < primary);
        assert!(updated.contains("media/imports/a.png"));
        assert!(updated.contains("media/imports/b.png"));
    }

    #[test]
    fn pending_replacement_recomputes_a_name_after_the_disk_version_moves() {
        let source =
            "<entity id=\"a\" kind=\"character\" name=\"Old\">\n  <alias>One</alias>\n</entity>";
        let pending = PendingEdit::Name {
            name: "New".to_owned(),
        };
        let (range, expected, replacement) =
            pending_replacement(source, &pending).expect("name replacement");
        assert_eq!(expected, "Old");
        assert_eq!(replacement, "New");
        assert_eq!(&source[range], "Old");
    }

    #[test]
    fn generation_outcome_error_reports_failed_and_unknown_diagnostics() {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let diagnostic = Diagnostic::new(
            DiagnosticCode::INVALID_PARAMETER,
            Severity::Error,
            0..1,
            String::new(),
        )
        .with_field("prompt");
        let message =
            generation_outcome_error(RunDisposition::Failed, &[diagnostic]).expect("message");
        assert_eq!(message.as_ref(), "Parameter \"prompt\" is invalid");
        assert!(!message.contains("%{"));
        let message = generation_outcome_error(
            RunDisposition::Failed,
            &[Diagnostic::new(
                DiagnosticCode::RUN_FAILURE,
                Severity::Error,
                0..0,
                String::new(),
            )
            .with_error(DiagnosticError::new("providers.bad_response"))],
        )
        .expect("message");
        assert_eq!(
            message.as_ref(),
            "The provider returned an unreadable response. Try again, or switch models if it repeats."
        );
        let message = generation_outcome_error(
            RunDisposition::ResultUnknown,
            &[Diagnostic::new(
                DiagnosticCode::RUN_FAILURE,
                Severity::Error,
                0..0,
                String::new(),
            )
            .with_error(DiagnosticError::new("providers.result_unknown"))],
        )
        .expect("message");
        assert_eq!(
            message.as_ref(),
            "The result status is unknown. Check the provider console before retrying."
        );
        let message = generation_outcome_error(
            RunDisposition::ResultUnknown,
            &[Diagnostic::new(
                DiagnosticCode::MODEL_UNAVAILABLE,
                Severity::Error,
                0..1,
                String::new(),
            )],
        )
        .expect("message");
        assert_eq!(message.as_ref(), "The selected model is unavailable");
        let message = generation_outcome_error(
            RunDisposition::Blocked,
            &[Diagnostic::new(
                DiagnosticCode::MISSING_OUTPUT,
                Severity::Error,
                0..1,
                String::new(),
            )],
        )
        .expect("message");
        assert_eq!(message.as_ref(), "The generated output is missing");
        let message = generation_outcome_error(
            RunDisposition::Failed,
            &[Diagnostic::new(
                DiagnosticCode::INVALID_PARAMETER,
                Severity::Error,
                0..1,
                String::new(),
            )],
        )
        .expect("message");
        assert!(!message.contains("%{"));
    }

    #[test]
    fn generation_outcome_error_falls_back_for_empty_diagnostics() {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        assert_eq!(
            generation_outcome_error(RunDisposition::Failed, &[])
                .expect("message")
                .as_ref(),
            "Failed"
        );
        assert_eq!(
            generation_outcome_error(RunDisposition::ResultUnknown, &[])
                .expect("message")
                .as_ref(),
            "Needs checking"
        );
        assert_eq!(
            generation_outcome_error(RunDisposition::Blocked, &[])
                .expect("message")
                .as_ref(),
            "Blocked by an upstream node"
        );
    }

    #[test]
    fn generation_outcome_error_is_absent_for_success_and_cancelled_outcomes() {
        for disposition in [
            RunDisposition::Ready,
            RunDisposition::Adopted,
            RunDisposition::Locked,
            RunDisposition::Cancelled,
        ] {
            assert!(
                generation_outcome_error(disposition, &[]).is_none(),
                "{disposition:?}"
            );
        }
    }

    #[test]
    fn line_diff_marks_only_the_changed_lines() {
        let lines = line_diff("one\ntwo\n", "one\nthree\n");
        assert!(matches!(lines.first(), Some(DiffLine::Context(line)) if line.as_str() == "one"));
        assert!(matches!(lines.get(1), Some(DiffLine::Removed(line)) if line.as_str() == "two"));
        assert!(matches!(lines.get(2), Some(DiffLine::Added(line)) if line.as_str() == "three"));
    }

    #[test]
    fn parameter_lines_ignore_empty_and_reserved_names() {
        let params = parse_parameter_lines(
            "size=1024\n\nquality = high\nprovider=nope\nmodel=no\nsize=2048\nbad name=x",
        );
        assert_eq!(
            params,
            vec![
                ("size".to_owned(), "2048".to_owned()),
                ("quality".to_owned(), "high".to_owned())
            ]
        );
    }

    #[test]
    fn parameter_entries_round_trip_values_with_equals_and_order() {
        let entries = vec![
            ("size".to_owned(), "1024=large".to_owned()),
            ("custom_flag".to_owned(), "a b".to_owned()),
            ("quality".to_owned(), "high".to_owned()),
        ];
        let text = super::format_parameter_entries(&entries);
        assert_eq!(text, "size=1024=large\ncustom_flag=a b\nquality=high");
        assert_eq!(parse_parameter_lines(&text), entries);
    }

    #[test]
    fn variant_elements_expose_names_and_ranges() {
        let source = "<entity id=\"a\" kind=\"character\" name=\"A\">\n  <variant id=\"default\" name=\"Base\">\n    <desc />\n  </variant>\n  <variant id=\"alt\" name=\"Alt\">\n    <desc />\n  </variant>\n</entity>";
        let (range, expected) = variant_name_attribute(source, "alt").expect("name range");
        assert_eq!(&source[range.clone()], "Alt");
        assert_eq!(expected, "Alt");
        let range = variant_element_range(source, "alt").expect("variant range");
        assert!(!source[range.clone()].contains("id=\"default\""));
        assert!(source[range].contains("id=\"alt\""));
    }

    #[test]
    fn variant_names_reject_empty_duplicates_and_control_characters() {
        let variants = vec![
            ("default".to_owned(), "Young".to_owned()),
            ("alt".to_owned(), "Old".to_owned()),
        ];
        assert_eq!(
            variant_name_error(&variants, ""),
            Some("workspace.inspector.variant_name_required")
        );
        assert_eq!(
            variant_name_error(&variants, "young"),
            Some("workspace.inspector.variant_name_duplicate")
        );
        assert_eq!(
            variant_name_error(&variants, "Bad\nName"),
            Some("workspace.inspector.invalid_text")
        );
        assert_eq!(variant_name_error(&variants, "Elder"), None);
    }

    #[test]
    fn variant_ids_are_unique_slugs() {
        assert_eq!(slugify("Young Link"), "young-link");
        assert_eq!(slugify("  Hero  "), "hero");
        assert_eq!(slugify("英雄"), "");
        let taken = ["default".to_owned(), "young-link".to_owned()]
            .into_iter()
            .collect::<BTreeSet<_>>();
        assert_eq!(unique_id("young-link", "variant", &taken), "young-link-2");
        assert_eq!(unique_id("", "variant", &taken), "variant");
        let taken = ["variant".to_owned(), "variant-2".to_owned()]
            .into_iter()
            .collect::<BTreeSet<_>>();
        assert_eq!(unique_id("", "variant", &taken), "variant-3");
    }

    #[test]
    fn generated_ids_start_with_a_letter_and_fit_the_id_limit() {
        let mut taken = BTreeSet::new();
        assert_eq!(
            unique_id(&slugify("3D Model"), "variant", &taken),
            "variant-3d-model"
        );
        assert_eq!(unique_id(&slugify("default"), "image", &taken), "default-2");
        taken.insert("default-2".to_owned());
        assert_eq!(unique_id(&slugify("default"), "image", &taken), "default-3");
        let long = "a".repeat(80);
        let id = unique_id(&long, "image", &taken);
        assert_eq!(id.len(), SymbolId::MAX_BYTES);
        taken.insert(id);
        let suffixed = unique_id(&long, "image", &taken);
        assert!(suffixed.len() <= SymbolId::MAX_BYTES);
        assert!(suffixed.ends_with("-2"));
    }

    #[test]
    fn variant_insertion_keeps_indentation_and_lands_before_the_close_tag() {
        let source = "<entity id=\"a\" kind=\"character\" name=\"A\">\n  <variant id=\"default\" name=\"Base\">\n    <desc />\n  </variant>\n</entity>\n";
        let (range, replacement) =
            variant_insertion(source, "alt", "Alt \"Two\"", "").expect("insertion");
        assert_eq!(range.start, source.find("</entity>").expect("close tag"));
        assert_eq!(&source[range.clone()], "");
        assert_eq!(
            replacement,
            "  <variant id=\"alt\" name=\"Alt &quot;Two&quot;\">\n    <desc />\n  </variant>\n"
        );
        let updated = format!(
            "{}{}{}",
            &source[..range.start],
            replacement,
            &source[range.end..]
        );
        assert!(updated.contains("  </variant>\n  <variant id=\"alt\""));
        assert!(updated.ends_with("  </variant>\n</entity>\n"));
    }

    #[test]
    fn variant_insertion_copies_and_escapes_the_current_description_when_requested() {
        let source = "<entity id=\"a\" kind=\"character\" name=\"A\">\n  <variant id=\"default\" name=\"Base\">\n    <desc />\n  </variant>\n</entity>\n";
        let current = "Rain & <wind> \"strong\"";
        let copied = variant_description_for_copy(true, Some(current));
        let (_, replacement) =
            variant_insertion(source, "alt", "Alt", &copied).expect("insertion");
        assert!(
            replacement.contains(
                "    <desc>Rain &amp; &lt;wind&gt; \"strong\"</desc>\n  </variant>"
            ),
            "{replacement}"
        );
        let not_copied = variant_description_for_copy(false, Some(current));
        assert!(not_copied.is_empty());
        let (_, replacement) =
            variant_insertion(source, "alt", "Alt", &not_copied).expect("insertion");
        assert!(replacement.contains("    <desc />\n  </variant>"));
        assert!(variant_description_for_copy(true, None).is_empty());
    }

    #[test]
    fn variant_suggestions_follow_the_entity_kind() {
        let character = variant_suggestions(Some(app::EntityKind::Character));
        let location = variant_suggestions(Some(app::EntityKind::Location));
        let prop = variant_suggestions(Some(app::EntityKind::Prop));
        assert_eq!(
            character,
            &[
                "workspace.inspector.variant_suggestion.casual",
                "workspace.inspector.variant_suggestion.battle_worn",
                "workspace.inspector.variant_suggestion.formal",
                "workspace.inspector.variant_suggestion.young",
            ]
        );
        assert_eq!(
            location,
            &[
                "workspace.inspector.variant_suggestion.day",
                "workspace.inspector.variant_suggestion.night",
                "workspace.inspector.variant_suggestion.rainy",
                "workspace.inspector.variant_suggestion.ruined",
            ]
        );
        assert_eq!(
            prop,
            &[
                "workspace.inspector.variant_suggestion.intact",
                "workspace.inspector.variant_suggestion.damaged",
                "workspace.inspector.variant_suggestion.close_up",
            ]
        );
        assert!(!variant_suggestions(Some(app::EntityKind::Style)).is_empty());
        assert!(!variant_suggestions(Some(app::EntityKind::Other)).is_empty());
        assert!(variant_suggestions(Some(app::EntityKind::Voice)).is_empty());
        assert!(variant_suggestions(None).is_empty());
    }

    #[test]
    fn media_ids_and_paths_are_unique_and_keep_the_extension() {
        assert_eq!(
            image_extension(Path::new("Shot.PNG")),
            Some("png".to_owned())
        );
        assert_eq!(
            image_extension(Path::new("photo.jpeg")),
            Some("jpeg".to_owned())
        );
        assert_eq!(image_extension(Path::new("notes.txt")), None);
        assert_eq!(image_extension(Path::new("image")), None);
        for extension in ["png", "jpg", "jpeg", "webp", "avif", "gif"] {
            assert_eq!(
                image_extension(Path::new(&format!("image.{extension}"))),
                Some(extension.to_owned())
            );
        }
        assert_eq!(
            media_display_name(Path::new("/tmp/Hero & Co.png")),
            "Hero & Co"
        );
        let mut taken = ["hero-co".to_owned()].into_iter().collect::<BTreeSet<_>>();
        assert_eq!(
            unique_id(&slugify("Hero & Co"), "image", &taken),
            "hero-co-2"
        );
        taken.insert("hero-co-2".to_owned());
        assert_eq!(
            unique_id(&slugify("Hero & Co"), "image", &taken),
            "hero-co-3"
        );
        assert_eq!(
            media_path("hero", "default", "hero-co-2", "webp"),
            "media/imports/hero-default-hero-co-2.webp"
        );
    }

    #[test]
    fn media_insertion_appends_with_indentation_and_escapes_attributes() {
        let source = "<entity id=\"a\" kind=\"character\" name=\"A\">\n  <variant id=\"default\" name=\"Base\">\n    <desc />\n    <media id=\"primary\" src=\"media/imports/a.png\" name=\"A\" />\n  </variant>\n</entity>";
        let (range, replacement) = media_insertion(
            source,
            "default",
            &[(
                "hero-2".to_owned(),
                "media/imports/hero-default-hero-2.png".to_owned(),
                "Hero & \"Two\"".to_owned(),
            )],
        )
        .expect("insertion");
        assert_eq!(&source[range.clone()], "");
        assert_eq!(
            replacement,
            "    <media id=\"hero-2\" src=\"media/imports/hero-default-hero-2.png\" name=\"Hero &amp; &quot;Two&quot;\" />\n"
        );
        let updated = format!(
            "{}{}{}",
            &source[..range.start],
            replacement,
            &source[range.end..]
        );
        assert!(updated.contains("name=\"Hero &amp; &quot;Two&quot;\" />\n  </variant>"));
        assert_eq!(
            media_element("a", "media/imports/a&b.png", "A <B>"),
            "<media id=\"a\" src=\"media/imports/a&amp;b.png\" name=\"A &lt;B&gt;\" />"
        );
        assert!(media_insertion(source, "alt", &[]).is_none());
    }

    #[test]
    fn media_insertion_into_a_variant_without_media_stays_inside_the_variant() {
        let source = "<entity id=\"a\" kind=\"character\" name=\"A\">\n  <variant id=\"default\" name=\"Base\">\n    <desc />\n  </variant>\n</entity>";
        let media = [(
            "primary".to_owned(),
            "media/imports/a.png".to_owned(),
            "A".to_owned(),
        )];
        let (range, replacement) = media_insertion(source, "default", &media).expect("insertion");
        assert_eq!(
            replacement,
            "    <media id=\"primary\" src=\"media/imports/a.png\" name=\"A\" />\n"
        );
        let updated = format!(
            "{}{}{}",
            &source[..range.start],
            replacement,
            &source[range.end..]
        );
        assert!(updated.contains("    <desc />\n    <media"));
        let inline = "<entity id=\"a\" kind=\"character\" name=\"A\">\n  <variant id=\"default\" name=\"Base\"><desc /></variant>\n</entity>";
        let (range, replacement) = media_insertion(inline, "default", &media).expect("inline");
        assert_eq!(
            replacement,
            " <media id=\"primary\" src=\"media/imports/a.png\" name=\"A\" />"
        );
        let updated = format!(
            "{}{}{}",
            &inline[..range.start],
            replacement,
            &inline[range.end..]
        );
        assert!(updated.contains("<desc /> <media"));
    }

    const HERO_ENTITY: &str = r#"<entity id="hero" kind="character" name="Hero">
  <variant id="default" name="Young">
    <desc>Old</desc>
  </variant>
</entity>
"#;

    const HERO_ENTITY_EXTERNAL: &str = r#"<entity id="hero" kind="character" name="Hero">
  <variant id="default" name="Young">
    <desc>External</desc>
  </variant>
</entity>
"#;

    const HERO_ENTITY_WITH_MEDIA: &str = r#"<entity id="hero" kind="character" name="Hero">
  <variant id="default" name="Young">
    <desc>Old</desc>
    <media id="portrait" src="media/imports/hero.png" name="Old Portrait" />
  </variant>
</entity>
"#;

    const HERO_SHOT: &str = r#"<image-gen id="shot" name="Shot">
  <params provider="studio" model="image-preview" />
  <prompt>paint a doorway</prompt>
</image-gen>
"#;

    const SCRIPT_DOCUMENT: &str = r#"---
id: script
kind: script
name: Script
summary: First episode
---

## Scene {#s01}

@{hero} enters.
"#;

    struct InspectorProject {
        runtime: tokio::runtime::Runtime,
        harness: app::test_support::TestAppHarness,
        path: app::WorkspacePath,
        state: gpui_kit::Entity<AppState>,
        _directory: tempfile::TempDir,
    }

    fn start_inspector_project(cx: &mut gpui_kit::TestAppContext) -> InspectorProject {
        start_inspector_project_with_defaults(cx, app::CreativeDefaults::default())
    }

    fn start_inspector_project_with_defaults(
        cx: &mut gpui_kit::TestAppContext,
        defaults: app::CreativeDefaults,
    ) -> InspectorProject {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        crate::state::runtime::install(runtime.handle().clone());
        let harness = runtime
            .block_on(app::test_support::TestAppHarness::start())
            .expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        runtime
            .block_on(
                handle.create_semantic_project(
                    app::NewSemanticProject::new(directory.path().to_path_buf(), "Inspector")
                        .with_creative_defaults(defaults),
                ),
            )
            .expect("project created");
        let path = app::WorkspacePath::parse("entities/hero.xml").expect("entity path");
        runtime
            .block_on(handle.write_project_file(&path, HERO_ENTITY, None))
            .expect("entity written");
        let shot_path = app::WorkspacePath::parse("canvases/main/nodes/shot.xml").expect("shot path");
        runtime
            .block_on(handle.write_project_file(&shot_path, HERO_SHOT, None))
            .expect("shot written");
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
        InspectorProject {
            runtime,
            harness,
            path,
            state,
            _directory: directory,
        }
    }

    fn install_preview_text_provider(project: &InspectorProject) {
        let provider = Arc::new(ScriptedTextProvider::new());
        provider.push_step(ScriptedTextStep::events(vec![
            TextEvent::TextDelta {
                block_id: "block-1".to_owned(),
                text: "the written line".to_owned(),
            },
            TextEvent::Finished {
                reason: FinishReason::Stop,
            },
        ]));
        project.harness.install_text_provider(provider);
        let handle = project.harness.handle();
        let config = ProviderConfig::new(
            "local-test",
            "https://example.com/v1".parse().expect("url"),
            Protocol::OpenAiCompletions,
        )
        .with_label("Local Test")
        .with_models(vec![ModelConfig::new("test-model", "Test Model")]);
        let settings = project.runtime.block_on(handle.settings()).expect("settings");
        project
            .runtime
            .block_on(handle.apply_text_provider_settings(
                settings.revision().clone(),
                TextProviderChange::Upsert {
                    config,
                    api_key: Some("test-key".to_owned()),
                },
            ))
            .expect("text provider settings");
    }

    fn add_preview_text_node(project: &InspectorProject, cx: &mut gpui_kit::TestAppContext) {
        let path = WorkspacePath::parse("canvases/main/nodes/line.xml").expect("line path");
        let source = r#"<text-gen id="line" name="Line">
  <params provider="local-test" model="test-model" />
  <prompt>write a line</prompt>
</text-gen>
"#;
        let handle = project.harness.handle();
        project
            .runtime
            .block_on(handle.write_project_file(&path, source, None))
            .expect("line written");
        project
            .runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        cx.update(|cx| project.state.update(cx, |state, cx| state.resync(cx)));
    }

    fn write_inspector_source(
        project: &InspectorProject,
        path: &str,
        source: &str,
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let path = WorkspacePath::parse(path).expect("workspace path");
        let handle = project.harness.handle();
        project
            .runtime
            .block_on(handle.write_project_file(&path, source, None))
            .expect("file written");
        project
            .runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        cx.update(|cx| project.state.update(cx, |state, cx| state.resync(cx)));
    }

    fn type_description(
        window: &mut gpui_kit::VisualTestContext,
        inspector: &gpui_kit::Entity<SemanticInspector>,
        text: &str,
    ) {
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| {
                inspector.description_input.update(cx, |input, cx| {
                    input.set_value(text.to_owned(), window, cx);
                    input.focus_handle(cx).focus(window, cx);
                });
            });
        });
    }

    fn wait_for_inspector(
        window: &mut gpui_kit::VisualTestContext,
        runtime: &tokio::runtime::Runtime,
        inspector: &gpui_kit::Entity<SemanticInspector>,
        predicate: impl Fn(&SemanticInspector) -> bool,
    ) {
        for _ in 0..600 {
            window.run_until_parked();
            if window.update(|_, cx| predicate(inspector.read(cx))) {
                return;
            }
            runtime.block_on(async {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            });
        }
        panic!("condition not reached");
    }

    fn wait_for_dialog(
        window: &mut gpui_kit::VisualTestContext,
        runtime: &tokio::runtime::Runtime,
    ) {
        for _ in 0..600 {
            window.run_until_parked();
            if window.update(|window, cx| window.has_active_dialog(cx)) {
                return;
            }
            runtime.block_on(async {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            });
        }
        panic!("dialog did not open");
    }

    #[gpui_kit::test]
    fn a_focused_description_keeps_its_baseline_and_conflicts_with_an_external_edit(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let project = start_inspector_project(cx);
        let (inspector, window) = cx.add_window_view(|window, cx| {
            SemanticInspector::new(project.state.clone(), window, cx)
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| inspector.select("hero", window, cx));
        });
        type_description(window, &inspector, "Mine");
        let handle = project.harness.handle();
        let revision = handle
            .semantic_source_revision(&project.path)
            .expect("revision")
            .expect("source revision");
        project
            .runtime
            .block_on(handle.write_project_file(
                &project.path,
                HERO_ENTITY_EXTERNAL,
                Some(revision),
            ))
            .expect("external write");
        project
            .runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        window.update(|_, cx| {
            project.state.update(cx, |state, cx| state.resync(cx));
        });
        window.run_until_parked();
        window.update(|_, cx| {
            let inspector = inspector.read(cx);
            assert_eq!(
                inspector
                    .description_input
                    .read(cx)
                    .value()
                    .to_string()
                    .trim(),
                "Mine"
            );
            assert_eq!(inspector.last_saved_description, "Old");
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| inspector.commit_description(window, cx));
        });
        wait_for_inspector(window, &project.runtime, &inspector, |inspector| {
            inspector.conflict.is_some()
        });
        let bytes = project
            .runtime
            .block_on(handle.read_project_file(&project.path))
            .expect("entity read");
        let text = String::from_utf8(bytes).expect("utf8");
        assert!(text.contains("External"));
        assert!(!text.contains("Mine"));
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    #[gpui_kit::test]
    fn a_pending_selection_saves_the_next_description_edit_before_switching(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let project = start_inspector_project(cx);
        let (inspector, window) = cx.add_window_view(|window, cx| {
            SemanticInspector::new(project.state.clone(), window, cx)
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| inspector.select("hero", window, cx));
        });
        type_description(window, &inspector, "Mine");
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| {
                inspector.pending_selection = Some("other".to_owned());
                inspector.finish_pending_selection(window, cx);
            });
        });
        window.update(|_, cx| {
            let inspector = inspector.read(cx);
            assert_eq!(inspector.selected_address(), Some("hero"));
            assert!(inspector.is_saving());
        });
        wait_for_inspector(window, &project.runtime, &inspector, |inspector| {
            !inspector.is_saving() && inspector.selected_address() == Some("other")
        });
        let handle = project.harness.handle();
        let bytes = project
            .runtime
            .block_on(handle.read_project_file(&project.path))
            .expect("entity read");
        let text = String::from_utf8(bytes).expect("utf8");
        assert!(text.contains("<desc>Mine</desc>"));
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    #[gpui_kit::test]
    fn inspector_history_tracks_navigation_and_clears_forward_on_open(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let project = start_inspector_project(cx);
        let (inspector, window) = cx.add_window_view(|window, cx| {
            SemanticInspector::new(project.state.clone(), window, cx)
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| {
                let hero = SemanticInspectorTarget::Address("hero".to_owned());
                let shot = SemanticInspectorTarget::Address("shot".to_owned());
                inspector.open_target(hero.clone(), window, cx);
                inspector.open_target(hero.clone(), window, cx);
                assert_eq!(inspector.selected_address(), Some("hero"));
                assert!(inspector.history_back.is_empty());
                inspector.open_target(shot.clone(), window, cx);
                assert_eq!(inspector.selected_address(), Some("shot"));
                assert_eq!(inspector.history_back, vec![hero.clone()]);
                inspector.go_back(window, cx);
                assert_eq!(inspector.selected_address(), Some("hero"));
                assert!(inspector.history_back.is_empty());
                assert_eq!(inspector.history_forward, vec![shot.clone()]);
                inspector.go_forward(window, cx);
                assert_eq!(inspector.selected_address(), Some("shot"));
                assert_eq!(inspector.history_back, vec![hero.clone()]);
                assert!(inspector.history_forward.is_empty());
                inspector.go_back(window, cx);
                assert_eq!(inspector.selected_address(), Some("hero"));
                assert_eq!(inspector.history_forward, vec![shot.clone()]);
                inspector.open_target(shot, window, cx);
                assert_eq!(inspector.selected_address(), Some("shot"));
                assert_eq!(inspector.history_back, vec![hero]);
                assert!(inspector.history_forward.is_empty());
            });
        });
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    #[gpui_kit::test]
    fn inspector_history_caps_each_stack_at_fifty(cx: &mut gpui_kit::TestAppContext) {
        let project = start_inspector_project(cx);
        let (inspector, window) = cx.add_window_view(|window, cx| {
            SemanticInspector::new(project.state.clone(), window, cx)
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| {
                let hero = SemanticInspectorTarget::Address("hero".to_owned());
                let shot = SemanticInspectorTarget::Address("shot".to_owned());
                for index in 0..60 {
                    let target = if index % 2 == 0 {
                        hero.clone()
                    } else {
                        shot.clone()
                    };
                    inspector.open_target(target, window, cx);
                }
                assert_eq!(inspector.history_back.len(), super::INSPECTOR_HISTORY_LIMIT);
                for _ in 0..60 {
                    inspector.go_back(window, cx);
                }
                assert_eq!(
                    inspector.history_forward.len(),
                    super::INSPECTOR_HISTORY_LIMIT
                );
                assert!(inspector.history_back.len() <= super::INSPECTOR_HISTORY_LIMIT);
            });
        });
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    #[gpui_kit::test]
    fn inspector_history_skips_deleted_targets(cx: &mut gpui_kit::TestAppContext) {
        let project = start_inspector_project(cx);
        write_inspector_source(
            &project,
            "entities/temp.xml",
            "<entity id=\"temp\" kind=\"character\" name=\"Temp\">\n  <variant id=\"default\" name=\"Base\">\n    <desc />\n  </variant>\n</entity>\n",
            cx,
        );
        let (inspector, window) = cx.add_window_view(|window, cx| {
            SemanticInspector::new(project.state.clone(), window, cx)
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| {
                inspector.open_target(
                    SemanticInspectorTarget::Address("hero".to_owned()),
                    window,
                    cx,
                );
                inspector.open_target(
                    SemanticInspectorTarget::Address("temp".to_owned()),
                    window,
                    cx,
                );
                inspector.open_target(
                    SemanticInspectorTarget::Address("shot".to_owned()),
                    window,
                    cx,
                );
                assert_eq!(inspector.history_back.len(), 2);
            });
        });
        let handle = project.harness.handle();
        let temp = SymbolId::parse("temp").expect("temp symbol");
        let epoch = handle.project_epoch().expect("project epoch");
        project
            .runtime
            .block_on(handle.delete_semantic_symbol_permanently(
                epoch,
                app::NodeKey::global(temp),
                app::CancellationToken::new(),
            ))
            .expect("temp deleted");
        project
            .runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        window.update(|_, cx| {
            project.state.update(cx, |state, cx| state.resync(cx));
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| {
                inspector.go_back(window, cx);
                assert_eq!(inspector.selected_address(), Some("hero"));
                assert!(inspector.history_back.is_empty());
                let snapshot = inspector
                    .app_state
                    .read(cx)
                    .semantic_snapshot()
                    .cloned()
                    .expect("snapshot");
                assert!(
                    super::nearest_valid_history_target(
                        &inspector.history_back,
                        Some(snapshot.as_ref())
                    )
                    .is_none()
                );
                inspector.go_back(window, cx);
                assert_eq!(inspector.selected_address(), Some("hero"));
            });
        });
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    #[gpui_kit::test]
    fn inspector_history_clears_when_the_project_changes(cx: &mut gpui_kit::TestAppContext) {
        let project = start_inspector_project(cx);
        let (inspector, window) = cx.add_window_view(|window, cx| {
            SemanticInspector::new(project.state.clone(), window, cx)
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| {
                inspector.open_target(
                    SemanticInspectorTarget::Address("hero".to_owned()),
                    window,
                    cx,
                );
                inspector.open_target(
                    SemanticInspectorTarget::Address("shot".to_owned()),
                    window,
                    cx,
                );
                inspector.go_back(window, cx);
                assert!(!inspector.history_forward.is_empty());
            });
        });
        window.update(|_, cx| {
            project.state.update(cx, |_, cx| {
                cx.emit(crate::state::AppStateEvent::ProjectChanged);
            });
        });
        window.run_until_parked();
        window.update(|_, cx| {
            let inspector = inspector.read(cx);
            assert!(inspector.history_back.is_empty());
            assert!(inspector.history_forward.is_empty());
            assert_eq!(inspector.selected_address(), None);
        });
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    #[gpui_kit::test]
    fn history_navigation_saves_description_edits_before_switching(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let project = start_inspector_project(cx);
        let (inspector, window) = cx.add_window_view(|window, cx| {
            SemanticInspector::new(project.state.clone(), window, cx)
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| {
                inspector.open_target(
                    SemanticInspectorTarget::Address("hero".to_owned()),
                    window,
                    cx,
                );
                inspector.open_target(
                    SemanticInspectorTarget::Address("shot".to_owned()),
                    window,
                    cx,
                );
                inspector.go_back(window, cx);
            });
        });
        type_description(window, &inspector, "Mine");
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| {
                inspector.go_forward(window, cx);
            });
        });
        window.update(|_, cx| {
            let inspector = inspector.read(cx);
            assert_eq!(inspector.selected_address(), Some("hero"));
            assert!(inspector.is_saving());
        });
        wait_for_inspector(window, &project.runtime, &inspector, |inspector| {
            !inspector.is_saving() && inspector.selected_address() == Some("shot")
        });
        let bytes = project
            .runtime
            .block_on(project.harness.handle().read_project_file(&project.path))
            .expect("entity read");
        let text = String::from_utf8(bytes).expect("utf8");
        assert!(text.contains("<desc>Mine</desc>"));
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    #[gpui_kit::test]
    fn generation_source_falls_back_from_created_source_to_prompt_references(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let project = start_inspector_project(cx);
        write_inspector_source(
            &project,
            "entities/other.xml",
            "<entity id=\"other\" kind=\"character\" name=\"Other\">\n  <variant id=\"default\" name=\"Base\">\n    <desc>Other base</desc>\n  </variant>\n  <variant id=\"alt\" name=\"Alt\">\n    <desc>Other alt</desc>\n  </variant>\n</entity>\n",
            cx,
        );
        write_inspector_source(
            &project,
            "canvases/main/nodes/choice.xml",
            "<image-gen id=\"choice\" name=\"Choice\">\n  <params provider=\"studio\" model=\"image-preview\" />\n  <prompt>@{other} then @{hero}</prompt>\n</image-gen>\n",
            cx,
        );
        write_inspector_source(
            &project,
            "canvases/main/nodes/variant-choice.xml",
            "<image-gen id=\"variant-choice\" name=\"Variant choice\">\n  <params provider=\"studio\" model=\"image-preview\" />\n  <prompt>@{other/alt}</prompt>\n</image-gen>\n",
            cx,
        );
        write_inspector_source(
            &project,
            "canvases/main/nodes/plain.xml",
            "<image-gen id=\"plain\" name=\"Plain\">\n  <params provider=\"studio\" model=\"image-preview\" />\n  <prompt>plain prompt</prompt>\n</image-gen>\n",
            cx,
        );
        let (inspector, window) = cx.add_window_view(|window, cx| {
            SemanticInspector::new(project.state.clone(), window, cx)
        });
        window.update(|_, cx| {
            let snapshot = inspector
                .read(cx)
                .app_state
                .read(cx)
                .semantic_snapshot()
                .cloned()
                .expect("snapshot");
            let choice = snapshot.resolve_row("choice").expect("choice row");
            let target = inspector.read_with(&*cx, |inspector, cx| {
                inspector.generation_source_target(choice, &snapshot, cx)
            });
            assert_eq!(
                target,
                Some(SemanticInspectorTarget::Address("other".to_owned()))
            );
            let variant_choice = snapshot.resolve_row("variant-choice").expect("variant row");
            let target = inspector.read_with(&*cx, |inspector, cx| {
                inspector.generation_source_target(variant_choice, &snapshot, cx)
            });
            assert_eq!(
                target,
                Some(SemanticInspectorTarget::Address("other/alt".to_owned()))
            );
            let plain = snapshot.resolve_row("plain").expect("plain row");
            let target = inspector.read_with(&*cx, |inspector, cx| {
                inspector.generation_source_target(plain, &snapshot, cx)
            });
            assert_eq!(target, None);
        });
        window.update(|_, cx| {
            inspector.update(cx, |inspector, _| {
                inspector.remember_generation_source(
                    "choice".to_owned(),
                    Some("hero".to_owned()),
                    None,
                );
            });
        });
        window.update(|_, cx| {
            let snapshot = inspector
                .read(cx)
                .app_state
                .read(cx)
                .semantic_snapshot()
                .cloned()
                .expect("snapshot");
            let choice = snapshot.resolve_row("choice").expect("choice row");
            let target = inspector.read_with(&*cx, |inspector, cx| {
                inspector.generation_source_target(choice, &snapshot, cx)
            });
            assert_eq!(
                target,
                Some(SemanticInspectorTarget::Address("hero".to_owned()))
            );
        });
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    fn model_choice(
        provider: &str,
        model: &str,
        kind: project_model::GenerationKind,
    ) -> GenerationModelChoice {
        GenerationModelChoice {
            provider: provider.to_owned(),
            provider_label: provider.to_owned(),
            model: model.to_owned(),
            model_label: model.to_owned(),
            kind,
        }
    }

    #[test]
    fn generation_model_options_filter_by_kind_and_keep_unknown_ids() {
        let choices = vec![
            model_choice("image-a", "paint", project_model::GenerationKind::Image),
            model_choice("image-a", "sketch", project_model::GenerationKind::Image),
            model_choice("image-b", "render", project_model::GenerationKind::Image),
            model_choice("video-a", "motion", project_model::GenerationKind::Video),
            model_choice("text-a", "writer", project_model::GenerationKind::Text),
        ];
        let providers = generation_provider_options(
            &choices,
            project_model::GenerationKind::Image,
            "custom-image",
        );
        assert_eq!(
            providers
                .iter()
                .map(|(id, _)| id.as_str())
                .collect::<Vec<_>>(),
            vec!["image-a", "image-b", "custom-image"]
        );
        let models = generation_model_options(
            &choices,
            project_model::GenerationKind::Image,
            "image-a",
            "custom-model",
        );
        assert_eq!(
            models.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(),
            vec!["paint", "sketch", "custom-model"]
        );
        assert!(
            generation_model_options(
                &choices,
                project_model::GenerationKind::Image,
                "image-b",
                "",
            )
            .iter()
            .all(|(id, _)| id.as_str() == "render")
        );
    }

    #[test]
    fn select_options_do_not_change_while_the_selection_is_current() {
        let options = vec![
            ("image-a".to_owned(), "Image A".to_owned()),
            ("image-b".to_owned(), "Image B".to_owned()),
        ];
        assert!(!select_options_changed(
            &options,
            &options,
            Some("image-a"),
            "image-a"
        ));
        assert!(select_options_changed(
            &options,
            &options,
            Some("image-b"),
            "image-a"
        ));
        let mut next = options.clone();
        next.push(("image-c".to_owned(), "Image C".to_owned()));
        assert!(select_options_changed(
            &options,
            &next,
            Some("image-a"),
            "image-a"
        ));
        assert!(!select_options_changed(&[], &[], None, ""));
        assert!(select_options_changed(&[], &[], Some("image-a"), ""));
    }

    #[test]
    fn generation_warnings_never_show_missing_and_unavailable_together() {
        assert_eq!(
            generation_warning_kind("", "model", true),
            Some(GenerationWarningKind::MissingModel)
        );
        assert_eq!(
            generation_warning_kind("provider", "", true),
            Some(GenerationWarningKind::MissingModel)
        );
        assert_eq!(
            generation_warning_kind("provider", "model", true),
            Some(GenerationWarningKind::UnavailableModel)
        );
        assert_eq!(generation_warning_kind("provider", "model", false), None);
    }

    #[test]
    fn parameter_controls_follow_the_value_type_and_allowed_values() {
        let allowed = |values: &[&str]| {
            values
                .iter()
                .map(|value| (*value).to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            parameter_control(SemanticModelParameterType::Boolean, &allowed(&[])),
            ParameterControl::Switch
        );
        assert_eq!(
            parameter_control(SemanticModelParameterType::Boolean, &allowed(&["true"])),
            ParameterControl::Fixed
        );
        assert_eq!(
            parameter_control(
                SemanticModelParameterType::Enumeration,
                &allowed(&["square", "portrait"])
            ),
            ParameterControl::Segmented
        );
        assert_eq!(
            parameter_control(
                SemanticModelParameterType::Enumeration,
                &allowed(&["square", "portrait", "landscape"])
            ),
            ParameterControl::Segmented
        );
        assert_eq!(
            parameter_control(
                SemanticModelParameterType::Enumeration,
                &allowed(&["square", "portrait", "landscape", "cinema"])
            ),
            ParameterControl::Menu
        );
        assert_eq!(
            parameter_control(
                SemanticModelParameterType::Enumeration,
                &allowed(&["square", "portrait", "a-very-long-value"])
            ),
            ParameterControl::Menu
        );
        assert_eq!(
            parameter_control(
                SemanticModelParameterType::Enumeration,
                &allowed(&["square", "two words"])
            ),
            ParameterControl::Menu
        );
        assert_eq!(
            parameter_control(SemanticModelParameterType::Enumeration, &allowed(&["only"])),
            ParameterControl::Fixed
        );
        assert_eq!(
            parameter_control(SemanticModelParameterType::Integer, &allowed(&[])),
            ParameterControl::Input
        );
        assert_eq!(
            parameter_control(SemanticModelParameterType::Number, &allowed(&[])),
            ParameterControl::Input
        );
        assert_eq!(
            parameter_control(SemanticModelParameterType::Text, &allowed(&[])),
            ParameterControl::Input
        );
    }

    #[test]
    fn a_full_height_empty_state_uses_the_page_variant() {
        assert_eq!(empty_state_variant(true), EmptyStateVariant::Page);
        assert_eq!(empty_state_variant(false), EmptyStateVariant::Inline);
    }

    #[gpui_kit::test]
    fn the_project_id_disclosure_resets_on_select_and_clear(cx: &mut gpui_kit::TestAppContext) {
        let project = start_inspector_project(cx);
        let (inspector, window) = cx.add_window_view(|window, cx| {
            SemanticInspector::new(project.state.clone(), window, cx)
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| {
                inspector.select("hero", window, cx);
                inspector.project_id_expanded = true;
            });
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| inspector.select("shot", window, cx));
        });
        window.update(|_, cx| {
            assert!(!inspector.read(cx).project_id_expanded);
            inspector.update(cx, |inspector, _| inspector.project_id_expanded = true);
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| inspector.clear(window, cx));
        });
        window.update(|_, cx| assert!(!inspector.read(cx).project_id_expanded));
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    #[gpui_kit::test]
    fn the_save_state_hides_when_nothing_is_pending(cx: &mut gpui_kit::TestAppContext) {
        let project = start_inspector_project(cx);
        let (inspector, window) = cx.add_window_view(|window, cx| {
            SemanticInspector::new(project.state.clone(), window, cx)
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| inspector.select("hero", window, cx));
        });
        window.update(|_, cx| assert!(inspector.read(cx).save_state(cx).is_none()));
        type_description(window, &inspector, "Dirty");
        window.update(|_, cx| assert!(inspector.read(cx).save_state(cx).is_some()));
        window.update(|_, cx| {
            inspector.update(cx, |inspector, _| inspector.saving = true);
            assert!(inspector.read(cx).save_state(cx).is_some());
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| {
                inspector.saving = false;
                inspector.set_description("Old", window, cx);
            });
        });
        window.update(|_, cx| assert!(inspector.read(cx).save_state(cx).is_none()));
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    #[gpui_kit::test]
    fn dragging_the_name_input_selects_text_without_starting_a_library_drag(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let project = start_inspector_project(cx);
        let document_path = WorkspacePath::parse("docs/script.md").expect("document path");
        project
            .runtime
            .block_on(project.harness.handle().write_project_file(
                &document_path,
                SCRIPT_DOCUMENT,
                None,
            ))
            .expect("document written");
        project
            .runtime
            .block_on(project.harness.handle().refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        cx.update(|cx| project.state.update(cx, |state, cx| state.resync(cx)));
        let (inspector, window) = cx.add_window_view(|window, cx| {
            SemanticInspector::new(project.state.clone(), window, cx)
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| inspector.select("hero", window, cx));
            window.draw(cx).clear(cx);
        });
        let input = window.update(|window, _| window.find("semantic-inspector-name").bounds());
        let header = window.update(|window, _| window.find("semantic-inspector-header").bounds());
        assert!(
            header.left() <= input.left() && header.right() >= input.right(),
            "the header selector must cover the full header row"
        );
        let start = point(input.left() + px(8.), input.center().y);
        let end = point(input.right() - px(8.), input.center().y);
        window.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        window.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::default());
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        let (active_drag, selected) = window.update(|_, cx| {
            (
                cx.has_active_drag(),
                inspector.read(cx).name_input.read(cx).selected_range(),
            )
        });
        assert!(
            !active_drag,
            "dragging inside the name input must not start a library drag"
        );
        assert!(
            !selected.is_empty(),
            "dragging across the name input must select text"
        );
        window.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        assert!(!window.update(|_, cx| cx.has_active_drag()));

        for handle_id in [
            "semantic-inspector-drag-handle",
            "semantic-inspector-type-drag-handle",
        ] {
            let handle = window.update(|window, _| window.find(handle_id).bounds());
            let from = handle.center();
            let to = point(from.x + px(20.), from.y + px(20.));
            window.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
            window.update(|window, cx| {
                window.draw(cx).clear(cx);
            });
            window.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::default());
            window.update(|window, cx| {
                window.draw(cx).clear(cx);
            });
            assert!(
                window.update(|_, cx| cx.has_active_drag()),
                "dragging {handle_id} must start a library drag"
            );
            window.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
            window.update(|window, cx| {
                window.draw(cx).clear(cx);
            });
            assert!(!window.update(|_, cx| cx.has_active_drag()));
        }

        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| inspector.select("script", window, cx));
            window.draw(cx).clear(cx);
        });
        assert!(
            window.update(|window, _| window.try_find("semantic-inspector-name").is_none()),
            "a document has no editable name input"
        );
        let read_only =
            window.update(|window, _| window.find("semantic-inspector-drag-handle").bounds());
        let from = read_only.center();
        let to = point(from.x + px(20.), from.y + px(20.));
        window.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        window.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::default());
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        assert!(
            window.update(|_, cx| cx.has_active_drag()),
            "dragging the read-only title must start a library drag"
        );
        window.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        assert!(!window.update(|_, cx| cx.has_active_drag()));
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    #[gpui_kit::test]
    fn locate_emits_the_selected_address_for_entities_and_generation_nodes(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let project = start_inspector_project(cx);
        let events = Rc::new(RefCell::new(Vec::new()));
        let (inspector, window) = cx.add_window_view(|window, cx| {
            SemanticInspector::new(project.state.clone(), window, cx)
        });
        let subscription = window.update(|_, cx| {
            let sink = events.clone();
            cx.subscribe(&inspector, move |_, event: &SemanticInspectorEvent, _| {
                sink.borrow_mut().push(event.clone());
            })
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| inspector.select("hero", window, cx));
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| inspector.locate_selected(window, cx));
        });
        assert_eq!(
            events.borrow().as_slice(),
            &[SemanticInspectorEvent::LocateOnCanvas {
                address: Some("hero".to_owned()),
                node: None,
            }]
        );
        events.borrow_mut().clear();
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| inspector.select("shot", window, cx));
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| inspector.locate_selected(window, cx));
        });
        assert_eq!(
            events.borrow().as_slice(),
            &[SemanticInspectorEvent::LocateOnCanvas {
                address: Some("shot".to_owned()),
                node: None,
            }]
        );
        window.update(|_, cx| assert!(!inspector.read(cx).is_saving()));
        drop(subscription);
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    fn inspector_media_request(
        window: &mut gpui_kit::VisualTestContext,
        inspector: &gpui_kit::Entity<SemanticInspector>,
        address: &str,
        variant: &str,
    ) -> ThumbnailRequest {
        window.update(|window, cx| {
            let snapshot = inspector
                .read(cx)
                .app_state
                .read(cx)
                .semantic_snapshot()
                .cloned()
                .expect("semantic snapshot");
            let media = media_rows(&snapshot, address, variant)
                .into_iter()
                .next()
                .expect("media row");
            inspector
                .read(cx)
                .media_request(&media, window)
                .expect("thumbnail request")
        })
    }

    fn wait_for_media_image(
        window: &mut gpui_kit::VisualTestContext,
        runtime: &tokio::runtime::Runtime,
        inspector: &gpui_kit::Entity<SemanticInspector>,
        request: &ThumbnailRequest,
    ) -> usize {
        for _ in 0..600 {
            window.run_until_parked();
            window.update(|window, cx| {
                window.draw(cx).clear(cx);
            });
            window.run_until_parked();
            let image = window.update(|_, cx| {
                inspector
                    .read(cx)
                    .thumbnails
                    .read(cx)
                    .presentation(request)
                    .image()
                    .map(|image| image.id.0)
            });
            if let Some(image) = image {
                return image;
            }
            runtime.block_on(async {
                tokio::time::sleep(Duration::from_millis(5)).await;
            });
        }
        panic!("media image never became ready");
    }

    #[gpui_kit::test]
    fn switching_entities_reloads_media_that_reuses_a_member_id(cx: &mut gpui_kit::TestAppContext) {
        let project = start_inspector_project(cx);
        let handle = project.harness.handle();
        let media_directory = project._directory.path().join("media/imports");
        std::fs::create_dir_all(&media_directory).expect("media directory");
        image::RgbaImage::from_pixel(4, 4, image::Rgba([220, 40, 30, 255]))
            .save(media_directory.join("hero.png"))
            .expect("hero image");
        image::RgbaImage::from_pixel(4, 4, image::Rgba([30, 40, 220, 255]))
            .save(media_directory.join("other.png"))
            .expect("other image");
        let hero = "<entity id=\"hero\" kind=\"character\" name=\"Hero\"><variant id=\"default\" name=\"Young\"><desc /><media id=\"portrait\" src=\"media/imports/hero.png\" name=\"Hero\" /></variant></entity>";
        let other = "<entity id=\"other\" kind=\"character\" name=\"Other\"><variant id=\"default\" name=\"Young\"><desc /><media id=\"portrait\" src=\"media/imports/other.png\" name=\"Other\" /></variant></entity>";
        let hero_revision = app::FileRevision::from_bytes(HERO_ENTITY.as_bytes());
        project
            .runtime
            .block_on(handle.write_project_file(&project.path, hero, Some(hero_revision)))
            .expect("hero written");
        let other_path = WorkspacePath::parse("entities/other.xml").expect("entity path");
        project
            .runtime
            .block_on(handle.write_project_file(&other_path, other, None))
            .expect("other written");
        project
            .runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        cx.update(|cx| project.state.update(cx, |state, cx| state.resync(cx)));
        let (inspector, window) = cx.add_window_view(|window, cx| {
            SemanticInspector::new(project.state.clone(), window, cx)
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| inspector.select("hero", window, cx));
        });
        let hero_request = inspector_media_request(window, &inspector, "hero", "default");
        let hero_image = wait_for_media_image(window, &project.runtime, &inspector, &hero_request);
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| inspector.select("other", window, cx));
        });
        let other_request = inspector_media_request(window, &inspector, "other", "default");
        let other_image =
            wait_for_media_image(window, &project.runtime, &inspector, &other_request);
        assert_ne!(
            hero_request.item.id(),
            other_request.item.id(),
            "entities that reuse a media member id must not share a thumbnail cache key"
        );
        assert_ne!(
            hero_image, other_image,
            "switching entities kept the previous entity's decoded image"
        );
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    #[gpui_kit::test]
    fn inspector_details_scroll_reveals_the_delete_action(cx: &mut gpui_kit::TestAppContext) {
        let project = start_inspector_project(cx);
        cx.update(|cx| cx.set_reduce_motion(true));
        let description = "Rain soaked the inn.\n".repeat(80);
        let source = format!(
            "<entity id=\"hero\" kind=\"character\" name=\"Hero\"><variant id=\"default\" name=\"Young\"><desc>{description}</desc></variant></entity>"
        );
        let revision = app::FileRevision::from_bytes(HERO_ENTITY.as_bytes());
        project
            .runtime
            .block_on(project.harness.handle().write_project_file(
                &project.path,
                &source,
                Some(revision),
            ))
            .expect("long entity written");
        project
            .runtime
            .block_on(project.harness.handle().refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        cx.update(|cx| project.state.update(cx, |state, cx| state.resync(cx)));
        let (inspector, window) = cx.add_window_view(|window, cx| {
            SemanticInspector::new(project.state.clone(), window, cx)
        });
        window.simulate_resize(size(px(960.), px(300.)));
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| inspector.select("hero", window, cx));
        });
        for _ in 0..2 {
            window.update(|window, cx| {
                window.draw(cx).clear(cx);
            });
            window.run_until_parked();
        }
        let scroll = window.update(|window, _| window.find("semantic-inspector-scroll").bounds());
        let content = window.update(|window, _| window.find("semantic-inspector").bounds());
        assert!(
            content.size.height > scroll.size.height,
            "the long inspector details should overflow the scroll area"
        );
        window.update(|_, cx| {
            inspector.update(cx, |inspector, cx| {
                inspector.identity_expanded = true;
                cx.notify();
            });
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        window.simulate_event(ScrollEvent {
            position: point(scroll.origin.x + px(5.), scroll.origin.y + px(5.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(-10000.))),
            modifiers: Modifiers::default(),
            ..Default::default()
        });
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        let scrolled_content =
            window.update(|window, _| window.find("semantic-inspector").bounds());
        let delete = window.update(|window, _| window.find("semantic-inspector-delete").bounds());
        assert!(
            scrolled_content.top() < content.top(),
            "the wheel should scroll the inspector details"
        );
        assert!(
            delete.top() >= scroll.top() && delete.bottom() <= scroll.bottom(),
            "scrolling to the bottom should reveal the delete action inside the scroll area: delete {delete:?} scroll {scroll:?}"
        );

        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    #[test]
    fn media_label_resolution_shows_name_and_filename_only_when_they_differ() {
        assert_eq!(normalized_media_key("media/imports/cover.png"), "imports/cover.png");
        assert_eq!(normalized_media_key("imports/cover.png"), "imports/cover.png");
        assert_eq!(
            workspace_media_path("imports/cover.png"),
            "media/imports/cover.png"
        );
        assert_eq!(
            workspace_media_path("media/imports/cover.png"),
            "media/imports/cover.png"
        );
        assert_eq!(media_filename("media/imports/cover.png"), "cover.png");
        let same = ResolvedMediaLabel::new(Some("cover.png"), "cover.png".to_owned());
        assert_eq!(same.display, "cover.png");
        let named = ResolvedMediaLabel::new(Some("  Cover  "), "cover.png".to_owned());
        assert_eq!(named.name, "Cover");
        assert_eq!(named.display, "Cover · cover.png");
        let fallback = ResolvedMediaLabel::new(Some("   "), "cover.png".to_owned());
        assert_eq!(fallback.name, "cover.png");
        assert_eq!(fallback.display, "cover.png");
    }

    #[gpui_kit::test]
    fn media_input_labels_resolve_canvas_and_entity_media_from_workspace_paths(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let project = start_inspector_project(cx);
        let handle = project.harness.handle();
        let revision = app::FileRevision::from_bytes(HERO_ENTITY.as_bytes());
        project
            .runtime
            .block_on(handle.write_project_file(
                &project.path,
                HERO_ENTITY_WITH_MEDIA,
                Some(revision),
            ))
            .expect("media entity written");
        project
            .runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        cx.update(|cx| project.state.update(cx, |state, cx| state.resync(cx)));
        let snapshot = cx
            .update(|cx| {
                project
                    .state
                    .read(cx)
                    .semantic_snapshot()
                    .cloned()
                    .expect("snapshot")
            });
        let label = resolve_media_label(&[], Some(&snapshot), "media/imports/hero.png");
        assert_eq!(label.name, "Old Portrait");
        assert_eq!(label.filename, "hero.png");
        assert_eq!(label.display, "Old Portrait · hero.png");
        let global = app::SymbolScope::Global;
        assert_eq!(
            input_primary_image_path(&snapshot, &global, "media:imports/hero.png").as_deref(),
            Some("media/imports/hero.png")
        );
        assert_eq!(
            input_target_display_name(&[], &snapshot, &global, "media:imports/hero.png"),
            "Old Portrait · hero.png"
        );
        assert_eq!(
            input_target_display_name(&[], &snapshot, &global, "hero"),
            "Hero"
        );
        assert_eq!(
            input_target_display_name(&[], &snapshot, &global, "hero/default"),
            "Hero"
        );
        let canvas_media = vec![
            CanvasMediaNode::for_test(
                "cover-node",
                "media:imports/cover.png",
                "media/imports/cover.png",
                "封面图",
                "cover.png",
                project_model::MediaType::Image,
            ),
            CanvasMediaNode::for_test(
                "hero-node",
                "media:imports/hero.png",
                "media/imports/hero.png",
                "Canvas Hero",
                "hero.png",
                project_model::MediaType::Image,
            ),
            CanvasMediaNode::for_test(
                "clip-node",
                "media:imports/clip.mp4",
                "media/imports/clip.mp4",
                "clip.mp4",
                "clip.mp4",
                project_model::MediaType::Video,
            ),
        ];
        let shot = snapshot.resolve_row("shot").expect("shot row");
        let entries = add_input_menu_entries(&snapshot, shot, None, &canvas_media);
        let candidates = &entries
            .iter()
            .find(|(_, role, _)| role == "reference-image")
            .expect("reference-image role")
            .2;
        let cover = candidates
            .iter()
            .find(|candidate| candidate.target == "media:imports/cover.png")
            .expect("canvas image candidate");
        assert_eq!(cover.name.as_deref(), Some("封面图"));
        assert_eq!(cover.filename.as_deref(), Some("cover.png"));
        assert_eq!(
            cover.thumbnail_path.as_deref(),
            Some("media/imports/cover.png")
        );
        assert_eq!(cover.thumbnail_id.as_deref(), Some("cover-node"));
        let portrait = candidates
            .iter()
            .find(|candidate| candidate.target == "hero/default/portrait")
            .expect("project media candidate");
        assert_eq!(portrait.source, InputCandidateSource::ProjectMedia);
        assert_eq!(portrait.title, "Old Portrait");
        assert_eq!(portrait.filename.as_deref(), Some("hero.png"));
        assert_eq!(
            portrait.thumbnail_path.as_deref(),
            Some("media/imports/hero.png")
        );
        assert!(
            !candidates.iter().any(|candidate| {
                candidate.source == InputCandidateSource::CanvasMedia
                    && candidate.filename.as_deref() == Some("hero.png")
            })
        );
        assert!(
            !candidates
                .iter()
                .any(|candidate| candidate.target == "media:imports/clip.mp4")
        );
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    #[gpui_kit::test]
    fn video_thumbnail_paths_resolve_for_nodes_and_direct_media(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let project = start_inspector_project(cx);
        write_inspector_source(
            &project,
            "canvases/main/nodes/clip.xml",
            "<video-gen id=\"clip\" name=\"Clip\">\n  <params provider=\"studio\" model=\"video-preview\" duration=\"5\" />\n  <prompt>clip</prompt>\n</video-gen>\n",
            cx,
        );
        write_inspector_source(
            &project,
            "canvases/main/results/clip.json",
            r#"{"version":2,"node":"clip","src":"media/outputs/clip.mp4"}"#,
            cx,
        );
        let snapshot = cx.update(|cx| {
            project
                .state
                .read(cx)
                .semantic_snapshot()
                .cloned()
                .expect("snapshot")
        });
        let clip = snapshot.resolve_row("clip").expect("clip row");
        assert_eq!(
            input_primary_image_path(&snapshot, clip.scope(), "clip").as_deref(),
            Some("media/outputs/clip.mp4")
        );
        assert_eq!(
            input_primary_image_path(
                &snapshot,
                clip.scope(),
                "media:imports/raw.mp4"
            )
            .as_deref(),
            Some("media/imports/raw.mp4")
        );
        assert_eq!(
            workspace_media_path("media/outputs/clip.mp4"),
            "media/outputs/clip.mp4"
        );
        assert_eq!(
            workspace_media_path("outputs/clip.mp4"),
            "media/outputs/clip.mp4"
        );
        let (_, _, thumbnail) = preview_slot_source_details(
            &project_model::SlotSource::Media {
                path: "media/outputs/clip.mp4".to_owned(),
                selector: None,
            },
            Some(&snapshot),
            &[],
        );
        assert_eq!(thumbnail.as_deref(), Some("media/outputs/clip.mp4"));
        let canvas_media = vec![CanvasMediaNode::for_test(
            "clip-node",
            "media:imports/raw.mp4",
            "media/imports/raw.mp4",
            "raw.mp4",
            "raw.mp4",
            project_model::MediaType::Video,
        )];
        let entries = add_input_menu_entries(&snapshot, clip, None, &canvas_media);
        let candidates = &entries
            .iter()
            .find(|(_, role, _)| role == "reference-video")
            .expect("reference-video role")
            .2;
        let canvas = candidates
            .iter()
            .find(|candidate| candidate.target == "media:imports/raw.mp4")
            .expect("canvas video candidate");
        assert_eq!(
            canvas.thumbnail_path.as_deref(),
            Some("media/imports/raw.mp4")
        );
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    fn add_input_picker_assets(project: &InspectorProject, cx: &mut gpui_kit::TestAppContext) {
        let handle = project.harness.handle();
        let entity_path = WorkspacePath::parse("entities/hero-media.xml").expect("entity path");
        project
            .runtime
            .block_on(handle.write_project_file(
                &entity_path,
                "<entity id=\"hero-media\" kind=\"character\" name=\"Hero Media\">\n  <variant id=\"default\" name=\"Young\">\n    <desc>Old</desc>\n    <media id=\"portrait\" src=\"media/imports/hero.png\" name=\"Old Portrait\" />\n  </variant>\n</entity>\n",
                None,
            ))
            .expect("entity written");
        let node_path = WorkspacePath::parse("canvases/main/nodes/painting.xml").expect("node path");
        project
            .runtime
            .block_on(handle.write_project_file(
                &node_path,
                "<image-gen id=\"painting\" name=\"Painting\">\n  <params provider=\"studio\" model=\"image-preview\" />\n  <prompt>paint a doorway</prompt>\n</image-gen>\n",
                None,
            ))
            .expect("node written");
        let result_path = WorkspacePath::parse("canvases/main/results/painting.json").expect("result path");
        project
            .runtime
            .block_on(handle.write_project_file(
                &result_path,
                "{\"version\":2,\"node\":\"painting\",\"src\":\"media/outputs/painting.png\"}",
                None,
            ))
            .expect("result written");
        let hero_bytes = crate::bench_fixtures::generated_png(21, 160, 100);
        write_media_fixture(project, "media/imports/hero.png", hero_bytes.as_ref());
        let painting_bytes = crate::bench_fixtures::generated_png(22, 160, 100);
        write_media_fixture(
            project,
            "media/outputs/painting.png",
            painting_bytes.as_ref(),
        );
        let cover_bytes = crate::bench_fixtures::generated_png(23, 160, 100);
        write_media_fixture(project, "media/imports/cover.png", cover_bytes.as_ref());
        project
            .runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        cx.update(|cx| project.state.update(cx, |state, cx| state.resync(cx)));
    }

    #[gpui_kit::test]
    fn add_input_entries_are_not_truncated_after_twelve_candidates(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let project = start_inspector_project(cx);
        let handle = project.harness.handle();
        for index in 0..15 {
            let path = WorkspacePath::parse(&format!("entities/extra-{index}.xml"))
                .expect("extra entity path");
            let source = format!(
                "<entity id=\"extra-{index}\" kind=\"character\" name=\"Extra {index}\">\n  <variant id=\"default\" name=\"Default\">\n    <desc>extra</desc>\n  </variant>\n</entity>\n"
            );
            project
                .runtime
                .block_on(handle.write_project_file(&path, &source, None))
                .expect("extra entity written");
        }
        project
            .runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        cx.update(|cx| project.state.update(cx, |state, cx| state.resync(cx)));
        let snapshot = cx.update(|cx| {
            project
                .state
                .read(cx)
                .semantic_snapshot()
                .cloned()
                .expect("snapshot")
        });
        let shot = snapshot.resolve_row("shot").expect("shot row");
        let canvas_media = (0..15)
            .map(|index| {
                CanvasMediaNode::for_test(
                    &format!("extra-media-{index}"),
                    &format!("media:imports/extra-media-{index}.png"),
                    &format!("media/imports/extra-media-{index}.png"),
                    &format!("Extra Media {index}"),
                    &format!("extra-media-{index}.png"),
                    project_model::MediaType::Image,
                )
            })
            .collect::<Vec<_>>();
        let entries = add_input_menu_entries(&snapshot, shot, None, &canvas_media);
        let candidates = &entries
            .iter()
            .find(|(_, role, _)| role == "reference-image")
            .expect("reference-image role")
            .2;
        assert!(candidates.len() > 12);
        for index in 0..15 {
            assert!(candidates.iter().any(|candidate| {
                candidate.target == format!("extra-{index}")
                    && candidate.source == InputCandidateSource::Entity
            }));
            assert!(candidates.iter().any(|candidate| {
                candidate.target == format!("media:imports/extra-media-{index}.png")
                    && candidate.source == InputCandidateSource::CanvasMedia
            }));
        }
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    #[gpui_kit::test]
    fn add_input_catalog_populates_thumbnails_and_filters_by_search_and_source(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let project = start_inspector_project(cx);
        add_input_picker_assets(&project, cx);
        let snapshot = cx.update(|cx| {
            project
                .state
                .read(cx)
                .semantic_snapshot()
                .cloned()
                .expect("snapshot")
        });
        let shot = snapshot.resolve_row("shot").expect("shot row");
        let canvas_media = vec![CanvasMediaNode::for_test(
            "cover-node",
            "media:imports/cover.png",
            "media/imports/cover.png",
            "封面图",
            "cover.png",
            project_model::MediaType::Image,
        )];
        let entries = add_input_menu_entries(&snapshot, shot, None, &canvas_media);
        let candidates = &entries
            .iter()
            .find(|(_, role, _)| role == "reference-image")
            .expect("reference-image role")
            .2;
        let entity = candidates
            .iter()
            .find(|candidate| candidate.target == "hero-media")
            .expect("entity candidate");
        assert_eq!(entity.source, InputCandidateSource::Entity);
        assert_eq!(entity.title, "Hero Media");
        assert!(entity.subtitle.contains("Young"));
        assert_eq!(
            entity.thumbnail_path.as_deref(),
            Some("media/imports/hero.png")
        );
        let variant = candidates
            .iter()
            .find(|candidate| candidate.target == "hero-media/default")
            .expect("variant candidate");
        assert_eq!(variant.source, InputCandidateSource::Entity);
        assert_eq!(variant.title, "Young");
        assert!(variant.subtitle.contains("Hero Media"));
        assert_eq!(
            variant.thumbnail_path.as_deref(),
            Some("media/imports/hero.png")
        );
        let node = candidates
            .iter()
            .find(|candidate| candidate.target == "painting")
            .expect("generation node candidate");
        assert_eq!(node.source, InputCandidateSource::GenerationNode);
        assert_eq!(node.title, "Painting");
        assert!(!node.subtitle.is_empty());
        assert_eq!(
            node.thumbnail_path.as_deref(),
            Some("media/outputs/painting.png")
        );
        let project_media = candidates
            .iter()
            .find(|candidate| candidate.target == "hero-media/default/portrait")
            .expect("project media candidate");
        assert_eq!(project_media.source, InputCandidateSource::ProjectMedia);
        assert_eq!(project_media.title, "Old Portrait");
        assert_eq!(project_media.filename.as_deref(), Some("hero.png"));
        assert!(project_media.subtitle.contains("PNG"));
        assert_eq!(
            project_media.thumbnail_path.as_deref(),
            Some("media/imports/hero.png")
        );
        let canvas = candidates
            .iter()
            .find(|candidate| candidate.target == "media:imports/cover.png")
            .expect("canvas media candidate");
        assert_eq!(canvas.source, InputCandidateSource::CanvasMedia);
        assert_eq!(canvas.title, "封面图");
        assert!(canvas.subtitle.contains("PNG"));
        assert_eq!(
            canvas.thumbnail_path.as_deref(),
            Some("media/imports/cover.png")
        );
        let filtered = input_picker_filtered_candidates(candidates, "封面", None);
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].target, "media:imports/cover.png");
        let filtered = input_picker_filtered_candidates(candidates, "PAINTING", None);
        assert!(filtered.iter().any(|candidate| candidate.target == "painting"));
        let filtered =
            input_picker_filtered_candidates(candidates, "", Some(InputCandidateSource::Entity));
        assert!(!filtered.is_empty());
        assert!(
            filtered
                .iter()
                .all(|candidate| candidate.source == InputCandidateSource::Entity)
        );
        assert!(filtered.iter().any(|candidate| candidate.target == "hero-media"));
        let filtered = input_picker_filtered_candidates(
            candidates,
            "",
            Some(InputCandidateSource::CanvasMedia),
        );
        assert!(
            filtered
                .iter()
                .all(|candidate| candidate.source == InputCandidateSource::CanvasMedia)
        );
        assert!(
            filtered
                .iter()
                .any(|candidate| candidate.target == "media:imports/cover.png")
        );
        let filtered = input_picker_filtered_candidates(
            candidates,
            "",
            Some(InputCandidateSource::GenerationNode),
        );
        assert!(
            filtered
                .iter()
                .all(|candidate| candidate.source == InputCandidateSource::GenerationNode)
        );
        assert!(filtered.iter().any(|candidate| candidate.target == "painting"));
        let filtered = input_picker_filtered_candidates(
            candidates,
            "",
            Some(InputCandidateSource::ProjectMedia),
        );
        assert!(
            filtered
                .iter()
                .all(|candidate| candidate.source == InputCandidateSource::ProjectMedia)
        );
        assert!(
            filtered
                .iter()
                .any(|candidate| candidate.target == "hero-media/default/portrait")
        );
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    #[test]
    fn video_input_roles_exclude_sequence() {
        assert_eq!(
            input_roles_for_generation(GenerationKind::Video),
            &[
                "first-frame",
                "last-frame",
                "reference-image",
                "style-reference",
                "reference-video",
                "audio-reference",
                "lip-sync-audio",
            ]
        );
    }

    #[gpui_kit::test]
    fn video_inputs_and_shot_sequence_panels_render_separately_without_frame_mode(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let project = start_inspector_project(cx);
        write_inspector_source(
            &project,
            "canvases/main/nodes/prev-a.xml",
            "<video-gen id=\"prev-a\" name=\"Previous A\">\n  <params provider=\"studio\" model=\"video-preview\" duration=\"5\" />\n  <prompt>previous a</prompt>\n</video-gen>\n",
            cx,
        );
        write_inspector_source(
            &project,
            "canvases/main/nodes/prev-b.xml",
            "<video-gen id=\"prev-b\" name=\"Previous B\">\n  <params provider=\"studio\" model=\"video-preview\" duration=\"5\" />\n  <prompt>previous b</prompt>\n</video-gen>\n",
            cx,
        );
        write_inspector_source(
            &project,
            "canvases/main/nodes/clipgen.xml",
            "<video-gen id=\"clipgen\" name=\"Clipgen\">\n  <params provider=\"studio\" model=\"video-preview\" duration=\"5\" />\n  <inputs>\n    <ref role=\"reference-video\" target=\"prev-a\" />\n    <ref role=\"sequence\" target=\"prev-b\" />\n  </inputs>\n  <prompt>animate</prompt>\n</video-gen>\n",
            cx,
        );
        let (inspector, window) = cx.add_window_view(|window, cx| {
            SemanticInspector::new(project.state.clone(), window, cx)
        });
        window.simulate_resize(size(px(960.), px(1600.)));
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| inspector.select("clipgen", window, cx));
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.render_frame(cx);
        });
        let (inputs_panel, sequence_panel) = window.update(|window, _| {
            (
                window.find("generation-inputs-panel").bounds(),
                window.find("generation-sequence-panel").bounds(),
            )
        });
        assert!(
            sequence_panel.origin.y > inputs_panel.origin.y,
            "Shot sequence must sit below Inputs"
        );
        window.update(|window, _| {
            assert!(
                window
                    .within("generation-inputs-panel")
                    .try_find("generation-input-frame-row-reference-video-prev-a")
                    .is_some(),
                "model input binding stays in Inputs"
            );
            assert!(
                window
                    .within("generation-inputs-panel")
                    .try_find("generation-sequence-row-sequence-prev-b")
                    .is_none(),
                "sequence binding must not appear in Inputs"
            );
            assert!(
                window
                    .within("generation-sequence-panel")
                    .try_find("generation-sequence-row-sequence-prev-b")
                    .is_some(),
                "sequence binding renders in Shot sequence"
            );
            assert!(
                window
                    .try_find("generation-input-frame-row-sequence-prev-b")
                    .is_none(),
                "sequence cards have no frame-mode selector"
            );
        });
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    #[test]
    fn input_roles_classify_multi_select_and_hash_titles_compact() {
        for role in [
            "first-frame",
            "last-frame",
            "inpaint-mask",
            "control-depth",
            "control-pose",
            "voice-reference",
            "background-audio",
            "lip-sync-audio",
        ] {
            assert!(!is_multi_select_role(role), "{role}");
        }
        for role in [
            "reference-image",
            "style-reference",
            "reference-video",
            "audio-reference",
            "sequence",
            "system-context",
            "attachment",
        ] {
            assert!(is_multi_select_role(role), "{role}");
        }
        let hash = "a".repeat(64);
        assert_eq!(
            compact_candidate_title(&format!("{hash}.webp")),
            "aaaaaaaa….webp"
        );
        assert_eq!(compact_candidate_title("Hero"), "Hero");
        assert_eq!(compact_candidate_title(&hash), "aaaaaaaa…");
    }

    #[gpui_kit::test]
    fn canvas_media_selection_syncs_display_name_from_active_canvas(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let project = start_inspector_project(cx);
        let (inspector, window) = cx.add_window_view(|window, cx| {
            SemanticInspector::new(project.state.clone(), window, cx)
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| {
                inspector.select_card(
                    SemanticInspectorTarget::Media {
                        node: "cover-node".to_owned(),
                        title: "封面图".to_owned(),
                        path: "media/imports/cover.png".to_owned(),
                    },
                    window,
                    cx,
                );
            });
            window.draw(cx).clear(cx);
        });
        window.run_until_parked();
        window.update(|_, cx| {
            let media = vec![CanvasMediaNode::for_test(
                "cover-node",
                "media:imports/cover.png",
                "media/imports/cover.png",
                "新名称",
                "cover.png",
                project_model::MediaType::Image,
            )];
            inspector.update(cx, |inspector, cx| inspector.set_canvas_media(media, cx));
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        window.update(|_, cx| {
            let inspector = inspector.read(cx);
            assert_eq!(
                inspector.media_title_input.read(cx).value().as_ref(),
                "新名称"
            );
            assert!(matches!(
                inspector.canvas_card.as_ref(),
                Some(CanvasCardSelection::Media(card)) if card.title == "新名称"
            ));
        });
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    #[test]
    fn media_reference_uses_the_canonical_variant_member_address() {
        assert_eq!(
            media_reference("hero", "default", "portrait"),
            "@{hero/default/portrait}"
        );
        assert_eq!(
            media_reference("linxiao", "raincoat", "front"),
            "@{linxiao/raincoat/front}"
        );
    }

    #[test]
    fn cover_and_primary_labels_switch_with_the_selected_variant() {
        {
            let _locale =
                crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
            assert_eq!(media_primary_badge_label(true).as_ref(), "Cover");
            assert_eq!(media_primary_badge_label(false).as_ref(), "Primary");
            assert_eq!(media_set_primary_label(true).as_ref(), "Set as cover");
            assert_eq!(media_set_primary_label(false).as_ref(), "Set as primary");
        }
        {
            let _locale =
                crate::i18n::scope_locale(crate::i18n::LocalePreference::ZhCn, None);
            assert_eq!(media_primary_badge_label(true).as_ref(), "封面");
            assert_eq!(media_primary_badge_label(false).as_ref(), "主图");
            assert_eq!(media_set_primary_label(true).as_ref(), "设为封面");
            assert_eq!(media_set_primary_label(false).as_ref(), "设为主图");
        }
    }

    #[gpui_kit::test]
    fn setting_cover_media_for_preserves_selection_and_moves_media_first(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let project = start_inspector_project(cx);
        write_inspector_source(
            &project,
            "entities/cover-test.xml",
            "<entity id=\"cover-test\" kind=\"character\" name=\"Cover Test\">\n  <variant id=\"default\" name=\"Base\">\n    <desc />\n    <media id=\"first\" src=\"media/imports/a.png\" name=\"A\" />\n    <media id=\"second\" src=\"media/imports/b.png\" name=\"B\" />\n  </variant>\n</entity>\n",
            cx,
        );
        let (inspector, window) = cx.add_window_view(|window, cx| {
            SemanticInspector::new(project.state.clone(), window, cx)
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| {
                inspector.select("cover-test", window, cx);
                inspector.select_media("first", false, cx);
                inspector.set_primary_media_for("second", window, cx);
            });
        });
        wait_for_inspector(window, &project.runtime, &inspector, |inspector| {
            !inspector.saving
        });
        let bytes = project
            .runtime
            .block_on(
                project
                    .harness
                    .handle()
                    .read_project_file(&WorkspacePath::parse("entities/cover-test.xml").expect("path")),
            )
            .expect("entity read");
        let text = String::from_utf8(bytes).expect("utf8");
        let second = text.find("id=\"second\"").expect("second media");
        let first = text.find("id=\"first\"").expect("first media");
        assert!(second < first);
        window.update(|_, cx| {
            assert!(
                inspector
                    .read(cx)
                    .selected_media
                    .contains("first")
            );
        });
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    #[gpui_kit::test]
    fn inline_media_rename_cancels_on_escape_and_commits_on_enter(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let project = start_inspector_project(cx);
        let handle = project.harness.handle();
        let revision = app::FileRevision::from_bytes(HERO_ENTITY.as_bytes());
        project
            .runtime
            .block_on(handle.write_project_file(
                &project.path,
                HERO_ENTITY_WITH_MEDIA,
                Some(revision),
            ))
            .expect("media entity written");
        project
            .runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        cx.update(|cx| project.state.update(cx, |state, cx| state.resync(cx)));
        let (inspector, window) = cx.add_window_view(|window, cx| {
            SemanticInspector::new(project.state.clone(), window, cx)
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| inspector.select("hero", window, cx));
            window.draw(cx).clear(cx);
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| {
                inspector.begin_media_rename("portrait", window, cx);
            });
            window.draw(cx).clear(cx);
        });
        window.run_until_parked();
        window.update(|_, cx| {
            let inspector = inspector.read(cx);
            let rename = inspector.media_rename.as_ref().expect("rename active");
            assert_eq!(rename.media_id, "portrait");
            let input = rename.input.read(cx);
            assert_eq!(input.value().as_ref(), "Old Portrait");
            assert_eq!(input.selected_range(), 0.."Old Portrait".len());
        });
        window.update(|window, cx| {
            let input = inspector
                .read(cx)
                .media_rename
                .as_ref()
                .expect("rename active")
                .input
                .clone();
            input.update(cx, |input, cx| input.set_value("Draft", window, cx));
        });
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        window.simulate_keystrokes("escape");
        window.run_until_parked();
        window.update(|_, cx| {
            assert!(inspector.read(cx).media_rename.is_none());
        });
        let text = String::from_utf8(
            project
                .runtime
                .block_on(handle.read_project_file(&project.path))
                .expect("entity read"),
        )
        .expect("utf8");
        assert!(text.contains("name=\"Old Portrait\""));

        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| {
                inspector.begin_media_rename("portrait", window, cx);
            });
            window.draw(cx).clear(cx);
        });
        window.run_until_parked();
        window.update(|window, cx| {
            let input = inspector
                .read(cx)
                .media_rename
                .as_ref()
                .expect("rename active")
                .input
                .clone();
            input.update(cx, |input, cx| input.set_value("   ", window, cx));
        });
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        window.simulate_keystrokes("enter");
        window.run_until_parked();
        window.update(|_, cx| {
            assert!(inspector.read(cx).media_rename.is_none());
        });
        let text = String::from_utf8(
            project
                .runtime
                .block_on(handle.read_project_file(&project.path))
                .expect("entity read"),
        )
        .expect("utf8");
        assert!(text.contains("name=\"Old Portrait\""));

        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| {
                inspector.begin_media_rename("portrait", window, cx);
            });
            window.draw(cx).clear(cx);
        });
        window.run_until_parked();
        window.update(|window, cx| {
            let input = inspector
                .read(cx)
                .media_rename
                .as_ref()
                .expect("rename active")
                .input
                .clone();
            input.update(cx, |input, cx| {
                input.set_value("  New Portrait  ", window, cx);
            });
        });
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        window.simulate_keystrokes("enter");
        wait_for_inspector(window, &project.runtime, &inspector, |inspector| {
            !inspector.is_saving() && inspector.media_rename.is_none()
        });
        let text = String::from_utf8(
            project
                .runtime
                .block_on(handle.read_project_file(&project.path))
                .expect("entity read"),
        )
        .expect("utf8");
        assert!(text.contains("name=\"New Portrait\""));
        assert!(text.contains("id=\"portrait\""));
        assert!(text.contains("src=\"media/imports/hero.png\""));
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    #[gpui_kit::test]
    fn delete_selected_removes_a_document_file_without_delete_impact(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let project = start_inspector_project(cx);
        let handle = project.harness.handle();
        let document_path = WorkspacePath::parse("docs/script.md").expect("document path");
        project
            .runtime
            .block_on(handle.write_project_file(&document_path, SCRIPT_DOCUMENT, None))
            .expect("document written");
        project
            .runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        cx.update(|cx| project.state.update(cx, |state, cx| state.resync(cx)));
        let (inspector, window) = cx.add_window_view(|window, cx| {
            SemanticInspector::new(project.state.clone(), window, cx)
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| inspector.select("script", window, cx));
            window.draw(cx).clear(cx);
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| inspector.delete_selected(window, cx));
        });
        wait_for_inspector(window, &project.runtime, &inspector, |inspector| {
            inspector.selected_address().is_none() && !inspector.is_saving()
        });
        assert!(
            project
                .runtime
                .block_on(handle.read_project_file(&document_path))
                .is_err()
        );
        assert!(window.update(|_, cx| inspector.read(cx).last_error().is_none()));
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    #[gpui_kit::test]
    fn delete_selected_confirms_impact_and_removes_the_symbol(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let project = start_inspector_project(cx);
        let mut inspector_slot = None;
        let (_, window) = cx.add_window_view(|window, cx| {
            let inspector =
                cx.new(|cx| SemanticInspector::new(project.state.clone(), window, cx));
            inspector_slot = Some(inspector.clone());
            gpui_kit::component::Root::new(inspector, window, cx)
        });
        let inspector = inspector_slot.expect("inspector");
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| inspector.select("hero", window, cx));
            window.draw(cx).clear(cx);
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| inspector.delete_selected(window, cx));
        });
        wait_for_dialog(window, &project.runtime);
        assert!(window.update(|window, cx| window.has_active_dialog(cx)));
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.click("semantic-inspector-delete-symbol-cancel", cx);
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        assert!(!window.update(|window, cx| window.has_active_dialog(cx)));
        assert!(
            project
                .runtime
                .block_on(project.harness.handle().read_project_file(&project.path))
                .is_ok()
        );
        assert_eq!(
            window.update(|_, cx| {
                inspector
                    .read(cx)
                    .selected_address()
                    .map(str::to_owned)
            }),
            Some("hero".to_owned())
        );
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| inspector.delete_selected(window, cx));
        });
        wait_for_dialog(window, &project.runtime);
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.click("semantic-inspector-delete-symbol-primary", cx);
        });
        wait_for_inspector(window, &project.runtime, &inspector, |inspector| {
            inspector.selected_address().is_none() && !inspector.is_saving()
        });
        assert!(
            project
                .runtime
                .block_on(project.harness.handle().read_project_file(&project.path))
                .is_err()
        );
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    fn media_card(inspector: &SemanticInspector) -> &MediaCardSelection {
        match inspector.canvas_card.as_ref() {
            Some(CanvasCardSelection::Media(card)) => card.as_ref(),
            _ => panic!("media card expected"),
        }
    }

    fn write_media_fixture(project: &InspectorProject, relative: &str, bytes: &[u8]) {
        let path = project._directory.path().join(relative);
        std::fs::create_dir_all(path.parent().expect("media parent")).expect("media directory");
        std::fs::write(path, bytes).expect("media written");
    }

    #[gpui_kit::test]
    fn media_cards_show_imported_metadata_and_warn_when_the_file_is_missing(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let project = start_inspector_project(cx);
        let bytes = crate::bench_fixtures::generated_png(3, 320, 200);
        write_media_fixture(&project, "media/imports/photo.png", bytes.as_ref());
        let (inspector, window) = cx.add_window_view(|window, cx| {
            SemanticInspector::new(project.state.clone(), window, cx)
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| {
                inspector.select_target(
                    SemanticInspectorTarget::Media {
                        node: "media-card".to_owned(),
                        title: "photo.png".to_owned(),
                        path: "media/imports/photo.png".to_owned(),
                    },
                    window,
                    cx,
                );
            });
        });
        window.update(|_, cx| {
            let inspector = inspector.read(cx);
            let card = media_card(inspector);
            assert!(card.loading);
            assert!(card.details.is_none());
            assert!(card.generation.is_none());
            assert!(inspector.has_selection());
            assert_eq!(inspector.selected_address(), None);
        });
        wait_for_inspector(window, &project.runtime, &inspector, |inspector| {
            !media_card(inspector).loading
        });
        window.update(|_, cx| {
            let card = media_card(inspector.read(cx));
            let details = card.details.as_ref().expect("media details");
            assert_eq!(details.error(), None);
            assert_eq!(details.size_bytes(), Some(bytes.len() as u64));
            let labels = media_info_rows(Some(details), card.asset_type, None)
                .into_iter()
                .map(|row| row.label)
                .collect::<Vec<_>>();
            assert!(labels.contains(&"media.grid.type"));
            assert!(labels.contains(&"media.grid.size"));
            assert!(!labels.contains(&"media.info.duration"));
            let formatted = app::MediaFileInfo::new()
                .with_size_bytes(9)
                .with_mime_type("image/png");
            assert!(
                media_info_rows(Some(&formatted), app::AssetType::Image, None)
                    .iter()
                    .any(|row| row.label == "media.info.format" && row.value == "image/png")
            );
            assert!(media_warning(Some(details)).is_none());
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| {
                inspector.select_target(
                    SemanticInspectorTarget::Media {
                        node: "missing-card".to_owned(),
                        title: "gone.png".to_owned(),
                        path: "media/imports/gone.png".to_owned(),
                    },
                    window,
                    cx,
                );
            });
        });
        wait_for_inspector(window, &project.runtime, &inspector, |inspector| {
            !media_card(inspector).loading
        });
        window.update(|_, cx| {
            let card = media_card(inspector.read(cx));
            let details = card.details.as_ref().expect("missing details");
            assert_eq!(details.error(), Some(app::MediaFactError::Missing));
            assert!(media_warning(Some(details)).is_some());
            let labels = media_info_rows(Some(details), card.asset_type, None)
                .into_iter()
                .map(|row| row.label)
                .collect::<Vec<_>>();
            assert_eq!(labels, vec!["media.grid.type"]);
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| {
                inspector.select_target(
                    SemanticInspectorTarget::Scene {
                        title: "雨夜客栈".to_owned(),
                        src: "scenes/inn/scene.json".to_owned(),
                    },
                    window,
                    cx,
                );
            });
        });
        window.update(|_, cx| {
            let inspector = inspector.read(cx);
            match inspector.canvas_card.as_ref() {
                Some(CanvasCardSelection::Scene(card)) => {
                    assert_eq!(card.title, "雨夜客栈");
                    assert_eq!(card.src, "scenes/inn/scene.json");
                }
                _ => panic!("scene card expected"),
            }
            assert!(inspector.has_selection());
            assert_eq!(inspector.selected_address(), None);
        });
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    #[gpui_kit::test]
    fn media_cards_reload_when_the_file_changes_on_disk(cx: &mut gpui_kit::TestAppContext) {
        let project = start_inspector_project(cx);
        let original = crate::bench_fixtures::generated_png(7, 320, 200);
        write_media_fixture(&project, "media/imports/photo.png", original.as_ref());
        let (inspector, window) = cx.add_window_view(|window, cx| {
            SemanticInspector::new(project.state.clone(), window, cx)
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| {
                inspector.select_target(
                    SemanticInspectorTarget::Media {
                        node: "media-card".to_owned(),
                        title: "photo.png".to_owned(),
                        path: "media/imports/photo.png".to_owned(),
                    },
                    window,
                    cx,
                );
            });
        });
        wait_for_inspector(window, &project.runtime, &inspector, |inspector| {
            !media_card(inspector).loading
        });
        window.update(|_, cx| {
            let card = media_card(inspector.read(cx));
            assert_eq!(
                card.details
                    .as_ref()
                    .and_then(app::MediaFileInfo::size_bytes),
                Some(original.len() as u64)
            );
        });
        let changed = crate::bench_fixtures::generated_png(11, 640, 400);
        write_media_fixture(&project, "media/imports/photo.png", changed.as_ref());
        let handle = project.harness.handle();
        let extra = app::WorkspacePath::parse("entities/extra.xml").expect("extra path");
        project
            .runtime
            .block_on(handle.write_project_file(
                &extra,
                "<entity id=\"extra\" kind=\"character\" name=\"Extra\">\n  <variant id=\"default\" name=\"Default\">\n    <desc>extra</desc>\n  </variant>\n</entity>",
                None,
            ))
            .expect("extra written");
        project
            .runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        window.cx.update(|cx| {
            project.state.update(cx, |state, cx| state.resync(cx));
        });
        wait_for_inspector(window, &project.runtime, &inspector, |inspector| {
            media_card(inspector)
                .details
                .as_ref()
                .and_then(app::MediaFileInfo::size_bytes)
                == Some(changed.len() as u64)
        });
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    #[gpui_kit::test]
    fn generated_media_cards_expose_generation_provenance(cx: &mut gpui_kit::TestAppContext) {
        let project = start_inspector_project(cx);
        let bytes = crate::bench_fixtures::generated_png(5, 320, 200);
        write_media_fixture(&project, "media/outputs/painting.png", bytes.as_ref());
        let handle = project.harness.handle();
        let node_path = app::WorkspacePath::parse("canvases/main/nodes/painting.xml").expect("node path");
        project
            .runtime
            .block_on(handle.write_project_file(
                &node_path,
                "<image-gen id=\"painting\" name=\"Painting\">\n  <params provider=\"studio\" model=\"image-preview\" seed=\"42\" ratio=\"16:9\" />\n  <prompt>paint a doorway</prompt>\n</image-gen>\n",
                None,
            ))
            .expect("node written");
        let result_path = app::WorkspacePath::parse("canvases/main/results/painting.json").expect("result path");
        project
            .runtime
            .block_on(handle.write_project_file(
                &result_path,
                "{\"version\":2,\"node\":\"painting\",\"src\":\"media/outputs/painting.png\"}",
                None,
            ))
            .expect("result written");
        project
            .runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        cx.update(|cx| {
            project.state.update(cx, |state, cx| state.resync(cx));
        });
        let (inspector, window) = cx.add_window_view(|window, cx| {
            SemanticInspector::new(project.state.clone(), window, cx)
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| {
                inspector.select_target(
                    SemanticInspectorTarget::Media {
                        node: "painting-card".to_owned(),
                        title: "painting.png".to_owned(),
                        path: "media/outputs/painting.png".to_owned(),
                    },
                    window,
                    cx,
                );
            });
        });
        wait_for_inspector(window, &project.runtime, &inspector, |inspector| {
            !media_card(inspector).loading
        });
        window.update(|_, cx| {
            let card = media_card(inspector.read(cx));
            let generation = card.generation.as_ref().expect("generation source");
            assert_eq!(generation.provider.as_deref(), Some("studio"));
            assert_eq!(generation.model.as_deref(), Some("image-preview"));
            assert_eq!(generation.prompt.as_deref(), Some("paint a doorway"));
            assert!(
                generation
                    .parameters
                    .iter()
                    .any(|(name, value)| name == "seed" && value == "42")
            );
            let details = card.details.as_ref().expect("media details");
            assert_eq!(details.error(), None);
        });

        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    #[gpui_kit::test]
    fn plugin_changes_refresh_generation_choices_and_coalesce_inflight_loads(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let project = start_inspector_project(cx);
        let (inspector, window) = cx.add_window_view(|window, cx| {
            SemanticInspector::new(project.state.clone(), window, cx)
        });
        wait_for_inspector(window, &project.runtime, &inspector, |inspector| {
            !inspector.generation_choices_loading
        });
        window.update(|_, cx| {
            project.state.update(cx, |_, cx| {
                cx.emit(crate::state::AppStateEvent::PluginsChanged)
            });
        });
        window.update(|_, cx| {
            let inspector = inspector.read(cx);
            assert!(inspector.generation_choices_loading);
            assert!(!inspector.generation_choices_pending);
        });
        window.update(|_, cx| {
            project.state.update(cx, |_, cx| {
                cx.emit(crate::state::AppStateEvent::PluginSettingsChanged {
                    plugin: app::PluginId::parse("example.media").expect("plugin id"),
                });
            });
        });
        window.update(|_, cx| {
            assert!(inspector.read(cx).generation_choices_pending);
        });
        wait_for_inspector(window, &project.runtime, &inspector, |inspector| {
            !inspector.generation_choices_loading && !inspector.generation_choices_pending
        });
        window.update(|_, cx| {
            let inspector = inspector.read(cx);
            assert!(!inspector.generation_choices_loading);
            assert!(!inspector.generation_choices_pending);
        });
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    #[gpui_kit::test]
    fn generation_preview_toggle_expands_and_collapses(cx: &mut gpui_kit::TestAppContext) {
        let project = start_inspector_project(cx);
        install_preview_text_provider(&project);
        add_preview_text_node(&project, cx);
        let (inspector, window) = cx.add_window_view(|window, cx| {
            SemanticInspector::new(project.state.clone(), window, cx)
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| inspector.select("line", window, cx));
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| {
                inspector.toggle_preview_generation(window, cx);
            });
        });
        window.update(|_, cx| {
            assert!(inspector.read(cx).generation_preview_expanded);
        });
        wait_for_inspector(window, &project.runtime, &inspector, |inspector| {
            matches!(inspector.generation_preview(), Some(GenerationPreview::Ready { .. }))
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| {
                inspector.toggle_preview_generation(window, cx);
            });
        });
        window.update(|_, cx| {
            let inspector = inspector.read(cx);
            assert!(!inspector.generation_preview_expanded);
            assert!(matches!(
                inspector.generation_preview(),
                Some(GenerationPreview::Ready { .. })
            ));
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| {
                inspector.toggle_preview_generation(window, cx);
            });
        });
        window.update(|_, cx| {
            assert!(inspector.read(cx).generation_preview_expanded);
        });
        wait_for_inspector(window, &project.runtime, &inspector, |inspector| {
            matches!(inspector.generation_preview(), Some(GenerationPreview::Ready { .. }))
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| {
                inspector.select_card_now(
                    SemanticInspectorTarget::Scene {
                        title: "Scene".to_owned(),
                        src: "scenes/inn/scene.json".to_owned(),
                    },
                    window,
                    cx,
                );
            });
        });
        window.update(|_, cx| {
            let inspector = inspector.read(cx);
            assert!(inspector.generation_preview().is_none());
            assert!(!inspector.generation_preview_expanded);
        });
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    #[gpui_kit::test]
    fn generation_preview_disclosure_collapses_and_dismisses(cx: &mut gpui_kit::TestAppContext) {
        let project = start_inspector_project(cx);
        install_preview_text_provider(&project);
        add_preview_text_node(&project, cx);
        let (inspector, window) = cx.add_window_view(|window, cx| {
            SemanticInspector::new(project.state.clone(), window, cx)
        });
        window.simulate_resize(size(px(960.), px(900.)));
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| inspector.select("line", window, cx));
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| {
                inspector.toggle_preview_generation(window, cx);
            });
        });
        wait_for_inspector(window, &project.runtime, &inspector, |inspector| {
            matches!(inspector.generation_preview(), Some(GenerationPreview::Ready { .. }))
        });
        window.update(|window, cx| {
            window.render_frame(cx);
        });
        let bounds = window.update(|window, _| {
            window.find("semantic-generation-compile-preview").bounds()
        });
        assert_eq!(
            window.update(|window, _| window
                .find("semantic-generation-compile-preview")
                .expanded()),
            Some(true)
        );
        window.simulate_click(
            point(bounds.left() + px(16.), bounds.center().y),
            Modifiers::default(),
        );
        window.run_until_parked();
        window.update(|window, cx| {
            window.render_frame(cx);
            assert!(!inspector.read(cx).generation_preview_expanded);
        });
        assert_eq!(
            window.update(|window, _| window
                .find("semantic-generation-compile-preview")
                .expanded()),
            Some(false)
        );
        let bounds = window.update(|window, _| {
            window.find("semantic-generation-compile-preview").bounds()
        });
        window.simulate_click(
            point(bounds.left() + px(16.), bounds.center().y),
            Modifiers::default(),
        );
        window.run_until_parked();
        window.update(|_, cx| {
            assert!(inspector.read(cx).generation_preview_expanded);
        });
        wait_for_inspector(window, &project.runtime, &inspector, |inspector| {
            matches!(inspector.generation_preview(), Some(GenerationPreview::Ready { .. }))
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| {
                inspector.toggle_preview_generation(window, cx);
            });
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            assert!(!inspector.read(cx).generation_preview_expanded);
        });
        let close = window.update(|window, _| window.find("generation-preview-close").bounds());
        window.simulate_click(close.center(), Modifiers::default());
        window.run_until_parked();
        window.update(|window, cx| {
            let inspector = inspector.read(cx);
            assert!(inspector.generation_preview.is_none());
            assert!(!inspector.generation_preview_expanded);
            window.render_frame(cx);
        });
        window.update(|window, _| {
            assert!(
                window
                    .try_find("semantic-generation-compile-preview")
                    .is_none()
            );
        });
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    #[gpui_kit::test]
    fn generation_preview_refreshes_for_unsaved_prompt_drafts(cx: &mut gpui_kit::TestAppContext) {
        let project = start_inspector_project(cx);
        install_preview_text_provider(&project);
        add_preview_text_node(&project, cx);
        let (inspector, window) = cx.add_window_view(|window, cx| {
            SemanticInspector::new(project.state.clone(), window, cx)
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| inspector.select("line", window, cx));
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| {
                inspector.toggle_preview_generation(window, cx);
            });
        });
        wait_for_inspector(window, &project.runtime, &inspector, |inspector| {
            matches!(
                inspector.generation_preview(),
                Some(GenerationPreview::Ready { prompt_text, .. })
                    if prompt_text.contains("write a line")
            )
        });
        let editor = window.update(|_, cx| {
            inspector
                .read(cx)
                .prompt_editor
                .clone()
                .expect("prompt editor")
        });
        window.update(|window, cx| {
            editor.update(cx, |editor, cx| {
                editor
                    .set_source_text("draft line in rain", window, cx)
                    .expect("source replaced");
            });
        });
        window.cx.background_executor.advance_clock(Duration::from_millis(300));
        wait_for_inspector(window, &project.runtime, &inspector, |inspector| {
            matches!(
                inspector.generation_preview(),
                Some(GenerationPreview::Ready { prompt_text, .. })
                    if prompt_text.contains("draft line in rain")
            )
        });
        let line_path = WorkspacePath::parse("canvases/main/nodes/line.xml").expect("line path");
        let bytes = project
            .runtime
            .block_on(project.harness.handle().read_project_file(&line_path))
            .expect("line read");
        let saved = String::from_utf8(bytes).expect("utf8");
        assert!(saved.contains("write a line"));
        assert!(!saved.contains("draft line in rain"));
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    #[gpui_kit::test]
    fn generation_preview_auto_refresh_stays_collapsed_when_ready_and_expands_when_invalid(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let project = start_inspector_project(cx);
        install_preview_text_provider(&project);
        add_preview_text_node(&project, cx);
        let (inspector, window) = cx.add_window_view(|window, cx| {
            SemanticInspector::new(project.state.clone(), window, cx)
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| inspector.select("line", window, cx));
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| {
                inspector.toggle_preview_generation(window, cx);
            });
        });
        wait_for_inspector(window, &project.runtime, &inspector, |inspector| {
            matches!(inspector.generation_preview(), Some(GenerationPreview::Ready { .. }))
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| {
                inspector.toggle_preview_generation(window, cx);
            });
        });
        window.update(|_, cx| {
            assert!(!inspector.read(cx).generation_preview_expanded);
        });
        let editor = window.update(|_, cx| {
            inspector
                .read(cx)
                .prompt_editor
                .clone()
                .expect("prompt editor")
        });
        window.update(|window, cx| {
            editor.update(cx, |editor, cx| {
                editor
                    .set_source_text("write another line", window, cx)
                    .expect("source replaced");
            });
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| {
                inspector.apply_generation_edits(window, cx);
            });
        });
        wait_for_inspector(window, &project.runtime, &inspector, |inspector| {
            matches!(
                inspector.generation_preview(),
                Some(GenerationPreview::Ready { prompt_text, .. })
                    if prompt_text.contains("write another line")
            )
        });
        window.update(|_, cx| {
            let inspector = inspector.read(cx);
            assert!(!inspector.generation_preview_expanded);
            assert!(matches!(
                inspector.generation_preview(),
                Some(GenerationPreview::Ready { .. })
            ));
        });
        window.update(|window, cx| {
            editor.update(cx, |editor, cx| {
                editor
                    .set_source_text("@{missing}", window, cx)
                    .expect("source replaced");
            });
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| {
                inspector.apply_generation_edits(window, cx);
            });
        });
        wait_for_inspector(window, &project.runtime, &inspector, |inspector| {
            matches!(
                inspector.generation_preview(),
                Some(GenerationPreview::Invalid(_))
            )
        });
        window.update(|_, cx| {
            let inspector = inspector.read(cx);
            assert!(inspector.generation_preview_expanded);
            assert!(matches!(
                inspector.generation_preview(),
                Some(GenerationPreview::Invalid(_))
            ));
        });
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    fn media_canvas_node(id: &str, media: MediaContent) -> CanvasNode {
        CanvasNode::new(
            NodeId::parse(id).expect("node id"),
            CanvasNodeData::Media(media),
            Point::new(0.0, 0.0).expect("point"),
        )
    }

    fn canvas_with_nodes(nodes: Vec<CanvasNode>) -> CanvasDocument {
        CanvasDocument::new("main".to_owned(), "Main".to_owned())
            .expect("canvas")
            .with_nodes(nodes)
            .expect("nodes")
    }

    #[test]
    fn canvas_image_candidates_use_only_image_nodes() {
        let document = canvas_with_nodes(vec![
            media_canvas_node(
                "image",
                MediaContent::new("media/imports/hero.png".to_owned())
                    .expect("media")
                    .with_kind(MediaNodeKind::Image),
            ),
            media_canvas_node(
                "video",
                MediaContent::new("media/imports/clip.mp4".to_owned())
                    .expect("media")
                    .with_kind(MediaNodeKind::Video),
            ),
            media_canvas_node(
                "audio",
                MediaContent::new("media/imports/voice.wav".to_owned())
                    .expect("media")
                    .with_kind(MediaNodeKind::Audio),
            ),
            media_canvas_node("placeholder", MediaContent::placeholder(MediaNodeKind::Image)),
        ]);
        let candidates = canvas_image_candidates(Some(&document), "");
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].label(), "hero.png");
    }

    #[test]
    fn canvas_image_candidates_deduplicate_by_source() {
        let document = canvas_with_nodes(vec![
            media_canvas_node(
                "first",
                MediaContent::new("media/imports/hero.png".to_owned())
                    .expect("media")
                    .with_kind(MediaNodeKind::Image)
                    .with_label("First".to_owned())
                    .expect("label"),
            ),
            media_canvas_node(
                "second",
                MediaContent::new("media/imports/hero.png".to_owned())
                    .expect("media")
                    .with_kind(MediaNodeKind::Image)
                    .with_label("Second".to_owned())
                    .expect("label"),
            ),
        ]);
        let candidates = canvas_image_candidates(Some(&document), "");
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].label(), "First");
    }

    #[test]
    fn canvas_image_candidates_fall_back_to_file_name_and_insert_media_reference() {
        let document = canvas_with_nodes(vec![
            media_canvas_node(
                "hero",
                MediaContent::new("media/imports/hero.png".to_owned())
                    .expect("media")
                    .with_kind(MediaNodeKind::Image)
                    .with_label("Hero".to_owned())
                    .expect("label"),
            ),
            media_canvas_node(
                "backdrop",
                MediaContent::new("media/outputs/backdrop.png".to_owned())
                    .expect("media")
                    .with_kind(MediaNodeKind::Image),
            ),
        ]);
        let candidates = canvas_image_candidates(Some(&document), "");
        assert_eq!(candidates.len(), 2);
        assert_eq!(candidates[0].label(), "Hero");
        assert_eq!(
            candidates[0].insert_text(),
            Target::media("media/imports/hero.png").as_braced()
        );
        assert_eq!(candidates[0].insert_text(), "@{media:imports/hero.png}");
        assert_eq!(candidates[1].label(), "backdrop.png");
        assert_eq!(
            candidates[1].insert_text(),
            Target::media("media/outputs/backdrop.png").as_braced()
        );
        assert_eq!(candidates[1].insert_text(), "@{media:outputs/backdrop.png}");
    }

    #[test]
    fn canvas_image_candidates_are_absent_without_a_current_canvas() {
        assert!(canvas_image_candidates(None, "").is_empty());
        let empty = canvas_with_nodes(Vec::new());
        assert!(canvas_image_candidates(Some(&empty), "").is_empty());
    }

    #[test]
    fn canvas_image_candidates_filter_by_label_and_file_name() {
        let document = canvas_with_nodes(vec![media_canvas_node(
            "portrait",
            MediaContent::new("media/imports/rain-inn.png".to_owned())
                .expect("media")
                .with_kind(MediaNodeKind::Image)
                .with_label("Portrait".to_owned())
                .expect("label"),
        )]);
        assert_eq!(
            canvas_image_candidates(Some(&document), "port")
                .iter()
                .map(|candidate| candidate.label().to_owned())
                .collect::<Vec<_>>(),
            vec!["Portrait".to_owned()]
        );
        assert_eq!(
            canvas_image_candidates(Some(&document), "rain")
                .iter()
                .map(|candidate| candidate.label().to_owned())
                .collect::<Vec<_>>(),
            vec!["Portrait".to_owned()]
        );
        assert!(canvas_image_candidates(Some(&document), "missing").is_empty());
    }

    #[test]
    fn canvas_image_candidates_match_and_highlight_chinese_and_pinyin() {
        let document = canvas_with_nodes(vec![media_canvas_node(
            "linxiao",
            MediaContent::new("media/imports/lin-xiao.png".to_owned())
                .expect("media")
                .with_kind(MediaNodeKind::Image)
                .with_label("林霄".to_owned())
                .expect("label"),
        )]);
        let pinyin = canvas_image_candidates(Some(&document), "xiao");
        assert_eq!(pinyin.len(), 1);
        assert!(pinyin[0].pinyin_only());
        assert!(pinyin[0].match_ranges().is_empty());
        let direct = canvas_image_candidates(Some(&document), "霄");
        assert_eq!(direct.len(), 1);
        assert_eq!(direct[0].match_ranges(), &[1usize..2]);
        assert!(!direct[0].pinyin_only());
    }

    #[test]
    fn compact_paths_keep_the_file_name_and_elide_middle_directories() {
        let path = "media/imports/linxiao-portrait.png";
        assert_eq!(compact_path(path, 34), path);
        assert_eq!(
            compact_path(path, 30),
            "…/imports/linxiao-portrait.png"
        );
        assert_eq!(compact_path(path, 24), "…/linxiao-portrait.png");
        assert_eq!(
            compact_path("media/imports/portrait.png", 32),
            "media/imports/portrait.png"
        );
        assert_eq!(
            compact_path("media/imports/a-very-long-file-name-for-a-portrait.png", 20),
            "…/a-very-long-file-name-for-a-portrait.png"
        );
    }

    #[gpui_kit::test]
    fn inspector_header_uses_two_rows_when_the_name_input_would_be_narrow(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let project = start_inspector_project(cx);
        let (inspector, window) = cx.add_window_view(|window, cx| {
            SemanticInspector::new(project.state.clone(), window, cx)
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| inspector.select("hero", window, cx));
        });
        for width in [320., 400.] {
            window.simulate_resize(size(px(width), px(800.)));
            for _ in 0..4 {
                window.update(|window, cx| {
                    window.draw(cx).clear(cx);
                });
                window.run_until_parked();
            }
            let header =
                window.update(|window, _| window.find("semantic-inspector-header").bounds());
            let input =
                window.update(|window, _| window.find("semantic-inspector-name").bounds());
            assert!(
                input.size.width >= px(160.),
                "name input width was {} at {width}",
                input.size.width
            );
            assert!(
                input.top() >= header.top() + px(30.),
                "the name input should sit on a second header row at {width}"
            );
        }
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    #[gpui_kit::test]
    fn generation_prompt_mention_picker_mounts_in_an_attached_overlay(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let project = start_inspector_project(cx);
        let (inspector, window) = cx.add_window_view(|window, cx| {
            SemanticInspector::new(project.state.clone(), window, cx)
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| inspector.select("shot", window, cx));
            window.draw(cx).clear(cx);
        });
        let editor = window.update(|_, cx| {
            inspector
                .read(cx)
                .prompt_editor
                .clone()
                .expect("generation prompt editor")
        });
        window.update(|window, cx| {
            editor.update(cx, |editor, cx| {
                editor.focus(window, cx);
                let len = editor.source_text().len();
                editor
                    .replace_caret_source_range(0..len, "@", window, cx)
                    .expect("mention trigger");
            });
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.render_frame(cx);
            assert!(inspector.read(cx).prompt_mention.is_active());
            assert!(
                window
                    .try_find("generation-prompt-mention-overlay")
                    .is_some()
            );
        });
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    #[gpui_kit::test]
    fn media_prompt_mention_picker_omits_documents_that_text_prompt_offers(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let project = start_inspector_project(cx);
        write_inspector_source(&project, "docs/script.md", SCRIPT_DOCUMENT, cx);
        add_preview_text_node(&project, cx);
        let (inspector, window) = cx.add_window_view(|window, cx| {
            SemanticInspector::new(project.state.clone(), window, cx)
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| inspector.select("shot", window, cx));
            window.draw(cx).clear(cx);
        });
        wait_for_inspector(window, &project.runtime, &inspector, |inspector| {
            inspector.generation_kind == Some(GenerationKind::Image)
                && inspector.prompt_editor.is_some()
        });
        let editor = window.update(|_, cx| {
            inspector
                .read(cx)
                .prompt_editor
                .clone()
                .expect("generation prompt editor")
        });
        window.update(|window, cx| {
            editor.update(cx, |editor, cx| {
                editor.focus(window, cx);
                let len = editor.source_text().len();
                editor
                    .replace_caret_source_range(0..len, "@script", window, cx)
                    .expect("mention trigger");
            });
        });
        window.run_until_parked();
        window.update(|_, cx| {
            let inspector = inspector.read(cx);
            assert!(!inspector.prompt_mention.is_active());
            assert!(inspector.prompt_mention.candidates().is_empty());
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| inspector.select("line", window, cx));
            window.draw(cx).clear(cx);
        });
        wait_for_inspector(window, &project.runtime, &inspector, |inspector| {
            inspector.generation_kind == Some(GenerationKind::Text)
                && inspector.prompt_editor.is_some()
        });
        let text_editor = window.update(|_, cx| {
            inspector
                .read(cx)
                .prompt_editor
                .clone()
                .expect("text prompt editor")
        });
        window.update(|window, cx| {
            text_editor.update(cx, |editor, cx| {
                editor.focus(window, cx);
                let len = editor.source_text().len();
                editor
                    .replace_caret_source_range(0..len, "@script", window, cx)
                    .expect("mention trigger");
            });
        });
        window.run_until_parked();
        window.update(|_, cx| {
            let inspector = inspector.read(cx);
            assert!(inspector.prompt_mention.is_active());
            assert!(
                inspector
                    .prompt_mention
                    .candidates()
                    .iter()
                    .any(|candidate| candidate.address() == "script")
            );
        });
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    #[test]
    fn compiled_prompt_fencing_preserves_markdown_and_backticks_literally() {
        let prompt = "# heading\n*italic* _under_ `inline` [link](https://example.com)\n```rust\nfn main() {}\n```\n````trailing";
        let fenced = fenced_markdown(prompt);
        let fence_length = fenced.chars().take_while(|ch| *ch == '`').count();
        assert_eq!(fence_length, 5);
        let fence = "`".repeat(fence_length);
        assert!(fenced.starts_with(&format!("{fence}\n")));
        assert!(fenced.ends_with(&format!("\n{fence}")));
        assert_eq!(
            &fenced[fence_length + 1..fenced.len() - fence_length - 1],
            prompt
        );
    }

    #[gpui_kit::test]
    fn compiled_prompt_is_selectable_and_copies_raw_text(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let project = start_inspector_project(cx);
        install_preview_text_provider(&project);
        let prompt = "Keep *stars*, # hash, _under_, `tick`, [link](x).\n```text\nliteral\n```";
        let source = format!(
            "<text-gen id=\"line\" name=\"Line\">\n  <params provider=\"local-test\" model=\"test-model\" />\n  <prompt>{prompt}</prompt>\n</text-gen>\n"
        );
        write_inspector_source(&project, "canvases/main/nodes/line.xml", &source, cx);
        let (inspector, window) = cx.add_window_view(|window, cx| {
            SemanticInspector::new(project.state.clone(), window, cx)
        });
        window.simulate_resize(size(px(960.), px(900.)));
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| inspector.select("line", window, cx));
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| {
                inspector.toggle_preview_generation(window, cx);
            });
        });
        wait_for_inspector(window, &project.runtime, &inspector, |inspector| {
            matches!(
                inspector.generation_preview(),
                Some(GenerationPreview::Ready { .. })
            )
        });
        window.update(|window, cx| {
            window.render_frame(cx);
        });
        let prompt_bounds = window.update(|window, _| {
            window
                .find("generation-compiled-prompt-scroll-line")
                .bounds()
        });
        assert!(prompt_bounds.size.width > px(0.));
        assert!(prompt_bounds.size.height > px(0.));
        let expected = window.update(|_, cx| match inspector.read(cx).generation_preview() {
            Some(GenerationPreview::Ready { prompt_text, .. }) => prompt_text.clone(),
            _ => panic!("preview should be ready"),
        });
        assert!(expected.contains("Keep *stars*, # hash, _under_, `tick`, [link](x)."));
        window
            .cx
            .background_executor
            .advance_clock(Duration::from_secs(1));
        window.update(|window, cx| {
            window.render_frame(cx);
            window.click("generation-preview-copy-compiled-prompt", cx);
        });
        let copied = window.update(|_, cx| {
            cx.read_from_clipboard()
                .and_then(|item| item.text())
        });
        assert_eq!(copied.as_deref(), Some(expected.as_str()));
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    #[gpui_kit::test]
    fn generation_inspector_shows_adopted_video_output(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let project = start_inspector_project(cx);
        let (_playback, _fake) =
            cx.update(crate::design::media::playback::test_support::install);
        write_inspector_source(
            &project,
            "canvases/main/nodes/clip.xml",
            "<video-gen id=\"clip\" name=\"Clip\">\n  <params provider=\"studio\" model=\"video-preview\" duration=\"5\" />\n  <prompt>clip</prompt>\n</video-gen>\n",
            cx,
        );
        write_media_fixture(&project, "media/outputs/clip.mp4", b"video-fixture");
        write_inspector_source(
            &project,
            "canvases/main/results/clip.json",
            r#"{"version":2,"node":"clip","src":"media/outputs/clip.mp4"}"#,
            cx,
        );
        let (inspector, window) = cx.add_window_view(|window, cx| {
            SemanticInspector::new(project.state.clone(), window, cx)
        });
        window.simulate_resize(size(px(960.), px(900.)));
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| inspector.select("clip", window, cx));
        });
        let mut found = false;
        for _ in 0..100 {
            window.run_until_parked();
            window.update(|window, cx| {
                window.draw(cx).clear(cx);
            });
            window.run_until_parked();
            found = window.update(|window, _| {
                window.try_find("semantic-generation-output").is_some()
            });
            if found {
                break;
            }
            project.runtime.block_on(async {
                tokio::time::sleep(Duration::from_millis(5)).await;
            });
        }
        assert!(
            found,
            "the generation inspector should show the adopted video output block"
        );
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    #[gpui_kit::test]
    fn video_input_thumbnail_extracts_and_presents_poster(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let project = start_inspector_project(cx);
        let (_playback, fake) =
            cx.update(crate::design::media::playback::test_support::install);
        write_inspector_source(
            &project,
            "canvases/main/nodes/clipgen.xml",
            "<video-gen id=\"clipgen\" name=\"Clipgen\">\n  <params provider=\"studio\" model=\"video-preview\" duration=\"5\" />\n  <inputs>\n    <ref role=\"reference-video\" target=\"media:imports/clip.mp4\" />\n  </inputs>\n  <prompt>animate</prompt>\n</video-gen>\n",
            cx,
        );
        write_media_fixture(&project, "media/imports/clip.mp4", b"video-fixture");
        let (inspector, window) = cx.add_window_view(|window, cx| {
            SemanticInspector::new(project.state.clone(), window, cx)
        });
        window.simulate_resize(size(px(960.), px(900.)));
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| inspector.select("clipgen", window, cx));
        });
        let request_id = "semantic-input-thumb-clipgen-0-media/imports/clip.mp4".to_owned();
        let mut extraction_ids = Vec::new();
        for _ in 0..600 {
            window.run_until_parked();
            window.update(|window, cx| {
                window.draw(cx).clear(cx);
            });
            window.run_until_parked();
            extraction_ids = fake.extraction_ids();
            if extraction_ids.len() == 2 {
                break;
            }
            project.runtime.block_on(async {
                tokio::time::sleep(Duration::from_millis(5)).await;
            });
        }
        assert_eq!(
            extraction_ids.len(),
            2,
            "video input metadata and poster should be requested"
        );
        let before = window.update(|window, cx| {
            let request = semantic_thumbnail_request(
                &request_id,
                "clip.mp4",
                "media/imports/clip.mp4",
                INPUT_THUMBNAIL_WIDTH,
                INPUT_THUMBNAIL_ASPECT,
                window,
            )
            .expect("video thumbnail request");
            let inspector = inspector.read(cx);
            semantic_thumbnail_presentation(
                &request,
                &inspector.thumbnails,
                &inspector.extraction,
                cx,
            )
        });
        assert!(
            before.image().is_none(),
            "video requests must not decode through the image thumbnail cache"
        );
        fake.complete_extraction(
            extraction_ids[0],
            Ok(app::playback::ExtractionResult::Metadata(
                app::playback::PlaybackMetadata::default(),
            )),
        );
        window.run_until_parked();
        let poster_ids = fake.extraction_ids();
        assert_eq!(poster_ids.len(), 1, "the poster should remain queued");
        fake.complete_extraction(
            poster_ids[0],
            Ok(app::playback::ExtractionResult::Poster(
                Duration::ZERO,
                app::playback::BgraFrame::new(
                    app::playback::PixelSize(6, 4),
                    vec![24u8; 6 * 4 * 4],
                )
                .expect("poster frame"),
            )),
        );
        let mut presentation = None;
        for _ in 0..600 {
            window.run_until_parked();
            window.update(|window, cx| {
                window.draw(cx).clear(cx);
            });
            window.run_until_parked();
            presentation = window.update(|window, cx| {
                let request = semantic_thumbnail_request(
                    &request_id,
                    "clip.mp4",
                    "media/imports/clip.mp4",
                    INPUT_THUMBNAIL_WIDTH,
                    INPUT_THUMBNAIL_ASPECT,
                    window,
                )?;
                let inspector = inspector.read(cx);
                if inspector
                    .extraction
                    .read(cx)
                    .poster(&request.item)
                    .is_none()
                {
                    return None;
                }
                Some(semantic_thumbnail_presentation(
                    &request,
                    &inspector.thumbnails,
                    &inspector.extraction,
                    cx,
                ))
            });
            if presentation.is_some() {
                break;
            }
            project.runtime.block_on(async {
                tokio::time::sleep(Duration::from_millis(5)).await;
            });
        }
        let presentation = presentation.expect("extracted video poster");
        assert_eq!(presentation.state(), &MediaState::Ready);
        assert!(presentation.image().is_some());
        assert_eq!(
            presentation
                .image_metadata()
                .map(|metadata| metadata.dimensions()),
            Some((6, 4))
        );
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    #[test]
    fn parameter_reset_notice_lists_adjusted_parameters() {
        let changes = vec![
            super::ParameterReset::Changed {
                parameter: "分辨率".to_owned(),
                old_value: "768p".to_owned(),
                new_value: "720p".to_owned(),
            },
            super::ParameterReset::Removed {
                parameter: "seed".to_owned(),
                old_value: "99".to_owned(),
            },
        ];
        {
            let _locale_guard =
                crate::i18n::scope_locale(crate::i18n::LocalePreference::ZhCn, None);
            let notice = super::parameter_reset_notice(&changes).expect("notice");
            assert_eq!(
                notice.as_ref(),
                "已调整不支持的参数：分辨率 768p → 720p · seed 99 → 已移除"
            );
        }
        {
            let _locale_guard =
                crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
            let notice = super::parameter_reset_notice(&changes).expect("notice");
            assert_eq!(
                notice.as_ref(),
                "Adjusted unsupported parameters: 分辨率 768p → 720p · seed 99 → removed"
            );
        }
    }

    #[test]
    fn parameter_display_labels_prefer_schema_labels_then_localized_keys() {
        {
            let _locale_guard =
                crate::i18n::scope_locale(crate::i18n::LocalePreference::ZhCn, None);
            assert_eq!(
                super::parameter_display_label(None, "resolution"),
                "分辨率"
            );
            assert_eq!(
                super::parameter_display_label(Some("Resolution"), "resolution"),
                "Resolution"
            );
            assert_eq!(
                super::parameter_display_label(None, "custom-param"),
                "custom-param"
            );
        }
        {
            let _locale_guard =
                crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
            assert_eq!(
                super::parameter_display_label(None, "resolution"),
                "Resolution"
            );
        }
    }

    #[gpui_kit::test]
    fn switching_model_resets_rejected_parameters_in_one_edit(cx: &mut gpui_kit::TestAppContext) {
        let project = start_inspector_project(cx);
        let mut descriptor = ProviderDescriptor::new("studio", "Studio", "1.0.0");
        descriptor.requires_secret = false;
        descriptor.models = vec![
            ProviderModel::new("image-preview", "Image Preview", ProviderModelType::Image),
            ProviderModel::new("image-compact", "Image Compact", ProviderModelType::Image),
        ];
        let provider = Arc::new(
            ScriptedMediaProvider::new(descriptor)
                .with_enum_parameter(
                    "image-preview",
                    MediaType::Image,
                    "resolution",
                    Some("Resolution"),
                    &["768p", "1080p"],
                    Some("768p"),
                    true,
                )
                .with_enum_parameter(
                    "image-preview",
                    MediaType::Image,
                    "steps",
                    None,
                    &["99", "1"],
                    Some("99"),
                    false,
                )
                .with_enum_parameter(
                    "image-preview",
                    MediaType::Image,
                    "quality",
                    None,
                    &["high", "low"],
                    Some("high"),
                    false,
                )
                .with_enum_parameter(
                    "image-compact",
                    MediaType::Image,
                    "resolution",
                    Some("Resolution"),
                    &["1080p", "720p"],
                    Some("720p"),
                    true,
                )
                .with_enum_parameter(
                    "image-compact",
                    MediaType::Image,
                    "steps",
                    None,
                    &["1", "2"],
                    None,
                    false,
                )
                .with_enum_parameter(
                    "image-compact",
                    MediaType::Image,
                    "quality",
                    None,
                    &["high", "low"],
                    Some("high"),
                    false,
                ),
        );
        project.harness.install_media_provider(provider);
        write_inspector_source(
            &project,
            "canvases/main/nodes/adjust.xml",
            r#"<image-gen id="adjust" name="Adjust">
  <params provider="studio" model="image-preview" resolution="768p" steps="99" quality="low" custom-flag="keep" />
  <prompt>paint a doorway</prompt>
</image-gen>
"#,
            cx,
        );
        let (inspector, window) = cx.add_window_view(|window, cx| {
            SemanticInspector::new(project.state.clone(), window, cx)
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| inspector.select("adjust", window, cx));
        });
        wait_for_inspector(window, &project.runtime, &inspector, |inspector| {
            inspector.generation_schema().is_some_and(|schema| {
                schema.model() == "image-preview" && inspector.is_saving() == false
            })
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| {
                inspector.select_generation_model("image-compact".to_owned(), window, cx);
            });
        });
        wait_for_inspector(window, &project.runtime, &inspector, |inspector| {
            inspector.generation_recipe().is_some_and(|recipe| {
                recipe.model() == "image-compact" && !inspector.generation_busy && !inspector.is_saving()
            }) && inspector
                .generation_schema()
                .is_some_and(|schema| schema.model() == "image-compact")
        });
        window.update(|_, cx| {
            let recipe = inspector
                .read(cx)
                .generation_recipe()
                .cloned()
                .expect("generation recipe");
            let params = recipe
                .params()
                .iter()
                .cloned()
                .collect::<std::collections::BTreeMap<_, _>>();
            assert_eq!(recipe.model(), "image-compact");
            assert_eq!(
                params.get("resolution").map(String::as_str),
                Some("720p")
            );
            assert!(!params.contains_key("steps"));
            assert_eq!(params.get("quality").map(String::as_str), Some("low"));
            assert_eq!(
                params.get("custom-flag").map(String::as_str),
                Some("keep")
            );
        });
        let path = WorkspacePath::parse("canvases/main/nodes/adjust.xml").expect("node path");
        let saved = project
            .runtime
            .block_on(project.harness.handle().read_project_file(&path))
            .expect("saved recipe");
        let saved = String::from_utf8(saved).expect("utf8");
        assert!(saved.contains("model=\"image-compact\""), "{saved}");
        assert!(saved.contains("resolution=\"720p\""), "{saved}");
        assert!(!saved.contains("steps="), "{saved}");
        assert!(saved.contains("quality=\"low\""), "{saved}");
        assert!(saved.contains("custom-flag=\"keep\""), "{saved}");
        project
            .runtime
            .block_on(project.harness.handle().undo_project())
            .expect("undo")
            .expect("undo step");
        let restored = project
            .runtime
            .block_on(project.harness.handle().read_project_file(&path))
            .expect("restored recipe");
        let restored = String::from_utf8(restored).expect("utf8");
        assert!(restored.contains("model=\"image-preview\""), "{restored}");
        assert!(restored.contains("resolution=\"768p\""), "{restored}");
        assert!(restored.contains("steps=\"99\""), "{restored}");
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    #[gpui_kit::test]
    fn inspector_shows_blocking_diagnostics_and_field_errors_without_handoff(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let project = start_inspector_project(cx);
        let mut descriptor = ProviderDescriptor::new("studio", "Studio", "1.0.0");
        descriptor.requires_secret = false;
        descriptor.models = vec![ProviderModel::new(
            "image-preview",
            "Image Preview",
            ProviderModelType::Image,
        )];
        let provider = Arc::new(
            ScriptedMediaProvider::new(descriptor).with_enum_parameter(
                "image-preview",
                MediaType::Image,
                "resolution",
                Some("Resolution"),
                &["1080p", "720p"],
                Some("1080p"),
                true,
            ),
        );
        project.harness.install_media_provider(provider);
        write_inspector_source(
            &project,
            "canvases/main/nodes/bad-param.xml",
            r#"<image-gen id="bad-param" name="Bad Param">
  <params provider="studio" model="image-preview" resolution="768p" />
  <prompt>paint a doorway</prompt>
</image-gen>
"#,
            cx,
        );
        let (inspector, window) = cx.add_window_view(|window, cx| {
            SemanticInspector::new(project.state.clone(), window, cx)
        });
        window.simulate_resize(size(px(960.), px(1600.)));
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| inspector.select("bad-param", window, cx));
        });
        wait_for_inspector(window, &project.runtime, &inspector, |inspector| {
            inspector
                .generation_schema()
                .is_some_and(|schema| schema.model() == "image-preview")
        });
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            let error = window
                .find("semantic-generation-param-resolution-error")
                .label()
                .expect("field error")
                .to_owned();
            assert!(error.contains("768p"), "{error}");
            assert!(error.contains("1080p"), "{error}");
            assert!(error.contains("Resolution"), "{error}");
        });
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.click("generation-generate", cx);
        });
        wait_for_inspector(window, &project.runtime, &inspector, |inspector| {
            inspector.generation_error.is_some()
        });
        window.update(|_, cx| {
            let inspector = inspector.read(cx);
            let error = inspector.generation_error.clone().expect("blocking error");
            assert!(error.contains("768p"), "{error}");
            assert!(error.contains("1080p"), "{error}");
            assert!(error.contains("Resolution"), "{error}");
            assert!(!inspector.is_saving());
        });
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    #[gpui_kit::test]
    fn active_generation_elapsed_refreshes_in_inspector_without_input(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let project = start_inspector_project(cx);
        project.harness.seed_snapshot_tasks();
        cx.update(|cx| {
            project.state.update(cx, |state, cx| state.resync(cx));
        });
        let symbol = SymbolId::parse("shot").expect("symbol");
        let task_id = cx.update(|cx| {
            project
                .state
                .read(cx)
                .tasks()
                .iter()
                .find(|task| matches!(task.state(), app::TaskState::Running))
                .expect("running task")
                .id()
                .clone()
        });
        cx.update(|cx| {
            project.state.update(cx, |state, cx| {
                state.register_generation_task(symbol.clone(), task_id, cx);
            });
        });
        cx.executor().advance_clock(Duration::from_secs(60));
        let (inspector, window) = cx.add_window_view(|window, cx| {
            SemanticInspector::new(project.state.clone(), window, cx)
        });
        window.update(|window, cx| {
            window.activate_window();
            inspector.update(cx, |inspector, cx| inspector.select("shot", window, cx));
        });
        wait_for_inspector(window, &project.runtime, &inspector, |inspector| {
            inspector.generation_kind == Some(GenerationKind::Image)
                && inspector.prompt_editor.is_some()
                && inspector.generation_schema().is_some()
                && !inspector.generation_choices_loading
                && !inspector.generation_choices_pending
        });
        let notifications = Rc::new(Cell::new(0));
        let _subscription = window.cx.update(|cx| {
            let notifications = notifications.clone();
            cx.observe(&inspector, move |_, _| {
                notifications.set(notifications.get() + 1);
            })
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
        });
        window.run_until_parked();
        notifications.set(0);
        let before_elapsed = window.update(|_, cx| {
            let now = cx.background_executor().now();
            project
                .state
                .read(cx)
                .active_generation_task(&symbol)
                .expect("active generation")
                .elapsed(now)
        });
        let before_label = crate::format::elapsed(before_elapsed);
        let before_texts = window.update(|window, _| {
            texts(window)
                .into_iter()
                .filter(|text| text.visible())
                .map(|text| text.text().to_owned())
                .collect::<Vec<_>>()
        });
        assert!(
            before_texts.iter().any(|text| text.contains(&before_label)),
            "inspector did not render elapsed {before_label:?}: {before_texts:?}"
        );
        window
            .cx
            .background_executor
            .advance_clock(Duration::from_secs(1));
        window.run_until_parked();
        assert!(
            notifications.get() >= 1,
            "inspector elapsed ticker did not notify"
        );
        window.update(|window, cx| {
            window.render_frame(cx);
        });
        let after_elapsed = window.update(|_, cx| {
            let now = cx.background_executor().now();
            project
                .state
                .read(cx)
                .active_generation_task(&symbol)
                .expect("active generation")
                .elapsed(now)
        });
        let after_label = crate::format::elapsed(after_elapsed);
        let after_texts = window.update(|window, _| {
            texts(window)
                .into_iter()
                .filter(|text| text.visible())
                .map(|text| text.text().to_owned())
                .collect::<Vec<_>>()
        });
        assert_ne!(before_label, after_label);
        assert!(
            after_texts.iter().any(|text| text.contains(&after_label)),
            "inspector did not render elapsed {after_label:?}: {after_texts:?}"
        );
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    #[gpui_kit::test]
    fn title_card_layout_writes_grouped_parameters_and_debounces_preview(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let project = start_inspector_project(cx);
        write_inspector_source(
            &project,
            "canvases/main/nodes/title_card.xml",
            r#"<video-gen id="title_card" name="Title card">
  <params provider="openflow-local" model="title-card" />
  <prompt />
</video-gen>
"#,
            cx,
        );
        let (inspector, window) = cx.add_window_view(|window, cx| {
            SemanticInspector::new(project.state.clone(), window, cx)
        });
        window.simulate_resize(size(px(960.), px(2400.)));
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| inspector.select("title_card", window, cx));
        });
        wait_for_inspector(window, &project.runtime, &inspector, |inspector| {
            inspector.generation_schema().is_some_and(|schema| {
                schema.provider() == "openflow-local" && schema.model() == "title-card"
            })
        });
        let base_requests =
            window.update(|_, cx| inspector.read(cx).title_card_preview_requests());
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            assert!(window.try_find("title-card-parameters").is_some());
            assert!(window.try_find("title-card-text-field").is_some());
            assert!(window.try_find("title-card-param-text_color").is_some());
            assert!(window.try_find("title-card-param-look-segmented-control").is_some());
            let ids = [
                "title-card-param-look-option-sepia",
                "title-card-param-motion-option-push-in",
                "title-card-param-layout-option-lower-third",
                "title-card-param-text_style-option-box",
                "title-card-param-text_color-preset-1",
                "title-card-param-background_color-preset-2",
            ];
            for id in ids {
                window.draw(cx).clear(cx);
                window.click(id, cx);
            }
        });
        window
            .cx
            .background_executor
            .advance_clock(Duration::from_millis(400));
        wait_for_inspector(window, &project.runtime, &inspector, |inspector| {
            !inspector.is_saving()
                && inspector.generation_recipe().is_some_and(|recipe| {
                    recipe
                        .params()
                        .iter()
                        .any(|(name, value)| name == "look" && value == "sepia")
                })
        });
        let path =
            WorkspacePath::parse("canvases/main/nodes/title_card.xml").expect("node path");
        let saved = project
            .runtime
            .block_on(project.harness.handle().read_project_file(&path))
            .expect("saved node");
        let saved = String::from_utf8(saved).expect("utf8");
        for expected in [
            "look=\"sepia\"",
            "motion=\"push-in\"",
            "layout=\"lower-third\"",
            "text_style=\"box\"",
            "text_color=\"#F5E6C8\"",
            "background_color=\"#3B2B20\"",
        ] {
            assert!(saved.contains(expected), "{expected} missing from {saved}");
        }
        window.update(|_, cx| {
            let inspector = inspector.read(cx);
            assert_eq!(inspector.title_card_preview_requests(), base_requests + 1);
            assert!((inspector.title_card_preview_request_seconds() - 1.0).abs() < f64::EPSILON);
        });
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    #[gpui_kit::test]
    fn title_card_ratio_defaults_to_the_canvas_aspect_ratio_when_unset(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let defaults = app::CreativeDefaults::new("9:16", "1080p", 24, "en").expect("defaults");
        let project = start_inspector_project_with_defaults(cx, defaults);
        write_inspector_source(
            &project,
            "canvases/main/nodes/title_card.xml",
            r#"<video-gen id="title_card" name="Title card">
  <params provider="openflow-local" model="title-card" />
  <prompt />
</video-gen>
"#,
            cx,
        );
        let (inspector, window) = cx.add_window_view(|window, cx| {
            SemanticInspector::new(project.state.clone(), window, cx)
        });
        window.simulate_resize(size(px(960.), px(2400.)));
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| inspector.select("title_card", window, cx));
        });
        wait_for_inspector(window, &project.runtime, &inspector, |inspector| {
            inspector.generation_schema().is_some_and(|schema| {
                schema.provider() == "openflow-local" && schema.model() == "title-card"
            })
        });
        window.update(|_, cx| {
            let inspector = inspector.read(cx);
            assert_eq!(inspector.title_card_ratio_value(cx), "9:16");
            assert!((inspector.title_card_aspect(cx) - 9.0 / 16.0).abs() < 1e-6);
            assert_eq!(
                inspector.generation_parameter_value("ratio", cx).as_deref(),
                Some("9:16")
            );
        });
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    #[gpui_kit::test]
    fn title_card_preview_error_offers_settings_and_retry(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let project = start_inspector_project(cx);
        write_inspector_source(
            &project,
            "canvases/main/nodes/title_card.xml",
            r#"<video-gen id="title_card" name="Title card">
  <params provider="openflow-local" model="title-card" />
  <prompt />
</video-gen>
"#,
            cx,
        );
        let (inspector, window) = cx.add_window_view(|window, cx| {
            SemanticInspector::new(project.state.clone(), window, cx)
        });
        let events = Rc::new(RefCell::new(Vec::new()));
        let subscription = window.update(|_, cx| {
            let sink = events.clone();
            cx.subscribe(&inspector, move |_, event: &SemanticInspectorEvent, _| {
                sink.borrow_mut().push(event.clone());
            })
        });
        window.simulate_resize(size(px(960.), px(2400.)));
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| inspector.select("title_card", window, cx));
        });
        wait_for_inspector(window, &project.runtime, &inspector, |inspector| {
            inspector
                .generation_schema()
                .is_some_and(|schema| schema.model() == "title-card")
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| {
                let error = app::AppError::builder(app::ErrorCode::from_static(
                    "media.font_unavailable",
                ))
                .external_message("no CJK font")
                .build();
                inspector.apply_title_card_preview_error(&error, cx);
            });
            window.draw(cx).clear(cx);
            assert!(window.try_find("title-card-preview-error").is_some());
            assert!(window.try_find("title-card-preview-settings").is_some());
            assert!(window.try_find("title-card-preview-retry").is_some());
            window.click("title-card-preview-settings", cx);
        });
        assert!(
            events
                .borrow()
                .contains(&SemanticInspectorEvent::OpenFfmpegSettings)
        );
        let base = window.update(|_, cx| inspector.read(cx).title_card_preview_requests());
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.click("title-card-preview-retry", cx);
        });
        window.update(|_, cx| {
            let inspector = inspector.read(cx);
            assert_eq!(inspector.title_card_preview_requests(), base + 1);
            assert_eq!(inspector.title_card_preview_error_code(), None);
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| {
                let error = app::AppError::builder(app::ErrorCode::from_static(
                    "media.render_failed",
                ))
                .build();
                inspector.apply_title_card_preview_error(&error, cx);
            });
            window.draw(cx).clear(cx);
            assert!(window.try_find("title-card-preview-error").is_some());
            assert!(window.try_find("title-card-preview-settings").is_none());
            assert!(window.try_find("title-card-preview-retry").is_some());
        });
        drop(subscription);
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    #[gpui_kit::test]
    fn schema_parameters_preserve_unknown_freeform_values_losslessly(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let project = start_inspector_project(cx);
        let mut descriptor = ProviderDescriptor::new("studio", "Studio", "1.0.0");
        descriptor.requires_secret = false;
        descriptor.models = vec![ProviderModel::new(
            "image-preview",
            "Image Preview",
            ProviderModelType::Image,
        )];
        let provider = Arc::new(
            ScriptedMediaProvider::new(descriptor).with_enum_parameter(
                "image-preview",
                MediaType::Image,
                "resolution",
                Some("Resolution"),
                &["1080p", "720p"],
                Some("1080p"),
                true,
            ),
        );
        provider.push_generation(Ok(vec![GeneratedMedia::new(
            0,
            MediaType::Image,
            MediaSource::Bytes(b"image".to_vec()),
            "image/png",
        )]));
        project.harness.install_media_provider(provider);
        write_inspector_source(
            &project,
            "canvases/main/nodes/adjust.xml",
            r#"<image-gen id="adjust" name="Adjust">
  <params provider="studio" model="image-preview" resolution="1080p" custom-flag="keep" />
  <prompt>paint a doorway</prompt>
</image-gen>
"#,
            cx,
        );
        let (inspector, window) = cx.add_window_view(|window, cx| {
            SemanticInspector::new(project.state.clone(), window, cx)
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| inspector.select("adjust", window, cx));
        });
        wait_for_inspector(window, &project.runtime, &inspector, |inspector| {
            inspector.generation_schema().is_some()
                && !inspector.is_saving()
                && !inspector.generation_busy
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| {
                assert!(inspector.generation_advanced_params_expanded);
                let text = inspector.params_input.read(cx).value().to_string();
                assert!(text.contains("custom-flag=keep"), "{text}");
                inspector.params_input.update(cx, |input, cx| {
                    input.set_value("resolution=720p\ncustom-flag=changed", window, cx);
                });
                inspector.on_saved_params_input_changed(window, cx);
                assert_eq!(
                    inspector
                        .generation_parameter_value("resolution", cx)
                        .as_deref(),
                    Some("720p")
                );
                inspector.apply_generation_edits(window, cx);
            });
        });
        wait_for_inspector(window, &project.runtime, &inspector, |inspector| {
            !inspector.is_saving()
                && inspector.generation_recipe().is_some_and(|recipe| {
                    recipe.params().iter().any(|(name, value)| {
                        name == "custom-flag" && value == "changed"
                    }) && recipe
                        .params()
                        .iter()
                        .any(|(name, value)| name == "resolution" && value == "720p")
                })
        });
        let path = WorkspacePath::parse("canvases/main/nodes/adjust.xml").expect("node path");
        let saved = project
            .runtime
            .block_on(project.harness.handle().read_project_file(&path))
            .expect("saved recipe");
        let saved = String::from_utf8(saved).expect("utf8");
        assert!(saved.contains("resolution=\"720p\""), "{saved}");
        assert!(saved.contains("custom-flag=\"changed\""), "{saved}");
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    #[gpui_kit::test]
    fn scratch_generation_disables_regenerate_when_selection_is_unavailable(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::ZhCn, None);
        let project = start_inspector_project(cx);
        let (inspector, window) = cx.add_window_view(|window, cx| {
            SemanticInspector::new(project.state.clone(), window, cx)
        });
        window.simulate_resize(size(px(960.), px(1600.)));
        wait_for_inspector(window, &project.runtime, &inspector, |inspector| {
            !inspector.generation_choices_loading && !inspector.generation_choices_pending
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| {
                inspector.set_current_canvas(Some(Arc::new(canvas_with_nodes(Vec::new()))), cx);
                inspector.select("hero", window, cx);
                inspector.snapshot_seed_scratch_generation(window, cx);
            });
            window.draw(cx).clear(cx);
            assert_eq!(
                window.find("scratch-generation-regenerate").disabled(),
                Some(true)
            );
            assert_eq!(
                window.find("scratch-generation-continue").disabled(),
                None
            );
            let inspector = inspector.read(cx);
            let state = inspector.scratch_generation.as_ref().expect("scratch");
            assert_eq!(state.recipe.provider(), "snapshot-media");
            assert_eq!(state.recipe.model(), "snapshot-image");
            assert_eq!(
                inspector
                    .provider_select
                    .read(cx)
                    .selected_value()
                    .map(|value| value.as_str()),
                Some("snapshot-media")
            );
            assert_eq!(
                inspector
                    .model_select
                    .read(cx)
                    .selected_value()
                    .map(|value| value.as_str()),
                Some("snapshot-image")
            );
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| {
                inspector.media_generation_choices_loaded = false;
                inspector.generation_choices_loading = false;
                inspector.generation_choices_pending = false;
                inspector.generation_choices.clear();
                cx.notify();
            });
            window.draw(cx).clear(cx);
            assert_eq!(
                window.find("scratch-generation-regenerate").disabled(),
                None
            );
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| {
                inspector.media_generation_choices_loaded = true;
                inspector.generation_choices_loading = true;
                inspector.generation_choices.clear();
                cx.notify();
            });
            window.draw(cx).clear(cx);
            assert_eq!(
                window.find("scratch-generation-regenerate").disabled(),
                None
            );
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| {
                inspector.generation_choices_loading = false;
                inspector.generation_choices_pending = true;
                inspector.generation_choices.clear();
                cx.notify();
            });
            window.draw(cx).clear(cx);
            assert_eq!(
                window.find("scratch-generation-regenerate").disabled(),
                None
            );
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| {
                inspector.generation_choices_pending = false;
                inspector.generation_choices = vec![
                    model_choice(
                        "other-media",
                        "snapshot-image",
                        project_model::GenerationKind::Image,
                    ),
                    model_choice(
                        "snapshot-media",
                        "other-image",
                        project_model::GenerationKind::Image,
                    ),
                    model_choice(
                        "snapshot-media",
                        "snapshot-image",
                        project_model::GenerationKind::Video,
                    ),
                ];
                cx.notify();
            });
            window.draw(cx).clear(cx);
            assert_eq!(
                window.find("scratch-generation-regenerate").disabled(),
                Some(true)
            );
            inspector.update(cx, |inspector, cx| {
                inspector.generation_choices.push(model_choice(
                    "snapshot-media",
                    "snapshot-image",
                    project_model::GenerationKind::Image,
                ));
                cx.notify();
            });
            window.draw(cx).clear(cx);
            assert_eq!(
                window.find("scratch-generation-regenerate").disabled(),
                None
            );
            let inspector = inspector.read(cx);
            let state = inspector.scratch_generation.as_ref().expect("scratch");
            assert_eq!(state.recipe.provider(), "snapshot-media");
            assert_eq!(state.recipe.model(), "snapshot-image");
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| {
                inspector.generation_choices.clear();
                cx.notify();
            });
            window.draw(cx).clear(cx);
            assert_eq!(
                window.find("scratch-generation-regenerate").disabled(),
                Some(true)
            );
            inspector.update(cx, |inspector, cx| {
                inspector.regenerate_scratch_generation(window, cx);
            });
        });
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            assert_eq!(
                window.find("scratch-generation-retry").disabled(),
                Some(true)
            );
            assert_eq!(
                window.find("scratch-generation-continue").disabled(),
                None
            );
            let inspector = inspector.read(cx);
            let state = inspector.scratch_generation.as_ref().expect("scratch");
            assert!(!state.busy);
            assert_eq!(state.error.as_deref(), Some("所选模型不可用"));
            assert_eq!(state.recipe.provider(), "snapshot-media");
            assert_eq!(state.recipe.model(), "snapshot-image");
        });
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    #[gpui_kit::test]
    fn scratch_generation_uses_schema_controls_and_lossless_freeform_values(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let project = start_inspector_project(cx);
        let mut descriptor = ProviderDescriptor::new("studio", "Studio", "1.0.0");
        descriptor.requires_secret = false;
        descriptor.models = vec![ProviderModel::new(
            "image-preview",
            "Image Preview",
            ProviderModelType::Image,
        )];
        let provider = Arc::new(
            ScriptedMediaProvider::new(descriptor).with_enum_parameter(
                "image-preview",
                MediaType::Image,
                "resolution",
                Some("Resolution"),
                &["1080p", "720p"],
                Some("1080p"),
                true,
            ),
        );
        provider.push_generation(Ok(vec![GeneratedMedia::new(
            0,
            MediaType::Image,
            MediaSource::Bytes(b"image".to_vec()),
            "image/png",
        )]));
        project.harness.install_media_provider(provider);
        let (inspector, window) = cx.add_window_view(|window, cx| {
            SemanticInspector::new(project.state.clone(), window, cx)
        });
        wait_for_inspector(window, &project.runtime, &inspector, |inspector| {
            !inspector.generation_choices_loading
                && !inspector.generation_choices_pending
                && inspector
                    .generation_choices
                    .iter()
                    .any(|choice| choice.provider == "studio" && choice.model == "image-preview")
        });
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| {
                inspector.select("hero", window, cx);
                inspector.generate_image_for_selected_entity(false, window, cx);
            });
        });
        wait_for_inspector(window, &project.runtime, &inspector, |inspector| {
            inspector.scratch_generation.is_some()
        });
        project
            .runtime
            .block_on(project.harness.handle().refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        window.update(|_, cx| {
            project.state.update(cx, |state, cx| state.resync(cx));
        });
        wait_for_inspector(window, &project.runtime, &inspector, |inspector| {
            inspector
                .scratch_generation
                .as_ref()
                .is_some_and(|state| state.schema.is_some())
        });
        wait_for_inspector(window, &project.runtime, &inspector, |_| {
            provider.recorded_requests().len() == 1
        });
        assert_eq!(provider.recorded_requests().len(), 1);
        window.update(|window, cx| {
            inspector.update(cx, |inspector, cx| {
                let state = inspector.scratch_generation.as_ref().expect("scratch");
                assert!(state.schema_inputs.contains_key("resolution"));
                assert!(
                    state
                        .prompt_input
                        .read(cx)
                        .value()
                        .to_string()
                        .contains("@{hero#desc}")
                );
                state.params_input.update(cx, |input, cx| {
                    input.set_value("resolution=1080p\ncustom-flag=keep", window, cx);
                });
                inspector.on_scratch_params_input_changed(window, cx);
                let resolution = inspector
                    .scratch_generation
                    .as_ref()
                    .and_then(|state| state.schema_inputs.get("resolution"))
                    .cloned()
                    .expect("resolution input");
                resolution.update(cx, |input, cx| input.set_value("720p", window, cx));
                inspector.on_scratch_schema_input_changed(window, cx);
                {
                    let state = inspector.scratch_generation.as_ref().expect("scratch");
                    let text = state.params_input.read(cx).value().to_string();
                    assert!(text.contains("resolution=720p"), "{text}");
                    assert!(text.contains("custom-flag=keep"), "{text}");
                    let params = inspector.scratch_schema_params(cx);
                    assert!(params
                        .iter()
                        .any(|(name, value)| name == "resolution" && value == "720p"));
                    assert!(params
                        .iter()
                        .any(|(name, value)| name == "custom-flag" && value == "keep"));
                }
                inspector
                    .scratch_generation
                    .as_ref()
                    .expect("scratch")
                    .params_input
                    .update(cx, |input, cx| {
                        input.set_value("resolution=bogus\ncustom-flag=keep", window, cx);
                    });
                inspector.on_scratch_params_input_changed(window, cx);
                assert!(inspector
                    .scratch_generation
                    .as_ref()
                    .expect("scratch")
                    .incompatible_params
                    .contains("resolution"));
                inspector.fix_scratch_incompatible_params(window, cx);
                let state = inspector.scratch_generation.as_ref().expect("scratch");
                assert!(state.incompatible_params.is_empty());
                assert_eq!(
                    state
                        .schema_inputs
                        .get("resolution")
                        .expect("resolution input")
                        .read(cx)
                        .value()
                        .to_string(),
                    "1080p"
                );
                let text = state.params_input.read(cx).value().to_string();
                assert!(text.contains("resolution=1080p"), "{text}");
                assert!(text.contains("custom-flag=keep"), "{text}");
            });
        });
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }
}
