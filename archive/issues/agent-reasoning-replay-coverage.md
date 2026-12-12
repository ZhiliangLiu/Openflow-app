# The scope and exclusions of reasoning replay are not yet verified

Module: agent

## Background

The old version's `master:apps/server/src/agent/runtime/requests.ts` already binds protocol signatures and encrypted reasoning data to thinking blocks; the module specification requires assistant thinking blocks to optionally store `openflowReasoningReplay { providerId, protocol, connectionRevision, data }`; replay happens only for blocks that finished normally and were committed, and the current provider, protocol and connection revision are checked before replay. Snapshots, events, tool arguments, summary inputs and logs must exclude the opaque data.

Today `persist_assistant` in `crates/agent/src/runtime.rs` writes this extension, and `reasoning_replay` in `build_context` already checks provider, protocol and connection revision; tests do not cover reopening a session, switching provider/protocol/connection, failed or cancelled streams, or exclusion from snapshots and logs.

## Current gap

- No scripted model captures the next request, so there is no assertion on whether replay is sent.
- The drop behavior for a changed `connectionRevision`, the same provider with a different connection, a different protocol and a different providerId is not covered.
- Nothing asserts that failed or cancelled assistant blocks produce no replay data, or that snapshots, events and logs contain no `data`.

## Impact

Reasoning signatures or encrypted data may be replayed on the wrong connection, causing provider rejection or a privacy leak; normal replay may also be lost after a reopen, breaking the chain of thought. Current regressions cannot detect these behavior changes.

## Suggested next steps

1. After the [agent work order](../../docs/migration/tasks/agent.md) is complete, add a scripted model that records `TextRequest` in `crates/agent/tests/replay.rs`, and read `openflowReasoningReplay` from assistant thinking.
2. Cover reopen with the same provider and protocol, switching provider, switching protocol, changing the connection revision, failed streams, cancelled streams and tool arguments; assert that snapshots, `AgentEvent`s and captured logs contain no raw `data` node.
3. Closing condition: `cargo test -p agent --locked --test replay` passes, and the next request for the same session is compared with the old version.

## Related

- [agent module specification](../../docs/architecture/modules/agent.md)
- [agent work order](../../docs/migration/tasks/agent.md)
- `crates/agent/src/runtime.rs`
- `crates/agent/src/session.rs`
