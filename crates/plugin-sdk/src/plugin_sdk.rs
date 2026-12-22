pub mod v1_5;

pub mod bindings {
    wit_bindgen::generate!({
        path: "../plugins/wit/v1_4",
        world: "interactive-plugin",
        pub_export_macro: true,
        export_macro_name: "export_plugin",
        default_bindings_module: "openflow_plugin_sdk::bindings",
    });
}

pub use bindings::export_plugin;
pub use bindings::exports::openflow::plugin::guest_assistant::{
    AssistantReply, CommandResult, DeliveryKind, PromptRequest, PromptSection, ReplyDecision,
    ReplyOutcome, SectionPlacement, ToolOutput, TurnDecision, TurnInput,
};
pub use bindings::openflow::plugin::types::{
    ActionInput, AssistantContribution, CaptureLease, Config, ContributionState, DownloadHandle,
    DownloadReady, Failure, HostEvent, MediaHandle, MediaType, NodeInput, NodeLease, PromptSource,
    Reference, RunScope, RunSource,
};

use bindings::exports::openflow::plugin::guest_assistant::Guest as AssistantGuest;
use bindings::exports::openflow::plugin::guest_lifecycle::Guest as LifecycleGuest;
use bindings::exports::openflow::plugin::guest_node_actions::Guest as NodeActionsGuest;
use bindings::exports::openflow::plugin::guest_ui::Guest as UiGuest;

pub mod host {
    pub use crate::bindings::openflow::plugin::host_assistant as assistant;
    pub use crate::bindings::openflow::plugin::host_core as core;
    pub use crate::bindings::openflow::plugin::host_http as http;
    pub use crate::bindings::openflow::plugin::host_kv as kv;
    pub use crate::bindings::openflow::plugin::host_node as node;
}

pub fn failure(code: &str) -> Failure {
    Failure {
        code: code.to_owned(),
        detail_key: None,
    }
}

pub trait Plugin {
    fn activate() -> Result<(), Failure> {
        Ok(())
    }

    fn deactivate() {}

    fn on_host_event(_event: HostEvent) -> Result<(), Failure> {
        Ok(())
    }

    fn render_settings() -> Result<String, Failure> {
        Err(failure("plugins.capability_unavailable"))
    }

    fn on_settings_event(_event_json: String) -> Result<String, Failure> {
        Err(failure("plugins.capability_unavailable"))
    }

    fn invoke_node_action(_action_id: String, _input: ActionInput) -> Result<(), Failure> {
        Err(failure("plugins.capability_unavailable"))
    }

    fn prompt_sections(_request: PromptRequest) -> Result<Vec<PromptSection>, Failure> {
        Ok(Vec::new())
    }

    fn before_turn(_input: TurnInput) -> Result<TurnDecision, Failure> {
        Ok(TurnDecision::Continue)
    }

    fn after_assistant(_reply: AssistantReply) -> Result<ReplyDecision, Failure> {
        Ok(ReplyDecision::Continue)
    }

    fn invoke_tool(_name: String, _arguments_json: String) -> Result<ToolOutput, Failure> {
        Err(failure("plugins.capability_unavailable"))
    }

    fn run_command(_name: String, _args: String, _session_id: String) -> Result<CommandResult, Failure> {
        Err(failure("plugins.capability_unavailable"))
    }
}

impl<T: Plugin> LifecycleGuest for T {
    fn activate() -> Result<(), Failure> {
        T::activate()
    }

    fn deactivate() {
        T::deactivate();
    }

    fn on_host_event(event: HostEvent) -> Result<(), Failure> {
        T::on_host_event(event)
    }
}

impl<T: Plugin> UiGuest for T {
    fn render_settings() -> Result<String, Failure> {
        T::render_settings()
    }

    fn on_settings_event(event_json: String) -> Result<String, Failure> {
        T::on_settings_event(event_json)
    }
}

impl<T: Plugin> NodeActionsGuest for T {
    fn invoke(action_id: String, input: ActionInput) -> Result<(), Failure> {
        T::invoke_node_action(action_id, input)
    }
}

impl<T: Plugin> AssistantGuest for T {
    fn prompt_sections(request: PromptRequest) -> Result<Vec<PromptSection>, Failure> {
        T::prompt_sections(request)
    }

