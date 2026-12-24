use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use gpui_kit::base::{Scrollbar, ScrollbarMode, h_flex, v_flex};
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::component::select::{SelectEvent, SelectState};
use gpui_kit::component::{Disableable, Icon, IndexPath, Selectable, Sizable, Size, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use crate::design::dialog::AppDialogWindowExt;
use crate::design::icons::{Concept, concept};
use crate::design::{
    ActionState, AppDialog, CheckboxField, ColumnWidth, DialogActions, DialogSize, DialogVariant,
    EmptyState, EmptyStateVariant, Field, FieldRow, FilterChip, FormActions, InlineAlert,
    InputField, MultiStateButton, NumberField, Row, SectionHeader, SegmentedControl, SegmentedItem,
    SelectField, SimpleTable, StatusBadge, StatusTone, Surface, SwitchField, TableColumn, TableRow,
    TextareaField, action_button, typography,
};
use crate::format;
use crate::i18n::localize_count;
use crate::settings::{SettingsChoice, caption, choice_select, is_select_confirm, page_header};
use crate::shell::root::{RouteTransitionDirection, sample_content_transition};
use crate::state::{AppState, AppStateEvent, ErrorCenter, UiPreferences};

const TEXT_PROVIDER_COLUMN: Pixels = px(140.);
const TEXT_CONTEXT_COLUMN: Pixels = px(84.);
const TEXT_MAX_OUTPUT_COLUMN: Pixels = px(84.);
const TEXT_REASONING_COLUMN: Pixels = px(136.);
const MEDIA_PROVIDER_COLUMN: Pixels = px(160.);
const MEDIA_TYPE_COLUMN: Pixels = px(100.);
const MEDIA_STATUS_COLUMN: Pixels = px(176.);
const MISSING_VALUE: &str = "\u{2014}";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HeaderProblem {
    EmptyName,
    DuplicateName,
    InvalidName,
    InvalidValue,
}

fn is_header_token_character(character: char) -> bool {
    character.is_ascii_alphanumeric()
        || matches!(
            character,
            '!' | '#'
                | '$'
                | '%'
                | '&'
                | '\''
                | '*'
                | '+'
                | '-'
                | '.'
                | '^'
                | '_'
                | '`'
                | '|'
                | '~'
        )
}

fn is_header_value_character(character: char) -> bool {
    matches!(character as u32, 0x09 | 0x20..=0x7E | 0x80..=0xFF)
}

fn parse_request_headers(text: &str) -> Result<Vec<(String, String)>, HeaderProblem> {
    let mut headers: Vec<(String, String)> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let (name, value) = line.split_once(':').unwrap_or((line, ""));
        let name = name.trim();
        let value = value.trim();
        if name.is_empty() {
            return Err(HeaderProblem::EmptyName);
        }
        if !name.chars().all(is_header_token_character) {
            return Err(HeaderProblem::InvalidName);
        }
        if headers
            .iter()
            .any(|(existing, _)| existing.eq_ignore_ascii_case(name))
        {
            return Err(HeaderProblem::DuplicateName);
        }
        if !value.chars().all(is_header_value_character) {
            return Err(HeaderProblem::InvalidValue);
        }
        headers.push((name.to_owned(), value.to_owned()));
    }
    Ok(headers)
}

fn header_problem_message(problem: HeaderProblem) -> String {
    match problem {
        HeaderProblem::EmptyName => t!("models.text.err_header_name").into_owned(),
        HeaderProblem::DuplicateName => t!("models.text.err_header_duplicate").into_owned(),
        HeaderProblem::InvalidName | HeaderProblem::InvalidValue => {
            t!("models.text.err_header_invalid").into_owned()
        }
    }
}

fn selected_discovered_count(
    models: &[app::DiscoveredModel],
    selected: &BTreeSet<String>,
) -> usize {
    models
        .iter()
        .filter(|model| selected.contains(&model.id))
        .count()
}

fn reasoning_level_label(level: app::ThinkingLevel) -> String {
    match level {
        app::ThinkingLevel::Off => t!("agent.reasoning.off").into_owned(),
        app::ThinkingLevel::Minimal => t!("agent.reasoning.minimal").into_owned(),
        app::ThinkingLevel::Low => t!("agent.reasoning.low").into_owned(),
        app::ThinkingLevel::Medium => t!("agent.reasoning.medium").into_owned(),
        app::ThinkingLevel::High => t!("agent.reasoning.high").into_owned(),
        app::ThinkingLevel::Xhigh => t!("agent.reasoning.xhigh").into_owned(),
        app::ThinkingLevel::Max => t!("agent.reasoning.max").into_owned(),
        _ => t!("agent.reasoning.other").into_owned(),
    }
}

fn reasoning_summary(efforts: &app::ReasoningEfforts) -> String {
    match efforts {
        app::ReasoningEfforts::Inherit => t!("models.text.reasoning_inherit").into_owned(),
        app::ReasoningEfforts::Disabled => t!("models.text.reasoning_disabled").into_owned(),
        app::ReasoningEfforts::Explicit(levels) => levels
            .keys()
            .copied()
            .map(reasoning_level_label)
            .collect::<Vec<_>>()
            .join(", "),
        _ => t!("models.text.reasoning_inherit").into_owned(),
    }
}

fn media_type_label(media_type: app::MediaType) -> String {
    match media_type {
        app::MediaType::Image => t!("models.media.type.image").into_owned(),
        app::MediaType::Video => t!("models.media.type.video").into_owned(),
        app::MediaType::Audio => t!("models.media.type.audio").into_owned(),
        _ => media_type.as_str().to_owned(),
    }
}

fn localized_key(key: &str) -> Option<String> {
    let translated = crate::i18n::localize_key(key);
    (!translated.is_empty() && translated != key && !translated.contains("translation missing"))
        .then_some(translated)
}

fn rule_label(rule: &serde_json::Value, field: &str) -> String {
    if let Some(label) = rule
        .get("titleKey")
        .and_then(serde_json::Value::as_str)
        .and_then(localized_key)
    {
        return label;
    }
    if let Some(label) = localized_key(&format!("models.media.rule.{field}")) {
        return label;
    }
    if let Some(label) = rule.get("label").and_then(serde_json::Value::as_str) {
        return label.to_owned();
    }
    field.to_owned()
}

fn rule_option_label(field: &str, option: &serde_json::Value) -> String {
    let value = option
        .get("value")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    localized_key(&format!("models.media.rule_option.{field}.{value}")).unwrap_or_else(|| {
        option
            .get("label")
            .and_then(serde_json::Value::as_str)
            .unwrap_or(value)
            .to_owned()
    })
}

fn missing_field_label(descriptor: &app::ProviderDescriptor, field: &str) -> String {
    if field.eq_ignore_ascii_case("apiKey") || field.eq_ignore_ascii_case("api_key") {
        return t!("models.text.api_key").into_owned();
    }
    if let Some(rule) = descriptor
        .rules
        .iter()
        .find(|rule| rule_field_name(rule).is_some_and(|name| name.eq_ignore_ascii_case(field)))
    {
        return rule_label(rule, rule_field_name(rule).unwrap_or(field));
    }
    field.to_owned()
}

fn missing_fields_label(descriptor: &app::ProviderDescriptor, fields: &[String]) -> String {
    fields
        .iter()
        .map(|field| missing_field_label(descriptor, field))
        .collect::<Vec<_>>()
        .join(", ")
}

fn rule_field_name(rule: &serde_json::Value) -> Option<&str> {
    rule.get("field").and_then(serde_json::Value::as_str)
}

fn rule_rule_type(rule: &serde_json::Value) -> Option<&str> {
    rule.get("type").and_then(serde_json::Value::as_str)
}

fn rule_required(rule: &serde_json::Value) -> bool {
    rule.get("required")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false)
}

fn rule_number_text(value: f64) -> String {
    if value.fract() == 0.0 {
        format::integer(value as i64)
    } else {
        value.to_string()
    }
}

fn short_digest(digest: &str) -> String {
    digest.chars().take(12).collect()
}

fn selected_discovered_toggle(selected: &mut BTreeSet<String>, id: &str) -> bool {
    if selected.remove(id) {
        false
    } else {
        selected.insert(id.to_owned());
        true
    }
}

fn table_label_cell(id: impl Into<SharedString>, text: impl Into<SharedString>) -> Stateful<Div> {
    let text = text.into();
    let tooltip = text.clone();
    div()
        .id(ElementId::Name(id.into()))
        .min_w_0()
        .truncate()
        .tooltip(move |window, cx| {
            gpui_kit::component::tooltip::Tooltip::new(tooltip.clone()).build(window, cx)
        })
        .child(text)
}

fn media_status_tooltip(
    descriptor: &app::ProviderDescriptor,
    missing_fields: &[String],
    source: &app::MediaProviderSource,
) -> Option<String> {
    let missing = (!missing_fields.is_empty()).then(|| {
        t!(
            "models.media.missing_fields",
            fields = missing_fields_label(descriptor, missing_fields)
        )
        .into_owned()
    });
    let reason = source_reason(source).map(|reason| crate::i18n::localize_error(reason).message);
    match (missing, reason) {
        (Some(missing), Some(reason)) => Some(format!("{missing}\n{reason}")),
        (Some(message), None) | (None, Some(message)) => Some(message),
        (None, None) => None,
    }
}

fn balance_value_text(balance: &app::ProviderBalance) -> String {
    t!(
        "models.media.balance_value",
        amount = format::cost(balance.balance, "", false),
        unit = balance.unit.clone()
    )
    .into_owned()
}

fn balance_detail_item(
    balance: Option<&app::ProviderBalance>,
    stale: bool,
    cx: &App,
) -> Option<Div> {
    let balance = balance?;
    let mut value = v_flex().min_w_0().gap_0p5();
    value = value.child(detail_text_value(
        balance_value_text(balance),
        TypographyRole::Metadata,
        false,
        cx,
    ));
    if stale {
        value = value.child(caption(t!("models.media.balance_stale"), cx));
    }
    Some(detail_item(t!("models.media.balance"), value, cx))
}

fn default_text_model<'a>(
    providers: impl IntoIterator<Item = &'a app::ProviderConfig>,
    preferred: Option<(&str, &str)>,
) -> Option<(&'a str, &'a str)> {
    let mut seen = BTreeSet::new();
    let mut first = None;
    for provider in providers {
        if !seen.insert(provider.id.as_str()) {
            continue;
        }
        for model in &provider.models {
            let choice = (provider.id.as_str(), model.id.as_str());
            if preferred == Some(choice) {
                return Some(choice);
            }
            if first.is_none() {
                first = Some(choice);
            }
        }
    }
    first
}

fn rule_number_bounds_hint(minimum: Option<f64>, maximum: Option<f64>) -> Option<String> {
    match (minimum, maximum) {
        (Some(minimum), Some(maximum)) => Some(
            t!(
                "models.media.number_range",
                minimum = rule_number_text(minimum),
                maximum = rule_number_text(maximum)
            )
            .into_owned(),
        ),
        (Some(minimum), None) => Some(
            t!(
                "models.media.number_min",
                minimum = rule_number_text(minimum)
            )
            .into_owned(),
        ),
        (None, Some(maximum)) => Some(
            t!(
                "models.media.number_max",
                maximum = rule_number_text(maximum)
            )
            .into_owned(),
        ),
        (None, None) => None,
    }
}

