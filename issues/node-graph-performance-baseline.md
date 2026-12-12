# node-graph 2k/5k frame time and port queries are not compared with the old baseline

Module: node-graph

## Background

The module specification requires recording pan and zoom frame time and port query time for 2k and 5k node canvases on the same device, and comparing them with the phase 0 old baseline. `examples/large_graph.rs --bench` and `spatial::tests::port_query_timing_report` already provide measurement entry points, but the migration plan's phase 0 baseline is not recorded in the current repository, and the old Electrobun environment has not been run on the same machine.

## Current gap

- There are no p50/p95/max records for pan and zoom with 2k/5k nodes on macOS, Windows or Linux.
- There are no average and p95 microsecond numbers for 5000 nodes × 4 ports and 10,000 queries.
- There is no same-machine drag and zoom frame time for the old version's 2k/5k canvases, so whether the migration plan's performance target is met cannot be judged.

## Impact

A large canvas may be noticeably slower in the new version than the old one, or dot and edge drawing at low zoom may lower the frame rate; without a baseline, there is no way to decide whether to merge paths, reduce sampling or adjust `OVERSCAN_PX`. Data correctness is unaffected.

## Suggested next steps

1. Run `cargo run -p node-graph --example large_graph --release --locked -- --nodes 2000 --bench` and `--nodes 5000 --edges 20000 --bench` three times each on macOS, Windows and Linux.
2. Run `cargo test -p node-graph --lib --release --locked spatial::tests::port_query_timing_report -- --ignored --nocapture`.
3. On the same device, measure the same scenario in the old version per [migration plan §1.2](../docs/migration/MIGRATION_PLAN.md#12-metrics-measure-the-baseline-first-then-set-targets); when the old baseline is missing, state that in the record.
4. Closing condition: the data from all three platforms is entered in [node-graph work order §7.3](../docs/migration/tasks/node-graph.md#73-manual-acceptance-records); when a target is exceeded, optimize and re-measure in the same change.

## Related

- [node-graph module specification › performance budget](../docs/architecture/modules/node-graph.md#performance-budget)
- [node-graph work order T9](../docs/migration/tasks/node-graph.md#t9-large-graph-example-and-manual-acceptance)
- [Migration plan §1.2](../docs/migration/MIGRATION_PLAN.md#12-metrics-measure-the-baseline-first-then-set-targets)
