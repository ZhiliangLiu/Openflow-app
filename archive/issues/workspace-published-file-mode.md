# The write interface lacks WriteOptions and owner_only, and publication modes for copy, import and extraction have no unified tests

Module: workspace

## Background

The old `writeAtomic` used `0600` as the default file mode. The [workspace module specification](../../docs/architecture/modules/workspace.md#atomic-writes) states that on Unix, files published by `write`, `write_checked`, copy, asset import and ZIP extraction are all `0600` (including after overwriting an existing file), with executable packages as the exception; `WriteOptions::owner_only` makes "accessible only to the current user" a guarantee, and returns `UnsupportedFilesystem` when Windows cannot guarantee it. `write_prepared` in `crates/workspace/src/files.rs` creates a temporary file with `permissions.unwrap_or(0o600)` and then renames it to publish, so `write` and overwrite writes are already `0600` (overwrite does not preserve the old mode); that internal `permissions` parameter is not exposed as an option.

## Current gap

- There is no `WriteOptions` or `write_with_options`, so settings, secret and credential files cannot declare `owner_only`.
- There is no test assertion for the final mode after publishing by copy, import or ZIP extraction, or for changing to `0600` after overwriting an existing `0644` file.
- The Windows `owner_only` implementation and ACL verification are undecided (see the specification's "Open questions").

## Impact

Settings, secret and credential callers cannot declare the "current user only" guarantee, and on Windows the directory ACL is silently inherited; other paths that disagree with the specification go unnoticed because tests are missing.

Overwrite writes not preserving the old mode is the specified behavior, but it has a cost: overwriting a `0755` script through `write` or `write_checked` loses the executable bit, and overwriting a shared `0644` file makes it unreadable to other users or processes. The specification makes an exception only for executable packages; scripts and shared files that users maintain in a project have no exception. Whether to keep the current behavior, overwrite using the existing mode, or offer callers an option to preserve the mode must be decided at the [workspace module specification](../../docs/architecture/modules/workspace.md#atomic-writes) level, not changed unilaterally in the implementation.

## Suggested next steps

1. [WS-1](../../docs/migration/tasks/remediation.md#ws-1) declares `WriteOptions`; [WS-2](../../docs/migration/tasks/remediation.md#ws-2) unifies the mode and implements `owner_only` (implemented on Unix, returning `UnsupportedFilesystem` on Windows).
2. Cover the permission part of the "temporary names and permissions" acceptance row.
3. Closing condition: `cargo test -p workspace --locked --test integration -- files:: archive::` passes on macOS and Linux; the Windows approach is accepted separately after the owner question is decided.

## Related

- [workspace module specification](../../docs/architecture/modules/workspace.md#atomic-writes)
- [workspace work order](../../docs/migration/tasks/workspace.md)
- [remediation work order WS-2](../../docs/migration/tasks/remediation.md#ws-2)
- [files.rs](../../crates/workspace/src/files.rs)
