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

const PNG: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
const JPEG: [u8; 4] = [0xff, 0xd8, 0xff, 0xe0];

struct Sink {
    checkpoints: Mutex<Vec<MediaCheckpoint>>,
}

impl Sink {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            checkpoints: Mutex::new(Vec::new()),
        })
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
    received: Mutex<Vec<ProviderTaskData>>,
    calls: Arc<Mutex<Vec<String>>>,
}

enum GenerateMode {
    Sync(Vec<GeneratedMedia>),
    Async,
}

impl FakeAdapter {
    fn new(mode: GenerateMode, timeouts: MediaTimeouts) -> Arc<Self> {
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
            received: Mutex::new(Vec::new()),
            calls: Arc::new(Mutex::new(Vec::new())),
        })
    }

    fn with_polls(self: &Arc<Self>, polls: Vec<MediaPoll>) -> Arc<Self> {
        *self.polls.lock().unwrap() = polls.into();
        self.clone()
    }

    fn resume_count(&self) -> usize {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|call| call.as_str() == "resume")
            .count()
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
}

fn timeouts(download: Duration) -> MediaTimeouts {
    MediaTimeouts::new(Duration::from_secs(1), Duration::from_secs(1), download)
}

fn media_client(adapter: Arc<FakeAdapter>, sink: Arc<Sink>) -> MediaClient {
    let mut registry = ProviderRegistry::new();
    registry
        .register_plugin(MediaProviderConfig::new("fake", "fake-1"), adapter)
        .unwrap();
    MediaClient::new(registry, sink)
        .unwrap()
        .with_loopback_downloads_for_tests()
}

fn checkpoint_with(
    url: Url,
    mime_type: &str,
    media_type: MediaType,
    provider_data: Option<ProviderTaskData>,
) -> MediaCheckpoint {
    let mut checkpoint = MediaCheckpoint::prepared("fake", "fake-1", "fake-1");
    checkpoint.stage = Some(SubmissionStage::ResultsAvailable);
    checkpoint.provider_data = provider_data;
    checkpoint.asset_count = Some(1);
    let mut asset = CheckpointAsset::new(0, url, mime_type);
    asset.media_type = Some(media_type);
    checkpoint.assets = vec![asset];
    checkpoint
}

async fn resume_checkpoint(
    client: &MediaClient,
    checkpoint: MediaCheckpoint,
) -> Vec<TaskEvent<Vec<GeneratedMedia>>> {
    client
        .resume(
            TaskId::new(),
            checkpoint,
            BTreeSet::new(),
            CancellationToken::new(),
        )
        .collect()
        .await
}

