use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::Icon;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants};
use gpui_kit::component::menu::{DropdownMenu, PopupMenu};
use gpui_kit::component::{Sizable as _, Size};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, LayoutTokens, ResolvedMode, StyleTokens, TypographyRole};

use crate::assets::{EmptyArtScene, empty_art_path, logo_mark, welcome_art_path};
use crate::design::brand::card_media_radius;
use crate::design::generative_art::art_fallback;
use crate::design::icons::{Concept, concept};
use crate::design::{
    AppMenu, AppMenuItem, ArtTone, HeroHeader, HeroHeaderVariant, InlineAlert, ScrollRegion,
    StatusTone, action_button, typography,
};
use crate::format::integer;
use crate::home::new_project::{
    OpenProjectCallback, open_project_with_prompts, pick_and_open_project, show_new_project_dialog,
};
use crate::i18n::LocalePreference;
use crate::layout::{HeightClass, WindowClass};
use crate::motion::MotionSpring;
use crate::shell::root::{Navigate, Route, SettingsSection};
use crate::state::{AppState, AppStateEvent, UiPreferences};

const LOCALES: [LocalePreference; 3] = [
    LocalePreference::System,
    LocalePreference::En,
    LocalePreference::ZhCn,
];

const STEP_COUNT: usize = 3;
const WELCOME_BANNER_HEIGHT_FRACTION: f32 = 0.22;
const WELCOME_BANNER_ASPECT: f32 = 16.0 / 9.0;
const WELCOME_ART_ASPECT: f32 = 4.0 / 3.0;
const WELCOME_ART_WIDTH_FRACTION: f32 = 0.5;
const WELCOME_FADE_FRACTION: f32 = 0.12;
const WELCOME_ART_CARD_ID: &str = "welcome-art-card";
const WELCOME_ART_SEED: u64 = 0x0f10_2026;
const AGENT_BANNER_ART_SEED: u64 = 0x0f10_2027;
const PROJECT_BANNER_ART_SEED: u64 = 0x0f10_2028;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WelcomeStep {
    Welcome,
    Model,
    Project,
}

impl WelcomeStep {
    fn index(self) -> usize {
        match self {
            Self::Welcome => 1,
            Self::Model => 2,
            Self::Project => 3,
        }
    }

