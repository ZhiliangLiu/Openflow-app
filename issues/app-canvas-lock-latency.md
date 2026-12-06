# 画布命令在应用状态锁内同步执行，可能阻塞 GPUI 线程

模块：app

## 来龙去脉

`app` 规格要求 `AppHandle` 方法不阻塞 GPUI 线程，画布命令按会话处理，应用状态锁在 IO 或模块调用前释放。当前 `edit_canvas` 在持有应用状态锁时调用 `CanvasSession::apply`，`canvas_view` 也在锁内克隆视图数据。

## 当前缺口

`crates/app/src/save.rs:34-59` 的 `apply_canvas`/`undo`/`redo` 走 `edit_canvas`，后者在 `self.state()` 互斥锁内执行画布命令；`crates/app/src/app.rs:303` 的 `canvas_view` 在锁内构造 `CanvasView`。2k/5k 画布的批量移动、撤销或视图克隆可能长时间占用锁。

## 影响

大画布编辑、撤销、切换或订阅快照时可能阻塞 GPUI 线程，造成输入卡顿；其他 `AppHandle` 调用也会等待同一把状态锁。这与规格的非阻塞承诺不符。

## 建议下一步

1. 把画布命令移到每画布串行队列或独立任务，状态锁只用于取会话句柄和提交结果；`canvas_view` 改为锁内取快照句柄、锁外构造视图。
2. 保持保存队列、编辑修订号和事件顺序不变，补并发测试：命令执行期间其他句柄调用不被阻塞。
3. 在 2k/5k 画布上测输入延迟和命令耗时，对照迁移计划门槛。
4. 收口条件：并发测试和性能测量通过，`app` 规格的非阻塞承诺有测试证明。

## 相关

- [app 模块规格](../docs/migration/modules/app.md)
- [app 施工单](../docs/migration/tasks/app.md)
- [画布命令实现](../crates/app/src/save.rs)
- [视图实现](../crates/app/src/app.rs)
- [画布性能问题](canvas-performance.md)
