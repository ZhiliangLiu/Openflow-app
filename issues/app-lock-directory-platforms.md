# 项目锁目录硬编码 macOS 路径，Windows/Linux 未实现

模块：app

## 来龙去脉

`app` 用固定应用锁目录协调同机多个 Openflow 实例编辑同一项目。规格给出 macOS `~/Library/Application Support/Openflow Locks/projects`、Windows `%LOCALAPPDATA%/Openflow/locks/projects`、Linux `~/.local/state/openflow/locks/projects`。

## 当前缺口

`crates/app/src/project.rs:7-12` 只用 `$HOME/Library/Application Support/Openflow Locks/projects`，没有平台分支，也不处理 Windows 的 `LOCALAPPDATA` 或 Linux 的 XDG 状态目录。非 macOS 平台会创建错误路径或直接失败。

## 影响

Windows/Linux 上项目打开可能失败，或把锁写到不独立于项目/数据目录的位置，导致两个实例同时编辑同一项目；锁文件权限也无法按平台 ACL 保证。

## 建议下一步

1. 抽平台函数：macOS 用 Application Support，Windows 用 `LOCALAPPDATA`，Linux 用 `XDG_STATE_HOME` 或 `~/.local/state`，失败时返回 `app.lock_directory_unavailable`。
2. 在三个平台验证锁目录独立于 `OPENFLOW_DATA_DIR` 和当前工作目录，两个进程竞争同一项目只成功一个。
3. 检查目录和锁文件权限，补非绝对/空环境变量测试。
4. 收口条件：三平台锁目录测试通过，错误码和规格一致。

## 相关

- [app 模块规格](../docs/migration/modules/app.md)
- [app 施工单](../docs/migration/tasks/app.md)
- [锁目录实现](../crates/app/src/project.rs)
- [workspace 租约实现](../crates/workspace/src/lease.rs)
- [workspace 平台问题](workspace-platform-coverage.md)
