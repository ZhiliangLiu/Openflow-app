use futures::StreamExt;
use futures::future::BoxFuture;
use logging::Secret;
use providers::*;
use std::sync::{Arc, Mutex};
use types::{TaskEvent, TaskId};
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

fn media_client(registry: ProviderRegistry, sink: Arc<Sink>) -> MediaClient {
    MediaClient::new(registry, sink)
        .unwrap()
        .with_loopback_downloads_for_tests()
}

async fn collect(
    stream: futures::stream::BoxStream<'static, TaskEvent<Vec<GeneratedMedia>>>,
) -> Vec<TaskEvent<Vec<GeneratedMedia>>> {
    stream.collect().await
}

fn template_document(server: &MockServer) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({
        "version": 1,
        "id": "example",
        "label": "Example",
        "baseUrl": format!("{}/", server.uri()),
        "authentication": { "type": "bearer" },
        "models": [{ "id": "image-1", "label": "Image", "type": "image" }],
        "operations": {
            "image": {
                "generate": {
                    "request": {
                        "method": "POST",
                        "path": "images",
                        "json": {
                            "model": { "from": "/model" },
                            "prompt": { "from": "/prompt" }
                        }
                    },
                    "response": {
                        "type": "sync",
                        "assets": "/output",
                        "assetUrl": "/url",
                        "assetMimeType": "/mime"
                    }
                }
            }
        }
    }))
    .unwrap()
}

#[tokio::test]
async fn template_sync_generation_downloads_asset() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/images"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "output": [{ "url": format!("{}/image.png", server.uri()), "mime": "image/png" }]
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/image.png"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "image/png")
                .set_body_bytes(vec![4, 5, 6]),
        )
        .mount(&server)
        .await;
    let mut registry = ProviderRegistry::new();
    registry
        .register_template(
            MediaProviderConfig::new("example", "template-1"),
            &template_document(&server),
            Secret::new("key".to_owned()),
        )
        .unwrap();
    let sink = Sink::new();
    let client = media_client(registry, sink);
    let events = collect(client.generate(
        TaskId::new(),
        MediaRequest::Image(ImageRequest::new(
            MediaSelection::new("example", "image-1"),
            "fixture",
        )),
        CancellationToken::new(),
    ))
    .await;
    assert!(matches!(
        events.last(),
        Some(TaskEvent::Succeeded { output, .. })
            if output[0].source == MediaSource::Bytes(vec![4, 5, 6])
    ));
}

#[tokio::test]
async fn template_async_poll_resumes_and_reports_identity() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/tasks"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "task": { "id": "job-1" }
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/tasks/job-1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "status": "done",
            "output": [{ "url": format!("{}/result.png", server.uri()) }]
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/result.png"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![7]))
        .mount(&server)
        .await;
    let document = serde_json::json!({
        "version": 1,
        "id": "example",
        "baseUrl": format!("{}/", server.uri()),
        "authentication": { "type": "bearer" },
        "models": [{ "id": "image-1", "label": "Image", "type": "image" }],
        "operations": {
            "image": {
                "generate": {
                    "request": { "method": "POST", "path": "tasks" },
                    "response": {
                        "type": "async",
                        "remoteId": "/task/id",
                        "poll": {
                            "request": { "method": "GET", "path": "tasks/{remoteId}" },
                            "status": "/status",
                            "pending": ["running"],
                            "succeeded": ["done"],
                            "failed": ["failed"],
                            "assets": "/output",
                            "assetUrl": "/url",
                            "assetMimeType": "/mime"
                        }
                    }
                }
            }
        }
    });
    let mut registry = ProviderRegistry::new();
    registry
        .register_template(
            MediaProviderConfig::new("example", "template-1"),
            &serde_json::to_vec(&document).unwrap(),
            Secret::new("key".to_owned()),
        )
        .unwrap();
    let sink = Sink::new();
    let client = media_client(registry, sink.clone());
    let events = collect(client.generate(
        TaskId::new(),
        MediaRequest::Image(ImageRequest::new(
            MediaSelection::new("example", "image-1"),
            "fixture",
        )),
        CancellationToken::new(),
    ))
    .await;
    assert!(matches!(
        events.last(),
        Some(TaskEvent::Succeeded { output, .. })
            if output[0].source == MediaSource::Bytes(vec![7])
    ));
    assert!(
        sink.checkpoints
            .lock()
            .unwrap()
            .iter()
            .any(|checkpoint| checkpoint.provider_data.is_some())
    );
}

#[tokio::test]
async fn template_price_and_balance_map_optional_fields() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/price"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "quote": { "price": "¥2", "tips": "unit", "total": 2.0 }
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/balance"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": { "balance": 12.5, "unit": "CNY", "key": null }
        })))
        .mount(&server)
        .await;
    let document = serde_json::json!({
        "version": 1,
        "id": "example",
        "baseUrl": format!("{}/", server.uri()),
        "authentication": { "type": "none" },
        "models": [{ "id": "image-1", "label": "Image", "type": "image" }],
        "operations": {
            "image": {
                "generate": {
                    "request": { "method": "POST", "path": "images", "json": {} },
                    "response": { "type": "sync", "assets": "/output", "assetUrl": "/url" }
                },
                "price": {
                    "request": { "method": "POST", "path": "price" },
                    "response": {
                        "price": "/quote/price",
                        "tips": "/quote/tips",
                        "totalAmount": "/quote/total"
                    }
                }
            }
        },
        "balance": {
            "request": { "method": "GET", "path": "balance" },
            "response": {
                "balance": "/data/balance",
                "unit": "/data/unit",
                "keyBalance": "/data/key"
            }
        }
    });
    let mut registry = ProviderRegistry::new();
    registry
        .register_template(
            MediaProviderConfig::new("example", "template-1"),
            &serde_json::to_vec(&document).unwrap(),
            Secret::new("key".to_owned()),
        )
        .unwrap();
    let sink = Sink::new();
    let client = media_client(registry, sink);
    let mut price_request = PriceRequest::new("example", "image-1");
    price_request.kind = Some(MediaType::Image);
    let price = client
        .price(price_request, CancellationToken::new())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(price.price, "¥2");
    assert_eq!(price.total_amount, Some(2.0));
    let balance = client
        .balance("example", CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(balance.balance, 12.5);
    assert!(matches!(balance.key_balance, KeyBalance::Unlimited));
}

