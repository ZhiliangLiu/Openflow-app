# Media provider plugins have no host audio conversion

Module: plugins

## Background

Old Toonflow TypeScript providers could call a host audio tool (`context.tool.audio.convert`) to turn a provider's native output into the requested format, for example Gemini TTS WAV into MP3 (old repository `toonflow-colab`, `providers/google.ts`). The `media-provider-plugin` world in `crates/plugins/wit/plugin.wit` imports only `host-core` and `host-http`. Adding a transcode interface was deferred: plugins return the provider's native format, so such providers offer WAV only for now.

## Current gap

There is no host interface for media format conversion available to `media-provider-plugin` components, and no policy for which formats, sample rates and size limits the host would accept.

## Impact

Plugin providers whose upstream returns only one audio format cannot offer other output formats; users who need MP3 must convert the file outside Openflow.

## Suggested next steps

1. Decide whether conversion belongs in the plugin host (an additive `host-media` convert function backed by the app's FFmpeg setup) or in the media pipeline after download, independent of providers.
2. If in the host: add the function under a new WIT minor version, bound input size and formats, report `plugins.capability_unavailable` when FFmpeg is not configured, and document it in `docs/plugins/authoring.md`.
3. Closing condition: a fake plugin test converts a WAV fixture to MP3 through the host, and the missing-FFmpeg case returns the documented error.

## Related

- [plugins module specification](../../docs/architecture/modules/plugins.md)
- [Sprint B: Custom Media Providers](../../docs/proposals/plugin-system/02-custom-media-provider.md)
- [providers-colab-wasm-host](providers-colab-wasm-host.md)
