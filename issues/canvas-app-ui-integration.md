# Canvas GPUI, clipboard tokens and app-level integration have not been accepted

Module: canvas

## Background

`canvas` module tests cover documents, structure, history, clipboard and queries, but GPUI operations and measurement, real clipboard tokens, cross-project paste, asset deletion authorization, node type/tool permissions and copy hooks are `app`/`ui` integration work. The data patch and reference-key contract for copy hooks land in [CV-4](../docs/migration/tasks/remediation.md#cv-4); this issue records only the remaining interface integration acceptance.

## Current gap

There is no integration test using a real `CanvasSession`, real clipboard tokens and a GPUI view. Reload after a disk conflict, cancelled measurement, cross-project clipboard, active-node asset protection and node type permissions are checked only in module-level fakes or code review; the drag-copy path where `DuplicateNodes` and `FinishGroupDrag` share a batch depends on `app` and `ui` wiring (after [CV-5](../docs/migration/tasks/remediation.md#cv-5)).

## Impact

The interface layer may expose dangling references, unauthorized cross-project paste, deletion of assets still referenced by nodes, or inconsistent state during measurement/cancellation that module tests do not see; these problems do not appear in `cargo test -p canvas`.

## Suggested next steps

1. In [ui work order › UI-11b](../docs/migration/tasks/ui.md#ui-11b-画布面板交互连线表现添加节点b2与-1000-节点基准) and [UI-27](../docs/migration/tasks/ui.md#ui-27-最终验收静态扫描与全平台核对), run the integration tests with real `canvas` and `workspace`, covering expired clipboard tokens, cross-project and undo, and same-batch undo of drag-copy.
2. In [UI-11b](../docs/migration/tasks/ui.md#ui-11b-画布面板交互连线表现添加节点b2与-1000-节点基准), [UI-13](../docs/migration/tasks/ui.md#ui-13-画布保存状态冲突弹窗与外部变更) and [UI-10](../docs/migration/tasks/ui.md#ui-10-左栏文件树大纲与项目文件操作), cover layout before measurement completes, cancelled measurement, disk-conflict reload and last-canvas protection.
3. In [UI-P](../docs/migration/tasks/ui.md#ui-p-性能夹具工作量计数器与双基准骨架) and [UI-11b](../docs/migration/tasks/ui.md#ui-11b-画布面板交互连线表现添加节点b2与-1000-节点基准), use a real GPUI view benchmark to measure input-to-paint latency for drag and drop, marquee selection, group drag and zoom/pan.
4. Closing condition: the integration tests of [UI-27](../docs/migration/tasks/ui.md#ui-27-最终验收静态扫描与全平台核对) pass, and the acceptance record lists the GPUI interaction items still done by hand.

## Related

- [canvas module specification](../docs/migration/modules/canvas.md#验收与测试)
- [canvas work order](../docs/migration/tasks/canvas.md)
- [remediation work order CV-4](../docs/migration/tasks/remediation.md#cv-4)
- [app module specification](../docs/migration/modules/app.md)
- [app work order §9](../docs/migration/tasks/app.md#9-界面支撑接口)
- [ui module specification](../docs/migration/modules/ui.md)
- [ui work order](../docs/migration/tasks/ui.md)
- [canvas clipboard implementation](../crates/canvas/src/clipboard.rs)
- [app save chain tests](../crates/app/tests/save_chain.rs)
