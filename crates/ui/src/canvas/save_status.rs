use gpui_kit::*;

use crate::state::AppState;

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
    _app_state: Entity<AppState>,
    _window: &mut Window,
    _cx: &mut App,
) {
    logging::info!(
        canvas = canvas.as_u64(),
        removed = external_removed,
        file_name,
        "canvas conflict dialog requested"
    );
}

pub fn open_canvas_overwrite_confirm(
    canvas: app::CanvasId,
    file_name: String,
    _app_state: Entity<AppState>,
    _window: &mut Window,
    _cx: &mut App,
) {
    logging::info!(
        canvas = canvas.as_u64(),
        file_name,
        "canvas overwrite confirmation requested"
    );
}
