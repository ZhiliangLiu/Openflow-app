# `agent`

> 状态：契约草案（格式已核对源码，Rust 验收待执行）　优先级：P1　负责 agent：未分配　类型：业务 crate　位置：`crates/agent/`

## 职责

Agent 的**运行时**：会话、上下文、模型流消费、工具调度、子 Agent、团队、自动化、取消。自研循环，不使用外部 Agent 框架（见 `MIGRATION_PLAN.md` §3）；模型请求通过 `providers` 完成。

- **会话**：创建、续写、分支、压缩、重试、取消；会话使用旧版 JSONL 树格式，兼容范围见会话文件与验收。
- **一轮对话**：组装系统提示词、技能目录、上下文，调用模型，处理思考、文本、工具调用，直到完成或被打断。
- **工具调度**：工具通过 `Tool` trait 注入，支持并行与顺序执行、授权、超时、取消、提问（向用户询问）。
- **消息队列**：运行中收到的新消息分"插话（steer）"与"追加（followUp）"，可编辑、取回、改派。
- **计划模式、目标模式**：计划模式只读探索并提交计划；目标模式按轮次推进直到完成、暂停或受阻。
- **子 Agent 与团队**：委派、汇报、同伴消息；团队成员与技能、知识库。
- **自动化**：定时任务（一次、间隔、每日、每周），认领防重复，运行记录。
- **事件**：向外发出统一事件流，供 `ui` 渲染。

## master 参考

路径相对仓库根目录，用 `git show master:<路径>` 查看。`bun.lock` 锁定 `@earendil-works/pi-coding-agent`、`pi-agent-core`、`pi-ai` 均为 0.85.1，并为前两包指定下表补丁。`apps/server/package.json` 的 `^0.85.1` 只是依赖范围。对照时使用匹配锁文件 SHA-512 的 npm 发布产物、补丁及 Openflow 运行时，正式版由 Rust 实现这些已核对的行为。

