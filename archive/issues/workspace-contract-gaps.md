# workspace lacks public interfaces for the data directory, asset library, private temporary root and deletion identity

Module: workspace

## Background

The [workspace module specification](../../docs/architecture/modules/workspace.md#data-directory-asset-library-and-private-temporary-root) defines: `WorkspaceRoot::open_or_create`, `Workspace::create_private_directory`, `open_directory_root`, `read_limited`, `list_page` (`DirectoryPageRequest`, `DirectoryCursor`, `StaleCursor`), `PrivateTemporaryRoot` (including `sweep_abandoned`) and `prepare_deletion_expecting`. In the old version, creating the data directory, reading and writing the global asset library with paged retrieval, and the browser profile directory all relied on these interfaces from `app` and `connectors`. The existing `WorkspaceRoot::open` in `crates/workspace/src/` requires the directory to exist, has no paged enumeration and no private temporary root.

## Current gap

- No `open_or_create`, `create_private_directory` or `open_directory_root`.
- No `read_limited`; the 100 MiB asset limit can only be checked by callers themselves.
- No `list_page`: at most 50 per page, at most 2000 scanned, recursion depth 64, cursor bound to the root and search term.
- No `PrivateTemporaryRoot` (`tmp/`, `.owner` lock, startup sweep), so the browser profile directory has no dependable location.
- No `prepare_deletion_expecting` or `DirectoryIdentity`.

## Impact

`app` cannot create the data directory or open the asset library root; the `connectors` browser profile directory has no private root, leftover directories from old processes cannot be swept safely, and asset browsing cannot be paged.

## Suggested next steps

1. [WS-1](../../docs/migration/tasks/remediation.md#ws-1) declares types and errors, and [WS-4](../../docs/migration/tasks/remediation.md#ws-4) implements the methods and tests above.
2. Cover: level-by-level creation with `0700` permissions, link rejection, the two-stage `read_limited` limit, stale page cursors, a sweep not deleting a directory whose lock is held by another process when two processes run concurrently, and cleanup after a forced kill.
3. Closing condition: `cargo test -p workspace --locked --test integration -- directories:: private_temporary::` passes.

## Related

- [workspace module specification](../../docs/architecture/modules/workspace.md#data-directory-asset-library-and-private-temporary-root)
- [workspace work order](../../docs/migration/tasks/workspace.md)
- [remediation work order WS-4](../../docs/migration/tasks/remediation.md#ws-4)
- [connectors module specification](../../docs/architecture/modules/connectors.md)
