#![cfg(feature = "test-support")]

pub(crate) mod support_runtime;

use std::error::Error;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use plugins::test_support::{
    MEDIA_LOCALE_EN, MEDIA_MANIFEST, MEDIA_V1_1_MANIFEST, MEDIA_V1_2_MANIFEST,
    NODE_ACTION_LOCALE_EN, NODE_ACTION_MANIFEST, SETTINGS_LOCALE_EN, SETTINGS_MANIFEST,
    interactive_limits, interactive_minimal, media_minimal, media_v1_1_bind_purity,
    media_v1_1_bounds, media_v1_1_failure, media_v1_1_media_body, media_v1_1_minimal,
    media_v1_1_send_staged, media_v1_1_unknown_staged, media_v1_2_http_resume, media_v1_2_http_slow,
    media_v1_2_send_staged, media_v1_2_staged_failure, package,
};
use plugins::*;
use semver::Version;
use support_runtime::fake_host::{FakeHost, HttpOutcome};
use support_runtime::wat;
use types::CancellationToken;

const MEDIA_DESCRIPTOR_JSON: &str = r#"{"provider":"example-media","models":[{"id":"example-image","mediaType":"image"},{"id":"example-video","mediaType":"video"}]}"#;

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
        r#"{"provider":"example-media","models":[{"id":"example-image","mediaType":"image"},{"id":"example-video","mediaType":"video"}]}"#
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
        ProviderSubmission::Deferred(_) => {
            return Err(std::io::Error::other("unexpected deferred submission").into());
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

struct MediaTestHost {
    config: Mutex<ConfigSnapshot>,
    requests: Mutex<Vec<PluginHttpRequest>>,
    staged: Mutex<Vec<(PluginMediaType, String, Vec<u8>)>>,
    http_delay: Mutex<Option<Duration>>,
    staged_delay: Mutex<Option<Duration>>,
    staging: StagingFile,
}

impl MediaTestHost {
    fn new() -> Self {
        Self {
            config: Mutex::new(ConfigSnapshot::new("config-1", "{}")),
            requests: Mutex::new(Vec::new()),
            staged: Mutex::new(Vec::new()),
            http_delay: Mutex::new(None),
            staged_delay: Mutex::new(None),
            staging: StagingFile::new(
                "staging-token",
                ".openflow/tasks/staging/fixture/0.png",
                "staging-hash",
                18,
                PluginMediaType::Image,
                "image/png",
            ),
        }
    }

    fn set_http_delay(&self, delay: Duration) {
        *lock(&self.http_delay) = Some(delay);
    }

    fn set_staged_delay(&self, delay: Duration) {
        *lock(&self.staged_delay) = Some(delay);
    }
}

impl Default for MediaTestHost {
    fn default() -> Self {
        Self::new()
    }
}

async fn delayed<T>(
    cancel: CancellationToken,
    deadline: Instant,
    delay: Option<Duration>,
    value: T,
) -> Result<T, PluginError> {
    let Some(delay) = delay else {
        return Ok(value);
    };
    tokio::select! {
        biased;
        () = cancel.cancelled() => Err(PluginError::new(PluginErrorCode::Cancelled)),
        () = tokio::time::sleep_until(deadline.into()) => {
            Err(PluginError::new(PluginErrorCode::Timeout))
        }
        () = tokio::time::sleep(delay) => Ok(value),
    }
}

impl HostServices for MediaTestHost {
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
        let snapshot = ConfigSnapshot::new("config-2", json);
        *lock(&self.config) = snapshot.clone();
        Box::pin(async move { Ok(snapshot) })
    }

    fn read_node_input(
        &self,
        _call: &CallContext,
        _node: &NodeBinding,
    ) -> HostFuture<'_, NodeInput> {
        Box::pin(async { Ok(NodeInput::new(String::new(), Vec::new())) })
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

    fn http_send(
        &self,
        call: &CallContext,
        request: PluginHttpRequest,
    ) -> HostFuture<'_, PluginHttpResponse> {
        lock(&self.requests).push(request);
        let cancel = call.cancellation().clone();
        let deadline = call.deadline();
        let delay = *lock(&self.http_delay);
        Box::pin(async move {
            delayed(cancel, deadline, delay, PluginHttpResponse::new(200, Vec::new(), Vec::new()))
                .await
        })
    }

    fn http_send_staged(
        &self,
        call: &CallContext,
        request: PluginHttpRequest,
    ) -> HostFuture<'_, PluginStagedResponse> {
        lock(&self.requests).push(request);
        let cancel = call.cancellation().clone();
        let deadline = call.deadline();
        let delay = *lock(&self.staged_delay);
        let staging = self.staging.clone();
        Box::pin(async move {
            delayed(
                cancel,
                deadline,
                delay,
                PluginStagedResponse::new(200, Vec::new(), staging),
            )
            .await
        })
    }

    fn stage_media(
        &self,
        _call: &CallContext,
        media_type: PluginMediaType,
        mime_type: String,
        bytes: Vec<u8>,
    ) -> HostFuture<'_, StagingFile> {
        lock(&self.staged).push((media_type, mime_type, bytes));
        let staging = self.staging.clone();
        Box::pin(async move { Ok(staging) })
    }
}

