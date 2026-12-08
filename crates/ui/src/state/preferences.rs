use app::{AppHandle, Settings, SettingsPatch, SettingsRevision};
use gpui_kit::component::Theme;
use gpui_kit::px;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use theme::{AppearanceMode, PaletteId, StyleTheme, ThemePreference};

use crate::i18n::LocalePreference;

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

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct WindowGeometryState {
    pub x: Option<f32>,
    pub y: Option<f32>,
    pub width: f32,
    pub height: f32,
    pub fullscreen: bool,
}

pub struct UiPreferences {
    handle: AppHandle,
    revision: Option<SettingsRevision>,
    font_scale: u16,
    locale: LocalePreference,
    theme: ThemePreference,
    startup_animation: bool,
    notifications_enabled: bool,
    asset_folders_expanded: bool,
    edge_animation_enabled: bool,
    edge_color_mode: String,
    edge_color: String,
    autosave: bool,
    rem_revision: u64,
    layouts: BTreeMap<String, WorkspaceLayoutState>,
    window: WindowGeometryState,
    developer_unlocked: bool,
    tips_dismissed: bool,
    projects_view: String,
}

impl UiPreferences {
    pub fn new(handle: AppHandle, cx: &mut gpui_kit::Context<Self>) -> Self {
        let mut preferences = Self {
            handle: handle.clone(),
            revision: None,
            font_scale: 100,
            locale: LocalePreference::System,
            theme: {
                let mut preference = ThemePreference::default();
                preference.style = StyleTheme::Precision;
                preference.appearance = AppearanceMode::Dark;
                preference
            },
            startup_animation: true,
            notifications_enabled: true,
            asset_folders_expanded: false,
            edge_animation_enabled: true,
            edge_color_mode: "theme".to_owned(),
            edge_color: "#5b8cff".to_owned(),
            autosave: true,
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
            projects_view: "grid".to_owned(),
        };
        preferences.refresh(cx);
        preferences
    }

