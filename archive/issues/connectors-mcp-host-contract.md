# MCP 导入整批拒绝 sse 条目，且 McpTool 携带应用侧工具名

模块：connectors

## 来龙去脉

规格规定旧 `sse` 传输不迁移，导入时跳过并报告，其余条目照常导入；工具名由 `app` 生成，`McpTool` 不提供 `agent_name`。master 的 `mcpServerSchema` 允许 `transport: "sse"`，旧用户设置里可能有这类条目。当前 `crates/connectors/src/mcp.rs` 的 `parse_import` 在遇到 `sse` 时返回 `unsupported` 并拒绝整批，返回 `Vec<McpServerDraft>`；`McpTool::agent_name` 与 `agent_tool_name` 在连接器内生成工具名。

## 当前缺口

- `parse_import` 没有 `McpImportOutcome`，无法报告被跳过的条目。
- `McpTool::agent_name` 仍存在，工具名归属与规格相反。
- 测试 `json_import_is_validated_as_one_batch` 断言整批拒绝 `sse`。

## 影响

含一个 `sse` 条目的旧配置无法导入其余服务；app 与 connectors 对工具名各有一份规则，容易漂移。

## 建议下一步

1. 按 [remediation `CN-2`](../../docs/migration/tasks/remediation.md#cn-2) 修改返回类型、删除 `agent_name`，并把命名测试迁到 app 的 `connector_tools.rs`。
2. 收口条件：`cargo test -p connectors --locked --test mcp json_import_is_validated_as_one_batch` 断言 `sse` 条目被跳过并出现在报告，且 `McpTool` 没有 `agent_name`。

## 相关

- [connectors 模块规格](../../docs/migration/modules/connectors.md#mcp-client)
- [connectors 施工单](../../docs/migration/tasks/connectors.md#t2-implement-mcp-connections-catalogs-and-calls)
- [remediation CN-2](../../docs/migration/tasks/remediation.md#cn-2)
- `crates/connectors/src/mcp.rs`
