# Legacy connector settings have no import flow

Module: app

## Background

master's `settings.json` has `mcpServers`, `mcpBundles`, `remoteConnections` and `toolConfigs.{webSearch,webFetch,browser}`. The native settings layer keeps them as-is but does not activate native connections, so after upgrading, users cannot see the MCP servers, remote teams, search and fetch settings they configured. The specification defines `ConnectorOperation::ImportLegacySettings` as a one-time task after user confirmation, calling `McpServerDraft::parse_import`, skipping and reporting `sse` entries, disabling all servers pending re-approval, re-fetching Agent Cards for remote teams, and deleting old bundle directories only after confirmation.

## Current gap

- There is no `ImportLegacySettings` operation, no `LegacyImportReport` and no mapping implementation.
- There are no redacted legacy settings fixtures.

## Impact

Legacy users' connector configuration loses visibility and must be re-entered by hand; there is no entry point for re-approving stdio servers.

## Suggested next steps

1. Per [legacy connector settings import](../../docs/architecture/modules/app.md#legacy-connector-settings-import), implemented by [remediation `APP-9`](../../docs/migration/tasks/remediation.md#app-9), depending on `McpImportOutcome` from [`CN-2`](../../docs/migration/tasks/remediation.md#cn-2).
2. Closing condition: `cargo test -p app --locked --test integration connectors_integration::imports_legacy_settings_with_report` passes with redacted legacy settings fixtures, and the legacy keys are still preserved as-is after the import.

## Related

- [app module specification](../../docs/architecture/modules/app.md#legacy-connector-settings-import)
- [connectors module specification](../../docs/architecture/modules/connectors.md#mcp-client)
- [connectors work order](../../docs/migration/tasks/connectors.md#t7-application-assembly-and-headless-acceptance)
- [remediation APP-9](../../docs/migration/tasks/remediation.md#app-9)
- [connectors-mcp-host-contract](connectors-mcp-host-contract.md)
