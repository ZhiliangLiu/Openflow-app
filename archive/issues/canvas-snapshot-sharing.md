# 会话每次发布快照都深拷贝整份文档

模块：canvas

## 来龙去脉

[canvas 模块规格](../../docs/migration/modules/canvas.md#shared-snapshot)规定 `CanvasSession` 持有 `Arc<CanvasDocument>`，`shared_document()` 以 O(1) 返回共享快照，节点与连线字段为共享所有权，原始字节为 `Arc<[u8]>`，编辑在快照存活时写时复制。当前 `session.rs` 的 `document()` 返回引用，`app` 为刷新视图和保存而克隆整份 `CanvasDocument`，原始字节为 `Vec<u8>`。

## 当前缺口

- 没有 `shared_document`，克隆成本随节点数线性增长，且在应用状态锁内发生。
- `CanvasDocument` 的节点、连线和原始字节不是共享所有权。
- 没有“快照在后续编辑与撤销后保持原内容”和“快照期间编辑不深拷贝节点”的测试。

## 影响

大画布每次视图刷新或保存都深拷贝全图，阻塞状态锁，与 [canvas-performance](../../issues/canvas-performance.md) 记录的风险叠加。

## 建议下一步

1. 按规格改 `document.rs` 与 `session.rs` 的所有权结构并增加 `shared_document`，实施见 [CV-6](../../docs/migration/tasks/remediation.md#cv-6)。
2. 增加快照不变与指针相等断言的测试，保持既有测试通过。
3. 收口条件：`cargo test -p canvas --locked` 通过；`app` 改用 `shared_document` 后 `cargo test -p app --locked` 通过。

## 相关

- [canvas 模块规格](../../docs/migration/modules/canvas.md#shared-snapshot)
- [canvas 施工单](../../docs/migration/tasks/canvas.md)
- [修复施工单 CV-6](../../docs/migration/tasks/remediation.md#cv-6)
- [document.rs](../../crates/canvas/src/document.rs)
- [session.rs](../../crates/canvas/src/session.rs)
