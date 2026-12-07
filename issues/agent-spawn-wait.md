# `spawn_agent` 等待子 Agent 结束才返回

模块：agent

## 来龙去脉

multi-agent v2 的 `spawn_agent` 应创建一个子 Agent 后立即返回可识别的目标，`wait_agent` 负责等待；旧版 `master:apps/server/src/agent/runtime/subAgent.ts` 的任务工具会并行启动任务并汇总结果。当前 `crates/agent/src/builtin_tools.rs` 的 `SpawnAgentTool` 复用旧的 `run_child` 路径，在工具调用内等待子会话终态后才返回，因此连续两次 `spawn_agent` 是串行执行的。

## 当前缺口

- `spawn_agent` 的返回结果包含最终 `status` 和 `result`，调用方无法在子 Agent 运行时继续工作。
- `wait_agent` 只能等待已经完成的子 Agent，无法覆盖“生成后并行工作”的主路径。
- `tests/team.rs` 的并发生成用例已改成两次顺序 `spawn_agent`，没有并行覆盖。

## 影响

需要多个子 Agent 并行探索或修改不同文件时，父运行会阻塞到第一个子 Agent 结束，失去 multi-agent v2 的并行能力；`interrupt_agent` 在 `spawn_agent` 返回前无法使用。

## 建议下一步

1. 在 `crates/agent/src/builtin_tools.rs` 把 `SpawnAgentTool` 的执行改为创建子会话、登记运行并立即返回 `{file, status: running}`，终态和用量由子会话记录与事件投影。
2. 让 `wait_agent` 同时接受运行中的目标，复用现有 `peer_running` 轮询与取消逻辑。
3. 恢复 `tests/team.rs` 的并发生成用例，断言两个子运行的模型请求在第一个结束前都已开始，并保留 `interrupt_agent`/`stop_agent` 的收口用例。
4. 收口条件：`cargo test -p agent --locked --test team` 中并发生成、等待、中断和用量归并全部通过。

## 相关

- [agent 模块规格](../docs/migration/modules/agent.md)
- [agent 施工单](../docs/migration/tasks/agent.md)
- `crates/agent/src/builtin_tools.rs`
- `crates/agent/tests/team.rs`
