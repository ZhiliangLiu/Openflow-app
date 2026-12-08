use gpui_kit::*;

use crate::state::AppState;

pub struct ConnectorsPage;

pub struct AddMcpServerDialog;

pub struct ConnectorDetailSheet;

pub struct A2aTeamDialog;

pub fn open_connector_approval_dialog(
    approval: app::PendingApproval,
    _app_state: Entity<AppState>,
    _window: &mut Window,
    _cx: &mut App,
) {
    logging::debug!(
        approval = %approval.id(),
        "connector approval dialog requested"
    );
}
