# Legacy cleanup of browser profile directories is not wired up, deletion failures are logged only, and Windows ACLs are unchecked

Module: connectors

## Background

The specification requires browser profile directories to live under `workspace`'s private temporary root (0700, swept at startup) and to be created atomically with owner-only permissions; `connectors` does not depend on `workspace`, and receives the directory injected by `app` only through `BrowserOptions::with_profile_root`, creates and deletes each process's profile directory under it, deletes it on process exit or reclamation, and leaves crash leftovers to the `workspace` startup sweep.

Current implementation:

- Creation: `create_profile_directory` in `crates/connectors/src/browser.rs` atomically creates `openflow-browser-<uuid>` under the injected root with `DirBuilder` (`mode(0o700)` on Unix), then `profile_directory_is_private` checks the type and permissions; the `profile_directory_is_private` test in `crates/connectors/tests/browser.rs` covers this.
- Injection: `crates/app/src/adapters/browser_view.rs` creates the directory with `PrivateTemporaryRoot::create_directory("connector-browser")` and passes it to `with_profile_root`.
- There are two deletion paths, both operating by path and not through `workspace`'s handle-relative deletion:
  - When the post-creation check fails, `create_profile_directory` calls `std::fs::remove_dir_all` synchronously inside the asynchronous `launch`.
  - On launch failure, in `discard_process` and when reclaiming the process, `remove_profile_directory` calls `tokio::fs::remove_dir_all`.
  - Both log only a single `debug` entry on failure, without retrying or reporting to the caller.

## Current gap

- `app` does not call `PrivateTemporaryRoot::sweep_abandoned` at startup (there is no call site under `crates/app/src`), so profile directories left by crashes and failed deletions have no cleanup path.
- A failed profile directory deletion produces only a `debug` log, invisible at the default log level, and is not retried on later reclamation or exit.
- On Windows, `profile_directory_is_private` is always true, and the profile directory ACL is not checked.

## Impact

Profile directories hold the cookies and site storage of isolated browser sessions. When a per-process directory cannot be deleted, it is cleared only when `app` removes the outer `connector-browser-*` directory; if the application crashes or the outer cleanup also fails, these directories remain under the data directory's `tmp/` until the user removes them by hand; the directories themselves are still 0700, so other users on the same machine cannot read them. On Windows, profile directories inherit the parent directory's ACL, which is not checked. The impact is limited to browser features.

## Suggested next steps

1. `app` calls `sweep_abandoned` once on the private temporary root at startup and calls `remove` on a `PrivateTemporaryDirectory` it still holds at exit, implemented by [remediation `APP-8`](../../docs/migration/tasks/remediation.md#app-8).
2. `connectors` raises profile directory deletion failures to `warn`, recording the stage and a stable code but not the path; change the cleanup in `create_profile_directory` so it does not block synchronously inside an async context (hand it to `tokio::fs` or the blocking thread pool).
3. Implement the Windows ACL check after the [`workspace` `owner_only` design](workspace-published-file-mode.md) is decided.
4. Closing condition: `cargo test -p connectors --locked --test integration browser::profile_directory_is_private` still passes; `app` gains `startup_sweeps_abandoned_browser_profiles`, and `cargo test -p app --locked --test integration startup::` asserts that a `connector-browser-*` directory left by a crash is deleted on the next startup.

## Related

- [connectors module specification](../../docs/architecture/modules/connectors.md#browser-contract)
- [connectors work order](../../docs/migration/tasks/connectors.md#t5-browser-tools-and-live-view)
- [remediation CN-7](../../docs/migration/tasks/remediation.md#cn-7)
- [remediation APP-8](../../docs/migration/tasks/remediation.md#app-8)
- [workspace module specification: data directory, asset library and private temporary root](../../docs/architecture/modules/workspace.md#data-directory-asset-library-and-private-temporary-root)
- `crates/connectors/src/browser.rs`
- `crates/app/src/adapters/browser_view.rs`
