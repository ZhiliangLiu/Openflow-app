use std::sync::{Arc, Mutex};

use futures::future::BoxFuture;
use logging::Secret;
use providers::*;
use serde_json::{Value, json};
use sha2::Digest;
use url::Url;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[derive(Default)]
struct MemoryCache {
    entries: Mutex<Vec<(FileCacheKey, CachedFile)>>,
}

impl MemoryCache {
    fn new() -> Self {
        Self::default()
    }

    fn seed(&self, provider_id: &str, bytes: &[u8], file: CachedFile) {
        if let Ok(mut entries) = self.entries.lock() {
            entries.push((FileCacheKey::new(provider_id, sha256_hex(bytes)), file));
        }
    }

    fn cached(&self, provider_id: &str, bytes: &[u8]) -> Option<CachedFile> {
        let key = FileCacheKey::new(provider_id, sha256_hex(bytes));
        self.entries
            .lock()
            .ok()?
            .iter()
            .find(|(candidate, _)| candidate == &key)
            .map(|(_, file)| file.clone())
    }
}

impl FileCache for MemoryCache {
    fn get<'a>(&'a self, key: &'a FileCacheKey) -> BoxFuture<'a, Option<CachedFile>> {
        Box::pin(async move {
            self.entries
                .lock()
                .ok()?
                .iter()
                .find(|(candidate, _)| candidate == key)
                .map(|(_, file)| file.clone())
        })
    }

    fn put<'a>(&'a self, key: &'a FileCacheKey, file: CachedFile) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if let Ok(mut entries) = self.entries.lock() {
                entries.push((key.clone(), file));
            }
        })
    }

    fn remove<'a>(&'a self, key: &'a FileCacheKey) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if let Ok(mut entries) = self.entries.lock() {
                entries.retain(|(candidate, _)| candidate != key);
            }
        })
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    sha2::Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn now_seconds() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

async fn deepseek_client(server: &MockServer, protocol: Protocol) -> TextClient {
    let base = format!("{}/v1", server.uri());
    let config = ProviderConfig::new("deepseek", Url::parse(&base).unwrap(), protocol)
        .with_label("DeepSeek")
        .with_models(vec![ModelConfig::new("deepseek-chat", "DeepSeek")]);
    TextClient::new(config, Secret::new("fixture-key".to_owned()))
        .unwrap()
        .with_loopback_deepseek_for_tests()
}

fn image_request(model: &str, bytes: &[u8]) -> TextRequest {
    TextRequest::new(
        model,
        vec![Message::new(
            MessageRole::User,
            vec![MessageBlock::image(MediaInput::bytes(
                "image/png",
                bytes.to_vec(),
            ))],
        )],
    )
}

fn upload_response(file_id: &str) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({
        "id": file_id,
        "expires_at": now_seconds() + 7 * 24 * 60 * 60
    }))
}

fn stream_response() -> ResponseTemplate {
    ResponseTemplate::new(200).insert_header("content-type", "text/event-stream")
}

fn model_body(requests: &[wiremock::Request], path: &str) -> Value {
    let request = requests
        .iter()
        .find(|request| request.url.path() == path)
        .unwrap();
    serde_json::from_slice(&request.body).unwrap()
}

#[tokio::test]
async fn chat_uploads_images_and_references_the_file_id() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/files"))
        .respond_with(upload_response("file_chat"))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(stream_response())
        .mount(&server)
        .await;
    let client = deepseek_client(&server, Protocol::OpenAiCompletions).await;
    let stream = client
        .stream(
            image_request("deepseek-chat", b"image-bytes"),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    drop(stream);
    let requests = server.received_requests().await.unwrap();
    let upload = requests
        .iter()
        .find(|request| request.url.path() == "/files")
        .unwrap();
    assert_eq!(
        upload
            .headers
            .get("connection")
            .and_then(|value| value.to_str().ok()),
        Some("close")
    );
    assert_eq!(
        upload
            .headers
            .get("authorization")
            .and_then(|value| value.to_str().ok()),
        Some("Bearer fixture-key")
    );
    let upload_body = String::from_utf8_lossy(&upload.body);
    assert!(upload_body.contains("name=\"purpose\""));
    assert!(upload_body.contains("user_data"));
    assert!(upload_body.contains("name=\"expires_after[anchor]\""));
    assert!(upload_body.contains("created_at"));
    assert!(upload_body.contains("name=\"expires_after[seconds]\""));
    assert!(upload_body.contains("604800"));
    let digest = sha256_hex(b"image-bytes");
    assert!(upload_body.contains(&format!("openflow-{}.png", &digest[..16])));
    let body = model_body(&requests, "/v1/chat/completions");
    assert_eq!(
        body["messages"][0]["content"],
        json!([{ "type": "file", "file_id": "file_chat" }])
    );
}

