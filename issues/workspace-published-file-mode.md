# 写入接口缺 WriteOptions 与 owner_only，复制、导入和解包的发布模式没有统一测试

模块：workspace

## 来龙去脉

旧版 `writeAtomic` 默认文件权限为 `0600`。[workspace 模块规格](../docs/migration/modules/workspace.md#原子写)规定 Unix 上 `write`、`write_checked`、复制、素材导入和 ZIP 解包发布的文件均为 `0600`（覆盖既有文件后同样），可执行包例外；`WriteOptions::owner_only` 把“仅当前用户可访问”作为保证，Windows 无法保证时返回 `UnsupportedFilesystem`。`crates/workspace/src/files.rs` 的 `write_prepared` 以 `permissions.unwrap_or(0o600)` 创建临时文件再重命名发布，所以 `write` 与覆盖写已是 `0600`（覆盖不保留旧模式）；该内部 `permissions` 参数没有公开选项。

## 当前缺口

- 无 `WriteOptions` 与 `write_with_options`，设置、密钥和凭据文件无法声明 `owner_only`。
- 复制、导入、ZIP 解包发布后的最终模式，以及覆盖既有 `0644` 文件后变为 `0600`，没有测试断言。
- Windows 的 `owner_only` 实现与 ACL 校验未定（见规格“待定问题”）。

## 影响

设置、密钥和凭据调用方无法声明“仅当前用户”这一保证，Windows 上会静默继承目录 ACL；其他路径若与规格不一致会因缺测试而不被发现。

覆盖写不保留旧模式是规格行为，但有代价：经 `write` 或 `write_checked` 覆盖一个 `0755` 的脚本后可执行位丢失，覆盖一个 `0644` 的共享文件后其他用户或进程无法再读取。规格只为可执行包留了例外，用户在项目里自行维护的脚本和共享文件没有例外。是保留现状、按既有模式覆盖，还是为调用方提供保留模式的选项，需要在 [workspace 模块规格](../docs/migration/modules/workspace.md#原子写)层面决定，不能在实现里单方面改。

## 建议下一步

1. [WS-1](../docs/migration/tasks/remediation.md#ws-1) 声明 `WriteOptions`，[WS-2](../docs/migration/tasks/remediation.md#ws-2) 统一模式并实现 `owner_only`（Unix 实现，Windows 返回 `UnsupportedFilesystem`）。
2. 覆盖验收行“暂存名与权限”的权限部分。
3. 收口条件：`cargo test -p workspace --locked --test files --test archive` 在 macOS 与 Linux 通过；Windows 方案由所有者问题决定后另行验收。

## 相关

- [workspace 模块规格](../docs/migration/modules/workspace.md#原子写)
- [workspace 施工单](../docs/migration/tasks/workspace.md)
- [修复施工单 WS-2](../docs/migration/tasks/remediation.md#ws-2)
- [files.rs](../crates/workspace/src/files.rs)
