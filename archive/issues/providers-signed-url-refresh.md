# Refreshing signed artifact URLs after they expire

Module: providers

## Background

Image URLs returned by Seedream 5.5 synchronous generation are valid for about 24 hours, and video URLs in Seedance 2.5 query results are likewise only valid for 24 hours, while task IDs last 7 days. Checkpoints save the signed URL and expiry time, and recovery prefers the saved artifact address. The [download](../../docs/architecture/modules/providers.md#download) section of the module specification requires: 401, 403, 404 and 410 are treated as an expired address; when the checkpoint has `provider_data`, refresh once through the recovery port; a synchronous result without a remote ID returns `ResultUnknown`. The old version also refreshed only once (`master:apps/server/src/utils/media/generation.ts`).

## Current gap

The download in `crates/providers/src/media.rs` reports an error directly on failure, does not recognize expired statuses, and does not re-query and refresh the address using the remote task ID in the checkpoint; `MediaTimeouts.download` is also unused.

## Impact

After an app restart or a network interruption longer than the URL lifetime, recovery fails even when the Seedance remote task is still queryable. Seedream synchronous tasks have no remote task ID and can only be regenerated after expiry; if a download expires partway, files already downloaded are still usable.

## Suggested next steps

1. In [PRV-2](../../docs/migration/tasks/remediation.md#prv-2), implement download error classification and a single refresh: replace addresses by their original index, abort if the count changes, and keep published files and verified indexes.
2. Use `wiremock` to cover: a successful refresh after expiry, a count change after refresh, `ResultUnknown` without a remote ID, and only one refresh per task.
3. Closing condition: `cargo test -p providers --locked --test integration media_download::` passes.

## Related

- [providers module specification](../../docs/architecture/modules/providers.md)
- [providers work order](../../docs/migration/tasks/providers.md)
- [remediation work order PRV-2](../../docs/migration/tasks/remediation.md#prv-2)
- [providers-download-validation](providers-download-validation.md)
