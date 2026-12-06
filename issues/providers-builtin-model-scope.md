# 首批内置供应商的模型范围

模块：providers

## 来龙去脉

首批只实现一个 `volcengine` 供应商，默认模型为 Seedance 2.5 和 Seedream 5.5，允许通过设置覆盖模型 ID 或 Endpoint ID。没有内置 Seedance 2.0、Seedream 5.0/4.0，也没有报价、余额或更新检查。

## 影响

旧项目如果使用其他模型 ID，需要用户手动覆盖；没有对应模型能力字段时，界面可能只显示默认型号。报价和余额对火山不可用。

## 建议下一步

由项目所有者确认实际开通的模型和 Endpoint 清单，再决定是否补充默认模型条目。保持模型清单可覆盖，避免把某个账号的 Endpoint ID 写死。

## 相关

- [providers 模块规格](../docs/migration/modules/providers.md)
- [providers 施工单](../docs/migration/tasks/providers.md)