fn parse_cost_reminder_amount(text: &str) -> Result<f64, SharedString> {
    match text.trim().parse::<f64>() {
        Ok(amount) if amount.is_finite() && amount >= 0.0 => Ok(amount),
        _ => Err(crate::i18n::localize_code(
            "providers.invalid_cost_reminder",
            &serde_json::Map::new(),
        )
        .into()),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MediaAvailability {
    Ready,
    NeedsConfiguration,
    SourceDisabled,
    SchemaUnavailable,
    Unavailable,
}

fn media_availability(
    is_ready: bool,
    source_disabled: bool,
    missing_fields: bool,
) -> MediaAvailability {
    if source_disabled {
        MediaAvailability::SourceDisabled
    } else if is_ready {
        MediaAvailability::Ready
    } else if missing_fields {
        MediaAvailability::NeedsConfiguration
    } else {
        MediaAvailability::Unavailable
    }
}

fn model_availability(
    entry_state: MediaAvailability,
    media_type: Option<app::MediaType>,
) -> MediaAvailability {
    if entry_state == MediaAvailability::SourceDisabled {
        return MediaAvailability::SourceDisabled;
    }
    if media_type.is_none() {
        return MediaAvailability::SchemaUnavailable;
    }
    entry_state
}

fn availability_badge(state: MediaAvailability) -> (StatusTone, String) {
    match state {
        MediaAvailability::Ready => (
            StatusTone::Success,
            t!("models.media.status_ready").into_owned(),
        ),
        MediaAvailability::NeedsConfiguration => (
            StatusTone::Warning,
            t!("models.media.status_unconfigured").into_owned(),
        ),
        MediaAvailability::SourceDisabled => (
            StatusTone::Danger,
            t!("models.media.source_disabled").into_owned(),
        ),
        MediaAvailability::SchemaUnavailable => (
            StatusTone::Warning,
            t!("models.media.schema_unavailable").into_owned(),
        ),
        MediaAvailability::Unavailable => (
            StatusTone::Neutral,
            t!("models.media.not_callable").into_owned(),
        ),
    }
}

fn source_badge(source: &app::MediaProviderSource) -> (StatusTone, String) {
    if let app::MediaProviderSource::Unavailable { reason } = source {
        if reason.code().as_str() == "providers.source_disabled" {
            (
                StatusTone::Danger,
                t!("models.media.source_disabled").into_owned(),
            )
        } else {
            (
                StatusTone::Warning,
                t!("models.media.not_callable").into_owned(),
            )
        }
    } else if let app::MediaProviderSource::Plugin { name, version, .. } = source {
        (
            StatusTone::Info,
            t!(
                "models.media.source_plugin",
                name = name.clone(),
                version = version.to_string()
            )
            .into_owned(),
        )
    } else if let app::MediaProviderSource::Template { digest } = source {
        (
            StatusTone::Neutral,
            t!(
                "models.media.source_template",
                digest = short_digest(digest)
            )
            .into_owned(),
        )
    } else if let app::MediaProviderSource::Builtin = source {
        (
            StatusTone::Neutral,
            t!("models.media.source_builtin").into_owned(),
        )
    } else {
        (
            StatusTone::Neutral,
            t!("models.media.not_callable").into_owned(),
        )
    }
}

fn source_reason(source: &app::MediaProviderSource) -> Option<&app::AppError> {
    if let app::MediaProviderSource::Unavailable { reason } = source {
        Some(reason)
    } else {
        None
    }
}

fn source_disabled(source: &app::MediaProviderSource) -> bool {
    matches!(
        source,
        app::MediaProviderSource::Unavailable { reason }
            if reason.code().as_str() == "providers.source_disabled"
    )
}

fn source_plugin_id(source: &app::MediaProviderSource) -> Option<&str> {
    match source {
        app::MediaProviderSource::Plugin { plugin, .. } => Some(plugin.as_str()),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AddProviderBody {
    Loading,
    Error,
    Empty,
    Choices,
}

fn add_provider_body(loading: bool, has_error: bool, choice_count: usize) -> AddProviderBody {
    if loading {
        AddProviderBody::Loading
    } else if has_error {
        AddProviderBody::Error
    } else if choice_count == 0 {
        AddProviderBody::Empty
    } else {
        AddProviderBody::Choices
    }
}

fn add_provider_choice_status(configured: bool) -> Option<(StatusTone, String)> {
    configured.then(|| {
        (
            StatusTone::Neutral,
            t!("models.media.add_provider_added").into_owned(),
        )
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum RuleNumberError {
    Required,
    NotANumber,
    BelowMinimum(f64),
    AboveMaximum(f64),
    OutsideRange(f64, f64),
}

fn parse_rule_number(
    text: &str,
    required: bool,
    minimum: Option<f64>,
    maximum: Option<f64>,
) -> Result<Option<f64>, RuleNumberError> {
    let text = text.trim();
    if text.is_empty() {
        return if required {
            Err(RuleNumberError::Required)
        } else {
            Ok(None)
        };
    }
    let Ok(value) = text.parse::<f64>() else {
        return Err(RuleNumberError::NotANumber);
    };
    if !value.is_finite() {
        return Err(RuleNumberError::NotANumber);
    }
    match (minimum, maximum) {
        (Some(minimum), Some(maximum)) => {
            if (minimum..=maximum).contains(&value) {
                Ok(Some(value))
            } else {
                Err(RuleNumberError::OutsideRange(minimum, maximum))
            }
        }
        (Some(minimum), None) if value < minimum => Err(RuleNumberError::BelowMinimum(minimum)),
        (None, Some(maximum)) if value > maximum => Err(RuleNumberError::AboveMaximum(maximum)),
        _ => Ok(Some(value)),
    }
}

fn rule_number_error_message(error: RuleNumberError) -> String {
    match error {
        RuleNumberError::Required => t!("models.media.field_required").into_owned(),
        RuleNumberError::NotANumber => t!("models.media.number_invalid").into_owned(),
        RuleNumberError::BelowMinimum(minimum) => t!(
            "models.media.number_min",
            minimum = rule_number_text(minimum)
        )
        .into_owned(),
        RuleNumberError::AboveMaximum(maximum) => t!(
            "models.media.number_max",
            maximum = rule_number_text(maximum)
        )
        .into_owned(),
        RuleNumberError::OutsideRange(minimum, maximum) => t!(
            "models.media.number_range",
            minimum = rule_number_text(minimum),
            maximum = rule_number_text(maximum)
        )
        .into_owned(),
    }
}

fn token_label(value: Option<u64>) -> String {
    value
        .map(format::tokens)
        .unwrap_or_else(|| MISSING_VALUE.to_owned())
}

fn token_input_value(value: Option<u64>) -> String {
    value.map(|value| value.to_string()).unwrap_or_default()
}

fn detail_text_value(
    value: impl Into<SharedString>,
    role: TypographyRole,
    muted: bool,
    cx: &App,
) -> Div {
    let theme = cx.global::<AppTheme>();
    let value: SharedString = value.into();
    typography(div().w_full().min_w_0().whitespace_normal(), role, theme.style.default_size, cx)
        .text_color(if muted {
            theme.colors.text.muted
        } else {
            theme.colors.text.primary
        })
        .child(value)
}

fn detail_item(label: impl Into<SharedString>, value: impl IntoElement, cx: &App) -> Div {
    let gap = cx.global::<AppTheme>().style.space.control_gap;
    v_flex()
        .min_w_0()
        .gap(gap)
        .child(caption(label, cx))
        .child(value)
}

fn detail_grid(theme: &AppTheme, mut items: Vec<Div>) -> Div {
    if items.len() % 2 == 1
        && let Some(last) = items.pop()
    {
        items.push(last.col_span(2));
    }
    div()
        .w_full()
        .min_w_0()
        .grid()
        .grid_cols(2)
        .gap(theme.style.space.section_gap)
        .children(items)
}

fn truncate_sha256(hash: &str) -> String {
    const SHORT_HASH_LEN: usize = 12;
    if hash.chars().count() <= SHORT_HASH_LEN {
        hash.to_owned()
    } else {
        let prefix: String = hash.chars().take(SHORT_HASH_LEN).collect();
        format!("{prefix}\u{2026}")
    }
}

fn format_legacy_config_keys(keys: &[String]) -> String {
    if keys.is_empty() {
        t!("models.media.legacy_config_keys_none").into_owned()
    } else {
        keys.join(", ")
    }
}

type DetailTransition = Option<(Instant, RouteTransitionDirection)>;

fn detail_transition(show_detail: bool, cx: &App) -> DetailTransition {
    let direction = if show_detail {
        RouteTransitionDirection::Forward
    } else {
        RouteTransitionDirection::Backward
    };
    Some((cx.background_executor().now(), direction))
}

fn content_swap(
    element: AnyElement,
    transition: DetailTransition,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let Some((started, direction)) = transition else {
        return element;
    };
    let motion = cx.global::<AppTheme>().style.motion;
    let duration = if cx.reduce_motion() {
        motion.fast
    } else {
        motion.normal
    };
    if !window.is_window_active()
        || cx
            .background_executor()
            .now()
            .saturating_duration_since(started)
            >= duration
    {
        return element;
    }
    div()
        .overflow_hidden()
        .child(sample_content_transition(
            div().child(element),
            direction,
            started,
            window,
            cx,
        ))
        .into_any_element()
}

fn parse_optional_tokens(text: &str) -> Option<Option<u64>> {
    let text = text.trim();
    if text.is_empty() {
        return Some(None);
    }
    match text.parse::<u64>() {
        Ok(value) if value > 0 => Some(Some(value)),
        _ => None,
    }
}

struct DiscoveredModels {
    app_state: Entity<AppState>,
    models: Vec<app::DiscoveredModel>,
    selected: BTreeSet<String>,
    discovering: bool,
    fetched: bool,
    _task: Option<Task<()>>,
    task_id: Option<app::TaskId>,
    error: Option<app::AppError>,
    completion_generation: u64,
}

fn valid_api_key_header(key: &str) -> bool {
    key.bytes()
        .all(|byte| byte.is_ascii_graphic() || matches!(byte, b' ' | b'\t'))
}

#[derive(Clone, Debug)]
enum DiscoveredModelsEvent {
    AddSelected(Vec<app::DiscoveredModel>),
}

impl gpui_kit::EventEmitter<DiscoveredModelsEvent> for DiscoveredModels {}

impl DiscoveredModels {
    fn new(app_state: Entity<AppState>, _cx: &mut Context<Self>) -> Self {
        Self {
            app_state,
            models: Vec::new(),
            selected: BTreeSet::new(),
            discovering: false,
            fetched: false,
            _task: None,
            task_id: None,
            error: None,
            completion_generation: 0,
        }
    }

    fn start(&mut self, draft: app::TextProviderDraft, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        if let Some(previous) = self.task_id.take()
            && let Err(error) = handle.cancel(&previous)
        {
            logging::warn!(error.code = %error.code(), "model discovery cancel failed");
        }
        let task = match handle.discover_text_models(draft) {
            Ok(task) => task,
            Err(error) => {
                self.error = Some(error);
                self.discovering = false;
                cx.notify();
                return;
            }
        };
        self.models.clear();
        self.selected.clear();
        self.error = None;
        self.fetched = false;
        self.discovering = true;
        self.task_id = Some(task.id().clone());
        let spawned = cx.spawn(async move |this, cx| {
            let result = task.result().await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |models, cx| models.finish(result, cx));
            }
        });
        self._task = Some(spawned);
        cx.notify();
    }

    fn finish(
        &mut self,
        result: Result<Vec<app::DiscoveredModel>, app::AppError>,
        cx: &mut Context<Self>,
    ) {
        self.discovering = false;
        self.task_id = None;
        match result {
            Ok(models) => {
                self.fetched = true;
                self.selected = models.iter().map(|model| model.id.clone()).collect();
                if !models.is_empty() {
                    self.completion_generation = self.completion_generation.saturating_add(1);
                }
                self.models = models;
            }
            Err(error) if error.code().as_str() == "app.cancelled" => self.fetched = false,
            Err(error) => {
                self.fetched = true;
                self.error = Some(error);
            }
        }
        cx.notify();
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        if let Some(task_id) = self.task_id.take() {
            let handle = self.app_state.read(cx).handle().clone();
            if let Err(error) = handle.cancel(&task_id) {
                logging::warn!(error.code = %error.code(), "model discovery cancel failed");
            }
        }
        self._task = None;
        self.discovering = false;
        cx.notify();
    }

    fn selected_models(&self) -> Vec<app::DiscoveredModel> {
        self.models
            .iter()
            .filter(|model| self.selected.contains(&model.id))
            .cloned()
            .collect()
    }

    fn toggle_model(&mut self, id: &str, cx: &mut Context<Self>) {
        selected_discovered_toggle(&mut self.selected, id);
        cx.notify();
    }

    fn set_model_selected(&mut self, id: &str, selected: bool, cx: &mut Context<Self>) {
        if selected {
            self.selected.insert(id.to_owned());
        } else {
            self.selected.remove(id);
        }
        cx.notify();
    }
}

impl Render for DiscoveredModels {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.models.len();
        let selected_count = selected_discovered_count(&self.models, &self.selected);
        let mut view = v_flex().w_full().min_w_0().gap_3();
        if let Some(error) = self.error.as_ref() {
            let localized = crate::i18n::localize_error(error);
            let mut alert = InlineAlert::new("text-discovery-error", localized.message)
                .tone(StatusTone::Danger);
            if let Some(detail) = localized.external_quote {
                alert = alert.detail(detail);
            }
            view = view.child(alert);
        }
        if self.discovering {
            view = view.child(caption(t!("models.text.fetching"), cx));
        }
        if !self.discovering && count > 0 {
            let theme = cx.global::<AppTheme>().clone();
            view = view
                .child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(
                            typography(
                                div().truncate(),
                                TypographyRole::Caption,
                                theme.style.default_size,
                                cx,
                            )
                            .flex_1()
                            .min_w_0()
                            .text_color(theme.colors.text.secondary)
                            .child(localize_count("models.text.found_models", count)),
                        )
                        .child(
                            div().flex_shrink_0().child(
                                action_button("text-discovery-add", selected_count > 0, cx)
                                    .label(t!(
                                        "models.text.add_selected",
                                        count = selected_count
                                    ))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        cx.emit(DiscoveredModelsEvent::AddSelected(
                                            this.selected_models(),
                                        ));
                                    })),
                            ),
                        ),
                )
                .child(
                    uniform_list(
                        "text-discovered-models",
                        count,
                        cx.processor(|this, range: std::ops::Range<usize>, _window, cx| {
                            range
                                .filter_map(|index| {
                                    let model = this.models.get(index)?;
                                    let id = model.id.clone();
                                    let checked = this.selected.contains(&id);
                                    let label = model.label.clone();
                                    let label_tooltip = model.label.clone();
                                    let id_tooltip = model.id.clone();
                                    Some(
                                        Row::new(format!("text-discovered-row-{}", model.id))
                                            .multiline()
                                            .label(model.label.clone())
                                            .hide_label()
                                            .leading(
                                                div()
                                                    .id(ElementId::Name(
                                                        format!(
                                                            "text-discovered-check-wrap-{id}"
                                                        )
                                                        .into(),
                                                    ))
                                                    .on_click(|_, _, cx| {
                                                        cx.stop_propagation();
                                                    })
                                                    .child(
                                                        CheckboxField::new(
                                                            format!("text-discovered-{id}"),
                                                            checked,
                                                        )
                                                        .accessibility_label(model.label.clone())
                                                        .on_change(cx.listener({
                                                            let id = id.clone();
                                                            move |this, checked, _, cx| {
                                                                this.set_model_selected(
                                                                    &id, *checked, cx,
                                                                );
                                                            }
                                                        })),
                                                    ),
                                            )
                                            .child(
                                                v_flex()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .gap_0p5()
                                                    .child(
                                                        div()
                                                            .id(ElementId::Name(
                                                                format!(
                                                                    "text-discovered-label-{id}"
                                                                )
                                                                .into(),
                                                            ))
                                                            .w_full()
                                                            .min_w_0()
                                                            .tooltip(move |window, cx| {
                                                                gpui_kit::component::tooltip::Tooltip::new(
                                                                    label_tooltip.clone(),
                                                                )
                                                                .build(window, cx)
                                                            })
                                                            .child(
                                                                typography(
                                                                    div()
                                                                        .w_full()
                                                                        .min_w_0()
                                                                        .truncate(),
                                                                    TypographyRole::Control,
                                                                    cx.global::<AppTheme>().style.default_size,
                                                                    cx,
                                                                )
                                                                .text_color(cx.global::<AppTheme>().colors.text.primary)
                                                                .child(label),
                                                            ),
                                                    )
                                                    .child(
                                                        div()
                                                            .id(ElementId::Name(
                                                                format!(
                                                                    "text-discovered-id-{id}"
                                                                )
                                                                .into(),
                                                            ))
                                                            .w_full()
                                                            .min_w_0()
                                                            .tooltip(move |window, cx| {
                                                                gpui_kit::component::tooltip::Tooltip::new(
                                                                    id_tooltip.clone(),
                                                                )
                                                                .build(window, cx)
                                                            })
                                                            .child(
                                                                typography(
                                                                    div()
                                                                        .w_full()
                                                                        .min_w_0()
                                                                        .truncate(),
                                                                    TypographyRole::Caption,
                                                                    cx.global::<AppTheme>().style.default_size,
                                                                    cx,
                                                                )
                                                                .text_color(cx.global::<AppTheme>().colors.text.muted)
                                                                .child(model.id.clone()),
                                                            ),
                                                    ),
                                            )
                                            .on_click(cx.listener({
                                                let id = id.clone();
                                                move |this, _, _, cx| {
                                                    this.toggle_model(&id, cx);
                                                }
                                            }))
                                            .into_any_element(),
                                    )
                                })
                                .collect()
                        }),
                    )
                    .h(px(220.0)),
                );
        }
        if !self.discovering && count == 0 && self.error.is_none() && self.fetched {
            view = view.child(
                EmptyState::new(
                    "text-discovery-empty",
                    Icon::new(concept(Concept::Model)),
                    t!("models.text.discovery_empty"),
                )
                .variant(EmptyStateVariant::Compact),
            );
        }
        view
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ProviderField {
    Id,
    Label,
    Url,
    Headers,
    Key,
}

struct ProviderEditor {
    app_state: Entity<AppState>,
    revision: app::SettingsRevision,
    original: Option<app::ProviderConfig>,
    has_api_key: bool,
    provider_id: Entity<InputState>,
    label: Entity<InputState>,
    url: Entity<InputState>,
    key: Entity<InputState>,
    headers: Entity<TextareaState>,
    protocol: app::Protocol,
    discovered: Entity<DiscoveredModels>,
    body_scroll: ScrollHandle,
    scrolled_discovery_generation: u64,
    error: Option<SharedString>,
    id_error: Option<SharedString>,
    label_error: Option<SharedString>,
    url_error: Option<SharedString>,
    headers_error: Option<SharedString>,
    key_error: Option<SharedString>,
    key_rejection_generation: u64,
    submitting: bool,
    dismissed: bool,
    window_handle: AnyWindowHandle,
    _subscription: Subscription,
    _discovery_observation: Subscription,
    _input_subscriptions: Vec<Subscription>,
}

#[derive(Clone, Debug)]
enum ProviderEditorEvent {
    Saved,
}

impl gpui_kit::EventEmitter<ProviderEditorEvent> for ProviderEditor {}

impl ProviderEditor {
    fn new(
        app_state: Entity<AppState>,
        revision: app::SettingsRevision,
        original: Option<app::ProviderConfig>,
        has_api_key: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let provider_id = cx.new(|cx| InputState::new(window, cx));
        let label = cx.new(|cx| InputState::new(window, cx));
        let url = cx.new(|cx| InputState::new(window, cx));
        let key = cx.new(|cx| InputState::new(window, cx).masked(true));
        let headers = cx.new(|cx| TextareaState::new(window, cx));
        let protocol = original
            .as_ref()
            .map(|config| config.protocol)
            .unwrap_or(app::Protocol::OpenAiCompletions);
        if let Some(config) = original.as_ref() {
            provider_id.update(cx, |input, cx| {
                input.set_value(config.id.clone(), window, cx);
            });
            label.update(cx, |input, cx| {
                input.set_value(config.label.clone(), window, cx);
            });
            url.update(cx, |input, cx| {
                input.set_value(config.api_url.to_string(), window, cx);
            });
            headers.update(cx, |input, cx| {
                input.set_value(headers_text(&config.headers), window, cx);
            });
        } else {
            url.update(cx, |input, cx| {
                input.set_value("https://", window, cx);
            });
        }
        let discovered = cx.new(|cx| DiscoveredModels::new(app_state.clone(), cx));
        let subscription = cx.subscribe(&discovered, |editor, _, event, cx| match event {
            DiscoveredModelsEvent::AddSelected(models) => editor.add_discovered(models.clone(), cx),
        });
        let discovery_observation = cx.observe(&discovered, |editor, discovered, cx| {
            let generation = discovered.read(cx).completion_generation;
            if generation > editor.scrolled_discovery_generation {
                editor.scrolled_discovery_generation = generation;
                editor.body_scroll.scroll_to_bottom();
            }
            cx.notify();
        });
        let input_subscriptions = vec![
            cx.subscribe(&provider_id, |editor, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change)
                    && (editor.id_error.is_some() || editor.error.is_some())
                {
                    editor.id_error = None;
                    editor.error = None;
                    cx.notify();
                }
            }),
            cx.subscribe(&label, |editor, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change)
                    && (editor.label_error.is_some() || editor.error.is_some())
                {
                    editor.label_error = None;
                    editor.error = None;
                    cx.notify();
                }
            }),
            cx.subscribe(&url, |editor, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change)
                    && (editor.url_error.is_some() || editor.error.is_some())
                {
                    editor.url_error = None;
                    editor.error = None;
                    cx.notify();
                }
            }),
            cx.subscribe(&headers, |editor, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change)
                    && (editor.headers_error.is_some() || editor.error.is_some())
                {
                    editor.headers_error = None;
                    editor.error = None;
                    cx.notify();
                }
            }),
            cx.subscribe(&key, |editor, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change)
                    && (editor.key_error.is_some() || editor.error.is_some())
                {
                    editor.key_error = None;
                    editor.error = None;
                    cx.notify();
                }
            }),
        ];
        Self {
            app_state,
            revision,
            original,
            has_api_key,
            provider_id,
            label,
            url,
            key,
            headers,
            protocol,
            discovered,
            body_scroll: ScrollHandle::new(),
            scrolled_discovery_generation: 0,
            error: None,
            id_error: None,
            label_error: None,
            url_error: None,
            headers_error: None,
            key_error: None,
            key_rejection_generation: 0,
            submitting: false,
            dismissed: false,
            window_handle: window.window_handle(),
            _subscription: subscription,
            _discovery_observation: discovery_observation,
            _input_subscriptions: input_subscriptions,
        }
    }

    fn form_config(&mut self, cx: &App) -> Result<app::ProviderConfig, ProviderField> {
        self.error = None;
        self.id_error = None;
        self.label_error = None;
        self.url_error = None;
        self.headers_error = None;
        let id = self.provider_id.read(cx).value().trim().to_owned();
        let label = self.label.read(cx).value().trim().to_owned();
        let mut first_invalid = None;
        if id.is_empty() {
            self.id_error = Some(t!("models.media.field_required").into_owned().into());
            first_invalid = Some(ProviderField::Id);
        }
        if label.is_empty() {
            self.label_error = Some(t!("models.media.field_required").into_owned().into());
            first_invalid.get_or_insert(ProviderField::Label);
        }
        let api_url = match self.url.read(cx).value().trim().parse::<url::Url>() {
            Ok(api_url) => Some(api_url),
            Err(_) => {
                self.url_error = Some(
                    crate::i18n::localize_code("providers.invalid_config", &serde_json::Map::new())
                        .into(),
                );
                first_invalid.get_or_insert(ProviderField::Url);
                None
            }
        };
        let headers = match parse_request_headers(&self.headers.read(cx).value()) {
            Ok(headers) => Some(headers),
            Err(problem) => {
                self.headers_error = Some(header_problem_message(problem).into());
                first_invalid.get_or_insert(ProviderField::Headers);
                None
            }
        };
        if let Some(field) = first_invalid {
            return Err(field);
        }
        let (api_url, headers) = match (api_url, headers) {
            (Some(api_url), Some(headers)) => (api_url, headers),
            _ => return Err(ProviderField::Url),
        };
        let mut config = self.original.clone().unwrap_or_else(|| {
            app::ProviderConfig::new(id.clone(), api_url.clone(), self.protocol)
        });
        config.id = id;
        config.label = label;
        config.api_url = api_url;
        config.protocol = self.protocol;
        config.headers = headers;
        Ok(config)
    }

    fn focus_field(&self, field: ProviderField, window: &mut Window, cx: &mut App) {
        let handle = match field {
            ProviderField::Id => self.provider_id.read(cx).focus_handle(cx),
            ProviderField::Label => self.label.read(cx).focus_handle(cx),
            ProviderField::Url => self.url.read(cx).focus_handle(cx),
            ProviderField::Headers => self.headers.read(cx).focus_handle(cx),
            ProviderField::Key => self.key.read(cx).focus_handle(cx),
        };
        window.focus(&handle, cx);
    }

    fn api_key(&self, cx: &App) -> Option<String> {
        let key = self.key.read(cx).value().to_string();
        if key.trim().is_empty() {
            None
        } else {
            Some(key)
        }
    }

    fn validate_key(&mut self, cx: &mut Context<Self>) -> bool {
        self.key_error = None;
        if let Some(key) = self.api_key(cx)
            && !valid_api_key_header(&key)
        {
            self.key_error = Some(t!("models.text.api_key_invalid").into_owned().into());
            self.key_rejection_generation = self.key_rejection_generation.saturating_add(1);
            cx.notify();
            return false;
        }
        true
    }

    fn discover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let config = match self.form_config(cx) {
            Ok(config) => config,
            Err(field) => {
                self.focus_field(field, window, cx);
                cx.notify();
                return;
            }
        };
        if !self.validate_key(cx) {
            self.focus_field(ProviderField::Key, window, cx);
            return;
        }
        let mut draft = app::TextProviderDraft::new(config);
        if let Some(key) = self.api_key(cx) {
            draft = draft.with_api_key(key);
        }
        self.discovered.update(cx, |discovered, cx| {
            discovered.start(draft, cx);
        });
    }

    fn add_discovered(&mut self, models: Vec<app::DiscoveredModel>, cx: &mut Context<Self>) {
        if models.is_empty() {
            return;
        }
        let mut config = match self.form_config(cx) {
            Ok(config) => config,
            Err(_) => {
                cx.notify();
                return;
            }
        };
        if !self.validate_key(cx) {
            return;
        }
        for model in models {
            if config.models.iter().all(|existing| existing.id != model.id) {
                config.models.push(
                    app::ModelConfig::new(model.id, model.label)
                        .with_output_limits(model.context_window, model.max_output_tokens),
                );
            }
        }
        self.apply(
            app::TextProviderChange::Upsert {
                config: config.clone(),
                api_key: self.api_key(cx),
            },
            Some(config),
            false,
            cx,
        );
    }

    fn apply(
        &mut self,
        change: app::TextProviderChange,
        persisted: Option<app::ProviderConfig>,
        close_on_success: bool,
        cx: &mut Context<Self>,
    ) {
        if self.submitting {
            return;
        }
        self.submitting = true;
        self.error = None;
        cx.notify();
        let key_provided = matches!(
            &change,
            app::TextProviderChange::Upsert {
                api_key: Some(key),
                ..
            } if !key.trim().is_empty()
        );
        let handle = self.app_state.read(cx).handle().clone();
        let revision = self.revision.clone();
        let window_handle = self.window_handle;
        cx.spawn(async move |this, cx| {
            let result = handle.apply_text_provider_settings(revision, change).await;
            let Some(this) = this.upgrade() else {
                if let Err(error) = result {
                    cx.update(|cx| ErrorCenter::report("settings.models", error, cx));
                }
                return;
            };
            if let Err(error) = cx.update_window(window_handle, move |_, window, cx| {
                this.update(cx, |editor, cx| {
                    editor.submitting = false;
                    match result {
                        Ok(settings) => {
                            editor.revision = settings.revision().clone();
                            if key_provided {
                                editor.has_api_key = true;
                            }
                            if let Some(config) = persisted {
                                editor.original = Some(config);
                            }
                            cx.emit(ProviderEditorEvent::Saved);
                            if close_on_success && !editor.dismissed {
                                window.close_dialog(cx);
                            }
                        }
                        Err(error) => {
                            editor.error = Some(crate::i18n::localize_error(&error).message.into());
                            editor.body_scroll.scroll_to_top_of_item(0);
                            ErrorCenter::report("settings.models", error, cx);
                        }
                    }
                    cx.notify();
                });
            }) {
                logging::warn!(reason = ?error, "text provider editor window unavailable");
            }
        })
        .detach();
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.submitting {
            return false;
        }
        let config = match self.form_config(cx) {
            Ok(config) => config,
            Err(field) => {
                self.focus_field(field, window, cx);
                cx.notify();
                return false;
            }
        };
        if !self.validate_key(cx) {
            self.focus_field(ProviderField::Key, window, cx);
            return false;
        }
        let api_key = self.api_key(cx);
        self.apply(
            app::TextProviderChange::Upsert {
                config: config.clone(),
                api_key,
            },
            Some(config),
            true,
            cx,
        );
        false
    }
}

fn headers_text(headers: &[(String, String)]) -> String {
    headers
        .iter()
        .map(|(name, value)| format!("{name}: {value}"))
        .collect::<Vec<_>>()
        .join("\n")
}

