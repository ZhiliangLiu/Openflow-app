use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::future::BoxFuture;
use logging::Secret;
use providers::*;
use serde_json::{Value, json};
use tokio::sync::Notify;
use types::{CancellationToken, TaskId};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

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

struct Sequence {
    responses: Mutex<Vec<ResponseTemplate>>,
    calls: AtomicUsize,
}

impl Sequence {
    fn new(responses: Vec<ResponseTemplate>) -> Arc<Self> {
        Arc::new(Self {
            responses: Mutex::new(responses),
            calls: AtomicUsize::new(0),
        })
    }

    fn next(&self) -> ResponseTemplate {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let mut responses = self.responses.lock().unwrap();
        if responses.len() > 1 {
            responses.remove(0)
        } else {
            responses[0].clone()
        }
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

fn client(document: &Value) -> MediaClient {
    let mut registry = ProviderRegistry::new();
    registry
        .register_template(
            MediaProviderConfig::new("example", "revision-1"),
            &serde_json::to_vec(document).unwrap(),
            Secret::new("key".to_owned()),
        )
        .unwrap();
    MediaClient::new(registry, Arc::new(Sink)).unwrap()
}

fn base_document(base_url: &str) -> Value {
    json!({
        "version": 1,
        "id": "example",
        "label": "Example",
        "baseUrl": base_url,
        "authentication": { "type": "bearer" },
        "models": [{ "id": "image-1", "label": "Image", "type": "image" }],
        "operations": {
            "image": {
                "generate": {
                    "request": {
                        "method": "POST",
                        "path": "images",
                        "json": { "prompt": { "from": "/prompt" } }
                    },
                    "response": {
                        "type": "sync",
                        "assets": "/output",
                        "assetUrl": "/url"
                    }
                }
            }
        }
    })
}

fn readonly_document(server: &MockServer) -> Value {
    json!({
        "version": 1,
        "id": "example",
        "label": "Example",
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
                    "response": { "price": "/quote/price", "tips": "/quote/tips" }
                }
            }
        },
        "balance": {
            "request": { "method": "GET", "path": "balance" },
            "response": { "balance": "/data/balance", "unit": "/data/unit" }
        }
    })
}

fn assert_rejected(document: &Value, field: &str) {
    let mut registry = ProviderRegistry::new();
    let result = registry.register_template(
        MediaProviderConfig::new("example", "revision-1"),
        &serde_json::to_vec(document).unwrap(),
        Secret::new("key".to_owned()),
    );
    match result {
        Err(ProviderError::InvalidConfig { message }) => {
            assert!(
                message.contains(field),
                "expected the error to name {field}, got {message}"
            );
        }
        other => panic!("expected InvalidConfig, got {other:?}"),
    }
}

fn price_request() -> PriceRequest {
    let mut request = PriceRequest::new("example", "image-1");
    request.kind = Some(MediaType::Image);
    request
}

async fn mount_price(server: &MockServer, sequence: &Arc<Sequence>) {
    let responder = sequence.clone();
    Mock::given(method("POST"))
        .and(path("/price"))
        .respond_with(move |_request: &Request| responder.next())
        .mount(server)
        .await;
}

async fn mount_balance(server: &MockServer, sequence: &Arc<Sequence>) {
    let responder = sequence.clone();
    Mock::given(method("GET"))
        .and(path("/balance"))
        .respond_with(move |_request: &Request| responder.next())
        .mount(server)
        .await;
}

fn price_success() -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({
        "quote": { "price": "2.00", "tips": "per image" }
    }))
}

fn balance_success() -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({
        "data": { "balance": 12.5, "unit": "CNY" }
    }))
}

fn server_error() -> ResponseTemplate {
    ResponseTemplate::new(503)
}

#[test]
fn multipart_submission_is_rejected() {
    let mut document = base_document("https://example.invalid/");
    document["operations"]["image"]["generate"]["request"]["multipart"] =
        json!({ "prompt": { "from": "/prompt" } });
    assert_rejected(&document, "multipart");
}

#[test]
fn non_json_submission_body_is_rejected() {
    let mut document = base_document("https://example.invalid/");
    document["operations"]["image"]["generate"]["request"]["body"] =
        json!({ "prompt": { "from": "/prompt" } });
    assert_rejected(&document, "body");
}

#[test]
fn expression_mapping_is_rejected() {
    let mut document = base_document("https://example.invalid/");
    document["operations"]["image"]["generate"]["request"]["json"] =
        json!({ "prompt": { "expression": "/prompt" } });
    assert_rejected(&document, "expression");
}

