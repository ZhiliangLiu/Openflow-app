#![cfg(feature = "test-support")]

use std::error::Error;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use plugins::{
    CallContext, ConfigSnapshot, HostFuture, HostServices, MediaBinding, MediaHandle, MediaLease,
    NodeBinding, NodeInput, PermissionGrants, PluginError, PluginErrorCode, PluginHandle,
    PluginHost, PluginHttpMethod, PluginHttpRequest, PluginHttpResponse, PluginMediaType,
    PluginStagedResponse, ProviderArtifact, ProviderBinding, ProviderCancelOutcome,
    ProviderGenerateRequest, ProviderPoll, ProviderPriceRequest, ProviderReference,
    ProviderSubmission, ProviderTaskData, StagingFile,
};
use serde_json::Value;
use types::CancellationToken;

const PROVIDER_ID: &str = "fake-media-v11";
const IMAGE_MODEL: &str = "fake-image";
const VIDEO_MODEL: &str = "fake-video";
const UPLOAD_URL: &str = "http://127.0.0.1:9/upload";
const DOWNLOAD_URL: &str = "http://127.0.0.1:9/download";

fn fixture_path(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../app/tests/fixtures/plugins")
        .join(name)
}

fn fixture_package(name: &str) -> Vec<u8> {
    let path = fixture_path(name);
    std::fs::read(&path).expect("fixture package")
}

async fn load_fixture(
    host: &PluginHost,
    name: &str,
    services: Arc<FixtureHost>,
) -> Result<PluginHandle, PluginError> {
    let package = fixture_package(name);
    let inspected = host.inspect(&package)?;
    let grants = PermissionGrants::approve_all(inspected.manifest().permissions());
    host.load(package, grants, services).await
}

struct FixtureHost {
    config: Mutex<ConfigSnapshot>,
    requests: Mutex<Vec<PluginHttpRequest>>,
    staged_requests: Mutex<Vec<PluginHttpRequest>>,
    staged: Mutex<Vec<(PluginMediaType, String, Vec<u8>)>>,
    staging: StagingFile,
}

impl FixtureHost {
    fn new() -> Self {
        Self {
            config: Mutex::new(ConfigSnapshot::new("config-1", "{}")),
            requests: Mutex::new(Vec::new()),
            staged_requests: Mutex::new(Vec::new()),
            staged: Mutex::new(Vec::new()),
            staging: StagingFile::new(
                "download-staging",
                ".openflow/tasks/staging/fixture/download.png",
                "download-hash",
                10,
                PluginMediaType::Image,
                "image/png",
            ),
        }
    }

    fn requests(&self) -> MutexGuard<'_, Vec<PluginHttpRequest>> {
        lock(&self.requests)
    }

    fn staged_requests(&self) -> MutexGuard<'_, Vec<PluginHttpRequest>> {
        lock(&self.staged_requests)
    }

    fn staged_bytes(&self) -> MutexGuard<'_, Vec<(PluginMediaType, String, Vec<u8>)>> {
        lock(&self.staged)
    }
}

impl Default for FixtureHost {
    fn default() -> Self {
        Self::new()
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

    fn clear_node_status(&self, _call: &CallContext, _node: &NodeBinding) -> HostFuture<'_, ()> {
        Box::pin(async { Ok(()) })
    }

    fn http_send(
        &self,
        _call: &CallContext,
        request: PluginHttpRequest,
    ) -> HostFuture<'_, PluginHttpResponse> {
        lock(&self.requests).push(request);
        Box::pin(async {
            Ok(PluginHttpResponse::new(
                200,
                vec![("x-goog-upload-url".to_owned(), DOWNLOAD_URL.to_owned())],
                Vec::new(),
            ))
        })
    }

    fn http_send_staged(
        &self,
        _call: &CallContext,
        request: PluginHttpRequest,
    ) -> HostFuture<'_, PluginStagedResponse> {
        lock(&self.staged_requests).push(request);
        let staging = self.staging.clone();
        Box::pin(async move { Ok(PluginStagedResponse::new(200, Vec::new(), staging)) })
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

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

