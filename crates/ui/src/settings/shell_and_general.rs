use app::{SettingsPatch, UpdateStatus};
use gpui_kit::assets::IconName;
use gpui_kit::base::{ReduceMotionPreference, h_flex, set_reduce_motion_preference, v_flex};
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Disableable as _, Icon, Selectable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use serde_json::Value;
use theme::{
    AppTheme, AppearanceMode, PaletteId, ResolvedMode, StyleTheme, ThemePreference, ThemeRegistry,
    TypographyRole,
};

use crate::design::dialog::AppDialogWindowExt;
use crate::design::icons::{Concept, concept};
use crate::design::status::StatusTone;
use crate::design::{
    AppDialog, AppSidebar, BrandBackdrop, ChoiceCard, ColorSwatch, DialogActions, DialogSize,
    DialogVariant, EmptyState, EmptyStateVariant, Field, FormActions, InlineAlert, InputField,
    NavItem, NavSection, PageScaffold, PageWidth, SectionHeader, SegmentedControl, SegmentedItem,
    SettingRow, Surface, SurfaceVariant, SwitchField, TextareaField, ThemePreview, action_button,
    link_button, typography,
};
use crate::format;
use crate::i18n::{LocalePreference, LocalizedError, localize_error};
use crate::layout::WindowClass;
use crate::shell::root::{
    Navigate, NavigateBack, Route, SettingsSection, reduce_motion_value, stored_reduce_motion,
};
use crate::snapshot::SnapshotOverlay;
use crate::state::{AppState, AppStateEvent, ErrorCenter, MediaPreviewMode, UiPreferences};

const MAX_PERSONALIZATION_CHARACTERS: usize = 20_000;

const ACCENT_PRESETS: [(u32, &str); 6] = [
    (0x0ea5e9, "settings.appearance.accent_sky"),
    (0x6366f1, "settings.appearance.accent_indigo"),
    (0xa855f7, "settings.appearance.accent_violet"),
    (0xe34b83, "settings.appearance.accent_rose"),
    (0xe89524, "settings.appearance.accent_amber"),
    (0x18a17c, "settings.appearance.accent_teal"),
];

const SYSTEM_PROMPT_PLACEHOLDERS: [&str; 3] = ["{{tools}}", "{{guidelines}}", "{{environment}}"];

const STYLE_CHOICES: [(StyleTheme, &str); 2] = [
    (StyleTheme::Precision, "settings.appearance.precision"),
    (StyleTheme::Tactile, "settings.appearance.tactile"),
];

const PALETTE_CHOICES: [(&str, &str); 3] = [
    ("graphite", "settings.appearance.palette_graphite"),
    ("paper", "settings.appearance.palette_paper"),
    ("tide", "settings.appearance.palette_tide"),
];

const MODE_CHOICES: [(AppearanceMode, &str); 3] = [
    (AppearanceMode::System, "settings.appearance.system"),
    (AppearanceMode::Light, "settings.appearance.light"),
    (AppearanceMode::Dark, "settings.appearance.dark"),
];

const REDUCE_MOTION_CHOICES: [(ReduceMotionPreference, &str); 3] = [
    (
        ReduceMotionPreference::System,
        "settings.appearance.motion_system",
    ),
    (
        ReduceMotionPreference::Reduce,
        "settings.appearance.motion_on",
    ),
    (
        ReduceMotionPreference::Allow,
        "settings.appearance.motion_off",
    ),
];

const REDUCE_MOTION_SETTING: [&str; 3] = ["settings", "ui", "reduce_motion"];
const REPOSITORY_URL: &str = "https://github.com/OpenflowAI/Openflow";

const GENERAL_PREFERENCES_ROWS: [(&str, &str); 6] = [
    (
        "settings.general.language",
        "settings.general.language_description",
    ),
    (
        "settings.appearance.mode",
        "settings.general.appearance_description",
    ),
    (
        "settings.general.media_preview",
        "settings.general.media_preview_description",
    ),
    (
        "settings.general.notifications",
        "settings.general.notifications_description",
    ),
    (
        "settings.general.restore_last_project",
        "settings.general.restore_last_project_description",
    ),
    (
        "settings.general.asset_folders",
        "settings.general.asset_folders_description",
    ),
];

const GENERAL_CANVAS_ROWS: [(&str, &str); 2] = [
    (
        "settings.general.edge_animation",
        "settings.general.edge_animation_description",
    ),
    (
        "settings.general.edge_color",
        "settings.general.edge_color_description",
    ),
];

#[cfg(test)]
const GENERAL_CARDS: [(&str, &[(&str, &str)]); 2] = [
    ("settings.general.preferences", &GENERAL_PREFERENCES_ROWS),
    ("settings.general.canvas", &GENERAL_CANVAS_ROWS),
];

struct SettingsNavigationGroup {
    id: &'static str,
    title: &'static str,
    sections: &'static [SettingsSection],
}

const SETTINGS_NAVIGATION_GROUPS: [SettingsNavigationGroup; 3] = [
    SettingsNavigationGroup {
        id: "settings-nav-application",
        title: "settings.navigation.application",
        sections: &[
            SettingsSection::General,
            SettingsSection::Appearance,
            SettingsSection::Personalization,
        ],
    },
    SettingsNavigationGroup {
        id: "settings-nav-models",
        title: "settings.navigation.models",
        sections: &[
            SettingsSection::TextModels,
            SettingsSection::MediaModels,
            SettingsSection::Connectors,
            SettingsSection::Plugins,
        ],
    },
    SettingsNavigationGroup {
        id: "settings-nav-system",
        title: "settings.navigation.system",
        sections: &[
            SettingsSection::Developer,
            SettingsSection::Logs,
            SettingsSection::About,
        ],
    },
];

fn row_divider(index: usize, count: usize) -> bool {
    index + 1 < count
}

enum GeneralCardControl {
    Setting(AnyElement),
    Switch(AnyElement),
}

fn general_card<const N: usize>(
    id: &'static str,
    title: &'static str,
    rows: [(&'static str, &'static str); N],
    controls: [GeneralCardControl; N],
    cx: &mut Context<SettingsShell>,
) -> Surface {
    let mut list = v_flex().id(id).test_support().w_full().min_w_0();
    for (index, ((title, description), control)) in rows.into_iter().zip(controls).enumerate() {
        let divider = row_divider(index, N);
        let row = match control {
            GeneralCardControl::Setting(control) => SettingRow::new(t!(title))
                .description(t!(description))
                .control(control)
                .divider(divider)
                .into_any_element(),
            GeneralCardControl::Switch(switch) => switch,
        };
        list = list.child(row);
    }
    surface_card(cx)
        .child(SectionHeader::new(t!(title)))
        .child(list)
}

fn mode_theme(
    registry: &ThemeRegistry,
    preference: &ThemePreference,
    mode: AppearanceMode,
    system_mode: Option<ResolvedMode>,
) -> AppTheme {
    registry.resolve(&mode_candidate(preference, mode), system_mode)
}

fn mode_preview(
    registry: &ThemeRegistry,
    preference: &ThemePreference,
    mode: AppearanceMode,
    system_mode: Option<ResolvedMode>,
) -> ThemePreview {
    match mode {
        AppearanceMode::System => ThemePreview::split(
            &mode_theme(registry, preference, AppearanceMode::Light, system_mode),
            &mode_theme(registry, preference, AppearanceMode::Dark, system_mode),
        ),
        AppearanceMode::Light | AppearanceMode::Dark => {
            ThemePreview::new(&mode_theme(registry, preference, mode, system_mode))
        }
    }
}

fn custom_accent_selected(normalized: Option<&str>) -> bool {
    normalized.is_some_and(|hex| {
        ACCENT_PRESETS
            .iter()
            .all(|(value, _)| accent_value_hex(*value) != hex)
    })
}

fn accent_value_hex(value: u32) -> String {
    format!("#{value:06x}")
}

fn accent_value_color(value: u32) -> Hsla {
    Rgba {
        r: f32::from(((value >> 16) & 0xff) as u8) / 255.,
        g: f32::from(((value >> 8) & 0xff) as u8) / 255.,
        b: f32::from((value & 0xff) as u8) / 255.,
        a: 1.,
    }
    .into()
}

fn hex_color(hex: &str) -> Option<Hsla> {
    let normalized = normalize_hex_color(hex)?;
    let value = u32::from_str_radix(normalized.trim_start_matches('#'), 16).ok()?;
    Some(accent_value_color(value))
}

fn accent_hex_of(color: Rgba) -> String {
    let channel = |value: f32| (value.clamp(0., 1.) * 255.).round() as u8;
    format!(
        "#{:02x}{:02x}{:02x}",
        channel(color.r),
        channel(color.g),
        channel(color.b)
    )
}

fn normalize_hex_color(input: &str) -> Option<String> {
    let digits = input.trim().strip_prefix('#')?;
    if digits.len() != 6
        || !digits
            .chars()
            .all(|character| character.is_ascii_hexdigit())
    {
        return None;
    }
    Some(format!("#{}", digits.to_ascii_lowercase()))
}

fn scale_from_slider(value: f32) -> u16 {
    let snapped = (value / 5.).round() * 5.;
    snapped.clamp(85., 125.) as u16
}

fn system_prompt_valid(prompt: &str) -> bool {
    prompt.trim().is_empty()
        || SYSTEM_PROMPT_PLACEHOLDERS
            .iter()
            .all(|placeholder| prompt.contains(placeholder))
}

fn style_slug(style: StyleTheme) -> &'static str {
    match style {
        StyleTheme::Tactile => "tactile",
        _ => "precision",
    }
}

fn style_candidate(current: &ThemePreference, style: StyleTheme) -> ThemePreference {
    let mut candidate = current.clone();
    candidate.style = style;
    candidate
}

fn palette_candidate(current: &ThemePreference, palette: &str) -> ThemePreference {
    let mut candidate = current.clone();
    candidate.palette = PaletteId(palette.to_owned());
    candidate
}

fn mode_candidate(current: &ThemePreference, mode: AppearanceMode) -> ThemePreference {
    let mut candidate = current.clone();
    candidate.appearance = mode;
    candidate
}

fn motion_slug(preference: ReduceMotionPreference) -> &'static str {
    match preference {
        ReduceMotionPreference::Reduce => "on",
        ReduceMotionPreference::Allow => "off",
        ReduceMotionPreference::System => "system",
    }
}

#[derive(Clone, Debug)]
struct DocumentState {
    loading: bool,
    failed: bool,
    saving: bool,
    revision: Option<app::PersonalizationRevision>,
    saved: String,
    exists: bool,
    generation: u64,
    error: Option<LocalizedError>,
}

impl DocumentState {
    fn loading() -> Self {
        Self {
            loading: true,
            failed: false,
            saving: false,
            revision: None,
            saved: String::new(),
            exists: false,
            generation: 0,
            error: None,
        }
    }

