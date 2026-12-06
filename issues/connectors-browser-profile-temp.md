# 浏览器资料目录不在私有临时根下原子创建

模块：connectors

## 来龙去脉

规格要求浏览器资料目录位于 `workspace` 的私有临时根（0700，启动时清扫），并以仅所有者权限原子创建。`crates/connectors/src/browser.rs` 的 `launch` 在注入的 `profile_root` 下用 `create_dir_all` 创建 `openflow-browser-<uuid>`，之后才在 Unix 上 `set_permissions(0o700)`；崩溃遗留的目录没有清扫。

## 当前缺口

- 创建与收紧权限之间存在窗口，目录以默认 umask 创建。
- `app` 没有把 `workspace` 私有临时根注入 `with_profile_root`，遗留目录没有清扫路径。
- Windows 没有对资料目录 ACL 的核对。

## 影响

同机其他用户在窗口内可读取资料目录中的 Cookie 与会话存储；崩溃后遗留的资料目录长期留在磁盘上。影响限于浏览器功能。

## 建议下一步

1. 在 `browser.rs` 用 `DirBuilder` 以 0700 原子创建每进程目录并核对结果，由 [remediation `CN-7`](../docs/migration/tasks/remediation.md#cn-7) 施工；`app` 注入私有临时根由 [`APP-8`](../docs/migration/tasks/remediation.md#app-8) 施工，清扫由 `workspace` 实现。
2. 收口条件：`cargo test -p connectors --locked --test browser profile_directory_is_private` 在 Unix 断言创建时权限即为 0700。

## 相关

- [connectors 模块规格](../docs/migration/modules/connectors.md#浏览器契约)
- [connectors 施工单](../docs/migration/tasks/connectors.md#t5-浏览器工具与实时画面)
- [remediation CN-7](../docs/migration/tasks/remediation.md#cn-7)
- [workspace 模块规格](../docs/migration/modules/workspace.md)
- `crates/connectors/src/browser.rs`
