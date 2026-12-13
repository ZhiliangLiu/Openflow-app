# SettingsStore lacks revision query, conditional writes and external-change watching

Module: workspace

## Background

The old `conf` re-read the disk on every read and watched for external changes. The [workspace module specification](../../docs/architecture/modules/workspace.md#settings-file-and-project-list) requires `SettingsStore::revision`, `set_if(expected, …)` and `watch` (`SettingsWatcher`, `SettingsChange::{Reloaded, ReloadFailed}`). The `connectors` approval digest and the `app` settings queue use `set_if` to combine the observed revision with a disk comparison into a single check. Today `settings.rs` has only `reload` and `set`, and external changes surface only as `Conflict` on the next write.

## Current gap

- No `revision`, `SettingsRevision` or `set_if`.
- No settings file watching or automatic reload; corrupted content has no `ReloadFailed` event.
- `serde_json`'s `preserve_order` relies only on feature unification from other crates, so key order may not be preserved when `workspace` is built alone.

## Impact

After the user edits `settings.json` externally, the interface shows old values until a write conflict reveals it; callers cannot perform optimistic concurrency checks.

## Suggested next steps

1. [WS-1](../../docs/migration/tasks/remediation.md#ws-1) declares `preserve_order` for `serde_json` in the `workspace` manifest (`notify` is already in the manifest), and [WS-7](../../docs/migration/tasks/remediation.md#ws-7) implements the methods and watching.
2. Cover the acceptance row "settings revision and external changes", including key order when built alone.
3. Closing condition: `cargo test -p workspace --locked --test integration settings::` passes, and `cargo tree -p workspace -e features -i serde_json` shows `preserve_order`.

## Related

- [workspace module specification](../../docs/architecture/modules/workspace.md#settings-file-and-project-list)
- [workspace work order](../../docs/migration/tasks/workspace.md)
- [remediation work order WS-7](../../docs/migration/tasks/remediation.md#ws-7)
- [settings.rs](../../crates/workspace/src/settings.rs)
