use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::time::Instant;

use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{InputState, TextareaState};
use gpui_kit::component::menu::DropdownMenu;
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::{Icon, IndexPath, Selectable, Sizable, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use crate::design::dialog::AppDialogWindowExt;
use crate::design::icons::{Concept, concept};
use crate::design::{
    ActionState, AppDialog, AppMenu, AppMenuItem, ColumnWidth, DialogActions, DialogSize,
    DialogVariant, EmptyState, EmptyStateVariant, Field, FieldRow, FormActions, InlineAlert,
    MultiStateButton, Row, SectionHeader, SegmentedControl, SegmentedItem, SimpleTable,
    StatusBadge, StatusTone, Surface, TableColumn, TableRow, action_button, select_style,
    typography,
};
use crate::format;
use crate::i18n::localize_count;
use crate::settings::{
    SettingsChoice, caption, choice_select, filter_chip, input_field, is_select_confirm,
    page_header, textarea_field,
};
use crate::shell::root::{RouteTransitionDirection, sample_content_transition};
use crate::state::{AppState, AppStateEvent, ErrorCenter};

const TEXT_PROVIDER_COLUMN: Pixels = px(140.);
const TEXT_CONTEXT_COLUMN: Pixels = px(84.);
const TEXT_MAX_OUTPUT_COLUMN: Pixels = px(84.);
const TEXT_REASONING_COLUMN: Pixels = px(136.);
const MEDIA_PROVIDER_COLUMN: Pixels = px(160.);
const MEDIA_TYPE_COLUMN: Pixels = px(100.);
const MEDIA_STATUS_COLUMN: Pixels = px(110.);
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

fn rule_label(rule: &serde_json::Value, field: &str) -> String {
    let translated = rule
        .get("titleKey")
        .and_then(serde_json::Value::as_str)
        .map(crate::i18n::localize_key);
    match translated {
        Some(label) if !label.contains("translation missing") => label,
        _ => field.to_owned(),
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
    typography(div(), role, theme.style.default_size, cx)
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
            view = view
                .child(
                    typography(
                        div(),
                        TypographyRole::Caption,
                        cx.global::<AppTheme>().style.default_size,
                        cx,
                    )
                    .text_color(cx.global::<AppTheme>().colors.text.secondary)
                    .child(localize_count("models.text.found_models", count)),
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
                                    Some(
                                        Row::new(format!("text-discovered-row-{}", model.id))
                                            .leading(
                                                Checkbox::new(format!("text-discovered-{id}"))
                                                    .checked(checked)
                                                    .accessibility_label(model.label.clone()),
                                            )
                                            .child(model.label.clone())
                                            .child(caption(model.id.clone(), cx))
                                            .on_click(cx.listener({
                                                let id = id.clone();
                                                move |this, _, _, cx| {
                                                    if !this.selected.remove(&id) {
                                                        this.selected.insert(id.clone());
                                                    }
                                                    cx.notify();
                                                }
                                            }))
                                            .into_any_element(),
                                    )
                                })
                                .collect()
                        }),
                    )
                    .h(px(220.0)),
                )
                .child(
                    action_button("text-discovery-add", selected_count > 0, cx)
                        .outline()
                        .label(t!("models.text.add_selected", count = selected_count))
                        .on_click(cx.listener(|this, _, _, cx| {
                            cx.emit(DiscoveredModelsEvent::AddSelected(this.selected_models()));
                        })),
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

struct ProviderEditor {
    app_state: Entity<AppState>,
    revision: app::SettingsRevision,
    original: Option<app::ProviderConfig>,
    provider_id: Entity<InputState>,
    label: Entity<InputState>,
    url: Entity<InputState>,
    key: Entity<InputState>,
    headers: Entity<TextareaState>,
    protocol: app::Protocol,
    discovered: Entity<DiscoveredModels>,
    error: Option<SharedString>,
    key_error: Option<SharedString>,
    key_rejection_generation: u64,
    _subscription: Subscription,
    _discovery_observation: Subscription,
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
        let discovery_observation = cx.observe(&discovered, |_, _, cx| cx.notify());
        Self {
            app_state,
            revision,
            original,
            provider_id,
            label,
            url,
            key,
            headers,
            protocol,
            discovered,
            error: None,
            key_error: None,
            key_rejection_generation: 0,
            _subscription: subscription,
            _discovery_observation: discovery_observation,
        }
    }

    fn form_config(&mut self, cx: &App) -> Option<app::ProviderConfig> {
        let id = self.provider_id.read(cx).value().trim().to_owned();
        let label = self.label.read(cx).value().trim().to_owned();
        if id.is_empty() || label.is_empty() {
            self.error = Some(t!("models.text.err_id_empty").into_owned().into());
            return None;
        }
        let Ok(api_url) = self.url.read(cx).value().trim().parse::<url::Url>() else {
            self.error = Some(
                crate::i18n::localize_code("providers.invalid_config", &serde_json::Map::new())
                    .into(),
            );
            return None;
        };
        let headers = match parse_request_headers(&self.headers.read(cx).value()) {
            Ok(headers) => headers,
            Err(problem) => {
                self.error = Some(header_problem_message(problem).into());
                return None;
            }
        };
        let mut config = self.original.clone().unwrap_or_else(|| {
            app::ProviderConfig::new(id.clone(), api_url.clone(), self.protocol)
        });
        config.id = id;
        config.label = label;
        config.api_url = api_url;
        config.protocol = self.protocol;
        config.headers = headers;
        self.error = None;
        Some(config)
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

    fn discover(&mut self, cx: &mut Context<Self>) {
        let Some(config) = self.form_config(cx) else {
            cx.notify();
            return;
        };
        if !self.validate_key(cx) {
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
        let Some(mut config) = self.form_config(cx) else {
            cx.notify();
            return;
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
            cx,
        );
    }

    fn apply(
        &mut self,
        change: app::TextProviderChange,
        persisted: Option<app::ProviderConfig>,
        cx: &mut Context<Self>,
    ) {
        let handle = self.app_state.read(cx).handle().clone();
        let revision = self.revision.clone();
        cx.spawn(async move |this, cx| {
            let result = handle.apply_text_provider_settings(revision, change).await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |editor, cx| match result {
                    Ok(settings) => {
                        editor.revision = settings.revision().clone();
                        if let Some(config) = persisted {
                            editor.original = Some(config);
                        }
                        cx.emit(ProviderEditorEvent::Saved);
                    }
                    Err(error) => {
                        editor.error = Some(crate::i18n::localize_error(&error).message.into());
                        ErrorCenter::report("settings.models", error, cx);
                    }
                });
            }
        })
        .detach();
    }

    fn submit(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(config) = self.form_config(cx) else {
            cx.notify();
            return false;
        };
        if !self.validate_key(cx) {
            return false;
        }
        let api_key = self.api_key(cx);
        self.apply(
            app::TextProviderChange::Upsert {
                config: config.clone(),
                api_key,
            },
            Some(config),
            cx,
        );
        true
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
        for option in [
            app::Protocol::OpenAiCompletions,
            app::Protocol::OpenAiResponses,
            app::Protocol::AnthropicMessages,
        ] {
            protocol = protocol.item(SegmentedItem::text(option, option.as_str()));
        }
        let fetch = MultiStateButton::new("text-provider-fetch", fetch_state)
            .outline()
            .label(ActionState::Idle, t!("models.text.fetch_models"))
            .label(
                ActionState::Running { progress: None },
                t!("models.text.fetching"),
            )
            .label(ActionState::Failed, t!("models.text.retry_fetch"))
            .on_click(cx.listener(|this, _, _, cx| {
                if this.discovered.read(cx).discovering {
                    this.discovered
                        .update(cx, |discovered, cx| discovered.stop(cx));
                } else {
                    this.discover(cx);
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
        v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.section_gap)
            .child(
                Field::new(t!("models.text.provider_id")).required().child(
                    input_field(&self.provider_id, true, false, window, cx)
                        .readonly(editing)
                        .aria_label(t!("models.text.provider_id").into_owned()),
                ),
            )
            .child(
                Field::new(t!("models.text.label")).required().child(
                    input_field(&self.label, true, false, window, cx)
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
                Field::new(t!("models.text.base_url")).required().child(
                    input_field(&self.url, true, false, window, cx)
                        .aria_label(t!("models.text.base_url").into_owned()),
                ),
            )
            .child(
                Field::new(t!("models.text.api_key"))
                    .id("text-provider-key-field")
                    .rejection_generation(self.key_rejection_generation)
                    .description(t!("models.text.api_key_keep"))
                    .error(self.key_error.clone())
                    .child(
                        input_field(&self.key, true, key_invalid, window, cx)
                            .mask_toggle()
                            .aria_label(t!("models.text.api_key").into_owned()),
                    ),
            )
            .child(
                Field::new(t!("models.text.headers"))
                    .description(t!("models.text.headers_hint"))
                    .child(
                        textarea_field(&self.headers, true, false, window, cx)
                            .h(px(80.0))
                            .aria_label(t!("models.text.headers").into_owned()),
                    ),
            )
            .child(models)
            .when_some(self.error.clone(), |view, error| {
                view.child(InlineAlert::new("text-provider-error", error).tone(StatusTone::Danger))
            })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReasoningMode {
    Inherit,
    Disabled,
    Custom,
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
    error: Option<SharedString>,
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
            error: None,
        }
    }

    fn reasoning_efforts(&mut self, cx: &App) -> Option<app::ReasoningEfforts> {
        match self.mode {
            ReasoningMode::Inherit => Some(app::ReasoningEfforts::Inherit),
            ReasoningMode::Disabled => Some(app::ReasoningEfforts::Disabled),
            ReasoningMode::Custom => {
                if self.levels.is_empty()
                    || self
                        .levels
                        .iter()
                        .all(|level| *level == app::ThinkingLevel::Off)
                {
                    self.error = Some(t!("models.text.err_reasoning").into_owned().into());
                    return None;
                }
                let mut explicit: BTreeMap<app::ThinkingLevel, Option<String>> = BTreeMap::new();
                for (level, input) in &self.wires {
                    if !self.levels.contains(level) {
                        continue;
                    }
                    let wire = input.read(cx).value().trim().to_owned();
                    if *level != app::ThinkingLevel::Off && wire.is_empty() {
                        self.error = Some(t!("models.text.err_reasoning").into_owned().into());
                        return None;
                    }
                    explicit.insert(*level, if wire.is_empty() { None } else { Some(wire) });
                }
                Some(app::ReasoningEfforts::explicit(explicit))
            }
        }
    }

    fn build_model(&mut self, cx: &App) -> Option<app::ModelConfig> {
        let id = match self.original.as_ref() {
            Some(model) => model.id.clone(),
            None => self.model_id.read(cx).value().trim().to_owned(),
        };
        let label = self.label.read(cx).value().trim().to_owned();
        if id.is_empty() || label.is_empty() {
            self.error = Some(t!("models.text.err_model_dup").into_owned().into());
            return None;
        }
        let (context_window, max_output_tokens) = match (
            parse_optional_tokens(&self.context_window.read(cx).value()),
            parse_optional_tokens(&self.max_output.read(cx).value()),
        ) {
            (Some(context_window), Some(max_output_tokens)) => (context_window, max_output_tokens),
            _ => {
                self.error = Some(t!("models.text.err_tokens").into_owned().into());
                return None;
            }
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
        self.error = None;
        Some(model)
    }

    fn submit(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(model) = self.build_model(cx) else {
            cx.notify();
            return false;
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
        let handle = self.app_state.read(cx).handle().clone();
        let revision = self.revision.clone();
        cx.spawn(async move |this, cx| {
            let result = handle.apply_text_provider_settings(revision, change).await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |editor, cx| match result {
                    Ok(settings) => {
                        editor.revision = settings.revision().clone();
                        cx.emit(ModelEditorEvent::Saved);
                    }
                    Err(error) => {
                        editor.error = Some(crate::i18n::localize_error(&error).message.into());
                        ErrorCenter::report("settings.models", error, cx);
                    }
                });
            }
        })
        .detach();
        true
    }
}

impl Render for ModelEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
                            Checkbox::new(format!("text-reasoning-level-{}", level.as_str()))
                                .checked(enabled)
                                .label(reasoning_level_label(level))
                                .on_click(cx.listener(move |this, checked, _, cx| {
                                    if *checked {
                                        this.levels.insert(level);
                                    } else {
                                        this.levels.remove(&level);
                                    }
                                    cx.notify();
                                })),
                        )
                        .child(
                            input_field(input, enabled, false, window, cx)
                                .flex_1()
                                .aria_label(t!("models.text.reasoning_wire").into_owned()),
                        )
                        .into_any_element()
                }),
            ));
        }
        let tokens = |input: &Entity<InputState>, label: String, window: &Window| {
            input_field(input, true, false, window, cx)
                .flex_1()
                .aria_label(label)
                .suffix(caption(t!("models.text.tokens_unit"), cx))
        };
        v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.section_gap)
            .child(
                Field::new(t!("models.text.model_id")).required().child(
                    input_field(&self.model_id, true, false, window, cx)
                        .readonly(editing)
                        .aria_label(t!("models.text.model_id").into_owned()),
                ),
            )
            .child(
                Field::new(t!("models.text.model_label")).required().child(
                    input_field(&self.label, true, false, window, cx)
                        .aria_label(t!("models.text.model_label").into_owned()),
                ),
            )
            .child(
                FieldRow::new()
                    .child(
                        Field::new(t!("models.text.table.context"))
                            .description(t!("models.text.inherit_hint"))
                            .child(tokens(
                                &self.context_window,
                                t!("models.text.table.context").into_owned(),
                                window,
                            )),
                    )
                    .child(
                        Field::new(t!("models.text.table.max_output"))
                            .description(t!("models.text.inherit_hint"))
                            .child(tokens(
                                &self.max_output,
                                t!("models.text.table.max_output").into_owned(),
                                window,
                            )),
                    ),
            )
            .child(reasoning_field)
            .when_some(self.error.clone(), |view, error| {
                view.child(InlineAlert::new("text-model-error", error).tone(StatusTone::Danger))
            })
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
}

