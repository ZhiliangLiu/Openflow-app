use std::collections::{BTreeMap, BTreeSet};

use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::component::label::Label;
use gpui_kit::component::theme::Theme;
use gpui_kit::component::{ActiveTheme, Disableable, Selectable, Sizable, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;

use crate::shell::root::control_size;
use crate::state::{AppState, ErrorCenter};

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

fn detail_line(label: String, value: String, theme: &Theme) -> AnyElement {
    h_flex()
        .justify_between()
        .gap_2()
        .items_start()
        .child(
            Label::new(label)
                .text_xs()
                .text_color(theme.muted_foreground),
        )
        .child(Label::new(value).text_xs())
        .into_any_element()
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
                    Label::new(crate::i18n::localize_error(error).message)
                        .text_xs()
                        .text_color(cx.theme().danger),
                )
            })
            .when(self.discovering, |view| {
                view.child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            Label::new(t!("models.text.fetching").into_owned())
                                .text_xs()
                                .text_color(cx.theme().muted_foreground),
                        )
                        .child(
                            Button::new("text-discovery-stop")
                                .ghost()
                                .with_size(control_size(cx))
                                .label(t!("models.text.stop_fetch"))
                                .on_click(cx.listener(|this, _, _, cx| this.stop(cx))),
                        ),
                )
            })
            .when(!self.discovering && count > 0, |view| {
                view.child(
                    Label::new(t!("models.text.found_models", count = count).into_owned())
                        .text_sm(),
                )
                .child(
                    uniform_list(
                        "text-discovered-models",
                        count,
                        cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                            range
                                .filter_map(|index| {
                                    let model = this.models.get(index)?;
                                    let id = model.id.clone();
                                    Some(
                                        h_flex()
                                            .h(px(28.0))
                                            .gap_2()
                                            .items_center()
                                            .child(
                                                Checkbox::new(format!("text-discovered-{id}"))
                                                    .checked(this.selected.contains(&id))
                                                    .on_click(cx.listener({
                                                        let id = id.clone();
                                                        move |this, checked, _, cx| {
                                                            if *checked {
                                                                this.selected.insert(id.clone());
                                                            } else {
                                                                this.selected.remove(&id);
                                                            }
                                                            cx.notify();
                                                        }
                                                    })),
                                            )
                                            .child(Label::new(model.label.clone()).text_xs())
                                            .child(
                                                Label::new(model.id.clone())
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground),
                                            )
                                            .into_any_element(),
                                    )
                                })
                                .collect()
                        }),
                    )
                    .h(px(220.0)),
                )
                .child(
                    Button::new("text-discovery-add")
                        .primary()
                        .with_size(control_size(cx))
                        .label(t!("models.text.add_selected", count = selected_count).into_owned())
                        .disabled(selected_count == 0)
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
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let editing = self.original.is_some();
        v_flex()
            .gap_2()
            .child(Label::new(t!("models.text.provider_id")).text_xs())
            .child(
                Input::new(&self.provider_id)
                    .readonly(editing)
                    .aria_label(t!("models.text.provider_id").into_owned()),
            )
            .child(Label::new(t!("models.text.label")).text_xs())
            .child(Input::new(&self.label))
            .child(Label::new(t!("models.text.protocol")).text_xs())
            .child(
                h_flex().gap_1().children(
                    [
                        app::Protocol::OpenAiCompletions,
                        app::Protocol::OpenAiResponses,
                        app::Protocol::AnthropicMessages,
                    ]
                    .into_iter()
                    .map(|protocol| {
                        let label = protocol.as_str();
                        Button::new(format!("text-protocol-{label}"))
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
            )
            .child(Label::new(t!("models.text.base_url")).text_xs())
            .child(Input::new(&self.url))
            .child(Label::new(t!("models.text.api_key")).text_xs())
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(Input::new(&self.key).mask_toggle())
                    .child(
                        Label::new(t!("models.text.api_key_keep").into_owned())
                            .text_xs()
                            .text_color(cx.theme().muted_foreground),
                    ),
            )
            .child(Label::new(t!("models.text.headers")).text_xs())
            .child(Textarea::new(&self.headers).h(px(80.0)))
            .child(
                Label::new(t!("models.text.headers_hint").into_owned())
                    .text_xs()
                    .text_color(cx.theme().muted_foreground),
            )
            .child(
                Button::new("text-provider-discover")
                    .ghost()
                    .with_size(control_size(cx))
                    .label(t!("models.text.fetch_models"))
                    .on_click(cx.listener(|this, _, _, cx| this.discover(cx))),
            )
            .child(self.discovered.clone())
            .when_some(self.error.as_ref(), |view, error| {
                view.child(
                    Label::new(error.clone())
                        .text_xs()
                        .text_color(cx.theme().danger),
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
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let editing = self.original.is_some();
        v_flex()
            .gap_2()
            .child(Label::new(t!("models.text.model_id")).text_xs())
            .child(Input::new(&self.model_id).readonly(editing))
            .child(Label::new(t!("models.text.model_label")).text_xs())
            .child(Input::new(&self.label))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        v_flex()
                            .gap_1()
                            .flex_1()
                            .child(Label::new(t!("models.text.table.context")).text_xs())
                            .child(Input::new(&self.context_window)),
                    )
                    .child(
                        v_flex()
                            .gap_1()
                            .flex_1()
                            .child(Label::new(t!("models.text.table.max_output")).text_xs())
                            .child(Input::new(&self.max_output)),
                    ),
            )
            .child(Label::new(t!("models.text.table.reasoning")).text_xs())
            .child(
                h_flex()
                    .gap_1()
                    .child(
                        Button::new("text-reasoning-inherit")
                            .ghost()
                            .compact()
                            .label(t!("models.text.reasoning_inherit"))
                            .selected(self.mode == ReasoningMode::Inherit)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.mode = ReasoningMode::Inherit;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("text-reasoning-disabled")
                            .ghost()
                            .compact()
                            .label(t!("models.text.reasoning_disabled"))
                            .selected(self.mode == ReasoningMode::Disabled)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.mode = ReasoningMode::Disabled;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("text-reasoning-custom")
                            .ghost()
                            .compact()
                            .label(t!("models.text.reasoning_custom"))
                            .selected(self.mode == ReasoningMode::Custom)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.mode = ReasoningMode::Custom;
                                cx.notify();
                            })),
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
                                Checkbox::new(("text-reasoning-level", index))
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
                                Input::new(input)
                                    .disabled(!enabled)
                                    .aria_label(t!("models.text.reasoning_wire").into_owned()),
                            )
                            .into_any_element()
                    },
                )))
            })
            .when_some(self.error.as_ref(), |view, error| {
                view.child(
                    Label::new(error.clone())
                        .text_xs()
                        .text_color(cx.theme().danger),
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
        window.open_dialog(cx, move |dialog, _, cx| {
            let editor = editor.clone();
            dialog
                .title(title.clone())
                .w(px(560.0))
                .child(editor.clone())
                .footer(
                    DialogFooter::new()
                        .gap_2()
                        .when_some(editing.clone(), |footer, (provider_id, name)| {
                            footer.child(
                                Button::new("text-provider-delete")
                                    .danger()
                                    .with_size(control_size(cx))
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
                        .child(
                            Button::new("text-provider-cancel")
                                .outline()
                                .with_size(control_size(cx))
                                .label(t!("shell.action.cancel"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("text-provider-save")
                                .primary()
                                .with_size(control_size(cx))
                                .label(t!("doc.action.save"))
                                .on_click(move |_, window, cx| {
                                    if editor.update(cx, |editor, cx| editor.submit(cx)) {
                                        window.close_dialog(cx);
                                    }
                                }),
                        ),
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
        window.open_dialog(cx, move |dialog, _, cx| {
            let editor = editor.clone();
            dialog
                .title(title.clone())
                .w(px(480.0))
                .child(editor.clone())
                .footer(
                    DialogFooter::new()
                        .gap_2()
                        .child(
                            Button::new("text-model-cancel")
                                .outline()
                                .with_size(control_size(cx))
                                .label(t!("shell.action.cancel"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("text-model-save")
                                .primary()
                                .with_size(control_size(cx))
                                .label(t!("doc.action.save"))
                                .on_click(move |_, window, cx| {
                                    if editor.update(cx, |editor, cx| editor.submit(cx)) {
                                        window.close_dialog(cx);
                                    }
                                }),
                        ),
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
        self.open_provider_editor(None, window, cx);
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
        window.open_alert_dialog(cx, move |alert, _, _| {
            let handle = handle.clone();
            let provider = provider.clone();
            let revision = revision.clone();
            alert
                .title(t!("models.delete_provider.title", name = name.clone()).into_owned())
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
                })
        });
    }

    fn render_table(&self, entry: &app::TextProviderEntry, cx: &mut Context<Self>) -> AnyElement {
        let config = entry.config();
        let mut rows = v_flex();
        if config.models.is_empty() {
            rows = rows.child(
                v_flex().p_4().child(
                    Label::new(t!("models.text.no_models").into_owned())
                        .text_xs()
                        .text_color(cx.theme().muted_foreground),
                ),
            );
        }
        for model in &config.models {
            let id = model.id.clone();
            let selected = self.selected_model.as_deref() == Some(id.as_str());
            rows =
                rows.child(
                    h_flex()
                        .id(format!("text-model-row-{id}"))
                        .w_full()
                        .gap_3()
                        .px_3()
                        .py_2()
                        .items_center()
                        .border_b_1()
                        .border_color(cx.theme().table_row_border)
                        .when(selected, |row| row.bg(cx.theme().table_active))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.selected_model = Some(id.clone());
                            cx.notify();
                        }))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .child(Label::new(model.label.clone()).text_sm()),
                        )
                        .child(
                            Label::new(config.label.clone())
                                .text_xs()
                                .text_color(cx.theme().muted_foreground),
                        )
                        .child(v_flex().w(px(96.0)).flex_shrink_0().child(
                            Label::new(optional_tokens_label(model.context_window)).text_xs(),
                        ))
                        .child(v_flex().w(px(96.0)).flex_shrink_0().child(
                            Label::new(optional_tokens_label(model.max_output_tokens)).text_xs(),
                        ))
                        .child(v_flex().w(px(150.0)).flex_shrink_0().child(
                            Label::new(reasoning_summary(&model.reasoning_efforts)).text_xs(),
                        )),
                );
        }
        v_flex()
            .border_1()
            .border_color(cx.theme().border)
            .rounded(cx.theme().radius)
            .overflow_hidden()
            .child(
                h_flex()
                    .w_full()
                    .gap_3()
                    .px_3()
                    .py_2()
                    .bg(cx.theme().table_head)
                    .text_color(cx.theme().table_head_foreground)
                    .child(Label::new(t!("models.text.table.model")).text_xs().flex_1())
                    .child(Label::new(t!("models.text.table.provider")).text_xs())
                    .child(
                        v_flex()
                            .w(px(96.0))
                            .flex_shrink_0()
                            .child(Label::new(t!("models.text.table.context")).text_xs()),
                    )
                    .child(
                        v_flex()
                            .w(px(96.0))
                            .flex_shrink_0()
                            .child(Label::new(t!("models.text.table.max_output")).text_xs()),
                    )
                    .child(
                        v_flex()
                            .w(px(150.0))
                            .flex_shrink_0()
                            .child(Label::new(t!("models.text.table.reasoning")).text_xs()),
                    ),
            )
            .child(rows)
            .into_any_element()
    }

    fn render_detail(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some((entry, model)) = self.selected_model_config() else {
            return v_flex().into_any_element();
        };
        v_flex()
            .w(px(300.0))
            .flex_shrink_0()
            .gap_3()
            .p_3()
            .border_1()
            .border_color(cx.theme().border)
            .rounded(cx.theme().radius)
            .child(Label::new(model.label.clone()).text_sm())
            .child(Label::new(t!("models.text.detail")).text_xs())
            .child(detail_line(
                t!("models.text.model_id").into_owned(),
                model.id.clone(),
                cx.theme(),
            ))
            .child(detail_line(
                t!("models.text.table.provider").into_owned(),
                entry.config().label.clone(),
                cx.theme(),
            ))
            .child(detail_line(
                t!("models.text.table.context").into_owned(),
                optional_tokens_label(model.context_window),
                cx.theme(),
            ))
            .child(detail_line(
                t!("models.text.table.max_output").into_owned(),
                optional_tokens_label(model.max_output_tokens),
                cx.theme(),
            ))
            .child(detail_line(
                t!("models.text.table.reasoning").into_owned(),
                reasoning_summary(&model.reasoning_efforts),
                cx.theme(),
            ))
            .child(
                Button::new("text-model-edit")
                    .outline()
                    .with_size(control_size(cx))
                    .label(t!("models.text.edit_model"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        let model = this.selected_model_config().map(|(_, model)| model.clone());
                        this.open_model_editor(model, window, cx);
                    })),
            )
            .into_any_element()
    }

    fn render_page(&mut self, cx: &mut Context<Self>) -> AnyElement {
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
            chips = chips.child(
                Button::new(format!("text-provider-{id}"))
                    .ghost()
                    .label(label)
                    .selected(selected_provider.as_deref() == Some(id.as_str()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.selected_provider = Some(id.clone());
                        this.selected_model = None;
                        this.sync_selection();
                        cx.notify();
                    })),
            );
        }
        let body = match self.selected_entry() {
            Some(entry) => h_flex()
                .gap_3()
                .items_start()
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(self.render_table(entry, cx)),
                )
                .child(self.render_detail(cx))
                .into_any_element(),
            None => v_flex()
                .p_6()
                .child(
                    Label::new(t!("models.text.empty").into_owned())
                        .text_sm()
                        .text_color(cx.theme().muted_foreground),
                )
                .into_any_element(),
        };
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        Label::new(t!("models.count", count = model_count).into_owned()).text_sm(),
                    )
                    .child(
                        Button::new("text-provider-add")
                            .primary()
                            .with_size(control_size(cx))
                            .label(t!("models.text.add_provider"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_provider_editor(None, window, cx);
                            })),
                    )
                    .when_some(selected_provider.clone(), |row, _| {
                        row.child(
                            Button::new("text-provider-edit")
                                .ghost()
                                .with_size(control_size(cx))
                                .label(t!("models.text.edit_provider"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    let provider =
                                        this.selected_entry().map(|entry| entry.config().clone());
                                    this.open_provider_editor(provider, window, cx);
                                })),
                        )
                        .child(
                            Button::new("text-model-add")
                                .ghost()
                                .with_size(control_size(cx))
                                .label(t!("models.text.add_model"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_model_editor(None, window, cx);
                                })),
                        )
                    }),
            )
            .child(chips)
            .child(body)
            .when_some(self.notice.as_ref(), |view, notice| {
                view.child(
                    Label::new(notice.clone())
                        .text_xs()
                        .text_color(cx.theme().success),
                )
            })
            .into_any_element()
    }
}

