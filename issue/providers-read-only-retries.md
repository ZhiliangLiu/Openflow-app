# 只读请求的瞬时失败重试

模块：providers

## 来龙去脉

模块规格要求报价、余额、文本模型列表等只读操作对临时网络错误、429 和 5xx 最多重试两次，并受总超时与取消约束。当前只读路径没有统一重试；模板与内置适配器各自发起一次 HTTP 请求。

## 影响

网络抖动或供应商短时限流会直接显示为失败，价格提醒和余额查询的可用性低于旧版。

## 建议下一步

抽一个共享的只读重试辅助：指数退避，最多两次，尊重 `CancellationToken` 和操作截止时间；429 优先使用 `Retry-After`。用 `wiremock` 覆盖一次成功、两次后成功、超时、取消和持续 5xx。

## 相关

- [providers 模块规格](../docs/migration/modules/providers.md)
- [providers 施工单](../docs/migration/tasks/providers.md)