#[test]
fn concatenation_mapping_is_rejected() {
    let mut document = base_document("https://example.invalid/");
    document["operations"]["image"]["generate"]["request"]["json"] =
        json!({ "prompt": { "concat": [{ "from": "/prompt" }, { "const": "!" }] } });
    assert_rejected(&document, "concat");
}

#[test]
fn post_poll_is_rejected() {
    let mut document = base_document("https://example.invalid/");
    document["operations"]["image"]["generate"]["response"] = json!({
        "type": "async",
        "remoteId": "/id",
        "poll": {
            "request": { "method": "POST", "path": "tasks/{remoteId}" },
            "status": "/status",
            "pending": ["running"],
            "succeeded": ["done"],
            "failed": ["failed"],
            "assets": "/output",
            "assetUrl": "/url"
        }
    });
    assert_rejected(&document, "poll.request.method");
}

#[test]
fn remote_model_mapping_is_rejected() {
    let mut document = base_document("https://example.invalid/");
    document["models"] = json!({ "request": { "path": "models" } });
    assert_rejected(&document, "models");

    let mut document = base_document("https://example.invalid/");
    document["modelsUrl"] = json!("https://example.invalid/models");
    assert_rejected(&document, "modelsUrl");
}

#[test]
fn token_refresh_fields_are_rejected() {
    let mut document = base_document("https://example.invalid/");
    document["authentication"]["refreshToken"] = json!("refresh");
    assert_rejected(&document, "refreshToken");

    let mut document = base_document("https://example.invalid/");
    document["refreshUrl"] = json!("https://example.invalid/token");
    assert_rejected(&document, "refreshUrl");
}

#[test]
fn unknown_authentication_type_is_rejected() {
    let mut document = base_document("https://example.invalid/");
    document["authentication"] = json!({ "type": "oauth" });
    assert_rejected(&document, "authentication.type");
}

#[tokio::test]
async fn price_returns_first_success() {
    let server = MockServer::start().await;
    let sequence = Sequence::new(vec![price_success()]);
    mount_price(&server, &sequence).await;
    let client = client(&readonly_document(&server));
    let price = client
        .price(price_request(), CancellationToken::new())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(price.price, "2.00");
    assert_eq!(price.tips, "per image");
    assert_eq!(sequence.calls(), 1);
}

#[tokio::test]
async fn price_succeeds_after_two_retries() {
    let server = MockServer::start().await;
    let sequence = Sequence::new(vec![server_error(), server_error(), price_success()]);
    mount_price(&server, &sequence).await;
    let client = client(&readonly_document(&server));
    let price = client
        .price(price_request(), CancellationToken::new())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(price.price, "2.00");
    assert_eq!(sequence.calls(), 3);
}

#[tokio::test]
async fn price_stops_after_two_retries() {
    let server = MockServer::start().await;
    let sequence = Sequence::new(vec![server_error()]);
    mount_price(&server, &sequence).await;
    let client = client(&readonly_document(&server));
    let result = client
        .price(price_request(), CancellationToken::new())
        .await;
    assert!(matches!(result, Err(ProviderError::Server { status: 503 })));
    assert_eq!(sequence.calls(), 3);
}

#[tokio::test]
async fn price_cancellation_stops_retries() {
    let server = MockServer::start().await;
    let sequence = Sequence::new(vec![server_error()]);
    mount_price(&server, &sequence).await;
    let client = client(&readonly_document(&server));
    let cancel = CancellationToken::new();
    let task = {
        let client = client.clone();
        let cancel = cancel.clone();
        tokio::spawn(async move { client.price(price_request(), cancel).await })
    };
    tokio::time::sleep(Duration::from_millis(100)).await;
    cancel.cancel();
    let result = task.await.unwrap();
    assert!(matches!(result, Err(ProviderError::Cancelled)));
    assert!(sequence.calls() <= 3);
}

#[tokio::test]
async fn price_retry_after_beyond_deadline_is_not_awaited() {
    let server = MockServer::start().await;
    let sequence = Sequence::new(vec![
        ResponseTemplate::new(429).insert_header("retry-after", "60"),
    ]);
    mount_price(&server, &sequence).await;
    let client = client(&readonly_document(&server));
    let result = client
        .price(price_request(), CancellationToken::new())
        .await;
    assert!(matches!(
        result,
        Err(ProviderError::RateLimited {
            retry_after_seconds: Some(60)
        })
    ));
    assert_eq!(sequence.calls(), 1);
}

