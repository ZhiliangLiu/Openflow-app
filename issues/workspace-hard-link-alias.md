# 同一 inode 多硬链接的别名拼写被拒绝

模块：workspace

## 来龙去脉

为避免 `unsafe` 和平台 FFI，`workspace` 通过父目录枚举和 `(device, inode)` 身份匹配取得磁盘真实名称。大小写和 Unicode 别名会映射到磁盘名称；同一 inode 有多个硬链接时，请求名称若不是磁盘拼写，就无法安全确定对应目录项。

## 当前缺口

这种情况返回 `UnsupportedFilesystem`，读、写、复制和删除都会失败。当前只在模块规格和测试中记录这个行为，没有决定是否接受该限制，也没有给用户可操作的错误说明或替代路径。

## 影响

使用硬链接的用户通过别名拼写打开或保存会失败；如果项目文件被硬链接到多个位置，正常拼写的路径仍可用，但大小写/Unicode 别名路径不可用。

## 建议下一步

1. 确认旧版在同等硬链接 + 别名输入下的行为，判断这是兼容缺口还是可接受的安全限制。
2. 若接受限制，在 `ui` 增加稳定错误码对应的说明，并在模块规格中写明；若必须支持，评估受控平台原语或要求用户使用磁盘拼写。
3. 增加测试覆盖硬链接的精确拼写、别名拼写、读写和删除。
4. 收口条件：测试和文档一致，用户路径能给出可恢复的错误或明确拒绝。

## 相关

- [workspace 模块规格](../docs/migration/modules/workspace.md)
- [workspace 施工单](../docs/migration/tasks/workspace.md)
- [平台名称解析](../crates/workspace/src/platform.rs)
- [文件访问实现](../crates/workspace/src/files.rs)
