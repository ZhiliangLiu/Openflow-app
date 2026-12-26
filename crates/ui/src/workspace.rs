pub mod assemble_film;
pub mod assemble_film_view;
pub mod file_tree;
pub mod project_history;
pub mod project_trash;
mod prompt_readback;
pub mod seam_review;
pub mod search;
pub mod semantic_inspector;
pub mod semantic_library;
pub mod tabs;
pub mod template_preview;
#[expect(
    clippy::module_inception,
    reason = "module name follows the task file layout"
)]
pub mod workspace;

pub use assemble_film::AssembleFilmState;
pub use assemble_film_view::{AssembleFilmEvent, AssembleFilmPanel};
pub use tabs::{CenterMode, TabStripModel, WorkspaceTabTarget};

pub fn media_asset_type(path: &str) -> app::AssetType {
    let extension = path
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase())
        .unwrap_or_default();
    match extension.as_str() {
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "avif" => app::AssetType::Image,
        "mp4" | "mov" | "mkv" | "webm" | "avi" | "m4v" => app::AssetType::Video,
        "wav" | "mp3" | "flac" | "aac" | "ogg" | "m4a" | "weba" => app::AssetType::Audio,
        "md" | "markdown" | "txt" => app::AssetType::Document,
        _ => app::AssetType::Other,
    }
}
pub use workspace::{WorkspaceLocalLayout, WorkspacePanel, WorkspaceRightTab, WorkspaceShell};

#[cfg(test)]
use gpui_kit::component::dialog::AlertDialog;
#[cfg(test)]
use gpui_kit::{App, SharedString, Window, px};
#[cfg(test)]
use rust_i18n::t;

#[cfg(test)]
use crate::design::{alert_dialog_style, confirm_footer, dialog_width};

#[cfg(test)]
pub(crate) fn confirm_workspace_action(
    alert: AlertDialog,
    title: SharedString,
    confirm: SharedString,
    danger: bool,
    window: &Window,
    cx: &App,
) -> AlertDialog {
    alert_dialog_style(alert, dialog_width(px(456.), window), cx)
        .centered()
        .title(title)
        .confirm()
        .footer(confirm_footer(
            t!("shell.action.cancel"),
            confirm,
            danger,
            cx,
        ))
}
