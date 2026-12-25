# Canvas arrangement tests have no recorded runs on macOS, Windows and Linux

Module: canvas

## Background

`master:apps/web/src/pages/workspace/panels/canvas/arrangeCanvas.ts` arranges a canvas by graph layers. `canvas` instead places cards in the fixed zones of the [module specification](../docs/architecture/modules/canvas.md#arrangement), with its own code in `crates/canvas/src/zones.rs` and `crates/canvas/src/film.rs`. The specification requires that arranging keeps the film order, gives the same positions when repeated, and never lets cards overlap.

`crates/canvas/tests/integration/layout.rs` and `crates/canvas/tests/integration/film_order.rs` check these rules on random boards and on fixed examples, among them `random_boards_keep_disjoint_zones_and_one_video_column`, `arranging_the_canvas_never_changes_the_film` and `arranging_the_canvas_twice_gives_identical_positions`. The required local check is the workspace build, which does not run them. The scheduled workflow `.github/workflows/rust-tests.yaml` covers Ubuntu and macOS, not Windows.

## Current gap

There is no recorded result of `cargo test -p canvas --locked` on macOS, Windows or Linux that includes these tests.

## Impact

If a rule does not hold, arranging a canvas could overlap cards, move them again when repeated, or change the order of the finished film, and no recorded test run would show it. Arrangement changes only card positions and can be undone; no data is lost.

## Suggested next steps

1. Run `cargo test -p canvas --locked` once each on macOS, Windows and Linux, and record the OS version and the result.
2. If a test fails, fix `crates/canvas/src/zones.rs`, `crates/canvas/src/film.rs` or `crates/canvas/src/layout.rs`.
3. Closing condition: the command passes on all three platforms, and the three results are recorded in the change description.

## Related

- [canvas module specification](../docs/architecture/modules/canvas.md#acceptance-and-testing)
- [canvas work order](../docs/migration/tasks/canvas.md)
- [layout tests](../crates/canvas/tests/integration/layout.rs)
- [film order tests](../crates/canvas/tests/integration/film_order.rs)
