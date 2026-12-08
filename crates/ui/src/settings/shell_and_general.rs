use gpui_kit::assets::IconName;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::label::Label;
use gpui_kit::component::sidebar::{Sidebar, SidebarMenu, SidebarMenuItem};
use gpui_kit::component::{Icon, Selectable, Sizable, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;

use crate::i18n::LocalePreference;
use crate::shell::root::{
    Navigate, NavigateBack, Route, SettingsSection, brand_header, control_size,
};
use crate::state::{AppState, UiPreferences};

pub struct SettingsShell {
    initial_section: SettingsSection,
    current_section: SettingsSection,
    app_state: Entity<AppState>,
    prefs: Entity<UiPreferences>,
    personalization: Entity<InputState>,
    memory: Entity<InputState>,
    developer_prompt: Entity<InputState>,
    text_models: Entity<crate::settings::models::TextModelsPage>,
    media_models: Entity<crate::settings::models::MediaModelsPage>,
    connectors: Entity<crate::settings::connectors::ConnectorsPage>,
    logs: Entity<crate::settings::logs::LogsDiagnosticsPage>,
    personalization_revision: Option<app::PersonalizationRevision>,
    memory_revision: Option<app::PersonalizationRevision>,
    loaded_section: Option<SettingsSection>,
    error: Option<app::AppError>,
}

fn set_input_text(input: &Entity<InputState>, text: String, cx: &mut Context<SettingsShell>) {
    let Some(window) = cx.active_window() else {
        return;
    };
    let input = input.clone();
    if let Err(error) = window.update(cx, |_, window, cx| {
        input.update(cx, |input, cx| input.set_value(text, window, cx));
    }) {
        logging::warn!(reason = ?error, "settings input window unavailable");
    }
}

impl SettingsShell {
    pub fn new(
        initial_section: SettingsSection,
        app_state: Entity<AppState>,
        prefs: Entity<UiPreferences>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let personalization = cx.new(|cx| InputState::new(window, cx));
        let memory = cx.new(|cx| InputState::new(window, cx));
        let developer_prompt = cx.new(|cx| InputState::new(window, cx));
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
            initial_section,
            current_section: initial_section,
            app_state,
            prefs,
            personalization,
            memory,
            developer_prompt,
            text_models,
            media_models,
            connectors,
            logs,
            personalization_revision: None,
            memory_revision: None,
            loaded_section: None,
            error: None,
        };
        shell.load_section(cx);
        shell
    }

    pub fn select_section(&mut self, section: SettingsSection, cx: &mut Context<Self>) {
        self.current_section = section;
        self.initial_section = section;
        self.load_section(cx);
        cx.notify();
    }

    pub fn set_initial(&mut self, section: SettingsSection) {
        self.current_section = section;
    }

    pub fn current_section(&self) -> SettingsSection {
        self.current_section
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
                    let memory_doc = handle
                        .personalization_document(app::PersonalizationDocument::Memory)
                        .await;
                    if let Some(this) = this.upgrade() {
                        this.update(cx, |view, cx| {
                            if let Ok(agents) = agents {
                                view.personalization_revision = Some(agents.revision().clone());
                                set_input_text(&personalization, agents.content().to_owned(), cx);
                            }
                            if let Ok(memory_doc) = memory_doc {
                                view.memory_revision = Some(memory_doc.revision().clone());
                                set_input_text(&memory, memory_doc.content().to_owned(), cx);
                            }
                            cx.notify();
                        });
                    }
                })
                .detach();
            }
            SettingsSection::Developer => {
                let handle = self.app_state.read(cx).handle().clone();
                let prompt = self.developer_prompt.clone();
                cx.spawn(async move |this, cx| {
                    if let Ok(settings) = handle.settings().await {
                        let value = settings
                            .value("settings")
                            .and_then(|settings| settings.get("agentSystemPrompt"))
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or_default()
                            .to_owned();
                        if let Some(this) = this.upgrade() {
                            this.update(cx, |view, cx| {
                                set_input_text(&prompt, value, cx);
                                view.loaded_section = Some(SettingsSection::Developer);
                                cx.notify();
                            });
                        }
                    }
                })
                .detach();
            }
            _ => {}
        }
    }

    fn save_personalization(&mut self, cx: &mut Context<Self>) {
        let Some(revision) = self.personalization_revision.clone() else {
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        let text = self.personalization.read(cx).value().to_string();
        cx.spawn(async move |this, cx| {
            match handle
                .save_personalization_document(
                    app::PersonalizationDocument::Agents,
                    &revision,
                    text,
                )
                .await
            {
                Ok(snapshot) => {
                    if let Some(this) = this.upgrade() {
                        this.update(cx, |view, cx| {
                            view.personalization_revision = Some(snapshot.revision().clone());
                            cx.notify();
                        });
                    }
                }
                Err(error) => {
                    if let Some(this) = this.upgrade() {
                        this.update(cx, |view, cx| {
                            view.error = Some(error);
                            cx.notify();
                        });
                    }
                }
            }
        })
        .detach();
    }

    fn check_update(&mut self, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            let outcome = match handle.check_update() {
                Ok(task) => task.result().await,
                Err(error) => Err(error),
            };
            if let Some(this) = this.upgrade() {
                this.update(cx, |view, cx| {
                    if let Err(error) = outcome {
                        view.error = Some(error);
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn render_appearance(&self, cx: &mut Context<Self>) -> AnyElement {
        let preference = self.prefs.read(cx).theme_preference().clone();
        let scale = self.prefs.read(cx).font_scale();
        let mut modes = h_flex().gap_2();
        for (mode, key) in [
            (theme::AppearanceMode::System, "settings.appearance.system"),
            (theme::AppearanceMode::Light, "settings.appearance.light"),
            (theme::AppearanceMode::Dark, "settings.appearance.dark"),
        ] {
            modes = modes.child(
                Button::new(format!("appearance-{key}"))
                    .ghost()
                    .label(t!(key))
                    .when(preference.appearance == mode, |button| {
                        button.selected(true)
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let mut preference = this.prefs.read(cx).theme_preference().clone();
                        preference.appearance = mode;
                        this.prefs.update(cx, |prefs, cx| {
                            prefs.set_theme_preference(preference, cx);
                        });
                    })),
            );
        }
        let mut styles = h_flex().gap_2();
        for (style, key) in [
            (
                theme::StyleTheme::Precision,
                "settings.appearance.precision",
            ),
            (theme::StyleTheme::Tactile, "settings.appearance.tactile"),
        ] {
            styles = styles.child(
                Button::new(format!("appearance-style-{key}"))
                    .ghost()
                    .label(t!(key))
                    .when(preference.style == style, |button| button.selected(true))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.prefs.update(cx, |prefs, cx| {
                            prefs.set_theme_style(style, cx);
                        });
                    })),
            );
        }
        let mut palettes = h_flex().gap_2();
        for palette in ["graphite", "paper", "tide"] {
            palettes = palettes.child(
                Button::new(format!("appearance-palette-{palette}"))
                    .ghost()
                    .label(palette)
                    .when(preference.palette.0 == palette, |button| {
                        button.selected(true)
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.prefs.update(cx, |prefs, cx| {
                            prefs.set_theme_palette(palette, cx);
                        });
                    })),
            );
        }
        let mut scales = h_flex().gap_1();
        for value in (85..=125).step_by(5) {
            scales = scales.child(
                Button::new(format!("appearance-scale-{value}"))
                    .ghost()
                    .label(format!("{value}%"))
                    .when(scale == value, |button| button.selected(true))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.prefs
                            .update(cx, |prefs, cx| prefs.set_font_scale(value, cx));
                    })),
            );
        }
        v_flex()
            .gap_3()
            .child(Label::new(t!("settings.appearance.mode").into_owned()).text_sm())
            .child(modes)
            .child(Label::new(t!("settings.appearance.style").into_owned()).text_sm())
            .child(styles)
            .child(Label::new(t!("settings.appearance.palette").into_owned()).text_sm())
            .child(palettes)
            .child(Label::new(t!("settings.appearance.scale").into_owned()).text_sm())
            .child(scales)
            .child(
                Button::new("appearance-reset")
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
                    })),
            )
            .child(
                Checkbox::new("appearance-startup")
                    .label(t!("settings.appearance.startup_anim").into_owned())
                    .checked(self.prefs.read(cx).startup_animation())
                    .on_click(cx.listener(|this, checked, _, cx| {
                        this.prefs.update(cx, |prefs, cx| {
                            prefs.set_startup_animation(*checked, cx);
                        });
                    })),
            )
            .into_any_element()
    }

    fn render_general(&self, cx: &mut Context<Self>) -> AnyElement {
        v_flex()
            .gap_3()
            .child(Label::new(t!("settings.general.language").into_owned()).text_sm())
            .child(
                h_flex().gap_2().children(
                    [
                        (LocalePreference::System, "system"),
                        (LocalePreference::En, "en"),
                        (LocalePreference::ZhCn, "zh-CN"),
                    ]
                    .into_iter()
                    .map(|(locale, label)| {
                        Button::new(format!("general-language-{label}"))
                            .ghost()
                            .label(label)
                            .when(self.prefs.read(cx).locale() == locale, |button| {
                                button.selected(true)
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.prefs
                                    .update(cx, |prefs, cx| prefs.set_locale(locale, cx));
                            }))
                    }),
                ),
            )
            .child(
                Checkbox::new("general-notifications")
                    .label(t!("settings.general.notifications").into_owned())
                    .checked(self.prefs.read(cx).notifications_enabled())
                    .on_click(cx.listener(|this, checked, _, cx| {
                        this.prefs.update(cx, |prefs, cx| {
                            prefs.set_notifications_enabled(*checked, cx);
                        });
                    })),
            )
            .child(
                Checkbox::new("general-assets-expanded")
                    .label(t!("settings.general.asset_folders").into_owned())
                    .checked(self.prefs.read(cx).asset_folders_expanded())
                    .on_click(cx.listener(|this, checked, _, cx| {
                        this.prefs.update(cx, |prefs, cx| {
                            prefs.set_asset_folders_expanded(*checked, cx);
                        });
                    })),
            )
            .child(
                Checkbox::new("general-edge-animation")
                    .label(t!("settings.general.edge_animation").into_owned())
                    .checked(self.prefs.read(cx).edge_animation_enabled())
                    .on_click(cx.listener(|this, checked, _, cx| {
                        this.prefs.update(cx, |prefs, cx| {
                            prefs.set_edge_animation_enabled(*checked, cx);
                        });
                    })),
            )
            .child(Label::new(t!("settings.general.edge_color").into_owned()).text_sm())
            .child(
                h_flex().gap_2().children(
                    [
                        ("none", "settings.general.edge_none"),
                        ("theme", "settings.general.edge_theme"),
                        ("custom", "settings.general.edge_custom"),
                    ]
                    .into_iter()
                    .map(|(mode, key)| {
                        Button::new(format!("general-edge-{mode}"))
                            .ghost()
                            .label(t!(key))
                            .when(self.prefs.read(cx).edge_color_mode() == mode, |button| {
                                button.selected(true)
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.prefs.update(cx, |prefs, cx| {
                                    prefs.set_edge_color_mode(mode, cx);
                                });
                            }))
                    }),
                ),
            )
            .into_any_element()
    }

    fn render_personalization(&self, cx: &mut Context<Self>) -> AnyElement {
        v_flex()
            .gap_3()
            .child(Label::new(t!("settings.personalization.agents_title")).text_sm())
            .child(Input::new(&self.personalization))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("personalization-save")
                            .primary()
                            .label(t!("doc.action.save"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.save_personalization(cx);
                            })),
                    )
                    .child(
                        Button::new("personalization-reload")
                            .ghost()
                            .label(t!("shell.action.reload"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.loaded_section = None;
                                this.load_section(cx);
                                cx.notify();
                            })),
                    ),
            )
            .child(Label::new(t!("settings.personalization.memory_enabled")).text_sm())
            .child(Input::new(&self.memory))
            .child(
                Button::new("personalization-delete-memory")
                    .danger()
                    .label(t!("settings.personalization.delete_memory_title"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        let handle = this.app_state.read(cx).handle().clone();
                        window.open_alert_dialog(cx, move |alert, _, _| {
                            let handle = handle.clone();
                            alert
                                .title(t!("settings.personalization.delete_memory_title"))
                                .description(t!("settings.personalization.delete_memory_body"))
                                .confirm()
                                .ok_text(t!("local_models.delete.confirm"))
                                .on_ok(move |_, _, cx| {
                                    let handle = handle.clone();
                                    cx.spawn(async move |cx| {
                                        match handle.delete_local_memory().await {
                                            Ok(()) => logging::info!(
                                                action = "personalization.delete_memory",
                                                "local memory deleted"
                                            ),
                                            Err(error) => logging::warn!(
                                                reason = ?error,
                                                "local memory deletion failed"
                                            ),
                                        }
                                        cx.update(|cx| cx.refresh_windows());
                                    })
                                    .detach();
                                    true
                                })
                        });
                    })),
            )
            .into_any_element()
    }

    fn render_developer(&self, cx: &mut Context<Self>) -> AnyElement {
        v_flex()
            .gap_3()
            .child(Label::new(t!("settings.developer.gate_title")).text_sm())
            .when(!self.prefs.read(cx).developer_unlocked(), |view| {
                view.child(
                    Button::new("developer-unlock")
                        .primary()
                        .label(t!("settings.developer.gate_confirm"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.prefs.update(cx, |prefs, cx| {
                                prefs.set_developer_unlocked(true, cx);
                            });
                        })),
                )
            })
            .when(self.prefs.read(cx).developer_unlocked(), |view| {
                view.child(Label::new(t!("settings.developer.system_prompt")).text_sm())
                    .child(Input::new(&self.developer_prompt))
                    .child(
                        Button::new("developer-save-prompt")
                            .primary()
                            .label(t!("doc.action.save"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let text = this.developer_prompt.read(cx).value().to_string();
                                this.prefs.update(cx, |prefs, cx| {
                                    prefs.set_root(
                                        "agentSystemPrompt",
                                        serde_json::Value::String(text),
                                        cx,
                                    );
                                });
                            })),
                    )
            })
            .into_any_element()
    }

    fn run_update(
        &mut self,
        action: fn(&app::AppHandle) -> Result<app::TaskHandle<app::UpdateStatus>, app::AppError>,
        cx: &mut Context<Self>,
    ) {
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            let outcome = match action(&handle) {
                Ok(task) => task.result().await,
                Err(error) => Err(error),
            };
            if let Some(this) = this.upgrade() {
                this.update(cx, |view, cx| {
                    if let Err(error) = outcome {
                        view.error = Some(error);
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn render_about(&self, cx: &mut Context<Self>) -> AnyElement {
        let paths = self.app_state.read(cx).handle().storage_paths();
        let status = self.app_state.read(cx).update_status().clone();
        let (summary, available, downloaded) = match &status {
            app::UpdateStatus::Unavailable { reason, .. } => (reason.clone(), false, false),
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
        v_flex()
            .gap_3()
            .child(Label::new("Openflow").text_2xl())
            .child(Label::new(env!("CARGO_PKG_VERSION")).text_sm())
            .child(Label::new(summary).text_xs())
            .child(
                Label::new(
                    t!("settings.about.data_dir", path = paths.data().display()).into_owned(),
                )
                .text_xs(),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("about-check-update")
                            .ghost()
                            .label(t!("update.check"))
                            .on_click(cx.listener(|this, _, _, cx| this.check_update(cx))),
                    )
                    .when(available, |row| {
                        row.child(
                            Button::new("about-download-update")
                                .primary()
                                .label(t!("update.download"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.run_update(app::AppHandle::download_update, cx)
                                })),
                        )
                    })
                    .when(downloaded, |row| {
                        row.child(
                            Button::new("about-install-update")
                                .primary()
                                .label(t!("update.install"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.run_update(app::AppHandle::install_update, cx)
                                })),
                        )
                    }),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("about-reveal")
                            .ghost()
                            .label(t!("settings.about.reveal"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let handle = this.app_state.read(cx).handle().clone();
                                let path = handle.storage_paths().data().to_path_buf();
                                cx.spawn(async move |_this, _cx| {
                                    if let Err(error) = handle.reveal_storage_path(path).await {
                                        logging::warn!(reason = ?error, "reveal data directory failed");
                                    }
                                })
                                .detach();
                            })),
                    )
                    .child(
                        Button::new("about-github")
                            .ghost()
                            .label(t!("settings.about.github"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let handle = this.app_state.read(cx).handle().clone();
                                cx.spawn(async move |_this, _cx| {
                                    if let Err(error) = handle
                                        .open_url("https://github.com/OpenflowAI/Openflow")
                                        .await
                                    {
                                        logging::warn!(reason = ?error, "open repository failed");
                                    }
                                })
                                .detach();
                            })),
                    ),
            )
            .into_any_element()
    }

    pub fn render_page(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let section = self.current_section;
        let body = match section {
            SettingsSection::Appearance => self.render_appearance(cx),
            SettingsSection::General => self.render_general(cx),
            SettingsSection::Personalization => self.render_personalization(cx),
            SettingsSection::Developer => self.render_developer(cx),
            SettingsSection::About => self.render_about(cx),
            SettingsSection::TextModels => self.text_models.clone().into_any_element(),
            SettingsSection::MediaModels => self.media_models.clone().into_any_element(),
            SettingsSection::Connectors => self.connectors.clone().into_any_element(),
            SettingsSection::Plugins => v_flex()
                .gap_2()
                .child(Label::new(t!("settings.section.plugins")).text_2xl())
                .child(Label::new(t!("plugins.unavailable")).text_sm())
                .child(
                    Button::new("settings-plugins-open")
                        .ghost()
                        .label(t!("plugins.title"))
                        .on_click(cx.listener(|_, _, _, cx| {
                            cx.emit(Navigate(Route::Plugins));
                        })),
                )
                .into_any_element(),
            SettingsSection::Logs => self.logs.clone().into_any_element(),
        };
        v_flex()
            .gap_3()
            .p_6()
            .child(Label::new(t!(section.title())).text_2xl())
            .child(body)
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

impl gpui_kit::EventEmitter<Navigate> for SettingsShell {}
impl gpui_kit::EventEmitter<NavigateBack> for SettingsShell {}

impl Render for SettingsShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let section = self.current_section;
        let back_label = t!("settings.back");
        let header = v_flex()
            .w_full()
            .gap_2()
            .child(brand_header(false, window, cx))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(
                        Button::new("settings-back")
                            .ghost()
                            .with_size(control_size(cx))
                            .icon(Icon::new(IconName::ArrowLeft))
                            .label(back_label)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(NavigateBack))),
                    )
                    .child(
                        Label::new(t!("settings.title"))
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD),
                    ),
            );
        let menu = SidebarMenu::new().children(SettingsSection::ALL.into_iter().map(|item| {
            SidebarMenuItem::new(t!(item.title()).into_owned())
                .icon(Icon::new(item.icon()))
                .active(item == section)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.select_section(item, cx);
                }))
        }));
        h_flex()
            .items_stretch()
            .size_full()
            .child(
                Sidebar::new("settings-sidebar")
                    .w(px(240.0))
                    .collapsible(false)
                    .header(header)
                    .child(menu),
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
