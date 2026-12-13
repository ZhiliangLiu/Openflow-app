# A logging initialization failure blocks startup, and the lock directory is resolved before logging

Module: app

## Background

The specification requires the app to degrade and continue when logging initialization fails, register `app.logging_unavailable` in the capability snapshot, and write a startup failure file to the startup record directory; the lock directory is resolved after logging starts, and its failure affects only `open_project`. Today `App::start` in `crates/app/src/app.rs` first calls `project::project_lock_directory()?` and then `logging::init(...)`, returning `Err(app.logging_unavailable)` when logging fails. The logging specification also allows startup without logging.

## Current gap

- The startup order is the reverse of the specification.
- A logging failure terminates startup, with no degradation path, no startup failure file and no `startup_directory`.
- There is no test that "the app still starts when logging fails".

## Impact

Environment problems such as an unwritable log directory make the whole app fail to start, and the user cannot see why; a lock directory problem also blocks startup.

## Suggested next steps

1. Per [project opening and locks](../../docs/architecture/modules/app.md#project-opening-and-locks) and [degradation and failures](../../docs/architecture/modules/app.md#degradation-and-failures), implemented by [remediation `APP-3`](../../docs/migration/tasks/remediation.md#app-3).
2. Closing condition: `cargo test -p app --locked --test integration startup::` covers startup continuing when logging fails, the capability snapshot containing `app.logging_unavailable`, the startup failure file content, and a lock directory failure only making `open_project` fail.

## Related

- [app module specification](../../docs/architecture/modules/app.md#degradation-and-failures)
- [app work order](../../docs/migration/tasks/app.md)
- [remediation APP-3](../../docs/migration/tasks/remediation.md#app-3)
- [logging module specification](../../docs/architecture/modules/logging.md)
- `crates/app/src/app.rs`
