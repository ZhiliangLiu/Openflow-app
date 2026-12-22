pub mod bindings {
    wit_bindgen::generate!({
        path: "../plugins/wit/v1_5",
        inline: r#"
            package openflow:plugin-sdk@1.5.0;

            world interactive-plugin-v1-5 {
                include openflow:plugin/interactive-plugin@1.5.0;
            }
        "#,
        world: "interactive-plugin-v1-5",
        generate_all,
        pub_export_macro: true,
        export_macro_name: "export_plugin",
        default_bindings_module: "openflow_plugin_sdk::v1_5::bindings",
    });
}

pub use bindings::export_plugin;
pub use bindings::openflow::plugin::types::*;

use bindings::exports::openflow::plugin::guest_assistant::Guest as AssistantGuest;
use bindings::exports::openflow::plugin::guest_lifecycle::Guest as LifecycleGuest;
use bindings::exports::openflow::plugin::guest_node_actions::Guest as NodeActionsGuest;
use bindings::exports::openflow::plugin::guest_ui::Guest as UiGuest;

pub mod host {
    pub use crate::v1_5::bindings::openflow::plugin::host_asset as asset;
    pub use crate::v1_5::bindings::openflow::plugin::host_assistant as assistant;
    pub use crate::v1_5::bindings::openflow::plugin::host_core as core;
    pub use crate::v1_5::bindings::openflow::plugin::host_http as http;
    pub use crate::v1_5::bindings::openflow::plugin::host_kv as kv;
    pub use crate::v1_5::bindings::openflow::plugin::host_model as model;
    pub use crate::v1_5::bindings::openflow::plugin::host_node as node;
    pub use crate::v1_5::bindings::openflow::plugin::host_workspace as workspace;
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

    fn prompt_layout(_request: PromptRequest) -> Result<PromptLayoutResult, Failure> {
        Ok(PromptLayoutResult {
            sections: Vec::new(),
            suppress_blocks: Vec::new(),
        })
    }

    fn before_model_request(_request: ModelRequest) -> Result<RequestExtension, Failure> {
        Ok(RequestExtension {
            contexts: Vec::new(),
            parameters: Vec::new(),
            overlay: None,
        })
    }

    fn stream_gate(_event: StreamEvent) -> Result<StreamDecision, Failure> {
        Ok(StreamDecision::Allow)
    }

    fn after_tool_result(_value: ToolResult) -> Result<ToolResultDecision, Failure> {
        Ok(ToolResultDecision::Keep)
    }

    fn render_assistant_surface(_request: SurfaceRequest) -> Result<String, Failure> {
        Err(failure("plugins.capability_unavailable"))
    }

