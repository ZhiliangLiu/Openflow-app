#![cfg(feature = "test-support")]

#[path = "runtime/support_runtime/wat.rs"]
mod wat;

use std::collections::BTreeMap;
use std::error::Error;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use plugins::test_support::{
    INTERACTIVE_V1_3_LOCALE_EN, INTERACTIVE_V1_3_MANIFEST, NODE_ACTION_LOCALE_EN,
    NODE_ACTION_MANIFEST, interactive_v1_3_minimal, interactive_v1_3_missing_lease, package,
};
use plugins::{
    CallContext, ConfigSnapshot, HostConfig, HostFuture, HostServices, NodeActionInput, NodeBinding,
    NodeInput, PermissionGrants, PermissionSet, PluginError, PluginErrorCode, PluginHost,
    PluginHttpRequest, PluginHttpResponse, PluginMediaType, PluginStagedResponse, PluginState,
    PromptSource, ProjectScope,
};
use types::CancellationToken;

const ACTION_ID: &str = "enhance-image";

struct InteractiveV1_3Host {
    config: Mutex<ConfigSnapshot>,
    statuses: Mutex<Vec<(NodeBinding, String, bool)>>,
    clears: Mutex<usize>,
    prompt_reads: Mutex<usize>,
    writes: Mutex<Vec<(NodeBinding, String, String)>>,
    kv: Mutex<BTreeMap<String, String>>,
    kv_calls: Mutex<Vec<String>>,
    kv_delay: Mutex<Option<Duration>>,
}

impl InteractiveV1_3Host {
    fn new() -> Self {
        Self {
            config: Mutex::new(ConfigSnapshot::new("config-1", "{}")),
            statuses: Mutex::new(Vec::new()),
            clears: Mutex::new(0),
            prompt_reads: Mutex::new(0),
            writes: Mutex::new(Vec::new()),
            kv: Mutex::new(BTreeMap::new()),
            kv_calls: Mutex::new(Vec::new()),
            kv_delay: Mutex::new(None),
        }
    }

    fn set_kv_delay(&self, delay: Duration) {
        *lock(&self.kv_delay) = Some(delay);
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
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

impl HostServices for InteractiveV1_3Host {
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
        Box::pin(async { Ok(NodeInput::new("compiled prompt", Vec::new())) })
    }

    fn set_node_status(
        &self,
        _call: &CallContext,
        node: &NodeBinding,
        label_key: String,
        cancellable: bool,
    ) -> HostFuture<'_, ()> {
        lock(&self.statuses).push((node.clone(), label_key, cancellable));
        Box::pin(async { Ok(()) })
    }

    fn clear_node_status(
        &self,
        _call: &CallContext,
        _node: &NodeBinding,
    ) -> HostFuture<'_, ()> {
        *lock(&self.clears) += 1;
        Box::pin(async { Ok(()) })
    }

    fn read_node_prompt_source(
        &self,
        _call: &CallContext,
        _node: &NodeBinding,
    ) -> HostFuture<'_, PromptSource> {
        *lock(&self.prompt_reads) += 1;
        Box::pin(async { Ok(PromptSource::new("source prompt", "rev-1")) })
    }

    fn write_node_prompt(
        &self,
        _call: &CallContext,
        node: &NodeBinding,
        expected_revision: String,
        prompt: String,
    ) -> HostFuture<'_, String> {
        lock(&self.writes).push((node.clone(), expected_revision, prompt));
        Box::pin(async { Ok("rev-2".to_owned()) })
    }

    fn kv_get(&self, call: &CallContext, key: String) -> HostFuture<'_, Option<String>> {
        lock(&self.kv_calls).push("get".to_owned());
        let delay = *lock(&self.kv_delay);
        let cancel = call.cancellation().clone();
        let deadline = call.deadline();
        let value = lock(&self.kv).get(&key).cloned();
        Box::pin(async move { delayed(cancel, deadline, delay, value).await })
    }

    fn kv_set(&self, _call: &CallContext, key: String, value: String) -> HostFuture<'_, ()> {
        lock(&self.kv_calls).push("set".to_owned());
        lock(&self.kv).insert(key, value);
        Box::pin(async { Ok(()) })
    }

    fn kv_delete(&self, _call: &CallContext, key: String) -> HostFuture<'_, ()> {
        lock(&self.kv_calls).push("delete".to_owned());
        lock(&self.kv).remove(&key);
        Box::pin(async { Ok(()) })
    }

    fn kv_list(&self, _call: &CallContext, prefix: String) -> HostFuture<'_, Vec<String>> {
        lock(&self.kv_calls).push("list".to_owned());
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

    fn http_send_staged(
        &self,
        _call: &CallContext,
        _request: PluginHttpRequest,
    ) -> HostFuture<'_, PluginStagedResponse> {
        Box::pin(async { Err(PluginError::new(PluginErrorCode::CapabilityUnavailable)) })
    }
}

