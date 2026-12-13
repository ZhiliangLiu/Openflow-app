use std::collections::{BTreeSet, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::StreamExt;
use futures::future::BoxFuture;
use providers::*;
use serde_json::{Map, Value};
use types::{TaskEvent, TaskId};
use url::Url;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const PROVIDER_ID: &str = "legacy-colab";

struct Sink {
    checkpoints: Mutex<Vec<MediaCheckpoint>>,
}

impl Sink {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            checkpoints: Mutex::new(Vec::new()),
        })
    }
}

impl TaskCheckpointSink for Sink {
    fn save<'a>(
        &'a self,
        _task_id: &'a TaskId,
        checkpoint: &'a MediaCheckpoint,
    ) -> BoxFuture<'a, Result<(), ProviderError>> {
        Box::pin(async move {
            self.checkpoints.lock().unwrap().push(checkpoint.clone());
            Ok(())
        })
    }
}

struct LegacyColabAdapter {
    descriptor: ProviderDescriptor,
    identity: String,
    polls: Mutex<VecDeque<MediaPoll>>,
    received: Mutex<Vec<ProviderTaskData>>,
    calls: Arc<Mutex<Vec<String>>>,
}

impl LegacyColabAdapter {
    fn new(identity: &str) -> Arc<Self> {
        let mut descriptor = ProviderDescriptor::new(PROVIDER_ID, "Legacy Colab", "1");
        descriptor.models = vec![
            ProviderModel::new("image", "Image", ProviderModelType::Image),
            ProviderModel::new("video", "Video", ProviderModelType::Video),
        ];
        descriptor.timeouts = MediaTimeouts::new(
            Duration::from_secs(1),
            Duration::from_secs(1),
            Duration::from_secs(1),
        );
        Arc::new(Self {
            descriptor,
            identity: identity.to_owned(),
            polls: Mutex::new(VecDeque::new()),
            received: Mutex::new(Vec::new()),
            calls: Arc::new(Mutex::new(Vec::new())),
        })
    }

    fn with_polls(self: &Arc<Self>, polls: Vec<MediaPoll>) -> Arc<Self> {
        *self.polls.lock().unwrap() = polls.into();
        self.clone()
    }
}

impl MediaProviderPlugin for LegacyColabAdapter {
    fn descriptor(&self) -> ProviderDescriptor {
        self.descriptor.clone()
    }

    fn parameter_schema(&self, model_id: &str) -> Option<ModelParameterSchema> {
        let model = self
            .descriptor
            .models
            .iter()
            .find(|model| model.id == model_id)?;
        let media_type = match model.model_type {
            ProviderModelType::Text => return None,
            ProviderModelType::Image => MediaType::Image,
            ProviderModelType::Video => MediaType::Video,
            ProviderModelType::Audio => MediaType::Audio,
            _ => return None,
        };
        Some(ModelParameterSchema::new(
            &self.descriptor.id,
            model_id,
            "legacy-colab",
            media_type,
        ))
    }

    fn adapter_identity(&self) -> &str {
        &self.identity
    }

