# workspace has no project export ZIP or clone directory naming

Module: workspace

## Background

The old `export.ts` exported a project directory as a ZIP (at most 10 000 entries, 1 GiB, rejecting `\` and `:`, links and special files, and comparing device number and inode after opening), and `clone.ts` named the target directory as a sanitized name plus a random suffix. The [workspace module specification](../../docs/architecture/modules/workspace.md#project-export) defines `export_project_archive`, `ExportOptions`, `ExportSummary`, `ArchiveProgress` and `project_directory_name`. `crates/workspace/src/archive.rs` only stages in the read direction.

## Current gap

- No `export_project_archive`: streaming writes, entry and byte limits, cancellation and progress, rejection when the target is inside the project, exclusive or overwrite publication.
- No `project_directory_name`: illegal character replacement, trailing dots and spaces, 80-character truncation, reserved device names, empty-name fallback, 8-character random suffix.
- No corresponding tests.

## Impact

Users cannot export projects; cloned project directory names may be illegal or conflicting.

## Suggested next steps

1. [WS-8](../../docs/migration/tasks/remediation.md#ws-8) implements both, depending on types from [WS-1](../../docs/migration/tasks/remediation.md#ws-1) and the staging name filter from [WS-2](../../docs/migration/tasks/remediation.md#ws-2).
2. Cover the acceptance rows "project export" and "clone naming".
3. Closing condition: `cargo test -p workspace --locked --test integration export::` passes.

## Related

- [workspace module specification](../../docs/architecture/modules/workspace.md#project-export)
- [workspace work order](../../docs/migration/tasks/workspace.md)
- [remediation work order WS-8](../../docs/migration/tasks/remediation.md#ws-8)
- Old implementation reference: `master:apps/server/src/routes/workspaces/files/export.ts`, `master:apps/server/src/routes/workspaces/clone.ts`