fn media_lease(bytes: Vec<u8>) -> MediaLease {
    MediaLease::new(
        MediaBinding::new("fixture-reference", PluginMediaType::Image),
        "image/png",
        bytes,
    )
}

fn generate_request(reference: Option<MediaHandle>) -> ProviderGenerateRequest {
    match reference {
        Some(media) => ProviderGenerateRequest::new(
            IMAGE_MODEL,
            PluginMediaType::Image,
            "offline fixture prompt",
            "standard",
            r#"{"size":"1024x1024","ratio":"1:1","n":1}"#,
        )
        .with_references(vec![ProviderReference::new(
            "reference-image",
            media,
            PluginMediaType::Image,
        )])
        .with_reference_order(vec![0]),
        None => ProviderGenerateRequest::new(
            IMAGE_MODEL,
            PluginMediaType::Image,
            "offline fixture prompt",
            "standard",
            "{}",
        ),
    }
}

fn error_of<T>(result: Result<T, PluginError>) -> PluginError {
    match result {
        Ok(_) => PluginError::new(PluginErrorCode::Trap),
        Err(error) => error,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fixture_package_is_a_1_1_media_provider() -> Result<(), Box<dyn Error>> {
    let host = PluginHost::new(plugins::HostConfig::new(tokio::runtime::Handle::current()))?;
    let package = fixture_package("example-media-provider-1.1.ofplugin");
    let inspected = host.inspect(&package)?;
    assert!(inspected.abi_checked());
    assert_eq!(
        inspected.manifest().world(),
        plugins::PluginWorld::MediaProvider
    );
    assert_eq!(inspected.manifest().wit_version().to_string(), "1.1.0");
    assert_eq!(
        inspected
            .manifest()
            .contributions()
            .media_providers()
            .iter()
            .map(|provider| provider.id())
            .collect::<Vec<_>>(),
        vec![PROVIDER_ID]
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fixture_reads_leased_references_and_stages_a_three_megabyte_png()
-> Result<(), Box<dyn Error>> {
    let host = PluginHost::new(plugins::HostConfig::new(tokio::runtime::Handle::current()))?;
    let services = Arc::new(FixtureHost::new());
    let handle = load_fixture(
        &host,
        "example-media-provider-1.1.ofplugin",
        Arc::clone(&services),
    )
    .await?;
    let provider = handle.provider(PROVIDER_ID)?;
    let catalog = provider
        .bind(
            ProviderBinding::new(PROVIDER_ID, "{}"),
            CancellationToken::new(),
        )
        .await?;
    let descriptor: Value = serde_json::from_str(catalog.descriptor_json())?;
    assert_eq!(descriptor["id"], PROVIDER_ID);
    assert_eq!(descriptor["supportsPrice"], true);
    assert_eq!(descriptor["supportsBalance"], false);
    assert_eq!(
        descriptor["auth"]["origin"],
        "https://generativelanguage.googleapis.com"
    );
    let models = descriptor["models"].as_array().expect("models");
    assert_eq!(models.len(), 2);
    assert_eq!(models[0]["id"], IMAGE_MODEL);
    assert_eq!(models[1]["id"], VIDEO_MODEL);
    let schemas: Value = serde_json::from_str(catalog.model_schemas_json())?;
    assert_eq!(schemas[IMAGE_MODEL]["mediaType"], "image");
    assert_eq!(
        schemas[IMAGE_MODEL]["inputRoles"][0]["role"],
        "reference-image"
    );
    assert_eq!(schemas[VIDEO_MODEL]["mediaType"], "video");
    assert_eq!(schemas[VIDEO_MODEL]["parameters"][0]["key"], "duration");

    let reference_bytes = b"exact reference bytes".to_vec();
    let guard = provider.lease_media(vec![media_lease(reference_bytes.clone())])?;
    let reference = guard.first().expect("reference").clone();
    let request = generate_request(Some(reference.clone()));
    let submission = provider
        .generate(request.clone(), CancellationToken::new())
        .await?;
    assert!(services.requests().is_empty());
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
    assert_eq!(
        task.extra_json(),
        format!("{{\"refs\":1,\"bytes\":{}}}", reference_bytes.len())
    );

    assert_eq!(
        provider
            .resume(task.clone(), CancellationToken::new())
            .await?,
        ProviderPoll::Waiting(Some(0.5))
    );
    let completed = provider.resume(task, CancellationToken::new()).await?;
    match completed {
        ProviderPoll::Completed(artifacts) => match artifacts.first() {
            Some(ProviderArtifact::Staged { staging }) => {
                assert_eq!(staging.token(), services.staging.token());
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
    {
        let staged = services.staged_bytes();
        let (media_type, mime_type, bytes) = staged.first().expect("staged bytes");
        assert_eq!(*media_type, PluginMediaType::Image);
        assert_eq!(mime_type, "image/png");
        assert_eq!(bytes.len(), 3 * 1024 * 1024);
        assert!(bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]));
    }
    assert!(services.staged_requests().is_empty());

    let second = provider
        .generate(generate_request(None), CancellationToken::new())
        .await?;
    let second = match second {
        ProviderSubmission::Pending(task) => task,
        ProviderSubmission::Completed(_) => {
            return Err(std::io::Error::other("expected pending submission").into());
        }
        ProviderSubmission::Deferred(_) => {
            return Err(std::io::Error::other("unexpected deferred submission").into());
        }
    };
    assert_eq!(
        provider
            .cancel(second.clone(), CancellationToken::new())
            .await?,
        ProviderCancelOutcome::Cancelled
    );
    assert_eq!(
        provider.cancel(second, CancellationToken::new()).await?,
        ProviderCancelOutcome::AlreadyFinished
    );

    assert_eq!(
        provider
            .price(
                ProviderPriceRequest::new(IMAGE_MODEL, "{}", "{}"),
                CancellationToken::new(),
            )
            .await?
            .as_deref(),
        Some(r#"{"price":"$0.01","tips":"offline fixture","totalAmount":0.01}"#)
    );
    assert_eq!(provider.balance(CancellationToken::new()).await?, None);

    drop(guard);
    assert_eq!(
        error_of(handle.scope().resolve_leased_media(&reference)).code(),
        PluginErrorCode::StaleHandle
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fixture_uploads_lease_bytes_and_downloads_a_staged_result() -> Result<(), Box<dyn Error>> {
    let host = PluginHost::new(plugins::HostConfig::new(tokio::runtime::Handle::current()))?;
    let services = Arc::new(FixtureHost::new());
    let handle = load_fixture(
        &host,
        "example-media-provider-1.1.ofplugin",
        Arc::clone(&services),
    )
    .await?;
    let provider = handle.provider(PROVIDER_ID)?;
    provider
        .bind(
            ProviderBinding::new(
                PROVIDER_ID,
                r#"{"baseUrl":"http://127.0.0.1:9","fixtureKey":"offline-key","batch":2,"watermark":true,"region":"eu"}"#,
            ),
            CancellationToken::new(),
        )
        .await?;

    let reference_bytes = b"raw upload body".to_vec();
    let guard = provider.lease_media(vec![media_lease(reference_bytes.clone())])?;
    let reference = guard.first().expect("reference").clone();
    let submission = provider
        .generate(generate_request(Some(reference)), CancellationToken::new())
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
    {
        let requests = services.requests();
        let request = requests.first().expect("upload request");
        assert_eq!(request.method(), PluginHttpMethod::Post);
        assert_eq!(request.url(), UPLOAD_URL);
        assert!(!request.uses_bound_auth());
        let media_body = request.media_body().expect("media body");
        assert_eq!(media_body.bytes().as_ref(), reference_bytes.as_slice());
        assert_eq!(media_body.mime_type(), "image/png");
        assert!(request.headers().iter().any(|(name, value)| {
            name.eq_ignore_ascii_case("x-fixture-key") && value == "offline-key"
        }));
        assert!(request.headers().iter().any(|(name, value)| {
            name.eq_ignore_ascii_case("authorization") && value == "Bearer fixture-guest-token"
        }));
    }

    assert_eq!(
        provider
            .resume(task.clone(), CancellationToken::new())
            .await?,
        ProviderPoll::Waiting(Some(0.5))
    );
    let completed = provider.resume(task, CancellationToken::new()).await?;
    match completed {
        ProviderPoll::Completed(artifacts) => match artifacts.first() {
            Some(ProviderArtifact::Staged { staging }) => {
                assert_eq!(staging, &services.staging);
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
    let requests = services.staged_requests();
    let request = requests.first().expect("download request");
    assert_eq!(request.method(), PluginHttpMethod::Get);
    assert_eq!(request.url(), DOWNLOAD_URL);
    assert!(!request.uses_bound_auth());
    assert!(request.body().is_empty());
    assert!(request.media_body().is_none());
    assert!(services.staged_bytes().is_empty());
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fixture_failures_keep_provider_domain_codes() -> Result<(), Box<dyn Error>> {
    let host = PluginHost::new(plugins::HostConfig::new(tokio::runtime::Handle::current()))?;
    let handle = load_fixture(
        &host,
        "example-media-provider-1.1.ofplugin",
        Arc::new(FixtureHost::new()),
    )
    .await?;
    let provider = handle.provider(PROVIDER_ID)?;
    provider
        .bind(
            ProviderBinding::new(PROVIDER_ID, "{}"),
            CancellationToken::new(),
        )
        .await?;
    let mismatch = provider
        .generate(
            ProviderGenerateRequest::new(
                VIDEO_MODEL,
                PluginMediaType::Image,
                "wrong model",
                "standard",
                "{}",
            ),
            CancellationToken::new(),
        )
        .await;
    let mismatch = error_of(mismatch);
    assert_eq!(mismatch.code(), PluginErrorCode::Trap);
    assert_eq!(mismatch.domain_code(), Some("providers.invalid_config"));
    let missing = provider
        .resume(
            ProviderTaskData::new(Some("missing-task".to_owned()), "{}"),
            CancellationToken::new(),
        )
        .await;
    let missing = error_of(missing);
    assert_eq!(missing.code(), PluginErrorCode::Trap);
    assert_eq!(missing.domain_code(), Some("providers.task_failed"));
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn malformed_and_unknown_staging_fixtures_expose_the_rejection_paths()
-> Result<(), Box<dyn Error>> {
    let host = PluginHost::new(plugins::HostConfig::new(tokio::runtime::Handle::current()))?;

    let malformed = load_fixture(
        &host,
        "example-media-provider-1.1-malformed.ofplugin",
        Arc::new(FixtureHost::new()),
    )
    .await?;
    let provider = malformed.provider(PROVIDER_ID)?;
    let catalog = provider
        .bind(
            ProviderBinding::new(PROVIDER_ID, "{}"),
            CancellationToken::new(),
        )
        .await?;
    let descriptor: Value = serde_json::from_str(catalog.descriptor_json())?;
    assert_eq!(descriptor["rules"][0]["type"], "mystery");
    assert_eq!(catalog.model_schemas_json(), "{}");

    let unknown = load_fixture(
        &host,
        "example-media-provider-1.1-unknown-staging.ofplugin",
        Arc::new(FixtureHost::new()),
    )
    .await?;
    let provider = unknown.provider(PROVIDER_ID)?;
    provider
        .bind(
            ProviderBinding::new(PROVIDER_ID, "{}"),
            CancellationToken::new(),
        )
        .await?;
    let submission = provider
        .generate(generate_request(None), CancellationToken::new())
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
    assert_eq!(
        provider
            .resume(task.clone(), CancellationToken::new())
            .await?,
        ProviderPoll::Waiting(Some(0.5))
    );
    let error = error_of(provider.resume(task, CancellationToken::new()).await);
    assert_eq!(error.code(), PluginErrorCode::StaleHandle);
    Ok(())
}
