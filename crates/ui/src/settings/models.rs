use std::collections::{BTreeMap, BTreeSet};

use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{InputState, TextareaState};
use gpui_kit::component::{Selectable, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use crate::design::{action_button, clickable, dialog_footer, typography};
use crate::settings::{
    caption, card_header, card_row, card_rows, detail_pane, detail_pane_stacked, detail_row,
    field_label, input_field, modal_title, narrow_card, page_header, settings_card, styled_alert,
    styled_dialog, table_head, table_head_cell, table_row, table_surface, textarea_field,
    two_column_field,
};
use crate::state::{AppState, ErrorCenter};

const TEXT_PROVIDER_COLUMN: Pixels = px(120.);
const TEXT_CONTEXT_COLUMN: Pixels = px(80.);
const TEXT_MAX_OUTPUT_COLUMN: Pixels = px(80.);
const TEXT_REASONING_COLUMN: Pixels = px(130.);
const MEDIA_PROVIDER_COLUMN: Pixels = px(120.);
const MEDIA_TYPE_COLUMN: Pixels = px(100.);
const MEDIA_STATUS_COLUMN: Pixels = px(100.);
const TABLE_DETAIL_MIN_WINDOW: Pixels = px(1240.);

fn detail_container(cx: &App, stacked: bool) -> Div {
    if stacked {
        detail_pane_stacked(cx)
    } else {
        detail_pane(cx)
    }
}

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

fn optional_tokens_label(value: Option<u64>) -> String {
    value.map(|value| value.to_string()).unwrap_or_default()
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
    _task: Option<Task<()>>,
    task_id: Option<app::TaskId>,
    error: Option<app::AppError>,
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
            logging::warn!(reason = ?error, "model discovery cancel failed");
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
                self.selected = models.iter().map(|model| model.id.clone()).collect();
                self.models = models;
            }
            Err(error) if error.code().as_str() == "app.cancelled" => {}
            Err(error) => self.error = Some(error),
        }
        cx.notify();
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        if let Some(task_id) = self.task_id.take() {
            let handle = self.app_state.read(cx).handle().clone();
            if let Err(error) = handle.cancel(&task_id) {
                logging::warn!(reason = ?error, "model discovery cancel failed");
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
        v_flex()
            .gap_2()
            .when_some(self.error.as_ref(), |view, error| {
                view.child(
                    caption(crate::i18n::localize_error(error).message, cx)
                        .text_color(cx.global::<AppTheme>().colors.status.danger),
                )
            })
            .when(self.discovering, |view| {
                view.child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(caption(t!("models.text.fetching"), cx))
                        .child(
                            action_button("text-discovery-stop", true, cx)
                                .ghost()
                                .label(t!("models.text.stop_fetch"))
                                .on_click(cx.listener(|this, _, _, cx| this.stop(cx))),
                        ),
                )
            })
            .when(!self.discovering && count > 0, |view| {
                view.child(
                    typography(
                        div(),
                        TypographyRole::Control,
                        cx.global::<AppTheme>().style.default_size,
                        cx,
                    )
                    .child(t!("models.text.found_models", count = count)),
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
                                    Some(
                                        clickable(
                                            h_flex()
                                                .id(("text-discovered-row", index))
                                                .h(rems(1.75))
                                                .gap_2()
                                                .items_center()
                                                .px_2()
                                                .rounded(cx.global::<AppTheme>().style.radius.sm)
                                                .hover(|style| {
                                                    style.bg(cx
                                                        .global::<AppTheme>()
                                                        .colors
                                                        .surface
                                                        .canvas
                                                        .blend(
                                                            cx.global::<AppTheme>()
                                                                .colors
                                                                .state
                                                                .hover,
                                                        ))
                                                }),
                                            true,
                                        )
                                        .on_click(cx.listener({
                                            let id = id.clone();
                                            move |this, _, _, cx| {
                                                if !this.selected.remove(&id) {
                                                    this.selected.insert(id.clone());
                                                }
                                                cx.notify();
                                            }
                                        }))
                                        .child(
                                            Checkbox::new(format!("text-discovered-{id}"))
                                                .checked(this.selected.contains(&id)),
                                        )
                                        .child(
                                            typography(
                                                div(),
                                                TypographyRole::Control,
                                                cx.global::<AppTheme>().style.default_size,
                                                cx,
                                            )
                                            .child(model.label.clone()),
                                        )
                                        .child(caption(model.id.clone(), cx))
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
                        .primary()
                        .label(t!("models.text.add_selected", count = selected_count))
                        .on_click(cx.listener(|this, _, _, cx| {
                            cx.emit(DiscoveredModelsEvent::AddSelected(this.selected_models()));
                        })),
                )
            })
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
    _subscription: Subscription,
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
            _subscription: subscription,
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

    fn discover(&mut self, cx: &mut Context<Self>) {
        let Some(config) = self.form_config(cx) else {
            cx.notify();
            return;
        };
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
                api_key: None,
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
                    Ok(_) => {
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
        v_flex()
            .w_full()
            .min_w_0()
            .gap_3()
            .child(two_column_field(
                t!("models.text.provider_id"),
                input_field(&self.provider_id, true, false, window, cx)
                    .readonly(editing)
                    .aria_label(t!("models.text.provider_id").into_owned()),
                cx,
            ))
            .child(two_column_field(
                t!("models.text.label"),
                input_field(&self.label, true, false, window, cx),
                cx,
            ))
            .child(two_column_field(
                t!("models.text.protocol"),
                h_flex().gap_1().children(
                    [
                        app::Protocol::OpenAiCompletions,
                        app::Protocol::OpenAiResponses,
                        app::Protocol::AnthropicMessages,
                    ]
                    .into_iter()
                    .map(|protocol| {
                        let label = protocol.as_str();
                        action_button(format!("text-protocol-{label}"), true, cx)
                            .ghost()
                            .compact()
                            .label(label)
                            .selected(self.protocol == protocol)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.protocol = protocol;
                                cx.notify();
                            }))
                    }),
                ),
                cx,
            ))
            .child(two_column_field(
                t!("models.text.base_url"),
                input_field(&self.url, true, false, window, cx),
                cx,
            ))
            .child(two_column_field(
                t!("models.text.api_key"),
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(input_field(&self.key, true, false, window, cx).mask_toggle())
                    .child(caption(t!("models.text.api_key_keep"), cx)),
                cx,
            ))
            .child(two_column_field(
                t!("models.text.headers"),
                v_flex()
                    .gap_1()
                    .child(textarea_field(&self.headers, true, false, window, cx).h(px(80.0)))
                    .child(caption(t!("models.text.headers_hint"), cx)),
                cx,
            ))
            .child(self.discovered.clone())
            .when_some(self.error.as_ref(), |view, error| {
                view.child(
                    caption(error.clone(), cx)
                        .text_color(cx.global::<AppTheme>().colors.status.danger),
                )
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
        let context_window = cx.new(|cx| InputState::new(window, cx));
        let max_output = cx.new(|cx| InputState::new(window, cx));
        if let Some(model) = original.as_ref() {
            model_id.update(cx, |input, cx| {
                input.set_value(model.id.clone(), window, cx);
            });
            label.update(cx, |input, cx| {
                input.set_value(model.label.clone(), window, cx);
            });
            context_window.update(cx, |input, cx| {
                input.set_value(optional_tokens_label(model.context_window), window, cx);
            });
            max_output.update(cx, |input, cx| {
                input.set_value(optional_tokens_label(model.max_output_tokens), window, cx);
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
                    Ok(_) => cx.emit(ModelEditorEvent::Saved),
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
        v_flex()
            .w_full()
            .min_w_0()
            .gap_3()
            .child(two_column_field(
                t!("models.text.model_id"),
                input_field(&self.model_id, true, false, window, cx).readonly(editing),
                cx,
            ))
            .child(two_column_field(
                t!("models.text.model_label"),
                input_field(&self.label, true, false, window, cx),
                cx,
            ))
            .child(two_column_field(
                t!("models.text.table.context"),
                input_field(&self.context_window, true, false, window, cx),
                cx,
            ))
            .child(two_column_field(
                t!("models.text.table.max_output"),
                input_field(&self.max_output, true, false, window, cx),
                cx,
            ))
            .child(two_column_field(
                t!("models.text.table.reasoning"),
                v_flex()
                    .w_full()
                    .gap_2()
                    .child(
                        h_flex().gap_1().children(
                            [
                                (ReasoningMode::Inherit, t!("models.text.reasoning_inherit")),
                                (
                                    ReasoningMode::Disabled,
                                    t!("models.text.reasoning_disabled"),
                                ),
                                (ReasoningMode::Custom, t!("models.text.reasoning_custom")),
                            ]
                            .into_iter()
                            .map(|(mode, label)| {
                                let id = match mode {
                                    ReasoningMode::Inherit => "text-reasoning-inherit",
                                    ReasoningMode::Disabled => "text-reasoning-disabled",
                                    ReasoningMode::Custom => "text-reasoning-custom",
                                };
                                action_button(id, true, cx)
                                    .ghost()
                                    .compact()
                                    .label(label)
                                    .selected(self.mode == mode)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.mode = mode;
                                        cx.notify();
                                    }))
                            }),
                        ),
                    )
                    .when(self.mode == ReasoningMode::Custom, |view| {
                        view.child(v_flex().gap_1().children(self.wires.iter().enumerate().map(
                            |(index, (level, input))| {
                                let level = *level;
                                let enabled = self.levels.contains(&level);
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .child(
                                        clickable(
                                            Checkbox::new(("text-reasoning-level", index))
                                                .checked(enabled)
                                                .label(reasoning_level_label(level)),
                                            true,
                                        )
                                        .on_click(
                                            cx.listener(move |this, checked, _, cx| {
                                                if *checked {
                                                    this.levels.insert(level);
                                                } else {
                                                    this.levels.remove(&level);
                                                }
                                                cx.notify();
                                            }),
                                        ),
                                    )
                                    .child(
                                        input_field(input, enabled, false, window, cx)
                                            .flex_1()
                                            .aria_label(
                                                t!("models.text.reasoning_wire").into_owned(),
                                            ),
                                    )
                                    .into_any_element()
                            },
                        )))
                    }),
                cx,
            ))
            .when_some(self.error.as_ref(), |view, error| {
                view.child(
                    caption(error.clone(), cx)
                        .text_color(cx.global::<AppTheme>().colors.status.danger),
                )
            })
    }
}

pub struct TextModelsPage {
    app_state: Entity<AppState>,
    settings: Option<app::TextProviderSettings>,
    selected_provider: Option<String>,
    selected_model: Option<String>,
    notice: Option<String>,
    _editor_subscription: Option<Subscription>,
}

impl TextModelsPage {
    pub fn new(app_state: Entity<AppState>, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut page = Self {
            app_state: app_state.clone(),
            settings: None,
            selected_provider: None,
            selected_model: None,
            notice: None,
            _editor_subscription: None,
        };
        page.reload(cx);
        page
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            let result = handle.text_provider_settings().await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |page, cx| {
                    if let Ok(settings) = result {
                        page.settings = Some(settings);
                    }
                    page.sync_selection();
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
        let title = t!("models.text.provider_editor").into_owned();
        window.open_dialog(cx, move |dialog, window, cx| {
            let editor = editor.clone();
            let editing = editing.clone();
            let discover_editor = editor.clone();
            styled_dialog(
                dialog
                    .title(modal_title(title.clone(), cx))
                    .child(editor.clone())
                    .footer(dialog_footer(
                        DialogFooter::new()
                            .child(
                                action_button("text-provider-discover", true, cx)
                                    .outline()
                                    .label(t!("models.text.fetch_models"))
                                    .on_click(move |_, _, cx| {
                                        discover_editor.update(cx, |editor, cx| {
                                            editor.discover(cx);
                                        });
                                    }),
                            )
                            .child(div().flex_1())
                            .when_some(editing, |footer, (provider_id, name)| {
                                footer.child(
                                    action_button("text-provider-delete", true, cx)
                                        .danger()
                                        .label(t!("models.delete_provider.action"))
                                        .on_click({
                                            let page = page.clone();
                                            move |_, window, cx| {
                                                window.close_dialog(cx);
                                                let provider_id = provider_id.clone();
                                                let name = name.clone();
                                                page.update(cx, |page, cx| {
                                                    page.delete_provider(
                                                        provider_id.clone(),
                                                        name.clone(),
                                                        window,
                                                        cx,
                                                    );
                                                });
                                            }
                                        }),
                                )
                            })
                            .child(div().flex_1())
                            .child(
                                action_button("text-provider-cancel", true, cx)
                                    .outline()
                                    .label(t!("shell.action.cancel"))
                                    .on_click(|_, window, cx| window.close_dialog(cx)),
                            )
                            .child(
                                action_button("text-provider-save", true, cx)
                                    .primary()
                                    .label(t!("doc.action.save"))
                                    .on_click(move |_, window, cx| {
                                        if editor.update(cx, |editor, cx| editor.submit(cx)) {
                                            window.close_dialog(cx);
                                        }
                                    }),
                            ),
                        cx,
                    )),
                520.,
                window,
                cx,
            )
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
        window.open_dialog(cx, move |dialog, window, cx| {
            let editor = editor.clone();
            styled_dialog(
                dialog
                    .title(modal_title(title.clone(), cx))
                    .child(editor.clone())
                    .footer(dialog_footer(
                        DialogFooter::new()
                            .child(
                                action_button("text-model-cancel", true, cx)
                                    .outline()
                                    .label(t!("shell.action.cancel"))
                                    .on_click(|_, window, cx| window.close_dialog(cx)),
                            )
                            .child(
                                action_button("text-model-save", true, cx)
                                    .primary()
                                    .label(t!("doc.action.save"))
                                    .on_click(move |_, window, cx| {
                                        if editor.update(cx, |editor, cx| editor.submit(cx)) {
                                            window.close_dialog(cx);
                                        }
                                    }),
                            ),
                        cx,
                    )),
                480.,
                window,
                cx,
            )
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
        window.open_alert_dialog(cx, move |alert, window, cx| {
            let handle = handle.clone();
            let provider = provider.clone();
            let revision = revision.clone();
            styled_alert(
                alert
                    .title(modal_title(
                        t!("models.delete_provider.title", name = name.clone()),
                        cx,
                    ))
                    .description(t!("models.delete_provider.body").into_owned())
                    .confirm()
                    .ok_text(t!("local_models.delete.confirm"))
                    .on_ok(move |_, _, cx| {
                        let handle = handle.clone();
                        let provider = provider.clone();
                        let revision = revision.clone();
                        cx.spawn(async move |cx| {
                            let result = handle
                                .apply_text_provider_settings(
                                    revision,
                                    app::TextProviderChange::Remove { provider },
                                )
                                .await;
                            if let Err(error) = result {
                                logging::warn!(reason = ?error, "text provider removal failed");
                                crate::i18n::notify_async_error(cx, &error);
                            }
                            cx.update(|cx| cx.refresh_windows());
                        })
                        .detach();
                        true
                    }),
                440.,
                window,
                cx,
            )
        });
    }

    fn render_table(&self, entry: &app::TextProviderEntry, cx: &mut Context<Self>) -> AnyElement {
        let config = entry.config();
        let mut rows = v_flex().w_full();
        if config.models.is_empty() {
            rows = rows.child(
                v_flex()
                    .px_3()
                    .py_6()
                    .child(caption(t!("models.text.no_models"), cx)),
            );
        }
        for model in &config.models {
            let id = model.id.clone();
            let selected = self.selected_model.as_deref() == Some(id.as_str());
            rows = rows.child(
                table_row(format!("text-model-row-{id}"), selected, cx)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.selected_model = Some(id.clone());
                        cx.notify();
                    }))
                    .child(
                        typography(
                            div().flex_1().min_w_0().truncate(),
                            TypographyRole::Control,
                            cx.global::<AppTheme>().style.default_size,
                            cx,
                        )
                        .child(model.label.clone()),
                    )
                    .child(
                        div()
                            .w(TEXT_PROVIDER_COLUMN)
                            .flex_shrink_0()
                            .child(caption(config.label.clone(), cx)),
                    )
                    .child(
                        div()
                            .w(TEXT_CONTEXT_COLUMN)
                            .flex_shrink_0()
                            .child(caption(optional_tokens_label(model.context_window), cx)),
                    )
                    .child(
                        div()
                            .w(TEXT_MAX_OUTPUT_COLUMN)
                            .flex_shrink_0()
                            .child(caption(optional_tokens_label(model.max_output_tokens), cx)),
                    )
                    .child(
                        div()
                            .w(TEXT_REASONING_COLUMN)
                            .flex_shrink_0()
                            .child(caption(reasoning_summary(&model.reasoning_efforts), cx)),
                    ),
            );
        }
        table_surface(cx)
            .child(
                table_head(cx)
                    .child(table_head_cell(None, true, cx).child(t!("models.text.table.model")))
                    .child(
                        table_head_cell(Some(TEXT_PROVIDER_COLUMN), false, cx)
                            .child(t!("models.text.table.provider")),
                    )
                    .child(
                        table_head_cell(Some(TEXT_CONTEXT_COLUMN), false, cx)
                            .child(t!("models.text.table.context")),
                    )
                    .child(
                        table_head_cell(Some(TEXT_MAX_OUTPUT_COLUMN), false, cx)
                            .child(t!("models.text.table.max_output")),
                    )
                    .child(
                        table_head_cell(Some(TEXT_REASONING_COLUMN), false, cx)
                            .child(t!("models.text.table.reasoning")),
                    ),
            )
            .child(rows)
            .into_any_element()
    }

    fn render_detail(&self, stacked: bool, cx: &mut Context<Self>) -> AnyElement {
        let Some((entry, model)) = self.selected_model_config() else {
            return detail_container(cx, stacked)
                .child(caption(t!("models.text.detail"), cx))
                .into_any_element();
        };
        detail_container(cx, stacked)
            .child(
                typography(
                    div(),
                    TypographyRole::SectionTitle,
                    cx.global::<AppTheme>().style.default_size,
                    cx,
                )
                .child(model.label.clone()),
            )
            .child(detail_row(t!("models.text.model_id"), model.id.clone(), cx))
            .child(detail_row(
                t!("models.text.table.provider"),
                entry.config().label.clone(),
                cx,
            ))
            .child(detail_row(
                t!("models.text.table.context"),
                optional_tokens_label(model.context_window),
                cx,
            ))
            .child(detail_row(
                t!("models.text.table.max_output"),
                optional_tokens_label(model.max_output_tokens),
                cx,
            ))
            .child(detail_row(
                t!("models.text.table.reasoning"),
                reasoning_summary(&model.reasoning_efforts),
                cx,
            ))
            .child(
                h_flex().child(
                    action_button("text-model-edit", true, cx)
                        .outline()
                        .label(t!("models.text.edit_model"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            let model =
                                this.selected_model_config().map(|(_, model)| model.clone());
                            this.open_model_editor(model, window, cx);
                        })),
                ),
            )
            .into_any_element()
    }

    fn render_page(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let stacked = window.viewport_size().width < TABLE_DETAIL_MIN_WINDOW;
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
        let mut chips = h_flex().gap_1().flex_wrap();
        for entry in providers {
            let id = entry.config().id.clone();
            let label = entry.config().label.clone();
            chips = chips.child({
                let selected = selected_provider.as_deref() == Some(id.as_str());
                action_button(format!("text-provider-{id}"), true, cx)
                    .ghost()
                    .compact()
                    .label(label)
                    .selected(selected)
                    .when(selected, |button| {
                        button
                            .bg(cx.global::<AppTheme>().colors.state.selected)
                            .text_color(cx.global::<AppTheme>().colors.accent.text)
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.selected_provider = Some(id.clone());
                        this.selected_model = None;
                        this.sync_selection();
                        cx.notify();
                    }))
            });
        }
        let actions = h_flex()
            .gap_2()
            .flex_wrap()
            .child(
                action_button("text-provider-add", true, cx)
                    .outline()
                    .label(t!("models.text.add_provider"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_provider_editor(None, window, cx);
                    })),
            )
            .when_some(selected_provider.clone(), |row, _| {
                row.child(
                    action_button("text-provider-edit", true, cx)
                        .ghost()
                        .label(t!("models.text.edit_provider"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            let provider =
                                this.selected_entry().map(|entry| entry.config().clone());
                            this.open_provider_editor(provider, window, cx);
                        })),
                )
                .child(
                    action_button("text-model-add", true, cx)
                        .ghost()
                        .label(t!("models.text.add_model"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_model_editor(None, window, cx);
                        })),
                )
            });
        let body = match self.selected_entry() {
            Some(entry) if stacked => v_flex()
                .w_full()
                .min_w_0()
                .gap_5()
                .child(self.render_table(entry, cx))
                .child(self.render_detail(true, cx))
                .into_any_element(),
            Some(entry) => h_flex()
                .w_full()
                .min_w_0()
                .gap_5()
                .items_start()
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(self.render_table(entry, cx)),
                )
                .child(self.render_detail(false, cx))
                .into_any_element(),
            None => narrow_card(cx)
                .items_start()
                .child(caption(t!("models.text.empty"), cx))
                .into_any_element(),
        };
        v_flex()
            .w_full()
            .min_w_0()
            .gap_5()
            .child(page_header(
                t!("settings.section.text_models"),
                Some(caption(t!("models.count", count = model_count), cx).into_any_element()),
                cx,
            ))
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(caption(t!("models.text.table.provider"), cx))
                            .child(chips),
                    )
                    .child(actions),
            )
            .child(body)
            .when_some(self.notice.as_ref(), |view, notice| {
                view.child(
                    caption(notice.clone(), cx)
                        .text_color(cx.global::<AppTheme>().colors.status.success),
                )
            })
            .into_any_element()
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
    balance: Option<(String, app::ProviderBalance)>,
    key: Entity<InputState>,
    reminder_amount: Entity<InputState>,
    legacy_target: Option<String>,
    legacy_confirmation: Entity<InputState>,
    notice: Option<String>,
    error: Option<app::AppError>,
}

