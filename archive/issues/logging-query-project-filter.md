# logging 查询不能按项目筛选

模块：logging

## 来龙去脉

`logs.project_id` 列和 `LogRecord::project_id()` 已存在，事件与 span 里的 `project_id` 会写入该列。模块规格规定 `LogQuery::with_project_id`，见 [契约](../../docs/migration/modules/logging.md#public-interface)。

## 当前缺口

`LogQuery`（`crates/logging/src/contracts.rs`）没有 `project_id` 字段与 builder，`database.rs` 的 `query` 只筛 `task_id`、`session_id`、`run_id`。`logs` 表没有 `task_id`、`session_id`、`project_id` 索引，按它们筛选的查询耗时没有测量。

## 影响

日志面板无法只看当前项目的日志；多项目并行时只能用关键词搜索替代。

## 建议下一步

1. LOG-1 增加 `with_project_id`，LOG-4 在 `query` 的筛选列表里加入 `project_id = ?`。
2. 查询耗时随 [logging-performance](../../issues/logging-performance.md) 的 LOG-7 一并测量，超出预算时再评估索引。
3. 收口条件：`cargo test -p logging --locked` 中两个项目的记录按 `with_project_id` 分别查出，且与其他筛选同时使用时仍分页正确。

## 相关

- [logging 模块规格 › 契约](../../docs/migration/modules/logging.md#public-interface)
- [logging 施工单](../../docs/migration/tasks/logging.md)
- 修复任务：[LOG-1](../../docs/migration/tasks/remediation.md#log-1)、[LOG-4](../../docs/migration/tasks/remediation.md#log-4)
- [查询实现](../../crates/logging/src/database.rs)
