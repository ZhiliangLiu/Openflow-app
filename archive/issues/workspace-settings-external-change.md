# SettingsStore 缺修订号查询、条件写入和外部修改监听

模块：workspace

## 来龙去脉

旧版 `conf` 每次读取都重读磁盘并监听外部修改。[workspace 模块规格](../../docs/migration/modules/workspace.md#settings-file-and-project-list)要求 `SettingsStore::revision`、`set_if(expected, …)`、`watch`（`SettingsWatcher`、`SettingsChange::{Reloaded, ReloadFailed}`）。`connectors` 的审批摘要与 `app` 的设置队列用 `set_if` 把观察到的修订和磁盘比较合成一次检查。当前 `settings.rs` 只有 `reload` 和 `set`，外部修改只在下一次写入时以 `Conflict` 暴露。

## 当前缺口

- 无 `revision`、`SettingsRevision`、`set_if`。
- 无设置文件监听与自动重载，损坏内容无 `ReloadFailed` 事件。
- `serde_json` 的 `preserve_order` 只靠其他 crate 的特性合并，单独构建 `workspace` 时键序可能不保。

## 影响

用户在外部编辑 `settings.json` 后界面看到旧值，直到写入冲突才发现；调用方无法做乐观并发检查。

## 建议下一步

1. [WS-1](../../docs/migration/tasks/remediation.md#ws-1) 在 `workspace` 清单为 `serde_json` 声明 `preserve_order`（`notify` 已在清单中），[WS-7](../../docs/migration/tasks/remediation.md#ws-7) 实现方法与监听。
2. 覆盖验收行“设置修订与外部修改”，包括单独构建下的键序。
3. 收口条件：`cargo test -p workspace --locked --test settings` 通过，`cargo tree -p workspace -e features -i serde_json` 显示 `preserve_order`。

## 相关

- [workspace 模块规格](../../docs/migration/modules/workspace.md#settings-file-and-project-list)
- [workspace 施工单](../../docs/migration/tasks/workspace.md)
- [修复施工单 WS-7](../../docs/migration/tasks/remediation.md#ws-7)
- [settings.rs](../../crates/workspace/src/settings.rs)
