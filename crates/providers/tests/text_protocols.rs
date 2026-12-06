use futures::StreamExt;
use logging::Secret;
use providers::*;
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