    pub fn refresh(&mut self, cx: &mut gpui_kit::Context<Self>) {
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
                    return;
                }
            };
            if let Some(this) = this.upgrade() {
                this.update(cx, |preferences, cx| {
                    preferences.apply_settings(settings);
                    preferences.apply_theme(cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn apply_settings(&mut self, settings: Settings) {
        self.revision = Some(settings.revision().clone());
        let root = settings.value("settings").cloned().unwrap_or(Value::Null);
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
        let style = ui
            .and_then(|value| value.get("theme_style"))
            .and_then(Value::as_str)
            .unwrap_or("precision");
        self.theme.style = if style.eq_ignore_ascii_case("tactile") {
            StyleTheme::Tactile
        } else {
            StyleTheme::Precision
        };
        let palette = ui
            .and_then(|value| value.get("theme_palette"))
            .and_then(Value::as_str)
            .unwrap_or("graphite");
        self.theme.palette = PaletteId(palette.to_owned());
        let appearance = ui
            .and_then(|value| value.get("theme"))
            .and_then(Value::as_str)
            .unwrap_or("system");
        self.theme.appearance = match appearance {
            "light" => AppearanceMode::Light,
            "dark" => AppearanceMode::Dark,
            _ => AppearanceMode::System,
        };
        self.startup_animation = ui
            .and_then(|value| value.get("startupAnimation"))
            .and_then(Value::as_bool)
            .unwrap_or(true);
        self.notifications_enabled = general
            .and_then(|value| value.get("agentNotificationsEnabled"))
            .and_then(Value::as_bool)
            .unwrap_or(true);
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
        self.projects_view = ui
            .and_then(|value| value.get("projects"))
            .and_then(|value| value.get("view"))
            .and_then(Value::as_str)
            .unwrap_or("grid")
            .to_owned();
        self.tips_dismissed = ui
            .and_then(|value| value.get("home"))
            .and_then(|value| value.get("tips_dismissed"))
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
        self.persist(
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

    fn apply_font_scale(&self, cx: &mut gpui_kit::Context<Self>) {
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
        _system: Option<theme::ResolvedMode>,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        self.theme = preference;
        self.apply_theme(cx);
        self.rem_revision = self.rem_revision.saturating_add(1);
        self.persist(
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
        cx.notify();
    }

    fn apply_theme(&self, cx: &mut gpui_kit::Context<Self>) {
        let registry = theme::ThemeRegistry::with_builtins();
        let resolved = registry.resolve(&self.theme, None);
        theme::install(resolved, cx);
        self.apply_font_scale(cx);
    }

    pub fn locale(&self) -> LocalePreference {
        self.locale
    }

    pub fn set_locale(&mut self, locale: LocalePreference, cx: &mut gpui_kit::Context<Self>) {
        self.locale = locale;
        crate::i18n::apply_locale(locale, None);
        self.persist(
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

    pub fn rem_revision(&self) -> u64 {
        self.rem_revision
    }

    pub fn startup_animation(&self) -> bool {
        self.startup_animation
    }

    pub fn notifications_enabled(&self) -> bool {
        self.notifications_enabled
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

    pub fn developer_unlocked(&self) -> bool {
        self.developer_unlocked
    }

    pub fn window(&self) -> &WindowGeometryState {
        &self.window
    }

    pub fn layout_for(&self, project: &str) -> Option<&WorkspaceLayoutState> {
        self.layouts.get(project)
    }

    pub fn store_layout(&mut self, project: String, layout: WorkspaceLayoutState) {
        self.layouts.insert(project, layout);
        while self.layouts.len() > 20 {
            if let Some(key) = self.layouts.keys().next().cloned() {
                self.layouts.remove(&key);
            }
        }
    }

    pub fn set_tips_dismissed(&mut self, dismissed: bool, cx: &mut gpui_kit::Context<Self>) {
        self.tips_dismissed = dismissed;
        let mut value = Map::new();
        value.insert("tips_dismissed".to_owned(), Value::Bool(dismissed));
        self.persist(
            vec!["settings".to_owned(), "ui".to_owned(), "home".to_owned()],
            Value::Object(value),
            cx,
        );
    }

    pub fn set_projects_view(&mut self, view: &str, cx: &mut gpui_kit::Context<Self>) {
        self.projects_view = view.to_owned();
        self.persist(
            vec![
                "settings".to_owned(),
                "ui".to_owned(),
                "projects".to_owned(),
            ],
            serde_json::json!({"view": view}),
            cx,
        );
    }

    fn persist(&mut self, path: Vec<String>, value: Value, cx: &mut gpui_kit::Context<Self>) {
        let handle = self.handle.clone();
        let revision = self.revision.clone();
        cx.spawn(async move |this, cx| {
            let Some(revision) = revision else {
                return;
            };
            let patch = SettingsPatch::new(Map::new()).with_path(path.clone(), value.clone());
            match handle.update_settings(revision, patch).await {
                Ok(settings) => {
                    if let Some(this) = this.upgrade() {
                        this.update(cx, |preferences, cx| {
                            preferences.revision = Some(settings.revision().clone());
                            cx.notify();
                        });
                    }
                }
                Err(error) if error.code().as_str() == "app.conflict" => {
                    if let Ok(settings) = handle.settings().await
                        && let Some(this) = this.upgrade()
                    {
                        this.update(cx, |preferences, cx| {
                            preferences.revision = Some(settings.revision().clone());
                            cx.notify();
                        });
                    }
                }
                Err(error) => {
                    logging::warn!(
                        error.code = %error.code(),
                        error.id = %error.id(),
                        "ui preference save failed"
                    );
                }
            }
        })
        .detach();
    }

    pub fn revision(&self) -> Option<&SettingsRevision> {
        self.revision.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::WindowGeometryState;

    #[test]
    fn window_state_round_trip() {
        let state = WindowGeometryState {
            x: Some(10.0),
            y: Some(20.0),
            width: 1000.0,
            height: 700.0,
            fullscreen: false,
        };
        let value = serde_json::to_value(&state).expect("serialize");
        let restored: WindowGeometryState = serde_json::from_value(value).expect("deserialize");
        assert_eq!(restored.width, state.width);
    }
}