| 路径 | 内容 | 保留 | 丢弃 |
|---|---|---|---|
| `apps/server/src/agent/runtime/types.ts` | `AgentEvent` 联合：`plan`、`goal`、`goalRound`、`text`/`thinking`（`blockId`、`delta`、`content`、`done`）、`retry`、`compaction`、`tool`、`canvasCall`、`question`、`error`、`session`、`userMessage`、`subAgent`、`subAgentEvent`、`report`、`agentMessage`、`accepted`、`queue`、`stats`、`done`；`AgentSchedule`、`AgentAutomation*`、`AgentGoal`、`AgentMention`、`AgentSubAgent`、`AgentQueue`、`AgentStats`、`AgentContext` | 事件集合与字段语义（`ui` 依赖）；调度四种；目标状态 `active/paused/completed/blocked`；子 Agent 状态 `running/completed/error/limited/cancelled/inputRequired` | `canvasCall` 回传 HTTP 桥的形态（改为 `app` 端口） |
| `apps/server/src/agent/runtime/sessions.ts` | 活跃会话与运行登记、停止、队列（取回、改为插话）、命令（计划、目标）、子 Agent 更新、用户消息校验（附件最多 20 个，类型限图片、视频、`text/plain` 或可读文档）、`getAgentTaskId`（任务边界：用户消息、`openflowDeletedUser`、目标轮次、发起新一轮的同伴消息）；会话文件在 `<工作区>/.agent/sessions/<名>.jsonl`，名字匹配 `^[\w-]+\.jsonl$` | 会话目录、文件名规则、任务边界规则、队列语义（已被取走但未显示的消息不能再编辑）、请求进入时即登记（停止可覆盖授权与初始化期间）、进程退出不恢复任务 | 文件锁与单进程假设的 SDK 细节 |
| `apps/server/src/agent/runtime/prompt.ts` | 默认系统提示词（Openflow 创作搭档）、回复语言规则、`buildSystemPrompt`（技能目录、平台、时间、条件块与插值，只支持单层条件块）、长度上限 50000 | 提示词内容与上限；回复沿用用户本轮语言和字形 | 无 |
| `apps/server/src/agent/runtime/model.ts`（`getAgentModelConfiguration`）、`apps/server/src/agent/runtime/requests.ts`（`configureAgentRequests`） | 模型配置组装（旧版 `off` 档位语义）；请求配置：重试与退避（真正开始下一次生成才替换失败片段）、请求体与图片大小限制、图片附件化、上传后文件 ID 不占内联预算、停止时不等待挂起的返回 | 重试语义、预算规则（部分移入 `providers`） | Pi 的钩子机制 |
| `apps/server/src/agent/runtime/plan.ts`（`createPlanTool`）、`apps/server/src/agent/runtime/goal.ts`（`applyGoalCommand`） | 计划模式：开启后只读，方案完整后调用 `exit_plan_mode` 提交 Markdown，批准才执行；目标：`id`、`revision`、`objective`、`status`、`rounds`、`maxRounds`、`reason`、`running`，命令 `create/edit/pause/resume/clear` 需 `revision` 匹配 | 全部状态机与乐观并发（`revision`） | 无 |
| `apps/server/src/agent/runtime/subAgent.ts`、`apps/server/src/agent/runtime/delegation.ts`、`apps/server/src/agent/runtime/agentTeam.ts`（`getAgentTeam`）及 `apps/server/src/agent/tools/subAgent.ts`、`apps/server/src/agent/tools/agentTeam.ts`、`apps/server/src/agent/tools/report.ts` | 子 Agent、团队、委派与累计用量 | 授权、汇报、同伴消息、`inputRequired`；遇到提问时暂停该批后续操作 | 无 |
| `apps/server/src/agent/runtime/automations.ts`（`readStore`、`saveStore`、`launch`、`execute`、`restoreSchedule`、`startAutomations`、`stopAutomations`）、`apps/server/src/agent/runtime/schedule.ts`（`automationSchema`、`nextScheduleAt`）及 `apps/server/src/agent/tools/automation.ts` | 自动化格式校验、认领、定时、手动派发、关停和恢复 | 一次提交运行 ID、手动队列请求与下次时间；切换系统时间后重算、会话忙时稍后尝试；重启标记中断 | SDK 调用和在单 JS 事件循环中同步记账的实现 |
| `apps/server/src/utils/conf/index.ts`（`configDirectory`、`config`）、`apps/desktop/src/connection.ts`（`createDesktopConnection`） | 设置数据目录与桌面调度器的启动、退出时机 | 自动化文件和 `settings.json` 同级；生命周期由宿主驱动 | HTTP 宿主 |
| `apps/server/src/agent/runtime/mentions.ts`（`snapshotMentions`）、`apps/server/src/agent/runtime/imageAttachments.ts`（`getAgentImageReference`、`saveAgentImage`）、`apps/server/src/agent/runtime/delivery.ts`（`configureAgentDelivery`）、`apps/server/src/agent/mentionFiles.ts`、`apps/server/src/agent/mentionSources.ts` | `@` 提及、图像附件引用与消息投递 | 提及、外置图像和消息来源的数据形状 | JS SDK 钩子 |
| `apps/server/src/agent/tools/index.ts`（`createAgentTools`）、`apps/server/src/agent/tools/memory.ts`、`packages/tools/` | 内置工具注册、参数与执行模式 | 工具名、描述、参数 schema 和并行或顺序语义；画布、工作区、素材、浏览器和转码由 `app` 注入 | TS 插件加载机制 |
| `apps/server/src/agent/skills/index.ts`（`loadAgentSkills`）、`apps/server/src/utils/skills/files.ts`（`locate`）、`apps/server/src/utils/teams/files.ts`、`apps/server/src/agent/teams/index.ts`、`packages/teams/storyboardTeam/team.json`、`packages/skills/canvas/SKILL.md` | `SKILL.md`、`team.json`、`members/*.md`、`knowledge/` 的读取 | 旧团队和技能文件、成员的工具与资源引用 | 远程团队传输归 `connectors` |
| `apps/server/src/agent/a2a/index.ts`、`apps/server/src/agent/bridge/canvas.ts`（`createCanvasContext`）、`apps/server/src/agent/bridge/question.ts`（`createQuestionContext`、`answerQuestion`） | A2A 出站、画布与提问回传 | 工具提出问题，宿主转交界面并把回答送回原工具 | HTTP 桥 |
| `apps/web/src/components/agent/replyStream.ts`、`apps/web/src/lib/agentControl.ts` | 前端消费流事件及停止请求 | 事件字段、内容增量和取消时序作为 `app` 和 `ui` 的对照 | Web 界面实现 |
| `patches/piAgentCore.patch` | `dist/agent.js` 的 `getQueuedMessages`、`removeQueuedMessage`；`dist/agent-loop.js` 的 `runLoop` | 队列按消息身份改派或移除，出队即不可编辑；取消停止派发和新生成，已取出的自定义消息按补丁收尾 | 补丁的 JS 文件 |
| `patches/piCodingAgent.patch` | `dist/core/agent-session.js` 的队列和取消、`dist/core/compaction/compaction.js` 的文本估算 | 同文异 ID 的消息互不影响；取消结束重试与压缩续跑，保留应归档的自定义消息；CJK 区段按四个估算字符计入原有除以四的逻辑 | 补丁的 JS 文件 |