impl Render for ProviderEditor {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let editing = self.original.is_some();
        let theme = cx.global::<AppTheme>().clone();
        let discovering = self.discovered.read(cx).discovering;
        let failed = self.discovered.read(cx).error.is_some();
        let key_invalid = self.key_error.is_some();
        let fetch_state = if discovering {
            ActionState::Running { progress: None }
        } else if failed {
            ActionState::Failed
        } else {
            ActionState::Idle
        };
        let mut protocol = SegmentedControl::new("text-protocol", self.protocol);
        for (option, label) in [
            (
                app::Protocol::OpenAiCompletions,
                t!("models.text.protocol.openai_completions"),
            ),
            (
                app::Protocol::OpenAiResponses,
                t!("models.text.protocol.openai_responses"),
            ),
            (
                app::Protocol::AnthropicMessages,
                t!("models.text.protocol.anthropic_messages"),
            ),
        ] {
            protocol = protocol.item(SegmentedItem::text(option, label));
        }
        let fetch = MultiStateButton::new("text-provider-fetch", fetch_state)
            .label(ActionState::Idle, t!("models.text.fetch_models"))
            .label(
                ActionState::Running { progress: None },
                t!("models.text.stop_fetch"),
            )
            .label(ActionState::Failed, t!("models.text.retry_fetch"))
            .on_click(cx.listener(|this, _, window, cx| {
                if this.discovered.read(cx).discovering {
                    this.discovered
                        .update(cx, |discovered, cx| discovered.stop(cx));
                } else {
                    this.discover(window, cx);
                }
            }));
        let models = v_flex()
            .w_full()
            .min_w_0()
            .gap_1()
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        typography(
                            div(),
                            TypographyRole::FieldLabel,
                            theme.style.default_size,
                            cx,
                        )
                        .text_color(theme.colors.text.primary)
                        .child(t!("models.text.models_field")),
                    )
                    .child(div().flex_shrink_0().child(fetch)),
            )
            .child(
                caption(t!("models.text.models_field_hint"), cx)
                    .text_color(theme.colors.text.secondary),
            )
            .child(self.discovered.clone());
        let provider_id_field = {
            let mut field =
                Field::new(t!("models.text.provider_id")).error(self.id_error.clone());
            if !editing {
                field = field.required();
            }
            field.child(
                InputField::new(&self.provider_id)
                    .read_only(editing)
                    .invalid(self.id_error.is_some())
                    .aria_label(t!("models.text.provider_id").into_owned()),
            )
        };
        v_flex()
            .relative()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.field_gap)
            .when_some(self.error.clone(), |view, error| {
                view.child(
                    InlineAlert::new("text-provider-error", error).tone(StatusTone::Danger),
                )
            })
            .child(provider_id_field)
            .child(
                Field::new(t!("models.text.label"))
                    .required()
                    .error(self.label_error.clone())
                    .child(
                        InputField::new(&self.label)
                            .invalid(self.label_error.is_some())
                            .aria_label(t!("models.text.label").into_owned()),
                    ),
            )
            .child(
                Field::new(t!("models.text.protocol")).child(protocol.on_change(cx.listener(
                    |this, protocol, _, cx| {
                        this.protocol = *protocol;
                        cx.notify();
                    },
                ))),
            )
            .child(
                Field::new(t!("models.text.base_url"))
                    .required()
                    .error(self.url_error.clone())
                    .child(
                        InputField::new(&self.url)
                            .invalid(self.url_error.is_some())
                            .aria_label(t!("models.text.base_url").into_owned()),
                    ),
            )
            .child({
                let key_hint = if editing && self.has_api_key {
                    t!("models.text.api_key_keep")
                } else {
                    t!("models.text.api_key_new_hint")
                };
                Field::new(t!("models.text.api_key"))
                    .id("text-provider-key-field")
                    .rejection_generation(self.key_rejection_generation)
                    .description(key_hint)
                    .error(self.key_error.clone())
                    .child(
                        InputField::new(&self.key)
                            .invalid(key_invalid)
                            .mask_toggle()
                            .aria_label(t!("models.text.api_key").into_owned()),
                    )
            })
            .child(
                Field::new(t!("models.text.headers"))
                    .description(t!("models.text.headers_hint"))
                    .error(self.headers_error.clone())
                    .child(
                        TextareaField::new(&self.headers)
                            .invalid(self.headers_error.is_some())
                            .h(px(80.0))
                            .aria_label(t!("models.text.headers").into_owned()),
                    ),
            )
            .child(models)
            .when(self.submitting, |view| {
                view.child(caption(t!("settings.editor.saving"), cx))
            })
            .child(
                Scrollbar::vertical(&self.body_scroll)
                    .id("text-provider-editor-scrollbar")
                    .mode(ScrollbarMode::Always),
            )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReasoningMode {
    Inherit,
    Disabled,
    Custom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ModelField {
    ModelId,
    Label,
    ContextWindow,
    MaxOutput,
    Reasoning,
}

struct ModelEditor {
    app_state: Entity<AppState>,
    revision: app::SettingsRevision,
    provider: String,
    config: app::ProviderConfig,
    original: Option<app::ModelConfig>,
    model_id: Entity<InputState>,
    label: Entity<InputState>,
    context_window: Entity<InputState>,
    max_output: Entity<InputState>,
    mode: ReasoningMode,
    levels: BTreeSet<app::ThinkingLevel>,
    wires: Vec<(app::ThinkingLevel, Entity<InputState>)>,
    body_scroll: ScrollHandle,
    error: Option<SharedString>,
    model_id_error: Option<SharedString>,
    label_error: Option<SharedString>,
    context_window_error: Option<SharedString>,
    max_output_error: Option<SharedString>,
    submitting: bool,
    dismissed: bool,
    window_handle: AnyWindowHandle,
    _input_subscriptions: Vec<Subscription>,
}

#[derive(Clone, Debug)]
enum ModelEditorEvent {
    Saved,
}

impl gpui_kit::EventEmitter<ModelEditorEvent> for ModelEditor {}

impl ModelEditor {
    fn new(
        app_state: Entity<AppState>,
        revision: app::SettingsRevision,
        config: app::ProviderConfig,
        original: Option<app::ModelConfig>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let model_id = cx.new(|cx| InputState::new(window, cx));
        let label = cx.new(|cx| InputState::new(window, cx));
        let context_window = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("models.text.inherit").into_owned())
        });
        let max_output = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("models.text.inherit").into_owned())
        });
        if let Some(model) = original.as_ref() {
            model_id.update(cx, |input, cx| {
                input.set_value(model.id.clone(), window, cx);
            });
            label.update(cx, |input, cx| {
                input.set_value(model.label.clone(), window, cx);
            });
            context_window.update(cx, |input, cx| {
                input.set_value(token_input_value(model.context_window), window, cx);
            });
            max_output.update(cx, |input, cx| {
                input.set_value(token_input_value(model.max_output_tokens), window, cx);
            });
        }
        let (mode, levels) = match original.as_ref().map(|model| &model.reasoning_efforts) {
            Some(app::ReasoningEfforts::Inherit) | None => {
                (ReasoningMode::Inherit, BTreeSet::new())
            }
            Some(app::ReasoningEfforts::Disabled) => (ReasoningMode::Disabled, BTreeSet::new()),
            Some(app::ReasoningEfforts::Explicit(levels)) => (
                ReasoningMode::Custom,
                levels.keys().copied().collect::<BTreeSet<_>>(),
            ),
            Some(_) => (ReasoningMode::Inherit, BTreeSet::new()),
        };
        let mut wires = Vec::new();
        for level in app::ThinkingLevel::ALL {
            let initial = match original.as_ref().map(|model| &model.reasoning_efforts) {
                Some(app::ReasoningEfforts::Explicit(levels)) => levels
                    .get(&level)
                    .and_then(|wire| wire.clone())
                    .unwrap_or_default(),
                _ => String::new(),
            };
            let input = cx.new(|cx| InputState::new(window, cx));
            if !initial.is_empty() {
                input.update(cx, |input, cx| {
                    input.set_value(initial.clone(), window, cx);
                });
            }
            wires.push((level, input));
        }
        let mut input_subscriptions = Vec::new();
        for input in [&model_id, &label, &context_window, &max_output]
            .into_iter()
            .chain(wires.iter().map(|(_, input)| input))
        {
            input_subscriptions.push(cx.subscribe(
                input,
                |editor: &mut Self, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) && editor.has_errors() {
                        editor.clear_errors();
                        cx.notify();
                    }
                },
            ));
        }
        Self {
            app_state,
            revision,
            provider: config.id.clone(),
            config,
            original,
            model_id,
            label,
            context_window,
            max_output,
            mode,
            levels,
            wires,
            body_scroll: ScrollHandle::new(),
            error: None,
            model_id_error: None,
            label_error: None,
            context_window_error: None,
            max_output_error: None,
            submitting: false,
            dismissed: false,
            window_handle: window.window_handle(),
            _input_subscriptions: input_subscriptions,
        }
    }

    fn has_errors(&self) -> bool {
        self.error.is_some()
            || self.model_id_error.is_some()
            || self.label_error.is_some()
            || self.context_window_error.is_some()
            || self.max_output_error.is_some()
    }

    fn clear_errors(&mut self) {
        self.error = None;
        self.model_id_error = None;
        self.label_error = None;
        self.context_window_error = None;
        self.max_output_error = None;
    }

    fn reasoning_efforts(&mut self, cx: &App) -> Result<app::ReasoningEfforts, ModelField> {
        match self.mode {
            ReasoningMode::Inherit => Ok(app::ReasoningEfforts::Inherit),
            ReasoningMode::Disabled => Ok(app::ReasoningEfforts::Disabled),
            ReasoningMode::Custom => {
                let mut invalid = self.levels.is_empty()
                    || self
                        .levels
                        .iter()
                        .all(|level| *level == app::ThinkingLevel::Off);
                let mut explicit: BTreeMap<app::ThinkingLevel, Option<String>> = BTreeMap::new();
                if !invalid {
                    for (level, input) in &self.wires {
                        if !self.levels.contains(level) {
                            continue;
                        }
                        let wire = input.read(cx).value().trim().to_owned();
                        if *level != app::ThinkingLevel::Off && wire.is_empty() {
                            invalid = true;
                            break;
                        }
                        explicit.insert(*level, if wire.is_empty() { None } else { Some(wire) });
                    }
                }
                if invalid {
                    self.error = Some(t!("models.text.err_reasoning").into_owned().into());
                    return Err(ModelField::Reasoning);
                }
                Ok(app::ReasoningEfforts::explicit(explicit))
            }
        }
    }

    fn build_model(&mut self, cx: &App) -> Result<app::ModelConfig, ModelField> {
        self.clear_errors();
        let id = match self.original.as_ref() {
            Some(model) => model.id.clone(),
            None => self.model_id.read(cx).value().trim().to_owned(),
        };
        let label = self.label.read(cx).value().trim().to_owned();
        let required: SharedString = t!("models.media.field_required").into_owned().into();
        if self.original.is_none() && id.is_empty() {
            self.model_id_error = Some(required.clone());
        }
        if label.is_empty() {
            self.label_error = Some(required);
        }
        if let Some(field) = if self.model_id_error.is_some() {
            Some(ModelField::ModelId)
        } else {
            self.label_error.is_some().then_some(ModelField::Label)
        } {
            return Err(field);
        }
        if self.original.is_none() && self.config.models.iter().any(|existing| existing.id == id) {
            self.model_id_error = Some(t!("models.text.err_model_dup").into_owned().into());
            return Err(ModelField::ModelId);
        }
        let context_window = parse_optional_tokens(&self.context_window.read(cx).value());
        let max_output_tokens = parse_optional_tokens(&self.max_output.read(cx).value());
        if context_window.is_none() || max_output_tokens.is_none() {
            let token_error: SharedString = t!("models.text.err_tokens").into_owned().into();
            if context_window.is_none() {
                self.context_window_error = Some(token_error.clone());
            }
            if max_output_tokens.is_none() {
                self.max_output_error = Some(token_error);
            }
            return Err(if context_window.is_none() {
                ModelField::ContextWindow
            } else {
                ModelField::MaxOutput
            });
        }
        let (context_window, max_output_tokens) = match (context_window, max_output_tokens) {
            (Some(context_window), Some(max_output_tokens)) => (context_window, max_output_tokens),
            _ => return Err(ModelField::ContextWindow),
        };
        let reasoning_efforts = self.reasoning_efforts(cx)?;
        let mut model = self
            .original
            .clone()
            .unwrap_or_else(|| app::ModelConfig::new(id.clone(), label.clone()));
        model.label = label;
        model.context_window = context_window;
        model.max_output_tokens = max_output_tokens;
        model.reasoning_efforts = reasoning_efforts;
        Ok(model)
    }

    fn focus_validation(&self, field: ModelField, window: &mut Window, cx: &mut App) {
        if field == ModelField::Reasoning {
            let target = self
                .wires
                .iter()
                .find(|(level, input)| {
                    self.levels.contains(level)
                        && *level != app::ThinkingLevel::Off
                        && input.read(cx).value().trim().is_empty()
                })
                .map(|(_, input)| input.clone())
                .or_else(|| self.wires.first().map(|(_, input)| input.clone()));
            if let Some(input) = target {
                let handle = input.read(cx).focus_handle(cx);
                window.focus(&handle, cx);
            }
            return;
        }
        let input = match field {
            ModelField::ModelId => self.model_id.clone(),
            ModelField::Label => self.label.clone(),
            ModelField::ContextWindow => self.context_window.clone(),
            ModelField::MaxOutput => self.max_output.clone(),
            ModelField::Reasoning => return,
        };
        let handle = input.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.submitting {
            return false;
        }
        let model = match self.build_model(cx) {
            Ok(model) => model,
            Err(field) => {
                self.focus_validation(field, window, cx);
                if field == ModelField::Reasoning {
                    self.body_scroll.scroll_to_top_of_item(0);
                }
                cx.notify();
                return false;
            }
        };
        let change = match &self.original {
            Some(_) => app::TextProviderChange::UpdateModel {
                provider: self.provider.clone(),
                model,
            },
            None => {
                let mut config = self.config.clone();
                config.models.push(model);
                app::TextProviderChange::Upsert {
                    config,
                    api_key: None,
                }
            }
        };
        self.submitting = true;
        self.error = None;
        cx.notify();
        let handle = self.app_state.read(cx).handle().clone();
        let revision = self.revision.clone();
        let window_handle = self.window_handle;
        cx.spawn(async move |this, cx| {
            let result = handle.apply_text_provider_settings(revision, change).await;
            let Some(this) = this.upgrade() else {
                if let Err(error) = result {
                    cx.update(|cx| ErrorCenter::report("settings.models", error, cx));
                }
                return;
            };
            if let Err(error) = cx.update_window(window_handle, move |_, window, cx| {
                this.update(cx, |editor, cx| {
                    editor.submitting = false;
                    match result {
                        Ok(settings) => {
                            editor.revision = settings.revision().clone();
                            cx.emit(ModelEditorEvent::Saved);
                            if !editor.dismissed {
                                window.close_dialog(cx);
                            }
                        }
                        Err(error) => {
                            editor.error = Some(crate::i18n::localize_error(&error).message.into());
                            editor.body_scroll.scroll_to_top_of_item(0);
                            ErrorCenter::report("settings.models", error, cx);
                        }
                    }
                    cx.notify();
                });
            }) {
                logging::warn!(reason = ?error, "text model editor window unavailable");
            }
        })
        .detach();
        false
    }
}

impl Render for ModelEditor {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let editing = self.original.is_some();
        let theme = cx.global::<AppTheme>().clone();
        let toggles = [
            ReasoningMode::Inherit,
            ReasoningMode::Disabled,
            ReasoningMode::Custom,
        ]
        .into_iter()
        .map(|mode| {
            let label = match mode {
                ReasoningMode::Inherit => t!("models.text.reasoning_inherit"),
                ReasoningMode::Disabled => t!("models.text.reasoning_disabled"),
                ReasoningMode::Custom => t!("models.text.reasoning_custom"),
            };
            SegmentedItem::text(mode, label)
        });
        let mut reasoning = SegmentedControl::new("text-reasoning", self.mode);
        for item in toggles {
            reasoning = reasoning.item(item);
        }
        let reasoning = reasoning.on_change(cx.listener(|this, mode, _, cx| {
            this.mode = *mode;
            this.error = None;
            cx.notify();
        }));
        let mut reasoning_field = Field::new(t!("models.text.table.reasoning")).child(reasoning);
        if self.mode == ReasoningMode::Custom {
            reasoning_field = reasoning_field.child(v_flex().w_full().gap_2().children(
                self.wires.iter().map(|(level, input)| {
                    let level = *level;
                    let enabled = self.levels.contains(&level);
                    h_flex()
                        .gap(theme.style.space.control_gap)
                        .items_center()
                        .child(
                            CheckboxField::new(
                                format!("text-reasoning-level-{}", level.as_str()),
                                enabled,
                            )
                            .label(reasoning_level_label(level))
                            .on_change({
                                let editor = cx.entity().downgrade();
                                move |checked, _, cx| {
                                    if let Some(editor) = editor.upgrade() {
                                        editor.update(cx, |this, cx| {
                                            if *checked {
                                                this.levels.insert(level);
                                            } else {
                                                this.levels.remove(&level);
                                            }
                                            this.error = None;
                                            cx.notify();
                                        });
                                    }
                                }
                            }),
                        )
                        .child(
                            InputField::new(input)
                                .disabled(!enabled)
                                .flex_1()
                                .aria_label(t!("models.text.reasoning_wire").into_owned()),
                        )
                        .into_any_element()
                }),
            ));
        }
        let tokens = |input: &Entity<InputState>, label: String, invalid: bool| {
            NumberField::new(input)
                .invalid(invalid)
                .flex_1()
                .aria_label(label)
        };
        v_flex()
            .relative()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.field_gap)
            .when_some(self.error.clone(), |view, error| {
                view.child(InlineAlert::new("text-model-error", error).tone(StatusTone::Danger))
            })
            .child({
                let mut field =
                    Field::new(t!("models.text.model_id")).error(self.model_id_error.clone());
                if !editing {
                    field = field.required();
                }
                field.child(
                    InputField::new(&self.model_id)
                        .read_only(editing)
                        .invalid(self.model_id_error.is_some())
                        .aria_label(t!("models.text.model_id").into_owned()),
                )
            })
            .child(
                Field::new(t!("models.text.model_label"))
                    .required()
                    .error(self.label_error.clone())
                    .child(
                        InputField::new(&self.label)
                            .invalid(self.label_error.is_some())
                            .aria_label(t!("models.text.model_label").into_owned()),
                    ),
            )
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap(theme.style.space.field_detail_gap)
                    .child(
                        FieldRow::new()
                            .child(
                                Field::new(t!("models.text.table.context"))
                                    .error(self.context_window_error.clone())
                                    .child(tokens(
                                        &self.context_window,
                                        t!("models.text.table.context").into_owned(),
                                        self.context_window_error.is_some(),
                                    )),
                            )
                            .child(
                                Field::new(t!("models.text.table.max_output"))
                                    .error(self.max_output_error.clone())
                                    .child(tokens(
                                        &self.max_output,
                                        t!("models.text.table.max_output").into_owned(),
                                        self.max_output_error.is_some(),
                                    )),
                            ),
                    )
                    .child(caption(t!("models.text.token_limits_hint"), cx)),
            )
            .child(reasoning_field)
            .when(self.submitting, |view| {
                view.child(caption(t!("settings.editor.saving"), cx))
            })
            .child(
                Scrollbar::vertical(&self.body_scroll)
                    .id("text-model-editor-scrollbar")
                    .mode(ScrollbarMode::Always),
            )
    }
}

pub struct TextModelsPage {
    app_state: Entity<AppState>,
    settings: Option<app::TextProviderSettings>,
    selected_provider: Option<String>,
    selected_model: Option<String>,
    detail_transition: DetailTransition,
    notice: Option<String>,
    error: Option<app::AppError>,
    reload_generation: u64,
    _editor_subscription: Option<Subscription>,
    _settings_subscription: Subscription,
    _preferences_observation: Option<Subscription>,
}

