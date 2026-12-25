# Canvas layout tests have no recorded runs on macOS, Windows and Linux

Module: canvas

## Background

`canvas` uses `rust-sugiyama` to generate the hierarchy. The specification requires acceptance by level, minimum spacing and no overlap, rather than comparing point-by-point coordinates; `rust-sugiyama` provides only a uniform `vertex_spacing` and cannot express the `nodesep`, `ranksep` and `edgesep` of `master:apps/web/src/pages/workspace/panels/canvas/arrangeCanvas.ts` separately.

`crates/canvas/tests/integration/layout.rs` checks these rules on `crates/canvas/tests/fixtures/layout-multirow.json`, a graph with several components, multiple rows and nodes of very different heights: `multirow_layout_has_no_overlaps`, `multirow_layout_respects_gap_floors`, `components_do_not_cross`, `tall_nodes_are_top_aligned_per_rank` and `rank_assignment_matches_dagre_reference`, which compares ranks and the order within each rank with a recorded Dagre reference. Running them on each platform needs a macOS, a Windows and a Linux host.

## Current gap

There is no recorded result of `cargo test -p canvas --locked --test integration layout::` on macOS, Windows or Linux, so it is not known whether `rust-sugiyama` produces geometry that meets the same rules on all three platforms.

## Impact

If the geometry differs on a platform, whole-graph arrangement there may overlap nodes, break spacing or order ranks differently, and no recorded test run would show it. Arrangement changes node positions only and can be undone; no data is lost.

## Suggested next steps

1. Run `cargo test -p canvas --locked --test integration layout::` once each on macOS, Windows and Linux, and record the OS version, the `rust-sugiyama` version from `Cargo.lock` and the result.
2. If a platform fails, fix `crates/canvas/src/layout.rs`. If `rust-sugiyama` cannot meet the constraints there, evaluate a Dagre port and update the module specification in the same change.
3. Closing condition: the command passes on all three platforms, and the three results are recorded in the change description.

## Related

- [canvas module specification](../../docs/architecture/modules/canvas.md#open-questions)
- [canvas work order](../../docs/migration/tasks/canvas.md)
- [remediation work order CV-7](../../docs/migration/tasks/remediation.md#cv-7)
- [layout implementation](../../crates/canvas/src/layout.rs)
- [layout tests](../../crates/canvas/tests/integration/layout.rs)
