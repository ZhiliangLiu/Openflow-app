# TaskEvent::Interrupted 不带可恢复标记和原因

模块：types

## 来龙去脉

旧版媒体任务的 `snapshot` 与 `status` 对 `interrupted` 同时返回 `resumable` 和带原因的 `result`：任务记录不存在时 `resumable: false`（404），缺少恢复凭据时 409 并说明需先确认供应商任务状态（`master:apps/server/src/utils/media/tasks.ts` 的 `status`、`resumable`）。模块规格要求 `Interrupted { task_id, resumable, error }`，见 [任务协议](../../docs/migration/modules/types.md#task-protocol)。

## 当前缺口

`crates/types/src/task.rs` 的 `TaskEvent::Interrupted` 只有 `task_id`。`task_id()`、`is_terminal()`、`map_output` 及其单元测试都按单字段写成。当前没有任何 crate 构造或解构该变体。

## 影响

`app` 的任务中心无法区分可恢复与需用户确认的中断，只能对所有中断尝试恢复，或一律要求用户处理；中断原因无法展示。

## 建议下一步

1. TYP-1：给变体加 `resumable: bool` 与 `error: Option<AppError>`，更新三个方法与测试，新增 `interrupted_carries_resumability_and_reason`。
2. 各生产方（providers、local-models、media、trumanmap）与 `app` 的任务中心在各自的修复任务里改用新字段。
3. 收口条件：`cargo test -p types --locked` 通过，`cargo build --workspace --locked` 无因该变体产生的错误。

## 相关

- [types 模块规格](../../docs/migration/modules/types.md#task-protocol)
- [types 施工单](../../docs/migration/tasks/types.md)
- 修复任务：[TYP-1](../../docs/migration/tasks/remediation.md#typ-1)
- [任务协议实现](../../crates/types/src/task.rs)
