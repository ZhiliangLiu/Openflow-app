# 签名产物 URL 过期后的刷新

模块：providers

## 来龙去脉

Seedream 5.5 同步出图返回的图片 URL 有效期约 24 小时，Seedance 2.5 查询结果的视频 URL 同样只有 24 小时，任务 ID 则有 7 天。检查点会保存签名 URL 和过期时间；恢复时优先使用已保存的产物地址。当前代码在下载失败时直接报错，不会用检查点里的远端任务 ID 重新查询并刷新地址。

## 影响

应用重启或网络中断超过 URL 有效期后，即使 Seedance 远端任务仍可查询，恢复也会失败。Seedream 同步任务没有远端任务 ID，过期后只能重新生成；部分下载后过期则已有文件仍然可用。

## 建议下一步

在产物下载返回 401、403、404、410 或已过期时，如果检查点有 `provider_data`，调用适配器恢复端口重新取回资源列表，按原索引刷新 URL，再继续下载。保留已发布文件和已验证索引；Seedream 这类没有远端 ID 的任务明确返回 `ResultUnknown` 或失败，不做静默重提。

## 相关

- [providers 模块规格](../docs/migration/modules/providers.md)
- [providers 施工单](../docs/migration/tasks/providers.md)
