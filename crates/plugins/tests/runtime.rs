#![cfg(feature = "test-support")]

mod support_runtime;

use std::error::Error;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use plugins::test_support::{
    MEDIA_LOCALE_EN, MEDIA_MANIFEST, NODE_ACTION_LOCALE_EN, NODE_ACTION_MANIFEST,
    SETTINGS_LOCALE_EN, SETTINGS_MANIFEST, interactive_limits, interactive_minimal, media_minimal,
    package,
};
use plugins::*;
use support_runtime::fake_host::{FakeHost, HttpOutcome};
use support_runtime::wat;
use types::CancellationToken;

const BROWSER_MANIFEST: &str = r#"schema_version = 1
id = "example.browser"
name = "Example Browser"
version = "1.0.0"
world = "browser-plugin"
wit_version = "1.0.0"

[permissions]
"#;

fn settings_package() -> Vec<u8> {
    package(
        SETTINGS_MANIFEST,
        &interactive_minimal(),
        &[("en", SETTINGS_LOCALE_EN)],
    )
}

fn limits_package() -> Vec<u8> {
    package(
        SETTINGS_MANIFEST,
        &interactive_limits(),
        &[("en", SETTINGS_LOCALE_EN)],
    )
}

fn node_action_package() -> Vec<u8> {
    package(
        NODE_ACTION_MANIFEST,
        &interactive_minimal(),
        &[("en", NODE_ACTION_LOCALE_EN)],
    )
}

fn media_package() -> Vec<u8> {
    package(MEDIA_MANIFEST, &media_minimal(), &[("en", MEDIA_LOCALE_EN)])
}

async fn load_package(
    host: &PluginHost,
    package: Vec<u8>,
    services: Arc<dyn HostServices>,
) -> Result<PluginHandle, PluginError> {
    let inspected = host.inspect(&package)?;
    let grants = PermissionGrants::approve_all(inspected.manifest().permissions());
    host.load(package, grants, services).await
}

