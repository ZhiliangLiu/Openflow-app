# Inventory and migration entry point for legacy TypeScript providers

Module: providers

## Background

In the old version, media providers are `.ts` sources in the data directory, loaded by a JS VM (`master:apps/server/src/utils/media/provider.ts`); the new application runs no JS and has no TS parser, and `checkForUpdates`/`updateVendor` have been removed from the contract. The module specification states that old TS is only inventoried (file name, provider ID, SHA-256, configuration key); its models and forms are not reused, the user selects a new adapter source for each ID, old files are kept, and they are deleted only after per-file confirmation.

## Current gap

`app` has no legacy provider inventory or migration entry point: it does not list valid file names, IDs, SHA-256 values and `settings.mediaProviderConfigs.<id>` configuration keys, has no UI for selecting a built-in, template or Wasm source per ID, and has no "delete only after per-file confirmation" flow. `ProviderRegistry` already returns `InvalidConfig` for a conflict on the same ID, but there is no migration test for "each ID has exactly one active source".

## Impact

Unmigrated custom providers are unavailable in the new application; there is no replacement flow for the old online update check; and users lack a migration entry point and a confirmation UI for "keep the original file".

## Suggested next steps

1. `app` implements the inventory (without reading or executing source code) and provides UI for selecting a source per ID and confirming deletion file by file.
2. Per [PRV-6](../../docs/migration/tasks/remediation.md#prv-6), add a single-active-source registration test in `providers`.
3. Closing condition: the single-active-source case in `cargo test -p providers --locked --test integration legacy_checkpoint::` passes; the `app` inventory test on a fixture directory containing TS sources obtains file names, IDs, SHA-256 values and configuration keys without executing any script.

## Related

- [providers module specification](../../docs/architecture/modules/providers.md)
- [providers work order](../../docs/migration/tasks/providers.md)
- [remediation work order PRV-6](../../docs/migration/tasks/remediation.md#prv-6)
- [app module specification](../../docs/architecture/modules/app.md)
