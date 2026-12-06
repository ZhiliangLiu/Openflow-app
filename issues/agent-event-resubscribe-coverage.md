# 快照与事件重订阅没有并发用例

模块：agent

## 来龙去脉

旧版 `master:apps/web/src/components/agent/replyStream.ts` 依赖增量事件恢复界面；当前 `AgentRuntime::subscribe` 先注册广播接收器再构建 `SessionSnapshot`，`EventStream` 用快照序号丢弃重复事件，落后时返回 `ResyncRequired`。当前测试只覆盖线性运行和完成后订阅，没有覆盖快照建立时并发产生增量、慢订阅者掉队、在途提问和终态保留。

## 当前缺口

- 没有测试“快照建立期间产生事件”时既不丢增量也不重复。
- 没有测试广播通道满后的 `ResyncRequired` 和重新订阅。
- 没有测试在途 assistant 的 `streaming` 消息、待答提问和 `Done` 终态在快照中的一致性。
- 没有把新快照加后续事件还原出的界面状态与持久会话对照。

## 影响

UI 可能在重订阅时重复显示文本、漏掉最终增量或丢失终态；慢消费者可能一直收到 `ResyncRequired` 而无法恢复到一致快照。当前回归无法发现这些时序问题。

## 建议下一步

1. 按 [AG-12](../docs/migration/tasks/remediation.md#ag-12) 在 `crates/agent/tests/resubscribe.rs` 用阻塞模型和可控广播容量构造快照与增量并发，断言序号单调、无重复块。
2. 让订阅者暂停后继续，断言收到一次 `ResyncRequired` 并结束，再用新快照恢复。
3. 覆盖工具提问挂起、取消、失败终态和子 Agent 事件转发。
4. 收口条件：`cargo test -p agent --locked --test resubscribe` 通过，并断言最终快照与持久 JSONL 的投影一致。

## 相关

- [agent 模块规格](../docs/migration/modules/agent.md)
- [agent 施工单](../docs/migration/tasks/agent.md)
- [修复施工单 AG-12](../docs/migration/tasks/remediation.md#ag-12)
- `crates/agent/src/runtime.rs`
