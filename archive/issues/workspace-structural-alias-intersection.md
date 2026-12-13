# Alias spellings of not-yet-existing leaves do not share structural permits

Module: workspace

## Background

`workspace` uses structural permits to make rename, copy and delete mutually exclusive for intersecting paths. `lock_structure` replaces existing path segments with the actual on-disk names through parent directory enumeration, but keeps the caller's spelling for a target leaf that does not exist yet. The [concurrency](../../docs/architecture/modules/workspace.md#concurrency) section requires: a non-existent path segment is registered by "the identity of the deepest existing ancestor directory", and any two structural operations under the same ancestor that contain non-existent path segments are mutually exclusive.

## Current gap

`resolve_lock_path` in `crates/workspace/src/files.rs` and the structural permits in `access.rs` are still keyed by normalized strings, so `Assets/New.txt` and `assets/new.txt` (with `New.txt` not yet existing) get two different permits. No concurrency test covers this window.

## Impact

Copy, rename or delete on the same directory entry may execute concurrently, bypassing the `Busy` semantics; on case-insensitive filesystems this may cause overwrites, lost targets or partial publication. The exclusive arbitration at the publication stage can only catch some conflicts.

## Suggested next steps

1. Per the specification, add an "ancestor directory identity + uncreated segment" key to the structural permits in `access.rs`, and make `resolve_lock_path` in `files.rs` return the identity of the deepest existing ancestor ([WS-3](../../docs/migration/tasks/remediation.md#ws-3)).
2. Add concurrency tests: two tasks perform conflicting structural operations on `Assets/New.txt` and `assets/new.txt` respectively, and the second returns `Busy`; on case-sensitive volumes, two new distinct-named leaves under different parent directories do not conflict.
3. Closing condition: `cargo test -p workspace --locked --test integration operations:: --lib` passes on a case-insensitive volume; validation on case-sensitive volumes is performed by [WS-9](../../docs/migration/tasks/remediation.md#ws-9).

## Related

- [workspace module specification](../../docs/architecture/modules/workspace.md#concurrency)
- [workspace work order](../../docs/migration/tasks/workspace.md)
- [remediation work order WS-3](../../docs/migration/tasks/remediation.md#ws-3)
- [Structural permit implementation](../../crates/workspace/src/access.rs)
- [Path resolution and permits](../../crates/workspace/src/files.rs)
- [Structural operation tests](../../crates/workspace/tests/operations.rs)
