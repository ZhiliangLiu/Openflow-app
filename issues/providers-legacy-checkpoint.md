# 完整旧检查点与旧任务恢复

模块：providers

## 来龙去脉

旧版 `MediaGenerationCheckpoint` 使用 camelCase 的 `providerData`、`assets`、`assetCount`、`files`（`master:apps/server/src/utils/media/generation.ts`）；新结构增加了 `version`、阶段、适配器身份、连接修订和过期时间。模块规格规定：无 `adapterIdentity` 的旧记录按空值读取并跳过身份比较，`remote_id` 可缺失，适配器可经 `legacy_task_data` 解析旧 `providerData`，旧 `media<sha>.bin` 由 `app` 在恢复前还原。

## 当前缺口

当前代码能读取旧资产的 camelCase 字段、缺少 `bytes` 的旧文件记录，并按数组顺序补齐旧资产索引；但缺少无 `adapterIdentity` 记录的恢复路径（现状在身份比较处被拒绝），没有 `legacy_task_data`，也没有用完整旧文件验证"原生任务记录 + 旧检查点"的恢复链路。`app` 的工作区租约、任务记录合并和产物挂接也还没有一起验收。

## 影响

旧项目里在途的媒体任务可能无法正确恢复，尤其是依赖旧供应商 `providerData`（如 Colab 的 `jobId + kind`）和部分已落盘文件的任务。

## 建议下一步

1. 先完成 [PRV-2](../docs/migration/tasks/remediation.md#prv-2) 的恢复语义（身份缺失与变化时仍可恢复、`legacy_task_data`）。
2. 按 [PRV-6](../docs/migration/tasks/remediation.md#prv-6) 把脱敏的旧 `MediaGenerationCheckpoint` 与任务记录放入 `crates/providers/tests/fixtures/legacy/`，覆盖完整产物、部分产物、URL 过期、身份变化和无远端标识。
3. `app` 的集成测试用同一批夹具验证租约、任务记录合并和产物挂接。
4. 收口条件：`cargo test -p providers --locked --test legacy_checkpoint` 通过，`app` 集成测试在同一夹具上通过。

## 相关

- [providers 模块规格](../docs/migration/modules/providers.md)
- [providers 施工单](../docs/migration/tasks/providers.md)
- [修复施工单 PRV-2](../docs/migration/tasks/remediation.md#prv-2)
- [修复施工单 PRV-6](../docs/migration/tasks/remediation.md#prv-6)
- [providers-recovery-semantics](../archive/issues/providers-recovery-semantics.md)
