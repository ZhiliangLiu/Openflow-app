use std::collections::{BTreeSet, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::StreamExt;
use futures::future::BoxFuture;
use providers::*;
use types::{TaskEvent, TaskId};
use url::Url;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

struct Sink {
    checkpoints: Mutex<Vec<MediaCheckpoint>>,
    fail_on: Option<SubmissionStage>,
}

impl Sink {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            checkpoints: Mutex::new(Vec::new()),
            fail_on: None,
        })
    }

    fn failing(stage: SubmissionStage) -> Arc<Self> {
        Arc::new(Self {
            checkpoints: Mutex::new(Vec::new()),
            fail_on: Some(stage),
        })
    }

    fn stages(&self) -> Vec<Option<SubmissionStage>> {
        self.checkpoints
            .lock()
            .unwrap()
            .iter()
            .map(|checkpoint| checkpoint.stage)
            .collect()
    }
}

impl TaskCheckpointSink for Sink {
    fn save<'a>(
        &'a self,
        _task_id: &'a TaskId,
        checkpoint: &'a MediaCheckpoint,
    ) -> BoxFuture<'a, Result<(), ProviderError>> {
        Box::pin(async move {
            if self.fail_on.is_some() && self.fail_on == checkpoint.stage {
                return Err(ProviderError::NotSubmitted);
            }
            self.checkpoints.lock().unwrap().push(checkpoint.clone());
            Ok(())
        })
    }
}

struct FakeAdapter {
    descriptor: ProviderDescriptor,
    identity: String,
    mode: GenerateMode,
    polls: Mutex<VecDeque<MediaPoll>>,
    cancel_result: MediaCancel,
    calls: Arc<Mutex<Vec<String>>>,
}

enum GenerateMode {
    Sync(Vec<GeneratedMedia>),
    Async,
}

impl FakeAdapter {
    fn new(mode: GenerateMode) -> Arc<Self> {
        let mut descriptor = ProviderDescriptor::new("fake", "Fake", "1");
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
            identity: "fake-1".to_owned(),
            mode,
            polls: Mutex::new(VecDeque::new()),
            cancel_result: MediaCancel::Confirmed,
            calls: Arc::new(Mutex::new(Vec::new())),
        })
    }

    fn with_polls(self: &Arc<Self>, polls: Vec<MediaPoll>) -> Arc<Self> {
        *self.polls.lock().unwrap() = polls.into();
        self.clone()
    }
}

impl MediaProviderPlugin for FakeAdapter {
    fn descriptor(&self) -> ProviderDescriptor {
        self.descriptor.clone()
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
        let mode = match &self.mode {
            GenerateMode::Sync(assets) => GenerateMode::Sync(assets.clone()),
            GenerateMode::Async => GenerateMode::Async,
        };
        Box::pin(async move {
            match mode {
                GenerateMode::Sync(assets) => Ok(MediaSubmission::Complete(assets)),
                GenerateMode::Async => {
                    Ok(MediaSubmission::Accepted(ProviderTaskData::new("job-1")))
                }
            }
        })
    }

