# workspace 只在 macOS 验证，Linux、Windows 和断电行为未验证

模块：workspace

## 来龙去脉

`workspace` 的路径、独占发布、租约和 ACL 依赖平台原语。[平台原语](../docs/migration/modules/workspace.md#平台原语)表列出了三个平台的选型与已核对的来源。当前代码只有 Unix 实现（`platform.rs`、`lease.rs` 使用 `rustix`，没有 `cfg(windows)` 分支），测试只在 macOS 默认大小写不敏感 APFS 上运行。

## 当前缺口

- Linux 本地文件系统和大小写敏感 APFS 没有运行过现有路径、文件、租约、监听测试。
- Windows 分支未实现：句柄相对打开与 reparse point 拒绝、独占发布、`File::try_lock` 租约、属主 SID 与 ACL、覆盖式重命名的 5 秒重试（模块规格的“原子写”一节）。独占发布原语与 ACL 的安全封装属于模块规格“待定问题”中的所有者问题，决定前这些调用在 Windows 上应返回 `UnsupportedFilesystem`。
- 断电、目录同步、外部替换和最终比较后的竞态窗口没有实测记录。

## 影响

在 Windows 上无法打开项目或保存；在不支持的原语上可能退化为不安全操作，或把外部修改误判为可覆盖。断电后可能丢失最近发布或留下临时文件。

## 建议下一步

1. [WS-9](../docs/migration/tasks/remediation.md#ws-9)：在 Linux（CI 容器）与大小写敏感 APFS 卷运行 `cargo test -p workspace --locked`，补齐失败项；增加强杀后暂存名与目标完整性测试。
2. Windows：所有者先决定模块规格“待定问题”中的 ACL 与独占发布方案，再为 `platform.rs` 与 `lease.rs` 增加 `cfg(windows)` 分支并在 NTFS 上运行同一套测试。
3. 收口条件：Linux、大小写敏感 APFS、NTFS 三处 `cargo test -p workspace --locked` 通过，PR 说明列出文件系统、挂载选项和未支持边界。

## 相关

- [workspace 模块规格](../docs/migration/modules/workspace.md#平台原语)
- [workspace 施工单](../docs/migration/tasks/workspace.md)
- [修复施工单 WS-9](../docs/migration/tasks/remediation.md#ws-9)
- [平台实现](../crates/workspace/src/platform.rs)
- [租约实现](../crates/workspace/src/lease.rs)
