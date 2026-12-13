# Text requests lack DeepSeek file upload and caching

Module: providers

## Background

In the old version, for DeepSeek's three protocol endpoints, images were first uploaded as files and then referenced by file ID, cached for 7 days, and replaced and retried once when a file became invalid (`master:apps/server/src/utils/ai/files.ts`). There is no Anthropic Files adapter. The module specification's master reference and contract description list the scope, limits (64 MiB, 200 MiB, 600 images) and retry rules, and the cache is implemented by `app` through `FileCache`.

## Current gap

`crates/providers/src/text.rs` only inlines images into the request body; it has no DeepSeek upload, cache, `FileCache` port, invalid-ID retry, or DeepSeek explanatory text for video input; `ProviderConfig` does not recognize DeepSeek endpoints by origin.

## Impact

Conversations using DeepSeek with many or large images hit the request body budget and fail, where the old version could send them normally.

## Suggested next steps

1. [PRV-1](../../docs/migration/tasks/remediation.md#prv-1) defines `FileCache`, `FileCacheKey`, `CachedFile` and `TextClient::with_file_cache`.
2. [PRV-3](../../docs/migration/tasks/remediation.md#prv-3) implements origin recognition, upload (`Connection: close`, 7-day expiry, expiry time validation), reference replacement, one invalid-ID retry and limits; `app` provides the on-disk cache.
3. Use `wiremock` to cover uploads for the three protocols, cache hits, expiry, invalid-ID retry and exceeding limits.
4. Closing condition: `cargo test -p providers --locked --test integration text_files::` passes.

## Related

- [providers module specification](../../docs/architecture/modules/providers.md)
- [providers work order](../../docs/migration/tasks/providers.md)
- [remediation work order PRV-1](../../docs/migration/tasks/remediation.md#prv-1)
- [remediation work order PRV-3](../../docs/migration/tasks/remediation.md#prv-3)
- [remediation APP-11](../../docs/migration/tasks/remediation.md#app-11)
