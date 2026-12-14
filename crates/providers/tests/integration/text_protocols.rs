use std::time::Duration;

use futures::StreamExt;
use logging::Secret;
use providers::*;
use serde_json::{Value, json};
use url::Url;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

async fn client(server: &MockServer, protocol: Protocol, model: &str) -> TextClient {
    let base = format!("{}/v1", server.uri());
    let config = ProviderConfig::new("test", Url::parse(&base).unwrap(), protocol)
        .with_label("Test")
        .with_models(vec![ModelConfig::new(model, "Test Model")]);
    TextClient::new(config, Secret::new("fixture-key".to_owned())).unwrap()
}

fn sse(events: &[(&str, &str)]) -> String {
    events
        .iter()
        .map(|(event, data)| {
            if event.is_empty() {
                format!("data: {data}\n\n")
            } else {
                format!("event: {event}\ndata: {data}\n\n")
            }
        })
        .collect()
}

async fn collect(
    client: TextClient,
    request: TextRequest,
) -> Vec<Result<TextEvent, ProviderError>> {
    let mut stream = client
        .stream(request, CancellationToken::new())
        .await
        .unwrap();
    let mut events = Vec::new();
    while let Some(event) = stream.next().await {
        events.push(event);
    }
    events
}

#[tokio::test]
async fn chat_completions_streams_text_usage_and_finish() {
    let server = MockServer::start().await;
    let body = sse(&[
        ("", r#"{"choices":[{"delta":{"content":"Hello"}}]}"#),
        ("", r#"{"choices":[{"delta":{"content":" world"}}]}"#),
        (
            "",
            r#"{"choices":[{"delta":{},"finish_reason":"stop"}],"usage":{"prompt_tokens":3,"completion_tokens":2}}"#,
        ),
        ("", "[DONE]"),
    ]);
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(body),
        )
        .mount(&server)
        .await;
    let client = client(&server, Protocol::OpenAiCompletions, "fixture").await;
    let events = collect(
        client,
        TextRequest::new(
            "fixture",
            vec![Message::new(
                MessageRole::User,
                vec![MessageBlock::Text("Hi".to_owned())],
            )],
        ),
    )
    .await;
    let events = events.into_iter().map(Result::unwrap).collect::<Vec<_>>();
    assert_eq!(
        events,
        vec![
            TextEvent::TextDelta {
                block_id: "text".to_owned(),
                text: "Hello".to_owned()
            },
            TextEvent::TextDelta {
                block_id: "text".to_owned(),
                text: " world".to_owned()
            },
            TextEvent::Usage(TokenUsage::new(3, 2, 0, 0)),
            TextEvent::Finished {
                reason: FinishReason::Stop
            }
        ]
    );
}

#[tokio::test]
async fn chat_completions_assembles_interleaved_tool_arguments() {
    let server = MockServer::start().await;
    let body = sse(&[
        (
            "",
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_1","function":{"name":"lookup","arguments":"{\"q\":"}}]}}]}"#,
        ),
        (
            "",
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"\"cats\"}"}}]}}]}"#,
        ),
        (
            "",
            r#"{"choices":[{"delta":{},"finish_reason":"tool_calls"}],"usage":{"prompt_tokens":5,"completion_tokens":3}}"#,
        ),
        ("", "[DONE]"),
    ]);
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(body),
        )
        .mount(&server)
        .await;
    let client = client(&server, Protocol::OpenAiCompletions, "fixture").await;
    let events = collect(
        client,
        TextRequest::new(
            "fixture",
            vec![Message::new(
                MessageRole::User,
                vec![MessageBlock::Text("Hi".to_owned())],
            )],
        ),
    )
    .await;
    let events = events.into_iter().map(Result::unwrap).collect::<Vec<_>>();
    assert!(matches!(
        &events[0],
        TextEvent::ToolCallStarted { call_id, .. } if call_id == "call_1"
    ));
    assert!(matches!(&events[1], TextEvent::ToolCallArguments { .. }));
    assert!(matches!(
        &events[3],
        TextEvent::ToolCallFinished { arguments, .. }
            if arguments == &serde_json::json!({"q":"cats"})
    ));
    assert!(matches!(
        &events[4],
        TextEvent::Usage(TokenUsage {
            input: 5,
            output: 3,
            ..
        })
    ));
    assert!(matches!(
        &events[5],
        TextEvent::Finished {
            reason: FinishReason::ToolCalls
        }
    ));
}

