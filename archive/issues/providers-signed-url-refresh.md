# 签名产物 URL 过期后的刷新

模块：providers

## 来龙去脉

Seedream 5.5 同步出图返回的图片 URL 有效期约 24 小时，Seedance 2.5 查询结果的视频 URL 同样只有 24 小时，任务 ID 则有 7 天。检查点会保存签名 URL 和过期时间；恢复时优先使用已保存的产物地址。模块规格的[下载](../../docs/migration/modules/providers.md#download)一节规定：401、403、404、410 视为地址过期，检查点有 `provider_data` 时经恢复端口刷新一次，没有远端 ID 的同步结果返回 `ResultUnknown`。旧版同样只刷新一次（`master:apps/server/src/utils/media/generation.ts`）。

## 当前缺口

`crates/providers/src/media.rs` 的下载在失败时直接报错，不识别过期状态，也不会用检查点里的远端任务 ID 重新查询并刷新地址；`MediaTimeouts.download` 也未被使用。

## 影响

应用重启或网络中断超过 URL 有效期后，即使 Seedance 远端任务仍可查询，恢复也会失败。Seedream 同步任务没有远端任务 ID，过期后只能重新生成；部分下载后过期则已有文件仍然可用。

## 建议下一步

1. 在 [PRV-2](../../docs/migration/tasks/remediation.md#prv-2) 实现下载错误分类与一次刷新：按原索引替换地址、数量变化即中止、保留已发布文件与已验证索引。
2. 用 `wiremock` 覆盖：过期后刷新成功、刷新后数量变化、没有远端 ID 返回 `ResultUnknown`、同一任务只刷新一次。
3. 收口条件：`cargo test -p providers --locked --test media_download` 通过。

## 相关

- [providers 模块规格](../../docs/migration/modules/providers.md)
- [providers 施工单](../../docs/migration/tasks/providers.md)
- [修复施工单 PRV-2](../../docs/migration/tasks/remediation.md#prv-2)
- [providers-download-validation](providers-download-validation.md)
