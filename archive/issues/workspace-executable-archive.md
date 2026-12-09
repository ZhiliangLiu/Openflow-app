# workspace 缺少可执行包暂存与目录树检查

模块：workspace

## 来龙去脉

`connectors` 的 MCPB 安装计划和 `McpBundleTreeDigest` 依赖 `workspace` 的可执行包发布证据：[workspace 模块规格](../../docs/migration/modules/workspace.md#executable-bundles)定义了 `Workspace::stage_executable_archive`、`Workspace::inspect_executable_archive`、`DirectoryIdentity` 与 `prepare_deletion_expecting`，权限策略为目录 0700、普通文件 0600、白名单文件 0700。`crates/workspace/src/archive.rs` 目前只有项目归档暂存。

## 当前缺口

- 没有 `stage_executable_archive`：不能校验、写入并独占发布可执行包目录，也没有 0700/0600/可执行位策略。
- 没有 `inspect_executable_archive`：不能返回目录身份和排序后的 `(相对路径, 文件 SHA-256, 可执行位)`。
- 没有 `prepare_deletion_expecting`：删除时无法用更早记录的目录身份比对并在替换时返回 `Conflict`。
- 没有对应的权限、树内容替换、路径复用、取消和原项目解包回归测试。

## 影响

MCPB 安装无法发布或验证完整文件树，卸载无法安全确认目录身份；影响 MCPB 功能，不影响普通项目归档。

## 建议下一步

1. 按 [可执行包](../../docs/migration/modules/workspace.md#executable-bundles) 在 `crates/workspace/src/archive.rs` 实现两个异步方法，在 `crates/workspace/src/operations.rs` 实现 `prepare_deletion_expecting`，类型由 [WS-1](../../docs/migration/tasks/remediation.md#ws-1) 先行声明，实施见 [WS-5](../../docs/migration/tasks/remediation.md#ws-5) 与 [WS-4](../../docs/migration/tasks/remediation.md#ws-4)。
2. 覆盖拒绝归档外、目录、链接、重解析点、大小写重复执行条目，以及发布后树替换和删除身份冲突。
3. 收口条件：`cargo test -p workspace --locked --test archive` 与 `cargo test -p workspace --locked --test operations` 通过，`connectors` 的 MCPB 发布与删除集成测试通过。

## 相关

- [workspace 模块规格](../../docs/migration/modules/workspace.md#executable-bundles)
- [workspace 施工单](../../docs/migration/tasks/workspace.md)
- [修复施工单 WS-5](../../docs/migration/tasks/remediation.md#ws-5)
- [connectors 模块规格](../../docs/migration/modules/connectors.md#mcpb-local-server-bundles)
- [connectors 施工单](../../docs/migration/tasks/connectors.md#t7-application-assembly-and-headless-acceptance)
- `crates/workspace/src/archive.rs`