#[tokio::test]
async fn responses_streams_text_and_encrypted_reasoning_replay() {
    let server = MockServer::start().await;
    let body = sse(&[
        (
            "response.output_text.delta",
            r#"{"type":"response.output_text.delta","item_id":"msg_1","delta":"Answer"}"#,
        ),
        (
            "response.reasoning_summary_text.delta",
            r#"{"type":"response.reasoning_summary_text.delta","item_id":"rs_1","delta":"thinking"}"#,
        ),
        (
            "response.completed",
            r#"{"type":"response.completed","response":{"status":"completed","usage":{"input_tokens":4,"output_tokens":2}}}"#,
        ),
    ]);
    Mock::given(method("POST"))
        .and(path("/v1/responses"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(body),
        )
        .mount(&server)
        .await;
    let client = client(&server, Protocol::OpenAiResponses, "fixture").await;
    let events = collect(
        client,
        TextRequest::new(
            "fixture",
            vec![Message::new(
                MessageRole::User,
                vec![MessageBlock::Text("Hi".to_owned())],
            )],
        ),
    )
    .await;
    let events = events.into_iter().map(Result::unwrap).collect::<Vec<_>>();
    assert_eq!(
        events,
        vec![
            TextEvent::TextDelta {
                block_id: "msg_1".to_owned(),
                text: "Answer".to_owned()
            },
            TextEvent::ThinkingDelta {
                block_id: "rs_1".to_owned(),
                text: "thinking".to_owned()
            },
            TextEvent::Usage(TokenUsage::new(4, 2, 0, 0)),
            TextEvent::Finished {
                reason: FinishReason::Stop
            }
        ]
    );
}

#[tokio::test]
async fn anthropic_streams_text_usage_and_finish() {
    let server = MockServer::start().await;
    let body = sse(&[
        (
            "message_start",
            r#"{"type":"message_start","message":{"usage":{"input_tokens":2,"cache_read_input_tokens":1}}}"#,
        ),
        (
            "content_block_start",
            r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#,
        ),
        (
            "content_block_delta",
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Hi"}}"#,
        ),
        (
            "content_block_stop",
            r#"{"type":"content_block_stop","index":0}"#,
        ),
        (
            "message_delta",
            r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":1}}"#,
        ),
        ("message_stop", r#"{"type":"message_stop"}"#),
    ]);
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(body),
        )
        .mount(&server)
        .await;
    let client = client(&server, Protocol::AnthropicMessages, "fixture").await;
    let events = collect(
        client,
        TextRequest::new(
            "fixture",
            vec![Message::new(
                MessageRole::User,
                vec![MessageBlock::Text("Hi".to_owned())],
            )],
        ),
    )
    .await;
    let events = events.into_iter().map(Result::unwrap).collect::<Vec<_>>();
    assert_eq!(
        events,
        vec![
            TextEvent::TextDelta {
                block_id: "text-0".to_owned(),
                text: "Hi".to_owned()
            },
            TextEvent::Usage(TokenUsage::new(2, 1, 1, 0)),
            TextEvent::Finished {
                reason: FinishReason::Stop
            }
        ]
    );
}

#[tokio::test]
async fn stream_cancellation_ends_with_cancelled_error() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(sse(&[("", r#"{"choices":[{"delta":{"content":"x"}}]}"#)])),
        )
        .mount(&server)
        .await;
    let client = client(&server, Protocol::OpenAiCompletions, "fixture").await;
    let cancel = CancellationToken::new();
    cancel.cancel();
    let result = client
        .stream(
            TextRequest::new(
                "fixture",
                vec![Message::new(
                    MessageRole::User,
                    vec![MessageBlock::Text("Hi".to_owned())],
                )],
            ),
            cancel,
        )
        .await;
    assert!(matches!(result, Err(ProviderError::Cancelled)));
}

#[tokio::test]
async fn model_list_deduplicates_and_paginates_anthropic() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": [{"id": "one", "display_name": "One", "inputTokenLimit": 10, "outputTokenLimit": 2}],
            "has_more": true,
            "last_id": "one"
        })))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": [{"id": "two", "display_name": "Two"}],
            "has_more": false
        })))
        .mount(&server)
        .await;
    let client = client(&server, Protocol::AnthropicMessages, "fixture").await;
    let models = client.list_models(CancellationToken::new()).await.unwrap();
    assert_eq!(models.len(), 2);
    assert_eq!(models[0].id, "one");
    assert_eq!(models[1].id, "two");
}

#[tokio::test]
async fn request_budget_rejects_oversized_inline_images() {
    let server = MockServer::start().await;
    let config = ProviderConfig::new(
        "test",
        Url::parse(&format!("{}/v1", server.uri())).unwrap(),
        Protocol::OpenAiCompletions,
    )
    .with_models(vec![ModelConfig::new("fixture", "Fixture")])
    .with_request_limits(None, Some(2));
    let client = TextClient::new(config, Secret::new("key".to_owned())).unwrap();
    let error = client
        .stream(
            TextRequest::new(
                "fixture",
                vec![Message::new(
                    MessageRole::User,
                    vec![MessageBlock::Image {
                        input: MediaInput::base64("image/png", "abcd"),
                    }],
                )],
            ),
            CancellationToken::new(),
        )
        .await
        .err()
        .unwrap();
    assert!(matches!(error, ProviderError::RequestTooLarge { .. }));
}