impl TextModelsPage {
    pub fn new(app_state: Entity<AppState>, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings_subscription =
            cx.subscribe(&app_state, |page, _, event: &AppStateEvent, cx| {
                if let AppStateEvent::SettingsChanged = event {
                    page.reload(cx);
                }
            });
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
        provider: Option<app::ProviderConfig>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(settings) = self.settings.as_ref() else {
            return;
        };
        let revision = settings.revision().clone();
        let editing = provider
            .as_ref()
            .map(|config| (config.id.clone(), config.label.clone()));
        let editor = cx
            .new(|cx| ProviderEditor::new(self.app_state.clone(), revision, provider, window, cx));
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
            let mut actions = DialogActions::new()
                .cancel(t!("shell.action.cancel"))
                .primary(t!("doc.action.save"));
            if let Some((provider_id, name)) = editing.clone() {
                let page = page.clone();
                let delete = action_button("text-provider-delete", true, cx)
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
            AppDialog::new("text-provider-editor")
                .variant(DialogVariant::Form)
                .size(DialogSize::Large)
                .title(title.clone())
                .child(editor.clone())
                .actions(actions)
                .on_confirm(move |_, _, cx| confirm.update(cx, |editor, cx| editor.submit(cx)))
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
        window.open_app_dialog(cx, move |_, _| {
            let confirm = editor.clone();
            AppDialog::new("text-model-editor")
                .variant(DialogVariant::Form)
                .size(DialogSize::Medium)
                .title(title.clone())
                .child(editor.clone())
                .actions(
                    DialogActions::new()
                        .cancel(t!("shell.action.cancel"))
                        .primary(t!("doc.action.save")),
                )
                .on_confirm(move |_, _, cx| confirm.update(cx, |editor, cx| editor.submit(cx)))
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
        let provider = self.selected_entry().map(|entry| entry.config().clone());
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
        let Some(settings) = self.settings.as_ref() else {
            return;
        };
        let revision = settings.revision().clone();
        let handle = self.app_state.read(cx).handle().clone();
        let page = cx.entity();
        window.open_app_dialog(cx, move |_, _| {
            let handle = handle.clone();
            let page = page.clone();
            let provider = provider.clone();
            let revision = revision.clone();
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
                    let handle = handle.clone();
                    let page = page.clone();
                    let provider = provider.clone();
                    let revision = revision.clone();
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
                .cell(model.label.clone())
                .cell(config.label.clone());
            row = match model.context_window {
                Some(value) => row.cell(format::tokens(value)),
                None => row.empty_cell(),
            };
            row = match model.max_output_tokens {
                Some(value) => row.cell(format::tokens(value)),
                None => row.empty_cell(),
            };
            row = row
                .cell(reasoning_summary(&model.reasoning_efforts))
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
        let edit = action_button("text-model-edit", true, cx)
            .outline()
            .label(t!("models.text.edit_model"))
            .on_click(cx.listener(|this, _, window, cx| {
                let model = this.selected_model_config().map(|(_, model)| model.clone());
                this.open_model_editor(model, window, cx);
            }));
        Surface::new()
            .w_full()
            .gap(gap)
            .child(SectionHeader::new(model.label.clone()).trailing(edit))
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_start()
                    .gap(gap)
                    .child(
                        detail_item(
                            t!("models.text.model_id"),
                            detail_text_value(model.id.clone(), TypographyRole::Code, false, cx),
                            cx,
                        )
                        .flex_1(),
                    )
                    .child(
                        detail_item(
                            t!("models.text.table.provider"),
                            detail_text_value(
                                entry.config().label.clone(),
                                TypographyRole::Body,
                                false,
                                cx,
                            ),
                            cx,
                        )
                        .flex_1(),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .h(theme.style.border.divider_width)
                    .bg(theme.border_hairline()),
            )
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_start()
                    .gap(gap)
                    .child(
                        detail_item(
                            t!("models.text.table.context"),
                            detail_text_value(
                                token_label(model.context_window),
                                TypographyRole::Metadata,
                                model.context_window.is_none(),
                                cx,
                            ),
                            cx,
                        )
                        .flex_1(),
                    )
                    .child(
                        detail_item(
                            t!("models.text.table.max_output"),
                            detail_text_value(
                                token_label(model.max_output_tokens),
                                TypographyRole::Metadata,
                                model.max_output_tokens.is_none(),
                                cx,
                            ),
                            cx,
                        )
                        .flex_1(),
                    )
                    .child(
                        detail_item(
                            t!("models.text.table.reasoning"),
                            detail_text_value(reasoning, TypographyRole::Body, false, cx),
                            cx,
                        )
                        .flex_1(),
                    ),
            )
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
                filter_chip(format!("text-provider-{id}"), label, selected, cx).on_click(
                    cx.listener(move |this, _, _, cx| {
                        let changed = this.selected_provider.as_ref() != Some(&id);
                        this.selected_provider = Some(id.clone());
                        this.selected_model = None;
                        this.sync_selection();
                        if changed {
                            this.detail_transition = detail_transition(false, cx);
                        }
                        cx.notify();
                    }),
                )
            });
        }
        let add_provider = action_button("text-provider-add", true, cx)
            .primary()
            .label(t!("models.text.add_provider"))
            .on_click(cx.listener(|this, _, window, cx| {
                this.open_provider_editor(None, window, cx);
            }));
        let edit_provider = Rc::new(cx.listener(|this, _: &ClickEvent, window, cx| {
            let provider = this.selected_entry().map(|entry| entry.config().clone());
            this.open_provider_editor(provider, window, cx);
        }));
        let add_model = Rc::new(cx.listener(|this, _: &ClickEvent, window, cx| {
            this.open_model_editor(None, window, cx);
        }));
        let provider_menu = action_button("text-provider-menu", selected_provider.is_some(), cx)
            .ghost()
            .compact()
            .icon(Icon::new(concept(Concept::More)))
            .accessibility_label(t!("models.text.provider_menu"))
            .tooltip(t!("models.text.provider_menu"))
            .dropdown_menu(move |menu, window, cx| {
                let add_model = add_model.clone();
                let edit_provider = edit_provider.clone();
                AppMenu::new()
                    .item(
                        AppMenuItem::new(t!("models.text.add_model"))
                            .on_select(move |event, window, cx| add_model(event, window, cx)),
                    )
                    .item(
                        AppMenuItem::new(t!("models.text.edit_provider"))
                            .on_select(move |event, window, cx| edit_provider(event, window, cx)),
                    )
                    .build_in(menu, window, cx)
            });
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
        let mut page = v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.layout.section_gap)
            .child(page_header(
                t!("settings.section.text_models"),
                Some(caption(localize_count("models.count", model_count), cx).into_any_element()),
                None,
                cx,
            ))
            .child(
                Surface::new()
                    .padding(Pixels::ZERO)
                    .child(
                        div().p(theme.style.space.panel_padding).child(
                            SectionHeader::new(t!("models.text.providers_title"))
                                .trailing(add_provider),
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
                                        .child(div().flex_shrink_0().child(provider_menu)),
                                ),
                        )
                    })
                    .child(body),
            );
        if let Some(detail) = detail {
            page = page.child(detail);
        }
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
        page.into_any_element()
    }
}

