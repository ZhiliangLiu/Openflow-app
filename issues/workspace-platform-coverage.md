# workspace 只交付 macOS，其他平台和断电行为未验证

模块：workspace

## 来龙去脉

`workspace` 的路径、独占发布、租约和 ACL 依赖平台原语。当前只在 macOS 默认大小写不敏感 APFS 上完成 T0 探针和集成测试；Windows 的文件身份、独占目录发布、叶子不跟随和 ACL 仍缺 stable 安全封装，Linux 未运行探针。模块规格也要求记录外部进程在最终比较与发布之间修改、以及断电时的持久性边界。

## 当前缺口

Windows/Linux 平台分支未实现；大小写敏感 APFS、NTFS 和 Linux 本地文件系统未实测。断电、目录同步、文件被外部替换和最终比较后的竞态窗口没有实测记录。`workspace.md` 只声明了 macOS 边界。

## 影响

在 Windows/Linux 上无法安全打开项目或保存；在不支持的原语上可能退化为不安全操作，或把外部修改误判为可覆盖。断电后可能丢失最近发布或留下临时文件。

## 建议下一步

1. 按平台实现 `platform.rs` 的目录打开、身份比较、独占发布和 ACL 分支；Linux 先跑 `openat2` 探针，Windows 先确认稳定 API。
2. 在 APFS 大小写敏感卷、NTFS、Linux 本地文件系统运行现有路径/文件/租约测试。
3. 增加外部替换、最终比较后修改、断电/强杀后的临时文件和目标完整性测试。
4. 收口条件：三个平台的目标测试通过，验收记录列出文件系统、挂载选项和未支持边界。

## 相关

- [workspace 模块规格](../docs/migration/modules/workspace.md#验收与测试)
- [workspace 施工单](../docs/migration/tasks/workspace.md)
- [平台实现](../crates/workspace/src/platform.rs)
- [文件写入实现](../crates/workspace/src/files.rs)
