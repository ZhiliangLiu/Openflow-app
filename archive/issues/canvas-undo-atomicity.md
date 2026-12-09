# 撤销与重做不是原子的，且内容修订号不对外公开

模块：canvas

## 来龙去脉

[canvas 模块规格](../../docs/migration/modules/canvas.md#commands-and-undo)规定 `undo`、`redo` 先预检栈顶记录的全部操作，预检通过才应用，失败返回 `HistoryConflict` 并保持文档、两个栈和修订号不变；`CanvasSession::content_revision()` 公开，供 `app` 的视图缓存和复制命令的 `expected_content_revision` 使用。`crates/canvas/src/session.rs` 的 `undo`、`redo` 返回 `Option<CanvasChange>`，`content_revision` 是 `pub(crate)`。

## 当前缺口

- `undo`、`redo` 没有预检，记录与文档不一致时可能部分应用后失败或静默跳过。
- 没有 `HistoryConflict` 错误码和 `Result` 返回类型。
- `content_revision` 对 `app` 不可见。
- `crates/app/src/save.rs` 的 `undo`、`redo` 调用点（`session.undo()` 等）依赖旧签名。

## 影响

历史与文档不同步时（例如外部重载后的残留记录）撤销可能损坏画布；`app` 无法按内容修订号缓存视图。

## 建议下一步

1. 实现预检与新签名，`HistoryConflict` 文案键登记，同步修改 `crates/app/src/save.rs` 的调用点，实施见 [CV-1](../../docs/migration/tasks/remediation.md#cv-1)。
2. 增加构造不一致记录的测试，断言返回 `HistoryConflict` 且文档、栈、修订号不变。
3. 收口条件：`cargo test -p canvas --locked` 与 `cargo test -p app --locked` 通过。

## 相关

- [canvas 模块规格](../../docs/migration/modules/canvas.md#commands-and-undo)
- [canvas 施工单](../../docs/migration/tasks/canvas.md)
- [修复施工单 CV-1](../../docs/migration/tasks/remediation.md#cv-1)
- [session.rs](../../crates/canvas/src/session.rs)
- [app 保存链路](../../crates/app/src/save.rs)
