use gpui_kit::assets::IconName;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::dialog::{DialogFooter, DialogTitle};
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::component::label::Label;
use gpui_kit::component::{Icon, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use crate::design::closable_title;
use crate::design::{
    action_button, dialog_footer, dialog_style, dialog_title, dialog_width, input_style,
    textarea_style, typography,
};
use crate::shell::root::{Navigate, Route};
use crate::state::{AppState, ErrorCenter};

pub fn show_new_project_dialog(
    initial_prompt: Option<String>,
    app_state: Entity<AppState>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<NewProjectDialog> {
    let dialog = cx.new(|cx| NewProjectDialog::new(initial_prompt, app_state, window, cx));
    let content = dialog.clone();
    let ok_dialog = dialog.clone();
    let footer_dialog = dialog.clone();
    let footer = cx.new(move |cx| {
        let subscription = cx.observe(&footer_dialog, |_, _, cx| cx.notify());
        NewProjectFooter {
            dialog: footer_dialog.clone(),
            _subscription: subscription,
        }
    });
    window.open_dialog(cx, move |dialog_view, window, cx| {
        let ok_dialog = ok_dialog.clone();
        dialog_style(dialog_view, dialog_width(px(440.0), window), cx)
            .p(px(20.0))
            .gap(px(14.0))
            .title(closable_title(
                dialog_title(
                    DialogTitle::new().child(t!("projects.new.title")),
                    TypographyRole::ModalTitle,
                    cx,
                ),
                cx,
            ))
            .on_ok(move |_, window, cx| {
                ok_dialog.update(cx, |dialog, cx| {
                    if dialog.can_submit() {
                        dialog.submit(window, cx);
                    }
                });
                false
            })
            .child(content.clone())
            .footer(footer.clone())
    });
    dialog
}

pub fn pick_and_open_project<T: EventEmitter<Navigate>>(
    app_state: &Entity<AppState>,
    cx: &mut Context<T>,
) {
    let handle = app_state.read(cx).handle().clone();
    cx.spawn(async move |this, cx| {
        let Some(folder) = rfd::AsyncFileDialog::new().pick_folder().await else {
            return;
        };
        let location = app::ProjectLocation::new(folder.path().to_path_buf());
        match handle.open_project(location).await {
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

async fn send_pending_message(
    handle: &app::AppHandle,
    message: app::PendingAgentMessage,
) -> Result<(), app::AppError> {
    let session = handle.open_agent_session(None).await?;
    let user_message = app::UserMessage::new(message.content().to_owned())
        .with_attachments(message.attachments().to_vec());
    let request = app::AgentMessage::new(
        session,
        user_message,
        app::RunOptions {
            delivery: None,
            selection: None,
        },
    );
    handle.send_agent_message(request).await?;
    Ok(())
}

fn directory_problem(status: &app::ProjectDirectoryStatus) -> Option<SharedString> {
    if !status.exists() {
        Some(t!("projects.new.folder_missing").into())
    } else if !status.is_writable() {
        Some(t!("projects.new.folder_read_only").into())
    } else {
        None
    }
}

fn field_label(label: impl Into<SharedString>, cx: &App) -> Label {
    let size = cx.global::<AppTheme>().style.default_size;
    typography(Label::new(label), TypographyRole::FieldLabel, size, cx)
}

fn field_hint(label: impl Into<SharedString>, cx: &App) -> Label {
    let theme = cx.global::<AppTheme>();
    typography(
        Label::new(label).text_color(theme.colors.text.muted),
        TypographyRole::Caption,
        theme.style.default_size,
        cx,
    )
}

pub struct NewProjectDialog {
    app_state: Entity<AppState>,
    path: Entity<InputState>,
    prompt: Entity<TextareaState>,
    directory: Option<std::path::PathBuf>,
    status: Option<app::ProjectDirectoryStatus>,
    submitting: bool,
    error: Option<app::AppError>,
    _prompt_subscription: Subscription,
}

struct NewProjectFooter {
    dialog: Entity<NewProjectDialog>,
    _subscription: Subscription,
}

impl EventEmitter<Navigate> for NewProjectDialog {}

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
            TextareaState::new(window, cx)
                .placeholder(t!("projects.new.prompt_placeholder").into_owned())
        });
        if let Some(prompt_text) = initial_prompt.filter(|text| !text.trim().is_empty()) {
            prompt.update(cx, |input, cx| input.set_value(prompt_text, window, cx));
        }
        let prompt_subscription = cx.observe(&prompt, |_, _, cx| cx.notify());
        Self {
            app_state,
            path,
            prompt,
            directory: None,
            status: None,
            submitting: false,
            error: None,
            _prompt_subscription: prompt_subscription,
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
                            dialog.path.update(cx, |input, cx| {
                                input.set_value(directory.display().to_string(), window, cx);
                            });
                            dialog.directory = Some(directory);
                            dialog.status = Some(status);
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

    fn can_submit(&self) -> bool {
        let problem = self.status.as_ref().and_then(directory_problem);
        self.status.is_some() && problem.is_none() && !self.submitting
    }

    fn submit_label(&self, cx: &App) -> SharedString {
        let prompt_empty = self.prompt.read(cx).value().trim().is_empty();
        let non_empty = self
            .status
            .as_ref()
            .is_some_and(|status| !status.is_empty());
        if non_empty && !prompt_empty {
            t!("projects.new.remove_prompt_open").into_owned().into()
        } else if non_empty {
            t!("projects.new.open_existing").into_owned().into()
        } else {
            t!("projects.new.create").into_owned().into()
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.submitting {
            return;
        }
        let Some(directory) = self.directory.clone() else {
            self.error = Some(app::AppError::new(app::ErrorCode::from_static(
                "app.invalid_path",
            )));
            cx.notify();
            return;
        };
        let status = self.status.unwrap_or_default();
        let prompt = if status.is_empty() {
            self.prompt.read(cx).value().trim().to_owned()
        } else {
            String::new()
        };
        let handle = self.app_state.read(cx).handle().clone();
        self.submitting = true;
        self.error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = if status.is_empty() {
                let mut request = app::NewProject::new(directory);
                if !prompt.is_empty() {
                    request = request.with_message(app::PendingAgentMessage::new(prompt));
                }
                handle.create_project(request).await
            } else {
                handle
                    .open_project(app::ProjectLocation::new(directory))
                    .await
            };
            let created = result.is_ok();
            if let Some(this) = this.upgrade()
                && let Err(error) = this.update_in(cx, |dialog, window, cx| match result {
                    Ok(_) => {
                        cx.emit(Navigate(Route::Workspace));
                        window.close_dialog(cx);
                    }
                    Err(error) => {
                        dialog.submitting = false;
                        dialog.error = Some(error);
                        cx.notify();
                    }
                })
            {
                logging::warn!(reason = ?error, "new project dialog update failed");
            }
            if created
                && let Some(message) = handle.take_pending_agent_message()
                && let Err(error) = send_pending_message(&handle, message).await
                && let Err(window_error) =
                    cx.update(|_, cx| ErrorCenter::report("projects.new", error, cx))
            {
                logging::warn!(reason = ?window_error, "pending message error report failed");
            }
        })
        .detach();
    }
}

impl Render for NewProjectDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let status = self.status;
        let problem = status.as_ref().and_then(directory_problem);
        let prompt_empty = self.prompt.read(cx).value().trim().is_empty();
        let non_empty = status.as_ref().is_some_and(|status| !status.is_empty());
        let prompts_existing = non_empty && !prompt_empty;
        let folder_message = problem.or_else(|| {
            prompts_existing
                .then(|| SharedString::from(t!("projects.new.non_empty_warn").into_owned()))
        });
        let invalid_folder = folder_message.is_some();
        let path_focused = self.path.read(cx).focus_handle(cx).is_focused(window);
        let prompt_focused = self.prompt.read(cx).focus_handle(cx).is_focused(window);
        let folder_min_width =
            px((f32::from(dialog_width(px(440.0), window)) - 42.0).clamp(0.0, 180.0));
        v_flex()
            .id("new-project-dialog")
            .role(Role::Group)
            .w_full()
            .min_w_0()
            .aria_label(t!("projects.new.title"))
            .gap(px(14.0))
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap(px(6.0))
                    .child(field_label(t!("projects.new.folder_placeholder"), cx))
                    .child(
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(input_style(
                                Input::new(&self.path)
                                    .readonly(true)
                                    .flex_1()
                                    .min_w(folder_min_width),
                                cx.global::<AppTheme>().style.default_size,
                                true,
                                path_focused,
                                invalid_folder,
                                cx,
                            ))
                            .child(
                                action_button("new-project-folder", !self.submitting, cx)
                                    .outline()
                                    .icon(Icon::new(IconName::FolderOpen))
                                    .label(t!("projects.new.choose_folder"))
                                    .flex_shrink_0()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.select_folder(window, cx);
                                    })),
                            ),
                    )
                    .when_some(folder_message, |field, message| {
                        field.child(field_hint(message, cx).text_color(theme.colors.status.danger))
                    })
                    .when(!invalid_folder, |field| {
                        field.child(field_hint(t!("projects.new.folder_hint"), cx))
                    }),
            )
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap(px(6.0))
                    .child(field_label(t!("projects.new.prompt_label"), cx))
                    .child(typography(
                        textarea_style(
                            Textarea::new(&self.prompt)
                                .w_full()
                                .h(px(68.0))
                                .disabled(self.submitting),
                            !self.submitting,
                            prompt_focused,
                            false,
                            cx,
                        )
                        .p(px(10.0))
                        .rounded(theme.style.radius.sm),
                        TypographyRole::Caption,
                        theme.style.default_size,
                        cx,
                    )),
            )
            .when_some(self.error.as_ref(), |view, error| {
                view.child(
                    field_hint(crate::i18n::localize_error(error).message, cx)
                        .text_color(theme.colors.status.danger),
                )
            })
    }
}

impl Render for NewProjectFooter {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let (can_submit, submitting, submit_label) = {
            let dialog = self.dialog.read(cx);
            (
                dialog.can_submit(),
                dialog.submitting,
                dialog.submit_label(cx),
            )
        };
        let dialog = self.dialog.clone();
        dialog_footer(
            DialogFooter::new()
                .child(
                    action_button("new-project-cancel", true, cx)
                        .ghost()
                        .label(t!("shell.action.cancel"))
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                )
                .child(
                    action_button("new-project-submit", can_submit, cx)
                        .primary()
                        .loading(submitting)
                        .label(submit_label)
                        .on_click(move |_, window, cx| {
                            dialog.update(cx, |dialog, cx| dialog.submit(window, cx));
                        }),
                ),
            cx,
        )
        .bg(theme.colors.surface.raised)
        .m_0()
        .pt_2()
        .pb_0()
        .px_0()
    }
}
