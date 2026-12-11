pub mod creative_studio;
pub mod creative_studio_view;
pub mod file_tree;
pub mod pose_studio;
pub mod project_history;
pub mod project_trash;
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

pub use creative_studio::{CanvasInlinePromptState, CreativeStudioDrawer, CreativeStudioState};
pub use creative_studio_view::{CreativeStudioEvent, CreativeStudioPanel};
pub use tabs::{CenterMode, TabStripModel, WorkspaceTabTarget};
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
