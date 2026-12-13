# Media task recovery and checkpoint save-failure semantics are inconsistent

Module: providers

## Background

The old version handed task checkpoint persistence to the host and did not resubmit on recovery (`master:apps/server/src/utils/media/generation.ts`, `tasks.ts`). The [recovery](../../docs/architecture/modules/providers.md#recovery) section of the module specification states: a task in `Prepared` without a remote ID is treated as having an unknown result; changes to identity or connection revision only forbid resubmission, without preventing recovery using saved artifacts or a remote ID; legacy records missing `adapterIdentity` can be recovered; save failures have only three timing-based treatments; when the artifact list mixes bytes, `assets` is not written; `ProviderTaskData.remote_id` may be empty.

## Current gap

`crates/providers/src/media.rs` is inconsistent with the specification, specifically:

- `resume` returns `NotSubmitted` for a checkpoint in the `Prepared` phase with no artifacts, but a submission without a remote ID may already have reached the provider; this makes the host mistake it for safe to retry and pay twice;
- `resume` returns `InvalidConfig` directly when `adapter_identity` or `connection_revision` differs, so saved artifacts and remote IDs become unusable; legacy checkpoints without `adapterIdentity` are rejected the same way;
- The three save-failure treatments are inconsistent: a failed save of a synchronous result only logs `warn` and continues, a failed save after accepting a task attempts remote cancellation, and a failed `Prepared` save takes yet another path; no progress code exposes persistence failure to the host;
- A download failure after results arrive is finalized as an ordinary failure instead of `ResultUnknown`;
- When results mix URLs and bytes, URLs are still written to `assets`, and byte entries are lost on recovery;
- `ProviderTaskData.remote_id` is a required `String`, so adapters without a remote ID (synchronous results) cannot express it;
- `TaskCheckpointSink` has no field ownership or merge rules, so `files` written by the host may be overwritten by later saves;
- There is no `legacy_task_data`, so legacy `providerData` cannot be handed to an adapter for parsing.

## Impact

If the process crashes during submission, the user may be guided to resubmit and pay twice; after changing a secret or upgrading an adapter, results already produced cannot be recovered; a failed save after accepting a task cancels a remote task the user has already paid for.

## Suggested next steps

1. [PRV-1](../../docs/migration/tasks/remediation.md#prv-1) settles the contract first: `remote_id` becomes `Option`, `legacy_task_data`, save-failure progress codes, and the merge semantics description of `TaskCheckpointSink`.
2. [PRV-2](../../docs/migration/tasks/remediation.md#prv-2) implements the recovery state machine: `Prepared` without a remote ID returns `ResultUnknown`; recovery still works when identity changes or is missing; the three save failures follow the specification table; a download failure returns `ResultUnknown`; mixed bytes are not written to `assets`.
3. Add a case for each item above in `tests/media_recovery.rs`.
4. Closing condition: `cargo test -p providers --locked --test integration media_recovery::` passes.

## Related

- [providers module specification](../../docs/architecture/modules/providers.md)
- [providers work order](../../docs/migration/tasks/providers.md)
- [remediation work order PRV-1](../../docs/migration/tasks/remediation.md#prv-1)
- [remediation work order PRV-2](../../docs/migration/tasks/remediation.md#prv-2)
- [providers-legacy-checkpoint](providers-legacy-checkpoint.md)
- [providers-signed-url-refresh](providers-signed-url-refresh.md)
