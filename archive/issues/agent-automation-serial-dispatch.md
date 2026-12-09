# 自动化调度器串行等待运行收尾

模块：agent

## 来龙去脉

旧版 `master:apps/server/src/agent/runtime/automations.ts` 的 `tick` 对每个到期记录调用 `launch`，把运行放到 `activeRuns` 并立即继续处理其他记录；不同自动化可以并行运行，同一条记录通过 `runs[0].status === "running"` 防止重复认领。

当前 `crates/agent/src/automation.rs` 的 `scheduler_loop` 调用 `dispatch_due` 后直接等待 `run_handle.completion()`，期间不会处理其他到期记录。目录映射、认领和结果合并已实现，但调度器一次只运行一个自动化。

## 当前缺口

- 调度循环在一个运行结束前不认领其他任务，且在整个运行期间占着文档与租约，期间的更新与取消没有出路。
- 一个长运行会阻塞同一调度器中的所有其他任务，直到该运行完成、取消或超时。
- `active` 只保存单个 `RunId`，不能同时跟踪多个自动化运行。
- 停止时只能取消当前活动运行；同一数据根上的多个并行运行无法整体收尾。

## 影响

多个定时任务同时到期时，后续任务会延迟到前一个运行结束；对时间敏感的任务可能错过执行窗口。长模型请求会显著降低自动化吞吐。

## 建议下一步

1. 在 [AG-3](../../docs/migration/tasks/remediation.md#ag-3) 按规格的[自动化调度](../../docs/migration/modules/agent.md#automation-scheduling-claiming-and-recovery)重构 `AutomationManager`：管理器始终持有文档与租约；认领是短读改写，冲突时重读；每个 `RunId` 一个收尾任务，把结果合并进重新加载的快照；运行期间允许更新与取消。
2. 认领前检查会话是否忙，忙则约 3 秒后重试；存储读写错误时按递增间隔退避；目录统一经 `AutomationStore::workspace_for_directory` 匹配；认领时 `runs` 只保留最近 30 条。
3. `stop_automations` 向全部在途运行传播取消并在总期限内等待，超时返回 `agent.shutdown_timeout`。
4. 用可推进时钟和脚本模型同时触发两个任务，断言两个模型请求都在第一个运行结束前开始；覆盖运行期间更新、取消、忙会话重试、存储错误退避和全部取消。
5. 收口条件：`cargo test -p agent --locked --test automation` 通过。

## 相关

- [agent 模块规格](../../docs/migration/modules/agent.md)
- [agent 施工单](../../docs/migration/tasks/agent.md)
- [修复施工单 AG-3](../../docs/migration/tasks/remediation.md#ag-3)
- `master:apps/server/src/agent/runtime/automations.ts`
- `crates/agent/src/automation.rs`
