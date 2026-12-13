# Team peer messaging and supplemental input are not yet wired up

Module: agent

## Background

The old version implements team member listing, peer messages, `agentMessage` persistence and `hasPendingAgentQuestion` in `master:apps/server/src/agent/runtime/agentTeam.ts`, `master:apps/server/src/agent/tools/agentTeam.ts` and `master:apps/server/src/agent/runtime/sessions.ts`. When a child agent waits for a user answer, the parent session pauses further dispatch through `inputRequired`.

Today `crates/agent` already provides the `TeamCatalog` port, the `subAgent` tool, the `report` tool, `openflowSubAgent`/`openflowSubAgentInfo` and child event forwarding; `runtime.rs` has not registered multi-agent v2's `list_agents`, `send_message` and `followup_task`, and does not write `AgentMessage` and `openflowPeerMessage` or set `inputRequired`.

## Current gap

- `AgentRuntime::run_tools` registers only `exit_plan_mode`, `getGoal`, `updateGoal`, `subAgent` and `report`; it has no team communication tools.
- `AgentEvent::PeerMessage` is never produced; peer message records are only read, with no write path.
- `TeamCatalog::load` is never called, so team knowledge and member tools/resources do not enter child runs.
- A child agent's question only forwards an event; the parent session does not change its state to `inputRequired` or pause subsequent tool dispatch.

## Impact

Team sessions cannot let members communicate directly, so the user must relay messages one by one; while a child agent waits for supplemental input, the parent agent may continue executing subsequent operations. Team workflows that depend on peer messages are unavailable, and the `inputRequired` state does not appear in snapshots or the task center.

## Suggested next steps

1. In AGX-10 of the [agent work order](../../docs/migration/tasks/agent.md), register the copied `list_agents`, `send_message` and `followup_task`, appearing in the main session, child sessions and scheduled runs per the specification's [scope table](../../docs/architecture/modules/agent.md#run-assembly-and-tool-scopes), and keep parent-child session identity checks.
2. Write one `AgentMessage` `item` and an `openflowPeerMessage` (`entryId`, `fromFile`, `fromName`, `toFile`, `toName`, `startsTurn`) in the target session, see [teams and subagents](../../docs/architecture/modules/agent.md#teams-and-subagents).
3. When a child session has a pending question, the parent run reports that child agent as `inputRequired` and pauses the rest of the batch; reuse the semantics of the old `hasPendingAgentQuestion`.
4. For reading team definitions and member materials, see [agent-team-definition](agent-team-definition.md).
5. Use a fake team directory, a fake question port and a scripted model to cover member listing, peer message round trips, `inputRequired` recovery and rejection of forged parent-child relationships.
6. Closing condition: `cargo test -p agent --locked --test integration team::` passes.

## Related

- [agent module specification](../../docs/architecture/modules/agent.md)
- [agent work order](../../docs/migration/tasks/agent.md)
- `master:apps/server/src/agent/runtime/agentTeam.ts`
- `master:apps/server/src/agent/tools/agentTeam.ts`
- `crates/agent/src/runtime.rs`
