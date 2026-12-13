# `apply_patch` supports only a core subset of Codex patch syntax

Module: agent

## Background

Codex's `apply-patch/src/parser.rs` accepts `*** Begin Patch`, `*** Add File:`, `*** Update File:`, `*** Delete File:`, `*** Move to:`, `@@` context and `*** End of File`, and allows some leading and trailing whitespace and fuzzy context matching. The patch tool in `master:apps/server/src/agent/tools/` also relies on the full syntax. Today `crates/agent/src/patch.rs` is rewritten against the core subset: it supports adding, modifying, deleting, moving and `@@` hunks, but not `*** End of File`, `*** Environment ID:`, line-numbered `@@ -a,b +c,d @@` headers or fuzzy context matching.

## Current gap

- A patch with `*** End of File` returns `agent.invalid_command` during parsing.
- A patch with an environment ID cannot be parsed.
- When the context does not match exactly it fails immediately, without Codex's sequential search and tolerance.
- Adding a file does not create parent directories automatically.

## Impact

A model generating the full syntax per the Codex documentation may be rejected; edits at the end of large files and patches with drifted context must be rewritten. On failure the original file is unchanged and no half-applied patch is produced, but the user sees a tool error.

## Suggested next steps

1. In `crates/agent/src/patch.rs`, add parsing for `*** End of File`, environment IDs and line-numbered hunk headers.
2. Add forward searching equivalent to `apply-patch/src/seek_sequence.rs` for context matching, preserving in-order application semantics.
3. Add corresponding cases in `crates/agent/tests/patch.rs`, and use real file fixtures to verify that the original file is unchanged on failure.
4. Closing condition: `cargo test -p agent --locked --test integration patch::` covers the syntax above and passes.

## Related

- [agent module specification](../../docs/architecture/modules/agent.md)
- [agent work order](../../docs/migration/tasks/agent.md)
- `crates/agent/src/patch.rs`
- `crates/agent/tests/patch.rs`
