# MCP 与浏览器子进程只在 macOS 验证

模块：connectors

## 来龙去脉

T2 的 stdio 测试和 T5 的真实浏览器测试目前只在 macOS 运行。代码为 Unix 使用 `process-wrap` 的进程组、Windows 使用 `JobObject`，浏览器按三平台候选顺序发现可执行文件；这些平台分支没有运行记录。

## 当前缺口

- 没有 Windows/Linux 的 MCP stdio 子进程树清理、取消和 stderr 限额结果。
- 没有 Windows/Linux 的浏览器发现、启动、上下文隔离、关闭和遗留进程结果。
- 没有三平台的路径、权限、字节流和帧尺寸记录。

## 影响

平台相关的子进程泄漏、启动失败或路径错误没有证据；影响限于 MCP 和浏览器功能，不影响本地编辑。

## 建议下一步

1. 与 [`connectors-mcp-stdio-test-server`](../archive/issues/connectors-mcp-stdio-test-server.md) 共用 [remediation `CN-8`](../docs/migration/tasks/remediation.md#cn-8)：先完成可移植测试二进制，再在三平台运行。
2. 收口条件：`cargo test -p connectors --locked --test mcp` 与 `cargo test -p connectors --locked --test browser -- --ignored` 在 macOS、Windows、Linux 各自通过，结果表（系统版本、浏览器版本、遗留进程数为 0）附在变更说明中；未通过项修复后重跑，不留未登记的差异。

## 相关

- [connectors 模块规格](../docs/migration/modules/connectors.md#验收与测试)
- [connectors 施工单](../docs/migration/tasks/connectors.md#t2-实现-mcp-连接目录与调用)
- [connectors 施工单](../docs/migration/tasks/connectors.md#t5-浏览器工具与实时画面)
- [remediation CN-8](../docs/migration/tasks/remediation.md#cn-8)
- `crates/connectors/src/mcp.rs`
- `crates/connectors/src/browser.rs`
