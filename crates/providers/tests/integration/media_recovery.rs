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

    fn latest(&self) -> Option<MediaCheckpoint> {
        self.checkpoints.lock().unwrap().last().cloned()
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
            let mut checkpoints = self.checkpoints.lock().unwrap();
            let mut stored = checkpoint.clone();
            if stored.files.is_empty()
                && let Some(previous) = checkpoints.last()
            {
                stored.files = previous.files.clone();
            }
            checkpoints.push(stored);
            Ok(())
        })
    }
}

struct FakeAdapter {
    descriptor: ProviderDescriptor,
    identity: String,
    mode: GenerateMode,
    polls: Mutex<VecDeque<Result<MediaPoll, ProviderError>>>,
    resume_delays: Mutex<VecDeque<Duration>>,
    received: Mutex<Vec<ProviderTaskData>>,
    legacy: Mutex<Option<ProviderTaskData>>,
    cancel_behavior: Mutex<CancelBehavior>,
    cancel_observations: Mutex<Vec<CancelObservation>>,
    resume_cancels_local: Mutex<bool>,
    calls: Arc<Mutex<Vec<String>>>,
}

enum GenerateMode {
    Sync(Vec<GeneratedMedia>),
    Async,
}

enum CancelBehavior {
    Result(Result<MediaCancel, ProviderError>),
    Pending,
}

struct CancelObservation {
    task_id: Option<TaskId>,
    token_cancelled: bool,
    remote_id: Option<String>,
}

impl FakeAdapter {
    fn new(mode: GenerateMode) -> Arc<Self> {
        Self::new_with_timeouts(
            mode,
            MediaTimeouts::new(
                Duration::from_secs(1),
                Duration::from_secs(1),
                Duration::from_secs(1),
            ),
        )
    }

    fn new_with_timeouts(mode: GenerateMode, timeouts: MediaTimeouts) -> Arc<Self> {
        let mut descriptor = ProviderDescriptor::new("fake", "Fake", "1");
        descriptor.models = vec![
            ProviderModel::new("image", "Image", ProviderModelType::Image),
            ProviderModel::new("video", "Video", ProviderModelType::Video),
        ];
        descriptor.timeouts = timeouts;
        Arc::new(Self {
            descriptor,
            identity: "fake-1".to_owned(),
            mode,
            polls: Mutex::new(VecDeque::new()),
            resume_delays: Mutex::new(VecDeque::new()),
            received: Mutex::new(Vec::new()),
            legacy: Mutex::new(None),
            cancel_behavior: Mutex::new(CancelBehavior::Result(Ok(MediaCancel::Confirmed))),
            cancel_observations: Mutex::new(Vec::new()),
            resume_cancels_local: Mutex::new(false),
            calls: Arc::new(Mutex::new(Vec::new())),
        })
    }

    fn with_polls(self: &Arc<Self>, polls: Vec<MediaPoll>) -> Arc<Self> {
        self.with_poll_results(polls.into_iter().map(Ok).collect())
    }

    fn with_poll_results(
        self: &Arc<Self>,
        polls: Vec<Result<MediaPoll, ProviderError>>,
    ) -> Arc<Self> {
        *self.polls.lock().unwrap() = polls.into();
        self.clone()
    }

    fn with_resume_delays(self: &Arc<Self>, delays: Vec<Duration>) -> Arc<Self> {
        *self.resume_delays.lock().unwrap() = delays.into();
        self.clone()
    }

    fn with_legacy(self: &Arc<Self>, data: ProviderTaskData) -> Arc<Self> {
        *self.legacy.lock().unwrap() = Some(data);
        self.clone()
    }

    fn with_cancel_outcome(self: &Arc<Self>, outcome: Result<MediaCancel, ProviderError>) -> Arc<Self> {
        *self.cancel_behavior.lock().unwrap() = CancelBehavior::Result(outcome);
        self.clone()
    }

    fn with_pending_cancel(self: &Arc<Self>) -> Arc<Self> {
        *self.cancel_behavior.lock().unwrap() = CancelBehavior::Pending;
        self.clone()
    }

    fn with_resume_cancelling_local(self: &Arc<Self>) -> Arc<Self> {
        *self.resume_cancels_local.lock().unwrap() = true;
        self.clone()
    }

    fn cancel_calls(&self) -> usize {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|call| call.as_str() == "cancel")
            .count()
    }

    fn resume_calls(&self) -> usize {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|call| call.as_str() == "resume")
            .count()
    }

    fn cancel_observations(&self) -> Vec<CancelObservation> {
        self.cancel_observations
            .lock()
            .unwrap()
            .iter()
            .map(|observation| CancelObservation {
                task_id: observation.task_id.clone(),
                token_cancelled: observation.token_cancelled,
                remote_id: observation.remote_id.clone(),
            })
            .collect()
    }
}

impl MediaProviderPlugin for FakeAdapter {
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
            "fake",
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
        data: ProviderTaskData,
        context: PluginContext,
    ) -> BoxFuture<'_, Result<MediaPoll, ProviderError>> {
        self.calls.lock().unwrap().push("resume".to_owned());
        self.received.lock().unwrap().push(data);
        let poll = self
            .polls
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(Ok(MediaPoll::Pending(None)));
        let delay = self.resume_delays.lock().unwrap().pop_front();
        let cancels_local = *self.resume_cancels_local.lock().unwrap();
        Box::pin(async move {
            if let Some(delay) = delay {
                tokio::time::sleep(delay).await;
            }
            if cancels_local && matches!(&poll, Err(ProviderError::Cancelled)) {
                context.cancel.cancel();
            }
            poll
        })
    }

    fn cancel(
        &self,
        data: ProviderTaskData,
        context: PluginContext,
    ) -> BoxFuture<'_, Result<MediaCancel, ProviderError>> {
        self.calls.lock().unwrap().push("cancel".to_owned());
        self.cancel_observations.lock().unwrap().push(CancelObservation {
            task_id: context.task_id.clone(),
            token_cancelled: context.cancel.is_cancelled(),
            remote_id: data.remote_id.clone(),
        });
        let behavior = match &*self.cancel_behavior.lock().unwrap() {
            CancelBehavior::Result(result) => CancelBehavior::Result(result.clone()),
            CancelBehavior::Pending => CancelBehavior::Pending,
        };
        Box::pin(async move {
            match behavior {
                CancelBehavior::Result(result) => result,
                CancelBehavior::Pending => {
                    std::future::pending::<Result<MediaCancel, ProviderError>>().await
                }
            }
        })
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

    fn legacy_task_data(
        &self,
        _data: &serde_json::Map<String, serde_json::Value>,
    ) -> Option<ProviderTaskData> {
        self.legacy.lock().unwrap().clone()
    }
}

