# Complete old checkpoints and old task recovery

Module: providers

## Background

The old version's `MediaGenerationCheckpoint` uses camelCase `providerData`, `assets`, `assetCount` and `files` (`master:apps/server/src/utils/media/generation.ts`); the new structure adds `version`, phase, adapter identity, connection revision and expiry. The module specification states: old records without `adapterIdentity` are read with an empty value and skip the identity comparison, `remote_id` may be absent, adapters can parse old `providerData` through `legacy_task_data`, and old `media<sha>.bin` files are restored by `app` before recovery.

## Current gap

Current code can read the old assets' camelCase fields and old file records without `bytes`, and fills in old asset indexes in array order; but it lacks a recovery path for records without `adapterIdentity` (they are currently rejected at the identity comparison), has no `legacy_task_data`, and does not verify the recovery chain of "native task record + old checkpoint" with complete old files. The `app` side's workspace lease, task record merging and artifact attachment have not been accepted together either.

## Impact

In-flight media tasks in old projects may not recover correctly, especially tasks that depend on the old provider's `providerData` (such as Colab's `jobId + kind`) and on partially written files.

## Suggested next steps

1. First complete the recovery semantics of [PRV-2](../../docs/migration/tasks/remediation.md#prv-2) (recover even when identity is missing or changed, and `legacy_task_data`).
2. Per [PRV-6](../../docs/migration/tasks/remediation.md#prv-6), put redacted old `MediaGenerationCheckpoint` and task records in `crates/providers/tests/fixtures/legacy/`, covering complete artifacts, partial artifacts, expired URLs, changed identity and missing remote identifiers.
3. The `app` integration test uses the same fixtures to verify the lease, task record merging and artifact attachment.
4. Closing condition: `cargo test -p providers --locked --test integration legacy_checkpoint::` passes, and the `app` integration test passes on the same fixtures.

## Related

- [providers module specification](../../docs/architecture/modules/providers.md)
- [providers work order](../../docs/migration/tasks/providers.md)
- [remediation work order PRV-2](../../docs/migration/tasks/remediation.md#prv-2)
- [remediation work order PRV-6](../../docs/migration/tasks/remediation.md#prv-6)
- [providers-recovery-semantics](providers-recovery-semantics.md)