    fn fraction(self) -> f32 {
        self.index() as f32 / STEP_COUNT as f32
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WelcomeAction {
    New,
    Open,
    Resume,
}

impl WelcomeAction {
    fn id(self) -> &'static str {
        match self {
            Self::New => "welcome-new",
            Self::Open => "welcome-open",
            Self::Resume => "welcome-resume",
        }
    }

    fn variant(self) -> ButtonVariant {
        match self {
            Self::New => ButtonVariant::Primary,
            Self::Open => ButtonVariant::Secondary,
            Self::Resume => ButtonVariant::Ghost,
        }
    }

    fn outline(self) -> bool {
        matches!(self, Self::Open)
    }
}

fn welcome_actions(has_recent_project: bool) -> Vec<WelcomeAction> {
    let mut actions = vec![WelcomeAction::New, WelcomeAction::Open];
    if has_recent_project {
        actions.push(WelcomeAction::Resume);
    }
    actions
}

fn welcome_action_size(style: &StyleTokens) -> Size {
    style.default_size
}

fn welcome_action_button(action: WelcomeAction, cx: &App) -> Button {
    let size = welcome_action_size(&cx.global::<AppTheme>().style);
    let button = action_button(action.id(), true, cx)
        .with_size(size)
        .with_variant(action.variant());
    if action.outline() {
        button.outline()
    } else {
        button
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ModelQuery {
    Pending,
    Available(bool),
    Failed,
}

fn skip_target(step: WelcomeStep) -> Option<WelcomeStep> {
    match step {
        WelcomeStep::Welcome => Some(WelcomeStep::Model),
        WelcomeStep::Model => Some(WelcomeStep::Project),
        WelcomeStep::Project => None,
    }
}

fn back_target(step: WelcomeStep) -> Option<WelcomeStep> {
    match step {
        WelcomeStep::Welcome => None,
        WelcomeStep::Model => Some(WelcomeStep::Welcome),
        WelcomeStep::Project => Some(WelcomeStep::Model),
    }
}

fn advances_to_project(query: &ModelQuery) -> bool {
    matches!(query, ModelQuery::Available(true))
}

fn page_inset(window_class: WindowClass, layout: LayoutTokens) -> Pixels {
    match window_class {
        WindowClass::Compact => layout.page_padding_x_compact,
        WindowClass::Regular | WindowClass::Wide | WindowClass::Ultra => layout.page_padding_x,
    }
}

fn page_padding_top(height_class: HeightClass, layout: LayoutTokens) -> Pixels {
    match height_class {
        HeightClass::Short => layout.page_padding_top_compact,
        HeightClass::Regular => layout.page_padding_top,
    }
}

fn welcome_toolbar_height(style: &StyleTokens) -> Pixels {
    style.size_metrics(style.default_size).button_height + style.space.panel_padding * 2.
}

fn welcome_footer_height(style: &StyleTokens) -> Pixels {
    style.size_metrics(style.default_size).button_height + style.layout.page_padding_bottom
}

fn welcome_body_min_height(
    viewport_height: Pixels,
    toolbar_height: Pixels,
    footer_height: Pixels,
) -> Pixels {
    (viewport_height - toolbar_height - footer_height).max(px(0.))
}

fn art_visible(window_class: WindowClass) -> bool {
    match window_class {
        WindowClass::Compact => false,
        WindowClass::Regular | WindowClass::Wide | WindowClass::Ultra => true,
    }
}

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
    step: WelcomeStep,
    focus: FocusHandle,
    language_focus: FocusHandle,
    language_menu_open: bool,
    model_query: ModelQuery,
    model_generation: u64,
    returning_from_settings: bool,
    _new_project_dialog: Option<Subscription>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<Navigate> for WelcomeView {}

impl WelcomeView {
    pub fn new(
        app_state: Entity<AppState>,
        prefs: Entity<UiPreferences>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let settings = cx.subscribe(
            &app_state,
            |this, _, event: &AppStateEvent, cx| match event {
                AppStateEvent::SettingsChanged | AppStateEvent::SnapshotReplaced => {
                    this.refresh_models(cx);
                }
                AppStateEvent::ProjectChanged | AppStateEvent::ProjectsListChanged => {
                    cx.notify();
                }
                AppStateEvent::DocumentChanged
                | AppStateEvent::TasksUpdated
                | AppStateEvent::PendingInteractionsUpdated
                | AppStateEvent::ExternalChange { .. }
                | AppStateEvent::CapabilitiesChanged
                | AppStateEvent::LocalModelsChanged
                | AppStateEvent::RepositoryChanged
                | AppStateEvent::TrashChanged
                | AppStateEvent::PluginsChanged
                | AppStateEvent::PluginSettingsChanged { .. }
                | AppStateEvent::PluginNodeStatusChanged { .. }
                | AppStateEvent::UpdateChanged
                | AppStateEvent::SessionOpenRequested => {}
            },
        );
        let activation = cx.observe_window_activation(window, |_, _, cx| cx.notify());
        let mut view = Self {
            app_state,
            prefs,
            step: WelcomeStep::Welcome,
            focus: cx.focus_handle(),
            language_focus: cx.focus_handle(),
            language_menu_open: false,
            model_query: ModelQuery::Pending,
            model_generation: 0,
            returning_from_settings: false,
            _new_project_dialog: None,
            _subscriptions: vec![settings, activation],
        };
        view.refresh_models(cx);
        view
    }

    fn refresh_models(&mut self, cx: &mut Context<Self>) {
        self.model_generation = self.model_generation.wrapping_add(1);
        let generation = self.model_generation;
        self.model_query = ModelQuery::Pending;
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            let result = handle.text_provider_settings().await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |view, cx| {
                    if view.model_generation != generation {
                        return;
                    }
                    view.model_query = match &result {
                        Ok(settings) => ModelQuery::Available(
                            settings
                                .providers()
                                .iter()
                                .any(|provider| !provider.config().models.is_empty()),
                        ),
                        Err(error) => {
                            logging::warn!(error.code = %error.code(), "text provider settings unavailable");
                            ModelQuery::Failed
                        }
                    };
                    if view.returning_from_settings {
                        view.returning_from_settings = false;
                        view.step = WelcomeStep::Model;
                    }
                    if view.step == WelcomeStep::Model
                        && advances_to_project(&view.model_query)
                    {
                        view.step = WelcomeStep::Project;
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn new_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dialog = show_new_project_dialog(None, self.app_state.clone(), window, cx);
        self._new_project_dialog = Some(cx.subscribe(&dialog, |_, _, event: &Navigate, cx| {
            cx.emit(event.clone());
        }));
    }

    fn next_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match skip_target(self.step) {
            Some(step) => {
                self.step = step;
                window.focus(&self.focus, cx);
                cx.notify();
            }
            None => cx.emit(Navigate(Route::Home)),
        }
    }

    fn previous_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(step) = back_target(self.step) {
            self.step = step;
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    fn continue_last_project(&mut self, cx: &mut Context<Self>) {
        let Some(project) = self.app_state.read(cx).projects().first().cloned() else {
            return;
        };
        let app_state = self.app_state.clone();
        let directory = project.directory().to_path_buf();
        cx.spawn(async move |this, cx| {
            let navigate = this.clone();
            let on_opened: OpenProjectCallback = Rc::new(move |_: &mut Window, cx: &mut App| {
                if let Some(this) = navigate.upgrade() {
                    this.update(cx, |_, cx| cx.emit(Navigate(Route::Workspace)));
                }
            });
            open_project_with_prompts(app_state, directory, on_opened, cx).await;
        })
        .detach();
    }

    fn configure_model(&mut self, cx: &mut Context<Self>) {
        self.returning_from_settings = true;
        cx.emit(Navigate(Route::Settings(SettingsSection::TextModels)));
    }

    fn language_menu(&self, cx: &Context<Self>) -> impl IntoElement {
        let current = self.prefs.read(cx).locale();
        let current_label = locale_label(current);
        let prefs = self.prefs.clone();
        let view = cx.weak_entity();
        let open_view = view.clone();
        let language_focus = self.language_focus.clone();
        let size = cx.global::<AppTheme>().style.default_size;
        let accessible: SharedString = t!(
            "projects.welcome.language_accessible",
            language = current_label.clone()
        )
        .into_owned()
        .into();
        action_button("welcome-language", true, cx)
            .outline()
            .dropdown_caret(true)
            .icon(Icon::new(IconName::Languages))
            .track_focus(&self.language_focus)
            .aria_expanded(self.language_menu_open)
            .child(typography(div(), TypographyRole::Control, size, cx).child(current_label))
            .accessibility_label(accessible)
            .tooltip(t!("projects.welcome.language"))
            .dropdown_menu(move |menu: PopupMenu, _, _| {
                LOCALES
                    .into_iter()
                    .fold(AppMenu::new(), |menu, locale| {
                        let prefs = prefs.clone();
                        let view = view.clone();
                        menu.item(
                            AppMenuItem::new(locale_label(locale))
                                .checked(locale == current)
                                .on_select(move |_, _, cx| {
                                    prefs.update(cx, |prefs, cx| prefs.set_locale(locale, cx));
                                    if let Some(view) = view.upgrade() {
                                        view.update(cx, |_, cx| cx.notify());
                                    }
                                }),
                        )
                    })
                    .build(menu)
            })
            .on_open_change(move |open, window, cx| {
                if let Some(view) = open_view.upgrade() {
                    view.update(cx, |view, cx| {
                        view.language_menu_open = *open;
                        cx.notify();
                    });
                }
                if !*open {
                    language_focus.focus(window, cx);
                }
            })
    }

    fn step_label(&self) -> SharedString {
        t!(
            "projects.welcome.step",
            current = integer(self.step.index() as i64),
            total = integer(STEP_COUNT as i64)
        )
        .into_owned()
        .into()
    }

    fn welcome_step(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
        body_min_height: Pixels,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let layout = theme.style.layout;
        let window_class = WindowClass::from_width(window.viewport_size().width);
        let last_project = self.app_state.read(cx).projects().first().cloned();
        let actions = h_flex()
            .flex_wrap()
            .items_center()
            .min_w_0()
            .gap(theme.style.space.control_gap)
            .children(
                welcome_actions(last_project.is_some())
                    .into_iter()
                    .map(|action| match action {
                        WelcomeAction::New => welcome_action_button(action, cx)
                            .icon(Icon::new(concept(Concept::Add)))
                            .label(t!("projects.action.new"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.new_project(window, cx);
                            })),
                        WelcomeAction::Open => welcome_action_button(action, cx)
                            .icon(Icon::new(concept(Concept::FolderOpen)))
                            .label(t!("projects.welcome.open_folder"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                pick_and_open_project(&this.app_state, cx);
                            })),
                        WelcomeAction::Resume => welcome_action_button(action, cx)
                            .label(t!("projects.welcome.resume"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.continue_last_project(cx);
                            })),
                    }),
            );
        let content = v_flex()
            .flex_1()
            .min_w_0()
            .max_w(layout.dialog_lg)
            .gap(theme.style.space.control_gap)
            .child(logo_mark(48.0, window, cx))
            .child(
                HeroHeader::new("welcome-hero", t!("projects.welcome.title"))
                    .variant(HeroHeaderVariant::Hero)
                    .subtitle(t!("projects.welcome.body"))
                    .child(actions),
            );
        h_flex()
            .w_full()
            .min_w_0()
            .items_center()
            .justify_center()
            .gap(layout.section_gap)
            .child(content)
            .when(art_visible(window_class), |row| {
                row.child(welcome_art_slot(
                    &theme,
                    body_min_height * WELCOME_ART_ASPECT,
                ))
            })
            .into_any_element()
    }

    fn model_step(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
        padding_top: Pixels,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let layout = theme.style.layout;
        let size = theme.style.default_size;
        let banner_radius = card_media_radius(&theme);
        let banner = div()
            .w_full()
            .aspect_ratio(WELCOME_BANNER_ASPECT)
            .max_h(window.viewport_size().height * WELCOME_BANNER_HEIGHT_FRACTION)
            .flex_shrink_0()
            .rounded(theme.style.radius.card)
            .border_1()
            .border_color(theme.colors.border.subtle)
            .overflow_hidden()
            .child(
                img(empty_art_path(EmptyArtScene::Agent, theme.mode))
                    .object_fit(ObjectFit::Cover)
                    .size_full()
                    .rounded(banner_radius)
                    .with_loading(move || {
                        art_fallback(AGENT_BANNER_ART_SEED, ArtTone::Soft, banner_radius)
                    })
                    .with_fallback(move || {
                        art_fallback(AGENT_BANNER_ART_SEED, ArtTone::Soft, banner_radius)
                    })
                    .id("welcome-model-banner"),
            );
        let mut body = v_flex()
            .w_full()
            .max_w(layout.reading_width)
            .pt(padding_top)
            .gap(layout.section_gap)
            .child(banner)
            .child(
                typography(div(), TypographyRole::PageTitle, size, cx)
                    .child(t!("projects.welcome.model_title")),
            )
            .child(
                typography(div(), TypographyRole::Body, size, cx)
                    .text_color(theme.colors.text.secondary)
                    .child(t!("projects.welcome.model_body")),
            );
        match self.model_query {
            ModelQuery::Pending => {
                body = body.child(
                    typography(div(), TypographyRole::Caption, size, cx)
                        .text_color(theme.colors.text.muted)
                        .child(t!("projects.welcome.model_loading")),
                );
            }
            ModelQuery::Failed => {
                body = body.child(
                    InlineAlert::new("welcome-model-failed", t!("projects.welcome.model_failed"))
                        .tone(StatusTone::Warning),
                );
            }
            ModelQuery::Available(true) => {
                body = body
                    .child(
                        InlineAlert::new("welcome-model-ready", t!("projects.welcome.model_ready"))
                            .tone(StatusTone::Success),
                    )
                    .child(
                        action_button("welcome-model-continue", true, cx)
                            .primary()
                            .label(t!("projects.welcome.continue"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.next_step(window, cx);
                            })),
                    );
            }
            ModelQuery::Available(false) => {}
        }
        if !matches!(self.model_query, ModelQuery::Available(true)) {
            body = body.child(
                action_button("welcome-model-configure", true, cx)
                    .primary()
                    .icon(Icon::new(concept(Concept::Model)))
                    .label(t!("projects.welcome.configure_model"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.configure_model(cx);
                    })),
            );
        }
        body.into_any_element()
    }

