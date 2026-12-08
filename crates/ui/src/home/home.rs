use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::component::label::Label;
use gpui_kit::component::{Disableable, Selectable, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;

use crate::home::new_project::open_new_project_dialog;
use crate::shell::root::{Navigate, Route};
use crate::state::{AppState, UiPreferences};

pub struct HomeView {
    app_state: Entity<AppState>,
    prefs: Entity<UiPreferences>,
    composer: Entity<TextareaState>,
    attachments: Vec<app::Attachment>,
    error: Option<app::AppError>,
    text_models: Vec<String>,
    text_models_loaded: bool,
}

impl HomeView {
    pub fn new(
        app_state: Entity<AppState>,
        prefs: Entity<UiPreferences>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let composer = cx.new(|cx| {
            TextareaState::new(window, cx).placeholder(t!("home.composer.placeholder").into_owned())
        });
        let handle = app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            let models = handle.text_provider_settings().await.map(|settings| {
                settings
                    .providers()
                    .iter()
                    .flat_map(|provider| {
                        provider
                            .config()
                            .models
                            .iter()
                            .map(|model| model.id.clone())
                            .collect::<Vec<_>>()
                    })
                    .collect::<Vec<_>>()
            });
            if let Some(this) = this.upgrade() {
                this.update(cx, |view, cx| {
                    view.text_models_loaded = true;
                    if let Ok(models) = models {
                        view.text_models = models;
                    }
                    cx.notify();
                });
            }
        })
        .detach();
        Self {
            app_state,
            prefs,
            composer,
            attachments: Vec::new(),
            error: None,
            text_models: Vec::new(),
            text_models_loaded: false,
        }
    }

    fn greeting(&self) -> String {
        let hour = local_hour();
        match hour {
            0..=11 => t!("home.greeting.morning").into_owned(),
            12..=17 => t!("home.greeting.afternoon").into_owned(),
            _ => t!("home.greeting.evening").into_owned(),
        }
    }

    fn start_creation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.composer.read(cx).value().to_string();
        if text.trim().is_empty() && self.attachments.is_empty() {
            return;
        }
        let project = self.app_state.read(cx).project().cloned();
        if project.is_none() {
            open_new_project_dialog(Some(text), self.app_state.clone(), window, cx);
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        let attachments = std::mem::take(&mut self.attachments);
        let message = app::UserMessage::new(text).with_attachments(attachments);
        self.composer
            .update(cx, |input, cx| input.set_value("", window, cx));
        cx.spawn(async move |this, cx| {
            let session = match handle.open_agent_session(None).await {
                Ok(session) => session,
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
            let request = app::AgentMessage::new(
                session,
                message,
                app::RunOptions {
                    delivery: None,
                    selection: None,
                },
            );
            if let Err(error) = handle.send_agent_message(request).await
                && let Some(this) = this.upgrade()
            {
                this.update(cx, |view, cx| {
                    view.error = Some(error);
                    cx.notify();
                });
            }
        })
        .detach();
        cx.emit(Navigate(Route::Workspace));
    }

    fn add_attachments(&mut self, cx: &mut Context<Self>) {
        if self.app_state.read(cx).project().is_none() {
            self.error = Some(app::AppError::new(app::ErrorCode::from_static(
                "app.no_project",
            )));
            cx.notify();
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            let Some(files) = rfd::AsyncFileDialog::new().pick_files().await else {
                return;
            };
            for file in files {
                if let Some(this) = this.upgrade()
                    && this.read_with(cx, |view, _| view.attachments.len() >= 20)
                {
                    break;
                }
                match handle.import_attachment(file.path().to_path_buf()).await {
                    Ok(attachment) => {
                        if let Some(this) = this.upgrade() {
                            this.update(cx, |view, cx| {
                                view.attachments.push(attachment);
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
            }
        })
        .detach();
    }

    fn restore_text_attachment(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(attachment) = self.attachments.get(index).cloned() else {
            return;
        };
        let Ok(path) = app::WorkspacePath::parse(attachment.path()) else {
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn_in(window, async move |this, cx| {
            let Ok(bytes) = handle.read_project_file(&path).await else {
                return;
            };
            let Ok(text) = String::from_utf8(bytes) else {
                return;
            };
            if let Some(this) = this.upgrade()
                && let Err(error) = this.update_in(cx, |view, window, cx| {
                    view.composer.update(cx, |input, cx| {
                        input.set_value(text, window, cx);
                    });
                    view.attachments.remove(index);
                    cx.notify();
                })
            {
                logging::warn!(reason = ?error, "attachment restore failed");
            }
        })
        .detach();
    }
}

impl gpui_kit::EventEmitter<Navigate> for HomeView {}

impl Render for HomeView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let projects = self.app_state.read(cx).projects().to_vec();
        let tasks = self.app_state.read(cx).tasks().to_vec();
        let tips_dismissed = self.prefs.read(cx).tips_dismissed();
        let has_model = !self.text_models.is_empty();
        let mut recent = v_flex().gap_2();
        for project in projects.iter().take(3) {
            let directory = project.directory().to_path_buf();
            recent = recent.child(
                Button::new(format!("home-project-{}", project.directory().display()))
                    .ghost()
                    .w_full()
                    .label(project.name())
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
                                this.update(cx, |_, cx| cx.emit(Navigate(Route::Workspace)));
                            }
                        })
                        .detach();
                    })),
            );
        }
        let mut quick = h_flex().gap_2().flex_wrap();
        for (id, key, fill) in [
            ("home-quick-blank", "home.quickstart.blank", ""),
            (
                "home-quick-storyboard",
                "home.quickstart.storyboard",
                "小说 → 分镜",
            ),
            (
                "home-quick-character",
                "home.quickstart.character",
                "角色设定集",
            ),
            ("home-quick-img2vid", "home.quickstart.img2vid", "图生视频"),
        ] {
            let label = t!(key).into_owned();
            quick = quick.child(Button::new(id).ghost().label(label).on_click(cx.listener(
                move |this, _, window, cx| {
                    if fill.is_empty() {
                        open_new_project_dialog(None, this.app_state.clone(), window, cx);
                    } else {
                        this.composer.update(cx, |input, cx| {
                            input.set_value(fill, window, cx);
                        });
                    }
                },
            )));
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
                                if let Err(error) = handle.cancel(&id) {
                                    logging::warn!(
                                        error.code = %error.code(),
                                        error.id = %error.id(),
                                        "task cancel rejected"
                                    );
                                }
                            })),
                    ),
            );
        }
        let mut attachment_row = h_flex().gap_2().flex_wrap();
        for (index, attachment) in self.attachments.iter().enumerate() {
            attachment_row = attachment_row.child(
                h_flex()
                    .gap_1()
                    .items_center()
                    .rounded(cx.theme().radius)
                    .bg(cx.theme().secondary)
                    .px_2()
                    .py_1()
                    .child(Label::new(attachment.name().to_owned()).text_xs())
                    .when(attachment.mime_type().starts_with("text/"), |row| {
                        row.child(
                            Button::new(format!("home-attachment-restore-{index}"))
                                .ghost()
                                .xsmall()
                                .label(t!("home.composer.restore_text"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.restore_text_attachment(index, window, cx);
                                })),
                        )
                    })
                    .child(
                        Button::new(format!("home-attachment-remove-{index}"))
                            .ghost()
                            .xsmall()
                            .label("×")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.attachments.remove(index);
                                cx.notify();
                            })),
                    ),
            );
        }
        v_flex()
            .id("home-page")
            .size_full()
            .overflow_y_scroll()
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
                            .label(t!("shell.sidebar.search"))
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.emit(Navigate(Route::Home));
                            })),
                    ),
            )
            .child(
                v_flex()
                    .gap_2()
                    .p_4()
                    .border_1()
                    .border_color(cx.theme().border)
                    .rounded(cx.theme().radius_lg)
                    .child(Textarea::new(&self.composer).h(px(96.0)))
                    .when(!self.attachments.is_empty(), |view| {
                        view.child(attachment_row)
                    })
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .child(
                                        Button::new("home-attach")
                                            .ghost()
                                            .label(t!("home.composer.attach"))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.add_attachments(cx);
                                            })),
                                    )
                                    .child(
                                        Label::new(if has_model {
                                            t!("home.composer.start").into_owned()
                                        } else if self.text_models_loaded {
                                            t!("home.composer.no_model").into_owned()
                                        } else {
                                            t!("home.composer.loading_model").into_owned()
                                        })
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground),
                                    ),
                            )
                            .child(
                                Button::new("home-start")
                                    .primary()
                                    .disabled(!has_model)
                                    .label(t!("home.composer.start"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.start_creation(window, cx);
                                    })),
                            ),
                    ),
            )
            .child(
                Label::new(t!("home.quickstart.title"))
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
            .when_some(self.error.as_ref(), |view, error| {
                view.child(
                    Label::new(crate::i18n::localize_error(error).message)
                        .text_xs()
                        .text_color(cx.theme().danger),
                )
            })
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
    description: Entity<TextareaState>,
    ratio: usize,
    duration: usize,
}

