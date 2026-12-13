# Run teardown and queue handoff do not guarantee that accepted interjections and follow-up messages are delivered or preserved

Module: agent

## Background

In the old version, runs are driven by the turn loop of `@earendil-works/pi-agent-core` 0.85.1 (`master:apps/server/package.json`; the loop is in that package's `dist/agent-loop.js`): after each turn it re-reads the interjection queue, keeps requesting the model while interjections remain, and only then takes follow-up messages; when there are none, the run ends. The [agent module specification](../../docs/architecture/modules/agent.md#queues-and-cancellation) states that new messages during a run enter `steering` or `followUp`: `steering` is injected before the next model request, and `followUp` is submitted when the current loop would otherwise end; after cancellation, messages not yet taken are retained by the session and the caller can still retrieve them by the original run ID.

The current implementation in `crates/agent/src/runtime.rs` decides "message accepted" and "will the run still take from the queue" separately:

- `AgentRuntime::send` puts the message into `QueueState` and returns `SendOutcome::Queued` whenever `SessionState::active_run_id` has a value, and also emits `AgentEvent::Accepted`.
- `run_loop` calls `drain_queue(.., DeliveryMode::Steer, ..)` at the start of each turn; after the model finishes with `FinishReason::Stop` it calls only `drain_queue(.., DeliveryMode::FollowUp, ..)`, and returns `RunOutcome::Completed` when there are no follow-up messages.
- `start_prepared` calls `RunControl::finish` only after `execute_run` returns; `finish` publishes `AgentEvent::Done` first, then calls `SessionState::clear_active`.
- `drain_queue` removes all interjection items from `QueueState` under a single lock, increments the revision and publishes `AgentEvent::Queue`, then calls `append_user` for each item.

These places were written for single-threaded ordering when `runtime.rs` was split, and no tests target interleavings between run teardown and concurrent `send`; the existing `queue_edit_and_stop_cancel_active_run` in `crates/agent/tests/runtime.rs` and the interjection cases in `crates/agent/tests/retry.rs` cover only runs that are still requesting or backing off.

## Current gap

- **Interjections in the last turn are not delivered.** A `DeliveryMode::Steer` message that arrives while the model is streaming the final answer stays in `QueueState::steering`; when the turn ends with `FinishReason::Stop`, `run_loop` takes only `follow_up` and the run goes straight to `Completed`.
- **Messages accepted in the wrap-up window are not delivered.** Between the last `drain_queue` returning `None` in `run_loop` and `RunControl::finish` calling `clear_active`, `active_run_id` still points at the run that is finishing. A `send` with `delivery` then returns `Queued`, emits `Accepted`, and the message enters a run that will never take from the queue again; a `send` without `delivery` returns `AgentError::RunActive`. `finish` publishes `Done` before clearing the active run, so a subscriber that sends immediately upon receiving `Done` also falls into this window.
- **Queue items are removed before they are written.** When one `append_user` in `drain_queue` fails, the function returns the error directly and the run ends with `RunOutcome::Failed`; that item and the interjections after it that were not yet written have already been removed from `QueueState` and are not written to the session.
- In all three cases, messages stranded in `QueueState` are cleared by `send` when the next run first accepts a queued message, because `queue.run_id` differs, and the interface receives only a new `AgentEvent::Queue`.

## Impact

Messages the user interjects at the end of an answer, sends at the instant a run finishes, or queues while a session write fails are shown in the interface as "accepted", but the model never sees them. In the first two cases the messages are still in the queue and can be retrieved with `QueueCommand::Take` while idle, but they are never delivered automatically and are silently cleared when the next run accepts new messages; in the third case the message body is lost outright and cannot be retrieved. A caller that sends immediately after receiving `Done` may also occasionally get `RunActive`. There is no risk of duplicate payment.

## Suggested next steps

1. Owned by `agent`; fix this together with the queue and Thread input injection points in [AGX-9](../../docs/migration/tasks/agent.md#agx-9-turn-loop-and-runtime). If the current `crates/agent/src/runtime.rs` is modified before AGX-9, add the new tests alongside the implementation as AGX-9 step 3 migrates it, keeping the assertions unchanged.
2. When the turn would otherwise end, check `steering` first; if interjections exist, inject them and keep requesting the model, matching the old loop and the Codex turn behavior of "continue when there is pending input"; take `followUp` only afterward.
3. Put the decision "the queue is empty and the run will take no more messages" and closing the queue under the same `QueueState` lock: after closing, `send` no longer queues into that run, but treats it as no active run or returns a retryable error; `RunControl::finish` clears the active run before publishing `Done`, so a subscriber that sends immediately upon seeing `Done` succeeds.
4. `drain_queue` removes only items already written successfully to the session: dequeue each item after its write succeeds, or on failure put the unwritten items back at the head of the queue in their original order, increment the revision and publish `AgentEvent::Queue`, so callers can retrieve them by the original run ID, consistent with the specification's retention semantics on cancellation.
5. Closing condition: `cargo test -p agent --locked --test integration -- runtime:: retry::` passes, with new regression cases: `steering_during_final_answer_starts_another_request` (interject while the scripted model is streaming its final turn, assert that the next request contains the message and the run becomes `Completed` only after it); `send_racing_run_completion_is_delivered_or_rejected` (inject `send` between the last queue take and `Done`, assert that the message is either written to the session within this run or receives a retryable error or a new run, with no case of accepted-but-never-delivered); `steering_kept_when_append_fails` (make the session store fail when writing the first interjection, assert that all unwritten interjections can still be retrieved with `QueueCommand::Take`).

## Related

- [agent module specification: queues and cancellation](../../docs/architecture/modules/agent.md#queues-and-cancellation)
- [agent module specification: one conversation turn](../../docs/architecture/modules/agent.md#one-conversation-turn)
- [agent work order AGX-9](../../docs/migration/tasks/agent.md#agx-9-turn-loop-and-runtime)
- [Run snapshot and event resubscription lack concurrency cases](agent-event-resubscribe-coverage.md)
- `crates/agent/src/runtime.rs`
- `crates/agent/tests/runtime.rs`
