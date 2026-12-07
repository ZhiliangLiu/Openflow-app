# 项目锁目录已按三平台解析，Windows/Linux 的项目锁竞争尚未验证

模块：app

## 来龙去脉

`app` 用固定应用锁目录协调同机多个 Openflow 实例编辑同一项目。规格以纯函数 `lock_directory(environment)` 解析：macOS `$HOME/Library/Application Support/Openflow Locks/projects`、Windows `%LOCALAPPDATA%\Openflow\locks\projects`、Linux `$XDG_STATE_HOME/openflow/locks/projects`（回退 `$HOME/.local/state/...`），在日志启动后解析，失败只让 `open_project` 返回 `app.lock_directory_unavailable`，锁只排除同一 OS 用户。三平台解析与启动顺序已由 [APP-3](../docs/migration/tasks/remediation.md#app-3) 实现。

## 当前缺口

- `crates/workspace/src/lease.rs` 仍使用 Unix-only 的 `std::os::fd` 与 `rustix` API，Windows 的项目租约尚未实现。
- `crates/app/tests/lock_contention.rs` 只在 macOS 运行过；Windows 与 Linux 的同等竞争结果没有记录。
- Linux CI 工作流只覆盖 `workspace`，没有运行 `app` 的锁竞争测试。

## 影响

Windows 上项目租约不可用或行为未定义，两个实例可能同时编辑同一项目；Linux 的租约与锁目录组合尚未实测。

## 建议下一步

1. 按 [remediation `APP-10`](../docs/migration/tasks/remediation.md#app-10)，先为 `workspace` 租约实现 Windows 的文件锁与身份核对，再在 macOS、Windows、Linux 各运行一次 `cargo test -p app --locked --test lock_contention`。
2. 收口条件：三平台的两个进程竞争同一项目只成功一个，结果记入变更说明；Windows 仍无法实现时，在模块规格“待定问题”中明确标注不支持。

## 相关

- [app 模块规格](../docs/migration/modules/app.md#项目打开与锁)
- [app 施工单](../docs/migration/tasks/app.md)
- [remediation APP-10](../docs/migration/tasks/remediation.md#app-10)
- [锁目录实现](../crates/app/src/directories.rs)
- [workspace 租约实现](../crates/workspace/src/lease.rs)
- [workspace 平台问题](workspace-platform-coverage.md)
