# Pi patch behavior has no per-item regression cases

Module: agent

## Background

The module specification requires reproducing the queue identity, cancellation, retry, compaction and CJK estimation behavior of `patches/piAgentCore.patch` and `patches/piCodingAgent.patch`. The current implementation has its own run loop, and tests cover the basic queue, cancellation, tool calls and session migration, but do not compare against the patches item by item.

## Current gap

- Nothing verifies that messages with the same text but different IDs do not affect each other, that a dequeued message cannot be edited, or that cancellation preserves a custom message already taken from the queue.
- Nothing verifies that a retry replaces the failed fragment, that a run continues after compaction, that cancellation ends compaction, or that custom messages that should be archived are preserved.
- Nothing uses old-patch fixtures to compare the behavior of counting CJK segments as four estimated characters and dividing by four.
- Nothing covers the combination of queue promotion, one-time `followUp` consumption and retrieving the queue after cancellation.

## Impact

Edge behavior fixed by the old patches may regress in the Rust implementation, showing up as edits applied to the wrong message, duplicate consumption after cancellation, duplicate billing on retry, or a shifted compaction cut point.

## Suggested next steps

1. Extract a behavior list from both patches and add corresponding scripted-model/fake-tool cases in `crates/agent/tests/patches.rs`, with the patch item identifier in each test name.
2. Compare CJK and ordinary-character estimation results on fixed text samples, recording differences from the old version's compaction cut points.
3. Cover the interleaved order of cancellation, retry and compaction, preserving committed tool results and queue revisions.
4. Closing condition: `cargo test -p agent --locked --test patches` passes, and every patch behavior can be matched by test name.

## Related

- [agent module specification](../../docs/architecture/modules/agent.md)
- [agent work order](../../docs/migration/tasks/agent.md)
- `patches/piAgentCore.patch`
- `patches/piCodingAgent.patch`
- `crates/agent/tests/runtime.rs`
