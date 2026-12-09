use gpui_kit::base::v_flex;
use gpui_kit::component::WindowExt;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::*;
use rust_i18n::t;
use theme::AppTheme;

use crate::design::dialog::AppDialogWindowExt;
use crate::design::{
    AppDialog, DialogActions, DialogSize, DialogVariant, Field, action_button, input_style,
};
use crate::state::{AppState, ErrorCenter};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CanvasSaveBadgeState {
    Saved,
    Unsaved,
    Saving,
    Conflict,
    Failed,
}

pub fn canvas_save_badge(state: &app::CanvasSaveState) -> CanvasSaveBadgeState {
    if state.external_change().is_some() {
        CanvasSaveBadgeState::Conflict
    } else if state.save_error().is_some() {
        CanvasSaveBadgeState::Failed
    } else if state.is_modified() {
        CanvasSaveBadgeState::Unsaved
    } else {
        CanvasSaveBadgeState::Saved
    }
}

pub fn open_canvas_conflict_dialog(
    canvas: app::CanvasId,
    file_name: String,
    external_removed: bool,
    app_state: Entity<AppState>,
    window: &mut Window,
    cx: &mut App,
) {
    let state = app_state.clone();
    let title = t!("canvas.save.conflict_title", name = file_name.as_str()).into_owned();
    let reload_name = file_name.clone();
    let overwrite_name = file_name.clone();
    window.open_app_dialog(cx, move |_, cx| {
        let state_for_reload = state.clone();
        let state_for_overwrite = state.clone();
        let state_for_copy = state.clone();
        let reload_name = reload_name.clone();
        let overwrite_name = overwrite_name.clone();
        let gap = cx.global::<AppTheme>().style.space.control_gap;
        let mut body = v_flex().w_full().gap(gap).child(
            action_button("canvas-conflict-save-copy", true, cx)
                .outline()
                .label(t!("canvas.save.save_copy"))
                .on_click(move |_, window, cx| {
                    window.close_all_dialogs(cx);
                    open_save_copy_dialog(canvas, state_for_copy.clone(), window, cx);
                }),
        );
        if !external_removed {
            body = body.child(
                action_button("canvas-conflict-reload", true, cx)
                    .outline()
                    .label(t!("canvas.save.reload"))
                    .on_click(move |_, window, cx| {
                        window.close_all_dialogs(cx);
                        confirm_reload(
                            canvas,
                            reload_name.clone(),
                            state_for_reload.clone(),
                            window,
                            cx,
                        );
                    }),
            );
        }
        AppDialog::new("canvas-conflict")
            .variant(DialogVariant::Destructive)
            .title(title.clone())
            .subtitle(t!("canvas.save.conflict_body"))
            .child(body)
            .actions(
                DialogActions::new()
                    .cancel(t!("shell.action.cancel"))
                    .primary(t!("canvas.save.overwrite")),
            )
            .on_confirm(move |_, window, cx| {
                window.close_all_dialogs(cx);
                open_canvas_overwrite_confirm(
                    canvas,
                    overwrite_name.clone(),
                    state_for_overwrite.clone(),
                    window,
                    cx,
                );
                false
            })
    });
}

pub fn open_canvas_overwrite_confirm(
    canvas: app::CanvasId,
    file_name: String,
    app_state: Entity<AppState>,
    window: &mut Window,
    cx: &mut App,
) {
    let state = app_state.clone();
    window.open_app_dialog(cx, move |_, _| {
        let state = state.clone();
        AppDialog::new("canvas-overwrite")
            .variant(DialogVariant::Destructive)
            .title(t!("canvas.save.overwrite_title", name = file_name.clone()).into_owned())
            .subtitle(t!("canvas.save.overwrite_body"))
            .actions(
                DialogActions::new()
                    .cancel(t!("shell.action.cancel"))
                    .primary(t!("canvas.save.overwrite")),
            )
            .on_confirm(move |_, _, cx| {
                let observed_revision = observed_revision(&state, canvas, cx);
                run_save(
                    state.clone(),
                    canvas,
                    app::SaveResolution::Overwrite { observed_revision },
                    cx,
                );
                true
            })
    });
}

