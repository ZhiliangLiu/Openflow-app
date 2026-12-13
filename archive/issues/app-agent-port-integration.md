# app has not yet assembled the agent's host ports and model stream

Module: app

## Background

The old `master:apps/server/src/agent/bridge/canvas.ts` and `bridge/question.ts` were assembled by the HTTP host to provide canvas and question capabilities; `agent`'s `AgentDependencies` needs `SessionStore`, `AttachmentStore`, `ModelStream`, `QuestionSink`, `SkillCatalog`, `TeamCatalog`, `RunAdmission`, `AutomationStore` and `Clock`, and the revised agent contract also has `ModelResolver`, a per-run `ToolProvider`, remote team ports and `close_session`. The module specification requires `app` to implement these and expose them through `AppHandle::{open_agent_session, subscribe_agent_session, send_agent_message, apply_agent_command}`. Today `crates/app` only has the headless project/canvas save chain, with no adapter files.

## Current gap

- There are no `AppHandle` agent methods, and no task registration, canvas tools or question/approval binding.
- There are no real `workspace` adapters for the session/attachment/skill/team/automation ports, and no plain-text attachment reading.
- There is no adapter from `providers::TextClient` to `ModelStream`, no `ModelResolver`, and no propagation of connection revisions.
- There is no headless chain "open session → modify the canvas through tools → undo/save → reopen" run against a copy of an old project and a local fake provider.

## Impact

`agent` can only run against test fake ports, and the desktop app cannot yet create or continue a real session; automation also cannot be started by the host.

## Suggested next steps

1. Prerequisites: (1) `agent`'s `ToolProvider`, `ModelResolver`, remote team ports and `close_session` are delivered (see the [agent specification](../../docs/architecture/modules/agent.md)); (2) `app`'s runtime bridge and `CanvasSlot` are complete ([remediation `APP-2`](../../docs/migration/tasks/remediation.md#app-2)); (3) the scaffolding [`APP-1`](../../docs/migration/tasks/remediation.md#app-1) has declared `adapters/<port>.rs`; (4) task center I1 is complete.
2. Per the [app work order I2](../../docs/migration/tasks/app.md#i2-assemble-agent-sessions-and-tools), fill in the adapter files and write `tests/agent_integration.rs`.
3. Closing condition: `cargo test -p app --locked --test integration agent_integration::` passes, covering pre-start binding, cancellation, pending questions, canvas tools, save and reopen, subscription recovery and disk revision conflicts, and records the protocol coverage of the real `providers` text adapter.

## Related

- [agent module specification](../../docs/architecture/modules/agent.md)
- [app module specification](../../docs/architecture/modules/app.md)
- [app work order](../../docs/migration/tasks/app.md)
- [remediation APP-1](../../docs/migration/tasks/remediation.md#app-1)
- [remediation APP-2](../../docs/migration/tasks/remediation.md#app-2)
- `crates/app/src/app.rs`