impl Render for TextModelsPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.render_page(cx)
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
        window.open_dialog(cx, move |dialog, _, cx| {
            let page = page.clone();
            let key = key.clone();
            let provider_id = provider_id.clone();
            let fields = fields.clone();
            let hint = hint.clone();
            let label = label.clone();
            dialog
                .title(title.clone())
                .w(px(460.0))
                .child(
                    v_flex()
                        .gap_2()
                        .child(Label::new(label.clone()).text_sm())
                        .children(fields.iter().map(|(_, label, input)| {
                            v_flex()
                                .gap_1()
                                .child(Label::new(label.clone()).text_xs())
                                .child(Input::new(input))
                                .into_any_element()
                        }))
                        .child(Label::new(t!("models.text.api_key")).text_xs())
                        .child(Input::new(&key).mask_toggle())
                        .child(
                            Label::new(hint.clone())
                                .text_xs()
                                .text_color(cx.theme().muted_foreground),
                        ),
                )
                .footer(
                    DialogFooter::new()
                        .gap_2()
                        .child(
                            Button::new("media-provider-cancel")
                                .outline()
                                .with_size(control_size(cx))
                                .label(t!("shell.action.cancel"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("media-provider-save")
                                .primary()
                                .with_size(control_size(cx))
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
        window.open_dialog(cx, move |dialog, _, cx| {
            let page = page.clone();
            let amount = amount.clone();
            let enabled = enabled.clone();
            let provider = provider.clone();
            let enabled_now = *enabled.read(cx);
            dialog
                .title(title.clone())
                .w(px(360.0))
                .child(
                    v_flex()
                        .gap_2()
                        .child(
                            Checkbox::new("media-reminder-enabled")
                                .label(t!("models.media.reminder_enabled").into_owned())
                                .checked(enabled_now)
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
                        .child(Label::new(t!("models.media.reminder_amount")).text_xs())
                        .child(Input::new(&amount)),
                )
                .footer(
                    DialogFooter::new()
                        .gap_2()
                        .child(
                            Button::new("media-reminder-cancel")
                                .outline()
                                .with_size(control_size(cx))
                                .label(t!("shell.action.cancel"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("media-reminder-save")
                                .primary()
                                .with_size(control_size(cx))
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
        let mut rows = v_flex();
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
                let status = if entry.has_api_key() {
                    t!("models.media.status_ready").into_owned()
                } else {
                    t!("models.media.status_unconfigured").into_owned()
                };
                rows = rows.child(
                    h_flex()
                        .id(format!("media-model-row-{provider}-{model_id}"))
                        .w_full()
                        .gap_3()
                        .px_3()
                        .py_2()
                        .items_center()
                        .border_b_1()
                        .border_color(cx.theme().table_row_border)
                        .when(selected, |row| row.bg(cx.theme().table_active))
                        .on_click(cx.listener({
                            let provider = provider.clone();
                            let model_id = model_id.clone();
                            move |this, _, _, cx| {
                                this.selected_model = Some((provider.clone(), model_id.clone()));
                                cx.notify();
                            }
                        }))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .child(Label::new(model.label.clone()).text_sm()),
                        )
                        .child(
                            Label::new(entry.descriptor().label.clone())
                                .text_xs()
                                .text_color(cx.theme().muted_foreground),
                        )
                        .child(
                            v_flex()
                                .w(px(80.0))
                                .flex_shrink_0()
                                .child(Label::new(media_type_label(media_type)).text_xs()),
                        )
                        .child(
                            v_flex()
                                .w(px(96.0))
                                .flex_shrink_0()
                                .child(Label::new(status).text_xs()),
                        ),
                );
                visible_rows += 1;
            }
        }
        v_flex()
            .border_1()
            .border_color(cx.theme().border)
            .rounded(cx.theme().radius)
            .overflow_hidden()
            .child(
                h_flex()
                    .w_full()
                    .gap_3()
                    .px_3()
                    .py_2()
                    .bg(cx.theme().table_head)
                    .text_color(cx.theme().table_head_foreground)
                    .child(Label::new(t!("models.text.table.model")).text_xs().flex_1())
                    .child(Label::new(t!("models.text.table.provider")).text_xs())
                    .child(
                        v_flex()
                            .w(px(80.0))
                            .flex_shrink_0()
                            .child(Label::new(t!("models.media.type")).text_xs()),
                    )
                    .child(
                        v_flex()
                            .w(px(96.0))
                            .flex_shrink_0()
                            .child(Label::new(t!("models.media.status")).text_xs()),
                    ),
            )
            .when(visible_rows == 0, |table| {
                table.child(
                    v_flex().px_3().py_6().child(
                        Label::new(t!("models.media.empty"))
                            .text_sm()
                            .text_color(cx.theme().muted_foreground),
                    ),
                )
            })
            .child(rows)
            .into_any_element()
    }

    fn render_detail(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(settings) = self.settings.as_ref() else {
            return v_flex().into_any_element();
        };
        let Some((provider, model_id)) = self.selected_model.as_ref() else {
            return v_flex()
                .w(px(300.0))
                .flex_shrink_0()
                .p_3()
                .child(
                    Label::new(t!("models.media.select_model").into_owned())
                        .text_xs()
                        .text_color(cx.theme().muted_foreground),
                )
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
        let status = if entry.has_api_key() {
            t!("models.media.status_ready").into_owned()
        } else {
            t!("models.media.status_unconfigured").into_owned()
        };
        let balance = self
            .balance
            .as_ref()
            .filter(|(balance_provider, _)| balance_provider == provider)
            .map(|(_, balance)| format!("{} {}", balance.balance, balance.unit));
        v_flex()
            .w(px(300.0))
            .flex_shrink_0()
            .gap_3()
            .p_3()
            .border_1()
            .border_color(cx.theme().border)
            .rounded(cx.theme().radius)
            .child(Label::new(model.label.clone()).text_sm())
            .child(Label::new(t!("models.media.detail")).text_xs())
            .child(detail_line(
                t!("models.text.model_id").into_owned(),
                model.id.clone(),
                cx.theme(),
            ))
            .child(detail_line(
                t!("models.text.table.provider").into_owned(),
                entry.descriptor().label.clone(),
                cx.theme(),
            ))
            .child(detail_line(
                t!("models.media.type").into_owned(),
                media_type.map(media_type_label).unwrap_or_default(),
                cx.theme(),
            ))
            .child(detail_line(
                t!("models.media.status").into_owned(),
                status,
                cx.theme(),
            ))
            .when_some(balance, |view, balance| {
                view.child(detail_line(
                    t!("models.media.balance").into_owned(),
                    balance,
                    cx.theme(),
                ))
            })
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("media-configure")
                            .outline()
                            .with_size(control_size(cx))
                            .label(t!("models.media.configure"))
                            .on_click(cx.listener({
                                let provider = provider.clone();
                                move |this, _, window, cx| {
                                    this.open_configure_dialog(provider.clone(), window, cx);
                                }
                            })),
                    )
                    .child(
                        Button::new("media-balance-refresh")
                            .ghost()
                            .with_size(control_size(cx))
                            .label(t!("models.media.refresh_balance"))
                            .on_click(cx.listener({
                                let provider = provider.clone();
                                move |this, _, _, cx| this.refresh_balance(provider.clone(), cx)
                            })),
                    )
                    .child(
                        Button::new("media-reminder")
                            .ghost()
                            .with_size(control_size(cx))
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

    fn render_page(&mut self, cx: &mut Context<Self>) -> AnyElement {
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
        let has_providers = settings.is_some_and(|settings| !settings.providers().is_empty());
        let mut chips = h_flex().gap_1().flex_wrap().child(
            Button::new("media-provider-all")
                .ghost()
                .label(t!("models.media.filter.all_providers"))
                .selected(selected_provider.is_none())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.selected_provider = None;
                    cx.notify();
                })),
        );
        if let Some(settings) = settings {
            for entry in settings.providers() {
                let id = entry.descriptor().id.clone();
                let label = entry.descriptor().label.clone();
                chips = chips.child(
                    Button::new(format!("media-provider-{id}"))
                        .ghost()
                        .label(label)
                        .selected(selected_provider.as_deref() == Some(id.as_str()))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.selected_provider = Some(id.clone());
                            cx.notify();
                        })),
                );
            }
        }
        let provider_row = h_flex()
            .gap_2()
            .items_center()
            .child(
                Label::new(t!("models.text.table.provider"))
                    .text_xs()
                    .text_color(cx.theme().muted_foreground),
            )
            .child(chips);
        let mut types = h_flex().gap_1();
        for (media_type, key) in [
            (None, "models.media.type.all"),
            (Some(app::MediaType::Image), "models.media.type.image"),
            (Some(app::MediaType::Video), "models.media.type.video"),
            (Some(app::MediaType::Audio), "models.media.type.audio"),
        ] {
            types = types.child(
                Button::new(format!("media-filter-{key}"))
                    .ghost()
                    .compact()
                    .label(t!(key))
                    .selected(self.media_type == media_type)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.media_type = media_type;
                        cx.notify();
                    })),
            );
        }
        let body = h_flex()
            .gap_3()
            .items_start()
            .child(v_flex().flex_1().min_w_0().child(self.render_table(cx)))
            .child(self.render_detail(cx));
        let legacy = self.settings.as_ref();
        v_flex()
            .gap_3()
            .child(
                h_flex().gap_2().items_center().child(
                    Label::new(t!("models.count", count = model_count).into_owned()).text_sm(),
                ),
            )
            .when(has_providers, |page| page.child(provider_row))
            .child(types)
            .child(body)
            .when_some(
                legacy.filter(|settings| !settings.legacy_providers().is_empty()),
                |view, settings| {
                    view.child(Label::new(t!("models.media.legacy_title")).text_sm())
                        .child(
                            v_flex()
                                .gap_1()
                                .children(settings.legacy_providers().iter().map(|provider| {
                                    let file_name = provider.file_name().to_owned();
                                    Button::new(format!("legacy-provider-{file_name}"))
                                        .ghost()
                                        .compact()
                                        .label(file_name.clone())
                                        .selected(
                                            self.legacy_target.as_deref()
                                                == Some(file_name.as_str()),
                                        )
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.legacy_target = Some(file_name.clone());
                                            cx.notify();
                                        }))
                                })),
                        )
                        .when_some(self.legacy_target.as_ref(), |view, file_name| {
                            view.child(
                                Label::new(
                                    t!("models.media.legacy_delete_hint", file = file_name)
                                        .into_owned(),
                                )
                                .text_xs(),
                            )
                            .child(Input::new(&self.legacy_confirmation))
                            .child(
                                Button::new("legacy-provider-delete")
                                    .danger()
                                    .with_size(control_size(cx))
                                    .label(t!("models.delete_provider.action"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.delete_legacy(cx);
                                    })),
                            )
                        })
                },
            )
            .when_some(self.notice.as_ref(), |view, notice| {
                view.child(
                    Label::new(notice.clone())
                        .text_xs()
                        .text_color(cx.theme().success),
                )
            })
            .when_some(self.error.as_ref(), |view, error| {
                view.child(
                    Label::new(crate::i18n::localize_error(error).message)
                        .text_xs()
                        .text_color(cx.theme().danger),
                )
            })
            .into_any_element()
    }
}

impl Render for MediaModelsPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.render_page(cx)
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