    fn ready(&self) -> bool {
        self.revision.is_some() && !self.loading && !self.failed
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EditorTarget {
    Instructions,
    Memory,
}

impl EditorTarget {
    fn document(self) -> app::PersonalizationDocument {
        match self {
            EditorTarget::Instructions => app::PersonalizationDocument::Agents,
            EditorTarget::Memory => app::PersonalizationDocument::Memory,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum UpdateControl {
    Disabled,
    Check,
    Download,
    Install,
    Inert,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum UpdateOperation {
    Check,
    Download,
    Install,
}

fn update_control(status: &UpdateStatus, busy: bool) -> UpdateControl {
    if busy {
        return UpdateControl::Inert;
    }
    match status {
        UpdateStatus::Unavailable { .. } | UpdateStatus::PackageManager { .. } => {
            UpdateControl::Disabled
        }
        UpdateStatus::Idle { .. } | UpdateStatus::UpToDate { .. } | UpdateStatus::Failed { .. } => {
            UpdateControl::Check
        }
        UpdateStatus::Available { .. } => UpdateControl::Download,
        UpdateStatus::Downloaded { .. } => UpdateControl::Install,
        UpdateStatus::Checking { .. }
        | UpdateStatus::Downloading { .. }
        | UpdateStatus::Installing { .. } => UpdateControl::Inert,
        _ => UpdateControl::Disabled,
    }
}

fn downloading_summary_in(
    version: &str,
    received: &str,
    total: Option<&str>,
    locale: &str,
) -> String {
    match total {
        Some(total) => t!(
            "settings.about.downloading_known",
            locale = locale,
            version = version,
            received = received,
            total = total
        )
        .into_owned(),
        None => t!(
            "settings.about.downloading_unknown",
            locale = locale,
            version = version,
            received = received
        )
        .into_owned(),
    }
}

fn downloading_summary(version: &str, received: u64, total: Option<u64>) -> String {
    let received = format::size(received);
    let total = total.map(format::size);
    downloading_summary_in(version, &received, total.as_deref(), &rust_i18n::locale())
}

fn update_summary(status: &UpdateStatus) -> String {
    match status {
        UpdateStatus::Unavailable { reason, .. } => {
            crate::i18n::localize_code(reason, &serde_json::Map::new())
        }
        UpdateStatus::PackageManager { .. } => t!("update.deb_managed").into_owned(),
        UpdateStatus::Idle { .. } => t!("update.idle").into_owned(),
        UpdateStatus::Checking { .. } => t!("update.checking").into_owned(),
        UpdateStatus::UpToDate { version, .. } => {
            t!("update.up_to_date", version = version).into_owned()
        }
        UpdateStatus::Available { version, .. } => {
            t!("update.available", version = version).into_owned()
        }
        UpdateStatus::Downloading {
            version,
            received,
            total,
            ..
        } => downloading_summary(version, *received, *total),
        UpdateStatus::Downloaded { version, .. } => {
            t!("update.downloaded", version = version).into_owned()
        }
        UpdateStatus::Installing { version, .. } => {
            t!("update.installing", version = version).into_owned()
        }
        UpdateStatus::Failed { error, .. } => localize_error(error).message,
        _ => String::new(),
    }
}

fn update_row_description(status: &UpdateStatus) -> Option<String> {
    match status {
        UpdateStatus::Failed { .. } => None,
        _ => Some(update_summary(status)),
    }
}

fn can_save_document(state: &DocumentState, dirty: bool, count: usize) -> bool {
    state.ready() && !state.saving && dirty && count <= MAX_PERSONALIZATION_CHARACTERS
}

fn can_delete_memory(state: &DocumentState, dirty: bool) -> bool {
    state.ready() && !state.saving && (!state.saved.is_empty() || dirty)
}

fn can_save_developer(valid: bool, dirty: bool, loaded: bool, busy: bool) -> bool {
    valid && dirty && loaded && !busy
}

fn set_textarea_text(
    window_handle: AnyWindowHandle,
    input: &Entity<TextareaState>,
    text: String,
    cx: &mut Context<SettingsShell>,
) {
    let input = input.clone();
    if let Err(error) = window_handle.update(cx, |_, window, cx| {
        input.update(cx, |input, cx| input.set_value(text, window, cx));
    }) {
        logging::warn!(reason = ?error, "settings textarea window unavailable");
    }
}

fn set_textarea_placeholder(
    window_handle: AnyWindowHandle,
    input: &Entity<TextareaState>,
    text: String,
    cx: &mut Context<SettingsShell>,
) {
    let input = input.clone();
    if let Err(error) = window_handle.update(cx, |_, window, cx| {
        input.update(cx, |input, cx| input.set_placeholder(text, window, cx));
    }) {
        logging::warn!(reason = ?error, "settings textarea window unavailable");
    }
}

fn on_switch_change(
    switch: SwitchField,
    cx: &mut Context<SettingsShell>,
    handler: impl Fn(&mut SettingsShell, bool, &mut Context<SettingsShell>) + 'static,
) -> SwitchField {
    let view = cx.entity().downgrade();
    switch.on_change(move |checked, _, cx| {
        if let Some(view) = view.upgrade() {
            view.update(cx, |this, cx| handler(this, *checked, cx));
        }
    })
}

fn surface_card(cx: &App) -> Surface {
    let theme = cx.global::<AppTheme>();
    Surface::new()
        .variant(SurfaceVariant::Card)
        .w_full()
        .gap(theme.style.space.section_gap)
}

fn section_caption(text: impl Into<SharedString>, cx: &App) -> Div {
    let theme = cx.global::<AppTheme>();
    typography(
        div().min_w_0().whitespace_normal(),
        TypographyRole::Caption,
        theme.style.default_size,
        cx,
    )
    .text_color(theme.colors.text.secondary)
    .child(text.into())
}

fn editor_status(count: usize, note: Option<(String, StatusTone)>, cx: &App) -> Div {
    let theme = cx.global::<AppTheme>();
    let size = theme.style.default_size;
    let mut status = h_flex()
        .flex_wrap()
        .items_center()
        .gap(theme.style.space.control_gap)
        .child(
            typography(div(), TypographyRole::Caption, size, cx)
                .text_color(theme.colors.text.muted)
                .child(t!(
                    "settings.personalization.character_count",
                    count = format::integer(count as i64),
                    max = format::integer(MAX_PERSONALIZATION_CHARACTERS as i64)
                )),
        );
    match note {
        Some((text, tone)) => {
            status = status.child(
                typography(div(), TypographyRole::Caption, size, cx)
                    .text_color(tone.color(theme))
                    .child(text),
            );
        }
        None => {
            status = status.child(
                typography(div(), TypographyRole::Caption, size, cx)
                    .text_color(theme.colors.text.muted)
                    .child(t!("settings.editor.clean")),
            );
        }
    }
    status
}

fn document_note(state: &DocumentState, dirty: bool, count: usize) -> Option<(String, StatusTone)> {
    if state.loading {
        Some((t!("settings.editor.loading").into_owned(), StatusTone::Info))
    } else if state.failed {
        Some((
            t!("settings.editor.load_failed").into_owned(),
            StatusTone::Danger,
        ))
    } else if state.saving {
        Some((t!("settings.editor.saving").into_owned(), StatusTone::Info))
    } else if count > MAX_PERSONALIZATION_CHARACTERS {
        Some((
            t!(
                "settings.editor.limit",
                max = format::integer(MAX_PERSONALIZATION_CHARACTERS as i64)
            )
            .into_owned(),
            StatusTone::Danger,
        ))
    } else if dirty {
        Some((
            t!("settings.personalization.unsaved").into_owned(),
            StatusTone::Warning,
        ))
    } else {
        None
    }
}

fn reveal_label_key() -> &'static str {
    if cfg!(target_os = "macos") {
        "settings.about.reveal"
    } else if cfg!(target_os = "windows") {
        "settings.about.reveal_windows"
    } else {
        "settings.about.reveal_generic"
    }
}

pub struct SettingsShell {
    current_section: SettingsSection,
    app_state: Entity<AppState>,
    prefs: Entity<UiPreferences>,
    personalization: Entity<TextareaState>,
    memory: Entity<TextareaState>,
    developer_prompt: Entity<TextareaState>,
    accent_hex: Entity<InputState>,
    accent_shown: String,
    accent_invalid: bool,
    edge_color_hex: Entity<InputState>,
    edge_color_shown: String,
    edge_color_invalid: bool,
    scale_slider: Entity<SliderState>,
    memory_enabled: bool,
    memory_enabled_touched: bool,
    text_models: Entity<crate::settings::models::TextModelsPage>,
    media_models: Entity<crate::settings::models::MediaModelsPage>,
    connectors: Entity<crate::settings::connectors::ConnectorsPage>,
    logs: Entity<crate::settings::logs::LogsDiagnosticsPage>,
    plugins_page: Entity<crate::settings::plugins::PluginsSettingsPage>,
    personalization_state: DocumentState,
    memory_state: DocumentState,
    memory_editing: bool,
    memory_delete_error: Option<LocalizedError>,
    developer_loaded: String,
    developer_revision: Option<app::SettingsRevision>,
    developer_loading: bool,
    developer_saving: bool,
    developer_generation: u64,
    developer_error: Option<LocalizedError>,
    reduce_motion: ReduceMotionPreference,
    reduce_motion_touched: bool,
    registry: ThemeRegistry,
    update_busy: bool,
    locale: LocalePreference,
    sidebar_focus: FocusHandle,
    page_focus: FocusHandle,
    window_handle: AnyWindowHandle,
    _subscriptions: Vec<Subscription>,
}

impl SettingsShell {
    pub fn new(
        initial_section: SettingsSection,
        app_state: Entity<AppState>,
        prefs: Entity<UiPreferences>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let personalization = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(t!("settings.personalization.agents_placeholder").into_owned())
        });
        let memory = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(t!("settings.personalization.memory_placeholder").into_owned())
        });
        let developer_prompt = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(t!("settings.developer.prompt_hint").into_owned())
        });
        let accent_initial = prefs
            .read(cx)
            .theme_preference()
            .accent_override
            .map(accent_hex_of)
            .unwrap_or_default();
        let accent_hex = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("settings.appearance.accent_placeholder").into_owned())
                .default_value(accent_initial.clone())
        });
        let edge_initial = prefs.read(cx).edge_color().to_owned();
        let edge_initial_invalid = normalize_hex_color(&edge_initial).is_none();
        let edge_color_hex = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("settings.appearance.accent_placeholder").into_owned())
                .default_value(edge_initial.clone())
        });
        let initial_scale = prefs.read(cx).font_scale();
        let scale_slider = cx.new(|_| {
            SliderState::new()
                .min(85.)
                .max(125.)
                .step(5.)
                .default_value(f32::from(initial_scale))
        });
        let text_models = cx
            .new(|cx| crate::settings::models::TextModelsPage::new(app_state.clone(), window, cx));
        let media_models = cx
            .new(|cx| crate::settings::models::MediaModelsPage::new(app_state.clone(), window, cx));
        let connectors = cx.new(|cx| {
            crate::settings::connectors::ConnectorsPage::new(app_state.clone(), window, cx)
        });
        let logs = cx.new(|cx| {
            crate::settings::logs::LogsDiagnosticsPage::new(
                app_state.clone(),
                prefs.clone(),
                window,
                cx,
            )
        });
        let plugins_page = cx.new(|cx| {
            crate::settings::plugins::PluginsSettingsPage::new(app_state.clone(), window, cx)
        });
        let sidebar_focus = cx.focus_handle();
        let page_focus = cx.focus_handle();
        let locale = prefs.read(cx).locale();
        let registry = ThemeRegistry::with_builtins();
        let mut shell = Self {
            current_section: initial_section,
            app_state,
            prefs,
            personalization,
            memory,
            developer_prompt,
            accent_hex,
            accent_shown: accent_initial,
            accent_invalid: false,
            edge_color_hex,
            edge_color_shown: edge_initial,
            edge_color_invalid: edge_initial_invalid,
            scale_slider,
            memory_enabled: true,
            memory_enabled_touched: false,
            text_models,
            media_models,
            connectors,
            logs,
            plugins_page,
            personalization_state: DocumentState::loading(),
            memory_state: DocumentState::loading(),
            memory_editing: false,
            memory_delete_error: None,
            developer_loaded: String::new(),
            developer_revision: None,
            developer_loading: false,
            developer_saving: false,
            developer_generation: 0,
            developer_error: None,
            reduce_motion: ReduceMotionPreference::System,
            reduce_motion_touched: false,
            registry,
            update_busy: false,
            locale,
            sidebar_focus,
            page_focus,
            window_handle: window.window_handle(),
            _subscriptions: Vec::new(),
        };
        let preferences = shell.prefs.clone();
        let accent_input = shell.accent_hex.clone();
        let edge_color_input = shell.edge_color_hex.clone();
        let scale_slider = shell.scale_slider.clone();
        let personalization_input = shell.personalization.clone();
        let memory_input = shell.memory.clone();
        let developer_input = shell.developer_prompt.clone();
        shell._subscriptions = vec![
            cx.observe(&preferences, move |this, prefs, cx| {
                let locale = prefs.read(cx).locale();
                if locale != this.locale {
                    this.locale = locale;
                    set_textarea_placeholder(
                        this.window_handle,
                        &personalization_input,
                        t!("settings.personalization.agents_placeholder").into_owned(),
                        cx,
                    );
                    set_textarea_placeholder(
                        this.window_handle,
                        &memory_input,
                        t!("settings.personalization.memory_placeholder").into_owned(),
                        cx,
                    );
                    set_textarea_placeholder(
                        this.window_handle,
                        &developer_input,
                        t!("settings.developer.prompt_hint").into_owned(),
                        cx,
                    );
                }
                let scale = prefs.read(cx).font_scale();
                let slider_scale = scale_from_slider(scale_slider.read(cx).value().start());
                if slider_scale != scale {
                    let slider = scale_slider.clone();
                    let outcome = this.window_handle.update(cx, |_, window, cx| {
                        slider.update(cx, |slider, cx| {
                            slider.set_value(f32::from(scale), window, cx);
                        });
                    });
                    if let Err(error) = outcome {
                        logging::warn!(
                            reason = ?error,
                            "settings scale slider window unavailable"
                        );
                    }
                }
                let accent = prefs
                    .read(cx)
                    .theme_preference()
                    .accent_override
                    .map(accent_hex_of)
                    .unwrap_or_default();
                if accent != this.accent_shown {
                    let input = accent_input.clone();
                    let next = accent.clone();
                    let outcome = this.window_handle.update(cx, |_, window, cx| {
                        input.update(cx, |input, cx| input.set_value(next, window, cx));
                    });
                    if let Err(error) = outcome {
                        logging::warn!(
                            reason = ?error,
                            "settings accent input window unavailable"
                        );
                    }
                    this.accent_shown = accent;
                }
                let edge_color = prefs.read(cx).edge_color().to_owned();
                if edge_color != this.edge_color_shown {
                    let input = edge_color_input.clone();
                    let next = edge_color.clone();
                    let outcome = this.window_handle.update(cx, |_, window, cx| {
                        input.update(cx, |input, cx| input.set_value(next, window, cx));
                    });
                    if let Err(error) = outcome {
                        logging::warn!(
                            reason = ?error,
                            "settings edge color input window unavailable"
                        );
                    }
                    this.edge_color_invalid = normalize_hex_color(&edge_color).is_none();
                    this.edge_color_shown = edge_color;
                }
                cx.notify();
            }),
            cx.subscribe(&shell.personalization, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.subscribe(&shell.memory, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.subscribe(&shell.developer_prompt, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.subscribe(&shell.accent_hex, |this, _, event: &InputEvent, cx| {
                if !matches!(event, InputEvent::Change) {
                    return;
                }
                let text = this.accent_hex.read(cx).value().to_string();
                if text.trim().is_empty() {
                    this.accent_invalid = false;
                    this.accent_shown.clear();
                    this.prefs.update(cx, |prefs, cx| {
                        prefs.set_primary_color(None, cx);
                    });
                    cx.notify();
                    return;
                }
                match normalize_hex_color(&text) {
                    Some(hex) => {
                        this.accent_invalid = false;
                        this.accent_shown = hex.clone();
                        this.prefs.update(cx, |prefs, cx| {
                            prefs.set_primary_color(Some(hex), cx);
                        });
                    }
                    None => this.accent_invalid = true,
                }
                cx.notify();
            }),
            cx.subscribe(&shell.edge_color_hex, |this, _, event: &InputEvent, cx| {
                if !matches!(event, InputEvent::Change) {
                    return;
                }
                let text = this.edge_color_hex.read(cx).value().to_string();
                if text.trim().is_empty() {
                    this.edge_color_invalid = true;
                    cx.notify();
                    return;
                }
                match normalize_hex_color(&text) {
                    Some(hex) => {
                        this.edge_color_invalid = false;
                        this.edge_color_shown = hex.clone();
                        this.prefs.update(cx, |prefs, cx| {
                            prefs.set_edge_color(&hex, cx);
                        });
                    }
                    None => {
                        this.edge_color_invalid = true;
                    }
                }
                cx.notify();
            }),
            cx.subscribe(&shell.scale_slider, |this, _, event: &SliderEvent, cx| {
                let value = match event {
                    SliderEvent::Change(value) => *value,
                    SliderEvent::Release(value) => *value,
                };
                let scale = scale_from_slider(value.start());
                if scale != this.prefs.read(cx).font_scale() {
                    this.prefs.update(cx, |prefs, cx| {
                        prefs.set_font_scale(scale, cx);
                    });
                    cx.notify();
                }
            }),
            cx.subscribe(&shell.app_state, |_, _, event: &AppStateEvent, cx| {
                if matches!(
                    event,
                    AppStateEvent::UpdateChanged | AppStateEvent::SnapshotReplaced
                ) {
                    cx.notify();
                }
            }),
        ];
        let page_navigation = cx.subscribe(&shell.plugins_page, |_, _, event: &Navigate, cx| {
            cx.emit(Navigate(event.0))
        });
        shell._subscriptions.push(page_navigation);
        let plugins_observation = cx.observe(&shell.plugins_page, |_, _, cx| cx.notify());
        shell._subscriptions.push(plugins_observation);
        let media_navigation = cx.subscribe(
            &shell.media_models,
            |this, _, event: &crate::settings::models::MediaModelsEvent, cx| match event {
                crate::settings::models::MediaModelsEvent::OpenPluginSettings => {
                    this.select_section(SettingsSection::Plugins, cx);
                    cx.emit(Navigate(Route::Settings(SettingsSection::Plugins)));
                }
            },
        );
        shell._subscriptions.push(media_navigation);
        shell.hydrate_reduce_motion(cx);
        shell.load_section(cx);
        shell
    }

    fn hydrate_reduce_motion(&self, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            let settings = match handle.settings().await {
                Ok(settings) => settings,
                Err(error) => {
                    logging::warn!(
                        error.code = %error.code(),
                        "reduce motion preference unavailable"
                    );
                    return;
                }
            };
            let stored = settings
                .value("settings")
                .and_then(|value| value.get("ui"))
                .and_then(|value| value.get("reduce_motion"))
                .and_then(Value::as_str);
            let stored = stored_reduce_motion(stored);
            if let Some(this) = this.upgrade() {
                this.update(cx, |view, cx| {
                    if view.reduce_motion_touched {
                        return;
                    }
                    view.reduce_motion = stored;
                    set_reduce_motion_preference(stored, cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn persist_reduce_motion(&self, preference: ReduceMotionPreference, cx: &mut Context<Self>) {
        let path = REDUCE_MOTION_SETTING
            .iter()
            .map(|key| (*key).to_owned())
            .collect();
        self.prefs.update(cx, |prefs, cx| {
            prefs.set_setting(
                path,
                Value::String(reduce_motion_value(preference).to_owned()),
                cx,
            );
        });
    }

    pub fn select_section(&mut self, section: SettingsSection, cx: &mut Context<Self>) {
        if self.current_section == section {
            return;
        }
        if self.current_section == SettingsSection::Plugins && section != SettingsSection::Plugins {
            self.plugins_page.update(cx, |page, cx| page.clear(cx));
        }
        self.current_section = section;
        self.load_section(cx);
        cx.notify();
    }

    pub fn set_initial(&mut self, section: SettingsSection) {
        self.current_section = section;
    }

    pub fn current_section(&self) -> SettingsSection {
        self.current_section
    }

    pub fn page_focus(&self) -> FocusHandle {
        self.page_focus.clone()
    }

    pub fn open_plugin_settings(
        &mut self,
        id: app::PluginId,
        restore: FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.current_section = SettingsSection::Plugins;
        self.plugins_page.update(cx, |page, cx| {
            page.open_plugin(id, restore, window, cx);
        });
        cx.notify();
    }

    pub fn snapshot_plugin_settings_ready(&self, cx: &App) -> bool {
        self.plugins_page.read(cx).is_ready()
    }

    pub fn snapshot_close_plugin_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.plugins_page
            .update(cx, |page, cx| page.close_plugin(window, cx));
        cx.notify();
    }

    pub fn snapshot_open_plugin_settings(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.current_section = SettingsSection::Plugins;
        self.plugins_page
            .update(cx, |page, cx| page.snapshot_open_plugin(id, window, cx))
    }

    pub fn snapshot_set_plugin_busy(&mut self, busy: bool, cx: &mut Context<Self>) {
        self.plugins_page
            .update(cx, |page, cx| page.snapshot_set_plugin_busy(busy, cx));
        cx.notify();
    }

    pub(crate) fn snapshot_set_log_row_expanded(&mut self, expanded: bool, cx: &mut Context<Self>) {
        self.logs.update(cx, |logs, cx| {
            logs.snapshot_set_first_row_expanded(expanded, cx)
        });
    }

    pub fn snapshot_open_media_add_provider(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.media_models
            .update(cx, |page, cx| page.snapshot_open_add_provider(window, cx))
    }

    pub fn snapshot_media_add_provider_ready(&self, cx: &App) -> bool {
        self.media_models.read(cx).snapshot_add_provider_ready(cx)
    }

    pub(crate) fn snapshot_open_overlay(
        &mut self,
        overlay: SnapshotOverlay,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        match overlay {
            SnapshotOverlay::SettingsAddConnector => {
                self.connectors
                    .update(cx, |page, cx| page.open_add_connector(window, cx));
                Ok(())
            }
            SnapshotOverlay::SettingsTextProviderEditor => {
                self.text_models.update(cx, |page, cx| {
                    page.snapshot_open_provider_editor(window, cx)
                })
            }
            SnapshotOverlay::SettingsTextModelEditor => self
                .text_models
                .update(cx, |page, cx| page.snapshot_open_model_editor(window, cx)),
            SnapshotOverlay::SettingsMediaConfigure => self.media_models.update(cx, |page, cx| {
                page.snapshot_open_configure_dialog(window, cx)
            }),
            SnapshotOverlay::SettingsMediaCostReminder => self
                .media_models
                .update(cx, |page, cx| page.snapshot_open_cost_reminder(window, cx)),
            SnapshotOverlay::SettingsLogsExport => {
                self.logs
                    .update(cx, |page, cx| page.open_export_dialog(window, cx));
                Ok(())
            }
            SnapshotOverlay::NewProject
            | SnapshotOverlay::NewProjectModels
            | SnapshotOverlay::CommandPalette
            | SnapshotOverlay::QuickOpen
            | SnapshotOverlay::CanvasContextMenu
            | SnapshotOverlay::CanvasNodeContextMenu
            | SnapshotOverlay::CanvasAddNodeMenu
            | SnapshotOverlay::HoverPrimaryButton
            | SnapshotOverlay::WorkspaceFileRename
            | SnapshotOverlay::WorkspaceFileDeleteConfirm
            | SnapshotOverlay::WorkspaceFilesDeleteConfirm
            | SnapshotOverlay::WorkspaceFileTreeContextMenu
            | SnapshotOverlay::WorkspaceTabContextMenu
            | SnapshotOverlay::ProjectsRename
            | SnapshotOverlay::ProjectsDelete
            | SnapshotOverlay::LegacyMigration
            | SnapshotOverlay::LegacyMigrationResult
            | SnapshotOverlay::MediaPreview
            | SnapshotOverlay::MediaViewer
            | SnapshotOverlay::MediaViewerCompare
            | SnapshotOverlay::TaskCenter
            | SnapshotOverlay::WorkspaceVersionHistory
            | SnapshotOverlay::WorkspaceTrash
            | SnapshotOverlay::PluginPermission
            | SnapshotOverlay::PluginUninstall
            | SnapshotOverlay::PluginDeleteData
            | SnapshotOverlay::PluginActionPermission
            | SnapshotOverlay::CanvasPluginNodeMenu
            | SnapshotOverlay::AssistantPluginToolApproval => {
                Err(format!("{} is not a settings overlay", overlay.slug()))
            }
        }
    }

    fn load_section(&mut self, cx: &mut Context<Self>) {
        match self.current_section {
            SettingsSection::Personalization => {
                self.load_memory_settings(cx);
                if !self.document_dirty(EditorTarget::Instructions, cx)
                    && !self.personalization_state.saving
                {
                    self.load_document(EditorTarget::Instructions, cx);
                }
                if !self.document_dirty(EditorTarget::Memory, cx) && !self.memory_state.saving {
                    self.load_document(EditorTarget::Memory, cx);
                }
            }
            SettingsSection::Developer => self.load_developer(cx),
            SettingsSection::Appearance
            | SettingsSection::General
            | SettingsSection::TextModels
            | SettingsSection::MediaModels
            | SettingsSection::Connectors
            | SettingsSection::Plugins
            | SettingsSection::Logs
            | SettingsSection::About => {}
        }
    }

    fn target_state(&mut self, target: EditorTarget) -> &mut DocumentState {
        match target {
            EditorTarget::Instructions => &mut self.personalization_state,
            EditorTarget::Memory => &mut self.memory_state,
        }
    }

    fn target_input(&self, target: EditorTarget) -> Entity<TextareaState> {
        match target {
            EditorTarget::Instructions => self.personalization.clone(),
            EditorTarget::Memory => self.memory.clone(),
        }
    }

    fn document_text(&self, target: EditorTarget, cx: &App) -> String {
        match target {
            EditorTarget::Instructions => self.personalization.read(cx).value().to_string(),
            EditorTarget::Memory => self.memory.read(cx).value().to_string(),
        }
    }

    fn document_dirty(&self, target: EditorTarget, cx: &App) -> bool {
        let saved = match target {
            EditorTarget::Instructions => &self.personalization_state.saved,
            EditorTarget::Memory => &self.memory_state.saved,
        };
        self.document_text(target, cx) != *saved
    }

    fn load_document(&mut self, target: EditorTarget, cx: &mut Context<Self>) {
        let state = self.target_state(target);
        state.generation = state.generation.saturating_add(1);
        let generation = state.generation;
        state.loading = true;
        state.failed = false;
        state.error = None;
        let handle = self.app_state.read(cx).handle().clone();
        let input = self.target_input(target);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = handle.personalization_document(target.document()).await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |view, cx| {
                    if view.target_state(target).generation != generation {
                        return;
                    }
                    match result {
                        Ok(snapshot) => {
                            let content = snapshot.content().to_owned();
                            let revision = snapshot.revision().clone();
                            let exists = snapshot.exists();
                            {
                                let state = view.target_state(target);
                                state.loading = false;
                                state.failed = false;
                                state.saving = false;
                                state.revision = Some(revision);
                                state.saved = content.clone();
                                state.exists = exists;
                                state.error = None;
                            }
                            if target == EditorTarget::Memory {
                                view.memory_editing = false;
                                view.memory_delete_error = None;
                            }
                            set_textarea_text(view.window_handle, &input, content, cx);
                            cx.notify();
                        }
                        Err(error) => {
                            logging::warn!(
                                error.code = %error.code(),
                                "settings personalization load failed"
                            );
                            let state = view.target_state(target);
                            state.loading = false;
                            state.failed = true;
                            state.error = Some(localize_error(&error));
                            cx.notify();
                        }
                    }
                });
            }
        })
        .detach();
    }

    fn load_memory_settings(&self, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            let memory_enabled = match handle.settings().await {
                Ok(settings) => settings
                    .value("settings")
                    .and_then(|settings| settings.get("personalization"))
                    .and_then(|personalization| personalization.get("memoryEnabled"))
                    .and_then(Value::as_bool)
                    .unwrap_or(true),
                Err(error) => {
                    logging::warn!(
                        error.code = %error.code(),
                        "settings personalization preferences unavailable"
                    );
                    return;
                }
            };
            if let Some(this) = this.upgrade() {
                this.update(cx, |view, cx| {
                    if view.memory_enabled_touched {
                        return;
                    }
                    view.memory_enabled = memory_enabled;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn save_document(&mut self, target: EditorTarget, cx: &mut Context<Self>) {
        let text = self.document_text(target, cx);
        let count = text.chars().count();
        let ready = {
            let state = match target {
                EditorTarget::Instructions => &self.personalization_state,
                EditorTarget::Memory => &self.memory_state,
            };
            can_save_document(state, text != state.saved, count)
        };
        if !ready {
            return;
        }
        let Some(revision) = (match target {
            EditorTarget::Instructions => self.personalization_state.revision.clone(),
            EditorTarget::Memory => self.memory_state.revision.clone(),
        }) else {
            return;
        };
        {
            let state = self.target_state(target);
            state.saving = true;
            state.error = None;
        }
        let handle = self.app_state.read(cx).handle().clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            match handle
                .save_personalization_document(target.document(), &revision, text)
                .await
            {
                Ok(snapshot) => {
                    if let Some(this) = this.upgrade() {
                        this.update(cx, |view, cx| {
                            let state = view.target_state(target);
                            state.saving = false;
                            state.failed = false;
                            state.loading = false;
                            state.revision = Some(snapshot.revision().clone());
                            state.saved = snapshot.content().to_owned();
                            state.exists = snapshot.exists();
                            state.error = None;
                            cx.notify();
                        });
                    }
                }
                Err(error) => {
                    logging::warn!(
                        error.code = %error.code(),
                        "settings personalization save failed"
                    );
                    if let Some(this) = this.upgrade() {
                        this.update(cx, |view, cx| {
                            let state = view.target_state(target);
                            state.saving = false;
                            state.error = Some(localize_error(&error));
                            cx.notify();
                        });
                    }
                }
            }
        })
        .detach();
    }

    fn request_reload(
        &mut self,
        target: EditorTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let saving = match target {
            EditorTarget::Instructions => self.personalization_state.saving,
            EditorTarget::Memory => self.memory_state.saving,
        };
        if saving {
            return;
        }
        if !self.document_dirty(target, cx) {
            self.load_document(target, cx);
            return;
        }
        let view = cx.entity().downgrade();
        let body = match target {
            EditorTarget::Instructions => t!("settings.personalization.reload_body").into_owned(),
            EditorTarget::Memory => t!("settings.personalization.reload_memory_body").into_owned(),
        };
        window.open_app_dialog(cx, move |_, _| {
            let view = view.clone();
            AppDialog::new("personalization-reload")
                .variant(DialogVariant::Confirm)
                .size(DialogSize::Small)
                .title(t!("settings.personalization.reload_title").into_owned())
                .subtitle(body.clone())
                .actions(
                    DialogActions::new()
                        .cancel(t!("settings.cancel").into_owned())
                        .primary(t!("settings.personalization.reload_confirm").into_owned()),
                )
                .on_confirm(move |_, _, cx| {
                    if let Some(view) = view.upgrade() {
                        view.update(cx, |view, cx| view.load_document(target, cx));
                    }
                    true
                })
        });
    }

    fn confirm_delete_memory(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.entity().downgrade();
        let handle = self.app_state.read(cx).handle().clone();
        window.open_app_dialog(cx, move |_, _| {
            let view = view.clone();
            let handle = handle.clone();
            AppDialog::new("personalization-delete-memory")
                .variant(DialogVariant::Destructive)
                .size(DialogSize::Small)
                .title(t!("settings.personalization.delete_memory_title").into_owned())
                .subtitle(t!("settings.personalization.delete_memory_body").into_owned())
                .actions(
                    DialogActions::new()
                        .cancel(t!("settings.cancel").into_owned())
                        .primary(t!("settings.personalization.delete_memory_confirm").into_owned()),
                )
                .on_confirm(move |_, _, cx| {
                    let Some(view) = view.upgrade() else {
                        return true;
                    };
                    let started = view.update(cx, |view, cx| {
                        if view.memory_state.saving {
                            return false;
                        }
                        view.memory_state.generation = view.memory_state.generation.wrapping_add(1);
                        view.memory_state.saving = true;
                        view.memory_delete_error = None;
                        cx.notify();
                        true
                    });
                    if !started {
                        return true;
                    }
                    let handle = handle.clone();
                    let view = view.downgrade();
                    cx.spawn(async move |cx| match handle.delete_local_memory().await {
                        Ok(()) => {
                            if let Some(view) = view.upgrade() {
                                view.update(cx, |view, cx| {
                                    let state = &mut view.memory_state;
                                    state.saving = false;
                                    state.loading = false;
                                    state.failed = false;
                                    state.saved.clear();
                                    state.exists = false;
                                    state.revision = Some(app::PersonalizationRevision::missing());
                                    state.error = None;
                                    view.memory_editing = false;
                                    view.memory_delete_error = None;
                                    set_textarea_text(
                                        view.window_handle,
                                        &view.memory,
                                        String::new(),
                                        cx,
                                    );
                                    cx.notify();
                                });
                            }
                        }
                        Err(error) => {
                            logging::warn!(
                                error.code = %error.code(),
                                "settings local memory delete failed"
                            );
                            if let Some(view) = view.upgrade() {
                                view.update(cx, |view, cx| {
                                    view.memory_state.saving = false;
                                    view.memory_delete_error = Some(localize_error(&error));
                                    cx.notify();
                                });
                            }
                        }
                    })
                    .detach();
                    true
                })
        });
    }

    fn load_developer(&mut self, cx: &mut Context<Self>) {
        if !self.prefs.read(cx).developer_unlocked()
            || self.developer_loading
            || self.developer_saving
        {
            return;
        }
        let dirty = self.developer_dirty(cx);
        if dirty && self.developer_revision.is_some() {
            return;
        }
        self.developer_generation = self.developer_generation.saturating_add(1);
        let generation = self.developer_generation;
        self.developer_loading = true;
        self.developer_error = None;
        let handle = self.app_state.read(cx).handle().clone();
        let input = self.developer_prompt.clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let settings = match handle.settings().await {
                Ok(settings) => settings,
                Err(error) => {
                    logging::warn!(
                        error.code = %error.code(),
                        "settings developer prompt unavailable"
                    );
                    if let Some(this) = this.upgrade() {
                        this.update(cx, |view, cx| {
                            if view.developer_generation != generation {
                                return;
                            }
                            view.developer_loading = false;
                            view.developer_error = Some(localize_error(&error));
                            cx.notify();
                        });
                    }
                    return;
                }
            };
            let prompt = settings
                .value("settings")
                .and_then(|value| value.get("agentSystemPrompt"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let revision = settings.revision().clone();
            if let Some(this) = this.upgrade() {
                this.update(cx, |view, cx| {
                    if view.developer_generation != generation {
                        return;
                    }
                    view.developer_loading = false;
                    view.developer_loaded = prompt.clone();
                    view.developer_revision = Some(revision);
                    view.developer_error = None;
                    set_textarea_text(view.window_handle, &input, prompt, cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn developer_dirty(&self, cx: &App) -> bool {
        self.developer_prompt.read(cx).value().as_ref() != self.developer_loaded
    }

    fn save_developer(&mut self, cx: &mut Context<Self>) {
        let text = self.developer_prompt.read(cx).value().to_string();
        let valid = system_prompt_valid(&text);
        let dirty = text != self.developer_loaded;
        let loaded = self.developer_revision.is_some();
        let busy = self.developer_loading || self.developer_saving;
        if !can_save_developer(valid, dirty, loaded, busy) {
            return;
        }
        let Some(expected) = self.developer_revision.clone() else {
            return;
        };
        let edited_from = self.developer_loaded.clone();
        let handle = self.app_state.read(cx).handle().clone();
        self.developer_saving = true;
        self.developer_error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let patch = || {
                SettingsPatch::default().with_path(
                    vec!["settings".to_owned(), "agentSystemPrompt".to_owned()],
                    Value::String(text.clone()),
                )
            };
            let outcome = match handle.update_settings(expected, patch()).await {
                Ok(settings) => Ok(settings),
                Err(error) if error.code().as_str() == "app.conflict" => {
                    match handle.settings().await {
                        Ok(fresh) => {
                            let saved = fresh
                                .value("settings")
                                .and_then(|value| value.get("agentSystemPrompt"))
                                .and_then(Value::as_str)
                                .unwrap_or_default()
                                .to_owned();
                            if saved == edited_from {
                                handle
                                    .update_settings(fresh.revision().clone(), patch())
                                    .await
                            } else {
                                Err(error)
                            }
                        }
                        Err(fetch_error) => Err(fetch_error),
                    }
                }
                Err(error) => Err(error),
            };
            match outcome {
                Ok(settings) => {
                    let revision = settings.revision().clone();
                    if let Some(this) = this.upgrade() {
                        this.update(cx, |view, cx| {
                            view.developer_saving = false;
                            view.developer_loaded = text;
                            view.developer_revision = Some(revision);
                            view.developer_error = None;
                            cx.notify();
                        });
                    }
                }
                Err(error) => {
                    logging::warn!(
                        error.code = %error.code(),
                        "settings developer prompt save failed"
                    );
                    if let Some(this) = this.upgrade() {
                        this.update(cx, |view, cx| {
                            view.developer_saving = false;
                            view.developer_error = Some(localize_error(&error));
                            cx.notify();
                        });
                    }
                }
            }
        })
        .detach();
    }

    fn start_update(&mut self, operation: UpdateOperation, cx: &mut Context<Self>) {
        if self.update_busy {
            return;
        }
        self.update_busy = true;
        cx.notify();
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            let task = match operation {
                UpdateOperation::Check => handle.check_update(),
                UpdateOperation::Download => handle.download_update(),
                UpdateOperation::Install => handle.install_update(),
            };
            let error = match task {
                Ok(task) => task.result().await.err(),
                Err(error) => Some(error),
            };
            if let Some(this) = this.upgrade() {
                this.update(cx, |view, cx| {
                    view.update_busy = false;
                    if let Some(error) = error {
                        logging::warn!(
                            error.code = %error.code(),
                            "settings update action failed"
                        );
                        ErrorCenter::report("settings.about", error, cx);
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn set_accent_input(&mut self, value: String, window: &mut Window, cx: &mut Context<Self>) {
        self.accent_shown = value.clone();
        self.accent_hex.update(cx, |input, cx| {
            input.set_value(value, window, cx);
        });
    }

    fn render_general(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let locale = self.prefs.read(cx).locale();
        let language = SegmentedControl::new("general-language", locale)
            .item(
                SegmentedItem::text(
                    LocalePreference::System,
                    t!("settings.general.language_system"),
                )
                .id("general-language-system"),
            )
            .item(
                SegmentedItem::text(LocalePreference::En, t!("settings.general.language_en"))
                    .id("general-language-en"),
            )
            .item(
                SegmentedItem::text(
                    LocalePreference::ZhCn,
                    t!("settings.general.language_zh_cn"),
                )
                .id("general-language-zh-cn"),
            )
            .on_change(cx.listener(|this, value: &LocalePreference, _, cx| {
                this.prefs
                    .update(cx, |prefs, cx| prefs.set_locale(*value, cx));
                cx.notify();
            }));
        let appearance = self.prefs.read(cx).theme_preference().appearance;
        let appearance_control = SegmentedControl::new("general-appearance", appearance)
            .item(
                SegmentedItem::text(AppearanceMode::System, t!("settings.appearance.system"))
                    .id("general-appearance-system"),
            )
            .item(
                SegmentedItem::text(AppearanceMode::Light, t!("settings.appearance.light"))
                    .id("general-appearance-light"),
            )
            .item(
                SegmentedItem::text(AppearanceMode::Dark, t!("settings.appearance.dark"))
                    .id("general-appearance-dark"),
            )
            .on_change(cx.listener(|this, mode: &AppearanceMode, _, cx| {
                this.prefs.update(cx, |prefs, cx| {
                    let mut preference = prefs.theme_preference().clone();
                    preference.appearance = *mode;
                    prefs.set_theme_preference(preference, cx);
                });
                cx.notify();
            }));
        let media_preview = SegmentedControl::new(
            "general-media-preview",
            self.prefs.read(cx).media_preview_mode(),
        )
        .item(
            SegmentedItem::text(
                MediaPreviewMode::Dialog,
                t!("settings.general.media_preview_dialog"),
            )
            .id("general-media-preview-dialog"),
        )
        .item(
            SegmentedItem::text(
                MediaPreviewMode::Fullscreen,
                t!("settings.general.media_preview_fullscreen"),
            )
            .id("general-media-preview-fullscreen"),
        )
        .on_change(cx.listener(|this, mode: &MediaPreviewMode, _, cx| {
            this.prefs
                .update(cx, |prefs, cx| prefs.set_media_preview_mode(*mode, cx));
            cx.notify();
        }));
        let notifications_enabled = self.prefs.read(cx).notifications_enabled();
        let notifications = on_switch_change(
            SwitchField::new("general-notifications", notifications_enabled)
                .label(t!("settings.general.notifications"))
                .description(t!("settings.general.notifications_description"))
                .divider(row_divider(3, GENERAL_PREFERENCES_ROWS.len())),
            cx,
            |this, checked, cx| {
                this.prefs.update(cx, |prefs, cx| {
                    prefs.set_notifications_enabled(checked, cx);
                });
                cx.notify();
            },
        );
        let restore_last_project_enabled = self.prefs.read(cx).restore_last_project();
        let restore_last_project = on_switch_change(
            SwitchField::new("general-restore-last-project", restore_last_project_enabled)
                .label(t!("settings.general.restore_last_project"))
                .description(t!("settings.general.restore_last_project_description"))
                .divider(row_divider(4, GENERAL_PREFERENCES_ROWS.len())),
            cx,
            |this, checked, cx| {
                this.prefs.update(cx, |prefs, cx| {
                    prefs.set_restore_last_project(checked, cx);
                });
                cx.notify();
            },
        );
        let asset_folders_expanded = self.prefs.read(cx).asset_folders_expanded();
        let asset_folders = on_switch_change(
            SwitchField::new("general-assets-expanded", asset_folders_expanded)
                .label(t!("settings.general.asset_folders"))
                .description(t!("settings.general.asset_folders_description"))
                .divider(row_divider(5, GENERAL_PREFERENCES_ROWS.len())),
            cx,
            |this, checked, cx| {
                this.prefs.update(cx, |prefs, cx| {
                    prefs.set_asset_folders_expanded(checked, cx);
                });
                cx.notify();
            },
        );
        let edge_animation_enabled = self.prefs.read(cx).edge_animation_enabled();
        let edge_animation = on_switch_change(
            SwitchField::new("general-edge-animation", edge_animation_enabled)
                .label(t!("settings.general.edge_animation"))
                .description(t!("settings.general.edge_animation_description"))
                .divider(row_divider(0, GENERAL_CANVAS_ROWS.len())),
            cx,
            |this, checked, cx| {
                this.prefs.update(cx, |prefs, cx| {
                    prefs.set_edge_animation_enabled(checked, cx);
                });
                cx.notify();
            },
        );
        let edge_mode = match self.prefs.read(cx).edge_color_mode() {
            "none" => "none",
            "custom" => "custom",
            _ => "theme",
        };
        let edge_segmented = SegmentedControl::new("general-edge-color", edge_mode)
            .item(
                SegmentedItem::text("none", t!("settings.general.edge_none"))
                    .id("general-edge-none"),
            )
            .item(
                SegmentedItem::text("theme", t!("settings.general.edge_theme"))
                    .id("general-edge-theme"),
            )
            .item(
                SegmentedItem::text("custom", t!("settings.general.edge_custom"))
                    .id("general-edge-custom"),
            )
            .on_change(cx.listener(|this, mode: &&'static str, _, cx| {
                this.prefs.update(cx, |prefs, cx| {
                    prefs.set_edge_color_mode(mode, cx);
                });
                cx.notify();
            }));
        let mut edge_row = h_flex()
            .flex_wrap()
            .items_center()
            .gap(theme.style.space.control_gap)
            .child(edge_segmented);
        if edge_mode == "custom" {
            let edge_label = t!("settings.general.edge_custom_aria").into_owned();
            let edge_preview = hex_color(self.prefs.read(cx).edge_color())
                .unwrap_or(theme.colors.canvas.edge_active);
            edge_row = edge_row.child(
                ColorSwatch::new(
                    "general-edge-color-swatch",
                    edge_preview,
                    edge_label.clone(),
                )
                .preview_only(true),
            );
            edge_row = edge_row.child(
                InputField::new(&self.edge_color_hex)
                    .invalid(self.edge_color_invalid)
                    .aria_label(edge_label)
                    .w(theme.style.layout.accent_input_width),
            );
        }
        let mut edge_control = v_flex()
            .min_w_0()
            .gap(theme.style.space.field_detail_gap)
            .child(edge_row);
        if edge_mode == "custom" && self.edge_color_invalid {
            edge_control = edge_control.child(
                typography(
                    div().min_w_0(),
                    TypographyRole::Caption,
                    theme.style.default_size,
                    cx,
                )
                .text_color(theme.colors.status.danger)
                .child(t!("settings.general.edge_custom_invalid")),
            );
        }
        let preferences = general_card(
            "general-preferences-rows",
            "settings.general.preferences",
            GENERAL_PREFERENCES_ROWS,
            [
                GeneralCardControl::Setting(language.into_any_element()),
                GeneralCardControl::Setting(appearance_control.into_any_element()),
                GeneralCardControl::Setting(media_preview.into_any_element()),
                GeneralCardControl::Switch(notifications.into_any_element()),
                GeneralCardControl::Switch(restore_last_project.into_any_element()),
                GeneralCardControl::Switch(asset_folders.into_any_element()),
            ],
            cx,
        );
        let canvas = general_card(
            "general-canvas-rows",
            "settings.general.canvas",
            GENERAL_CANVAS_ROWS,
            [
                GeneralCardControl::Switch(edge_animation.into_any_element()),
                GeneralCardControl::Setting(edge_control.into_any_element()),
            ],
            cx,
        );
        v_flex()
            .w_full()
            .min_w_0()
            .gap(cx.global::<AppTheme>().style.layout.section_gap)
            .child(preferences)
            .child(canvas)
            .into_any_element()
    }

    fn render_appearance(&self, _window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let preference = self.prefs.read(cx).theme_preference().clone();
        let system_mode = self.prefs.read(cx).system_mode();
        let scale = self.prefs.read(cx).font_scale();
        let normalized_accent = preference.accent_override.map(accent_hex_of);
        let effective_accent = theme.colors.accent.default;
        let mut default_preference = preference.clone();
        default_preference.accent_override = None;
        let default_accent = self
            .registry
            .resolve(&default_preference, system_mode)
            .colors
            .accent
            .default;
        let mut styles = h_flex()
            .w_full()
            .flex_wrap()
            .items_stretch()
            .gap(theme.style.space.control_gap);
        for (style, key) in STYLE_CHOICES {
            let candidate = style_candidate(&preference, style);
            let resolved = self.registry.resolve(&candidate, system_mode);
            styles = styles.child(
                div()
                    .flex_1()
                    .min_w(theme.style.layout.reading_width * 0.25)
                    .child(
                        ChoiceCard::new(format!("appearance-style-{}", style_slug(style)), t!(key))
                            .fill_width(true)
                            .preview(ThemePreview::new(&resolved))
                            .selected(preference.style == style)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.prefs.update(cx, |prefs, cx| {
                                    prefs.set_theme_style(style, cx);
                                });
                                cx.notify();
                            })),
                    ),
            );
        }
        let mut palettes = h_flex()
            .w_full()
            .flex_wrap()
            .items_stretch()
            .gap(theme.style.space.control_gap);
        for (palette, key) in PALETTE_CHOICES {
            let candidate = palette_candidate(&preference, palette);
            let resolved = self.registry.resolve(&candidate, system_mode);
            palettes = palettes.child(
                div()
                    .flex_1()
                    .min_w(theme.style.layout.reading_width * 0.25)
                    .child(
                        ChoiceCard::new(format!("appearance-palette-{palette}"), t!(key))
                            .fill_width(true)
                            .preview(ThemePreview::new(&resolved))
                            .selected(preference.palette.0 == palette)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.prefs.update(cx, |prefs, cx| {
                                    prefs.set_theme_palette(palette, cx);
                                });
                                cx.notify();
                            })),
                    ),
            );
        }
        let mut modes = h_flex()
            .w_full()
            .flex_wrap()
            .items_stretch()
            .gap(theme.style.space.control_gap);
        for (mode, key) in MODE_CHOICES {
            let preview = mode_preview(&self.registry, &preference, mode, system_mode);
            modes = modes.child(
                div()
                    .flex_1()
                    .min_w(theme.style.layout.reading_width * 0.25)
                    .child(
                        ChoiceCard::new(
                            format!(
                                "appearance-mode-{}",
                                match mode {
                                    AppearanceMode::System => "system",
                                    AppearanceMode::Light => "light",
                                    AppearanceMode::Dark => "dark",
                                }
                            ),
                            t!(key),
                        )
                        .fill_width(true)
                        .preview(preview)
                        .selected(preference.appearance == mode)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.prefs.update(cx, |prefs, cx| {
                                let mut next = prefs.theme_preference().clone();
                                next.appearance = mode;
                                prefs.set_theme_preference(next, cx);
                            });
                            cx.notify();
                        })),
                    ),
            );
        }
        let scale_control = h_flex()
            .gap(theme.style.space.control_gap)
            .items_center()
            .child(
                div()
                    .w(theme.style.layout.settings_slider_width)
                    .flex_shrink_0()
                    .child(
                        Slider::new(&self.scale_slider)
                            .horizontal()
                            .w_full()
                            .accessibility_label(t!("settings.appearance.scale").into_owned()),
                    ),
            )
            .child(
                InputField::read_only_value(format::percentage(u32::from(scale)))
                    .end_aligned(true)
                    .w(theme.style.layout.settings_value_width),
            );
        let mut accent_group = h_flex()
            .flex_wrap()
            .items_center()
            .gap(theme.style.space.control_gap);
        let default_label = t!("settings.appearance.accent_default").into_owned();
        let default_swatch = ColorSwatch::new(
            "appearance-accent-default",
            default_accent,
            default_label.clone(),
        )
        .selected(normalized_accent.is_none())
        .on_click(cx.listener(|this, _, window, cx| {
            this.accent_invalid = false;
            this.prefs.update(cx, |prefs, cx| {
                prefs.set_primary_color(None, cx);
            });
            this.set_accent_input(String::new(), window, cx);
            cx.notify();
        }));
        accent_group = accent_group.child(
            div()
                .id("appearance-accent-default-wrap")
                .tooltip(move |window, cx| Tooltip::new(default_label.clone()).build(window, cx))
                .child(default_swatch),
        );
        for (value, key) in ACCENT_PRESETS {
            let preset_hex = accent_value_hex(value);
            let selected = normalized_accent.as_deref() == Some(preset_hex.as_str());
            let label = t!(key).into_owned();
            let click_hex = preset_hex.clone();
            let swatch = ColorSwatch::new(
                format!("appearance-accent-{value:06x}"),
                accent_value_color(value),
                label.clone(),
            )
            .selected(selected)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.accent_invalid = false;
                this.prefs.update(cx, |prefs, cx| {
                    prefs.set_primary_color(Some(click_hex.clone()), cx);
                });
                this.set_accent_input(click_hex.clone(), window, cx);
                cx.notify();
            }));
            accent_group = accent_group.child(
                div()
                    .id(format!("appearance-accent-wrap-{value:06x}"))
                    .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
                    .child(swatch),
            );
        }
        accent_group = accent_group.child(
            div()
                .w(theme.style.border.width)
                .h(theme.style.space.control_height)
                .flex_shrink_0()
                .bg(theme.border_hairline()),
        );
        let custom_label = t!("settings.appearance.accent_custom").into_owned();
        let custom_tooltip_label = custom_label.clone();
        let custom_swatch = ColorSwatch::new(
            "appearance-custom-swatch",
            effective_accent,
            custom_label.clone(),
        )
        .selected(custom_accent_selected(normalized_accent.as_deref()))
        .preview_only(true);
        accent_group = accent_group.child(
            h_flex()
                .items_center()
                .gap(theme.style.space.control_gap)
                .child(
                    div()
                        .id("appearance-custom-swatch-wrap")
                        .tooltip(move |window, cx| {
                            Tooltip::new(custom_tooltip_label.clone()).build(window, cx)
                        })
                        .child(custom_swatch),
                )
                .child(
                    InputField::new(&self.accent_hex)
                        .invalid(self.accent_invalid)
                        .aria_label(custom_label)
                        .w(theme.style.layout.accent_input_width),
                ),
        );
        let accent_error = self
            .accent_invalid
            .then(|| SharedString::from(t!("settings.appearance.accent_invalid").into_owned()));
        let mut accent_control = v_flex()
            .min_w_0()
            .gap(theme.style.space.field_detail_gap)
            .child(accent_group);
        if let Some(error) = accent_error {
            accent_control = accent_control.child(
                typography(
                    div().min_w_0(),
                    TypographyRole::Caption,
                    theme.style.default_size,
                    cx,
                )
                .text_color(theme.colors.status.danger)
                .child(error),
            );
        }
        let accent_row = SettingRow::new(t!("settings.appearance.accent")).control(accent_control);
        let reduce_motion = {
            let mut control = SegmentedControl::new("appearance-reduce-motion", self.reduce_motion);
            for (value, key) in REDUCE_MOTION_CHOICES {
                control = control.item(
                    SegmentedItem::text(value, t!(key))
                        .id(format!("appearance-motion-{}", motion_slug(value))),
                );
            }
            control.on_change(
                cx.listener(|this, preference: &ReduceMotionPreference, _, cx| {
                    this.reduce_motion = *preference;
                    this.reduce_motion_touched = true;
                    set_reduce_motion_preference(*preference, cx);
                    this.persist_reduce_motion(*preference, cx);
                    cx.notify();
                }),
            )
        };
        let startup_enabled = self.prefs.read(cx).startup_animation();
        let startup = on_switch_change(
            SwitchField::new("appearance-startup", startup_enabled)
                .pt(theme.style.space.row_padding_y)
                .label(t!("settings.appearance.startup_anim"))
                .divider(false),
            cx,
            |this, enabled, cx| {
                this.prefs.update(cx, |prefs, cx| {
                    prefs.set_startup_animation(enabled, cx);
                });
                cx.notify();
            },
        );
        let mut defaults = ThemePreference::default();
        defaults.style = StyleTheme::Precision;
        defaults.palette = PaletteId::default();
        defaults.appearance = AppearanceMode::System;
        let can_reset = !startup_enabled
            || preference != defaults
            || scale != 100
            || self.reduce_motion != ReduceMotionPreference::System
            || !self.accent_hex.read(cx).value().is_empty();
        let reset = action_button("appearance-reset", can_reset, cx)
            .when(!can_reset, |button| {
                button.tooltip(t!("settings.appearance.defaults_active").into_owned())
            })
            .label(t!("settings.appearance.reset"))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.prefs.update(cx, |prefs, cx| {
                    prefs.set_primary_color(None, cx);
                    prefs.set_theme_preference(defaults.clone(), cx);
                    if !prefs.startup_animation() {
                        prefs.set_startup_animation(true, cx);
                    }
                    if prefs.font_scale() != 100 {
                        prefs.set_font_scale(100, cx);
                    }
                });
                this.reduce_motion = ReduceMotionPreference::System;
                this.reduce_motion_touched = true;
                set_reduce_motion_preference(ReduceMotionPreference::System, cx);
                this.persist_reduce_motion(ReduceMotionPreference::System, cx);
                this.accent_invalid = false;
                this.set_accent_input(String::new(), window, cx);
                cx.notify();
            }));
        let style_group = Field::new(t!("settings.appearance.style")).child(styles);
        let palette_group = Field::new(t!("settings.appearance.palette")).child(palettes);
        let mode_group = Field::new(t!("settings.appearance.mode")).child(modes);
        let theme_groups = v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.panel_padding)
            .child(style_group)
            .child(palette_group)
            .child(mode_group);
        let theme_card = surface_card(cx)
            .child(SectionHeader::new(t!("settings.appearance.theme_section")))
            .child(theme_groups);
        let display_rows = v_flex()
            .w_full()
            .min_w_0()
            .child(accent_row)
            .child(
                SettingRow::new(t!("settings.appearance.scale"))
                    .description(t!("settings.appearance.scale_description"))
                    .control(scale_control),
            )
            .child(
                SettingRow::new(t!("settings.appearance.motion"))
                    .description(t!("settings.appearance.motion_description"))
                    .control(reduce_motion),
            )
            .child(startup);
        let display_card = surface_card(cx)
            .child(SectionHeader::new(t!(
                "settings.appearance.display_section"
            )))
            .child(display_rows)
            .child(FormActions::new().secondary(reset));
        v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.layout.section_gap)
            .child(theme_card)
            .child(display_card)
            .into_any_element()
    }

    fn render_personalization(&self, _window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let instructions_text = self.document_text(EditorTarget::Instructions, cx);
        let instructions_count = instructions_text.chars().count();
        let instructions_dirty = instructions_text != self.personalization_state.saved;
        let instructions_ready =
            self.personalization_state.ready() && !self.personalization_state.saving;
        let instructions_save = can_save_document(
            &self.personalization_state,
            instructions_dirty,
            instructions_count,
        );
        let instructions_reload = !self.personalization_state.saving;
        let instructions_note = document_note(
            &self.personalization_state,
            instructions_dirty,
            instructions_count,
        );
        let memory_text = self.document_text(EditorTarget::Memory, cx);
        let memory_count = memory_text.chars().count();
        let memory_dirty = memory_text != self.memory_state.saved;
        let memory_ready = self.memory_state.ready() && !self.memory_state.saving;
        let memory_save = can_save_document(&self.memory_state, memory_dirty, memory_count);
        let memory_reload = !self.memory_state.saving;
        let memory_note = document_note(&self.memory_state, memory_dirty, memory_count);
        let memory_empty = self.memory_state.ready()
            && !self.memory_state.saving
            && !self.memory_editing
            && self.memory_state.saved.is_empty()
            && memory_text.is_empty();
        let memory_enabled = self.memory_enabled;
        let mut instructions_card = surface_card(cx).child(
            SectionHeader::new(t!("settings.personalization.agents_title"))
                .description(t!("settings.personalization.agents_description")),
        );
        if let Some(error) = self.personalization_state.error.clone() {
            instructions_card = instructions_card.child(document_error_alert(
                "instructions",
                error,
                cx,
                |this, window, cx| this.request_reload(EditorTarget::Instructions, window, cx),
            ));
        }
        instructions_card = instructions_card
            .child(
                TextareaField::new(&self.personalization)
                    .aria_label(t!("settings.personalization.agents_title").into_owned())
                    .disabled(!instructions_ready)
                    .h(theme.style.layout.instructions_textarea_height),
            )
            .child(
                FormActions::new()
                    .leading(editor_status(instructions_count, instructions_note, cx))
                    .secondary(
                        action_button("personalization-reload", instructions_reload, cx)
                            .label(t!("shell.action.reload"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.request_reload(EditorTarget::Instructions, window, cx);
                            })),
                    )
                    .primary(
                        action_button("personalization-save", instructions_save, cx)
                            .primary()
                            .label(t!("doc.action.save"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.save_document(EditorTarget::Instructions, cx);
                            })),
                    ),
            );
        let memory_switch = on_switch_change(
            SwitchField::new("personalization-memory-enabled", memory_enabled)
                .label(t!("settings.personalization.memory_enabled"))
                .description(t!("settings.personalization.memory_enabled_description"))
                .divider(false),
            cx,
            |this, checked, cx| {
                this.memory_enabled = checked;
                this.memory_enabled_touched = true;
                this.prefs.update(cx, |prefs, cx| {
                    prefs.set_setting(
                        vec![
                            "settings".to_owned(),
                            "personalization".to_owned(),
                            "memoryEnabled".to_owned(),
                        ],
                        Value::Bool(checked),
                        cx,
                    );
                });
                cx.notify();
            },
        );
        let mut memory_card = surface_card(cx)
            .child(
                SectionHeader::new(t!("settings.personalization.memory_title"))
                    .description(t!("settings.personalization.memory_description")),
            )
            .child(memory_switch);
        if let Some(error) = self.memory_state.error.clone() {
            memory_card = memory_card.child(document_error_alert(
                "memory",
                error,
                cx,
                |this, window, cx| this.request_reload(EditorTarget::Memory, window, cx),
            ));
        }
        if memory_empty {
            memory_card = memory_card.child(
                EmptyState::new(
                    "personalization-memory-empty",
                    Icon::new(concept(Concept::Document)),
                    t!("settings.personalization.memory_empty"),
                )
                .variant(EmptyStateVariant::Inline)
                .description(t!("settings.personalization.memory_empty_hint"))
                .action(
                    action_button("personalization-edit-memory", true, cx)
                        .label(t!("settings.personalization.edit_memory"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.memory_editing = true;
                            let focus = this.memory.read(cx).focus_handle(cx);
                            focus.focus(window, cx);
                            cx.notify();
                        })),
                ),
            );
        } else {
            memory_card = memory_card.child(
                TextareaField::new(&self.memory)
                    .aria_label(t!("settings.personalization.memory_title").into_owned())
                    .disabled(!memory_ready)
                    .h(theme.style.layout.memory_textarea_height),
            );
        }
        if !memory_empty {
            memory_card = memory_card.child(
                FormActions::new()
                    .leading(editor_status(memory_count, memory_note, cx))
                    .secondary(
                        action_button("personalization-reload-memory", memory_reload, cx)
                            .label(t!("shell.action.reload"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.request_reload(EditorTarget::Memory, window, cx);
                            })),
                    )
                    .primary(
                        action_button("personalization-save-memory", memory_save, cx)
                            .primary()
                            .label(t!("settings.personalization.save_memory"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.save_document(EditorTarget::Memory, cx);
                            })),
                    ),
            );
        }
        let can_delete = can_delete_memory(&self.memory_state, memory_dirty);
        let delete_reason = if self.memory_state.loading {
            Some(t!("settings.editor.loading").into_owned())
        } else if self.memory_state.failed {
            Some(t!("settings.editor.load_failed").into_owned())
        } else if self.memory_state.saving {
            Some(t!("settings.editor.saving").into_owned())
        } else if self.memory_state.saved.is_empty() && !memory_dirty {
            Some(t!("settings.personalization.delete_memory_empty").into_owned())
        } else {
            None
        };
        let delete_description = match delete_reason.clone() {
            Some(reason) => format!(
                "{reason} {}",
                t!("settings.personalization.delete_memory_body")
            ),
            None => t!("settings.personalization.delete_memory_body").into_owned(),
        };
        let mut danger_card = surface_card(cx)
            .child(SectionHeader::new(t!(
                "settings.personalization.danger_zone"
            )))
            .child(
                SettingRow::new(t!("settings.personalization.delete_memory_confirm"))
                    .description(delete_description)
                    .control(
                        action_button("personalization-delete-memory", can_delete, cx)
                            .danger()
                            .outline()
                            .label(t!("settings.personalization.delete_memory_action"))
                            .when_some(delete_reason, |button, reason| button.tooltip(reason))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.confirm_delete_memory(window, cx);
                            })),
                    )
                    .divider(false),
            );
        if let Some(error) = self.memory_delete_error.clone() {
            danger_card = danger_card.child(document_error_alert(
                "memory-delete",
                error,
                cx,
                |this, window, cx| this.request_reload(EditorTarget::Memory, window, cx),
            ));
        }
        v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.layout.section_gap)
            .child(instructions_card)
            .child(memory_card)
            .child(danger_card)
            .into_any_element()
    }

    fn render_developer(&self, _window: &Window, cx: &mut Context<Self>) -> AnyElement {
        if !self.prefs.read(cx).developer_unlocked() {
            return surface_card(cx)
                .child(
                    InlineAlert::new("developer-gate", t!("settings.developer.gate_body"))
                        .title(t!("settings.developer.gate_title"))
                        .tone(StatusTone::Warning),
                )
                .child(
                    FormActions::new().primary(
                        action_button("developer-unlock", true, cx)
                            .primary()
                            .label(t!("settings.developer.gate_confirm"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.prefs.update(cx, |prefs, cx| {
                                    prefs.set_developer_unlocked(true, cx);
                                });
                                this.load_developer(cx);
                                this.page_focus.focus(window, cx);
                                cx.notify();
                            })),
                    ),
                )
                .into_any_element();
        }
        let theme = cx.global::<AppTheme>().clone();
        let prompt = self.developer_prompt.read(cx).value().to_string();
        let invalid = !system_prompt_valid(&prompt);
        let enabled =
            self.developer_revision.is_some() && !self.developer_loading && !self.developer_saving;
        let mut card = surface_card(cx)
            .child(SectionHeader::new(t!("settings.developer.system_prompt")))
            .child(
                Field::new(t!("settings.developer.prompt_field"))
                    .description(t!("settings.developer.prompt_description"))
                    .error(invalid.then(|| {
                        SharedString::from(
                            t!("settings.developer.prompt_placeholder_err").into_owned(),
                        )
                    }))
                    .child(
                        TextareaField::new(&self.developer_prompt)
                            .invalid(invalid)
                            .disabled(!enabled)
                            .h(theme.style.layout.developer_prompt_height),
                    ),
            );
        if let Some(error) = self.developer_error.clone() {
            let mut alert =
                InlineAlert::new("developer-error", error.message).tone(StatusTone::Danger);
            if let Some(quote) = error.external_quote {
                alert = alert.detail(quote);
            }
            card = card.child(alert);
        }
        card.child(self.developer_footer(cx)).into_any_element()
    }

    fn developer_footer(&self, cx: &mut Context<Self>) -> AnyElement {
        let prompt = self.developer_prompt.read(cx).value().to_string();
        let count = prompt.chars().count();
        let dirty = prompt != self.developer_loaded;
        let valid = system_prompt_valid(&prompt);
        let loaded = self.developer_revision.is_some();
        let busy = self.developer_loading || self.developer_saving;
        let note = if self.developer_loading {
            Some((t!("settings.editor.loading").into_owned(), StatusTone::Info))
        } else if self.developer_saving {
            Some((t!("settings.editor.saving").into_owned(), StatusTone::Info))
        } else if dirty {
            Some((
                t!("settings.personalization.unsaved").into_owned(),
                StatusTone::Warning,
            ))
        } else {
            None
        };
        let save_enabled = can_save_developer(valid, dirty, loaded, busy);
        let reset_enabled = loaded && !busy && !prompt.trim().is_empty();
        FormActions::new()
            .leading(editor_status(count, note, cx))
            .secondary(
                action_button("developer-restore-default", reset_enabled, cx)
                    .label(t!("settings.developer.restore_default"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        set_textarea_text(
                            this.window_handle,
                            &this.developer_prompt,
                            String::new(),
                            cx,
                        );
                        cx.notify();
                    })),
            )
            .primary(
                action_button("developer-save-prompt", save_enabled, cx)
                    .primary()
                    .label(t!("doc.action.save"))
                    .on_click(cx.listener(|this, _, _, cx| this.save_developer(cx))),
            )
            .into_any_element()
    }

    fn render_plugins(&mut self, _cx: &mut Context<Self>) -> AnyElement {
        self.plugins_page.clone().into_any_element()
    }

    fn render_about(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let handle = self.app_state.read(cx).handle().clone();
        let paths = handle.storage_paths();
        let status = self.app_state.read(cx).update_status().clone();
        let summary = update_row_description(&status);
        let control = update_control(&status, self.update_busy);
        let update_action = match control {
            UpdateControl::Check => action_button("about-check-update", true, cx)
                .label(t!("update.check"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.start_update(UpdateOperation::Check, cx);
                }))
                .into_any_element(),
            UpdateControl::Download => action_button("about-download-update", true, cx)
                .primary()
                .label(t!("update.download"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.start_update(UpdateOperation::Download, cx);
                }))
                .into_any_element(),
            UpdateControl::Install => action_button("about-install-update", true, cx)
                .primary()
                .label(t!("update.install"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.start_update(UpdateOperation::Install, cx);
                }))
                .into_any_element(),
            UpdateControl::Disabled | UpdateControl::Inert => {
                let reason = summary.clone().unwrap_or_else(|| update_summary(&status));
                let button =
                    action_button("about-check-update", false, cx).label(t!("update.check"));
                div()
                    .id("about-check-update-wrap")
                    .tooltip(move |window, cx| Tooltip::new(reason.clone()).build(window, cx))
                    .child(button)
                    .into_any_element()
            }
        };
        let mut update_rows = v_flex().w_full().min_w_0().child(
            SettingRow::new(t!("settings.about.updates"))
                .when_some(summary, |row, description| row.description(description))
                .control(update_action),
        );
        if let UpdateStatus::Available { notes, .. } = &status
            && let Some(notes) = notes
        {
            update_rows = update_rows.child(section_caption(notes.clone(), cx));
        }
        if let UpdateStatus::Failed { error, .. } = &status {
            let localized = localize_error(error);
            let mut alert =
                InlineAlert::new("about-update-error", localized.message).tone(StatusTone::Danger);
            if let Some(quote) = localized.external_quote {
                alert = alert.detail(quote);
            }
            update_rows = update_rows.child(alert);
        }
        let repository = link_button("about-github", true, cx)
            .label(REPOSITORY_URL)
            .on_click(cx.listener(|this, _, _, cx| {
                let handle = this.app_state.read(cx).handle().clone();
                cx.spawn(async move |_this, cx| {
                    if let Err(error) = handle.open_url(REPOSITORY_URL).await {
                        logging::warn!(
                            error.code = %error.code(),
                            "settings open repository failed"
                        );
                        cx.update(|cx| {
                            ErrorCenter::report("settings.about", error, cx);
                        });
                    }
                })
                .detach();
            }));
        let data_path = paths.data().to_path_buf();
        let data_display = crate::snapshot::snapshot_storage_display(paths.data());
        let reveal_key = reveal_label_key();
        let reveal = action_button("about-reveal", true, cx)
            .label(t!(reveal_key))
            .on_click(cx.listener(move |this, _, _, cx| {
                let handle = this.app_state.read(cx).handle().clone();
                let path = data_path.clone();
                cx.spawn(async move |_this, cx| {
                    if let Err(error) = handle.reveal_storage_path(path).await {
                        logging::warn!(
                            error.code = %error.code(),
                            "settings reveal data directory failed"
                        );
                        cx.update(|cx| {
                            ErrorCenter::report("settings.about", error, cx);
                        });
                    }
                })
                .detach();
            }));
        let data_control = h_flex()
            .flex_wrap()
            .items_center()
            .justify_end()
            .gap(theme.style.space.control_gap)
            .child(
                typography(
                    div()
                        .max_w(theme.style.layout.about_description_max_width)
                        .min_w_0()
                        .whitespace_normal(),
                    TypographyRole::Code,
                    theme.style.default_size,
                    cx,
                )
                .text_color(theme.colors.text.secondary)
                .child(data_display),
            )
            .child(reveal);
        let information_rows = v_flex()
            .w_full()
            .min_w_0()
            .child(update_rows)
            .child(SettingRow::new(t!("settings.about.github")).control(repository))
            .child(
                SettingRow::new(t!("settings.about.data_dir"))
                    .control(data_control)
                    .divider(false),
            );
        let brand = Surface::new()
            .variant(SurfaceVariant::Card)
            .w_full()
            .padding(Pixels::ZERO)
            .child(
                div()
                    .w_full()
                    .overflow_hidden()
                    .rounded(theme.style.radius.card)
                    .child(
                        BrandBackdrop::new().child(
                            div().p(theme.style.space.panel_padding).child(
                                h_flex()
                                    .items_center()
                                    .gap(theme.style.space.section_gap)
                                    .child(
                                        Surface::new()
                                            .variant(SurfaceVariant::Raised)
                                            .padding(theme.style.space.control_gap)
                                            .child(crate::assets::logo_mark(64.0, window, cx)),
                                    )
                                    .child(
                                        v_flex()
                                            .gap(theme.style.space.control_gap)
                                            .child(
                                                typography(
                                                    div(),
                                                    TypographyRole::SectionTitle,
                                                    theme.style.default_size,
                                                    cx,
                                                )
                                                .child("Openflow"),
                                            )
                                            .child(
                                                typography(
                                                    div(),
                                                    TypographyRole::Metadata,
                                                    theme.style.default_size,
                                                    cx,
                                                )
                                                .text_color(theme.colors.text.secondary)
                                                .child(t!(
                                                    "settings.about.version",
                                                    version = env!("CARGO_PKG_VERSION")
                                                )),
                                            )
                                            .child(
                                                typography(
                                                    div(),
                                                    TypographyRole::Caption,
                                                    theme.style.default_size,
                                                    cx,
                                                )
                                                .text_color(theme.colors.text.secondary)
                                                .child(t!("settings.about.license")),
                                            ),
                                    ),
                            ),
                        ),
                    ),
            );
        let information = surface_card(cx)
            .child(SectionHeader::new(t!("settings.about.information")))
            .child(information_rows);
        v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.layout.section_gap)
            .child(brand)
            .child(information)
            .into_any_element()
    }

    pub fn render_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let section = self.current_section;
        let mut show_header = true;
        let body = match section {
            SettingsSection::Appearance => self.render_appearance(window, cx),
            SettingsSection::General => self.render_general(cx),
            SettingsSection::Personalization => self.render_personalization(window, cx),
            SettingsSection::Developer => self.render_developer(window, cx),
            SettingsSection::About => self.render_about(window, cx),
            SettingsSection::TextModels => {
                show_header = false;
                self.text_models.clone().into_any_element()
            }
            SettingsSection::MediaModels => {
                show_header = false;
                self.media_models.clone().into_any_element()
            }
            SettingsSection::Connectors => {
                show_header = false;
                self.connectors.clone().into_any_element()
            }
            SettingsSection::Plugins => self.render_plugins(cx),
            SettingsSection::Logs => {
                show_header = false;
                self.logs.clone().into_any_element()
            }
        };
        let plugin_detail =
            section == SettingsSection::Plugins && self.plugins_page.read(cx).is_detail();
        let plugin_title = (section == SettingsSection::Plugins)
            .then(|| self.plugins_page.read(cx).page_title(cx))
            .flatten();
        let mut page = PageScaffold::new(section.title())
            .width(PageWidth::Reading)
            .scrollable(section != SettingsSection::Logs)
            .child(body);
        if plugin_detail {
            if let Some(title) = plugin_title {
                page = page.title(title);
            }
            let plugins_page = self.plugins_page.clone();
            page = page.back(t!("settings.plugins.all"), move |_, window, cx| {
                plugins_page.update(cx, |page, cx| page.close_plugin(window, cx));
            });
        } else if show_header {
            page = page.title(t!(section.title()).into_owned());
        }
        v_flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .items_start()
            .track_focus(&self.page_focus)
            .child(v_flex().w_full().flex_1().h_full().min_h_0().child(page))
            .into_any_element()
    }

    fn sidebar_header(&self, compact: bool, _window: &mut Window, cx: &mut Context<Self>) -> Div {
        let back_label = t!("settings.back").into_owned();
        let back = action_button("settings-back", true, cx)
            .ghost()
            .icon(Icon::new(IconName::ArrowLeft))
            .on_click(cx.listener(|_, _, _, cx| cx.emit(NavigateBack)));
        let back = if compact {
            back.accessibility_label(back_label.clone())
                .tooltip(back_label)
        } else {
            back.label(back_label)
        };
        v_flex().w_full().items_start().child(back)
    }

    fn settings_sidebar(
        &self,
        compact: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AppSidebar {
        let mut sidebar = AppSidebar::new("settings-sidebar")
            .collapsed(compact)
            .header(self.sidebar_header(compact, window, cx))
            .continuous_navigation(true)
            .region_focused(self.sidebar_focus.contains_focused(window, cx));
        for group in &SETTINGS_NAVIGATION_GROUPS {
            let mut navigation = NavSection::new(group.id).title(t!(group.title).into_owned());
            for &section in group.sections {
                let item = NavItem::new(
                    SharedString::from(format!("settings-nav-{}", section.title())),
                    section.icon(),
                    t!(section.title()).into_owned(),
                )
                .selected(section == self.current_section)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.select_section(section, cx);
                    cx.emit(Navigate(Route::Settings(section)));
                }));
                navigation = navigation.item(item);
            }
            sidebar = sidebar.section(navigation);
        }
        sidebar
    }
}

