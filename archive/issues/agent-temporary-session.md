# There is no temporary session for AI scene setup

Module: agent

## Background

The old version, `master:apps/server/src/utils/singleAgent/index.ts` and `routes/singleAgent/*`, provides an in-memory-only temporary conversation: the caller supplies tool references or client-side tools, a system prompt and an optional directory; each run interacts through streaming events, client tools complete by returning results, and pause, resume, stop, close and question answering are supported. `AssistantPort` in the `previz` module uses it through `app`. The [temporary sessions](../../docs/architecture/modules/agent.md#temporary-sessions) section of the module specification defines the native API.

## Current gap

`crates/agent` has no temporary session API at all: no `create_temporary`, `run_temporary`, `control_temporary` or `submit_client_tool_result`, no round-trip events for client tools, and no pause/resume state machine; `AssistantPort` in `previz` therefore has nothing to adapt to.

## Impact

AI scene setup and conversation are unavailable; `previz` can only be tested with a fake port.

## Suggested next steps

1. In [AG-9](../../docs/migration/tasks/remediation.md#ag-9), add `crates/agent/src/temporary.rs` implementing the session table, one run at a time, client tool round trips, pause/resume/stop/close and run ID validation; the contract is provided by [AG-1](../../docs/migration/tasks/remediation.md#ag-1).
2. `app` creates and deletes the private working directory and adapts `AssistantPort`.
3. Closing condition: `cargo test -p agent --locked --test integration temporary::` passes, covering client tool round trips, pause and resume, stop, ending pending calls on close, rejection of mismatched run IDs, and `agent.run_active` for a duplicate run.

## Related

- [agent module specification](../../docs/architecture/modules/agent.md)
- [agent work order](../../docs/migration/tasks/agent.md)
- [remediation work order AG-1](../../docs/migration/tasks/remediation.md#ag-1)
- [remediation work order AG-9](../../docs/migration/tasks/remediation.md#ag-9)
- [previz module specification](../../docs/architecture/modules/previz.md)
- [remediation APP-11](../../docs/migration/tasks/remediation.md#app-11)
