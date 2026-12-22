#![cfg(feature = "test-support")]

use std::collections::BTreeMap;
use std::error::Error;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use plugins::test_support::{
    INTERACTIVE_V1_3_LOCALE_EN, INTERACTIVE_V1_3_MANIFEST, interactive_v1_3_minimal,
    interactive_v1_4_caps, interactive_v1_4_caps_second, interactive_v1_4_host_assistant_probe,
    interactive_v1_4_minimal, interactive_v1_4_package, package,
};
use plugins::{
    AssistantContribution, AssistantReply, CallContext, CallPurpose, CommandResult, ConfigSnapshot,
    ContributionState, DeliveryKind, HostConfig, HostEvent, HostFuture, HostServices,
    NodeBinding, NodeInput, PermissionGrants, PluginError, PluginErrorCode, PluginHandle,
    PluginHost, PluginHttpRequest, PluginHttpResponse, PluginInstanceRole, PluginState,
    PromptRequest, ReplyDecision, ReplyOutcome, RunScope, RunSource, SectionPlacement,
    TurnDecision, TurnInput, UiEvent, UiEventKind, UiEventValue, UiId,
};
use types::CancellationToken;

struct InteractiveV1_4Host {
    config: Mutex<ConfigSnapshot>,
    kv: Mutex<BTreeMap<String, String>>,
    kv_sets: Mutex<Vec<String>>,
    set_config_calls: Mutex<usize>,
    sections_changed_calls: Mutex<Vec<CallPurpose>>,
    contribution_state_calls: Mutex<Vec<CallPurpose>>,
    set_contribution_calls: Mutex<Vec<(CallPurpose, Vec<AssistantContribution>, bool)>>,
}

impl InteractiveV1_4Host {
    fn new() -> Self {
        Self {
            config: Mutex::new(ConfigSnapshot::new("config-1", "{}")),
            kv: Mutex::new(BTreeMap::new()),
            kv_sets: Mutex::new(Vec::new()),
            set_config_calls: Mutex::new(0),
            sections_changed_calls: Mutex::new(Vec::new()),
            contribution_state_calls: Mutex::new(Vec::new()),
            set_contribution_calls: Mutex::new(Vec::new()),
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

impl HostServices for InteractiveV1_4Host {
    fn get_config(&self, _call: &CallContext) -> HostFuture<'_, ConfigSnapshot> {
        let snapshot = lock(&self.config).clone();
        Box::pin(async move { Ok(snapshot) })
    }

    fn set_config(
        &self,
        _call: &CallContext,
        _expected_revision: String,
        json: String,
    ) -> HostFuture<'_, ConfigSnapshot> {
        *lock(&self.set_config_calls) += 1;
        let snapshot = ConfigSnapshot::new("config-2", json);
        *lock(&self.config) = snapshot.clone();
        Box::pin(async move { Ok(snapshot) })
    }

    fn read_node_input(
        &self,
        _call: &CallContext,
        _node: &NodeBinding,
    ) -> HostFuture<'_, NodeInput> {
        Box::pin(async { Ok(NodeInput::new("prompt", Vec::new())) })
    }

    fn set_node_status(
        &self,
        _call: &CallContext,
        _node: &NodeBinding,
        _label_key: String,
        _cancellable: bool,
    ) -> HostFuture<'_, ()> {
        Box::pin(async { Ok(()) })
    }

    fn clear_node_status(&self, _call: &CallContext, _node: &NodeBinding) -> HostFuture<'_, ()> {
        Box::pin(async { Ok(()) })
    }

    fn kv_get(&self, _call: &CallContext, key: String) -> HostFuture<'_, Option<String>> {
        let value = lock(&self.kv).get(&key).cloned();
        Box::pin(async move { Ok(value) })
    }

    fn kv_set(&self, _call: &CallContext, key: String, value: String) -> HostFuture<'_, ()> {
        lock(&self.kv_sets).push(key.clone());
        lock(&self.kv).insert(key, value);
        Box::pin(async { Ok(()) })
    }

    fn kv_delete(&self, _call: &CallContext, key: String) -> HostFuture<'_, ()> {
        lock(&self.kv).remove(&key);
        Box::pin(async { Ok(()) })
    }

    fn kv_list(&self, _call: &CallContext, prefix: String) -> HostFuture<'_, Vec<String>> {
        let keys = lock(&self.kv)
            .keys()
            .filter(|key| key.starts_with(&prefix))
            .cloned()
            .collect();
        Box::pin(async move { Ok(keys) })
    }

    fn http_send(
        &self,
        _call: &CallContext,
        _request: PluginHttpRequest,
    ) -> HostFuture<'_, PluginHttpResponse> {
        Box::pin(async { Ok(PluginHttpResponse::new(200, Vec::new(), Vec::new())) })
    }

    fn assistant_sections_changed(&self, call: &CallContext) -> HostFuture<'_, ()> {
        lock(&self.sections_changed_calls).push(call.purpose());
        Box::pin(async { Ok(()) })
    }

    fn assistant_contribution_states(
        &self,
        call: &CallContext,
    ) -> HostFuture<'_, Vec<ContributionState>> {
        lock(&self.contribution_state_calls).push(call.purpose());
        Box::pin(async {
            Ok(vec![ContributionState::new(
                AssistantContribution::Sections,
                true,
                true,
            )])
        })
    }

    fn assistant_set_contributions(
        &self,
        call: &CallContext,
        kinds: Vec<AssistantContribution>,
        enabled: bool,
    ) -> HostFuture<'_, Vec<ContributionState>> {
        lock(&self.set_contribution_calls).push((call.purpose(), kinds.clone(), enabled));
        Box::pin(async move {
            Ok(kinds
                .into_iter()
                .map(|kind| ContributionState::new(kind, true, enabled))
                .collect())
        })
    }
}