    fn project_step(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
        padding_top: Pixels,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let layout = theme.style.layout;
        let size = theme.style.default_size;
        let banner_radius = card_media_radius(&theme);
        let banner = div()
            .w_full()
            .aspect_ratio(WELCOME_BANNER_ASPECT)
            .max_h(window.viewport_size().height * WELCOME_BANNER_HEIGHT_FRACTION)
            .flex_shrink_0()
            .rounded(theme.style.radius.card)
            .border_1()
            .border_color(theme.colors.border.subtle)
            .overflow_hidden()
            .child(
                img(empty_art_path(EmptyArtScene::Projects, theme.mode))
                    .object_fit(ObjectFit::Cover)
                    .size_full()
                    .rounded(banner_radius)
                    .with_loading(move || {
                        art_fallback(PROJECT_BANNER_ART_SEED, ArtTone::Soft, banner_radius)
                    })
                    .with_fallback(move || {
                        art_fallback(PROJECT_BANNER_ART_SEED, ArtTone::Soft, banner_radius)
                    })
                    .id("welcome-project-banner"),
            );
        v_flex()
            .w_full()
            .max_w(layout.reading_width)
            .pt(padding_top)
            .gap(layout.section_gap)
            .child(banner)
            .child(
                typography(div(), TypographyRole::PageTitle, size, cx)
                    .child(t!("projects.welcome.project_title")),
            )
            .child(
                typography(div(), TypographyRole::Body, size, cx)
                    .text_color(theme.colors.text.secondary)
                    .child(t!("projects.welcome.project_body")),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap(theme.style.space.control_gap)
                    .child(
                        action_button("welcome-project-new", true, cx)
                            .primary()
                            .icon(Icon::new(concept(Concept::Add)))
                            .label(t!("projects.action.new"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.new_project(window, cx);
                            })),
                    )
                    .child(
                        action_button("welcome-project-open", true, cx)
                            .outline()
                            .icon(Icon::new(concept(Concept::FolderOpen)))
                            .label(t!("projects.welcome.open_folder"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                pick_and_open_project(&this.app_state, cx);
                            })),
                    ),
            )
            .into_any_element()
    }
}

