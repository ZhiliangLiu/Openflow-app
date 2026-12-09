# MCP stdio 集成测试使用 Unix shell 假服务

模块：connectors

## 来龙去脉

施工单要求 stdio 测试用测试二进制的子进程模式，覆盖 argv、最小环境、工作目录、stderr 限额和进程树清理。当前 `crates/connectors/tests/mcp.rs` 在 Unix 上用 POSIX shell 假服务，Windows 的 `JobObject` 路径没有执行。

## 当前缺口

- 没有可移植的测试二进制模式，也没有 Windows 的 stdio 生命周期测试。
- 没有在真实测试二进制上验证特殊字符 argv、显式环境和非法工作目录。
- 没有在 Windows 验证进程树在取消和正常退出后的清理。

## 影响

stdio 测试与真实 MCP 子进程的启动方式存在差异，Windows 行为没有证据；影响限于 MCP stdio 功能。

## 建议下一步

1. 与 [`connectors-cross-platform-verification`](../../issues/connectors-cross-platform-verification.md) 共用 [remediation `CN-8`](../../docs/migration/tasks/remediation.md#cn-8)：增加 `stdio_server_mode` 并替换 shell 假服务。
2. 收口条件：`cargo test -p connectors --locked --test mcp` 在三平台通过，且 `crates/connectors/tests/mcp.rs` 不再引用 `/bin/sh`。

## 相关

- [connectors 模块规格](../../docs/migration/modules/connectors.md#mcp-client)
- [connectors 施工单](../../docs/migration/tasks/connectors.md#t2-implement-mcp-connections-catalogs-and-calls)
- [remediation CN-8](../../docs/migration/tasks/remediation.md#cn-8)
- `crates/connectors/tests/mcp.rs`
- `crates/connectors/src/mcp.rs`
