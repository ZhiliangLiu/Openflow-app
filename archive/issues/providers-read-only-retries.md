# 只读请求的瞬时失败重试

模块：providers

## 来龙去脉

模块规格规定报价、余额、文本模型列表等只读操作对临时网络错误、429 和 5xx 最多重试两次；每次操作有总期限（模型列表 30 秒、报价 8 秒、余额 20 秒，对应 `master:apps/server/src/utils/ai/models.ts` 与 `utils/media/billing.ts`），`Retry-After` 以剩余期限为上限，取消随时终止。

## 当前缺口

只读路径没有统一重试：`text.rs` 的 `list_models` 只发一次带 30 秒超时的请求，模板与内置适配器的报价、余额也各自发起一次 HTTP 请求；没有共享的期限与 `Retry-After` 处理。

## 影响

网络抖动或供应商短时限流会直接显示为失败，价格提醒和余额查询的可用性低于旧版。

## 建议下一步

1. [PRV-1](../../docs/migration/tasks/remediation.md#prv-1) 新增共享的只读重试辅助 `src/readonly.rs`：退避起点、两次重试、总期限、`Retry-After` 不超过剩余期限、取消。
2. [PRV-3](../../docs/migration/tasks/remediation.md#prv-3) 接入 `list_models`，[PRV-4](../../docs/migration/tasks/remediation.md#prv-4) 接入模板报价与余额。
3. 用 `wiremock` 覆盖一次成功、两次后成功、期限耗尽、取消、持续 5xx 和 `Retry-After` 超出期限。
4. 收口条件：`cargo test -p providers --locked` 中上述用例通过。

## 相关

- [providers 模块规格](../../docs/migration/modules/providers.md)
- [providers 施工单](../../docs/migration/tasks/providers.md)
- [修复施工单 PRV-1](../../docs/migration/tasks/remediation.md#prv-1)
- [修复施工单 PRV-3](../../docs/migration/tasks/remediation.md#prv-3)
- [修复施工单 PRV-4](../../docs/migration/tasks/remediation.md#prv-4)
