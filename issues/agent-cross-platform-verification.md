# 数据根租约、休眠恢复与退出期限只在 macOS 验证

模块：agent

## 来龙去脉

旧版 `master:apps/server/src/agent/runtime/automations.ts` 只处理单进程事件循环；自动化依赖 `AutomationStore::claim_scheduler` 的跨进程租约、`Clock` 的可取消等待和 `stop_automations` 的退出期限；时区规则使用 `chrono-tz`。当前测试只在 macOS 本地运行，租约由内存假实现替代，没有真实文件锁、系统休眠或强制退出样本。

模块规格要求分别在 macOS、Windows、Linux 验证数据根独占、休眠恢复、时区行为和退出期限。

## 当前缺口

- 没有在两个进程间竞争同一数据根租约的测试。
- 没有用真实 `Clock` 覆盖系统时间跳变、休眠唤醒和 60 秒墙钟复查。
- 没有验证 `stop_automations(timeout)` 在运行中的模型请求、工具执行和提问等待下的超时收口。
- 没有在 Windows/Linux 运行时区与夏令时固定样本。

## 影响

跨进程认领可能重复派发；休眠后定时器可能错过或重复执行；退出时可能超过期限或丢失终态。非 macOS 平台的行为没有证据。

## 建议下一步

1. 按 [AG-14](../docs/migration/tasks/remediation.md#ag-14) 在 `crates/agent/tests/automation_process.rs` 用真实 `AutomationStore` 适配（临时目录加文件锁）启动两个子进程竞争同一数据根，断言只有一个认领成功。
2. 用可推进的真实时钟覆盖 `next_schedule_at`、60 秒复查和退出期限；时区与夏令时沿用固定样本。
3. 在 macOS、Windows、Linux 各运行一次同一组样本，把平台差异记录在本文件。
4. 收口条件：三个平台上 `cargo test -p agent --locked --test automation_process` 与 `cargo test -p agent --locked --test automation` 均通过，差异已有结论；`app` 的集成测试 `cargo test -p app --locked` 同样通过。

## 相关

- [agent 模块规格](../docs/migration/modules/agent.md)
- [agent 施工单](../docs/migration/tasks/agent.md)
- [修复施工单 AG-14](../docs/migration/tasks/remediation.md#ag-14)
- `crates/agent/src/schedule.rs`
- `crates/agent/src/automation.rs`