fn media_client_with_revision(
    adapter: Arc<FakeAdapter>,
    sink: Arc<Sink>,
    revision: &str,
) -> MediaClient {
    let mut registry = ProviderRegistry::new();
    registry
        .register_plugin(MediaProviderConfig::new("fake", revision), adapter)
        .unwrap();
    MediaClient::new(registry, sink)
        .unwrap()
        .with_loopback_downloads_for_tests()
}

fn media_client(adapter: Arc<FakeAdapter>, sink: Arc<Sink>) -> MediaClient {
    media_client_with_revision(adapter, sink, "fake-1")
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

fn progress_stages(events: &[TaskEvent<Vec<GeneratedMedia>>]) -> Vec<String> {
    events
        .iter()
        .filter_map(|event| match event {
            TaskEvent::Progress(progress) => {
                progress.stage().map(|stage| stage.as_str().to_owned())
            }
            _ => None,
        })
        .collect()
}

fn byte_asset(index: usize, media_type: MediaType, bytes: &[u8], mime: &str) -> GeneratedMedia {
    GeneratedMedia::new(index, media_type, MediaSource::Bytes(bytes.to_vec()), mime)
}

#[tokio::test]
async fn sync_generation_saves_prepared_and_result_checkpoints() {
    let sink = Sink::new();
    let adapter = FakeAdapter::new(GenerateMode::Sync(vec![byte_asset(
        0,
        MediaType::Image,
        &[1, 2, 3],
        "image/png",
    )]));
    let client = media_client(adapter, sink.clone());
    let events =
        collect(client.generate(TaskId::new(), image_request(), CancellationToken::new())).await;
    assert!(matches!(events[0], TaskEvent::Started { .. }));
    assert!(matches!(
        events.last(),
        Some(TaskEvent::Succeeded { output, .. }) if output.len() == 1
    ));
    assert_eq!(
        sink.stages(),
        vec![
            Some(SubmissionStage::Prepared),
            Some(SubmissionStage::ResultsAvailable)
        ]
    );
    assert_eq!(progress_stages(&events), [PROGRESS_SUBMITTING]);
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
        events.last(),
        Some(TaskEvent::Failed { error, .. }) if error.code().as_str() == "providers.not_submitted"
    ));
    assert!(calls.lock().unwrap().is_empty());
}

#[tokio::test]
async fn accepted_checkpoint_failure_keeps_polling_without_cancelling_remote_task() {
    let sink = Sink::failing(SubmissionStage::Accepted);
    let adapter =
        FakeAdapter::new(GenerateMode::Async).with_polls(vec![MediaPoll::Complete(vec![
            byte_asset(0, MediaType::Video, &[1], "video/mp4"),
        ])]);
    let calls = adapter.calls.clone();
    let client = media_client(adapter, sink);
    let events =
        collect(client.generate(TaskId::new(), video_request(), CancellationToken::new())).await;
    assert!(matches!(
        events.last(),
        Some(TaskEvent::Succeeded { output, .. }) if output.len() == 1
    ));
    assert!(
        progress_stages(&events)
            .iter()
            .any(|stage| stage == PROGRESS_CHECKPOINT_UNSAVED)
    );
    assert_eq!(
        calls
            .lock()
            .unwrap()
            .iter()
            .filter(|call| *call == "cancel")
            .count(),
        0
    );
    assert_eq!(
        calls
            .lock()
            .unwrap()
            .iter()
            .filter(|call| *call == "resume")
            .count(),
        1
    );
}

#[tokio::test]
async fn sync_result_checkpoint_failure_reports_result_unknown_without_downloading() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/asset.png"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![1]))
        .mount(&server)
        .await;
    let asset = GeneratedMedia::new(
        0,
        MediaType::Image,
        MediaSource::Url(Url::parse(&format!("{}/asset.png", server.uri())).unwrap()),
        "image/png",
    );
    let sink = Sink::failing(SubmissionStage::ResultsAvailable);
    let adapter = FakeAdapter::new(GenerateMode::Sync(vec![asset]));
    let client = media_client(adapter, sink);
    let events =
        collect(client.generate(TaskId::new(), image_request(), CancellationToken::new())).await;
    assert!(matches!(
        events.last(),
        Some(TaskEvent::ResultUnknown { error, .. }) if error.code().as_str() == "providers.result_unknown"
    ));
    let requests = server.received_requests().await.unwrap();
    assert!(requests.is_empty());
}

#[tokio::test]
async fn async_result_checkpoint_failure_reports_result_unknown_without_downloading() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/asset.png"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![1]))
        .mount(&server)
        .await;
    let asset = GeneratedMedia::new(
        0,
        MediaType::Image,
        MediaSource::Url(Url::parse(&format!("{}/asset.png", server.uri())).unwrap()),
        "image/png",
    );
    let sink = Sink::failing(SubmissionStage::ResultsAvailable);
    let adapter =
        FakeAdapter::new(GenerateMode::Async).with_polls(vec![MediaPoll::Complete(vec![asset])]);
    let client = media_client(adapter, sink);
    let events =
        collect(client.generate(TaskId::new(), image_request(), CancellationToken::new())).await;
    assert!(matches!(
        events.last(),
        Some(TaskEvent::ResultUnknown { error, .. }) if error.code().as_str() == "providers.result_unknown"
    ));
    let requests = server.received_requests().await.unwrap();
    assert!(requests.is_empty());
}

#[tokio::test]
async fn resume_uses_saved_assets_and_skips_verified_indices() {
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
                .set_body_bytes(vec![2]),
        )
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
        events.last(),
        Some(TaskEvent::Succeeded { output, .. })
            if output.len() == 1 && output[0].index == 1
    ));
}