fn action_binding(action_id: &str) -> NodeBinding {
    NodeBinding::new(
        ProjectScope::new(1, 1, 11),
        "canvas.flow",
        7,
        3,
        "node-1",
        "node-revision-1",
        PluginMediaType::Image,
    )
    .with_action(action_id)
}

fn v1_3_package(component: Vec<u8>) -> Vec<u8> {
    package(
        INTERACTIVE_V1_3_MANIFEST,
        &component,
        &[("en", INTERACTIVE_V1_3_LOCALE_EN)],
    )
}

async fn load_v1_3(
    host: &PluginHost,
    package: Vec<u8>,
    services: Arc<dyn HostServices>,
) -> Result<plugins::PluginHandle, PluginError> {
    let inspected = host.inspect(&package)?;
    let grants = PermissionGrants::approve_all(inspected.manifest().permissions());
    host.load(package, grants, services).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_1_3_interactive_package_loads_activates_and_runs_a_node_action()
-> Result<(), Box<dyn Error>> {
    let host = PluginHost::new(HostConfig::new(tokio::runtime::Handle::current()))?;
    let services = Arc::new(InteractiveV1_3Host::new());
    let package = v1_3_package(interactive_v1_3_minimal());
    let inspected = host.inspect(&package)?;
    assert!(inspected.abi_checked());
    assert_eq!(inspected.manifest().wit_version().to_string(), "1.3.0");
    assert!(inspected.manifest().permissions().node_write());
    assert!(inspected.manifest().permissions().storage());
    let handle = load_v1_3(&host, package, services.clone()).await?;
    assert_eq!(handle.state(), PluginState::Active);
    let lease = handle.scope().issue_node(action_binding(ACTION_ID))?;
    handle
        .invoke_node_action(
            ACTION_ID,
            NodeActionInput::new(lease, PluginMediaType::Image),
            CancellationToken::new(),
        )
        .await?;
    assert_eq!(*lock(&services.prompt_reads), 1);
    assert_eq!(lock(&services.statuses).len(), 1);
    assert_eq!(lock(&services.statuses)[0].1, "example.running");
    assert!(*lock(&services.clears) == 1);
    let writes = lock(&services.writes);
    assert_eq!(writes.len(), 1);
    assert_eq!(writes[0].1, "rev-1");
    assert_eq!(writes[0].2, "enhanced prompt");
    drop(writes);
    assert_eq!(
        *lock(&services.kv_calls),
        vec![
            "get".to_owned(),
            "set".to_owned(),
            "delete".to_owned(),
            "list".to_owned(),
        ]
    );
    assert!(lock(&services.kv).is_empty());
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn new_grants_are_checked_at_the_import_layer() -> Result<(), Box<dyn Error>> {
    let package = v1_3_package(interactive_v1_3_minimal());
    let host = PluginHost::new(HostConfig::new(tokio::runtime::Handle::current()))?;
    let inspected = host.inspect(&package)?;
    let declared = inspected.manifest().permissions();
    let without_write = PermissionSet::default()
        .with_node_read(true)
        .with_node_status(true)
        .with_storage(true);
    let grants = PermissionGrants::approve_all(declared).intersect(&without_write);
    let services = Arc::new(InteractiveV1_3Host::new());
    let handle = host.load(package.clone(), grants, services.clone()).await?;
    let lease = handle.scope().issue_node(action_binding(ACTION_ID))?;
    let error = handle
        .invoke_node_action(
            ACTION_ID,
            NodeActionInput::new(lease, PluginMediaType::Image),
            CancellationToken::new(),
        )
        .await
        .expect_err("write grant is missing");
    assert_eq!(error.code(), PluginErrorCode::PermissionDenied);
    assert!(lock(&services.writes).is_empty());
    assert!(lock(&services.kv_calls).is_empty());
    host.unload(handle.id()).await?;

    let host = PluginHost::new(HostConfig::new(tokio::runtime::Handle::current()))?;
    let inspected = host.inspect(&package)?;
    let declared = inspected.manifest().permissions();
    let without_storage = PermissionSet::default()
        .with_node_read(true)
        .with_node_status(true)
        .with_node_write(true);
    let grants = PermissionGrants::approve_all(declared).intersect(&without_storage);
    let services = Arc::new(InteractiveV1_3Host::new());
    let handle = host.load(package, grants, services.clone()).await?;
    let lease = handle.scope().issue_node(action_binding(ACTION_ID))?;
    let error = handle
        .invoke_node_action(
            ACTION_ID,
            NodeActionInput::new(lease, PluginMediaType::Image),
            CancellationToken::new(),
        )
        .await
        .expect_err("storage grant is missing");
    assert_eq!(error.code(), PluginErrorCode::PermissionDenied);
    assert_eq!(lock(&services.writes).len(), 1);
    assert!(lock(&services.kv_calls).is_empty());
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn missing_leases_map_to_lease_expired_in_1_3_and_stale_handle_in_1_0()
-> Result<(), Box<dyn Error>> {
    let host = PluginHost::new(HostConfig::new(tokio::runtime::Handle::current()))?;
    let services = Arc::new(InteractiveV1_3Host::new());
    let package_bytes = v1_3_package(interactive_v1_3_missing_lease());
    let handle = load_v1_3(&host, package_bytes, services).await?;
    let lease = handle.scope().issue_node(action_binding(ACTION_ID))?;
    let error = handle
        .invoke_node_action(
            ACTION_ID,
            NodeActionInput::new(lease, PluginMediaType::Image),
            CancellationToken::new(),
        )
        .await
        .expect_err("missing lease fails");
    assert_eq!(error.code(), PluginErrorCode::LeaseExpired);

    let host = PluginHost::new(HostConfig::new(tokio::runtime::Handle::current()))?;
    let legacy_package = package(
        NODE_ACTION_MANIFEST,
        &wat::interactive_v1_0_missing_lease()?,
        &[("en", NODE_ACTION_LOCALE_EN)],
    );
    let inspected = host.inspect(&legacy_package)?;
    let grants = PermissionGrants::approve_all(inspected.manifest().permissions());
    let handle = host
        .load(
            legacy_package,
            grants,
            Arc::new(InteractiveV1_3Host::new()),
        )
        .await?;
    let lease = handle
        .scope()
        .issue_node(action_binding("caption-image"))?;
    let error = handle
        .invoke_node_action(
            "caption-image",
            NodeActionInput::new(lease, PluginMediaType::Image),
            CancellationToken::new(),
        )
        .await
        .expect_err("missing lease fails");
    assert_eq!(error.code(), PluginErrorCode::StaleHandle);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn node_action_uses_the_node_action_timeout_not_general_timeout()
-> Result<(), Box<dyn Error>> {
    let config = HostConfig::new(tokio::runtime::Handle::current())
        .with_general_timeout(Duration::from_millis(50))
        .with_epoch_tick(Duration::from_millis(5));
    let host = PluginHost::new(config)?;
    let services = Arc::new(InteractiveV1_3Host::new());
    services.set_kv_delay(Duration::from_millis(150));
    let handle = load_v1_3(&host, v1_3_package(interactive_v1_3_minimal()), services).await?;
    let lease = handle.scope().issue_node(action_binding(ACTION_ID))?;
    handle
        .invoke_node_action(
            ACTION_ID,
            NodeActionInput::new(lease, PluginMediaType::Image),
            CancellationToken::new(),
        )
        .await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn node_action_timeout_override_limits_a_long_action() -> Result<(), Box<dyn Error>> {
    let config = HostConfig::new(tokio::runtime::Handle::current())
        .with_general_timeout(Duration::from_secs(5))
        .with_node_action_timeout(Duration::from_millis(100))
        .with_epoch_tick(Duration::from_millis(5));
    let host = PluginHost::new(config)?;
    let services = Arc::new(InteractiveV1_3Host::new());
    services.set_kv_delay(Duration::from_secs(2));
    let handle = load_v1_3(&host, v1_3_package(interactive_v1_3_minimal()), services).await?;
    let lease = handle.scope().issue_node(action_binding(ACTION_ID))?;
    let started = Instant::now();
    let error = handle
        .invoke_node_action(
            ACTION_ID,
            NodeActionInput::new(lease, PluginMediaType::Image),
            CancellationToken::new(),
        )
        .await
        .expect_err("node action times out");
    assert_eq!(error.code(), PluginErrorCode::Timeout);
    assert!(started.elapsed() < Duration::from_secs(2));
    assert_eq!(handle.state(), PluginState::Active);
    Ok(())
}
