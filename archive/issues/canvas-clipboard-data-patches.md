# The clipboard only accepts text snapshots, and the node copy hook's data patches and reference keys are missing

Module: canvas

## Background

In the old version, the node `copy` event returned data patches from each node hook (`undefined` deletes a key), covering text, TrumanMap (`trumanMapSnapshot`, `trumanMapPath`) and frame analysis (`frameAnalysis`) nodes; copying and creating a duplicate shared the same mechanism. The [canvas module specification](../../docs/migration/modules/canvas.md#clipboard) requires `ClipboardPayload::copy` to accept `data_patches`, and `has_workspace_references` to accept reference keys supplied by the caller. Today `copy` in `crates/canvas/src/clipboard.rs` takes `text_snapshots: &HashMap<NodeId, String>`, and `has_workspace_references` takes no arguments and only recognizes text paths.

## Current gap

- Only text nodes have a snapshot mechanism; copy patches for TrumanMap and frame analysis nodes cannot be expressed.
- The "delete key" semantics in patches (`null`) and `ClipboardInvalid` when a patch target is outside the selection tree are not implemented.
- The cross-project reference check hardcodes text keys, so references such as TrumanMap's `trumanMapPath` are not caught.

## Impact

Copying a TrumanMap or frame analysis node loses the snapshot or carries a project-internal path into another project; cross-project pasting may produce dangling references.

## Suggested next steps

1. Change the parameter to `data_patches`; `has_workspace_references(reference_keys)` receives keys passed by `app` per node type; implementation per [CV-4](../../docs/migration/tasks/remediation.md#cv-4), and update the call sites in `crates/app` in the same change.
2. Add copy, paste and cross-project rejection tests for the three node shapes.
3. Closing condition: `cargo test -p canvas --locked --test clipboard` and `cargo test -p app --locked` pass.

## Related

- [canvas module specification](../../docs/migration/modules/canvas.md#clipboard)
- [canvas work order](../../docs/migration/tasks/canvas.md)
- [remediation work order CV-4](../../docs/migration/tasks/remediation.md#cv-4)
- [clipboard.rs](../../crates/canvas/src/clipboard.rs)
- Old implementation reference: `master:apps/web/src/pages/workspace/panels/canvas/nodeClipboard.ts`, `master:packages/nodes/trumanMap/src/index.vue`
