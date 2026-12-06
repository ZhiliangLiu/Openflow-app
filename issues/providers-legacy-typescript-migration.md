# 旧 TypeScript 供应商的迁移与更新

模块：providers

## 来龙去脉

旧版媒体供应商是数据目录里的 `.ts` 源码，由 JS VM 加载；新应用不运行 JS，`checkForUpdates`/`updateVendor` 也已从契约删除。旧文件保留原样，迁移时必须为每个供应商 ID 明确选择内置 Rust、模板或 Wasm，并复用已配置的模型、表单和凭据。

## 影响

未迁移的自定义供应商在新应用中不可用；旧的在线更新检查没有替代流程；用户侧缺少迁移入口和“保留原文件”的确认界面。

## 建议下一步

由 `app` 提供供应商迁移盘点和导入界面，按 ID 记录旧文件、配置和迁移状态；`providers` 提供模板/Wasm 的注册与验证。不得执行旧脚本，删除旧文件必须由用户明确确认。

## 相关

- [providers 模块规格](../docs/migration/modules/providers.md)
- [providers 施工单](../docs/migration/tasks/providers.md)
