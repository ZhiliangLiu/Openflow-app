# A2A 运行响应和 SSE 事件没有解析前 8 MiB 上限

模块：connectors

## 来龙去脉

模块规格要求单次响应和单个 SSE 事件解压后不超过 8 MiB，与 MCP 同一规则。`a2a-client-lf 0.3.0` 的 `Transport` trait 与 `ServiceParams` 是公开的，但它的 `wire` 模块私有，`JsonRpcTransport` 与 `RestTransport` 整段读取响应，SSE 解析器把字节累积到事件边界，没有大小钩子，包装它们也无法限制读取。当前 `crates/connectors/src/a2a.rs` 的 `build_transport` 直接使用这两个传输，只限制 Card 2 MiB、产物 128 项和投影文本 16000 个 UTF-16 单元。

## 当前缺口

- 没有自建的 `BoundedA2aTransport`：响应体不是按流读取，超过 8 MiB 的单次响应或 SSE 事件会先被 SDK 分配和解析。
- 没有“超限后停止读取，已知任务 ID 时 `GetTask` 一次，否则 `ResultUnknown`，且不重发用户消息”的路径。
- `crates/connectors/tests/a2a.rs` 没有超大响应和超大事件的用例。

## 影响

恶意或异常远端可以让应用进程为一条响应分配超大内存，最坏情况是内存耗尽；影响限于 A2A 远端团队功能，没有本地数据丢失风险。

## 建议下一步

1. 按[有界传输](../../docs/migration/modules/connectors.md#bounded-transport)在 `crates/connectors/src/a2a.rs` 实现 `BoundedA2aTransport`，由 [remediation `CN-4`](../../docs/migration/tasks/remediation.md#cn-4) 施工。
2. 收口条件：`cargo test -p connectors --locked --test a2a` 通过 `rejects_oversized_response_and_event`，断言超限后只发起一次 `GetTask`、用户消息只发送一次。

## 相关

- [connectors 模块规格](../../docs/migration/modules/connectors.md#a2a-remote-teams)
- [connectors 施工单](../../docs/migration/tasks/connectors.md#t4-implement-the-a2a-remote-team-client)
- [remediation CN-4](../../docs/migration/tasks/remediation.md#cn-4)
- `crates/connectors/src/a2a.rs`