#[tokio::test]
async fn template_rejects_duplicate_models_and_unsafe_paths() {
    let document = serde_json::json!({
        "version": 1,
        "id": "example",
        "baseUrl": "https://example.invalid/",
        "authentication": { "type": "none" },
        "models": [
            { "id": "same", "label": "A", "type": "image" },
            { "id": "same", "label": "B", "type": "image" }
        ],
        "operations": {
            "image": {
                "generate": {
                    "request": { "method": "POST", "path": "images" },
                    "response": { "type": "sync", "assets": "/output", "assetUrl": "/url" }
                }
            }
        }
    });
    let mut registry = ProviderRegistry::new();
    assert!(matches!(
        registry.register_template(
            MediaProviderConfig::new("example", "rev"),
            &serde_json::to_vec(&document).unwrap(),
            Secret::new("key".to_owned())
        ),
        Err(ProviderError::InvalidConfig { .. })
    ));

    let mut document = document;
    document["models"] =
        serde_json::json!([{ "id": "image-1", "label": "Image", "type": "image" }]);
    document["operations"]["image"]["generate"]["request"]["path"] = serde_json::json!("../etc");
    let mut registry = ProviderRegistry::new();
    assert!(matches!(
        registry.register_template(
            MediaProviderConfig::new("example", "rev"),
            &serde_json::to_vec(&document).unwrap(),
            Secret::new("key".to_owned())
        ),
        Err(ProviderError::InvalidConfig { .. })
    ));
}

fn volcengine_registry(server: &MockServer) -> ProviderRegistry {
    let settings = serde_json::json!({
        "baseUrl": format!("{}/api/v3/", server.uri())
    });
    let config = MediaProviderConfig::new("volcengine", "volc-1")
        .with_settings(settings.as_object().unwrap().clone());
    let mut registry = ProviderRegistry::new();
    registry
        .register_builtin(config, Secret::new("key".to_owned()))
        .unwrap();
    registry
}

#[tokio::test]
async fn volcengine_seedream_is_sync_and_downloads_url() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/v3/images/generations"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": [{ "url": format!("{}/image.png", server.uri()) }]
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/image.png"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![1, 2]))
        .mount(&server)
        .await;
    let sink = Sink::new();
    let client = media_client(volcengine_registry(&server), sink);
    let events = collect(client.generate(
        TaskId::new(),
        MediaRequest::Image(ImageRequest::new(
            MediaSelection::new("volcengine", "doubao-seedream-5-5-261028"),
            "fixture",
        )),
        CancellationToken::new(),
    ))
    .await;
    assert!(matches!(
        events.last(),
        Some(TaskEvent::Succeeded { output, .. })
            if output[0].source == MediaSource::Bytes(vec![1, 2])
    ));
}

#[tokio::test]
async fn volcengine_seedance_submits_polls_and_cancels() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/v3/contents/generations/tasks"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "task-1"
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/contents/generations/tasks/task-1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "status": "succeeded",
            "content": { "video_url": format!("{}/video.mp4", server.uri()) }
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/video.mp4"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![3, 4]))
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/api/v3/contents/generations/tasks/task-1"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&server)
        .await;
    let sink = Sink::new();
    let client = media_client(volcengine_registry(&server), sink);
    let events = collect(client.generate(
        TaskId::new(),
        MediaRequest::Video(VideoRequest::new(
            MediaSelection::new("volcengine", "doubao-seedance-2-5-260628"),
            "fixture",
        )),
        CancellationToken::new(),
    ))
    .await;
    assert!(matches!(
        events.last(),
        Some(TaskEvent::Succeeded { output, .. })
            if output[0].source == MediaSource::Bytes(vec![3, 4])
    ));
}

#[tokio::test]
async fn volcengine_keeps_polling_after_acceptance_checkpoint_failure() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/v3/contents/generations/tasks"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "task-1"
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/contents/generations/tasks/task-1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "status": "succeeded",
            "content": { "video_url": format!("{}/video.mp4", server.uri()) }
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/video.mp4"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![3, 4]))
        .mount(&server)
        .await;
    let sink = Sink::failing(SubmissionStage::Accepted);
    let client = media_client(volcengine_registry(&server), sink);
    let events = collect(client.generate(
        TaskId::new(),
        MediaRequest::Video(VideoRequest::new(
            MediaSelection::new("volcengine", "doubao-seedance-2-5-260628"),
            "fixture",
        )),
        CancellationToken::new(),
    ))
    .await;
    assert!(matches!(events.last(), Some(TaskEvent::Succeeded { .. })));
    let deletes = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|request| request.method == wiremock::http::Method::DELETE)
        .count();
    assert_eq!(deletes, 0);
}
