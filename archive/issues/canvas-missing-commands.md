# 缺少 DuplicateNodes、PatchNodeData 和 SetNodeStyle 命令

模块：canvas

## 来龙去脉

旧版 `duplicateNodes`、`startDragCopy`、节点数据局部更新和 `changeGroupColor` 都经画布历史。[canvas 模块规格](../../docs/migration/modules/canvas.md#commands-and-undo)定义了三条新命令：`DuplicateNodes`（副本 ID 由调用方给出，数据补丁浅合并，偏移为“选区树包围盒宽度 + 64”，入边选项，`expected_content_revision`）、`PatchNodeData`（只改 `data` 顶层键）和 `SetNodeStyle`（组的 `--groupColor`、`--groupOpacity`）。`crates/canvas/src/session.rs` 的 `CanvasCommand` 没有这些变体。

## 当前缺口

- 缺三条命令及 `NodeStyle` 类型、`SourceChanged` 错误码。
- `app`/`ui` 只能用 `UpdateNodeData` 整体替换 `data`，复制副本与组颜色无法作为一步历史提交。

## 影响

副本、局部更新和组样式无法进入撤销栈，也无法与 `FinishGroupDrag` 同批提交拖动复制。

## 建议下一步

1. 增加变体、`NodeStyle` 与 `SourceChanged`，并实现规划与历史记录，实施见 [CV-5](../../docs/migration/tasks/remediation.md#cv-5)。
2. 增加测试：偏移、ID、标签后缀、入边选项、补丁删除、源已变、同批一步撤销、仅改所列键、仅改组样式键。
3. 收口条件：`cargo test -p canvas --locked --test session` 通过。

## 相关

- [canvas 模块规格](../../docs/migration/modules/canvas.md#commands-and-undo)
- [canvas 施工单](../../docs/migration/tasks/canvas.md)
- [修复施工单 CV-5](../../docs/migration/tasks/remediation.md#cv-5)
- [session.rs](../../crates/canvas/src/session.rs)
- 旧实现参考：`master:apps/web/src/pages/workspace/panels/canvas/useCanvasTools.ts`
