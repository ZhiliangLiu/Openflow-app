# Mentions have no validation or snapshot, and video attachments have no request projection

Module: agent

## Background

The old version, `master:apps/server/src/agent/runtime/mentions.ts`, validates mention structure, type and value, the `{{mention:<id>}}` markers in the body, and copies media and asset mentions into the workspace `assets/chat/` before writing a snapshot; video attachments and video mentions are loaded as video input at request time (`master:apps/server/src/agent/runtime/index.ts`). The [mentions, attachments and skill commands](../../docs/architecture/modules/agent.md#mentions-attachments-and-skill-commands) section of the module specification defines the native version.

## Current gap

`apply_mentions` in `crates/agent` only replaces markers with `@label`; it does not validate (UUID, source, match between `dataType` and value, depth and length limits, count limits, one-to-one match between markers and list), does not snapshot-copy with failure cleanup, and `AttachmentStore` has no `snapshot_media`; `providers::MessageBlock` has no video block, and `build_context` does not project video attachments or video mentions as video input.

## Impact

Invalid or forged mentions enter the model context; files referenced by media mentions stop resolving in historical sessions after they are changed or deleted; video attachments keep only a path, so the model cannot see the frames.

## Suggested next steps

1. [AG-1](../../docs/migration/tasks/remediation.md#ag-1) adds `AttachmentStore::snapshot_media`, `MentionMedia` and `agent.mention_invalid`; the video and document blocks in `providers` are provided by [PRV-1](../../docs/migration/tasks/remediation.md#prv-1).
2. [AG-6](../../docs/migration/tasks/remediation.md#ag-6) implements validation and snapshotting in `mentions.rs` and video projection in `context.rs`; `app` implements `snapshot_media` (non-empty and no larger than 100 MB, verify after copying, clean up this copy on failure).
3. Closing condition: `cargo test -p agent --locked --test integration context::mention` passes, covering every validation rule listed in the specification, snapshot copying and cleanup, video blocks, and the explanatory text when video is unsupported.

## Related

- [agent module specification](../../docs/architecture/modules/agent.md)
- [agent work order](../../docs/migration/tasks/agent.md)
- [remediation work order AG-1](../../docs/migration/tasks/remediation.md#ag-1)
- [remediation work order AG-6](../../docs/migration/tasks/remediation.md#ag-6)
- [remediation work order PRV-1](../../docs/migration/tasks/remediation.md#prv-1)
- [providers module specification](../../docs/architecture/modules/providers.md)
