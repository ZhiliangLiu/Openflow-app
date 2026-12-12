# FinishGroupDrag does not reorder the flat node list, inconsistent with the old version's ordering semantics

Module: canvas

## Background

The old canvas stored nodes in a flat array, with grouping expressed through `parentNode`; after a node changed parent, the old `finishGroupDrag` used `getSelectionTree` to reorder the whole array as "parent before child, depth-first"; `mergeGroups` inserted the merged group before its first child node. The [canvas module specification](../../docs/architecture/modules/canvas.md#commands-and-undo) already states these two rules as current requirements. `FinishGroupDrag` in `crates/canvas/src/session.rs` only updates group and child coordinates and parents, without reordering.

## Current gap

- After a parent change, `FinishGroupDrag` does not reorder the whole node list parent-first depth-first, and undo has no corresponding order record.
- `MergeGroups` placement is not verified as "before the first child node".
- There is no order snapshot test: entering a group, leaving a group, crossing groups, no reorder without a parent change, and undo restoring the original order.

## Impact

The draw order when nodes overlap, the serialization order and traversal over the dependency array order may differ from the old version after group edits; editing the groups of an old project and reopening it may show layering differences.

## Suggested next steps

1. Per the specification, in the `FinishGroupDrag` plan in `session.rs`, when a parent change occurs, make the reorder a list operation of the same `Edit`; implementation per [CV-3](../../docs/migration/tasks/remediation.md#cv-3).
2. Add order snapshot tests covering the five cases above and `MergeGroups` placement.
3. Closing condition: `cargo test -p canvas --locked --test session` passes, and the ordering results match `master:apps/web/src/pages/workspace/panels/canvas/useCanvasTools.ts` and `selectionNodes.ts`.

## Related

- [canvas module specification](../../docs/architecture/modules/canvas.md#commands-and-undo)
- [canvas work order](../../docs/migration/tasks/canvas.md)
- [remediation work order CV-3](../../docs/migration/tasks/remediation.md#cv-3)
- [session.rs](../../crates/canvas/src/session.rs)
- Old implementation reference: `master:apps/web/src/pages/workspace/panels/canvas/useCanvasTools.ts`, `master:apps/web/src/pages/workspace/panels/canvas/selectionNodes.ts`
