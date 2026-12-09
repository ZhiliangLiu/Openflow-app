# 媒体任务的恢复与检查点保存失败语义不一致

模块：providers

## 来龙去脉

旧版把任务检查点交给宿主保存，恢复时不重复提交（`master:apps/server/src/utils/media/generation.ts`、`tasks.ts`）。模块规格的[恢复](../../docs/migration/modules/providers.md#recovery)一节规定：`Prepared` 且无远端 ID 的任务按结果未知处理；身份或连接修订变化只禁止重新提交，不阻止用已保存资源或远端 ID 恢复；缺少 `adapterIdentity` 的旧记录可恢复；保存失败按时机只有三种处理；资源列表混有字节时不写 `assets`；`ProviderTaskData.remote_id` 可为空。

## 当前缺口

`crates/providers/src/media.rs` 与规格不一致，具体为：

- `resume` 对阶段为 `Prepared` 且无资产的检查点返回 `NotSubmitted`，没有远端 ID 的提交可能已经到达供应商，这会让宿主误判为可安全重试而重复付费；
- `resume` 在 `adapter_identity` 或 `connection_revision` 不同时直接返回 `InvalidConfig`，已保存资源和远端 ID 因此不可用；旧检查点没有 `adapterIdentity` 时同样被拒；
- 三种保存失败的处理互不一致：同步结果保存失败只记 `warn` 并继续，接单后保存失败会尝试远端取消，`Prepared` 保存失败走另一条路径；没有向宿主暴露持久化失败的进度码；
- 结果到达后的下载失败按普通失败终态收尾，而不是 `ResultUnknown`；
- 结果混有 URL 与字节时仍把 URL 写入 `assets`，恢复时会丢失字节项；
- `ProviderTaskData.remote_id` 是必填 `String`，没有远端 ID 的适配器（同步结果）无法表达；
- `TaskCheckpointSink` 没有字段所有权与合并规则，宿主写入的 `files` 可能被后续保存覆盖；
- 没有 `legacy_task_data`，旧 `providerData` 无法交给适配器解析。

## 影响

进程在提交途中崩溃后，用户可能被引导重复提交并重复付费；更换密钥或升级适配器后，已产出的结果无法找回；接单后保存失败时会取消用户已付费的远端任务。

## 建议下一步

1. [PRV-1](../../docs/migration/tasks/remediation.md#prv-1) 先落契约：`remote_id` 改为 `Option`、`legacy_task_data`、保存失败进度码、`TaskCheckpointSink` 的合并语义说明。
2. [PRV-2](../../docs/migration/tasks/remediation.md#prv-2) 实现恢复状态机：`Prepared` 无远端 ID 返回 `ResultUnknown`；身份变化与缺失时仍可恢复；三种保存失败按规格表处理；下载失败返回 `ResultUnknown`；混有字节不写 `assets`。
3. 在 `tests/media_recovery.rs` 为上述每一项增加用例。
4. 收口条件：`cargo test -p providers --locked --test media_recovery` 通过。

## 相关

- [providers 模块规格](../../docs/migration/modules/providers.md)
- [providers 施工单](../../docs/migration/tasks/providers.md)
- [修复施工单 PRV-1](../../docs/migration/tasks/remediation.md#prv-1)
- [修复施工单 PRV-2](../../docs/migration/tasks/remediation.md#prv-2)
- [providers-legacy-checkpoint](../../issues/providers-legacy-checkpoint.md)
- [providers-signed-url-refresh](providers-signed-url-refresh.md)
