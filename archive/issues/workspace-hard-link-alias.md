# Alias spellings of multiple hard links to the same inode return UnsupportedFilesystem instead of AmbiguousAlias

Module: workspace

## Background

To avoid `unsafe` and platform FFI, `workspace` obtains the actual on-disk name through parent directory enumeration and `(device, inode)` identity matching (`actual_name_for_identity` in `crates/workspace/src/platform.rs`). Case and Unicode aliases map to the on-disk name; when the same inode has multiple hard links and the requested name is not the on-disk spelling, the corresponding directory entry cannot be determined. The [concurrency](../../docs/architecture/modules/workspace.md#concurrency) section accepts this limitation: return the stable code `workspace.ambiguous_alias`, and have `app` retry with the on-disk spelling returned by `list`.

## Current gap

- This case currently returns `WorkspaceError::UnsupportedFilesystem` (the `candidate.is_some()` branch in `platform.rs`), with no `AmbiguousAlias` variant and no `workspace.ambiguous_alias` code.
- No tests cover exact hard-link spelling (success), alias spelling (`AmbiguousAlias`), and read, write, copy and delete.
- The `ui` message key `error.workspace.ambiguous_alias` is not registered yet.

## Impact

Users who use hard links get a misleading "filesystem not supported" message when opening or saving through an alias spelling, and `app` cannot distinguish this case and retry automatically; paths with the on-disk spelling are unaffected.

## Suggested next steps

1. Add `AmbiguousAlias` in `error.rs` (declared by [WS-1](../../docs/migration/tasks/remediation.md#ws-1)), and return it for the multiple-candidate case in `platform.rs` ([WS-6](../../docs/migration/tasks/remediation.md#ws-6)).
2. Add tests: exact hard-link spelling succeeds, alias spelling returns `AmbiguousAlias`, covering read, write, copy and delete.
3. Retry and copy in `app` and `ui` are handled by those modules' work orders.
4. Closing condition: `cargo test -p workspace --locked --test integration -- paths:: files::` passes, and the error code table matches the module specification.

## Related

- [workspace module specification](../../docs/architecture/modules/workspace.md#concurrency)
- [workspace work order](../../docs/migration/tasks/workspace.md)
- [remediation work order WS-6](../../docs/migration/tasks/remediation.md#ws-6)
- [Platform name resolution](../../crates/workspace/src/platform.rs)
- [File access implementation](../../crates/workspace/src/files.rs)