impl Render for WelcomeView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let layout = theme.style.layout;
        let size = theme.style.default_size;
        let viewport = window.viewport_size();
        let window_class = WindowClass::from_width(viewport.width);
        let height_class = HeightClass::from_height(viewport.height);
        let compact = window_class == WindowClass::Compact;
        let padding_x = page_inset(window_class, layout);
        let padding_top = page_padding_top(height_class, layout);
        let toolbar_height = welcome_toolbar_height(&theme.style);
        let footer_height = if self.step == WelcomeStep::Welcome {
            px(0.)
        } else {
            welcome_footer_height(&theme.style)
        };
        let body_min_height =
            welcome_body_min_height(viewport.height, toolbar_height, footer_height);
        let skip_label: SharedString = t!("projects.welcome.skip").into_owned().into();
        let step_fraction = self.step.fraction();
        let step_progress = if cx.reduce_motion() || !window.is_window_active() {
            step_fraction
        } else {
            crate::motion::spring(
                "welcome-step-progress",
                step_fraction,
                MotionSpring::Move,
                window,
                cx,
            )
            .clamp(0.0, 1.0)
        };
        let toolbar = h_flex()
            .w_full()
            .flex_shrink_0()
            .justify_center()
            .px(padding_x)
            .pt(theme.style.space.panel_padding)
            .pb(theme.style.space.panel_padding)
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .max_w(layout.browse_max_width)
                    .items_center()
                    .justify_between()
                    .gap(layout.section_gap)
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap(theme.style.space.control_gap)
                            .child(
                                typography(div(), TypographyRole::Metadata, size, cx)
                                    .text_color(theme.colors.text.muted)
                                    .child(self.step_label()),
                            )
                            .child(
                                div()
                                    .id("welcome-progress")
                                    .role(Role::ProgressIndicator)
                                    .aria_label(self.step_label())
                                    .aria_min_numeric_value(0.)
                                    .aria_max_numeric_value(STEP_COUNT as f64)
                                    .aria_numeric_value(self.step.index() as f64)
                                    .w(theme.style.size_metrics(size).button_height * 3.)
                                    .h(theme.style.focus_ring_width() * 2.)
                                    .rounded(theme.style.radius.full)
                                    .bg(theme.colors.state.pressed)
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .h_full()
                                            .w(relative(step_progress))
                                            .rounded(theme.style.radius.full)
                                            .bg(theme.colors.accent.default),
                                    ),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap(theme.style.space.control_gap)
                            .child(self.language_menu(cx))
                            .child(
                                action_button("welcome-skip", true, cx)
                                    .outline()
                                    .label(skip_label)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.next_step(window, cx);
                                    })),
                            ),
                    ),
            );
        let body: AnyElement = match self.step {
            WelcomeStep::Welcome => self.welcome_step(window, cx, body_min_height),
            WelcomeStep::Model => self.model_step(window, cx, padding_top),
            WelcomeStep::Project => self.project_step(window, cx, padding_top),
        };
        let footer = (self.step != WelcomeStep::Welcome).then(|| {
            h_flex()
                .w_full()
                .flex_shrink_0()
                .justify_center()
                .px(padding_x)
                .pb(layout.page_padding_bottom)
                .child(
                    h_flex().w_full().max_w(layout.browse_max_width).child(
                        action_button("welcome-back", true, cx)
                            .ghost()
                            .icon(Icon::new(IconName::ChevronLeft))
                            .label(t!("projects.welcome.back"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.previous_step(window, cx);
                            })),
                    ),
                )
        });
        let background = (compact && self.step == WelcomeStep::Welcome)
            .then(|| compact_welcome_background(&theme).into_any_element());
        v_flex()
            .id("welcome-page")
            .size_full()
            .min_h_0()
            .child(toolbar)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .when_some(background, |container, art| container.child(art))
                    .child(
                        ScrollRegion::new("welcome-body")
                            .header_edge(true)
                            .footer_edge(footer.is_some())
                            .restore_key(match self.step {
                                WelcomeStep::Welcome => "welcome-body-intro",
                                WelcomeStep::Model => "welcome-body-model",
                                WelcomeStep::Project => "welcome-body-project",
                            })
                            .child(
                                v_flex()
                                    .id("welcome-step")
                                    .track_focus(&self.focus)
                                    .w_full()
                                    .min_h(body_min_height)
                                    .px(padding_x)
                                    .pb(layout.page_padding_bottom)
                                    .when(self.step == WelcomeStep::Welcome, |column| {
                                        column.justify_center()
                                    })
                                    .child(
                                        div()
                                            .w_full()
                                            .flex_shrink_0()
                                            .max_w(layout.browse_max_width)
                                            .mx_auto()
                                            .child(body),
                                    ),
                            ),
                    ),
            )
            .children(footer)
    }
}