#[tokio::test]
async fn resume_continues_after_adapter_identity_change_without_resubmitting() {
    let adapter =
        FakeAdapter::new(GenerateMode::Async).with_polls(vec![MediaPoll::Complete(vec![
            byte_asset(0, MediaType::Image, &[1], "image/png"),
        ])]);
    let calls = adapter.calls.clone();
    let client = media_client(adapter, Sink::new());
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
}

#[tokio::test]
async fn resume_skips_identity_comparison_when_checkpoint_identity_is_empty() {
    let adapter =
        FakeAdapter::new(GenerateMode::Async).with_polls(vec![MediaPoll::Complete(vec![
            byte_asset(0, MediaType::Image, &[1], "image/png"),
        ])]);
    let calls = adapter.calls.clone();
    let client = media_client(adapter, Sink::new());
    let mut checkpoint = MediaCheckpoint::prepared("fake", "", "fake-1");
    checkpoint.provider_data = Some(ProviderTaskData::new("job-1"));
    let events = collect(client.resume(
        TaskId::new(),
        checkpoint,
        BTreeSet::new(),
        CancellationToken::new(),
    ))
    .await;
    assert!(matches!(events.last(), Some(TaskEvent::Succeeded { .. })));
    assert_eq!(
        calls
            .lock()
            .unwrap()
            .iter()
            .filter(|call| call.starts_with("generate"))
            .count(),
        0
    );
}

#[tokio::test]
async fn resume_continues_after_connection_revision_change() {
    let adapter =
        FakeAdapter::new(GenerateMode::Async).with_polls(vec![MediaPoll::Complete(vec![
            byte_asset(0, MediaType::Image, &[1], "image/png"),
        ])]);
    let calls = adapter.calls.clone();
    let client = media_client_with_revision(adapter, Sink::new(), "revision-2");
    let mut checkpoint = MediaCheckpoint::prepared("fake", "fake-1", "revision-1");
    checkpoint.provider_data = Some(ProviderTaskData::new("job-1"));
    let events = collect(client.resume(
        TaskId::new(),
        checkpoint,
        BTreeSet::new(),
        CancellationToken::new(),
    ))
    .await;
    assert!(matches!(events.last(), Some(TaskEvent::Succeeded { .. })));
    assert_eq!(
        calls
            .lock()
            .unwrap()
            .iter()
            .filter(|call| call.starts_with("generate"))
            .count(),
        0
    );
}

#[tokio::test]
async fn resume_of_prepared_checkpoint_without_remote_id_reports_result_unknown() {
    let adapter = FakeAdapter::new(GenerateMode::Async);
    let calls = adapter.calls.clone();
    let client = media_client(adapter, Sink::new());
    let checkpoint = MediaCheckpoint::prepared("fake", "fake-1", "fake-1");
    let events = collect(client.resume(
        TaskId::new(),
        checkpoint,
        BTreeSet::new(),
        CancellationToken::new(),
    ))
    .await;
    assert!(matches!(
        events.last(),
        Some(TaskEvent::ResultUnknown { error, .. }) if error.code().as_str() == "providers.result_unknown"
    ));
    assert!(calls.lock().unwrap().is_empty());
}

#[tokio::test]
async fn resume_of_unregistered_provider_is_unsupported() {
    let adapter = FakeAdapter::new(GenerateMode::Async);
    let client = media_client(adapter, Sink::new());
    let checkpoint = MediaCheckpoint::prepared("other", "fake-1", "fake-1");
    let events = collect(client.resume(
        TaskId::new(),
        checkpoint,
        BTreeSet::new(),
        CancellationToken::new(),
    ))
    .await;
    assert!(matches!(
        events.last(),
        Some(TaskEvent::Failed { error, .. }) if error.code().as_str() == "providers.unsupported"
    ));
}

#[tokio::test]
async fn mixed_url_and_byte_results_only_persist_the_asset_count() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/first.png"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "image/png")
                .set_body_bytes(vec![1]),
        )
        .mount(&server)
        .await;
    let assets = vec![
        GeneratedMedia::new(
            0,
            MediaType::Image,
            MediaSource::Url(Url::parse(&format!("{}/first.png", server.uri())).unwrap()),
            "image/png",
        ),
        byte_asset(1, MediaType::Image, &[2], "image/png"),
    ];
    let sink = Sink::new();
    let adapter = FakeAdapter::new(GenerateMode::Sync(assets));
    let client = media_client(adapter, sink.clone());
    let events =
        collect(client.generate(TaskId::new(), image_request(), CancellationToken::new())).await;
    assert!(matches!(
        events.last(),
        Some(TaskEvent::Succeeded { output, .. }) if output.len() == 2
    ));
    let checkpoint = sink.latest().unwrap();
    assert_eq!(checkpoint.asset_count, Some(2));
    assert!(checkpoint.assets.is_empty());
}

#[tokio::test]
async fn resume_delivers_recorded_files_without_calling_the_guest() {
    let sink = Sink::new();
    let adapter =
        FakeAdapter::new(GenerateMode::Async).with_polls(vec![MediaPoll::Complete(vec![
            byte_asset(0, MediaType::Image, &[1], "image/png"),
        ])]);
    let calls = adapter.calls.clone();
    let client = media_client(adapter, sink.clone());
    let mut checkpoint = MediaCheckpoint::prepared("fake", "fake-1", "fake-1");
    checkpoint.stage = Some(SubmissionStage::Accepted);
    checkpoint.provider_data = Some(ProviderTaskData::new("job-1"));
    checkpoint.files = vec![CheckpointFile::new(
        0,
        ".openflow/tasks/staging/run-a/0.png",
        3,
        "hash-a",
        "image/png",
        Some(MediaType::Image),
    )];
    let events = collect(client.resume(
        TaskId::new(),
        checkpoint,
        BTreeSet::new(),
        CancellationToken::new(),
    ))
    .await;
    assert!(matches!(
        events.last(),
        Some(TaskEvent::Succeeded { output, .. })
            if output[0].source
                == MediaSource::Staged {
                    path: ".openflow/tasks/staging/run-a/0.png".to_owned(),
                    hash: "hash-a".to_owned(),
                    size: 3,
                }
    ));
    assert!(calls.lock().unwrap().is_empty());
    assert!(sink.latest().is_none());
}

