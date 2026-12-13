# Automation runs use a fixed protocol and context limit

Module: agent

## Background

In the old version, `execute` in `master:apps/server/src/agent/runtime/automations.ts` resolves the provider connection, protocol, context window and output limit for that run through `getAgentModelConfiguration(providerId, modelId, thinkingLevel)`; the automation record stores only `providerId`, `modelId` and an optional `thinkingLevel`.

`run_options` in `crates/agent/src/automation.rs` currently always uses `openai-completions` when the record lacks `protocol`, and hardcodes the context window and maximum output to `262144` and `32768` respectively. `AutomationInput` gained an optional `protocol`, but it is not wired to real model-limit resolution.

## Current gap

- Automations on Anthropic Messages and OpenAI Responses providers request with the wrong protocol.
- The context window and output limit do not use provider configuration or the built-in model catalog, and compaction and truncation behavior differs from the old version.
- `app` does not force the resolved protocol when saving an automation, and old records still use the default.

## Impact

Scheduled tasks using a protocol other than OpenAI Chat Completions fail or behave incorrectly; long-context models may be compacted too early, and short-context models may overflow. Old automation records do not get their protocol corrected on upgrade.

## Suggested next steps

1. [AG-1](../../docs/migration/tasks/remediation.md#ag-1) adds the `ModelResolver` port and `ModelResolveRequest`; the specification's [run assembly and tool scope](../../docs/architecture/modules/agent.md#run-assembly-and-tool-scopes) states that automations, teams, subagents and temporary sessions share it.
2. [AG-3](../../docs/migration/tasks/remediation.md#ag-3) makes `run_options` in `crates/agent/src/automation.rs` obtain the protocol, connection revision and context limit through `ModelResolver`, and removes the fixed `openai-completions`, `262144` and `32768`; when resolution fails, keep the record and report a typed status.
3. `app` writes the resolved protocol when saving an automation; old records are filled in by `app` on load.
4. Cover the three protocols, a missing provider, the context limit and the output limit with a fake `ModelResolver`.
5. Closing condition: `cargo test -p agent --locked --test integration automation::` passes and asserts that the `ModelSelection` the scripted model receives matches the protocol and limits corresponding to the record.

## Related

- [agent module specification](../../docs/architecture/modules/agent.md)
- [agent work order](../../docs/migration/tasks/agent.md)
- [remediation work order AG-1](../../docs/migration/tasks/remediation.md#ag-1)
- [remediation work order AG-3](../../docs/migration/tasks/remediation.md#ag-3)
- `master:apps/server/src/agent/runtime/automations.ts`
- `crates/agent/src/automation.rs`
