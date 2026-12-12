# Performance and cancellation teardown metrics

Module: providers

## Background

Module acceptance requires recording first-event latency for each protocol, peak memory for media downloads and cancellation teardown time, verified first on macOS and then using the same replays to verify TLS, proxy and cancellation on Windows and Linux.

## Current gap

Current tests verify only events and terminal states; there is no measurement of first-event latency, peak memory for a 100 MiB download, or time from cancellation to stream end, and no cross-platform numbers.

## Impact

Whether long streams, 100 MiB downloads and cancellation paths meet the performance targets cannot be judged, and there is no cross-platform evidence.

## Suggested next steps

1. Per [PRV-7](../docs/migration/tasks/remediation.md#prv-7), add measurement-only ignored tests `tests/platform_network.rs::measure_*` that make no assertions, outputting first-event latency, peak memory and cancellation-to-stream-end time.
2. Run the same local replays on all three platforms and record the numbers in this file.
3. Closing condition: `cargo test -p providers --locked --test platform_network -- --ignored --nocapture measure` runs successfully on all three platforms and the output is recorded.

## Related

- [providers module specification](../docs/architecture/modules/providers.md)
- [providers work order](../docs/migration/tasks/providers.md)
- [remediation work order PRV-7](../docs/migration/tasks/remediation.md#prv-7)