impl Render for TextModelsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.render_page(window, cx)
    }
}

pub struct MediaModelsPage {
    app_state: Entity<AppState>,
    settings: Option<app::MediaProviderSettings>,
    selected_provider: Option<String>,
    media_type: Option<app::MediaType>,
    selected_model: Option<(String, String)>,
    detail_transition: DetailTransition,
    balance: Option<(String, app::ProviderBalance)>,
    key: Entity<InputState>,
    provider_select: Entity<SelectState<Vec<SettingsChoice<Option<String>>>>>,
    notice: Option<String>,
    error: Option<app::AppError>,
    reload_generation: u64,
    _provider_subscription: Subscription,
}

struct LegacyDeleteEditor {
    file_name: String,
    confirmation: Entity<InputState>,
    error: Option<SharedString>,
    page: WeakEntity<MediaModelsPage>,
}

impl LegacyDeleteEditor {
    fn new(
        file_name: String,
        page: WeakEntity<MediaModelsPage>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let confirmation = cx.new(|cx| InputState::new(window, cx));
        Self {
            file_name,
            confirmation,
            error: None,
            page,
        }
    }

    fn submit(&mut self, cx: &mut Context<Self>) -> bool {
        let confirmation = self.confirmation.read(cx).value().trim().to_owned();
        if confirmation != self.file_name {
            self.error = Some(
                t!("models.media.legacy_confirm_mismatch")
                    .into_owned()
                    .into(),
            );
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let mut view = v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.section_gap)
            .child(
                Field::new(t!(
                    "models.media.legacy_delete_hint",
                    file = self.file_name.clone()
                ))
                .child(
                    input_field(&self.confirmation, true, false, window, cx).aria_label(
                        t!(
                            "models.media.legacy_delete_hint",
                            file = self.file_name.clone()
                        )
                        .into_owned(),
                    ),
                ),
            );
        if let Some(error) = self.error.clone() {
            view =
                view.child(InlineAlert::new("legacy-delete-error", error).tone(StatusTone::Danger));
        }
        view
    }
}