    fn generate(
        &self,
        request: MediaRequest,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<MediaSubmission, ProviderError>> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("generate:{}", request.selection().model));
        Box::pin(async { Ok(MediaSubmission::Accepted(ProviderTaskData::new("job-new"))) })
    }

    fn resume(
        &self,
        data: ProviderTaskData,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<MediaPoll, ProviderError>> {
        self.calls.lock().unwrap().push("resume".to_owned());
        self.received.lock().unwrap().push(data);
        let poll = self
            .polls
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(MediaPoll::Pending(None));
        Box::pin(async move { Ok(poll) })
    }

    fn cancel(
        &self,
        _data: ProviderTaskData,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<MediaCancel, ProviderError>> {
        self.calls.lock().unwrap().push("cancel".to_owned());
        Box::pin(async { Ok(MediaCancel::Confirmed) })
    }

    fn price(
        &self,
        _request: PriceRequest,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<Option<ProviderPrice>, ProviderError>> {
        Box::pin(async { Ok(None) })
    }

    fn balance(
        &self,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<ProviderBalance, ProviderError>> {
        Box::pin(async { Err(ProviderError::unsupported("no balance")) })
    }

    fn legacy_task_data(&self, data: &Map<String, Value>) -> Option<ProviderTaskData> {
        let job_id = data.get("jobId")?.as_str()?;
        let kind = data.get("kind")?.as_str()?;
        let mut extra = Map::new();
        extra.insert("kind".to_owned(), Value::String(kind.to_owned()));
        Some(ProviderTaskData::new(job_id).with_extra(extra))
    }
}

fn load_fixture(name: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("legacy")
        .join(name);
    std::fs::read_to_string(path).unwrap()
}

fn media_client(adapter: Arc<LegacyColabAdapter>) -> MediaClient {
    let mut registry = ProviderRegistry::new();
    registry
        .register_plugin(
            MediaProviderConfig::new(PROVIDER_ID, "rev-current"),
            adapter,
        )
        .unwrap();
    MediaClient::new(registry, Sink::new())
        .unwrap()
        .with_loopback_downloads_for_tests()
}

async fn collect(
    stream: futures::stream::BoxStream<'static, TaskEvent<Vec<GeneratedMedia>>>,
) -> Vec<TaskEvent<Vec<GeneratedMedia>>> {
    stream.collect().await
}

#[test]
fn legacy_task_asset_round_trips_camel_case_fields() {
    let raw = load_fixture("task_asset_legacy_fields.json");
    let asset: CheckpointAsset = serde_json::from_str(&raw).unwrap();
    assert_eq!(asset.index, 0);
    assert_eq!(
        asset.url.as_str(),
        "https://example.invalid/legacy-asset.png"
    );
    assert_eq!(asset.mime_type, "image/png");
    assert_eq!(asset.media_type, Some(MediaType::Image));
    assert_eq!(asset.expires_at, Some(1_735_689_600_000));
    assert_eq!(
        asset.extra.get("type"),
        Some(&Value::String("url".to_owned()))
    );
    let serialized = serde_json::to_value(&asset).unwrap();
    assert_eq!(serialized["mimeType"], "image/png");
    assert_eq!(serialized["mediaType"], "image");
    assert_eq!(serialized["expiresAt"], 1_735_689_600_000_i64);
    assert_eq!(serialized["type"], "url");
}

#[tokio::test]
async fn legacy_v0_checkpoint_with_complete_artifacts_finishes_without_remote_calls() {
    let raw = load_fixture("checkpoint_v0_complete_artifacts.json");
    let checkpoint: MediaCheckpoint = serde_json::from_str(&raw).unwrap();
    assert_eq!(checkpoint.version, 0);
    assert!(checkpoint.adapter_identity.is_empty());
    assert!(checkpoint.connection_revision.is_empty());
    assert_eq!(
        checkpoint.effective_stage(),
        SubmissionStage::ResultsAvailable
    );
    assert_eq!(checkpoint.files.len(), 2);
    assert_eq!(checkpoint.files[0].bytes, 0);
    let adapter = LegacyColabAdapter::new("colab-v1");
    let calls = adapter.calls.clone();
    let client = media_client(adapter);
    let events = collect(client.resume(
        TaskId::new(),
        checkpoint,
        BTreeSet::from([0, 1]),
        CancellationToken::new(),
    ))
    .await;
    assert!(matches!(
        events.last(),
        Some(TaskEvent::Succeeded { output, .. }) if output.is_empty()
    ));
    assert!(calls.lock().unwrap().is_empty());
}

#[tokio::test]
async fn legacy_v0_checkpoint_with_partial_artifacts_downloads_only_missing_index() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/one.png"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "image/png")
                .set_body_bytes(vec![1]),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/two.png"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "image/png")
                .set_body_bytes(vec![2, 3]),
        )
        .mount(&server)
        .await;
    let raw = load_fixture("checkpoint_v0_partial_artifacts.json")
        .replace("https://example.invalid", &server.uri());
    let checkpoint: MediaCheckpoint = serde_json::from_str(&raw).unwrap();
    assert_eq!(checkpoint.version, 0);
    assert!(checkpoint.adapter_identity.is_empty());
    assert!(checkpoint.connection_revision.is_empty());
    let adapter = LegacyColabAdapter::new("colab-v1");
    let calls = adapter.calls.clone();
    let client = media_client(adapter);
    let events = collect(client.resume(
        TaskId::new(),
        checkpoint,
        BTreeSet::from([0]),
        CancellationToken::new(),
    ))
    .await;
    assert!(matches!(
        events.last(),
        Some(TaskEvent::Succeeded { output, .. })
            if output.len() == 1 && output[0].index == 1
    ));
    assert!(calls.lock().unwrap().is_empty());
    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].url.path(), "/two.png");
}

