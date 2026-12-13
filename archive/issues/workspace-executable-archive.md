# workspace lacks executable bundle staging and directory tree inspection

Module: workspace

## Background

The `connectors` MCPB install plan and `McpBundleTreeDigest` depend on `workspace`'s executable bundle publication evidence: the [workspace module specification](../../docs/architecture/modules/workspace.md#executable-bundles) defines `Workspace::stage_executable_archive`, `Workspace::inspect_executable_archive`, `DirectoryIdentity` and `prepare_deletion_expecting`, with a permission policy of 0700 for directories, 0600 for regular files and 0700 for whitelisted files. `crates/workspace/src/archive.rs` currently only stages project archives.

## Current gap

- No `stage_executable_archive`: it cannot validate, write and exclusively publish an executable bundle directory, and has no 0700/0600/executable-bit policy.
- No `inspect_executable_archive`: it cannot return the directory identity and sorted `(relative path, file SHA-256, executable bit)`.
- No `prepare_deletion_expecting`: deletion cannot compare against a previously recorded directory identity and return `Conflict` when it was replaced.
- No corresponding regression tests for permissions, tree content replacement, path reuse, cancellation and unpacking the original project.

## Impact

MCPB installation cannot publish or verify the complete file tree, and uninstallation cannot safely confirm the directory identity; the impact is limited to the MCPB feature, not ordinary project archives.

## Suggested next steps

1. Per [executable bundles](../../docs/architecture/modules/workspace.md#executable-bundles), implement the two async methods in `crates/workspace/src/archive.rs` and `prepare_deletion_expecting` in `crates/workspace/src/operations.rs`; the types are declared first by [WS-1](../../docs/migration/tasks/remediation.md#ws-1), and the implementation is per [WS-5](../../docs/migration/tasks/remediation.md#ws-5) and [WS-4](../../docs/migration/tasks/remediation.md#ws-4).
2. Cover rejection of entries outside the archive, directories, links, reparse points and case-duplicate entry names, as well as post-publication tree replacement and deletion identity conflicts.
3. Closing condition: `cargo test -p workspace --locked --test integration archive::` and `cargo test -p workspace --locked --test integration operations::` pass, and the `connectors` MCPB publication and deletion integration tests pass.

## Related

- [workspace module specification](../../docs/architecture/modules/workspace.md#executable-bundles)
- [workspace work order](../../docs/migration/tasks/workspace.md)
- [remediation work order WS-5](../../docs/migration/tasks/remediation.md#ws-5)
- [connectors module specification](../../docs/architecture/modules/connectors.md#mcpb-local-server-bundles)
- [connectors work order](../../docs/migration/tasks/connectors.md#t7-application-assembly-and-headless-acceptance)
- `crates/workspace/src/archive.rs`
