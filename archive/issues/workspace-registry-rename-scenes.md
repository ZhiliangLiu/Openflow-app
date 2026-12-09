# ProjectRegistry 缺改名和场景登记操作

模块：workspace

## 来龙去脉

旧版 `useWorkspaceStore` 提供 `renameProject`、`addScene`、`renameScene`、`removeScene`。[workspace 模块规格](../../docs/migration/modules/workspace.md#settings-file-and-project-list)定义 `ProjectRegistry::rename`、`scenes`、`register_scene`、`rename_scene`、`forget_scene` 与 `InvalidName`。`crates/workspace/src/settings.rs` 的 `ProjectRegistry` 只有登记、移除、移动和最近使用。

## 当前缺口

- 无改名（去首尾空白、空名称 `InvalidName`、未登记 `NotFound`、同步当前项目）。
- 无 `sceneList` 的读取、登记、改名与移除，且需保证各操作保留另一份列表与未知字段。

## 影响

`app` 无法实现项目改名和最近场景列表，只能绕过 `ProjectRegistry` 直接改设置，破坏统一的保序与修订校验。

## 建议下一步

1. [WS-7](../../docs/migration/tasks/remediation.md#ws-7) 实现，依赖 [WS-1](../../docs/migration/tasks/remediation.md#ws-1)。
2. 覆盖验收行“项目与场景登记”。
3. 收口条件：`cargo test -p workspace --locked --test settings` 通过。

## 相关

- [workspace 模块规格](../../docs/migration/modules/workspace.md#settings-file-and-project-list)
- [workspace 施工单](../../docs/migration/tasks/workspace.md)
- [修复施工单 WS-7](../../docs/migration/tasks/remediation.md#ws-7)
- [settings.rs](../../crates/workspace/src/settings.rs)
- 旧实现参考：`master:apps/web/src/stores/workspace.ts`
