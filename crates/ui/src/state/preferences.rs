use app::{
    AgentApprovalPolicy, AppHandle, PromptTranslator, Settings, SettingsPatch, SettingsRevision,
    ThinkingLevel,
};
use gpui_kit::component::Theme;
use gpui_kit::px;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::Arc;
use theme::{AppearanceMode, PaletteId, ResolvedMode, StyleTheme, ThemePreference};

use crate::i18n::LocalePreference;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MediaPreviewMode {
    #[default]
    Dialog,
    Fullscreen,
}

impl MediaPreviewMode {
    fn as_str(self) -> &'static str {
        match self {
            Self::Dialog => "dialog",
            Self::Fullscreen => "fullscreen",
        }
    }

    fn parse(value: Option<&Value>) -> Self {
        match value.and_then(Value::as_str) {
            Some("fullscreen") => Self::Fullscreen,
            _ => Self::Dialog,
        }
    }
}

const PREFERENCES_FLUSH_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(500);
const PROMPT_TRANSLATION_SAVE_ATTEMPTS: u32 = 3;
const AGENT_THINKING_LEVEL_CAPACITY: usize = 64;

pub const AGENT_DEFAULT_MODEL_KEY: &str = "default";

pub fn agent_model_key(provider_id: &str, model_id: &str) -> String {
    format!("{provider_id}/{model_id}")
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AgentModelPreference {
    provider_id: String,
    model_id: String,
}

fn parse_agent_approval_policy(value: Option<&Value>) -> AgentApprovalPolicy {
    value
        .and_then(|value| serde_json::from_value(value.clone()).ok())
        .unwrap_or_default()
}

fn parse_agent_model_preference(value: Option<&Value>) -> Option<AgentModelPreference> {
    let value = value?;
    let preference: AgentModelPreference = serde_json::from_value(value.clone()).ok()?;
    if preference.provider_id.is_empty() || preference.model_id.is_empty() {
        return None;
    }
    Some(preference)
}

fn prompt_translation_path() -> Vec<String> {
    ["settings", "ui", "promptTranslation"]
        .map(str::to_owned)
        .to_vec()
}

fn parse_prompt_translation(value: Option<&Value>) -> Option<PromptTranslator> {
    PromptTranslator::from_setting_value(value)
}

fn stored_prompt_translation(settings: &Settings) -> Option<PromptTranslator> {
    parse_prompt_translation(
        settings
            .value("settings")
            .and_then(|root| root.get("ui"))
            .and_then(|ui| ui.get("promptTranslation")),
    )
}

fn parse_agent_thinking_levels(value: Option<&Value>) -> BTreeMap<String, Option<ThinkingLevel>> {
    let Some(levels) = value.and_then(Value::as_object) else {
        return BTreeMap::new();
    };
    let mut parsed: BTreeMap<String, Option<ThinkingLevel>> = levels
        .iter()
        .filter_map(|(key, value)| match value {
            Value::Null => Some((key.clone(), None)),
            Value::String(text) => {
                ThinkingLevel::parse(text).map(|level| (key.clone(), Some(level)))
            }
            _ => None,
        })
        .collect();
    trim_agent_thinking_levels(&mut parsed, None);
    parsed
}

fn trim_agent_thinking_levels(
    levels: &mut BTreeMap<String, Option<ThinkingLevel>>,
    keep: Option<&str>,
) {
    while levels.len() > AGENT_THINKING_LEVEL_CAPACITY {
        let oldest = levels
            .keys()
            .find(|key| key.as_str() != AGENT_DEFAULT_MODEL_KEY && Some(key.as_str()) != keep)
            .cloned();
        let Some(oldest) = oldest else {
            break;
        };
        levels.remove(&oldest);
    }
}

fn stored_canvas_perf_detailed(value: Option<&Value>) -> bool {
    value.and_then(Value::as_bool).unwrap_or(false)
}

fn parse_media_muted(value: Option<&Value>) -> bool {
    value.and_then(Value::as_bool).unwrap_or(true)
}

fn parse_media_volume(value: Option<&Value>) -> f32 {
    value
        .and_then(Value::as_f64)
        .filter(|volume| volume.is_finite())
        .map(|volume| volume.clamp(0., 1.) as f32)
        .unwrap_or(1.)
}

fn pending_canvas_perf_detailed(pending: &BTreeMap<Vec<String>, Value>) -> Option<bool> {
    pending
        .iter()
        .find(|(path, _)| {
            path.iter()
                .map(String::as_str)
                .eq(["settings", "logging", "canvas_perf_detailed"])
        })
        .and_then(|(_, value)| value.as_bool())
}

fn merge_setting_path(target: &mut Value, path: &[String], value: Value) {
    let Some((head, tail)) = path.split_first() else {
        *target = value;
        return;
    };
    if !target.is_object() {
        *target = Value::Object(Default::default());
    }
    let Some(object) = target.as_object_mut() else {
        return;
    };
    if tail.is_empty() {
        object.insert(head.clone(), value);
        return;
    }
    let child = object.entry(head.clone()).or_insert(Value::Null);
    merge_setting_path(child, tail, value);
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct WorkspaceLayoutState {
    pub active_canvas: Option<String>,
    pub active_document: Option<String>,
    pub active_mode: String,
    pub left_width: f32,
    pub right_width: f32,
    pub split_ratio: f32,
    pub left_collapsed: bool,
    pub right_collapsed: bool,
    pub expanded_paths: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WindowGeometryState {
    pub x: Option<f32>,
    pub y: Option<f32>,
    pub width: f32,
    pub height: f32,
    pub fullscreen: bool,
}

struct UiPreferencesGlobal(gpui_kit::Entity<UiPreferences>);

impl gpui_kit::Global for UiPreferencesGlobal {}

pub struct UiPreferences {
    handle: AppHandle,
    revision: Option<SettingsRevision>,
    font_scale: u16,
    locale: LocalePreference,
    theme: ThemePreference,
    system_mode: Option<ResolvedMode>,
    primary_color: Option<String>,
    startup_animation: bool,
    media_muted: bool,
    media_volume: f32,
    media_preview_mode: MediaPreviewMode,
    notifications_enabled: bool,
    restore_last_project: bool,
    asset_folders_expanded: bool,
    edge_animation_enabled: bool,
    edge_color_mode: String,
    edge_color: String,
    autosave: bool,
    canvas_perf_detailed: bool,
    rem_revision: u64,
    layouts: BTreeMap<String, WorkspaceLayoutState>,
    window: WindowGeometryState,
    developer_unlocked: bool,
    tips_dismissed: bool,
    first_project_celebrated: bool,
    first_generation_celebrated: bool,
    projects_view: String,
    agent_model: Option<AgentModelPreference>,
    agent_thinking_levels: BTreeMap<String, Option<ThinkingLevel>>,
    agent_approval_policy: AgentApprovalPolicy,
    prompt_translation: Option<PromptTranslator>,
    stored_prompt_translation: Option<PromptTranslator>,
    pending: BTreeMap<Vec<String>, Value>,
    in_flight: BTreeMap<Vec<String>, Value>,
    reduce_motion_modified: bool,
    scheduled: bool,
    flushing: bool,
    flush_generation: u64,
    flush_retries: u32,
    refresh_generation: u64,
    port_bridge: Option<Arc<crate::platform::UiPortBridge>>,
}

impl UiPreferences {
    pub(crate) fn install_global(prefs: gpui_kit::Entity<Self>, cx: &mut gpui_kit::App) {
        cx.set_global(UiPreferencesGlobal(prefs));
    }

    pub(crate) fn global(cx: &gpui_kit::App) -> Option<gpui_kit::Entity<Self>> {
        cx.try_global::<UiPreferencesGlobal>()
            .map(|global| global.0.clone())
    }

    pub fn new(
        handle: AppHandle,
        initial_settings: Option<Settings>,
        cx: &mut gpui_kit::Context<Self>,
    ) -> Self {
        let mut preferences = Self {
            handle,
            revision: None,
            font_scale: 100,
            locale: LocalePreference::System,
            theme: {
                let mut theme = ThemePreference::default();
                theme.style = StyleTheme::Precision;
                theme.appearance = AppearanceMode::System;
                theme
            },
            system_mode: None,
            primary_color: None,
            startup_animation: true,
            media_muted: true,
            media_volume: 1.,
            media_preview_mode: MediaPreviewMode::default(),
            notifications_enabled: true,
            restore_last_project: false,
            asset_folders_expanded: false,
            edge_animation_enabled: true,
            edge_color_mode: "theme".to_owned(),
            edge_color: "#5b8cff".to_owned(),
            autosave: true,
            canvas_perf_detailed: false,
            rem_revision: 0,
            layouts: BTreeMap::new(),
            window: WindowGeometryState {
                x: None,
                y: None,
                width: 1280.0,
                height: 800.0,
                fullscreen: false,
            },
            developer_unlocked: false,
            tips_dismissed: false,
            first_project_celebrated: false,
            first_generation_celebrated: false,
            projects_view: "grid".to_owned(),
            agent_model: None,
            agent_thinking_levels: BTreeMap::new(),
            agent_approval_policy: AgentApprovalPolicy::default(),
            prompt_translation: None,
            stored_prompt_translation: None,
            pending: BTreeMap::new(),
            in_flight: BTreeMap::new(),
            reduce_motion_modified: false,
            scheduled: false,
            flushing: false,
            flush_generation: 0,
            flush_retries: 0,
            refresh_generation: 0,
            port_bridge: None,
        };
        match initial_settings {
            Some(settings) => preferences.apply_settings(settings),
            None => preferences.refresh(cx),
        }
        preferences.apply_theme(cx);
        preferences.apply_locale();
        preferences
    }

    pub fn attach_port_bridge(&mut self, bridge: Arc<crate::platform::UiPortBridge>) {
        bridge.set_notifications_enabled(self.notifications_enabled);
        self.port_bridge = Some(bridge);
    }

    pub fn refresh(&mut self, cx: &mut gpui_kit::Context<Self>) {
        self.refresh_generation = self.refresh_generation.wrapping_add(1);
        let generation = self.refresh_generation;
        let handle = self.handle.clone();
        cx.spawn(async move |this, cx| {
            let settings = match handle.settings().await {
                Ok(settings) => settings,
                Err(error) => {
                    logging::warn!(
                        error.code = %error.code(),
                        error.id = %error.id(),
                        "settings unavailable for ui preferences"
                    );
                    if let Some(this) = this.upgrade() {
                        this.update(cx, |preferences, cx| {
                            if preferences.refresh_generation == generation
                                && preferences.revision.is_none()
                                && preferences.abandon_prompt_translation()
                            {
                                crate::state::ErrorCenter::report("state.preferences", error, cx);
                                cx.notify();
                            }
                        });
                    }
                    return;
                }
            };
            if let Some(this) = this.upgrade() {
                this.update(cx, |preferences, cx| {
                    if preferences.refresh_generation != generation {
                        return;
                    }
                    let previous_locale = preferences.locale;
                    if preferences.pending.is_empty() && preferences.in_flight.is_empty() {
                        preferences.apply_settings(settings);
                    } else {
                        preferences.stored_prompt_translation =
                            stored_prompt_translation(&settings);
                        let revision = settings.revision().clone();
                        let mut root = settings.value("settings").cloned().unwrap_or(Value::Null);
                        for (path, value) in &preferences.in_flight {
                            if path.first().is_some_and(|key| key == "settings") {
                                merge_setting_path(&mut root, &path[1..], value.clone());
                            }
                        }
                        for (path, value) in &preferences.pending {
                            if path.first().is_some_and(|key| key == "settings") {
                                merge_setting_path(&mut root, &path[1..], value.clone());
                            }
                        }
                        preferences.apply_settings_value(revision, root);
                        if !preferences.pending.is_empty() {
                            preferences.flush(cx);
                        }
                    }
                    preferences.apply_theme(cx);
                    if preferences.locale != previous_locale {
                        preferences.apply_locale();
                        crate::shell::menu_and_window::sync_keymap_and_menus(cx);
                        cx.refresh_windows();
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn apply_settings(&mut self, settings: Settings) {
        self.stored_prompt_translation = stored_prompt_translation(&settings);
        let revision = settings.revision().clone();
        let root = settings.value("settings").cloned().unwrap_or(Value::Null);
        self.apply_settings_value(revision, root);
    }

    fn apply_settings_value(&mut self, revision: SettingsRevision, root: Value) {
        self.revision = Some(revision);
        let ui = root.get("ui");
        let general = root.get("general");
        self.font_scale = ui
            .and_then(|value| value.get("fontScale"))
            .and_then(Value::as_u64)
            .map(|value| value.clamp(85, 125) as u16)
            .unwrap_or(100);
        self.locale = crate::i18n::locale_from_setting(
            ui.and_then(|value| value.get("language"))
                .and_then(Value::as_str),
        );
        self.theme.style = if ui
            .and_then(|value| value.get("theme_style"))
            .and_then(Value::as_str)
            .is_some_and(|style| style.eq_ignore_ascii_case("tactile"))
        {
            StyleTheme::Tactile
        } else {
            StyleTheme::Precision
        };
        self.theme.palette = PaletteId(
            ui.and_then(|value| value.get("theme_palette"))
                .and_then(Value::as_str)
                .unwrap_or("graphite")
                .to_owned(),
        );
        self.theme.appearance = match ui
            .and_then(|value| value.get("theme"))
            .and_then(Value::as_str)
            .unwrap_or("system")
        {
            "light" => AppearanceMode::Light,
            "dark" => AppearanceMode::Dark,
            _ => AppearanceMode::System,
        };
        self.primary_color = ui
            .and_then(|value| value.get("primaryColor"))
            .and_then(Value::as_str)
            .filter(|color| !color.eq_ignore_ascii_case(LEGACY_DEFAULT_PRIMARY_COLOR))
            .map(str::to_owned);
        self.theme.accent_override = self.primary_color.as_deref().and_then(parse_hex);
        self.startup_animation = ui
            .and_then(|value| value.get("startupAnimation"))
            .and_then(Value::as_bool)
            .unwrap_or(true);
        self.media_muted = parse_media_muted(ui.and_then(|value| value.get("mediaMuted")));
        self.media_volume = parse_media_volume(ui.and_then(|value| value.get("mediaVolume")));
        self.media_preview_mode =
            MediaPreviewMode::parse(ui.and_then(|value| value.get("mediaPreviewMode")));
        self.notifications_enabled = general
            .and_then(|value| value.get("agentNotificationsEnabled"))
            .and_then(Value::as_bool)
            .unwrap_or(true);
        if let Some(bridge) = &self.port_bridge {
            bridge.set_notifications_enabled(self.notifications_enabled);
        }
        self.restore_last_project = general
            .and_then(|value| value.get("restoreLastProject"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        self.asset_folders_expanded = general
            .and_then(|value| value.get("assetFoldersExpanded"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        self.edge_animation_enabled = general
            .and_then(|value| value.get("canvasEdgeAnimationEnabled"))
            .and_then(Value::as_bool)
            .unwrap_or(true);
        self.edge_color_mode = general
            .and_then(|value| value.get("canvasEdgeColorMode"))
            .and_then(Value::as_str)
            .unwrap_or("theme")
            .to_owned();
        self.edge_color = general
            .and_then(|value| value.get("canvasEdgeColor"))
            .and_then(Value::as_str)
            .unwrap_or("#5b8cff")
            .to_owned();
        self.autosave = ui
            .and_then(|value| value.get("document"))
            .and_then(|value| value.get("autosave"))
            .and_then(Value::as_bool)
            .unwrap_or(true);
        self.canvas_perf_detailed =
            pending_canvas_perf_detailed(&self.pending).unwrap_or_else(|| {
                stored_canvas_perf_detailed(
                    root.get("logging")
                        .and_then(|value| value.get("canvas_perf_detailed")),
                )
            });
        crate::canvas::perf::set_detailed(self.canvas_perf_detailed);
        self.projects_view = ui
            .and_then(|value| value.get("projects"))
            .and_then(|value| value.get("view"))
            .and_then(Value::as_str)
            .unwrap_or("grid")
            .to_owned();
        let agent = ui.and_then(|value| value.get("agent"));
        self.agent_model = parse_agent_model_preference(agent.and_then(|value| value.get("model")));
        self.agent_thinking_levels =
            parse_agent_thinking_levels(agent.and_then(|value| value.get("thinkingLevels")));
        self.agent_approval_policy =
            parse_agent_approval_policy(agent.and_then(|value| value.get("approval_policy")));
        self.prompt_translation =
            parse_prompt_translation(ui.and_then(|value| value.get("promptTranslation")));
        self.tips_dismissed = ui
            .and_then(|value| value.get("home"))
            .and_then(|value| value.get("tips_dismissed"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        self.first_project_celebrated = ui
            .and_then(|value| value.get("first_project_celebrated"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        self.first_generation_celebrated = ui
            .and_then(|value| value.get("first_generation_celebrated"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        self.developer_unlocked = ui
            .and_then(|value| value.get("developer_unlocked"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if let Some(layouts) = ui
            .and_then(|value| value.get("workspace_layouts"))
            .and_then(Value::as_object)
        {
            self.layouts = layouts
                .iter()
                .filter_map(|(key, value)| {
                    serde_json::from_value(value.clone())
                        .ok()
                        .map(|layout| (key.clone(), layout))
                })
                .collect();
        }
        if let Some(window) = ui
            .and_then(|value| value.get("window"))
            .and_then(Value::as_object)
            && let Ok(window) = serde_json::from_value(Value::Object(window.clone()))
        {
            self.window = window;
        }
    }

    pub fn font_scale(&self) -> u16 {
        self.font_scale
    }

    pub fn set_font_scale(&mut self, scale: u16, cx: &mut gpui_kit::Context<Self>) {
        let scale = scale.clamp(85, 125);
        self.font_scale = (scale / 5) * 5;
        self.apply_font_scale(cx);
        self.rem_revision = self.rem_revision.saturating_add(1);
        self.queue(
            vec![
                "settings".to_owned(),
                "ui".to_owned(),
                "fontScale".to_owned(),
            ],
            Value::from(self.font_scale),
            cx,
        );
        cx.notify();
    }

    pub fn apply_font_scale(&self, cx: &mut gpui_kit::Context<Self>) {
        let size = 14.0 * f32::from(self.font_scale) / 100.0;
        Theme::update(cx, |theme| {
            theme.font_size = px(size);
        });
    }

    pub fn theme_preference(&self) -> &ThemePreference {
        &self.theme
    }

    pub fn set_theme_preference(
        &mut self,
        preference: ThemePreference,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        self.theme = preference;
        self.primary_color = self.theme.accent_override.map(format_hex);
        self.apply_theme(cx);
        self.rem_revision = self.rem_revision.saturating_add(1);
        self.queue(
            vec!["settings".to_owned(), "ui".to_owned(), "theme".to_owned()],
            Value::String(
                match self.theme.appearance {
                    AppearanceMode::System => "system",
                    AppearanceMode::Light => "light",
                    AppearanceMode::Dark => "dark",
                }
                .to_owned(),
            ),
            cx,
        );
        self.queue(
            vec![
                "settings".to_owned(),
                "ui".to_owned(),
                "theme_style".to_owned(),
            ],
            Value::String(
                match self.theme.style {
                    StyleTheme::Precision => "precision",
                    StyleTheme::Tactile => "tactile",
                    _ => "precision",
                }
                .to_owned(),
            ),
            cx,
        );
        self.queue(
            vec![
                "settings".to_owned(),
                "ui".to_owned(),
                "theme_palette".to_owned(),
            ],
            Value::String(self.theme.palette.0.clone()),
            cx,
        );
        self.queue(
            vec![
                "settings".to_owned(),
                "ui".to_owned(),
                "primaryColor".to_owned(),
            ],
            self.primary_color
                .clone()
                .map(Value::String)
                .unwrap_or(Value::Null),
            cx,
        );
        cx.notify();
    }

    pub fn system_mode(&self) -> Option<ResolvedMode> {
        self.system_mode
    }

    pub fn set_system_mode(&mut self, mode: ResolvedMode, cx: &mut gpui_kit::Context<Self>) {
        if self.system_mode == Some(mode) {
            return;
        }
        self.system_mode = Some(mode);
        if self.theme.appearance == AppearanceMode::System {
            self.apply_theme(cx);
            cx.refresh_windows();
        }
        cx.notify();
    }

    pub fn apply_theme(&self, cx: &mut gpui_kit::Context<Self>) {
        let registry = theme::ThemeRegistry::with_builtins();
        let resolved = registry.resolve(&self.theme, self.system_mode);
        theme::install(resolved, cx);
        self.apply_font_scale(cx);
    }

    fn apply_locale(&self) {
        crate::i18n::apply_locale(self.locale, None);
    }

    pub fn locale(&self) -> LocalePreference {
        self.locale
    }

    pub fn set_locale(&mut self, locale: LocalePreference, cx: &mut gpui_kit::Context<Self>) {
        self.locale = locale;
        self.apply_locale();
        crate::shell::menu_and_window::sync_keymap_and_menus(cx);
        cx.refresh_windows();
        self.queue(
            vec![
                "settings".to_owned(),
                "ui".to_owned(),
                "language".to_owned(),
            ],
            Value::String(crate::i18n::setting_from_locale(locale).to_owned()),
            cx,
        );
        cx.notify();
    }

    pub fn set_theme_style(&mut self, style: StyleTheme, cx: &mut gpui_kit::Context<Self>) {
        self.theme.style = style;
        self.apply_theme(cx);
        self.queue(
            vec![
                "settings".to_owned(),
                "ui".to_owned(),
                "theme_style".to_owned(),
            ],
            Value::String(
                match style {
                    StyleTheme::Precision => "precision",
                    StyleTheme::Tactile => "tactile",
                    _ => "precision",
                }
                .to_owned(),
            ),
            cx,
        );
        cx.notify();
    }

    pub fn set_theme_palette(&mut self, palette: &str, cx: &mut gpui_kit::Context<Self>) {
        self.theme.palette = PaletteId(palette.to_owned());
        self.apply_theme(cx);
        self.queue(
            vec![
                "settings".to_owned(),
                "ui".to_owned(),
                "theme_palette".to_owned(),
            ],
            Value::String(palette.to_owned()),
            cx,
        );
        cx.notify();
    }

    pub fn set_primary_color(&mut self, color: Option<String>, cx: &mut gpui_kit::Context<Self>) {
        self.primary_color = color;
        self.theme.accent_override = self.primary_color.as_deref().and_then(parse_hex);
        self.apply_theme(cx);
        self.queue(
            vec![
                "settings".to_owned(),
                "ui".to_owned(),
                "primaryColor".to_owned(),
            ],
            self.primary_color
                .clone()
                .map(Value::String)
                .unwrap_or(Value::Null),
            cx,
        );
        cx.notify();
    }

    pub fn rem_revision(&self) -> u64 {
        self.rem_revision
    }

    pub fn startup_animation(&self) -> bool {
        self.startup_animation
    }

    pub fn media_muted(&self) -> bool {
        self.media_muted
    }

    pub fn media_volume(&self) -> f32 {
        self.media_volume
    }

    pub fn set_media_audio(&mut self, muted: bool, volume: f32, cx: &mut gpui_kit::Context<Self>) {
        self.media_muted = muted;
        if volume.is_finite() {
            self.media_volume = volume.clamp(0., 1.);
        }
        self.queue(
            vec![
                "settings".to_owned(),
                "ui".to_owned(),
                "mediaMuted".to_owned(),
            ],
            Value::Bool(self.media_muted),
            cx,
        );
        self.queue(
            vec![
                "settings".to_owned(),
                "ui".to_owned(),
                "mediaVolume".to_owned(),
            ],
            serde_json::json!(self.media_volume),
            cx,
        );
    }

    pub fn media_preview_mode(&self) -> MediaPreviewMode {
        self.media_preview_mode
    }

    pub fn set_media_preview_mode(
        &mut self,
        mode: MediaPreviewMode,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        self.media_preview_mode = mode;
        self.queue(
            vec![
                "settings".to_owned(),
                "ui".to_owned(),
                "mediaPreviewMode".to_owned(),
            ],
            Value::String(mode.as_str().to_owned()),
            cx,
        );
        cx.notify();
    }

    pub fn notifications_enabled(&self) -> bool {
        self.notifications_enabled
    }

    pub fn restore_last_project(&self) -> bool {
        self.restore_last_project
    }

    pub fn asset_folders_expanded(&self) -> bool {
        self.asset_folders_expanded
    }

    pub fn edge_animation_enabled(&self) -> bool {
        self.edge_animation_enabled
    }

    pub fn edge_color_mode(&self) -> &str {
        &self.edge_color_mode
    }

    pub fn edge_color(&self) -> &str {
        &self.edge_color
    }

    pub fn autosave(&self) -> bool {
        self.autosave
    }

    pub fn projects_view(&self) -> &str {
        &self.projects_view
    }

    pub fn tips_dismissed(&self) -> bool {
        self.tips_dismissed
    }

    pub fn first_project_celebrated(&self) -> bool {
        self.first_project_celebrated
    }

    pub fn set_first_project_celebrated(
        &mut self,
        celebrated: bool,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        self.first_project_celebrated = celebrated;
        self.queue(
            vec![
                "settings".to_owned(),
                "ui".to_owned(),
                "first_project_celebrated".to_owned(),
            ],
            Value::Bool(celebrated),
            cx,
        );
    }

    pub fn first_generation_celebrated(&self) -> bool {
        self.first_generation_celebrated
    }

    pub fn set_first_generation_celebrated(
        &mut self,
        celebrated: bool,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        self.first_generation_celebrated = celebrated;
        self.queue(
            vec![
                "settings".to_owned(),
                "ui".to_owned(),
                "first_generation_celebrated".to_owned(),
            ],
            Value::Bool(celebrated),
            cx,
        );
    }

    pub fn developer_unlocked(&self) -> bool {
        self.developer_unlocked
    }

    pub fn window(&self) -> &WindowGeometryState {
        &self.window
    }

    pub fn set_window_geometry(
        &mut self,
        geometry: WindowGeometryState,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        if self.window == geometry {
            return;
        }
        self.window = geometry.clone();
        let value = serde_json::to_value(&geometry).unwrap_or(serde_json::Value::Null);
        self.queue(
            vec!["settings".to_owned(), "ui".to_owned(), "window".to_owned()],
            value,
            cx,
        );
    }

    pub fn layout_for(&self, project: &str) -> Option<&WorkspaceLayoutState> {
        self.layouts.get(project)
    }

    pub fn store_layout(
        &mut self,
        project: String,
        layout: WorkspaceLayoutState,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        self.layouts.insert(project, layout);
        while self.layouts.len() > 20 {
            if let Some(key) = self.layouts.keys().next().cloned() {
                self.layouts.remove(&key);
            }
        }
        if let Ok(value) = serde_json::to_value(&self.layouts) {
            self.queue(
                vec![
                    "settings".to_owned(),
                    "ui".to_owned(),
                    "workspace_layouts".to_owned(),
                ],
                value,
                cx,
            );
        }
    }

    pub fn set_tips_dismissed(&mut self, dismissed: bool, cx: &mut gpui_kit::Context<Self>) {
        self.tips_dismissed = dismissed;
        self.queue(
            vec![
                "settings".to_owned(),
                "ui".to_owned(),
                "home".to_owned(),
                "tips_dismissed".to_owned(),
            ],
            Value::Bool(dismissed),
            cx,
        );
    }

    pub fn set_projects_view(&mut self, view: &str, cx: &mut gpui_kit::Context<Self>) {
        self.projects_view = view.to_owned();
        self.queue(
            vec![
                "settings".to_owned(),
                "ui".to_owned(),
                "projects".to_owned(),
            ],
            serde_json::json!({"view": view}),
            cx,
        );
    }

    pub fn agent_model(&self) -> Option<(&str, &str)> {
        self.agent_model
            .as_ref()
            .map(|model| (model.provider_id.as_str(), model.model_id.as_str()))
    }

    pub fn agent_thinking_levels(&self) -> &BTreeMap<String, Option<ThinkingLevel>> {
        &self.agent_thinking_levels
    }

    pub fn agent_thinking_level(&self, key: &str) -> Option<Option<ThinkingLevel>> {
        self.agent_thinking_levels.get(key).copied()
    }

    pub fn agent_approval_policy(&self) -> AgentApprovalPolicy {
        self.agent_approval_policy
    }

    pub fn set_agent_approval_policy(
        &mut self,
        policy: AgentApprovalPolicy,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        if self.agent_approval_policy == policy {
            return;
        }
        self.agent_approval_policy = policy;
        let value = serde_json::to_value(policy).unwrap_or(Value::Null);
        self.queue(
            vec![
                "settings".to_owned(),
                "ui".to_owned(),
                "agent".to_owned(),
                "approval_policy".to_owned(),
            ],
            value,
            cx,
        );
    }

    pub fn prompt_translation(&self) -> Option<&PromptTranslator> {
        self.prompt_translation.as_ref()
    }

    pub fn prompt_translation_saving(&self) -> bool {
        let path = prompt_translation_path();
        self.pending.contains_key(&path) || self.in_flight.contains_key(&path)
    }

    fn show_stored_prompt_translation_unless_saving(&mut self) {
        if !self.prompt_translation_saving() {
            self.prompt_translation = self.stored_prompt_translation.clone();
        }
    }

    fn abandon_prompt_translation(&mut self) -> bool {
        let abandoned = self.pending.remove(&prompt_translation_path()).is_some();
        self.show_stored_prompt_translation_unless_saving();
        abandoned
    }

    pub fn set_prompt_translation(
        &mut self,
        translator: Option<PromptTranslator>,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        if self.prompt_translation == translator {
            return;
        }
        let value = serde_json::to_value(translator.as_ref()).unwrap_or(Value::Null);
        self.prompt_translation = translator;
        self.queue(prompt_translation_path(), value, cx);
        self.flush(cx);
    }

    pub fn set_agent_model(
        &mut self,
        selection: Option<(String, String)>,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        let model = selection.map(|(provider_id, model_id)| AgentModelPreference {
            provider_id,
            model_id,
        });
        if self.agent_model == model {
            return;
        }
        self.agent_model = model;
        let value = serde_json::to_value(self.agent_model.as_ref()).unwrap_or(Value::Null);
        self.queue(
            vec![
                "settings".to_owned(),
                "ui".to_owned(),
                "agent".to_owned(),
                "model".to_owned(),
            ],
            value,
            cx,
        );
    }

    pub fn set_agent_thinking_level(
        &mut self,
        key: String,
        level: Option<ThinkingLevel>,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        if self.agent_thinking_levels.get(&key) == Some(&level) {
            return;
        }
        self.agent_thinking_levels.insert(key.clone(), level);
        trim_agent_thinking_levels(&mut self.agent_thinking_levels, Some(&key));
        let value = serde_json::to_value(&self.agent_thinking_levels).unwrap_or(Value::Null);
        self.queue(
            vec![
                "settings".to_owned(),
                "ui".to_owned(),
                "agent".to_owned(),
                "thinkingLevels".to_owned(),
            ],
            value,
            cx,
        );
    }

    pub fn set_startup_animation(&mut self, enabled: bool, cx: &mut gpui_kit::Context<Self>) {
        self.startup_animation = enabled;
        self.queue(
            vec![
                "settings".to_owned(),
                "ui".to_owned(),
                "startupAnimation".to_owned(),
            ],
            Value::Bool(enabled),
            cx,
        );
    }

    pub fn set_notifications_enabled(&mut self, enabled: bool, cx: &mut gpui_kit::Context<Self>) {
        self.notifications_enabled = enabled;
        if let Some(bridge) = &self.port_bridge {
            bridge.set_notifications_enabled(enabled);
        }
        self.queue(
            vec![
                "settings".to_owned(),
                "general".to_owned(),
                "agentNotificationsEnabled".to_owned(),
            ],
            Value::Bool(enabled),
            cx,
        );
    }

    pub fn set_restore_last_project(&mut self, enabled: bool, cx: &mut gpui_kit::Context<Self>) {
        self.restore_last_project = enabled;
        self.queue(
            vec![
                "settings".to_owned(),
                "general".to_owned(),
                "restoreLastProject".to_owned(),
            ],
            Value::Bool(enabled),
            cx,
        );
    }

    pub fn set_asset_folders_expanded(&mut self, expanded: bool, cx: &mut gpui_kit::Context<Self>) {
        self.asset_folders_expanded = expanded;
        self.queue(
            vec![
                "settings".to_owned(),
                "general".to_owned(),
                "assetFoldersExpanded".to_owned(),
            ],
            Value::Bool(expanded),
            cx,
        );
    }

    pub fn set_edge_animation_enabled(&mut self, enabled: bool, cx: &mut gpui_kit::Context<Self>) {
        self.edge_animation_enabled = enabled;
        self.queue(
            vec![
                "settings".to_owned(),
                "general".to_owned(),
                "canvasEdgeAnimationEnabled".to_owned(),
            ],
            Value::Bool(enabled),
            cx,
        );
    }

    pub fn set_edge_color_mode(&mut self, mode: &str, cx: &mut gpui_kit::Context<Self>) {
        self.edge_color_mode = mode.to_owned();
        self.queue(
            vec![
                "settings".to_owned(),
                "general".to_owned(),
                "canvasEdgeColorMode".to_owned(),
            ],
            Value::String(mode.to_owned()),
            cx,
        );
    }

    pub fn set_edge_color(&mut self, color: &str, cx: &mut gpui_kit::Context<Self>) {
        self.edge_color = color.to_owned();
        self.queue(
            vec![
                "settings".to_owned(),
                "general".to_owned(),
                "canvasEdgeColor".to_owned(),
            ],
            Value::String(color.to_owned()),
            cx,
        );
    }

    pub fn set_autosave(&mut self, enabled: bool, cx: &mut gpui_kit::Context<Self>) {
        self.autosave = enabled;
        self.queue(
            vec![
                "settings".to_owned(),
                "ui".to_owned(),
                "document".to_owned(),
                "autosave".to_owned(),
            ],
            Value::Bool(enabled),
            cx,
        );
    }

    pub fn canvas_perf_detailed(&self) -> bool {
        self.canvas_perf_detailed
    }

    pub fn set_canvas_perf_detailed(&mut self, enabled: bool, cx: &mut gpui_kit::Context<Self>) {
        self.canvas_perf_detailed = enabled;
        crate::canvas::perf::set_detailed(enabled);
        self.queue(
            vec![
                "settings".to_owned(),
                "logging".to_owned(),
                "canvas_perf_detailed".to_owned(),
            ],
            Value::Bool(enabled),
            cx,
        );
        cx.notify();
    }

    pub fn set_developer_unlocked(&mut self, unlocked: bool, cx: &mut gpui_kit::Context<Self>) {
        self.developer_unlocked = unlocked;
        self.queue(
            vec![
                "settings".to_owned(),
                "ui".to_owned(),
                "developer_unlocked".to_owned(),
            ],
            Value::Bool(unlocked),
            cx,
        );
    }

    pub fn set_setting(
        &mut self,
        path: Vec<String>,
        value: Value,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        self.queue(path, value, cx);
    }

    pub fn set_root(&mut self, key: &str, value: Value, cx: &mut gpui_kit::Context<Self>) {
        self.queue(vec!["settings".to_owned(), key.to_owned()], value, cx);
    }

    pub fn revision(&self) -> Option<&SettingsRevision> {
        self.revision.as_ref()
    }

    pub fn reduce_motion_modified(&self) -> bool {
        self.reduce_motion_modified
    }

    fn queue(&mut self, path: Vec<String>, value: Value, cx: &mut gpui_kit::Context<Self>) {
        if path
            .iter()
            .map(String::as_str)
            .eq(["settings", "ui", "reduce_motion"])
        {
            self.reduce_motion_modified = true;
        }
        self.pending.insert(path, value);
        self.flush_retries = 0;
        cx.notify();
        self.schedule_flush(cx);
    }

    fn schedule_flush(&mut self, cx: &mut gpui_kit::Context<Self>) {
        if self.scheduled {
            return;
        }
        self.scheduled = true;
        self.flush_generation = self.flush_generation.saturating_add(1);
        let generation = self.flush_generation;
        let delay = PREFERENCES_FLUSH_DEBOUNCE * 2u32.saturating_pow(self.flush_retries.min(6));
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |preferences, cx| {
                    if preferences.flush_generation != generation {
                        return;
                    }
                    preferences.flush(cx);
                });
            }
        })
        .detach();
    }

    fn flush(&mut self, cx: &mut gpui_kit::Context<Self>) {
        self.scheduled = false;
        if self.flushing || self.pending.is_empty() {
            return;
        }
        let Some(revision) = self.revision.clone() else {
            self.refresh(cx);
            return;
        };
        self.flushing = true;
        let pending = std::mem::take(&mut self.pending);
        self.in_flight = pending.clone();
        let handle = self.handle.clone();
        cx.spawn(async move |this, cx| {
            let pending = pending;
            let mut revision = revision;
            for attempt in 0..6 {
                let mut patch = SettingsPatch::default();
                for (path, value) in &pending {
                    patch = patch.with_path(path.clone(), value.clone());
                }
                match handle.update_settings(revision.clone(), patch).await {
                    Ok(settings) => {
                        if let Some(this) = this.upgrade() {
                            this.update(cx, |preferences, cx| {
                                preferences.revision = Some(settings.revision().clone());
                                preferences.stored_prompt_translation =
                                    stored_prompt_translation(&settings);
                                preferences.flush_retries = 0;
                                preferences.flushing = false;
                                preferences.in_flight.clear();
                                preferences.show_stored_prompt_translation_unless_saving();
                                if !preferences.pending.is_empty() {
                                    preferences.flush(cx);
                                }
                                cx.notify();
                            });
                        }
                        return;
                    }
                    Err(error)
                        if (error.code().as_str() == "app.conflict" || error.retryable())
                            && attempt < 5 =>
                    {
                        if let Ok(settings) = handle.settings().await {
                            revision = settings.revision().clone();
                            if let Some(this) = this.upgrade() {
                                this.update(cx, |preferences, cx| {
                                    preferences.revision = Some(revision.clone());
                                    preferences.stored_prompt_translation =
                                        stored_prompt_translation(&settings);
                                    cx.notify();
                                });
                            }
                        }
                    }
                    Err(error) => {
                        let retryable =
                            error.code().as_str() == "app.conflict" || error.retryable();
                        logging::warn!(
                            error.code = %error.code(),
                            error.id = %error.id(),
                            retryable,
                            "ui preference save failed"
                        );
                        if let Some(this) = this.upgrade() {
                            this.update(cx, |preferences, cx| {
                                preferences.flushing = false;
                                preferences.in_flight.clear();
                                if retryable {
                                    for (path, value) in pending {
                                        preferences.pending.entry(path).or_insert(value);
                                    }
                                    preferences.flush_retries =
                                        preferences.flush_retries.saturating_add(1);
                                    if preferences.flush_retries
                                        >= PROMPT_TRANSLATION_SAVE_ATTEMPTS
                                        && preferences.abandon_prompt_translation()
                                    {
                                        crate::state::ErrorCenter::report(
                                            "state.preferences",
                                            error,
                                            cx,
                                        );
                                    }
                                    if !preferences.pending.is_empty() {
                                        preferences.schedule_flush(cx);
                                    } else {
                                        preferences.flush_retries = 0;
                                    }
                                } else {
                                    preferences.show_stored_prompt_translation_unless_saving();
                                    crate::state::ErrorCenter::report(
                                        "state.preferences",
                                        error,
                                        cx,
                                    );
                                    if !preferences.pending.is_empty() {
                                        preferences.flush(cx);
                                    } else {
                                        preferences.refresh(cx);
                                    }
                                }
                                cx.notify();
                            });
                        }
                        return;
                    }
                }
            }
        })
        .detach();
    }
}

const LEGACY_DEFAULT_PRIMARY_COLOR: &str = "#409eff";

#[expect(
    clippy::disallowed_methods,
    reason = "A persisted accent or edge highlight color is stored as a hex string and parsed into an Rgba before any theme token can represent it."
)]
pub(crate) fn parse_hex(value: &str) -> Option<gpui_kit::Rgba> {
    let value = value.trim().strip_prefix('#').unwrap_or(value.trim());
    if value.len() != 6 {
        return None;
    }
    u32::from_str_radix(value, 16).ok().map(gpui_kit::rgb)
}

fn format_hex(color: gpui_kit::Rgba) -> String {
    let red = (color.r.clamp(0.0, 1.0) * 255.0).round() as u8;
    let green = (color.g.clamp(0.0, 1.0) * 255.0).round() as u8;
    let blue = (color.b.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{red:02x}{green:02x}{blue:02x}")
}

#[cfg(test)]
mod tests {
    extern crate gpui_kit as gpui;

    use std::collections::BTreeMap;

    use app::test_support::TestAppHarness;
    use app::{
        AgentApprovalPolicy, ModelSelection, PromptTranslator, Protocol, SettingsPatch,
        ThinkingLevel,
    };
    use gpui_kit::AppContext as _;
    use serde_json::json;

    use super::{
        AGENT_DEFAULT_MODEL_KEY, AGENT_THINKING_LEVEL_CAPACITY, MediaPreviewMode, UiPreferences,
        agent_model_key, format_hex, parse_agent_approval_policy, parse_agent_model_preference,
        parse_agent_thinking_levels, parse_hex, parse_media_muted, parse_media_volume,
        parse_prompt_translation, prompt_translation_path, stored_canvas_perf_detailed,
        trim_agent_thinking_levels,
    };

    #[gpui_kit::test]
    fn agent_approval_policy_preferences_round_trip(cx: &mut gpui_kit::TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        let handle = harness.handle();
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                theme::ThemeRegistry::with_builtins()
                    .resolve(&theme::ThemePreference::default(), None),
                cx,
            );
        });
        for policy in [
            AgentApprovalPolicy::ApproveForMe,
            AgentApprovalPolicy::FullAccess,
        ] {
            let settings = runtime.block_on(handle.settings()).expect("settings");
            let updated = runtime
                .block_on(handle.update_settings(
                    settings.revision().clone(),
                    SettingsPatch::default().with_path(
                        vec![
                            "settings".to_owned(),
                            "ui".to_owned(),
                            "agent".to_owned(),
                            "approval_policy".to_owned(),
                        ],
                        serde_json::to_value(policy).expect("serialize policy"),
                    ),
                ))
                .expect("persist policy");
            assert_eq!(
                parse_agent_approval_policy(
                    updated
                        .value("settings")
                        .and_then(|root| root.get("ui"))
                        .and_then(|ui| ui.get("agent"))
                        .and_then(|agent| agent.get("approval_policy"))
                ),
                policy
            );
            let prefs =
                cx.update(|cx| cx.new(|cx| UiPreferences::new(handle.clone(), Some(updated), cx)));
            assert_eq!(
                cx.update(|cx| prefs.read(cx).agent_approval_policy()),
                policy
            );
        }
        let settings = runtime.block_on(handle.settings()).expect("settings");
        let prefs =
            cx.update(|cx| cx.new(|cx| UiPreferences::new(handle.clone(), Some(settings), cx)));
        cx.update(|cx| {
            prefs.update(cx, |prefs, cx| {
                assert_eq!(
                    prefs.agent_approval_policy(),
                    AgentApprovalPolicy::FullAccess
                );
                prefs.set_agent_approval_policy(AgentApprovalPolicy::ApproveForMe, cx);
                assert_eq!(
                    prefs.agent_approval_policy(),
                    AgentApprovalPolicy::ApproveForMe
                );
                assert_eq!(
                    prefs
                        .pending
                        .get(&vec![
                            "settings".to_owned(),
                            "ui".to_owned(),
                            "agent".to_owned(),
                            "approval_policy".to_owned(),
                        ])
                        .and_then(serde_json::Value::as_str),
                    Some("approve_for_me")
                );
                prefs.pending.clear();
            });
        });
        drop(prefs);
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[test]
    fn prompt_translation_uses_the_shared_wire_format() {
        let value = json!({
            "providerId": "local",
            "modelId": "qwen",
            "connectionRevision": "revision-1"
        });
        let translator = parse_prompt_translation(Some(&value)).expect("translator");
        assert_eq!(translator.provider_id, "local");
        assert_eq!(translator.model_id, "qwen");
        assert_eq!(translator.connection_revision, "revision-1");
        assert_eq!(serde_json::to_value(&translator).expect("serialize"), value);
        assert_eq!(parse_prompt_translation(None), None);
        assert_eq!(parse_prompt_translation(Some(&json!(null))), None);
        for malformed in [json!(true), json!({}), json!({ "providerId": "local" })] {
            let invalid = parse_prompt_translation(Some(&malformed)).expect("invalid setting");
            assert!(!invalid.is_valid());
        }
    }

    #[gpui_kit::test]
    fn prompt_translation_reports_saving_until_the_setting_is_stored(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        let handle = harness.handle();
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                theme::ThemeRegistry::with_builtins()
                    .resolve(&theme::ThemePreference::default(), None),
                cx,
            );
        });
        let settings = runtime.block_on(handle.settings()).expect("settings");
        let malformed = runtime
            .block_on(handle.update_settings(
                settings.revision().clone(),
                SettingsPatch::default().with_path(prompt_translation_path(), json!(true)),
            ))
            .expect("malformed setting");
        let prefs =
            cx.update(|cx| cx.new(|cx| UiPreferences::new(handle.clone(), Some(malformed), cx)));
        cx.update(|cx| {
            assert!(
                prefs
                    .read(cx)
                    .prompt_translation()
                    .is_some_and(|translator| !translator.is_valid())
            );
        });
        let translator = PromptTranslator::from_selection(
            &ModelSelection::new("local", Protocol::OpenAiCompletions, "qwen", 8_192, 1_024)
                .with_connection_revision("revision-1"),
        );
        for next in [None, Some(translator), None] {
            cx.update(|cx| {
                prefs.update(cx, |prefs, cx| {
                    assert!(!prefs.prompt_translation_saving());
                    prefs.set_prompt_translation(next.clone(), cx);
                    assert_eq!(prefs.prompt_translation(), next.as_ref());
                    assert!(prefs.prompt_translation_saving());
                    assert_eq!(
                        prefs.in_flight.get(&prompt_translation_path()),
                        Some(&json!(next))
                    );
                });
            });
            for _ in 0..600 {
                cx.run_until_parked();
                if !cx.update(|cx| prefs.read(cx).prompt_translation_saving()) {
                    break;
                }
                runtime.block_on(async {
                    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                });
            }
            assert!(!cx.update(|cx| prefs.read(cx).prompt_translation_saving()));
            let stored = runtime.block_on(handle.settings()).expect("settings");
            assert_eq!(super::stored_prompt_translation(&stored), next);
        }
        drop(prefs);
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    fn wait_until_prompt_translation_settles(
        prefs: &gpui_kit::Entity<UiPreferences>,
        runtime: &tokio::runtime::Runtime,
        cx: &mut gpui_kit::TestAppContext,
    ) {
        for _ in 0..600 {
            cx.run_until_parked();
            if !cx.update(|cx| prefs.read(cx).prompt_translation_saving()) {
                return;
            }
            runtime.block_on(async {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            });
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(100));
        }
        panic!("the translation setting never settled");
    }

    #[gpui_kit::test]
    fn a_translation_change_that_cannot_be_stored_returns_to_the_stored_setting(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        let handle = harness.handle();
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                theme::ThemeRegistry::with_builtins()
                    .resolve(&theme::ThemePreference::default(), None),
                cx,
            );
        });
        let settings = runtime.block_on(handle.settings()).expect("settings");
        let prefs =
            cx.update(|cx| cx.new(|cx| UiPreferences::new(handle.clone(), Some(settings), cx)));
        let translator = PromptTranslator::from_selection(
            &ModelSelection::new("local", Protocol::OpenAiCompletions, "qwen", 8_192, 1_024)
                .with_connection_revision("revision-1"),
        );
        let change = |prefs: &gpui_kit::Entity<UiPreferences>,
                      next: Option<PromptTranslator>,
                      cx: &mut gpui_kit::TestAppContext| {
            cx.update(|cx| {
                prefs.update(cx, |prefs, cx| {
                    prefs.set_prompt_translation(next, cx);
                    assert!(prefs.prompt_translation_saving());
                });
            });
            wait_until_prompt_translation_settles(prefs, &runtime, cx);
        };
        change(&prefs, Some(translator.clone()), cx);

        let settings_file = harness.data_directory().join("settings.json");
        let stored = std::fs::read(&settings_file).expect("stored settings");
        let mut edited = stored.clone();
        edited.push(b'\n');
        std::fs::write(&settings_file, edited).expect("conflicting settings");
        change(&prefs, None, cx);
        cx.update(|cx| {
            assert_eq!(prefs.read(cx).prompt_translation(), Some(&translator));
        });
        std::fs::write(&settings_file, stored).expect("restored settings");

        runtime.block_on(harness.shutdown()).expect("shutdown");
        assert!(runtime.block_on(handle.settings()).is_err());
        change(&prefs, None, cx);
        cx.update(|cx| {
            assert_eq!(prefs.read(cx).prompt_translation(), Some(&translator));
        });

        let unread = cx.update(|cx| cx.new(|cx| UiPreferences::new(handle, None, cx)));
        change(&unread, Some(translator), cx);
        cx.update(|cx| assert_eq!(unread.read(cx).prompt_translation(), None));
    }

    #[gpui_kit::test]
    fn an_abandoned_translation_change_does_not_delay_the_next_preference_save(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        let handle = harness.handle();
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                theme::ThemeRegistry::with_builtins()
                    .resolve(&theme::ThemePreference::default(), None),
                cx,
            );
        });
        let settings = runtime.block_on(handle.settings()).expect("settings");
        let stored = runtime
            .block_on(handle.update_settings(
                settings.revision().clone(),
                SettingsPatch::default().with_path(prompt_translation_path(), json!(true)),
            ))
            .expect("stored setting");
        let prefs =
            cx.update(|cx| cx.new(|cx| UiPreferences::new(handle.clone(), Some(stored), cx)));
        let settings_file = harness.data_directory().join("settings.json");
        let saved = std::fs::read(&settings_file).expect("stored settings");
        let mut edited = saved.clone();
        edited.push(b'\n');
        std::fs::write(&settings_file, edited).expect("conflicting settings");
        cx.update(|cx| {
            prefs.update(cx, |prefs, cx| prefs.set_prompt_translation(None, cx));
        });
        wait_until_prompt_translation_settles(&prefs, &runtime, cx);
        std::fs::write(&settings_file, saved).expect("restored settings");
        cx.update(|cx| {
            prefs.update(cx, |prefs, cx| {
                assert!(prefs.prompt_translation().is_some());
                assert!(prefs.pending.is_empty());
                assert!(!prefs.scheduled);
                assert_eq!(prefs.flush_retries, 0);
                prefs.set_developer_unlocked(true, cx);
                assert!(prefs.scheduled);
            });
        });
        cx.executor().advance_clock(super::PREFERENCES_FLUSH_DEBOUNCE);
        cx.run_until_parked();
        cx.update(|cx| assert!(prefs.read(cx).pending.is_empty()));
        for _ in 0..600 {
            cx.run_until_parked();
            if !cx.update(|cx| prefs.read(cx).flushing) {
                break;
            }
            runtime.block_on(async {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            });
        }
        assert!(!cx.update(|cx| prefs.read(cx).flushing));
        drop(prefs);
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[test]
    fn canvas_perf_detail_setting_round_trips() {
        assert!(stored_canvas_perf_detailed(Some(&json!(true))));
        assert!(!stored_canvas_perf_detailed(Some(&json!(false))));
        assert!(!stored_canvas_perf_detailed(None));
        assert!(!stored_canvas_perf_detailed(Some(&json!("yes"))));
    }

    #[test]
    fn media_preview_mode_defaults_to_the_dialog_and_round_trips() {
        assert_eq!(MediaPreviewMode::parse(None), MediaPreviewMode::Dialog);
        assert_eq!(
            MediaPreviewMode::parse(Some(&json!("window"))),
            MediaPreviewMode::Dialog
        );
        for mode in [MediaPreviewMode::Dialog, MediaPreviewMode::Fullscreen] {
            assert_eq!(MediaPreviewMode::parse(Some(&json!(mode.as_str()))), mode);
        }
    }

    #[test]
    fn media_audio_preferences_default_and_clamp() {
        assert!(parse_media_muted(None));
        assert!(parse_media_muted(Some(&json!("yes"))));
        assert!(!parse_media_muted(Some(&json!(false))));
        assert_eq!(parse_media_volume(None), 1.);
        assert_eq!(parse_media_volume(Some(&json!(0.35))), 0.35);
        assert_eq!(parse_media_volume(Some(&json!(1.5))), 1.);
        assert_eq!(parse_media_volume(Some(&json!(-0.5))), 0.);
        assert_eq!(parse_media_volume(Some(&json!("loud"))), 1.);
    }

    #[gpui_kit::test]
    fn media_audio_preferences_round_trip(cx: &mut gpui_kit::TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        let handle = harness.handle();
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                theme::ThemeRegistry::with_builtins()
                    .resolve(&theme::ThemePreference::default(), None),
                cx,
            );
        });
        let initial = runtime.block_on(handle.settings()).expect("settings");
        let defaults =
            cx.update(|cx| cx.new(|cx| UiPreferences::new(handle.clone(), Some(initial), cx)));
        cx.update(|cx| {
            assert!(defaults.read(cx).media_muted());
            assert_eq!(defaults.read(cx).media_volume(), 1.);
            assert_eq!(
                defaults.read(cx).media_preview_mode(),
                MediaPreviewMode::Dialog
            );
        });
        drop(defaults);
        let current = runtime.block_on(handle.settings()).expect("settings");
        let updated = runtime
            .block_on(
                handle.update_settings(
                    current.revision().clone(),
                    SettingsPatch::default()
                        .with_path(
                            vec![
                                "settings".to_owned(),
                                "ui".to_owned(),
                                "mediaMuted".to_owned(),
                            ],
                            json!(false),
                        )
                        .with_path(
                            vec![
                                "settings".to_owned(),
                                "ui".to_owned(),
                                "mediaVolume".to_owned(),
                            ],
                            json!(0.25),
                        )
                        .with_path(
                            vec![
                                "settings".to_owned(),
                                "ui".to_owned(),
                                "mediaPreviewMode".to_owned(),
                            ],
                            json!("fullscreen"),
                        ),
                ),
            )
            .expect("persist media preferences");
        let prefs =
            cx.update(|cx| cx.new(|cx| UiPreferences::new(handle.clone(), Some(updated), cx)));
        cx.update(|cx| {
            prefs.update(cx, |prefs, cx| {
                assert!(!prefs.media_muted());
                assert_eq!(prefs.media_volume(), 0.25);
                assert_eq!(prefs.media_preview_mode(), MediaPreviewMode::Fullscreen);
                prefs.set_media_audio(true, 2.5, cx);
                assert!(prefs.media_muted());
                assert_eq!(prefs.media_volume(), 1.);
                assert_eq!(
                    prefs
                        .pending
                        .get(&vec![
                            "settings".to_owned(),
                            "ui".to_owned(),
                            "mediaMuted".to_owned(),
                        ])
                        .and_then(serde_json::Value::as_bool),
                    Some(true)
                );
                assert_eq!(
                    prefs
                        .pending
                        .get(&vec![
                            "settings".to_owned(),
                            "ui".to_owned(),
                            "mediaVolume".to_owned(),
                        ])
                        .and_then(serde_json::Value::as_f64),
                    Some(1.)
                );
                prefs.pending.clear();
            });
        });
        drop(prefs);
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[test]
    fn agent_approval_policy_maps_the_removed_ask_tier_and_unknown_values_to_the_default() {
        assert_eq!(
            parse_agent_approval_policy(None),
            AgentApprovalPolicy::ApproveForMe
        );
        assert_eq!(
            parse_agent_approval_policy(Some(&json!("nonsense"))),
            AgentApprovalPolicy::ApproveForMe
        );
        assert_eq!(
            parse_agent_approval_policy(Some(&json!("ask_for_approval"))),
            AgentApprovalPolicy::ApproveForMe
        );
        for (value, policy) in [
            ("approve_for_me", AgentApprovalPolicy::ApproveForMe),
            ("full_access", AgentApprovalPolicy::FullAccess),
        ] {
            assert_eq!(parse_agent_approval_policy(Some(&json!(value))), policy);
            assert_eq!(
                serde_json::to_value(policy).expect("serialize policy"),
                json!(value)
            );
        }
    }

    #[test]
    fn agent_model_preference_round_trips() {
        let value = json!({"providerId": "local", "modelId": "qwen"});
        let model = parse_agent_model_preference(Some(&value)).expect("model preference");
        assert_eq!(model.provider_id, "local");
        assert_eq!(model.model_id, "qwen");
        assert_eq!(serde_json::to_value(&model).unwrap(), value);
        assert_eq!(agent_model_key("local", "qwen"), "local/qwen");
        assert!(
            parse_agent_model_preference(Some(&json!({"providerId": "", "modelId": "qwen"})))
                .is_none()
        );
        assert!(parse_agent_model_preference(Some(&json!(null))).is_none());
    }

    #[test]
    fn agent_thinking_levels_distinguish_default_off_and_effort() {
        let value = json!({
            "default": null,
            "local/qwen": "off",
            "local/sonnet": "high",
            "local/unknown": "nonsense",
            "local/number": 3
        });
        let levels = parse_agent_thinking_levels(Some(&value));
        assert!(matches!(levels.get("default"), Some(None)));
        assert!(matches!(
            levels.get("local/qwen"),
            Some(Some(ThinkingLevel::Off))
        ));
        assert!(matches!(
            levels.get("local/sonnet"),
            Some(Some(ThinkingLevel::High))
        ));
        assert!(!levels.contains_key("local/unknown"));
        assert!(!levels.contains_key("local/number"));

        let encoded = serde_json::to_value(&levels).unwrap();
        assert_eq!(encoded["default"], json!(null));
        assert_eq!(encoded["local/qwen"], json!("off"));
        assert_eq!(encoded["local/sonnet"], json!("high"));
    }

    #[test]
    fn agent_thinking_levels_keep_the_default_slot_when_capped() {
        let mut levels = BTreeMap::new();
        for index in 0..(AGENT_THINKING_LEVEL_CAPACITY + 2) {
            levels.insert(format!("local/model-{index}"), Some(ThinkingLevel::Low));
        }
        levels.insert(
            AGENT_DEFAULT_MODEL_KEY.to_owned(),
            Some(ThinkingLevel::High),
        );
        trim_agent_thinking_levels(&mut levels, None);
        assert_eq!(levels.len(), AGENT_THINKING_LEVEL_CAPACITY);
        assert_eq!(
            levels.get(AGENT_DEFAULT_MODEL_KEY).copied().flatten(),
            Some(ThinkingLevel::High)
        );
    }

    #[test]
    fn agent_thinking_levels_keep_the_just_written_slot_when_capped() {
        let mut levels = BTreeMap::new();
        for index in 0..AGENT_THINKING_LEVEL_CAPACITY {
            levels.insert(format!("local/model-{index}"), Some(ThinkingLevel::Low));
        }
        let newest = "aaa/provider/model";
        levels.insert(newest.to_owned(), Some(ThinkingLevel::High));
        trim_agent_thinking_levels(&mut levels, Some(newest));
        assert_eq!(levels.len(), AGENT_THINKING_LEVEL_CAPACITY);
        assert_eq!(
            levels.get(newest).copied().flatten(),
            Some(ThinkingLevel::High)
        );
    }

    #[test]
    fn format_hex_round_trips_parsed_accent_colors() {
        for hex in ["#000000", "#409eff", "#5b8cff", "#ffffff"] {
            let parsed = parse_hex(hex).expect("hex color");
            assert_eq!(format_hex(parsed), hex);
        }
    }
}
