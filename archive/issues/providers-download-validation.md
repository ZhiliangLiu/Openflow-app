# Media artifact downloads do not enforce the deadline, redirect or content validation rules

Module: providers

## Background

The old version validated the 100 MB limit when downloading artifacts, detected MIME by magic number, accepted only whitelisted extensions and distinguished expired addresses (`downloadAsset` and `assetBytes` in `master:apps/server/src/utils/media/generation.ts`). The [download](../../docs/architecture/modules/providers.md#download) section of the module specification writes these rules into the contract together with `MediaTimeouts.download`, redirects and progress codes.

## Current gap

In `crates/providers/src/media.rs`:

- The shared HTTP client is created with `redirect::Policy::none()`, so signed CDN addresses reached through redirects cannot be downloaded;
- `MediaTimeouts.download` is never read, and downloads only have a fixed request timeout;
- There is no magic-number MIME detection and no extension whitelist check; the type declared by the provider is trusted directly;
- There are no `providers.submitting` and `providers.downloading` progress codes, so the host cannot see the submission and download phases;
- Redirect targets are not checked for protocol, user information or private networks.

## Impact

Providers using redirecting CDNs cannot download results; hanging downloads are not bounded by the download deadline; files with a wrong or disguised type returned by a provider are saved as valid artifacts; the interface cannot show submission and download progress.

## Suggested next steps

1. In [PRV-2](../../docs/migration/tasks/remediation.md#prv-2), implement the download rules: at most 5 redirects with per-hop validation, no credentials across hosts, the `download` deadline, magic-number detection and whitelist, and progress codes.
2. Use `wiremock` to cover successful and rejected redirects, deadline timeout, disguised MIME, over 100 MiB, and progress code order.
3. Closing condition: `cargo test -p providers --locked --test integration media_download::` passes.

## Related

- [providers module specification](../../docs/architecture/modules/providers.md)
- [providers work order](../../docs/migration/tasks/providers.md)
- [remediation work order PRV-2](../../docs/migration/tasks/remediation.md#prv-2)
- [providers-signed-url-refresh](providers-signed-url-refresh.md)