impl TextModelsPage {
    pub fn new(app_state: Entity<AppState>, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings_subscription =
            cx.subscribe(&app_state, |page, _, event: &AppStateEvent, cx| {
                if matches!(
                    event,
                    AppStateEvent::SettingsChanged | AppStateEvent::SnapshotReplaced
                ) {
                    page.reload(cx);
                }
            });
        let preferences_observation = UiPreferences::global(cx)
            .map(|preferences| cx.observe(&preferences, |_, _, cx| cx.notify()));
        let mut page = Self {
            app_state,
            settings: None,
            selected_provider: None,
            selected_model: None,
            detail_transition: None,
            notice: None,
            error: None,
            reload_generation: 0,
            _editor_subscription: None,
            _settings_subscription: settings_subscription,
            _preferences_observation: preferences_observation,
        };
        page.reload(cx);
        page
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        self.reload_generation = self.reload_generation.wrapping_add(1);
        let generation = self.reload_generation;
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            let result = handle.text_provider_settings().await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |page, cx| {
                    if page.reload_generation != generation {
                        return;
                    }
                    match result {
                        Ok(settings) => {
                            page.settings = Some(settings);
                            page.error = None;
                        }
                        Err(error) => page.error = Some(error),
                    }
                    let had_detail = page.selected_model.is_some();
                    page.sync_selection();
                    if had_detail && page.selected_model.is_none() {
                        page.detail_transition = detail_transition(false, cx);
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn sync_selection(&mut self) {
        let Some(settings) = self.settings.as_ref() else {
            self.selected_provider = None;
            self.selected_model = None;
            return;
        };
        let provider_valid = self.selected_provider.as_deref().is_some_and(|selected| {
            settings
                .providers()
                .iter()
                .any(|entry| entry.config().id == selected)
        });
        if !provider_valid {
            self.selected_provider = settings
                .providers()
                .first()
                .map(|entry| entry.config().id.clone());
        }
        let model_valid = self
            .selected_provider
            .as_deref()
            .zip(self.selected_model.as_deref())
            .is_some_and(|(provider, selected)| {
                settings.providers().iter().any(|entry| {
                    entry.config().id == provider
                        && entry
                            .config()
                            .models
                            .iter()
                            .any(|model| model.id == selected)
                })
            });
        if !model_valid {
            self.selected_model = self
                .selected_provider
                .as_deref()
                .and_then(|provider| {
                    settings
                        .providers()
                        .iter()
                        .find(|entry| entry.config().id == provider)
                })
                .and_then(|entry| entry.config().models.first())
                .map(|model| model.id.clone());
        }
    }

    fn selected_entry(&self) -> Option<&app::TextProviderEntry> {
        let selected = self.selected_provider.as_deref()?;
        self.settings
            .as_ref()?
            .providers()
            .iter()
            .find(|entry| entry.config().id == selected)
    }

    fn selected_model_config(&self) -> Option<(&app::TextProviderEntry, &app::ModelConfig)> {
        let entry = self.selected_entry()?;
        let selected = self.selected_model.as_deref()?;
        let model = entry
            .config()
            .models
            .iter()
            .find(|model| model.id == selected)?;
        Some((entry, model))
    }

    fn open_provider_editor(
        &mut self,
        provider: Option<(app::ProviderConfig, bool)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(settings) = self.settings.as_ref() else {
            return;
        };
        let revision = settings.revision().clone();
        let (original, has_api_key) = match provider {
            Some((config, has_api_key)) => (Some(config), has_api_key),
            None => (None, false),
        };
        let editing = original
            .as_ref()
            .map(|config| (config.id.clone(), config.label.clone()));
        let editor = cx.new(|cx| {
            ProviderEditor::new(
                self.app_state.clone(),
                revision,
                original,
                has_api_key,
                window,
                cx,
            )
        });
        let body_scroll = editor.read(cx).body_scroll.clone();
        let page = cx.entity();
        self._editor_subscription = Some(cx.subscribe(
            &editor,
            |page, _, _: &ProviderEditorEvent, cx| {
                page.reload(cx);
                page.notice = Some(t!("models.text.saved").into_owned());
                cx.notify();
            },
        ));
        let title = match editing.as_ref() {
            Some(_) => t!("models.text.edit_provider_title").into_owned(),
            None => t!("models.text.add_provider_title").into_owned(),
        };
        window.open_app_dialog(cx, move |_, cx| {
            let submitting = editor.read(cx).submitting;
            let mut actions = DialogActions::new()
                .cancel(t!("shell.action.cancel"))
                .primary(t!("doc.action.save"))
                .primary_disabled(submitting);
            if let Some((provider_id, name)) = editing.clone() {
                let page = page.clone();
                let delete = action_button("text-provider-delete", !submitting, cx)
                    .outline()
                    .danger()
                    .label(t!("models.delete_provider.action"))
                    .on_click(move |_, window, cx| {
                        window.close_dialog(cx);
                        let page = page.clone();
                        let provider_id = provider_id.clone();
                        let name = name.clone();
                        window.defer(cx, move |window, cx| {
                            page.update(cx, |page, cx| {
                                page.delete_provider(provider_id, name, window, cx);
                            });
                        });
                    });
                actions = actions.leading(delete);
            }
            let confirm = editor.clone();
            let cancel = editor.clone();
            AppDialog::new("text-provider-editor")
                .variant(DialogVariant::Form)
                .size(DialogSize::Large)
                .body_scroll(body_scroll.clone())
                .title(title.clone())
                .child(editor.clone())
                .actions(actions)
                .on_confirm(move |_, window, cx| {
                    confirm.update(cx, |editor, cx| editor.submit(window, cx))
                })
                .on_cancel(move |_, _, cx| {
                    cancel.update(cx, |editor, _| editor.dismissed = true);
                })
        });
    }

    fn open_model_editor(
        &mut self,
        model: Option<app::ModelConfig>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self.selected_entry() else {
            return;
        };
        let Some(settings) = self.settings.as_ref() else {
            return;
        };
        let revision = settings.revision().clone();
        let config = entry.config().clone();
        let model_present = model.is_some();
        let editor = cx.new(|cx| {
            ModelEditor::new(self.app_state.clone(), revision, config, model, window, cx)
        });
        let body_scroll = editor.read(cx).body_scroll.clone();
        self._editor_subscription =
            Some(cx.subscribe(&editor, |page, _, _: &ModelEditorEvent, cx| {
                page.reload(cx);
                page.notice = Some(t!("models.text.saved").into_owned());
                cx.notify();
            }));
        let title = if model_present {
            t!("models.text.edit_model_title").into_owned()
        } else {
            t!("models.text.add_model_title").into_owned()
        };
        window.open_app_dialog(cx, move |_, cx| {
            let submitting = editor.read(cx).submitting;
            let confirm = editor.clone();
            let cancel = editor.clone();
            AppDialog::new("text-model-editor")
                .variant(DialogVariant::Form)
                .size(DialogSize::Medium)
                .body_scroll(body_scroll.clone())
                .title(title.clone())
                .child(editor.clone())
                .actions(
                    DialogActions::new()
                        .cancel(t!("shell.action.cancel"))
                        .primary(t!("doc.action.save"))
                        .primary_disabled(submitting),
                )
                .on_confirm(move |_, window, cx| {
                    confirm.update(cx, |editor, cx| editor.submit(window, cx))
                })
                .on_cancel(move |_, _, cx| {
                    cancel.update(cx, |editor, _| editor.dismissed = true);
                })
        });
    }

    pub(crate) fn snapshot_open_provider_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if self.settings.is_none() {
            return Err("text provider settings are not loaded".to_owned());
        }
        let provider = self
            .selected_entry()
            .map(|entry| (entry.config().clone(), entry.has_api_key()));
        self.open_provider_editor(provider, window, cx);
        Ok(())
    }

    pub(crate) fn snapshot_open_model_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let Some((_, model)) = self.selected_model_config() else {
            return Err("no text provider model is configured".to_owned());
        };
        let model = model.clone();
        self.open_model_editor(Some(model), window, cx);
        Ok(())
    }

    fn delete_provider(
        &mut self,
        provider: String,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings.is_none() {
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        let page = cx.entity();
        window.open_app_dialog(cx, move |_, _| {
            let handle = handle.clone();
            let page = page.clone();
            let provider = provider.clone();
            AppDialog::new("text-provider-delete")
                .variant(DialogVariant::Destructive)
                .size(DialogSize::Medium)
                .title(t!("models.delete_provider.title", name = name.clone()))
                .subtitle(t!("models.delete_provider.body"))
                .actions(
                    DialogActions::new()
                        .cancel(t!("shell.action.cancel"))
                        .primary(t!("models.delete_provider.action")),
                )
                .on_confirm(move |_, _, cx| {
                    let Some(revision) = page
                        .read(cx)
                        .settings
                        .as_ref()
                        .map(|settings| settings.revision().clone())
                    else {
                        return true;
                    };
                    let handle = handle.clone();
                    let page = page.clone();
                    let provider = provider.clone();
                    cx.spawn(async move |cx| {
                        let result = handle
                            .apply_text_provider_settings(
                                revision,
                                app::TextProviderChange::Remove { provider },
                            )
                            .await;
                        match result {
                            Ok(settings) => page.update(cx, |page, cx| {
                                page.settings = Some(settings);
                                page.sync_selection();
                                cx.notify();
                            }),
                            Err(error) => {
                                logging::warn!(error.code = %error.code(), "text provider removal failed");
                                crate::i18n::notify_async_error(cx, &error);
                                if error.code().as_str() == "providers.invalid_config" {
                                    page.update(cx, |page, cx| page.reload(cx));
                                }
                            }
                        }
                        cx.update(|cx| cx.refresh_windows());
                    })
                    .detach();
                    true
                })
        });
    }

    fn render_table(&self, entry: &app::TextProviderEntry, cx: &mut Context<Self>) -> AnyElement {
        let config = entry.config();
        let mut table = SimpleTable::new("text-models-table")
            .flush(true)
            .column(
                TableColumn::new("model", t!("models.text.table.model"))
                    .width(ColumnWidth::Flex(2.0)),
            )
            .column(
                TableColumn::new("provider", t!("models.text.table.provider"))
                    .width(ColumnWidth::Fixed(TEXT_PROVIDER_COLUMN)),
            )
            .column(
                TableColumn::new("context", t!("models.text.table.context"))
                    .width(ColumnWidth::Fixed(TEXT_CONTEXT_COLUMN))
                    .mono(),
            )
            .column(
                TableColumn::new("max-output", t!("models.text.table.max_output"))
                    .width(ColumnWidth::Fixed(TEXT_MAX_OUTPUT_COLUMN))
                    .mono(),
            )
            .column(
                TableColumn::new("reasoning", t!("models.text.table.reasoning"))
                    .width(ColumnWidth::Fixed(TEXT_REASONING_COLUMN)),
            );
        for model in &config.models {
            let id = model.id.clone();
            let selected = self.selected_model.as_deref() == Some(id.as_str());
            let mut row = TableRow::new(format!("text-model-row-{id}"))
                .cell(table_label_cell(
                    format!("text-model-name-{id}"),
                    model.label.clone(),
                ))
                .cell(table_label_cell(
                    format!("text-model-provider-{id}"),
                    config.label.clone(),
                ));
            row = match model.context_window {
                Some(value) => row.cell(format::tokens(value)),
                None => row.empty_cell(),
            };
            row = match model.max_output_tokens {
                Some(value) => row.cell(format::tokens(value)),
                None => row.empty_cell(),
            };
            row = row
                .cell(table_label_cell(
                    format!("text-model-reasoning-{id}"),
                    reasoning_summary(&model.reasoning_efforts),
                ))
                .selected(selected)
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.selected_model.as_ref() != Some(&id) {
                        this.selected_model = Some(id.clone());
                        this.detail_transition = detail_transition(true, cx);
                        cx.notify();
                    }
                }));
            table = table.row(row);
        }
        table
            .empty(
                EmptyState::new(
                    "text-models-empty",
                    Icon::new(concept(Concept::Model)),
                    t!("models.text.no_models"),
                )
                .variant(EmptyStateVariant::Compact),
            )
            .into_any_element()
    }

    fn render_detail(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let gap = theme.style.space.section_gap;
        let Some((entry, model)) = self.selected_model_config() else {
            return Surface::new()
                .w_full()
                .gap(gap)
                .child(SectionHeader::new(t!("models.text.detail")))
                .child(caption(t!("models.text.select_model"), cx))
                .into_any_element();
        };
        let reasoning = reasoning_summary(&model.reasoning_efforts);
        let preferred_model = UiPreferences::global(cx).and_then(|preferences| {
            let preferences = preferences.read(cx);
            preferences
                .agent_model()
                .map(|(provider, model)| (provider.to_owned(), model.to_owned()))
        });
        let default_model = self.settings.as_ref().and_then(|settings| {
            default_text_model(
                settings.providers().iter().map(|entry| entry.config()),
                preferred_model
                    .as_ref()
                    .map(|(provider, model)| (provider.as_str(), model.as_str())),
            )
        });
        let is_default =
            default_model == Some((entry.config().id.as_str(), model.id.as_str()));
        let edit = action_button("text-model-edit", true, cx)
            .label(t!("models.text.edit_model"))
            .on_click(cx.listener(|this, _, window, cx| {
                let model = this.selected_model_config().map(|(_, model)| model.clone());
                this.open_model_editor(model, window, cx);
            }));
        let header_actions = h_flex()
            .flex_shrink_0()
            .items_center()
            .gap(theme.style.space.control_gap)
            .when(is_default, |row| {
                row.child(StatusBadge::new(
                    StatusTone::Neutral,
                    t!("agent.model.default"),
                ))
            })
            .child(edit);
        Surface::new()
            .w_full()
            .gap(gap)
            .child(
                SectionHeader::new(model.label.clone()).trailing(header_actions),
            )
            .child(detail_grid(
                &theme,
                vec![
                    detail_item(
                        t!("models.text.model_id"),
                        detail_text_value(model.id.clone(), TypographyRole::Code, false, cx),
                        cx,
                    ),
                    detail_item(
                        t!("models.text.provider_id"),
                        detail_text_value(
                            entry.config().id.clone(),
                            TypographyRole::Code,
                            false,
                            cx,
                        ),
                        cx,
                    ),
                    detail_item(
                        t!("models.text.table.provider"),
                        detail_text_value(
                            entry.config().label.clone(),
                            TypographyRole::Body,
                            false,
                            cx,
                        ),
                        cx,
                    ),
                    detail_item(
                        t!("models.text.table.reasoning"),
                        detail_text_value(reasoning, TypographyRole::Body, false, cx),
                        cx,
                    ),
                    detail_item(
                        t!("models.text.table.context"),
                        detail_text_value(
                            token_label(model.context_window),
                            TypographyRole::Metadata,
                            model.context_window.is_none(),
                            cx,
                        ),
                        cx,
                    ),
                    detail_item(
                        t!("models.text.table.max_output"),
                        detail_text_value(
                            token_label(model.max_output_tokens),
                            TypographyRole::Metadata,
                            model.max_output_tokens.is_none(),
                            cx,
                        ),
                        cx,
                    ),
                ],
            ))
            .into_any_element()
    }

    fn render_page(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let model_count = self
            .settings
            .as_ref()
            .map(|settings| {
                settings
                    .providers()
                    .iter()
                    .map(|entry| entry.config().models.len())
                    .sum::<usize>()
            })
            .unwrap_or(0);
        let selected_provider = self.selected_provider.clone();
        let providers = self
            .settings
            .as_ref()
            .map(|settings| settings.providers())
            .unwrap_or(&[]);
        let has_providers = !providers.is_empty();
        let mut chips = h_flex()
            .flex_1()
            .min_w_0()
            .gap(theme.style.space.control_gap)
            .flex_wrap();
        for entry in providers {
            let id = entry.config().id.clone();
            let label = entry.config().label.clone();
            chips = chips.child({
                let selected = selected_provider.as_deref() == Some(id.as_str());
                FilterChip::new(format!("text-provider-{id}"), label.clone())
                    .tooltip(label)
                    .selected(selected)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let changed = this.selected_provider.as_ref() != Some(&id);
                        this.selected_provider = Some(id.clone());
                        this.selected_model = None;
                        this.sync_selection();
                        if changed {
                            this.detail_transition = detail_transition(false, cx);
                        }
                        cx.notify();
                    }))
            });
        }
        let add_provider = action_button("text-provider-add", true, cx)
            .primary()
            .label(t!("models.text.add_provider"))
            .on_click(cx.listener(|this, _, window, cx| {
                this.open_provider_editor(None, window, cx);
            }));
        let provider_actions = h_flex()
            .flex_shrink_0()
            .flex_wrap()
            .items_center()
            .gap(theme.style.space.control_gap)
            .child(
                action_button("text-provider-edit", selected_provider.is_some(), cx)
                    .label(t!("models.text.edit_provider"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        let provider = this
                            .selected_entry()
                            .map(|entry| (entry.config().clone(), entry.has_api_key()));
                        this.open_provider_editor(provider, window, cx);
                    })),
            )
            .child(
                action_button("text-model-add", selected_provider.is_some(), cx)
                    .label(t!("models.text.add_model"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_model_editor(None, window, cx);
                    })),
            );
        let table = self
            .selected_entry()
            .map(|entry| self.render_table(entry, cx));
        let detail = table
            .as_ref()
            .map(|_| content_swap(self.render_detail(cx), self.detail_transition, window, cx));
        let body = match table {
            Some(table) => table,
            None => div()
                .px(theme.style.space.panel_padding)
                .pb(theme.style.space.panel_padding)
                .child(
                    EmptyState::new(
                        "text-providers-empty",
                        Icon::new(concept(Concept::Model)),
                        t!("models.text.empty"),
                    )
                    .variant(EmptyStateVariant::Inline),
                )
                .into_any_element(),
        };
        let card = Surface::new()
            .padding(Pixels::ZERO)
            .child(
                div().p(theme.style.space.panel_padding).child(
                    SectionHeader::new(t!("models.text.providers_title")).trailing(add_provider),
                ),
            )
            .when(has_providers, |surface| {
                surface.child(
                    div()
                        .px(theme.style.space.panel_padding)
                        .pb(theme.style.space.panel_padding)
                        .child(
                            h_flex()
                                .w_full()
                                .min_w_0()
                                .items_center()
                                .gap(theme.style.space.control_gap)
                                .child(chips)
                                .child(provider_actions),
                        ),
                )
            })
            .child(body);
        let mut page = v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.layout.section_gap)
            .child(page_header(
                t!("settings.section.text_models"),
                Some(caption(localize_count("models.count", model_count), cx).into_any_element()),
                None,
                cx,
            ));
        if let Some(notice) = self.notice.clone() {
            page = page
                .child(InlineAlert::new("text-models-notice", notice).tone(StatusTone::Success));
        }
        if let Some(error) = self.error.as_ref() {
            let localized = crate::i18n::localize_error(error);
            let mut alert =
                InlineAlert::new("text-models-error", localized.message).tone(StatusTone::Danger);
            if let Some(detail) = localized.external_quote {
                alert = alert.detail(detail);
            }
            page = page.child(alert);
        }
        page = page.child(card);
        if let Some(detail) = detail {
            page = page.child(detail);
        }
        page.into_any_element()
    }
}

impl Render for TextModelsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.render_page(window, cx)
    }
}

enum RuleField {
    Input {
        field: String,
        label: String,
        required: bool,
        input: Entity<InputState>,
        error: Option<SharedString>,
    },
    Number {
        field: String,
        label: String,
        required: bool,
        minimum: Option<f64>,
        maximum: Option<f64>,
        input: Entity<InputState>,
        error: Option<SharedString>,
    },
    Boolean {
        field: String,
        label: String,
        value: bool,
    },
    Select {
        field: String,
        label: String,
        required: bool,
        select: Entity<SelectState<Vec<SettingsChoice<String>>>>,
        error: Option<SharedString>,
    },
}

impl RuleField {
    fn field(&self) -> &str {
        match self {
            RuleField::Input { field, .. }
            | RuleField::Number { field, .. }
            | RuleField::Boolean { field, .. }
            | RuleField::Select { field, .. } => field,
        }
    }

    fn set_error(&mut self, message: Option<SharedString>) {
        match self {
            RuleField::Input { error, .. }
            | RuleField::Number { error, .. }
            | RuleField::Select { error, .. } => *error = message,
            RuleField::Boolean { .. } => {}
        }
    }

    fn has_error(&self) -> bool {
        match self {
            RuleField::Input { error, .. }
            | RuleField::Number { error, .. }
            | RuleField::Select { error, .. } => error.is_some(),
            RuleField::Boolean { .. } => false,
        }
    }

    fn focus(&self, window: &mut Window, cx: &mut App) {
        match self {
            RuleField::Input { input, .. } | RuleField::Number { input, .. } => {
                let input = input.clone();
                let handle = input.read(cx).focus_handle(cx);
                window.focus(&handle, cx);
            }
            RuleField::Select { select, .. } => {
                let select = select.clone();
                select.update(cx, |select, cx| select.focus(window, cx));
            }
            RuleField::Boolean { .. } => {}
        }
    }

    fn value(&self, cx: &App) -> Result<Option<serde_json::Value>, SharedString> {
        match self {
            RuleField::Input {
                required, input, ..
            } => {
                let text = input.read(cx).value().trim().to_owned();
                if text.is_empty() {
                    return if *required {
                        Err(t!("models.media.field_required").into_owned().into())
                    } else {
                        Ok(None)
                    };
                }
                Ok(Some(serde_json::Value::String(text)))
            }
            RuleField::Number {
                required,
                minimum,
                maximum,
                input,
                ..
            } => {
                let text = input.read(cx).value().to_string();
                match parse_rule_number(&text, *required, *minimum, *maximum) {
                    Ok(None) => Ok(None),
                    Ok(Some(value)) => serde_json::Number::from_f64(value)
                        .map(serde_json::Value::Number)
                        .map(Some)
                        .ok_or_else(|| {
                            SharedString::from(t!("models.media.number_invalid").into_owned())
                        }),
                    Err(error) => Err(SharedString::from(rule_number_error_message(error))),
                }
            }
            RuleField::Boolean { value, .. } => Ok(Some(serde_json::Value::Bool(*value))),
            RuleField::Select {
                required, select, ..
            } => match select.read(cx).selected_value().cloned() {
                Some(value) => Ok(Some(serde_json::Value::String(value))),
                None if *required => Err(t!("models.media.field_required").into_owned().into()),
                None => Ok(None),
            },
        }
    }

    fn render(
        &self,
        index: usize,
        _window: &mut Window,
        cx: &mut Context<ConfigureEditor>,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        match self {
            RuleField::Input {
                label,
                required,
                input,
                error,
                ..
            } => {
                let mut field_view = Field::new(label.clone()).error(error.clone());
                if *required {
                    field_view = field_view.required();
                }
                field_view
                    .child(
                        InputField::new(input)
                            .invalid(error.is_some())
                            .aria_label(SharedString::from(label.clone())),
                    )
                    .into_any_element()
            }
            RuleField::Number {
                label,
                required,
                minimum,
                maximum,
                input,
                error,
                ..
            } => {
                let mut field_view = Field::new(label.clone()).error(error.clone());
                if *required {
                    field_view = field_view.required();
                }
                if error.is_none()
                    && let Some(hint) = rule_number_bounds_hint(*minimum, *maximum)
                {
                    field_view = field_view.description(hint);
                }
                field_view
                    .child(
                        InputField::new(input)
                            .invalid(error.is_some())
                            .aria_label(SharedString::from(label.clone()))
                            .flex_none()
                            .w(theme.style.layout.reading_width * 0.2),
                    )
                    .into_any_element()
            }
            RuleField::Boolean {
                field,
                label,
                value,
                ..
            } => SwitchField::new(format!("media-rule-{field}"), *value)
                .label(label.clone())
                .divider(false)
                .on_change({
                    let editor = cx.weak_entity();
                    move |checked, _, cx| {
                        let Some(editor) = editor.upgrade() else {
                            return;
                        };
                        editor.update(cx, |editor, cx| {
                            if let Some(RuleField::Boolean { value, .. }) =
                                editor.fields.get_mut(index)
                                && *value != *checked
                            {
                                *value = *checked;
                                cx.notify();
                            }
                        });
                    }
                })
                .into_any_element(),
            RuleField::Select {
                label,
                required,
                select,
                error,
                ..
            } => {
                let mut field_view = Field::new(label.clone()).error(error.clone());
                if *required {
                    field_view = field_view.required();
                }
                field_view
                    .child(
                        SelectField::new(select)
                            .invalid(error.is_some())
                            .accessibility_label(SharedString::from(label.clone()))
                            .w_full(),
                    )
                    .into_any_element()
            }
        }
    }
}

struct ConfigureEditor {
    app_state: Entity<AppState>,
    page: WeakEntity<MediaModelsPage>,
    provider: String,
    label: String,
    revision: app::SettingsRevision,
    requires_secret: bool,
    has_api_key: bool,
    fields: Vec<RuleField>,
    key: Entity<InputState>,
    body_scroll: ScrollHandle,
    error: Option<app::AppError>,
    pending_loopback_origin: Option<String>,
    pending_loopback_base_url: Option<String>,
    allow_loopback: bool,
    submitting: bool,
    dismissed: bool,
    window_handle: AnyWindowHandle,
    _field_subscriptions: Vec<Subscription>,
}

impl ConfigureEditor {
    fn new(
        entry: app::MediaProviderEntry,
        revision: app::SettingsRevision,
        app_state: Entity<AppState>,
        page: WeakEntity<MediaModelsPage>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut fields = Vec::new();
        for rule in entry.descriptor().rules.iter() {
            let Some(field) = rule_field_name(rule) else {
                continue;
            };
            if reserved_rule_field(field) {
                continue;
            }
            let Some(rule_type) = rule_rule_type(rule) else {
                continue;
            };
            let label = rule_label(rule, field);
            let required = rule_required(rule);
            match rule_type {
                "input" => {
                    let current = entry
                        .settings()
                        .get(field)
                        .and_then(serde_json::Value::as_str)
                        .map(str::to_owned)
                        .or_else(|| {
                            rule.get("value")
                                .and_then(serde_json::Value::as_str)
                                .map(str::to_owned)
                        })
                        .unwrap_or_default();
                    let input = cx.new(|cx| InputState::new(window, cx).default_value(current));
                    fields.push(RuleField::Input {
                        field: field.to_owned(),
                        label,
                        required,
                        input,
                        error: None,
                    });
                }
                "number" => {
                    let current = entry
                        .settings()
                        .get(field)
                        .and_then(serde_json::Value::as_f64)
                        .or_else(|| rule.get("value").and_then(serde_json::Value::as_f64));
                    let minimum = rule.get("minimum").and_then(serde_json::Value::as_f64);
                    let maximum = rule.get("maximum").and_then(serde_json::Value::as_f64);
                    let text = current.map(rule_number_text).unwrap_or_default();
                    let input = cx.new(|cx| InputState::new(window, cx).default_value(text));
                    fields.push(RuleField::Number {
                        field: field.to_owned(),
                        label,
                        required,
                        minimum,
                        maximum,
                        input,
                        error: None,
                    });
                }
                "boolean" => {
                    let value = entry
                        .settings()
                        .get(field)
                        .and_then(serde_json::Value::as_bool)
                        .or_else(|| rule.get("value").and_then(serde_json::Value::as_bool))
                        .unwrap_or(false);
                    fields.push(RuleField::Boolean {
                        field: field.to_owned(),
                        label,
                        value,
                    });
                }
                "select" => {
                    let mut choices = Vec::new();
                    let mut values = Vec::new();
                    for option in rule
                        .get("options")
                        .and_then(serde_json::Value::as_array)
                        .into_iter()
                        .flatten()
                    {
                        let Some(value) = option.get("value").and_then(serde_json::Value::as_str)
                        else {
                            continue;
                        };
                        choices.push(SettingsChoice::new(
                            rule_option_label(field, option),
                            value.to_owned(),
                        ));
                        values.push(value.to_owned());
                    }
                    let current = entry
                        .settings()
                        .get(field)
                        .and_then(serde_json::Value::as_str)
                        .or_else(|| rule.get("value").and_then(serde_json::Value::as_str));
                    let selected = current
                        .and_then(|current| values.iter().position(|value| value == current))
                        .or_else(|| (!choices.is_empty()).then_some(0));
                    let select = choice_select(choices, selected, window, cx);
                    fields.push(RuleField::Select {
                        field: field.to_owned(),
                        label,
                        required,
                        select,
                        error: None,
                    });
                }
                _ => {}
            }
        }
        let key = cx.new(|cx| InputState::new(window, cx).masked(true));
        let mut field_subscriptions = Vec::new();
        for (index, field) in fields.iter().enumerate() {
            match field {
                RuleField::Input { input, .. } | RuleField::Number { input, .. } => {
                    field_subscriptions.push(cx.subscribe(
                        input,
                        move |editor: &mut Self, _, event: &InputEvent, cx| {
                            if matches!(event, InputEvent::Change)
                                && editor
                                    .fields
                                    .get(index)
                                    .is_some_and(|field| field.has_error())
                            {
                                editor.clear_field_error(index);
                                cx.notify();
                            }
                        },
                    ));
                }
                RuleField::Select { select, .. } => {
                    field_subscriptions.push(cx.subscribe(
                        select,
                        move |editor: &mut Self,
                             _,
                             event: &SelectEvent<Vec<SettingsChoice<String>>>,
                             cx| {
                            if is_select_confirm(event).is_some()
                                && editor
                                    .fields
                                    .get(index)
                                    .is_some_and(|field| field.has_error())
                            {
                                editor.clear_field_error(index);
                                cx.notify();
                            }
                        },
                    ));
                }
                RuleField::Boolean { .. } => {}
            }
        }
        field_subscriptions.push(cx.subscribe(
            &key,
            |editor: &mut Self, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) && editor.error.is_some() {
                    editor.error = None;
                    cx.notify();
                }
            },
        ));
        Self {
            app_state,
            page,
            provider: entry.descriptor().id.clone(),
            label: crate::i18n::provider_display_name(
                &entry.descriptor().id,
                &entry.descriptor().label,
            ),
            revision,
            requires_secret: entry.descriptor().requires_secret,
            has_api_key: entry.has_api_key(),
            fields,
            key,
            body_scroll: ScrollHandle::new(),
            error: None,
            pending_loopback_origin: None,
            pending_loopback_base_url: None,
            allow_loopback: false,
            submitting: false,
            dismissed: false,
            window_handle: window.window_handle(),
            _field_subscriptions: field_subscriptions,
        }
    }

    fn clear_field_error(&mut self, index: usize) {
        if let Some(field) = self.fields.get_mut(index) {
            field.set_error(None);
        }
        self.error = None;
    }

    fn confirm_loopback(&self, values: &serde_json::Map<String, serde_json::Value>) -> bool {
        self.pending_loopback_origin.is_some()
            && self.allow_loopback
            && self.pending_loopback_base_url.as_deref()
                == values.get("baseUrl").and_then(serde_json::Value::as_str)
    }

    fn collect(&mut self, cx: &App) -> Option<serde_json::Map<String, serde_json::Value>> {
        let mut values = serde_json::Map::new();
        let mut valid = true;
        for field in self.fields.iter_mut() {
            let name = field.field().to_owned();
            match field.value(cx) {
                Ok(Some(value)) => {
                    field.set_error(None);
                    values.insert(name, value);
                }
                Ok(None) => field.set_error(None),
                Err(message) => {
                    field.set_error(Some(message));
                    valid = false;
                }
            }
        }
        valid.then_some(values)
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.submitting {
            return false;
        }
        let Some(values) = self.collect(cx) else {
            if let Some(field) = self.fields.iter().find(|field| field.has_error()) {
                field.focus(window, cx);
            }
            cx.notify();
            return false;
        };
        let submitted_base_url = values
            .get("baseUrl")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned);
        if self.pending_loopback_origin.is_some() {
            if self.pending_loopback_base_url != submitted_base_url {
                self.pending_loopback_origin = None;
                self.pending_loopback_base_url = None;
                self.allow_loopback = false;
            } else if !self.allow_loopback {
                cx.notify();
                return false;
            }
        }
        let api_key = if self.requires_secret {
            let key = self.key.read(cx).value().trim().to_owned();
            (!key.is_empty()).then_some(key)
        } else {
            None
        };
        self.error = None;
        self.submitting = true;
        cx.notify();
        let handle = self.app_state.read(cx).handle().clone();
        let revision = self.revision.clone();
        let confirm_loopback = self.confirm_loopback(&values);
        let change = app::MediaProviderChange::Configure {
            provider: self.provider.clone(),
            settings: values,
            api_key,
            confirm_loopback,
        };
        let window_handle = self.window_handle;
        cx.spawn(async move |this, cx| {
            let result = handle.apply_media_provider_settings(revision, change).await;
            let Some(this) = this.upgrade() else {
                if let Err(error) = result {
                    cx.update(|cx| {
                        ErrorCenter::report("settings.models", error, cx);
                    });
                }
                return;
            };
            if let Err(error) = cx.update_window(window_handle, move |_, window, cx| {
                this.update(cx, |editor, cx| {
                    editor.finish(result, submitted_base_url, window, cx)
                });
            }) {
                logging::warn!(reason = ?error, "media provider configure window unavailable");
            }
        })
        .detach();
        false
    }

    fn finish(
        &mut self,
        result: Result<app::MediaProviderSettings, app::AppError>,
        submitted_base_url: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.submitting = false;
        match result {
            Ok(settings) => {
                let provider = self.provider.clone();
                if let Some(page) = self.page.upgrade() {
                    page.update(cx, |page, cx| {
                        page.settings = Some(settings);
                        page.notice = Some(t!("models.media.saved").into_owned());
                        page.error = None;
                        page.clear_balance_for(&provider);
                        cx.notify();
                    });
                }
                if !self.dismissed {
                    window.close_dialog(cx);
                }
            }
            Err(error) => {
                if error.code().as_str() == "providers.loopback_confirmation_required"
                    && let Some(app::ParamValue::Text(origin)) = error.params().get("origin")
                {
                    self.pending_loopback_origin = Some(origin.clone());
                    self.pending_loopback_base_url = submitted_base_url;
                    self.allow_loopback = false;
                    self.error = None;
                    self.body_scroll.scroll_to_bottom();
                    cx.notify();
                    return;
                }
                self.error = Some(error.clone());
                self.body_scroll.scroll_to_top_of_item(0);
                ErrorCenter::report("settings.models", error, cx);
                cx.notify();
            }
        }
    }
}

