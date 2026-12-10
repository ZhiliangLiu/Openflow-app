use std::path::PathBuf;

use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Size, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use crate::design::dialog::{
    AppDialog, AppDialogWindowExt, DialogActions, DialogSize, DialogVariant,
};
use crate::design::toast::Toast;
use crate::design::{
    Field, InlineAlert, StatusTone, action_button, input_style, textarea_style, typography,
};
use crate::shell::root::{Navigate, Route};
use crate::state::{AppState, ErrorCenter};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FolderPick {
    Selected(PathBuf),
    Cancelled,
    Failed,
}

pub(crate) async fn pick_folder(prompt: SharedString, cx: &mut AsyncApp) -> FolderPick {
    let receiver = cx.update(|cx| {
        cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(prompt),
        })
    });
    match receiver.await {
        Ok(Ok(Some(paths))) => paths
            .into_iter()
            .next()
            .map(FolderPick::Selected)
            .unwrap_or(FolderPick::Cancelled),
        Ok(Ok(None)) => FolderPick::Cancelled,
        Ok(Err(_)) => {
            logging::warn!("folder picker failed to open");
            FolderPick::Failed
        }
        Err(_) => {
            logging::warn!("folder picker channel closed");
            FolderPick::Failed
        }
    }
}

pub(crate) fn surface_picker_failure(cx: &mut AsyncApp) {
    let message = t!("projects.new.picker_error").into_owned();
    cx.update(|cx| {
        let Some(window) = cx.active_window() else {
            logging::warn!("folder picker error had no active window");
            return;
        };
        if let Err(error) = window.update(cx, |_, window, cx| {
            Toast::error(message).push(window, cx);
        }) {
            logging::warn!(reason = %error, "folder picker error toast failed");
        }
    });
}