struct CostReminderEditor {
    provider: String,
    enabled: bool,
    amount: Entity<InputState>,
    page: WeakEntity<MediaModelsPage>,
}

impl CostReminderEditor {
    fn new(
        provider: String,
        reminder: app::CostReminder,
        page: WeakEntity<MediaModelsPage>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let amount = cx.new(|cx| {
            InputState::new(window, cx).default_value(format::cost(reminder.amount, "", false))
        });
        Self {
            provider,
            enabled: reminder.enabled,
            amount,
            page,
        }
    }

    fn submit(&mut self, cx: &mut Context<Self>) -> bool {
        let amount = self.amount.read(cx).value().to_string();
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.section_gap)
            .child(
                Field::new(t!("models.media.reminder_enabled")).child(
                    Checkbox::new("media-reminder-enabled")
                        .checked(self.enabled)
                        .accessibility_label(t!("models.media.reminder_enabled"))
                        .on_click(cx.listener(|this, checked, _, cx| {
                            this.enabled = *checked;
                            cx.notify();
                        })),
                ),
            )
            .child(
                Field::new(t!("models.media.reminder_amount")).child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .gap(theme.style.space.control_gap)
                        .child(
                            typography(div(), TypographyRole::Body, theme.style.default_size, cx)
                                .text_color(theme.colors.text.secondary)
                                .child(t!("models.media.currency_symbol")),
                        )
                        .child(
                            input_field(&self.amount, true, false, window, cx)
                                .flex_1()
                                .aria_label(t!("models.media.reminder_amount").into_owned()),
                        ),
                ),
            )
    }
}

