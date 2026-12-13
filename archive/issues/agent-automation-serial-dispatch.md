# The automation scheduler waits serially for each run to finish

Module: agent

## Background

The old `master:apps/server/src/agent/runtime/automations.ts` `tick` called `launch` for each due record, put the run into `activeRuns` and immediately continued with other records; different automations could run in parallel, and a single record was protected against duplicate claiming by `runs[0].status === "running"`.

The current `crates/agent/src/automation.rs` `scheduler_loop` calls `dispatch_due` and then waits directly for `run_handle.completion()`, without processing other due records in the meantime. Directory mapping, claiming and result merging are implemented, but the scheduler runs only one automation at a time.

## Current gap

- The scheduling loop does not claim other tasks before a run finishes, and holds the document and lease for the whole run, so updates and cancellation during that period have no path.
- A long run blocks all other tasks in the same scheduler until it completes, is cancelled or times out.
- `active` holds only a single `RunId` and cannot track multiple automation runs at once.
- On stop, only the currently active run can be cancelled; multiple parallel runs on the same data root cannot be wound down together.

## Impact

When several scheduled tasks become due at the same time, later tasks are delayed until the previous run finishes; time-sensitive tasks may miss their execution window. Long model requests significantly reduce automation throughput.

## Suggested next steps

1. In [AG-3](../../docs/migration/tasks/remediation.md#ag-3), restructure `AutomationManager` per the specification's [automation scheduling](../../docs/architecture/modules/agent.md#automation-scheduling-claiming-and-recovery): the manager always holds the document and lease; claiming is a short read-modify-write that re-reads on conflict; each `RunId` gets a completion task that merges its result into a freshly reloaded snapshot; updates and cancellation are allowed during a run.
2. Before claiming, check whether the session is busy, and retry after about 3 seconds if it is; on storage read/write errors, back off with increasing intervals; match directories uniformly through `AutomationStore::workspace_for_directory`; when claiming, keep only the most recent 30 entries in `runs`.
3. `stop_automations` propagates cancellation to all in-flight runs and waits within the overall deadline, returning `agent.shutdown_timeout` on timeout.
4. With an advanceable clock and scripted models, trigger two tasks at the same time and assert that both model requests start before the first run finishes; cover updates during a run, cancellation, busy-session retry, storage error backoff and cancellation of all runs.
5. Closing condition: `cargo test -p agent --locked --test integration automation::` passes.

## Related

- [agent module specification](../../docs/architecture/modules/agent.md)
- [agent work order](../../docs/migration/tasks/agent.md)
- [remediation work order AG-3](../../docs/migration/tasks/remediation.md#ag-3)
- `master:apps/server/src/agent/runtime/automations.ts`
- `crates/agent/src/automation.rs`