fn document_error_alert(
    id: &'static str,
    error: LocalizedError,
    cx: &mut Context<SettingsShell>,
    reload: impl Fn(&mut SettingsShell, &mut Window, &mut Context<SettingsShell>) + 'static,
) -> InlineAlert {
    let view = cx.entity().downgrade();
    let mut alert = InlineAlert::new(id, error.message).tone(StatusTone::Danger);
    if let Some(quote) = error.external_quote {
        alert = alert.detail(quote);
    }
    alert.action(
        action_button(format!("{id}-reload"), true, cx)
            .label(t!("shell.action.reload"))
            .on_click(move |_, window, cx| {
                if let Some(view) = view.upgrade() {
                    view.update(cx, |this, cx| reload(this, window, cx));
                }
            }),
    )
}

impl gpui_kit::EventEmitter<Navigate> for SettingsShell {}
impl gpui_kit::EventEmitter<NavigateBack> for SettingsShell {}

impl Render for SettingsShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let compact = WindowClass::from_width(window.viewport_size().width) == WindowClass::Compact;
        let sidebar = self.settings_sidebar(compact, window, cx);
        let page = self.render_page(window, cx);
        h_flex()
            .items_stretch()
            .size_full()
            .child(
                div()
                    .h_full()
                    .flex_shrink_0()
                    .track_focus(&self.sidebar_focus)
                    .child(sidebar),
            )
            .child(v_flex().flex_1().min_w_0().min_h_0().child(page))
    }
}

