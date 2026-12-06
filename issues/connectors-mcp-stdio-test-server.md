# MCP stdio 集成测试使用 Unix shell 假服务

模块：connectors

## 来龙去脉

施工单要求 stdio 测试用测试二进制的子进程模式，覆盖 argv、最小环境、工作目录、stderr 限额和进程树清理。当前 `crates/connectors/tests/mcp.rs` 在 Unix 上用本地 POSIX shell 假服务，Windows 的 `JobObject` 路径没有执行；测试只证明 macOS 的 shell 子进程行为。

## 当前缺口

- 没有可移植的测试二进制模式，也没有 Windows 的 stdio 生命周期测试。
- 没有在真实测试二进制上验证特殊字符 argv、显式环境和非法工作目录。
- 没有在 Windows 验证进程树在取消和正常退出后的清理。

## 影响

stdio 测试与真实 MCP 子进程的启动方式存在差异，Windows 行为没有证据；影响限于 MCP stdio 功能。

## 建议下一步

1. 在 `crates/connectors/tests/mcp.rs` 增加只在特定环境变量下运行的 `stdio_server_mode` 测试，父测试用 `std::env::current_exe()` 启动它。
2. 用该模式覆盖 argv、最小环境、cwd、stderr 限额、取消和正常退出。
3. 在 Windows 和 Linux 运行同一组用例，记录进程树清理结果。
4. 收口条件：`cargo test -p connectors --locked --test mcp` 在三平台通过，且不依赖 POSIX shell。

## 相关

- [connectors 模块规格](../docs/migration/modules/connectors.md#mcp-客户端)
- [connectors 施工单](../docs/migration/tasks/connectors.md#t2-实现-mcp-连接目录与调用)
- `crates/connectors/tests/mcp.rs`
- `crates/connectors/src/mcp.rs`
