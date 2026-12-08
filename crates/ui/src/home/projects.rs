use gpui_kit::base::Selectable;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::label::Label;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;

use crate::home::new_project::open_new_project_dialog;
use crate::shell::root::{Navigate, Route};
use crate::state::{AppState, UiPreferences};

pub struct ProjectsView {
    app_state: Entity<AppState>,
    prefs: Entity<UiPreferences>,
}

impl ProjectsView {
    pub fn new(
        app_state: Entity<AppState>,
        prefs: Entity<UiPreferences>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Self {
        Self { app_state, prefs }
    }
}

impl gpui_kit::EventEmitter<Navigate> for ProjectsView {}

impl Render for ProjectsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let projects = self.app_state.read(cx).projects().to_vec();
        let view = self.prefs.read(cx).projects_view().to_owned();
        let mut list = v_flex().gap_2();
        if projects.is_empty() {
            list = list.child(
                v_flex()
                    .gap_2()
                    .child(Label::new(t!("projects.welcome.title")).text_2xl())
                    .child(
                        Label::new(t!("projects.empty.title"))
                            .text_sm()
                            .text_color(cx.theme().muted_foreground),
                    ),
            );
        }
        for project in &projects {
            let directory = project.directory().to_path_buf();
            list = list.child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .p_3()
                    .border_1()
                    .border_color(cx.theme().border)
                    .rounded(cx.theme().radius)
                    .child(
                        v_flex()
                            .gap_1()
                            .child(
                                Label::new(project.name())
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD),
                            )
                            .child(
                                Label::new(project.directory().display().to_string())
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground),
                            ),
                    )
                    .child(
                        Button::new(format!("project-open-{}", project.name()))
                            .ghost()
                            .label(t!("projects.action.open"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let handle = this.app_state.read(cx).handle().clone();
                                let directory = directory.clone();
                                cx.spawn(async move |this, cx| {
                                    if handle
                                        .open_project(app::ProjectLocation::new(directory))
                                        .await
                                        .is_ok()
                                        && let Some(this) = this.upgrade()
                                    {
                                        this.update(cx, |_, cx| {
                                            cx.emit(Navigate(Route::Workspace));
                                        });
                                    }
                                })
                                .detach();
                            })),
                    ),
            );
        }
        v_flex()
            .size_full()
            .p_6()
            .gap_4()
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .child(Label::new(t!("shell.sidebar.projects")).text_2xl())
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                Button::new("projects-open")
                                    .ghost()
                                    .label(t!("projects.action.open")),
                            )
                            .child(
                                Button::new("projects-new")
                                    .primary()
                                    .label(t!("projects.action.new"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        open_new_project_dialog(
                                            None,
                                            this.app_state.clone(),
                                            window,
                                            cx,
                                        );
                                    })),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("projects-grid")
                            .ghost()
                            .label(t!("projects.sort.recent"))
                            .when(view == "grid", |button| button.selected(true))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.prefs.update(cx, |prefs, cx| {
                                    prefs.set_projects_view("grid", cx);
                                });
                            })),
                    )
                    .child(
                        Button::new("projects-list")
                            .ghost()
                            .label(t!("projects.sort.name"))
                            .when(view == "list", |button| button.selected(true))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.prefs.update(cx, |prefs, cx| {
                                    prefs.set_projects_view("list", cx);
                                });
                            })),
                    ),
            )
            .child(list)
    }
}
