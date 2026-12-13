# App connector settings and authorization are wired; runtime operations and agent tools still need assembly

Module: app

## Background

The `connectors` crate already implements MCP, MCPB, A2A, browser and web capabilities. `app` now provides `connector_settings()`, typed `ConnectorSettingsCommand`/`McpServerInput`, revision-conflict checks and persistent grant approvals; MCP testing, MCPB installation, A2A remote team runs, browser views and agent `ToolProvider` registration are still not assembled, and the UI shows these operations as genuinely unavailable.

## Current gap

- `AppHandle::connector_settings`, `apply_connector_settings`, `start_connector_operation`, `connector_operation_result` and `watch_connector_browser` do not exist.
- There is no read, compare-and-write, conflict re-read and old-key preservation for the `connectors` settings subtree, and no `connectors.grants`.
- There is no connector portion of the per-run `ToolProvider` for `agent`, no remote team port implementation, and no `agent.tool_result_unknown` handling.
- There is no browser view handle, frame forwarding, pause/resubscribe or input release, and no `close_owner` and `McpClient::close` when switching or closing a project.
- There is no `crates/app/tests/connectors_integration.rs`.

## Impact

Users cannot configure or use connectors, and the agent cannot obtain MCP, search or browser tools; MCPB installation and uninstallation cannot complete. The impact is limited to connector features.

## Suggested next steps

1. Prerequisites: (1) `workspace`'s `stage_executable_archive`, `inspect_executable_archive`, `SettingsStore::set_if` and private temporary root ([workspace executable archive issue](workspace-executable-archive.md)); (2) `agent`'s per-run `ToolProvider`, `ModelResolver` and remote team port; (3) the [`APP-1`](../../docs/migration/tasks/remediation.md#app-1) scaffolding and [`APP-2`](../../docs/migration/tasks/remediation.md#app-2) runtime bridge; (4) the `app` task center ([app work order I1](../../docs/migration/tasks/app.md#i1-wire-in-application-tasks-and-approvals)); (5) the connector contracts of [`CN-2`](../../docs/migration/tasks/remediation.md#cn-2), [`CN-3`](../../docs/migration/tasks/remediation.md#cn-3) and [`CN-5`](../../docs/migration/tasks/remediation.md#cn-5).
2. Implement in order [`APP-7`](../../docs/migration/tasks/remediation.md#app-7) (settings and approvals), [`APP-8`](../../docs/migration/tasks/remediation.md#app-8) (tools, remote teams, browser views, closing), [`APP-9`](../../docs/migration/tasks/remediation.md#app-9) (old settings import).
3. Closing condition: `cargo test -p app --locked --test connectors_integration --test save_chain` exits 0, and `cargo test -p connectors --locked` still passes.

## Related

- [connectors module specification](../../docs/architecture/modules/connectors.md#host-assembly-contract)
- [connectors work order](../../docs/migration/tasks/connectors.md#t7-application-assembly-and-headless-acceptance)
- [app module specification](../../docs/architecture/modules/app.md#connector-grants-and-approvals)
- [remediation APP-7](../../docs/migration/tasks/remediation.md#app-7)
- [remediation APP-8](../../docs/migration/tasks/remediation.md#app-8)
- [remediation APP-9](../../docs/migration/tasks/remediation.md#app-9)
- [workspace executable archive staging and directory tree inspection](workspace-executable-archive.md)
- [app-connectors-boundary](app-connectors-boundary.md)
