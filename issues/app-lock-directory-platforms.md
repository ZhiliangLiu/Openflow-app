# 项目锁目录硬编码 macOS 路径，Windows/Linux 未实现

模块：app

## 来龙去脉

`app` 用固定应用锁目录协调同机多个 Openflow 实例编辑同一项目。规格以纯函数 `lock_directory(environment)` 解析：macOS `$HOME/Library/Application Support/Openflow Locks/projects`、Windows `%LOCALAPPDATA%\Openflow\locks\projects`、Linux `$XDG_STATE_HOME/openflow/locks/projects`（回退 `$HOME/.local/state/...`），在日志启动后解析，失败只让 `open_project` 返回 `app.lock_directory_unavailable`，锁只排除同一 OS 用户。

## 当前缺口

- `crates/app/src/project.rs` 的 `project_lock_directory` 只用 `$HOME/Library/Application Support/Openflow Locks/projects`，没有平台分支，也不处理 `LOCALAPPDATA` 与 `XDG_STATE_HOME`。
- `App::start` 在日志初始化之前解析锁目录，失败直接让启动失败（见 [`app-startup-degrade`](app-startup-degrade.md)）。
- 没有可单元测试的环境快照函数。

## 影响

Windows/Linux 上项目打开可能失败，或把锁写到错误位置，导致两个实例同时编辑同一项目；锁文件权限也无法按平台保证。

## 建议下一步

1. 按 [remediation `APP-3`](../docs/migration/tasks/remediation.md#app-3) 抽出 `lock_directory(environment)` 并调整启动顺序；三平台实际竞争由 [`APP-10`](../docs/migration/tasks/remediation.md#app-10) 验证。
2. 收口条件：`cargo test -p app --locked --test directories` 的三平台环境快照用例通过；在 macOS、Windows、Linux 各运行 `cargo test -p app --locked --test lock_contention`，两个进程竞争同一项目只成功一个，结果记入变更说明。

## 相关

- [app 模块规格](../docs/migration/modules/app.md#项目打开与锁)
- [app 施工单](../docs/migration/tasks/app.md)
- [remediation APP-3](../docs/migration/tasks/remediation.md#app-3)
- [remediation APP-10](../docs/migration/tasks/remediation.md#app-10)
- [锁目录实现](../crates/app/src/project.rs)
- [workspace 租约实现](../crates/workspace/src/lease.rs)
- [workspace 平台问题](workspace-platform-coverage.md)
