# Team definitions, subAgent parameters and tool intermediate progress differ from the old version

Module: agent

## Background

The old `team.json` contains entry members, each member's `delegates`, `tools`, `skills` and `knowledge`, plus team-private tools and the three member tools `teamResources`, `delegate` and `requestInput` (`master:apps/server/src/agent/teams/index.ts`); the `subAgent` tool takes `tasks[]`, each item with `name`, `task`, optional `team`, `taskId` and `contextId`, and remote A2A teams are called by `teams/remote.ts`; during tool execution intermediate results are emitted through `onUpdate`, and `details` and accumulated `usage` are returned. The [teams and subagents](../../docs/architecture/modules/agent.md#teams-and-subagents) section of the module specification changes subagents to the copied multi-agent v2 tools, with `spawn_agent` carrying `team`, `taskId` and `contextId`, and team members mapped to Agent roles.

## Current gap

- `TeamMember` has only `file`, `name`, `task`, the three model fields and `knowledge`; `TeamDefinition` has no entry point, delegation relationships, member tools and skills, team-private tools or resource scope; `TeamCatalog` has no `list` or resource writing.
- `SubAgentTool` in `crates/agent/src/runtime.rs` takes a single `{name, task}` (with `task` capped at 8000) and has no `team`, `taskId` or `contextId`; it is not multi-agent v2's `spawn_agent`.
- There are no `delegate`, `teamResources` or `requestInput` member tools, and no remote team port.
- `ToolOutput` has only `content` and `failed`, without `details` or `usage`, and `ToolContext` has no `progress`, so child agent progress cannot be emitted as intermediate results and usage cannot be aggregated.

## Impact

A team can only be used as a one-off single-task subagent; member division of labor, private materials and remote teams in old team files are unavailable, and parallel delegation, progress display and usage accounting are missing.

## Suggested next steps

1. [AG-1](../../docs/migration/tasks/remediation.md#ag-1) extends `TeamDefinition`, `TeamSummary`, `TeamCatalog::{list, write_resource}`, `RemoteTeamPort`, `ToolUpdate`, `ToolOutput::{details, usage}` and `ToolContext::progress`.
2. Implement AGX-10 in the [agent work order](../../docs/migration/tasks/agent.md): the `team` parameter of `spawn_agent`, mapping team members to Agent roles, member tools, local team runs, remote team continuation and progress/usage aggregation.
3. `app` adapts `TeamCatalog` (reading and writing team files) and `RemoteTeamPort` (A2A through `connectors`).
4. Closing condition: `cargo test -p agent --locked --test integration team::` passes, using the `storyboardTeam` `team.json` fixture to cover entry delegation, rejection of access to materials outside the authorized scope, remote team `inputRequired` continuation and usage aggregation.

## Related

- [agent module specification](../../docs/architecture/modules/agent.md)
- [agent work order](../../docs/migration/tasks/agent.md)
- [remediation work order AG-1](../../docs/migration/tasks/remediation.md#ag-1)
- [agent-team-peer-messaging](agent-team-peer-messaging.md)
- [connectors module specification](../../docs/architecture/modules/connectors.md)
