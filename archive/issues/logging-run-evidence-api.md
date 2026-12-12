# logging's run evidence has no complete public interface: the panic marker is unreadable, and the graphics backend cannot be written

Module: logging

## Background

The `runs` table stores `panic_observed_at` and `gpu_backend`, and the diagnostic bundle exports them. The module specification defines `PreviousRun::panic_observed()` and `LogHandle::set_gpu_backend(GpuBackend)`; see [contract](../../docs/architecture/modules/logging.md#public-interface). A run may capture a panic first and later shut down normally, with both pieces of evidence present.

## Current gap

- `PreviousRun::exit()` (`crates/logging/src/contracts.rs`) returns `Clean` directly when `ended_at` is present, and `panic_observed_at` is unreadable, so a run that panicked and then shut down normally loses the panic indication.
- `gpu_backend` is fixed to `None` in `new_run` in `crates/logging/src/handle.rs`, with no write path; `diagnostics.rs` only allows `metal`, `vulkan` and `dx12`, but there is no corresponding enum.
- There is no `GpuBackend` type and no writer-thread update command.

## Impact

`ui` cannot warn that "the last run recorded an application crash"; the graphics backend field in the diagnostic bundle is always empty, so graphics problems cannot be grouped by backend.

## Suggested next steps

1. LOG-1 adds `PreviousRun::panic_observed`, `GpuBackend` and the `set_gpu_backend` signature.
2. LOG-4 adds a writer-thread command to update `runs.gpu_backend` in `writer.rs` and `database.rs`; LOG-3 wires it in `handle.rs`.
3. Closing condition: `cargo test -p logging --locked` covers `panic_observed()` being true and `exit()` being `Clean` after a panic followed by a normal shutdown, and the diagnostic bundle's `runs.json` containing the value after `set_gpu_backend`.

## Related

- [logging module specification › contract](../../docs/architecture/modules/logging.md#public-interface)
- [logging work order](../../docs/migration/tasks/logging.md)
- Fix tasks: [LOG-1](../../docs/migration/tasks/remediation.md#log-1), [LOG-3](../../docs/migration/tasks/remediation.md#log-3), [LOG-4](../../docs/migration/tasks/remediation.md#log-4)
- [Run evidence implementation](../../crates/logging/src/contracts.rs)
