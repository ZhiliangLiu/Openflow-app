# `spawn_agent` waits for the child agent to finish before returning

Module: agent

## Background

multi-agent v2's `spawn_agent` should create a child agent and immediately return an identifiable target, with `wait_agent` responsible for waiting; the task tool in the old `master:apps/server/src/agent/runtime/subAgent.ts` starts tasks in parallel and aggregates results. Today `SpawnAgentTool` in `crates/agent/src/builtin_tools.rs` reuses the old `run_child` path and waits inside the tool call for the child session's terminal state before returning, so two consecutive `spawn_agent` calls run serially.

## Current gap

- The result of `spawn_agent` contains the final `status` and `result`, so the caller cannot continue working while the child agent runs.
- `wait_agent` can only wait for an already-finished child agent and cannot cover the main path of "start in parallel, then work".
- The concurrent generation case in `tests/team.rs` has been changed to two sequential `spawn_agent` calls and no longer covers parallelism.

## Impact

When several child agents must explore in parallel or modify different files, the parent run blocks until the first child agent finishes, losing multi-agent v2's parallelism; `interrupt_agent` cannot be used before `spawn_agent` returns.

## Suggested next steps

1. In `crates/agent/src/builtin_tools.rs`, change `SpawnAgentTool` execution to create the child session, register the run and immediately return `{file, status: running}`, with the terminal state and usage projected from child session records and events.
2. Make `wait_agent` also accept running targets, reusing the existing `peer_running` polling and cancellation logic.
3. Restore the concurrent generation case in `tests/team.rs`, assert that the model requests of both child runs have started before the first one finishes, and keep the `interrupt_agent`/`stop_agent` closing cases.
4. Closing condition: concurrent generation, waiting, interruption and usage aggregation all pass in `cargo test -p agent --locked --test integration team::`.

## Related

- [agent module specification](../../docs/architecture/modules/agent.md)
- [agent work order](../../docs/migration/tasks/agent.md)
- `crates/agent/src/builtin_tools.rs`
- `crates/agent/tests/team.rs`
