use std::collections::{BTreeSet, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::StreamExt;
use futures::future::BoxFuture;
use logging::Secret;
use providers::*;
use serde_json::{Map, Value};
use types::{TaskEvent, TaskId};

const PROVIDER_ID: &str = "colab";
const REVISION: &str = "colab-revision-1";
const IDENTITY: &str = "colab-wasm-1";
const PNG: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];

struct Sink {
    checkpoints: Mutex<Vec<MediaCheckpoint>>,
    fail_stage: Option<SubmissionStage>,
}

impl Sink {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            checkpoints: Mutex::new(Vec::new()),
            fail_stage: None,
        })
    }

    fn failing(stage: SubmissionStage) -> Arc<Self> {
        Arc::new(Self {
            checkpoints: Mutex::new(Vec::new()),
            fail_stage: Some(stage),
        })
    }

    fn saved(&self) -> Vec<MediaCheckpoint> {
        self.checkpoints.lock().expect("checkpoint lock").clone()
    }

    fn stages(&self) -> Vec<Option<SubmissionStage>> {
        self.saved()
            .iter()
            .map(|checkpoint| checkpoint.stage)
            .collect()
    }

    fn latest(&self) -> Option<MediaCheckpoint> {
        self.saved().last().cloned()
    }
}

impl TaskCheckpointSink for Sink {
    fn save<'a>(
        &'a self,
        _task_id: &'a TaskId,
        checkpoint: &'a MediaCheckpoint,
    ) -> BoxFuture<'a, Result<(), ProviderError>> {
        Box::pin(async move {
            if self
                .fail_stage
                .is_some_and(|stage| checkpoint.stage == Some(stage))
            {
                return Err(ProviderError::NotSubmitted);
            }
            self.checkpoints
                .lock()
                .expect("checkpoint lock")
                .push(checkpoint.clone());
            Ok(())
        })
    }
}

struct ScriptedPlugin {
    config: MediaProviderConfig,
    secret: Secret<String>,
    polls: Mutex<VecDeque<Result<MediaPoll, ProviderError>>>,
    calls: Mutex<Vec<String>>,
    received: Mutex<Vec<ProviderTaskData>>,
}

impl ScriptedPlugin {
    fn new(config: MediaProviderConfig, secret: Secret<String>) -> Self {
        Self {
            config,
            secret,
            polls: Mutex::new(VecDeque::new()),
            calls: Mutex::new(Vec::new()),
            received: Mutex::new(Vec::new()),
        }
    }

    fn with_polls(self, polls: Vec<Result<MediaPoll, ProviderError>>) -> Self {
        *self.polls.lock().expect("poll script lock") = polls.into();
        self
    }

    fn config(&self) -> &MediaProviderConfig {
        &self.config
    }

    fn secret(&self) -> &str {
        self.secret.expose().as_str()
    }

    fn call_count(&self, name: &str) -> usize {
        self.calls
            .lock()
            .expect("call log lock")
            .iter()
            .filter(|call| call.as_str() == name)
            .count()
    }

    fn resume_inputs(&self) -> Vec<ProviderTaskData> {
        self.received.lock().expect("received lock").clone()
    }
}

impl MediaProviderPlugin for ScriptedPlugin {
    fn descriptor(&self) -> ProviderDescriptor {
        let mut descriptor = ProviderDescriptor::new(self.config.id.clone(), "Colab", "1");
        descriptor.models = vec![
            ProviderModel::new("qwen-image", "Qwen Image", ProviderModelType::Image),
            ProviderModel::new("minimax-h3", "MiniMax H3", ProviderModelType::Video),
        ];
        descriptor.timeouts = MediaTimeouts::new(
            Duration::from_secs(2),
            Duration::from_secs(10),
            Duration::from_secs(5),
        );
        descriptor
    }

    fn parameter_schema(&self, model_id: &str) -> Option<ModelParameterSchema> {
        let media_type = match model_id {
            "qwen-image" => MediaType::Image,
            "minimax-h3" => MediaType::Video,
            _ => return None,
        };
        Some(ModelParameterSchema::new(
            &self.config.id,
            model_id,
            "scripted",
            media_type,
        ))
    }

    fn adapter_identity(&self) -> &str {
        IDENTITY
    }