fn reserved_rule_field(field: &str) -> bool {
    let field = field.to_ascii_lowercase();
    matches!(
        field.as_str(),
        "apikey"
            | "api_key"
            | "secret"
            | "token"
            | "authorization"
            | "apikeyref"
            | "source"
            | "headers"
    ) || field.contains("password")
        || field.contains("credential")
}

impl Render for ConfigureEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let mut view = v_flex()
            .relative()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.field_gap);
        if let Some(error) = self.error.as_ref() {
            let localized = crate::i18n::localize_error(error);
            let mut alert = InlineAlert::new("media-configure-error", localized.message)
                .tone(StatusTone::Danger);
            if let Some(detail) = localized.external_quote {
                alert = alert.detail(detail);
            }
            view = view.child(alert);
        }
        for (index, field) in self.fields.iter().enumerate() {
            view = view.child(field.render(index, window, cx));
        }
        if let Some(origin) = self.pending_loopback_origin.clone() {
            let editor = cx.entity().downgrade();
            let switch = SwitchField::new(
                ElementId::Name("media-loopback-confirm".into()),
                self.allow_loopback,
            )
            .label(t!("models.media.loopback_allow"))
            .divider(false)
            .on_change(move |checked, _, cx| {
                if let Some(editor) = editor.upgrade() {
                    editor.update(cx, |editor, cx| {
                        editor.allow_loopback = *checked;
                        cx.notify();
                    });
                }
            });
            view = view.child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap(theme.style.space.control_gap)
                    .child(InlineAlert::new(
                        "media-loopback-callout",
                        t!("models.media.loopback_confirm", origin = origin).into_owned(),
                    ))
                    .child(switch),
            );
        }
        if self.requires_secret {
            let description = if self.has_api_key {
                t!("models.media.secret_keep").into_owned()
            } else {
                t!("models.media.api_key_hint", provider = self.label.clone()).into_owned()
            };
            view = view.child(
                Field::new(t!("models.text.api_key"))
                    .description(description)
                    .child(
                        InputField::new(&self.key)
                            .mask_toggle()
                            .aria_label(t!("models.text.api_key").into_owned()),
                    ),
            );
        }
        if self.submitting {
            view = view.child(caption(t!("settings.editor.saving"), cx));
        }
        view.child(
            Scrollbar::vertical(&self.body_scroll)
                .id("media-provider-configure-scrollbar")
                .mode(ScrollbarMode::Always),
        )
    }
}

struct AddProviderDialog {
    app_state: Entity<AppState>,
    page: WeakEntity<MediaModelsPage>,
    choices: Option<Vec<app::PluginMediaProviderChoice>>,
    selected: Option<usize>,
    loading: bool,
    load_error: Option<app::AppError>,
    submit_error: Option<app::AppError>,
    local_error: Option<SharedString>,
    body_scroll: ScrollHandle,
    submitting: bool,
    dismissed: bool,
    window_handle: AnyWindowHandle,
    _task: Option<Task<()>>,
}

impl AddProviderDialog {
    fn new(
        app_state: Entity<AppState>,
        page: WeakEntity<MediaModelsPage>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut dialog = Self {
            app_state,
            page,
            choices: None,
            selected: None,
            loading: false,
            load_error: None,
            submit_error: None,
            local_error: None,
            body_scroll: ScrollHandle::new(),
            submitting: false,
            dismissed: false,
            window_handle: window.window_handle(),
            _task: None,
        };
        dialog.load(cx);
        dialog
    }

    fn loaded(&self) -> bool {
        !self.loading
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        self.loading = true;
        self.load_error = None;
        self.local_error = None;
        self.submit_error = None;
        cx.notify();
        let task = cx.spawn(async move |this, cx| {
            let result = handle.plugin_media_provider_choices().await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |dialog, cx| dialog.finish_load(result, cx));
            }
        });
        self._task = Some(task);
    }

    fn finish_load(
        &mut self,
        result: Result<Vec<app::PluginMediaProviderChoice>, app::AppError>,
        cx: &mut Context<Self>,
    ) {
        self.loading = false;
        match result {
            Ok(choices) => {
                self.selected = (!choices.is_empty()).then_some(0);
                self.choices = Some(choices);
                self.load_error = None;
            }
            Err(error) => {
                self.choices = None;
                self.selected = None;
                self.load_error = Some(error);
            }
        }
        cx.notify();
    }

    fn selected_choice(&self) -> Option<&app::PluginMediaProviderChoice> {
        let index = self.selected?;
        self.choices.as_ref()?.get(index)
    }

    fn submit(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.submitting {
            return false;
        }
        let Some(choice) = self.selected_choice() else {
            self.local_error = Some(t!("models.media.add_provider_select").into_owned().into());
            self.body_scroll.scroll_to_top_of_item(0);
            cx.notify();
            return false;
        };
        let provider = choice.provider_id().to_owned();
        let plugin = choice.plugin().clone();
        let digest = self
            .app_state
            .read(cx)
            .plugins()
            .iter()
            .find(|installed| installed.plugin() == &plugin)
            .map(|installed| installed.digest().to_hex());
        let Some(package_digest) = digest else {
            self.submit_error = Some(app::AppError::new(app::ErrorCode::from_static(
                "providers.source_disabled",
            )));
            self.body_scroll.scroll_to_top_of_item(0);
            cx.notify();
            return false;
        };
        let Some(revision) = self.settings_revision(cx) else {
            self.submit_error = Some(app::AppError::new(app::ErrorCode::from_static(
                "app.settings_unavailable",
            )));
            self.body_scroll.scroll_to_top_of_item(0);
            cx.notify();
            return false;
        };
        self.local_error = None;
        self.submit_error = None;
        self.submitting = true;
        cx.notify();
        let handle = self.app_state.read(cx).handle().clone();
        let window_handle = self.window_handle;
        let change = app::MediaProviderChange::SelectPlugin {
            provider: provider.clone(),
            plugin,
            package_digest,
        };
        cx.spawn(async move |this, cx| {
            let result = handle.apply_media_provider_settings(revision, change).await;
            let Some(this) = this.upgrade() else {
                if let Err(error) = result {
                    cx.update(|cx| {
                        ErrorCenter::report("settings.models", error, cx);
                    });
                }
                return;
            };
            if let Err(error) = cx.update_window(window_handle, move |_, window, cx| {
                this.update(cx, |dialog, cx| {
                    dialog.finish(result, provider.clone(), window, cx)
                });
            }) {
                logging::warn!(reason = ?error, "media provider selection window unavailable");
            }
        })
        .detach();
        false
    }

    fn settings_revision(&self, cx: &App) -> Option<app::SettingsRevision> {
        self.page
            .upgrade()?
            .read(cx)
            .settings
            .as_ref()
            .map(|settings| settings.revision().clone())
    }

    fn finish(
        &mut self,
        result: Result<app::MediaProviderSettings, app::AppError>,
        provider: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.submitting = false;
        match result {
            Ok(settings) => {
                if let Some(page) = self.page.upgrade() {
                    let page_handle = page.downgrade();
                    page.update(cx, |page, cx| {
                        page.settings = Some(settings);
                        page.notice = Some(t!("models.media.saved").into_owned());
                        page.error = None;
                        page.selected_provider = Some(provider.clone());
                        page.sync_selection();
                        let choices = page.provider_choices();
                        let index = page.provider_index();
                        page.provider_select.update(cx, |select, cx| {
                            select.set_items(choices, window, cx);
                            select.set_selected_index(index, window, cx);
                        });
                        cx.notify();
                    });
                    if !self.dismissed {
                        window.close_dialog(cx);
                        window.defer(cx, move |window, cx| {
                            if let Some(page) = page_handle.upgrade() {
                                page.update(cx, |page, cx| {
                                    page.open_configure_dialog(provider.clone(), window, cx)
                                });
                            }
                        });
                    }
                } else if !self.dismissed {
                    window.close_dialog(cx);
                }
            }
            Err(error) => {
                self.submit_error = Some(error);
                self.body_scroll.scroll_to_top_of_item(0);
                cx.notify();
            }
        }
    }

    fn open_plugin_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.close_dialog(cx);
        if let Some(page) = self.page.upgrade() {
            page.update(cx, |_, cx| cx.emit(MediaModelsEvent::OpenPluginSettings));
        }
    }
}

impl Render for AddProviderDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let count = self.choices.as_ref().map(Vec::len).unwrap_or(0);
        let body = add_provider_body(self.loading, self.load_error.is_some(), count);
        let mut view = v_flex()
            .relative()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.section_gap);
        if let Some(error) = self.submit_error.as_ref() {
            let localized = crate::i18n::localize_error(error);
            let mut alert = InlineAlert::new("media-add-provider-error", localized.message)
                .tone(StatusTone::Danger);
            if let Some(detail) = localized.external_quote {
                alert = alert.detail(detail);
            }
            view = view.child(alert);
        }
        if let Some(error) = self.local_error.clone() {
            view = view.child(
                InlineAlert::new("media-add-provider-local-error", error).tone(StatusTone::Warning),
            );
        }
        match body {
            AddProviderBody::Loading => {
                view = view.child(caption(t!("models.media.add_provider_loading"), cx));
            }
            AddProviderBody::Error => {
                if let Some(error) = self.load_error.as_ref() {
                    let localized = crate::i18n::localize_error(error);
                    let mut alert =
                        InlineAlert::new("media-add-provider-load-error", localized.message)
                            .tone(StatusTone::Danger);
                    if let Some(detail) = localized.external_quote {
                        alert = alert.detail(detail);
                    }
                    view = view.child(alert);
                }
                view = view.child(
                    action_button("media-add-provider-retry", true, cx)
                        .label(t!("models.media.add_provider_retry"))
                        .on_click(cx.listener(|this, _, _, cx| this.load(cx))),
                );
            }
            AddProviderBody::Empty => {
                view = view.child(
                    EmptyState::new(
                        "media-add-provider-empty",
                        Icon::new(concept(Concept::Plugins)),
                        t!("models.media.add_provider_empty"),
                    )
                    .variant(EmptyStateVariant::Inline)
                    .action(
                        action_button("media-add-provider-open-plugins", true, cx)
                            .label(t!("models.media.open_plugin_settings"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_plugin_settings(window, cx)
                            })),
                    ),
                );
            }
            AddProviderBody::Choices => {
                if let Some(choices) = self.choices.as_ref() {
                    view = view.child(caption(t!("models.media.add_provider_select"), cx));
                    let mut rows = v_flex().w_full().min_w_0();
                    for (index, choice) in choices.iter().enumerate() {
                        let label = choice.label().to_owned();
                        let plugin = format!("{} · {}", choice.plugin_name(), choice.version());
                        let choice_status = add_provider_choice_status(choice.configured());
                        let models = crate::i18n::localize_count(
                            "models.media.add_provider_models",
                            choice.models().len(),
                        );
                        let selected = self.selected == Some(index);
                        let label_tooltip = label.clone();
                        let plugin_tooltip = plugin.clone();
                        let choice_id = format!(
                            "media-add-provider-choice-{}-{}",
                            choice.plugin().as_str(),
                            choice.provider_id()
                        );
                        rows = rows.child(
                            Row::new(choice_id.clone())
                            .multiline()
                            .label(label.clone())
                            .hide_label()
                            .selected(selected)
                            .leading(
                                Icon::new(concept(if selected {
                                    Concept::Selected
                                } else {
                                    Concept::Unselected
                                }))
                                .with_size(Size::Small)
                                .text_color(if selected {
                                    theme.colors.accent.default
                                } else {
                                    theme.colors.text.muted
                                }),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .id(ElementId::Name(
                                                format!("{choice_id}-label").into(),
                                            ))
                                            .w_full()
                                            .min_w_0()
                                            .tooltip(move |window, cx| {
                                                gpui_kit::component::tooltip::Tooltip::new(
                                                    label_tooltip.clone(),
                                                )
                                                .build(window, cx)
                                            })
                                            .child(
                                                typography(
                                                    div().w_full().min_w_0().truncate(),
                                                    TypographyRole::Control,
                                                    theme.style.default_size,
                                                    cx,
                                                )
                                                .text_color(theme.colors.text.primary)
                                                .child(label),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id(ElementId::Name(
                                                format!("{choice_id}-plugin").into(),
                                            ))
                                            .w_full()
                                            .min_w_0()
                                            .tooltip(move |window, cx| {
                                                gpui_kit::component::tooltip::Tooltip::new(
                                                    plugin_tooltip.clone(),
                                                )
                                                .build(window, cx)
                                            })
                                            .child(
                                                caption(plugin, cx)
                                                    .w_full()
                                                    .min_w_0()
                                                    .truncate(),
                                            ),
                                    ),
                            )
                            .trailing(
                                h_flex()
                                    .items_center()
                                    .gap(theme.style.space.control_gap)
                                    .when_some(choice_status, |row, (tone, label)| {
                                        row.child(StatusBadge::new(tone, label))
                                    })
                                    .child(caption(models, cx)),
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.selected = Some(index);
                                    this.local_error = None;
                                    this.submit_error = None;
                                    cx.notify();
                                },
                            )),
                        );
                    }
                    view = view.child(rows);
                }
            }
        }
        if self.submitting {
            view = view.child(caption(t!("settings.editor.saving"), cx));
        }
        view.child(
            Scrollbar::vertical(&self.body_scroll)
                .id("media-add-provider-scrollbar")
                .mode(ScrollbarMode::Always),
        )
    }
}

#[derive(Clone)]
struct PluginRebindChoice {
    provider_id: String,
    plugin: app::PluginId,
    plugin_name: String,
    package_digest: String,
}

async fn load_plugin_rebind_choices(
    handle: &app::AppHandle,
) -> Result<Vec<PluginRebindChoice>, app::AppError> {
    let choices = handle.plugin_media_provider_choices().await?;
    let inventory = handle.plugin_inventory()?;
    Ok(choices
        .into_iter()
        .filter_map(|choice| {
            let installed = inventory
                .plugins()
                .iter()
                .find(|installed| installed.plugin() == choice.plugin())?;
            Some(PluginRebindChoice {
                provider_id: choice.provider_id().to_owned(),
                plugin: choice.plugin().clone(),
                plugin_name: choice.plugin_name().to_owned(),
                package_digest: installed.digest().to_hex(),
            })
        })
        .collect())
}

pub struct MediaModelsPage {
    app_state: Entity<AppState>,
    settings: Option<app::MediaProviderSettings>,
    plugin_rebind_choices: Vec<PluginRebindChoice>,
    selected_provider: Option<String>,
    media_type: Option<app::MediaType>,
    selected_model: Option<(String, String)>,
    detail_transition: DetailTransition,
    balance: Option<(String, app::ProviderBalance)>,
    balance_stale: bool,
    balance_generation: u64,
    provider_select: Entity<SelectState<Vec<SettingsChoice<Option<String>>>>>,
    notice: Option<String>,
    error: Option<app::AppError>,
    reload_generation: u64,
    add_provider_dialog: Option<Entity<AddProviderDialog>>,
    window_handle: AnyWindowHandle,
    _provider_subscription: Subscription,
    _app_subscription: Subscription,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MediaModelsEvent {
    OpenPluginSettings,
}

impl gpui_kit::EventEmitter<MediaModelsEvent> for MediaModelsPage {}

struct LegacyDeleteEditor {
    file_name: String,
    confirmation: Entity<InputState>,
    error: Option<SharedString>,
    page: WeakEntity<MediaModelsPage>,
    _subscription: Subscription,
}

impl LegacyDeleteEditor {
    fn new(
        file_name: String,
        page: WeakEntity<MediaModelsPage>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let confirmation = cx.new(|cx| InputState::new(window, cx));
        let subscription = cx.subscribe(&confirmation, |editor, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) && editor.error.is_some() {
                editor.error = None;
                cx.notify();
            }
        });
        Self {
            file_name,
            confirmation,
            error: None,
            page,
            _subscription: subscription,
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let confirmation = self.confirmation.read(cx).value().trim().to_owned();
        if confirmation != self.file_name {
            self.error = Some(
                t!("models.media.legacy_confirm_mismatch")
                    .into_owned()
                    .into(),
            );
            let handle = self.confirmation.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
            cx.notify();
            return false;
        }
        let file_name = self.file_name.clone();
        if let Some(page) = self.page.upgrade() {
            page.update(cx, |page, cx| {
                page.delete_legacy(file_name, confirmation, cx)
            });
        }
        true
    }
}

impl Render for LegacyDeleteEditor {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.field_gap)
            .child(
                Field::new(t!(
                    "models.media.legacy_delete_hint",
                    file = self.file_name.clone()
                ))
                .error(self.error.clone())
                .child(
                    InputField::new(&self.confirmation)
                        .invalid(self.error.is_some())
                        .aria_label(
                            t!(
                                "models.media.legacy_delete_hint",
                                file = self.file_name.clone()
                            )
                            .into_owned(),
                        ),
                ),
            )
    }
}

struct CostReminderEditor {
    provider: String,
    supports_price: bool,
    enabled: bool,
    amount: Entity<InputState>,
    error: Option<SharedString>,
    page: WeakEntity<MediaModelsPage>,
    _subscription: Subscription,
}

impl CostReminderEditor {
    fn new(
        provider: String,
        supports_price: bool,
        reminder: app::CostReminder,
        page: WeakEntity<MediaModelsPage>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let amount = cx.new(|cx| {
            InputState::new(window, cx).default_value(format::cost(reminder.amount, "", false))
        });
        let subscription = cx.subscribe(&amount, |editor, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) && editor.error.is_some() {
                editor.error = None;
                cx.notify();
            }
        });
        Self {
            provider,
            supports_price,
            enabled: reminder.enabled,
            amount,
            error: None,
            page,
            _subscription: subscription,
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let amount_text = self.amount.read(cx).value().to_string();
        let amount = match parse_cost_reminder_amount(&amount_text) {
            Ok(amount) => amount,
            Err(error) => {
                self.error = Some(error);
                let handle = self.amount.read(cx).focus_handle(cx);
                window.focus(&handle, cx);
                cx.notify();
                return false;
            }
        };
        self.error = None;
        let enabled = self.enabled;
        let provider = self.provider.clone();
        if let Some(page) = self.page.upgrade() {
            page.update(cx, |page, cx| {
                page.save_reminder(provider, enabled, amount, cx)
            });
        }
        true
    }
}

impl Render for CostReminderEditor {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.field_gap)
            .when(!self.supports_price, |view| {
                view.child(caption(t!("models.media.price_unknown"), cx))
            })
            .child(
                CheckboxField::new("media-reminder-enabled", self.enabled)
                    .label(t!("models.media.reminder_enabled"))
                    .accessibility_label(t!("models.media.reminder_enabled"))
                    .on_change(cx.listener(|this, checked, _, cx| {
                        this.enabled = *checked;
                        cx.notify();
                    })),
            )
            .child(
                Field::new(t!("models.media.reminder_amount"))
                    .error(self.error.clone())
                    .child(
                        InputField::new(&self.amount)
                            .prefix(
                                typography(
                                    div(),
                                    TypographyRole::Body,
                                    theme.style.default_size,
                                    cx,
                                )
                                .text_color(theme.colors.text.secondary)
                                .child(t!("models.media.currency_symbol")),
                            )
                            .invalid(self.error.is_some())
                            .aria_label(t!("models.media.reminder_amount").into_owned()),
                    ),
            )
    }
}

