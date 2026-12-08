use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::label::Label;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;

use crate::shell::root::{Navigate, Route};
use crate::state::{AppState, UiPreferences};

pub struct HomeView {
    app_state: Entity<AppState>,
    prefs: Entity<UiPreferences>,
    composer: Entity<InputState>,
}

impl HomeView {
    pub fn new(
        app_state: Entity<AppState>,
        prefs: Entity<UiPreferences>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let composer = cx.new(|cx| InputState::new(window, cx));
        Self {
            app_state,
            prefs,
            composer,
        }
    }

    fn greeting(&self) -> String {
        let hour = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_secs() / 3600 % 24)
            .unwrap_or(9);
        match hour {
            0..=11 => t!("home.greeting.morning").into_owned(),
            12..=17 => t!("home.greeting.afternoon").into_owned(),
            _ => t!("home.greeting.evening").into_owned(),
        }
    }
}

impl gpui_kit::EventEmitter<Navigate> for HomeView {}

impl Render for HomeView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let projects = self.app_state.read(cx).projects().to_vec();
        let tasks = self.app_state.read(cx).tasks().to_vec();
        let tips_dismissed = self.prefs.read(cx).tips_dismissed();
        let mut recent = v_flex().gap_2();
        for project in projects.iter().take(3) {
            recent = recent.child(
                Button::new(format!("home-project-{}", project.name()))
                    .ghost()
                    .w_full()
                    .label(project.name())
                    .on_click(cx.listener(|_, _, _, _| {})),
            );
        }
        let mut quick = h_flex().gap_2();
        for (id, key) in [
            ("home-quick-blank", "home.quickstart.blank"),
            ("home-quick-storyboard", "home.quickstart.storyboard"),
            ("home-quick-character", "home.quickstart.character"),
            ("home-quick-img2vid", "home.quickstart.img2vid"),
        ] {
            let label = t!(key).into_owned();
            quick = quick.child(Button::new(id).ghost().label(label.clone()).on_click(
                cx.listener(move |this, _, window, cx| {
                    this.composer.update(cx, |input, cx| {
                        input.set_value(label.clone(), window, cx);
                    });
                }),
            ));
        }
        let running = tasks
            .iter()
            .filter(|task| {
                matches!(
                    task.state(),
                    app::TaskState::Running | app::TaskState::Queued
                )
            })
            .count();
        let mut task_rows = v_flex().gap_1();
        for task in tasks.iter().take(6) {
            let id = task.id().clone();
            let stage = task
                .progress()
                .and_then(|progress| progress.stage())
                .map(crate::i18n::localize_stage)
                .unwrap_or_default();
            task_rows = task_rows.child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(Label::new(stage).text_xs())
                    .child(
                        Button::new(format!("home-task-cancel-{id}"))
                            .ghost()
                            .label(t!("shell.action.cancel"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let handle = this.app_state.read(cx).handle().clone();
                                let id = id.clone();
                                cx.spawn(async move |_this, _cx| {
                                    if let Err(error) = handle.cancel(&id) {
                                        logging::warn!(
                                            error.code = %error.code(),
                                            error.id = %error.id(),
                                            "task cancel rejected"
                                        );
                                    }
                                })
                                .detach();
                            })),
                    ),
            );
        }
        v_flex()
            .size_full()
            .min_h_0()
            .p_6()
            .gap_4()
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .child(
                        v_flex()
                            .gap_1()
                            .child(Label::new(self.greeting()).text_2xl())
                            .child(
                                Label::new(t!("home.subtitle"))
                                    .text_sm()
                                    .text_color(cx.theme().muted_foreground),
                            ),
                    )
                    .child(
                        Button::new("home-command-palette")
                            .ghost()
                            .label(t!("shell.sidebar.search")),
                    ),
            )
            .child(
                v_flex()
                    .gap_2()
                    .p_4()
                    .border_1()
                    .border_color(cx.theme().border)
                    .rounded(cx.theme().radius_lg)
                    .child(Input::new(&self.composer))
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .child(Label::new(t!("home.composer.no_model")).text_xs())
                            .child(
                                Button::new("home-start")
                                    .primary()
                                    .label(t!("home.composer.start")),
                            ),
                    ),
            )
            .child(
                Label::new(t!("home.quickstart.blank"))
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(quick)
            .child(
                h_flex()
                    .items_start()
                    .gap_4()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_2()
                            .child(Label::new(t!("home.recent.title")).text_sm())
                            .child(recent)
                            .child(
                                Button::new("home-all-projects")
                                    .ghost()
                                    .label(t!("home.recent.all"))
                                    .on_click(cx.listener(|_, _, _, cx| {
                                        cx.emit(Navigate(Route::Projects));
                                    })),
                            ),
                    )
                    .child(
                        v_flex()
                            .w(px(280.0))
                            .gap_2()
                            .child(
                                Label::new(format!("{} · {running}", t!("home.tasks.title")))
                                    .text_sm(),
                            )
                            .child(task_rows)
                            .child(
                                Label::new(t!("home.activity.title"))
                                    .text_sm()
                                    .text_color(cx.theme().muted_foreground),
                            ),
                    ),
            )
            .when(!tips_dismissed, |view| {
                view.child(
                    h_flex()
                        .items_center()
                        .justify_between()
                        .p_3()
                        .bg(cx.theme().secondary)
                        .rounded(cx.theme().radius)
                        .child(Label::new(t!("home.tips.title")).text_sm())
                        .child(
                            Button::new("home-tip-dismiss")
                                .ghost()
                                .label(t!("shell.action.close"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.prefs.update(cx, |prefs, cx| {
                                        prefs.set_tips_dismissed(true, cx);
                                    });
                                })),
                        ),
                )
            })
    }
}

pub struct TrumanMapHomeView {
    app_state: Entity<AppState>,
}

impl TrumanMapHomeView {
    pub fn new(app_state: Entity<AppState>, _window: &mut Window, _cx: &mut Context<Self>) -> Self {
        Self { app_state }
    }
}

impl gpui_kit::EventEmitter<Navigate> for TrumanMapHomeView {}

impl Render for TrumanMapHomeView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _ = &self.app_state;
        v_flex()
            .size_full()
            .p_6()
            .gap_3()
            .child(Label::new(t!("home.truman.title")).text_2xl())
            .child(
                Label::new(t!("home.truman.unavailable"))
                    .text_sm()
                    .text_color(cx.theme().muted_foreground),
            )
            .child(
                Button::new("truman-back")
                    .ghost()
                    .label(t!("shell.sidebar.home"))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(Navigate(Route::Home)))),
            )
    }
}
