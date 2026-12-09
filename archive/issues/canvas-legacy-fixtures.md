# 画布旧数据与旧布局只有合成夹具，真实文件尚未验证

模块：canvas

## 来龙去脉

`master` 不提交用户项目数据，`canvas` 的往返和布局测试因此先使用按旧格式构造的合成夹具：`crates/canvas/tests/fixtures/legacy-canvas.json` 与 `legacy-layout.json`。旧版行为参考 `master:apps/web/src/pages/workspace/canvasFile.ts`、`canvasFiles.ts`、`canvasQueries.ts`、`arrangeCanvas.ts` 和 `arrangeSelection.ts`。

## 当前缺口

仓库里没有真实旧项目画布的脱敏副本，也没有旧 Dagre 布局输出。旧格式往返、未知字段保留、查询响应一致性和布局几何都只对照代码与合成样本验证；真实数据中的分组、端口、`referenceOrder`、`promptModel`、`mediaTask`、异常但可往返的旧 ID 和嵌套未知值尚未覆盖。

## 影响

旧项目可能出现合成夹具没有的形状：打开失败、编辑后意外改写未知字段，或查询结果与旧版字段不一致。布局结果也可能与旧 Dagre 在真实图上的层级和间距不同。

## 建议下一步

1. 按 [CV-8](../../docs/migration/tasks/remediation.md#cv-8)：由项目负责人提供至少两个脱敏旧项目画布文件及其旧 Dagre 布局结果；无法提供时，按旧版 `canvasFile.ts` 写出路径在 `master` 工作树生成虚构内容的画布，作为替代夹具并在记录中注明来源。
2. 用夹具重跑 `legacy_canvas_round_trips`、`legacy_edge_identifiers_round_trip`、`unedited_document_returns_original_bytes` 和查询快照。
3. 对照 `master` 的 `getCanvas`、`findCanvasNodes`、`getCanvasNodes`、`getCanvasEdges` 输出字段，记录逐项差异。
4. 收口条件：`cargo test -p canvas --locked` 使用新夹具通过，并在验收记录中写明样本来源、脱敏方式和与旧版响应的差异。

## 相关

- [canvas 模块规格](../../docs/migration/modules/canvas.md#acceptance-and-testing)
- [canvas 施工单](../../docs/migration/tasks/canvas.md)
- [修复施工单 CV-8](../../docs/migration/tasks/remediation.md#cv-8)
- [canvas 夹具](../../crates/canvas/tests/fixtures)
- 旧实现参考：`master:apps/web/src/pages/workspace/canvasFile.ts`、`master:apps/web/src/pages/workspace/panels/canvas/canvasQueries.ts`