#[tokio::test]
async fn legacy_provider_data_is_mapped_by_the_adapter() {
    let adapter = FakeAdapter::new(GenerateMode::Async)
        .with_legacy(ProviderTaskData::new("legacy-job"))
        .with_polls(vec![MediaPoll::Complete(vec![byte_asset(
            0,
            MediaType::Image,
            &[1],
            "image/png",
        )])]);
    let client = media_client(adapter.clone(), Sink::new());
    let mut checkpoint = MediaCheckpoint::prepared("fake", "", "");
    checkpoint.version = 0;
    checkpoint.stage = None;
    checkpoint.extra.insert(
        "providerData".to_owned(),
        serde_json::json!({ "jobId": "legacy-job" }),
    );
    let events = collect(client.resume(
        TaskId::new(),
        checkpoint,
        BTreeSet::new(),
        CancellationToken::new(),
    ))
    .await;
    assert!(matches!(events.last(), Some(TaskEvent::Succeeded { .. })));
    assert_eq!(
        adapter
            .received
            .lock()
            .unwrap()
            .first()
            .unwrap()
            .remote_id
            .as_deref(),
        Some("legacy-job")
    );
}

#[tokio::test(start_paused = true)]
async fn pending_polls_continue_past_the_task_timeout() {
    let sink = Sink::new();
    let adapter = FakeAdapter::new_with_timeouts(
        GenerateMode::Async,
        MediaTimeouts::new(
            Duration::from_secs(2),
            Duration::from_millis(1),
            Duration::from_secs(2),
        ),
    )
    .with_polls(vec![
        MediaPoll::Pending(Some(0.1)),
        MediaPoll::Pending(Some(0.2)),
        MediaPoll::Pending(Some(0.3)),
        MediaPoll::Complete(vec![byte_asset(
            0,
            MediaType::Video,
            &[1],
            "video/mp4",
        )]),
    ]);
    let calls = adapter.calls.clone();
    let client = media_client(adapter, sink);
    let events =
        collect(client.generate(TaskId::new(), video_request(), CancellationToken::new())).await;
    assert!(matches!(
        events.last(),
        Some(TaskEvent::Succeeded { output, .. }) if output.len() == 1
    ));
    assert_eq!(
        calls
            .lock()
            .unwrap()
            .iter()
            .filter(|call| *call == "resume")
            .count(),
        4
    );
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, TaskEvent::ResultUnknown { .. }))
    );
}

#[tokio::test(start_paused = true)]
async fn poll_request_timeouts_are_retried_until_the_job_completes() {
    let adapter = FakeAdapter::new_with_timeouts(
        GenerateMode::Async,
        MediaTimeouts::new(
            Duration::from_secs(1),
            Duration::from_secs(1),
            Duration::from_secs(1),
        ),
    )
    .with_poll_results(vec![
        Ok(MediaPoll::Complete(vec![byte_asset(
            0,
            MediaType::Video,
            &[1],
            "video/mp4",
        )])),
        Ok(MediaPoll::Complete(vec![byte_asset(
            0,
            MediaType::Video,
            &[1],
            "video/mp4",
        )])),
    ])
    .with_resume_delays(vec![Duration::from_secs(2), Duration::ZERO]);
    let calls = adapter.calls.clone();
    let client = media_client(adapter, Sink::new());
    let events =
        collect(client.generate(TaskId::new(), video_request(), CancellationToken::new())).await;
    assert!(matches!(
        events.last(),
        Some(TaskEvent::Succeeded { output, .. }) if output.len() == 1
    ));
    assert_eq!(
        calls
            .lock()
            .unwrap()
            .iter()
            .filter(|call| *call == "resume")
            .count(),
        2
    );
    assert!(
        progress_stages(&events)
            .iter()
            .any(|stage| stage == PROGRESS_RECONNECTING)
    );
}

#[tokio::test(start_paused = true)]
async fn retryable_poll_errors_are_retried_until_the_job_completes() {
    let adapter = FakeAdapter::new(GenerateMode::Async).with_poll_results(vec![
        Err(ProviderError::Server { status: 503 }),
        Err(ProviderError::Server { status: 503 }),
        Err(ProviderError::Server { status: 503 }),
        Ok(MediaPoll::Pending(Some(0.5))),
        Ok(MediaPoll::Complete(vec![byte_asset(
            0,
            MediaType::Video,
            &[1],
            "video/mp4",
        )])),
    ]);
    let calls = adapter.calls.clone();
    let client = media_client(adapter, Sink::new());
    let events =
        collect(client.generate(TaskId::new(), video_request(), CancellationToken::new())).await;
    assert!(matches!(
        events.last(),
        Some(TaskEvent::Succeeded { output, .. }) if output.len() == 1
    ));
    assert_eq!(
        calls
            .lock()
            .unwrap()
            .iter()
            .filter(|call| *call == "resume")
            .count(),
        5
    );
    let stages = progress_stages(&events);
    assert!(stages.iter().any(|stage| stage == PROGRESS_RECONNECTING));
    let reconnecting = stages
        .iter()
        .rposition(|stage| stage == PROGRESS_RECONNECTING)
        .unwrap();
    let polling = stages
        .iter()
        .rposition(|stage| stage == "providers.polling")
        .unwrap();
    assert!(reconnecting < polling);
}

#[tokio::test(start_paused = true)]
async fn non_retryable_poll_errors_are_retried_until_the_job_completes() {
    let adapter = FakeAdapter::new(GenerateMode::Async).with_poll_results(vec![
        Err(ProviderError::Unauthorized { status: 401 }),
        Err(ProviderError::ResultUnknown {
            remote_id: Some("job-1".to_owned()),
        }),
        Ok(MediaPoll::Complete(vec![byte_asset(
            0,
            MediaType::Video,
            &[1],
            "video/mp4",
        )])),
    ]);
    let calls = adapter.calls.clone();
    let client = media_client(adapter, Sink::new());
    let events =
        collect(client.generate(TaskId::new(), video_request(), CancellationToken::new())).await;
    assert!(matches!(
        events.last(),
        Some(TaskEvent::Succeeded { output, .. }) if output.len() == 1
    ));
    assert_eq!(
        calls
            .lock()
            .unwrap()
            .iter()
            .filter(|call| *call == "resume")
            .count(),
        3
    );
}

