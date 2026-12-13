# Staged files and directories are visible to enumeration and watching, and leftover staged items are never cleaned up

Module: workspace

## Background

The [workspace module specification](../../docs/architecture/modules/workspace.md#workspaces-and-paths) requires `.openflow-<UUID>.tmp`, `.openflow-<UUID>.stage` and `.write-<UUID>.tmp` left by legacy crashes to be invisible to `list`, `list_page`, `watch`, export and project copying, with leftovers cleaned up by `remove_stale_temporaries` (which must hold the edit lease and exceed the retention period). Today enumeration and watching in `crates/workspace/src/files.rs` return these names, and there is no cleanup interface.

## Current gap

- `list`, watching and copying do not filter staged names (the existing code only scans for `.openflow-` leftovers in tests); users may see temporary files in the asset list, and watching emits extra events for every write.
- There is no `remove_stale_temporaries`; crash leftovers persist forever.
- Project copying may carry leftover staged items into the new project.

## Impact

Files that are not user data appear in the interface; garbage accumulates in the directory after a crash; copying and export may include half-written files.

## Suggested next steps

1. [WS-2](../../docs/migration/tasks/remediation.md#ws-2) adds a unified name check, applies it everywhere, and implements the cleanup method.
2. Cover the acceptance row "staged names and permissions".
3. Closing condition: `cargo test -p workspace --locked --test integration -- files:: operations::` passes.

## Related

- [workspace module specification](../../docs/architecture/modules/workspace.md#workspaces-and-paths)
- [workspace work order](../../docs/migration/tasks/workspace.md)
- [remediation work order WS-2](../../docs/migration/tasks/remediation.md#ws-2)
- [files.rs](../../crates/workspace/src/files.rs)