impl MediaModelsPage {
    pub fn new(app_state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let key = cx.new(|cx| InputState::new(window, cx).masked(true));
        let reminder_amount = cx.new(|cx| InputState::new(window, cx));
        let legacy_confirmation = cx.new(|cx| InputState::new(window, cx));
        let mut page = Self {
            app_state: app_state.clone(),
            settings: None,
            selected_provider: None,
            media_type: None,
            selected_model: None,
            balance: None,
            key,
            reminder_amount,
            legacy_confirmation,
            legacy_target: None,
            notice: None,
            error: None,
        };
        page.reload(cx);
        page
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            let result = handle.media_provider_settings().await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |page, cx| {
                    match result {
                        Ok(settings) => page.settings = Some(settings),
                        Err(error) => page.error = Some(error),
                    }
                    page.sync_selection();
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
        if let Some(provider) = self.selected_provider.as_deref()
            && !settings
                .providers()
                .iter()
                .any(|entry| entry.descriptor().id == provider)
        {
            self.selected_provider = None;
        }
        let model_valid = self
            .selected_model
            .as_ref()
            .is_some_and(|(provider, model)| {
                settings.providers().iter().any(|entry| {
                    entry.descriptor().id == *provider
                        && entry
                            .descriptor()
                            .models
                            .iter()
                            .any(|candidate| candidate.id == *model)
                })
            });
        if !model_valid {
            self.selected_model = None;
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
                        Err(error) => page.error = Some(error),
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
                        Err(error) => page.error = Some(error),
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

    fn delete_legacy(&mut self, cx: &mut Context<Self>) {
        let Some(file_name) = self.legacy_target.clone() else {
            return;
        };
        let confirmation = self.legacy_confirmation.read(cx).value().to_string();
        if confirmation != file_name {
            self.error = Some(app::AppError::new(app::ErrorCode::from_static(
                "app.legacy_provider_invalid",
            )));
            cx.notify();
            return;
        }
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
                        Ok(settings) => {
                            page.settings = Some(settings);
                            page.legacy_target = None;
                        }
                        Err(error) => page.error = Some(error),
                    }
                    cx.notify();
                });
            }
        })
        .detach();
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
        let title = t!("models.media.configure_title").into_owned();
        window.open_dialog(cx, move |dialog, window, cx| {
            let page = page.clone();
            let key = key.clone();
            let provider_id = provider_id.clone();
            let fields = fields.clone();
            let hint = hint.clone();
            let label = label.clone();
            styled_dialog(
                dialog
                    .title(modal_title(title.clone(), cx))
                    .child(
                        v_flex()
                            .w_full()
                            .min_w_0()
                            .gap_3()
                            .child(
                                typography(
                                    div(),
                                    TypographyRole::SectionTitle,
                                    cx.global::<AppTheme>().style.default_size,
                                    cx,
                                )
                                .child(label.clone()),
                            )
                            .children(fields.iter().map(|(_, label, input)| {
                                two_column_field(
                                    label.clone(),
                                    input_field(input, true, false, window, cx),
                                    cx,
                                )
                                .into_any_element()
                            }))
                            .child(two_column_field(
                                t!("models.text.api_key"),
                                input_field(&key, true, false, window, cx).mask_toggle(),
                                cx,
                            ))
                            .child(caption(hint.clone(), cx)),
                    )
                    .footer(dialog_footer(
                        DialogFooter::new()
                            .child(
                                action_button("media-provider-cancel", true, cx)
                                    .outline()
                                    .label(t!("shell.action.cancel"))
                                    .on_click(|_, window, cx| window.close_dialog(cx)),
                            )
                            .child(
                                action_button("media-provider-save", true, cx)
                                    .primary()
                                    .label(t!("doc.action.save"))
                                    .on_click(move |_, window, cx| {
                                        let mut values = serde_json::Map::new();
                                        for (field, _, input) in &fields {
                                            let value = input.read(cx).value().trim().to_owned();
                                            if !value.is_empty() {
                                                values.insert(
                                                    field.clone(),
                                                    serde_json::Value::String(value),
                                                );
                                            }
                                        }
                                        let api_key = key.read(cx).value().to_string();
                                        let provider = provider_id.clone();
                                        page.update(cx, |page, cx| {
                                            page.configure_provider(provider, values, api_key, cx);
                                        });
                                        window.close_dialog(cx);
                                    }),
                            ),
                        cx,
                    )),
                520.,
                window,
                cx,
            )
        });
    }

    fn open_reminder_dialog(
        &mut self,
        provider: String,
        reminder: app::CostReminder,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let enabled = cx.new(|_| reminder.enabled);
        self.reminder_amount.update(cx, |input, cx| {
            input.set_value(format!("{:.2}", reminder.amount), window, cx);
        });
        let page = cx.entity();
        let amount = self.reminder_amount.clone();
        let title = t!("models.media.cost_reminder_title").into_owned();
        window.open_dialog(cx, move |dialog, window, cx| {
            let page = page.clone();
            let amount = amount.clone();
            let enabled = enabled.clone();
            let provider = provider.clone();
            let enabled_now = *enabled.read(cx);
            styled_dialog(
                dialog
                    .title(modal_title(title.clone(), cx))
                    .child(
                        v_flex()
                            .w_full()
                            .min_w_0()
                            .gap_3()
                            .child(
                                clickable(
                                    Checkbox::new("media-reminder-enabled")
                                        .label(t!("models.media.reminder_enabled").into_owned())
                                        .checked(enabled_now),
                                    true,
                                )
                                .on_click({
                                    let enabled = enabled.clone();
                                    move |checked, window, cx| {
                                        enabled.update(cx, |value, cx| {
                                            *value = *checked;
                                            cx.notify();
                                        });
                                        window.refresh();
                                    }
                                }),
                            )
                            .child(field_label(t!("models.media.reminder_amount"), cx))
                            .child(input_field(&amount, true, false, window, cx)),
                    )
                    .footer(dialog_footer(
                        DialogFooter::new()
                            .child(
                                action_button("media-reminder-cancel", true, cx)
                                    .outline()
                                    .label(t!("shell.action.cancel"))
                                    .on_click(|_, window, cx| window.close_dialog(cx)),
                            )
                            .child(
                                action_button("media-reminder-save", true, cx)
                                    .primary()
                                    .label(t!("doc.action.save"))
                                    .on_click(move |_, window, cx| {
                                        let amount_text = amount.read(cx).value().to_string();
                                        let enabled = *enabled.read(cx);
                                        let provider = provider.clone();
                                        page.update(cx, |page, cx| {
                                            page.save_reminder(provider, enabled, amount_text, cx);
                                        });
                                        window.close_dialog(cx);
                                    }),
                            ),
                        cx,
                    )),
                480.,
                window,
                cx,
            )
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

    fn render_table(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(settings) = self.settings.as_ref() else {
            return v_flex().into_any_element();
        };
        let provider_filter = self.selected_provider.clone();
        let type_filter = self.media_type;
        let mut rows = v_flex().w_full();
        let mut visible_rows = 0usize;
        for entry in settings.providers() {
            if let Some(filter) = provider_filter.as_deref()
                && entry.descriptor().id != filter
            {
                continue;
            }
            for model in &entry.descriptor().models {
                let Some(media_type) = model.model_type.media_type() else {
                    continue;
                };
                if type_filter.is_some_and(|filter| filter != media_type) {
                    continue;
                }
                let provider = entry.descriptor().id.clone();
                let model_id = model.id.clone();
                let selected = self.selected_model.as_ref().is_some_and(
                    |(selected_provider, selected_model)| {
                        *selected_provider == provider && *selected_model == model_id
                    },
                );
                let ready = entry.has_api_key();
                rows = rows.child(
                    table_row(
                        format!("media-model-row-{provider}-{model_id}"),
                        selected,
                        cx,
                    )
                    .on_click(cx.listener({
                        let provider = provider.clone();
                        let model_id = model_id.clone();
                        move |this, _, _, cx| {
                            this.selected_model = Some((provider.clone(), model_id.clone()));
                            cx.notify();
                        }
                    }))
                    .child(
                        typography(
                            div().flex_1().min_w_0().truncate(),
                            TypographyRole::Control,
                            cx.global::<AppTheme>().style.default_size,
                            cx,
                        )
                        .child(model.label.clone()),
                    )
                    .child(
                        div()
                            .w(MEDIA_PROVIDER_COLUMN)
                            .flex_shrink_0()
                            .child(caption(entry.descriptor().label.clone(), cx)),
                    )
                    .child(
                        div()
                            .w(MEDIA_TYPE_COLUMN)
                            .flex_shrink_0()
                            .child(caption(media_type_label(media_type), cx)),
                    )
                    .child(
                        div().w(MEDIA_STATUS_COLUMN).flex_shrink_0().child(
                            caption(
                                if ready {
                                    t!("models.media.status_ready")
                                } else {
                                    t!("models.media.status_unconfigured")
                                },
                                cx,
                            )
                            .text_color(if ready {
                                cx.global::<AppTheme>().colors.status.success
                            } else {
                                cx.global::<AppTheme>().colors.text.muted
                            }),
                        ),
                    ),
                );
                visible_rows += 1;
            }
        }
        table_surface(cx)
            .child(
                table_head(cx)
                    .child(table_head_cell(None, true, cx).child(t!("models.text.table.model")))
                    .child(
                        table_head_cell(Some(MEDIA_PROVIDER_COLUMN), false, cx)
                            .child(t!("models.text.table.provider")),
                    )
                    .child(
                        table_head_cell(Some(MEDIA_TYPE_COLUMN), false, cx)
                            .child(t!("models.media.type")),
                    )
                    .child(
                        table_head_cell(Some(MEDIA_STATUS_COLUMN), false, cx)
                            .child(t!("models.media.status")),
                    ),
            )
            .when(visible_rows == 0, |table| {
                table.child(
                    v_flex()
                        .px_3()
                        .py_6()
                        .child(caption(t!("models.media.empty"), cx)),
                )
            })
            .child(rows)
            .into_any_element()
    }

    fn render_detail(&self, stacked: bool, cx: &mut Context<Self>) -> AnyElement {
        let Some(settings) = self.settings.as_ref() else {
            return v_flex().into_any_element();
        };
        let Some((provider, model_id)) = self.selected_model.as_ref() else {
            return detail_container(cx, stacked)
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
        let ready = entry.has_api_key();
        let balance = self
            .balance
            .as_ref()
            .filter(|(balance_provider, _)| balance_provider == provider)
            .map(|(_, balance)| format!("{} {}", balance.balance, balance.unit));
        detail_container(cx, stacked)
            .child(
                typography(
                    div(),
                    TypographyRole::SectionTitle,
                    cx.global::<AppTheme>().style.default_size,
                    cx,
                )
                .child(model.label.clone()),
            )
            .child(detail_row(t!("models.text.model_id"), model.id.clone(), cx))
            .child(detail_row(
                t!("models.text.table.provider"),
                entry.descriptor().label.clone(),
                cx,
            ))
            .child(detail_row(
                t!("models.media.type"),
                media_type.map(media_type_label).unwrap_or_default(),
                cx,
            ))
            .child(detail_row(
                t!("models.media.status"),
                if ready {
                    t!("models.media.status_ready")
                } else {
                    t!("models.media.status_unconfigured")
                },
                cx,
            ))
            .when_some(balance, |view, balance| {
                view.child(detail_row(t!("models.media.balance"), balance, cx))
            })
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        action_button("media-configure", true, cx)
                            .outline()
                            .label(t!("models.media.configure"))
                            .on_click(cx.listener({
                                let provider = provider.clone();
                                move |this, _, window, cx| {
                                    this.open_configure_dialog(provider.clone(), window, cx);
                                }
                            })),
                    )
                    .child(
                        action_button("media-balance-refresh", true, cx)
                            .ghost()
                            .label(t!("models.media.refresh_balance"))
                            .on_click(cx.listener({
                                let provider = provider.clone();
                                move |this, _, _, cx| this.refresh_balance(provider.clone(), cx)
                            })),
                    )
                    .child(
                        action_button("media-reminder", true, cx)
                            .ghost()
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
            )
            .into_any_element()
    }

    fn render_page(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let settings = self.settings.as_ref();
        let selected_provider = self.selected_provider.clone();
        let model_count = settings
            .map(|settings| {
                settings
                    .providers()
                    .iter()
                    .flat_map(|entry| entry.descriptor().models.iter())
                    .filter(|model| model.model_type.media_type().is_some())
                    .filter(|model| {
                        self.media_type
                            .is_none_or(|filter| model.model_type.media_type() == Some(filter))
                    })
                    .count()
            })
            .unwrap_or(0);
        let mut chips = h_flex().gap_1().flex_wrap().child(
            action_button("media-provider-all", true, cx)
                .ghost()
                .compact()
                .label(t!("models.media.filter.all_providers"))
                .selected(selected_provider.is_none())
                .when(selected_provider.is_none(), |button| {
                    button
                        .bg(cx.global::<AppTheme>().colors.state.selected)
                        .text_color(cx.global::<AppTheme>().colors.accent.text)
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.selected_provider = None;
                    cx.notify();
                })),
        );
        if let Some(settings) = settings {
            for entry in settings.providers() {
                let id = entry.descriptor().id.clone();
                let label = entry.descriptor().label.clone();
                chips = chips.child({
                    let selected = selected_provider.as_deref() == Some(id.as_str());
                    action_button(format!("media-provider-{id}"), true, cx)
                        .ghost()
                        .compact()
                        .label(label)
                        .selected(selected)
                        .when(selected, |button| {
                            button
                                .bg(cx.global::<AppTheme>().colors.state.selected)
                                .text_color(cx.global::<AppTheme>().colors.accent.text)
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.selected_provider = Some(id.clone());
                            cx.notify();
                        }))
                });
            }
        }
        let provider_row = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(caption(t!("models.text.table.provider"), cx))
            .child(chips);
        let mut types = h_flex().gap_1().flex_wrap();
        for (media_type, key) in [
            (None, "models.media.type.all"),
            (Some(app::MediaType::Image), "models.media.type.image"),
            (Some(app::MediaType::Video), "models.media.type.video"),
            (Some(app::MediaType::Audio), "models.media.type.audio"),
        ] {
            types = types.child({
                let selected = self.media_type == media_type;
                action_button(format!("media-filter-{key}"), true, cx)
                    .ghost()
                    .compact()
                    .label(t!(key))
                    .selected(selected)
                    .when(selected, |button| {
                        button
                            .bg(cx.global::<AppTheme>().colors.state.selected)
                            .text_color(cx.global::<AppTheme>().colors.accent.text)
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.media_type = media_type;
                        cx.notify();
                    }))
            });
        }
        let stacked = window.viewport_size().width < TABLE_DETAIL_MIN_WINDOW;
        let body = if stacked {
            v_flex()
                .w_full()
                .min_w_0()
                .gap_5()
                .child(self.render_table(cx))
                .child(self.render_detail(true, cx))
        } else {
            h_flex()
                .w_full()
                .min_w_0()
                .gap_5()
                .items_start()
                .child(v_flex().flex_1().min_w_0().child(self.render_table(cx)))
                .child(self.render_detail(false, cx))
        };
        let legacy_card = self
            .settings
            .as_ref()
            .filter(|settings| !settings.legacy_providers().is_empty())
            .map(|settings| {
                let mut rows = card_rows();
                let count = settings.legacy_providers().len();
                for (index, provider) in settings.legacy_providers().iter().enumerate() {
                    let file_name = provider.file_name().to_owned();
                    let selected = self.legacy_target.as_deref() == Some(file_name.as_str());
                    let mut row = h_flex()
                        .w_full()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .px_3()
                        .py_2p5()
                        .child(
                            action_button(format!("legacy-provider-{file_name}"), true, cx)
                                .ghost()
                                .compact()
                                .label(file_name.clone())
                                .selected(selected)
                                .on_click(cx.listener({
                                    let file_name = file_name.clone();
                                    move |this, _, _, cx| {
                                        this.legacy_target = Some(file_name.clone());
                                        cx.notify();
                                    }
                                })),
                        );
                    if selected {
                        row = row.child(
                            action_button(format!("legacy-provider-delete-{file_name}"), true, cx)
                                .danger()
                                .label(t!("models.delete_provider.action"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.delete_legacy(cx);
                                })),
                        );
                    }
                    rows = rows.child(card_row(row, index + 1 == count, cx));
                }
                let mut card = settings_card(cx)
                    .child(card_header(t!("models.media.legacy_title"), None, None, cx))
                    .child(rows);
                if let Some(file_name) = self.legacy_target.as_ref() {
                    card = card
                        .child(caption(
                            t!("models.media.legacy_delete_hint", file = file_name),
                            cx,
                        ))
                        .child(input_field(
                            &self.legacy_confirmation,
                            true,
                            false,
                            window,
                            cx,
                        ));
                }
                card
            });
        v_flex()
            .w_full()
            .min_w_0()
            .gap_5()
            .child(page_header(
                t!("settings.section.media_models"),
                Some(caption(t!("models.count", count = model_count), cx).into_any_element()),
                cx,
            ))
            .child(provider_row)
            .child(types)
            .child(body)
            .when_some(legacy_card, |view, card| view.child(card))
            .when_some(self.notice.as_ref(), |view, notice| {
                view.child(
                    caption(notice.clone(), cx)
                        .text_color(cx.global::<AppTheme>().colors.status.success),
                )
            })
            .when_some(self.error.as_ref(), |view, error| {
                view.child(
                    caption(crate::i18n::localize_error(error).message, cx)
                        .text_color(cx.global::<AppTheme>().colors.status.danger),
                )
            })
            .into_any_element()
    }
}

impl Render for MediaModelsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.render_page(window, cx)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::{HeaderProblem, parse_request_headers, selected_discovered_count};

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
}