fn confirm_reload(
    canvas: app::CanvasId,
    file_name: String,
    app_state: Entity<AppState>,
    window: &mut Window,
    cx: &mut App,
) {
    let state = app_state.clone();
    window.open_app_dialog(cx, move |_, _| {
        let state = state.clone();
        AppDialog::new("canvas-reload")
            .variant(DialogVariant::Destructive)
            .title(t!("canvas.save.reload_title", name = file_name.clone()).into_owned())
            .subtitle(t!("canvas.save.reload_body"))
            .actions(
                DialogActions::new()
                    .cancel(t!("shell.action.cancel"))
                    .primary(t!("canvas.save.reload")),
            )
            .on_confirm(move |_, _, cx| {
                let edit_revision = state
                    .read(cx)
                    .handle()
                    .canvas_view(&canvas)
                    .map(|view| view.edit_revision());
                let Ok(edit_revision) = edit_revision else {
                    return false;
                };
                run_save(
                    state.clone(),
                    canvas,
                    app::SaveResolution::Reload { edit_revision },
                    cx,
                );
                true
            })
    });
}

fn open_save_copy_dialog(
    canvas: app::CanvasId,
    app_state: Entity<AppState>,
    window: &mut Window,
    cx: &mut App,
) {
    let suggestion = app_state
        .read(cx)
        .handle()
        .canvas_view(&canvas)
        .ok()
        .and_then(|view| copy_path_for(view.path(), &t!("canvas.duplicate.suffix")))
        .map(|path| path.as_str().to_owned())
        .unwrap_or_default();
    let input = cx.new(|cx| InputState::new(window, cx).default_value(suggestion));
    let state = app_state.clone();
    window.open_app_dialog(cx, move |window, cx| {
        let state = state.clone();
        let input = input.clone();
        let size = cx.global::<AppTheme>().style.default_size;
        let focused = input.read(cx).focus_handle().is_focused(window);
        AppDialog::new("canvas-save-copy")
            .size(DialogSize::Small)
            .title(t!("canvas.save.copy_title"))
            .child(Field::new(t!("canvas.save.copy_path")).child(input_style(
                Input::new(&input).w_full().min_w_0(),
                size,
                true,
                focused,
                false,
                cx,
            )))
            .actions(
                DialogActions::new()
                    .cancel(t!("shell.action.cancel"))
                    .primary(t!("doc.action.save")),
            )
            .on_confirm(move |_, _, cx| {
                let path = input.read(cx).value().trim().to_owned();
                let parsed = app::WorkspacePath::parse(&path)
                    .ok()
                    .filter(|path| !path.as_str().is_empty());
                let Some(path) = parsed else {
                    ErrorCenter::report(
                        "canvas.save",
                        app::AppError::new(app::ErrorCode::from_static("app.invalid_path")),
                        cx,
                    );
                    return false;
                };
                run_save(
                    state.clone(),
                    canvas,
                    app::SaveResolution::SaveCopy(path),
                    cx,
                );
                true
            })
    });
}

fn observed_revision(
    app_state: &Entity<AppState>,
    canvas: app::CanvasId,
    cx: &App,
) -> Option<app::FileRevision> {
    app_state
        .read(cx)
        .canvas_save_state(&canvas)
        .and_then(|state| match state.external_change() {
            Some(app::ExternalFileChange::Modified { revision }) => Some(revision.clone()),
            Some(app::ExternalFileChange::Removed) | None => None,
            Some(_) => None,
        })
}

fn run_save(
    app_state: Entity<AppState>,
    canvas: app::CanvasId,
    resolution: app::SaveResolution,
    cx: &mut App,
) {
    let handle = app_state.read(cx).handle().clone();
    cx.spawn(async move |cx| {
        if let Err(error) = handle.save_canvas(&canvas, Some(resolution)).await {
            logging::warn!(
                error.code = %error.code(),
                error.id = %error.id(),
                "canvas save resolution failed"
            );
            cx.update(|cx| ErrorCenter::report("canvas.save", error, cx));
        }
    })
    .detach();
}

