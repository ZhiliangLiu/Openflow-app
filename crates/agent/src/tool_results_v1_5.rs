use std::collections::HashMap;
use std::time::{Duration, Instant};

use types::CancellationToken;

use crate::context::sha256_hex;
use crate::extensions::{
    AgentExtensions, FailurePolicyV15, PluginToolResultHookMeta, ToolResultDecisionV15,
    ToolResultInputV15,
};

pub(crate) const MAX_TOOL_ARGUMENTS_INPUT_BYTES: usize = 8 * 1024;
pub(crate) const MAX_TOOL_RESULT_TEXT_BYTES: usize = 64 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ToolResultCacheKey {
    pub tool_call_id: String,
    pub plugin_id: String,
    pub plugin_version: String,
    pub input_sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CachedToolResultEntry {
    Keep,
    Replace(String),
    FailedSkip,
    FailedBlock(String),
}

#[derive(Clone, Debug, Default)]
pub(crate) struct ToolResultRewriteCache {
    entries: HashMap<ToolResultCacheKey, CachedToolResultEntry>,
}

impl ToolResultRewriteCache {
    pub(crate) fn new() -> Self {
        Self::default()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct ToolResultRewriteAudit {
    pub tool_call_id: String,
    pub plugin_id: String,
    pub plugin_version: String,
    pub turn: u32,
    pub original_sha256: String,
    pub rewritten_sha256: String,
    pub original_text: String,
    pub rewritten_text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ToolResultChainOutcome {
    pub effective_text: String,
    pub rewrites: Vec<ToolResultRewriteAudit>,
    pub wall_clock_ms: u64,
}

fn truncate_utf8_bytes(text: &str, max_bytes: usize) -> (&str, bool) {
    if text.len() <= max_bytes {
        return (text, false);
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    (&text[..end], true)
}

fn failure_text(meta: &PluginToolResultHookMeta) -> String {
    let message = format!(
        "[Plugin {} failed while processing tool result]",
        meta.plugin.name
    );
    truncate_utf8_bytes(&message, MAX_TOOL_RESULT_TEXT_BYTES)
        .0
        .to_owned()
}

fn push_audit(
    rewrites: &mut Vec<ToolResultRewriteAudit>,
    meta: &PluginToolResultHookMeta,
    turn: u32,
    call_id: &str,
    original_text: &str,
    rewritten_text: &str,
) {
    rewrites.push(ToolResultRewriteAudit {
        tool_call_id: call_id.to_owned(),
        plugin_id: meta.plugin.id.clone(),
        plugin_version: meta.plugin.version.clone(),
        turn,
        original_sha256: sha256_hex(original_text.as_bytes()),
        rewritten_sha256: sha256_hex(rewritten_text.as_bytes()),
        original_text: original_text.to_owned(),
        rewritten_text: rewritten_text.to_owned(),
    });
}

fn apply_failure_policy(
    meta: &PluginToolResultHookMeta,
    turn: u32,
    call_id: &str,
    current_text: &mut String,
    rewrites: &mut Vec<ToolResultRewriteAudit>,
) -> CachedToolResultEntry {
    match meta.on_failure {
        FailurePolicyV15::Skip => CachedToolResultEntry::FailedSkip,
        FailurePolicyV15::Block => {
            let failure = failure_text(meta);
            push_audit(
                rewrites,
                meta,
                turn,
                call_id,
                current_text.as_str(),
                &failure,
            );
            *current_text = failure.clone();
            CachedToolResultEntry::FailedBlock(failure)
        }
    }
}

fn apply_cached_entry(entry: &CachedToolResultEntry, current_text: &mut String) {
    match entry {
        CachedToolResultEntry::Keep | CachedToolResultEntry::FailedSkip => {}
        CachedToolResultEntry::Replace(text) | CachedToolResultEntry::FailedBlock(text) => {
            current_text.clone_from(text);
        }
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "tool result post-processing takes the hook context and structured tool result"
)]
pub(crate) async fn apply_after_tool_result_chain(
    extensions: &dyn AgentExtensions,
    plugins: &[PluginToolResultHookMeta],
    cache: &mut ToolResultRewriteCache,
    session_id: &str,
    run_id: &str,
    turn: u32,
    call_id: &str,
    tool_name: &str,
    arguments_json: &str,
    original_text: &str,
    is_error: bool,
    is_pruned_or_offloaded: bool,
    remaining_hook_budget_ms: u64,
    cancel: CancellationToken,
) -> ToolResultChainOutcome {
    if is_pruned_or_offloaded || plugins.is_empty() {
        return ToolResultChainOutcome {
            effective_text: original_text.to_owned(),
            rewrites: Vec::new(),
            wall_clock_ms: 0,
        };
    }

    let mut current_text = original_text.to_owned();
    let mut rewrites = Vec::new();
    let mut spent_ms = 0_u64;
    let mut remaining_ms = remaining_hook_budget_ms;

    for meta in plugins {
        let input_sha256 = sha256_hex(current_text.as_bytes());
        let key = ToolResultCacheKey {
            tool_call_id: call_id.to_owned(),
            plugin_id: meta.plugin.id.clone(),
            plugin_version: meta.plugin.version.clone(),
            input_sha256,
        };
        if let Some(entry) = cache.entries.get(&key) {
            apply_cached_entry(entry, &mut current_text);
            continue;
        }
        if remaining_ms == 0 {
            match meta.on_failure {
                FailurePolicyV15::Skip => {}
                FailurePolicyV15::Block if cancel.is_cancelled() => {}
                FailurePolicyV15::Block => {
                    let entry = apply_failure_policy(
                        meta,
                        turn,
                        call_id,
                        &mut current_text,
                        &mut rewrites,
                    );
                    cache.entries.insert(key, entry);
                }
            }
            continue;
        }

        let (arguments, arguments_truncated) =
            truncate_utf8_bytes(arguments_json, MAX_TOOL_ARGUMENTS_INPUT_BYTES);
        let (output_text, output_truncated) =
            truncate_utf8_bytes(&current_text, MAX_TOOL_RESULT_TEXT_BYTES);
        let input = ToolResultInputV15 {
            session_id: session_id.to_owned(),
            run_id: run_id.to_owned(),
            turn,
            call_id: call_id.to_owned(),
            tool_name: tool_name.to_owned(),
            arguments_json: arguments.to_owned(),
            arguments_truncated,
            output_text: output_text.to_owned(),
            output_truncated,
            is_error,
        };
        let timeout_ms = if meta.timeout_ms == 0 {
            remaining_ms
        } else {
            (meta.timeout_ms as u64).min(remaining_ms)
        };
        let call_started = Instant::now();
        let decision = tokio::time::timeout(
            Duration::from_millis(timeout_ms),
            extensions.invoke_after_tool_result(&meta.plugin.id, input, cancel.clone()),
        )
        .await;
        let elapsed_ms = call_started.elapsed().as_millis().min(u64::MAX as u128) as u64;
        spent_ms = spent_ms.saturating_add(elapsed_ms);
        remaining_ms = remaining_ms.saturating_sub(elapsed_ms);

        match decision {
            Ok(Ok(ToolResultDecisionV15::Keep)) => {
                cache.entries.insert(key, CachedToolResultEntry::Keep);
            }
            Ok(Ok(ToolResultDecisionV15::Replace(new_text)))
                if new_text.len() <= MAX_TOOL_RESULT_TEXT_BYTES =>
            {
                cache
                    .entries
                    .insert(key, CachedToolResultEntry::Replace(new_text.clone()));
                push_audit(
                    &mut rewrites,
                    meta,
                    turn,
                    call_id,
                    current_text.as_str(),
                    &new_text,
                );
                current_text = new_text;
            }
            Ok(Ok(ToolResultDecisionV15::Replace(_))) | Ok(Err(_)) | Err(_) => {
                if cancel.is_cancelled() {
                    continue;
                }
                let entry = apply_failure_policy(
                    meta,
                    turn,
                    call_id,
                    &mut current_text,
                    &mut rewrites,
                );
                cache.entries.insert(key, entry);
            }
        }
    }

    ToolResultChainOutcome {
        effective_text: current_text,
        rewrites,
        wall_clock_ms: spent_ms,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::Mutex;

    use futures::future::BoxFuture;

    use super::*;
    use crate::contracts::AgentError;
    use crate::extensions::PluginRef;

    enum MockResponse {
        Keep,
        Replace(String),
        Fail,
        Pending,
    }

    struct MockExtensions {
        responses: Mutex<VecDeque<MockResponse>>,
        calls: Mutex<Vec<(String, ToolResultInputV15)>>,
    }

    impl MockExtensions {
        fn new(responses: Vec<MockResponse>) -> Self {
            Self {
                responses: Mutex::new(responses.into()),
                calls: Mutex::new(Vec::new()),
            }
        }

        fn call_count(&self) -> usize {
            self.calls.lock().unwrap().len()
        }

        fn calls(&self) -> Vec<(String, ToolResultInputV15)> {
            self.calls.lock().unwrap().clone()
        }
    }

    impl AgentExtensions for MockExtensions {
        fn invoke_after_tool_result<'a>(
            &'a self,
            plugin_id: &'a str,
            input: ToolResultInputV15,
            _cancel: CancellationToken,
        ) -> BoxFuture<'a, Result<ToolResultDecisionV15, AgentError>> {
            let plugin_id = plugin_id.to_owned();
            let response = self.responses.lock().unwrap().pop_front();
            self.calls.lock().unwrap().push((plugin_id, input));
            Box::pin(async move {
                match response.unwrap_or(MockResponse::Keep) {
                    MockResponse::Keep => Ok(ToolResultDecisionV15::Keep),
                    MockResponse::Replace(text) => Ok(ToolResultDecisionV15::Replace(text)),
                    MockResponse::Fail => Err(AgentError::ToolFailed),
                    MockResponse::Pending => std::future::pending().await,
                }
            })
        }
    }

    fn meta(
        id: &str,
        name: &str,
        on_failure: FailurePolicyV15,
        timeout_ms: u32,
    ) -> PluginToolResultHookMeta {
        PluginToolResultHookMeta {
            plugin: PluginRef {
                id: id.to_owned(),
                name: name.to_owned(),
                version: "1.5.0".to_owned(),
                package_digest: "digest".to_owned(),
            },
            timeout_ms,
            on_failure,
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "test helper mirrors the chain entry point"
    )]
    async fn run(
        extensions: &MockExtensions,
        plugins: &[PluginToolResultHookMeta],
        cache: &mut ToolResultRewriteCache,
        turn: u32,
        original_text: &str,
        is_pruned_or_offloaded: bool,
        remaining_hook_budget_ms: u64,
    ) -> ToolResultChainOutcome {
        apply_after_tool_result_chain(
            extensions,
            plugins,
            cache,
            "session-1",
            "run-1",
            turn,
            "call-1",
            "read_file",
            "{\"path\":\"a\"}",
            original_text,
            false,
            is_pruned_or_offloaded,
            remaining_hook_budget_ms,
            CancellationToken::new(),
        )
        .await
    }

    #[test]
    fn truncate_utf8_bytes_respects_char_boundaries() {
        let text = "a你b";
        assert_eq!(truncate_utf8_bytes(text, 3), ("a", true));
        assert_eq!(truncate_utf8_bytes(text, 4), ("a你", true));
        assert_eq!(truncate_utf8_bytes(text, 5), ("a你b", false));
        let emoji = "😀😀";
        assert_eq!(truncate_utf8_bytes(emoji, 5), ("😀", true));
        assert_eq!(truncate_utf8_bytes("", 0), ("", false));
    }

    #[tokio::test]
    async fn keep_and_skip_preserve_text_over_64k_verbatim() {
        let original = "a".repeat(MAX_TOOL_RESULT_TEXT_BYTES + 1_000);
        let extensions = MockExtensions::new(vec![MockResponse::Keep]);
        let plugins = vec![meta("keep", "Keep", FailurePolicyV15::Block, 500)];
        let mut cache = ToolResultRewriteCache::new();
        let outcome = run(&extensions, &plugins, &mut cache, 1, &original, false, 1_000).await;
        assert_eq!(outcome.effective_text, original);
        assert!(outcome.rewrites.is_empty());
        assert_eq!(extensions.call_count(), 1);
        let calls = extensions.calls();
        assert!(calls[0].1.output_truncated);
        assert_eq!(calls[0].1.output_text.len(), MAX_TOOL_RESULT_TEXT_BYTES);

        let extensions = MockExtensions::new(vec![MockResponse::Fail]);
        let plugins = vec![meta("skip", "Skip", FailurePolicyV15::Skip, 500)];
        let mut cache = ToolResultRewriteCache::new();
        let outcome = run(&extensions, &plugins, &mut cache, 1, &original, false, 1_000).await;
        assert_eq!(outcome.effective_text, original);
        assert!(outcome.rewrites.is_empty());
        assert_eq!(extensions.call_count(), 1);
    }

    #[tokio::test]
    async fn oversized_replace_is_treated_as_failure_skip_or_block() {
        let original = "original";
        let oversized = "x".repeat(MAX_TOOL_RESULT_TEXT_BYTES + 1);

        let extensions = MockExtensions::new(vec![MockResponse::Replace(oversized.clone())]);
        let plugins = vec![meta("skip", "Skip", FailurePolicyV15::Skip, 500)];
        let mut cache = ToolResultRewriteCache::new();
        let outcome = run(&extensions, &plugins, &mut cache, 1, original, false, 1_000).await;
        assert_eq!(outcome.effective_text, original);
        assert!(outcome.rewrites.is_empty());
        assert_eq!(extensions.call_count(), 1);

        let extensions = MockExtensions::new(vec![MockResponse::Replace(oversized)]);
        let plugins = vec![meta("block", "Block", FailurePolicyV15::Block, 500)];
        let mut cache = ToolResultRewriteCache::new();
        let outcome = run(&extensions, &plugins, &mut cache, 1, original, false, 1_000).await;
        assert_eq!(
            outcome.effective_text,
            "[Plugin Block failed while processing tool result]"
        );
        assert_eq!(outcome.rewrites.len(), 1);
        assert_eq!(
            outcome.rewrites[0].rewritten_text,
            outcome.effective_text
        );
        assert_eq!(outcome.rewrites[0].original_text, original);
        assert_eq!(outcome.rewrites[0].plugin_id, "block");
        assert_eq!(outcome.rewrites[0].plugin_version, "1.5.0");
        assert_eq!(outcome.rewrites[0].turn, 1);
    }

    #[tokio::test]
    async fn plugins_chain_in_order_and_replay_from_per_run_cache() {
        let extensions = MockExtensions::new(vec![
            MockResponse::Replace("first".to_owned()),
            MockResponse::Replace("second".to_owned()),
        ]);
        let plugins = vec![
            meta("p1", "One", FailurePolicyV15::Skip, 500),
            meta("p2", "Two", FailurePolicyV15::Skip, 500),
        ];
        let mut cache = ToolResultRewriteCache::new();
        let outcome = run(&extensions, &plugins, &mut cache, 1, "orig", false, 1_000).await;
        assert_eq!(outcome.effective_text, "second");
        assert_eq!(outcome.rewrites.len(), 2);
        assert_eq!(outcome.rewrites[0].original_text, "orig");
        assert_eq!(outcome.rewrites[0].rewritten_text, "first");
        assert_eq!(outcome.rewrites[1].original_text, "first");
        assert_eq!(outcome.rewrites[1].rewritten_text, "second");
        let calls = extensions.calls();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].0, "p1");
        assert_eq!(calls[1].0, "p2");
        assert_eq!(calls[1].1.output_text, "first");
        assert_eq!(cache.entries.len(), 2);

        let replayed = run(&extensions, &plugins, &mut cache, 2, "orig", false, 1_000).await;
        assert_eq!(replayed.effective_text, "second");
        assert_eq!(replayed.wall_clock_ms, 0);
        assert!(replayed.rewrites.is_empty());
        assert_eq!(extensions.call_count(), 2);
        assert_eq!(cache.entries.len(), 2);
    }

    #[tokio::test]
    async fn cache_is_bypassed_when_tool_result_is_pruned_or_offloaded() {
        let extensions = MockExtensions::new(vec![
            MockResponse::Replace("rewritten".to_owned()),
            MockResponse::Replace("not-used".to_owned()),
        ]);
        let plugins = vec![meta("replace", "Replace", FailurePolicyV15::Skip, 500)];
        let mut cache = ToolResultRewriteCache::new();
        let first = run(&extensions, &plugins, &mut cache, 1, "orig", false, 1_000).await;
        assert_eq!(first.effective_text, "rewritten");
        assert_eq!(extensions.call_count(), 1);

        let bypassed = run(&extensions, &plugins, &mut cache, 1, "orig", true, 1_000).await;
        assert_eq!(bypassed.effective_text, "orig");
        assert!(bypassed.rewrites.is_empty());
        assert_eq!(bypassed.wall_clock_ms, 0);
        assert_eq!(extensions.call_count(), 1);

        let hits_pruned = run(&extensions, &plugins, &mut cache, 1, "orig", false, 1_000).await;
        assert_eq!(hits_pruned.effective_text, "rewritten");
        assert_eq!(hits_pruned.wall_clock_ms, 0);
        assert_eq!(extensions.call_count(), 1);
    }

    #[tokio::test]
    async fn arguments_and_output_are_truncated_at_utf8_boundaries() {
        let arguments = "你".repeat(4_000);
        let original = "😀".repeat(20_000);
        let extensions = MockExtensions::new(vec![MockResponse::Keep]);
        let plugins = vec![meta("keep", "Keep", FailurePolicyV15::Skip, 500)];
        let mut cache = ToolResultRewriteCache::new();
        let outcome = apply_after_tool_result_chain(
            &extensions,
            &plugins,
            &mut cache,
            "session-1",
            "run-1",
            1,
            "call-1",
            "read_file",
            &arguments,
            &original,
            true,
            false,
            1_000,
            CancellationToken::new(),
        )
        .await;
        assert_eq!(outcome.effective_text, original);
        let calls = extensions.calls();
        let input = &calls[0].1;
        assert!(input.arguments_truncated);
        assert!(input.arguments_json.len() <= MAX_TOOL_ARGUMENTS_INPUT_BYTES);
        assert_eq!(input.arguments_json.len() % 3, 0);
        assert_eq!(input.arguments_json, "你".repeat(2_730));
        assert!(input.output_truncated);
        assert!(input.output_text.len() <= MAX_TOOL_RESULT_TEXT_BYTES);
        assert_eq!(input.output_text.len() % 4, 0);
        assert_eq!(input.output_text, "😀".repeat(16_384));
        assert!(input.is_error);
        assert_eq!(input.session_id, "session-1");
        assert_eq!(input.run_id, "run-1");
        assert_eq!(input.call_id, "call-1");
        assert_eq!(input.tool_name, "read_file");
    }

    #[tokio::test]
    async fn timeout_and_error_follow_failure_policy() {
        let extensions = MockExtensions::new(vec![MockResponse::Pending]);
        let plugins = vec![meta("timeout", "Timeout", FailurePolicyV15::Block, 10)];
        let mut cache = ToolResultRewriteCache::new();
        let outcome = run(&extensions, &plugins, &mut cache, 1, "orig", false, 1_000).await;
        assert_eq!(
            outcome.effective_text,
            "[Plugin Timeout failed while processing tool result]"
        );
        assert_eq!(outcome.rewrites.len(), 1);

        let extensions = MockExtensions::new(vec![MockResponse::Fail]);
        let plugins = vec![meta("error", "Error", FailurePolicyV15::Skip, 500)];
        let mut cache = ToolResultRewriteCache::new();
        let outcome = run(&extensions, &plugins, &mut cache, 1, "orig", false, 1_000).await;
        assert_eq!(outcome.effective_text, "orig");
        assert!(outcome.rewrites.is_empty());
    }

    #[tokio::test]
    async fn exhausted_budget_follows_failure_policy_without_calling_extensions() {
        let extensions = MockExtensions::new(vec![MockResponse::Replace("late".to_owned())]);
        let plugins = vec![meta("block", "Block", FailurePolicyV15::Block, 500)];
        let mut cache = ToolResultRewriteCache::new();
        let blocked = "[Plugin Block failed while processing tool result]";
        let outcome = run(&extensions, &plugins, &mut cache, 1, "orig", false, 0).await;
        assert_eq!(outcome.effective_text, blocked);
        assert_eq!(outcome.rewrites.len(), 1);
        assert_eq!(outcome.rewrites[0].original_text, "orig");
        assert_eq!(outcome.wall_clock_ms, 0);
        let replayed = run(&extensions, &plugins, &mut cache, 2, "orig", false, 0).await;
        assert_eq!(replayed.effective_text, blocked);
        assert!(replayed.rewrites.is_empty());
        assert_eq!(extensions.call_count(), 0);

        let plugins = vec![meta("skip", "Skip", FailurePolicyV15::Skip, 500)];
        let skipped = run(&extensions, &plugins, &mut cache, 1, "orig", false, 0).await;
        assert_eq!(skipped.effective_text, "orig");
        assert!(skipped.rewrites.is_empty());
        assert_eq!(extensions.call_count(), 0);
        let retried = run(&extensions, &plugins, &mut cache, 2, "orig", false, 1_000).await;
        assert_eq!(retried.effective_text, "late");
        assert_eq!(extensions.call_count(), 1);
    }

    #[tokio::test]
    async fn failed_plugins_are_cached_and_not_invoked_again() {
        let oversized = "x".repeat(MAX_TOOL_RESULT_TEXT_BYTES + 1);
        for response in [
            MockResponse::Fail,
            MockResponse::Pending,
            MockResponse::Replace(oversized),
        ] {
            let extensions = MockExtensions::new(vec![response, MockResponse::Fail]);
            let plugins = vec![
                meta("block", "Block", FailurePolicyV15::Block, 10),
                meta("skip", "Skip", FailurePolicyV15::Skip, 500),
            ];
            let mut cache = ToolResultRewriteCache::new();
            let first = run(&extensions, &plugins, &mut cache, 1, "orig", false, 1_000).await;
            assert_eq!(first.rewrites.len(), 1);
            assert_eq!(extensions.call_count(), 2);
            let replayed = run(&extensions, &plugins, &mut cache, 2, "orig", false, 1_000).await;
            assert_eq!(
                replayed.effective_text,
                "[Plugin Block failed while processing tool result]"
            );
            assert_eq!(replayed.effective_text, first.effective_text);
            assert!(replayed.rewrites.is_empty());
            assert_eq!(replayed.wall_clock_ms, 0);
            assert_eq!(extensions.call_count(), 2);
        }
    }

    #[tokio::test]
    async fn cancelled_failure_is_neither_blocked_nor_cached() {
        let extensions = MockExtensions::new(vec![MockResponse::Fail]);
        let plugins = vec![meta("block", "Block", FailurePolicyV15::Block, 500)];
        let mut cache = ToolResultRewriteCache::new();
        let cancel = CancellationToken::new();
        cancel.cancel();
        let outcome = apply_after_tool_result_chain(
            &extensions,
            &plugins,
            &mut cache,
            "session-1",
            "run-1",
            1,
            "call-1",
            "read_file",
            "{}",
            "orig",
            false,
            false,
            1_000,
            cancel,
        )
        .await;
        assert_eq!(outcome.effective_text, "orig");
        assert!(outcome.rewrites.is_empty());
        assert_eq!(extensions.call_count(), 1);
        assert!(cache.entries.is_empty());
    }

    #[tokio::test]
    async fn separate_caches_are_isolated() {
        let extensions = MockExtensions::new(vec![
            MockResponse::Replace("one".to_owned()),
            MockResponse::Replace("two".to_owned()),
        ]);
        let plugins = vec![meta("replace", "Replace", FailurePolicyV15::Skip, 500)];
        let mut first_cache = ToolResultRewriteCache::new();
        let first = run(&extensions, &plugins, &mut first_cache, 1, "orig", false, 1_000).await;
        assert_eq!(first.effective_text, "one");
        let mut second_cache = ToolResultRewriteCache::new();
        let second = run(&extensions, &plugins, &mut second_cache, 1, "orig", false, 1_000).await;
        assert_eq!(second.effective_text, "two");
        assert_eq!(extensions.call_count(), 2);
    }
}