struct WelcomeArtCard {
    radius: Pixels,
    border_width: Pixels,
    border_color: Hsla,
    clips_overflow: bool,
    image_fit: ObjectFit,
}

impl WelcomeArtCard {
    fn new(theme: &AppTheme) -> Self {
        Self {
            radius: theme.style.radius.card,
            border_width: theme.style.border.width,
            border_color: theme.colors.border.subtle,
            clips_overflow: true,
            image_fit: ObjectFit::Cover,
        }
    }
}

fn welcome_art_slot(theme: &AppTheme, max_width: Pixels) -> impl IntoElement {
    let card = WelcomeArtCard::new(theme);
    div()
        .id(WELCOME_ART_CARD_ID)
        .flex_shrink_0()
        .w(relative(WELCOME_ART_WIDTH_FRACTION))
        .max_w(max_width)
        .aspect_ratio(WELCOME_ART_ASPECT)
        .rounded(card.radius)
        .border(card.border_width)
        .border_color(card.border_color)
        .when(card.clips_overflow, |slot| slot.overflow_hidden())
        .child(welcome_photo(
            theme.mode,
            card.image_fit,
            card_media_radius(theme),
        ))
}

fn compact_welcome_background(theme: &AppTheme) -> impl IntoElement {
    div()
        .absolute()
        .inset_0()
        .child(welcome_photo(theme.mode, ObjectFit::Cover, Pixels::ZERO))
        .child(div().absolute().inset_0().bg(theme.colors.surface.scrim))
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .h(relative(WELCOME_FADE_FRACTION))
                .bg(theme.canvas_fade(180.)),
        )
}

