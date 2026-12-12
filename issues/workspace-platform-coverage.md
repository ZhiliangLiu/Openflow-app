# workspace is verified only on macOS; Linux, Windows and power-loss behavior are unverified

Module: workspace

## Background

`workspace`'s paths, exclusive publication, leases and ACLs depend on platform primitives. The [platform primitives](../docs/architecture/modules/workspace.md#platform-primitives) table lists the choices and verified sources for the three platforms. Current code has only a Unix implementation (`platform.rs` and `lease.rs` use `rustix`, with no `cfg(windows)` branch), and tests run only on macOS's default case-insensitive APFS.

## Current gap

- Linux local filesystems and case-sensitive APFS have not run the existing path, file, lease and watch tests.
- The Windows branch is not implemented: handle-relative open and reparse point rejection, exclusive publication, `File::try_lock` leases, owner SID and ACL, and the 5-second retry for overwrite renames (the module specification's "atomic writes" section). The exclusive publication primitive and the safe ACL wrapper are owner questions in the module specification's "Open questions"; until they are decided, these calls should return `UnsupportedFilesystem` on Windows.
- There are no measured records for power loss, directory sync, external replacement or the race window after the final comparison.

## Impact

On Windows, projects cannot be opened or saved; on unsupported primitives, operations may degrade to unsafe behavior or mistake an external modification for something that can be overwritten. After power loss, the most recent publication may be lost or temporary files may be left behind.

## Suggested next steps

1. [WS-9](../docs/migration/tasks/remediation.md#ws-9): run `cargo test -p workspace --locked` on Linux (CI container) and a case-sensitive APFS volume, fix the failing items; add tests for temporary names and target integrity after a forced kill.
2. Windows: the owner first decides the ACL and exclusive publication approach in the module specification's "Open questions", then add `cfg(windows)` branches to `platform.rs` and `lease.rs` and run the same test suite on NTFS.
3. Closing condition: `cargo test -p workspace --locked` passes on Linux, case-sensitive APFS and NTFS, and the PR description lists the filesystems, mount options and unsupported boundaries.

## Related

- [workspace module specification](../docs/architecture/modules/workspace.md#platform-primitives)
- [workspace work order](../docs/migration/tasks/workspace.md)
- [remediation work order WS-9](../docs/migration/tasks/remediation.md#ws-9)
- [Platform implementation](../crates/workspace/src/platform.rs)
- [Lease implementation](../crates/workspace/src/lease.rs)