pub fn show_new_project_dialog(
    initial_prompt: Option<String>,
    app_state: Entity<AppState>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<NewProjectDialog> {
    let dialog = cx.new(|cx| NewProjectDialog::new(initial_prompt, app_state, window, cx));
    let content = dialog.clone();
    window.open_app_dialog(cx, move |_, cx| {
        let (can_submit, label) = {
            let dialog = content.read(cx);
            (dialog.can_submit(), dialog.submit_label(cx))
        };
        let submit = content.clone();
        AppDialog::new("new-project")
            .variant(DialogVariant::Form)
            .size(DialogSize::Medium)
            .title(t!("projects.new.title"))
            .actions(
                DialogActions::new()
                    .cancel(t!("shell.action.cancel"))
                    .primary(label)
                    .primary_disabled(!can_submit),
            )
            .child(content.clone())
            .on_confirm(move |_, window, cx| {
                submit.update(cx, |dialog, cx| dialog.submit(window, cx));
                false
            })
    });
    dialog
}

pub fn pick_and_open_project<T: EventEmitter<Navigate>>(
    app_state: &Entity<AppState>,
    cx: &mut Context<T>,
) {
    let handle = app_state.read(cx).handle().clone();
    let prompt = t!("projects.action.open").into_owned();
    cx.spawn(async move |this, cx| {
        let folder = match pick_folder(SharedString::from(prompt), cx).await {
            FolderPick::Selected(folder) => folder,
            FolderPick::Cancelled => return,
            FolderPick::Failed => {
                surface_picker_failure(cx);
                return;
            }
        };
        let location = app::ProjectLocation::new(folder);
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SubmissionAction {
    Blocked,
    Create { prompt: bool },
    Open,
}

pub(crate) fn submission_action(
    has_directory: bool,
    status: Option<(bool, bool, bool)>,
    checking: bool,
    submitting: bool,
    prompt_nonempty: bool,
) -> SubmissionAction {
    if submitting || checking || !has_directory {
        return SubmissionAction::Blocked;
    }
    let Some((exists, writable, empty)) = status else {
        return SubmissionAction::Blocked;
    };
    if !exists || !writable {
        return SubmissionAction::Blocked;
    }
    if empty {
        SubmissionAction::Create {
            prompt: prompt_nonempty,
        }
    } else {
        SubmissionAction::Open
    }
}

pub struct NewProjectDialog {
    app_state: Entity<AppState>,
    path: Entity<InputState>,
    prompt: Entity<TextareaState>,
    directory: Option<PathBuf>,
    status: Option<app::ProjectDirectoryStatus>,
    checking: bool,
    submitting: bool,
    error: Option<app::AppError>,
    picker_failed: bool,
    _prompt_subscription: Subscription,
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
            InputState::new(window, cx).placeholder(t!("projects.new.folder_example").into_owned())
        });
        let prompt = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(t!("projects.new.prompt_placeholder").into_owned())
        });
        if let Some(prompt_text) = initial_prompt.filter(|text| !text.trim().is_empty()) {
            prompt.update(cx, |input, cx| input.set_value(prompt_text, window, cx));
        }
        let prompt_subscription = cx.observe_in(&prompt, window, |_, _, window, cx| {
            window.refresh();
            cx.notify();
        });
        Self {
            app_state,
            path,
            prompt,
            directory: None,
            status: None,
            checking: false,
            submitting: false,
            error: None,
            picker_failed: false,
            _prompt_subscription: prompt_subscription,
        }
    }

    fn submission(&self, prompt_nonempty: bool) -> SubmissionAction {
        submission_action(
            self.directory.is_some(),
            self.status
                .map(|status| (status.exists(), status.is_writable(), status.is_empty())),
            self.checking,
            self.submitting,
            prompt_nonempty,
        )
    }

    fn can_submit(&self) -> bool {
        !matches!(self.submission(false), SubmissionAction::Blocked)
    }

    fn disabled_reason(&self) -> Option<SharedString> {
        if self.submitting {
            return Some(
                if self.status.as_ref().is_some_and(|status| status.is_empty()) {
                    t!("projects.new.creating").into()
                } else {
                    t!("projects.new.submitting").into()
                },
            );
        }
        if self.checking {
            return Some(t!("projects.new.checking").into());
        }
        if self.directory.is_none() || self.status.is_none() {
            return Some(t!("projects.new.select_to_create").into());
        }
        self.status.as_ref().and_then(directory_problem)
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

    fn select_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.checking || self.submitting {
            return;
        }
        self.checking = true;
        self.error = None;
        self.picker_failed = false;
        window.refresh();
        cx.notify();
        let handle = self.app_state.read(cx).handle().clone();
        let prompt = t!("projects.new.choose_folder").into_owned();
        cx.spawn_in(window, async move |this, cx| {
            let pick = pick_folder(SharedString::from(prompt), cx).await;
            match pick {
                FolderPick::Cancelled => {
                    if let Some(this) = this.upgrade()
                        && let Err(error) = this.update_in(cx, |dialog, window, cx| {
                            dialog.checking = false;
                            window.refresh();
                            cx.notify();
                        })
                    {
                        logging::warn!(reason = %error, "new project dialog update failed");
                    }
                }
                FolderPick::Failed => {
                    if let Some(this) = this.upgrade()
                        && let Err(error) = this.update_in(cx, |dialog, window, cx| {
                            dialog.checking = false;
                            dialog.picker_failed = true;
                            window.refresh();
                            cx.notify();
                        })
                    {
                        logging::warn!(reason = %error, "new project dialog update failed");
                    }
                }
                FolderPick::Selected(path) => {
                    if let Some(this) = this.upgrade()
                        && let Err(error) = this.update_in(cx, |dialog, window, cx| {
                            dialog.path.update(cx, |input, cx| {
                                input.set_value(path.display().to_string(), window, cx);
                            });
                            dialog.directory = None;
                            dialog.status = None;
                            dialog.error = None;
                            window.refresh();
                            cx.notify();
                        })
                    {
                        logging::warn!(reason = %error, "new project dialog update failed");
                    }
                    let status = handle.check_project_directory(&path).await;
                    if let Some(this) = this.upgrade()
                        && let Err(error) = this.update_in(cx, |dialog, window, cx| {
                            dialog.checking = false;
                            match status {
                                Ok(status) => {
                                    dialog.path.update(cx, |input, cx| {
                                        input.set_value(path.display().to_string(), window, cx);
                                    });
                                    dialog.directory = Some(path);
                                    dialog.status = Some(status);
                                    dialog.error = None;
                                }
                                Err(error) => {
                                    dialog.directory = None;
                                    dialog.status = None;
                                    dialog.error = Some(error);
                                }
                            }
                            window.refresh();
                            cx.notify();
                        })
                    {
                        logging::warn!(reason = %error, "new project dialog update failed");
                    }
                }
            }
        })
        .detach();
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prompt_text = self.prompt.read(cx).value().trim().to_owned();
        let action = self.submission(!prompt_text.is_empty());
        let (creates, prompt_nonempty) = match action {
            SubmissionAction::Blocked => return,
            SubmissionAction::Create { prompt } => (true, prompt),
            SubmissionAction::Open => (false, false),
        };
        let Some(directory) = self.directory.clone() else {
            return;
        };
        let prompt = if prompt_nonempty {
            prompt_text
        } else {
            String::new()
        };
        let handle = self.app_state.read(cx).handle().clone();
        self.submitting = true;
        self.error = None;
        self.picker_failed = false;
        window.refresh();
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = if creates {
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
                        window.refresh();
                        cx.notify();
                    }
                })
            {
                logging::warn!(reason = %error, "new project dialog update failed");
            }
            if created
                && creates
                && let Some(message) = handle.take_pending_agent_message()
                && let Err(error) = send_pending_message(&handle, message).await
                && let Err(window_error) =
                    cx.update(|_, cx| ErrorCenter::report("projects.new", error, cx))
            {
                logging::warn!(reason = %window_error, "pending message error report failed");
            }
        })
        .detach();
    }
}

