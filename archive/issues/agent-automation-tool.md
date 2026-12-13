# The missing `manageAutomation` tool leaves the model unable to manage automations

Module: agent

## Background

The old `master:apps/server/src/agent/tools/automation.ts` `manageAutomation` let the model list, create, edit, pause, resume, run immediately, cancel and delete the project's timers and automation tasks from the main session (actions `list`, `create`, `edit`, `pause`, `resume`, `run`, `cancel`, `delete`; `destination` is `current` or `new`; `after` schedules by seconds; changes must carry `id` and `revision`; changes are rejected in plan mode). The tool is not registered in scheduled runs or sub-sessions.

## Current gap

`crates/agent` has no `manageAutomation`: `AgentRuntime::update_automation` is only for host UI calls, and the model cannot schedule tasks through a tool; there is also no parsing for `after` relative-seconds scheduling, no binding of `destination` to the current session file, and no plan-mode rejection.

## Impact

Requirements such as "remind me in ten minutes" spoken by the user in a conversation are unavailable in the new app, and the user can only create them manually in the automation panel.

## Suggested next steps

1. In [AG-3](../../docs/migration/tasks/remediation.md#ag-3), add `crates/agent/src/automation_tool.rs`, and implement the tool's parameter schema, action semantics, `ToolContext::plan_active` rejection and output (`timeZone`, local time, task list), submitting through `AgentRuntime::update_automation`.
2. Per the specification's scope table, register it only in the `Main` scope (wired in by [AG-7](../../docs/migration/tasks/remediation.md#ag-7)).
3. Closing condition: `cargo test -p agent --locked --test integration automation::manage_automation` passes, covering every action, revision conflicts, `after` scheduling, `destination` and plan-mode rejection.

## Related

- [agent module specification](../../docs/architecture/modules/agent.md)
- [agent work order](../../docs/migration/tasks/agent.md)
- [remediation work order AG-3](../../docs/migration/tasks/remediation.md#ag-3)
- [remediation work order AG-7](../../docs/migration/tasks/remediation.md#ag-7)