#[tokio::test]
async fn task_failed_poll_errors_end_the_task() {
    let adapter = FakeAdapter::new(GenerateMode::Async).with_poll_results(vec![
        Err(ProviderError::task_failed("remote failure")),
        Ok(MediaPoll::Complete(vec![byte_asset(
            0,
            MediaType::Video,
            &[1],
            "video/mp4",
        )])),
    ]);
    let calls = adapter.calls.clone();
    let client = media_client(adapter, Sink::new());
    let events =
        collect(client.generate(TaskId::new(), video_request(), CancellationToken::new())).await;
    assert!(matches!(
        events.last(),
        Some(TaskEvent::Failed { error, .. }) if error.code().as_str() == "providers.task_failed"
    ));
    assert_eq!(
        calls
            .lock()
            .unwrap()
            .iter()
            .filter(|call| *call == "resume")
            .count(),
        1
    );
}

fn progress_stage_matches(event: &TaskEvent<Vec<GeneratedMedia>>, stage: &str) -> bool {
    matches!(
        event,
        TaskEvent::Progress(progress)
            if progress.stage().is_some_and(|candidate| candidate.as_str() == stage)
    )
}

fn result_unknown_remote_id(event: &TaskEvent<Vec<GeneratedMedia>>) -> Option<String> {
    let TaskEvent::ResultUnknown { error, .. } = event else {
        return None;
    };
    if error.code().as_str() != "providers.result_unknown" {
        return None;
    }
    match error.params().get("remote_id") {
        Some(types::ParamValue::Text(remote_id)) => Some(remote_id.clone()),
        _ => None,
    }
}

fn accepted_checkpoint(adapter: &FakeAdapter) -> MediaCheckpoint {
    let mut checkpoint = MediaCheckpoint::prepared("fake", adapter.identity.clone(), "fake-1");
    checkpoint.stage = Some(SubmissionStage::Accepted);
    checkpoint.provider_data = Some(ProviderTaskData::new("job-1"));
    checkpoint
}

async fn collect_cancelling_on_progress(
    client: &MediaClient,
    task_id: TaskId,
    cancel: &CancellationToken,
    stage: &str,
) -> Vec<TaskEvent<Vec<GeneratedMedia>>> {
    let mut stream = client.generate(task_id, video_request(), cancel.clone());
    let mut events = Vec::new();
    while let Some(event) = stream.next().await {
        let cancel_here = progress_stage_matches(&event, stage);
        events.push(event);
        if cancel_here {
            cancel.cancel();
        }
    }
    events
}

#[tokio::test]
async fn local_cancel_during_poll_retry_ends_the_loop() {
    let adapter = FakeAdapter::new(GenerateMode::Async)
        .with_poll_results(vec![Err(ProviderError::Server { status: 503 })]);
    let client = media_client(adapter.clone(), Sink::new());
    let cancel = CancellationToken::new();
    let task_id = TaskId::new();
    let events = collect_cancelling_on_progress(
        &client,
        task_id.clone(),
        &cancel,
        PROGRESS_RECONNECTING,
    )
    .await;
    assert!(matches!(
        events.last(),
        Some(TaskEvent::Cancelled { task_id: cancelled }) if cancelled == &task_id
    ));
    assert_eq!(adapter.cancel_calls(), 1);
    assert_eq!(adapter.resume_calls(), 1);
    let observations = adapter.cancel_observations();
    assert_eq!(observations.len(), 1);
    assert_eq!(observations[0].task_id, Some(task_id));
    assert!(!observations[0].token_cancelled);
    assert_eq!(observations[0].remote_id.as_deref(), Some("job-1"));
}

#[tokio::test]
async fn local_cancel_unconfirmed_remote_cancel_reports_result_unknown() {
    let cases = [
        (
            "not_cancellable",
            Ok(MediaCancel::NotCancellable),
        ),
        (
            "error",
            Err(ProviderError::Server { status: 503 }),
        ),
    ];
    for (label, outcome) in cases {
        let adapter = FakeAdapter::new(GenerateMode::Async)
            .with_poll_results(vec![Err(ProviderError::Server { status: 503 })])
            .with_cancel_outcome(outcome);
        let sink = Sink::new();
        let client = media_client(adapter.clone(), sink.clone());
        let cancel = CancellationToken::new();
        let task_id = TaskId::new();
        let events = collect_cancelling_on_progress(
            &client,
            task_id.clone(),
            &cancel,
            PROGRESS_RECONNECTING,
        )
        .await;
        let last = events.last().expect("terminal event");
        assert_eq!(
            result_unknown_remote_id(last).as_deref(),
            Some("job-1"),
            "{label}"
        );
        assert_eq!(adapter.cancel_calls(), 1, "{label}");
        assert_eq!(adapter.resume_calls(), 1, "{label}");
        assert_eq!(sink.latest().and_then(|checkpoint| checkpoint.stage), Some(SubmissionStage::Accepted), "{label}");
        let observations = adapter.cancel_observations();
        assert_eq!(observations.len(), 1, "{label}");
        assert_eq!(observations[0].task_id, Some(task_id), "{label}");
        assert!(!observations[0].token_cancelled, "{label}");
    }
}

#[tokio::test]
async fn local_cancel_after_acceptance_before_first_poll_cancels_remote_task_once() {
    let sink = Sink::failing(SubmissionStage::Accepted);
    let adapter = FakeAdapter::new(GenerateMode::Async).with_polls(vec![MediaPoll::Complete(vec![
        byte_asset(0, MediaType::Video, &[1], "video/mp4"),
    ])]);
    let client = media_client(adapter.clone(), sink);
    let cancel = CancellationToken::new();
    let task_id = TaskId::new();
    let events = collect_cancelling_on_progress(
        &client,
        task_id.clone(),
        &cancel,
        PROGRESS_CHECKPOINT_UNSAVED,
    )
    .await;
    assert!(matches!(
        events.last(),
        Some(TaskEvent::Cancelled { task_id: cancelled }) if cancelled == &task_id
    ));
    assert_eq!(adapter.cancel_calls(), 1);
    assert_eq!(adapter.resume_calls(), 0);
    let observations = adapter.cancel_observations();
    assert_eq!(observations.len(), 1);
    assert_eq!(observations[0].task_id, Some(task_id));
    assert!(!observations[0].token_cancelled);
    assert_eq!(observations[0].remote_id.as_deref(), Some("job-1"));
}

