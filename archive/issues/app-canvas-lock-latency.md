# Canvas commands run synchronously inside the app state lock and may block the GPUI thread

Module: app

## Background

The `app` specification requires `AppHandle` methods not to block the GPUI thread; canvases each have an independent `tokio::sync::Mutex<CanvasSession>` per `CanvasSlot`, the lock order is slot first and then global state, and views and saved snapshots are O(1) `Arc` clones (relying on canvas's `Arc<CanvasDocument>` snapshots). Today `edit_canvas` calls `CanvasSession::apply` while holding the app state lock, and `canvas_view` clones the whole `CanvasDocument` under the lock.

## Current gap

- `apply_canvas`, `undo` and `redo` in `crates/app/src/save.rs` go through `edit_canvas` and execute canvas commands inside the `self.state()` mutex.
- `OpenCanvas::view` in `crates/app/src/app.rs` clones `CanvasDocument`, and `canvas_view` calls it under the lock.
- There is no `CanvasSlot`, no concurrency test and no timing record for 2k/5k canvases.

## Impact

Editing, undoing, switching or subscribing to a snapshot of a large canvas may block the GPUI thread and cause input lag; other `AppHandle` calls also wait for the same state lock.

## Suggested next steps

1. Rely on canvas's `Arc<CanvasDocument>` snapshot contract; rework per [runtime and canvas slots](../../docs/architecture/modules/app.md#runtime-and-canvas-slots), implemented by [remediation `APP-2`](../../docs/migration/tasks/remediation.md#app-2).
2. Closing condition: in `cargo test -p app --locked --test integration runtime_bridge::`, the cases "`subscribe`, `canvas_view` and other canvas commands are not blocked during a long command" and `Arc::ptr_eq` pass, and the change description records command and view timings for 2k/5k canvases.

## Related

- [app module specification](../../docs/architecture/modules/app.md#runtime-and-canvas-slots)
- [app work order](../../docs/migration/tasks/app.md)
- [remediation APP-2](../../docs/migration/tasks/remediation.md#app-2)
- [canvas command implementation](../../crates/app/src/semantic_canvas.rs)
- [view implementation](../../crates/app/src/app.rs)
- [canvas performance issue](../../issues/canvas-performance.md)
