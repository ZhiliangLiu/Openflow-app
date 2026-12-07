# 生成速度统计缺少真实解码时长

模块：agent

## 来龙去脉

旧版 `master:apps/server/src/agent/runtime/sessions.ts` 的 `getAgentStats` 读取 `openflowTiming { outputTokens, decodeMs }`，用首个文本增量到生成结束的时间计算 `tokensPerSecond`；`runtime/index.ts` 只在有首个内容增量时记录。

当前 `crates/agent` 的 `persist_assistant` 每轮固定追加 `openflowTiming`，但 `decodeMs` 始终为 0；`compute_stats` 因此不会产生 `tokens_per_second`。

## 当前缺口

- `model_turn` 没有记录首个文本/思考增量时间，也没有把流结束时间传入 `persist_assistant`。
- `openflowTiming` 的 `decodeMs` 恒为 0，`AgentStats::tokens_per_second` 恒为 `None`。
- 未覆盖取消、空输出和只有工具调用的轮次。

## 影响

UI 的 tokens/s 统计不可用，性能验收无法比较旧版；历史会话中的 timing 记录也不能反映真实生成速度。

## 建议下一步

1. 在 [AG-5](../../docs/migration/tasks/remediation.md#ag-5) 的 `consume_turn` 记录首个内容增量的单调时间，流结束时计算 `decode_ms` 与本轮输出 token。
2. 将 timing 传入 `persist_assistant`，仅在 `output > 0` 且 `decode_ms > 0` 时追加 `openflowTiming`；取消或空输出不写零时长记录；保留旧记录的读取和累加。
3. 用带可控时钟的脚本流覆盖首 token 延迟、长流、取消、空输出和只有工具调用的轮次。
4. 收口条件：`cargo test -p agent --locked --test retry timing` 通过，并断言快照 `tokens_per_second` 非空。

## 相关

- [agent 模块规格](../../docs/migration/modules/agent.md)
- [agent 施工单](../../docs/migration/tasks/agent.md)
- [修复施工单 AG-5](../../docs/migration/tasks/remediation.md#ag-5)
- `master:apps/server/src/agent/runtime/sessions.ts`
- `crates/agent/src/runtime.rs`
