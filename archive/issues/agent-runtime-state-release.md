# Session and run state have no release path

Module: agent

## Background

`AgentRuntime` puts `SessionState` into `sessions: Mutex<HashMap<SessionKey, Arc<SessionState>>>` in `RuntimeInner::open_session`, and `RunControl` into `runs: Mutex<HashMap<RunId, Arc<RunControl>>>` in `prepare`. Neither map has a removal path today, and there is no `close_session` or `release_run` API.

The old `master:apps/server/src/agent/runtime/sessions.ts` deregistered active sessions when the project closed, released file locks and stopped access; automation's terminal run records were also replaced by later claims. The module specification requires the host to revoke access when a workspace closes, and terminal states to remain queryable after a run ends, but does not state how long state is retained.

## Current gap

- After a project is closed, `SessionState` and loaded session documents are still held by the runtime.
- `RunControl` for every completed run stays in `runs` forever, including the cancellation token and completion observers.
- `stop` still returns `Ok` for runs known to be terminal, without distinguishing "retained for re-fetch" from "released".

## Impact

A long-running app keeps growing memory as projects are switched and automations run; after a workspace closes, old session handles and event senders remain. Many automations and reruns make the run map grow without bound.

## Suggested next steps

1. [AG-1](../../docs/migration/tasks/remediation.md#ag-1) adds `AgentRuntime::close_session(&SessionHandle)` to the contract; [AG-7](../../docs/migration/tasks/remediation.md#ag-7) implements it: stop accepting new runs, wait for in-flight runs to finish, and release `SessionState`, the documents and the event sender.
2. After reaching a terminal state, `RunControl` is retained by weak reference until `Done` is taken by an observer, then released; `stop` returns `agent.run_not_found` for a released run, and started run handles, subscriptions and `RunCompletion` can still observe the terminal state after the session closes.
3. `app` calls `close_session` when a project closes.
4. Cover open/close/reopen, re-fetching a terminal state, sending after close, closing during a run and cleanup of many runs.
5. Closing condition: `cargo test -p agent --locked --test integration lifecycle::` passes, asserting that the same session can be reopened after close and that entries in both maps return to zero.

## Related

- [agent module specification](../../docs/architecture/modules/agent.md)
- [agent work order](../../docs/migration/tasks/agent.md)
- [remediation work order AG-1](../../docs/migration/tasks/remediation.md#ag-1)
- [remediation work order AG-7](../../docs/migration/tasks/remediation.md#ag-7)
- `crates/agent/src/runtime.rs`
