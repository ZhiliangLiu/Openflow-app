use gpui_kit::assets::IconName;
use gpui_kit::base::{Switch, h_flex, v_flex};
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{Icon, Selectable, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use serde_json::Value;
use theme::{AppTheme, TypographyRole};

use crate::design::{
    action_button, list_row, selection_switch, settings_card, settings_field, settings_row,
    typography,
};
use crate::i18n::LocalePreference;
use crate::settings::{
    SETTINGS_COLUMN_MAX_WIDTH, caption, card_header, card_row, card_rows, form_actions,
    page_header, segmented,
};
use crate::settings::{modal_title, styled_alert};
use crate::shell::root::{
    Navigate, NavigateBack, Route, SettingsSection, brand_header, control_size,
};
use crate::snapshot::SnapshotOverlay;
use crate::state::{AppState, UiPreferences};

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

fn accent_hex_of(color: Rgba) -> String {
    let channel = |value: f32| (value.clamp(0., 1.) * 255.).round() as u8;
    format!(
        "#{:02x}{:02x}{:02x}",
        channel(color.r),
        channel(color.g),
        channel(color.b)
    )
}

fn normalize_accent_hex(input: &str) -> Option<String> {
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
    scale_slider: Entity<SliderState>,
    personalization_loaded: String,
    memory_loaded: String,
    developer_loaded: String,
    memory_enabled: bool,
    text_models: Entity<crate::settings::models::TextModelsPage>,
    media_models: Entity<crate::settings::models::MediaModelsPage>,
    connectors: Entity<crate::settings::connectors::ConnectorsPage>,
    logs: Entity<crate::settings::logs::LogsDiagnosticsPage>,
    personalization_revision: Option<app::PersonalizationRevision>,
    memory_revision: Option<app::PersonalizationRevision>,
    loaded_section: Option<SettingsSection>,
    _subscriptions: Vec<Subscription>,
}

fn set_textarea_text(input: &Entity<TextareaState>, text: String, cx: &mut Context<SettingsShell>) {
    let Some(window) = cx.active_window() else {
        return;
    };
    let input = input.clone();
    if let Err(error) = window.update(cx, |_, window, cx| {
        input.update(cx, |input, cx| input.set_value(text, window, cx));
    }) {
        logging::warn!(reason = ?error, "settings textarea window unavailable");
    }
}

fn setting_row(
    title: impl Into<SharedString>,
    description: Option<String>,
    control: impl IntoElement,
    cx: &App,
) -> Div {
    let size = cx.global::<AppTheme>().style.default_size;
    settings_row(cx)
        .child(
            settings_field(cx)
                .flex_1()
                .child(typography(div(), TypographyRole::Control, size, cx).child(title.into()))
                .when_some(description, |row, description| {
                    row.child(caption(description, cx))
                }),
        )
        .child(
            h_flex()
                .flex_shrink_0()
                .items_center()
                .justify_end()
                .child(control),
        )
}

fn switch_option(
    id: &'static str,
    label: String,
    checked: bool,
    cx: &mut Context<SettingsShell>,
) -> Switch {
    selection_switch(id, label, control_size(cx), true, checked, cx)
}

fn switch_change(
    switch: Switch,
    cx: &mut Context<SettingsShell>,
    handler: impl Fn(&mut SettingsShell, bool, &mut Context<SettingsShell>) + 'static,
) -> Switch {
    let view = cx.entity().downgrade();
    switch.on_change(move |checked, _, _, cx| {
        if let Some(view) = view.upgrade() {
            view.update(cx, |this, cx| handler(this, checked, cx));
        }
    })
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
                .placeholder(t!("settings.personalization.memory_empty").into_owned())
        });
        let developer_prompt = cx.new(|cx| TextareaState::new(window, cx));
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
            crate::settings::logs::LogsDiagnosticsPage::new(app_state.clone(), window, cx)
        });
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
            scale_slider,
            personalization_loaded: String::new(),
            memory_loaded: String::new(),
            developer_loaded: String::new(),
            memory_enabled: true,
            text_models,
            media_models,
            connectors,
            logs,
            personalization_revision: None,
            memory_revision: None,
            loaded_section: None,
            _subscriptions: Vec::new(),
        };
        let preferences = shell.prefs.clone();
        let accent_input = shell.accent_hex.clone();
        let scale_slider = shell.scale_slider.clone();
        shell._subscriptions = vec![
            cx.observe(&preferences, move |this, prefs, cx| {
                let scale = prefs.read(cx).font_scale();
                let slider_scale = scale_from_slider(scale_slider.read(cx).value().start());
                if slider_scale != scale
                    && let Some(window) = cx.active_window()
                {
                    let slider = scale_slider.clone();
                    let outcome = window.update(cx, |_, window, cx| {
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
                if accent != this.accent_shown
                    && let Some(window) = cx.active_window()
                {
                    let input = accent_input.clone();
                    let next = accent.clone();
                    let outcome = window.update(cx, |_, window, cx| {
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
                match normalize_accent_hex(&text) {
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
        ];
        shell.load_section(cx);
        shell
    }

    pub fn select_section(&mut self, section: SettingsSection, cx: &mut Context<Self>) {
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
            | SnapshotOverlay::CommandPalette
            | SnapshotOverlay::QuickOpen
            | SnapshotOverlay::CanvasContextMenu
            | SnapshotOverlay::CanvasNodeContextMenu
            | SnapshotOverlay::CanvasAddNodeMenu
            | SnapshotOverlay::HoverPrimaryButton
            | SnapshotOverlay::WorkspaceFileRename
            | SnapshotOverlay::WorkspaceFileDeleteConfirm
            | SnapshotOverlay::WorkspaceFileTreeContextMenu
            | SnapshotOverlay::WorkspaceTabContextMenu
            | SnapshotOverlay::ProjectsRename => {
                Err(format!("{} is not a settings overlay", overlay.slug()))
            }
        }
    }

    fn load_section(&mut self, cx: &mut Context<Self>) {
        if self.loaded_section == Some(self.current_section) {
            return;
        }
        self.loaded_section = Some(self.current_section);
        let handle = self.app_state.read(cx).handle().clone();
        match self.current_section {
            SettingsSection::Personalization => {
                let personalization = self.personalization.clone();
                let memory = self.memory.clone();
                cx.spawn(async move |this, cx| {
                    let agents = handle
                        .personalization_document(app::PersonalizationDocument::Agents)
                        .await;
                    let memory_document = handle
                        .personalization_document(app::PersonalizationDocument::Memory)
                        .await;
                    let memory_enabled = match handle.settings().await {
                        Ok(settings) => settings
                            .value("settings")
                            .and_then(|settings| settings.get("personalization"))
                            .and_then(|personalization| personalization.get("memoryEnabled"))
                            .and_then(Value::as_bool)
                            .unwrap_or(true),
                        Err(error) => {
                            logging::warn!(
                                reason = ?error,
                                "settings personalization preferences unavailable"
                            );
                            true
                        }
                    };
                    if let Some(this) = this.upgrade() {
                        this.update(cx, |view, cx| {
                            view.memory_enabled = memory_enabled;
                            if let Ok(agents) = agents {
                                view.personalization_revision = Some(agents.revision().clone());
                                view.personalization_loaded = agents.content().to_owned();
                                set_textarea_text(
                                    &personalization,
                                    agents.content().to_owned(),
                                    cx,
                                );
                            }
                            if let Ok(memory_document) = memory_document {
                                view.memory_revision = Some(memory_document.revision().clone());
                                view.memory_loaded = memory_document.content().to_owned();
                                set_textarea_text(
                                    &memory,
                                    memory_document.content().to_owned(),
                                    cx,
                                );
                            }
                            cx.notify();
                        });
                    }
                })
                .detach();
            }
            SettingsSection::Developer => {
                self.prompt_developer_access(cx);
                let prompt = self.developer_prompt.clone();
                cx.spawn(async move |this, cx| {
                    if let Ok(settings) = handle.settings().await {
                        let value = settings
                            .value("settings")
                            .and_then(|settings| settings.get("agentSystemPrompt"))
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned();
                        if let Some(this) = this.upgrade() {
                            this.update(cx, |view, cx| {
                                view.developer_loaded = value.clone();
                                set_textarea_text(&prompt, value, cx);
                                cx.notify();
                            });
                        }
                    }
                })
                .detach();
            }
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

    fn save_personalization(
        &mut self,
        target: app::PersonalizationDocument,
        cx: &mut Context<Self>,
    ) {
        let revision = match target {
            app::PersonalizationDocument::Agents => self.personalization_revision.clone(),
            app::PersonalizationDocument::Memory => self.memory_revision.clone(),
            _ => None,
        };
        let Some(revision) = revision else {
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        let text = match target {
            app::PersonalizationDocument::Agents => {
                self.personalization.read(cx).value().to_string()
            }
            app::PersonalizationDocument::Memory => self.memory.read(cx).value().to_string(),
            _ => return,
        };
        cx.spawn(async move |this, cx| {
            match handle
                .save_personalization_document(target, &revision, text)
                .await
            {
                Ok(snapshot) => {
                    if let Some(this) = this.upgrade() {
                        this.update(cx, |view, cx| {
                            match target {
                                app::PersonalizationDocument::Agents => {
                                    view.personalization_revision =
                                        Some(snapshot.revision().clone());
                                    view.personalization_loaded = snapshot.content().to_owned();
                                }
                                app::PersonalizationDocument::Memory => {
                                    view.memory_revision = Some(snapshot.revision().clone());
                                    view.memory_loaded = snapshot.content().to_owned();
                                }
                                _ => {}
                            }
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
                        this.update(cx, |_, cx| {
                            crate::state::ErrorCenter::report(
                                "settings.personalization",
                                error,
                                cx,
                            );
                        });
                    }
                }
            }
        })
        .detach();
    }

    fn prompt_developer_access(&mut self, cx: &mut Context<Self>) {
        if self.prefs.read(cx).developer_unlocked() {
            return;
        }
        let Some(window) = cx.active_window() else {
            return;
        };
        let view = cx.entity().downgrade();
        let outcome = window.update(cx, |_, window, cx| {
            window.open_alert_dialog(cx, move |alert, window, cx| {
                let view = view.clone();
                styled_alert(
                    alert
                        .title(modal_title(t!("settings.developer.gate_title"), cx))
                        .description(t!("settings.developer.gate_body"))
                        .confirm()
                        .ok_text(t!("settings.developer.gate_confirm"))
                        .cancel_text(t!("settings.cancel"))
                        .on_ok(move |_, _, cx| {
                            if let Some(view) = view.upgrade() {
                                view.update(cx, |view, cx| {
                                    view.prefs.update(cx, |prefs, cx| {
                                        prefs.set_developer_unlocked(true, cx);
                                    });
                                    cx.notify();
                                });
                            }
                            true
                        }),
                    440.,
                    window,
                    cx,
                )
            });
        });
        if let Err(error) = outcome {
            logging::warn!(reason = ?error, "settings developer gate window unavailable");
        }
    }

    fn clear_memory(&mut self, cx: &mut Context<Self>) {
        set_textarea_text(&self.memory, String::new(), cx);
        self.memory_loaded.clear();
        self.memory_revision = Some(app::PersonalizationRevision::missing());
    }

    fn check_update(&mut self, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |_this, cx| {
            let outcome = match handle.check_update() {
                Ok(task) => task.result().await,
                Err(error) => Err(error),
            };
            if let Err(error) = outcome {
                logging::warn!(error.code = %error.code(), "settings update check failed");
                cx.update(|cx| {
                    crate::state::ErrorCenter::report("settings.about", error, cx);
                });
            }
        })
        .detach();
    }

    fn render_appearance(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let preference = self.prefs.read(cx).theme_preference().clone();
        let scale = self.prefs.read(cx).font_scale();
        let accent = preference.accent_override;
        let mode = segmented(cx)
            .child(
                action_button("appearance-system", true, cx)
                    .ghost()
                    .compact()
                    .label(t!("settings.appearance.system"))
                    .selected(preference.appearance == theme::AppearanceMode::System)
                    .on_click(cx.listener(|this, _, _, cx| {
                        let mut preference = this.prefs.read(cx).theme_preference().clone();
                        preference.appearance = theme::AppearanceMode::System;
                        this.prefs.update(cx, |prefs, cx| {
                            prefs.set_theme_preference(preference, cx);
                        });
                        cx.notify();
                    })),
            )
            .child(
                action_button("appearance-light", true, cx)
                    .ghost()
                    .compact()
                    .label(t!("settings.appearance.light"))
                    .selected(preference.appearance == theme::AppearanceMode::Light)
                    .on_click(cx.listener(|this, _, _, cx| {
                        let mut preference = this.prefs.read(cx).theme_preference().clone();
                        preference.appearance = theme::AppearanceMode::Light;
                        this.prefs.update(cx, |prefs, cx| {
                            prefs.set_theme_preference(preference, cx);
                        });
                        cx.notify();
                    })),
            )
            .child(
                action_button("appearance-dark", true, cx)
                    .ghost()
                    .compact()
                    .label(t!("settings.appearance.dark"))
                    .selected(preference.appearance == theme::AppearanceMode::Dark)
                    .on_click(cx.listener(|this, _, _, cx| {
                        let mut preference = this.prefs.read(cx).theme_preference().clone();
                        preference.appearance = theme::AppearanceMode::Dark;
                        this.prefs.update(cx, |prefs, cx| {
                            prefs.set_theme_preference(preference, cx);
                        });
                        cx.notify();
                    })),
            );
        let styles = segmented(cx)
            .child(
                action_button("appearance-style-precision", true, cx)
                    .ghost()
                    .compact()
                    .label(t!("settings.appearance.precision"))
                    .selected(preference.style == theme::StyleTheme::Precision)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.prefs.update(cx, |prefs, cx| {
                            prefs.set_theme_style(theme::StyleTheme::Precision, cx);
                        });
                        cx.notify();
                    })),
            )
            .child(
                action_button("appearance-style-tactile", true, cx)
                    .ghost()
                    .compact()
                    .label(t!("settings.appearance.tactile"))
                    .selected(preference.style == theme::StyleTheme::Tactile)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.prefs.update(cx, |prefs, cx| {
                            prefs.set_theme_style(theme::StyleTheme::Tactile, cx);
                        });
                        cx.notify();
                    })),
            );
        let palettes = segmented(cx)
            .child(
                action_button("appearance-palette-graphite", true, cx)
                    .ghost()
                    .compact()
                    .label(t!("settings.appearance.palette_graphite"))
                    .selected(preference.palette.0 == "graphite")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.prefs.update(cx, |prefs, cx| {
                            prefs.set_theme_palette("graphite", cx);
                        });
                        cx.notify();
                    })),
            )
            .child(
                action_button("appearance-palette-paper", true, cx)
                    .ghost()
                    .compact()
                    .label(t!("settings.appearance.palette_paper"))
                    .selected(preference.palette.0 == "paper")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.prefs.update(cx, |prefs, cx| {
                            prefs.set_theme_palette("paper", cx);
                        });
                        cx.notify();
                    })),
            )
            .child(
                action_button("appearance-palette-tide", true, cx)
                    .ghost()
                    .compact()
                    .label(t!("settings.appearance.palette_tide"))
                    .selected(preference.palette.0 == "tide")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.prefs.update(cx, |prefs, cx| {
                            prefs.set_theme_palette("tide", cx);
                        });
                        cx.notify();
                    })),
            );
        let scale_control = h_flex()
            .gap_2()
            .items_center()
            .child(
                Slider::new(&self.scale_slider)
                    .w(rems(12.))
                    .accessibility_label(t!("settings.appearance.scale").into_owned()),
            )
            .child(
                div()
                    .w(rems(4.))
                    .h(cx.global::<AppTheme>().style.space.control_height)
                    .px_2()
                    .flex()
                    .items_center()
                    .justify_end()
                    .rounded(cx.global::<AppTheme>().style.radius.md)
                    .border(cx.global::<AppTheme>().style.border.width)
                    .border_color(cx.global::<AppTheme>().colors.border.default)
                    .bg(cx.global::<AppTheme>().colors.surface.sunken)
                    .child(
                        typography(
                            div(),
                            TypographyRole::Control,
                            cx.global::<AppTheme>().style.default_size,
                            cx,
                        )
                        .child(format!("{scale}%")),
                    ),
            );
        let mut accent_presets = h_flex().gap_1().flex_wrap();
        for (value, key) in ACCENT_PRESETS {
            let preset_hex = accent_value_hex(value);
            let selected = accent.map(accent_hex_of).as_deref() == Some(preset_hex.as_str());
            let click_hex = preset_hex.clone();
            accent_presets = accent_presets.child(
                action_button(format!("appearance-accent-{value:06x}"), true, cx)
                    .ghost()
                    .compact()
                    .child(
                        div()
                            .size(rems(0.75))
                            .rounded_full()
                            .bg(accent_value_color(value)),
                    )
                    .label(t!(key))
                    .accessibility_label(t!(key).into_owned())
                    .when(selected, |button| button.selected(true))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.accent_invalid = false;
                        this.prefs.update(cx, |prefs, cx| {
                            prefs.set_primary_color(Some(click_hex.clone()), cx);
                        });
                        cx.notify();
                    })),
            );
        }
        let accent_input = v_flex()
            .gap_1()
            .items_start()
            .child(
                crate::settings::input_field(
                    &self.accent_hex,
                    true,
                    self.accent_invalid,
                    window,
                    cx,
                )
                .w(rems(9.))
                .aria_label(t!("settings.appearance.accent_custom").into_owned()),
            )
            .when(self.accent_invalid, |this| {
                this.child(
                    caption(t!("settings.appearance.accent_invalid"), cx)
                        .text_color(cx.global::<AppTheme>().colors.status.danger),
                )
            });
        let startup = switch_change(
            switch_option(
                "appearance-startup",
                t!("settings.appearance.startup_anim").into_owned(),
                self.prefs.read(cx).startup_animation(),
                cx,
            ),
            cx,
            |this, enabled, cx| {
                this.prefs.update(cx, |prefs, cx| {
                    prefs.set_startup_animation(enabled, cx);
                });
                cx.notify();
            },
        );
        settings_card(cx)
            .child(
                card_rows()
                    .child(card_row(
                        setting_row(t!("settings.appearance.mode"), None, mode, cx),
                        false,
                        cx,
                    ))
                    .child(card_row(
                        setting_row(t!("settings.appearance.style"), None, styles, cx),
                        false,
                        cx,
                    ))
                    .child(card_row(
                        setting_row(t!("settings.appearance.palette"), None, palettes, cx),
                        false,
                        cx,
                    ))
                    .child(card_row(
                        setting_row(t!("settings.appearance.scale"), None, scale_control, cx),
                        false,
                        cx,
                    ))
                    .child(card_row(
                        setting_row(t!("settings.appearance.accent"), None, accent_presets, cx),
                        false,
                        cx,
                    ))
                    .child(card_row(
                        setting_row(
                            t!("settings.appearance.accent_custom"),
                            None,
                            accent_input,
                            cx,
                        ),
                        false,
                        cx,
                    ))
                    .child(card_row(
                        setting_row(t!("settings.appearance.startup_anim"), None, startup, cx),
                        true,
                        cx,
                    )),
            )
            .child(
                form_actions(cx).child(
                    action_button("appearance-reset", true, cx)
                        .ghost()
                        .label(t!("settings.appearance.reset"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.prefs.update(cx, |prefs, cx| {
                                let mut preference = theme::ThemePreference::default();
                                preference.style = theme::StyleTheme::Precision;
                                prefs.set_theme_preference(preference, cx);
                                prefs.set_font_scale(100, cx);
                                prefs.set_primary_color(None, cx);
                            });
                            this.accent_invalid = false;
                            cx.notify();
                        })),
                ),
            )
            .into_any_element()
    }

    fn render_general(&self, cx: &mut Context<Self>) -> AnyElement {
        let languages = segmented(cx)
            .child(
                action_button("general-language-system", true, cx)
                    .ghost()
                    .compact()
                    .label(t!("settings.general.language_system"))
                    .selected(self.prefs.read(cx).locale() == LocalePreference::System)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.prefs.update(cx, |prefs, cx| {
                            prefs.set_locale(LocalePreference::System, cx)
                        });
                        cx.notify();
                    })),
            )
            .child(
                action_button("general-language-en", true, cx)
                    .ghost()
                    .compact()
                    .label(t!("settings.general.language_en"))
                    .selected(self.prefs.read(cx).locale() == LocalePreference::En)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.prefs
                            .update(cx, |prefs, cx| prefs.set_locale(LocalePreference::En, cx));
                        cx.notify();
                    })),
            )
            .child(
                action_button("general-language-zh-cn", true, cx)
                    .ghost()
                    .compact()
                    .label(t!("settings.general.language_zh_cn"))
                    .selected(self.prefs.read(cx).locale() == LocalePreference::ZhCn)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.prefs
                            .update(cx, |prefs, cx| prefs.set_locale(LocalePreference::ZhCn, cx));
                        cx.notify();
                    })),
            );
        let notifications = switch_change(
            switch_option(
                "general-notifications",
                t!("settings.general.notifications").into_owned(),
                self.prefs.read(cx).notifications_enabled(),
                cx,
            ),
            cx,
            |this, checked, cx| {
                this.prefs.update(cx, |prefs, cx| {
                    prefs.set_notifications_enabled(checked, cx);
                });
                cx.notify();
            },
        );
        let asset_folders = switch_change(
            switch_option(
                "general-assets-expanded",
                t!("settings.general.asset_folders").into_owned(),
                self.prefs.read(cx).asset_folders_expanded(),
                cx,
            ),
            cx,
            |this, checked, cx| {
                this.prefs.update(cx, |prefs, cx| {
                    prefs.set_asset_folders_expanded(checked, cx);
                });
                cx.notify();
            },
        );
        let edge_animation = switch_change(
            switch_option(
                "general-edge-animation",
                t!("settings.general.edge_animation").into_owned(),
                self.prefs.read(cx).edge_animation_enabled(),
                cx,
            ),
            cx,
            |this, checked, cx| {
                this.prefs.update(cx, |prefs, cx| {
                    prefs.set_edge_animation_enabled(checked, cx);
                });
                cx.notify();
            },
        );
        let edge_modes = segmented(cx)
            .child(
                action_button("general-edge-none", true, cx)
                    .ghost()
                    .compact()
                    .label(t!("settings.general.edge_none"))
                    .selected(self.prefs.read(cx).edge_color_mode() == "none")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.prefs
                            .update(cx, |prefs, cx| prefs.set_edge_color_mode("none", cx));
                        cx.notify();
                    })),
            )
            .child(
                action_button("general-edge-theme", true, cx)
                    .ghost()
                    .compact()
                    .label(t!("settings.general.edge_theme"))
                    .selected(self.prefs.read(cx).edge_color_mode() == "theme")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.prefs
                            .update(cx, |prefs, cx| prefs.set_edge_color_mode("theme", cx));
                        cx.notify();
                    })),
            )
            .child(
                action_button("general-edge-custom", true, cx)
                    .ghost()
                    .compact()
                    .label(t!("settings.general.edge_custom"))
                    .selected(self.prefs.read(cx).edge_color_mode() == "custom")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.prefs
                            .update(cx, |prefs, cx| prefs.set_edge_color_mode("custom", cx));
                        cx.notify();
                    })),
            );
        settings_card(cx)
            .child(
                card_rows()
                    .child(card_row(
                        setting_row(t!("settings.general.language"), None, languages, cx),
                        false,
                        cx,
                    ))
                    .child(card_row(
                        setting_row(
                            t!("settings.general.notifications"),
                            None,
                            notifications,
                            cx,
                        ),
                        false,
                        cx,
                    ))
                    .child(card_row(
                        setting_row(
                            t!("settings.general.asset_folders"),
                            None,
                            asset_folders,
                            cx,
                        ),
                        false,
                        cx,
                    ))
                    .child(card_row(
                        setting_row(
                            t!("settings.general.edge_animation"),
                            None,
                            edge_animation,
                            cx,
                        ),
                        false,
                        cx,
                    ))
                    .child(card_row(
                        setting_row(t!("settings.general.edge_color"), None, edge_modes, cx),
                        true,
                        cx,
                    )),
            )
            .into_any_element()
    }

    fn render_personalization(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let agents_text = self.personalization.read(cx).value();
        let agents_count = agents_text.chars().count();
        let agents_dirty = &*agents_text != self.personalization_loaded.as_str();
        let memory_text = self.memory.read(cx).value();
        let memory_count = memory_text.chars().count();
        let memory_dirty = &*memory_text != self.memory_loaded.as_str();
        v_flex()
            .w_full()
            .gap_5()
            .child(
                settings_card(cx)
                    .child(card_header(
                        t!("settings.personalization.agents_title"),
                        Some(t!("settings.personalization.agents_description").into_owned()),
                        None,
                        cx,
                    ))
                    .child(
                        crate::settings::textarea_field(
                            &self.personalization,
                            true,
                            false,
                            window,
                            cx,
                        )
                        .h(rems(10.)),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(editor_status(agents_count, agents_dirty, cx))
                            .child(
                                h_flex()
                                    .gap_2()
                                    .child(
                                        action_button("personalization-reload", true, cx)
                                            .ghost()
                                            .label(t!("shell.action.reload"))
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                if agents_dirty {
                                                    let view = cx.entity().downgrade();
                                                    window.open_alert_dialog(
                                                        cx,
                                                        move |alert, window, cx| {
                                                            let view = view.clone();
                                                            styled_alert(
                                                                alert
                                                                    .title(modal_title(
                                                                        t!(
                                                                            "settings.personalization.reload_title"
                                                                        ),
                                                                        cx,
                                                                    ))
                                                                    .description(t!(
                                                                        "settings.personalization.reload_body"
                                                                    ))
                                                                    .confirm()
                                                                    .ok_text(t!(
                                                                        "settings.personalization.reload_confirm"
                                                                    ))
                                                                    .cancel_text(t!("settings.cancel"))
                                                                    .on_ok(move |_, _, cx| {
                                                                        if let Some(view) = view.upgrade() {
                                                                            view.update(cx, |view, cx| {
                                                                                view.loaded_section = None;
                                                                                view.load_section(cx);
                                                                                cx.notify();
                                                                            });
                                                                        }
                                                                        true
                                                                    }),
                                                                440.,
                                                                window,
                                                                cx,
                                                            )
                                                        },
                                                    );
                                                    return;
                                                }
                                                this.loaded_section = None;
                                                this.load_section(cx);
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        action_button(
                                            "personalization-save",
                                            agents_dirty
                                                && agents_count <= MAX_PERSONALIZATION_CHARACTERS,
                                            cx,
                                        )
                                        .primary()
                                        .label(t!("doc.action.save"))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.save_personalization(
                                                app::PersonalizationDocument::Agents,
                                                cx,
                                            );
                                        })),
                                    ),
                            ),
                    ),
            )
            .child(
                settings_card(cx)
                    .child(card_header(
                        t!("settings.personalization.memory_title"),
                        Some(t!("settings.personalization.memory_description").into_owned()),
                        None,
                        cx,
                    ))
                    .child(
                        card_rows().child(card_row(
                            setting_row(
                                t!("settings.personalization.memory_enabled"),
                                None,
                                switch_change(
                                    switch_option(
                                        "personalization-memory-enabled",
                                        t!("settings.personalization.memory_enabled").into_owned(),
                                        self.memory_enabled,
                                        cx,
                                    ),
                                    cx,
                                    |this, checked, cx| {
                                        this.memory_enabled = checked;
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
                                ),
                                cx,
                            ),
                            true,
                            cx,
                        )),
                    )
                    .child(
                        crate::settings::textarea_field(&self.memory, true, false, window, cx)
                            .h(rems(8.)),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(editor_status(memory_count, memory_dirty, cx))
                            .child(
                                h_flex()
                                    .gap_2()
                                    .child(
                                        action_button("personalization-delete-memory", true, cx)
                                            .danger()
                                            .label(t!(
                                                "settings.personalization.delete_memory_action"
                                            ))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                let handle =
                                                    this.app_state.read(cx).handle().clone();
                                                let view = cx.entity().downgrade();
                                                window.open_alert_dialog(
                                                    cx,
                                                    move |alert, window, cx| {
                                                        let handle = handle.clone();
                                                        let view = view.clone();
                                                        styled_alert(
                                                            alert
                                                                .title(modal_title(
                                                                    t!(
                                                                        "settings.personalization.delete_memory_title"
                                                                    ),
                                                                    cx,
                                                                ))
                                                                .description(t!(
                                                                    "settings.personalization.delete_memory_body"
                                                                ))
                                                                .confirm()
                                                                .ok_text(t!(
                                                                    "settings.personalization.delete_memory_confirm"
                                                                ))
                                                                .cancel_text(t!("settings.cancel"))
                                                                .on_ok(move |_, _, cx| {
                                                                    let handle = handle.clone();
                                                                    let view = view.clone();
                                                                    cx.spawn(async move |cx| {
                                                                        match handle
                                                                            .delete_local_memory()
                                                                            .await
                                                                        {
                                                                            Ok(()) => {
                                                                                if let Some(view) = view.upgrade() {
                                                                                    view.update(cx, |view, cx| {
                                                                                        view.clear_memory(cx);
                                                                                        cx.notify();
                                                                                    });
                                                                                }
                                                                            }
                                                                            Err(error) => cx.update(|cx| {
                                                                                crate::state::ErrorCenter::report(
                                                                                    "settings.personalization",
                                                                                    error,
                                                                                    cx,
                                                                                );
                                                                            }),
                                                                        }
                                                                    })
                                                                    .detach();
                                                                    true
                                                                }),
                                                            440.,
                                                            window,
                                                            cx,
                                                        )
                                                    },
                                                );
                                            })),
                                    )
                                    .child(
                                        action_button(
                                            "personalization-save-memory",
                                            memory_dirty
                                                && memory_count <= MAX_PERSONALIZATION_CHARACTERS,
                                            cx,
                                        )
                                        .primary()
                                        .label(t!("settings.personalization.save_memory"))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.save_personalization(
                                                app::PersonalizationDocument::Memory,
                                                cx,
                                            );
                                        })),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_developer(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        if !self.prefs.read(cx).developer_unlocked() {
            return v_flex()
                .w_full()
                .child(
                    settings_card(cx)
                        .items_start()
                        .child(card_header(
                            t!("settings.developer.gate_title"),
                            Some(t!("settings.developer.gate_body").into_owned()),
                            None,
                            cx,
                        ))
                        .child(
                            form_actions(cx).child(
                                action_button("developer-unlock", true, cx)
                                    .primary()
                                    .label(t!("settings.developer.gate_confirm"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.prefs.update(cx, |prefs, cx| {
                                            prefs.set_developer_unlocked(true, cx);
                                        });
                                        cx.notify();
                                    })),
                            ),
                        ),
                )
                .into_any_element();
        }
        let prompt = self.developer_prompt.read(cx).value();
        let valid = system_prompt_valid(&prompt);
        let count = prompt.chars().count();
        let dirty = &*prompt != self.developer_loaded.as_str();
        settings_card(cx)
            .child(card_header(
                t!("settings.developer.system_prompt"),
                Some(t!("settings.developer.prompt_hint").into_owned()),
                None,
                cx,
            ))
            .child(
                crate::settings::textarea_field(&self.developer_prompt, true, !valid, window, cx)
                    .h(rems(12.)),
            )
            .when(!valid, |card| {
                card.child(
                    caption(t!("settings.developer.prompt_placeholder_err"), cx)
                        .text_color(cx.global::<AppTheme>().colors.status.danger),
                )
            })
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(editor_status(count, dirty, cx))
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                action_button("developer-restore-default", true, cx)
                                    .ghost()
                                    .label(t!("settings.developer.restore_default"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.developer_prompt.update(cx, |input, cx| {
                                            input.set_value("", window, cx)
                                        });
                                        this.developer_loaded.clear();
                                        this.prefs.update(cx, |prefs, cx| {
                                            prefs.set_root(
                                                "agentSystemPrompt",
                                                Value::String(String::new()),
                                                cx,
                                            );
                                        });
                                        cx.notify();
                                    })),
                            )
                            .child(
                                action_button("developer-save-prompt", valid, cx)
                                    .primary()
                                    .label(t!("doc.action.save"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let text =
                                            this.developer_prompt.read(cx).value().to_string();
                                        this.developer_loaded = text.clone();
                                        this.prefs.update(cx, |prefs, cx| {
                                            prefs.set_root(
                                                "agentSystemPrompt",
                                                Value::String(text),
                                                cx,
                                            );
                                        });
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn run_update(
        &mut self,
        action: fn(&app::AppHandle) -> Result<app::TaskHandle<app::UpdateStatus>, app::AppError>,
        cx: &mut Context<Self>,
    ) {
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |_this, cx| {
            let outcome = match action(&handle) {
                Ok(task) => task.result().await,
                Err(error) => Err(error),
            };
            if let Err(error) = outcome {
                logging::warn!(error.code = %error.code(), "settings update action failed");
                cx.update(|cx| {
                    crate::state::ErrorCenter::report("settings.about", error, cx);
                });
            }
        })
        .detach();
    }

    fn render_about(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let handle = self.app_state.read(cx).handle().clone();
        let paths = handle.storage_paths();
        let status = self.app_state.read(cx).update_status().clone();
        let (summary, available, downloaded) = match &status {
            app::UpdateStatus::Unavailable { reason, .. } => (
                crate::i18n::localize_code(reason, &serde_json::Map::new()),
                false,
                false,
            ),
            app::UpdateStatus::PackageManager { .. } => {
                (t!("update.deb_managed").into_owned(), false, false)
            }
            app::UpdateStatus::Idle { .. } => (t!("update.idle").into_owned(), false, false),
            app::UpdateStatus::Checking { .. } => {
                (t!("update.checking").into_owned(), false, false)
            }
            app::UpdateStatus::UpToDate { version, .. } => (
                t!("update.up_to_date", version = version).into_owned(),
                false,
                false,
            ),
            app::UpdateStatus::Available { version, notes, .. } => (
                notes
                    .clone()
                    .unwrap_or_else(|| t!("update.available", version = version).into_owned()),
                true,
                false,
            ),
            app::UpdateStatus::Downloading {
                version,
                received,
                total,
                ..
            } => (
                t!(
                    "update.downloading",
                    version = version,
                    received = received,
                    total = total
                        .map(|total| total.to_string())
                        .unwrap_or_else(|| "?".to_owned())
                )
                .into_owned(),
                false,
                false,
            ),
            app::UpdateStatus::Downloaded { version, .. } => (
                t!("update.downloaded", version = version).into_owned(),
                false,
                true,
            ),
            app::UpdateStatus::Installing { version, .. } => (
                t!("update.installing", version = version).into_owned(),
                false,
                false,
            ),
            app::UpdateStatus::Failed { error, .. } => {
                (crate::i18n::localize_error(error).message, false, false)
            }
            _ => (String::new(), false, false),
        };
        let update_buttons = h_flex()
            .gap_2()
            .child(
                action_button("about-check-update", true, cx)
                    .outline()
                    .label(t!("update.check"))
                    .on_click(cx.listener(|this, _, _, cx| this.check_update(cx))),
            )
            .when(available, |row| {
                row.child(
                    action_button("about-download-update", true, cx)
                        .primary()
                        .label(t!("update.download"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.run_update(app::AppHandle::download_update, cx)
                        })),
                )
            })
            .when(downloaded, |row| {
                row.child(
                    action_button("about-install-update", true, cx)
                        .primary()
                        .label(t!("update.install"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.run_update(app::AppHandle::install_update, cx)
                        })),
                )
            });
        let data_path = paths.data().to_path_buf();
        let reveal = action_button("about-reveal", true, cx)
            .outline()
            .label(t!("settings.about.reveal"))
            .on_click(cx.listener(move |this, _, _, cx| {
                let handle = this.app_state.read(cx).handle().clone();
                let path = data_path.clone();
                cx.spawn(async move |_this, cx| {
                    if let Err(error) = handle.reveal_storage_path(path).await {
                        logging::warn!(reason = ?error, "settings reveal data directory failed");
                        cx.update(|cx| {
                            crate::state::ErrorCenter::report("settings.about", error, cx);
                        });
                    }
                })
                .detach();
            }));
        let github = crate::design::link_button("about-github", true, cx)
            .label(t!("settings.about.github"))
            .on_click(cx.listener(|this, _, _, cx| {
                let handle = this.app_state.read(cx).handle().clone();
                cx.spawn(async move |_this, cx| {
                    if let Err(error) = handle
                        .open_url("https://github.com/OpenflowAI/Openflow")
                        .await
                    {
                        logging::warn!(reason = ?error, "settings open repository failed");
                        cx.update(|cx| {
                            crate::state::ErrorCenter::report("settings.about", error, cx);
                        });
                    }
                })
                .detach();
            }));
        v_flex()
            .w_full()
            .gap_5()
            .child(
                h_flex()
                    .gap_4()
                    .items_center()
                    .child(crate::assets::logo_mark(64.0, window, cx))
                    .child(
                        v_flex()
                            .gap_1()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .child(
                                        typography(
                                            div(),
                                            TypographyRole::PageTitle,
                                            cx.global::<AppTheme>().style.default_size,
                                            cx,
                                        )
                                        .child("Openflow"),
                                    )
                                    .child(
                                        Tag::secondary()
                                            .child(t!("settings.about.desktop").into_owned()),
                                    ),
                            )
                            .child(caption(
                                t!(
                                    "settings.about.version",
                                    version = env!("CARGO_PKG_VERSION")
                                ),
                                cx,
                            ))
                            .child(caption(t!("settings.about.license"), cx)),
                    ),
            )
            .child(
                settings_card(cx).child(
                    card_rows()
                        .child(card_row(
                            setting_row(
                                t!("settings.about.updates"),
                                Some(summary),
                                update_buttons,
                                cx,
                            ),
                            false,
                            cx,
                        ))
                        .child(card_row(
                            h_flex()
                                .w_full()
                                .flex_wrap()
                                .items_center()
                                .justify_between()
                                .gap_3()
                                .px_3()
                                .py_2p5()
                                .child(
                                    typography(
                                        div(),
                                        TypographyRole::Control,
                                        cx.global::<AppTheme>().style.default_size,
                                        cx,
                                    )
                                    .child(t!("settings.about.github")),
                                )
                                .child(github),
                            false,
                            cx,
                        ))
                        .child(card_row(
                            setting_row(
                                t!("settings.about.data_dir"),
                                Some(paths.data().display().to_string()),
                                reveal,
                                cx,
                            ),
                            true,
                            cx,
                        )),
                ),
            )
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
            SettingsSection::Plugins => settings_card(cx)
                .items_start()
                .child(caption(t!("plugins.unavailable"), cx))
                .child(
                    action_button("settings-plugins-open", true, cx)
                        .outline()
                        .label(t!("plugins.title"))
                        .on_click(cx.listener(|_, _, _, cx| {
                            cx.emit(Navigate(Route::Plugins));
                        })),
                )
                .into_any_element(),
            SettingsSection::Logs => {
                show_header = false;
                self.logs.clone().into_any_element()
            }
        };
        div()
            .w_full()
            .min_w_0()
            .pt(px(48.))
            .px(px(48.))
            .pb(px(40.))
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .max_w(SETTINGS_COLUMN_MAX_WIDTH)
                    .gap_5()
                    .when(show_header, |page| {
                        page.child(page_header(t!(section.title()), None, cx))
                    })
                    .child(body),
            )
            .into_any_element()
    }
}