fn media_v1_1_package(component: Vec<u8>) -> Vec<u8> {
    package(MEDIA_V1_1_MANIFEST, &component, &[("en", MEDIA_LOCALE_EN)])
}

fn media_v1_2_package(component: Vec<u8>) -> Vec<u8> {
    package(MEDIA_V1_2_MANIFEST, &component, &[("en", MEDIA_LOCALE_EN)])
}

fn media_generate_request(reference: Option<MediaHandle>) -> ProviderGenerateRequest {
    let request = ProviderGenerateRequest::new(
        "example-image",
        PluginMediaType::Image,
        "fixture prompt",
        "standard",
        "{}",
    );
    match reference {
        Some(media) => request.with_references(vec![ProviderReference::new(
            "reference-image",
            media,
            PluginMediaType::Image,
        )]),
        None => request,
    }
}

fn media_lease(media: MediaBinding, bytes: Vec<u8>) -> MediaLease {
    MediaLease::new(media, "image/png", bytes)
}

#[test]
fn media_wit_1_1_is_accepted_only_for_the_media_world() {
    let media = parse_manifest(MEDIA_V1_1_MANIFEST).expect("media 1.1 manifest");
    assert_eq!(media.wit_version(), &Version::new(1, 1, 0));
    assert_eq!(media.world(), PluginWorld::MediaProvider);
    for world in ["interactive-plugin", "browser-plugin"] {
        let text = MEDIA_V1_1_MANIFEST.replace("media-provider-plugin", world);
        let error = parse_manifest(&text).unwrap_err();
        assert_eq!(error.code(), PluginErrorCode::IncompatibleVersion);
    }
    let upgraded =
        MEDIA_V1_1_MANIFEST.replace("wit_version = \"1.1.0\"", "wit_version = \"1.2.0\"");
    assert_eq!(
        parse_manifest(&upgraded).expect("media 1.2 manifest").wit_version(),
        &Version::new(1, 2, 0)
    );
    let unsupported =
        MEDIA_V1_1_MANIFEST.replace("wit_version = \"1.1.0\"", "wit_version = \"1.3.0\"");
    let error = parse_manifest(&unsupported).unwrap_err();
    assert_eq!(error.code(), PluginErrorCode::IncompatibleVersion);
    let legacy = parse_manifest(MEDIA_MANIFEST).expect("media 1.0 manifest");
    assert_eq!(legacy.wit_version(), &Version::new(1, 0, 0));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn long_generate_calls_use_the_long_pool_beyond_the_normal_timeout(
) -> Result<(), Box<dyn Error>> {
    let host = PluginHost::new(
        HostConfig::new(tokio::runtime::Handle::current())
            .with_provider_generate_timeout(Duration::from_millis(100))
            .with_provider_generate_long_timeout(Duration::from_secs(2))
            .with_max_inflight_calls(1)
            .with_max_long_inflight_calls(1),
    )?;
    let services = Arc::new(FakeHost::new());
    let package = package(
        MEDIA_V1_2_MANIFEST,
        &media_v1_2_http_slow(),
        &[("en", MEDIA_LOCALE_EN)],
    );
    let handle = load_package(&host, package, services.clone()).await?;
    let provider = handle.provider("example-media-v12")?;
    services.push_http(HttpOutcome::Slow(Duration::from_millis(400)));
    let submission = provider
        .with_generate_timeout(Duration::from_secs(2))
        .generate(
            ProviderGenerateRequest::new(
                "example-image".to_owned(),
                PluginMediaType::Image,
                "fixture prompt",
                "standard",
                "{}",
            ),
            CancellationToken::new(),
        )
        .await?;
    assert!(matches!(submission, ProviderSubmission::Pending(_)));
    assert_eq!(handle.state(), PluginState::Active);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_generate_timeout_leaves_the_plugin_active() -> Result<(), Box<dyn Error>> {
    let host = PluginHost::new(
        HostConfig::new(tokio::runtime::Handle::current())
            .with_provider_generate_timeout(Duration::from_millis(100))
            .with_max_inflight_calls(1),
    )?;
    let services = Arc::new(FakeHost::new());
    let package = package(
        MEDIA_V1_2_MANIFEST,
        &media_v1_2_http_slow(),
        &[("en", MEDIA_LOCALE_EN)],
    );
    let handle = load_package(&host, package, services.clone()).await?;
    let provider = handle.provider("example-media-v12")?;
    services.push_http(HttpOutcome::Slow(Duration::from_millis(400)));
    let error = provider
        .generate(
            ProviderGenerateRequest::new(
                "example-image".to_owned(),
                PluginMediaType::Image,
                "fixture prompt",
                "standard",
                "{}",
            ),
            CancellationToken::new(),
        )
        .await
        .expect_err("normal generate times out");
    assert!(matches!(
        error.code(),
        PluginErrorCode::Timeout | PluginErrorCode::Cancelled
    ));
    assert_eq!(handle.state(), PluginState::Active);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_resume_staged_download_runs_past_the_resume_timeout_within_its_download_budget(
) -> Result<(), Box<dyn Error>> {
    let host = PluginHost::new(
        HostConfig::new(tokio::runtime::Handle::current())
            .with_provider_resume_timeout(Duration::from_millis(200))
            .with_max_inflight_calls(1),
    )?;
    let services = Arc::new(MediaTestHost::new());
    services.set_staged_delay(Duration::from_millis(600));
    let handle = load_package(
        &host,
        media_v1_2_package(media_v1_2_send_staged()),
        services.clone(),
    )
    .await?;
    let provider = handle
        .provider("example-media-v12")?
        .with_download_budget(Duration::from_secs(5));
    let task = ProviderTaskData::new(Some("task-1".to_owned()), "{}");
    let waiting = provider
        .resume(task.clone(), CancellationToken::new())
        .await?;
    assert_eq!(waiting, ProviderPoll::Waiting(None));
    let completed = provider.resume(task, CancellationToken::new()).await?;
    match completed {
        ProviderPoll::Completed(artifacts) => match artifacts.first() {
            Some(ProviderArtifact::Staged { staging }) => {
                assert_eq!(staging.token(), "staging-token");
            }
            other => {
                return Err(std::io::Error::other(format!(
                    "expected staged artifact, got {other:?}"
                ))
                .into());
            }
        },
        other => {
            return Err(
                std::io::Error::other(format!("expected completed poll, got {other:?}")).into(),
            );
        }
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_resume_without_a_staged_download_is_cut_at_the_resume_timeout(
) -> Result<(), Box<dyn Error>> {
    let host = PluginHost::new(
        HostConfig::new(tokio::runtime::Handle::current())
            .with_provider_resume_timeout(Duration::from_millis(200))
            .with_max_inflight_calls(1),
    )?;
    let services = Arc::new(MediaTestHost::new());
    services.set_http_delay(Duration::from_millis(600));
    let handle = load_package(
        &host,
        media_v1_2_package(media_v1_2_http_resume()),
        services.clone(),
    )
    .await?;
    let provider = handle
        .provider("example-media-v12")?
        .with_download_budget(Duration::from_secs(5));
    let task = ProviderTaskData::new(Some("task-1".to_owned()), "{}");
    provider
        .resume(task.clone(), CancellationToken::new())
        .await?;
    let error = provider
        .resume(task, CancellationToken::new())
        .await
        .expect_err("a resume without a staged download keeps the resume timeout");
    assert_eq!(error.code(), PluginErrorCode::Timeout);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_resume_staged_download_longer_than_its_download_budget_times_out(
) -> Result<(), Box<dyn Error>> {
    let host = PluginHost::new(
        HostConfig::new(tokio::runtime::Handle::current())
            .with_provider_resume_timeout(Duration::from_millis(200))
            .with_max_inflight_calls(1),
    )?;
    let services = Arc::new(MediaTestHost::new());
    services.set_staged_delay(Duration::from_secs(2));
    let handle = load_package(
        &host,
        media_v1_2_package(media_v1_2_staged_failure()),
        services.clone(),
    )
    .await?;
    let provider = handle
        .provider("example-media-v12")?
        .with_download_budget(Duration::from_millis(500));
    let task = ProviderTaskData::new(Some("task-1".to_owned()), "{}");
    provider
        .resume(task.clone(), CancellationToken::new())
        .await?;
    let error = provider
        .resume(task, CancellationToken::new())
        .await
        .expect_err("a staged download longer than the download budget times out");
    assert_eq!(error.code(), PluginErrorCode::Timeout);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn media_component_and_manifest_versions_must_match() -> Result<(), Box<dyn Error>> {
    let host = PluginHost::new(HostConfig::new(tokio::runtime::Handle::current()))?;
    let matching = media_v1_1_package(media_v1_1_minimal());
    assert!(host.inspect(&matching)?.abi_checked());
    let legacy_component = media_v1_1_package(media_minimal());
    assert_eq!(
        error_code(host.inspect(&legacy_component)),
        PluginErrorCode::IncompatibleVersion
    );
    let new_component = package(
        MEDIA_MANIFEST,
        &media_v1_1_minimal(),
        &[("en", MEDIA_LOCALE_EN)],
    );
    assert_eq!(
        error_code(host.inspect(&new_component)),
        PluginErrorCode::IncompatibleVersion
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn media_v1_1_provider_round_trip_uses_leases_and_staging() -> Result<(), Box<dyn Error>> {
    let host = PluginHost::new(HostConfig::new(tokio::runtime::Handle::current()))?;
    let services = Arc::new(MediaTestHost::new());
    let package = media_v1_1_package(media_v1_1_minimal());
    let inspected = host.inspect(&package)?;
    let grants = PermissionGrants::approve_all(inspected.manifest().permissions());
    let handle = host.load(package, grants, services.clone()).await?;
    let provider = handle.provider("example-media-v11")?;
    let catalog = provider
        .bind(
            ProviderBinding::new("example-media-v11", "{}"),
            CancellationToken::new(),
        )
        .await?;
    assert_eq!(catalog.descriptor_json(), MEDIA_DESCRIPTOR_JSON);

    let guard = provider.lease_media(vec![media_lease(
        MediaBinding::new("media-1", PluginMediaType::Image),
        b"reference-bytes".to_vec(),
    )])?;
    let reference = guard.first().expect("lease").clone();
    assert_eq!(
        handle.scope().resolve_leased_media(&reference)?.bytes(),
        b"reference-bytes"
    );

    let submission = provider
        .generate(
            media_generate_request(Some(reference.clone())),
            CancellationToken::new(),
        )
        .await?;
    let task = match submission {
        ProviderSubmission::Pending(task) => task,
        ProviderSubmission::Completed(_) => {
            return Err(std::io::Error::other("expected pending submission").into());
        }
        ProviderSubmission::Deferred(_) => {
            return Err(std::io::Error::other("unexpected deferred submission").into());
        }
    };
    assert_eq!(task.remote_id(), Some("task-1"));

    let waiting = provider
        .resume(task.clone(), CancellationToken::new())
        .await?;
    assert_eq!(waiting, ProviderPoll::Waiting(None));
    let completed = provider
        .resume(task.clone(), CancellationToken::new())
        .await?;
    let expected_staging = StagingFile::new(
        "staging-token",
        ".openflow/tasks/staging/fixture/0.png",
        "staging-hash",
        18,
        PluginMediaType::Image,
        "image/png",
    );
    match completed {
        ProviderPoll::Completed(artifacts) => {
            assert_eq!(
                artifacts.first(),
                Some(&ProviderArtifact::Staged {
                    staging: expected_staging,
                })
            );
        }
        other => {
            return Err(
                std::io::Error::other(format!("expected completed poll, got {other:?}")).into(),
            );
        }
    }
    assert_eq!(
        lock(&services.staged)
            .first()
            .map(|(_, _, bytes)| bytes.as_slice()),
        Some(b"fixture-v11-bytes".as_slice())
    );

    assert_eq!(
        provider.cancel(task, CancellationToken::new()).await?,
        ProviderCancelOutcome::Cancelled
    );
    assert_eq!(
        provider
            .price(
                ProviderPriceRequest::new("example-image", "{}", "{}"),
                CancellationToken::new(),
            )
            .await?
            .as_deref(),
        Some(r#"{"amount":"1.00","currency":"USD"}"#)
    );
    assert_eq!(
        provider.balance(CancellationToken::new()).await?.as_deref(),
        Some(r#"{"amount":"10.00","currency":"USD"}"#)
    );

    drop(guard);
    assert_eq!(
        error_code(handle.scope().resolve_leased_media(&reference)),
        PluginErrorCode::StaleHandle
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn media_v1_1_guest_failures_preserve_domain_codes() -> Result<(), Box<dyn Error>> {
    let host = PluginHost::new(HostConfig::new(tokio::runtime::Handle::current()))?;
    for (code, expected_code, expected_domain) in [
        (
            "providers.rate_limited",
            PluginErrorCode::Trap,
            Some("providers.rate_limited"),
        ),
        ("rate_limited", PluginErrorCode::Trap, None),
        ("nonsense", PluginErrorCode::Trap, None),
        (
            "plugins.permission_denied",
            PluginErrorCode::PermissionDenied,
            None,
        ),
    ] {
        let package = media_v1_1_package(media_v1_1_failure(code));
        let inspected = host.inspect(&package)?;
        let grants = PermissionGrants::approve_all(inspected.manifest().permissions());
        let handle = host
            .load(package, grants, Arc::new(MediaTestHost::new()))
            .await?;
        let provider = handle.provider("example-media-v11")?;
        let error = provider
            .generate(media_generate_request(None), CancellationToken::new())
            .await
            .unwrap_err();
        assert_eq!(error.code(), expected_code);
        assert_eq!(error.domain_code(), expected_domain);
        host.unload(handle.id()).await?;
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn host_media_read_clamps_and_rejects_out_of_bounds() -> Result<(), Box<dyn Error>> {
    let host = PluginHost::new(HostConfig::new(tokio::runtime::Handle::current()))?;
    let package = media_v1_1_package(media_v1_1_bounds());
    let inspected = host.inspect(&package)?;
    let grants = PermissionGrants::approve_all(inspected.manifest().permissions());
    let handle = host
        .load(package, grants, Arc::new(MediaTestHost::new()))
        .await?;
    let provider = handle.provider("example-media-v11")?;
    let guard = provider.lease_media(vec![media_lease(
        MediaBinding::new("media-bounds", PluginMediaType::Image),
        vec![7_u8; 5 * 1024 * 1024],
    )])?;
    let submission = provider
        .generate(
            media_generate_request(Some(guard.first().expect("lease").clone())),
            CancellationToken::new(),
        )
        .await?;
    assert!(matches!(submission, ProviderSubmission::Pending(_)));
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bind_is_pure_and_rejects_host_side_effects() -> Result<(), Box<dyn Error>> {
    let host = PluginHost::new(HostConfig::new(tokio::runtime::Handle::current()))?;
    let services = Arc::new(MediaTestHost::new());
    let package = media_v1_1_package(media_v1_1_bind_purity());
    let inspected = host.inspect(&package)?;
    let grants = PermissionGrants::approve_all(inspected.manifest().permissions());
    let handle = host.load(package, grants, services.clone()).await?;
    let provider = handle.provider("example-media-v11")?;
    provider
        .bind(
            ProviderBinding::new("example-media-v11", "{}"),
            CancellationToken::new(),
        )
        .await?;
    assert!(lock(&services.requests).is_empty());
    assert!(lock(&services.staged).is_empty());
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn body_media_carries_the_leased_bytes() -> Result<(), Box<dyn Error>> {
    let host = PluginHost::new(HostConfig::new(tokio::runtime::Handle::current()))?;
    let services = Arc::new(MediaTestHost::new());
    let package = media_v1_1_package(media_v1_1_media_body());
    let inspected = host.inspect(&package)?;
    let grants = PermissionGrants::approve_all(inspected.manifest().permissions());
    let handle = host.load(package, grants, services.clone()).await?;
    let provider = handle.provider("example-media-v11")?;
    let bytes = vec![3_u8, 1, 4, 1, 5];
    let guard = provider.lease_media(vec![media_lease(
        MediaBinding::new("media-body", PluginMediaType::Image),
        bytes.clone(),
    )])?;
    let submission = provider
        .generate(
            media_generate_request(Some(guard.first().expect("lease").clone())),
            CancellationToken::new(),
        )
        .await?;
    assert!(matches!(submission, ProviderSubmission::Pending(_)));
    let requests = lock(&services.requests);
    let request = requests.first().expect("http request");
    let media_body = request.media_body().expect("media body");
    assert_eq!(media_body.bytes().as_ref(), bytes.as_slice());
    assert_eq!(media_body.mime_type(), "image/png");
    assert!(request.body().is_empty());
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn send_staged_stage_and_unknown_tokens_resolve() -> Result<(), Box<dyn Error>> {
    let host = PluginHost::new(HostConfig::new(tokio::runtime::Handle::current()))?;

    let staged_host = Arc::new(MediaTestHost::new());
    let package = media_v1_1_package(media_v1_1_send_staged());
    let inspected = host.inspect(&package)?;
    let grants = PermissionGrants::approve_all(inspected.manifest().permissions());
    let handle = host.load(package, grants, staged_host.clone()).await?;
    let provider = handle.provider("example-media-v11")?;
    let task = ProviderTaskData::new(Some("task-1".to_owned()), "{}");
    let waiting = provider
        .resume(task.clone(), CancellationToken::new())
        .await?;
    assert_eq!(waiting, ProviderPoll::Waiting(None));
    let completed = provider.resume(task, CancellationToken::new()).await?;
    match completed {
        ProviderPoll::Completed(artifacts) => match artifacts.first() {
            Some(ProviderArtifact::Staged { staging }) => {
                assert_eq!(staging.token(), "staging-token");
            }
            other => {
                return Err(std::io::Error::other(format!(
                    "expected staged artifact, got {other:?}"
                ))
                .into());
            }
        },
        other => {
            return Err(
                std::io::Error::other(format!("expected completed poll, got {other:?}")).into(),
            );
        }
    }
    assert_eq!(lock(&staged_host.requests).len(), 1);
    host.unload(handle.id()).await?;

    let package = media_v1_1_package(media_v1_1_unknown_staged());
    let inspected = host.inspect(&package)?;
    let grants = PermissionGrants::approve_all(inspected.manifest().permissions());
    let handle = host
        .load(package, grants, Arc::new(MediaTestHost::new()))
        .await?;
    let provider = handle.provider("example-media-v11")?;
    let task = ProviderTaskData::new(Some("task-1".to_owned()), "{}");
    provider
        .resume(task.clone(), CancellationToken::new())
        .await?;
    assert_eq!(
        error_code(provider.resume(task, CancellationToken::new()).await),
        PluginErrorCode::StaleHandle
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn oversized_media_leases_are_rejected() -> Result<(), Box<dyn Error>> {
    let host = PluginHost::new(HostConfig::new(tokio::runtime::Handle::current()))?;
    let handle = load_package(&host, media_package(), Arc::new(MediaTestHost::new())).await?;
    let oversized = vec![0_u8; MAX_MEDIA_LEASE_BYTES as usize + 1];
    let error = handle
        .provider("example-media")?
        .lease_media(vec![media_lease(
            MediaBinding::new("media-oversized", PluginMediaType::Image),
            oversized,
        )])
        .err()
        .ok_or("oversized media lease was accepted")?;
    assert_eq!(error.code(), PluginErrorCode::ResourceLimit);
    Ok(())
}
