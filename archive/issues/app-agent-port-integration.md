# app 尚未装配 Agent 的宿主端口与模型流

模块：app

## 来龙去脉

旧版 `master:apps/server/src/agent/bridge/canvas.ts` 和 `bridge/question.ts` 由 HTTP 宿主装配画布与提问；`agent` 的 `AgentDependencies` 需要 `SessionStore`、`AttachmentStore`、`ModelStream`、`QuestionSink`、`SkillCatalog`、`TeamCatalog`、`RunAdmission`、`AutomationStore` 和 `Clock`，修订后的 agent 契约还有 `ModelResolver`、按运行的 `ToolProvider`、远程团队端口与 `close_session`。模块规格要求这些由 `app` 实现，并通过 `AppHandle::{open_agent_session, subscribe_agent_session, send_agent_message, apply_agent_command}` 对外提供。当前 `crates/app` 只有无界面项目/画布保存链路，没有适配器文件。

## 当前缺口

- 没有 `AppHandle` 的 Agent 方法，也没有任务登记、画布工具、提问/审批绑定。
- 没有会话/附件/技能/团队/自动化端口的真实 `workspace` 适配，也没有纯文本附件读取。
- 没有 `providers::TextClient` 到 `ModelStream` 的适配、`ModelResolver` 和连接修订传递。
- 没有用旧项目副本和本地假供应商跑“打开会话 → 工具改画布 → 撤销/保存 → 重开”的无界面链路。

## 影响

`agent` 只能通过测试假端口运行，桌面应用还不能创建或继续真实会话；自动化也无法由宿主启动。

## 建议下一步

1. 前置条件：(1) `agent` 的 `ToolProvider`、`ModelResolver`、远程团队端口、`close_session` 已交付（见 [agent 规格](../../docs/migration/modules/agent.md)）；(2) `app` 的运行时桥接与 `CanvasSlot` 完成（[remediation `APP-2`](../../docs/migration/tasks/remediation.md#app-2)）；(3) 脚手架 [`APP-1`](../../docs/migration/tasks/remediation.md#app-1) 已声明 `adapters/<port>.rs`；(4) 任务中心 I1 完成。
2. 按 [app 施工单 I2](../../docs/migration/tasks/app.md#i2-assemble-agent-sessions-and-tools) 填充适配器文件并写 `tests/agent_integration.rs`。
3. 收口条件：`cargo test -p app --locked --test agent_integration` 通过，覆盖启动前绑定、取消、待答提问、画布工具、保存重开、订阅恢复、磁盘修订冲突，并记录真实 `providers` 文本适配的协议覆盖。

## 相关

- [agent 模块规格](../../docs/migration/modules/agent.md)
- [app 模块规格](../../docs/migration/modules/app.md)
- [app 施工单](../../docs/migration/tasks/app.md)
- [remediation APP-1](../../docs/migration/tasks/remediation.md#app-1)
- [remediation APP-2](../../docs/migration/tasks/remediation.md#app-2)
- `crates/app/src/app.rs`
