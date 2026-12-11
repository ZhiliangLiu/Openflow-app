use gpui_kit::assets::IconName;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::Icon;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::menu::{DropdownMenu, PopupMenu};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, ResolvedMode, TypographyRole};

use crate::assets::{EmptyArtScene, empty_art_path, logo_mark, welcome_art_path};
use crate::design::icons::{Concept, concept};
use crate::design::{
    AppMenu, AppMenuItem, ArtTone, GenerativeArt, HeroHeader, HeroHeaderVariant, InlineAlert,
    ScrollRegion, StatusTone, action_button, typography,
};
use crate::format::integer;
use crate::home::new_project::{pick_and_open_project, show_new_project_dialog};
use crate::i18n::LocalePreference;
use crate::layout::{HeightClass, WindowClass};
use crate::motion::{MotionChannel, MotionDuration, MotionEasing, MotionSpring};
use crate::shell::root::{Navigate, Route, SettingsSection};
use crate::state::{AppState, AppStateEvent, ErrorCenter, UiPreferences};

const LOCALES: [LocalePreference; 3] = [
    LocalePreference::System,
    LocalePreference::En,
    LocalePreference::ZhCn,
];

const STEP_COUNT: usize = 3;
const WELCOME_BANNER_ASPECT: f32 = 16.0 / 9.0;
const WELCOME_ART_SEED: u64 = 0x0f10_2026;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WelcomeStep {
    Welcome,
    Model,
    Project,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum IntroStage {
    Pending,
    Running,
    Done,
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
    intro: IntroStage,
    focus: FocusHandle,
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
                AppStateEvent::CanvasChanged { .. }
                | AppStateEvent::CanvasSaveStateChanged { .. }
                | AppStateEvent::DocumentChanged
                | AppStateEvent::NodeRunBatchUpdated { .. }
                | AppStateEvent::TasksUpdated
                | AppStateEvent::PendingInteractionsUpdated
                | AppStateEvent::ExternalChange { .. }
                | AppStateEvent::CapabilitiesChanged
                | AppStateEvent::LocalModelsChanged
                | AppStateEvent::RepositoryChanged
                | AppStateEvent::TrashChanged
                | AppStateEvent::UpdateChanged => {}
            },
        );
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() && this.intro != IntroStage::Done {
                this.intro = IntroStage::Done;
                cx.notify();
            }
        });
        let mut view = Self {
            app_state,
            prefs,
            step: WelcomeStep::Welcome,
            intro: IntroStage::Pending,
            focus: cx.focus_handle(),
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
                            logging::warn!(code = %error.code(), "text provider settings unavailable");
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
                        view.intro = IntroStage::Done;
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
        self.intro = IntroStage::Done;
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
        self.intro = IntroStage::Done;
        if let Some(step) = back_target(self.step) {
            self.step = step;
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    fn continue_last_project(&mut self, cx: &mut Context<Self>) {
        self.intro = IntroStage::Done;
        let Some(project) = self.app_state.read(cx).projects().first().cloned() else {
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        let directory = project.directory().to_path_buf();
        cx.spawn(async move |this, cx| {
            match handle
                .open_project(app::ProjectLocation::new(directory))
                .await
            {
                Ok(_) => {
                    if let Some(this) = this.upgrade() {
                        this.update(cx, |_, cx| cx.emit(Navigate(Route::Workspace)));
                    }
                }
                Err(error) => cx.update(|cx| ErrorCenter::report("projects.open", error, cx)),
            }
        })
        .detach();
    }

    fn configure_model(&mut self, cx: &mut Context<Self>) {
        self.returning_from_settings = true;
        self.intro = IntroStage::Done;
        cx.emit(Navigate(Route::Settings(SettingsSection::TextModels)));
    }

    fn schedule_intro_done(&self, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.weak_entity();
        window.defer(cx, move |_, cx| {
            if let Some(view) = view.upgrade() {
                view.update(cx, |view, cx| {
                    if view.intro != IntroStage::Done {
                        view.intro = IntroStage::Done;
                        cx.notify();
                    }
                });
            }
        });
    }

    fn intro_opacity(&mut self, window: &mut Window, cx: &mut Context<Self>) -> f32 {
        match self.intro {
            IntroStage::Done => 1.0,
            IntroStage::Pending => {
                if !window.is_window_active() || cx.reduce_motion() {
                    self.schedule_intro_done(window, cx);
                    1.0
                } else {
                    let value = crate::motion::transition(
                        "welcome-intro-opacity",
                        0.0_f32,
                        MotionDuration::Normal,
                        MotionEasing::Enter,
                        MotionChannel::Opacity,
                        window,
                        cx,
                    );
                    let view = cx.weak_entity();
                    window.defer(cx, move |_, cx| {
                        if let Some(view) = view.upgrade() {
                            view.update(cx, |view, cx| {
                                if view.intro == IntroStage::Pending {
                                    view.intro = IntroStage::Running;
                                    cx.notify();
                                }
                            });
                        }
                    });
                    value
                }
            }
            IntroStage::Running => {
                if !window.is_window_active() || cx.reduce_motion() {
                    self.schedule_intro_done(window, cx);
                    return 1.0;
                }
                let value = crate::motion::transition(
                    "welcome-intro-opacity",
                    1.0_f32,
                    MotionDuration::Normal,
                    MotionEasing::Enter,
                    MotionChannel::Opacity,
                    window,
                    cx,
                );
                if value >= 1.0 {
                    self.schedule_intro_done(window, cx);
                }
                value
            }
        }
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
            .child(
                typography(div(), TypographyRole::Control, size, cx).child(locale_label(current)),
            )
            .accessibility_label(label.clone())
            .tooltip(label)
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
    }

    fn step_index(&self) -> usize {
        match self.step {
            WelcomeStep::Welcome => 1,
            WelcomeStep::Model => 2,
            WelcomeStep::Project => 3,
        }
    }

    fn step_label(&self) -> SharedString {
        t!(
            "projects.welcome.step",
            current = integer(self.step_index() as i64),
            total = integer(STEP_COUNT as i64)
        )
        .into_owned()
        .into()
    }

    fn welcome_step(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let layout = theme.style.layout;
        let viewport = window.viewport_size();
        let compact = WindowClass::from_width(viewport.width) == WindowClass::Compact;
        let short = HeightClass::from_height(viewport.height) == HeightClass::Short;
        let padding_top = if short {
            layout.page_padding_top
        } else {
            viewport.height * 0.2
        };
        let opacity = self.intro_opacity(window, cx);
        let last_project = self.app_state.read(cx).projects().first().cloned();
        let mut actions = h_flex()
            .flex_wrap()
            .items_center()
            .gap(theme.style.space.control_gap)
            .child(
                action_button("welcome-new", true, cx)
                    .primary()
                    .icon(Icon::new(concept(Concept::Add)))
                    .label(t!("projects.action.new"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.new_project(window, cx);
                    })),
            )
            .child(
                action_button("welcome-open", true, cx)
                    .outline()
                    .icon(Icon::new(concept(Concept::FolderOpen)))
                    .label(t!("projects.welcome.open_folder"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        pick_and_open_project(&this.app_state, cx);
                    })),
            );
        if last_project.is_some() {
            actions = actions.child(
                action_button("welcome-resume", true, cx)
                    .ghost()
                    .label(t!("projects.welcome.resume"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.continue_last_project(cx);
                    })),
            );
        }
        let content = v_flex()
            .flex_1()
            .min_w_0()
            .max_w(layout.dialog_lg)
            .gap(theme.style.space.control_gap)
            .pt(padding_top)
            .child(logo_mark(48.0, window, cx))
            .child(
                HeroHeader::new("welcome-hero", t!("projects.welcome.title"))
                    .variant(HeroHeaderVariant::Hero)
                    .subtitle(t!("projects.welcome.body"))
                    .child(actions),
            )
            .opacity(opacity);
        if compact {
            div().w_full().min_h_0().child(content).into_any_element()
        } else {
            h_flex()
                .w_full()
                .min_w_0()
                .items_start()
                .gap(layout.section_gap)
                .px(match WindowClass::from_width(viewport.width) {
                    WindowClass::Compact => layout.page_padding_x_compact,
                    WindowClass::Regular | WindowClass::Wide | WindowClass::Ultra => {
                        layout.page_padding_x
                    }
                })
                .child(content)
                .child(
                    div()
                        .flex_shrink_0()
                        .w(relative(0.5))
                        .h(viewport.height * 0.6)
                        .overflow_hidden()
                        .rounded(theme.style.radius.card)
                        .child(welcome_art(theme.mode)),
                )
                .into_any_element()
        }
    }

    fn model_step(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let layout = theme.style.layout;
        let size = theme.style.default_size;
        let short = HeightClass::from_height(window.viewport_size().height) == HeightClass::Short;
        let banner = div().w_full();
        let banner = if short {
            banner.h(theme.style.size_metrics(size).button_height * 6.)
        } else {
            banner.aspect_ratio(WELCOME_BANNER_ASPECT)
        };
        let banner = banner
            .rounded(theme.style.radius.card)
            .border_1()
            .border_color(theme.colors.border.subtle)
            .overflow_hidden()
            .child(
                img(empty_art_path(EmptyArtScene::Agent, theme.mode))
                    .object_fit(ObjectFit::Cover)
                    .size_full(),
            );
        let mut body = v_flex()
            .w_full()
            .max_w(layout.reading_width)
            .pt(layout.page_padding_top)
            .gap(layout.section_gap)
            .child(banner)
            .child(
                typography(div(), TypographyRole::PageTitle, size, cx)
                    .child(t!("projects.welcome.model_title")),
            )
            .child(
                InlineAlert::new("welcome-model-body", t!("projects.welcome.model_body"))
                    .tone(StatusTone::Info),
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

    fn project_step(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let layout = theme.style.layout;
        let size = theme.style.default_size;
        let short = HeightClass::from_height(window.viewport_size().height) == HeightClass::Short;
        let banner = div().w_full();
        let banner = if short {
            banner.h(theme.style.size_metrics(size).button_height * 6.)
        } else {
            banner.aspect_ratio(WELCOME_BANNER_ASPECT)
        };
        let banner = banner
            .rounded(theme.style.radius.card)
            .border_1()
            .border_color(theme.colors.border.subtle)
            .overflow_hidden()
            .child(
                img(empty_art_path(EmptyArtScene::Projects, theme.mode))
                    .object_fit(ObjectFit::Cover)
                    .size_full(),
            );
        v_flex()
            .w_full()
            .max_w(layout.reading_width)
            .pt(layout.page_padding_top)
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
        let padding_x = match WindowClass::from_width(viewport.width) {
            WindowClass::Compact => layout.page_padding_x_compact,
            WindowClass::Regular | WindowClass::Wide | WindowClass::Ultra => layout.page_padding_x,
        };
        let skip_label: SharedString = t!("projects.welcome.skip").into_owned().into();
        let compact = WindowClass::from_width(viewport.width) == WindowClass::Compact;
        let step_index = self.step_index();
        let step_fraction = step_index as f32 / STEP_COUNT as f32;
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
        let top = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap(layout.section_gap)
            .px(padding_x)
            .pt(theme.style.space.panel_padding)
            .child(
                h_flex()
                    .items_center()
                    .gap(theme.style.space.control_gap)
                    .child(
                        typography(div(), TypographyRole::Caption, size, cx)
                            .text_color(theme.colors.text.muted)
                            .child(self.step_label()),
                    )
                    .child(
                        div()
                            .w(px(72.))
                            .h(px(3.))
                            .rounded(theme.style.radius.full)
                            .bg(theme.colors.surface.sunken)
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
                    .items_center()
                    .gap(theme.style.space.control_gap)
                    .child(self.language_menu(cx))
                    .child(
                        action_button("welcome-skip", true, cx)
                            .ghost()
                            .label(skip_label)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.next_step(window, cx);
                            })),
                    ),
            );
        let raw_body = match self.step {
            WelcomeStep::Welcome => self.welcome_step(window, cx),
            WelcomeStep::Model => self.model_step(window, cx),
            WelcomeStep::Project => self.project_step(window, cx),
        };
        let animate_step = self.step != WelcomeStep::Welcome && !cx.reduce_motion() && {
            let active = window.is_window_active();
            let key = ElementId::Name(format!("welcome-step-latch-{step_index}").into());
            *window.use_keyed_state(key, cx, |_, _| active).read(cx)
        };
        let body: AnyElement = if animate_step {
            let enter_easing = crate::motion::easing(MotionEasing::Enter, cx);
            let distance = theme.style.motion.distance_short;
            div()
                .w_full()
                .child(raw_body)
                .with_animation(
                    ElementId::Name(format!("welcome-step-enter-{step_index}").into()),
                    Animation::new(theme.style.motion.normal)
                        .with_easing(move |progress| enter_easing.sample(progress)),
                    move |element, delta| {
                        let delta = delta.clamp(0.0, 1.0);
                        element
                            .relative()
                            .top(distance * (1.0 - delta))
                            .opacity(delta)
                    },
                )
                .into_any_element()
        } else {
            raw_body
        };
        let footer = (self.step != WelcomeStep::Welcome).then(|| {
            h_flex()
                .w_full()
                .max_w(layout.browse_max_width)
                .mx_auto()
                .px(padding_x)
                .pb(layout.page_padding_bottom)
                .child(
                    action_button("welcome-back", true, cx)
                        .ghost()
                        .icon(Icon::new(IconName::ChevronLeft))
                        .label(t!("projects.welcome.back"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.previous_step(window, cx);
                        })),
                )
        });
        let background = (compact && self.step == WelcomeStep::Welcome).then(|| {
            div()
                .absolute()
                .inset_0()
                .opacity(theme.style.disabled_opacity())
                .child(welcome_photo(theme.mode))
                .into_any_element()
        });
        v_flex()
            .id("welcome-page")
            .size_full()
            .min_h_0()
            .child(top)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .when_some(background, |container, art| container.child(art))
                    .child(
                        ScrollRegion::new("welcome-body")
                            .restore_key("welcome-body")
                            .child(
                                div()
                                    .id("welcome-step")
                                    .track_focus(&self.focus)
                                    .w_full()
                                    .min_h_0()
                                    .px(padding_x)
                                    .pb(layout.page_padding_bottom)
                                    .child(body),
                            ),
                    ),
            )
            .children(footer)
    }
}

fn welcome_art(mode: ResolvedMode) -> impl IntoElement {
    div()
        .relative()
        .size_full()
        .child(
            div()
                .absolute()
                .inset_0()
                .child(GenerativeArt::new(WELCOME_ART_SEED).tone(ArtTone::Vivid)),
        )
        .child(welcome_photo(mode))
}

fn welcome_photo(mode: ResolvedMode) -> impl IntoElement {
    div().absolute().inset_0().child(
        img(welcome_art_path(mode))
            .object_fit(ObjectFit::Cover)
            .size_full(),
    )
}

#[cfg(test)]
mod tests {
    use super::{ModelQuery, WelcomeStep, advances_to_project, back_target, skip_target};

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
}