    fn generate(
        &self,
        request: MediaRequest,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<MediaSubmission, ProviderError>> {
        self.calls
            .lock()
            .expect("call log lock")
            .push("generate".to_owned());
        let data = job_data("job-1", request.media_type());
        Box::pin(async move { Ok(MediaSubmission::Accepted(data)) })
    }

    fn resume(
        &self,
        data: ProviderTaskData,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<MediaPoll, ProviderError>> {
        self.calls
            .lock()
            .expect("call log lock")
            .push("resume".to_owned());
        self.received.lock().expect("received lock").push(data);
        let poll = self
            .polls
            .lock()
            .expect("poll script lock")
            .pop_front()
            .unwrap_or(Ok(MediaPoll::Pending(None)));
        Box::pin(async move { poll })
    }

    fn cancel(
        &self,
        _data: ProviderTaskData,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<MediaCancel, ProviderError>> {
        self.calls
            .lock()
            .expect("call log lock")
            .push("cancel".to_owned());
        Box::pin(async { Ok(MediaCancel::NotCancellable) })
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
        Box::pin(async { Err(ProviderError::unsupported("balance not supported")) })
    }

    fn legacy_task_data(&self, data: &Map<String, Value>) -> Option<ProviderTaskData> {
        let job_id = data.get("jobId")?.as_str()?;
        let kind = data.get("kind")?.as_str()?;
        let mut extra = Map::new();
        extra.insert("kind".to_owned(), Value::String(kind.to_owned()));
        Some(ProviderTaskData::new(job_id).with_extra(extra))
    }
}

fn provider_config() -> MediaProviderConfig {
    MediaProviderConfig::new(PROVIDER_ID, REVISION)
}

fn job_data(remote_id: &str, media_type: MediaType) -> ProviderTaskData {
    let mut extra = Map::new();
    extra.insert(
        "kind".to_owned(),
        Value::String(media_type.as_str().to_owned()),
    );
    ProviderTaskData::new(remote_id).with_extra(extra)
}

fn png_asset(index: usize) -> GeneratedMedia {
    GeneratedMedia::new(
        index,
        MediaType::Image,
        MediaSource::Bytes(PNG.to_vec()),
        "image/png",
    )
}

fn mp4_asset(index: usize) -> GeneratedMedia {
    let mut bytes = vec![0, 0, 0, 0x18];
    bytes.extend_from_slice(b"ftypisom");
    GeneratedMedia::new(
        index,
        MediaType::Video,
        MediaSource::Bytes(bytes),
        "video/mp4",
    )
}

fn image_request() -> MediaRequest {
    MediaRequest::Image(ImageRequest::new(
        MediaSelection::new(PROVIDER_ID, "qwen-image"),
        "fixture",
    ))
}

fn media_client(plugin: Arc<ScriptedPlugin>, sink: Arc<Sink>) -> MediaClient {
    let mut registry = ProviderRegistry::new();
    registry
        .register_plugin(plugin.config().clone(), plugin)
        .expect("register plugin");
    MediaClient::new(registry, sink).expect("media client")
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

fn polled_fraction(events: &[TaskEvent<Vec<GeneratedMedia>>]) -> Option<f64> {
    events.iter().find_map(|event| match event {
        TaskEvent::Progress(progress)
            if progress
                .stage()
                .is_some_and(|stage| stage.as_str() == "providers.polling") =>
        {
            progress.fraction()
        }
        _ => None,
    })
}

#[tokio::test]
async fn submit_saves_job_data_and_polls_to_completion() {
    let sink = Sink::new();
    let plugin = Arc::new(
        ScriptedPlugin::new(provider_config(), Secret::new("colab-key".to_owned()))
            .with_polls(vec![Ok(MediaPoll::Complete(vec![png_asset(0)]))]),
    );
    assert_eq!(plugin.descriptor().id, PROVIDER_ID);
    assert_eq!(plugin.secret(), "colab-key");
    let client = media_client(plugin.clone(), sink.clone());
    let events = client
        .generate(TaskId::new(), image_request(), CancellationToken::new())
        .collect::<Vec<_>>()
        .await;
    assert!(matches!(events.first(), Some(TaskEvent::Started { .. })));
    assert!(matches!(
        events.last(),
        Some(TaskEvent::Succeeded { output, .. })
            if output.len() == 1
                && output
                    .first()
                    .is_some_and(|asset| asset.source == MediaSource::Bytes(PNG.to_vec()))
    ));
    let saved = sink.saved();
    assert_eq!(saved.len(), 3);
    assert_eq!(
        saved.first().expect("prepared checkpoint").stage,
        Some(SubmissionStage::Prepared)
    );
    let accepted = saved.get(1).expect("accepted checkpoint");
    assert_eq!(accepted.stage, Some(SubmissionStage::Accepted));
    assert_eq!(
        saved.last().expect("result checkpoint").stage,
        Some(SubmissionStage::ResultsAvailable)
    );
    let data = accepted.provider_data.as_ref().expect("accepted job data");
    assert_eq!(data.remote_id.as_deref(), Some("job-1"));
    assert_eq!(
        data.extra.get("kind"),
        Some(&Value::String("image".to_owned()))
    );
    assert_eq!(plugin.call_count("generate"), 1);
    assert_eq!(plugin.call_count("resume"), 1);
    assert_eq!(plugin.call_count("cancel"), 0);
}

#[tokio::test]
async fn polling_reports_pending_progress_until_the_job_completes() {
    let sink = Sink::new();
    let plugin = Arc::new(
        ScriptedPlugin::new(provider_config(), Secret::new("colab-key".to_owned())).with_polls(
            vec![
                Ok(MediaPoll::Pending(Some(0.5))),
                Ok(MediaPoll::Complete(vec![png_asset(0)])),
            ],
        ),
    );
    let client = media_client(plugin.clone(), sink);
    let events = client
        .generate(TaskId::new(), image_request(), CancellationToken::new())
        .collect::<Vec<_>>()
        .await;
    assert_eq!(polled_fraction(&events), Some(0.5));
    assert_eq!(plugin.call_count("resume"), 2);
    assert!(matches!(
        events.last(),
        Some(TaskEvent::Succeeded { output, .. }) if output.len() == 1
    ));
    let inputs = plugin.resume_inputs();
    assert_eq!(inputs.len(), 2);
    assert!(inputs.iter().all(|data| {
        data.remote_id.as_deref() == Some("job-1")
            && data.extra.get("kind") == Some(&Value::String("image".to_owned()))
    }));
}

#[tokio::test]
async fn resume_polls_saved_job_data_without_resubmitting() {
    let sink = Sink::new();
    let plugin = Arc::new(
        ScriptedPlugin::new(provider_config(), Secret::new("colab-key".to_owned()))
            .with_polls(vec![Ok(MediaPoll::Complete(vec![png_asset(0)]))]),
    );
    let client = media_client(plugin.clone(), sink.clone());
    let mut checkpoint = MediaCheckpoint::prepared(PROVIDER_ID, IDENTITY, REVISION);
    checkpoint.stage = Some(SubmissionStage::Accepted);
    checkpoint.provider_data = Some(job_data("job-1", MediaType::Image));
    let events = client
        .resume(
            TaskId::new(),
            checkpoint,
            BTreeSet::new(),
            CancellationToken::new(),
        )
        .collect::<Vec<_>>()
        .await;
    assert!(matches!(
        events.last(),
        Some(TaskEvent::Succeeded { output, .. }) if output.len() == 1
    ));
    assert_eq!(plugin.call_count("generate"), 0);
    assert_eq!(plugin.call_count("resume"), 1);
    assert_eq!(
        plugin
            .resume_inputs()
            .first()
            .expect("resume input")
            .remote_id
            .as_deref(),
        Some("job-1")
    );
    assert_eq!(
        sink.latest().expect("result checkpoint").stage,
        Some(SubmissionStage::ResultsAvailable)
    );
}

#[tokio::test]
async fn accepted_checkpoint_failure_continues_polling_without_cancelling_remote() {
    let sink = Sink::failing(SubmissionStage::Accepted);
    let plugin = Arc::new(
        ScriptedPlugin::new(provider_config(), Secret::new("colab-key".to_owned())).with_polls(
            vec![
                Ok(MediaPoll::Pending(Some(0.5))),
                Ok(MediaPoll::Complete(vec![png_asset(0)])),
            ],
        ),
    );
    let client = media_client(plugin.clone(), sink.clone());
    let events = client
        .generate(TaskId::new(), image_request(), CancellationToken::new())
        .collect::<Vec<_>>()
        .await;
    assert!(
        progress_stages(&events)
            .iter()
            .any(|stage| stage == PROGRESS_CHECKPOINT_UNSAVED)
    );
    assert_eq!(plugin.call_count("cancel"), 0);
    assert_eq!(plugin.call_count("resume"), 2);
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
}

#[tokio::test]
async fn local_cancel_after_acceptance_attempts_remote_cancel_without_polling_again() {
    let sink = Sink::new();
    let plugin = Arc::new(
        ScriptedPlugin::new(provider_config(), Secret::new("colab-key".to_owned()))
            .with_polls(vec![Ok(MediaPoll::Pending(None))]),
    );
    let client = media_client(plugin.clone(), sink);
    let cancel = CancellationToken::new();
    let mut stream = client.generate(TaskId::new(), image_request(), cancel.clone());
    let mut events = Vec::new();
    while let Some(event) = stream.next().await {
        let polling = matches!(
            &event,
            TaskEvent::Progress(progress)
                if progress
                    .stage()
                    .is_some_and(|stage| stage.as_str() == "providers.polling")
        );
        events.push(event);
        if polling {
            cancel.cancel();
        }
    }
    let Some(TaskEvent::ResultUnknown { error, .. }) = events.last() else {
        panic!("expected result unknown, got {:?}", events.last());
    };
    assert_eq!(error.code().as_str(), "providers.result_unknown");
    assert!(matches!(
        error.params().get("remote_id"),
        Some(types::ParamValue::Text(remote_id)) if remote_id == "job-1"
    ));
    assert_eq!(plugin.call_count("cancel"), 1);
    assert_eq!(plugin.call_count("resume"), 1);
}

#[tokio::test]
async fn missing_read_only_capabilities_are_reported() {
    let plugin = Arc::new(ScriptedPlugin::new(
        provider_config(),
        Secret::new("colab-key".to_owned()),
    ));
    let descriptor = plugin.descriptor();
    assert!(!descriptor.supports_price);
    assert!(!descriptor.supports_balance);
    let client = media_client(plugin, Sink::new());
    let price = client
        .price(
            PriceRequest::new(PROVIDER_ID, "qwen-image"),
            CancellationToken::new(),
        )
        .await
        .expect("price query");
    assert_eq!(price, None);
    let error = client
        .balance(PROVIDER_ID, CancellationToken::new())
        .await
        .expect_err("balance is unsupported");
    assert_eq!(error.code(), "providers.unsupported");
}

#[tokio::test]
async fn retryable_poll_errors_are_retried() {
    let sink = Sink::new();
    let plugin = Arc::new(
        ScriptedPlugin::new(provider_config(), Secret::new("colab-key".to_owned())).with_polls(
            vec![
                Err(ProviderError::Network {
                    message: "transient poll failure".to_owned(),
                }),
                Ok(MediaPoll::Complete(vec![png_asset(0)])),
            ],
        ),
    );
    let client = media_client(plugin.clone(), sink);
    let events = client
        .generate(TaskId::new(), image_request(), CancellationToken::new())
        .collect::<Vec<_>>()
        .await;
    assert_eq!(plugin.call_count("resume"), 2);
    assert!(matches!(
        events.last(),
        Some(TaskEvent::Succeeded { output, .. }) if output.len() == 1
    ));
}

#[tokio::test]
async fn legacy_task_data_maps_job_id_and_kind() {
    let sink = Sink::new();
    let plugin = Arc::new(
        ScriptedPlugin::new(provider_config(), Secret::new("colab-key".to_owned()))
            .with_polls(vec![Ok(MediaPoll::Complete(vec![mp4_asset(0)]))]),
    );
    let client = media_client(plugin.clone(), sink);
    let mut checkpoint = MediaCheckpoint::prepared(PROVIDER_ID, "", "");
    checkpoint.version = 0;
    checkpoint.stage = None;
    checkpoint.extra.insert(
        "providerData".to_owned(),
        serde_json::json!({ "jobId": "job-legacy", "kind": "video" }),
    );
    let events = client
        .resume(
            TaskId::new(),
            checkpoint,
            BTreeSet::new(),
            CancellationToken::new(),
        )
        .collect::<Vec<_>>()
        .await;
    assert!(matches!(
        events.last(),
        Some(TaskEvent::Succeeded { output, .. }) if output.len() == 1
    ));
    assert_eq!(plugin.call_count("generate"), 0);
    let input = plugin
        .resume_inputs()
        .into_iter()
        .next()
        .expect("resume input");
    assert_eq!(input.remote_id.as_deref(), Some("job-legacy"));
    assert_eq!(
        input.extra.get("kind"),
        Some(&Value::String("video".to_owned()))
    );
}