fn error_code<T>(result: Result<T, PluginError>) -> PluginErrorCode {
    match result {
        Ok(_) => PluginErrorCode::Trap,
        Err(error) => error.code(),
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

fn node_binding(project: u64, epoch: u64, symbol: &str, action: Option<&str>) -> NodeBinding {
    let binding = NodeBinding::new(
        ProjectScope::new(project, epoch, 11),
        "canvas.flow",
        7,
        3,
        symbol,
        "node-revision-1",
        PluginMediaType::Image,
    );
    match action {
        Some(action) => binding.with_action(action),
        None => binding,
    }
}

fn find_button(node: &UiNode) -> Option<UiId> {
    match node.content() {
        UiContent::Button { .. } => Some(node.id().clone()),
        UiContent::Column { children, .. } | UiContent::Row { children, .. } => {
            children.iter().find_map(find_button)
        }
        _ => None,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn inspect_accepts_both_sprint_a_worlds_and_rejects_unknown_imports()
-> Result<(), Box<dyn Error>> {
    let host = PluginHost::new(HostConfig::new(tokio::runtime::Handle::current()))?;
    let interactive = host.inspect(&settings_package())?;
    assert!(interactive.abi_checked());
    assert_eq!(interactive.manifest().world(), PluginWorld::Interactive);
    let media = host.inspect(&media_package())?;
    assert!(media.abi_checked());
    assert_eq!(media.manifest().world(), PluginWorld::MediaProvider);
    let unknown = package(
        SETTINGS_MANIFEST,
        &wat::unknown_import()?,
        &[("en", SETTINGS_LOCALE_EN)],
    );
    assert_eq!(
        error_code(host.inspect(&unknown)),
        PluginErrorCode::IncompatibleVersion
    );
    let browser = package(BROWSER_MANIFEST, &interactive_minimal(), &[("en", "{}")]);
    let inspected = host.inspect(&browser)?;
    assert!(inspected.abi_checked());
    assert_eq!(inspected.manifest().world(), PluginWorld::Browser);
    let loaded = host
        .load(
            browser,
            PermissionGrants::default(),
            Arc::new(FakeHost::new()),
        )
        .await
        .expect("browser load");
    assert_eq!(loaded.manifest().world(), PluginWorld::Browser);
    host.unload(loaded.id()).await.expect("browser unload");
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn inspect_rejects_missing_or_mistyped_exports_and_core_modules() -> Result<(), Box<dyn Error>>
{
    let host = PluginHost::new(HostConfig::new(tokio::runtime::Handle::current()))?;
    let missing = package(
        SETTINGS_MANIFEST,
        &wat::missing_exports()?,
        &[("en", SETTINGS_LOCALE_EN)],
    );
    assert_eq!(
        error_code(host.inspect(&missing)),
        PluginErrorCode::IncompatibleVersion
    );
    let mistyped = package(
        SETTINGS_MANIFEST,
        &wat::mistyped_exports()?,
        &[("en", SETTINGS_LOCALE_EN)],
    );
    assert_eq!(
        error_code(host.inspect(&mistyped)),
        PluginErrorCode::IncompatibleVersion
    );
    let core = package(
        SETTINGS_MANIFEST,
        &wat::core_module()?,
        &[("en", SETTINGS_LOCALE_EN)],
    );
    assert_eq!(
        error_code(host.inspect(&core)),
        PluginErrorCode::InvalidPackage
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn load_activates_and_unload_disables_a_plugin() -> Result<(), Box<dyn Error>> {
    let host = PluginHost::new(HostConfig::new(tokio::runtime::Handle::current()))?;
    let fake = Arc::new(FakeHost::new());
    let handle = load_package(&host, settings_package(), fake.clone()).await?;
    assert_eq!(handle.state(), PluginState::Active);
    assert!(host.active(handle.id()).is_some());
    assert_eq!(host.list().len(), 1);
    assert_eq!(host.list()[0].state(), PluginState::Active);
    assert_eq!(
        handle.translate("en", "example.running").as_deref(),
        Some("Running")
    );
    host.unload(handle.id()).await?;
    assert_eq!(handle.state(), PluginState::Disabled);
    assert!(host.active(handle.id()).is_none());
    assert_eq!(
        error_code(handle.render_settings(CancellationToken::new()).await),
        PluginErrorCode::StaleHandle
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unload_rejects_later_calls_with_stale_handle() -> Result<(), Box<dyn Error>> {
    let host = PluginHost::new(HostConfig::new(tokio::runtime::Handle::current()))?;
    let settings = load_package(&host, settings_package(), Arc::new(FakeHost::new())).await?;
    let settings_generation = settings.generation();
    host.unload_generation(settings.id(), settings_generation)
        .await?;
    assert_eq!(settings.state(), PluginState::Disabled);
    assert_eq!(
        error_code(settings.render_settings(CancellationToken::new()).await),
        PluginErrorCode::StaleHandle
    );
    assert_eq!(
        error_code(
            settings
                .settings_event(
                    UiEvent::new(
                        1,
                        UiId::parse("preferences.button")?,
                        UiEventKind::Click,
                        UiEventValue::Null,
                    ),
                    CancellationToken::new(),
                )
                .await,
        ),
        PluginErrorCode::StaleHandle
    );

    let actions = load_package(&host, node_action_package(), Arc::new(FakeHost::new())).await?;
    let lease = actions
        .scope()
        .issue_node(node_binding(1, 1, "node-1", Some("caption-image")))?;
    host.unload_generation(actions.id(), actions.generation())
        .await?;
    assert_eq!(actions.state(), PluginState::Disabled);
    assert_eq!(
        error_code(actions.scope().resolve_node(&lease)),
        PluginErrorCode::StaleHandle
    );
    assert_eq!(
        error_code(
            actions
                .invoke_node_action(
                    "caption-image",
                    NodeActionInput::new(lease, PluginMediaType::Image),
                    CancellationToken::new(),
                )
                .await,
        ),
        PluginErrorCode::StaleHandle
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn activate_trap_fails_load_and_render_trap_keeps_generation_active()
-> Result<(), Box<dyn Error>> {
    let host = PluginHost::new(HostConfig::new(tokio::runtime::Handle::current()))?;
    let trap_package = package(
        SETTINGS_MANIFEST,
        &wat::interactive_activate_trap()?,
        &[("en", SETTINGS_LOCALE_EN)],
    );
    let inspected = host.inspect(&trap_package)?;
    let grants = PermissionGrants::approve_all(inspected.manifest().permissions());
    let failed = host
        .load(trap_package, grants, Arc::new(FakeHost::new()))
        .await;
    assert_eq!(error_code(failed), PluginErrorCode::Trap);
    assert!(
        host.active(&PluginId::parse("example.preferences")?)
            .is_none()
    );
    assert!(host.list().is_empty());

    let faulting_package = package(
        SETTINGS_MANIFEST,
        &wat::interactive_trap_render()?,
        &[("en", SETTINGS_LOCALE_EN)],
    );
    let faulting = load_package(&host, faulting_package, Arc::new(FakeHost::new())).await?;
    let healthy = load_package(&host, settings_package(), Arc::new(FakeHost::new())).await?;
    assert_eq!(
        error_code(faulting.render_settings(CancellationToken::new()).await),
        PluginErrorCode::Trap
    );
    assert_eq!(faulting.state(), PluginState::Active);
    assert_eq!(healthy.state(), PluginState::Active);
    let snapshot = healthy.render_settings(CancellationToken::new()).await?;
    assert_eq!(snapshot.revision(), 1);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn repeated_traps_latch_faulted_on_the_third_fault() -> Result<(), Box<dyn Error>> {
    let host = PluginHost::new(HostConfig::new(tokio::runtime::Handle::current()))?;
    let fake = Arc::new(FakeHost::new());
    fake.set_mode("trap");
    let handle = load_package(&host, limits_package(), fake.clone()).await?;
    assert_eq!(
        error_code(handle.render_settings(CancellationToken::new()).await),
        PluginErrorCode::Trap
    );
    assert_eq!(handle.state(), PluginState::Active);
    assert_eq!(fake.call_count(CallPurpose::Activate), 1);
    assert_eq!(
        error_code(handle.render_settings(CancellationToken::new()).await),
        PluginErrorCode::Trap
    );
    assert_eq!(handle.state(), PluginState::Active);
    assert_eq!(fake.call_count(CallPurpose::Activate), 2);
    assert_eq!(
        error_code(handle.render_settings(CancellationToken::new()).await),
        PluginErrorCode::Trap
    );
    assert_eq!(handle.state(), PluginState::Faulted);
    assert_eq!(fake.call_count(CallPurpose::Activate), 3);
    assert_eq!(
        error_code(handle.render_settings(CancellationToken::new()).await),
        PluginErrorCode::StaleHandle
    );
    assert_eq!(fake.call_count(CallPurpose::Activate), 3);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn failed_reactivation_counts_toward_the_fault_latch() -> Result<(), Box<dyn Error>> {
    let host = PluginHost::new(HostConfig::new(tokio::runtime::Handle::current()))?;
    let fake = Arc::new(FakeHost::new());
    fake.set_mode("trap");
    let handle = load_package(&host, limits_package(), fake.clone()).await?;
    assert_eq!(
        error_code(handle.render_settings(CancellationToken::new()).await),
        PluginErrorCode::Trap
    );
    assert_eq!(handle.state(), PluginState::Active);
    assert_eq!(fake.call_count(CallPurpose::Activate), 1);
    fake.set_config_json(r#"{"activateTrap":true}"#);
    assert_eq!(
        error_code(handle.render_settings(CancellationToken::new()).await),
        PluginErrorCode::Trap
    );
    assert_eq!(handle.state(), PluginState::Active);
    assert_eq!(fake.call_count(CallPurpose::Activate), 2);
    assert_eq!(
        error_code(handle.render_settings(CancellationToken::new()).await),
        PluginErrorCode::Trap
    );
    assert_eq!(handle.state(), PluginState::Faulted);
    assert_eq!(fake.call_count(CallPurpose::Activate), 3);
    assert_eq!(
        error_code(handle.render_settings(CancellationToken::new()).await),
        PluginErrorCode::StaleHandle
    );
    assert_eq!(fake.call_count(CallPurpose::Activate), 3);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn user_cancellation_does_not_count_toward_the_fault_latch() -> Result<(), Box<dyn Error>> {
    let host = PluginHost::new(HostConfig::new(tokio::runtime::Handle::current()))?;
    let fake = Arc::new(FakeHost::new());
    fake.set_mode("hang");
    let handle = load_package(&host, limits_package(), fake.clone()).await?;
    for _ in 0..3 {
        let entered = fake.call_count(CallPurpose::RenderSettings);
        let cancel = CancellationToken::new();
        let call = tokio::spawn({
            let handle = handle.clone();
            let cancel = cancel.clone();
            async move { handle.render_settings(cancel).await }
        });
        let deadline = Instant::now() + Duration::from_secs(1);
        while fake.call_count(CallPurpose::RenderSettings) <= entered && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        cancel.cancel();
        assert_eq!(error_code(call.await?), PluginErrorCode::Cancelled);
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(handle.state(), PluginState::Active);
    }
    assert_eq!(fake.call_count(CallPurpose::Activate), 3);
    fake.set_mode("trap");
    assert_eq!(
        error_code(handle.render_settings(CancellationToken::new()).await),
        PluginErrorCode::Trap
    );
    assert_eq!(fake.call_count(CallPurpose::Activate), 4);
    assert_eq!(handle.state(), PluginState::Active);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fuel_exhaustion_returns_resource_limit_and_keeps_host_alive() -> Result<(), Box<dyn Error>>
{
    let config = HostConfig::new(tokio::runtime::Handle::current())
        .with_max_call_fuel(1_000_000)
        .with_general_timeout(Duration::from_secs(5));
    let host = PluginHost::new(config)?;
    let fake = Arc::new(FakeHost::new());
    fake.set_mode("loop");
    let handle = load_package(&host, limits_package(), fake.clone()).await?;
    assert_eq!(
        error_code(handle.render_settings(CancellationToken::new()).await),
        PluginErrorCode::ResourceLimit
    );
    assert_eq!(handle.state(), PluginState::Active);
    fake.set_config_json("{}");
    assert_eq!(
        handle
            .render_settings(CancellationToken::new())
            .await?
            .revision(),
        1
    );
    assert_eq!(fake.call_count(CallPurpose::Activate), 2);
    assert_eq!(handle.state(), PluginState::Active);
    let healthy = load_package(&host, settings_package(), Arc::new(FakeHost::new())).await?;
    assert_eq!(healthy.state(), PluginState::Active);
    assert_eq!(
        healthy
            .render_settings(CancellationToken::new())
            .await?
            .revision(),
        1
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn epoch_deadline_returns_timeout() -> Result<(), Box<dyn Error>> {
    let config = HostConfig::new(tokio::runtime::Handle::current())
        .with_max_call_fuel(u64::MAX)
        .with_general_timeout(Duration::from_millis(200))
        .with_epoch_tick(Duration::from_millis(5));
    let host = PluginHost::new(config)?;
    let fake = Arc::new(FakeHost::new());
    fake.set_mode("loop");
    let handle = load_package(&host, limits_package(), fake.clone()).await?;
    let started = Instant::now();
    assert_eq!(
        error_code(handle.render_settings(CancellationToken::new()).await),
        PluginErrorCode::Timeout
    );
    assert!(started.elapsed() < Duration::from_secs(2));
    assert_eq!(handle.state(), PluginState::Active);
    tokio::time::sleep(Duration::from_millis(100)).await;
    fake.set_config_json("{}");
    assert_eq!(
        handle
            .render_settings(CancellationToken::new())
            .await?
            .revision(),
        1
    );
    assert_eq!(fake.call_count(CallPurpose::Activate), 2);
    assert_eq!(handle.state(), PluginState::Active);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn memory_growth_hits_resource_limiter_and_returns_resource_limit()
-> Result<(), Box<dyn Error>> {
    let host = PluginHost::new(HostConfig::new(tokio::runtime::Handle::current()))?;
    let fake = Arc::new(FakeHost::new());
    fake.set_mode("grow");
    let handle = load_package(&host, limits_package(), fake).await?;
    assert_eq!(
        error_code(handle.render_settings(CancellationToken::new()).await),
        PluginErrorCode::ResourceLimit
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn queued_calls_cancel_before_entering_store() -> Result<(), Box<dyn Error>> {
    let config = HostConfig::new(tokio::runtime::Handle::current())
        .with_general_timeout(Duration::from_secs(5));
    let host = PluginHost::new(config)?;
    let fake = Arc::new(FakeHost::new());
    fake.set_mode("hang");
    fake.push_http(HttpOutcome::Slow(Duration::from_millis(500)));
    let handle = load_package(&host, limits_package(), fake.clone()).await?;
    let first = tokio::spawn({
        let handle = handle.clone();
        async move { handle.render_settings(CancellationToken::new()).await }
    });
    let deadline = Instant::now() + Duration::from_secs(1);
    while fake.call_count(CallPurpose::RenderSettings) < 2 && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let cancel = CancellationToken::new();
    let second = tokio::spawn({
        let handle = handle.clone();
        let cancel = cancel.clone();
        async move { handle.render_settings(cancel).await }
    });
    tokio::time::sleep(Duration::from_millis(20)).await;
    let recorded = fake.call_count(CallPurpose::RenderSettings);
    cancel.cancel();
    assert_eq!(error_code(second.await?), PluginErrorCode::Cancelled);
    let snapshot = first.await??;
    assert_eq!(snapshot.revision(), 1);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(fake.call_count(CallPurpose::RenderSettings), recorded);
    assert_eq!(handle.state(), PluginState::Active);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn in_flight_cancellation_drops_store_and_next_call_reactivates() -> Result<(), Box<dyn Error>>
{
    let host = PluginHost::new(HostConfig::new(tokio::runtime::Handle::current()))?;
    let fake = Arc::new(FakeHost::new());
    fake.set_mode("hang");
    fake.push_http(HttpOutcome::Pending);
    let handle = load_package(&host, limits_package(), fake.clone()).await?;
    let cancel = CancellationToken::new();
    let call = tokio::spawn({
        let handle = handle.clone();
        let cancel = cancel.clone();
        async move { handle.render_settings(cancel).await }
    });
    let deadline = Instant::now() + Duration::from_secs(1);
    while fake.call_count(CallPurpose::RenderSettings) == 0 && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    cancel.cancel();
    assert_eq!(error_code(call.await?), PluginErrorCode::Cancelled);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(handle.state(), PluginState::Active);
    assert_eq!(fake.call_count(CallPurpose::Activate), 1);
    assert_eq!(fake.call_count(CallPurpose::RenderSettings), 2);
    fake.set_config_json("{}");
    let snapshot = handle.render_settings(CancellationToken::new()).await?;
    assert_eq!(snapshot.revision(), 1);
    assert_eq!(fake.call_count(CallPurpose::Activate), 2);
    assert_eq!(fake.call_count(CallPurpose::RenderSettings), 3);
    assert_eq!(handle.state(), PluginState::Active);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn calls_queued_behind_a_timed_out_call_cancel_without_entering_the_store()
-> Result<(), Box<dyn Error>> {
    let config = HostConfig::new(tokio::runtime::Handle::current())
        .with_general_timeout(Duration::from_millis(500));
    let host = PluginHost::new(config)?;
    let fake = Arc::new(FakeHost::new());
    fake.set_mode("hang");
    fake.push_http(HttpOutcome::Pending);
    let handle = load_package(&host, limits_package(), fake.clone()).await?;
    let first = tokio::spawn({
        let handle = handle.clone();
        async move { handle.render_settings(CancellationToken::new()).await }
    });
    let deadline = Instant::now() + Duration::from_secs(1);
    while fake.call_count(CallPurpose::RenderSettings) == 0 && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    let second = tokio::spawn({
        let handle = handle.clone();
        async move { handle.render_settings(CancellationToken::new()).await }
    });
    assert_eq!(error_code(first.await?), PluginErrorCode::Timeout);
    assert_eq!(error_code(second.await?), PluginErrorCode::Cancelled);
    assert_eq!(fake.call_count(CallPurpose::RenderSettings), 2);
    assert_eq!(fake.call_count(CallPurpose::Activate), 1);
    assert_eq!(handle.state(), PluginState::Active);
    fake.set_config_json("{}");
    let snapshot = handle.render_settings(CancellationToken::new()).await?;
    assert_eq!(snapshot.revision(), 1);
    assert_eq!(fake.call_count(CallPurpose::Activate), 2);
    assert_eq!(fake.call_count(CallPurpose::RenderSettings), 3);
    assert_eq!(handle.state(), PluginState::Active);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_faulted_store_releases_its_live_store_permit() -> Result<(), Box<dyn Error>> {
    let config = HostConfig::new(tokio::runtime::Handle::current()).with_max_live_stores(1);
    let host = PluginHost::new(config)?;
    let fake = Arc::new(FakeHost::new());
    fake.set_mode("trap");
    let faulting = load_package(&host, limits_package(), fake.clone()).await?;
    assert_eq!(
        error_code(faulting.render_settings(CancellationToken::new()).await),
        PluginErrorCode::Trap
    );
    tokio::time::sleep(Duration::from_millis(20)).await;
    let healthy = load_package(&host, settings_package(), Arc::new(FakeHost::new())).await?;
    assert_eq!(healthy.state(), PluginState::Active);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unload_during_an_in_flight_call_ends_disabled_without_restart()
-> Result<(), Box<dyn Error>> {
    let host = PluginHost::new(HostConfig::new(tokio::runtime::Handle::current()))?;
    let fake = Arc::new(FakeHost::new());
    fake.set_mode("hang");
    fake.push_http(HttpOutcome::Pending);
    let handle = load_package(&host, limits_package(), fake.clone()).await?;
    let call = tokio::spawn({
        let handle = handle.clone();
        async move { handle.render_settings(CancellationToken::new()).await }
    });
    let deadline = Instant::now() + Duration::from_secs(1);
    while fake.call_count(CallPurpose::RenderSettings) == 0 && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    host.unload(handle.id()).await?;
    assert_eq!(error_code(call.await?), PluginErrorCode::Cancelled);
    assert_eq!(handle.state(), PluginState::Disabled);
    assert_eq!(fake.call_count(CallPurpose::Activate), 1);
    assert!(host.active(handle.id()).is_none());
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unload_after_a_fault_ends_disabled_without_reactivating() -> Result<(), Box<dyn Error>> {
    let host = PluginHost::new(HostConfig::new(tokio::runtime::Handle::current()))?;
    let fake = Arc::new(FakeHost::new());
    fake.set_mode("trap");
    let handle = load_package(&host, limits_package(), fake.clone()).await?;
    assert_eq!(
        error_code(handle.render_settings(CancellationToken::new()).await),
        PluginErrorCode::Trap
    );
    assert_eq!(handle.state(), PluginState::Active);
    assert_eq!(fake.call_count(CallPurpose::Activate), 1);
    host.unload(handle.id()).await?;
    assert_eq!(handle.state(), PluginState::Disabled);
    assert_eq!(fake.call_count(CallPurpose::Activate), 1);
    assert_eq!(
        error_code(handle.render_settings(CancellationToken::new()).await),
        PluginErrorCode::StaleHandle
    );
    assert_eq!(fake.call_count(CallPurpose::Activate), 1);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reloaded_generation_starts_with_a_clean_fault_count() -> Result<(), Box<dyn Error>> {
    let host = PluginHost::new(HostConfig::new(tokio::runtime::Handle::current()))?;
    let fake = Arc::new(FakeHost::new());
    fake.set_mode("trap");
    let handle = load_package(&host, limits_package(), fake.clone()).await?;
    for _ in 0..3 {
        assert_eq!(
            error_code(handle.render_settings(CancellationToken::new()).await),
            PluginErrorCode::Trap
        );
    }
    assert_eq!(handle.state(), PluginState::Faulted);
    host.unload(handle.id()).await?;
    let restarted = load_package(&host, limits_package(), Arc::new(FakeHost::new())).await?;
    assert_ne!(restarted.generation(), handle.generation());
    assert_eq!(restarted.state(), PluginState::Active);
    assert_eq!(
        restarted
            .render_settings(CancellationToken::new())
            .await?
            .revision(),
        1
    );
    assert_eq!(restarted.state(), PluginState::Active);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_fault_clears_the_last_settings_tree() -> Result<(), Box<dyn Error>> {
    let host = PluginHost::new(HostConfig::new(tokio::runtime::Handle::current()))?;
    let fake = Arc::new(FakeHost::new());
    let handle = load_package(&host, limits_package(), fake.clone()).await?;
    let first = handle.render_settings(CancellationToken::new()).await?;
    assert_eq!(first.revision(), 1);
    fake.set_mode("trap");
    assert_eq!(
        error_code(handle.render_settings(CancellationToken::new()).await),
        PluginErrorCode::Trap
    );
    let stale = UiEvent::new(
        1,
        UiId::parse("limits.text")?,
        UiEventKind::Click,
        UiEventValue::Null,
    );
    assert_eq!(
        error_code(handle.settings_event(stale, CancellationToken::new()).await),
        PluginErrorCode::StaleHandle
    );
    fake.set_config_json("{}");
    let second = handle.render_settings(CancellationToken::new()).await?;
    assert_eq!(second.revision(), 2);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hanging_http_import_obeys_shared_deadline() -> Result<(), Box<dyn Error>> {
    let config = HostConfig::new(tokio::runtime::Handle::current())
        .with_general_timeout(Duration::from_millis(200));
    let host = PluginHost::new(config)?;
    let fake = Arc::new(FakeHost::new());
    fake.set_mode("hang");
    fake.push_http(HttpOutcome::Pending);
    let handle = load_package(&host, limits_package(), fake).await?;
    let started = Instant::now();
    assert_eq!(
        error_code(handle.render_settings(CancellationToken::new()).await),
        PluginErrorCode::Timeout
    );
    assert!(started.elapsed() < Duration::from_secs(2));
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn revocation_invalidates_outstanding_node_leases() -> Result<(), Box<dyn Error>> {
    let host = PluginHost::new(HostConfig::new(tokio::runtime::Handle::current()))?;
    let handle = load_package(&host, settings_package(), Arc::new(FakeHost::new())).await?;
    let scope = handle.scope();
    let binding = node_binding(1, 1, "node-1", None);
    let lease = scope.issue_node(binding.clone())?;
    assert_eq!(scope.resolve_node(&lease)?, binding);
    scope.revoke_node(&lease);
    assert_eq!(
        error_code(scope.resolve_node(&lease)),
        PluginErrorCode::StaleHandle
    );
    let media = scope.issue_media(MediaBinding::new("media-1", PluginMediaType::Image))?;
    scope.revoke_all();
    assert_eq!(
        error_code(scope.resolve_media(&media)),
        PluginErrorCode::StaleHandle
    );
    assert_eq!(scope.len(), 0);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cross_project_node_lease_is_rejected_as_stale() -> Result<(), Box<dyn Error>> {
    let host = PluginHost::new(HostConfig::new(tokio::runtime::Handle::current()))?;
    let handle = load_package(&host, settings_package(), Arc::new(FakeHost::new())).await?;
    let scope = handle.scope();
    scope.set_project(Some(ProjectScope::new(1, 1, 11)));
    let lease = scope.issue_node(node_binding(1, 1, "node-1", None))?;
    scope.set_project(Some(ProjectScope::new(2, 2, 12)));
    assert_eq!(
        error_code(scope.resolve_node(&lease)),
        PluginErrorCode::StaleHandle
    );
    let second = scope.issue_node(node_binding(2, 2, "node-2", None))?;
    scope.set_project(None);
    assert_eq!(
        error_code(scope.resolve_node(&second)),
        PluginErrorCode::StaleHandle
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn node_status_requires_active_action_and_permitted_label() -> Result<(), Box<dyn Error>> {
    let host = PluginHost::new(HostConfig::new(tokio::runtime::Handle::current()))?;
    let fake = Arc::new(FakeHost::new());
    let handle = load_package(&host, node_action_package(), fake.clone()).await?;
    let action_id = handle
        .manifest()
        .contributions()
        .node_actions()
        .first()
        .map(|action| action.id().to_owned())
        .ok_or_else(|| std::io::Error::other("missing node action contribution"))?;
    let action_lease = handle
        .scope()
        .issue_node(node_binding(1, 1, "node-1", Some(&action_id)))?;
    handle
        .invoke_node_action(
            &action_id,
            NodeActionInput::new(action_lease, PluginMediaType::Image),
            CancellationToken::new(),
        )
        .await?;
    assert_eq!(lock(&fake.statuses).len(), 1);
    assert_eq!(lock(&fake.statuses)[0].1, "example.running");

    let inactive_lease = handle
        .scope()
        .issue_node(node_binding(1, 1, "node-2", None))?;
    let before = lock(&fake.statuses).len();
    assert_eq!(
        error_code(
            handle
                .invoke_node_action(
                    &action_id,
                    NodeActionInput::new(inactive_lease, PluginMediaType::Image),
                    CancellationToken::new(),
                )
                .await,
        ),
        PluginErrorCode::PermissionDenied
    );
    assert_eq!(lock(&fake.statuses).len(), before);

    let bad_package = package(
        NODE_ACTION_MANIFEST,
        &wat::interactive_bad_status_label()?,
        &[("en", NODE_ACTION_LOCALE_EN)],
    );
    let bad_fake = Arc::new(FakeHost::new());
    let bad_handle = load_package(&host, bad_package, bad_fake.clone()).await?;
    let bad_lease =
        bad_handle
            .scope()
            .issue_node(node_binding(1, 1, "node-3", Some(&action_id)))?;
    assert_eq!(
        error_code(
            bad_handle
                .invoke_node_action(
                    &action_id,
                    NodeActionInput::new(bad_lease, PluginMediaType::Image),
                    CancellationToken::new(),
                )
                .await,
        ),
        PluginErrorCode::PermissionDenied
    );
    assert!(lock(&bad_fake.statuses).is_empty());
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deactivate_runs_under_separate_budget_and_fault_drops_store() -> Result<(), Box<dyn Error>>
{
    let config = HostConfig::new(tokio::runtime::Handle::current())
        .with_max_live_stores(1)
        .with_max_call_fuel(u64::MAX)
        .with_general_timeout(Duration::from_secs(5))
        .with_deactivation_timeout(Duration::from_millis(100));
    let host = PluginHost::new(config)?;
    let fake = Arc::new(FakeHost::new());
    fake.set_config_json("{\"deactivateTrap\":true}");
    let handle = load_package(&host, limits_package(), fake.clone()).await?;
    let started = Instant::now();
    host.unload(handle.id()).await?;
    assert!(started.elapsed() < Duration::from_secs(1));
    assert_eq!(handle.state(), PluginState::Disabled);
    assert_eq!(fake.call_count(CallPurpose::Deactivate), 1);
    assert!(host.active(handle.id()).is_none());
    assert!(host.list().is_empty());
    assert_eq!(
        error_code(handle.render_settings(CancellationToken::new()).await),
        PluginErrorCode::StaleHandle
    );

    let hanging = package(
        SETTINGS_MANIFEST,
        &wat::interactive_deactivate_hang()?,
        &[("en", SETTINGS_LOCALE_EN)],
    );
    let hanging = load_package(&host, hanging, Arc::new(FakeHost::new())).await?;
    let started = Instant::now();
    host.unload(hanging.id()).await?;
    assert!(started.elapsed() < Duration::from_secs(1));
    assert_eq!(hanging.state(), PluginState::Disabled);

    let healthy = load_package(&host, settings_package(), Arc::new(FakeHost::new())).await?;
    assert_eq!(healthy.state(), PluginState::Active);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_plugin_generations_share_engine_but_not_stores_or_scopes() -> Result<(), Box<dyn Error>>
{
    let host = PluginHost::new(HostConfig::new(tokio::runtime::Handle::current()))?;
    let package = settings_package();
    let first = load_package(&host, package.clone(), Arc::new(FakeHost::new())).await?;
    let second = load_package(&host, package, Arc::new(FakeHost::new())).await?;
    assert_eq!(first.id(), second.id());
    assert_ne!(first.generation(), second.generation());
    assert_eq!(first.state(), PluginState::Active);
    assert_eq!(second.state(), PluginState::Active);
    assert_eq!(host.list().len(), 2);
    assert_eq!(
        host.active(first.id()).map(|handle| handle.generation()),
        Some(second.generation())
    );
    let lease = first
        .scope()
        .issue_node(node_binding(1, 1, "node-1", None))?;
    assert_eq!(
        error_code(second.scope().resolve_node(&lease)),
        PluginErrorCode::StaleHandle
    );
    assert_eq!(
        first
            .render_settings(CancellationToken::new())
            .await?
            .revision(),
        1
    );
    assert_eq!(
        second
            .render_settings(CancellationToken::new())
            .await?
            .revision(),
        1
    );
    host.unload_generation(first.id(), first.generation())
        .await?;
    assert_eq!(first.state(), PluginState::Disabled);
    assert_eq!(second.state(), PluginState::Active);
    assert_eq!(
        host.active(first.id()).map(|handle| handle.generation()),
        Some(second.generation())
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn provider_bind_generate_resume_cancel_price_balance_round_trip()
-> Result<(), Box<dyn Error>> {
    let host = PluginHost::new(HostConfig::new(tokio::runtime::Handle::current()))?;
    let handle = load_package(&host, media_package(), Arc::new(FakeHost::new())).await?;
    let provider_id = handle
        .manifest()
        .contributions()
        .media_providers()
        .first()
        .map(|provider| provider.id().to_owned())
        .ok_or_else(|| std::io::Error::other("missing media provider contribution"))?;
    let provider = handle.provider(&provider_id)?;
    assert_eq!(provider.provider_id(), provider_id.as_str());
    let catalog = provider
        .bind(
            ProviderBinding::new(provider_id.as_str(), "{}"),
            CancellationToken::new(),
        )
        .await?;
    assert_eq!(
        catalog.descriptor_json(),
        r#"{"provider":"example","models":[{"id":"example-image","mediaType":"image"},{"id":"example-video","mediaType":"video"}]}"#
    );
    assert_eq!(
        catalog.model_schemas_json(),
        r#"{"example-image":{"prompt":{"type":"string"}},"example-video":{"prompt":{"type":"string"}}}"#
    );
    assert!(catalog.legacy_mappings().is_empty());
    let submission = provider
        .generate(
            ProviderGenerateRequest::new(
                "example-image",
                PluginMediaType::Image,
                "A fixture prompt",
                "standard",
                "{}",
            ),
            CancellationToken::new(),
        )
        .await?;
    let task = match submission {
        ProviderSubmission::Pending(task) => task,
        ProviderSubmission::Completed(_) => {
            return Err(std::io::Error::other("expected a pending submission").into());
        }
    };
    assert_eq!(task.remote_id(), Some("task-1"));
    assert_eq!(task.extra_json(), "{}");
    let waiting = provider
        .resume(task.clone(), CancellationToken::new())
        .await?;
    assert_eq!(waiting, ProviderPoll::Waiting(None));
    let completed = provider
        .resume(task.clone(), CancellationToken::new())
        .await?;
    match completed {
        ProviderPoll::Completed(artifacts) => {
            let expected = ProviderArtifact::Inline {
                media_type: PluginMediaType::Image,
                bytes: b"fixture-bytes".to_vec(),
            };
            assert_eq!(artifacts.len(), 1);
            assert_eq!(artifacts.first(), Some(&expected));
        }
        other => {
            return Err(
                std::io::Error::other(format!("expected completed poll, got {other:?}")).into(),
            );
        }
    }
    let cancelled = provider.cancel(task, CancellationToken::new()).await?;
    assert_eq!(cancelled, ProviderCancelOutcome::Cancelled);
    let price = provider
        .price(
            ProviderPriceRequest::new("example-image", "{}", "{}"),
            CancellationToken::new(),
        )
        .await?;
    assert_eq!(
        price.as_deref(),
        Some(r#"{"amount":"1.00","currency":"USD"}"#)
    );
    let balance = provider.balance(CancellationToken::new()).await?;
    assert_eq!(
        balance.as_deref(),
        Some(r#"{"amount":"10.00","currency":"USD"}"#)
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn settings_event_with_stale_revision_is_dropped() -> Result<(), Box<dyn Error>> {
    let host = PluginHost::new(HostConfig::new(tokio::runtime::Handle::current()))?;
    let handle = load_package(&host, settings_package(), Arc::new(FakeHost::new())).await?;
    let first = handle.render_settings(CancellationToken::new()).await?;
    assert_eq!(first.revision(), 1);
    let button = find_button(first.tree().root())
        .ok_or_else(|| std::io::Error::other("fixture has no button"))?;
    let stale = UiEvent::new(0, button.clone(), UiEventKind::Click, UiEventValue::Null);
    assert_eq!(
        error_code(handle.settings_event(stale, CancellationToken::new()).await),
        PluginErrorCode::StaleHandle
    );
    let current = UiEvent::new(
        first.revision(),
        button,
        UiEventKind::Click,
        UiEventValue::Null,
    );
    let second = handle
        .settings_event(current, CancellationToken::new())
        .await?;
    assert_eq!(second.revision(), 2);
    let previous = UiEvent::new(
        first.revision(),
        UiId::parse("preferences.button")?,
        UiEventKind::Click,
        UiEventValue::Null,
    );
    assert_eq!(
        error_code(
            handle
                .settings_event(previous, CancellationToken::new())
                .await
        ),
        PluginErrorCode::StaleHandle
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn invalid_settings_tree_returns_invalid_ui() -> Result<(), Box<dyn Error>> {
    let host = PluginHost::new(HostConfig::new(tokio::runtime::Handle::current()))?;
    let package = package(
        SETTINGS_MANIFEST,
        &wat::interactive_invalid_settings()?,
        &[("en", SETTINGS_LOCALE_EN)],
    );
    let handle = load_package(&host, package, Arc::new(FakeHost::new())).await?;
    assert_eq!(
        error_code(handle.render_settings(CancellationToken::new()).await),
        PluginErrorCode::InvalidUi
    );
    assert_eq!(handle.state(), PluginState::Active);
    assert_eq!(
        error_code(handle.render_settings(CancellationToken::new()).await),
        PluginErrorCode::InvalidUi
    );
    Ok(())
}
