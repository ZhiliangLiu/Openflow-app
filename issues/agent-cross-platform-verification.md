# Data-root lease, sleep recovery and exit deadline are verified only on macOS

Module: agent

## Background

The old version, `master:apps/server/src/agent/runtime/automations.ts`, handles only a single-process event loop; automation depends on the cross-process lease of `AutomationStore::claim_scheduler`, the cancellable wait of `Clock`, and the exit deadline of `stop_automations`; time-zone rules use `chrono-tz`. Current tests run only locally on macOS, the lease is replaced by an in-memory fake, and there are no real file-lock, system-sleep or forced-exit samples.

The module specification requires verifying data-root exclusivity, sleep recovery, time-zone behavior and the exit deadline separately on macOS, Windows and Linux.

## Current gap

- There is no test of two processes competing for the same data-root lease.
- There is no coverage with a real `Clock` for system time jumps, sleep and wake, and the 60-second wall-clock recheck.
- There is no verification of how `stop_automations(timeout)` closes out timeouts under a running model request, tool execution or question wait.
- There are no fixed time-zone and daylight-saving samples run on Windows/Linux.

## Impact

Cross-process claiming may dispatch duplicates; after sleep, timers may be missed or run twice; exit may exceed the deadline or lose terminal states. There is no evidence for behavior on platforms other than macOS.

## Suggested next steps

1. After the [agent work order](../docs/migration/tasks/agent.md) is complete, use a real `AutomationStore` adapter (temporary directory plus file lock) in `crates/agent/tests/automation_process.rs` to start two child processes competing for the same data root, and assert that only one claims successfully.
2. Use an advanceable real clock to cover `next_schedule_at`, the 60-second recheck and the exit deadline; reuse the fixed samples for time zones and daylight saving.
3. Run the same sample set once each on macOS, Windows and Linux, and record platform differences in this file.
4. Closing condition: `cargo test -p agent --locked --test automation_process` and `cargo test -p agent --locked --test integration automation::` pass on all three platforms with the differences resolved; `cargo test -p app --locked` also passes.

## Related

- [agent module specification](../docs/architecture/modules/agent.md)
- [agent work order](../docs/migration/tasks/agent.md)
- `crates/agent/src/schedule.rs`
- `crates/agent/src/automation.rs`
