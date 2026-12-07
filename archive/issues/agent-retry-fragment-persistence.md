# 重试失败片段没有持久化与抑制记录

模块：agent

## 来龙去脉

旧版 `master:apps/server/src/agent/runtime/requests.ts` 在 `auto_retry_start` 时找到失败的 assistant 消息，真正开始下一次生成时写入 `openflowRetriedMessage { messageId }`，历史投影据此隐藏失败片段，原始记录与用量仍保留。

当前 `crates/agent` 的 `RuntimeInner::model_turn` 会发出 `AgentEvent::Retry` 并清空未提交的流式增量，但没有把失败片段持久化为 assistant 消息，也不会在重试成功时写入 `openflowRetriedMessage`。

## 当前缺口

- 流中断或重试前产生的部分文本、思考、工具调用和用量不会落盘。
- `project_messages` 已读取 `openflowRetriedMessage`，但运行时没有写入路径。
- 重试后的会话无法区分“失败片段被替换”和“从未产生内容”。

## 影响

用户取消或网络失败后重试，界面可能丢失失败前的可见内容或统计；重开会话时无法还原旧版的重试历史。若后续实现失败片段归档而没有抑制记录，历史投影可能重复显示失败内容。

## 建议下一步

1. 在 [AG-5](../../docs/migration/tasks/remediation.md#ag-5) 的 `consume_turn` 返回可恢复的流错误时保留已收集的 `Turn`，用 `append_message_map` 持久化带 `stopReason: "error"` 的 assistant 消息和用量。
2. 在下一次尝试的首个事件到来时追加 `openflowRetriedMessage { messageId }`，只抑制该失败片段；退避中收到插话时的行为见 [agent-retry-deadline](agent-retry-deadline.md)。
3. 用脚本模型覆盖首事件失败、中途失败、退避中取消、重试成功；取消时保留已提交记录。
4. 收口条件：`cargo test -p agent --locked --test retry` 通过，并断言重开快照不显示被抑制片段。

## 相关

- [agent 模块规格](../../docs/migration/modules/agent.md)
- [agent 施工单](../../docs/migration/tasks/agent.md)
- [修复施工单 AG-5](../../docs/migration/tasks/remediation.md#ag-5)
- `master:apps/server/src/agent/runtime/requests.ts`
- `crates/agent/src/runtime.rs`
