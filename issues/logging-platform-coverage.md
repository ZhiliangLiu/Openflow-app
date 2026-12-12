# logging is verified only on macOS; Windows/Linux and power loss are untested

Module: logging

## Background

`logging` uses local SQLite/WAL, file permissions, file-lock detection, a fallback file and an exit deadline. The module specification requires verifying log directory permissions, file locking, WAL, the stderr notice when the fallback file fails and the exit deadline separately on macOS, Windows and Linux, and distinguishing a forced process kill from a device power loss.

## Current gap

File permissions, ACLs, file locking, WAL behavior and the exit deadline on real Windows and Linux are untested; the recent-commit loss boundary after device power loss, directory sync and `synchronous=NORMAL` is not recorded. Whether the log directory passed by `app` inherits ACLs on Windows is also unverified.

## Impact

Other platforms may fail to create the log database, leak log directory permissions, block shutdown while a file is locked, or leave inconsistent WAL/fallback files after power loss. Without this evidence, logging cannot be claimed reliable outside macOS.

## Suggested next steps

1. Per LOG-8, run `cargo test -p logging --locked` on Windows and Linux CI, covering file locking, read-only directories and unwritable directories.
2. On Windows, use `icacls` to verify that the log directory and export directory ACLs contain neither `Everyone` nor `BUILTIN\Users`; Windows GUI programs have no visible stderr, so also verify that the startup failure file and `status()` are visible degradation signals.
3. Per the two-phase commands in LOG-8, restart after a forced process kill and after a virtual-machine power loss, and check SQLite integrity, WAL recovery and the recent-commit loss range.
4. Closing condition: tests on all three platforms and the power-loss records are written into acceptance; a platform that does not pass is explicitly marked unsupported in the module specification.

## Related

- [logging module specification](../docs/architecture/modules/logging.md#acceptance-and-testing)
- [logging work order](../docs/migration/tasks/logging.md)
- Fix task: [LOG-8](../docs/migration/tasks/remediation.md#log-8)
- [Startup failure file gap](../archive/issues/logging-startup-failure-file.md)
- [Database implementation](../crates/logging/src/database.rs)
- [Fallback implementation](../crates/logging/src/fallback.rs)
