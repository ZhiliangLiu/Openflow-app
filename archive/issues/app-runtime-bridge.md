# app 在 GPUI 执行器上调用会触发 Tokio panic

模块：app

## 来龙去脉

GPUI 的执行器不在 Tokio 运行时内；`tokio::spawn` 在运行时之外调用会 panic（tokio 文档的 Panics 小节）。规格规定 `Shared` 持有 `tokio::runtime::Handle`，异步方法先 `runtime.spawn` 再等待 `JoinHandle`，同步方法必须 O(1) 且不启动任务。当前 `crates/app/src/project.rs` 的 `open_project` 与 `close`、`crates/app/src/save.rs` 的 `schedule_save`、`save_canvas` 直接调用 `tokio::spawn`，`App::start` 直接调用 `tokio::task::spawn_blocking`。现有测试都在 `#[tokio::test]` 内，没有覆盖这一点。

## 当前缺口

- `Shared` 没有 `Handle`，`AppConfig` 没有 `with_runtime`，没有 `app.runtime_unavailable`。
- `apply_canvas` 等同步入口在 `schedule_save` 中创建任务，在调用线程不在运行时时会 panic。
- 没有用非 Tokio 执行器调用 `AppHandle` 的测试。

## 影响

桌面应用由 GPUI 执行器调用时，打开项目、保存和编辑可能直接 panic，是接入 UI 的阻塞项。

## 建议下一步

1. 按[运行时与画布槽位](../../docs/migration/modules/app.md#runtime-and-canvas-slots)改造，由 [remediation `APP-2`](../../docs/migration/tasks/remediation.md#app-2) 施工；脚手架 [`APP-1`](../../docs/migration/tasks/remediation.md#app-1) 先加入 `with_runtime`。
2. 收口条件：`cargo test -p app --locked --test runtime_bridge` 用 `futures::executor::block_on` 调用全部异步 `AppHandle` 方法不 panic。

## 相关

- [app 模块规格](../../docs/migration/modules/app.md#runtime-and-canvas-slots)
- [app 施工单](../../docs/migration/tasks/app.md)
- [remediation APP-2](../../docs/migration/tasks/remediation.md#app-2)
- [app-canvas-lock-latency](app-canvas-lock-latency.md)
- `crates/app/src/project.rs`
- `crates/app/src/save.rs`
