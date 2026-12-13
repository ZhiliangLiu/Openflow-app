#![cfg(feature = "test-support")]

use std::error::Error;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use plugins::{
    CallContext, ConfigSnapshot, HostFuture, HostServices, NodeBinding, NodeInput, PermissionGrants,
    PluginHost, PluginHttpRequest, PluginHttpResponse, PluginMediaType, PluginStagedResponse,
    ProviderBinding, ProviderGenerateRequest, ProviderSubmission, ProviderTaskData,
};
use types::CancellationToken;

const PROVIDER_ID: &str = "fake-media-v12";
const IMAGE_MODEL: &str = "fake-image";

fn fixture_package(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../app/tests/fixtures/plugins")
        .join(name);
    std::fs::read(&path).expect("fixture package")
}

struct FixtureHost {
    config: Mutex<ConfigSnapshot>,
    requests: Mutex<Vec<PluginHttpRequest>>,
}

impl FixtureHost {
    fn new() -> Self {
        Self {
            config: Mutex::new(ConfigSnapshot::new("config-1", "{}")),
            requests: Mutex::new(Vec::new()),
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

impl HostServices for FixtureHost {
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

    fn clear_node_status(
        &self,
        _call: &CallContext,
        _node: &NodeBinding,
    ) -> HostFuture<'_, ()> {
        Box::pin(async { Ok(()) })
    }

    fn http_send(
        &self,
        _call: &CallContext,
        request: PluginHttpRequest,
    ) -> HostFuture<'_, PluginHttpResponse> {
        lock(&self.requests).push(request);
        Box::pin(async { Err(plugins::PluginError::new(plugins::PluginErrorCode::CapabilityUnavailable)) })
    }

    fn http_send_staged(
        &self,
        _call: &CallContext,
        _request: PluginHttpRequest,
    ) -> HostFuture<'_, PluginStagedResponse> {
        Box::pin(async { Err(plugins::PluginError::new(plugins::PluginErrorCode::CapabilityUnavailable)) })
    }

    fn stage_media(
        &self,
        _call: &CallContext,
        _media_type: PluginMediaType,
        _mime_type: String,
        _bytes: Vec<u8>,
    ) -> HostFuture<'_, plugins::StagingFile> {
        Box::pin(async { Err(plugins::PluginError::new(plugins::PluginErrorCode::CapabilityUnavailable)) })
    }
}

async fn load_fixture(
    host: &PluginHost,
    services: Arc<FixtureHost>,
    settings: &str,
) -> Result<plugins::PluginHandle, plugins::PluginError> {
    let package = fixture_package("example-media-provider-1.2.ofplugin");
    let inspected = host.inspect(&package)?;
    let grants = PermissionGrants::approve_all(inspected.manifest().permissions());
    let handle = host.load(package, grants, services).await?;
    let provider = handle.provider(PROVIDER_ID)?;
    let settings_json = settings.to_owned();
    provider
        .bind(
            ProviderBinding::new(PROVIDER_ID.to_owned(), settings_json),
            CancellationToken::new(),
        )
        .await?;
    Ok(handle)
}

fn generate(handle: &plugins::PluginHandle) -> impl std::future::Future<Output = Result<ProviderSubmission, plugins::PluginError>> {
    let provider = handle.provider(PROVIDER_ID).expect("provider");
    async move {
        provider
            .generate(
                ProviderGenerateRequest::new(
                    IMAGE_MODEL.to_owned(),
                    PluginMediaType::Image,
                    "fixture prompt",
                    "text",
                    "{}",
                ),
                CancellationToken::new(),
            )
            .await
    }
}

#[tokio::test]
async fn a_1_2_media_package_loads_binds_and_reports_deferred() -> Result<(), Box<dyn Error>> {
    let host = PluginHost::new(plugins::HostConfig::new(tokio::runtime::Handle::current()))?;
    let package = fixture_package("example-media-provider-1.2.ofplugin");
    let inspected = host.inspect(&package)?;
    assert!(inspected.abi_checked());
    assert_eq!(inspected.manifest().wit_version().to_string(), "1.2.0");
    assert!(inspected.manifest().permissions().loopback());

    let services = Arc::new(FixtureHost::new());
    let handle = load_fixture(&host, services.clone(), r#"{"deferOnce":true}"#).await?;
    match generate(&handle).await? {
        ProviderSubmission::Deferred(after) => assert_eq!(after, Some(1.0)),
        other => panic!("expected deferred submission, got {other:?}"),
    }
    match generate(&handle).await? {
        ProviderSubmission::Pending(task) => assert!(task.remote_id().is_some()),
        other => panic!("expected pending submission, got {other:?}"),
    }
    Ok(())
}

#[tokio::test]
async fn a_1_2_package_preserves_provider_domain_codes() -> Result<(), Box<dyn Error>> {
    let host = PluginHost::new(plugins::HostConfig::new(tokio::runtime::Handle::current()))?;
    let services = Arc::new(FixtureHost::new());
    let handle = load_fixture(&host, services, "{}").await?;
    let provider = handle.provider(PROVIDER_ID)?;
    let error = provider
        .generate(
            ProviderGenerateRequest::new(
                "wrong-model".to_owned(),
                PluginMediaType::Image,
                "fixture prompt",
                "text",
                "{}",
            ),
            CancellationToken::new(),
        )
        .await
        .expect_err("model mismatch fails");
    assert_eq!(error.domain_code(), Some("providers.invalid_config"));
    assert_eq!(
        error.code(),
        plugins::PluginErrorCode::Trap
    );
    Ok(())
}

#[tokio::test]
async fn resume_accepts_the_checkpointed_remote_id() -> Result<(), Box<dyn Error>> {
    let host = PluginHost::new(plugins::HostConfig::new(tokio::runtime::Handle::current()))?;
    let services = Arc::new(FixtureHost::new());
    let handle = load_fixture(&host, services, r#"{"stage":"local"}"#).await?;
    let provider = handle.provider(PROVIDER_ID)?;
    let submission = provider
        .generate(
            ProviderGenerateRequest::new(
                IMAGE_MODEL.to_owned(),
                PluginMediaType::Image,
                "fixture prompt",
                "text",
                "{}",
            ),
            CancellationToken::new(),
        )
        .await?;
    let task = match submission {
        ProviderSubmission::Pending(task) => task,
        other => panic!("expected pending submission, got {other:?}"),
    };
    let remote = task.remote_id().map(str::to_owned);
    assert!(remote.is_some());
    let poll = provider
        .resume(ProviderTaskData::new(remote, "{}"), CancellationToken::new())
        .await?;
    assert!(matches!(poll, plugins::ProviderPoll::Waiting(_)));
    Ok(())
}