## 边界（不做什么）

- **不直接发 HTTP**：模型请求用 `providers::TextClient`。业务 crate 之间的特许边为 `agent → providers`，共享依赖沿用 `types` 和 `logging`。
- **不碰画布、文件、素材、浏览器**：这些能力由 `app` 注册成 `Tool` 实现后注入；本模块不知道画布存在。
- **磁盘由宿主管理**。会话与自动化字节分别经 `SessionStore`、`AutomationStore` 交给 `app`，所有写入经 `workspace`。
- **不渲染、不做界面文案**：事件与错误只有稳定码，`ui` 本地化。系统提示词是给模型的，不是界面文案，留在本模块。
- **不做 MCP、A2A、浏览器的协议**：那些在 `connectors`，经 `app` 变成工具。
- **不做账户与计费**。

## 允许的依赖

内部：`types`、`providers`、`logging`。第三方：

| 用途 | 选型 | 说明 |
|---|---|---|
| 异步与流 | `tokio`、`futures` | |
| 序列化 | `serde`、`serde_json` | 会话 JSONL、自动化快照和明确需要交换的记录；内部运行事件无需格式承诺 |
| 时间与调度 | 四种规则与 IANA 时区库（候选 `jiff`、`chrono-tz`） | 保留旧调度的夏令时与周序，冻结前按同一组时间样本验证并按迁移计划 §3 复核候选 |
| 令牌估算 | Pi 0.85.1 与 CJK 补丁的字符估算 | 首先复现旧压缩触发点与切分点，供应商实际用量从 `providers` 获取 |
| JSON Schema | `schemars`、`jsonschema` | 工具参数 |
| 错误 | `thiserror` | |

## 设计

### 分层

```
AgentRuntime（会话表、运行登记、队列）
  └─ Run（一轮对话：循环 { 请求模型 → 事件 → 工具 → 结果 } 直到停止）
       ├─ ContextBuilder（系统提示词、技能、消息、压缩）
       ├─ ToolScheduler（并行/顺序、授权、超时、取消、提问）
       └─ EventSink（统一事件流）
SessionStore 端口（读写会话 JSONL）
AutomationStore 端口（同一数据根内独占调度与持久认领）
```

### 会话文件

会话文件保留在已打开工作区的 `.agent/sessions/<名>.jsonl`。文件名允许 ASCII 字母、数字、下划线或连字符，后缀为 `.jsonl`。路径授权以当前根目录为准。复制项目保留 header 的历史 `cwd` 与 `parentSession`，元数据中的旧路径不授权访问其他根。

