wit_bindgen::generate!({
    path: "wit",
    world: "interactive-plugin",
});

use exports::openflow::plugin::guest_lifecycle::Guest as LifecycleGuest;
use exports::openflow::plugin::guest_node_actions::Guest as NodeActionsGuest;
use exports::openflow::plugin::guest_ui::Guest as UiGuest;
use openflow::plugin::host_node::{clear_status, read_input, set_status};
use openflow::plugin::types::{ActionInput, Failure, HostEvent};

const ACTION_ID: &str = "tag-image";
const STATUS_WORKING: &str = "actions.working";

fn failure(code: &str) -> Failure {
    Failure {
        code: code.to_owned(),
        detail_key: None,
    }
}

fn is_cancellation(error: &Failure) -> bool {
    matches!(
        error.code.as_str(),
        "plugins.cancelled" | "cancelled" | "plugins.stale_handle" | "stale_handle"
    )
}

struct Plugin;

impl LifecycleGuest for Plugin {
    fn activate() -> Result<(), Failure> {
        Ok(())
    }

    fn deactivate() {}

    fn on_host_event(_event: HostEvent) -> Result<(), Failure> {
        Ok(())
    }
}

impl UiGuest for Plugin {
    fn render_settings() -> Result<String, Failure> {
        Err(failure("plugins.capability_unavailable"))
    }

    fn on_settings_event(_event_json: String) -> Result<String, Failure> {
        Err(failure("plugins.capability_unavailable"))
    }
}

impl NodeActionsGuest for Plugin {
    fn invoke(action_id: String, input: ActionInput) -> Result<(), Failure> {
        if action_id != ACTION_ID {
            return Err(failure("plugins.permission_denied"));
        }
        let node = input.node;
        let node_input = match read_input(&node) {
            Ok(value) => value,
            Err(error) if is_cancellation(&error) => return Ok(()),
            Err(error) => return Err(error),
        };
        if node_input.prompt.trim().is_empty() && node_input.references.is_empty() {
            return Ok(());
        }
        match set_status(&node, STATUS_WORKING, true) {
            Ok(()) => {}
            Err(error) if is_cancellation(&error) => return Ok(()),
            Err(error) => return Err(error),
        }
        match clear_status(&node) {
            Ok(()) => Ok(()),
            Err(error) if is_cancellation(&error) => Ok(()),
            Err(error) => Err(error),
        }
    }
}

export!(Plugin);
