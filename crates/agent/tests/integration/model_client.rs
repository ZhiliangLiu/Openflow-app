use agent::ModelSelection;
use agent::test_support::reasoning_replay;
use serde_json::json;

fn selection() -> ModelSelection {
    ModelSelection {
        provider_id: "provider".to_owned(),
        protocol: providers::Protocol::OpenAiCompletions,
        model_id: "model".to_owned(),
        thinking_level: Some(providers::ThinkingLevel::Medium),
        connection_revision: "revision".to_owned(),
        context_window: 100_000,
        max_output_tokens: 10_000,
    }
}

fn part(provider: &str, protocol: &str, revision: &str) -> serde_json::Value {
    json!({
        "openflowReasoningReplay": {
            "providerId": provider,
            "protocol": protocol,
            "connectionRevision": revision,
            "data": {"signature": "opaque"}
        }
    })
}

#[test]
fn matching_replay_is_returned() {
    let replay = reasoning_replay(
        &part("provider", "openai-completions", "revision"),
        &selection(),
    )
    .expect("replay");
    assert_eq!(replay.provider_id, "provider");
    assert_eq!(replay.data, json!({"signature": "opaque"}));
}

#[test]
fn mismatched_provider_protocol_or_revision_is_dropped() {
    assert!(
        reasoning_replay(
            &part("other", "openai-completions", "revision"),
            &selection()
        )
        .is_none()
    );
    assert!(
        reasoning_replay(
            &part("provider", "anthropic-messages", "revision"),
            &selection()
        )
        .is_none()
    );
    assert!(
        reasoning_replay(
            &part("provider", "openai-completions", "other"),
            &selection()
        )
        .is_none()
    );
    assert!(reasoning_replay(&json!({}), &selection()).is_none());
}