| 记录 | Pi 0.85.1 读写契约 |
|---|---|
| 首条 header | `type:"session"`、`id`、`timestamp`、`cwd`、可选 `version` 与 `parentSession`。当前版本为 3，缺省按 v1。全新空会话先独占写入 header 与初始元数据，之后才可被历史面板列出。 |
| 树节点 | `type`、`id`、`parentId`、`timestamp`。在 v2/v3 中，唯一 ID 与先出现的父节点构成树，`null` 为根。按文件的最后一条节点恢复当前叶，重建分支时沿 `parentId` 回溯。ID 不等同于文件名。 |
| `message` | `message.role` 区分 `user`、`assistant`、`toolResult` 等，保留文本、思考、图像与工具块、工具调用 ID、供应商字段、用量与结束原因。缺少内容的旧记录在上下文投影中视为空，持久化仍保留原值。 |
| 模型与会话元数据 | `thinking_level_change.thinkingLevel`、`model_change.{provider,modelId}`、`session_info.name` 和 `label.{targetId,label}`。旧分支的缺省思考档为 `off`。 |
| 压缩与分支摘要 | `compaction.{summary,firstKeptEntryId,tokensBefore}` 与 `branch_summary.{fromId,summary}`，保留可选 `details`、`usage`、`fromHook`。最新压缩记录仅改变上下文投影，历史树仍全量保存。 |
| 扩展记录 | `custom.{customType,data?}` 保存状态。`custom_message.{customType,content,display,details?}` 还参与上下文投影。保留 Openflow 附件和原文（`openflowAttachments`、`openflowUserMessage`）、删除占位（`openflowDeletedUser`、`openflowDeletedEntry`）、子 Agent（`openflowSubAgent`、`openflowSubAgentInfo`）、思考档、时间、重试标记，以及 `openflowGoalRound`、`agentMessage`、`subAgentReport` 和未知扩展。 |

