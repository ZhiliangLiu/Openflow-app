# ProjectRegistry lacks rename and scene registration operations

Module: workspace

## Background

The old `useWorkspaceStore` provided `renameProject`, `addScene`, `renameScene` and `removeScene`. The [workspace module specification](../../docs/architecture/modules/workspace.md#settings-file-and-project-list) defines `ProjectRegistry::rename`, `scenes`, `register_scene`, `rename_scene`, `forget_scene` and `InvalidName`. `ProjectRegistry` in `crates/workspace/src/settings.rs` only has registration, removal, movement and recent use.

## Current gap

- No rename (trim whitespace, `InvalidName` for an empty name, `NotFound` for an unregistered project, synchronize the current project).
- No reading, registration, renaming or removal of `sceneList`, and each operation must preserve the other list and unknown fields.

## Impact

`app` cannot implement project renaming and the recent scene list, and can only bypass `ProjectRegistry` to modify settings directly, breaking the unified order preservation and revision validation.

## Suggested next steps

1. [WS-7](../../docs/migration/tasks/remediation.md#ws-7) implements it, depending on [WS-1](../../docs/migration/tasks/remediation.md#ws-1).
2. Cover the acceptance row "project and scene registration".
3. Closing condition: `cargo test -p workspace --locked --test integration settings::` passes.

## Related

- [workspace module specification](../../docs/architecture/modules/workspace.md#settings-file-and-project-list)
- [workspace work order](../../docs/migration/tasks/workspace.md)
- [remediation work order WS-7](../../docs/migration/tasks/remediation.md#ws-7)
- [settings.rs](../../crates/workspace/src/settings.rs)
- Old implementation reference: `master:apps/web/src/stores/workspace.ts`