#[tokio::test]
async fn balance_returns_first_success() {
    let server = MockServer::start().await;
    let sequence = Sequence::new(vec![balance_success()]);
    mount_balance(&server, &sequence).await;
    let client = client(&readonly_document(&server));
    let balance = client
        .balance("example", CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(balance.balance, 12.5);
    assert_eq!(balance.unit, "CNY");
    assert_eq!(sequence.calls(), 1);
}

#[tokio::test]
async fn balance_succeeds_after_two_retries() {
    let server = MockServer::start().await;
    let sequence = Sequence::new(vec![server_error(), server_error(), balance_success()]);
    mount_balance(&server, &sequence).await;
    let client = client(&readonly_document(&server));
    let balance = client
        .balance("example", CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(balance.balance, 12.5);
    assert_eq!(sequence.calls(), 3);
}

#[tokio::test]
async fn balance_stops_after_two_retries() {
    let server = MockServer::start().await;
    let sequence = Sequence::new(vec![server_error()]);
    mount_balance(&server, &sequence).await;
    let client = client(&readonly_document(&server));
    let result = client.balance("example", CancellationToken::new()).await;
    assert!(matches!(result, Err(ProviderError::Server { status: 503 })));
    assert_eq!(sequence.calls(), 3);
}

#[tokio::test]
async fn balance_cancellation_stops_retries() {
    let server = MockServer::start().await;
    let sequence = Sequence::new(vec![server_error()]);
    mount_balance(&server, &sequence).await;
    let client = client(&readonly_document(&server));
    let cancel = CancellationToken::new();
    let task = {
        let client = client.clone();
        let cancel = cancel.clone();
        tokio::spawn(async move { client.balance("example", cancel).await })
    };
    tokio::time::sleep(Duration::from_millis(100)).await;
    cancel.cancel();
    let result = task.await.unwrap();
    assert!(matches!(result, Err(ProviderError::Cancelled)));
    assert!(sequence.calls() <= 3);
}

#[tokio::test]
async fn balance_retry_after_beyond_deadline_is_not_awaited() {
    let server = MockServer::start().await;
    let sequence = Sequence::new(vec![
        ResponseTemplate::new(429).insert_header("retry-after", "60"),
    ]);
    mount_balance(&server, &sequence).await;
    let client = client(&readonly_document(&server));
    let result = client.balance("example", CancellationToken::new()).await;
    assert!(matches!(
        result,
        Err(ProviderError::RateLimited {
            retry_after_seconds: Some(60)
        })
    ));
    assert_eq!(sequence.calls(), 1);
}

#[tokio::test]
async fn price_deadline_exhaustion_times_out_slow_response() {
    let server = MockServer::start().await;
    let arrived = Arc::new(Notify::new());
    let calls = Arc::new(AtomicUsize::new(0));
    {
        let arrived = arrived.clone();
        let calls = calls.clone();
        Mock::given(method("POST"))
            .and(path("/price"))
            .respond_with(move |_request: &Request| {
                calls.fetch_add(1, Ordering::SeqCst);
                arrived.notify_one();
                price_success().set_delay(Duration::from_secs(60))
            })
            .mount(&server)
            .await;
    }
    let client = client(&readonly_document(&server));
    let task = tokio::spawn(async move {
        client
            .price(price_request(), CancellationToken::new())
            .await
    });
    arrived.notified().await;
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(9)).await;
    let result = task.await.unwrap();
    assert!(matches!(result, Err(ProviderError::Network { .. })));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn balance_deadline_exhaustion_times_out_slow_response() {
    let server = MockServer::start().await;
    let arrived = Arc::new(Notify::new());
    let calls = Arc::new(AtomicUsize::new(0));
    {
        let arrived = arrived.clone();
        let calls = calls.clone();
        Mock::given(method("GET"))
            .and(path("/balance"))
            .respond_with(move |_request: &Request| {
                calls.fetch_add(1, Ordering::SeqCst);
                arrived.notify_one();
                balance_success().set_delay(Duration::from_secs(60))
            })
            .mount(&server)
            .await;
    }
    let client = client(&readonly_document(&server));
    let task =
        tokio::spawn(async move { client.balance("example", CancellationToken::new()).await });
    arrived.notified().await;
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(21)).await;
    let result = task.await.unwrap();
    assert!(matches!(result, Err(ProviderError::Network { .. })));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn not_found_and_conflict_are_not_retried() {
    for status in [404, 409] {
        let server = MockServer::start().await;
        let sequence = Sequence::new(vec![ResponseTemplate::new(status)]);
        mount_price(&server, &sequence).await;
        let client = client(&readonly_document(&server));
        let result = client
            .price(price_request(), CancellationToken::new())
            .await;
        assert!(matches!(result, Err(ProviderError::BadResponse { .. })));
        assert_eq!(sequence.calls(), 1);
    }
}
