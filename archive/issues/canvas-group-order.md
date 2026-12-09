# FinishGroupDrag 不重排扁平节点列表，与旧版顺序语义不一致

模块：canvas

## 来龙去脉

旧画布把节点放在扁平数组里，分组通过 `parentNode` 表达，旧版 `finishGroupDrag` 在有节点换父后按 `getSelectionTree` 把整份数组重排为“父先于子、深度优先”；`mergeGroups` 把合并后的组插在其第一个子节点之前。[canvas 模块规格](../../docs/migration/modules/canvas.md#commands-and-undo)已把这两条写成当前要求。`crates/canvas/src/session.rs` 的 `FinishGroupDrag` 只更新分组和子节点坐标与父级，不重排。

## 当前缺口

- `FinishGroupDrag` 换父后不按父先深度优先重排整份节点列表，撤销也没有对应的顺序记录。
- `MergeGroups` 的放置位置未按“第一个子节点之前”验证。
- 没有顺序快照测试：入组、出组、跨组、无换父不重排、撤销恢复原顺序。

## 影响

节点重叠时的绘制层级、序列化顺序和依赖数组顺序的遍历在编辑分组后可能与旧版不同；旧项目编辑分组后重开可能出现层级差异。

## 建议下一步

1. 按规格在 `session.rs` 的 `FinishGroupDrag` 规划中，换父发生时把重排作为同一条 `Edit` 的列表操作，实施见 [CV-3](../../docs/migration/tasks/remediation.md#cv-3)。
2. 补顺序快照测试，覆盖上述五种情形和 `MergeGroups` 放置。
3. 收口条件：`cargo test -p canvas --locked --test session` 通过，且对照 `master:apps/web/src/pages/workspace/panels/canvas/useCanvasTools.ts` 与 `selectionNodes.ts` 的顺序结果一致。

## 相关

- [canvas 模块规格](../../docs/migration/modules/canvas.md#commands-and-undo)
- [canvas 施工单](../../docs/migration/tasks/canvas.md)
- [修复施工单 CV-3](../../docs/migration/tasks/remediation.md#cv-3)
- [session.rs](../../crates/canvas/src/session.rs)
- 旧实现参考：`master:apps/web/src/pages/workspace/panels/canvas/useCanvasTools.ts`、`master:apps/web/src/pages/workspace/panels/canvas/selectionNodes.ts`
