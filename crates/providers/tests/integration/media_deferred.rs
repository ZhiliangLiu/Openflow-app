use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt;
use futures::future::BoxFuture;
use providers::*;
use types::{CancellationToken, TaskEvent, TaskId};

struct Sink;

impl TaskCheckpointSink for Sink {
    fn save<'a>(
        &'a self,
        _task_id: &'a TaskId,
        _checkpoint: &'a MediaCheckpoint,
    ) -> BoxFuture<'a, Result<(), ProviderError>> {
        Box::pin(async { Ok(()) })
    }
}

struct DelayAdapter {
    descriptor: ProviderDescriptor,
    delay: Duration,
    assets: Vec<GeneratedMedia>,
}

impl DelayAdapter {
    fn new(delay: Duration, generate: Duration) -> Arc<Self> {
        let mut descriptor = ProviderDescriptor::new("fake", "Fake", "1");
        descriptor.models = vec![ProviderModel::new(
            "image",
            "Image",
            ProviderModelType::Image,
        )];
        descriptor.timeouts = MediaTimeouts::new(
            Duration::from_secs(1),
            Duration::from_secs(60),
            Duration::from_secs(1),
        )
        .with_generate(generate);
        Arc::new(Self {
            descriptor,
            delay,
            assets: vec![GeneratedMedia::new(
                0,
                MediaType::Image,
                MediaSource::Bytes(vec![1, 2, 3]),
                "image/png",
            )],
        })
    }
}

impl MediaProviderPlugin for DelayAdapter {
    fn descriptor(&self) -> ProviderDescriptor {
        self.descriptor.clone()
    }

    fn parameter_schema(&self, model_id: &str) -> Option<ModelParameterSchema> {
        (model_id == "image").then(|| {
            ModelParameterSchema::new("fake", model_id, "fake", MediaType::Image)
        })
    }

    fn adapter_identity(&self) -> &str {
        "fake-1"
    }

    fn generate(
        &self,
        _request: MediaRequest,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<MediaSubmission, ProviderError>> {
        let delay = self.delay;
        let assets = self.assets.clone();
        Box::pin(async move {
            tokio::time::sleep(delay).await;
            Ok(MediaSubmission::Complete(assets))
        })
    }

    fn resume(
        &self,
        _data: ProviderTaskData,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<MediaPoll, ProviderError>> {
        Box::pin(async { Ok(MediaPoll::Failed(ProviderError::task_failed("unused"))) })
    }

    fn cancel(
        &self,
        _data: ProviderTaskData,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<MediaCancel, ProviderError>> {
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
        Box::pin(async { Ok(ProviderBalance::new(0.0, "USD", KeyBalance::Unavailable)) })
    }
}

fn client(adapter: Arc<DelayAdapter>) -> MediaClient {
    let mut registry = ProviderRegistry::new();
    registry
        .register_plugin(MediaProviderConfig::new("fake", "fake-1"), adapter)
        .unwrap();
    MediaClient::new(registry, Arc::new(Sink))
        .unwrap()
        .with_loopback_downloads_for_tests()
}

fn request() -> MediaRequest {
    MediaRequest::Image(ImageRequest::new(
        MediaSelection::new("fake", "image"),
        "fixture",
    ))
}

#[tokio::test]
async fn long_generation_uses_the_generate_budget_beyond_submit() {
    let adapter = DelayAdapter::new(Duration::from_millis(150), Duration::from_secs(2));
    let events: Vec<_> = client(adapter)
        .generate(TaskId::new(), request(), CancellationToken::new())
        .collect()
        .await;
    assert!(
        events
            .iter()
            .any(|event| matches!(event, TaskEvent::Succeeded { .. })),
        "{events:?}"
    );
}

#[tokio::test]
async fn a_generate_timeout_keeps_the_task_result_unknown() {
    let adapter = DelayAdapter::new(Duration::from_millis(300), Duration::from_millis(50));
    let events: Vec<_> = client(adapter)
        .generate(TaskId::new(), request(), CancellationToken::new())
        .collect()
        .await;
    assert!(
        events.iter().any(|event| matches!(
            event,
            TaskEvent::ResultUnknown { error, .. }
                if error.code().as_str() == "providers.result_unknown"
        )),
        "{events:?}"
    );
}

#[test]
fn generate_budget_adds_readiness_to_generate() {
    let timeouts = MediaTimeouts::new(
        Duration::from_secs(1),
        Duration::from_secs(60),
        Duration::from_secs(1),
    )
    .with_generate(Duration::from_secs(20))
    .with_readiness(Duration::from_secs(1800));
    assert_eq!(timeouts.generate_budget(), Duration::from_secs(1820));
}
