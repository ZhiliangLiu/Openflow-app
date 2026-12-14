use std::time::{Duration, SystemTime, UNIX_EPOCH};

use logging::{FlushOutcome, Level, LogConfig, LogEvents, LogQuery};
use providers::*;
use serde_json::json;
use url::Url;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[tokio::test]
async fn context_length_failure_is_logged_without_the_key() {
    let directory = std::env::temp_dir().join(format!(
        "openflow-provider-diagnostics-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0)
    ));
    let (handle, guard) = logging::init(
        LogConfig::new(&directory, "test")
            .with_stderr(false)
            .with_events(LogEvents::new(&["providers.request_failed"])),
    )
    .expect("logging initialized");

    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "error": {
                "message": "maximum context length exceeded for fixture-key",
                "type": "invalid_request_error",
                "code": "context_length_exceeded"
            }
        })))
        .mount(&server)
        .await;
    let config = ProviderConfig::new(
        "test",
        Url::parse(&format!("{}/v1", server.uri())).unwrap(),
        Protocol::OpenAiCompletions,
    )
    .with_models(vec![ModelConfig::new("fixture", "Fixture")]);
    let client = TextClient::new(config, logging::Secret::new("fixture-key".to_owned())).unwrap();
    let error = client
        .stream(
            TextRequest::new(
                "fixture",
                vec![Message::new(
                    MessageRole::User,
                    vec![MessageBlock::text("Hi")],
                )],
            ),
            CancellationToken::new(),
        )
        .await
        .err()
        .unwrap();
    assert!(matches!(
        error,
        ProviderError::RequestTooLarge {
            budget: RequestBudget::Upstream,
            ..
        }
    ));

    // Other tests in this binary log concurrently; a degraded flush only means some
    // unrelated record was dropped, while the query below still checks this one.
    assert_ne!(handle.flush(Duration::from_secs(2)), FlushOutcome::TimedOut);
    let page = handle
        .query(LogQuery::new().with_text("providers.request_failed"))
        .expect("logs query");
    let record = page
        .records()
        .iter()
        .find(|record| record.message() == "providers.request_failed")
        .expect("failure record");
    assert_eq!(record.level(), Level::DEBUG);
    let field = |name: &str| {
        record
            .fields()
            .iter()
            .find(|(field, _)| field == name)
            .map(|(_, value)| value.as_str())
    };
    assert_eq!(field("provider_id"), Some("test"));
    assert_eq!(field("model_id"), Some("fixture"));
    assert_eq!(field("error.code"), Some("providers.request_too_large"));
    assert_eq!(field("status_code"), Some("400"));
    let message = field("error.message").expect("provider message");
    assert!(message.contains("maximum context length exceeded"));
    assert!(message.contains("[redacted]"));
    assert!(!message.contains("fixture-key"));
    assert!(!format!("{record:?}").contains("fixture-key"));

    drop(guard);
    std::fs::remove_dir_all(directory).expect("temporary log directory");
}