fn prompt_request() -> PromptRequest {
    PromptRequest::new(
        "session-1",
        RunScope::Main,
        RunSource::User,
        "model-1",
        3,
        "en",
        4_000,
        1_000,
    )
}

fn turn_input() -> TurnInput {
    TurnInput::new(
        "session-1",
        RunScope::Main,
        RunSource::User,
        DeliveryKind::Immediate,
        "hello",
        0,
        "en",
    )
}

fn assistant_reply() -> AssistantReply {
    AssistantReply::new(
        "session-1",
        RunScope::Main,
        RunSource::User,
        ReplyOutcome::Completed,
        "reply",
        vec!["plg_00000000_lookup".to_owned()],
        "en",
    )
}

async fn load_v1_4(
    host: &PluginHost,
    component: Vec<u8>,
    services: Arc<dyn HostServices>,
) -> Result<PluginHandle, PluginError> {
    let package = interactive_v1_4_package(&component);
    let inspected = host.inspect(&package)?;
    let grants = PermissionGrants::approve_all(inspected.manifest().permissions());
    host.load(package, grants, services).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_1_4_interactive_package_loads_activates_and_answers_every_assistant_call()
-> Result<(), Box<dyn Error>> {
    let host = PluginHost::new(HostConfig::new(tokio::runtime::Handle::current()))?;
    let services = Arc::new(InteractiveV1_4Host::new());
    let package = interactive_v1_4_package(&interactive_v1_4_minimal());
    let inspected = host.inspect(&package)?;
    assert!(inspected.abi_checked());
    assert_eq!(inspected.manifest().wit_version().to_string(), "1.4.0");
    let handle = load_v1_4(
        &host,
        interactive_v1_4_minimal(),
        services.clone(),
    )
    .await?;
    assert_eq!(handle.role(), PluginInstanceRole::Main);
    assert!(handle.supports_assistant_exports());
    assert_eq!(handle.state(), PluginState::Active);
    assert_eq!(*lock(&services.kv_sets), vec!["activated".to_owned()]);
    let hook = host
        .create_hook_instance(handle.id(), handle.generation())
        .await?;
    assert_eq!(hook.role(), PluginInstanceRole::Hook);

    let sections = hook
        .prompt_sections(prompt_request(), CancellationToken::new(), None)
        .await?;
    assert_eq!(sections.len(), 1);
    assert_eq!(sections[0].name(), "greeting");
    assert_eq!(sections[0].placement(), SectionPlacement::Suffix);
    assert_eq!(sections[0].order(), 7);
    assert_eq!(sections[0].text(), "helper prompt");
    assert!(sections[0].interpolate());
    assert!(!sections[0].dynamic());

    let decision = hook
        .before_turn(turn_input(), CancellationToken::new(), None)
        .await?;
    assert_eq!(decision, TurnDecision::Rewrite("rewritten text".to_owned()));

    let decision = hook
        .after_assistant(assistant_reply(), CancellationToken::new(), None)
        .await?;
    assert_eq!(
        decision,
        ReplyDecision::AddContext("extra context".to_owned())
    );

    let output = handle
        .invoke_tool("lookup", "{}", CancellationToken::new(), None)
        .await?;
    assert_eq!(output.text(), "tool result");
    assert!(!output.is_error());

    let result = handle
        .run_command("mode", "arg", "session-1", CancellationToken::new(), None)
        .await?;
    assert_eq!(result, CommandResult::Toast("done".to_owned()));
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn lower_wit_handles_return_capability_unavailable_for_assistant_calls()
-> Result<(), Box<dyn Error>> {
    let host = PluginHost::new(HostConfig::new(tokio::runtime::Handle::current()))?;
    let services = Arc::new(InteractiveV1_4Host::new());
    let package = package(
        INTERACTIVE_V1_3_MANIFEST,
        &interactive_v1_3_minimal(),
        &[("en", INTERACTIVE_V1_3_LOCALE_EN)],
    );
    let inspected = host.inspect(&package)?;
    let grants = PermissionGrants::approve_all(inspected.manifest().permissions());
    let handle = host.load(package, grants, services).await?;
    let cases = [
        handle
            .prompt_sections(prompt_request(), CancellationToken::new(), None)
            .await
            .err(),
        handle
            .before_turn(turn_input(), CancellationToken::new(), None)
            .await
            .err(),
        handle
            .after_assistant(assistant_reply(), CancellationToken::new(), None)
            .await
            .err(),
        handle
            .invoke_tool("lookup", "{}", CancellationToken::new(), None)
            .await
            .err(),
        handle
            .run_command("mode", "", "session-1", CancellationToken::new(), None)
            .await
            .err(),
    ];
    for error in cases {
        assert_eq!(
            error.expect("assistant call on 1.3").code(),
            PluginErrorCode::CapabilityUnavailable
        );
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hook_instance_has_its_own_role_generation_and_never_activates()
-> Result<(), Box<dyn Error>> {
    let host = PluginHost::new(HostConfig::new(tokio::runtime::Handle::current()))?;
    let services = Arc::new(InteractiveV1_4Host::new());
    let main = load_v1_4(&host, interactive_v1_4_minimal(), services.clone()).await?;
    assert_eq!(*lock(&services.kv_sets), vec!["activated".to_owned()]);
    let main_generation = main.generation();
    let hook = host
        .create_hook_instance(main.id(), main_generation)
        .await?;
    assert_eq!(hook.role(), PluginInstanceRole::Hook);
    assert_ne!(hook.generation(), main_generation);
    assert_eq!(hook.state(), PluginState::Active);
    assert_eq!(*lock(&services.kv_sets), vec!["activated".to_owned()]);
    assert_eq!(
        host.active(main.id()).map(|handle| handle.role()),
        Some(PluginInstanceRole::Main)
    );

    let sections = hook
        .prompt_sections(prompt_request(), CancellationToken::new(), None)
        .await?;
    assert_eq!(sections.len(), 1);
    assert_eq!(*lock(&services.kv_sets), vec!["activated".to_owned()]);
    let decision = hook
        .before_turn(turn_input(), CancellationToken::new(), None)
        .await?;
    assert_eq!(decision, TurnDecision::Rewrite("rewritten text".to_owned()));
    let decision = hook
        .after_assistant(assistant_reply(), CancellationToken::new(), None)
        .await?;
    assert_eq!(
        decision,
        ReplyDecision::AddContext("extra context".to_owned())
    );

    assert_eq!(
        main.prompt_sections(prompt_request(), CancellationToken::new(), None)
            .await
            .expect_err("main prompt sections")
            .code(),
        PluginErrorCode::PermissionDenied
    );
    assert_eq!(
        main.before_turn(turn_input(), CancellationToken::new(), None)
            .await
            .expect_err("main before turn")
            .code(),
        PluginErrorCode::PermissionDenied
    );
    assert_eq!(
        main.after_assistant(assistant_reply(), CancellationToken::new(), None)
            .await
            .expect_err("main after assistant")
            .code(),
        PluginErrorCode::PermissionDenied
    );
    assert_eq!(
        hook.invoke_tool("lookup", "{}", CancellationToken::new(), None)
            .await
            .expect_err("hook tool")
            .code(),
        PluginErrorCode::PermissionDenied
    );
    assert_eq!(
        hook.run_command("mode", "", "session-1", CancellationToken::new(), None)
            .await
            .expect_err("hook command")
            .code(),
        PluginErrorCode::PermissionDenied
    );
    assert_eq!(
        hook.notify_host_event(HostEvent::BrowserClosed)
            .await
            .expect_err("hook host event")
            .code(),
        PluginErrorCode::PermissionDenied
    );
    let output = main
        .invoke_tool("lookup", "{}", CancellationToken::new(), None)
        .await?;
    assert_eq!(output.text(), "tool result");
    main.notify_host_event(HostEvent::BrowserClosed).await?;

    let repeat = host
        .create_hook_instance(main.id(), main_generation)
        .await?;
    assert_eq!(repeat.generation(), hook.generation());
    let previous_hook_generation = hook.generation();
    host.release_hook_instance(main.id(), main_generation)
        .await?;
    assert_eq!(hook.state(), PluginState::Disabled);
    assert_eq!(main.state(), PluginState::Active);
    let replacement = host
        .create_hook_instance(main.id(), main_generation)
        .await?;
    assert_ne!(replacement.generation(), previous_hook_generation);
    host.unload_generation(main.id(), main_generation).await?;
    assert_eq!(main.state(), PluginState::Disabled);
    assert_eq!(replacement.state(), PluginState::Disabled);
    assert!(host.active(main.id()).is_none());
    assert_eq!(
        replacement
            .prompt_sections(prompt_request(), CancellationToken::new(), None)
            .await
            .expect_err("released hook")
            .code(),
        PluginErrorCode::StaleHandle
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hook_instance_counts_against_max_live_stores() -> Result<(), Box<dyn Error>> {
    let config = HostConfig::new(tokio::runtime::Handle::current()).with_max_live_stores(1);
    let host = PluginHost::new(config)?;
    let services = Arc::new(InteractiveV1_4Host::new());
    let main = load_v1_4(&host, interactive_v1_4_minimal(), services).await?;
    let error = host
        .create_hook_instance(main.id(), main.generation())
        .await
        .err()
        .expect("quota exhausted");
    assert_eq!(error.code(), PluginErrorCode::ResourceLimit);
    assert_eq!(main.state(), PluginState::Active);
    host.unload_generation(main.id(), main.generation())
        .await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn host_assistant_imports_enforce_purpose_and_hook_restrictions()
-> Result<(), Box<dyn Error>> {
    let host = PluginHost::new(HostConfig::new(tokio::runtime::Handle::current()))?;
    let services = Arc::new(InteractiveV1_4Host::new());
    let main = load_v1_4(
        &host,
        interactive_v1_4_host_assistant_probe(),
        services.clone(),
    )
    .await?;
    let main_generation = main.generation();
    let hook = host
        .create_hook_instance(main.id(), main_generation)
        .await?;

    let sections = hook
        .prompt_sections(prompt_request(), CancellationToken::new(), None)
        .await?;
    assert!(sections.is_empty());
    assert_eq!(
        *lock(&services.sections_changed_calls),
        vec![CallPurpose::AssistantPrompt]
    );
    assert_eq!(
        *lock(&services.contribution_state_calls),
        vec![CallPurpose::AssistantPrompt]
    );
    assert_eq!(
        hook.before_turn(turn_input(), CancellationToken::new(), None)
            .await
            .expect_err("hook set config")
            .code(),
        PluginErrorCode::PermissionDenied
    );
    assert_eq!(*lock(&services.set_config_calls), 0);
    assert_eq!(
        hook.after_assistant(assistant_reply(), CancellationToken::new(), None)
            .await
            .expect_err("hook node")
            .code(),
        PluginErrorCode::PermissionDenied
    );

    assert_eq!(
        main.invoke_tool("lookup", "{}", CancellationToken::new(), None)
            .await
            .expect_err("tool set contributions")
            .code(),
        PluginErrorCode::PermissionDenied
    );
    assert!(lock(&services.set_contribution_calls).is_empty());
    let result = main
        .run_command("mode", "", "session-1", CancellationToken::new(), None)
        .await?;
    assert_eq!(result, CommandResult::None);
    {
        let calls = lock(&services.set_contribution_calls);
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, CallPurpose::AssistantCommand);
        assert_eq!(calls[0].1, vec![AssistantContribution::Skills]);
        assert!(calls[0].2);
    }

    let snapshot = main.render_settings(CancellationToken::new()).await?;
    let event = UiEvent::new(
        snapshot.revision(),
        UiId::parse("preferences.button")?,
        UiEventKind::Click,
        UiEventValue::Null,
    );
    main.settings_event(event, CancellationToken::new()).await?;
    {
        let calls = lock(&services.set_contribution_calls);
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[1].0, CallPurpose::SettingsEvent);
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn assistant_timeouts_have_defaults_and_clamp_overrides() -> Result<(), Box<dyn Error>> {
    let host = PluginHost::new(HostConfig::new(tokio::runtime::Handle::current()))?;
    let services = Arc::new(InteractiveV1_4Host::new());
    let handle = load_v1_4(&host, interactive_v1_4_minimal(), services).await?;
    assert_eq!(
        handle.timeout_for(CallPurpose::AssistantPrompt),
        Duration::from_secs(5)
    );
    assert_eq!(
        handle.timeout_for(CallPurpose::AssistantBeforeTurn),
        Duration::from_secs(5)
    );
    assert_eq!(
        handle.timeout_for(CallPurpose::AssistantAfterReply),
        Duration::from_secs(5)
    );
    assert_eq!(
        handle.timeout_for(CallPurpose::AssistantTool),
        Duration::from_secs(60)
    );
    assert_eq!(
        handle.timeout_for(CallPurpose::AssistantCommand),
        Duration::from_secs(10)
    );
    for purpose in [
        CallPurpose::AssistantPrompt,
        CallPurpose::AssistantBeforeTurn,
        CallPurpose::AssistantAfterReply,
    ] {
        assert_eq!(
            handle.timeout_for_with_override(purpose, Some(Duration::from_millis(10))),
            Duration::from_secs(1)
        );
        assert_eq!(
            handle.timeout_for_with_override(purpose, Some(Duration::from_secs(7))),
            Duration::from_secs(7)
        );
        assert_eq!(
            handle.timeout_for_with_override(purpose, Some(Duration::from_secs(30))),
            Duration::from_secs(15)
        );
    }
    assert_eq!(
        handle.timeout_for_with_override(CallPurpose::AssistantTool, Some(Duration::from_secs(1))),
        Duration::from_secs(10)
    );
    assert_eq!(
        handle.timeout_for_with_override(CallPurpose::AssistantTool, Some(Duration::from_secs(45))),
        Duration::from_secs(45)
    );
    assert_eq!(
        handle.timeout_for_with_override(
            CallPurpose::AssistantTool,
            Some(Duration::from_secs(200)),
        ),
        Duration::from_secs(120)
    );
    assert_eq!(
        handle.timeout_for_with_override(
            CallPurpose::AssistantCommand,
            Some(Duration::from_secs(3)),
        ),
        Duration::from_secs(10)
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn assistant_length_caps_reject_and_truncate_tool_output() -> Result<(), Box<dyn Error>> {
    let host = PluginHost::new(HostConfig::new(tokio::runtime::Handle::current()))?;
    let services = Arc::new(InteractiveV1_4Host::new());
    let handle = load_v1_4(&host, interactive_v1_4_caps(), services.clone()).await?;
    let hook = host
        .create_hook_instance(handle.id(), handle.generation())
        .await?;
    assert_eq!(
        hook.prompt_sections(prompt_request(), CancellationToken::new(), None)
            .await
            .expect_err("long section name")
            .code(),
        PluginErrorCode::InvalidInput
    );
    assert_eq!(
        hook.before_turn(turn_input(), CancellationToken::new(), None)
            .await
            .expect_err("long rewrite")
            .code(),
        PluginErrorCode::InvalidInput
    );
    assert_eq!(
        hook.after_assistant(assistant_reply(), CancellationToken::new(), None)
            .await
            .expect_err("long context")
            .code(),
        PluginErrorCode::InvalidInput
    );
    let output = handle
        .invoke_tool("lookup", "{}", CancellationToken::new(), None)
        .await?;
    assert!(!output.is_error());
    assert!(output.text().len() <= 64 * 1024);
    assert!(output.text().len() > 64 * 1024 - 64);
    assert!(output.text().starts_with("tttt"));
    assert!(output.text().ends_with("已截断"));
    assert_eq!(
        handle
            .run_command("mode", "", "session-1", CancellationToken::new(), None)
            .await
            .expect_err("long insert text")
            .code(),
        PluginErrorCode::InvalidInput
    );

    let handle = load_v1_4(&host, interactive_v1_4_caps_second(), services).await?;
    let hook = host
        .create_hook_instance(handle.id(), handle.generation())
        .await?;
    let sections = hook
        .prompt_sections(prompt_request(), CancellationToken::new(), None)
        .await?;
    assert_eq!(sections.len(), 1);
    assert_eq!(sections[0].name(), "ok");
    assert_eq!(
        hook.before_turn(turn_input(), CancellationToken::new(), None)
            .await
            .expect_err("long reject reason")
            .code(),
        PluginErrorCode::InvalidInput
    );
    assert_eq!(
        handle
            .run_command("mode", "", "session-1", CancellationToken::new(), None)
            .await
            .expect_err("long toast")
            .code(),
        PluginErrorCode::InvalidInput
    );
    Ok(())
}
