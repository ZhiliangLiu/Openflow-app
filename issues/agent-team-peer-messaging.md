# 团队同伴消息与补充输入尚未接入

模块：agent

## 来龙去脉

旧版在 `master:apps/server/src/agent/runtime/agentTeam.ts`、`master:apps/server/src/agent/tools/agentTeam.ts` 和 `master:apps/server/src/agent/runtime/sessions.ts` 中实现团队成员列举、同伴消息、`agentMessage` 持久化和 `hasPendingAgentQuestion`。子 Agent 等待用户回答时，父会话通过 `inputRequired` 暂停后续派发。

当前 `crates/agent` 已提供 `TeamCatalog` 端口、`subAgent` 工具、`report` 工具、`openflowSubAgent`/`openflowSubAgentInfo` 和子事件转发；`runtime.rs` 尚未注册 `listAgents`、`sendAgentMessage`，也没有写入 `agentMessage` 或设置 `inputRequired`。

## 当前缺口

- `AgentRuntime::run_tools` 只注册 `exit_plan_mode`、`getGoal`、`updateGoal`、`subAgent`、`report`，没有团队通讯工具。
- `AgentEvent::PeerMessage` 从未产生；`agentMessage` 只被读取，没有写入路径。
- `TeamCatalog::load` 未被调用，团队知识库与成员工具/资源没有进入子运行。
- 子 Agent 的提问只转发事件，父会话不会把状态改为 `inputRequired`，也不会暂停后续工具派发。

## 影响

团队会话无法让成员之间直接沟通，只能由用户逐个转发；子 Agent 等待补充输入时，父 Agent 可能继续执行后续操作。依赖同伴消息的团队工作流不可用，`inputRequired` 状态也不会出现在快照或任务中心。

## 建议下一步

1. 在 [AG-8](../docs/migration/tasks/remediation.md#ag-8) 注册 `listAgents` 与 `sendAgentMessage`，复用 `crates/agent/src/modes.rs` 的父子会话身份校验；工具按规格的[作用域表](../docs/migration/modules/agent.md#运行装配与工具作用域)出现在主会话、子会话和定时运行中。
2. 在目标会话写入 `custom_message` 的 `agentMessage`，保留 `id`、`fromFile`、`fromName`、`toFile`、`toName`、`content`、`startsTurn`。
3. 子会话有待回答的提问时，父运行把该子 Agent 报告为 `inputRequired` 并暂停同批后续操作；复用旧版 `hasPendingAgentQuestion` 语义。
4. 团队定义与成员资料的读取见 [agent-team-definition](agent-team-definition.md)。
5. 用假团队目录、假提问端口和脚本模型覆盖成员列举、同伴消息往返、`inputRequired` 恢复与伪造父子关系拒绝。
6. 收口条件：`cargo test -p agent --locked --test team` 通过，且 `cargo test -p agent --locked --test runtime subagent_delegates_and_records_result` 不回归。

## 相关

- [agent 模块规格](../docs/migration/modules/agent.md)
- [agent 施工单](../docs/migration/tasks/agent.md)
- [修复施工单 AG-8](../docs/migration/tasks/remediation.md#ag-8)
- `master:apps/server/src/agent/runtime/agentTeam.ts`
- `master:apps/server/src/agent/tools/agentTeam.ts`
- `crates/agent/src/runtime.rs`
