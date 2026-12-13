# Log fields have no content-leak regression tests

Module: agent

## Background

The old version's run log in `master:apps/server/src/agent/runtime/index.ts` records only task and tool status; the current run log uses `logging::info!`/`warn!`/`error!` to record session ID, run ID, duration and stable codes. The module specification requires that prompts, reply content, attachment bodies and tool arguments do not enter `info` or above.

There is currently no test that captures the log sink; the log fields in `execute_run`, `model_turn`, `execute_tools` and the automation path can only be checked by hand.

## Current gap

- Nothing asserts that `info`/`warn`/`error` contain no prompts, replies, attachment bodies or tool arguments.
- The log fields for tool errors, model errors, retries, compaction and automation claiming are not covered.
- There is no verification of error-code chains and the associated `error.id` field.

## Impact

Later changes may write user content or secrets to logs, causing privacy leaks; missing structured fields also reduce the ability to diagnose failures.

## Suggested next steps

1. After the [agent work order](../../docs/migration/tasks/agent.md) is complete, record run logs with a `tracing` capturer in `crates/agent/tests/logging.rs`, covering normal, tool failure, model failure, retry, compaction, cancellation and automation-claim paths.
2. Assert that `info` and above contain only IDs, counts, byte sizes, durations and stable codes, and that `debug` does not contain the original external message.
3. Closing condition: `cargo test -p agent --locked --test integration logging::` passes.

## Related

- [agent module specification](../../docs/architecture/modules/agent.md)
- [agent work order](../../docs/migration/tasks/agent.md)
- `crates/agent/src/runtime.rs`
