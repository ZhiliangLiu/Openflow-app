# Parse, edit and save time for 2k/5k canvas nodes is unmeasured

Module: canvas

## Background

The module specification requires recording parse, move and undo time and memory for 2k/5k nodes on the same device, and comparing them with the old baseline. Current tests use only small fixtures to verify behavior, with no performance measurement. `app`'s canvas commands still execute synchronously under the application state lock; the shared-snapshot design ([shared snapshot](../docs/architecture/modules/canvas.md#shared-snapshot)) lands in [CV-6](../docs/migration/tasks/remediation.md#cv-6), and measurement must be done once before and once after it.

## Current gap

There is no record of parse, move, batch edit, undo/redo, serialization or save time for 2k/5k canvases, and no peak memory data. `plan_batch`, `finish_group_drag` and the save path clone or serialize the whole document, and the cost is not quantified.

## Impact

Very large canvases may freeze the interface during editing, saving or switching; there is no way to judge whether the migration plan's performance threshold is met, or whether deferred rendering, incremental saving or moving canvas work out of the application state lock is needed.

## Suggested next steps

1. Per [CV-9](../docs/migration/tasks/remediation.md#cv-9), generate synthetic canvases with 2k and 5k nodes, and measure parse, single-node move, batch move, undo/redo, `to_bytes`, `shared_document` and the save chain for time and peak memory on the same macOS device.
2. Run the old version on the same device for comparison, recording inputs, versions, file sizes and measurement method.
3. Write the measurements as a test marked `#[ignore]` in `crates/canvas/tests/performance.rs`, so they are not just one-off numbers.
4. Closing condition: `cargo test -p canvas --release --test integration performance:: -- --ignored --nocapture` outputs each metric and it is written into the acceptance record; when a threshold from the migration plan is exceeded, optimize and re-measure in the same fix.

## Related

- [canvas module specification › acceptance and testing](../docs/architecture/modules/canvas.md#acceptance-and-testing)
- [canvas work order](../docs/migration/tasks/canvas.md)
- [remediation work order CV-9](../docs/migration/tasks/remediation.md#cv-9)
- [app state lock issue](../archive/issues/app-canvas-lock-latency.md)