fn welcome_photo(mode: ResolvedMode, fit: ObjectFit, radius: Pixels) -> impl IntoElement {
    img(welcome_art_path(mode))
        .object_fit(fit)
        .size_full()
        .rounded(radius)
        .with_loading(move || art_fallback(WELCOME_ART_SEED, ArtTone::Vivid, radius))
        .with_fallback(move || art_fallback(WELCOME_ART_SEED, ArtTone::Vivid, radius))
        .id("welcome-art-photo")
}

#[cfg(test)]
mod tests {
    use super::{
        LOCALES, ModelQuery, STEP_COUNT, WELCOME_ART_ASPECT, WELCOME_FADE_FRACTION, WelcomeAction,
        WelcomeArtCard, WelcomeStep, advances_to_project, art_visible, back_target, page_inset,
        page_padding_top, skip_target, welcome_action_size, welcome_actions,
        welcome_body_min_height, welcome_footer_height, welcome_toolbar_height,
    };
    use crate::i18n::LocalePreference;
    use crate::layout::{HeightClass, WindowClass};
    use gpui_kit::ObjectFit;
    use gpui_kit::component::button::ButtonVariant;
    use gpui_kit::px;
    use theme::{StyleTheme, StyleTokens, ThemePreference, ThemeRegistry};

