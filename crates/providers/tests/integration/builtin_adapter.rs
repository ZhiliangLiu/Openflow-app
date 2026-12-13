use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt;
use futures::future::BoxFuture;
use logging::Secret;
use providers::*;
use serde_json::{Value, json};
use types::{CancellationToken, TaskEvent, TaskId};
use url::Url;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const VIDEO_MODEL: &str = "doubao-seedance-2-5-260628";
const SUBMIT_PATH: &str = "/api/v3/contents/generations/tasks";
const TASK_PATH: &str = "/api/v3/contents/generations/tasks/task-1";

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

fn settings(server: Option<&MockServer>, extra: Value) -> serde_json::Map<String, Value> {
    let mut settings = extra.as_object().cloned().unwrap_or_default();
    if let Some(server) = server {
        settings.insert(
            "baseUrl".to_owned(),
            Value::String(format!("{}/api/v3/", server.uri())),
        );
    }
    settings
}

fn registry(settings: serde_json::Map<String, Value>) -> ProviderRegistry {
    let mut registry = ProviderRegistry::new();
    registry
        .register_builtin(
            MediaProviderConfig::new("volcengine", "revision-1").with_settings(settings),
            Secret::new("key".to_owned()),
        )
        .unwrap();
    registry
}

fn descriptor(settings: serde_json::Map<String, Value>) -> ProviderDescriptor {
    registry(settings).list_providers().remove(0)
}

fn client(server: &MockServer) -> MediaClient {
    MediaClient::new(registry(settings(Some(server), json!({}))), Arc::new(Sink)).unwrap()
}

fn contains_cjk(text: &str) -> bool {
    text.chars().any(|character| {
        matches!(
            character,
            '\u{3000}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{ff00}'..='\u{ffef}'
        )
    })
}

fn collect_strings(value: &Value, strings: &mut Vec<String>) {
    match value {
        Value::String(text) => strings.push(text.clone()),
        Value::Array(values) => {
            for value in values {
                collect_strings(value, strings);
            }
        }
        Value::Object(object) => {
            for value in object.values() {
                collect_strings(value, strings);
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
}

fn collect_keys(value: &Value, keys: &mut Vec<(String, String)>) {
    match value {
        Value::Array(values) => {
            for value in values {
                collect_keys(value, keys);
            }
        }
        Value::Object(object) => {
            for (key, value) in object {
                if let Value::String(text) = value
                    && (key == "titleKey" || key == "messageKey")
                {
                    keys.push((key.clone(), text.clone()));
                }
                collect_keys(value, keys);
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
    }
}

#[test]
fn descriptor_uses_localization_keys_without_cjk() {
    let descriptor = descriptor(settings(None, json!({})));
    let mut strings = vec![descriptor.label.clone()];
    strings.extend(descriptor.readme.clone());
    let mut keys = Vec::new();
    for rule in &descriptor.rules {
        collect_strings(rule, &mut strings);
        collect_keys(rule, &mut keys);
    }
    for model in &descriptor.models {
        strings.push(model.id.clone());
        strings.push(model.label.clone());
        let extra = Value::Object(model.extra.clone());
        collect_strings(&extra, &mut strings);
        collect_keys(&extra, &mut keys);
    }
    for text in &strings {
        assert!(!contains_cjk(text), "descriptor contains CJK text {text}");
    }
    assert!(!keys.is_empty());
    for (key, value) in keys {
        assert!(
            value.starts_with("providers.rules.volcengine."),
            "{key} {value} does not use the volcengine prefix"
        );
    }
    assert!(
        descriptor
            .readme
            .as_deref()
            .is_some_and(|readme| readme.starts_with("providers.rules.volcengine."))
    );
    assert!(
        descriptor
            .rules
            .iter()
            .all(|rule| rule.get("titleKey").is_some())
    );
}

#[test]
fn descriptor_declares_seedance_capabilities_and_timeouts() {
    let descriptor = descriptor(settings(None, json!({})));
    assert_eq!(
        descriptor.timeouts,
        MediaTimeouts::new(
            Duration::from_secs(300),
            Duration::from_secs(45 * 60),
            Duration::from_secs(120)
        )
    );
    let video = descriptor
        .models
        .iter()
        .find(|model| model.model_type == ProviderModelType::Video)
        .unwrap();
    assert_eq!(
        video.extra.get("referenceOrder").and_then(Value::as_bool),
        Some(true)
    );
    assert!(video.extra.get("mode").is_some());
}

#[test]
fn model_override_settings_replace_the_builtin_ids() {
    let descriptor = descriptor(settings(
        None,
        json!({ "videoModel": "custom-video", "imageModel": "custom-image" }),
    ));
    let video = descriptor
        .models
        .iter()
        .find(|model| model.model_type == ProviderModelType::Video)
        .unwrap();
    let image = descriptor
        .models
        .iter()
        .find(|model| model.model_type == ProviderModelType::Image)
        .unwrap();
    assert_eq!(video.id, "custom-video");
    assert_eq!(image.id, "custom-image");
}

async fn mount_task(server: &MockServer) {
    Mock::given(method("POST"))
        .and(path(SUBMIT_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "id": "task-1" })))
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path(TASK_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": "failed",
            "error": { "message": "stop" }
        })))
        .mount(server)
        .await;
}

