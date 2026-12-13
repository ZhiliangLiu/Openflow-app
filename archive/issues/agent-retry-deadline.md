# Retry waits have no upper bound, and a steering message wakes the run only to resend the old request

Module: agent

## Background

The old retry was driven by Pi: a single wait was limited by `maxRetryDelayMs` (60000 by default in 0.85.1's `settings-manager.js`), and the run stopped waiting beyond that; only queued steering user messages woke the backoff (`wakeRetryForSteering` in `master:apps/server/src/agent/runtime/requests.ts`), after which Pi started a new request with the latest context including the steering message. Item 6 of the module specification's [one conversation turn](../../docs/architecture/modules/agent.md#one-conversation-turn) states the native rule.

## Current gap

`retry_wait` in `crates/agent/src/runtime.rs` uses the provider's `Retry-After` verbatim as the wait time with no upper bound, so a very large suggested value can leave the run hanging for a long time; it is also woken by any queue change (including appended messages), and after waking, `model_turn` continues resending the same `request` built before the wait, so the steering message does not enter that request.

## Impact

A rate-limiting provider may leave the run unresponsive for a long time; after the user steers during backoff, the model still answers from the old context, and the steering message is only seen on the next turn.

## Suggested next steps

1. In [AG-5](../../docs/migration/tasks/remediation.md#ag-5), cap `retry_wait` at 60 seconds (beyond that, do not wait and return that attempt's error), let only `steering` user messages wake the wait, and rebuild the request before sending after waking.
2. With an advanceable clock and a scripted model, cover `Retry-After` values of 59, 60 and 61 seconds, `followUp` not waking the wait, and the request including the steering message after a `steering` wake.
3. Closing condition: `cargo test -p agent --locked --test integration retry::deadline` passes.

## Related

- [agent module specification](../../docs/architecture/modules/agent.md)
- [agent work order](../../docs/migration/tasks/agent.md)
- [remediation work order AG-5](../../docs/migration/tasks/remediation.md#ag-5)
- [agent-retry-fragment-persistence](agent-retry-fragment-persistence.md)