#[tokio::test]
async fn responses_uploads_images_and_references_the_file_id() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/files"))
        .respond_with(upload_response("file_responses"))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/responses"))
        .respond_with(stream_response())
        .mount(&server)
        .await;
    let client = deepseek_client(&server, Protocol::OpenAiResponses).await;
    let stream = client
        .stream(
            image_request("deepseek-chat", b"image-bytes"),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    drop(stream);
    let requests = server.received_requests().await.unwrap();
    let body = model_body(&requests, "/v1/responses");
    assert_eq!(
        body["input"][0]["content"],
        json!([{ "type": "input_image", "file_id": "file_responses" }])
    );
}

#[tokio::test]
async fn anthropic_uploads_images_and_merges_the_files_beta_header() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/files"))
        .respond_with(upload_response("file_anthropic"))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(stream_response())
        .mount(&server)
        .await;
    let base = format!("{}/v1", server.uri());
    let config = ProviderConfig::new(
        "deepseek",
        Url::parse(&base).unwrap(),
        Protocol::AnthropicMessages,
    )
    .with_label("DeepSeek")
    .with_models(vec![ModelConfig::new("deepseek-chat", "DeepSeek")])
    .with_headers(vec![(
        "anthropic-beta".to_owned(),
        "custom-beta".to_owned(),
    )]);
    let client = TextClient::new(config, Secret::new("fixture-key".to_owned()))
        .unwrap()
        .with_loopback_deepseek_for_tests();
    let stream = client
        .stream(
            image_request("deepseek-chat", b"image-bytes"),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    drop(stream);
    let requests = server.received_requests().await.unwrap();
    let body = model_body(&requests, "/v1/messages");
    assert_eq!(
        body["messages"][0]["content"],
        json!([{
            "type": "image",
            "source": { "type": "file", "file_id": "file_anthropic" }
        }])
    );
    let request = requests
        .iter()
        .find(|request| request.url.path() == "/v1/messages")
        .unwrap();
    let beta = request
        .headers
        .get("anthropic-beta")
        .and_then(|value| value.to_str().ok())
        .unwrap();
    assert!(beta.contains("custom-beta"));
    assert!(beta.contains("files-api-2025-04-14"));
}

#[tokio::test]
async fn cached_file_ids_are_reused_without_uploading() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(stream_response())
        .mount(&server)
        .await;
    let cache = Arc::new(MemoryCache::new());
    cache.seed(
        "deepseek",
        b"image-bytes",
        CachedFile::new("file_cached", now_seconds() + 7 * 24 * 60 * 60),
    );
    let client = deepseek_client(&server, Protocol::OpenAiCompletions)
        .await
        .with_file_cache(cache);
    let stream = client
        .stream(
            image_request("deepseek-chat", b"image-bytes"),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    drop(stream);
    let requests = server.received_requests().await.unwrap();
    assert!(
        requests
            .iter()
            .all(|request| request.url.path() != "/files")
    );
    let body = model_body(&requests, "/v1/chat/completions");
    assert_eq!(
        body["messages"][0]["content"],
        json!([{ "type": "file", "file_id": "file_cached" }])
    );
}

#[tokio::test]
async fn cached_file_ids_close_to_expiry_are_uploaded_again() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/files"))
        .respond_with(upload_response("file_fresh"))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(stream_response())
        .mount(&server)
        .await;
    let cache = Arc::new(MemoryCache::new());
    cache.seed(
        "deepseek",
        b"image-bytes",
        CachedFile::new("file_expiring", now_seconds() + 600),
    );
    let client = deepseek_client(&server, Protocol::OpenAiCompletions)
        .await
        .with_file_cache(cache);
    let stream = client
        .stream(
            image_request("deepseek-chat", b"image-bytes"),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    drop(stream);
    let requests = server.received_requests().await.unwrap();
    assert!(
        requests
            .iter()
            .any(|request| request.url.path() == "/files")
    );
    let body = model_body(&requests, "/v1/chat/completions");
    assert_eq!(
        body["messages"][0]["content"],
        json!([{ "type": "file", "file_id": "file_fresh" }])
    );
}