fn image_request() -> MediaRequest {
    MediaRequest::Image(ImageRequest::new(
        MediaSelection::new("fake", "image"),
        "fixture",
    ))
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

fn received_paths(requests: &[wiremock::Request]) -> Vec<String> {
    requests
        .iter()
        .map(|request| request.url.path().to_owned())
        .collect()
}

#[tokio::test]
async fn confirmed_cancellation_after_acceptance_ends_cancelled() {
    let adapter = FakeAdapter::new(GenerateMode::Async, timeouts(Duration::from_secs(5)));
    let client = media_client(adapter.clone(), Sink::new());
    let cancel = types::CancellationToken::new();
    let stream = client.generate(TaskId::new(), image_request(), cancel.clone());
    let task = tokio::spawn(async move { stream.collect::<Vec<_>>().await });
    for _ in 0..200 {
        if adapter
            .calls
            .lock()
            .unwrap()
            .iter()
            .any(|call| call == "resume")
        {
            break;
        }
        tokio::task::yield_now().await;
    }
    cancel.cancel();
    let events = task.await.unwrap();
    assert!(matches!(events.last(), Some(TaskEvent::Cancelled { .. })));
    assert_eq!(
        adapter
            .calls
            .lock()
            .unwrap()
            .iter()
            .filter(|call| call.as_str() == "cancel")
            .count(),
        1
    );
    assert_eq!(adapter.resume_count(), 1);
}

#[tokio::test]
async fn cancellation_during_asset_download_reports_result_unknown_without_remote_cancel() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/slow.png"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "image/png")
                .set_body_bytes(PNG)
                .set_delay(Duration::from_secs(5)),
        )
        .mount(&server)
        .await;
    let adapter = FakeAdapter::new(GenerateMode::Async, timeouts(Duration::from_secs(5)));
    let sink = Sink::new();
    let client = media_client(adapter.clone(), sink.clone());
    let checkpoint = checkpoint_with(
        Url::parse(&format!("{}/slow.png", server.uri())).unwrap(),
        "image/png",
        MediaType::Image,
        Some(ProviderTaskData::new("job-1")),
    );
    let cancel = types::CancellationToken::new();
    let stream = client.resume(
        TaskId::new(),
        checkpoint,
        BTreeSet::new(),
        cancel.clone(),
    );
    let task = tokio::spawn(async move { stream.collect::<Vec<_>>().await });
    tokio::time::sleep(Duration::from_millis(20)).await;
    cancel.cancel();
    let events = tokio::time::timeout(Duration::from_secs(2), task)
        .await
        .expect("download cancellation should resolve promptly")
        .expect("stream task");
    let Some(TaskEvent::ResultUnknown { error, .. }) = events.last() else {
        panic!("expected result unknown, got {:?}", events.last());
    };
    assert!(matches!(
        error.params().get("remote_id"),
        Some(types::ParamValue::Text(remote_id)) if remote_id == "job-1"
    ));
    assert_eq!(
        adapter
            .calls
            .lock()
            .unwrap()
            .iter()
            .filter(|call| call.as_str() == "cancel")
            .count(),
        0
    );
    assert!(sink.latest().is_none());
}

#[tokio::test]
async fn redirected_asset_url_is_followed_and_downloaded() {
    let target = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/final.png"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "image/png")
                .set_body_bytes(PNG),
        )
        .mount(&target)
        .await;
    let source = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/start.png"))
        .respond_with(
            ResponseTemplate::new(302)
                .insert_header("location", format!("{}/final.png", target.uri())),
        )
        .mount(&source)
        .await;
    let sink = Sink::new();
    let client = media_client(
        FakeAdapter::new(GenerateMode::Async, timeouts(Duration::from_secs(5))),
        sink,
    );
    let checkpoint = checkpoint_with(
        Url::parse(&format!("{}/start.png", source.uri())).unwrap(),
        "image/png",
        MediaType::Image,
        None,
    );
    let events = resume_checkpoint(&client, checkpoint).await;
    assert!(matches!(
        events.last(),
        Some(TaskEvent::Succeeded { output, .. })
            if output.len() == 1
                && output[0].source == MediaSource::Bytes(PNG.to_vec())
                && output[0].mime_type == "image/png"
    ));
}

#[tokio::test]
async fn cross_host_redirect_does_not_forward_credentials() {
    let target = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/final.png"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "image/png")
                .set_body_bytes(PNG),
        )
        .mount(&target)
        .await;
    let source = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/start.png"))
        .respond_with(
            ResponseTemplate::new(302)
                .insert_header("location", format!("{}/final.png", target.uri())),
        )
        .mount(&source)
        .await;
    let client = media_client(
        FakeAdapter::new(GenerateMode::Async, timeouts(Duration::from_secs(5))),
        Sink::new(),
    );
    let checkpoint = checkpoint_with(
        Url::parse(&format!("{}/start.png", source.uri())).unwrap(),
        "image/png",
        MediaType::Image,
        None,
    );
    let events = resume_checkpoint(&client, checkpoint).await;
    assert!(matches!(events.last(), Some(TaskEvent::Succeeded { .. })));
    let requests = target.received_requests().await.unwrap();
    let redirected = requests
        .iter()
        .find(|request| request.url.path() == "/final.png")
        .unwrap();
    assert!(redirected.headers.get("authorization").is_none());
    assert!(redirected.headers.get("cookie").is_none());
}

