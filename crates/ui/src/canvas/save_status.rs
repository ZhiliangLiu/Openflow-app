use gpui_kit::assets::IconName;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::label::Label;
use gpui_kit::component::{Icon, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use crate::design::{
    action_button, alert_dialog_style, closable_dialog, dialog_footer, dialog_style, dialog_width,
    input_style, typography,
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
    window.open_alert_dialog(cx, move |alert, window, cx| {
        let state_for_reload = state.clone();
        let state_for_overwrite = state.clone();
        let state_for_copy = state.clone();
        let reload_name = reload_name.clone();
        let overwrite_name = overwrite_name.clone();
        alert_dialog_style(alert, dialog_width(px(456.0), window), cx)
            .icon(Icon::new(IconName::TriangleAlert))
            .title(title.clone())
            .description(t!("canvas.save.conflict_body"))
            .footer(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .flex_wrap()
                    .justify_end()
                    .gap_2()
                    .child(
                        action_button("canvas-conflict-cancel", true, cx)
                            .outline()
                            .label(t!("shell.action.cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .when(!external_removed, |row| {
                        row.child(
                            action_button("canvas-conflict-reload", true, cx)
                                .outline()
                                .label(t!("canvas.save.reload"))
                                .on_click(move |_, window, cx| {
                                    confirm_reload(
                                        canvas,
                                        reload_name.clone(),
                                        state_for_reload.clone(),
                                        window,
                                        cx,
                                    );
                                }),
                        )
                    })
                    .child(
                        action_button("canvas-conflict-save-copy", true, cx)
                            .outline()
                            .label(t!("canvas.save.save_copy"))
                            .on_click(move |_, window, cx| {
                                open_save_copy_dialog(canvas, state_for_copy.clone(), window, cx);
                            }),
                    )
                    .child(
                        action_button("canvas-conflict-overwrite", true, cx)
                            .danger()
                            .label(t!("canvas.save.overwrite"))
                            .on_click(move |_, window, cx| {
                                open_canvas_overwrite_confirm(
                                    canvas,
                                    overwrite_name.clone(),
                                    state_for_overwrite.clone(),
                                    window,
                                    cx,
                                );
                            }),
                    ),
            )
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
    window.open_alert_dialog(cx, move |alert, window, cx| {
        let state = state.clone();
        alert_dialog_style(alert, dialog_width(px(440.0), window), cx)
            .icon(Icon::new(IconName::TriangleAlert))
            .title(t!("canvas.save.overwrite_title", name = file_name.clone()).into_owned())
            .description(t!("canvas.save.overwrite_body"))
            .footer(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .flex_wrap()
                    .justify_end()
                    .gap_2()
                    .child(
                        action_button("canvas-overwrite-cancel", true, cx)
                            .outline()
                            .label(t!("shell.action.cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        action_button("canvas-overwrite-confirm", true, cx)
                            .danger()
                            .label(t!("canvas.save.overwrite"))
                            .on_click(move |_, window, cx| {
                                window.close_all_dialogs(cx);
                                let observed_revision = observed_revision(&state, canvas, cx);
                                run_save(
                                    state.clone(),
                                    canvas,
                                    app::SaveResolution::Overwrite { observed_revision },
                                    cx,
                                );
                            }),
                    ),
            )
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
    window.open_alert_dialog(cx, move |alert, window, cx| {
        let state = state.clone();
        alert_dialog_style(alert, dialog_width(px(440.0), window), cx)
            .icon(Icon::new(IconName::TriangleAlert))
            .title(t!("canvas.save.reload_title", name = file_name.clone()).into_owned())
            .description(t!("canvas.save.reload_body"))
            .footer(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .flex_wrap()
                    .justify_end()
                    .gap_2()
                    .child(
                        action_button("canvas-reload-cancel", true, cx)
                            .outline()
                            .label(t!("shell.action.cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        action_button("canvas-reload-confirm", true, cx)
                            .danger()
                            .label(t!("canvas.save.reload"))
                            .on_click(move |_, window, cx| {
                                let edit_revision = state
                                    .read(cx)
                                    .handle()
                                    .canvas_view(&canvas)
                                    .map(|view| view.edit_revision());
                                let Ok(edit_revision) = edit_revision else {
                                    return;
                                };
                                window.close_all_dialogs(cx);
                                run_save(
                                    state.clone(),
                                    canvas,
                                    app::SaveResolution::Reload { edit_revision },
                                    cx,
                                );
                            }),
                    ),
            )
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
    window.open_dialog(cx, move |dialog, window, cx| {
        let state = state.clone();
        let input = input.clone();
        let theme = cx.global::<AppTheme>();
        let size = theme.style.default_size;
        let width = dialog_width(px(392.0), window);
        let input_focused = input.read(cx).focus_handle(cx).is_focused(window);
        closable_dialog(
            dialog_style(dialog, width, cx)
                .title(t!("canvas.save.copy_title").into_owned())
                .child(
                    v_flex()
                        .w_full()
                        .min_w_0()
                        .gap(theme.style.space.control_gap)
                        .child(typography(
                            Label::new(t!("canvas.save.copy_path")),
                            TypographyRole::FieldLabel,
                            size,
                            cx,
                        ))
                        .child(input_style(
                            Input::new(&input).w_full().min_w_0(),
                            size,
                            true,
                            input_focused,
                            false,
                            cx,
                        )),
                )
                .footer(dialog_footer(
                    DialogFooter::new()
                        .child(
                            action_button("canvas-save-copy-cancel", true, cx)
                                .outline()
                                .label(t!("shell.action.cancel"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            action_button("canvas-save-copy-confirm", true, cx)
                                .primary()
                                .label(t!("doc.action.save"))
                                .on_click(move |_, window, cx| {
                                    let path = input.read(cx).value().trim().to_owned();
                                    let parsed = app::WorkspacePath::parse(&path)
                                        .ok()
                                        .filter(|path| !path.as_str().is_empty());
                                    let Some(path) = parsed else {
                                        ErrorCenter::report(
                                            "canvas.save",
                                            app::AppError::new(app::ErrorCode::from_static(
                                                "app.invalid_path",
                                            )),
                                            cx,
                                        );
                                        return;
                                    };
                                    window.close_all_dialogs(cx);
                                    run_save(
                                        state.clone(),
                                        canvas,
                                        app::SaveResolution::SaveCopy(path),
                                        cx,
                                    );
                                }),
                        ),
                    cx,
                )),
        )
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
    use super::copy_path_for;

    #[test]
    fn copy_path_keeps_the_directory_and_extension() {
        let path = app::WorkspacePath::parse("scenes/Canvas.json").expect("path");
        let copy = copy_path_for(&path, "Copy").expect("copy path");
        assert_eq!(copy.as_str(), "scenes/Canvas Copy.json");
    }
}
