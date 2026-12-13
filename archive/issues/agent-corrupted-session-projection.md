# A corrupted session returns only a read-only summary, with no partial history of confirmable entries

Module: agent

## Background

The old `master:apps/server/src/agent/runtime/sessions.ts` used strict JSONL validation when deleting and branching and rejected corrupted lines; `SessionManager`'s tolerant read skips broken lines. The module specification requires "show only confirmable entries when displaying a corrupted file", and at the same time tolerating parsing must not be taken as proof that the file can be rewritten.

The current `crates/agent/src/session.rs` `SessionDocument::parse` returns `agent.session_invalid` directly on invalid JSON, duplicate IDs, a missing parent or a non-string timestamp. `crates/agent/src/runtime.rs` `list_sessions` generates a read-only summary only when `SessionStore::load` itself fails; when `load` succeeds but the content cannot be parsed, the `?` on `SessionDocument::parse` makes the whole list return an error, so one corrupted file breaks the history panel for the entire workspace.

## Current gap

- One file with corrupted content makes `list_sessions` fail as a whole instead of showing only that file as read-only.
- When parsing fails, no read-only partial history is built, so the user cannot view the conversation from before the corruption; `open_session` fails, and the UI has no `SessionSnapshot` to project.
- On a read failure, the read-only summary takes the session ID from the file name; when the file name is not a valid ID, the whole list fails in the same way.
- Rewrite protection already exists: nothing is written back when parsing fails; but the "confirmable entry" model is missing.

## Impact

When one line of a session file is corrupted, the user cannot view the existing conversation from within the app; they can only copy it from disk or repair it by hand. The corrupted file is not lost, but usability degrades.

## Suggested next steps

1. In [AG-4](../../docs/migration/tasks/remediation.md#ag-4), add read-only partial parsing to `SessionDocument`: collect the structurally confirmable prefix entries line by line, stop at the first line that cannot be confirmed, and keep the original bytes and error position.
2. `list_sessions` no longer fails for a single bad file and returns a read-only entry with the confirmable header information; [AG-7](../../docs/migration/tasks/remediation.md#ag-7) makes `open_session` return a handle for read-only documents, projects only confirmed entries into the snapshot, returns `agent.session_invalid` for all write commands, and leaves the original file bytes unchanged.
3. Cover with truncated-line, bad-JSON, duplicate-ID, future-version and duplicate-parent fixtures, together with a directory containing one bad file and several good files.
4. Closing condition: `cargo test -p agent --locked --test integration session_files::` passes, asserting that the list still returns all good files, the bad file is a read-only entry, and the original file bytes are unchanged.

## Related

- [agent module specification](../../docs/architecture/modules/agent.md)
- [agent work order](../../docs/migration/tasks/agent.md)
- [remediation work order AG-4](../../docs/migration/tasks/remediation.md#ag-4)
- [remediation work order AG-7](../../docs/migration/tasks/remediation.md#ag-7)
- `master:apps/server/src/agent/runtime/sessions.ts`
- `crates/agent/src/session.rs`
