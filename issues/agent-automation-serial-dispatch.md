# 自动化调度器串行等待运行收尾

模块：agent

## 来龙去脉

旧版 `master:apps/server/src/agent/runtime/automations.ts` 的 `tick` 对每个到期记录调用 `launch`，把运行放到 `activeRuns` 并立即继续处理其他记录；不同自动化可以并行运行，同一条记录通过 `runs[0].status === "running"` 防止重复认领。

当前 `crates/agent/src/automation.rs` 的 `scheduler_loop` 调用 `dispatch_due` 后直接等待 `run_handle.completion()`，期间不会处理其他到期记录。目录映射、认领和结果合并已实现，但调度器一次只运行一个自动化。

## 当前缺口

- 一个长运行会阻塞同一调度器中的所有其他任务，直到该运行完成、取消或超时。
- `active` 只保存单个 `RunId`，不能同时跟踪多个自动化运行。
- 停止时只能取消当前活动运行；同一数据根上的多个并行运行无法整体收尾。

## 影响

多个定时任务同时到期时，后续任务会延迟到前一个运行结束；对时间敏感的任务可能错过执行窗口。长模型请求会显著降低自动化吞吐。

## 建议下一步

1. 把 `AutomationManager::active` 改为按 `RunId` 索引的集合，`dispatch_due` 只负责认领和启动，不等待完成。
2. 为每个运行启动独立收尾任务，在完成时按运行 ID 合并结果到最新快照；保持同一任务 `runs[0]` 的运行中保护。
3. `stop_automations` 取消全部活动运行，并按总超时等待；超时返回 `agent.shutdown_timeout`。
4. 用可推进时钟和脚本模型同时触发两个任务，断言两个模型请求都在第一个运行结束前开始；收口条件为 `cargo test -p agent --locked automation` 通过。

## 相关

- [agent 模块规格](../docs/migration/modules/agent.md)
- [agent 施工单](../docs/migration/tasks/agent.md)
- `master:apps/server/src/agent/runtime/automations.ts`
- `crates/agent/src/automation.rs`