#[tokio::test]
async fn invalid_upload_expiry_is_rejected() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/files"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "file_soon",
            "expires_at": now_seconds() + 60
        })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(stream_response())
        .mount(&server)
        .await;
    let client = deepseek_client(&server, Protocol::OpenAiCompletions).await;
    let error = client
        .stream(
            image_request("deepseek-chat", b"image-bytes"),
            CancellationToken::new(),
        )
        .await
        .err()
        .unwrap();
    assert!(matches!(error, ProviderError::BadResponse { .. }));
    let requests = server.received_requests().await.unwrap();
    assert!(
        requests
            .iter()
            .all(|request| request.url.path() != "/v1/chat/completions")
    );
}

#[tokio::test]
async fn stale_file_ids_are_replaced_and_retried_once() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/files"))
        .respond_with(upload_response("file_old"))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/files"))
        .respond_with(upload_response("file_new"))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "error": { "message": "file file_old expired", "code": "file_expired" }
        })))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(stream_response())
        .mount(&server)
        .await;
    let cache = Arc::new(MemoryCache::new());
    let client = deepseek_client(&server, Protocol::OpenAiCompletions)
        .await
        .with_file_cache(cache.clone());
    let stream = client
        .stream(
            image_request("deepseek-chat", b"image-bytes"),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    drop(stream);
    let requests = server.received_requests().await.unwrap();
    assert_eq!(
        requests
            .iter()
            .filter(|request| request.url.path() == "/files")
            .count(),
        2
    );
    let model_requests = requests
        .iter()
        .filter(|request| request.url.path() == "/v1/chat/completions")
        .collect::<Vec<_>>();
    assert_eq!(model_requests.len(), 2);
    let retried: Value = serde_json::from_slice(&model_requests[1].body).unwrap();
    assert_eq!(
        retried["messages"][0]["content"],
        json!([{ "type": "file", "file_id": "file_new" }])
    );
    assert_eq!(
        cache
            .cached("deepseek", b"image-bytes")
            .map(|file| file.file_id),
        Some("file_new".to_owned())
    );
}

#[tokio::test]
async fn a_second_stale_response_is_returned_as_an_error() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/files"))
        .respond_with(upload_response("file_old"))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/files"))
        .respond_with(upload_response("file_new"))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "error": { "message": "file expired", "code": "file_not_found" }
        })))
        .mount(&server)
        .await;
    let client = deepseek_client(&server, Protocol::OpenAiCompletions).await;
    let error = client
        .stream(
            image_request("deepseek-chat", b"image-bytes"),
            CancellationToken::new(),
        )
        .await
        .err()
        .unwrap();
    assert!(matches!(error, ProviderError::BadResponse { .. }));
    let requests = server.received_requests().await.unwrap();
    assert_eq!(
        requests
            .iter()
            .filter(|request| request.url.path() == "/files")
            .count(),
        2
    );
    assert_eq!(
        requests
            .iter()
            .filter(|request| request.url.path() == "/v1/chat/completions")
            .count(),
        2
    );
}

