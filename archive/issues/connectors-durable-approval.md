# 连接器授权没有按配置摘要持久化

模块：connectors

## 来龙去脉

规格规定进程启动和非回环明文 HTTP 的授权保存在 `connectors.grants`，键为 `SHA-256(规范化传输配置 ‖ bundle 树摘要)`，配置变化自动失效；连接器提供 `McpServerRecord::approval_digest`，授权记录和审批请求由 `app` 定义。当前 `connectors` 没有摘要函数，授权只由每次连接传入的 `with_executable`、`with_non_loopback_http_authorized` 表达，绑定进程内修订，重启后失效。

## 当前缺口

- 没有 `ApprovalDigest` 与 `McpServerRecord::approval_digest`。
- `app` 没有 `connectors.grants` 的读写和派发前比较（见 [`app-connectors-integration`](../../issues/app-connectors-integration.md)）。
- 没有“配置变更使授权失效、改名与启停不影响、头值变化不影响”的测试。

## 影响

每次启动都要重新审批全部 stdio 服务，或者实现者自行发明键而与规格不一致；授权可能在配置被外部改写后误用。

## 建议下一步

1. 在 `mcp.rs` 实现摘要函数，由 [remediation `CN-2`](../../docs/migration/tasks/remediation.md#cn-2) 施工；`app` 侧记录与比较由 [`APP-7`](../../docs/migration/tasks/remediation.md#app-7) 施工。
2. 收口条件：`cargo test -p connectors --locked --test mcp approval_digest_tracks_configuration` 与 `cargo test -p app --locked --test connectors_integration persists_grant_by_digest_and_invalidates_on_change` 通过。

## 相关

- [connectors 模块规格](../../docs/migration/modules/connectors.md#durable-approval)
- [app 模块规格](../../docs/migration/modules/app.md#connector-grants-and-approvals)
- [connectors 施工单](../../docs/migration/tasks/connectors.md#t2-implement-mcp-connections-catalogs-and-calls)
- [remediation CN-2](../../docs/migration/tasks/remediation.md#cn-2)
- [remediation APP-7](../../docs/migration/tasks/remediation.md#app-7)
