# Agent runtime panics outright when a session state lock is poisoned

Module: agent

## Background

The [Rust conventions](../../crates/AGENTS.md#rust-coding-guidelines) forbid panic-prone constructs in Openflow-written code, and the [agent work order](../../docs/migration/tasks/agent.md#2-implementer-rules) also requires no `unwrap` or `panic!` outside tests. `SessionState` in `crates/agent/src/runtime.rs` uses several `std::sync::Mutex` values to hold the session document, active run, queue, terminal state and streaming blocks. In the same file, `has_steering`, `wait_for_idle`, `close_session` and others already tolerate poisoning with `unwrap_or_else(|poisoned| poisoned.into_inner())`, and `temporary.rs`, `session_list.rs`, `automation.rs` and `builtin_tools.rs` use the same pattern; but the remaining calls moved out when `runtime.rs` was split still keep `.lock().expect("agent ... lock")`, without consistency.

## Current gap

- `crates/agent/src/runtime.rs` has 42, `crates/agent/src/context.rs` has 4, and `crates/agent/src/turn.rs` has 3 (the `streaming` locks near lines 194, 509 and 585) `expect` calls on locks in production code. They involve the five locks `document`, `active`, `queue`, `terminal` and `streaming`, covering `clear_active`, `active_run_id`, `is_running`, `RunControl::finish`, `send`, `queue`, `edit_queued`, `apply`, `commit_checked`, `run_loop` and `drain_queue`.
- There is no case asserting that after a lock is poisoned the session can still read a snapshot, stop a run or close.

## Impact

If any code holding these locks panics (including copied upstream code or a defect in a tool implementation), the lock is poisoned; afterward every `send`, `queue`, `subscribe`, `stop` and the `RunControl::finish` in run teardown for the same session panics again. The run may never reach a terminal state, `close_session` may hang or panic again while waiting for idle, and the session in the interface cannot recover without restarting the application. Committed session files are not corrupted by this.

## Suggested next steps

1. Owned by `agent`. While rewriting `runtime.rs`, `turn.rs` and `context.rs` in [AGX-9](../../docs/migration/tasks/agent.md#agx-9-turn-loop-and-runtime), change these 49 sites uniformly to the existing `unwrap_or_else(|poisoned| poisoned.into_inner())` pattern in the file, or extract a shared locking helper; do not switch to another panic-prone pattern.
2. Judge data consistency separately after the `document` lock is poisoned: during poisoning the document may be halfway through `mutate`, so `commit_checked` should return a stable error such as `AgentError::SessionInvalid` instead of continuing to write to disk; the other locks can take their inner value directly.
3. Closing condition: `rg 'expect\("agent [a-z ]*lock"\)' crates/agent/src` produces no output; `cargo test -p agent --locked --lib` gains `poisoned_session_locks_do_not_panic` (in `#[cfg(test)]`, have one thread panic while holding a lock, then call snapshot, `send`, `stop` and `close_session`, asserting that they return a result or a stable error without panicking), and `cargo test -p agent --locked --test integration -- runtime:: lifecycle::` passes.

## Related

- [agent module specification](../../docs/architecture/modules/agent.md#concurrency-constraints)
- [agent work order AGX-9](../../docs/migration/tasks/agent.md#agx-9-turn-loop-and-runtime)
- [Rust conventions](../../crates/AGENTS.md#rust-coding-guidelines)
- `crates/agent/src/runtime.rs`
- `crates/agent/src/turn.rs`
- `crates/agent/src/context.rs`