#[tokio::test]
async fn more_than_six_hundred_images_are_rejected_before_uploading() {
    let server = MockServer::start().await;
    let client = deepseek_client(&server, Protocol::OpenAiCompletions).await;
    let blocks = (0..601)
        .map(|_| MessageBlock::image(MediaInput::bytes("image/png", vec![1, 2, 3])))
        .collect::<Vec<_>>();
    let error = client
        .stream(
            TextRequest::new(
                "deepseek-chat",
                vec![Message::new(MessageRole::User, blocks)],
            ),
            CancellationToken::new(),
        )
        .await
        .err()
        .unwrap();
    assert!(matches!(
        error,
        ProviderError::RequestTooLarge {
            budget: RequestBudget::Upload,
            limit: 600,
            size: Some(601),
            image_index: Some(600),
            ..
        }
    ));
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn uploaded_images_no_longer_count_against_the_inline_image_budget() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/files"))
        .respond_with(upload_response("file_budget"))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(stream_response())
        .mount(&server)
        .await;
    let base = format!("{}/v1", server.uri());
    let config = ProviderConfig::new(
        "deepseek",
        Url::parse(&base).unwrap(),
        Protocol::OpenAiCompletions,
    )
    .with_label("DeepSeek")
    .with_models(vec![ModelConfig::new("deepseek-chat", "DeepSeek")])
    .with_request_limits(None, Some(4));
    let client = TextClient::new(config, Secret::new("fixture-key".to_owned()))
        .unwrap()
        .with_loopback_deepseek_for_tests();
    let stream = client
        .stream(
            image_request("deepseek-chat", &[1, 2, 3, 4]),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    drop(stream);
    let requests = server.received_requests().await.unwrap();
    assert!(
        requests
            .iter()
            .any(|request| request.url.path() == "/files")
    );
}

#[tokio::test]
async fn other_providers_keep_inline_images_and_the_image_budget() {
    let server = MockServer::start().await;
    let base = format!("{}/v1", server.uri());
    let config = ProviderConfig::new(
        "plain",
        Url::parse(&base).unwrap(),
        Protocol::OpenAiCompletions,
    )
    .with_label("Plain")
    .with_models(vec![ModelConfig::new("plain-chat", "Plain")])
    .with_request_limits(None, Some(4));
    let client = TextClient::new(config, Secret::new("fixture-key".to_owned())).unwrap();
    let error = client
        .stream(
            image_request("plain-chat", &[1, 2, 3, 4]),
            CancellationToken::new(),
        )
        .await
        .err()
        .unwrap();
    assert!(matches!(
        error,
        ProviderError::RequestTooLarge {
            budget: RequestBudget::Images,
            limit: 4,
            size: Some(8),
            image_index: Some(0),
            ..
        }
    ));
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn deepseek_video_inputs_become_a_text_note() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(stream_response())
        .mount(&server)
        .await;
    let client = deepseek_client(&server, Protocol::OpenAiCompletions).await;
    let stream = client
        .stream(
            TextRequest::new(
                "deepseek-chat",
                vec![Message::new(
                    MessageRole::User,
                    vec![
                        MessageBlock::text("watch this"),
                        MessageBlock::video(MediaInput::bytes("video/mp4", vec![1, 2, 3])),
                    ],
                )],
            ),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    drop(stream);
    let requests = server.received_requests().await.unwrap();
    let body = model_body(&requests, "/v1/chat/completions");
    let content = body["messages"][0]["content"].to_string();
    assert!(content.contains("DeepSeek"));
    assert!(content.contains("视频"));
    assert!(!content.contains("video_url"));
}

#[tokio::test]
async fn loopback_deepseek_does_not_upload_without_test_opt_in() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(stream_response())
        .mount(&server)
        .await;
    let base = format!("{}/v1", server.uri());
    let config = ProviderConfig::new(
        "deepseek",
        Url::parse(&base).unwrap(),
        Protocol::OpenAiCompletions,
    )
    .with_label("DeepSeek")
    .with_models(vec![ModelConfig::new("deepseek-chat", "DeepSeek")]);
    let client = TextClient::new(config, Secret::new("fixture-key".to_owned())).unwrap();
    let stream = client
        .stream(
            image_request("deepseek-chat", b"image-bytes"),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    drop(stream);
    let requests = server.received_requests().await.unwrap();
    assert!(
        requests
            .iter()
            .all(|request| request.url.path() != "/files")
    );
}

#[tokio::test]
async fn document_url_with_empty_mime_type_is_rejected() {
    let server = MockServer::start().await;
    let base = format!("{}/v1", server.uri());
    let config = ProviderConfig::new(
        "plain",
        Url::parse(&base).unwrap(),
        Protocol::OpenAiResponses,
    )
    .with_label("Plain")
    .with_models(vec![ModelConfig::new("plain-chat", "Plain")]);
    let client = TextClient::new(config, Secret::new("fixture-key".to_owned())).unwrap();
    let error = client
        .stream(
            TextRequest::new(
                "plain-chat",
                vec![Message::new(
                    MessageRole::User,
                    vec![MessageBlock::document(MediaInput::url(
                        "   ",
                        Url::parse("https://example.invalid/doc.pdf").unwrap(),
                    ))],
                )],
            ),
            CancellationToken::new(),
        )
        .await
        .err()
        .unwrap();
    assert!(matches!(error, ProviderError::InvalidConfig { .. }));
    assert!(server.received_requests().await.unwrap().is_empty());
}