fn editor_status(count: usize, dirty: bool, cx: &App) -> impl IntoElement {
    let theme = cx.global::<AppTheme>();
    h_flex()
        .gap_2()
        .items_center()
        .child(caption(
            t!(
                "settings.personalization.character_count",
                count = count,
                max = MAX_PERSONALIZATION_CHARACTERS
            ),
            cx,
        ))
        .when(dirty, |this| {
            this.child(
                typography(div(), TypographyRole::Caption, theme.style.default_size, cx)
                    .text_color(theme.colors.status.warning)
                    .child(t!("settings.personalization.unsaved")),
            )
        })
}

impl gpui_kit::EventEmitter<Navigate> for SettingsShell {}
impl gpui_kit::EventEmitter<NavigateBack> for SettingsShell {}

impl Render for SettingsShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let section = self.current_section;
        let theme = cx.global::<AppTheme>();
        let back_label = t!("settings.back");
        let header = v_flex()
            .w_full()
            .gap_4()
            .child(brand_header(false, window, cx))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        action_button("settings-back", true, cx)
                            .ghost()
                            .compact()
                            .icon(Icon::new(IconName::ArrowLeft))
                            .label(back_label)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(NavigateBack))),
                    )
                    .child(
                        typography(
                            div(),
                            TypographyRole::Navigation,
                            theme.style.default_size,
                            cx,
                        )
                        .text_color(theme.colors.text.secondary)
                        .child(t!("settings.title")),
                    ),
            );
        let menu = v_flex()
            .w_full()
            .gap_1()
            .children(SettingsSection::ALL.into_iter().map(|item| {
                let selected = item == section;
                list_row(format!("settings-nav-{}", item.title()), true, selected, cx)
                    .min_h(px(30.))
                    .child(
                        typography(
                            div(),
                            TypographyRole::Navigation,
                            theme.style.default_size,
                            cx,
                        )
                        .child(t!(item.title())),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.select_section(item, cx);
                    }))
            }));
        h_flex()
            .items_stretch()
            .size_full()
            .child(
                v_flex()
                    .id("settings-sidebar")
                    .w(px(232.))
                    .h_full()
                    .flex_shrink_0()
                    .bg(theme.colors.surface.panel)
                    .border_r(theme.style.border.width)
                    .border_color(theme.colors.border.subtle)
                    .child(v_flex().w_full().gap_4().pt_4().px_4().child(header))
                    .child(
                        v_flex()
                            .id("settings-nav")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .px_2p5()
                            .py_4()
                            .gap_1()
                            .child(menu),
                    ),
            )
            .child(
                v_flex()
                    .id("settings-page")
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(self.render_page(window, cx)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{normalize_accent_hex, scale_from_slider, system_prompt_valid};

    fn hex(digits: &str) -> String {
        format!("#{digits}")
    }

    #[test]
    fn accent_hex_requires_a_leading_hash_and_six_digits() {
        assert_eq!(normalize_accent_hex(&hex("6366F1")), Some(hex("6366f1")));
        assert_eq!(
            normalize_accent_hex(&format!("  {}  ", hex("18a17c"))),
            Some(hex("18a17c"))
        );
        assert_eq!(normalize_accent_hex("6366f1"), None);
        assert_eq!(normalize_accent_hex(&hex("6366f")), None);
        assert_eq!(normalize_accent_hex(&hex("6366f1ff")), None);
        assert_eq!(normalize_accent_hex(&hex("gggggg")), None);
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
        assert!(system_prompt_valid(
            "{{tools}} {{guidelines}} {{environment}}"
        ));
        assert!(!system_prompt_valid("{{tools}} {{guidelines}}"));
    }
}
