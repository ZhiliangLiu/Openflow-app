# Calling app methods on the GPUI executor triggers a Tokio panic

Module: app

## Background

GPUI's executor is not inside a Tokio runtime; calling `tokio::spawn` outside a runtime panics (the Panics section of the Tokio documentation). The specification requires `Shared` to hold a `tokio::runtime::Handle`, async methods to call `runtime.spawn` first and then wait on the `JoinHandle`, and sync methods to be O(1) and start no tasks. Today `open_project` and `close` in `crates/app/src/project.rs`, and `schedule_save` and `save_canvas` in `crates/app/src/save.rs`, call `tokio::spawn` directly, and `App::start` calls `tokio::task::spawn_blocking` directly. Existing tests are all inside `#[tokio::test]` and do not cover this.

## Current gap

- `Shared` has no `Handle`, `AppConfig` has no `with_runtime`, and there is no `app.runtime_unavailable`.
- Sync entry points such as `apply_canvas` create tasks in `schedule_save`, and panic when the calling thread is not inside a runtime.
- There is no test that calls `AppHandle` from a non-Tokio executor.

## Impact

When the desktop app calls these from the GPUI executor, opening, saving and editing may panic directly, which is a blocker for UI integration.

## Suggested next steps

1. Rework per [runtime and canvas slots](../../docs/architecture/modules/app.md#runtime-and-canvas-slots), implemented by [remediation `APP-2`](../../docs/migration/tasks/remediation.md#app-2); the scaffolding [`APP-1`](../../docs/migration/tasks/remediation.md#app-1) adds `with_runtime` first.
2. Closing condition: `cargo test -p app --locked --test integration runtime_bridge::` calls every async `AppHandle` method with `futures::executor::block_on` without panicking.

## Related

- [app module specification](../../docs/architecture/modules/app.md#runtime-and-canvas-slots)
- [app work order](../../docs/migration/tasks/app.md)
- [remediation APP-2](../../docs/migration/tasks/remediation.md#app-2)
- [app-canvas-lock-latency](app-canvas-lock-latency.md)
- `crates/app/src/project.rs`
- `crates/app/src/save.rs`
