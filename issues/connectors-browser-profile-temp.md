# 浏览器资料目录的遗留清扫未接入，删除失败只记日志，Windows 未核对 ACL

模块：connectors

## 来龙去脉

规格要求浏览器资料目录位于 `workspace` 的私有临时根（0700，启动时清扫），并以仅所有者权限原子创建；`connectors` 不依赖 `workspace`，只通过 `BrowserOptions::with_profile_root` 接收由 `app` 注入的目录，在其下自行创建和删除每进程资料目录，进程退出或回收时删除，崩溃遗留由 `workspace` 启动清扫。

当前实现：

- 创建：`crates/connectors/src/browser.rs` 的 `create_profile_directory` 在注入根下用 `DirBuilder`（Unix 上 `mode(0o700)`）原子创建 `openflow-browser-<uuid>`，再由 `profile_directory_is_private` 核对类型与权限；`crates/connectors/tests/browser.rs` 的 `profile_directory_is_private` 覆盖了这一点。
- 注入：`crates/app/src/adapters/browser_view.rs` 用 `PrivateTemporaryRoot::create_directory("connector-browser")` 创建目录并传给 `with_profile_root`。
- 删除有两条路径，都按路径操作，不经过 `workspace` 的句柄相对删除：
  - 创建后核对失败时，`create_profile_directory` 在异步的 `launch` 中同步调用 `std::fs::remove_dir_all`。
  - 启动失败、`discard_process` 以及回收进程时，`remove_profile_directory` 调用 `tokio::fs::remove_dir_all`。
  - 两者失败时都只记一条 `debug` 日志，不重试，也不向调用方报告。

## 当前缺口

- `app` 没有在启动时调用 `PrivateTemporaryRoot::sweep_abandoned`（`crates/app/src` 中没有调用点），崩溃遗留和删除失败留下的资料目录没有清扫路径。
- 资料目录删除失败只有 `debug` 日志，默认日志级别下不可见，也没有在后续回收或退出时再试。
- Windows 上 `profile_directory_is_private` 恒为真，没有核对资料目录 ACL。

## 影响

资料目录中保存了隔离浏览器会话的 Cookie 与站点存储。每进程目录删除失败时，要等 `app` 移除外层 `connector-browser-*` 目录时才一并清除；应用崩溃或外层清理也失败时，这些目录会长期留在数据目录的 `tmp/` 下，直到用户手动清理；目录本身仍是 0700，同机其他用户无法读取。Windows 上资料目录沿用父目录继承的 ACL，没有核对。影响限于浏览器功能。

## 建议下一步

1. `app` 在启动时对私有临时根调用一次 `sweep_abandoned`，退出时对仍持有的 `PrivateTemporaryDirectory` 调用 `remove`，由 [remediation `APP-8`](../docs/migration/tasks/remediation.md#app-8) 施工。
2. `connectors` 把资料目录删除失败提升为 `warn`，记录阶段与稳定码、不记录路径；`create_profile_directory` 的清理改为不在异步上下文中同步阻塞（交给 `tokio::fs` 或阻塞线程池）。
3. Windows 的 ACL 核对随 [`workspace` 的 `owner_only` 方案](workspace-published-file-mode.md) 决定后实现。
4. 收口条件：`cargo test -p connectors --locked --test browser profile_directory_is_private` 继续通过；`app` 新增 `startup_sweeps_abandoned_browser_profiles`，在 `cargo test -p app --locked --test startup` 中断言崩溃遗留的 `connector-browser-*` 目录在下次启动后被删除。

## 相关

- [connectors 模块规格](../docs/migration/modules/connectors.md#浏览器契约)
- [connectors 施工单](../docs/migration/tasks/connectors.md#t5-浏览器工具与实时画面)
- [remediation CN-7](../docs/migration/tasks/remediation.md#cn-7)
- [remediation APP-8](../docs/migration/tasks/remediation.md#app-8)
- [workspace 模块规格：数据目录、素材库与私有临时根](../docs/migration/modules/workspace.md#数据目录素材库与私有临时根)
- `crates/connectors/src/browser.rs`
- `crates/app/src/adapters/browser_view.rs`
