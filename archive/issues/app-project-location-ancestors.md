# 项目根可以是数据目录、锁目录或启动记录目录的祖先

模块：app

## 来龙去脉

规格要求拒绝项目根是安装目录、数据目录、锁目录或启动记录目录的祖先或同一目录（`app.project_contains_application_directory`）。当前 `crates/app/src/project.rs` 的 `switch_project` 只拒绝项目位于安装目录内或与安装目录相同。

## 当前缺口

- 选择用户主目录等包含数据目录或锁目录的路径作为项目时被接受。
- 没有 `app.project_contains_application_directory`。

## 影响

项目文件监听、项目导出和 `.agent` 读写会涉及 `settings.json`、锁文件和日志，导出的 ZIP 可能包含凭据；清理或删除操作可能触及应用数据。

## 建议下一步

1. 由 [remediation `APP-4`](../../docs/migration/tasks/remediation.md#app-4) 增加 `project_checks`，比较使用 `WorkspaceRoot` 的目录身份与路径。
2. 收口条件：`cargo test -p app --locked --test project_scope` 覆盖安装、数据、锁、启动记录目录的祖先与同一目录被拒绝。

## 相关

- [app 模块规格](../../docs/migration/modules/app.md#project-opening-and-locks)
- [app 施工单](../../docs/migration/tasks/app.md)
- [remediation APP-4](../../docs/migration/tasks/remediation.md#app-4)
- `crates/app/src/project.rs`
