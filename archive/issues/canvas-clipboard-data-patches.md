# 剪贴板只接受文本快照，节点复制钩子的数据补丁和引用键缺失

模块：canvas

## 来龙去脉

旧版节点 `copy` 事件由各节点钩子返回数据补丁（`undefined` 删除键），覆盖文本、TrumanMap（`trumanMapSnapshot`、`trumanMapPath`）和镜头分析（`frameAnalysis`）节点，复制与创建副本共用同一机制。[canvas 模块规格](../../docs/migration/modules/canvas.md#clipboard)规定 `ClipboardPayload::copy` 接收 `data_patches`，`has_workspace_references` 接收调用方给出的引用键。当前 `crates/canvas/src/clipboard.rs` 的 `copy` 参数为 `text_snapshots: &HashMap<NodeId, String>`，`has_workspace_references` 无参数且只认文本路径。

## 当前缺口

- 只有文本节点有快照机制；TrumanMap 与镜头分析的复制补丁无法表达。
- 补丁里“删除键”的语义（`null`）和补丁目标不在选区树内时的 `ClipboardInvalid` 未实现。
- 跨项目引用检查写死文本键，TrumanMap 的 `trumanMapPath` 等引用不会被拦下。

## 影响

复制 TrumanMap 或镜头分析节点会丢失快照或把项目内路径带到另一个项目；跨项目粘贴可能产生悬空引用。

## 建议下一步

1. 把参数改为 `data_patches`，`has_workspace_references(reference_keys)` 由 `app` 按节点类型传入键，实施见 [CV-4](../../docs/migration/tasks/remediation.md#cv-4)，并同步 `crates/app` 的调用点。
2. 补三类节点形状的复制、粘贴、跨项目拒绝测试。
3. 收口条件：`cargo test -p canvas --locked --test clipboard` 与 `cargo test -p app --locked` 通过。

## 相关

- [canvas 模块规格](../../docs/migration/modules/canvas.md#clipboard)
- [canvas 施工单](../../docs/migration/tasks/canvas.md)
- [修复施工单 CV-4](../../docs/migration/tasks/remediation.md#cv-4)
- [clipboard.rs](../../crates/canvas/src/clipboard.rs)
- 旧实现参考：`master:apps/web/src/pages/workspace/panels/canvas/nodeClipboard.ts`、`master:packages/nodes/trumanMap/src/index.vue`
