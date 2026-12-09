# McpClient::close 顺序关闭连接且不受期限约束

模块：connectors

## 来龙去脉

规格要求 `McpClient::close` 并发关闭所有连接，总期限取上下文期限与 5 秒中较早者，超时后强制结束进程树。当前 `crates/connectors/src/mcp.rs` 的 `close` 对每个连接顺序 `await shutdown`，参数 `_context` 未使用，每个连接各有 `CLEANUP_TIMEOUT`。

## 当前缺口

- 关闭耗时随连接数线性增长，总耗时没有上限。
- `close` 与 `disconnect` 忽略上下文期限。
- 超时后没有强制结束进程树的路径和测试。

## 影响

应用退出或项目切换时，多个行为不佳的 MCP 服务会让关闭拖延很久，退出流程被它们阻塞。

## 建议下一步

1. 按 [remediation `CN-6`](../../docs/migration/tasks/remediation.md#cn-6) 并发关闭并施加期限。
2. 收口条件：`cargo test -p connectors --locked --test mcp close_runs_connections_concurrently_within_deadline` 通过。

## 相关

- [connectors 模块规格](../../docs/migration/modules/connectors.md#mcp-client)
- [connectors 施工单](../../docs/migration/tasks/connectors.md#t2-implement-mcp-connections-catalogs-and-calls)
- [remediation CN-6](../../docs/migration/tasks/remediation.md#cn-6)
- `crates/connectors/src/mcp.rs`
