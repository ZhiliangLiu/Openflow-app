# `write_stdin` 无法向 `exec_command` 留下的会话写入

模块：agent

## 来龙去脉

`exec_command` 在达到 `yield_time_ms` 后把 `std::process::Child` 存入 `RuntimeInner::command_sessions`，`write_stdin` 从同一个 map 取出子进程并向 `child.stdin` 写入。实现参考 Codex unified exec 的交互式命令会话。当前单元测试 `write_stdin_continues_a_running_command` 在 macOS 上复现：子进程 `read line; printf ...` 仍存活、`child.stdin` 为 `Some`，但 `write_all` 返回 `Broken pipe`，随后子进程以 0 退出；用同一 Seatbelt profile 直接以 `std::process::Command` 加管道可以正常读取。测试已从提交中移除，避免保留失败用例。

## 当前缺口

- 没有可用的 `write_stdin` 集成测试。
- `exec_command` 的 `Stdio::piped()` 在会话保存后写入端似乎被子进程提前关闭；根因未定位。
- 交互式命令（等待输入、REPL、分页器）无法继续。

## 影响

模型调用 `write_stdin` 会得到工具失败而不是命令输出；需要交互的命令只能通过非交互方式重写。无数据丢失风险，但功能不可用。

## 建议下一步

1. 用最小 Rust 复现保留 `Child`、读取线程与 `sandbox-exec` 的组合，打印子进程 fd 状态，确认 stdin 写端是否被 `sandbox-exec` 关闭。
2. 若 `sandbox-exec` 不支持该管道方式，改用 PTY（参考 Codex `utils/pty`）或在会话中保留 `ChildStdin` 的独立所有权。
3. 恢复 `crates/agent/src/codex_tools.rs` 的 `write_stdin_continues_a_running_command` 测试并加入 `crates/agent/tests/tools.rs`。
4. 收口条件：`cargo test -p agent --locked --lib codex_tools` 与 `cargo test -p agent --locked --test tools` 覆盖写入、等待、结束和取消。

## 相关

- [agent 模块规格](../docs/migration/modules/agent.md)
- [agent 施工单](../docs/migration/tasks/agent.md)
- `crates/agent/src/codex_tools.rs`
- `crates/agent/src/sandbox.rs`
