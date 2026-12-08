use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::label::Label;
use gpui_kit::component::{Disableable, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;

use crate::state::AppState;

pub fn open_new_project_dialog(
    initial_prompt: Option<String>,
    app_state: Entity<AppState>,
    window: &mut Window,
    cx: &mut App,
) {
    let dialog = cx.new(|cx| NewProjectDialog::new(initial_prompt, app_state, window, cx));
    window.open_dialog(cx, move |dialog_view, _, _| {
        dialog_view
            .title(t!("projects.new.title"))
            .child(dialog.clone())
    });
}

struct NewProjectDialog {
    app_state: Entity<AppState>,
    path: Entity<InputState>,
    prompt: Entity<InputState>,
    directory: Option<std::path::PathBuf>,
    status: Option<app::ProjectDirectoryStatus>,
    error: Option<app::AppError>,
}

impl NewProjectDialog {
    fn new(
        initial_prompt: Option<String>,
        app_state: Entity<AppState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let path = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("projects.new.folder_placeholder").into_owned())
        });
        let prompt = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("projects.new.prompt_placeholder").into_owned())
        });
        if let Some(prompt_text) = initial_prompt.filter(|text| !text.trim().is_empty()) {
            prompt.update(cx, |input, cx| input.set_value(prompt_text, window, cx));
        }
        Self {
            app_state,
            path,
            prompt,
            directory: None,
            status: None,
            error: None,
        }
    }

    fn select_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn_in(window, async move |this, cx| {
            let Some(folder) = rfd::AsyncFileDialog::new().pick_folder().await else {
                return;
            };
            let directory = folder.path().to_path_buf();
            let status = handle.check_project_directory(&directory).await;
            if let Some(this) = this.upgrade()
                && let Err(error) = this.update_in(cx, |dialog, window, cx| {
                    match status {
                        Ok(status) => {
                            dialog.directory = Some(directory.clone());
                            dialog.status = Some(status);
                            dialog.path.update(cx, |input, cx| {
                                input.set_value(directory.display().to_string(), window, cx);
                            });
                            dialog.error = None;
                        }
                        Err(error) => dialog.error = Some(error),
                    }
                    cx.notify();
                })
            {
                logging::warn!(reason = ?error, "new project directory check failed");
            }
        })
        .detach();
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(directory) = self.directory.clone() else {
            self.error = Some(app::AppError::new(app::ErrorCode::from_static(
                "app.invalid_path",
            )));
            cx.notify();
            return;
        };
        let prompt = self.prompt.read(cx).value().trim().to_owned();
        let status = self.status.unwrap_or_default();
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = if status.is_empty() {
                let mut request = app::NewProject::new(directory.clone());
                if !prompt.is_empty() {
                    request = request.with_message(app::PendingAgentMessage::new(prompt.clone()));
                }
                handle.create_project(request).await
            } else {
                handle
                    .open_project(app::ProjectLocation::new(directory.clone()))
                    .await
            };
            if let Some(this) = this.upgrade()
                && let Err(error) = this.update_in(cx, |dialog, window, cx| match result {
                    Ok(_) => {
                        window.close_dialog(cx);
                    }
                    Err(error) => {
                        dialog.error = Some(error);
                        cx.notify();
                    }
                })
            {
                logging::warn!(reason = ?error, "new project dialog update failed");
            }
        })
        .detach();
    }
}

impl Render for NewProjectDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let status = self.status;
        let prompt_empty = self.prompt.read(cx).value().trim().is_empty();
        let can_submit = status.as_ref().is_some_and(|status| status.exists());
        let submit_label = match &status {
            Some(status) if !status.is_empty() && !prompt_empty => {
                t!("projects.new.remove_prompt_open")
            }
            Some(status) if !status.is_empty() => t!("projects.action.open"),
            _ => t!("projects.new.create"),
        };
        v_flex()
            .gap_3()
            .w(px(520.0))
            .child(
                Label::new(t!("projects.new.folder_hint"))
                    .text_xs()
                    .text_color(cx.theme().muted_foreground),
            )
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(Input::new(&self.path).disabled(true).w_full())
                    .child(
                        Button::new("new-project-folder")
                            .outline()
                            .label(t!("projects.new.choose_folder"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.select_folder(window, cx);
                            })),
                    ),
            )
            .child(Input::new(&self.prompt))
            .when_some(status.as_ref(), |view, status| {
                view.when(!status.is_empty() && !prompt_empty, |view| {
                    view.child(
                        Label::new(t!("projects.new.non_empty_warn"))
                            .text_xs()
                            .text_color(cx.theme().warning),
                    )
                })
            })
            .when_some(self.error.as_ref(), |view, error| {
                view.child(
                    Label::new(crate::i18n::localize_error(error).message)
                        .text_xs()
                        .text_color(cx.theme().danger),
                )
            })
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("new-project-cancel")
                            .outline()
                            .label(t!("shell.action.cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("new-project-submit")
                            .primary()
                            .disabled(!can_submit)
                            .label(submit_label)
                            .on_click(cx.listener(|this, _, window, cx| {
                                if !this.prompt.read(cx).value().trim().is_empty()
                                    && this
                                        .status
                                        .as_ref()
                                        .is_some_and(|status| !status.is_empty())
                                {
                                    this.prompt.update(cx, |input, cx| {
                                        input.set_value("", window, cx);
                                    });
                                }
                                this.submit(window, cx);
                            })),
                    ),
            )
    }
}