#[tokio::test]
async fn more_than_five_redirects_is_rejected() {
    let server = MockServer::start().await;
    for hop in 0..6 {
        Mock::given(method("GET"))
            .and(path(format!("/hop{hop}.png")))
            .respond_with(
                ResponseTemplate::new(302)
                    .insert_header("location", format!("/hop{}.png", hop + 1)),
            )
            .mount(&server)
            .await;
    }
    Mock::given(method("GET"))
        .and(path("/hop6.png"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "image/png")
                .set_body_bytes(PNG),
        )
        .mount(&server)
        .await;
    let client = media_client(
        FakeAdapter::new(GenerateMode::Async, timeouts(Duration::from_secs(5))),
        Sink::new(),
    );
    let checkpoint = checkpoint_with(
        Url::parse(&format!("{}/hop0.png", server.uri())).unwrap(),
        "image/png",
        MediaType::Image,
        None,
    );
    let events = resume_checkpoint(&client, checkpoint).await;
    assert!(matches!(
        events.last(),
        Some(TaskEvent::Failed { error, .. }) if error.code().as_str() == "providers.bad_response"
    ));
    let paths = received_paths(&server.received_requests().await.unwrap());
    assert!(!paths.iter().any(|path| path == "/hop6.png"));
}

#[tokio::test]
async fn download_deadline_timeout_reports_result_unknown() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/slow.png"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "image/png")
                .set_body_bytes(PNG)
                .set_delay(Duration::from_secs(2)),
        )
        .mount(&server)
        .await;
    let client = media_client(
        FakeAdapter::new(GenerateMode::Async, timeouts(Duration::from_millis(50))),
        Sink::new(),
    );
    let checkpoint = checkpoint_with(
        Url::parse(&format!("{}/slow.png", server.uri())).unwrap(),
        "image/png",
        MediaType::Image,
        Some(ProviderTaskData::new("job-1")),
    );
    let events = resume_checkpoint(&client, checkpoint).await;
    assert!(matches!(
        events.last(),
        Some(TaskEvent::ResultUnknown { error, .. }) if error.code().as_str() == "providers.result_unknown"
    ));
}

#[tokio::test]
async fn disguised_mime_type_is_rejected() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/fake.mp4"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "video/mp4")
                .set_body_bytes(PNG),
        )
        .mount(&server)
        .await;
    let client = media_client(
        FakeAdapter::new(GenerateMode::Async, timeouts(Duration::from_secs(5))),
        Sink::new(),
    );
    let checkpoint = checkpoint_with(
        Url::parse(&format!("{}/fake.mp4", server.uri())).unwrap(),
        "video/mp4",
        MediaType::Video,
        None,
    );
    let events = resume_checkpoint(&client, checkpoint).await;
    assert!(matches!(
        events.last(),
        Some(TaskEvent::Failed { error, .. }) if error.code().as_str() == "providers.bad_response"
    ));
}

#[tokio::test]
async fn download_larger_than_the_limit_is_aborted() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/huge.mp4"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "video/mp4")
                .set_body_bytes(vec![0_u8; 100 * 1024 * 1024 + 1]),
        )
        .mount(&server)
        .await;
    let client = media_client(
        FakeAdapter::new(GenerateMode::Async, timeouts(Duration::from_secs(5))),
        Sink::new(),
    );
    let checkpoint = checkpoint_with(
        Url::parse(&format!("{}/huge.mp4", server.uri())).unwrap(),
        "video/mp4",
        MediaType::Video,
        None,
    );
    let events = resume_checkpoint(&client, checkpoint).await;
    assert!(matches!(
        events.last(),
        Some(TaskEvent::Failed { error, .. }) if error.code().as_str() == "providers.request_too_large"
    ));
}