    fn resolved_theme(style: StyleTheme) -> theme::AppTheme {
        let mut preference = ThemePreference::default();
        preference.style = style;
        ThemeRegistry::with_builtins().resolve(&preference, None)
    }

    #[test]
    fn wizard_skip_and_back_follow_step_order() {
        assert_eq!(skip_target(WelcomeStep::Welcome), Some(WelcomeStep::Model));
        assert_eq!(skip_target(WelcomeStep::Model), Some(WelcomeStep::Project));
        assert_eq!(skip_target(WelcomeStep::Project), None);
        assert_eq!(back_target(WelcomeStep::Project), Some(WelcomeStep::Model));
        assert_eq!(back_target(WelcomeStep::Model), Some(WelcomeStep::Welcome));
        assert_eq!(back_target(WelcomeStep::Welcome), None);
        assert!(!advances_to_project(&ModelQuery::Pending));
        assert!(!advances_to_project(&ModelQuery::Failed));
        assert!(!advances_to_project(&ModelQuery::Available(false)));
        assert!(advances_to_project(&ModelQuery::Available(true)));
    }

    #[test]
    fn language_menu_offers_every_preference_once() {
        assert_eq!(
            LOCALES,
            [
                LocalePreference::System,
                LocalePreference::En,
                LocalePreference::ZhCn
            ]
        );
    }