#[tokio::test]
async fn responses_tool_calls_finish_with_tool_calls_reason() {
    let server = MockServer::start().await;
    let body = sse(&[
        (
            "response.output_item.added",
            r#"{"type":"response.output_item.added","item":{"id":"item_1","type":"function_call","call_id":"call_1","name":"lookup"}}"#,
        ),
        (
            "response.function_call_arguments.delta",
            r#"{"type":"response.function_call_arguments.delta","item_id":"item_1","delta":"{\"q\":\"cats\"}"}"#,
        ),
        (
            "response.output_item.done",
            r#"{"type":"response.output_item.done","item":{"id":"item_1","type":"function_call","call_id":"call_1","name":"lookup","arguments":"{\"q\":\"cats\"}"}}"#,
        ),
        (
            "response.completed",
            r#"{"type":"response.completed","response":{"status":"completed","usage":{"input_tokens":3,"output_tokens":2}}}"#,
        ),
    ]);
    Mock::given(method("POST"))
        .and(path("/v1/responses"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(body),
        )
        .mount(&server)
        .await;
    let client = client(&server, Protocol::OpenAiResponses, "fixture").await;
    let events = collect(
        client,
        TextRequest::new(
            "fixture",
            vec![Message::new(
                MessageRole::User,
                vec![MessageBlock::Text("Hi".to_owned())],
            )],
        ),
    )
    .await;
    let events = events.into_iter().map(Result::unwrap).collect::<Vec<_>>();
    assert!(matches!(&events[0], TextEvent::ToolCallStarted { .. }));
    assert!(matches!(&events[1], TextEvent::ToolCallArguments { .. }));
    assert!(matches!(&events[2], TextEvent::ToolCallFinished { .. }));
    assert!(matches!(
        &events[4],
        TextEvent::Finished {
            reason: FinishReason::ToolCalls
        }
    ));
}

#[tokio::test]
async fn request_images_budget_reports_first_over_limit_index() {
    let server = MockServer::start().await;
    let config = ProviderConfig::new(
        "test",
        Url::parse(&format!("{}/v1", server.uri())).unwrap(),
        Protocol::OpenAiCompletions,
    )
    .with_models(vec![ModelConfig::new("fixture", "Fixture")])
    .with_request_limits(None, Some(10));
    let client = TextClient::new(config, Secret::new("key".to_owned())).unwrap();
    let error = client
        .stream(
            TextRequest::new(
                "fixture",
                vec![Message::new(
                    MessageRole::User,
                    vec![
                        MessageBlock::image(MediaInput::bytes("image/png", vec![1, 2, 3, 4])),
                        MessageBlock::image(MediaInput::bytes("image/png", vec![5, 6, 7, 8])),
                    ],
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
            budget: RequestBudget::Images,
            limit: 10,
            size: Some(16),
            image_index: Some(1),
            ..
        }
    ));
}

#[tokio::test]
async fn upstream_413_maps_to_the_upstream_request_budget() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(ResponseTemplate::new(413).set_body_json(json!({
            "error": { "message": "request entity too large" }
        })))
        .mount(&server)
        .await;
    let client = client(&server, Protocol::OpenAiCompletions, "fixture").await;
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
            limit: 33_554_432,
            size: None,
            image_index: None,
            ..
        }
    ));
}

#[tokio::test]
async fn chat_completions_400_context_length_maps_to_request_too_large() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "error": {
                "message": "This model's maximum context length is 65536 tokens",
                "type": "invalid_request_error",
                "code": "context_length_exceeded"
            }
        })))
        .mount(&server)
        .await;
    let client = client(&server, Protocol::OpenAiCompletions, "fixture").await;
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
            size: None,
            image_index: None,
            ..
        }
    ));
}

#[tokio::test]
async fn anthropic_400_prompt_too_long_maps_to_request_too_large() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "type": "error",
            "error": {
                "type": "invalid_request_error",
                "message": "prompt is too long: 213462 tokens > 200000 maximum"
            }
        })))
        .mount(&server)
        .await;
    let client = client(&server, Protocol::AnthropicMessages, "fixture").await;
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
}

#[tokio::test]
async fn chat_completions_plain_400_stays_bad_response() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "error": {
                "message": "invalid parameter: temperature",
                "type": "invalid_request_error",
                "code": "invalid_parameter"
            }
        })))
        .mount(&server)
        .await;
    let client = client(&server, Protocol::OpenAiCompletions, "fixture").await;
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
    assert!(matches!(error, ProviderError::BadResponse { .. }));
    assert!(!error.retryable());
}