#[tokio::test]
async fn mime_type_outside_the_whitelist_is_rejected() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/drawing.svg"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "image/svg+xml")
                .set_body_bytes(b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>".to_vec()),
        )
        .mount(&server)
        .await;
    let client = media_client(
        FakeAdapter::new(GenerateMode::Async, timeouts(Duration::from_secs(5))),
        Sink::new(),
    );
    let checkpoint = checkpoint_with(
        Url::parse(&format!("{}/drawing.svg", server.uri())).unwrap(),
        "image/svg+xml",
        MediaType::Image,
        None,
    );
    let events = resume_checkpoint(&client, checkpoint).await;
    assert!(matches!(
        events.last(),
        Some(TaskEvent::Failed { error, .. }) if error.code().as_str() == "providers.bad_response"
    ));
}

#[tokio::test]
async fn magic_number_wins_over_the_declared_mime_type() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/photo.png"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "image/png")
                .set_body_bytes(JPEG),
        )
        .mount(&server)
        .await;
    let client = media_client(
        FakeAdapter::new(GenerateMode::Async, timeouts(Duration::from_secs(5))),
        Sink::new(),
    );
    let checkpoint = checkpoint_with(
        Url::parse(&format!("{}/photo.png", server.uri())).unwrap(),
        "image/png",
        MediaType::Image,
        None,
    );
    let events = resume_checkpoint(&client, checkpoint).await;
    assert!(matches!(
        events.last(),
        Some(TaskEvent::Succeeded { output, .. }) if output[0].mime_type == "image/jpeg"
    ));
}

#[tokio::test]
async fn expired_asset_urls_are_refreshed_once() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/expired.png"))
        .respond_with(ResponseTemplate::new(403))
        .mount(&server)
        .await;
    let refreshed_url = format!("{}/fresh.png", server.uri());
    Mock::given(method("GET"))
        .and(path("/fresh.png"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "image/png")
                .set_body_bytes(PNG),
        )
        .mount(&server)
        .await;
    let adapter = FakeAdapter::new(GenerateMode::Async, timeouts(Duration::from_secs(5)))
        .with_polls(vec![MediaPoll::Complete(vec![GeneratedMedia::new(
            0,
            MediaType::Image,
            MediaSource::Url(Url::parse(&refreshed_url).unwrap()),
            "image/png",
        )])]);
    let sink = Sink::new();
    let client = media_client(adapter.clone(), sink.clone());
    let checkpoint = checkpoint_with(
        Url::parse(&format!("{}/expired.png", server.uri())).unwrap(),
        "image/png",
        MediaType::Image,
        Some(ProviderTaskData::new("job-1")),
    );
    let events = resume_checkpoint(&client, checkpoint).await;
    assert!(matches!(
        events.last(),
        Some(TaskEvent::Succeeded { output, .. })
            if output[0].source == MediaSource::Bytes(PNG.to_vec())
    ));
    assert_eq!(adapter.resume_count(), 1);
    let stored = sink.latest().unwrap();
    assert_eq!(stored.assets[0].url.as_str(), refreshed_url);
}

#[tokio::test]
async fn refresh_with_a_changed_asset_count_reports_result_unknown() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/expired.png"))
        .respond_with(ResponseTemplate::new(410))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/first.png"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "image/png")
                .set_body_bytes(PNG),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/second.png"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "image/png")
                .set_body_bytes(PNG),
        )
        .mount(&server)
        .await;
    let first = GeneratedMedia::new(
        0,
        MediaType::Image,
        MediaSource::Url(Url::parse(&format!("{}/first.png", server.uri())).unwrap()),
        "image/png",
    );
    let second = GeneratedMedia::new(
        1,
        MediaType::Image,
        MediaSource::Url(Url::parse(&format!("{}/second.png", server.uri())).unwrap()),
        "image/png",
    );
    let adapter = FakeAdapter::new(GenerateMode::Async, timeouts(Duration::from_secs(5)))
        .with_polls(vec![MediaPoll::Complete(vec![first, second])]);
    let client = media_client(adapter.clone(), Sink::new());
    let checkpoint = checkpoint_with(
        Url::parse(&format!("{}/expired.png", server.uri())).unwrap(),
        "image/png",
        MediaType::Image,
        Some(ProviderTaskData::new("job-1")),
    );
    let events = resume_checkpoint(&client, checkpoint).await;
    assert!(matches!(
        events.last(),
        Some(TaskEvent::ResultUnknown { error, .. }) if error.code().as_str() == "providers.result_unknown"
    ));
    assert_eq!(adapter.resume_count(), 1);
    let paths = received_paths(&server.received_requests().await.unwrap());
    assert!(!paths.iter().any(|path| path == "/first.png"));
    assert!(!paths.iter().any(|path| path == "/second.png"));
}

