# Undo and redo are not atomic, and the content revision is not public

Module: canvas

## Background

The [canvas module specification](../../docs/architecture/modules/canvas.md#commands-and-undo) requires `undo` and `redo` to pre-check all operations in the top history record first, and to apply only if the pre-check passes; on failure they return `HistoryConflict` and keep the document, both stacks and the revision unchanged. `CanvasSession::content_revision()` is public, for `app`'s view cache and the `expected_content_revision` of copy commands. `undo` and `redo` in `crates/canvas/src/session.rs` return `Option<CanvasChange>`, and `content_revision` is `pub(crate)`.

## Current gap

- `undo` and `redo` do not pre-check; when a record and the document are inconsistent, they may apply partially and then fail, or silently skip.
- There is no `HistoryConflict` error code and no `Result` return type.
- `content_revision` is not visible to `app`.
- The `undo` and `redo` call sites in `crates/app/src/save.rs` (`session.undo()` etc.) rely on the old signature.

## Impact

When history and the document are out of sync (for example, leftover records after an external reload), undo may corrupt the canvas; `app` cannot cache views by content revision.

## Suggested next steps

1. Implement the pre-check and the new signatures, register the `HistoryConflict` message key, and update the call sites in `crates/app/src/save.rs`; implementation per [CV-1](../../docs/migration/tasks/remediation.md#cv-1).
2. Add tests that construct inconsistent records and assert that `HistoryConflict` is returned and the document, stacks and revision are unchanged.
3. Closing condition: `cargo test -p canvas --locked` and `cargo test -p app --locked` pass.

## Related

- [canvas module specification](../../docs/architecture/modules/canvas.md#commands-and-undo)
- [canvas work order](../../docs/migration/tasks/canvas.md)
- [remediation work order CV-1](../../docs/migration/tasks/remediation.md#cv-1)
- [session.rs](../../crates/canvas/src/session.rs)
- [app save chain](../../crates/app/src/project_transaction.rs)
