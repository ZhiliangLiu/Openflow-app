# logging 初始化失败后没有任何可见记录

模块：logging

## 来龙去脉

`init` 在安装订阅器之前失败时没有日志可查，Windows 图形程序也没有可见的 stderr。旧版的 Windows 启动器在失败时写 `app.log` 并弹出消息框（`master:apps/desktop/native/startupLauncher.cs`）。模块规格决定日志初始化失败时应用降级继续启动，并写入固定用户目录里的启动失败文件，见 [启动失败文件](../../docs/migration/modules/logging.md#startup-failure-file)。

## 当前缺口

- 没有 `record_startup_failure`，`init` 返回的 `LogError` 只能被调用方丢弃或转成界面错误。
- `crates/app/src/app.rs` 在 `logging::init` 失败时返回 `app.logging_unavailable` 并中止启动，与降级继续启动的设计不一致；该改动归 `app`。
- 回退文件失败时的 stderr 提示在 Windows 图形程序里不可见，没有其他落点。

## 影响

用户目录权限异常、日志目录被占用等情况下，应用要么无法启动且无记录，要么启动后没有任何日志也没有原因。支持人员无从判断。

## 建议下一步

1. LOG-1 增加 `record_startup_failure` 签名，LOG-3 在 `crates/logging/src/handle.rs` 实现固定五行、0600、拒绝链接与重命名替换。
2. `app` 在 `init` 失败时调用它并继续启动（由 [APP-3](../../docs/migration/tasks/remediation.md#app-3) 承担）。
3. 收口条件：`cargo test -p logging --locked --test logging` 覆盖不可用日志目录后的启动失败文件内容、符号链接拒绝和重复写入；`app` 的集成测试覆盖日志不可用时仍能启动。

## 相关

- [logging 模块规格 › 启动失败文件](../../docs/migration/modules/logging.md#startup-failure-file)
- [logging 施工单](../../docs/migration/tasks/logging.md)
- 修复任务：[LOG-1](../../docs/migration/tasks/remediation.md#log-1)、[LOG-3](../../docs/migration/tasks/remediation.md#log-3)
- [初始化实现](../../crates/logging/src/handle.rs)
- [Windows 与 Linux 平台未实测](../../issues/logging-platform-coverage.md)