impl MediaModelsPage {
    pub fn new(app_state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let key = cx.new(|cx| InputState::new(window, cx).masked(true));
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
        let mut page = Self {
            app_state: app_state.clone(),
            settings: None,
            selected_provider: None,
            media_type: None,
            selected_model: None,
            detail_transition: None,
            balance: None,
            key,
            provider_select,
            notice: None,
            error: None,
            reload_generation: 0,
            _provider_subscription: provider_subscription,
        };
        page.reload(cx);
        page
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        self.reload_generation = self.reload_generation.wrapping_add(1);
        let generation = self.reload_generation;
        let handle = self.app_state.read(cx).handle().clone();
        let provider_select = self.provider_select.clone();
        cx.spawn(async move |this, cx| {
            let result = handle.media_provider_settings().await;
            let Some(this) = this.upgrade() else {
                return;
            };
            let current = this.update(cx, |page, cx| {
                if page.reload_generation != generation {
                    return false;
                }
                match result {
                    Ok(settings) => page.settings = Some(settings),
                    Err(error) => page.error = Some(error),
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
                let Some(window) = cx.active_window() else {
                    return Ok(());
                };
                window.update(cx, |_, window, cx| {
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
                    entry.descriptor().label.clone(),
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

    fn configure_provider(
        &mut self,
        provider: String,
        settings: serde_json::Map<String, serde_json::Value>,
        api_key: String,
        cx: &mut Context<Self>,
    ) {
        let Some(snapshot) = self.settings.as_ref() else {
            return;
        };
        let revision = snapshot.revision().clone();
        let api_key = if api_key.trim().is_empty() {
            None
        } else {
            Some(api_key)
        };
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            let result = handle
                .apply_media_provider_settings(
                    revision,
                    app::MediaProviderChange::Configure {
                        provider,
                        settings,
                        api_key,
                    },
                )
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |page, cx| {
                    match result {
                        Ok(settings) => {
                            page.settings = Some(settings);
                            page.notice = Some(t!("models.media.saved").into_owned());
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

    fn save_reminder(
        &mut self,
        provider: String,
        enabled: bool,
        amount_text: String,
        cx: &mut Context<Self>,
    ) {
        let amount = match amount_text.trim().parse::<f64>() {
            Ok(amount) if amount.is_finite() && amount >= 0.0 => amount,
            _ => {
                self.error = Some(app::AppError::new(app::ErrorCode::from_static(
                    "providers.invalid_config",
                )));
                cx.notify();
                return;
            }
        };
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

    fn refresh_balance(&mut self, provider: String, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            let result = match handle.media_balance(&provider, true) {
                Ok(task) => task.result().await,
                Err(error) => Err(error),
            };
            if let Some(this) = this.upgrade() {
                this.update(cx, |page, cx| {
                    match result {
                        Ok(balance) => page.balance = Some((provider, balance.balance().clone())),
                        Err(error) => page.error = Some(error),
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
                .on_confirm(move |_, _, cx| confirm.update(cx, |editor, cx| editor.submit(cx)))
        });
    }

    fn open_configure_dialog(
        &mut self,
        provider: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self.settings.as_ref().and_then(|settings| {
            settings
                .providers()
                .iter()
                .find(|entry| entry.descriptor().id == provider)
        }) else {
            return;
        };
        let label = entry.descriptor().label.clone();
        let hint = t!("models.media.api_key_hint", provider = label.clone()).into_owned();
        let mut fields: Vec<(String, String, Entity<InputState>)> = Vec::new();
        for rule in entry.descriptor().rules.iter() {
            let Some(field) = rule.get("field").and_then(serde_json::Value::as_str) else {
                continue;
            };
            if field == "apiKey"
                || rule.get("type").and_then(serde_json::Value::as_str) != Some("input")
            {
                continue;
            }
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
            let rule_label = rule_label(rule, field);
            let input = cx.new(|cx| InputState::new(window, cx).default_value(current));
            fields.push((field.to_owned(), rule_label, input));
        }
        self.key
            .update(cx, |input, cx| input.set_value("", window, cx));
        let page = cx.entity();
        let key = self.key.clone();
        let provider_id = provider;
        let title = t!("models.media.configure_title_named", provider = label).into_owned();
        window.open_app_dialog(cx, move |window, cx| {
            let page = page.clone();
            let key_for_confirm = key.clone();
            let provider_for_confirm = provider_id.clone();
            let fields_for_confirm = fields.clone();
            let gap = cx.global::<AppTheme>().style.space.section_gap;
            let mut body = v_flex().w_full().min_w_0().gap(gap);
            for (_, field_label, input) in &fields {
                body = body.child(Field::new(field_label.clone()).child(
                    input_field(input, true, false, window, cx).aria_label(field_label.clone()),
                ));
            }
            body = body.child(
                Field::new(t!("models.text.api_key")).child(
                    input_field(&key, true, false, window, cx)
                        .mask_toggle()
                        .aria_label(t!("models.text.api_key").into_owned()),
                ),
            );
            AppDialog::new("media-provider-configure")
                .variant(DialogVariant::Form)
                .size(DialogSize::Large)
                .title(title.clone())
                .subtitle(hint.clone())
                .child(body)
                .actions(
                    DialogActions::new()
                        .cancel(t!("shell.action.cancel"))
                        .primary(t!("doc.action.save")),
                )
                .on_confirm(move |_, _, cx| {
                    let mut values = serde_json::Map::new();
                    for (field, _, input) in &fields_for_confirm {
                        let value = input.read(cx).value().trim().to_owned();
                        if !value.is_empty() {
                            values.insert(field.clone(), serde_json::Value::String(value));
                        }
                    }
                    let api_key = key_for_confirm.read(cx).value().to_string();
                    let provider = provider_for_confirm.clone();
                    page.update(cx, |page, cx| {
                        page.configure_provider(provider, values, api_key, cx);
                    });
                    true
                })
        });
    }

    fn open_reminder_dialog(
        &mut self,
        provider: String,
        reminder: app::CostReminder,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let page = cx.entity().downgrade();
        let editor = cx.new(|cx| CostReminderEditor::new(provider, reminder, page, window, cx));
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
                .on_confirm(move |_, _, cx| confirm.update(cx, |editor, cx| editor.submit(cx)))
        });
    }

    pub(crate) fn snapshot_open_configure_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let Some(provider) = self
            .settings
            .as_ref()
            .and_then(|settings| settings.providers().first())
            .map(|entry| entry.descriptor().id.clone())
        else {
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
        let Some((provider, reminder)) = self
            .settings
            .as_ref()
            .and_then(|settings| settings.providers().first())
            .map(|entry| (entry.descriptor().id.clone(), entry.cost_reminder()))
        else {
            return Err("no media provider is available".to_owned());
        };
        self.open_reminder_dialog(provider, reminder, window, cx);
        Ok(())
    }

    fn filtered_models(
        &self,
    ) -> Vec<(
        &app::MediaProviderEntry,
        &app::ProviderModel,
        app::MediaType,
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
                    let media_type = model.model_type.media_type()?;
                    self.media_type
                        .is_none_or(|filter| filter == media_type)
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
            app::MediaType,
        )],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.settings.is_none() {
            return v_flex().into_any_element();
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
            let ready = entry.has_api_key();
            let status = if ready {
                (StatusTone::Success, t!("models.media.status_ready"))
            } else {
                (StatusTone::Neutral, t!("models.media.status_unconfigured"))
            };
            let row = TableRow::new(format!("media-model-row-{provider}-{model_id}"))
                .cell(model.label.clone())
                .cell(entry.descriptor().label.clone())
                .cell(media_type_label(media_type))
                .cell(StatusBadge::new(status.0, status.1))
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

    fn render_detail(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let gap = theme.style.space.section_gap;
        let Some(settings) = self.settings.as_ref() else {
            return v_flex().into_any_element();
        };
        let Some((provider, model_id)) = self.selected_model.as_ref() else {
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
        let ready = entry.has_api_key();
        let status = if ready {
            (StatusTone::Success, t!("models.media.status_ready"))
        } else {
            (StatusTone::Neutral, t!("models.media.status_unconfigured"))
        };
        let balance = self
            .balance
            .as_ref()
            .filter(|(balance_provider, _)| balance_provider == provider)
            .map(|(_, balance)| {
                t!(
                    "models.media.balance_value",
                    amount = format::cost(balance.balance, "", false),
                    unit = balance.unit.clone()
                )
                .into_owned()
            });
        let mut detail = Surface::new()
            .w_full()
            .gap(gap)
            .child(SectionHeader::new(model.label.clone()))
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_start()
                    .gap(gap)
                    .child(
                        detail_item(
                            t!("models.text.model_id"),
                            detail_text_value(model.id.clone(), TypographyRole::Code, false, cx),
                            cx,
                        )
                        .flex_1(),
                    )
                    .child(
                        detail_item(
                            t!("models.text.table.provider"),
                            detail_text_value(
                                entry.descriptor().label.clone(),
                                TypographyRole::Body,
                                false,
                                cx,
                            ),
                            cx,
                        )
                        .flex_1(),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .h(theme.style.border.divider_width)
                    .bg(theme.border_hairline()),
            )
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_start()
                    .gap(gap)
                    .child(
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
                        )
                        .flex_1(),
                    )
                    .child(
                        detail_item(
                            t!("models.media.status"),
                            StatusBadge::new(status.0, status.1),
                            cx,
                        )
                        .flex_1(),
                    ),
            );
        if let Some(balance) = balance {
            detail = detail.child(detail_item(
                t!("models.media.balance"),
                detail_text_value(balance, TypographyRole::Metadata, false, cx),
                cx,
            ));
        }
        detail
            .child(
                div()
                    .w_full()
                    .pt(theme.style.space.control_gap)
                    .border_t(theme.style.border.divider_width)
                    .border_color(theme.border_hairline())
                    .child(
                        FormActions::new().secondary(
                            h_flex()
                                .gap(theme.style.space.control_gap)
                                .flex_wrap()
                                .child(
                                    action_button("media-configure", true, cx)
                                        .when(ready, |button| button.outline())
                                        .when(!ready, |button| button.primary())
                                        .label(t!("models.media.configure"))
                                        .on_click(cx.listener({
                                            let provider = provider.clone();
                                            move |this, _, window, cx| {
                                                this.open_configure_dialog(
                                                    provider.clone(),
                                                    window,
                                                    cx,
                                                );
                                            }
                                        })),
                                )
                                .child(
                                    action_button("media-balance-refresh", ready, cx)
                                        .when(!ready, |button| {
                                            button.tooltip(
                                                t!("models.media.configure_first").into_owned(),
                                            )
                                        })
                                        .outline()
                                        .label(t!("models.media.refresh_balance"))
                                        .on_click(cx.listener({
                                            let provider = provider.clone();
                                            move |this, _, _, cx| {
                                                this.refresh_balance(provider.clone(), cx)
                                            }
                                        })),
                                )
                                .child(
                                    action_button("media-reminder", true, cx)
                                        .outline()
                                        .label(t!("models.media.cost_reminder"))
                                        .on_click(cx.listener({
                                            let provider = provider.clone();
                                            let reminder = entry.cost_reminder();
                                            move |this, _, window, cx| {
                                                this.open_reminder_dialog(
                                                    provider.clone(),
                                                    reminder.clone(),
                                                    window,
                                                    cx,
                                                );
                                            }
                                        })),
                                ),
                        ),
                    ),
            )
            .into_any_element()
    }

    fn render_page(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let models = self.filtered_models();
        let model_count = models.len();
        let provider_filter = select_style(
            Select::new(&self.provider_select)
                .w_full()
                .accessibility_label(t!("models.text.table.provider").into_owned()),
            theme.style.default_size,
            true,
            cx,
        );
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
        let mut page = v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.layout.section_gap)
            .child(page_header(
                t!("settings.section.media_models"),
                Some(caption(localize_count("models.count", model_count), cx).into_any_element()),
                None,
                cx,
            ))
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
    use gpui_kit::component::{Root, WindowExt as _};
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{AppContext as _, TestAppContext, VisualTestContext};
    use theme::{ThemePreference, ThemeRegistry};

    use super::{
        HeaderProblem, TextModelsPage, format_legacy_config_keys, parse_request_headers,
        selected_discovered_count, truncate_sha256, valid_api_key_header,
    };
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
        pump(&runtime, window, 40);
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

    #[test]
    fn api_keys_use_http_header_characters() {
        assert!(valid_api_key_header("secret-123"));
        assert!(!valid_api_key_header("secret\nother"));
        assert!(!valid_api_key_header("密钥"));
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