#[tokio::test]
async fn responses_in_stream_rate_limit_code_is_retryable() {
    let server = MockServer::start().await;
    let body = sse(&[(
        "error",
        r#"{"type":"error","code":"rate_limit_exceeded","message":"slow down"}"#,
    )]);
    Mock::given(method("POST"))
        .and(path("/v1/responses"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(body),
        )
        .mount(&server)
        .await;
    let client = client(&server, Protocol::OpenAiResponses, "fixture").await;
    let events = collect(
        client,
        TextRequest::new(
            "fixture",
            vec![Message::new(
                MessageRole::User,
                vec![MessageBlock::text("Hi")],
            )],
        ),
    )
    .await;
    let error = events
        .into_iter()
        .find_map(Result::err)
        .expect("stream error");
    assert!(matches!(error, ProviderError::RateLimited { .. }));
    assert!(error.retryable());
}

#[tokio::test]
async fn chat_completions_in_stream_server_error_is_retryable() {
    let server = MockServer::start().await;
    let body = sse(&[(
        "",
        r#"{"error":{"message":"upstream exploded","type":"server_error"}}"#,
    )]);
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(body),
        )
        .mount(&server)
        .await;
    let client = client(&server, Protocol::OpenAiCompletions, "fixture").await;
    let events = collect(
        client,
        TextRequest::new(
            "fixture",
            vec![Message::new(
                MessageRole::User,
                vec![MessageBlock::text("Hi")],
            )],
        ),
    )
    .await;
    let error = events
        .into_iter()
        .find_map(Result::err)
        .expect("stream error");
    assert!(matches!(error, ProviderError::Server { status: 500 }));
    assert!(error.retryable());
}

#[tokio::test]
async fn truncated_chat_stream_is_retryable() {
    let server = MockServer::start().await;
    let body = sse(&[("", r#"{"choices":[{"delta":{"content":"partial"}}]}"#)]);
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(body),
        )
        .mount(&server)
        .await;
    let client = client(&server, Protocol::OpenAiCompletions, "fixture").await;
    let events = collect(
        client,
        TextRequest::new(
            "fixture",
            vec![Message::new(
                MessageRole::User,
                vec![MessageBlock::text("Hi")],
            )],
        ),
    )
    .await;
    let error = events
        .into_iter()
        .find_map(Result::err)
        .expect("stream error");
    assert!(matches!(
        error,
        ProviderError::Network { ref message } if message == "stream ended before a finish reason"
    ));
    assert!(error.retryable());
}

#[tokio::test]
async fn malformed_chat_stream_data_stays_bad_response() {
    let server = MockServer::start().await;
    let body = sse(&[("", "{not-json}")]);
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(body),
        )
        .mount(&server)
        .await;
    let client = client(&server, Protocol::OpenAiCompletions, "fixture").await;
    let events = collect(
        client,
        TextRequest::new(
            "fixture",
            vec![Message::new(
                MessageRole::User,
                vec![MessageBlock::text("Hi")],
            )],
        ),
    )
    .await;
    let error = events
        .into_iter()
        .find_map(Result::err)
        .expect("stream error");
    assert!(matches!(error, ProviderError::BadResponse { .. }));
    assert!(!error.retryable());
}

#[tokio::test]
async fn http_408_is_retryable_while_409_and_422_stay_bad_response() {
    for (status, retryable) in [(408, true), (409, false), (422, false)] {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/chat/completions"))
            .respond_with(ResponseTemplate::new(status).set_body_json(json!({
                "error": { "message": "request failed" }
            })))
            .mount(&server)
            .await;
        let client = client(&server, Protocol::OpenAiCompletions, "fixture").await;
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
        assert_eq!(error.retryable(), retryable, "status {status}");
    }
}

#[tokio::test]
async fn text_requests_expand_session_header_templates_with_and_without_session_ids() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(sse(&[
                    ("", r#"{"choices":[{"delta":{},"finish_reason":"stop"}]}"#),
                    ("", "[DONE]"),
                ])),
        )
        .mount(&server)
        .await;
    let base = format!("{}/v1", server.uri());
    let config = ProviderConfig::new("test", Url::parse(&base).unwrap(), Protocol::OpenAiCompletions)
        .with_label("Test")
        .with_headers(vec![(
            "x-request-session".to_owned(),
            "{{session_id}}".to_owned(),
        )])
        .with_models(vec![ModelConfig::new("fixture", "Test Model")]);
    let client = TextClient::new(config, Secret::new("fixture-key".to_owned())).unwrap();
    let request = || {
        TextRequest::new(
            "fixture",
            vec![Message::new(
                MessageRole::User,
                vec![MessageBlock::text("Hi")],
            )],
        )
    };
    drop(
        client
            .stream(
                request().with_session_id("session-abc"),
                CancellationToken::new(),
            )
            .await
            .unwrap(),
    );
    drop(
        client
            .stream(request(), CancellationToken::new())
            .await
            .unwrap(),
    );

    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 2);
    let explicit = requests[0]
        .headers
        .get("x-request-session")
        .and_then(|value| value.to_str().ok());
    assert_eq!(explicit, Some("session-abc"));
    let fallback = requests[1]
        .headers
        .get("x-request-session")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    assert!(!fallback.is_empty());
    assert_ne!(fallback, "{{session_id}}");
    for request in &requests {
        let user_agent = request
            .headers
            .get("user-agent")
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default();
        assert!(user_agent.starts_with("Openflow/"), "{user_agent}");
    }
}

