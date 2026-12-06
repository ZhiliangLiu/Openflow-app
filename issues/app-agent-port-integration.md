# app 尚未装配 Agent 的宿主端口与模型流

模块：app

## 来龙去脉

旧版 `master:apps/server/src/agent/bridge/canvas.ts` 和 `master:apps/server/src/agent/bridge/question.ts` 由 HTTP 宿主装配画布与提问；`agent` 的 `AgentDependencies` 需要 `SessionStore`、`AttachmentStore`、`ModelStream`、`QuestionSink`、`SkillCatalog`、`TeamCatalog`、`RunAdmission`、`AutomationStore` 和 `Clock`。模块规格要求这些由 `app` 实现，并通过 `AppHandle::{open_agent_session, subscribe_agent_session, send_agent_message, apply_agent_command}` 对外提供。

当前 `crates/app` 只有无界面项目/画布保存链路，没有 `crates/app/src/agent.rs`，也没有把 `providers::TextClient` 适配成 `ModelStream` 或实现上述端口。

## 当前缺口

- 没有 `AppHandle` 的 Agent 方法，也没有任务登记、画布工具、提问/审批绑定。
- 没有会话/附件/技能/团队/自动化端口的真实 `workspace` 适配。
- 没有 `providers::TextClient` 到 `ModelStream` 的适配和连接修订传递。
- 没有用旧项目副本和本地假供应商跑“打开会话 → 工具改画布 → 撤销/保存 → 重开”的无界面链路。

## 影响

`agent` 只能通过测试假端口运行，桌面应用还不能创建或继续真实会话；自动化也无法由宿主启动。任何端口形状不一致只能在集成阶段暴露。

## 建议下一步

1. 按 [app 施工单](../docs/migration/tasks/app.md#9-供应商与-agent-装配) 新增 `crates/app/src/agent.rs` 与 `tests/agent_integration.rs`，实现 Agent 端口、模型流和任务绑定。
2. 先注册会话、附件、技能、团队、自动化和时钟，再接入画布/工作区工具与 `QuestionSink`。
3. 用本地假供应商覆盖启动前绑定、取消、待答提问、画布工具、保存重开、订阅恢复和磁盘修订冲突。
4. 收口条件为 `cargo test -p app --locked --test agent_integration` 通过，并记录真实 `providers` 文本适配的协议覆盖。

## 相关

- [agent 模块规格](../docs/migration/modules/agent.md)
- [app 模块规格](../docs/migration/modules/app.md)
- [app 施工单](../docs/migration/tasks/app.md)
- `crates/app/src/app.rs`
