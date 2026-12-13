# Canvas GPUI, clipboard tokens and app-level integration have not been accepted

Module: canvas

## Background

`canvas` module tests cover documents, structure, history, clipboard and queries, but GPUI operations and measurement, real clipboard tokens, cross-project paste, asset deletion authorization, node type/tool permissions and copy hooks are `app`/`ui` integration work. The data patch and reference-key contract for copy hooks land in [CV-4](../../docs/migration/tasks/remediation.md#cv-4); this issue records only the remaining interface integration acceptance.

## Current gap

There is no integration test using a real `CanvasSession`, real clipboard tokens and a GPUI view. Reload after a disk conflict, cancelled measurement, cross-project clipboard, active-node asset protection and node type permissions are checked only in module-level fakes or code review; the drag-copy path where `DuplicateNodes` and `FinishGroupDrag` share a batch depends on `app` and `ui` wiring (after [CV-5](../../docs/migration/tasks/remediation.md#cv-5)).

## Impact

The interface layer may expose dangling references, unauthorized cross-project paste, deletion of assets still referenced by nodes, or inconsistent state during measurement/cancellation that module tests do not see; these problems do not appear in `cargo test -p canvas`.

## Suggested next steps

1. In [ui work order › UI-11b](../../docs/migration/tasks/ui.md#ui-11b-canvas-panel-interaction-edge-presentation-add-node-b2-and-the-1000-node-benchmark) and [UI-27](../../docs/migration/tasks/ui.md#ui-27-final-acceptance-static-scanning-and-all-platform-verification), run the integration tests with real `canvas` and `workspace`, covering expired clipboard tokens, cross-project and undo, and same-batch undo of drag-copy.
2. In [UI-11b](../../docs/migration/tasks/ui.md#ui-11b-canvas-panel-interaction-edge-presentation-add-node-b2-and-the-1000-node-benchmark), [UI-13](../../docs/migration/tasks/ui.md#ui-13-canvas-save-state-conflict-dialog-and-external-changes) and [UI-10](../../docs/migration/tasks/ui.md#ui-10-left-file-tree-outline-and-project-file-operations), cover layout before measurement completes, cancelled measurement, disk-conflict reload and last-canvas protection.
3. In [UI-P](../../docs/migration/tasks/ui.md#ui-p-performance-fixtures-workload-counters-and-dual-benchmark-skeleton) and [UI-11b](../../docs/migration/tasks/ui.md#ui-11b-canvas-panel-interaction-edge-presentation-add-node-b2-and-the-1000-node-benchmark), use a real GPUI view benchmark to measure input-to-paint latency for drag and drop, marquee selection, group drag and zoom/pan.
4. Closing condition: the integration tests of [UI-27](../../docs/migration/tasks/ui.md#ui-27-final-acceptance-static-scanning-and-all-platform-verification) pass, and the acceptance record lists the GPUI interaction items still done by hand.

## Related

- [canvas module specification](../../docs/architecture/modules/canvas.md#acceptance-and-testing)
- [canvas work order](../../docs/migration/tasks/canvas.md)
- [remediation work order CV-4](../../docs/migration/tasks/remediation.md#cv-4)
- [app module specification](../../docs/architecture/modules/app.md)
- [app work order §9](../../docs/migration/tasks/app.md#9-ui-support-interfaces)
- [ui module specification](../../docs/architecture/modules/ui.md)
- [ui work order](../../docs/migration/tasks/ui.md)
- [canvas clipboard implementation](../../crates/canvas/src/clipboard.rs)
- [app semantic canvas tests](../../crates/app/tests/semantic_canvas_api.rs)
- [app semantic transaction tests](../../crates/app/tests/semantic_transactions.rs)