v1 的顺序条目按 Pi 迁移规则补为链式 ID，并将压缩的 `firstKeptEntryIndex` 映射为 `firstKeptEntryId`。v2 的 `message.role:"hookMessage"` 读为 v3 的 `custom`。初次打开只构建内存视图，首次显式保存时经 `SessionStore` 按已读修订原子写入迁移后的版本。保持未知字段和未知条目，展示损坏文件时只用可确认的条目。无法确认结构或版本超前时拒绝续写和重写。Pi 的容错解析会跳过破损行，因此不能用于证明重写安全。参照发布包 `dist/core/session-manager.js`、`dist/core/session-manager.d.ts` 和 `pi-ai/dist/types.d.ts`。 [Pi 0.85.1 会话管理源码](https://github.com/earendil-works/pi/blob/v0.85.1/packages/coding-agent/src/core/session-manager.ts)

### 一轮对话

1. 登记运行（`RunId`），此后立即可以停止。
2. 组装请求：系统提示词（用户自定义的系统提示词，上限 50000 字符）、技能目录、历史、`@` 提及展开、图片附件按大小预算处理。
3. 流式消费 `providers::TextEvent`，转成 `AgentEvent`。分别组装文本、思考与工具参数块，复用 `providers` 的协议适配，阶段 0 首测 Rig，缺少所需行为再验证 genai。 [模型供应商规格](providers.md)
4. 遇到工具调用时校验参数，按工具执行模式调度。授权和提问转给 `app`。提问等待暂停本批后续操作，收到答案、取消或明确失败后才结束等待。
5. 工具结果追加到会话，进入下一次请求；无工具调用则结束。
6. 失败按重试策略退避；真正开始下一次生成时才替换失败片段，原始记录与用量保留。
7. 上下文接近上限时压缩，压缩期间发出 `compaction` 事件。
8. 收尾时交付 `stats` 与唯一的结构化运行结果。`app` 登记任务终态。局部错误、用户请求取消和真正的执行结果分别处理，保留已提交的会话内容。

### 队列与取消

运行中的新消息进入 `steering` 或 `followUp`。`steering` 在安全的下一次模型请求前注入，`followUp` 在当前循环原本将结束时续跑。队列有 `revision`，编辑、取回与改派按消息身份和版本原子匹配；已经被 runtime 取走的消息即使尚未在界面显示，也不能再次编辑或移除。

`CancellationToken` 在授权、初始化、请求、工具、提问、子运行和压缩阶段传递。收到取消时停止发起下一次生成、重试或额外压缩，按 Pi 补丁顺序保存已取出的自定义消息；仍在队列的自定义消息移交给会话收尾处理。未发出的用户队列消息仍可由界面取回。已产生内容与取消前完成的操作保留，若结果状态不明由 `app` 发布相应状态。普通会话运行在重启后从已保存历史恢复界面，继续生成由用户选择。

### 自动化调度、认领与恢复

1. `app` 通过已打开的数据根取得调度所有权。每个根最多有一个调度器，各应用进程竞争同一份独占租约，窗口打开或关闭不改变所有权。自动化记录的 `directory` 必须对应已授权的工作区根，会话在该根内单独校验。匹配失败时保留记录并报告。
2. `once` 使用严格晚于当前时间的 UTC 毫秒；`interval` 以 `createdAt` 为锚点，间隔 300 至 2147483647 秒；`daily` 和 `weekly` 使用 `HH:mm` 与有效 IANA 时区，周一至周日为 1 至 7。夏令时跳过不存在的墙上时间，重复墙上时间取较早的一次。按最早到期项安排定时器，存在待执行时间时最迟每 60 秒用墙钟重算，空队列不轮询。
3. 读取持久快照并验证任务 `id`、`revision` 和当前运行。手动请求由持久 `manual:true` 表示。以一次带磁盘修订比对的原子替换写入新的 `run.id` 和 `running`、消费 `manual`，若当前调度项到期则推进 `nextRunAt` 或关闭一次性调度。收到持久写入成功确认后才开始运行，冲突时重读。已发现绑定会话繁忙则保留待投递状态，约 3 秒后复查。若运行准备阶段再次遇到会话锁，仅在能够确认本次请求未接受也未发出且认领仍匹配时退回或重排。
4. 绑定 `sessionFile` 的任务续用已授权的主会话。没有绑定时为每个运行新建会话，将生成的文件名按 `run.id` 持久化后才发请求。在会话原始用户消息记录中保存关联 `{taskId, runId, name}`。运行结果按 `run.id` 合并到最新快照，保留并发产生的调度编辑。运行期间错过的重复时段向前合并；没有已认领运行的过期事项在启动时最多执行一个到期实例。
5. 退出时先停止派发，再传播取消并在退出期限内提交结果。启动后取得同一数据根的所有权，检查并修复遗留的 `running` 为 `interrupted`（已有持久 `cancelledAt` 时为 `cancelled`），保留推进过的 `nextRunAt` 和已有会话内容。认领成功但未派发、已派发但终态写入失败，均不得在恢复时自动重放同一次运行。用户显式重试生成新运行 ID，旧记录保留。
6. 暂停阻止未来调度，正在运行的任务可收尾。取消同步持久化禁用与清除手动队列，向运行中的任务发取消请求。删除需要针对该记录的明确确认且任务没有正在执行的运行。损坏或普通读写失败阻止继续认领，保留原文件并给 `app` 可恢复的类型化状态。

### 并发约束

同一会话同一时间只有一个活跃运行。多个会话可并行。工具并行度由工具声明（`parallel`/`sequential`）决定，同一画布的写操作按序（由 `app` 的画布工具保证）。

## 契约（Contracts）

状态：**草案，未冻结**。

### 对外提供

```rust
use futures::future::BoxFuture;
use std::time::Duration;

pub struct AgentRuntime { }
impl AgentRuntime {
    pub fn new(dependencies: AgentDependencies) -> Self;
    pub async fn open_session(&self, workspace: WorkspaceId, file: Option<SessionFile>) -> Result<SessionHandle, AgentError>;
    pub async fn send(&self, session: &SessionHandle, message: UserMessage, options: RunOptions) -> Result<RunHandle, AgentError>;
    pub async fn stop(&self, run: &RunId) -> Result<(), AgentError>;
    pub async fn subscribe(&self, session: &SessionHandle) -> Result<(SessionSnapshot, EventStream), AgentError>;
    pub async fn queue(&self, session: &SessionHandle) -> AgentQueue;
    pub async fn edit_queued(&self, session: &SessionHandle, command: QueueCommand) -> Result<(), AgentError>;
    pub async fn apply(&self, session: &SessionHandle, command: AgentCommand) -> Result<(), AgentError>;
    pub async fn start_automations(&self) -> Result<(), AgentError>;
    pub async fn stop_automations(&self, timeout: Duration) -> Result<(), AgentError>;
    pub async fn automations(&self, workspace: WorkspaceId) -> Result<Vec<Automation>, AgentError>;
    pub async fn update_automation(&self, workspace: WorkspaceId, command: AutomationCommand) -> Result<Vec<Automation>, AgentError>;
}

pub struct UserMessage;

pub struct RunOptions;

#[non_exhaustive]
pub enum AgentEvent {
    Plan(PlanState),
    Goal(Option<GoalState>),
    GoalRound { reply_to: String },
    Text { block_id: String, delta: Option<String>, content: Option<String>, done: bool },
    Thinking { block_id: String, delta: Option<String>, content: Option<String>, done: bool },
    Retry { block_prefix: String, reply_to: Option<String> },
    Compaction { active: bool },
    Tool { block_id: String, call: ToolCallView },
    Question(QuestionRequest),
    Error { code: ErrorCode },
    Session { file: SessionFile, run_id: RunId },
    UserMessage(UserMessageView),
    SubAgent(SubAgentView),
    SubAgentEvent { file: SessionFile, run_id: RunId, event: Box<AgentEvent> },
    Report(ReportView),
    PeerMessage(PeerMessageView),
    Accepted { run_id: RunId, message: QueuedMessage, mode: DeliveryMode },
    Queue(AgentQueue),
    Stats { stats: AgentStats, context: Option<ContextUsage> },
    Done { run_id: RunId, outcome: RunOutcome },
}

pub trait Tool: Send + Sync {
    fn definition(&self) -> ToolDefinition;
    async fn execute(&self, call: ToolInvocation, context: ToolContext) -> Result<ToolOutput, ToolError>;
}

pub struct ToolDefinition;
pub enum ExecutionMode { Parallel, Sequential }

#[non_exhaustive]
pub enum RunOutcome {
    Completed,
    Failed(AgentError),
    Cancelled,
    Interrupted,
    ResultUnknown(AgentError),
}

pub trait AutomationStore: Send + Sync {
    fn claim_scheduler(&self) -> BoxFuture<'_, Result<Box<dyn AutomationLease>, AgentError>>;
    fn load(&self) -> BoxFuture<'_, Result<AutomationSnapshot, AgentError>>;
}

pub trait AutomationLease: Send + Sync {
    fn replace<'lease>(&'lease self, expected: &'lease AutomationRevision, bytes: &'lease [u8])
        -> BoxFuture<'lease, Result<AutomationRevision, AgentError>>;
}
```

- `UserMessage`、`RunOptions` 和 `ToolDefinition` 用 builder 传入消息 ID、内容、附件、提及、投递方式、模型选择和工具 schema 等字段。会话与工具输入无效时发类型化错误。画布操作通过 `Tool` 端口执行。
- `subscribe` 以同一观察边界取得 `SessionSnapshot`（历史投影、在途内容、队列与运行状态）和从该快照边界开始的流。有界流检测落后后报告需重新同步，调用方重新订阅；`app` 维护自己的审批、提问和任务终态。
- `AutomationLease` 持有宿主独占调度权，释放结束当前所有权。`AutomationSnapshot` 区分文件缺失和完整可读字节，并携带用于比较的 `AutomationRevision`。`replace` 对权限、租约、修订与原子替换负责，写失败不推进运行。
- `start_automations` 持有租约完成恢复才启动派发，同运行时重复调用幂等。`stop_automations` 停止派发并请求收尾；超时返回类型化错误，仍在运行的工作不能借此释放活跃租约。`automations` 可从快照读取，`update_automation` 只由调度所有者提交，冲突时重新加载。

### 需要的端口

| 端口 | 由谁实现 | 作用 |
|---|---|---|
| `SessionStore` | `app` 经 `workspace` | 列出、读取完整快照及磁盘修订；以能力根独占创建会话，逻辑追加和改写按修订比较后原子提交 |
| `AutomationStore` | `app` 经 `workspace` | 打开数据根目录、获取调度权、读写自动化快照；写请求使用原子替换与磁盘修订比对 |
| `Tool`（每个工具一个实现） | `app` 与 `connectors`/`media` 的适配 | 画布、工作区、素材、浏览器、搜索、抓取、ffmpeg、技能管理、提问等 |
| `SkillCatalog` | `app` | 列出技能与读取 `SKILL.md` |
| `TeamCatalog` | `app` | 读取团队定义（`team.json`、成员说明、知识库） |
| `Clock` | `app` | 自动化与重试的时间，测试注入假时钟 |
| `QuestionSink` | `app` | 登记作用于指定运行和工具调用的待答问题，等到答复、取消或超时；`ui` 经 `app` 操作 |

测试注入内存会话和调度存储（含认领冲突与写故障）、脚本化模型流、假工具、假提问端口与可推进的时钟。

### 事件与错误

`AgentError`（`#[non_exhaustive]`，稳定码）：`agent.session_not_found`、`agent.session_invalid`（会话文件损坏或版本不支持）、`agent.run_active`（同一会话已有运行）、`agent.model_unavailable`、`agent.provider_error`（携带 `providers` 的码）、`agent.tool_failed`、`agent.context_overflow`、`agent.queue_conflict`（`revision` 不匹配）、`agent.invalid_command`、`agent.cancelled`、`agent.session_write_conflict`、`agent.automation_unavailable`、`agent.automation_conflict`、`agent.automation_store_invalid`、`agent.automation_store_io`、`agent.shutdown_timeout`。普通工具错误作为结果回给模型。会阻断后续操作的取消、持久化失败和未确认结果通过运行终态交给 `app`。

### 数据格式

- 会话：`<工作区>/.agent/sessions/<名>.jsonl`，见[会话文件](#会话文件)。
- 自动化：`dirname(conf.path)/agentAutomations.json`，即旧数据根下与 `settings.json` 同级的文件。顶层数组，每项为 `{directory, task, manual?}`，`directory` 是旧绝对工作区路径。`task` 含 `id`、`revision`、`name`、`prompt`、`schedule`、可选 `sessionFile`、`providerId`、`modelId`、可选 `thinkingLevel`、`enabled`、`createdAt`、可空 `nextRunAt`、可选 `cancelledAt`、`runs[]`。调度的 `kind` 与参数沿旧 `automationSchema`。
- 运行记录按最新优先排列。每项含 `id`、`startedAt`、可选 `finishedAt`、`sessionFile`、`status`、可选 `error`，时间用 Unix 毫秒。保留五个旧状态 `running/completed/failed/interrupted/cancelled` 和未知字段。未能确认执行结果时持久化为 `interrupted` 并保留安全原因，活动任务中心用 `ResultUnknown` 表示。恢复路径的 `cancelled` 记录持久取消请求，已执行操作仍可能存在。界面列表的 `queued` 从 `manual` 派生；旧版每次认领只保留最近 30 次运行。新版列表按该规模分页，保留已有磁盘记录。历史错误字符串按原格式往返，界面使用类型化状态与清洗后的信息。
- 团队、技能：沿用 master 的 `packages/teams/storyboardTeam/`、`packages/skills/` 及用户安装的同格式数据。
- 提及：`{id, label, source: canvas{...} | asset{path}, dataType, value}`。

### 并发与线程

运行在 `tokio`，`AgentRuntime` 可克隆、`Send + Sync`。模型读取、端口 IO 和调度等待在后台，前台线程只消费 `app` 投影。事件流有界，掉队订阅通过会话快照恢复，审批和任务中心则通过 `app` 恢复。

### 稳定性

事件与命令为 `#[non_exhaustive]`，只有明确标记的交换数据与持久格式承诺跨版本兼容。

## 对其他模块的要求

- `app` 把画布、工作区、素材等操作注册成 `Tool`；不要把 `Canvas*` 类型传进本模块。
- `app` 持有自动化宿主生命周期，应用退出前请求停止派发、取消与收尾。`ui` 经 `app` 获取活动会话投影与任务快照。
- 每次运行与会话开启带 `run_id`、`session_id` 的 span，自动化认领和退出记录状态与耗时。日志字段限 ID、计数、字节数、耗时、重试次数和结束类别。

## 验收与测试

以下验收均待执行。运行 `cargo test -p agent`，使用脚本化模型与假工具，无需联网。

- **旧会话兼容**：`master` 未跟踪真实会话文件。用锁定的旧版在临时工作区离线录制分支、压缩、自定义条目、子 Agent 和目标轮次，脱敏后存入 `crates/agent/tests/fixtures/`。验证 v1–v3、最终叶、外置附件、未知条目、复制项目、续写与发生磁盘修订冲突时原文件保留。
- **对话循环**：文本、思考、多轮工具、并行与顺序工具、工具错误回给模型、提问暂停与回答、重试退避与片段替换、压缩触发、上下文溢出。
- **取消**：模型流中、工具执行中、提问等待中、子 Agent 中、排队消息；取消后状态一致，已产生内容保留。
- **队列**：steer 与 followUp；编辑与取回的 `revision` 冲突；已被取走的消息不可编辑。
- **计划与目标**：计划模式只读、批准后执行；目标状态机与 `revision`、`maxRounds`、受阻。
- **子 Agent 与团队**：委派授权、汇报、同伴消息、`inputRequired`、团队成员读取（含会话损坏时拒绝授权）。
- **自动化**：用旧版生成的 `agentAutomations.json` 副本覆盖 `manual`、可空时间、运行状态及未知字段。核对四种调度在时区、夏令时跳跃与回拨、系统时间变化下的行为。模拟双窗口与双进程认领、会话忙、认领写前与写后硬退出、派发后结果写失败、启动补跑、暂停及取消，确认同一认领最多启动一次 Agent 运行，以及单轮模型桩的首次请求不会被恢复流程重复提交。
- **Pi 补丁行为**：逐条补丁行为各有对应用例（取消、队列、重试、压缩）。
- **事件恢复**：测试快照建立时并发产生的增量、落后后重新订阅、进行中的提问及终态保留。用新快照和后续事件还原界面，最终状态与持久会话对照。
- **提示词**：`buildSystemPrompt` 条件块与插值的快照；长度上限。
- **日志**：没有提示词或回复内容进入 `info` 及以上。

## 待定问题

- **兼容验证**：源码与 npm 发布包形状已核对。冻结前还需录制旧版会话与自动化样本，并比较 Rust 压缩切点、CJK 估算误差及实际模型用量。
- **跨平台**：单数据根调度权、休眠恢复、时区规则及退出期限需在 macOS、Windows、Linux 实测。
- **长期记忆工具**：`tools/memory.ts` 的存储位置与迁移。
- **记忆与技能管理工具**：归 `agent` 还是 `app`；建议 `app`，经 `Tool` 注入。
