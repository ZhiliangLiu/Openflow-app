# rich-text performance for a 100,000-character document and long tables is not compared with the old baseline

Module: rich-text

## Background

The specification requires measuring first layout, scroll frame time and input-to-paint latency for a 100,000-character document and long tables in a real window, and comparing them with the old baseline. `examples/large_document.rs` already generates a 100,000-character document, a 1000-row GFM table and a 200-row complex HTML table and displays measurements, but the phase 0 old baseline is not recorded in the current repository, and data from all three platforms has not been collected.

## Current gap

- There are no records on any of the three platforms for `open_ms`, `first_frame_ms`, scroll frame interval p95 or input latency p95 at the end of the document.
- There are no records of editing time inside the two long tables.
- There is no same-machine baseline for the old Tiptap document editor in the same scenario, so whether the migration plan's performance targets are met cannot be judged.

## Impact

A long document may stutter on first open, drop frames while scrolling or show noticeably higher input latency than the old version; without a baseline, there is no way to decide whether pagination beyond virtualization, incremental layout or parse caching is needed. Data correctness is unaffected.

## Suggested next steps

1. Per M5 in [rich-text work order task 12](../docs/migration/tasks/rich-text.md#task-12-examples-manual-acceptance-and-final-acceptance), run `cargo run -p rich-text --example large_document --release` on macOS, Windows and Linux.
2. Record device, OS, `open_ms`, `first_frame_ms`, scroll p95, input p95, and the time for one edit inside each long table.
3. On the same device, measure the old version in the same scenario per [migration plan §1.2](../docs/migration/MIGRATION_PLAN.md#12-metrics-measure-the-baseline-first-then-set-targets); when the baseline is missing, state that.
4. Closing condition: the data from all three platforms is written into the acceptance record; when a target is exceeded, optimize and re-measure in the same change.

## Related

- [rich-text module specification › acceptance and testing](../docs/architecture/modules/rich-text.md#acceptance-and-tests)
- [rich-text work order task 12](../docs/migration/tasks/rich-text.md#task-12-examples-manual-acceptance-and-final-acceptance)
- [Migration plan §1.2](../docs/migration/MIGRATION_PLAN.md#12-metrics-measure-the-baseline-first-then-set-targets)