#[cfg(test)]
mod tests {
    extern crate gpui_kit as gpui;

    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Duration;

    use app::test_support::TestAppHarness;
    use app::{AppHandle, PersonalizationDocument};
    use gpui_kit::component::{Root, WindowExt as _};
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        App, AppContext as _, Entity, Focusable as _, TestAppContext, VisualTestContext, px, size,
    };
    use serde_json::{Value, json};
    use theme::{
        AppTheme, AppearanceMode, PaletteId, ResolvedMode, StyleTheme, ThemePreference,
        ThemeRegistry,
    };

    use super::{
        DocumentState, EditorTarget, GENERAL_CARDS, REPOSITORY_URL, SETTINGS_NAVIGATION_GROUPS,
        SettingsShell, UpdateControl, UpdateStatus, can_delete_memory, can_save_developer,
        can_save_document, custom_accent_selected, downloading_summary_in, mode_preview,
        normalize_hex_color, palette_candidate, row_divider, scale_from_slider, style_candidate,
        system_prompt_valid, update_control, update_row_description,
    };
    use crate::i18n::LocalePreference;
    use crate::shell::root::{
        Navigate, Route, SettingsSection, reduce_motion_value, stored_reduce_motion,
    };
    use crate::state::{AppState, UiPreferences};

    fn install_theme(cx: &mut App) {
        gpui_kit::init(cx);
        theme::install(
            ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
            cx,
        );
    }

    fn start_app() -> (tokio::runtime::Runtime, TestAppHarness) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        (runtime, harness)
    }

    fn open_shell(
        cx: &mut TestAppContext,
        handle: AppHandle,
        settings: app::Settings,
        section: SettingsSection,
    ) -> (
        Entity<SettingsShell>,
        Entity<UiPreferences>,
        &mut VisualTestContext,
    ) {
        let mut shell_slot = None;
        let mut prefs_slot = None;
        let (_, window) = cx.add_window_view(|window, cx| {
            window.resize(size(px(1280.), px(1600.)));
            let app_state = cx.new(|cx| AppState::new(handle.clone(), cx));
            let prefs = cx.new(|cx| UiPreferences::new(handle.clone(), Some(settings.clone()), cx));
            let shell =
                cx.new(|cx| SettingsShell::new(section, app_state, prefs.clone(), window, cx));
            shell_slot = Some(shell.clone());
            prefs_slot = Some(prefs);
            Root::new(shell, window, cx)
        });
        window.update(|window, cx| {
            window.resize(size(px(1280.), px(1600.)));
            window.bounds_changed(cx);
        });
        (
            shell_slot.expect("settings shell"),
            prefs_slot.expect("ui preferences"),
            window,
        )
    }

    fn pump(runtime: &tokio::runtime::Runtime, window: &mut VisualTestContext, rounds: usize) {
        for _ in 0..rounds {
            window.run_until_parked();
            runtime.block_on(async {
                tokio::time::sleep(Duration::from_millis(5)).await;
            });
        }
    }

    fn focus_and_activate(window: &mut VisualTestContext, id: &'static str) {
        window.update(|window, cx| {
            window.render_frame(cx);
            for _ in 0..400 {
                window.focus_next(cx);
                window.render_frame(cx);
                if window.try_find(id).and_then(|snapshot| snapshot.focused()) == Some(true) {
                    window.press("space", cx);
                    return;
                }
            }
            panic!("could not focus {id}");
        });
    }

    fn focus_id(window: &mut VisualTestContext, id: &'static str) {
        window.update(|window, cx| {
            window.render_frame(cx);
            for _ in 0..400 {
                window.focus_next(cx);
                window.render_frame(cx);
                if window.try_find(id).and_then(|snapshot| snapshot.focused()) == Some(true) {
                    return;
                }
            }
            panic!("could not focus {id}");
        });
    }

    fn setting_value(settings: &app::Settings, keys: &[&str]) -> Option<Value> {
        let (first, rest) = keys.split_first()?;
        let mut value = settings.value(first)?;
        for key in rest {
            value = value.get(*key)?;
        }
        Some(value.clone())
    }

    fn revision_id(settings: &app::Settings) -> Option<String> {
        settings
            .revision()
            .file()
            .map(|revision| revision.as_str().to_owned())
    }

    fn wait_for_setting(
        runtime: &tokio::runtime::Runtime,
        window: &mut VisualTestContext,
        handle: &AppHandle,
        keys: &[&str],
        expected: Value,
    ) -> app::Settings {
        let settle = Duration::from_millis(600);
        for _ in 0..200 {
            let settings = runtime.block_on(handle.settings()).expect("read settings");
            if setting_value(&settings, keys) == Some(expected.clone()) {
                return settings;
            }
            window.run_until_parked();
            window.cx.background_executor.advance_clock(settle);
            window.run_until_parked();
            runtime.block_on(async {
                tokio::time::sleep(Duration::from_millis(5)).await;
            });
        }
        panic!("setting {keys:?} never became {expected}");
    }

    fn wait_for_shell(
        runtime: &tokio::runtime::Runtime,
        window: &mut VisualTestContext,
        shell: &Entity<SettingsShell>,
        ready: impl Fn(&SettingsShell, &App) -> bool,
    ) {
        for _ in 0..200 {
            if window.update(|_, cx| ready(shell.read(cx), cx)) {
                pump(runtime, window, 3);
                return;
            }
            pump(runtime, window, 1);
        }
        let state = window.update(|_, cx| {
            let shell = shell.read(cx);
            format!(
                "memory ready={} saving={} error={:?} editing={} | personalization ready={} error={:?} | dev loaded={} loading={}",
                shell.memory_state.ready(), shell.memory_state.saving, shell.memory_state.error.as_ref().map(|e| e.error_id.clone()),
                shell.memory_editing,
                shell.personalization_state.ready(), shell.personalization_state.error.as_ref().map(|e| e.message.clone()),
                shell.developer_revision.is_some(), shell.developer_loading,
            )
        });
        panic!("settings shell state never settled: {state}");
    }

    fn set_textarea(
        window: &mut VisualTestContext,
        shell: &Entity<SettingsShell>,
        target: EditorTarget,
        value: &str,
    ) {
        window.update(|window, cx| {
            let input = shell.read(cx).target_input(target);
            input.update(cx, |input, cx| {
                input.set_value(value.to_owned(), window, cx)
            });
            shell.update(cx, |_, cx| cx.notify());
        });
    }

    fn set_developer_prompt(
        window: &mut VisualTestContext,
        shell: &Entity<SettingsShell>,
        value: &str,
    ) {
        window.update(|window, cx| {
            let input = shell.read(cx).developer_prompt.clone();
            input.update(cx, |input, cx| {
                input.set_value(value.to_owned(), window, cx)
            });
            shell.update(cx, |_, cx| cx.notify());
        });
    }

    fn hex(digits: &str) -> String {
        format!("#{digits}")
    }

    fn loaded_state(saved: &str, exists: bool) -> DocumentState {
        let mut state = DocumentState::loading();
        state.loading = false;
        state.revision = Some(app::PersonalizationRevision::missing());
        state.saved = saved.to_owned();
        state.exists = exists;
        state
    }

    #[gpui_kit::test]
    fn leaving_connectors_keeps_an_unsaved_browser_edit(cx: &mut TestAppContext) {
        let (runtime, harness) = start_app();
        let handle = harness.handle();
        let settings = runtime.block_on(handle.settings()).expect("read settings");
        cx.update(install_theme);
        let (shell, _prefs, window) =
            open_shell(cx, handle.clone(), settings, SettingsSection::Connectors);
        window.update(|window, cx| window.render_frame(cx));
        pump(&runtime, window, 10);
        window.update(|window, cx| {
            let input = shell
                .read(cx)
                .connectors
                .read(cx)
                .browser_path_input()
                .clone();
            input.update(cx, |input, cx| {
                input.set_value("/unsaved/browser".to_owned(), window, cx);
            });
        });
        window.update(|_, cx| {
            shell.update(cx, |shell, cx| {
                shell.select_section(SettingsSection::General, cx);
                shell.select_section(SettingsSection::Connectors, cx);
            });
        });
        pump(&runtime, window, 3);
        let value = window.update(|_, cx| {
            shell
                .read(cx)
                .connectors
                .read(cx)
                .browser_path_input()
                .read(cx)
                .value()
                .to_string()
        });
        assert_eq!(value, "/unsaved/browser");
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[test]
    fn accent_hex_requires_a_leading_hash_and_six_digits() {
        assert_eq!(normalize_hex_color(&hex("6366F1")), Some(hex("6366f1")));
        assert_eq!(
            normalize_hex_color(&format!("  {}  ", hex("18a17c"))),
            Some(hex("18a17c"))
        );
        assert_eq!(normalize_hex_color("6366f1"), None);
        assert_eq!(normalize_hex_color(&hex("6366f")), None);
        assert_eq!(normalize_hex_color(&hex("6366f1ff")), None);
        assert_eq!(normalize_hex_color(&hex("gggggg")), None);
    }

    #[test]
    fn font_scale_snaps_to_slider_steps() {
        assert_eq!(scale_from_slider(85.), 85);
        assert_eq!(scale_from_slider(87.4), 85);
        assert_eq!(scale_from_slider(102.5), 105);
        assert_eq!(scale_from_slider(124.9), 125);
        assert_eq!(scale_from_slider(60.), 85);
        assert_eq!(scale_from_slider(200.), 125);
    }

    #[test]
    fn system_prompt_keeps_required_placeholders() {
        assert!(system_prompt_valid(""));
        assert!(system_prompt_valid("   \n\t "));
        assert!(system_prompt_valid(
            "{{tools}} {{guidelines}} {{environment}}"
        ));
        assert!(system_prompt_valid(
            "Préface · {{tools}} 工具 {{guidelines}} 指南 {{environment}} 环境"
        ));
        assert!(!system_prompt_valid("{{tools}} {{guidelines}}"));
        assert!(!system_prompt_valid("{{tools}}"));
        assert!(!system_prompt_valid("custom prompt"));
    }

    #[test]
    fn appearance_candidates_resolve_without_mutating_preferences() {
        let registry = ThemeRegistry::with_builtins();
        let mut current = ThemePreference::default();
        current.style = StyleTheme::Precision;
        current.palette = PaletteId("graphite".to_owned());
        current.appearance = AppearanceMode::System;
        current.accent_override = Some(gpui_kit::Rgba {
            r: 0.1,
            g: 0.2,
            b: 0.3,
            a: 1.,
        });
        let original = current.clone();
        let system = Some(ResolvedMode::Light);
        for style in [StyleTheme::Precision, StyleTheme::Tactile] {
            let candidate = style_candidate(&current, style);
            let resolved = registry.resolve(&candidate, system);
            assert_eq!(resolved.style_theme, style);
            assert_eq!(resolved.palette, current.palette);
            assert_eq!(resolved.mode, ResolvedMode::Light);
            assert_eq!(candidate.accent_override, current.accent_override);
        }
        for palette in ["graphite", "paper", "tide"] {
            let candidate = palette_candidate(&current, palette);
            assert_eq!(candidate.accent_override, current.accent_override);
            let resolved = registry.resolve(&candidate, system);
            assert_eq!(resolved.palette, PaletteId(palette.to_owned()));
            assert_eq!(resolved.style_theme, current.style);
            assert_eq!(resolved.mode, ResolvedMode::Light);
            assert_eq!(
                resolved.colors.accent.default,
                registry.resolve(&current, system).colors.accent.default
            );
        }
        let dark = registry.resolve(
            &super::mode_candidate(&current, AppearanceMode::Dark),
            system,
        );
        let light = registry.resolve(
            &super::mode_candidate(&current, AppearanceMode::Light),
            system,
        );
        let system_light = registry.resolve(
            &super::mode_candidate(&current, AppearanceMode::System),
            Some(ResolvedMode::Light),
        );
        let system_dark = registry.resolve(
            &super::mode_candidate(&current, AppearanceMode::System),
            None,
        );
        assert_eq!(dark.mode, ResolvedMode::Dark);
        assert_eq!(light.mode, ResolvedMode::Light);
        assert_eq!(system_light.mode, ResolvedMode::Light);
        assert_eq!(system_dark.mode, ResolvedMode::Dark);
        assert_eq!(
            super::mode_candidate(&current, AppearanceMode::System).appearance,
            AppearanceMode::System
        );
        assert_eq!(current, original);
    }

    #[test]
    fn personalization_save_and_delete_follow_revision_and_existence() {
        let unloaded = DocumentState::loading();
        assert!(!can_save_document(&unloaded, true, 10));
        assert!(!can_delete_memory(&unloaded, false));
        let loaded = loaded_state("", true);
        assert!(can_save_document(&loaded, true, 10));
        assert!(can_save_document(&loaded, true, 20_000));
        assert!(!can_save_document(&loaded, true, 20_001));
        assert!(!can_save_document(&loaded, false, 10));
        assert!(!can_delete_memory(&loaded, false));
        assert!(can_delete_memory(&loaded, true));
        let saved = loaded_state("remembered", true);
        assert!(can_delete_memory(&saved, false));
        let absent = loaded_state("", false);
        assert!(!can_delete_memory(&absent, false));
        let mut failed = loaded_state("", true);
        failed.failed = true;
        assert!(!can_save_document(&failed, true, 10));
        assert!(!can_delete_memory(&failed, false));
        let mut busy = loaded_state("text", true);
        busy.saving = true;
        assert!(!can_save_document(&busy, true, 10));
        assert!(!can_delete_memory(&busy, false));
    }

    #[test]
    fn update_action_follows_status() {
        assert_eq!(
            update_control(
                &UpdateStatus::Unavailable {
                    channel: "stable".to_owned(),
                    reason: "update.unavailable".to_owned(),
                },
                false
            ),
            UpdateControl::Disabled
        );
        assert_eq!(
            update_control(
                &UpdateStatus::PackageManager {
                    channel: "deb".to_owned(),
                },
                false
            ),
            UpdateControl::Disabled
        );
        assert_eq!(
            update_control(
                &UpdateStatus::Idle {
                    channel: "stable".to_owned(),
                    checked_at_ms: None,
                },
                true
            ),
            UpdateControl::Inert
        );
        for status in [
            UpdateStatus::Idle {
                channel: "stable".to_owned(),
                checked_at_ms: None,
            },
            UpdateStatus::UpToDate {
                channel: "stable".to_owned(),
                version: "1.0.0".to_owned(),
                checked_at_ms: 1,
            },
            UpdateStatus::Failed {
                channel: "stable".to_owned(),
                error: app::AppError::new(app::ErrorCode::from_static("app.unavailable")),
            },
        ] {
            assert_eq!(update_control(&status, false), UpdateControl::Check);
        }
        assert_eq!(
            update_control(
                &UpdateStatus::Available {
                    channel: "stable".to_owned(),
                    version: "1.1.0".to_owned(),
                    notes: None,
                },
                false
            ),
            UpdateControl::Download
        );
        assert_eq!(
            update_control(
                &UpdateStatus::Downloaded {
                    channel: "stable".to_owned(),
                    version: "1.1.0".to_owned(),
                },
                false
            ),
            UpdateControl::Install
        );
        for status in [
            UpdateStatus::Checking {
                channel: "stable".to_owned(),
            },
            UpdateStatus::Downloading {
                channel: "stable".to_owned(),
                version: "1.1.0".to_owned(),
                received: 1,
                total: None,
            },
            UpdateStatus::Installing {
                channel: "stable".to_owned(),
                version: "1.1.0".to_owned(),
            },
        ] {
            assert_eq!(update_control(&status, false), UpdateControl::Inert);
        }
        assert_eq!(
            downloading_summary_in("1.1.0", "1.0 KB", None, "en"),
            "Downloading 1.1.0 · 1.0 KB received"
        );
        assert_eq!(
            downloading_summary_in("1.1.0", "1.0 KB", Some("3.0 KB"), "en"),
            "Downloading 1.1.0 · 1.0 KB / 3.0 KB"
        );
    }

    #[test]
    fn failed_update_copy_is_reserved_for_the_inline_alert() {
        let failed = UpdateStatus::Failed {
            channel: "stable".to_owned(),
            error: app::AppError::new(app::ErrorCode::from_static("app.unavailable")),
        };
        assert!(update_row_description(&failed).is_none());
        assert!(
            update_row_description(&UpdateStatus::Idle {
                channel: "stable".to_owned(),
                checked_at_ms: None,
            })
            .is_some()
        );
        assert!(
            update_row_description(&UpdateStatus::Unavailable {
                channel: "stable".to_owned(),
                reason: "update.unavailable".to_owned(),
            })
            .is_some()
        );
    }

    #[test]
    fn settings_navigation_groups_cover_every_section_once() {
        let mut seen = std::collections::HashSet::new();
        for group in &SETTINGS_NAVIGATION_GROUPS {
            assert!(!group.id.is_empty());
            assert!(group.title.starts_with("settings.navigation."));
            assert!(!group.sections.is_empty());
            for section in group.sections {
                assert!(seen.insert(*section), "{section:?}");
            }
        }
        for section in SettingsSection::ALL {
            assert!(seen.contains(&section), "{section:?}");
        }
        assert_eq!(seen.len(), SettingsSection::ALL.len());
    }

    #[test]
    fn developer_save_requires_valid_dirty_loaded_prompt() {
        assert!(!can_save_developer(true, false, true, false));
        assert!(!can_save_developer(false, true, true, false));
        assert!(!can_save_developer(true, true, false, false));
        assert!(!can_save_developer(true, true, true, true));
        assert!(can_save_developer(true, true, true, false));
    }

    #[test]
    fn reduce_motion_setting_values_round_trip() {
        use gpui_kit::base::ReduceMotionPreference;

        for preference in [
            ReduceMotionPreference::System,
            ReduceMotionPreference::Reduce,
            ReduceMotionPreference::Allow,
        ] {
            assert_eq!(
                stored_reduce_motion(Some(reduce_motion_value(preference))),
                preference
            );
        }
        assert_eq!(stored_reduce_motion(None), ReduceMotionPreference::System);
        assert_eq!(
            stored_reduce_motion(Some("unknown")),
            ReduceMotionPreference::System
        );
    }

    #[gpui_kit::test]
    fn appearance_preview_renders_without_touching_global_theme(cx: &mut TestAppContext) {
        let (runtime, harness) = start_app();
        let handle = harness.handle();
        let settings = runtime.block_on(handle.settings()).expect("read settings");
        cx.update(install_theme);
        let (_shell, prefs, window) =
            open_shell(cx, handle.clone(), settings, SettingsSection::Appearance);
        let before_theme = window.update(|_, cx| cx.global::<AppTheme>().clone());
        let before_preference = window.update(|_, cx| prefs.read(cx).theme_preference().clone());
        for _ in 0..3 {
            window.update(|window, cx| window.render_frame(cx));
        }
        assert_eq!(
            window.update(|_, cx| cx.global::<AppTheme>().clone()),
            before_theme
        );
        assert_eq!(
            window.update(|_, cx| prefs.read(cx).theme_preference().clone()),
            before_preference
        );
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn keyboard_changes_language_and_appearance_with_one_write_per_action(cx: &mut TestAppContext) {
        let _locale_guard = crate::i18n::scope_locale(LocalePreference::En, None);
        let (runtime, harness) = start_app();
        let handle = harness.handle();
        let settings = runtime.block_on(handle.settings()).expect("read settings");
        let before_revision = revision_id(&settings);
        cx.update(install_theme);
        let (shell, prefs, window) =
            open_shell(cx, handle.clone(), settings, SettingsSection::General);
        window.update(|window, cx| window.render_frame(cx));

        focus_and_activate(window, "general-language-en");
        let language_settings = wait_for_setting(
            &runtime,
            window,
            &handle,
            &["settings", "ui", "language"],
            json!("en"),
        );
        assert_eq!(
            window.update(|_, cx| prefs.read(cx).locale()),
            LocalePreference::En
        );
        let language_revision = revision_id(&language_settings);
        assert_ne!(language_revision, before_revision);

        focus_and_activate(window, "general-appearance-dark");
        let appearance_settings = wait_for_setting(
            &runtime,
            window,
            &handle,
            &["settings", "ui", "theme"],
            json!("dark"),
        );
        assert_eq!(
            window.update(|_, cx| prefs.read(cx).theme_preference().appearance),
            AppearanceMode::Dark
        );
        let appearance_revision = revision_id(&appearance_settings);
        assert_ne!(appearance_revision, language_revision);

        pump(&runtime, window, 3);
        let settled = runtime.block_on(handle.settings()).expect("read settings");
        assert_eq!(
            revision_id(&settled),
            appearance_revision,
            "a single action must produce a single preference write"
        );
        assert_eq!(
            window.update(|_, cx| shell.read(cx).current_section()),
            SettingsSection::General
        );
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn canvas_perf_switch_persists_and_applies_live(cx: &mut TestAppContext) {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        crate::canvas::perf::set_detailed(false);
        let (runtime, harness) = start_app();
        let handle = harness.handle();
        let settings = runtime.block_on(handle.settings()).expect("read settings");
        cx.update(install_theme);
        let (_shell, prefs, window) =
            open_shell(cx, handle.clone(), settings, SettingsSection::Logs);
        window.update(|window, cx| window.render_frame(cx));
        assert!(!crate::canvas::perf::detailed());
        focus_and_activate(window, "logs-canvas-perf");
        wait_for_setting(
            &runtime,
            window,
            &handle,
            &["settings", "logging", "canvas_perf_detailed"],
            json!(true),
        );
        assert!(crate::canvas::perf::detailed());
        assert!(window.update(|_, cx| prefs.read(cx).canvas_perf_detailed()));
        crate::canvas::perf::set_detailed(false);
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn reduce_motion_hydrates_and_persists_each_state_surviving_activation(
        cx: &mut TestAppContext,
    ) {
        use gpui_kit::base::{ReduceMotionPreference, apply_system_reduce_motion};

        let (runtime, harness) = start_app();
        let handle = harness.handle();
        let settings = runtime.block_on(handle.settings()).expect("read settings");
        let seeded = runtime
            .block_on(handle.update_settings(
                settings.revision().clone(),
                app::SettingsPatch::default().with_path(
                    vec![
                        "settings".to_owned(),
                        "ui".to_owned(),
                        "reduce_motion".to_owned(),
                    ],
                    json!("allow"),
                ),
            ))
            .expect("seed reduce motion");
        cx.update(install_theme);
        let (shell, _prefs, window) =
            open_shell(cx, handle.clone(), seeded, SettingsSection::Appearance);
        wait_for_shell(&runtime, window, &shell, |shell, _| {
            shell.reduce_motion == ReduceMotionPreference::Allow
        });
        assert!(!window.update(|_, cx| cx.reduce_motion()));
        focus_and_activate(window, "appearance-motion-on");
        wait_for_setting(
            &runtime,
            window,
            &handle,
            &["settings", "ui", "reduce_motion"],
            json!("reduce"),
        );
        assert_eq!(
            window.update(|_, cx| shell.read(cx).reduce_motion),
            ReduceMotionPreference::Reduce
        );
        assert!(window.update(|_, cx| cx.reduce_motion()));
        window.update(|window, cx| {
            apply_system_reduce_motion(cx);
            window.render_frame(cx);
        });
        assert!(
            window.update(|_, cx| cx.reduce_motion()),
            "an explicit On survives the activation refresh"
        );

        focus_and_activate(window, "appearance-motion-off");
        wait_for_setting(
            &runtime,
            window,
            &handle,
            &["settings", "ui", "reduce_motion"],
            json!("allow"),
        );
        assert!(!window.update(|_, cx| cx.reduce_motion()));
        window.update(|window, cx| {
            apply_system_reduce_motion(cx);
            window.render_frame(cx);
        });
        assert!(
            !window.update(|_, cx| cx.reduce_motion()),
            "an explicit Off survives the activation refresh"
        );

        focus_and_activate(window, "appearance-motion-system");
        wait_for_setting(
            &runtime,
            window,
            &handle,
            &["settings", "ui", "reduce_motion"],
            json!("system"),
        );
        assert_eq!(
            window.update(|_, cx| shell.read(cx).reduce_motion),
            ReduceMotionPreference::System
        );
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn accent_input_keeps_effective_accent_until_preset_or_reset(cx: &mut TestAppContext) {
        let (runtime, harness) = start_app();
        let handle = harness.handle();
        let settings = runtime.block_on(handle.settings()).expect("read settings");
        cx.update(install_theme);
        let (shell, prefs, window) =
            open_shell(cx, handle.clone(), settings, SettingsSection::Appearance);
        window.update(|window, cx| window.render_frame(cx));
        let effective = window.update(|_, cx| cx.global::<AppTheme>().colors.accent.default);

        window.update(|window, cx| {
            let input = shell.read(cx).accent_hex.read(cx).focus_handle(cx);
            input.focus(window, cx);
            window.render_frame(cx);
            window.input("#12", cx);
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            assert!(shell.read(cx).accent_invalid);
        });
        assert_eq!(
            window.update(|_, cx| prefs.read(cx).theme_preference().accent_override),
            None
        );
        assert_eq!(
            window.update(|_, cx| cx.global::<AppTheme>().colors.accent.default),
            effective,
            "an invalid draft must keep the last effective accent"
        );

        focus_and_activate(window, "appearance-accent-0ea5e9");
        wait_for_setting(
            &runtime,
            window,
            &handle,
            &["settings", "ui", "primaryColor"],
            json!("#0ea5e9"),
        );
        assert_eq!(
            window.update(|_, cx| shell.read(cx).accent_hex.read(cx).value().to_string()),
            "#0ea5e9"
        );
        assert_eq!(
            window.update(|_, cx| shell.read(cx).accent_shown.clone()),
            "#0ea5e9"
        );
        assert!(!window.update(|_, cx| shell.read(cx).accent_invalid));
        assert!(window.update(|_, cx| prefs.read(cx).theme_preference().accent_override.is_some()));

        focus_and_activate(window, "appearance-reset");
        wait_for_setting(
            &runtime,
            window,
            &handle,
            &["settings", "ui", "primaryColor"],
            Value::Null,
        );
        assert_eq!(
            window.update(|_, cx| shell.read(cx).accent_hex.read(cx).value().to_string()),
            ""
        );
        assert!(!window.update(|_, cx| shell.read(cx).accent_invalid));
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn sidebar_selection_emits_navigation_for_the_chosen_section(cx: &mut TestAppContext) {
        let _locale_guard = crate::i18n::scope_locale(LocalePreference::En, None);
        let (runtime, harness) = start_app();
        let handle = harness.handle();
        let settings = runtime.block_on(handle.settings()).expect("read settings");
        cx.update(install_theme);
        let (shell, _prefs, window) =
            open_shell(cx, handle.clone(), settings, SettingsSection::General);
        let navigated = Rc::new(RefCell::new(Vec::new()));
        let captured = navigated.clone();
        let _subscription = window.update(|_, cx| {
            cx.subscribe(&shell, move |_, event: &Navigate, _| {
                captured.borrow_mut().push(event.0);
            })
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            window.click("settings-nav-settings.section.appearance", cx);
        });
        assert_eq!(
            window.update(|_, cx| shell.read(cx).current_section()),
            SettingsSection::Appearance
        );
        assert_eq!(
            *navigated.borrow(),
            vec![Route::Settings(SettingsSection::Appearance)]
        );
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn media_plugin_settings_action_selects_plugins_and_emits_navigation(cx: &mut TestAppContext) {
        let (runtime, harness) = start_app();
        let handle = harness.handle();
        let settings = runtime.block_on(handle.settings()).expect("read settings");
        cx.update(install_theme);
        let (shell, _prefs, window) =
            open_shell(cx, handle.clone(), settings, SettingsSection::MediaModels);
        let navigated = Rc::new(RefCell::new(Vec::new()));
        let captured = navigated.clone();
        let _subscription = window.update(|_, cx| {
            cx.subscribe(&shell, move |_, event: &Navigate, _| {
                captured.borrow_mut().push(event.0);
            })
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            let media = shell.read(cx).media_models.clone();
            media.update(cx, |_, cx| {
                cx.emit(crate::settings::models::MediaModelsEvent::OpenPluginSettings);
            });
        });
        assert_eq!(
            window.update(|_, cx| shell.read(cx).current_section()),
            SettingsSection::Plugins
        );
        assert_eq!(
            *navigated.borrow(),
            vec![Route::Settings(SettingsSection::Plugins)]
        );
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn settings_sidebar_arrow_navigation_crosses_groups_and_wraps_endpoints(
        cx: &mut TestAppContext,
    ) {
        let _locale_guard = crate::i18n::scope_locale(LocalePreference::En, None);
        let (runtime, harness) = start_app();
        let handle = harness.handle();
        let settings = runtime.block_on(handle.settings()).expect("read settings");
        cx.update(install_theme);
        let (_shell, _prefs, mut window) =
            open_shell(cx, handle.clone(), settings, SettingsSection::General);
        focus_id(&mut window, "settings-nav-settings.section.personalization");
        window.update(|window, cx| {
            window.press("down", cx);
            window.render_frame(cx);
            assert_eq!(
                window
                    .find("settings-nav-settings.section.text_models")
                    .focused(),
                Some(true)
            );
        });
        window.update(|window, cx| {
            window.press("up", cx);
            window.render_frame(cx);
            assert_eq!(
                window
                    .find("settings-nav-settings.section.personalization")
                    .focused(),
                Some(true)
            );
        });
        focus_id(&mut window, "settings-nav-settings.section.about");
        window.update(|window, cx| {
            window.press("down", cx);
            window.render_frame(cx);
            assert_eq!(
                window
                    .find("settings-nav-settings.section.general")
                    .focused(),
                Some(true)
            );
        });
        window.update(|window, cx| {
            window.press("up", cx);
            window.render_frame(cx);
            assert_eq!(
                window.find("settings-nav-settings.section.about").focused(),
                Some(true)
            );
        });
        window.simulate_resize(size(px(960.), px(700.)));
        focus_id(&mut window, "settings-nav-settings.section.personalization");
        window.update(|window, cx| {
            window.render_frame(cx);
            window.press("down", cx);
            window.render_frame(cx);
            assert_eq!(
                window
                    .find("settings-nav-settings.section.text_models")
                    .focused(),
                Some(true)
            );
        });
        focus_id(&mut window, "settings-nav-settings.section.about");
        window.update(|window, cx| {
            window.render_frame(cx);
            window.press("down", cx);
            window.render_frame(cx);
            assert_eq!(
                window
                    .find("settings-nav-settings.section.general")
                    .focused(),
                Some(true)
            );
        });
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn memory_empty_state_reveals_editor_on_edit(cx: &mut TestAppContext) {
        let (runtime, harness) = start_app();
        let handle = harness.handle();
        let settings = runtime.block_on(handle.settings()).expect("read settings");
        cx.update(install_theme);
        let (shell, _prefs, window) = open_shell(
            cx,
            handle.clone(),
            settings,
            SettingsSection::Personalization,
        );
        wait_for_shell(&runtime, window, &shell, |shell, _| {
            shell.memory_state.ready() && shell.personalization_state.ready()
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("personalization-memory-empty").is_some());
            assert!(window.try_find("personalization-edit-memory").is_some());
            assert!(window.try_find("personalization-save-memory").is_none());
            assert!(window.try_find("personalization-reload-memory").is_none());
            assert_eq!(
                window.find("personalization-delete-memory").disabled(),
                Some(true)
            );
            assert!(!shell.read(cx).memory_editing);
        });

        focus_and_activate(window, "personalization-edit-memory");
        window.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("personalization-memory-empty").is_none());
            assert!(window.try_find("personalization-save-memory").is_some());
            assert!(window.try_find("personalization-reload-memory").is_some());
            assert!(shell.read(cx).memory_editing);
            assert!(
                shell
                    .read(cx)
                    .memory
                    .read(cx)
                    .focus_handle(cx)
                    .is_focused(window)
            );
        });
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn personalization_cancel_paths_keep_drafts_and_confirmation_deletes_once(
        cx: &mut TestAppContext,
    ) {
        let (runtime, harness) = start_app();
        let handle = harness.handle();
        let settings = runtime.block_on(handle.settings()).expect("read settings");
        let memory = runtime
            .block_on(handle.personalization_document(PersonalizationDocument::Memory))
            .expect("read memory");
        runtime
            .block_on(handle.save_personalization_document(
                PersonalizationDocument::Memory,
                memory.revision(),
                "remembered".to_owned(),
            ))
            .expect("seed memory");
        let agents = runtime
            .block_on(handle.personalization_document(PersonalizationDocument::Agents))
            .expect("read instructions");
        runtime
            .block_on(handle.save_personalization_document(
                PersonalizationDocument::Agents,
                agents.revision(),
                "guide".to_owned(),
            ))
            .expect("seed instructions");
        cx.update(install_theme);
        let (shell, _prefs, window) = open_shell(
            cx,
            handle.clone(),
            settings,
            SettingsSection::Personalization,
        );
        wait_for_shell(&runtime, window, &shell, |shell, _| {
            shell.memory_state.ready() && shell.personalization_state.ready()
        });
        window.update(|window, cx| window.render_frame(cx));

        set_textarea(
            window,
            &shell,
            EditorTarget::Memory,
            &"a".repeat(super::MAX_PERSONALIZATION_CHARACTERS + 1),
        );
        window.update(|window, cx| window.render_frame(cx));
        assert!(
            window.update(|window, _| {
                window.find("personalization-save-memory").disabled() == Some(true)
            }),
            "an over-limit draft cannot be saved"
        );

        set_textarea(window, &shell, EditorTarget::Memory, "draft");
        set_textarea(window, &shell, EditorTarget::Instructions, "guide edited");
        window.update(|window, cx| window.render_frame(cx));

        focus_and_activate(window, "personalization-reload-memory");
        window.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.has_active_dialog(cx));
            window.press("escape", cx);
        });
        pump(&runtime, window, 2);
        window.update(|window, cx| {
            window.render_frame(cx);
            assert!(!window.has_active_dialog(cx));
        });
        assert_eq!(
            window.update(|_, cx| shell.read(cx).document_text(EditorTarget::Memory, cx)),
            "draft"
        );
        assert_eq!(
            window.update(|_, cx| shell.read(cx).document_text(EditorTarget::Instructions, cx)),
            "guide edited"
        );
        assert_eq!(
            runtime
                .block_on(handle.personalization_document(PersonalizationDocument::Memory))
                .expect("read memory")
                .content(),
            "remembered"
        );

        let memory = runtime
            .block_on(handle.personalization_document(PersonalizationDocument::Memory))
            .expect("read memory");
        runtime
            .block_on(handle.save_personalization_document(
                PersonalizationDocument::Memory,
                memory.revision(),
                "external".to_owned(),
            ))
            .expect("external change");
        focus_and_activate(window, "personalization-save-memory");
        wait_for_shell(&runtime, window, &shell, |shell, _| {
            shell.memory_state.error.is_some() && !shell.memory_state.saving
        });
        assert_eq!(
            window.update(|_, cx| shell.read(cx).document_text(EditorTarget::Memory, cx)),
            "draft",
            "a failed save keeps the draft"
        );
        assert_eq!(
            window.update(|_, cx| shell.read(cx).memory_state.saved.clone()),
            "remembered"
        );
        assert_eq!(
            runtime
                .block_on(handle.personalization_document(PersonalizationDocument::Agents))
                .expect("read instructions")
                .content(),
            "guide"
        );

        focus_and_activate(window, "personalization-delete-memory");
        window.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.has_active_dialog(cx));
            window.press("escape", cx);
        });
        pump(&runtime, window, 2);
        window.update(|window, cx| {
            window.render_frame(cx);
            assert!(!window.has_active_dialog(cx));
        });
        let cancelled = runtime
            .block_on(handle.personalization_document(PersonalizationDocument::Memory))
            .expect("read memory");
        assert!(cancelled.exists());
        assert_eq!(cancelled.content(), "external");

        focus_and_activate(window, "personalization-delete-memory");
        window.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.has_active_dialog(cx));
            window.click("personalization-delete-memory-primary", cx);
        });
        let mut deleted = false;
        for _ in 0..200 {
            if !runtime
                .block_on(handle.personalization_document(PersonalizationDocument::Memory))
                .expect("read memory")
                .exists()
            {
                deleted = true;
                break;
            }
            pump(&runtime, window, 1);
        }
        assert!(deleted, "confirming must delete local memory");
        wait_for_shell(&runtime, window, &shell, |shell, _| {
            !shell.memory_state.exists
        });
        assert!(window.update(|_, cx| shell.read(cx).memory_state.saved.is_empty()));
        assert!(!window.update(|_, cx| shell.read(cx).memory_editing));
        let instructions = runtime
            .block_on(handle.personalization_document(PersonalizationDocument::Agents))
            .expect("read instructions");
        assert!(instructions.exists(), "instructions stay on disk");
        assert_eq!(
            instructions.content(),
            "guide",
            "deleting memory must leave Openflow instructions untouched"
        );
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn developer_unlock_opens_no_dialog_and_save_follows_dirty_valid_prompt(
        cx: &mut TestAppContext,
    ) {
        let (runtime, harness) = start_app();
        let handle = harness.handle();
        let settings = runtime.block_on(handle.settings()).expect("read settings");
        cx.update(install_theme);
        let (shell, prefs, window) =
            open_shell(cx, handle.clone(), settings, SettingsSection::Developer);
        window.update(|window, cx| {
            window.render_frame(cx);
            assert!(!window.has_active_dialog(cx));
        });
        assert!(!window.update(|_, cx| prefs.read(cx).developer_unlocked()));

        focus_and_activate(window, "developer-unlock");
        wait_for_shell(&runtime, window, &shell, |shell, _| {
            shell.developer_revision.is_some()
        });
        wait_for_setting(
            &runtime,
            window,
            &handle,
            &["settings", "ui", "developer_unlocked"],
            json!(true),
        );
        window.update(|window, cx| {
            window.render_frame(cx);
            assert!(!window.has_active_dialog(cx));
        });
        assert!(window.update(|_, cx| prefs.read(cx).developer_unlocked()));
        assert!(
            window.update(|window, _| {
                window.find("developer-save-prompt").disabled() == Some(true)
            })
        );

        set_developer_prompt(window, &shell, "custom prompt");
        window.update(|window, cx| window.render_frame(cx));
        assert!(
            window.update(|window, _| {
                window.find("developer-save-prompt").disabled() == Some(true)
            })
        );

        let valid = "{{tools}} {{guidelines}} {{environment}}";
        set_developer_prompt(window, &shell, valid);
        window.update(|window, cx| window.render_frame(cx));
        let probe = window.update(|_, cx| {
            let shell = shell.read(cx);
            (
                shell.developer_prompt.read(cx).value().to_string(),
                shell.developer_loaded.clone(),
                shell.developer_revision.is_some(),
                shell.developer_loading,
            )
        });
        let _ = probe;
        assert!(
            window.update(|window, _| {
                window.find("developer-save-prompt").disabled() != Some(true)
            })
        );
        focus_and_activate(window, "developer-save-prompt");
        wait_for_setting(
            &runtime,
            window,
            &handle,
            &["settings", "agentSystemPrompt"],
            json!(valid),
        );
        wait_for_shell(&runtime, window, &shell, |shell, _| {
            shell.developer_loaded == valid && !shell.developer_saving
        });
        assert_eq!(
            window.update(|_, cx| shell.read(cx).developer_loaded.clone()),
            valid
        );

        let next = "{{tools}} {{guidelines}} {{environment}} updated";
        set_developer_prompt(window, &shell, next);
        window.update(|window, cx| window.render_frame(cx));
        pump(&runtime, window, 3);
        let current = runtime.block_on(handle.settings()).expect("read settings");
        runtime
            .block_on(handle.update_settings(
                current.revision().clone(),
                app::SettingsPatch::default().with_path(
                    vec!["settings".to_owned(), "agentSystemPrompt".to_owned()],
                    json!("external prompt"),
                ),
            ))
            .expect("external change");
        focus_and_activate(window, "developer-save-prompt");
        wait_for_shell(&runtime, window, &shell, |shell, _| {
            shell.developer_error.is_some() && !shell.developer_saving
        });
        assert_eq!(
            window.update(|_, cx| shell.read(cx).developer_prompt.read(cx).value().to_string()),
            next
        );
        assert_eq!(
            window.update(|_, cx| shell.read(cx).developer_loaded.clone()),
            valid
        );
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn about_disables_update_and_targets_only_validated_actions(cx: &mut TestAppContext) {
        let (runtime, harness) = start_app();
        let handle = harness.handle();
        let settings = runtime.block_on(handle.settings()).expect("read settings");
        let data_directory = handle.storage_paths().data().to_path_buf();
        cx.update(install_theme);
        let (shell, _prefs, window) =
            open_shell(cx, handle.clone(), settings, SettingsSection::About);
        window.update(|window, cx| window.render_frame(cx));
        assert!(window.update(|_, cx| matches!(
            shell.read(cx).app_state.read(cx).update_status(),
            UpdateStatus::Unavailable { .. }
        )));
        assert!(
            window
                .update(|window, _| { window.find("about-check-update").disabled() == Some(true) })
        );
        assert!(!window.update(|_, cx| shell.read(cx).update_busy));

        focus_and_activate(window, "about-github");
        for _ in 0..100 {
            if !harness.ports().opened_urls().is_empty() {
                break;
            }
            pump(&runtime, window, 1);
        }
        assert_eq!(
            harness.ports().opened_urls(),
            vec![REPOSITORY_URL.to_owned()]
        );

        focus_and_activate(window, "about-reveal");
        for _ in 0..100 {
            if !harness.ports().revealed_paths().is_empty() {
                break;
            }
            pump(&runtime, window, 1);
        }
        assert_eq!(
            harness.ports().revealed_paths(),
            vec![
                data_directory
                    .canonicalize()
                    .expect("canonical data directory")
            ]
        );
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[test]
    fn general_cards_leave_the_last_row_without_a_divider() {
        assert_eq!(GENERAL_CARDS.len(), 2);
        for (title, rows) in GENERAL_CARDS {
            assert!(rows.len() > 1, "{title}");
            assert!(!row_divider(rows.len() - 1, rows.len()), "{title} last row");
            assert!(row_divider(0, rows.len()), "{title} first row");
        }
    }

    #[test]
    fn custom_accent_selection_excludes_theme_default_and_presets() {
        assert!(!custom_accent_selected(None));
        assert!(!custom_accent_selected(Some("#0ea5e9")));
        assert!(custom_accent_selected(Some("#123456")));
    }

    #[test]
    fn system_mode_preview_joins_light_and_dark() {
        let registry = ThemeRegistry::with_builtins();
        let preference = ThemePreference::default();
        assert!(
            mode_preview(
                &registry,
                &preference,
                AppearanceMode::System,
                Some(ResolvedMode::Light)
            )
            .is_split()
        );
        for mode in [AppearanceMode::Light, AppearanceMode::Dark] {
            assert!(
                !mode_preview(&registry, &preference, mode, Some(ResolvedMode::Light)).is_split()
            );
        }
    }

    #[gpui_kit::test]
    fn general_page_renders_preferences_and_canvas_cards(cx: &mut TestAppContext) {
        let _locale_guard = crate::i18n::scope_locale(LocalePreference::En, None);
        let (runtime, harness) = start_app();
        let handle = harness.handle();
        let settings = runtime.block_on(handle.settings()).expect("read settings");
        cx.update(install_theme);
        let (_shell, _prefs, window) =
            open_shell(cx, handle.clone(), settings, SettingsSection::General);
        window.update(|window, cx| window.render_frame(cx));
        for id in [
            "general-preferences-rows",
            "general-canvas-rows",
            "general-language-en",
            "general-appearance-light",
            "general-notifications",
            "general-restore-last-project",
            "general-assets-expanded",
            "general-edge-animation",
            "general-edge-theme",
            "general-edge-custom",
        ] {
            assert!(
                window.update(|window, _| window.try_find(id).is_some()),
                "{id}"
            );
        }
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn edge_custom_mode_writes_valid_hex_and_rejects_invalid_input(cx: &mut TestAppContext) {
        let (runtime, harness) = start_app();
        let handle = harness.handle();
        let settings = runtime.block_on(handle.settings()).expect("read settings");
        cx.update(install_theme);
        let (shell, prefs, window) =
            open_shell(cx, handle.clone(), settings, SettingsSection::General);
        window.update(|window, cx| window.render_frame(cx));
        assert!(window.update(|window, _| window.try_find("general-edge-color-swatch").is_none()));
        focus_and_activate(window, "general-edge-custom");
        wait_for_setting(
            &runtime,
            window,
            &handle,
            &["settings", "general", "canvasEdgeColorMode"],
            json!("custom"),
        );
        window.update(|window, cx| window.render_frame(cx));
        assert_eq!(
            window.update(|_, cx| prefs.read(cx).edge_color_mode().to_owned()),
            "custom"
        );
        assert!(window.update(|window, _| window.try_find("general-edge-color-swatch").is_some()));
        window.update(|window, cx| {
            let input = shell.read(cx).edge_color_hex.read(cx).focus_handle(cx);
            input.focus(window, cx);
            window.render_frame(cx);
            window.input("#12", cx);
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            assert!(shell.read(cx).edge_color_invalid);
        });
        window.update(|window, cx| {
            let edge_color_hex = shell.read(cx).edge_color_hex.clone();
            edge_color_hex.update(cx, |input, cx| input.replace_all("#ff8800", window, cx));
        });
        wait_for_setting(
            &runtime,
            window,
            &handle,
            &["settings", "general", "canvasEdgeColor"],
            json!("#ff8800"),
        );
        window.update(|window, cx| {
            window.render_frame(cx);
            assert!(!shell.read(cx).edge_color_invalid);
        });
        assert_eq!(
            window.update(|_, cx| prefs.read(cx).edge_color().to_owned()),
            "#ff8800"
        );
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn accent_default_swatch_tracks_and_clears_the_override(cx: &mut TestAppContext) {
        let (runtime, harness) = start_app();
        let handle = harness.handle();
        let settings = runtime.block_on(handle.settings()).expect("read settings");
        cx.update(install_theme);
        let (_shell, _prefs, window) =
            open_shell(cx, handle.clone(), settings, SettingsSection::Appearance);
        window.update(|window, cx| window.render_frame(cx));
        assert_eq!(
            window.update(|window, _| window.find("appearance-accent-default").checked()),
            Some(true)
        );

        focus_and_activate(window, "appearance-accent-0ea5e9");
        wait_for_setting(
            &runtime,
            window,
            &handle,
            &["settings", "ui", "primaryColor"],
            json!("#0ea5e9"),
        );
        window.update(|window, cx| window.render_frame(cx));
        assert_eq!(
            window.update(|window, _| window.find("appearance-accent-default").checked()),
            Some(false)
        );

        focus_and_activate(window, "appearance-accent-default");
        wait_for_setting(
            &runtime,
            window,
            &handle,
            &["settings", "ui", "primaryColor"],
            Value::Null,
        );
        window.update(|window, cx| window.render_frame(cx));
        assert_eq!(
            window.update(|window, _| window.find("appearance-accent-default").checked()),
            Some(true)
        );
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }
}
