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

use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::dialog::{AlertDialog, Cancel, Confirm, DialogFooter};
use gpui_kit::{App, ParentElement as _, SharedString, Window, div, px};
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use crate::design::{action_button, alert_dialog_style, dialog_footer, dialog_width, typography};

pub(crate) fn confirm_workspace_action(
    alert: AlertDialog,
    title: SharedString,
    confirm: SharedString,
    danger: bool,
    window: &Window,
    cx: &App,
) -> AlertDialog {
    let size = cx.global::<AppTheme>().style.default_size;
    let confirm_button = action_button("workspace-confirm", true, cx).label(confirm);
    let confirm_button = if danger {
        confirm_button.danger()
    } else {
        confirm_button.primary()
    };
    alert_dialog_style(alert, dialog_width(px(456.), window), cx)
        .centered()
        .title(typography(div(), TypographyRole::ModalTitle, size, cx).child(title))
        .confirm()
        .footer(
            dialog_footer(DialogFooter::new(), cx)
                .child(
                    action_button("workspace-cancel", true, cx)
                        .outline()
                        .label(t!("shell.action.cancel"))
                        .on_click(|_, window, cx| window.dispatch_action(Box::new(Cancel), cx)),
                )
                .child(confirm_button.on_click(|_, window, cx| {
                    window.dispatch_action(Box::new(Confirm { secondary: false }), cx)
                })),
        )
}