impl MediaModelsPage {
    pub fn new(app_state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let provider_select = choice_select(
            vec![SettingsChoice::new(
                t!("models.media.filter.all_providers"),
                None,
            )],
            Some(0),
            window,
            cx,
        );
        let provider_subscription = cx.subscribe(
            &provider_select,
            |page, _, event: &SelectEvent<Vec<SettingsChoice<Option<String>>>>, cx| {
                if let Some(provider) = is_select_confirm(event) {
                    let previous = page.selected_model.clone();
                    page.selected_provider = provider.clone();
                    page.sync_selection();
                    if page.selected_model != previous {
                        page.detail_transition =
                            detail_transition(page.selected_model.is_some(), cx);
                    }
                    cx.notify();
                }
            },
        );
        let app_subscription = cx.subscribe(&app_state, |page, _, event: &AppStateEvent, cx| {
            if matches!(
                event,
                AppStateEvent::PluginsChanged
                    | AppStateEvent::SettingsChanged
                    | AppStateEvent::SnapshotReplaced
            ) {
                page.reload(cx);
            }
        });
        let mut page = Self {
            app_state: app_state.clone(),
            settings: None,
            plugin_rebind_choices: Vec::new(),
            selected_provider: None,
            media_type: None,
            selected_model: None,
            detail_transition: None,
            balance: None,
            balance_stale: false,
            balance_generation: 0,
            provider_select,
            notice: None,
            error: None,
            reload_generation: 0,
            add_provider_dialog: None,
            window_handle: window.window_handle(),
            _provider_subscription: provider_subscription,
            _app_subscription: app_subscription,
        };
        page.reload(cx);
        page
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        self.reload_generation = self.reload_generation.wrapping_add(1);
        let generation = self.reload_generation;
        let handle = self.app_state.read(cx).handle().clone();
        let provider_select = self.provider_select.clone();
        let window_handle = self.window_handle;
        cx.spawn(async move |this, cx| {
            let settings_result = handle.media_provider_settings().await;
            let needs_rebind_choices = settings_result.as_ref().is_ok_and(|settings| {
                settings
                    .providers()
                    .iter()
                    .any(|entry| source_disabled(entry.source()))
            });
            let choices_result = if needs_rebind_choices {
                Some(load_plugin_rebind_choices(&handle).await)
            } else {
                None
            };
            let Some(this) = this.upgrade() else {
                return;
            };
            let current = this.update(cx, |page, cx| {
                if page.reload_generation != generation {
                    return false;
                }
                match settings_result {
                    Ok(settings) => {
                        page.settings = Some(settings);
                        page.error = None;
                    }
                    Err(error) => page.error = Some(error),
                }
                match choices_result {
                    Some(Ok(plugin_rebind_choices)) => {
                        page.plugin_rebind_choices = plugin_rebind_choices;
                    }
                    Some(Err(error)) => {
                        page.plugin_rebind_choices = Vec::new();
                        page.error = Some(error);
                    }
                    None => page.plugin_rebind_choices = Vec::new(),
                }
                let had_detail = page.selected_model.is_some();
                page.sync_selection();
                if had_detail && page.selected_model.is_none() {
                    page.detail_transition = detail_transition(false, cx);
                }
                cx.notify();
                true
            });
            if !current {
                return;
            }
            let choices = this.read_with(cx, |page, _| page.provider_choices());
            let index = this.read_with(cx, |page, _| page.provider_index());
            let outcome = cx.update(|cx| {
                window_handle.update(cx, |_, window, cx| {
                    provider_select.update(cx, |select, cx| {
                        select.set_items(choices, window, cx);
                        select.set_selected_index(index, window, cx);
                    });
                })
            });
            if outcome.is_err() {
                logging::warn!("media provider select window unavailable");
            }
        })
        .detach();
    }

    fn provider_choices(&self) -> Vec<SettingsChoice<Option<String>>> {
        let mut choices = vec![SettingsChoice::new(
            t!("models.media.filter.all_providers"),
            None,
        )];
        if let Some(settings) = self.settings.as_ref() {
            for entry in settings.providers() {
                choices.push(SettingsChoice::new(
                    crate::i18n::provider_display_name(
                        &entry.descriptor().id,
                        &entry.descriptor().label,
                    ),
                    Some(entry.descriptor().id.clone()),
                ));
            }
        }
        choices
    }

    fn provider_index(&self) -> Option<IndexPath> {
        match self.selected_provider.as_deref() {
            None => Some(IndexPath::default()),
            Some(provider) => self
                .settings
                .as_ref()?
                .providers()
                .iter()
                .position(|entry| entry.descriptor().id == provider)
                .map(|row| IndexPath::default().row(row + 1)),
        }
    }

    fn sync_selection(&mut self) {
        if self.settings.is_none() {
            self.selected_provider = None;
            self.selected_model = None;
            return;
        }
        let provider_valid = self.selected_provider.as_deref().is_none_or(|provider| {
            self.settings.as_ref().is_some_and(|settings| {
                settings
                    .providers()
                    .iter()
                    .any(|entry| entry.descriptor().id == provider)
            })
        });
        if !provider_valid {
            self.selected_provider = None;
        }
        let visible_models: Vec<(String, String)> = self
            .filtered_models()
            .into_iter()
            .map(|(entry, model, _)| (entry.descriptor().id.clone(), model.id.clone()))
            .collect();
        let model_valid = self
            .selected_model
            .as_ref()
            .is_some_and(|selection| visible_models.contains(selection));
        if !model_valid {
            self.selected_model = visible_models.first().cloned();
        }
    }

