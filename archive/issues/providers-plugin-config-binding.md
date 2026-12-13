# Plugin provider configuration and secrets are not bound to the instance

Module: providers

## Background

The module specification requires: a plugin instance binds its own configuration and secrets when constructed; the registry registers only bound instances and their `MediaProviderConfig`; `connection_revision` is stored by the host and is independent of `adapter_identity`. In the old version, provider secrets lived in `settings.mediaProviderConfigs.<id>.apiKey`.

## Current gap

`ProviderRegistry::register_plugin(plugin)` in `crates/providers/src/contracts.rs` takes no configuration, internally calls `register_plugin_with_config` and sets `connection_revision` to `adapter_identity`; the same configuration change therefore cannot be recognized by checkpoints, and identity and connection affect each other. `PluginContext` carries no configuration, and the convention for how plugins obtain secrets is not written into the port.

## Impact

After a user changes a secret or address, old checkpoints still look matching, or after a plugin upgrade the change is treated as a connection change and recovery is refused; there is no unified convention for injecting credentials into Wasm providers.

## Suggested next steps

1. [PRV-1](../../docs/migration/tasks/remediation.md#prv-1) removes `register_plugin` without configuration, renames the configured registration to `register_plugin`, and forbids deriving one item from the other.
2. Add two cases to `tests/media_recovery.rs`: "connection revision changes while identity stays the same" and "identity changes while connection revision stays the same".
3. Closing condition: `cargo test -p providers --locked --test integration media_recovery::` passes, and `rg "register_plugin_with_config" crates` returns no results.

## Related

- [providers module specification](../../docs/architecture/modules/providers.md)
- [providers work order](../../docs/migration/tasks/providers.md)
- [remediation work order PRV-1](../../docs/migration/tasks/remediation.md#prv-1)
- [plugins module specification](../../docs/architecture/modules/plugins.md)
