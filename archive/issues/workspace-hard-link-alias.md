# 同一 inode 多硬链接的别名拼写返回 UnsupportedFilesystem 而非 AmbiguousAlias

模块：workspace

## 来龙去脉

为避免 `unsafe` 和平台 FFI，`workspace` 通过父目录枚举和 `(device, inode)` 身份匹配取得磁盘真实名称（`crates/workspace/src/platform.rs` 的 `actual_name_for_identity`）。大小写和 Unicode 别名映射到磁盘名称；同一 inode 有多个硬链接且请求名称不是磁盘拼写时，无法确定对应目录项。[并发](../../docs/migration/modules/workspace.md#concurrency)一节接受这一限制：返回稳定码 `workspace.ambiguous_alias`，`app` 用 `list` 返回的磁盘拼写重试。

## 当前缺口

- 该情形目前返回 `WorkspaceError::UnsupportedFilesystem`（`platform.rs` 的 `candidate.is_some()` 分支），没有 `AmbiguousAlias` 变体和 `workspace.ambiguous_alias` 码。
- 没有测试覆盖硬链接的精确拼写（成功）、别名拼写（`AmbiguousAlias`）以及读、写、复制、删除。
- `ui` 文案键 `error.workspace.ambiguous_alias` 尚未登记。

## 影响

使用硬链接的用户通过别名拼写打开或保存时得到“文件系统不支持”这类误导性提示，`app` 无法据此区分并自动重试；磁盘拼写的路径不受影响。

## 建议下一步

1. 在 `error.rs` 增加 `AmbiguousAlias`（由 [WS-1](../../docs/migration/tasks/remediation.md#ws-1) 声明），在 `platform.rs` 把多候选情形改为返回它（[WS-6](../../docs/migration/tasks/remediation.md#ws-6)）。
2. 增加测试：硬链接精确拼写成功，别名拼写返回 `AmbiguousAlias`，覆盖读、写、复制、删除。
3. `app` 与 `ui` 的重试和文案由对应模块的施工单承接。
4. 收口条件：`cargo test -p workspace --locked --test paths --test files` 通过，错误码表与模块规格一致。

## 相关

- [workspace 模块规格](../../docs/migration/modules/workspace.md#concurrency)
- [workspace 施工单](../../docs/migration/tasks/workspace.md)
- [修复施工单 WS-6](../../docs/migration/tasks/remediation.md#ws-6)
- [平台名称解析](../../crates/workspace/src/platform.rs)
- [文件访问实现](../../crates/workspace/src/files.rs)
