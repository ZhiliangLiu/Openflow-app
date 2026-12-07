# 运行收尾与队列交接不保证已受理的插话和追加消息被投递或保留

模块：agent

## 来龙去脉

旧版运行由 `@earendil-works/pi-agent-core` 0.85.1 的回合循环驱动（`master:apps/server/package.json`，循环在该包的 `dist/agent-loop.js`）：每轮结束后重新读取插话队列，只要还有插话就继续请求模型，之后才取追加消息，都没有时运行才结束。[agent 模块规格](../docs/migration/modules/agent.md#队列与取消)规定运行中的新消息进入 `steering` 或 `followUp`：`steering` 在下一次模型请求前注入，`followUp` 在当前循环原本将结束时提交；取消后未取出的消息由会话保留，调用方仍可按原运行 ID 取回。

当前 `crates/agent/src/runtime.rs` 的实现把“受理消息”和“运行是否还会取队列”分开判断：

- `AgentRuntime::send` 只要 `SessionState::active_run_id` 有值就把消息放进 `QueueState` 并返回 `SendOutcome::Queued`，同时发出 `AgentEvent::Accepted`。
- `run_loop` 每轮开头调用 `drain_queue(.., DeliveryMode::Steer, ..)`；模型以 `FinishReason::Stop` 收尾后只调用 `drain_queue(.., DeliveryMode::FollowUp, ..)`，没有追加消息就返回 `RunOutcome::Completed`。
- `start_prepared` 在 `execute_run` 返回后才调用 `RunControl::finish`，`finish` 先发布 `AgentEvent::Done`，再调用 `SessionState::clear_active`。
- `drain_queue` 在一次加锁内把全部插话项移出 `QueueState`、递增修订并发布 `AgentEvent::Queue`，然后逐条调用 `append_user`。

这几处在拆分 `runtime.rs` 时按单线程顺序编写，没有针对运行收尾与并发 `send` 的交错写测试；现有 `crates/agent/tests/runtime.rs` 的 `queue_edit_and_stop_cancel_active_run` 和 `crates/agent/tests/retry.rs` 的插话用例都只覆盖运行仍在请求或退避中的情形。

## 当前缺口

- **最后一轮的插话不投递。** 模型流式输出最后一轮回答时送达的 `DeliveryMode::Steer` 消息留在 `QueueState::steering`；回合以 `FinishReason::Stop` 结束后 `run_loop` 只取 `follow_up`，运行直接 `Completed`。
- **收尾窗口内受理的消息不投递。** 从 `run_loop` 最后一次 `drain_queue` 返回 `None`，到 `RunControl::finish` 调用 `clear_active` 之间，`active_run_id` 仍指向正在收尾的运行。此时带 `delivery` 的 `send` 返回 `Queued`、发出 `Accepted`，消息进入一个不会再取队列的运行；不带 `delivery` 的 `send` 返回 `AgentError::RunActive`。`finish` 先发 `Done` 再清活动运行，订阅者收到 `Done` 立即发送也会落入这个窗口。
- **队列项先移出后写入。** `drain_queue` 中某条 `append_user` 失败时直接返回错误，运行以 `RunOutcome::Failed` 结束；这一条和之后尚未写入的插话已经从 `QueueState` 移除，也没有写进会话。
- 上面三种情况中滞留在 `QueueState` 的消息，下一次运行第一次受理排队消息时会因 `queue.run_id` 不同被 `send` 清空，界面只收到新的 `AgentEvent::Queue`。

## 影响

用户在回答末尾插话、在运行收尾瞬间发送消息，或在会话写入失败时排着队的消息，界面已显示“已受理”，但模型永远看不到。前两种情况消息还在队列里，空闲时可用 `QueueCommand::Take` 取回，但不会自动投递，下一次运行受理新消息时被静默清空；第三种情况消息正文直接丢失，无法取回。收到 `Done` 后立即发送的调用方还可能偶发 `RunActive`。没有重复付费风险。

## 建议下一步

1. 归属 `agent`，在 [AGX-9](../docs/migration/tasks/agent.md#agx-9-回合循环与运行时) 实现队列与 Thread 输入注入点时一并修复；如果在 AGX-9 之前修改现有 `crates/agent/src/runtime.rs`，新增测试按 AGX-9 第 3 步随实现迁移，断言保持不变。
2. 回合原本将结束时先检查 `steering`，有插话就注入并继续请求模型，与旧版循环和 Codex 回合“有待处理输入就继续”的行为一致；之后才取 `followUp`。
3. 把“队列已空、运行不再取消息”的判定与关闭队列放进同一次 `QueueState` 加锁：关闭后 `send` 不再把消息排进该运行，而是按无活动运行处理或返回可重试的错误；`RunControl::finish` 先清除活动运行再发布 `Done`，保证订阅者看到 `Done` 时可以立即发送。
4. `drain_queue` 只移出已经成功写入会话的项：逐条写入成功后再出队，或者失败时把未写入的项按原顺序放回队首、递增修订并发布 `AgentEvent::Queue`，让调用方能按原运行 ID 取回，与规格对取消的保留语义一致。
5. 收口条件：`cargo test -p agent --locked --test runtime --test retry` 通过，并新增回归用例：`steering_during_final_answer_starts_another_request`（脚本模型最后一轮输出期间插话，断言下一次请求包含该消息且运行在其后才 `Completed`）；`send_racing_run_completion_is_delivered_or_rejected`（在最后一次取队列与 `Done` 之间注入 `send`，断言消息要么在本运行内写入会话，要么得到可重试的错误或新运行，不出现被受理却未投递）；`steering_kept_when_append_fails`（会话存储在第一条插话写入时失败，断言所有未写入的插话仍可通过 `QueueCommand::Take` 取回）。

## 相关

- [agent 模块规格：队列与取消](../docs/migration/modules/agent.md#队列与取消)
- [agent 模块规格：一轮对话](../docs/migration/modules/agent.md#一轮对话)
- [agent 施工单 AGX-9](../docs/migration/tasks/agent.md#agx-9-回合循环与运行时)
- [运行快照与事件重订阅缺并发用例](agent-event-resubscribe-coverage.md)
- `crates/agent/src/runtime.rs`
- `crates/agent/tests/runtime.rs`
