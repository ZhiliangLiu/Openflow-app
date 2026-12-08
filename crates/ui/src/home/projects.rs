use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::label::Label;
use gpui_kit::component::{Disableable, Selectable, Sizable, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;

use crate::home::new_project::open_new_project_dialog;
use crate::shell::root::{Navigate, Route};
use crate::state::{AppState, UiPreferences};

pub struct ProjectsView {
    app_state: Entity<AppState>,
    prefs: Entity<UiPreferences>,
    search: Entity<InputState>,
    sort_recent: bool,
    page: usize,
    error: Option<app::AppError>,
    _subscriptions: Vec<Subscription>,
}

impl ProjectsView {
    pub fn new(
        app_state: Entity<AppState>,
        prefs: Entity<UiPreferences>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("projects.search.placeholder").into_owned())
        });
        let subscription = cx.subscribe_in(&search, window, |this, _, event, _, cx| {
            if matches!(event, InputEvent::Change) {
                this.page = 0;
                cx.notify();
            }
        });
        Self {
            app_state,
            prefs,
            search,
            sort_recent: true,
            page: 0,
            error: None,
            _subscriptions: vec![subscription],
        }
    }

    fn visible_projects(&self, cx: &Context<Self>) -> Vec<app::ProjectSummary> {
        let query = self.search.read(cx).value().to_ascii_lowercase();
        let mut projects = self
            .app_state
            .read(cx)
            .projects()
            .iter()
            .filter(|project| {
                query.is_empty()
                    || project.name().to_ascii_lowercase().contains(&query)
                    || project
                        .directory()
                        .display()
                        .to_string()
                        .to_ascii_lowercase()
                        .contains(&query)
            })
            .cloned()
            .collect::<Vec<_>>();
        if self.sort_recent {
            projects.sort_by(|left, right| right.name().cmp(left.name()));
        } else {
            projects.sort_by(|left, right| left.name().cmp(right.name()));
        }
        projects
    }

    fn open_project(&mut self, directory: std::path::PathBuf, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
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

    fn export_project(&mut self, project: app::ProjectSummary, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        let current = self
            .app_state
            .read(cx)
            .project()
            .map(|open| open.directory().to_path_buf());
        cx.spawn(async move |this, cx| {
            let name = app::project_export_file_name(project.name());
            let target = match handle.select_save_file(name).await {
                Ok(Some(target)) => target,
                Ok(None) => return,
                Err(error) => {
                    if let Some(this) = this.upgrade() {
                        this.update(cx, |view, cx| {
                            view.error = Some(error);
                            cx.notify();
                        });
                    }
                    return;
                }
            };
            let task = if current.as_deref() == Some(project.directory()) {
                handle.export_project(target)
            } else {
                handle.export_registered_project(project.directory(), target)
            };
            let outcome = match task {
                Ok(task) => task.result().await,
                Err(error) => Err(error),
            };
            if let Some(this) = this.upgrade() {
                this.update(cx, |view, cx| {
                    match outcome {
                        Ok(export) => {
                            logging::info!(
                                files = export.summary().entries(),
                                "project export finished"
                            );
                        }
                        Err(error) => view.error = Some(error),
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn forget_project(&mut self, project: app::ProjectSummary, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        let directory = project.directory().to_path_buf();
        cx.spawn(async move |this, cx| {
            let result = handle.forget_project(&directory).await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |view, cx| {
                    if let Err(error) = result {
                        view.error = Some(error);
                    } else {
                        view.app_state
                            .update(cx, |state, cx| state.refresh_projects(cx));
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn reveal_project(&mut self, project: app::ProjectSummary, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        let directory = project.directory().to_path_buf();
        cx.spawn(async move |this, cx| {
            let path = app::WorkspacePath::parse("").ok();
            let result = match path {
                Some(path) => {
                    if handle
                        .open_project(app::ProjectLocation::new(directory))
                        .await
                        .is_ok()
                    {
                        handle.reveal_project_entry(&path).await
                    } else {
                        Ok(())
                    }
                }
                None => Ok(()),
            };
            if let Err(error) = result
                && let Some(this) = this.upgrade()
            {
                this.update(cx, |view, cx| {
                    view.error = Some(error);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn start_rename(
        &mut self,
        project: app::ProjectSummary,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input =
            cx.new(|cx| InputState::new(window, cx).default_value(project.name().to_owned()));
        let directory = project.directory().to_path_buf();
        let state = self.app_state.clone();
        window.open_dialog(cx, move |dialog, _, _| {
            let input = input.clone();
            let directory = directory.clone();
            let state = state.clone();
            dialog
                .title(t!("projects.rename.title"))
                .child(Input::new(&input))
                .footer(
                    gpui_kit::component::dialog::DialogFooter::new()
                        .gap_2()
                        .child(
                            Button::new("rename-cancel")
                                .outline()
                                .label(t!("shell.action.cancel")),
                        )
                        .child(
                            Button::new("rename-save")
                                .primary()
                                .label(t!("doc.action.save"))
                                .on_click(move |_, window, cx| {
                                    let name = input.read(cx).value().trim().to_owned();
                                    if name.is_empty() {
                                        return;
                                    }
                                    let state = state.clone();
                                    let handle = state.read(cx).handle().clone();
                                    let directory = directory.clone();
                                    let state = state.clone();
                                    cx.spawn(async move |cx| {
                                        if let Err(error) =
                                            handle.rename_project(&directory, &name).await
                                        {
                                            logging::warn!(
                                                error.code = %error.code(),
                                                "project rename failed"
                                            );
                                        } else {
                                            cx.update(|cx| {
                                                state.update(cx, |state, cx| {
                                                    state.refresh_projects(cx);
                                                });
                                            });
                                        }
                                    })
                                    .detach();
                                    window.close_dialog(cx);
                                }),
                        ),
                )
        });
    }
}

impl gpui_kit::EventEmitter<Navigate> for ProjectsView {}

impl Render for ProjectsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let projects = self.visible_projects(cx);
        let total = projects.len();
        let page_count = total.div_ceil(12).max(1);
        let page = self.page.min(page_count.saturating_sub(1));
        let start = page * 12;
        let view = self.prefs.read(cx).projects_view().to_owned();
        let current = self
            .app_state
            .read(cx)
            .project()
            .map(|project| project.directory().to_path_buf());
        let cards = projects.iter().skip(start).take(12).map(|project| {
            let directory = project.directory().to_path_buf();
            let is_current = current.as_deref() == Some(directory.as_path());
            let open_project = project.clone();
            let export_project = project.clone();
            let rename_project = project.clone();
            let reveal_project = project.clone();
            let forget_project = project.clone();
            v_flex()
                .gap_2()
                .p_3()
                .border_1()
                .border_color(cx.theme().border)
                .rounded(cx.theme().radius)
                .child(
                    Label::new(project.name().to_owned())
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .child(
                    Label::new(project.directory().display().to_string())
                        .text_xs()
                        .text_color(cx.theme().muted_foreground),
                )
                .child(
                    h_flex()
                        .gap_1()
                        .flex_wrap()
                        .child(
                            Button::new(format!("project-open-{}", directory.display()))
                                .ghost()
                                .small()
                                .label(t!("projects.action.open"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.open_project(open_project.directory().to_path_buf(), cx);
                                })),
                        )
                        .child(
                            Button::new(format!("project-rename-{}", directory.display()))
                                .ghost()
                                .small()
                                .label(t!("projects.action.rename"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.start_rename(rename_project.clone(), window, cx);
                                })),
                        )
                        .child(
                            Button::new(format!("project-export-{}", directory.display()))
                                .ghost()
                                .small()
                                .label(t!("projects.action.export"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.export_project(export_project.clone(), cx);
                                })),
                        )
                        .child(
                            Button::new(format!("project-reveal-{}", directory.display()))
                                .ghost()
                                .small()
                                .label(t!("projects.action.reveal"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.reveal_project(reveal_project.clone(), cx);
                                })),
                        )
                        .child(
                            Button::new(format!("project-forget-{}", directory.display()))
                                .ghost()
                                .small()
                                .disabled(is_current)
                                .label(t!("projects.action.remove"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.forget_project(forget_project.clone(), cx);
                                })),
                        ),
                )
        });
        v_flex()
            .id("projects-page")
            .size_full()
            .overflow_y_scroll()
            .p_6()
            .gap_4()
            .when(projects.is_empty(), |view| {
                view.child(
                    v_flex()
                        .gap_2()
                        .child(Label::new(t!("projects.welcome.title")).text_2xl())
                        .child(
                            Label::new(t!("projects.empty.title"))
                                .text_sm()
                                .text_color(cx.theme().muted_foreground),
                        ),
                )
            })
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .child(Label::new(t!("shell.sidebar.projects")).text_2xl())
                    .child(
                        h_flex()
                            .gap_2()
                            .child(Input::new(&self.search).w(px(240.0)))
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
                            .label(t!("projects.view.grid"))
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
                            .label(t!("projects.view.list"))
                            .when(view == "list", |button| button.selected(true))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.prefs.update(cx, |prefs, cx| {
                                    prefs.set_projects_view("list", cx);
                                });
                            })),
                    )
                    .child(
                        Button::new("projects-sort")
                            .ghost()
                            .label(if self.sort_recent {
                                t!("projects.sort.recent")
                            } else {
                                t!("projects.sort.name")
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.sort_recent = !this.sort_recent;
                                cx.notify();
                            })),
                    ),
            )
            .child(v_flex().flex_1().min_h_0().gap_2().children(cards))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("projects-prev")
                            .ghost()
                            .label("‹")
                            .disabled(page == 0)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.page = this.page.saturating_sub(1);
                                cx.notify();
                            })),
                    )
                    .child(Label::new(format!("{} / {}", page + 1, page_count)).text_xs())
                    .child(
                        Button::new("projects-next")
                            .ghost()
                            .label("›")
                            .disabled(page + 1 >= page_count)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.page = this.page.saturating_add(1);
                                cx.notify();
                            })),
                    ),
            )
            .when_some(self.error.as_ref(), |view, error| {
                view.child(
                    Label::new(crate::i18n::localize_error(error).message)
                        .text_xs()
                        .text_color(cx.theme().danger),
                )
            })
    }
}
