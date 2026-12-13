use agent::test_support::compaction_replacement;
use serde_json::json;

#[test]
fn compaction_replacement_contains_summary_and_retained_items() {
    let replacement = compaction_replacement().expect("compaction");
    assert_eq!(
        replacement.first(),
        Some(&json!({"role": "user", "content": "summary"}))
    );
    assert_eq!(
        replacement.last(),
        Some(&json!({"role": "assistant", "content": "second"}))
    );
}

#[test]
fn nothing_to_compact_has_a_stable_code() {
    assert_eq!(
        agent::AgentError::NothingToCompact.code(),
        "agent.nothing_to_compact"
    );
}