    fn resume(
        &self,
        _data: ProviderTaskData,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<MediaPoll, ProviderError>> {
        self.calls.lock().unwrap().push("resume".to_owned());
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
        let result = self.cancel_result;
        Box::pin(async move { Ok(result) })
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
}

fn media_client(adapter: Arc<FakeAdapter>, sink: Arc<Sink>) -> MediaClient {
    let mut registry = ProviderRegistry::new();
    registry
        .register_plugin(MediaProviderConfig::new("fake", "fake-1"), adapter)
        .unwrap();
    MediaClient::new(registry, sink).unwrap()
}

fn image_request() -> MediaRequest {
    MediaRequest::Image(ImageRequest::new(
        MediaSelection::new("fake", "image"),
        "fixture",
    ))
}

fn video_request() -> MediaRequest {
    MediaRequest::Video(VideoRequest::new(
        MediaSelection::new("fake", "video"),
        "fixture",
    ))
}

async fn collect(
    stream: futures::stream::BoxStream<'static, TaskEvent<Vec<GeneratedMedia>>>,
) -> Vec<TaskEvent<Vec<GeneratedMedia>>> {
    stream.collect().await
}

#[tokio::test]
async fn sync_generation_saves_prepared_and_result_checkpoints() {
    let sink = Sink::new();
    let adapter = FakeAdapter::new(GenerateMode::Sync(vec![GeneratedMedia::new(
        0,
        MediaType::Image,
        MediaSource::Bytes(vec![1, 2, 3]),
        "image/png",
    )]));
    let client = media_client(adapter, sink.clone());
    let events =
        collect(client.generate(TaskId::new(), image_request(), CancellationToken::new())).await;
    assert!(matches!(events[0], TaskEvent::Started { .. }));
    assert!(matches!(
        &events[1],
        TaskEvent::Succeeded { output, .. } if output.len() == 1
    ));
    assert_eq!(
        sink.stages(),
        vec![
            Some(SubmissionStage::Prepared),
            Some(SubmissionStage::ResultsAvailable)
        ]
    );
}

#[tokio::test]
async fn prepared_checkpoint_failure_does_not_call_provider() {
    let sink = Sink::failing(SubmissionStage::Prepared);
    let adapter = FakeAdapter::new(GenerateMode::Sync(Vec::new()));
    let calls = adapter.calls.clone();
    let client = media_client(adapter, sink);
    let events =
        collect(client.generate(TaskId::new(), image_request(), CancellationToken::new())).await;
    assert!(matches!(
        &events[1],
        TaskEvent::Failed { error, .. } if error.code().as_str() == "providers.not_submitted"
    ));
    assert!(calls.lock().unwrap().is_empty());
}

#[tokio::test]
async fn accepted_checkpoint_failure_cancels_remote_task() {
    let sink = Sink::failing(SubmissionStage::Accepted);
    let adapter = FakeAdapter::new(GenerateMode::Async);
    let calls = adapter.calls.clone();
    let client = media_client(adapter, sink);
    let events =
        collect(client.generate(TaskId::new(), video_request(), CancellationToken::new())).await;
    assert!(matches!(events[1], TaskEvent::Cancelled { .. }));
    assert_eq!(
        calls.lock().unwrap().as_slice(),
        ["generate:video", "cancel"]
    );
}

#[tokio::test]
async fn async_generation_downloads_result_and_saves_acceptance() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/asset.png"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "image/png")
                .set_body_bytes(vec![9, 8, 7]),
        )
        .mount(&server)
        .await;
    let asset = GeneratedMedia::new(
        0,
        MediaType::Image,
        MediaSource::Url(Url::parse(&format!("{}/asset.png", server.uri())).unwrap()),
        "image/png",
    );
    let adapter =
        FakeAdapter::new(GenerateMode::Async).with_polls(vec![MediaPoll::Complete(vec![asset])]);
    let sink = Sink::new();
    let client = media_client(adapter, sink.clone());
    let events =
        collect(client.generate(TaskId::new(), image_request(), CancellationToken::new())).await;
    assert!(matches!(
        &events[1],
        TaskEvent::Succeeded { output, .. }
            if output[0].source == MediaSource::Bytes(vec![9, 8, 7])
    ));
    assert_eq!(
        sink.stages(),
        vec![
            Some(SubmissionStage::Prepared),
            Some(SubmissionStage::Accepted),
            Some(SubmissionStage::ResultsAvailable)
        ]
    );
}

#[tokio::test]
async fn resume_uses_saved_assets_and_skips_verified_indices() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/one.png"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![1]))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/two.png"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![2]))
        .mount(&server)
        .await;
    let adapter = FakeAdapter::new(GenerateMode::Async);
    let identity = adapter.identity.clone();
    let sink = Sink::new();
    let client = media_client(adapter, sink);
    let mut checkpoint = MediaCheckpoint::prepared("fake", identity.clone(), identity);
    checkpoint.stage = Some(SubmissionStage::ResultsAvailable);
    checkpoint.asset_count = Some(2);
    checkpoint.assets = vec![
        CheckpointAsset::new(
            0,
            Url::parse(&format!("{}/one.png", server.uri())).unwrap(),
            "image/png",
        ),
        CheckpointAsset::new(
            1,
            Url::parse(&format!("{}/two.png", server.uri())).unwrap(),
            "image/png",
        ),
    ];
    let events = collect(client.resume(
        TaskId::new(),
        checkpoint,
        BTreeSet::from([0]),
        CancellationToken::new(),
    ))
    .await;
    assert!(matches!(
        &events[1],
        TaskEvent::Succeeded { output, .. }
            if output.len() == 1 && output[0].index == 1
    ));
}

#[tokio::test]
async fn resume_rejects_changed_adapter_identity() {
    let adapter = FakeAdapter::new(GenerateMode::Async);
    let sink = Sink::new();
    let client = media_client(adapter, sink);
    let mut checkpoint = MediaCheckpoint::prepared("fake", "other", "fake-1");
    checkpoint.provider_data = Some(ProviderTaskData::new("job-1"));
    let events = collect(client.resume(
        TaskId::new(),
        checkpoint,
        BTreeSet::new(),
        CancellationToken::new(),
    ))
    .await;
    assert!(matches!(
        &events[1],
        TaskEvent::Failed { error, .. } if error.code().as_str() == "providers.invalid_config"
    ));
}