async fn submit(server: &MockServer, request: VideoRequest) -> Value {
    mount_task(server).await;
    let events = client(server)
        .generate(
            TaskId::new(),
            MediaRequest::Video(request),
            CancellationToken::new(),
        )
        .collect::<Vec<TaskEvent<Vec<GeneratedMedia>>>>()
        .await;
    assert!(events.last().is_some_and(|event| event.is_terminal()));
    let requests = server.received_requests().await.unwrap();
    let request = requests
        .iter()
        .find(|request| request.method.as_str() == "POST" && request.url.path() == SUBMIT_PATH)
        .unwrap();
    serde_json::from_slice(&request.body).unwrap()
}

fn image(url: &str) -> MediaInput {
    MediaInput::url("image/png", Url::parse(url).unwrap())
}

fn video(url: &str) -> MediaInput {
    MediaInput::url("video/mp4", Url::parse(url).unwrap())
}

#[tokio::test]
async fn references_mode_orders_multi_reference_content() {
    let server = MockServer::start().await;
    let mut request = VideoRequest::new(
        MediaSelection::new("volcengine", VIDEO_MODEL),
        "use {{ref 1}} and {{ref 2}}",
    );
    request.mode = Some(VideoMode::References(vec![
        ReferenceMode::new(MediaType::Image, 2),
        ReferenceMode::new(MediaType::Video, 1),
    ]));
    request.images = vec![
        image("https://example.invalid/first.png"),
        image("https://example.invalid/second.png"),
    ];
    request.videos = vec![video("https://example.invalid/reference.mp4")];
    request.reference_order = vec![
        ReferenceSlot::Media {
            media_type: MediaType::Video,
            index: 0,
        },
        ReferenceSlot::Media {
            media_type: MediaType::Image,
            index: 1,
        },
        ReferenceSlot::Media {
            media_type: MediaType::Image,
            index: 0,
        },
    ];
    let body = submit(&server, request).await;
    let content = body.get("content").and_then(Value::as_array).unwrap();
    assert_eq!(content[0]["type"], "text");
    assert_eq!(content[1]["role"], "reference_video");
    assert_eq!(
        content[2]["image_url"]["url"],
        "https://example.invalid/second.png"
    );
    assert_eq!(
        content[3]["image_url"]["url"],
        "https://example.invalid/first.png"
    );
}

#[tokio::test]
async fn references_mode_orders_content_by_declared_types() {
    let server = MockServer::start().await;
    let mut request = VideoRequest::new(
        MediaSelection::new("volcengine", VIDEO_MODEL),
        "video first, then images",
    );
    request.mode = Some(VideoMode::References(vec![
        ReferenceMode::new(MediaType::Video, 1),
        ReferenceMode::new(MediaType::Image, 2),
    ]));
    request.images = vec![
        image("https://example.invalid/first.png"),
        image("https://example.invalid/second.png"),
    ];
    request.videos = vec![video("https://example.invalid/reference.mp4")];
    let body = submit(&server, request).await;
    let content = body.get("content").and_then(Value::as_array).unwrap();
    assert_eq!(content[0]["type"], "text");
    assert_eq!(content[1]["role"], "reference_video");
    assert_eq!(
        content[2]["image_url"]["url"],
        "https://example.invalid/first.png"
    );
    assert_eq!(
        content[3]["image_url"]["url"],
        "https://example.invalid/second.png"
    );
}

#[tokio::test]
async fn reference_order_is_ignored_without_reference_mode() {
    let server = MockServer::start().await;
    let mut request = VideoRequest::new(
        MediaSelection::new("volcengine", VIDEO_MODEL),
        "keep the input order",
    );
    request.images = vec![
        image("https://example.invalid/first.png"),
        image("https://example.invalid/second.png"),
    ];
    request.videos = vec![video("https://example.invalid/reference.mp4")];
    request.reference_order = vec![
        ReferenceSlot::Media {
            media_type: MediaType::Video,
            index: 0,
        },
        ReferenceSlot::Media {
            media_type: MediaType::Image,
            index: 1,
        },
    ];
    let body = submit(&server, request).await;
    let content = body.get("content").and_then(Value::as_array).unwrap();
    assert_eq!(
        content[1]["image_url"]["url"],
        "https://example.invalid/first.png"
    );
    assert_eq!(
        content[2]["image_url"]["url"],
        "https://example.invalid/second.png"
    );
    assert_eq!(content[3]["role"], "reference_video");
}
