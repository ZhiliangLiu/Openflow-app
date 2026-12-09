pub mod file_tree;
pub mod search;
pub mod tabs;
#[expect(
    clippy::module_inception,
    reason = "module name follows the task file layout"
)]
pub mod workspace;

pub use tabs::{CenterMode, TabStripModel, WorkspaceTabTarget};
pub use workspace::WorkspaceShell;

use gpui_kit::component::dialog::AlertDialog;
use gpui_kit::{App, ParentElement as _, SharedString, Window, div, px};
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use crate::design::{alert_dialog_style, confirm_footer, dialog_width, typography};

pub(crate) fn confirm_workspace_action(
    alert: AlertDialog,
    title: SharedString,
    confirm: SharedString,
    danger: bool,
    window: &Window,
    cx: &App,
) -> AlertDialog {
    let size = cx.global::<AppTheme>().style.default_size;
    alert_dialog_style(alert, dialog_width(px(456.), window), cx)
        .centered()
        .title(typography(div(), TypographyRole::ModalTitle, size, cx).child(title))
        .confirm()
        .footer(confirm_footer(
            t!("shell.action.cancel"),
            confirm,
            danger,
            cx,
        ))
}