#[tokio::test]
async fn task_timeout_reports_result_unknown() {
    let sink = Sink::new();
    let mut adapter = FakeAdapter::new(GenerateMode::Async);
    let mut descriptor = adapter.descriptor.clone();
    descriptor.timeouts.task = Duration::from_millis(1);
    adapter = Arc::new(FakeAdapter {
        descriptor,
        identity: adapter.identity.clone(),
        mode: GenerateMode::Async,
        polls: Mutex::new(VecDeque::new()),
        cancel_result: MediaCancel::Confirmed,
        calls: adapter.calls.clone(),
    });
    let client = media_client(adapter, sink);
    let events =
        collect(client.generate(TaskId::new(), video_request(), CancellationToken::new())).await;
    assert!(matches!(
        events.last(),
        Some(TaskEvent::ResultUnknown { error, .. }) if error.code().as_str() == "providers.result_unknown"
    ));
}

#[tokio::test]
async fn duplicate_asset_indexes_are_rejected() {
    let sink = Sink::new();
    let adapter = FakeAdapter::new(GenerateMode::Sync(vec![
        GeneratedMedia::new(
            0,
            MediaType::Image,
            MediaSource::Bytes(vec![1]),
            "image/png",
        ),
        GeneratedMedia::new(
            0,
            MediaType::Image,
            MediaSource::Bytes(vec![2]),
            "image/png",
        ),
    ]));
    let client = media_client(adapter, sink);
    let events =
        collect(client.generate(TaskId::new(), image_request(), CancellationToken::new())).await;
    assert!(matches!(
        &events[1],
        TaskEvent::Failed { error, .. } if error.code().as_str() == "providers.bad_response"
    ));
}

#[tokio::test]
async fn checkpoint_asset_round_trips_legacy_field_names() {
    let json = serde_json::json!({
        "index": 1,
        "url": "https://example.invalid/image.png",
        "mimeType": "image/png",
        "mediaType": "image",
        "expiresAt": 123
    });
    let asset: CheckpointAsset = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(asset.index, 1);
    assert_eq!(asset.media_type, Some(MediaType::Image));
    assert_eq!(asset.expires_at, Some(123));
    let serialized = serde_json::to_value(&asset).unwrap();
    assert_eq!(serialized["mimeType"], "image/png");
    assert_eq!(serialized["mediaType"], "image");
    assert_eq!(serialized["expiresAt"], 123);
}

#[test]
fn legacy_checkpoint_without_version_or_bytes_still_parses() {
    let json = serde_json::json!({
        "providerData": { "jobId": "job-1" },
        "assets": [
            { "type": "url", "url": "https://example.invalid/a.png", "mimeType": "image/png", "mediaType": "image" },
            { "type": "url", "url": "https://example.invalid/b.png", "mimeType": "image/png", "mediaType": "image" }
        ],
        "assetCount": 2,
        "files": [{ "index": 0, "path": "assets/a.png", "hash": "abc", "mimeType": "image/png", "mediaType": "image" }]
    });
    let checkpoint: MediaCheckpoint = serde_json::from_value(json).unwrap();
    assert_eq!(checkpoint.version, 0);
    assert_eq!(
        checkpoint.effective_stage(),
        SubmissionStage::ResultsAvailable
    );
    assert_eq!(checkpoint.files[0].bytes, 0);
    assert_eq!(checkpoint.assets.len(), 2);
}

#[tokio::test]
async fn resume_with_all_verified_results_needs_no_remote_request() {
    let adapter = FakeAdapter::new(GenerateMode::Async);
    let sink = Sink::new();
    let client = media_client(adapter, sink);
    let identity = "fake-1".to_owned();
    let mut checkpoint = MediaCheckpoint::prepared("fake", identity.clone(), identity);
    checkpoint.stage = Some(SubmissionStage::ResultsAvailable);
    checkpoint.asset_count = Some(1);
    checkpoint.files = vec![CheckpointFile::new(
        0,
        "assets/image0.png",
        3,
        "sha256",
        "image/png",
        Some(MediaType::Image),
    )];
    let events = collect(client.resume(
        TaskId::new(),
        checkpoint,
        BTreeSet::from([0]),
        CancellationToken::new(),
    ))
    .await;
    assert!(matches!(
        &events[1],
        TaskEvent::Succeeded { output, .. } if output.is_empty()
    ));
}
