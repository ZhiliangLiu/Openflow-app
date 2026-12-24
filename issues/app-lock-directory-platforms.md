# Project lock directories are resolved on all three platforms; Windows/Linux project-lock contention is unverified

Module: app

## Background

`app` uses a fixed application lock directory to coordinate multiple Openflow instances on the same machine editing the same project. The specification resolves it with a pure function `lock_directory(environment)`: macOS `$HOME/Library/Application Support/Openflow Locks/projects`, Windows `%LOCALAPPDATA%\Openflow\locks\projects`, Linux `$XDG_STATE_HOME/openflow/locks/projects` (falling back to `$HOME/.local/state/...`), resolved after logging starts; on failure only `open_project` returns `app.lock_directory_unavailable`, and locks exclude only the same OS user. Resolution on all three platforms and the startup order are implemented by [APP-3](../docs/migration/tasks/remediation.md#app-3).

## Current gap

- `crates/workspace/src/lease.rs` still uses Unix-only `std::os::fd` and `rustix` APIs; the Windows project lease is not implemented.
- `crates/app/tests/integration/lock_contention.rs` has no recorded contention results on Windows and Linux.
- `.github/workflows/rust-tests.yaml` defines a scheduled `cargo test --workspace` job on `ubuntu-24.04` and `macos-15`, which includes the `app` lock contention test, but a scheduled workflow runs only once the default branch contains the file, and there is no recorded result. It has no Windows job.

## Impact

On Windows `workspace` does not compile, because `lease.rs` and `platform.rs` use Unix-only APIs without a Windows branch, so there is no build that could open or lock a project. On Linux there is no evidence that the lease and the lock directory together keep two instances from editing the same project at once.

## Suggested next steps

1. Per [remediation `APP-10`](../docs/migration/tasks/remediation.md#app-10), first implement the Windows file lock and identity check for the `workspace` lease, then run `cargo test -p app --locked --test integration lock_contention::` once each on macOS, Windows and Linux.
2. Closing condition: when two processes compete for the same project on all three platforms, only one succeeds, and the result is recorded in the change description; if Windows still cannot implement it, mark it explicitly as unsupported in the module specification's "Open questions".

## Related

- [app module specification](../docs/architecture/modules/app.md#project-opening-and-locks)
- [app work order](../docs/migration/tasks/app.md)
- [remediation APP-10](../docs/migration/tasks/remediation.md#app-10)
- [lock directory implementation](../crates/app/src/directories.rs)
- [workspace lease implementation](../crates/workspace/src/lease.rs)
- [workspace platform issue](workspace-platform-coverage.md)
