use gpui_kit::base::Selectable;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::label::Label;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;

use crate::shell::root::{Navigate, Route, SettingsSection};
use crate::state::{AppState, UiPreferences};

pub struct SettingsShell {
    initial_section: SettingsSection,
    current_section: SettingsSection,
    app_state: Entity<AppState>,
    prefs: Entity<UiPreferences>,
}

impl SettingsShell {
    pub fn new(
        initial_section: SettingsSection,
        app_state: Entity<AppState>,
        prefs: Entity<UiPreferences>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Self {
        Self {
            initial_section,
            current_section: initial_section,
            app_state,
            prefs,
        }
    }

    pub fn select_section(&mut self, section: SettingsSection, cx: &mut Context<Self>) {
        self.current_section = section;
        self.initial_section = section;
        cx.notify();
    }

    pub fn set_initial(&mut self, section: SettingsSection) {
        if self.current_section != section {
            self.current_section = section;
        }
    }

    pub fn current_section(&self) -> SettingsSection {
        self.current_section
    }

    pub fn render_page(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let section = self.current_section;
        let mut pages = v_flex().gap_3().p_6();
        pages = pages.child(Label::new(t!(section.title())).text_2xl());
        pages = match section {
            SettingsSection::Appearance => pages
                .child(Label::new(t!("settings.appearance.mode")).text_sm())
                .child(Label::new(t!("settings.appearance.scale")).text_sm())
                .child(
                    Button::new("settings-scale-100")
                        .ghost()
                        .label("100%")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.prefs
                                .update(cx, |prefs, cx| prefs.set_font_scale(100, cx));
                        })),
                ),
            SettingsSection::General => pages
                .child(Label::new(t!("settings.general.language")).text_sm())
                .child(Label::new(t!("settings.general.notifications")).text_sm()),
            SettingsSection::Personalization => pages
                .child(Label::new(t!("settings.personalization.agents_title")).text_sm())
                .child(Label::new(t!("settings.personalization.memory_enabled")).text_sm()),
            SettingsSection::Developer => pages
                .child(Label::new(t!("settings.developer.gate_title")).text_sm())
                .child(Label::new(t!("settings.developer.prompt_placeholder_err")).text_sm()),
            SettingsSection::About => pages
                .child(Label::new(env!("CARGO_PKG_VERSION")).text_sm())
                .child(Label::new(t!("settings.about.github")).text_sm()),
            SettingsSection::TextModels => {
                pages.child(Label::new(t!("models.text.add_provider")).text_sm())
            }
            SettingsSection::MediaModels => {
                pages.child(Label::new(t!("models.media.configure")).text_sm())
            }
            SettingsSection::Connectors => {
                pages.child(Label::new(t!("connectors.mcp.title")).text_sm())
            }
            SettingsSection::Plugins => {
                pages.child(Label::new(t!("plugins.unavailable")).text_sm())
            }
            SettingsSection::Logs => {
                pages.child(Label::new(t!("logs.unavailable.title")).text_sm())
            }
        };
        let _ = (&self.app_state, &self.initial_section);
        pages.into_any_element()
    }
}

impl gpui_kit::EventEmitter<Navigate> for SettingsShell {}

impl Render for SettingsShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let section = self.current_section;
        let mut nav = v_flex().w(px(220.0)).p_3().gap_1();
        nav = nav.child(
            Button::new("settings-back")
                .ghost()
                .label(t!("settings.back"))
                .on_click(cx.listener(|_, _, _, cx| {
                    cx.emit(Navigate(Route::Home));
                })),
        );
        for item in [
            SettingsSection::General,
            SettingsSection::TextModels,
            SettingsSection::MediaModels,
            SettingsSection::Appearance,
            SettingsSection::Personalization,
            SettingsSection::Connectors,
            SettingsSection::Plugins,
            SettingsSection::Developer,
            SettingsSection::Logs,
            SettingsSection::About,
        ] {
            nav = nav.child(
                Button::new(format!("settings-section-{}", item.title()))
                    .ghost()
                    .w_full()
                    .label(t!(item.title()))
                    .when(item == section, |button| button.selected(true))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.select_section(item, cx);
                    })),
            );
        }
        h_flex().items_stretch().size_full().child(nav).child(
            v_flex()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .child(self.render_page(window, cx)),
        )
    }
}
