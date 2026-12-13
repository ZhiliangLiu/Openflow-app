# The session list reads complete JSONL files one by one

Module: agent

## Background

`SessionStore::list` returns only a list of `SessionFile`; `AgentRuntime::list_sessions` calls `SessionStore::load` for each file and builds a `SessionSummary` after parsing the complete JSONL. The old `listAgentSessions` in `master:apps/server/src/agent/runtime/sessions.ts` also reads and parses each complete file one by one, and for unnamed sessions loads the complete session again to derive the name. The old version therefore had no header-only fast path, and this gap is an improvement goal for the new implementation rather than a regression.

The module specification requires the list to hide subagents, list sessions written by `master` or in unsupported formats as `readonly` summaries, and cache summaries by (file, revision), see [session files](../../docs/architecture/modules/agent.md#session-files); today `SessionStore::list` returns only file names, without revision, modification time or size, and without a cache.

## Current gap

- Every time the history panel opens, it reads the complete bytes of every session; the more files and the longer the history, the higher the cost.
- The display name, message count and modification time of a `SessionSummary` can only be obtained by full parsing.
- There is no index or header-only read path, and no performance record for a 100,000-entry directory or a large session.

## Impact

The history panel in a large workspace shows noticeable latency and memory spikes; opening a single session afterward reads the same file again. A list failure is amplified into a failure of the whole panel.

## Suggested next steps

1. [AG-1](../../docs/migration/tasks/remediation.md#ag-1) makes `SessionStore::list` return `SessionListing` (file, revision, modification time, size); [AG-4](../../docs/migration/tasks/remediation.md#ag-4) makes `list_sessions` cache parsed summaries by (file, revision), call `load` only for files that are not cached or whose revision changed, and reuse the revision already read when opening a session.
2. Keep `SessionFile` validation and subagent filtering; for corrupted files see [agent-corrupted-session-projection](agent-corrupted-session-projection.md).
3. In a temporary directory with a large history, corrupted files and child sessions, measure list time and memory on the first call and on a cache hit, and record a comparison with an old-version sample of the same scale; the old version also does full-file parsing, so the target is to be no worse than it; `readonly` summaries also use the cache.
4. Closing condition: `cargo test -p agent --locked --test integration session_files::` passes, asserting that the second list does not call `load` and that only the changed file is re-read after a revision change.

## Related

- [agent module specification](../../docs/architecture/modules/agent.md)
- [agent work order](../../docs/migration/tasks/agent.md)
- [remediation work order AG-1](../../docs/migration/tasks/remediation.md#ag-1)
- [remediation work order AG-4](../../docs/migration/tasks/remediation.md#ag-4)
- `crates/agent/src/runtime.rs`
- `crates/agent/src/contracts.rs`
