# Failed retry fragments have no persistence or suppression record

Module: agent

## Background

In the old `master:apps/server/src/agent/runtime/requests.ts`, `auto_retry_start` finds the failed assistant message, and when the next generation actually starts it writes `openflowRetriedMessage { messageId }`; the history projection uses that to hide the failed fragment, while the original record and usage are kept.

The current `crates/agent`'s `RuntimeInner::model_turn` emits `AgentEvent::Retry` and clears uncommitted streaming deltas, but does not persist the failed fragment as an assistant message, and does not write `openflowRetriedMessage` when the retry succeeds.

## Current gap

- Partial text, thinking, tool calls and usage produced before a stream interruption or retry are not written to disk.
- `project_messages` already reads `openflowRetriedMessage`, but the runtime has no write path.
- After a retry, the session cannot distinguish "the failed fragment was replaced" from "no content was ever produced".

## Impact

When the user cancels or a network failure is retried, the interface may lose content or statistics that were visible before the failure; reopening the session cannot restore the old version's retry history. If failed-fragment archiving is implemented later without a suppression record, the history projection may show the failed content twice.

## Suggested next steps

1. In [AG-5](../../docs/migration/tasks/remediation.md#ag-5), when `consume_turn` returns a recoverable stream error, keep the collected `Turn` and use `append_message_map` to persist the assistant message with `stopReason: "error"` and the usage.
2. When the first event of the next attempt arrives, append `openflowRetriedMessage { messageId }` to suppress only that failed fragment; for behavior when a steering message arrives during backoff, see [agent-retry-deadline](agent-retry-deadline.md).
3. With a scripted model, cover failure on the first event, failure mid-stream, cancellation during backoff and a successful retry; keep committed records on cancellation.
4. Closing condition: `cargo test -p agent --locked --test integration retry::` passes, and it asserts that a reopened snapshot does not show the suppressed fragment.

## Related

- [agent module specification](../../docs/architecture/modules/agent.md)
- [agent work order](../../docs/migration/tasks/agent.md)
- [remediation work order AG-5](../../docs/migration/tasks/remediation.md#ag-5)
- `master:apps/server/src/agent/runtime/requests.ts`
- `crates/agent/src/runtime.rs`
