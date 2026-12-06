# 旧 TypeScript 供应商的清单与迁移入口

模块：providers

## 来龙去脉

旧版媒体供应商是数据目录里的 `.ts` 源码，由 JS VM 加载（`master:apps/server/src/utils/media/provider.ts`）；新应用不运行 JS，也没有 TS 解析器，`checkForUpdates`/`updateVendor` 已从契约删除。模块规格规定旧 TS 只做清单（文件名、供应商 ID、SHA-256、配置键）；不复用其中的模型与表单，用户为每个 ID 选定新的适配来源，旧文件保留，逐文件确认后才删除。

## 当前缺口

`app` 没有旧供应商清单与迁移入口：没有列出有效文件名、ID、SHA-256 和 `settings.mediaProviderConfigs.<id>` 配置键，没有按 ID 选定内置、模板或 Wasm 来源的界面，也没有"逐文件确认后删除"的流程。`ProviderRegistry` 对同一 ID 的冲突已返回 `InvalidConfig`，但没有针对"每个 ID 只有一个活动来源"的迁移用例测试。

## 影响

未迁移的自定义供应商在新应用中不可用；旧的在线更新检查没有替代流程；用户侧缺少迁移入口和"保留原文件"的确认界面。

## 建议下一步

1. `app` 实现清单（不读取、不执行源码），并提供按 ID 选择来源与逐文件删除确认的界面。
2. 按 [PRV-6](../docs/migration/tasks/remediation.md#prv-6) 在 `providers` 增加单活动来源的注册测试。
3. 收口条件：`cargo test -p providers --locked --test legacy_checkpoint` 中的单活动来源用例通过；`app` 的清单测试对包含 TS 源码的夹具目录得到文件名、ID、SHA-256 和配置键，且不执行任何脚本。

## 相关

- [providers 模块规格](../docs/migration/modules/providers.md)
- [providers 施工单](../docs/migration/tasks/providers.md)
- [修复施工单 PRV-6](../docs/migration/tasks/remediation.md#prv-6)
- [app 模块规格](../docs/migration/modules/app.md)