fn copy_path_for(path: &app::WorkspacePath, suffix: &str) -> Option<app::WorkspacePath> {
    let text = path.as_str();
    let (directory, file_name) = match text.rsplit_once('/') {
        Some((directory, file_name)) => (Some(directory), file_name),
        None => (None, text),
    };
    let (stem, extension) = match file_name.rsplit_once('.') {
        Some((stem, extension)) => (stem, Some(extension)),
        None => (file_name, None),
    };
    let copy_name = match extension {
        Some(extension) => format!("{stem} {suffix}.{extension}"),
        None => format!("{stem} {suffix}"),
    };
    let candidate = match directory {
        Some(directory) => format!("{directory}/{copy_name}"),
        None => copy_name,
    };
    app::WorkspacePath::parse(&candidate).ok()
}

#[cfg(test)]
mod tests {
    extern crate gpui_kit as gpui;

    use super::{copy_path_for, open_canvas_conflict_dialog, open_canvas_overwrite_confirm};
    use app::test_support::TestAppHarness;
    use gpui_kit::component::{Root, WindowExt as _};
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        App, AppContext as _, Context, IntoElement, Render, TestAppContext, Window, div,
    };
    use theme::{ThemePreference, ThemeRegistry};

    use crate::state::AppState;

    fn install_theme(cx: &mut App) {
        gpui_kit::init(cx);
        theme::install(
            ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
            cx,
        );
    }

    struct DialogHost;

    impl Render for DialogHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    #[test]
    fn copy_path_keeps_the_directory_and_extension() {
        let path = app::WorkspacePath::parse("scenes/Canvas.json").expect("path");
        let copy = copy_path_for(&path, "Copy").expect("copy path");
        assert_eq!(copy.as_str(), "scenes/Canvas Copy.json");
    }

    #[gpui_kit::test]
    fn destructive_dialog_cancel_leaves_the_disk_version_untouched(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        let handle = harness.handle();
        let project_directory = tempfile::tempdir().expect("project directory");
        let project = runtime
            .block_on(
                handle.create_project(app::NewProject::new(project_directory.path().to_path_buf())),
            )
            .expect("project");
        let relative = app::WorkspacePath::parse("画布1.json").expect("canvas path");
        let view = runtime
            .block_on(handle.open_canvas(&relative))
            .expect("canvas view");
        let canvas = *view.id();
        let canvas_path = project.directory().join("画布1.json");
        let before = std::fs::read(&canvas_path).expect("canvas bytes");

        cx.update(install_theme);
        let (_, window) =
            cx.add_window_view(|window, cx| Root::new(cx.new(|_| DialogHost), window, cx));
        window.update(|window, cx| {
            let app_state = cx.new(|cx| AppState::new(handle.clone(), cx));
            open_canvas_overwrite_confirm(canvas, "画布1.json".to_owned(), app_state, window, cx);
        });
        window.run_until_parked();
        window.update(|window, cx| {
            assert!(window.has_active_dialog(cx));
            window.draw(cx).clear(cx);
            window.press("escape", cx);
        });
        window.run_until_parked();
        window.update(|window, cx| window.draw(cx).clear(cx));
        window.run_until_parked();
        window.update(|window, cx| assert!(!window.has_active_dialog(cx)));
        let after = std::fs::read(&canvas_path).expect("canvas bytes");
        assert_eq!(before, after, "cancel must not write the canvas");

        window.update(|window, cx| {
            let app_state = cx.new(|cx| AppState::new(handle.clone(), cx));
            open_canvas_conflict_dialog(
                canvas,
                "画布1.json".to_owned(),
                false,
                app_state,
                window,
                cx,
            );
        });
        window.run_until_parked();
        window.update(|window, cx| {
            assert!(window.has_active_dialog(cx));
            window.draw(cx).clear(cx);
            window.press("escape", cx);
        });
        window.run_until_parked();
        window.update(|window, cx| window.draw(cx).clear(cx));
        window.run_until_parked();
        window.update(|window, cx| assert!(!window.has_active_dialog(cx)));
        let conflict_after = std::fs::read(&canvas_path).expect("canvas bytes");
        assert_eq!(
            before, conflict_after,
            "cancel must not write the canvas or open the overwrite path"
        );
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }
}