#[tokio::test]
async fn expired_sync_asset_without_remote_id_reports_result_unknown() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/expired.png"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    let adapter = FakeAdapter::new(GenerateMode::Async, timeouts(Duration::from_secs(5)));
    let client = media_client(adapter.clone(), Sink::new());
    let checkpoint = checkpoint_with(
        Url::parse(&format!("{}/expired.png", server.uri())).unwrap(),
        "image/png",
        MediaType::Image,
        None,
    );
    let events = resume_checkpoint(&client, checkpoint).await;
    assert!(matches!(
        events.last(),
        Some(TaskEvent::ResultUnknown { error, .. }) if error.code().as_str() == "providers.result_unknown"
    ));
    assert_eq!(adapter.resume_count(), 0);
}

#[tokio::test]
async fn second_expired_url_after_refresh_reports_result_unknown() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/expired.png"))
        .respond_with(ResponseTemplate::new(401))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/still-expired.png"))
        .respond_with(ResponseTemplate::new(403))
        .mount(&server)
        .await;
    let adapter = FakeAdapter::new(GenerateMode::Async, timeouts(Duration::from_secs(5)))
        .with_polls(vec![MediaPoll::Complete(vec![GeneratedMedia::new(
            0,
            MediaType::Image,
            MediaSource::Url(Url::parse(&format!("{}/still-expired.png", server.uri())).unwrap()),
            "image/png",
        )])]);
    let client = media_client(adapter.clone(), Sink::new());
    let checkpoint = checkpoint_with(
        Url::parse(&format!("{}/expired.png", server.uri())).unwrap(),
        "image/png",
        MediaType::Image,
        Some(ProviderTaskData::new("job-1")),
    );
    let events = resume_checkpoint(&client, checkpoint).await;
    assert!(matches!(
        events.last(),
        Some(TaskEvent::ResultUnknown { error, .. }) if error.code().as_str() == "providers.result_unknown"
    ));
    assert_eq!(adapter.resume_count(), 1);
}

#[tokio::test]
async fn submission_and_download_progress_precede_their_work() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/generated.png"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "image/png")
                .set_body_bytes(PNG),
        )
        .mount(&server)
        .await;
    let adapter = FakeAdapter::new(
        GenerateMode::Sync(vec![GeneratedMedia::new(
            0,
            MediaType::Image,
            MediaSource::Url(Url::parse(&format!("{}/generated.png", server.uri())).unwrap()),
            "image/png",
        )]),
        timeouts(Duration::from_secs(5)),
    );
    let client = media_client(adapter, Sink::new());
    let events = client
        .generate(TaskId::new(), image_request(), CancellationToken::new())
        .collect::<Vec<_>>()
        .await;
    assert_eq!(
        progress_stages(&events),
        [PROGRESS_SUBMITTING, PROGRESS_DOWNLOADING]
    );
    let terminal = events.len() - 1;
    let submitting = events
        .iter()
        .position(|event| matches!(event, TaskEvent::Progress(progress) if progress.stage().map(|stage| stage.as_str()) == Some(PROGRESS_SUBMITTING)))
        .unwrap();
    let downloading = events
        .iter()
        .position(|event| matches!(event, TaskEvent::Progress(progress) if progress.stage().map(|stage| stage.as_str()) == Some(PROGRESS_DOWNLOADING)))
        .unwrap();
    assert!(submitting < downloading);
    assert!(downloading < terminal);
    assert!(matches!(
        events.last(),
        Some(TaskEvent::Succeeded { output, .. })
            if output[0].source == MediaSource::Bytes(PNG.to_vec())
    ));
}
