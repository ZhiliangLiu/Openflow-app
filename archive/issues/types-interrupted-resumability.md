# TaskEvent::Interrupted has no resumability flag or reason

Module: types

## Background

The old version's media task `snapshot` and `status` returned both `resumable` and a `result` with a reason for `interrupted`: when the task record does not exist, `resumable: false` (404); when recovery credentials are missing, 409 with an explanation that the provider task status must be confirmed first (`status`, `resumable` in `master:apps/server/src/utils/media/tasks.ts`). The module specification requires `Interrupted { task_id, resumable, error }`; see [task protocol](../../docs/architecture/modules/types.md#task-protocol).

## Current gap

`TaskEvent::Interrupted` in `crates/types/src/task.rs` has only `task_id`. `task_id()`, `is_terminal()`, `map_output` and their unit tests are written for a single field. No crate constructs or destructures this variant yet.

## Impact

The `app` task center cannot distinguish a resumable interruption from one that needs user confirmation, and can only try to resume every interruption or require the user to handle all of them; the reason for the interruption cannot be shown.

## Suggested next steps

1. TYP-1: add `resumable: bool` and `error: Option<AppError>` to the variant, update the three methods and tests, and add `interrupted_carries_resumability_and_reason`.
2. Producers (providers, local-models, media, previz) and the `app` task center switch to the new fields in their respective fix tasks.
3. Closing condition: `cargo test -p types --locked` passes, and `cargo build --workspace --locked` has no errors caused by this variant.

## Related

- [types module specification](../../docs/architecture/modules/types.md#task-protocol)
- [types work order](../../docs/migration/tasks/types.md)
- Fix task: [TYP-1](../../docs/migration/tasks/remediation.md#typ-1)
- [Task protocol implementation](../../crates/types/src/task.rs)