#[tokio::test]
async fn local_cancel_during_pending_poll_sleep_cancels_remote_task_once() {
    let adapter =
        FakeAdapter::new(GenerateMode::Async).with_polls(vec![MediaPoll::Pending(Some(0.25))]);
    let client = media_client(adapter.clone(), Sink::new());
    let cancel = CancellationToken::new();
    let task_id = TaskId::new();
    let events = collect_cancelling_on_progress(&client, task_id, &cancel, "providers.polling").await;
    assert!(matches!(events.last(), Some(TaskEvent::Cancelled { .. })));
    assert_eq!(adapter.cancel_calls(), 1);
    assert_eq!(adapter.resume_calls(), 1);
    let observations = adapter.cancel_observations();
    assert_eq!(observations.len(), 1);
    assert!(!observations[0].token_cancelled);
}

#[tokio::test]
async fn local_cancel_during_poll_request_cancels_remote_task_once() {
    let adapter = FakeAdapter::new(GenerateMode::Async)
        .with_resume_delays(vec![Duration::from_secs(60)]);
    let client = media_client(adapter.clone(), Sink::new());
    let cancel = CancellationToken::new();
    let task_id = TaskId::new();
    let stream = client.generate(task_id.clone(), video_request(), cancel.clone());
    let task = tokio::spawn(async move { stream.collect::<Vec<_>>().await });
    for _ in 0..500 {
        if adapter.resume_calls() > 0 {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert_eq!(adapter.resume_calls(), 1);
    cancel.cancel();
    let events = tokio::time::timeout(Duration::from_secs(2), task)
        .await
        .expect("cancellation should resolve promptly")
        .expect("stream task");
    assert!(matches!(events.last(), Some(TaskEvent::Cancelled { .. })));
    assert_eq!(adapter.cancel_calls(), 1);
    assert_eq!(adapter.resume_calls(), 1);
    let observations = adapter.cancel_observations();
    assert_eq!(observations.len(), 1);
    assert_eq!(observations[0].task_id, Some(task_id));
    assert!(!observations[0].token_cancelled);
}

#[tokio::test]
async fn local_provider_cancelled_after_acceptance_attempts_remote_cancel_once() {
    let adapter = FakeAdapter::new(GenerateMode::Async)
        .with_poll_results(vec![Err(ProviderError::Cancelled)])
        .with_resume_cancelling_local();
    let client = media_client(adapter.clone(), Sink::new());
    let task_id = TaskId::new();
    let events =
        collect(client.generate(task_id.clone(), video_request(), CancellationToken::new())).await;
    assert!(matches!(
        events.last(),
        Some(TaskEvent::Cancelled { task_id: cancelled }) if cancelled == &task_id
    ));
    assert_eq!(adapter.cancel_calls(), 1);
    assert_eq!(adapter.resume_calls(), 1);
    let observations = adapter.cancel_observations();
    assert_eq!(observations.len(), 1);
    assert!(!observations[0].token_cancelled);
    assert_eq!(observations[0].remote_id.as_deref(), Some("job-1"));
}

#[tokio::test(start_paused = true)]
async fn remote_cancel_timeout_reports_result_unknown() {
    let adapter = FakeAdapter::new(GenerateMode::Async)
        .with_poll_results(vec![Err(ProviderError::Server { status: 503 })])
        .with_pending_cancel();
    let client = media_client(adapter.clone(), Sink::new());
    let cancel = CancellationToken::new();
    let task_id = TaskId::new();
    let events = collect_cancelling_on_progress(
        &client,
        task_id,
        &cancel,
        PROGRESS_RECONNECTING,
    )
    .await;
    assert_eq!(
        events.last().and_then(result_unknown_remote_id).as_deref(),
        Some("job-1")
    );
    assert_eq!(adapter.cancel_calls(), 1);
    assert_eq!(adapter.resume_calls(), 1);
    let observations = adapter.cancel_observations();
    assert_eq!(observations.len(), 1);
    assert!(!observations[0].token_cancelled);
}

#[tokio::test]
async fn provider_reported_cancelled_poll_does_not_cancel_remote_task_again() {
    let adapter = FakeAdapter::new(GenerateMode::Async)
        .with_polls(vec![MediaPoll::Cancelled]);
    let client = media_client(adapter.clone(), Sink::new());
    let task_id = TaskId::new();
    let events =
        collect(client.generate(task_id.clone(), video_request(), CancellationToken::new())).await;
    assert!(matches!(
        events.last(),
        Some(TaskEvent::Cancelled { task_id: cancelled }) if cancelled == &task_id
    ));
    assert_eq!(adapter.cancel_calls(), 0);
    assert_eq!(adapter.resume_calls(), 1);
}

#[tokio::test]
async fn resume_local_cancel_polls_and_cancels_remote_task_once() {
    let adapter = FakeAdapter::new(GenerateMode::Async)
        .with_resume_delays(vec![Duration::from_secs(60)]);
    let client = media_client(adapter.clone(), Sink::new());
    let checkpoint = accepted_checkpoint(&adapter);
    let cancel = CancellationToken::new();
    let task_id = TaskId::new();
    let stream = client.resume(task_id.clone(), checkpoint, BTreeSet::new(), cancel.clone());
    let task = tokio::spawn(async move { stream.collect::<Vec<_>>().await });
    for _ in 0..500 {
        if adapter.resume_calls() > 0 {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert_eq!(adapter.resume_calls(), 1);
    cancel.cancel();
    let events = tokio::time::timeout(Duration::from_secs(2), task)
        .await
        .expect("resume cancellation should resolve promptly")
        .expect("stream task");
    assert!(matches!(events.last(), Some(TaskEvent::Cancelled { .. })));
    assert_eq!(adapter.cancel_calls(), 1);
    assert_eq!(adapter.resume_calls(), 1);
    let observations = adapter.cancel_observations();
    assert_eq!(observations.len(), 1);
    assert_eq!(observations[0].task_id, Some(task_id));
    assert!(!observations[0].token_cancelled);
}

#[tokio::test]
async fn resume_pre_cancelled_logs_unknown_and_keeps_checkpoint() {
    let adapter = FakeAdapter::new(GenerateMode::Async)
        .with_cancel_outcome(Ok(MediaCancel::NotCancellable));
    let client = media_client(adapter.clone(), Sink::new());
    let checkpoint = accepted_checkpoint(&adapter);
    let cancel = CancellationToken::new();
    cancel.cancel();
    let task_id = TaskId::new();
    let events = collect(client.resume(
        task_id.clone(),
        checkpoint,
        BTreeSet::new(),
        cancel,
    ))
    .await;
    assert_eq!(
        events.last().and_then(result_unknown_remote_id).as_deref(),
        Some("job-1")
    );
    assert_eq!(adapter.cancel_calls(), 1);
    assert_eq!(adapter.resume_calls(), 0);
    let observations = adapter.cancel_observations();
    assert_eq!(observations.len(), 1);
    assert_eq!(observations[0].task_id, Some(task_id));
    assert!(!observations[0].token_cancelled);
}

#[tokio::test]
async fn resume_pre_cancelled_confirmed_cancel_reports_cancelled() {
    let adapter = FakeAdapter::new(GenerateMode::Async);
    let client = media_client(adapter.clone(), Sink::new());
    let checkpoint = accepted_checkpoint(&adapter);
    let cancel = CancellationToken::new();
    cancel.cancel();
    let task_id = TaskId::new();
    let events = collect(client.resume(
        task_id.clone(),
        checkpoint,
        BTreeSet::new(),
        cancel,
    ))
    .await;
    assert!(matches!(
        events.last(),
        Some(TaskEvent::Cancelled { task_id: cancelled }) if cancelled == &task_id
    ));
    assert_eq!(adapter.cancel_calls(), 1);
    assert_eq!(adapter.resume_calls(), 0);
}

#[tokio::test(start_paused = true)]
async fn resume_poll_errors_are_retried_until_the_job_completes() {
    let adapter = FakeAdapter::new(GenerateMode::Async).with_poll_results(vec![
        Err(ProviderError::Server { status: 503 }),
        Ok(MediaPoll::Complete(vec![byte_asset(
            0,
            MediaType::Video,
            &[1],
            "video/mp4",
        )])),
    ]);
    let calls = adapter.calls.clone();
    let client = media_client(adapter, Sink::new());
    let mut checkpoint = MediaCheckpoint::prepared("fake", "fake-1", "fake-1");
    checkpoint.stage = Some(SubmissionStage::Accepted);
    checkpoint.provider_data = Some(ProviderTaskData::new("job-1"));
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
            .filter(|call| *call == "resume")
            .count(),
        2
    );
    assert!(
        progress_stages(&events)
            .iter()
            .any(|stage| stage == PROGRESS_RECONNECTING)
    );
}

#[tokio::test]
async fn resume_result_count_change_reports_result_unknown() {
    let adapter =
        FakeAdapter::new(GenerateMode::Async).with_polls(vec![MediaPoll::Complete(vec![
            byte_asset(0, MediaType::Image, &[1], "image/png"),
            byte_asset(1, MediaType::Image, &[2], "image/png"),
        ])]);
    let client = media_client(adapter, Sink::new());
    let mut checkpoint = MediaCheckpoint::prepared("fake", "fake-1", "fake-1");
    checkpoint.stage = Some(SubmissionStage::Accepted);
    checkpoint.provider_data = Some(ProviderTaskData::new("job-1"));
    checkpoint.asset_count = Some(1);
    let events = collect(client.resume(
        TaskId::new(),
        checkpoint,
        BTreeSet::new(),
        CancellationToken::new(),
    ))
    .await;
    assert!(matches!(
        events.last(),
        Some(TaskEvent::ResultUnknown { error, .. }) if error.code().as_str() == "providers.result_unknown"
    ));
}

#[tokio::test]
async fn duplicate_asset_indexes_are_rejected() {
    let sink = Sink::new();
    let adapter = FakeAdapter::new(GenerateMode::Sync(vec![
        byte_asset(0, MediaType::Image, &[1], "image/png"),
        byte_asset(0, MediaType::Image, &[2], "image/png"),
    ]));
    let client = media_client(adapter, sink);
    let events =
        collect(client.generate(TaskId::new(), image_request(), CancellationToken::new())).await;
    assert!(matches!(
        events.last(),
        Some(TaskEvent::Failed { error, .. }) if error.code().as_str() == "providers.bad_response"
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
    let calls = adapter.calls.clone();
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
        events.last(),
        Some(TaskEvent::Succeeded { output, .. }) if output.is_empty()
    ));
    assert!(calls.lock().unwrap().is_empty());
}

fn staged_asset(index: usize, path: &str, hash: &str, size: u64, mime: &str) -> GeneratedMedia {
    GeneratedMedia::new(
        index,
        MediaType::Image,
        MediaSource::Staged {
            path: path.to_owned(),
            hash: hash.to_owned(),
            size,
        },
        mime,
    )
}

#[tokio::test]
async fn staged_results_are_recorded_in_the_checkpoint() {
    let sink = Sink::new();
    let adapter = FakeAdapter::new(GenerateMode::Sync(vec![staged_asset(
        0,
        ".openflow/tasks/staging/run-a/0.png",
        "hash-a",
        3,
        "image/png",
    )]));
    let client = media_client(adapter, sink.clone());
    let events =
        collect(client.generate(TaskId::new(), image_request(), CancellationToken::new())).await;
    assert!(matches!(
        events.last(),
        Some(TaskEvent::Succeeded { output, .. })
            if output[0].source
                == MediaSource::Staged {
                    path: ".openflow/tasks/staging/run-a/0.png".to_owned(),
                    hash: "hash-a".to_owned(),
                    size: 3,
                }
    ));
    let checkpoint = sink.latest().unwrap();
    assert!(checkpoint.assets.is_empty());
    assert_eq!(checkpoint.files.len(), 1);
    assert_eq!(
        checkpoint.files[0].path,
        ".openflow/tasks/staging/run-a/0.png"
    );
    assert_eq!(checkpoint.files[0].bytes, 3);
    assert_eq!(checkpoint.files[0].hash, "hash-a");
    assert_eq!(checkpoint.files[0].mime_type, "image/png");
    assert_eq!(checkpoint.files[0].media_type, Some(MediaType::Image));
}

#[tokio::test]
async fn mixed_url_and_staged_results_record_both() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/first.png"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "image/png")
                .set_body_bytes(vec![1, 2, 3]),
        )
        .mount(&server)
        .await;
    let assets = vec![
        GeneratedMedia::new(
            0,
            MediaType::Image,
            MediaSource::Url(Url::parse(&format!("{}/first.png", server.uri())).unwrap()),
            "image/png",
        ),
        staged_asset(
            1,
            ".openflow/tasks/staging/run-b/1.png",
            "hash-b",
            4,
            "image/png",
        ),
    ];
    let sink = Sink::new();
    let adapter = FakeAdapter::new(GenerateMode::Sync(assets));
    let client = media_client(adapter, sink.clone());
    let events =
        collect(client.generate(TaskId::new(), image_request(), CancellationToken::new())).await;
    assert!(matches!(
        events.last(),
        Some(TaskEvent::Succeeded { output, .. }) if output.len() == 2
    ));
    let checkpoint = sink.latest().unwrap();
    assert_eq!(checkpoint.assets.len(), 1);
    assert_eq!(checkpoint.assets[0].index, 0);
    assert_eq!(checkpoint.files.len(), 1);
    assert_eq!(checkpoint.files[0].index, 1);
    assert_eq!(
        checkpoint.files[0].path,
        ".openflow/tasks/staging/run-b/1.png"
    );
}

#[tokio::test]
async fn mixed_byte_and_staged_results_are_not_partially_checkpointed() {
    let sink = Sink::new();
    let adapter = FakeAdapter::new(GenerateMode::Sync(vec![
        byte_asset(0, MediaType::Image, &[1], "image/png"),
        staged_asset(
            1,
            ".openflow/tasks/staging/run-f/1.png",
            "hash-f",
            4,
            "image/png",
        ),
    ]));
    let client = media_client(adapter, sink.clone());
    let events =
        collect(client.generate(TaskId::new(), image_request(), CancellationToken::new())).await;
    assert!(matches!(
        events.last(),
        Some(TaskEvent::Succeeded { output, .. }) if output.len() == 2
    ));
    let checkpoint = sink.latest().unwrap();
    assert_eq!(checkpoint.asset_count, Some(2));
    assert!(checkpoint.assets.is_empty());
    assert!(checkpoint.files.is_empty());
}

#[tokio::test]
async fn resume_merges_checkpoint_urls_and_files() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/first.png"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "image/png")
                .set_body_bytes(vec![1, 2, 3]),
        )
        .mount(&server)
        .await;
    let adapter = FakeAdapter::new(GenerateMode::Async);
    let calls = adapter.calls.clone();
    let client = media_client(adapter, Sink::new());
    let mut checkpoint = MediaCheckpoint::prepared("fake", "fake-1", "fake-1");
    checkpoint.stage = Some(SubmissionStage::Accepted);
    checkpoint.asset_count = Some(2);
    checkpoint.provider_data = Some(ProviderTaskData::new("job-1"));
    checkpoint.assets = vec![CheckpointAsset::new(
        0,
        Url::parse(&format!("{}/first.png", server.uri())).unwrap(),
        "image/png",
    )];
    checkpoint.files = vec![CheckpointFile::new(
        1,
        ".openflow/tasks/staging/run-c/1.png",
        4,
        "hash-c",
        "image/png",
        Some(MediaType::Image),
    )];
    let events = collect(client.resume(
        TaskId::new(),
        checkpoint,
        BTreeSet::new(),
        CancellationToken::new(),
    ))
    .await;
    assert!(matches!(
        events.last(),
        Some(TaskEvent::Succeeded { output, .. })
            if output.len() == 2
                && output[0].source == MediaSource::Bytes(vec![1, 2, 3])
                && output[1].source
                    == MediaSource::Staged {
                        path: ".openflow/tasks/staging/run-c/1.png".to_owned(),
                        hash: "hash-c".to_owned(),
                        size: 4,
                    }
    ));
    assert!(calls.lock().unwrap().is_empty());
}