#[tokio::test]
async fn tool_parameters_strip_any_json_definitions() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(ResponseTemplate::new(200).insert_header("content-type", "text/event-stream"))
        .mount(&server)
        .await;
    let client = client(&server, Protocol::OpenAiCompletions, "fixture").await;
    let parameters = json!({
        "type": "object",
        "properties": {
            "value": { "$ref": "#/$defs/JsonValue" },
            "wrapped": { "allOf": [{ "$ref": "#/$defs/JsonValue" }] },
            "kept": { "$ref": "#/$defs/Other" }
        },
        "$defs": {
            "JsonValue": {
                "anyOf": [
                    { "type": "string" },
                    { "type": "number" },
                    { "type": "boolean" },
                    { "type": "null" },
                    { "type": "array", "items": {} },
                    {
                        "type": "object",
                        "propertyNames": { "type": "string" },
                        "additionalProperties": {}
                    }
                ]
            },
            "Other": { "type": "string" }
        }
    });
    let stream = client
        .stream(
            TextRequest::new(
                "fixture",
                vec![Message::new(
                    MessageRole::User,
                    vec![MessageBlock::text("Hi")],
                )],
            )
            .with_tools(vec![ToolDefinition::new("tool", "Tool", parameters)]),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    drop(stream);
    let requests = server.received_requests().await.unwrap();
    let body: serde_json::Value = serde_json::from_slice(&requests[0].body).unwrap();
    let parameters = &body["tools"][0]["function"]["parameters"];
    assert_eq!(parameters["properties"]["value"], json!({}));
    assert_eq!(parameters["properties"]["wrapped"], json!({}));
    assert_eq!(parameters["properties"]["kept"]["$ref"], "#/$defs/Other");
    assert!(parameters["$defs"].get("JsonValue").is_none());
    assert_eq!(parameters["$defs"]["Other"], json!({ "type": "string" }));
}

#[tokio::test]
async fn list_models_succeeds_after_one_transient_failure() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(ResponseTemplate::new(503))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [{ "id": "one" }]
        })))
        .mount(&server)
        .await;
    let client = client(&server, Protocol::OpenAiCompletions, "fixture").await;
    let models = client.list_models(CancellationToken::new()).await.unwrap();
    assert_eq!(models.len(), 1);
    assert_eq!(models[0].id, "one");
    assert_eq!(server.received_requests().await.unwrap().len(), 2);
}

#[tokio::test]
async fn list_models_succeeds_after_two_transient_failures() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(ResponseTemplate::new(503))
        .up_to_n_times(2)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [{ "id": "one" }]
        })))
        .mount(&server)
        .await;
    let client = client(&server, Protocol::OpenAiCompletions, "fixture").await;
    let models = client.list_models(CancellationToken::new()).await.unwrap();
    assert_eq!(models.len(), 1);
    assert_eq!(server.received_requests().await.unwrap().len(), 3);
}

#[tokio::test]
async fn list_models_returns_the_last_error_after_two_retries() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;
    let client = client(&server, Protocol::OpenAiCompletions, "fixture").await;
    let error = client
        .list_models(CancellationToken::new())
        .await
        .err()
        .unwrap();
    assert!(matches!(error, ProviderError::Server { status: 503 }));
    assert_eq!(server.received_requests().await.unwrap().len(), 3);
}

#[tokio::test(start_paused = true)]
async fn list_models_stops_at_the_read_only_deadline() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "data": [] }))
                .set_delay(Duration::from_secs(31)),
        )
        .mount(&server)
        .await;
    let client = client(&server, Protocol::OpenAiCompletions, "fixture").await;
    let error = client
        .list_models(CancellationToken::new())
        .await
        .err()
        .unwrap();
    assert!(matches!(error, ProviderError::Network { .. }));
}

#[tokio::test]
async fn anthropic_rejects_video_blocks() {
    let server = MockServer::start().await;
    let client = client(&server, Protocol::AnthropicMessages, "fixture").await;
    let error = client
        .stream(
            TextRequest::new(
                "fixture",
                vec![Message::new(
                    MessageRole::User,
                    vec![MessageBlock::video(MediaInput::bytes(
                        "video/mp4",
                        vec![1, 2, 3],
                    ))],
                )],
            ),
            CancellationToken::new(),
        )
        .await
        .err()
        .unwrap();
    assert!(matches!(error, ProviderError::Unsupported { .. }));
}