    fn before_turn(input: TurnInput) -> Result<TurnDecision, Failure> {
        T::before_turn(input)
    }

    fn after_assistant(reply: AssistantReply) -> Result<ReplyDecision, Failure> {
        T::after_assistant(reply)
    }

    fn invoke_tool(name: String, arguments_json: String) -> Result<ToolOutput, Failure> {
        T::invoke_tool(name, arguments_json)
    }

    fn run_command(name: String, args: String, session_id: String) -> Result<CommandResult, Failure> {
        T::run_command(name, args, session_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Defaults;

    impl Plugin for Defaults {}

    #[test]
    fn lifecycle_defaults_succeed() {
        assert!(<Defaults as Plugin>::activate().is_ok());
        assert!(<Defaults as Plugin>::on_host_event(HostEvent::BrowserClosed).is_ok());
        <Defaults as Plugin>::deactivate();
    }

    #[test]
    fn ui_and_action_defaults_are_unavailable() {
        assert_eq!(<Defaults as Plugin>::render_settings().unwrap_err().code, "plugins.capability_unavailable");
        assert_eq!(
            <Defaults as Plugin>::on_settings_event("{}".to_owned()).unwrap_err().code,
            "plugins.capability_unavailable"
        );
        let input = ActionInput {
            node: NodeLease { token: "node".to_owned() },
            media_type: MediaType::Image,
        };
        assert_eq!(
            <Defaults as Plugin>::invoke_node_action("action".to_owned(), input).unwrap_err().code,
            "plugins.capability_unavailable"
        );
    }

    #[test]
    fn assistant_defaults_continue_without_selection() {
        let request = PromptRequest {
            session_id: "session".to_owned(),
            scope: RunScope::Main,
            source: RunSource::User,
            model_id: "model".to_owned(),
            sections_revision: 0,
            locale: "en".to_owned(),
            section_budget: 0,
            replace_budget: 0,
        };
        assert!(<Defaults as Plugin>::prompt_sections(request).unwrap().is_empty());
        let input = TurnInput {
            session_id: "session".to_owned(),
            scope: RunScope::Main,
            source: RunSource::User,
            delivery: DeliveryKind::Immediate,
            text: "hello".to_owned(),
            attachment_count: 0,
            locale: "en".to_owned(),
        };
        assert!(matches!(<Defaults as Plugin>::before_turn(input).unwrap(), TurnDecision::Continue));
        let reply = AssistantReply {
            session_id: "session".to_owned(),
            scope: RunScope::Main,
            source: RunSource::User,
            outcome: ReplyOutcome::Completed,
            text: "reply".to_owned(),
            tool_names: Vec::new(),
            locale: "en".to_owned(),
        };
        assert!(matches!(<Defaults as Plugin>::after_assistant(reply).unwrap(), ReplyDecision::Continue));
    }

    #[test]
    fn tool_and_command_defaults_are_unavailable() {
        assert_eq!(
            <Defaults as Plugin>::invoke_tool("tool".to_owned(), "{}".to_owned()).unwrap_err().code,
            "plugins.capability_unavailable"
        );
        assert_eq!(
            <Defaults as Plugin>::run_command("command".to_owned(), String::new(), "session".to_owned())
                .unwrap_err()
                .code,
            "plugins.capability_unavailable"
        );
    }

    #[test]
    fn blanket_guest_impls_delegate_to_plugin() {
        assert!(<Defaults as LifecycleGuest>::activate().is_ok());
        <Defaults as LifecycleGuest>::deactivate();
        assert!(matches!(
            <Defaults as AssistantGuest>::before_turn(TurnInput {
                session_id: "session".to_owned(),
                scope: RunScope::Main,
                source: RunSource::User,
                delivery: DeliveryKind::Immediate,
                text: "hello".to_owned(),
                attachment_count: 0,
                locale: "en".to_owned(),
            })
            .unwrap(),
            TurnDecision::Continue
        ));
        assert_eq!(
            <Defaults as UiGuest>::render_settings().unwrap_err().code,
            "plugins.capability_unavailable"
        );
    }

    #[test]
    fn failure_builds_code_without_detail() {
        let error = failure("plugins.invalid_input");
        assert_eq!(error.code, "plugins.invalid_input");
        assert!(error.detail_key.is_none());
    }
}
