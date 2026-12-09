use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::label::Label;
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::{Icon, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;

use crate::assets::logo_mark;
use crate::home::new_project::{pick_and_open_project, show_new_project_dialog};
use crate::i18n::LocalePreference;
use crate::shell::root::{Navigate, Route, SettingsSection, control_size};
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
    primary_button_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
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
            primary_button_bounds: Rc::new(Cell::new(None)),
            _subscriptions: vec![subscription],
        };
        view.load_text_models(cx);
        view
    }

    pub(crate) fn snapshot_primary_button_center(&self) -> Option<Point<Pixels>> {
        let bounds = self.primary_button_bounds.get()?;
        Some(point(
            bounds.origin.x + bounds.size.width / 2.0,
            bounds.origin.y + bounds.size.height / 2.0,
        ))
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
        Button::new("welcome-language")
            .ghost()
            .with_size(control_size(cx))
            .icon(Icon::new(IconName::Languages))
            .label(locale_label(current))
            .accessibility_label(label.clone())
            .tooltip(label)
            .dropdown_menu(move |menu, _, _| {
                LOCALES.into_iter().fold(menu, |menu, locale| {
                    let prefs = prefs.clone();
                    let view = view.clone();
                    menu.item(
                        PopupMenuItem::new(locale_label(locale))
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .id("welcome-page")
            .size_full()
            .overflow_y_scroll()
            .p_6()
            .child(
                h_flex()
                    .w_full()
                    .justify_end()
                    .child(self.language_menu(cx)),
            )
            .child(
                v_flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .gap_4()
                    .child(logo_mark(64.0, window, cx))
                    .child(Label::new(t!("projects.welcome.title")).text_2xl())
                    .child(
                        Label::new(t!("projects.welcome.body"))
                            .text_sm()
                            .text_color(cx.theme().muted_foreground),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                Button::new("welcome-open")
                                    .outline()
                                    .with_size(control_size(cx))
                                    .icon(Icon::new(IconName::FolderOpen))
                                    .label(t!("projects.action.open"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        pick_and_open_project(&this.app_state, cx);
                                    })),
                            )
                            .child(
                                div()
                                    .on_children_prepainted({
                                        let bounds = self.primary_button_bounds.clone();
                                        move |children, _, _| {
                                            bounds.set(children.first().copied());
                                        }
                                    })
                                    .child(
                                        Button::new("welcome-new")
                                            .primary()
                                            .with_size(control_size(cx))
                                            .icon(Icon::new(IconName::Plus))
                                            .label(t!("projects.action.new"))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.new_project(window, cx);
                                            })),
                                    ),
                            ),
                    )
                    .when(!self.has_text_model, |column| {
                        column.child(
                            Button::new("welcome-configure-model")
                                .ghost()
                                .with_size(control_size(cx))
                                .icon(Icon::new(IconName::Bot))
                                .label(t!("projects.welcome.configure_model"))
                                .on_click(cx.listener(|_, _, _, cx| {
                                    cx.emit(Navigate(Route::Settings(SettingsSection::TextModels)));
                                })),
                        )
                    }),
            )
    }
}
