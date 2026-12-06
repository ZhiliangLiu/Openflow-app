# workspace 缺少可执行包暂存与目录树检查

模块：workspace

## 来龙去脉

T7 要求在现有项目归档之外增加可执行包发布策略：`Workspace::stage_executable_archive` 和 `Workspace::inspect_executable_archive`，并由 `crates/workspace/src/contracts.rs` 导出相关值。`connectors` 的 MCPB 安装计划和 `McpBundleTreeDigest` 依赖这套发布证据，但 `crates/workspace/src/archive.rs` 目前只有项目归档暂存。

## 当前缺口

- 没有 `stage_executable_archive`：不能校验、写入并独占发布可执行包目录，也没有 0700/0600/可执行位策略。
- 没有 `inspect_executable_archive`：不能返回目录身份和排序后的 `(相对路径, 文件 SHA-256, 可执行位)`。
- 没有删除时的目录身份比对和替换检测。
- 没有对应的权限、树内容替换、路径复用、取消和原项目解包回归测试。

## 影响

MCPB 安装无法发布或验证完整文件树，卸载无法安全确认目录身份；影响 MCPB 功能，不影响普通项目归档。

## 建议下一步

1. 在 `crates/workspace/src/archive.rs` 实现两个异步方法，复用 `StagedProject::publish` 和现有 ZIP 暂存。
2. 在 `crates/workspace/src/contracts.rs` 导出 `ArchiveTreeInspection` 等公开值。
3. 覆盖拒绝归档外、目录、链接、重解析点、大小写重复执行条目，以及发布后树替换和删除身份冲突。
4. 收口条件：`cargo test -p workspace --locked --lib archive` 通过，`connectors` 的 MCPB 发布/删除集成测试通过。

## 相关

- [connectors 模块规格](../docs/migration/modules/connectors.md#mcpb-本地服务器包)
- [connectors 施工单](../docs/migration/tasks/connectors.md#t7-应用装配与无界面验收)
- [workspace 模块规格](../docs/migration/modules/workspace.md)
- `crates/workspace/src/archive.rs`