impl Render for NewProjectDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let size = theme.style.default_size;
        let status = self.status;
        let problem = status.as_ref().and_then(directory_problem);
        let prompt_empty = self.prompt.read(cx).value().trim().is_empty();
        let non_empty = status.as_ref().is_some_and(|status| !status.is_empty());
        let path_focused = self.path.read(cx).focus_handle(cx).is_focused(window);
        let prompt_focused = self.prompt.read(cx).focus_handle(cx).is_focused(window);
        let field = problem
            .clone()
            .map(|problem| {
                Field::new(t!("projects.new.folder_placeholder"))
                    .required()
                    .error(Some(problem))
            })
            .unwrap_or_else(|| {
                Field::new(t!("projects.new.folder_placeholder"))
                    .required()
                    .description(t!("projects.new.folder_hint"))
            })
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_start()
                    .gap(theme.style.space.control_gap)
                    .child(input_style(
                        Input::new(&self.path).readonly(true).flex_1().min_w_0(),
                        size,
                        !self.submitting && !self.checking,
                        path_focused,
                        problem.is_some(),
                        cx,
                    ))
                    .child(
                        action_button("new-project-folder", !self.submitting && !self.checking, cx)
                            .outline()
                            .icon(Icon::new(crate::design::icons::concept(
                                crate::design::icons::Concept::FolderOpen,
                            )))
                            .label(t!("projects.new.choose_folder"))
                            .flex_shrink_0()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.select_folder(window, cx);
                            })),
                    ),
            );
        let prompt_field = Field::new(t!("projects.new.prompt_label")).child(textarea_style(
            Textarea::new(&self.prompt)
                .w_full()
                .h(theme.style.size_metrics(Size::Medium).input_height * 2.)
                .disabled(self.submitting),
            !self.submitting,
            prompt_focused,
            false,
            cx,
        ));
        let reason = self.disabled_reason();
        v_flex()
            .id("new-project-dialog")
            .w_full()
            .min_w_0()
            .gap(theme.style.space.section_gap)
            .child(field)
            .child(prompt_field)
            .when_some(reason, |body, reason| {
                let text = reason.clone();
                body.child(
                    typography(
                        div().id("new-project-disabled-reason"),
                        TypographyRole::Caption,
                        size,
                        cx,
                    )
                    .text_color(theme.colors.text.muted)
                    .child(reason)
                    .tooltip(move |window, cx| Tooltip::new(text.clone()).build(window, cx)),
                )
            })
            .when(non_empty && !prompt_empty, |body| {
                body.child(
                    InlineAlert::new("new-project-nonempty", t!("projects.new.non_empty_warn"))
                        .tone(StatusTone::Warning),
                )
            })
            .when(self.picker_failed, |body| {
                body.child(
                    InlineAlert::new("new-project-picker", t!("projects.new.picker_error"))
                        .tone(StatusTone::Danger),
                )
            })
            .when_some(self.error.as_ref(), |body, error| {
                body.child(
                    InlineAlert::new(
                        "new-project-error",
                        crate::i18n::localize_error(error).message,
                    )
                    .tone(StatusTone::Danger),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use app::test_support::TestAppHarness;
    use gpui_kit::component::{Root, WindowExt as _};
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AppContext as _, Context, IntoElement, Render, Styled as _, TestAppContext, Window, div,
    };
    use theme::{ThemePreference, ThemeRegistry};

    use super::{NewProjectDialog, SubmissionAction, show_new_project_dialog, submission_action};
    use crate::state::AppState;

    fn install_test_theme(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
        });
    }

    #[gpui_kit::test]
    fn folder_picker_cancel_keeps_the_validated_folder(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        install_test_theme(cx);
        let handle = harness.handle();
        let app_state = cx.update(|cx| cx.new(|cx| AppState::new(handle, cx)));
        let (dialog, window) =
            cx.add_window_view(|window, cx| NewProjectDialog::new(None, app_state, window, cx));
        let previous = PathBuf::from("/previous/project");
        window.update(|_, cx| {
            dialog.update(cx, |dialog, _| {
                dialog.directory = Some(previous.clone());
                dialog.status = Some(app::ProjectDirectoryStatus::new(true, true, true));
            });
        });
        window
            .update(|window, cx| dialog.update(cx, |dialog, cx| dialog.select_folder(window, cx)));
        window.run_until_parked();
        assert!(window.did_prompt_for_paths());
        window.simulate_path_prompt_response(|_| None);
        window.run_until_parked();
        window.update(|_, cx| {
            let dialog = dialog.read(cx);
            assert_eq!(dialog.directory.as_deref(), Some(previous.as_path()));
            assert_eq!(dialog.status.map(|status| status.exists()), Some(true));
            assert_eq!(dialog.status.map(|status| status.is_empty()), Some(true));
            assert!(!dialog.checking);
            assert!(dialog.error.is_none());
            assert!(!dialog.picker_failed);
        });
        assert!(!window.did_prompt_for_paths());
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[gpui_kit::test]
    fn enter_on_an_unvalidated_new_project_creates_nothing(cx: &mut TestAppContext) {
        struct DialogHost;

        impl Render for DialogHost {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().size_full()
            }
        }

        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        install_test_theme(cx);
        let handle = harness.handle();
        let app_state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
        let (_, window) =
            cx.add_window_view(|window, cx| Root::new(cx.new(|_| DialogHost), window, cx));
        window.update(|window, cx| {
            show_new_project_dialog(None, app_state, window, cx);
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            assert!(window.has_active_dialog(cx));
            window.press("enter", cx);
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            assert!(window.has_active_dialog(cx));
            assert!(window.try_find("new-project-disabled-reason").is_some());
        });
        let projects = runtime
            .block_on(handle.list_projects())
            .expect("list projects");
        assert!(projects.is_empty());
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[gpui_kit::test]
    fn submit_ignores_repeated_and_unvalidated_calls(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        install_test_theme(cx);
        let handle = harness.handle();
        let app_state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
        let (dialog, window) =
            cx.add_window_view(|window, cx| NewProjectDialog::new(None, app_state, window, cx));
        window.update(|window, cx| {
            dialog.update(cx, |dialog, cx| {
                dialog.submit(window, cx);
                assert!(!dialog.submitting);
                assert!(dialog.error.is_none());
                dialog.submitting = true;
                dialog.submit(window, cx);
                assert!(dialog.submitting);
                dialog.submitting = false;
            });
        });
        let projects = runtime
            .block_on(handle.list_projects())
            .expect("list projects");
        assert!(projects.is_empty());
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[test]
    fn submission_action_matches_validated_directory_and_prompt() {
        let empty = Some((true, true, true));
        let nonempty = Some((true, true, false));
        assert_eq!(
            submission_action(false, None, false, false, false),
            SubmissionAction::Blocked
        );
        assert_eq!(
            submission_action(true, empty, true, false, false),
            SubmissionAction::Blocked
        );
        assert_eq!(
            submission_action(true, empty, false, true, false),
            SubmissionAction::Blocked
        );
        assert_eq!(
            submission_action(true, Some((false, true, true)), false, false, false),
            SubmissionAction::Blocked
        );
        assert_eq!(
            submission_action(true, Some((true, false, true)), false, false, false),
            SubmissionAction::Blocked
        );
        assert_eq!(
            submission_action(true, empty, false, false, false),
            SubmissionAction::Create { prompt: false }
        );
        assert_eq!(
            submission_action(true, empty, false, false, true),
            SubmissionAction::Create { prompt: true }
        );
        assert_eq!(
            submission_action(true, nonempty, false, false, true),
            SubmissionAction::Open
        );
    }
}
