# logging 只在 macOS 验证，Windows/Linux 和断电未实测

模块：logging

## 来龙去脉

`logging` 使用本地 SQLite/WAL、文件权限、文件占用检测、回退文件和退出期限。模块规格要求 macOS、Windows、Linux 分别验证日志目录权限、文件被占用、WAL、回退文件失效时的 stderr 提示和退出期限，并区分进程强杀与设备断电。

## 当前缺口

真实 Windows、Linux 的文件权限、ACL、文件占用、WAL 行为和退出期限没有实测；设备断电、目录同步和 `synchronous=NORMAL` 下的最近提交丢失边界没有记录。`app` 传入的日志目录在 Windows 上继承 ACL 也尚未核验。

## 影响

其他平台可能无法创建日志库、泄露日志目录权限、在文件被占用时阻塞退出，或在断电后留下不一致的 WAL/回退文件。没有这些证据就无法声称日志在非 macOS 上可靠。

## 建议下一步

1. 按 LOG-8 在 Windows 与 Linux 的 CI 上运行 `cargo test -p logging --locked`，覆盖文件占用、只读目录与不可写目录。
2. 在 Windows 上用 `icacls` 核验日志目录与导出目录的 ACL 不含 `Everyone` 与 `BUILTIN\Users`；Windows 图形程序没有可见 stderr，同时核验启动失败文件与 `status()` 是可见的降级信号。
3. 按 LOG-8 的两阶段命令分别在进程强杀和虚拟机断电后重启，检查 SQLite 完整性、WAL 恢复和最近提交丢失范围。
4. 收口条件：三平台测试和断电记录写入验收，未通过平台在模块规格中明确不支持。

## 相关

- [logging 模块规格](../docs/migration/modules/logging.md#验收与测试)
- [logging 施工单](../docs/migration/tasks/logging.md)
- 修复任务：[LOG-8](../docs/migration/tasks/remediation.md#log-8)
- [启动失败文件缺口](../archive/issues/logging-startup-failure-file.md)
- [数据库实现](../crates/logging/src/database.rs)
- [回退实现](../crates/logging/src/fallback.rs)
