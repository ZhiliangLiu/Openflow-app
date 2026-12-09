# 文件监听对所有变更刷新全部已打开画布，且不区分大小写规则

模块：app

## 来龙去脉

规格规定路径通知只作用于路径相等或位于其下的已打开画布，`.agent` 与 `assets` 下的变更被忽略（除非有已打开画布在其中），没有匹配的通知不触发读取，只有重扫才检查全部画布，路径比较遵循文件系统大小写规则。当前 `crates/app/src/project.rs` 的 `watch_project` 在 `PathChanged` 没有匹配画布时刷新所有已打开画布，且用区分大小写的 `Path::starts_with` 比较。

## 当前缺口

- Agent 运行写 `.agent` 会话文件时，每个事件都重读所有已打开画布。
- 大小写不同的路径在 macOS/Windows 上被当作不匹配并触发全量刷新。

## 影响

Agent 活跃时产生大量无意义读取和修订比较，增加磁盘与 CPU 负担，也可能产生误报的外部变更提示。

## 建议下一步

1. 按[项目打开与锁](../../docs/migration/modules/app.md#project-opening-and-locks)的监听范围规则，由 [remediation `APP-4`](../../docs/migration/tasks/remediation.md#app-4) 施工。
2. 收口条件：`cargo test -p app --locked --test project_scope` 断言 `.agent` 变更不触发画布读取、大小写不同的路径等同、重扫才全量刷新。

## 相关

- [app 模块规格](../../docs/migration/modules/app.md#saving-and-conflicts)
- [app 施工单](../../docs/migration/tasks/app.md)
- [remediation APP-4](../../docs/migration/tasks/remediation.md#app-4)
- `crates/app/src/project.rs`
