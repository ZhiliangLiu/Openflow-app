# workspace 缺数据目录、素材库、私有临时根和删除身份的公开接口

模块：workspace

## 来龙去脉

[workspace 模块规格](../../docs/migration/modules/workspace.md#data-directory-asset-library-and-private-temporary-root)定义：`WorkspaceRoot::open_or_create`、`Workspace::create_private_directory`、`open_directory_root`、`read_limited`、`list_page`（`DirectoryPageRequest`、`DirectoryCursor`、`StaleCursor`）、`PrivateTemporaryRoot`（含 `sweep_abandoned`）和 `prepare_deletion_expecting`。旧版的数据目录创建、全局素材库读写与分页检索、浏览器资料目录均由 `app` 与 `connectors` 依赖这些接口。`crates/workspace/src/` 现有的 `WorkspaceRoot::open` 要求目录已存在，没有分页枚举，也没有私有临时根。

## 当前缺口

- 无 `open_or_create`、`create_private_directory`、`open_directory_root`。
- 无 `read_limited`，素材 100 MiB 上限只能由调用方自行检查。
- 无 `list_page`：每页最多 50、扫描最多 2000、递归深度 64、绑定根与检索词的游标。
- 无 `PrivateTemporaryRoot`（`tmp/`、`.owner` 锁、启动清扫），浏览器资料目录没有可依赖的位置。
- 无 `prepare_deletion_expecting` 与 `DirectoryIdentity`。

## 影响

`app` 无法创建数据目录或打开素材库根；`connectors` 的浏览器资料目录没有私有根，旧进程残留目录无法安全清扫；素材浏览无法分页。

## 建议下一步

1. [WS-1](../../docs/migration/tasks/remediation.md#ws-1) 声明类型与错误，[WS-4](../../docs/migration/tasks/remediation.md#ws-4) 实现上述方法与测试。
2. 覆盖：逐级创建与权限 `0700`、链接拒绝、`read_limited` 两阶段上限、分页游标失效、两个进程并发时清扫不删对方持有锁的目录、强杀后可清除。
3. 收口条件：`cargo test -p workspace --locked --test directories --test private_temporary` 通过。

## 相关

- [workspace 模块规格](../../docs/migration/modules/workspace.md#data-directory-asset-library-and-private-temporary-root)
- [workspace 施工单](../../docs/migration/tasks/workspace.md)
- [修复施工单 WS-4](../../docs/migration/tasks/remediation.md#ws-4)
- [connectors 模块规格](../../docs/migration/modules/connectors.md)
