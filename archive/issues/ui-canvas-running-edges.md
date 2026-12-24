# Canvas never marks running connections, so edge animation has no effect

Module: ui

## Background

**Settings → General** offers a connection animation switch, stored as `edge_animation_enabled` in `crates/ui/src/state/preferences.rs`. The semantic canvas passes it to the graph through `EdgePresentation::with_animated` in `crates/ui/src/canvas/nodes/semantic.rs`. `library/node-graph` animates only the edges listed in `EdgePresentation::with_running_edges`, timed from `with_run_starts`.

## Current gap

- The semantic canvas never calls `with_running_edges` or `with_run_starts`, so the running-edge set is always empty.
- Turning the animation switch on or off therefore changes nothing on screen, even while a generation that flows along a connection is running.

## Impact

Users cannot see which connections are feeding a running generation, and the animation setting looks broken. The custom connection highlight colour works, because it does not depend on the running set.

## Suggested next steps

1. Derive the running edges from the active generation tasks of the open canvas: the edges whose target node has a task in progress, keyed by task start time.
2. Feed them to `EdgePresentation::with_running_edges` and `with_run_starts` in `crates/ui/src/canvas/nodes/semantic.rs`, refreshing when task state changes rather than every frame.
3. Respect reduced motion, which `EdgePresentation::with_reduced_motion` already carries.
4. Closing condition: with animation enabled, the edges into a node with a running generation animate until the task ends, they stop when the switch is off, and a UI test covers the running-edge set.

## Related

- [User guide: Settings and customization (English)](../../docs/user-guide/en/11-settings-and-customization.md)
- [User guide: Settings and customization (Chinese)](../../docs/user-guide/zh-CN/11-settings-and-customization.md)
- [UI module specification](../../docs/architecture/modules/ui.md)