#[tokio::test]
async fn legacy_colab_provider_data_resumes_with_mapped_job_id_and_kind() {
    let raw = load_fixture("checkpoint_v0_colab_provider_data.json");
    let checkpoint: MediaCheckpoint = serde_json::from_str(&raw).unwrap();
    assert_eq!(checkpoint.version, 0);
    assert!(checkpoint.adapter_identity.is_empty());
    assert!(checkpoint.connection_revision.is_empty());
    let adapter = LegacyColabAdapter::new("colab-v1").with_polls(vec![MediaPoll::Complete(vec![
        GeneratedMedia::new(
            0,
            MediaType::Video,
            MediaSource::Bytes(vec![0, 0, 0, 0x18, b'f', b't', b'y', b'p']),
            "video/mp4",
        ),
    ])]);
    let calls = adapter.calls.clone();
    let client = media_client(adapter.clone());
    let events = collect(client.resume(
        TaskId::new(),
        checkpoint,
        BTreeSet::new(),
        CancellationToken::new(),
    ))
    .await;
    assert!(matches!(
        events.last(),
        Some(TaskEvent::Succeeded { output, .. }) if output.len() == 1
    ));
    assert_eq!(
        calls
            .lock()
            .unwrap()
            .iter()
            .filter(|call| call.starts_with("generate"))
            .count(),
        0
    );
    let received = adapter.received.lock().unwrap();
    let task_data = received.first().unwrap();
    assert_eq!(task_data.remote_id.as_deref(), Some("colab-job-42"));
    assert_eq!(
        task_data.extra.get("kind"),
        Some(&Value::String("video".to_owned()))
    );
}

#[tokio::test]
async fn legacy_checkpoint_with_expired_url_and_changed_identity_refreshes_via_resume() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/expired.png"))
        .respond_with(ResponseTemplate::new(410))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/fresh.png"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "image/png")
                .set_body_bytes(vec![7, 8, 9]),
        )
        .mount(&server)
        .await;
    let raw = load_fixture("checkpoint_v0_expired_url.json")
        .replace("https://example.invalid", &server.uri());
    let checkpoint: MediaCheckpoint = serde_json::from_str(&raw).unwrap();
    let refreshed_asset = GeneratedMedia::new(
        0,
        MediaType::Image,
        MediaSource::Url(Url::parse(&format!("{}/fresh.png", server.uri())).unwrap()),
        "image/png",
    );
    let adapter = LegacyColabAdapter::new("colab-v2")
        .with_polls(vec![MediaPoll::Complete(vec![refreshed_asset])]);
    let calls = adapter.calls.clone();
    let client = media_client(adapter.clone());
    let events = collect(client.resume(
        TaskId::new(),
        checkpoint,
        BTreeSet::new(),
        CancellationToken::new(),
    ))
    .await;
    assert!(matches!(
        events.last(),
        Some(TaskEvent::Succeeded { output, .. }) if output.len() == 1
    ));
    assert_eq!(
        calls
            .lock()
            .unwrap()
            .iter()
            .filter(|call| call.starts_with("generate"))
            .count(),
        0
    );
    let received = adapter.received.lock().unwrap();
    assert_eq!(
        received.first().unwrap().remote_id.as_deref(),
        Some("colab-expired-03")
    );
}

#[tokio::test]
async fn legacy_checkpoint_without_remote_id_reports_result_unknown() {
    let raw = load_fixture("checkpoint_v0_missing_remote_id.json");
    let checkpoint: MediaCheckpoint = serde_json::from_str(&raw).unwrap();
    let adapter = LegacyColabAdapter::new("colab-v1");
    let calls = adapter.calls.clone();
    let client = media_client(adapter);
    let events = collect(client.resume(
        TaskId::new(),
        checkpoint,
        BTreeSet::new(),
        CancellationToken::new(),
    ))
    .await;
    assert!(matches!(
        events.last(),
        Some(TaskEvent::ResultUnknown { error, .. })
            if error.code().as_str() == "providers.result_unknown"
    ));
    assert!(calls.lock().unwrap().is_empty());
}

#[test]
fn provider_registry_rejects_duplicate_source_for_same_provider_id() {
    let mut registry = ProviderRegistry::new();
    let first = LegacyColabAdapter::new("source-one");
    let second = LegacyColabAdapter::new("source-two");
    assert!(
        registry
            .register_plugin(MediaProviderConfig::new(PROVIDER_ID, "rev-1"), first)
            .is_ok()
    );
    let error = registry
        .register_plugin(MediaProviderConfig::new(PROVIDER_ID, "rev-2"), second)
        .err()
        .unwrap();
    assert!(matches!(error, ProviderError::InvalidConfig { .. }));
    assert_eq!(registry.list_providers().len(), 1);
}