    fn on_assistant_surface_event(
        _surface_id: String,
        _event_json: String,
    ) -> Result<String, Failure> {
        Err(failure("plugins.capability_unavailable"))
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

    fn run_command(
        _name: String,
        _args: String,
        _session_id: String,
    ) -> Result<CommandResult, Failure> {
        Ok(CommandResult::None)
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
    fn before_turn(input: TurnInput) -> Result<TurnDecision, Failure> {
        T::before_turn(input)
    }

    fn after_assistant(reply: AssistantReply) -> Result<ReplyDecision, Failure> {
        T::after_assistant(reply)
    }

    fn invoke_tool(name: String, arguments_json: String) -> Result<ToolOutput, Failure> {
        T::invoke_tool(name, arguments_json)
    }

    fn run_command(
        name: String,
        args: String,
        session_id: String,
    ) -> Result<CommandResult, Failure> {
        T::run_command(name, args, session_id)
    }

    fn prompt_layout(request: PromptRequest) -> Result<PromptLayoutResult, Failure> {
        T::prompt_layout(request)
    }

    fn before_model_request(request: ModelRequest) -> Result<RequestExtension, Failure> {
        T::before_model_request(request)
    }

    fn stream_gate(event: StreamEvent) -> Result<StreamDecision, Failure> {
        T::stream_gate(event)
    }

    fn after_tool_result(value: ToolResult) -> Result<ToolResultDecision, Failure> {
        T::after_tool_result(value)
    }

    fn render_assistant_surface(request: SurfaceRequest) -> Result<String, Failure> {
        T::render_assistant_surface(request)
    }

    fn on_assistant_surface_event(
        surface_id: String,
        event_json: String,
    ) -> Result<String, Failure> {
        T::on_assistant_surface_event(surface_id, event_json)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Defaults;

    impl Plugin for Defaults {}

    fn prompt_budget() -> PromptBudget {
        PromptBudget {
            total_chars: 100,
            fixed_chars: 10,
            available_chars: 90,
            plugin_cap_chars: 20,
            replace_cap_chars: 20,
            model_context_tokens: 1000,
            output_reserve_tokens: 100,
            conversation_tokens: 200,
            system_token_budget: 300,
        }
    }

    fn action_input() -> ActionInput {
        ActionInput {
            node: NodeLease {
                token: "node".to_owned(),
            },
            media_type: MediaType::Image,
        }
    }

    fn turn_input() -> TurnInput {
        TurnInput {
            session_id: "session".to_owned(),
            scope: RunScope::Main,
            source: RunSource::User,
            delivery: DeliveryKind::Immediate,
            text: "hello".to_owned(),
            attachment_count: 0,
            locale: "en".to_owned(),
        }
    }

    fn assistant_reply() -> AssistantReply {
        AssistantReply {
            session_id: "session".to_owned(),
            scope: RunScope::Main,
            source: RunSource::User,
            outcome: ReplyOutcome::Completed,
            text: "reply".to_owned(),
            tool_names: Vec::new(),
            locale: "en".to_owned(),
        }
    }

    fn prompt_request() -> PromptRequest {
        PromptRequest {
            session_id: "session".to_owned(),
            scope: RunScope::Main,
            source: RunSource::User,
            model_id: "model".to_owned(),
            sections_revision: 0,
            locale: "en".to_owned(),
            budget: prompt_budget(),
            blocks: Vec::new(),
        }
    }

    fn model_request() -> ModelRequest {
        ModelRequest {
            session_id: "session".to_owned(),
            run_id: "run".to_owned(),
            request_id: "request".to_owned(),
            turn: 0,
            build: 0,
            attempt: 0,
            provider_attempt: 0,
            trigger: RequestTrigger::Initial,
            rebuild_reason: None,
            scope: RunScope::Main,
            source: RunSource::User,
            model_id: "model".to_owned(),
            budget: prompt_budget(),
            locale: "en".to_owned(),
            messages: Vec::new(),
            tools: Vec::new(),
        }
    }

    fn stream_event() -> StreamEvent {
        StreamEvent {
            session_id: "session".to_owned(),
            run_id: "run".to_owned(),
            request_id: "request".to_owned(),
            turn: 0,
            build: 0,
            attempt: 0,
            provider_attempt: 0,
            held_parts: Vec::new(),
            new_parts: Vec::new(),
            hold_limit: 0,
            contains_tool_call: false,
            is_final: true,
        }
    }

    fn tool_result() -> ToolResult {
        ToolResult {
            session_id: "session".to_owned(),
            run_id: "run".to_owned(),
            turn: 0,
            call_id: "call".to_owned(),
            tool_name: "tool".to_owned(),
            arguments_json: "{}".to_owned(),
            arguments_truncated: false,
            output_text: "output".to_owned(),
            output_truncated: false,
            is_error: false,
        }
    }

    fn surface_request() -> SurfaceRequest {
        SurfaceRequest {
            surface_id: "surface".to_owned(),
            slot: SurfaceSlot::SidebarPage,
            session_id: None,
            message_id: None,
            scope: None,
            locale: "en".to_owned(),
        }
    }

    #[test]
    fn lifecycle_defaults_succeed() {
        assert!(<Defaults as Plugin>::activate().is_ok());
        assert!(<Defaults as Plugin>::on_host_event(HostEvent::BrowserClosed).is_ok());
        <Defaults as Plugin>::deactivate();
    }

    #[test]
    fn ui_and_action_defaults_are_unavailable() {
        assert_eq!(
            <Defaults as Plugin>::render_settings().unwrap_err().code,
            "plugins.capability_unavailable"
        );
        assert_eq!(
            <Defaults as Plugin>::on_settings_event("{}".to_owned())
                .unwrap_err()
                .code,
            "plugins.capability_unavailable"
        );
        assert_eq!(
            <Defaults as Plugin>::invoke_node_action("action".to_owned(), action_input())
                .unwrap_err()
                .code,
            "plugins.capability_unavailable"
        );
    }

    #[test]
    fn prompt_defaults_return_empty_layout_and_extension() {
        let layout = <Defaults as Plugin>::prompt_layout(prompt_request()).unwrap();
        assert!(layout.sections.is_empty());
        assert!(layout.suppress_blocks.is_empty());
        let extension = <Defaults as Plugin>::before_model_request(model_request()).unwrap();
        assert!(extension.contexts.is_empty());
        assert!(extension.parameters.is_empty());
        assert!(extension.overlay.is_none());
    }

    #[test]
    fn stream_and_tool_result_defaults_are_neutral() {
        assert!(matches!(
            <Defaults as Plugin>::stream_gate(stream_event()).unwrap(),
            StreamDecision::Allow
        ));
        assert!(matches!(
            <Defaults as Plugin>::after_tool_result(tool_result()).unwrap(),
            ToolResultDecision::Keep
        ));
    }

    #[test]
    fn assistant_surface_defaults_are_unavailable() {
        assert_eq!(
            <Defaults as Plugin>::render_assistant_surface(surface_request())
                .unwrap_err()
                .code,
            "plugins.capability_unavailable"
        );
        assert_eq!(
            <Defaults as Plugin>::on_assistant_surface_event(
                "surface".to_owned(),
                "{}".to_owned()
            )
            .unwrap_err()
            .code,
            "plugins.capability_unavailable"
        );
    }

    #[test]
    fn assistant_defaults_continue_and_command_does_nothing() {
        assert!(matches!(
            <Defaults as Plugin>::before_turn(turn_input()).unwrap(),
            TurnDecision::Continue
        ));
        assert!(matches!(
            <Defaults as Plugin>::after_assistant(assistant_reply()).unwrap(),
            ReplyDecision::Continue
        ));
        assert_eq!(
            <Defaults as Plugin>::invoke_tool("tool".to_owned(), "{}".to_owned())
                .unwrap_err()
                .code,
            "plugins.capability_unavailable"
        );
        assert!(matches!(
            <Defaults as Plugin>::run_command(
                "command".to_owned(),
                String::new(),
                "session".to_owned()
            )
            .unwrap(),
            CommandResult::None
        ));
    }

    #[test]
    fn blanket_guest_impls_delegate_to_plugin() {
        assert!(<Defaults as LifecycleGuest>::activate().is_ok());
        assert!(
            <Defaults as LifecycleGuest>::on_host_event(HostEvent::BrowserClosed).is_ok()
        );
        <Defaults as LifecycleGuest>::deactivate();
        assert_eq!(
            <Defaults as UiGuest>::render_settings().unwrap_err().code,
            "plugins.capability_unavailable"
        );
        assert_eq!(
            <Defaults as UiGuest>::on_settings_event("{}".to_owned())
                .unwrap_err()
                .code,
            "plugins.capability_unavailable"
        );
        assert_eq!(
            <Defaults as NodeActionsGuest>::invoke("action".to_owned(), action_input())
                .unwrap_err()
                .code,
            "plugins.capability_unavailable"
        );
        assert!(matches!(
            <Defaults as AssistantGuest>::before_turn(turn_input()).unwrap(),
            TurnDecision::Continue
        ));
        assert!(matches!(
            <Defaults as AssistantGuest>::after_assistant(assistant_reply()).unwrap(),
            ReplyDecision::Continue
        ));
        assert_eq!(
            <Defaults as AssistantGuest>::invoke_tool("tool".to_owned(), "{}".to_owned())
                .unwrap_err()
                .code,
            "plugins.capability_unavailable"
        );
        assert!(matches!(
            <Defaults as AssistantGuest>::run_command(
                "command".to_owned(),
                String::new(),
                "session".to_owned()
            )
            .unwrap(),
            CommandResult::None
        ));
        let layout = <Defaults as AssistantGuest>::prompt_layout(prompt_request()).unwrap();
        assert!(layout.sections.is_empty());
        assert!(layout.suppress_blocks.is_empty());
        let extension =
            <Defaults as AssistantGuest>::before_model_request(model_request()).unwrap();
        assert!(extension.contexts.is_empty());
        assert!(extension.parameters.is_empty());
        assert!(extension.overlay.is_none());
        assert!(matches!(
            <Defaults as AssistantGuest>::stream_gate(stream_event()).unwrap(),
            StreamDecision::Allow
        ));
        assert!(matches!(
            <Defaults as AssistantGuest>::after_tool_result(tool_result()).unwrap(),
            ToolResultDecision::Keep
        ));
        assert_eq!(
            <Defaults as AssistantGuest>::render_assistant_surface(surface_request())
                .unwrap_err()
                .code,
            "plugins.capability_unavailable"
        );
        assert_eq!(
            <Defaults as AssistantGuest>::on_assistant_surface_event(
                "surface".to_owned(),
                "{}".to_owned()
            )
            .unwrap_err()
            .code,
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