#[tokio::test]
async fn chat_completions_rejects_document_blocks() {
    let server = MockServer::start().await;
    let client = client(&server, Protocol::OpenAiCompletions, "fixture").await;
    let error = client
        .stream(
            TextRequest::new(
                "fixture",
                vec![Message::new(
                    MessageRole::User,
                    vec![MessageBlock::document(MediaInput::bytes(
                        "application/pdf",
                        vec![1, 2, 3],
                    ))],
                )],
            ),
            CancellationToken::new(),
        )
        .await
        .err()
        .unwrap();
    assert!(matches!(error, ProviderError::Unsupported { .. }));
}

#[test]
fn validate_limits_enforces_each_node_generation_cap() {
    let mut limits = TextRequestLimits::node_generation();
    limits.messages = 1;
    let request = TextRequest::new(
        "fixture",
        vec![
            Message::new(MessageRole::User, vec![MessageBlock::text("one")]),
            Message::new(MessageRole::User, vec![MessageBlock::text("two")]),
        ],
    );
    assert!(matches!(
        request.validate_limits(&limits),
        Err(ProviderError::RequestTooLarge {
            budget: RequestBudget::Request,
            limit: 1,
            size: Some(2),
            ..
        })
    ));

    let mut limits = TextRequestLimits::node_generation();
    limits.blocks_per_message = 1;
    let request = TextRequest::new(
        "fixture",
        vec![Message::new(
            MessageRole::User,
            vec![MessageBlock::text("one"), MessageBlock::text("two")],
        )],
    );
    assert!(matches!(
        request.validate_limits(&limits),
        Err(ProviderError::RequestTooLarge {
            budget: RequestBudget::Request,
            limit: 1,
            size: Some(2),
            ..
        })
    ));

    let mut limits = TextRequestLimits::node_generation();
    limits.tools = 0;
    let request = TextRequest::new("fixture", Vec::new()).with_tools(vec![ToolDefinition::new(
        "tool",
        "Tool",
        json!({ "type": "object" }),
    )]);
    assert!(matches!(
        request.validate_limits(&limits),
        Err(ProviderError::RequestTooLarge {
            budget: RequestBudget::Request,
            limit: 0,
            size: Some(1),
            ..
        })
    ));

    let mut limits = TextRequestLimits::node_generation();
    limits.tool_parameters_bytes = 2;
    let request = TextRequest::new("fixture", Vec::new()).with_tools(vec![ToolDefinition::new(
        "tool",
        "Tool",
        json!({ "type": "object" }),
    )]);
    assert!(matches!(
        request.validate_limits(&limits),
        Err(ProviderError::RequestTooLarge {
            budget: RequestBudget::Request,
            limit: 2,
            size: Some(17),
            ..
        })
    ));

    let mut limits = TextRequestLimits::node_generation();
    limits.system_characters = 2;
    let request = TextRequest::new("fixture", Vec::new()).with_system("三个字");
    assert!(matches!(
        request.validate_limits(&limits),
        Err(ProviderError::RequestTooLarge {
            budget: RequestBudget::Request,
            limit: 2,
            size: Some(3),
            ..
        })
    ));

    let mut limits = TextRequestLimits::node_generation();
    limits.total_bytes = 2;
    let request = TextRequest::new(
        "fixture",
        vec![Message::new(
            MessageRole::User,
            vec![MessageBlock::text("three")],
        )],
    );
    assert!(matches!(
        request.validate_limits(&limits),
        Err(ProviderError::RequestTooLarge {
            budget: RequestBudget::Request,
            limit: 2,
            size: Some(5),
            ..
        })
    ));
}

#[tokio::test]
async fn anthropic_tool_result_omits_empty_text_block() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(sse(&[
                    (
                        "message_delta",
                        r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":1}}"#,
                    ),
                    ("message_stop", r#"{"type":"message_stop"}"#),
                ])),
        )
        .mount(&server)
        .await;
    let client = client(&server, Protocol::AnthropicMessages, "fixture").await;
    let request = TextRequest::new(
        "fixture",
        vec![Message::new(
            MessageRole::Tool,
            vec![
                MessageBlock::tool_result("call_empty", "", Vec::new(), false),
                MessageBlock::tool_result(
                    "call_image",
                    "",
                    vec![MediaInput::bytes("image/png", vec![1, 2, 3])],
                    false,
                ),
                MessageBlock::tool_result(
                    "call_both",
                    "result text",
                    vec![MediaInput::bytes("image/png", vec![4, 5, 6])],
                    false,
                ),
            ],
        )],
    );
    let events = collect(client, request).await;
    assert!(events.iter().all(Result::is_ok));
    let requests = server.received_requests().await.unwrap();
    let body: Value = serde_json::from_slice(&requests[0].body).unwrap();
    let results = body["messages"][0]["content"].as_array().unwrap();
    assert_eq!(results.len(), 3);
    assert_eq!(results[0]["tool_use_id"], "call_empty");
    assert_eq!(results[0]["content"], json!(""));
    let image_only = results[1]["content"].as_array().unwrap();
    assert_eq!(image_only.len(), 1);
    assert_eq!(image_only[0]["type"], "image");
    let text_and_image = results[2]["content"].as_array().unwrap();
    assert_eq!(text_and_image.len(), 2);
    assert_eq!(
        text_and_image[0],
        json!({ "type": "text", "text": "result text" })
    );
    assert_eq!(text_and_image[1]["type"], "image");
    for result in results {
        if let Some(blocks) = result["content"].as_array() {
            assert!(!blocks.iter().any(|block| {
                block.get("type").and_then(Value::as_str) == Some("text")
                    && block.get("text").and_then(Value::as_str) == Some("")
            }));
        }
    }
}

