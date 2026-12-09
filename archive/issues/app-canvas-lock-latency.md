# 画布命令在应用状态锁内同步执行，可能阻塞 GPUI 线程

模块：app

## 来龙去脉

`app` 规格要求 `AppHandle` 方法不阻塞 GPUI 线程；画布按 `CanvasSlot` 各有独立的 `tokio::sync::Mutex<CanvasSession>`，锁顺序先 slot 后全局状态，视图与保存快照是 O(1) 的 `Arc` 克隆（依赖 canvas 的 `Arc<CanvasDocument>` 快照）。当前 `edit_canvas` 在持有应用状态锁时调用 `CanvasSession::apply`，`canvas_view` 在锁内克隆整份 `CanvasDocument`。

## 当前缺口

- `crates/app/src/save.rs` 的 `apply_canvas`、`undo`、`redo` 走 `edit_canvas`，在 `self.state()` 互斥锁内执行画布命令。
- `crates/app/src/app.rs` 的 `OpenCanvas::view` 克隆 `CanvasDocument`，`canvas_view` 在锁内调用它。
- 没有 `CanvasSlot`，没有并发测试和 2k/5k 画布的耗时记录。

## 影响

大画布编辑、撤销、切换或订阅快照时可能阻塞 GPUI 线程，造成输入卡顿；其他 `AppHandle` 调用也会等待同一把状态锁。

## 建议下一步

1. 依赖 canvas 的 `Arc<CanvasDocument>` 快照契约；按[运行时与画布槽位](../../docs/migration/modules/app.md#runtime-and-canvas-slots)改造，由 [remediation `APP-2`](../../docs/migration/tasks/remediation.md#app-2) 施工。
2. 收口条件：`cargo test -p app --locked --test runtime_bridge` 中“长命令期间 `subscribe`、`canvas_view` 与其他画布命令不被阻塞”与 `Arc::ptr_eq` 用例通过，并在变更说明里记录 2k/5k 画布的命令与视图耗时。

## 相关

- [app 模块规格](../../docs/migration/modules/app.md#runtime-and-canvas-slots)
- [app 施工单](../../docs/migration/tasks/app.md)
- [remediation APP-2](../../docs/migration/tasks/remediation.md#app-2)
- [画布命令实现](../../crates/app/src/save.rs)
- [视图实现](../../crates/app/src/app.rs)
- [画布性能问题](../../issues/canvas-performance.md)
