# FinishGroupDrag 不重排扁平节点列表，可能改变旧版顺序语义

模块：canvas

## 来龙去脉

旧画布把节点放在扁平数组里，分组通过 `parentNode` 表达。`FinishGroupDrag` 只更新分组和子节点坐标，不重排整份节点列表；当前 `app` 和未来的 `ui` 按 `parentNode` 构造层级。

## 当前缺口

没有测试证明旧版是否依赖扁平数组的插入/移动顺序，也没有覆盖“入组、出组、跨组拖动”后列表顺序与旧版一致。如果界面或导出逻辑按数组顺序决定绘制层级或遍历顺序，当前实现会与旧版不同。

## 影响

节点重叠时的 z-order、序列化顺序或依赖数组顺序的导出可能变化；旧项目在编辑分组后重开可能出现层级差异。

## 建议下一步

1. 阅读 `master` 的分组拖动和画布序列化实现，确认数组顺序是否承载语义。
2. 添加分组拖动前后顺序快照测试，覆盖入组、出组、跨组和撤销。
3. 若旧版依赖顺序，在同一命令中重排受影响的节点，并保持未涉及节点的相对顺序；若不依赖，在模块规格中写明“顺序无语义”。
4. 收口条件：顺序测试通过并在验收记录中给出旧版对照结论。

## 相关

- [canvas 模块规格](../docs/migration/modules/canvas.md)
- [canvas 施工单](../docs/migration/tasks/canvas.md)
- [session.rs](../crates/canvas/src/session.rs)
- 旧实现参考：`master:apps/web/src/pages/workspace/panels/canvas/useCanvasTools.ts`
