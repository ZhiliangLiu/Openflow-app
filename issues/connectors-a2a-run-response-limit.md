# A2A 运行响应和 SSE 事件没有解析前大小上限

模块：connectors

## 来龙去脉

模块规格要求单次响应和单个 SSE 事件在解析前限制解压后 8 MiB。实现使用 `a2a-client-lf 0.3.0` 的 `JsonRpcTransport` 和 `RestTransport`；这两个绑定通过 `wire::response_text` 读取完整响应，SSE 解析器在 `jsonrpc.rs` 中把字节累积到 `Vec<u8>` 直到事件边界，没有大小钩子。当前 `A2aConnection::run` 只限制 Card 2 MiB、产物 128 项和投影文本 16000 个 UTF-16 单元。

## 当前缺口

- 没有解析前的 8 MiB 限制；超大的单次响应或 SSE 事件会先被 SDK 分配和解析。
- 没有超限后立即终止读取并进入任务核对的路径。
- 没有覆盖超大响应或单帧的本地假服务用例。

## 影响

恶意或异常远端可以让 `connectors` 进程分配超大响应，造成内存压力，最坏情况是 OOM；影响限于 A2A 远端团队功能。没有本地数据丢失风险。

## 建议下一步

1. 实现一个有界的 `a2a_client::Transport` 包装或自定义传输，在 JSON/SSE 解析前限制单次响应和单帧为 8 MiB，超限返回 `connectors.too_large` 并停止读取。
2. 保留官方 SDK 的类型和序列化，只替换 HTTP/SSE 边界；在 `crates/connectors/tests/a2a.rs` 用本地假服务回放超大帧。
3. 收口条件：`cargo test -p connectors --locked --test a2a` 覆盖超限响应和超限 SSE 事件，且不重发用户消息。

## 相关

- [connectors 模块规格](../docs/migration/modules/connectors.md#a2a-远端团队)
- [connectors 施工单](../docs/migration/tasks/connectors.md#t4-实现-a2a-远端团队客户端)
- `crates/connectors/src/a2a.rs`
