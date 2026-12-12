# The session deep-copies the whole document every time it publishes a snapshot

Module: canvas

## Background

The [canvas module specification](../../docs/architecture/modules/canvas.md#shared-snapshot) requires `CanvasSession` to hold `Arc<CanvasDocument>`, `shared_document()` to return a shared snapshot in O(1), node and edge fields to be shared ownership, raw bytes to be `Arc<[u8]>`, and edits to copy-on-write while a snapshot is alive. Today `document()` in `session.rs` returns a reference, and `app` clones the whole `CanvasDocument` to refresh views and save, with raw bytes as `Vec<u8>`.

## Current gap

- There is no `shared_document`; clone cost grows linearly with node count, and the clone happens inside the app state lock.
- `CanvasDocument`'s nodes, edges and raw bytes are not shared ownership.
- There are no tests that "a snapshot keeps its original content after later edits and undo" and "edits during a snapshot's lifetime do not deep-copy nodes".

## Impact

Every view refresh or save of a large canvas deep-copies the whole graph and blocks the state lock, compounding the risk recorded in [canvas-performance](../../issues/canvas-performance.md).

## Suggested next steps

1. Change the ownership structure in `document.rs` and `session.rs` per the specification and add `shared_document`; implementation per [CV-6](../../docs/migration/tasks/remediation.md#cv-6).
2. Add tests asserting snapshot immutability and pointer equality, keeping the existing tests passing.
3. Closing condition: `cargo test -p canvas --locked` passes; after `app` switches to `shared_document`, `cargo test -p app --locked` passes.

## Related

- [canvas module specification](../../docs/architecture/modules/canvas.md#shared-snapshot)
- [canvas work order](../../docs/migration/tasks/canvas.md)
- [remediation work order CV-6](../../docs/migration/tasks/remediation.md#cv-6)
- [document.rs](../../crates/canvas/src/document.rs)
- [session.rs](../../crates/canvas/src/session.rs)
