# Nothing is visible after a logging initialization failure

Module: logging

## Background

When `init` fails before installing the subscriber, there are no logs to inspect, and Windows GUI programs have no visible stderr. The old Windows launcher wrote `app.log` on failure and showed a message box (`master:apps/desktop/native/startupLauncher.cs`). The module specification decides that when logging initialization fails, the app degrades and continues starting, and writes a startup failure file in a fixed user directory; see [startup failure file](../../docs/architecture/modules/logging.md#startup-failure-file).

## Current gap

- There is no `record_startup_failure`; the `LogError` returned by `init` can only be dropped by the caller or turned into an interface error.
- `crates/app/src/app.rs` returns `app.logging_unavailable` and aborts startup when `logging::init` fails, inconsistent with the design of degrading and continuing; that change belongs to `app`.
- The stderr hint when the fallback file fails is invisible in Windows GUI programs, with no other destination.

## Impact

When user directory permissions are abnormal or the log directory is occupied, the app either fails to start with no record, or starts with no logs and no reason. Support staff have no way to tell.

## Suggested next steps

1. LOG-1 adds the `record_startup_failure` signature, and LOG-3 implements fixed five-line content, 0600 permissions, rejection of links and rename-based replacement in `crates/logging/src/handle.rs`.
2. `app` calls it when `init` fails and continues starting (owned by [APP-3](../../docs/migration/tasks/remediation.md#app-3)).
3. Closing condition: `cargo test -p logging --locked --test integration logging::` covers the startup failure file content after an unavailable log directory, symlink rejection and repeated writes; the `app` integration test covers startup when logging is unavailable.

## Related

- [logging module specification › startup failure file](../../docs/architecture/modules/logging.md#startup-failure-file)
- [logging work order](../../docs/migration/tasks/logging.md)
- Fix tasks: [LOG-1](../../docs/migration/tasks/remediation.md#log-1), [LOG-3](../../docs/migration/tasks/remediation.md#log-3)
- [Initialization implementation](../../crates/logging/src/handle.rs)
- [Windows and Linux platforms not tested](../../issues/logging-platform-coverage.md)