#[tokio::test]
async fn anthropic_assistant_skips_empty_text() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(sse(&[
                    (
                        "message_delta",
                        r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":1}}"#,
                    ),
                    ("message_stop", r#"{"type":"message_stop"}"#),
                ])),
        )
        .mount(&server)
        .await;
    let client = client(&server, Protocol::AnthropicMessages, "fixture").await;
    let request = TextRequest::new(
        "fixture",
        vec![
            Message::new(
                MessageRole::User,
                vec![MessageBlock::text(""), MessageBlock::text("hello")],
            ),
            Message::new(
                MessageRole::Assistant,
                vec![
                    MessageBlock::text(""),
                    MessageBlock::text("   \n\t  "),
                    MessageBlock::text("kept"),
                ],
            ),
        ],
    );
    let events = collect(client, request).await;
    assert!(events.iter().all(Result::is_ok));
    let requests = server.received_requests().await.unwrap();
    let body: Value = serde_json::from_slice(&requests[0].body).unwrap();
    assert_eq!(
        body["messages"][0]["content"],
        json!([{ "type": "text", "text": "hello" }])
    );
    assert_eq!(
        body["messages"][1]["content"],
        json!([{ "type": "text", "text": "kept" }])
    );
}

#[tokio::test]
async fn anthropic_redacted_thinking_round_trips() {
    let server = MockServer::start().await;
    let stream_body = sse(&[
        (
            "message_start",
            r#"{"type":"message_start","message":{"usage":{"input_tokens":4}}}"#,
        ),
        (
            "content_block_start",
            r#"{"type":"content_block_start","index":0,"content_block":{"type":"redacted_thinking","data":"opaque-redacted-payload"}}"#,
        ),
        (
            "content_block_stop",
            r#"{"type":"content_block_stop","index":0}"#,
        ),
        (
            "content_block_start",
            r#"{"type":"content_block_start","index":1,"content_block":{"type":"thinking","thinking":""}}"#,
        ),
        (
            "content_block_delta",
            r#"{"type":"content_block_delta","index":1,"delta":{"type":"thinking_delta","thinking":"step one"}}"#,
        ),
        (
            "content_block_delta",
            r#"{"type":"content_block_delta","index":1,"delta":{"type":"signature_delta","signature":"sig-one"}}"#,
        ),
        (
            "content_block_stop",
            r#"{"type":"content_block_stop","index":1}"#,
        ),
        (
            "content_block_start",
            r#"{"type":"content_block_start","index":2,"content_block":{"type":"tool_use","id":"toolu_1","name":"lookup"}}"#,
        ),
        (
            "content_block_delta",
            r#"{"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":"{\"q\":\"cats\"}"}}"#,
        ),
        (
            "content_block_stop",
            r#"{"type":"content_block_stop","index":2}"#,
        ),
        (
            "message_delta",
            r#"{"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":5}}"#,
        ),
        ("message_stop", r#"{"type":"message_stop"}"#),
    ]);
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(stream_body),
        )
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(sse(&[
                    (
                        "message_delta",
                        r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":1}}"#,
                    ),
                    ("message_stop", r#"{"type":"message_stop"}"#),
                ])),
        )
        .mount(&server)
        .await;
    let first_client = client(&server, Protocol::AnthropicMessages, "fixture").await;
    let first_events = collect(
        first_client,
        TextRequest::new(
            "fixture",
            vec![Message::new(
                MessageRole::User,
                vec![MessageBlock::text("find cats")],
            )],
        ),
    )
    .await
    .into_iter()
    .map(Result::unwrap)
    .collect::<Vec<_>>();
    let replays = first_events
        .iter()
        .filter_map(|event| match event {
            TextEvent::ReasoningReplay { data, .. } => Some(data.clone()),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(replays.len(), 2);
    assert_eq!(
        replays[0].data,
        json!({
            "type": "redacted_thinking",
            "data": "opaque-redacted-payload"
        })
    );
    assert_eq!(replays[1].data["type"], "thinking");
    assert_eq!(replays[1].data["signature"], "sig-one");
    let second_client = client(&server, Protocol::AnthropicMessages, "fixture").await;
    let second_events = collect(
        second_client,
        TextRequest::new(
            "fixture",
            vec![
                Message::new(MessageRole::User, vec![MessageBlock::text("find cats")]),
                Message::new(
                    MessageRole::Assistant,
                    vec![
                        MessageBlock::thinking("", Some(replays[0].clone())),
                        MessageBlock::thinking("step one", Some(replays[1].clone())),
                        MessageBlock::tool_call("toolu_1", "lookup", json!({ "q": "cats" })),
                    ],
                ),
                Message::new(
                    MessageRole::Tool,
                    vec![MessageBlock::tool_result(
                        "toolu_1",
                        "found",
                        Vec::new(),
                        false,
                    )],
                ),
            ],
        ),
    )
    .await;
    assert!(second_events.iter().all(Result::is_ok));
    let requests = server.received_requests().await.unwrap();
    let body: Value = serde_json::from_slice(&requests[1].body).unwrap();
    assert_eq!(
        body["messages"][1]["content"],
        json!([
            {
                "type": "redacted_thinking",
                "data": "opaque-redacted-payload"
            },
            {
                "type": "thinking",
                "thinking": "step one",
                "signature": "sig-one"
            },
            {
                "type": "tool_use",
                "id": "toolu_1",
                "name": "lookup",
                "input": { "q": "cats" }
            }
        ])
    );
}

#[tokio::test]
async fn chat_completions_separates_tool_calls_without_index() {
    let server = MockServer::start().await;
    let body = sse(&[
        (
            "",
            r#"{"choices":[{"delta":{"tool_calls":[{"id":"call_a","function":{"name":"lookup","arguments":"{\"q\":"}}]}}]}"#,
        ),
        (
            "",
            r#"{"choices":[{"delta":{"tool_calls":[{"id":"call_b","function":{"name":"weather","arguments":"{\"city\":"}}]}}]}"#,
        ),
        (
            "",
            r#"{"choices":[{"delta":{"tool_calls":[{"id":"call_a","function":{"arguments":"\"cats\"}"}}]}}]}"#,
        ),
        (
            "",
            r#"{"choices":[{"delta":{"tool_calls":[{"id":"call_b","function":{"arguments":"\"tokyo\"}"}}]}}]}"#,
        ),
        (
            "",
            r#"{"choices":[{"delta":{},"finish_reason":"tool_calls"}],"usage":{"prompt_tokens":6,"completion_tokens":4}}"#,
        ),
        ("", "[DONE]"),
    ]);
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(body),
        )
        .mount(&server)
        .await;
    let client = client(&server, Protocol::OpenAiCompletions, "fixture").await;
    let events = collect(
        client,
        TextRequest::new(
            "fixture",
            vec![Message::new(
                MessageRole::User,
                vec![MessageBlock::text("Hi")],
            )],
        ),
    )
    .await
    .into_iter()
    .map(Result::unwrap)
    .collect::<Vec<_>>();
    let started = events
        .iter()
        .filter_map(|event| match event {
            TextEvent::ToolCallStarted { call_id, name, .. } => {
                Some((call_id.as_str(), name.as_str()))
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(started, vec![("call_a", "lookup"), ("call_b", "weather")]);
    let finished = events
        .iter()
        .filter_map(|event| match event {
            TextEvent::ToolCallFinished {
                call_id, arguments, ..
            } => Some((call_id.as_str(), arguments.clone())),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        finished,
        vec![
            ("call_a", json!({ "q": "cats" })),
            ("call_b", json!({ "city": "tokyo" })),
        ]
    );
}

#[tokio::test]
async fn chat_completions_rejects_conflicting_ids_on_one_index() {
    let server = MockServer::start().await;
    let body = sse(&[
        (
            "",
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_1","function":{"name":"lookup","arguments":"{\"q\":\"a\"}"}}]}}]}"#,
        ),
        (
            "",
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_2","function":{"name":"weather","arguments":"{\"city\":\"b\"}"}}]}}]}"#,
        ),
        (
            "",
            r#"{"choices":[{"delta":{},"finish_reason":"tool_calls"}]}"#,
        ),
        ("", "[DONE]"),
    ]);
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(body),
        )
        .mount(&server)
        .await;
    let client = client(&server, Protocol::OpenAiCompletions, "fixture").await;
    let events = collect(
        client,
        TextRequest::new(
            "fixture",
            vec![Message::new(
                MessageRole::User,
                vec![MessageBlock::text("Hi")],
            )],
        ),
    )
    .await;
    assert!(
        events
            .iter()
            .any(|event| matches!(event, Err(ProviderError::BadResponse { .. })))
    );
}
