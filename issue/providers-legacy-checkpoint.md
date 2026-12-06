# 完整旧检查点与旧任务恢复

模块：providers

## 来龙去脉

旧版 `MediaGenerationCheckpoint` 使用 camelCase 的 `providerData`、`assets`、`assetCount`、`files`；新结构增加了 `version`、阶段、适配器身份、连接修订和过期时间。当前代码能读取旧资产的 camelCase 字段、缺少 `bytes` 的旧文件记录，并在恢复时按数组顺序补齐旧资产索引；但还没有用完整旧文件验证 `app` 的“原生任务记录 + 旧检查点”恢复链路。

## 影响

旧项目里在途的媒体任务可能无法正确恢复，尤其是依赖旧供应商 `providerData`（如 Colab 的 `jobId + kind`）和部分已落盘文件的任务。`app` 的工作区租约、任务记录合并和产物挂接也还没有一起验收。

## 建议下一步

从真实旧数据复制一份脱敏的 `MediaGenerationCheckpoint` 和对应任务记录到 `app` 的 fixtures，覆盖完整产物、部分产物、URL 过期、供应商身份变化和无远端标识；由 `app` 集成测试验收，`providers` 只负责解析与恢复决策。

## 相关

- [providers 模块规格](../docs/migration/modules/providers.md)
- [providers 施工单](../docs/migration/tasks/providers.md)
