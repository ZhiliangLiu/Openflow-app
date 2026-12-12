wit_bindgen::generate!({
    path: "wit",
    world: "interactive-plugin",
});

use std::sync::{Mutex, MutexGuard, OnceLock};

use exports::openflow::plugin::guest_lifecycle::Guest as LifecycleGuest;
use exports::openflow::plugin::guest_node_actions::Guest as NodeActionsGuest;
use exports::openflow::plugin::guest_ui::Guest as UiGuest;
use openflow::plugin::host_node::{clear_status, read_input, set_status};
use openflow::plugin::types::{ActionInput, Failure, HostEvent};

const ACTION_ID: &str = "tag-image";
const STATUS_WORKING: &str = "actions.working";
const MAX_REMEMBERED_CANCELLATIONS: usize = 64;

#[derive(Default)]
struct State {
    cancelled: Vec<String>,
}

fn state() -> &'static Mutex<State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(State::default()))
}

fn lock_state() -> MutexGuard<'static, State> {
    match state().lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

fn failure(code: &str) -> Failure {
    Failure {
        code: code.to_owned(),
        detail_key: None,
    }
}

fn is_cancelled(token: &str) -> bool {
    lock_state()
        .cancelled
        .iter()
        .any(|cancelled| cancelled == token)
}

fn remember_cancel(token: String) {
    let mut state = lock_state();
    if state.cancelled.len() >= MAX_REMEMBERED_CANCELLATIONS {
        state.cancelled.remove(0);
    }
    state.cancelled.push(token);
}

struct Plugin;

impl LifecycleGuest for Plugin {
    fn activate() -> Result<(), Failure> {
        Ok(())
    }

    fn deactivate() {
        lock_state().cancelled.clear();
    }

    fn on_host_event(event: HostEvent) -> Result<(), Failure> {
        match event {
            HostEvent::NodeCancelled(lease) => remember_cancel(lease.token),
            HostEvent::DownloadCompleted(_) => {}
            HostEvent::BrowserClosed => {}
        }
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
        let node_input = read_input(node.clone())?;
        let reference_count = node_input.references.len();
        if node_input.prompt.trim().is_empty() && reference_count == 0 {
            return Ok(());
        }
        set_status(node.clone(), STATUS_WORKING.to_owned(), true)?;
        if is_cancelled(&node.token) {
            return Ok(());
        }
        clear_status(node)?;
        Ok(())
    }
}

export!(Plugin);
