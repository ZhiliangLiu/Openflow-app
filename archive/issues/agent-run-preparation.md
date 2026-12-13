# Run preparation lacks session naming, thinking-level semantics, skill commands and resource priority

Module: agent

## Background

The old version's run preparation did several things (`master:apps/server/src/agent/runtime/index.ts`, `model.ts`, `resources.ts`): persist a session name when the first message meets the conditions; validate the thinking level and handle `off`/unspecified; return "no context to compact" for a branch with no messages; expand `/skill:<name>` into skill blocks; read only `AGENTS.md` in the workspace root; use the `agentSystemPrompt` setting as the default system prompt. The specification's [session naming and thinking levels](../../docs/architecture/modules/agent.md#session-naming-and-thinking-tiers) and [mentions, attachments and skill commands](../../docs/architecture/modules/agent.md#mentions-attachments-and-skill-commands) state the native rules.

## Current gap

- `crates/agent` writes `session_info` only in the rename command; the first message does not persist a name, and `SessionSummary` derives the name on the fly through `summary_name`.
- There is no thinking-level validation: `off` is not normalized, a level the model does not support does not return `agent.unsupported_reasoning_effort`, and an unspecified level does not write `openflowReasoning: null`.
- Explicit compaction on a branch with no messages does not return `agent.nothing_to_compact`; `/skill:` commands are not expanded, and `SkillEntry` has no `display_name`.
- The priority of `HostEnvironment` and `PromptResources` is not written into the contract; the rules for reading `AGENTS.md` in the workspace root (read only the root, treat missing as empty, error on read failure) are not agreed in the `SkillCatalog` contract.

## Impact

A session whose first message carries an attachment or skill has no stable name in the history panel; an unsupported thinking level is rejected by the provider instead of producing a clear message before sending; skill commands are treated as ordinary text.

## Suggested next steps

1. [AG-1](../../docs/migration/tasks/remediation.md#ag-1) adds error codes, `SkillEntry::display_name` and the priority contract; [AG-7](../../docs/migration/tasks/remediation.md#ag-7) implements automatic naming, thinking-level validation and the empty-branch compaction error; [AG-6](../../docs/migration/tasks/remediation.md#ag-6) implements `/skill:` expansion and resource priority.
2. `SkillCatalog` in `app` reads `AGENTS.md` in the workspace root per the specification, and places the `agentSystemPrompt` setting in `HostEnvironment`.
3. Closing condition: `cargo test -p agent --locked --test integration lifecycle::naming` and `cargo test -p agent --locked --test integration context::skill` pass, covering the four automatic-naming triggers, 60-character truncation, `off` normalization, unsupported levels, empty-branch compaction and skill expansion.

## Related

- [agent module specification](../../docs/architecture/modules/agent.md)
- [agent work order](../../docs/migration/tasks/agent.md)
- [remediation work order AG-1](../../docs/migration/tasks/remediation.md#ag-1)
- [remediation work order AG-6](../../docs/migration/tasks/remediation.md#ag-6)
- [remediation work order AG-7](../../docs/migration/tasks/remediation.md#ag-7)