#[tokio::test]
async fn staged_result_size_and_mime_are_validated() {
    for (size, mime) in [
        (0, "image/png"),
        (100 * 1024 * 1024 + 1, "image/png"),
        (4, "video/mp4"),
    ] {
        let adapter = FakeAdapter::new(GenerateMode::Sync(vec![staged_asset(
            0,
            ".openflow/tasks/staging/run-d/0.png",
            "hash-d",
            size,
            mime,
        )]));
        let client = media_client(adapter, Sink::new());
        let events =
            collect(client.generate(TaskId::new(), image_request(), CancellationToken::new()))
                .await;
        assert!(
            matches!(
                events.last(),
                Some(TaskEvent::Failed { error, .. })
                    if error.code().as_str() == "providers.bad_response"
            ),
            "size {size} mime {mime}"
        );
    }
}

#[test]
fn checkpoint_files_round_trip() {
    let mut checkpoint = MediaCheckpoint::prepared("fake", "fake-1", "fake-1");
    checkpoint.stage = Some(SubmissionStage::ResultsAvailable);
    checkpoint.asset_count = Some(1);
    checkpoint.files = vec![CheckpointFile::new(
        0,
        ".openflow/tasks/staging/run-e/0.png",
        3,
        "hash-e",
        "image/png",
        Some(MediaType::Image),
    )];
    let json = serde_json::to_value(&checkpoint).unwrap();
    assert_eq!(
        json["files"][0]["path"],
        ".openflow/tasks/staging/run-e/0.png"
    );
    assert_eq!(json["files"][0]["bytes"], 3);
    assert_eq!(json["files"][0]["hash"], "hash-e");
    let round_trip: MediaCheckpoint = serde_json::from_value(json).unwrap();
    assert_eq!(round_trip.files, checkpoint.files);
}
