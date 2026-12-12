# The `DuplicateNodes`, `PatchNodeData` and `SetNodeStyle` commands are missing

Module: canvas

## Background

The old `duplicateNodes`, `startDragCopy`, partial node data updates and `changeGroupColor` all went through canvas history. The [canvas module specification](../../docs/architecture/modules/canvas.md#commands-and-undo) defines three new commands: `DuplicateNodes` (duplicate IDs supplied by the caller, data patches shallow-merged, offset is "selection tree bounding box width + 64", an incoming-edge option, `expected_content_revision`), `PatchNodeData` (changes only top-level keys of `data`) and `SetNodeStyle` (a group's `--groupColor`, `--groupOpacity`). `CanvasCommand` in `crates/canvas/src/session.rs` has none of these variants.

## Current gap

- The three commands, the `NodeStyle` type and the `SourceChanged` error code are missing.
- `app`/`ui` can only replace `data` wholesale with `UpdateNodeData`; duplicates and group colors cannot be committed as a single history step.

## Impact

Duplicates, partial updates and group styles cannot enter the undo stack, and cannot be committed in the same batch as `FinishGroupDrag` for drag-copy.

## Suggested next steps

1. Add the variants, `NodeStyle` and `SourceChanged`, and implement planning and history records; implementation per [CV-5](../../docs/migration/tasks/remediation.md#cv-5).
2. Add tests: offset, ID, label suffix, incoming-edge option, patch deletion, source changed, single-step undo for the same batch, changing only the listed keys, and changing only group style keys.
3. Closing condition: `cargo test -p canvas --locked --test session` passes.

## Related

- [canvas module specification](../../docs/architecture/modules/canvas.md#commands-and-undo)
- [canvas work order](../../docs/migration/tasks/canvas.md)
- [remediation work order CV-5](../../docs/migration/tasks/remediation.md#cv-5)
- [session.rs](../../crates/canvas/src/session.rs)
- Old implementation reference: `master:apps/web/src/pages/workspace/panels/canvas/useCanvasTools.ts`
