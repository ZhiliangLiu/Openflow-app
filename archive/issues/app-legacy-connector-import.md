# 旧连接器设置没有导入流程

模块：app

## 来龙去脉

master 的 `settings.json` 有 `mcpServers`、`mcpBundles`、`remoteConnections` 与 `toolConfigs.{webSearch,webFetch,browser}`。原生设置层原样保留它们，但不会激活原生连接，用户升级后看不到自己配置过的 MCP 服务、远程团队、搜索与抓取设置。规格规定 `ConnectorOperation::ImportLegacySettings` 作为用户确认后的一次性任务，调用 `McpServerDraft::parse_import`，`sse` 条目跳过并报告，服务一律停用待重新审批，远程团队重新获取 Agent Card，旧包目录仅经确认后删除。

## 当前缺口

- 没有 `ImportLegacySettings` 操作、`LegacyImportReport` 与映射实现。
- 没有脱敏的旧设置夹具。

## 影响

旧用户的连接器配置丢失可见性，只能手工重填；stdio 服务的重新审批没有入口。

## 建议下一步

1. 按[旧连接器设置导入](../../docs/migration/modules/app.md#legacy-connector-settings-import)由 [remediation `APP-9`](../../docs/migration/tasks/remediation.md#app-9) 施工，依赖 [`CN-2`](../../docs/migration/tasks/remediation.md#cn-2) 的 `McpImportOutcome`。
2. 收口条件：`cargo test -p app --locked --test connectors_integration imports_legacy_settings_with_report` 使用脱敏旧设置夹具通过，旧键在导入后仍原样保留。

## 相关

- [app 模块规格](../../docs/migration/modules/app.md#legacy-connector-settings-import)
- [connectors 模块规格](../../docs/migration/modules/connectors.md#mcp-client)
- [connectors 施工单](../../docs/migration/tasks/connectors.md#t7-application-assembly-and-headless-acceptance)
- [remediation APP-9](../../docs/migration/tasks/remediation.md#app-9)
- [connectors-mcp-host-contract](connectors-mcp-host-contract.md)
