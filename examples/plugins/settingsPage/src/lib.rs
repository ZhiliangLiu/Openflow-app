wit_bindgen::generate!({
    path: "wit",
    world: "interactive-plugin",
});

use std::sync::{Mutex, MutexGuard, OnceLock};

use exports::openflow::plugin::guest_lifecycle::Guest as LifecycleGuest;
use exports::openflow::plugin::guest_node_actions::Guest as NodeActionsGuest;
use exports::openflow::plugin::guest_ui::Guest as UiGuest;
use openflow::plugin::host_core::{get_config, set_config};
use openflow::plugin::types::{ActionInput, Failure, HostEvent};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
struct Config {
    compact: bool,
    display_name: String,
    refresh_minutes: i64,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            compact: false,
            display_name: "Openflow".to_owned(),
            refresh_minutes: 5,
        }
    }
}

struct State {
    config: Config,
    revision: String,
}

impl Default for State {
    fn default() -> Self {
        Self {
            config: Config::default(),
            revision: String::new(),
        }
    }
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

fn parse_config(json: &str) -> Config {
    match serde_json::from_str(json) {
        Ok(config) => config,
        Err(_) => Config::default(),
    }
}

fn config_json(config: &Config) -> String {
    json!({
        "compact": config.compact,
        "display_name": config.display_name.clone(),
        "refresh_minutes": config.refresh_minutes,
    })
    .to_string()
}

fn render(config: &Config, notice: Option<&str>, notice_tone: &str) -> String {
    let mut children = vec![
        json!({"id": "settings.title", "type": "heading", "labelKey": "settings.title"}),
        json!({"id": "settings.description", "type": "text", "labelKey": "settings.description"}),
        json!({"id": "settings.callout", "type": "callout", "labelKey": "settings.callout", "tone": "neutral"}),
        json!({"id": "settings.divider", "type": "divider"}),
        json!({
            "id": "settings.compact",
            "type": "switch",
            "labelKey": "settings.compact",
            "a11yKey": "settings.compact.a11y",
            "value": config.compact,
        }),
        json!({
            "id": "settings.display_name",
            "type": "textInput",
            "labelKey": "settings.display_name",
            "a11yKey": "settings.display_name.a11y",
            "value": config.display_name.clone(),
            "placeholderKey": "settings.display_name.placeholder",
        }),
        json!({
            "id": "settings.refresh.row",
            "type": "row",
            "spacing": "tight",
            "alignment": "center",
            "children": [
                {"id": "settings.refresh.label", "type": "text", "labelKey": "settings.refresh"},
                {"id": "settings.refresh.badge", "type": "badge", "labelKey": format!("{} min", config.refresh_minutes), "tone": "neutral"},
            ],
        }),
        json!({
            "id": "settings.save.row",
            "type": "row",
            "spacing": "tight",
            "alignment": "center",
            "children": [
                {
                    "id": "settings.save",
                    "type": "button",
                    "labelKey": "settings.save",
                    "a11yKey": "settings.save.a11y",
                    "variant": "primary",
                },
            ],
        }),
    ];
    if let Some(notice) = notice {
        children.push(json!({
            "id": "settings.notice",
            "type": "callout",
            "labelKey": notice,
            "tone": notice_tone,
        }));
    }
    json!({
        "id": "settings.root",
        "type": "column",
        "spacing": "normal",
        "alignment": "start",
        "children": children,
    })
    .to_string()
}

fn render_current(notice: Option<&str>, notice_tone: &str) -> String {
    let state = lock_state();
    render(&state.config, notice, notice_tone)
}

fn reload() -> String {
    match get_config() {
        Ok(config) => {
            let parsed = parse_config(&config.json);
            let mut state = lock_state();
            state.config = parsed;
            state.revision = config.revision;
            drop(state);
            render_current(Some("settings.reloaded"), "warning")
        }
        Err(_) => render_current(Some("settings.error"), "danger"),
    }
}

fn save() -> String {
    let (revision, json) = {
        let state = lock_state();
        (state.revision.clone(), config_json(&state.config))
    };
    match set_config(&revision, &json) {
        Ok(config) => {
            let parsed = parse_config(&config.json);
            let mut state = lock_state();
            state.config = parsed;
            state.revision = config.revision;
            drop(state);
            render_current(Some("settings.saved"), "success")
        }
        Err(error)
            if error.code == "plugins.config_conflict" || error.code == "config_conflict" =>
        {
            reload()
        }
        Err(_) => render_current(Some("settings.error"), "danger"),
    }
}

fn event_text(event: &Value) -> Option<String> {
    event
        .get("value")
        .and_then(|value| value.as_str())
        .map(ToOwned::to_owned)
}

fn apply_switch(event: &Value) -> Result<String, Failure> {
    let Some(value) = event.get("value").and_then(|value| value.as_bool()) else {
        return Err(failure("plugins.invalid_ui"));
    };
    {
        let mut state = lock_state();
        state.config.compact = value;
    }
    Ok(render_current(None, "neutral"))
}

fn apply_display_name(event: &Value) -> Result<String, Failure> {
    let Some(value) = event_text(event) else {
        return Err(failure("plugins.invalid_ui"));
    };
    if value.len() > 4096 {
        return Ok(render_current(Some("settings.error"), "danger"));
    }
    {
        let mut state = lock_state();
        state.config.display_name = value;
    }
    Ok(render_current(None, "neutral"))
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
        let config = get_config()?;
        let parsed = parse_config(&config.json);
        {
            let mut state = lock_state();
            state.config = parsed;
            state.revision = config.revision;
        }
        Ok(render_current(None, "neutral"))
    }

    fn on_settings_event(event_json: String) -> Result<String, Failure> {
        let event: Value = match serde_json::from_str(&event_json) {
            Ok(event) => event,
            Err(_) => return Err(failure("plugins.invalid_ui")),
        };
        let Some(id) = event.get("id").and_then(|value| value.as_str()) else {
            return Err(failure("plugins.invalid_ui"));
        };
        let Some(kind) = event.get("kind").and_then(|value| value.as_str()) else {
            return Err(failure("plugins.invalid_ui"));
        };
        match (id, kind) {
            ("settings.compact", "commit") => apply_switch(&event),
            ("settings.display_name", "commit") => apply_display_name(&event),
            ("settings.save", "click") => Ok(save()),
            _ => Err(failure("plugins.invalid_ui")),
        }
    }
}

impl NodeActionsGuest for Plugin {
    fn invoke(_action_id: String, _input: ActionInput) -> Result<(), Failure> {
        Err(failure("plugins.capability_unavailable"))
    }
}

export!(Plugin);
