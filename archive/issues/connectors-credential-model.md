# MCP 凭据有三条进入连接的路径，与统一的 Secret 模型不一致

模块：connectors

## 来龙去脉

规格要求所有出站凭据只以 `Secret` 在内存中传递，MCP 请求头值只经 `McpConnectConfig::with_secret_header`。当前 `crates/connectors/src/mcp.rs` 的 `McpTransport::StreamableHttp.headers` 是明文 `BTreeMap<String, String>`，`http_transport_config` 直接读取；另有 `McpConnectConfig::with_bearer_token`。

## 当前缺口

- `with_secret_header` 不存在，`with_bearer_token` 与明文 `headers` 并存。
- `McpConnectConfig::new` 保留了 transport 内的头值，连接路径可读取未经 `Secret` 包装的值。
- 没有断言 `Debug`、投影和日志不含头值的测试。

## 影响

凭据可能经 `Debug`、错误链或日志泄露；调用方无法知道哪条路径才是权威入口。影响限于 MCP Streamable HTTP 服务。

## 建议下一步

1. 按[凭据模型](../../docs/migration/modules/connectors.md#credential-model)改造，由 [remediation `CN-2`](../../docs/migration/tasks/remediation.md#cn-2) 施工，删除 `with_bearer_token`。
2. 收口条件：`cargo test -p connectors --locked --test mcp diagnostics_do_not_expose_credentials` 通过，且 `McpConnectConfig` 的 `Debug` 输出不含任何头值。

## 相关

- [connectors 模块规格](../../docs/migration/modules/connectors.md#credential-model)
- [connectors 施工单](../../docs/migration/tasks/connectors.md#t2-implement-mcp-connections-catalogs-and-calls)
- [remediation CN-2](../../docs/migration/tasks/remediation.md#cn-2)
- `crates/connectors/src/mcp.rs`
