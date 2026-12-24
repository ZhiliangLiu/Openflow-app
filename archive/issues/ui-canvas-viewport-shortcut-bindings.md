# Canvas viewport and snap commands have no registered keyboard shortcuts

Module: ui

## Background

The semantic canvas exposes `Fit view`, `Reset zoom`, and `Snap to grid` from the bottom-left FloatingToolbar and from the blank-canvas context menu (`crates/ui/src/canvas/nodes/semantic.rs`, `canvas_context_menu`). The blank-canvas context menu shows shortcut hints for commands that have an `Action` binding (`Paste`, `Select all`, `Undo`, `Redo`, and `Arrange canvas`), but these three viewport commands are click handlers with no action and no key binding, so their menu rows carry no shortcut hint and keyboard users have no direct path to them. The audit finding A3-15 asked the blank-canvas context menu to offer viewport commands with shortcuts; selecting product-approved bindings was not part of the wave 2 scope.

## Current gap

`Fit view`, `Reset zoom`, and `Snap to grid` use `on_select` closures in `canvas_context_menu` and the FloatingToolbar instead of shared actions. No keys for them are registered in `SemanticCanvasPanel::bind_keys`, and `docs/user-guide/{en,zh-CN}/12-shortcuts-and-troubleshooting.md` lists no canvas shortcuts for them.

## Impact

The blank-canvas context menu cannot display shortcut hints for these viewport commands, and keyboard-only users must reach the FloatingToolbar or pointer menu. No data is at risk because all three commands only change the view or drag snapping.

## Suggested next steps

1. Agree on canvas-scoped bindings with product and check them against the existing `SemanticCanvas` key map and text editing shortcuts.
2. Define actions for fit view, reset zoom, and snapping in `crates/ui/src/canvas/nodes/semantic.rs`, bind them in `SemanticCanvasPanel::bind_keys`, and dispatch the blank-canvas menu items and FloatingToolbar buttons through those actions with `shortcut_from`.
3. Update the canvas shortcut tables in `docs/user-guide/en/12-shortcuts-and-troubleshooting.md` and `docs/user-guide/zh-CN/12-shortcuts-and-troubleshooting.md`, and the blank-canvas context-menu section in chapter 04 of both guides.
4. Closing condition: a UI test asserts the three menu rows expose the new bindings and dispatch the same viewport changes as the toolbar.

## Related

- [UI module specification](../../docs/architecture/modules/ui.md)
- [UI work order](../../docs/migration/tasks/ui.md)
