# 日志初始化失败阻止启动，且锁目录先于日志解析

模块：app

## 来龙去脉

规格规定日志初始化失败时应用降级继续，能力快照登记 `app.logging_unavailable`，并向启动记录目录写入启动失败文件；锁目录在日志启动后解析，失败只影响 `open_project`。当前 `crates/app/src/app.rs` 的 `App::start` 先调用 `project::project_lock_directory()?`，再 `logging::init(...)`，日志失败时返回 `Err(app.logging_unavailable)`。logging 规格也允许无日志启动。

## 当前缺口

- 启动顺序与规格相反。
- 日志失败终止启动，没有降级路径，没有启动失败文件和 `startup_directory`。
- 没有“日志失败时应用仍启动”的测试。

## 影响

日志目录不可写这类环境问题会让整个应用无法启动，用户看不到原因；锁目录问题同样阻止启动。

## 建议下一步

1. 按[项目打开与锁](../../docs/migration/modules/app.md#project-opening-and-locks)和[降级与失败](../../docs/migration/modules/app.md#degradation-and-failures)由 [remediation `APP-3`](../../docs/migration/tasks/remediation.md#app-3) 施工。
2. 收口条件：`cargo test -p app --locked --test startup` 覆盖日志失败仍启动、能力快照含 `app.logging_unavailable`、启动失败文件内容，以及锁目录失败只让 `open_project` 失败。

## 相关

- [app 模块规格](../../docs/migration/modules/app.md#degradation-and-failures)
- [app 施工单](../../docs/migration/tasks/app.md)
- [remediation APP-3](../../docs/migration/tasks/remediation.md#app-3)
- [logging 模块规格](../../docs/migration/modules/logging.md)
- `crates/app/src/app.rs`