    #[test]
    fn welcome_layout_reserves_the_real_toolbar_and_footer() {
        let style = StyleTokens::default();
        let toolbar = welcome_toolbar_height(&style);
        assert_eq!(
            toolbar,
            style.size_metrics(style.default_size).button_height + style.space.panel_padding * 2.
        );
        assert_eq!(
            welcome_body_min_height(px(824.), toolbar, px(0.)),
            px(824.) - toolbar
        );
        let footer = welcome_footer_height(&style);
        assert_eq!(
            welcome_body_min_height(px(700.), toolbar, footer),
            px(700.) - toolbar - footer
        );
        assert_eq!(welcome_body_min_height(px(40.), toolbar, footer), px(0.));
    }

    #[test]
    fn welcome_page_uses_one_inset_and_height_class_padding() {
        let layout = StyleTokens::default().layout;
        assert_eq!(
            page_inset(WindowClass::Compact, layout),
            layout.page_padding_x_compact
        );
        for class in [WindowClass::Regular, WindowClass::Wide, WindowClass::Ultra] {
            assert_eq!(page_inset(class, layout), layout.page_padding_x);
        }
        assert_eq!(
            page_padding_top(HeightClass::Short, layout),
            layout.page_padding_top_compact
        );
        assert_eq!(
            page_padding_top(HeightClass::Regular, layout),
            layout.page_padding_top
        );
    }

    #[test]
    fn welcome_art_is_hidden_only_under_compact_width() {
        assert!(!art_visible(WindowClass::Compact));
        for class in [WindowClass::Regular, WindowClass::Wide, WindowClass::Ultra] {
            assert!(art_visible(class));
        }
        assert!((WELCOME_ART_ASPECT - 4. / 3.).abs() < f32::EPSILON);
        assert!((0.12..=0.16).contains(&WELCOME_FADE_FRACTION));
    }

    #[test]
    fn welcome_art_card_uses_theme_radius_border_and_clipping() {
        for style in [StyleTheme::Precision, StyleTheme::Tactile] {
            let theme = resolved_theme(style);
            let card = WelcomeArtCard::new(&theme);
            assert_eq!(card.radius, theme.style.radius.card);
            assert_eq!(card.border_width, theme.style.border.width);
            assert_eq!(card.border_color, theme.colors.border.subtle);
            assert!(card.clips_overflow);
            assert!(matches!(card.image_fit, ObjectFit::Cover));
        }
    }

    #[test]
    fn welcome_actions_are_primary_outline_ghost_in_order_at_default_size() {
        assert_eq!(
            welcome_actions(false),
            vec![WelcomeAction::New, WelcomeAction::Open]
        );
        assert_eq!(
            welcome_actions(true),
            vec![
                WelcomeAction::New,
                WelcomeAction::Open,
                WelcomeAction::Resume
            ]
        );
        assert_eq!(WelcomeAction::New.id(), "welcome-new");
        assert_eq!(WelcomeAction::Open.id(), "welcome-open");
        assert_eq!(WelcomeAction::Resume.id(), "welcome-resume");
        assert_eq!(WelcomeAction::New.variant(), ButtonVariant::Primary);
        assert_eq!(WelcomeAction::Open.variant(), ButtonVariant::Secondary);
        assert!(WelcomeAction::Open.outline());
        assert!(!WelcomeAction::New.outline());
        assert_eq!(WelcomeAction::Resume.variant(), ButtonVariant::Ghost);
        for style in [StyleTheme::Precision, StyleTheme::Tactile] {
            let tokens = StyleTokens::for_style(style);
            assert_eq!(welcome_action_size(tokens), tokens.default_size);
        }
    }

    #[test]
    fn welcome_progress_maps_one_two_three_to_step_fractions() {
        for (step, index) in [
            (WelcomeStep::Welcome, 1),
            (WelcomeStep::Model, 2),
            (WelcomeStep::Project, 3),
        ] {
            assert_eq!(step.index(), index);
            assert!(
                (step.fraction() - index as f32 / STEP_COUNT as f32).abs() < f32::EPSILON,
                "step {index} must map to its progress fraction"
            );
        }
    }
}