impl TrumanMapHomeView {
    pub fn new(_app_state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let description = cx.new(|cx| {
            TextareaState::new(window, cx).placeholder(t!("home.truman.description").into_owned())
        });
        Self {
            description,
            ratio: 0,
            duration: 0,
        }
    }
}

impl gpui_kit::EventEmitter<Navigate> for TrumanMapHomeView {}

impl Render for TrumanMapHomeView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ratios = ["16:9", "9:16", "2.39:1", "1.85:1", "4:3"];
        let durations = ["auto", "5s", "10s", "15s"];
        v_flex()
            .id("truman-page")
            .size_full()
            .overflow_y_scroll()
            .p_6()
            .gap_3()
            .child(Label::new(t!("home.truman.title")).text_2xl())
            .child(Textarea::new(&self.description).h(px(120.0)))
            .child(
                h_flex()
                    .gap_2()
                    .children(ratios.iter().enumerate().map(|(index, ratio)| {
                        Button::new(format!("truman-ratio-{index}"))
                            .ghost()
                            .label(*ratio)
                            .when(self.ratio == index, |button| button.selected(true))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.ratio = index;
                                cx.notify();
                            }))
                    })),
            )
            .child(h_flex().gap_2().children(durations.iter().enumerate().map(
                |(index, duration)| {
                    Button::new(format!("truman-duration-{index}"))
                        .ghost()
                        .label(*duration)
                        .when(self.duration == index, |button| button.selected(true))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.duration = index;
                            cx.notify();
                        }))
                },
            )))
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

fn local_hour() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs() / 3_600 % 24)
        .unwrap_or(9)
}
