# Host tools are a static list, and built-in tools are not registered per session scope

Module: agent

## Background

The old `master:apps/server/src/agent/runtime/index.ts` registered tools by session kind: `report` only in sub-sessions, plan and goal tools only in the main session, `manageAutomation` only in the main session and not in scheduled runs, and team messaging and `subAgent` in every non-command run; host tools were recreated per workspace on each run. The module specification's [run assembly and tool scopes](../../docs/architecture/modules/agent.md#run-assembly-and-tool-scopes) writes this as a `ToolProvider` port plus a scope table.

## Current gap

- `AgentDependencies` holds a static `tools: Vec<Arc<dyn Tool>>` with no `ToolProvider`, `ToolRequest` or `ToolScope`, so different workspaces or runs cannot get different tools.
- `run_tools` in `crates/agent/src/runtime.rs` registers plan, goal, `subAgent` and `report` uniformly for all runs, without distinguishing the main session, sub-sessions and scheduled runs; sub-sessions can also call the plan and goal tools, and the main session can also see `report`.
- Plan mode's read-only restriction is checked only in `execute_one_tool`, and tools that wrap other capabilities (`subAgent`) cannot see the plan state in `ToolContext`.
- Explicit compaction, goal start and automation commands are not uniformly rejected in sub-sessions.

## Impact

Without scope-based registration, a subagent may make its own plan, change goals or receive a reporting entry point that does not belong to it; the host cannot limit tools per workspace, and `app` can only decide the global tool table once at startup.

## Suggested next steps

1. [AG-1](../../docs/migration/tasks/remediation.md#ag-1) adds `ToolProvider`, `ToolRequest`, `ToolScope` and `ToolContext::plan_active` to the contract, replacing `AgentDependencies::tools` with `tool_provider`.
2. [AG-7](../../docs/migration/tasks/remediation.md#ag-7) implements scope-based registration and sub-session command rejection, and enforces the plan-mode restriction uniformly at the dispatch entry point, with sub-runs inheriting it.
3. `app` implements `ToolProvider`, combining the `connectors` tool catalog with its own tools.
4. Closing condition: `cargo test -p agent --locked --test integration lifecycle::tool_scope` passes, asserting that the built-in tool sets of the four scopes match the specification table.

## Related

- [agent module specification](../../docs/architecture/modules/agent.md)
- [agent work order](../../docs/migration/tasks/agent.md)
- [remediation work order AG-1](../../docs/migration/tasks/remediation.md#ag-1)
- [remediation work order AG-7](../../docs/migration/tasks/remediation.md#ag-7)
