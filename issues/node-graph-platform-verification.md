# node-graph real-window input and rendering on Windows and Linux are not accepted

Module: node-graph

## Background

`node-graph`'s automated tests verify viewport, indexing, drawing, interaction and virtualization in GPUI test windows, but pointer, wheel, trackpad pinch, file drag and drop and DPI behavior on real platforms still depend on the window system. The old Vue Flow behavior is in `master:apps/web/src/pages/workspace/panels/canvas/index.vue` and `master:apps/web/src/lib/canvasShortcuts.ts`; the current implementation has run `examples/large_graph.rs` only on macOS, with no records for Windows or Linux.

## Current gap

- Windows and Linux (X11; test Wayland separately when present) have not run the 2k/5k node example, and drag, marquee selection, single/double click, right click, middle-button pan, wheel pan, `Ctrl` + wheel zoom, pinch, connection snapping, resize handles and file drag and drop are unchecked.
- Whether dots and edges stay crisp after moving the window between 1× and 2× scaled displays is not recorded.
- Whether pointer capture, wheel direction and pinch events agree across all three platforms is only inferred from macOS.

## Impact

Windows/Linux users may encounter reversed wheel direction, ineffective pinch, offset drag and drop, or blurry dots at high DPI. The problems do not affect data persistence, but an unusable canvas interaction blocks editing.

## Suggested next steps

1. Per [node-graph work order T9](../docs/migration/tasks/node-graph.md#t9-large-graph-example-and-manual-acceptance), run `cargo run -p node-graph --example large_graph --locked -- --nodes 2000` on Windows and Linux.
2. Execute the input checklist in T9 step 1 item by item, recording platform, window system, display scaling and result.
3. Closing condition: the checklist passes on all three platforms, or failing items are listed and fixed; after fixing, rerun `cargo test -p node-graph --locked` and `cargo clippy -p node-graph --all-targets --locked -- --deny warnings`.

## Related

- [node-graph module specification](../docs/architecture/modules/node-graph.md)
- [node-graph work order](../docs/migration/tasks/node-graph.md#t9-large-graph-example-and-manual-acceptance)
- [Large graph example](../library/node-graph/examples/large_graph.rs)
