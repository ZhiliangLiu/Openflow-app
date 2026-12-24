# Installed Wasm media provider plugins never reach media generation

Module: app

## Background

The plugin kernel can install, enable and instantiate components of the `media-provider-plugin` world (`crates/plugins/src/runtime.rs`), and `providers::ProviderRegistry::register_plugin` accepts `MediaProviderPlugin` trait objects. Sprint B specifies a `WasmMediaProvider` adapter in `crates/app/src/adapters/media_provider_plugin.rs` that binds configuration and credentials per instance and joins the single registry snapshot used by settings, pricing, semantic runs and recovery (`docs/proposals/plugin-system/02-custom-media-provider.md`, "Wasm Adapter").

## Current gap

`assemble_media_registry` takes plugins from `MediaCoordinator::plugins_snapshot`, but the only way to add one is `MediaCoordinator::install_plugin`, compiled only with the `test-support` feature (`crates/app/src/media_generation.rs`); `PlatformPorts::with_semantic_media_provider` is likewise called only from tests. There is no `WasmMediaProvider`, so an installed media plugin is never registered. The WIT `openflow:plugin@1.0.0` also lacks what real providers need: reading reference media bytes, raw-byte upload bodies, and returning results larger than the inline-artifact limit without sending credentials to asset hosts. The Media Models page has no way to add a plugin provider or fill its `rules` form and secret.

## Impact

Plugin authors can build and install a media provider, but it never appears in the Media Models page or on canvas nodes, so rewrites of old TypeScript providers (for example Google Gemini) cannot be used.

## Suggested next steps

1. Design and add the WIT 1.1 additions (reference read, raw upload body, staged large results) while keeping 1.0.0 components working.
2. Implement `WasmMediaProvider` and register enabled media contributions in the production registry, rebuilt on plugin and configuration changes, with secrets injected only through `use-bound-auth`.
3. Add the plugin-provider entry, rules-driven form and secret input to `MediaModelsPage`, with en and zh-CN strings and user-guide updates.
4. Closing condition: an offline fake Wasm media plugin is installed through the plugin flow, configured from the Media Models page, generates an async result with a large staged artifact, survives a restart through `resume`, and reports a price, in an `app` integration test.

## Related

- [app module specification](../../docs/architecture/modules/app.md)
- [app work order](../../docs/migration/tasks/app.md)
- [plugins module specification](../../docs/architecture/modules/plugins.md)
- [Sprint B: Custom Media Providers](../../docs/proposals/plugin-system/02-custom-media-provider.md)
- [providers-colab-wasm-host](providers-colab-wasm-host.md)
- [plugins-media-audio-transcode](plugins-media-audio-transcode.md)
