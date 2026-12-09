use gpui_kit::assets::IconName;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::Icon;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::label::Label;
use gpui_kit::component::menu::DropdownMenu;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use crate::design::{action_button, link_button, menu_item, typography};
use crate::home::new_project::{pick_and_open_project, show_new_project_dialog};
use crate::i18n::LocalePreference;
use crate::shell::root::{Navigate, Route, SettingsSection};
use crate::state::{AppState, AppStateEvent, UiPreferences};

const LOCALES: [LocalePreference; 3] = [
    LocalePreference::System,
    LocalePreference::En,
    LocalePreference::ZhCn,
];

fn locale_label(locale: LocalePreference) -> SharedString {
    match locale {
        LocalePreference::System => t!("projects.language.system").into(),
        LocalePreference::En => t!("projects.language.en").into(),
        LocalePreference::ZhCn => t!("projects.language.zh_cn").into(),
    }
}

pub struct WelcomeView {
    app_state: Entity<AppState>,
    prefs: Entity<UiPreferences>,
    has_text_model: bool,
    new_project_dialog: Option<Subscription>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<Navigate> for WelcomeView {}

impl WelcomeView {
    pub fn new(
        app_state: Entity<AppState>,
        prefs: Entity<UiPreferences>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let subscription = cx.subscribe(
            &app_state,
            |this, _, event: &AppStateEvent, cx| match event {
                AppStateEvent::SettingsChanged => this.load_text_models(cx),
                AppStateEvent::SnapshotReplaced
                | AppStateEvent::ProjectChanged
                | AppStateEvent::ProjectsListChanged
                | AppStateEvent::CanvasChanged { .. }
                | AppStateEvent::CanvasSaveStateChanged { .. }
                | AppStateEvent::DocumentChanged
                | AppStateEvent::NodeRunBatchUpdated { .. }
                | AppStateEvent::TasksUpdated
                | AppStateEvent::PendingInteractionsUpdated
                | AppStateEvent::ExternalChange { .. }
                | AppStateEvent::CapabilitiesChanged
                | AppStateEvent::LocalModelsChanged
                | AppStateEvent::UpdateChanged => {}
            },
        );
        let mut view = Self {
            app_state,
            prefs,
            has_text_model: true,
            new_project_dialog: None,
            _subscriptions: vec![subscription],
        };
        view.load_text_models(cx);
        view
    }

    fn load_text_models(&mut self, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            let has_text_model = match handle.text_provider_settings().await {
                Ok(settings) => settings
                    .providers()
                    .iter()
                    .any(|provider| !provider.config().models.is_empty()),
                Err(error) => {
                    logging::warn!(error.code = %error.code(), "text provider settings unavailable");
                    false
                }
            };
            if let Some(this) = this.upgrade() {
                this.update(cx, |view, cx| {
                    view.has_text_model = has_text_model;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn new_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dialog = show_new_project_dialog(None, self.app_state.clone(), window, cx);
        self.new_project_dialog = Some(cx.subscribe(&dialog, |_, _, event: &Navigate, cx| {
            cx.emit(event.clone());
        }));
    }

    fn language_menu(&self, cx: &Context<Self>) -> impl IntoElement {
        let current = self.prefs.read(cx).locale();
        let prefs = self.prefs.clone();
        let view = cx.weak_entity();
        let label = t!("projects.welcome.language");
        let size = cx.global::<AppTheme>().style.default_size;
        action_button("welcome-language", true, cx)
            .ghost()
            .icon(Icon::new(IconName::Languages))
            .child(typography(
                Label::new(locale_label(current)),
                TypographyRole::Control,
                size,
                cx,
            ))
            .accessibility_label(label.clone())
            .tooltip(label)
            .dropdown_menu(move |menu, _, cx| {
                LOCALES.into_iter().fold(menu, |menu, locale| {
                    let prefs = prefs.clone();
                    let view = view.clone();
                    menu.item(
                        menu_item(locale_label(locale), true, cx)
                            .checked(locale == current)
                            .on_click(move |_, _, cx| {
                                prefs.update(cx, |prefs, cx| prefs.set_locale(locale, cx));
                                if let Some(view) = view.upgrade() {
                                    view.update(cx, |_, cx| cx.notify());
                                }
                            }),
                    )
                })
            })
    }
}

impl Render for WelcomeView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let colors = &theme.colors;
        let style = &theme.style;
        let size = style.default_size;
        v_flex()
            .id("welcome-page")
            .size_full()
            .overflow_y_scroll()
            .child(
                h_flex()
                    .w_full()
                    .justify_end()
                    .pt(px(16.))
                    .px(px(16.))
                    .child(self.language_menu(cx)),
            )
            .child(
                v_flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .p(px(48.))
                    .child(
                        v_flex()
                            .w(px(460.))
                            .p(px(24.))
                            .gap(px(12.))
                            .bg(colors.surface.panel)
                            .border(style.border.width)
                            .border_color(colors.border.default)
                            .rounded(style.radius.lg)
                            .child(typography(
                                Label::new(t!("projects.welcome.title")),
                                TypographyRole::PageTitle,
                                size,
                                cx,
                            ))
                            .child(
                                typography(
                                    Label::new(t!("projects.welcome.body")),
                                    TypographyRole::Caption,
                                    size,
                                    cx,
                                )
                                .text_color(colors.text.muted),
                            )
                            .child(
                                h_flex()
                                    .gap_2()
                                    .pt_1()
                                    .child(
                                        action_button("welcome-new", true, cx)
                                            .primary()
                                            .icon(Icon::new(IconName::Plus))
                                            .label(t!("projects.action.new"))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.new_project(window, cx);
                                            })),
                                    )
                                    .child(
                                        action_button("welcome-open", true, cx)
                                            .outline()
                                            .icon(Icon::new(IconName::FolderOpen))
                                            .label(t!("projects.action.open"))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                pick_and_open_project(&this.app_state, cx);
                                            })),
                                    ),
                            )
                            .when(!self.has_text_model, |card| {
                                card.child(
                                    h_flex().child(
                                        link_button("welcome-configure-model", true, cx)
                                            .icon(Icon::new(IconName::Bot))
                                            .label(t!("projects.welcome.configure_model"))
                                            .on_click(cx.listener(|_, _, _, cx| {
                                                cx.emit(Navigate(Route::Settings(
                                                    SettingsSection::TextModels,
                                                )));
                                            })),
                                    ),
                                )
                            }),
                    ),
            )
    }
}
