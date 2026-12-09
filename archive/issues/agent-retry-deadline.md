# 重试等待没有上限，插话唤醒后仍重发旧请求

模块：agent

## 来龙去脉

旧版重试由 Pi 驱动：单次等待受 `maxRetryDelayMs`（0.85.1 的 `settings-manager.js` 默认 60000）限制，超过就不再等待；只有排队的插话用户消息会唤醒退避（`master:apps/server/src/agent/runtime/requests.ts` 的 `wakeRetryForSteering`），随后 Pi 按含插话的最新上下文发起新请求。模块规格的[一轮对话](../../docs/migration/modules/agent.md#one-conversation-turn)第 6 条写明了原生版规则。

## 当前缺口

`crates/agent/src/runtime.rs` 的 `retry_wait` 把供应商给出的 `Retry-After` 原样作为等待时间，没有上限，一个很大的建议值会让运行挂起很久；它还会被任何队列变化（包括追加消息）唤醒，唤醒后 `model_turn` 带着等待前构造的同一个 `request` 继续重发，插话没有进入这次请求。

## 影响

限流的供应商可能让运行长时间无响应；用户在退避期间插话后，模型仍基于旧上下文回答，插话要到下一轮才被看到。

## 建议下一步

1. 在 [AG-5](../../docs/migration/tasks/remediation.md#ag-5) 给 `retry_wait` 加 60 秒上限（超过则不等待，返回该次错误），只让 `steering` 用户消息唤醒，唤醒后重建请求再发送。
2. 用可推进时钟与脚本模型覆盖 `Retry-After` 为 59、60、61 秒，`followUp` 不唤醒，`steering` 唤醒后请求包含插话。
3. 收口条件：`cargo test -p agent --locked --test retry deadline` 通过。

## 相关

- [agent 模块规格](../../docs/migration/modules/agent.md)
- [agent 施工单](../../docs/migration/tasks/agent.md)
- [修复施工单 AG-5](../../docs/migration/tasks/remediation.md#ag-5)
- [agent-retry-fragment-persistence](agent-retry-fragment-persistence.md)