    fn save_reminder(
        &mut self,
        provider: String,
        enabled: bool,
        amount: f64,
        cx: &mut Context<Self>,
    ) {
        let Some(settings) = self.settings.as_ref() else {
            return;
        };
        let revision = settings.revision().clone();
        let reminder = app::CostReminder::new(enabled, amount);
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            let result = handle
                .apply_media_provider_settings(
                    revision,
                    app::MediaProviderChange::SetCostReminder { provider, reminder },
                )
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |page, cx| {
                    match result {
                        Ok(settings) => {
                            page.settings = Some(settings);
                            page.notice = Some(t!("models.media.saved").into_owned());
                            page.error = None;
                        }
                        Err(error) => {
                            page.error = Some(error.clone());
                            ErrorCenter::report("settings.models", error, cx);
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn clear_balance_for(&mut self, provider: &str) {
        self.balance_generation = self.balance_generation.wrapping_add(1);
        if self
            .balance
            .as_ref()
            .is_some_and(|(existing, _)| existing == provider)
        {
            self.balance = None;
            self.balance_stale = false;
        }
    }

    fn refresh_balance(&mut self, provider: String, cx: &mut Context<Self>) {
        self.balance_generation = self.balance_generation.wrapping_add(1);
        let generation = self.balance_generation;
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            let result = match handle.media_balance(&provider, true) {
                Ok(task) => task.result().await,
                Err(error) => Err(error),
            };
            if let Some(this) = this.upgrade() {
                this.update(cx, |page, cx| {
                    if page.balance_generation != generation {
                        return;
                    }
                    match result {
                        Ok(balance) => {
                            page.balance = Some((provider, balance.balance().clone()));
                            page.balance_stale = false;
                        }
                        Err(error) => {
                            page.balance_stale = page
                                .balance
                                .as_ref()
                                .is_some_and(|(existing, _)| existing == &provider);
                            page.error = Some(error);
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn delete_legacy(&mut self, file_name: String, confirmation: String, cx: &mut Context<Self>) {
        let Some(settings) = self.settings.as_ref() else {
            return;
        };
        let revision = settings.revision().clone();
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            let result = handle
                .apply_media_provider_settings(
                    revision,
                    app::MediaProviderChange::RemoveLegacy {
                        file_name,
                        confirmation,
                    },
                )
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |page, cx| {
                    match result {
                        Ok(settings) => page.settings = Some(settings),
                        Err(error) => {
                            page.error = Some(error.clone());
                            ErrorCenter::report("settings.models", error, cx);
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn open_legacy_delete(
        &mut self,
        file_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = t!("models.media.legacy_delete_title", file = file_name.clone()).into_owned();
        let page = cx.entity().downgrade();
        let editor = cx.new(|cx| LegacyDeleteEditor::new(file_name, page, window, cx));
        window.open_app_dialog(cx, move |_, _| {
            let confirm = editor.clone();
            AppDialog::new("media-legacy-delete")
                .variant(DialogVariant::Destructive)
                .size(DialogSize::Medium)
                .title(title.clone())
                .subtitle(t!("models.media.legacy_delete_body"))
                .child(editor.clone())
                .actions(
                    DialogActions::new()
                        .cancel(t!("shell.action.cancel"))
                        .primary(t!("models.media.legacy_delete_action")),
                )
                .on_confirm(move |_, window, cx| {
                    confirm.update(cx, |editor, cx| editor.submit(window, cx))
                })
        });
    }

    fn open_configure_dialog(
        &mut self,
        provider: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self
            .settings
            .as_ref()
            .and_then(|settings| {
                settings
                    .providers()
                    .iter()
                    .find(|entry| entry.descriptor().id == provider)
            })
            .cloned()
        else {
            return;
        };
        let Some(revision) = self
            .settings
            .as_ref()
            .map(|settings| settings.revision().clone())
        else {
            return;
        };
        let label = crate::i18n::provider_display_name(
            &entry.descriptor().id,
            &entry.descriptor().label,
        );
        let app_state = self.app_state.clone();
        let page = cx.entity().downgrade();
        let editor =
            cx.new(|cx| ConfigureEditor::new(entry, revision, app_state, page, window, cx));
        let body_scroll = editor.read(cx).body_scroll.clone();
        let title = t!("models.media.configure_title_named", provider = label).into_owned();
        window.open_app_dialog(cx, move |_, cx| {
            let submitting = editor.read(cx).submitting;
            let confirm = editor.clone();
            let cancel = editor.clone();
            AppDialog::new("media-provider-configure")
                .variant(DialogVariant::Form)
                .size(DialogSize::Large)
                .body_scroll(body_scroll.clone())
                .title(title.clone())
                .child(editor.clone())
                .actions(
                    DialogActions::new()
                        .cancel(t!("shell.action.cancel"))
                        .primary(t!("doc.action.save"))
                        .primary_disabled(submitting),
                )
                .on_confirm(move |_, window, cx| {
                    confirm.update(cx, |editor, cx| editor.submit(window, cx))
                })
                .on_cancel(move |_, _, cx| {
                    cancel.update(cx, |editor, _| editor.dismissed = true);
                })
        });
    }

    fn open_add_provider(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let app_state = self.app_state.clone();
        let page = cx.entity().downgrade();
        let dialog = cx.new(|cx| AddProviderDialog::new(app_state, page, window, cx));
        self.add_provider_dialog = Some(dialog.clone());
        let body_scroll = dialog.read(cx).body_scroll.clone();
        window.open_app_dialog(cx, move |_, cx| {
            let submitting = dialog.read(cx).submitting;
            let confirm = dialog.clone();
            let cancel = dialog.clone();
            AppDialog::new("media-add-provider")
                .variant(DialogVariant::Form)
                .size(DialogSize::Large)
                .body_scroll(body_scroll.clone())
                .title(t!("models.media.add_provider_title"))
                .subtitle(t!("models.media.use_plugin_provider"))
                .child(dialog.clone())
                .actions(
                    DialogActions::new()
                        .cancel(t!("shell.action.cancel"))
                        .primary(t!("models.media.add_provider_action"))
                        .primary_disabled(submitting),
                )
                .on_confirm(move |_, window, cx| {
                    confirm.update(cx, |dialog, cx| dialog.submit(window, cx))
                })
                .on_cancel(move |_, _, cx| {
                    cancel.update(cx, |dialog, _| dialog.dismissed = true);
                })
        });
    }

    fn clear_credential(&mut self, provider: String, cx: &mut Context<Self>) {
        let Some(snapshot) = self.settings.as_ref() else {
            return;
        };
        let revision = snapshot.revision().clone();
        let settings = snapshot
            .providers()
            .iter()
            .find(|entry| entry.descriptor().id == provider)
            .map(|entry| {
                let mut preserved = serde_json::Map::new();
                for rule in entry.descriptor().rules.iter() {
                    if let Some(field) = rule_field_name(rule)
                        && !reserved_rule_field(field)
                        && let Some(value) = entry.settings().get(field)
                    {
                        preserved.insert(field.to_owned(), value.clone());
                    }
                }
                preserved
            })
            .unwrap_or_default();
        let cleared_provider = provider.clone();
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            let result = handle
                .apply_media_provider_settings(
                    revision,
                    app::MediaProviderChange::Configure {
                        provider,
                        settings,
                        api_key: Some(String::new()),
                        confirm_loopback: false,
                    },
                )
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |page, cx| {
                    match result {
                        Ok(settings) => {
                            page.settings = Some(settings);
                            page.notice =
                                Some(t!("models.media.clear_credential_done").into_owned());
                            page.error = None;
                            page.clear_balance_for(&cleared_provider);
                        }
                        Err(error) => page.error = Some(error),
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn rebind_provider(
        &mut self,
        provider: String,
        choice: PluginRebindChoice,
        cx: &mut Context<Self>,
    ) {
        let Some(snapshot) = self.settings.as_ref() else {
            return;
        };
        let revision = snapshot.revision().clone();
        let handle = self.app_state.read(cx).handle().clone();
        let plugin_name = choice.plugin_name.clone();
        let rebound_provider = provider.clone();
        cx.spawn(async move |this, cx| {
            let result = handle
                .apply_media_provider_settings(
                    revision,
                    app::MediaProviderChange::RebindPlugin {
                        provider,
                        plugin: choice.plugin,
                        package_digest: choice.package_digest,
                    },
                )
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |page, cx| {
                    match result {
                        Ok(settings) => {
                            page.settings = Some(settings);
                            page.notice = Some(
                                t!("models.media.rebound", plugin = plugin_name).into_owned(),
                            );
                            page.error = None;
                            page.clear_balance_for(&rebound_provider);
                            page.sync_selection();
                        }
                        Err(error) => {
                            page.error = Some(error.clone());
                            ErrorCenter::report("settings.models", error, cx);
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn open_rebind_provider(
        &mut self,
        provider: String,
        provider_label: String,
        choice: PluginRebindChoice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let page = cx.entity();
        window.open_app_dialog(cx, move |_, _| {
            let page = page.clone();
            let provider = provider.clone();
            let choice = choice.clone();
            AppDialog::new("media-provider-rebind")
                .variant(DialogVariant::Confirm)
                .size(DialogSize::Medium)
                .title(t!(
                    "models.media.rebind_title",
                    plugin = choice.plugin_name.clone(),
                    provider = provider_label.clone()
                ))
                .subtitle(t!(
                    "models.media.rebind_body",
                    plugin = choice.plugin_name.clone(),
                    provider = provider_label.clone()
                ))
                .actions(
                    DialogActions::new()
                        .cancel(t!("shell.action.cancel"))
                        .primary(t!("models.media.rebind_confirm")),
                )
                .on_confirm(move |_, _, cx| {
                    let provider = provider.clone();
                    let choice = choice.clone();
                    page.update(cx, |page, cx| {
                        page.rebind_provider(provider, choice, cx);
                    });
                    true
                })
        });
    }

    fn delete_provider(&mut self, provider: String, cx: &mut Context<Self>) {
        let Some(snapshot) = self.settings.as_ref() else {
            return;
        };
        let revision = snapshot.revision().clone();
        let handle = self.app_state.read(cx).handle().clone();
        let deleted_provider = provider.clone();
        cx.spawn(async move |this, cx| {
            let result = handle
                .apply_media_provider_settings(
                    revision,
                    app::MediaProviderChange::Clear { provider },
                )
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |page, cx| {
                    match result {
                        Ok(settings) => {
                            page.settings = Some(settings);
                            page.notice = Some(t!("models.media.deleted").into_owned());
                            page.error = None;
                            page.clear_balance_for(&deleted_provider);
                            page.sync_selection();
                        }
                        Err(error) => {
                            page.error = Some(error.clone());
                            ErrorCenter::report("settings.models", error, cx);
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn open_delete_provider(
        &mut self,
        provider: String,
        label: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let page = cx.entity();
        window.open_app_dialog(cx, move |_, _| {
            let page = page.clone();
            let provider = provider.clone();
            AppDialog::new("media-provider-delete")
                .variant(DialogVariant::Destructive)
                .size(DialogSize::Medium)
                .title(t!("models.media.delete_title", provider = label.clone()))
                .subtitle(t!("models.media.delete_body", provider = label.clone()))
                .actions(
                    DialogActions::new()
                        .cancel(t!("shell.action.cancel"))
                        .primary(t!("models.media.delete_confirm")),
                )
                .on_confirm(move |_, _, cx| {
                    let provider = provider.clone();
                    page.update(cx, |page, cx| page.delete_provider(provider, cx));
                    true
                })
        });
    }

    fn open_clear_credential(
        &mut self,
        provider: String,
        label: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let page = cx.entity();
        window.open_app_dialog(cx, move |_, _| {
            let page = page.clone();
            let provider = provider.clone();
            AppDialog::new("media-clear-credential")
                .variant(DialogVariant::Destructive)
                .size(DialogSize::Medium)
                .title(t!(
                    "models.media.clear_credential_title",
                    provider = label.clone()
                ))
                .subtitle(t!("models.media.clear_credential_body"))
                .actions(
                    DialogActions::new()
                        .cancel(t!("shell.action.cancel"))
                        .primary(t!("models.media.clear_credential_action")),
                )
                .on_confirm(move |_, _, cx| {
                    let provider = provider.clone();
                    page.update(cx, |page, cx| page.clear_credential(provider, cx));
                    true
                })
        });
    }

    fn open_reminder_dialog(
        &mut self,
        provider: String,
        supports_price: bool,
        reminder: app::CostReminder,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let page = cx.entity().downgrade();
        let editor = cx.new(|cx| {
            CostReminderEditor::new(provider, supports_price, reminder, page, window, cx)
        });
        window.open_app_dialog(cx, move |_, _| {
            let confirm = editor.clone();
            AppDialog::new("media-cost-reminder")
                .variant(DialogVariant::Form)
                .size(DialogSize::Small)
                .title(t!("models.media.cost_reminder_title"))
                .child(editor.clone())
                .actions(
                    DialogActions::new()
                        .cancel(t!("shell.action.cancel"))
                        .primary(t!("doc.action.save")),
                )
                .on_confirm(move |_, window, cx| {
                    confirm.update(cx, |editor, cx| editor.submit(window, cx))
                })
        });
    }

    pub fn snapshot_open_add_provider(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.open_add_provider(window, cx);
        Ok(())
    }

    pub fn snapshot_add_provider_ready(&self, cx: &App) -> bool {
        self.add_provider_dialog
            .as_ref()
            .is_some_and(|dialog| dialog.read(cx).loaded())
    }

    pub(crate) fn snapshot_open_configure_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let provider = self
            .settings
            .as_ref()
            .and_then(|settings| {
                settings
                    .providers()
                    .iter()
                    .find(|entry| !entry.descriptor().rules.is_empty())
                    .or_else(|| settings.providers().first())
            })
            .map(|entry| entry.descriptor().id.clone());
        let Some(provider) = provider else {
            return Err("no media provider is available".to_owned());
        };
        self.open_configure_dialog(provider, window, cx);
        Ok(())
    }

    pub(crate) fn snapshot_open_cost_reminder(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let Some((provider, supports_price, reminder)) = self
            .settings
            .as_ref()
            .and_then(|settings| {
                settings
                    .providers()
                    .iter()
                    .find(|entry| entry.descriptor().supports_price)
                    .or_else(|| settings.providers().first())
            })
            .map(|entry| {
                (
                    entry.descriptor().id.clone(),
                    entry.descriptor().supports_price,
                    entry.cost_reminder(),
                )
            })
        else {
            return Err("no media provider is available".to_owned());
        };
        self.open_reminder_dialog(provider, supports_price, reminder, window, cx);
        Ok(())
    }

    fn filtered_models(
        &self,
    ) -> Vec<(
        &app::MediaProviderEntry,
        &app::ProviderModel,
        Option<app::MediaType>,
    )> {
        self.settings
            .iter()
            .flat_map(|settings| settings.providers())
            .filter(|entry| {
                self.selected_provider
                    .as_deref()
                    .is_none_or(|provider| entry.descriptor().id == provider)
            })
            .flat_map(|entry| {
                entry.descriptor().models.iter().filter_map(move |model| {
                    let media_type = model.model_type.media_type();
                    self.media_type
                        .is_none_or(|filter| media_type == Some(filter))
                        .then_some((entry, model, media_type))
                })
            })
            .collect()
    }

    fn render_table(
        &self,
        models: &[(
            &app::MediaProviderEntry,
            &app::ProviderModel,
            Option<app::MediaType>,
        )],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.settings.is_none() {
            return if self.error.is_some() {
                v_flex().into_any_element()
            } else {
                v_flex()
                    .p(cx.global::<AppTheme>().style.space.panel_padding)
                    .child(caption(t!("settings.editor.loading"), cx))
                    .into_any_element()
            };
        }
        let mut table = SimpleTable::new("media-models-table")
            .flush(true)
            .column(
                TableColumn::new("model", t!("models.text.table.model"))
                    .width(ColumnWidth::Flex(2.0)),
            )
            .column(
                TableColumn::new("provider", t!("models.text.table.provider"))
                    .width(ColumnWidth::Fixed(MEDIA_PROVIDER_COLUMN)),
            )
            .column(
                TableColumn::new("type", t!("models.media.type"))
                    .width(ColumnWidth::Fixed(MEDIA_TYPE_COLUMN)),
            )
            .column(
                TableColumn::new("status", t!("models.media.status"))
                    .width(ColumnWidth::Fixed(MEDIA_STATUS_COLUMN)),
            );
        for &(entry, model, media_type) in models {
            let provider = entry.descriptor().id.clone();
            let model_id = model.id.clone();
            let selected =
                self.selected_model
                    .as_ref()
                    .is_some_and(|(selected_provider, selected_model)| {
                        *selected_provider == provider && *selected_model == model_id
                    });
            let availability = model_availability(
                media_availability(
                    entry.is_ready(),
                    source_disabled(entry.source()),
                    !entry.missing_fields().is_empty(),
                ),
                media_type,
            );
            let status = availability_badge(availability);
            let status_details = media_status_tooltip(
                entry.descriptor(),
                entry.missing_fields(),
                entry.source(),
            );
            let status_cell = div()
                .id(SharedString::from(format!(
                    "media-model-status-{provider}-{model_id}"
                )))
                .min_w_0()
                .child(StatusBadge::new(status.0, status.1))
                .when_some(status_details, |cell, details| {
                    cell.tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(details.clone())
                            .build(window, cx)
                    })
                });
            let row = TableRow::new(format!("media-model-row-{provider}-{model_id}"))
                .cell(table_label_cell(
                    format!("media-model-name-{provider}-{model_id}"),
                    crate::i18n::model_display_name(&provider, &model.id, &model.label),
                ))
                .cell(table_label_cell(
                    format!("media-model-provider-{provider}-{model_id}"),
                    crate::i18n::provider_display_name(&provider, &entry.descriptor().label),
                ))
                .cell(
                    media_type
                        .map(media_type_label)
                        .unwrap_or_else(|| MISSING_VALUE.to_owned()),
                )
                .cell(status_cell)
                .selected(selected)
                .on_click(cx.listener({
                    let provider = provider.clone();
                    let model_id = model_id.clone();
                    move |this, _, _, cx| {
                        let selection = (provider.clone(), model_id.clone());
                        if this.selected_model.as_ref() != Some(&selection) {
                            this.selected_model = Some(selection);
                            this.detail_transition = detail_transition(true, cx);
                            cx.notify();
                        }
                    }
                }));
            table = table.row(row);
        }
        if self.media_type.is_none() {
            for entry in self
                .settings
                .iter()
                .flat_map(|settings| settings.providers())
            {
                let provider = entry.descriptor().id.clone();
                if !entry.descriptor().models.is_empty()
                    || self
                        .selected_provider
                        .as_deref()
                        .is_some_and(|selected| selected != provider.as_str())
                {
                    continue;
                }
                let selected = self.selected_provider.as_deref() == Some(provider.as_str())
                    && self.selected_model.is_none();
                let availability = media_availability(
                    entry.is_ready(),
                    source_disabled(entry.source()),
                    !entry.missing_fields().is_empty(),
                );
                let status = availability_badge(availability);
                let status_details = media_status_tooltip(
                    entry.descriptor(),
                    entry.missing_fields(),
                    entry.source(),
                );
                let status_cell = div()
                    .id(SharedString::from(format!(
                        "media-provider-status-{provider}"
                    )))
                    .min_w_0()
                    .child(StatusBadge::new(status.0, status.1))
                    .when_some(status_details, |cell, details| {
                        cell.tooltip(move |window, cx| {
                            gpui_kit::component::tooltip::Tooltip::new(details.clone())
                                .build(window, cx)
                        })
                    });
                let row = TableRow::new(format!("media-provider-row-{provider}"))
                    .cell(MISSING_VALUE.to_owned())
                    .cell(table_label_cell(
                        format!("media-provider-name-{provider}"),
                        crate::i18n::provider_display_name(
                            &provider,
                            &entry.descriptor().label,
                        ),
                    ))
                    .cell(MISSING_VALUE.to_owned())
                    .cell(status_cell)
                    .selected(selected)
                    .on_click(cx.listener({
                        let provider = provider.clone();
                        move |this, _, window, cx| {
                            if this.selected_provider.as_deref() != Some(provider.as_str())
                                || this.selected_model.is_some()
                            {
                                this.selected_provider = Some(provider.clone());
                                this.selected_model = None;
                                let index = this.provider_index();
                                this.provider_select.update(cx, |select, cx| {
                                    select.set_selected_index(index, window, cx);
                                });
                                this.detail_transition = detail_transition(true, cx);
                                cx.notify();
                            }
                        }
                    }));
                table = table.row(row);
            }
        }
        table
            .empty(
                EmptyState::new(
                    "media-models-empty",
                    Icon::new(concept(Concept::MediaModels)),
                    t!("models.media.empty"),
                )
                .variant(EmptyStateVariant::Compact),
            )
            .into_any_element()
    }

    fn render_provider_detail(
        &self,
        settings: &app::MediaProviderSettings,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let gap = theme.style.space.section_gap;
        let Some(provider) = self.selected_provider.as_deref() else {
            return Surface::new()
                .w_full()
                .gap(theme.style.space.control_gap)
                .child(SectionHeader::new(t!("models.media.detail")))
                .child(caption(t!("models.media.select_model"), cx))
                .into_any_element();
        };
        let Some(entry) = settings
            .providers()
            .iter()
            .find(|entry| entry.descriptor().id == provider)
        else {
            return v_flex().into_any_element();
        };
        let state = media_availability(
            entry.is_ready(),
            source_disabled(entry.source()),
            !entry.missing_fields().is_empty(),
        );
        let status = availability_badge(state);
        let source = source_badge(entry.source());
        let missing = missing_fields_label(entry.descriptor(), entry.missing_fields());
        let reason = source_reason(entry.source()).map(|reason| {
            let localized = crate::i18n::localize_error(reason);
            (localized.message, localized.external_quote)
        });
        let supports_balance = entry.descriptor().supports_balance;
        let balance = self
            .balance
            .as_ref()
            .filter(|(balance_provider, _)| balance_provider == provider)
            .map(|(_, balance)| balance);
        let balance_stale = self.balance_stale
            && self
                .balance
                .as_ref()
                .is_some_and(|(balance_provider, _)| balance_provider == provider);
        let mut status_value = v_flex().min_w_0().gap_0p5();
        status_value = status_value.child(StatusBadge::new(status.0, status.1));
        if !missing.is_empty() {
            status_value = status_value.child(caption(
                t!("models.media.missing_fields", fields = missing),
                cx,
            ));
        }
        if !supports_balance {
            status_value = status_value.child(caption(t!("models.media.balance_unsupported"), cx));
        }
        let mut items = vec![
            detail_item(
                t!("models.text.provider_id"),
                detail_text_value(
                    entry.descriptor().id.clone(),
                    TypographyRole::Code,
                    false,
                    cx,
                ),
                cx,
            ),
            detail_item(
                t!("models.text.table.provider"),
                detail_text_value(
                    crate::i18n::provider_display_name(
                        &entry.descriptor().id,
                        &entry.descriptor().label,
                    ),
                    TypographyRole::Body,
                    false,
                    cx,
                ),
                cx,
            ),
            detail_item(
                t!("models.media.source"),
                StatusBadge::new(source.0, source.1),
                cx,
            ),
        ];
        if let Some(plugin) = source_plugin_id(entry.source()) {
            items.push(detail_item(
                t!("models.media.source_plugin_id"),
                detail_text_value(plugin.to_owned(), TypographyRole::Code, false, cx),
                cx,
            ));
        }
        items.push(detail_item(t!("models.media.status"), status_value, cx));
        if let Some(balance) = balance_detail_item(balance, balance_stale, cx) {
            items.push(balance);
        }
        let mut detail = Surface::new()
            .w_full()
            .gap(gap)
            .child(SectionHeader::new(crate::i18n::provider_display_name(
                &entry.descriptor().id,
                &entry.descriptor().label,
            )))
            .child(detail_grid(&theme, items));
        if let Some((message, external)) = reason {
            let mut alert =
                InlineAlert::new("media-source-reason", message).tone(StatusTone::Warning);
            if let Some(external) = external {
                alert = alert.detail(external);
            }
            detail = detail.child(alert);
        }
        detail
            .child(self.render_provider_actions(entry, cx))
            .into_any_element()
    }

    fn render_provider_actions(
        &self,
        entry: &app::MediaProviderEntry,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let provider = entry.descriptor().id.clone();
        let provider_label = crate::i18n::provider_display_name(
            &provider,
            &entry.descriptor().label,
        );
        let ready = entry.is_ready();
        let supports_balance = entry.descriptor().supports_balance;
        let supports_price = entry.descriptor().supports_price;
        let requires_secret = entry.descriptor().requires_secret;
        let has_api_key = entry.has_api_key();
        let refresh_tooltip = if !ready {
            if !entry.missing_fields().is_empty() {
                Some(t!("models.media.configure_first").into_owned())
            } else {
                source_reason(entry.source())
                    .map(|reason| crate::i18n::localize_error(reason).message)
                    .or_else(|| Some(t!("models.media.configure_first").into_owned()))
            }
        } else if !supports_balance {
            Some(t!("models.media.balance_unsupported").into_owned())
        } else {
            None
        };
        let rebind_actions = if source_disabled(entry.source()) {
            self.plugin_rebind_choices
                .iter()
                .filter(|choice| choice.provider_id.as_str() == provider.as_str())
                .cloned()
                .map(|choice| {
                    let provider = provider.clone();
                    let provider_label = provider_label.clone();
                    action_button(
                        format!("media-rebind-{}-{}", provider, choice.plugin.as_str()),
                        true,
                        cx,
                    )
                    .label(t!(
                        "models.media.rebind_action",
                        plugin = choice.plugin_name.clone()
                    ))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_rebind_provider(
                            provider.clone(),
                            provider_label.clone(),
                            choice.clone(),
                            window,
                            cx,
                        );
                    }))
                    .into_any_element()
                })
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        let clear = (requires_secret && has_api_key).then(|| {
            let provider = provider.clone();
            let label = provider_label.clone();
            action_button("media-clear-credential", true, cx)
                .outline()
                .danger()
                .label(t!("models.media.clear_credential"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_clear_credential(provider.clone(), label.clone(), window, cx);
                }))
        });
        let delete = entry.is_plugin_sourced().then(|| {
            let provider = provider.clone();
            let label = provider_label.clone();
            action_button("media-delete-provider", true, cx)
                .outline()
                .danger()
                .label(t!("models.media.delete_action"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_delete_provider(provider.clone(), label.clone(), window, cx);
                }))
        });
        let mut destructive_actions: Vec<AnyElement> = Vec::new();
        if let Some(clear) = clear {
            destructive_actions.push(clear.into_any_element());
        }
        if let Some(delete) = delete {
            destructive_actions.push(delete.into_any_element());
        }
        let normal_actions = FormActions::new().secondary(
            h_flex()
                .items_center()
                .gap(theme.style.space.control_gap)
                .flex_wrap()
                .children(rebind_actions)
                .child(
                    action_button("media-configure", true, cx)
                        .label(t!("models.media.configure"))
                        .on_click(cx.listener({
                            let provider = provider.clone();
                            move |this, _, window, cx| {
                                this.open_configure_dialog(provider.clone(), window, cx);
                            }
                        })),
                )
                .child(
                    action_button("media-balance-refresh", ready && supports_balance, cx)
                        .when_some(refresh_tooltip, |button, tooltip| button.tooltip(tooltip))
                        .label(t!("models.media.refresh_balance"))
                        .on_click(cx.listener({
                            let provider = provider.clone();
                            move |this, _, _, cx| this.refresh_balance(provider.clone(), cx)
                        })),
                )
                .child(
                    action_button("media-reminder", true, cx)
                        .label(t!("models.media.cost_reminder"))
                        .on_click(cx.listener({
                            let provider = provider.clone();
                            let reminder = entry.cost_reminder();
                            move |this, _, window, cx| {
                                this.open_reminder_dialog(
                                    provider.clone(),
                                    supports_price,
                                    reminder.clone(),
                                    window,
                                    cx,
                                );
                            }
                        })),
                ),
        );
        let mut actions = v_flex()
            .w_full()
            .gap(theme.style.space.control_gap)
            .child(normal_actions);
        if !destructive_actions.is_empty() {
            actions = actions.child(
                v_flex()
                    .w_full()
                    .gap(theme.style.space.control_gap)
                    .pt(theme.style.space.control_gap)
                    .border_t(theme.style.border.divider_width)
                    .border_color(theme.border_hairline())
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_end()
                            .gap(theme.style.space.control_gap)
                            .flex_wrap()
                            .children(destructive_actions),
                    ),
            );
        }
        div()
            .w_full()
            .pt(theme.style.space.control_gap)
            .border_t(theme.style.border.divider_width)
            .border_color(theme.border_hairline())
            .child(actions)
            .into_any_element()
    }

    fn render_detail(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let gap = theme.style.space.section_gap;
        let Some(settings) = self.settings.as_ref() else {
            return v_flex().into_any_element();
        };
        let Some((provider, model_id)) = self.selected_model.as_ref() else {
            return self.render_provider_detail(settings, cx);
        };
        let Some(entry) = settings
            .providers()
            .iter()
            .find(|entry| entry.descriptor().id == *provider)
        else {
            return v_flex().into_any_element();
        };
        let Some(model) = entry
            .descriptor()
            .models
            .iter()
            .find(|model| model.id == *model_id)
        else {
            return v_flex().into_any_element();
        };
        let media_type = model.model_type.media_type();
        let media_type_missing = media_type.is_none();
        let ready = entry.is_ready();
        let entry_state = media_availability(
            ready,
            source_disabled(entry.source()),
            !entry.missing_fields().is_empty(),
        );
        let availability = model_availability(entry_state, media_type);
        let status = availability_badge(availability);
        let source = source_badge(entry.source());
        let missing = missing_fields_label(entry.descriptor(), entry.missing_fields());
        let reason = source_reason(entry.source()).map(|reason| {
            let localized = crate::i18n::localize_error(reason);
            (localized.message, localized.external_quote)
        });
        let supports_balance = entry.descriptor().supports_balance;
        let balance = self
            .balance
            .as_ref()
            .filter(|(balance_provider, _)| balance_provider == provider)
            .map(|(_, balance)| balance);
        let balance_stale = self.balance_stale
            && self
                .balance
                .as_ref()
                .is_some_and(|(balance_provider, _)| balance_provider == provider);
        let mut status_value = v_flex().min_w_0().gap_0p5();
        status_value = status_value.child(StatusBadge::new(status.0, status.1));
        if !missing.is_empty() {
            status_value = status_value.child(caption(
                t!("models.media.missing_fields", fields = missing.clone()),
                cx,
            ));
        }
        if !supports_balance {
            status_value = status_value.child(caption(t!("models.media.balance_unsupported"), cx));
        }
        let mut items = vec![
            detail_item(
                t!("models.text.model_id"),
                detail_text_value(model.id.clone(), TypographyRole::Code, false, cx),
                cx,
            ),
            detail_item(
                t!("models.text.provider_id"),
                detail_text_value(
                    entry.descriptor().id.clone(),
                    TypographyRole::Code,
                    false,
                    cx,
                ),
                cx,
            ),
            detail_item(
                t!("models.text.table.provider"),
                detail_text_value(
                    crate::i18n::provider_display_name(
                        &entry.descriptor().id,
                        &entry.descriptor().label,
                    ),
                    TypographyRole::Body,
                    false,
                    cx,
                ),
                cx,
            ),
            detail_item(
                t!("models.media.type"),
                detail_text_value(
                    media_type
                        .map(media_type_label)
                        .unwrap_or_else(|| MISSING_VALUE.to_owned()),
                    TypographyRole::Body,
                    media_type_missing,
                    cx,
                ),
                cx,
            ),
            detail_item(
                t!("models.media.source"),
                StatusBadge::new(source.0, source.1),
                cx,
            ),
        ];
        if let Some(plugin) = source_plugin_id(entry.source()) {
            items.push(detail_item(
                t!("models.media.source_plugin_id"),
                detail_text_value(plugin.to_owned(), TypographyRole::Code, false, cx),
                cx,
            ));
        }
        items.push(detail_item(t!("models.media.status"), status_value, cx));
        if let Some(balance) = balance_detail_item(balance, balance_stale, cx) {
            items.push(balance);
        }
        let mut detail = Surface::new()
            .w_full()
            .gap(gap)
            .child(SectionHeader::new(crate::i18n::model_display_name(
                provider,
                &model.id,
                &model.label,
            )))
            .child(detail_grid(&theme, items));
        if let Some((message, external)) = reason {
            let mut alert =
                InlineAlert::new("media-source-reason", message).tone(StatusTone::Warning);
            if let Some(external) = external {
                alert = alert.detail(external);
            }
            detail = detail.child(alert);
        }
        if media_type == Some(app::MediaType::Audio) {
            detail = detail.child(caption(t!("models.media.audio_wav_only"), cx));
        }
        detail
            .child(self.render_provider_actions(entry, cx))
            .into_any_element()
    }

    fn render_page(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let models = self.filtered_models();
        let model_count = models.len();
        let provider_filter = SelectField::new(&self.provider_select)
            .accessibility_label(t!("models.text.table.provider").into_owned())
            .w_full();
        let type_filter = SegmentedControl::new("media-type-filter", self.media_type)
            .with_size(theme.style.default_size)
            .item(SegmentedItem::text(None, t!("models.media.type.all")))
            .item(SegmentedItem::text(
                Some(app::MediaType::Image),
                t!("models.media.type.image"),
            ))
            .item(SegmentedItem::text(
                Some(app::MediaType::Video),
                t!("models.media.type.video"),
            ))
            .item(SegmentedItem::text(
                Some(app::MediaType::Audio),
                t!("models.media.type.audio"),
            ))
            .on_change(cx.listener(|this, media_type, _, cx| {
                let previous = this.selected_model.clone();
                this.media_type = *media_type;
                this.sync_selection();
                if this.selected_model != previous {
                    this.detail_transition = detail_transition(this.selected_model.is_some(), cx);
                }
                cx.notify();
            }));
        let toolbar = h_flex()
            .w_full()
            .min_w_0()
            .items_center()
            .justify_between()
            .gap(theme.style.space.control_gap)
            .child(
                div()
                    .w(theme.style.layout.reading_width * 0.32)
                    .min_w_0()
                    .child(provider_filter),
            )
            .child(div().flex_shrink_0().child(type_filter));
        let add_provider = action_button("media-add-provider", true, cx)
            .primary()
            .label(t!("models.media.add_provider"))
            .on_click(cx.listener(|this, _, window, cx| {
                this.open_add_provider(window, cx);
            }));
        let mut page = v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.layout.section_gap)
            .child(page_header(
                t!("settings.section.media_models"),
                Some(caption(localize_count("models.count", model_count), cx).into_any_element()),
                Some(add_provider.into_any_element()),
                cx,
            ));
        if let Some(notice) = self.notice.clone() {
            page = page
                .child(InlineAlert::new("media-models-notice", notice).tone(StatusTone::Success));
        }
        if let Some(error) = self.error.as_ref() {
            let localized = crate::i18n::localize_error(error);
            let mut alert =
                InlineAlert::new("media-models-error", localized.message).tone(StatusTone::Danger);
            if let Some(detail) = localized.external_quote {
                alert = alert.detail(detail);
            }
            page = page.child(alert);
        }
        page = page
            .child(
                Surface::new()
                    .padding(Pixels::ZERO)
                    .child(div().p(theme.style.space.panel_padding).child(toolbar))
                    .child(self.render_table(&models, cx)),
            )
            .child(content_swap(
                self.render_detail(cx),
                self.detail_transition,
                window,
                cx,
            ));
        if let Some(settings) = self
            .settings
            .as_ref()
            .filter(|settings| !settings.legacy_providers().is_empty())
        {
            let mut rows = v_flex()
                .w_full()
                .min_w_0()
                .gap(theme.style.space.control_gap);
            for provider in settings.legacy_providers() {
                let file_name = provider.file_name().to_owned();
                let handler_file = file_name.clone();
                let provider_id = provider
                    .provider()
                    .map(str::to_owned)
                    .unwrap_or_else(|| t!("models.media.legacy_provider_unknown").into_owned());
                let provider_muted = provider.provider().is_none();
                let sha256_short = truncate_sha256(provider.sha256());
                let config_keys = format_legacy_config_keys(provider.config_keys());
                let config_keys_muted = provider.config_keys().is_empty();
                let metadata = h_flex()
                    .w_full()
                    .min_w_0()
                    .flex_wrap()
                    .gap(theme.style.space.panel_padding)
                    .px(theme.style.space.panel_padding)
                    .pb(theme.style.space.control_gap)
                    .child(detail_item(
                        t!("models.media.legacy_provider_id"),
                        detail_text_value(provider_id, TypographyRole::Code, provider_muted, cx),
                        cx,
                    ))
                    .child(detail_item(
                        t!("models.media.legacy_sha256"),
                        detail_text_value(sha256_short, TypographyRole::Code, false, cx),
                        cx,
                    ))
                    .child(detail_item(
                        t!("models.media.legacy_config_keys"),
                        detail_text_value(config_keys, TypographyRole::Code, config_keys_muted, cx),
                        cx,
                    ));
                rows = rows.child(
                    v_flex()
                        .w_full()
                        .min_w_0()
                        .child(
                            Row::new(format!("legacy-provider-{file_name}"))
                                .label(file_name.clone())
                                .trailing(
                                    action_button(
                                        format!("legacy-provider-delete-{file_name}"),
                                        true,
                                        cx,
                                    )
                                    .outline()
                                    .danger()
                                    .label(t!("models.media.legacy_delete_action"))
                                    .on_click(cx.listener({
                                        let file_name = handler_file;
                                        move |this, _, window, cx| {
                                            this.open_legacy_delete(file_name.clone(), window, cx);
                                        }
                                    })),
                                ),
                        )
                        .child(metadata),
                );
            }
            page = page.child(
                Surface::new()
                    .w_full()
                    .gap(theme.style.space.section_gap)
                    .child(SectionHeader::new(t!("models.media.legacy_title")))
                    .child(
                        InlineAlert::new(
                            "legacy-providers-guidance",
                            t!("models.media.legacy_guidance"),
                        )
                        .tone(StatusTone::Info),
                    )
                    .child(rows),
            );
        }
        page.into_any_element()
    }
}

impl Render for MediaModelsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.render_page(window, cx)
    }
}

#[cfg(test)]
mod tests {
    extern crate gpui_kit as gpui;

    use std::collections::BTreeSet;
    use std::time::Duration;

    use app::test_support::TestAppHarness;
    use app::{ModelConfig, Protocol, ProviderConfig, TextProviderChange};
    use gpui_kit::base::test_support::texts;
    use gpui_kit::component::{Root, WindowExt as _};
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AppContext as _, ScrollDelta, TestAppContext, VisualTestContext, point, px, size,
    };
    use theme::{ThemePreference, ThemeRegistry};

    use serde_json::json;

    use super::{
        AddProviderBody, DiscoveredModels, HeaderProblem, MediaAvailability, MediaModelsPage,
        RuleNumberError, TextModelsPage, add_provider_body, add_provider_choice_status,
        default_text_model, format_legacy_config_keys, media_availability, media_status_tooltip,
        model_availability, parse_cost_reminder_amount, parse_request_headers, parse_rule_number,
        reserved_rule_field, rule_number_bounds_hint, selected_discovered_count,
        selected_discovered_toggle, short_digest, source_disabled, truncate_sha256,
        valid_api_key_header,
    };
    use crate::design::StatusTone;
    use crate::state::AppState;

    fn pump(runtime: &tokio::runtime::Runtime, window: &mut VisualTestContext, rounds: usize) {
        for _ in 0..rounds {
            window.run_until_parked();
            runtime.block_on(async {
                tokio::time::sleep(Duration::from_millis(5)).await;
            });
        }
        window.run_until_parked();
    }

    fn wait_until(
        runtime: &tokio::runtime::Runtime,
        window: &mut VisualTestContext,
        condition: impl Fn(&mut VisualTestContext) -> bool,
    ) {
        for _ in 0..600 {
            pump(runtime, window, 1);
            if condition(window) {
                return;
            }
        }
        panic!("condition not reached");
    }

    fn page_loaded(window: &mut VisualTestContext, page: &gpui_kit::Entity<MediaModelsPage>) -> bool {
        window.update(|_, cx| page.read(cx).settings.is_some())
    }

    fn test_provider(id: &str) -> ProviderConfig {
        ProviderConfig::new(
            id,
            "https://example.com/v1".parse().expect("url"),
            Protocol::OpenAiCompletions,
        )
        .with_label(id)
        .with_models(vec![ModelConfig::new("model-a", "Model A")])
    }

    #[gpui_kit::test]
    fn confirmed_provider_delete_updates_the_page_and_store(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        let handle = harness.handle();
        runtime.block_on(async {
            let settings = handle
                .text_provider_settings()
                .await
                .expect("text providers");
            handle
                .apply_text_provider_settings(
                    settings.revision().clone(),
                    TextProviderChange::Upsert {
                        config: test_provider("colab-client"),
                        api_key: None,
                    },
                )
                .await
                .expect("seed provider");
        });
        cx.update(|cx| {
            cx.set_reduce_motion(true);
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
        });
        let mut page_slot = None;
        let (_, window) = cx.add_window_view(|window, cx| {
            let app_state = cx.new(|cx| AppState::new(handle.clone(), cx));
            let page = cx.new(|cx| TextModelsPage::new(app_state, window, cx));
            page_slot = Some(page.clone());
            Root::new(page, window, cx)
        });
        let page = page_slot.expect("text models page");
        pump(&runtime, window, 10);
        window.update(|window, cx| {
            window.render_frame(cx);
            page.update(cx, |page, cx| {
                page.snapshot_open_provider_editor(window, cx)
            })
            .expect("provider editor");
        });
        pump(&runtime, window, 5);
        window.update(|window, cx| {
            window.render_frame(cx);
            window.click("text-provider-delete", cx);
        });
        pump(&runtime, window, 10);
        window.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.has_active_dialog(cx), "delete confirmation is open");
            window.click("text-provider-delete-primary", cx);
        });
        wait_until(&runtime, window, |window| {
            window.update(|_, cx| {
                page.read(cx)
                    .settings
                    .as_ref()
                    .is_some_and(|settings| settings.providers().is_empty())
            })
        });
        let stored = runtime
            .block_on(handle.text_provider_settings())
            .expect("text providers");
        assert!(
            stored.providers().is_empty(),
            "store still lists the deleted provider"
        );
        window.update(|_, cx| {
            let settings = page.read(cx).settings.as_ref().expect("page settings");
            assert!(
                settings.providers().is_empty(),
                "page still lists the deleted provider"
            );
        });
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[gpui_kit::test]
    fn text_provider_editor_scrolls_overflowing_form_under_pinned_actions(cx: &mut TestAppContext) {
        let _locale = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        let handle = harness.handle();
        runtime.block_on(async {
            let settings = handle
                .text_provider_settings()
                .await
                .expect("text providers");
            handle
                .apply_text_provider_settings(
                    settings.revision().clone(),
                    TextProviderChange::Upsert {
                        config: test_provider("snapshot-provider"),
                        api_key: Some("snapshot-key".to_owned()),
                    },
                )
                .await
                .expect("seed provider");
        });
        cx.update(|cx| {
            cx.set_reduce_motion(true);
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
        });
        let mut page_slot = None;
        let (_, window) = cx.add_window_view(|window, cx| {
            let app_state = cx.new(|cx| AppState::new(handle.clone(), cx));
            let page = cx.new(|cx| TextModelsPage::new(app_state, window, cx));
            page_slot = Some(page.clone());
            Root::new(page, window, cx)
        });
        let page = page_slot.expect("text models page");
        window.simulate_resize(size(px(960.), px(700.)));
        pump(&runtime, window, 10);
        window.update(|window, cx| {
            window.render_frame(cx);
            page.update(cx, |page, cx| {
                page.snapshot_open_provider_editor(window, cx)
            })
            .expect("provider editor");
        });
        pump(&runtime, window, 5);
        let (footer_before, fetch_before) = window.update(|window, cx| {
            window.render_frame(cx);
            let footer = [
                window.find("text-provider-delete").bounds().origin,
                window.find("text-provider-editor-cancel").bounds().origin,
                window.find("text-provider-editor-primary").bounds().origin,
            ];
            let fetch = texts(window)
                .into_iter()
                .find(|text| text.text() == "Fetch models")
                .expect("the fetch models label is laid out")
                .bounds();
            (footer, fetch)
        });
        window.update(|window, cx| {
            window.scroll(
                (gpui_kit::ElementId::from("text-provider-editor"), "body"),
                ScrollDelta::Pixels(point(px(0.), px(-10000.))),
                cx,
            );
        });
        pump(&runtime, window, 3);
        let (footer_after, fetch_after, body_bounds) = window.update(|window, cx| {
            window.render_frame(cx);
            let footer = [
                window.find("text-provider-delete").bounds().origin,
                window.find("text-provider-editor-cancel").bounds().origin,
                window.find("text-provider-editor-primary").bounds().origin,
            ];
            let fetch = texts(window)
                .into_iter()
                .find(|text| text.text() == "Fetch models")
                .expect("the fetch models label stays laid out after scrolling")
                .bounds();
            let body = window
                .find((gpui_kit::ElementId::from("text-provider-editor"), "body"))
                .bounds();
            (footer, fetch, body)
        });
        assert!(
            fetch_after.top() < fetch_before.top(),
            "the overflowing provider editor body scrolls to its lower fields"
        );
        assert!(fetch_after.top() >= body_bounds.top());
        assert!(fetch_after.bottom() <= body_bounds.bottom() + px(1.));
        assert_eq!(footer_after, footer_before);
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[gpui_kit::test]
    fn media_provider_delete_confirms_before_clearing(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        let handle = harness.handle();
        runtime.block_on(async {
            let installed = harness
                .install_plugin_fixture("example.media")
                .await
                .expect("plugin");
            let media = handle
                .media_provider_settings()
                .await
                .expect("media providers");
            handle
                .apply_media_provider_settings(
                    media.revision().clone(),
                    app::MediaProviderChange::SelectPlugin {
                        provider: "example-media".to_owned(),
                        plugin: installed.plugin().clone(),
                        package_digest: installed.digest().to_hex(),
                    },
                )
                .await
                .expect("select plugin");
            let media = handle
                .media_provider_settings()
                .await
                .expect("media providers");
            handle
                .apply_media_provider_settings(
                    media.revision().clone(),
                    app::MediaProviderChange::Configure {
                        provider: "example-media".to_owned(),
                        settings: serde_json::Map::new(),
                        api_key: Some("sk-ui-delete".to_owned()),
                        confirm_loopback: false,
                    },
                )
                .await
                .expect("configure provider");
        });
        cx.update(|cx| {
            cx.set_reduce_motion(true);
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
        });
        let mut page_slot = None;
        let (_, window) = cx.add_window_view(|window, cx| {
            let app_state = cx.new(|cx| AppState::new(handle.clone(), cx));
            let page = cx.new(|cx| MediaModelsPage::new(app_state, window, cx));
            page_slot = Some(page.clone());
            Root::new(page, window, cx)
        });
        let page = page_slot.expect("media models page");
        wait_until(&runtime, window, |window| page_loaded(window, &page));
        window.update(|window, cx| {
            window.render_frame(cx);
            window.click("media-model-row-example-media-example-image", cx);
        });
        pump(&runtime, window, 5);
        window.update(|window, cx| {
            window.render_frame(cx);
            window.click("media-delete-provider", cx);
        });
        pump(&runtime, window, 10);
        window.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.has_active_dialog(cx), "delete confirmation is open");
            window.click("media-provider-delete-cancel", cx);
        });
        pump(&runtime, window, 10);
        let stored = runtime
            .block_on(handle.media_provider_settings())
            .expect("media providers");
        assert!(
            stored
                .providers()
                .iter()
                .any(|entry| entry.descriptor().id == "example-media")
        );
        assert_eq!(
            harness.credentials().value("media-provider:example-media"),
            Some("sk-ui-delete".to_owned())
        );
        window.update(|window, cx| {
            window.render_frame(cx);
            window.click("media-delete-provider", cx);
        });
        pump(&runtime, window, 10);
        window.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.has_active_dialog(cx), "delete confirmation is open");
            window.click("media-provider-delete-primary", cx);
        });
        wait_until(&runtime, window, |window| {
            window.update(|_, cx| {
                page.read(cx).settings.as_ref().is_some_and(|settings| {
                    settings
                        .providers()
                        .iter()
                        .all(|entry| entry.descriptor().id != "example-media")
                })
            })
        });
        let stored = runtime
            .block_on(handle.media_provider_settings())
            .expect("media providers");
        assert!(
            stored
                .providers()
                .iter()
                .all(|entry| entry.descriptor().id != "example-media")
        );
        assert_eq!(
            harness.credentials().value("media-provider:example-media"),
            None
        );
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[gpui_kit::test]
    fn media_provider_rebind_confirmation_switches_the_plugin_source(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        let handle = harness.handle();
        let installed = runtime.block_on(async {
            let installed = harness
                .install_plugin_fixture("example.media")
                .await
                .expect("plugin");
            let settings = handle.settings().await.expect("settings");
            let patch = app::SettingsPatch::default().with_path(
                vec![
                    "settings".to_owned(),
                    "mediaProviderConfigs".to_owned(),
                    "example-media".to_owned(),
                ],
                json!({
                    "source": {
                        "kind": "plugin",
                        "plugin": "example.ghost",
                        "provider": "example-media",
                        "digest": "0".repeat(64)
                    },
                    "region": "global",
                    "apiKeyRef": "media-provider:example-media"
                }),
            );
            handle
                .update_settings(settings.revision().clone(), patch)
                .await
                .expect("seed disabled source");
            installed
        });
        cx.update(|cx| {
            cx.set_reduce_motion(true);
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
        });
        let mut page_slot = None;
        let (_, window) = cx.add_window_view(|window, cx| {
            let app_state = cx.new(|cx| AppState::new(handle.clone(), cx));
            let page = cx.new(|cx| MediaModelsPage::new(app_state, window, cx));
            page_slot = Some(page.clone());
            Root::new(page, window, cx)
        });
        let page = page_slot.expect("media models page");
        wait_until(&runtime, window, |window| page_loaded(window, &page));
        window.update(|window, cx| {
            window.render_frame(cx);
            window.click("media-provider-row-example-media", cx);
        });
        pump(&runtime, window, 5);
        window.update(|window, cx| {
            window.render_frame(cx);
            window.click("media-rebind-example-media-example.media", cx);
        });
        pump(&runtime, window, 10);
        window.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.has_active_dialog(cx), "rebind confirmation is open");
            window.click("media-provider-rebind-cancel", cx);
        });
        pump(&runtime, window, 10);
        let stored_settings = || -> serde_json::Value {
            serde_json::from_str(
                &std::fs::read_to_string(handle.storage_paths().data().join("settings.json"))
                    .expect("settings file"),
            )
            .expect("settings json")
        };
        let unchanged = stored_settings();
        assert_eq!(
            unchanged["settings"]["mediaProviderConfigs"]["example-media"]["source"]["plugin"],
            json!("example.ghost")
        );
        window.update(|window, cx| {
            window.render_frame(cx);
            window.click("media-rebind-example-media-example.media", cx);
        });
        pump(&runtime, window, 10);
        window.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.has_active_dialog(cx), "rebind confirmation is open");
            window.click("media-provider-rebind-primary", cx);
        });
        wait_until(&runtime, window, |window| {
            window.update(|_, cx| {
                page.read(cx).settings.as_ref().is_some_and(|settings| {
                    settings.providers().iter().any(|entry| {
                        entry.descriptor().id == "example-media"
                            && matches!(entry.source(), app::MediaProviderSource::Plugin { .. })
                    })
                })
            })
        });
        let stored = stored_settings();
        let config = &stored["settings"]["mediaProviderConfigs"]["example-media"];
        assert_eq!(config["source"]["plugin"], json!("example.media"));
        assert_eq!(
            config["source"]["digest"],
            json!(installed.digest().to_hex())
        );
        assert_eq!(config["region"], json!("global"));
        assert_eq!(
            config["apiKeyRef"],
            json!("media-provider:example-media")
        );
        let media = runtime
            .block_on(handle.media_provider_settings())
            .expect("media providers");
        let entry = media
            .providers()
            .iter()
            .find(|entry| entry.descriptor().id == "example-media")
            .expect("rebound provider");
        assert!(matches!(
            entry.source(),
            app::MediaProviderSource::Plugin { .. }
        ));
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[test]
    fn api_keys_use_http_header_characters() {
        assert!(valid_api_key_header("secret-123"));
        assert!(!valid_api_key_header("secret\nother"));
        assert!(!valid_api_key_header("密钥"));
    }

    #[test]
    fn rule_labels_prefer_localized_title_keys_and_missing_fields_are_localized() {
        let _guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::ZhCn, None);
        let titled = json!({
            "field": "baseUrl",
            "type": "input",
            "label": "Raw label",
            "titleKey": "providers.rules.volcengine.baseUrl"
        });
        assert_eq!(super::rule_label(&titled, "baseUrl"), "Base URL");
        let plugin_rule = json!({
            "field": "watermark",
            "type": "boolean",
            "label": "Watermark"
        });
        assert_eq!(super::rule_label(&plugin_rule, "watermark"), "水印");
        let custom_rule = json!({
            "field": "customField",
            "type": "input",
            "label": "Custom label"
        });
        assert_eq!(
            super::rule_label(&custom_rule, "customField"),
            "Custom label"
        );
        let mut descriptor = app::ProviderDescriptor::new("test", "Test", "1.0.0");
        descriptor.rules = vec![json!({
            "field": "region",
            "type": "select",
            "label": "Region",
            "options": [
                { "value": "global", "label": "Global" },
                { "value": "eu", "label": "Europe" }
            ]
        })];
        assert_eq!(
            super::missing_fields_label(&descriptor, &["apiKey".to_owned(), "region".to_owned()]),
            "API 密钥, 区域"
        );
        let option = &descriptor.rules[0]["options"][0];
        assert_eq!(super::rule_option_label("region", option), "全球");
    }

    #[test]
    fn header_lines_reject_missing_names_and_duplicates() {
        assert!(matches!(
            parse_request_headers("X-Trace: 1\n: 2"),
            Err(HeaderProblem::EmptyName)
        ));
        assert!(matches!(
            parse_request_headers("X-Trace: 1\nx-trace: 2"),
            Err(HeaderProblem::DuplicateName)
        ));
        assert!(matches!(
            parse_request_headers("Bad Name: 1"),
            Err(HeaderProblem::InvalidName)
        ));
        assert_eq!(
            parse_request_headers("X-Trace: 1\nX-Env: prod").map(|headers| headers.len()),
            Ok(2)
        );
    }

    #[test]
    fn discovered_selection_counts_only_listed_models() {
        let models = vec![
            app::DiscoveredModel::new("a", "A"),
            app::DiscoveredModel::new("b", "B"),
        ];
        let selected = BTreeSet::from(["a".to_owned(), "gone".to_owned()]);
        assert_eq!(selected_discovered_count(&models, &selected), 1);
        assert_eq!(
            selected_discovered_count(&models, &BTreeSet::from(["a".to_owned(), "b".to_owned()])),
            2
        );
    }

    #[test]
    fn discovered_selection_toggles_by_domain_id() {
        let mut selected = BTreeSet::new();
        assert!(selected_discovered_toggle(&mut selected, "model-a"));
        assert!(selected.contains("model-a"));
        assert!(!selected_discovered_toggle(&mut selected, "model-a"));
        assert!(!selected.contains("model-a"));
    }

    #[test]
    fn default_text_model_matches_resolution_order_and_saved_override() {
        let empty = ProviderConfig::new(
            "empty",
            "https://example.com/v1".parse().expect("url"),
            Protocol::OpenAiCompletions,
        );
        let first = ProviderConfig::new(
            "first",
            "https://example.com/v1".parse().expect("url"),
            Protocol::OpenAiCompletions,
        )
        .with_models(vec![
            ModelConfig::new("model-a", "Model A"),
            ModelConfig::new("model-b", "Model B"),
        ]);
        let duplicate = test_provider("first")
            .with_models(vec![ModelConfig::new("duplicate-only", "Duplicate")]);
        let later = test_provider("later");
        let providers = [&empty, &first, &duplicate, &later];
        assert_eq!(
            default_text_model(providers.iter().copied(), None),
            Some(("first", "model-a"))
        );
        assert_eq!(
            default_text_model([&empty, &later], None),
            Some(("later", "model-a"))
        );
        assert_eq!(
            default_text_model(providers.iter().copied(), Some(("first", "model-b"))),
            Some(("first", "model-b"))
        );
        assert_eq!(
            default_text_model(providers.iter().copied(), Some(("later", "model-a"))),
            Some(("later", "model-a"))
        );
        assert_eq!(
            default_text_model(providers.iter().copied(), Some(("first", "duplicate-only"))),
            Some(("first", "model-a"))
        );
        assert_eq!(
            default_text_model(providers.iter().copied(), Some(("gone", "model-a"))),
            Some(("first", "model-a"))
        );
        assert_eq!(default_text_model([&empty], None), None);
    }

    #[gpui_kit::test]
    fn discovered_checkbox_click_toggles_selection_once(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        let handle = harness.handle();
        cx.update(|cx| {
            cx.set_reduce_motion(true);
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
        });
        let mut view_slot = None;
        let (_, window) = cx.add_window_view(|window, cx| {
            let app_state = cx.new(|cx| AppState::new(handle.clone(), cx));
            let discovered = cx.new(|cx| {
                let mut discovered = DiscoveredModels::new(app_state, cx);
                discovered.models = vec![app::DiscoveredModel::new("model-a", "Model A")];
                discovered.selected.insert("model-a".to_owned());
                discovered.fetched = true;
                discovered
            });
            view_slot = Some(discovered.clone());
            Root::new(discovered, window, cx)
        });
        let discovered = view_slot.expect("discovered models view");
        pump(&runtime, window, 5);
        window.update(|window, cx| {
            window.render_frame(cx);
            window.click("text-discovered-model-a", cx);
        });
        window.update(|_, cx| {
            assert!(!discovered.read(cx).selected.contains("model-a"));
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            window.click("text-discovered-model-a", cx);
        });
        window.update(|_, cx| {
            assert!(discovered.read(cx).selected.contains("model-a"));
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            window.click("text-discovered-row-model-a", cx);
        });
        window.update(|_, cx| {
            assert!(!discovered.read(cx).selected.contains("model-a"));
        });
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[test]
    fn rule_number_bounds_hint_covers_one_or_both_bounds() {
        let _guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        assert_eq!(
            rule_number_bounds_hint(Some(1.0), Some(60.0)).as_deref(),
            Some("Enter a number between 1 and 60.")
        );
        assert_eq!(
            rule_number_bounds_hint(Some(1.0), None).as_deref(),
            Some("Enter a number no less than 1.")
        );
        assert_eq!(
            rule_number_bounds_hint(None, Some(60.0)).as_deref(),
            Some("Enter a number no greater than 60.")
        );
        assert_eq!(rule_number_bounds_hint(None, None), None);
    }

    #[test]
    fn cost_reminder_amount_errors_use_the_cost_reminder_message() {
        let _guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        assert!(matches!(parse_cost_reminder_amount(" 30 "), Ok(value) if value == 30.0));
        assert!(matches!(parse_cost_reminder_amount("0"), Ok(value) if value == 0.0));
        let expected = crate::i18n::localize_code(
            "providers.invalid_cost_reminder",
            &serde_json::Map::new(),
        );
        for invalid in ["-1", "nan", "inf", "12x"] {
            let error = parse_cost_reminder_amount(invalid).expect_err("invalid amount");
            assert_eq!(error.to_string(), expected);
        }
    }

    #[test]
    fn media_status_tooltip_explains_missing_fields_and_disabled_sources() {
        let _guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let descriptor = app::ProviderDescriptor::new("provider", "Provider", "1.0.0");
        assert_eq!(
            media_status_tooltip(&descriptor, &[], &app::MediaProviderSource::Builtin),
            None
        );
        let missing = media_status_tooltip(
            &descriptor,
            &["apiKey".to_owned()],
            &app::MediaProviderSource::Builtin,
        );
        assert_eq!(missing.as_deref(), Some("Missing: API key"));
        let disabled = app::MediaProviderSource::Unavailable {
            reason: app::AppError::new(app::ErrorCode::from_static("providers.source_disabled")),
        };
        let tooltip = media_status_tooltip(&descriptor, &[], &disabled).expect("source tooltip");
        assert!(tooltip.contains("source for this provider is disabled"));
    }

    #[test]
    fn number_rules_require_finite_values_inside_bounds() {
        assert_eq!(parse_rule_number("", false, None, None), Ok(None));
        assert_eq!(
            parse_rule_number("", true, None, None),
            Err(RuleNumberError::Required)
        );
        assert_eq!(
            parse_rule_number("many", false, None, None),
            Err(RuleNumberError::NotANumber)
        );
        assert_eq!(
            parse_rule_number("inf", false, None, None),
            Err(RuleNumberError::NotANumber)
        );
        assert_eq!(
            parse_rule_number(" 30 ", false, Some(1.0), Some(60.0)),
            Ok(Some(30.0))
        );
        assert_eq!(
            parse_rule_number("0", false, Some(1.0), Some(60.0)),
            Err(RuleNumberError::OutsideRange(1.0, 60.0))
        );
        assert_eq!(
            parse_rule_number("90", false, None, Some(60.0)),
            Err(RuleNumberError::AboveMaximum(60.0))
        );
        assert_eq!(
            parse_rule_number("-1", false, Some(0.0), None),
            Err(RuleNumberError::BelowMinimum(0.0))
        );
    }

    #[test]
    fn provider_availability_follows_source_configuration_and_schema() {
        assert_eq!(
            media_availability(true, false, false),
            MediaAvailability::Ready
        );
        assert_eq!(
            media_availability(false, true, true),
            MediaAvailability::SourceDisabled
        );
        assert_eq!(
            media_availability(false, false, true),
            MediaAvailability::NeedsConfiguration
        );
        assert_eq!(
            media_availability(false, false, false),
            MediaAvailability::Unavailable
        );
        assert_eq!(
            model_availability(MediaAvailability::Ready, Some(app::MediaType::Image)),
            MediaAvailability::Ready
        );
        assert_eq!(
            model_availability(MediaAvailability::Ready, None),
            MediaAvailability::SchemaUnavailable
        );
        assert_eq!(
            model_availability(MediaAvailability::SourceDisabled, None),
            MediaAvailability::SourceDisabled
        );
    }

    #[test]
    fn add_provider_reports_loading_error_empty_and_choices() {
        assert_eq!(add_provider_body(true, true, 3), AddProviderBody::Loading);
        assert_eq!(add_provider_body(false, true, 3), AddProviderBody::Error);
        assert_eq!(add_provider_body(false, false, 0), AddProviderBody::Empty);
        assert_eq!(add_provider_body(false, false, 1), AddProviderBody::Choices);
    }

    #[test]
    fn add_provider_choice_status_reports_added_not_ready() {
        let english = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        assert_eq!(add_provider_choice_status(false), None);
        assert_eq!(
            add_provider_choice_status(true),
            Some((StatusTone::Neutral, "Added".to_owned()))
        );
        drop(english);
        let chinese = crate::i18n::scope_locale(crate::i18n::LocalePreference::ZhCn, None);
        assert_eq!(
            add_provider_choice_status(true),
            Some((StatusTone::Neutral, "已添加".to_owned()))
        );
        drop(chinese);
    }

    #[test]
    fn rule_fields_reject_reserved_secret_names() {
        assert!(reserved_rule_field("apiKey"));
        assert!(reserved_rule_field("api_key"));
        assert!(reserved_rule_field("apiKeyRef"));
        assert!(reserved_rule_field("credentialId"));
        assert!(reserved_rule_field("accountPassword"));
        assert!(!reserved_rule_field("region"));
        assert!(!reserved_rule_field("baseUrl"));
    }

    #[test]
    fn only_a_disabled_source_reports_source_disabled() {
        let disabled = app::MediaProviderSource::Unavailable {
            reason: app::AppError::new(app::ErrorCode::from_static("providers.source_disabled")),
        };
        assert!(source_disabled(&disabled));
        let failed = app::MediaProviderSource::Unavailable {
            reason: app::AppError::new(app::ErrorCode::from_static("plugins.trap")),
        };
        assert!(!source_disabled(&failed));
        assert!(!source_disabled(&app::MediaProviderSource::Builtin));
    }

    #[test]
    fn source_digests_show_twelve_characters() {
        assert_eq!(short_digest("0123456789abcdef"), "0123456789ab");
        assert_eq!(short_digest("abc"), "abc");
    }

    #[test]
    fn formats_legacy_provider_sha256_and_config_keys() {
        assert_eq!(truncate_sha256("abcdef123456"), "abcdef123456");
        assert_eq!(
            truncate_sha256("abcdef1234567890fedcba"),
            "abcdef123456\u{2026}"
        );
        assert_eq!(
            format_legacy_config_keys(&[
                "settings.mediaProviderConfigs.acme".to_owned(),
                "settings.mediaProviderConfigs.acme.key".to_owned(),
            ]),
            "settings.mediaProviderConfigs.acme, settings.mediaProviderConfigs.acme.key"
        );
    }
}
