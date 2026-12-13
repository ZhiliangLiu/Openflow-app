# Snapshot and event resubscription have no concurrency cases

Module: agent

## Background

The old version, `master:apps/web/src/components/agent/replyStream.ts`, relied on incremental events to restore the interface; today `AgentRuntime::subscribe` registers the broadcast receiver first and then builds the `SessionSnapshot`, and `EventStream` uses the snapshot sequence number to drop duplicate events and returns `ResyncRequired` when lagging. Current tests cover only linear runs and subscribing after completion, not concurrent increments produced while the snapshot is being built, slow subscribers falling behind, in-flight questions or terminal-state retention.

## Current gap

- There is no test that events produced while the snapshot is being built are neither lost nor duplicated.
- There is no test of `ResyncRequired` after the broadcast channel fills, or of resubscribing.
- There is no test of consistency between the in-flight assistant's `streaming` message, a pending question and the `Done` terminal state in the snapshot.
- The interface state reconstructed from a new snapshot plus subsequent events has not been compared with the persisted session.

## Impact

The UI may show duplicate text on resubscription, miss the final increment or lose the terminal state; a slow consumer may keep receiving `ResyncRequired` and never recover to a consistent snapshot. Current regressions cannot detect these timing problems.

## Suggested next steps

1. After the [agent work order](../../docs/migration/tasks/agent.md) is complete, use blocking models and controllable broadcast capacity in `crates/agent/tests/resubscribe.rs` to construct concurrent snapshot and increment cases, and assert monotonic sequence numbers with no duplicate blocks.
2. Pause a subscriber, then resume it; assert that it receives `ResyncRequired` once, ends the stream, and recovers from a new snapshot.
3. Cover a suspended tool question, cancellation, failure terminal states and subagent event forwarding.
4. Closing condition: `cargo test -p agent --locked --test integration resubscribe::` passes and asserts that the final snapshot matches the projection of the persisted session record log.

## Related

- [agent module specification](../../docs/architecture/modules/agent.md)
- [agent work order](../../docs/migration/tasks/agent.md)
- `crates/agent/src/runtime.rs`
