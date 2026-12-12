# logging diagnostics export writes to a caller-specified directory, with no upper bound, record limit or cancellation

Module: logging

## Background

The [migration specification](../../docs/migration/AGENTS.md#hard-constraints) requires `logging` to write log files and diagnostic bundles only inside the given log directory. The module specification fixes export to `<log directory>/exports/`, with a range of `from`, `to` and `run`, a record limit and a cancellation callback, and has `app` and `ui` reveal the result in the file manager; see [diagnostics export](../../docs/architecture/modules/logging.md#diagnostics-export). The old version had no diagnostics export.

## Current gap

- `LogHandle::export_diagnostics(range, destination: &Path)` (`crates/logging/src/handle.rs`) creates `openflow-diagnostics-<id>` under any directory the caller gives, and `Export::new` in `crates/logging/src/diagnostics.rs` only requires that directory to exist.
- `ExportRange` is an enum of two variants, `Since(SystemTime)` and `Run(String)`, with no upper bound `to` and no way to combine them.
- There is no record limit: `write_bundle` pages in batches of 256 lines until the snapshot's upper bound.
- There is no cancellation entry point and no `LogError::ExportCancelled`.
- `DiagnosticsReport` has no `truncated()`.
- Empty ranges are not rejected.

## Impact

A caller can make the logging module write outside the log directory, violating the data-write boundary; on a log database approaching 500 MB, export cannot be cancelled and the output size is unbounded.

## Suggested next steps

1. LOG-1 introduces the `ExportRange` builder, `DiagnosticsReport::truncated`, `LogError::ExportCancelled` and the new `export_diagnostics` signature.
2. LOG-5 implements the `exports/` directory, range intersection, keeping the latest `max_records` entries, inter-batch cancellation and cleanup in `diagnostics.rs`.
3. LOG-3 wires it in `handle.rs` and updates `crates/logging/tests/logging.rs`.
4. Closing condition: `cargo test -p logging --locked` passes tests for export location, empty ranges, name collisions, limit truncation and cancellation cleanup; `export_diagnostics` no longer accepts a destination parameter.

## Related

- [logging module specification › diagnostics export](../../docs/architecture/modules/logging.md#diagnostics-export)
- [logging work order](../../docs/migration/tasks/logging.md)
- Fix tasks: [LOG-1](../../docs/migration/tasks/remediation.md#log-1), [LOG-3](../../docs/migration/tasks/remediation.md#log-3), [LOG-5](../../docs/migration/tasks/remediation.md#log-5)
- [Diagnostics export implementation](../../crates/logging/src/diagnostics.rs)
- [Diagnostics export time and memory not verified](../../issues/logging-diagnostics-export.md)
