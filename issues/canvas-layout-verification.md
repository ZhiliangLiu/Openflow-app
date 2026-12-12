# Whole-graph layout verifies only small single-line graphs; multi-line and tall-component layouts are not covered

Module: canvas

## Background

`canvas` uses `rust-sugiyama` to generate the hierarchy. The specification requires acceptance by level, minimum spacing and no overlap, rather than comparing point-by-point coordinates; `rust-sugiyama` provides only a uniform `vertex_spacing` and cannot express the old version's `nodesep`, `ranksep` and `edgesep` separately. Current tests focus on small single-line graphs.

## Current gap

`crates/canvas/tests/layout.rs` verifies only two tall nodes in the same rank, and `layout_fixture_is_usable` only asserts that nodes have positions; it does not assert multi-line wrapping, no overlap between components, between rows, or after top-aligning tall components. The differences between `rust-sugiyama` geometry on the three platforms and real Dagre output are also not compared.

## Impact

Multi-line canvases or tall components may overlap, have excessive row spacing or show top-alignment drift; these problems do not appear in small synthetic fixtures. If `rust-sugiyama` cannot meet the old graph's constraints, a Dagre port or adaptation is needed later.

## Suggested next steps

1. Per [CV-7](../docs/migration/tasks/remediation.md#cv-7), add layout fixtures with multiple components, multiple rows and nodes with obvious height differences, and assert that every pair of nodes is non-overlapping, same-rank spacing is not below the minimum, and components do not cross.
2. Run old Dagre on the same fixtures (`master` worktree, `node` script) and compare levels and top alignment; record the spacing differences `rust-sugiyama` cannot express.
3. Run the layout tests once each on macOS, Windows and Linux, recording dependency versions and geometry differences.
4. Closing condition: the new layout tests pass on all three platforms; if the old graph constraints cannot be met, complete a Dagre evaluation in the same change and update the module specification.

## Related

- [canvas module specification](../docs/architecture/modules/canvas.md#open-questions)
- [canvas work order](../docs/migration/tasks/canvas.md)
- [remediation work order CV-7](../docs/migration/tasks/remediation.md#cv-7)
- [layout implementation](../crates/canvas/src/layout.rs)
- [layout tests](../crates/canvas/tests/layout.rs)
