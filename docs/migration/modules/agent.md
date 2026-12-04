# `agent`

> 状态：契约草案　优先级：P1　负责 agent：未分配　类型：业务 crate　位置：`crates/agent/`

## 职责

Agent 的**运行时**：会话、上下文、模型流消费、工具调度、子 Agent、团队、自动化、取消。自研循环，不使用外部 Agent 框架（见 `MIGRATION_PLAN.md` §3）；模型请求通过 `providers` 完成。

- **会话**：创建、续写、分支、压缩、重试、取消；会话文件按旧格式读写（JSONL 树），保证旧会话原样打开。
- **一轮对话**：组装系统提示词、技能目录、上下文，调用模型，处理思考、文本、工具调用，直到完成或被打断。
- **工具调度**：工具通过 `Tool` trait 注入，支持并行与顺序执行、授权、超时、取消、提问（向用户询问）。
- **消息队列**：运行中收到的新消息分"插话（steer）"与"追加（followUp）"，可编辑、取回、改派。
- **计划模式、目标模式**：计划模式只读探索并提交计划；目标模式按轮次推进直到完成、暂停或受阻。
- **子 Agent 与团队**：委派、汇报、同伴消息；团队成员与技能、知识库。
- **自动化**：定时任务（一次、间隔、每日、每周），认领防重复，运行记录。
- **事件**：向外发出统一事件流，供 `ui` 渲染。

## master 参考

路径相对仓库根目录，用 `git show master:<路径>` 查看。底层是 Pi（`@earendil-works/pi-coding-agent`、`pi-agent-core`、`pi-ai`，0.85.1），并带本地补丁；Pi 的行为是验收依据的一部分（见待定问题）。

| 路径 | 内容 | 保留 | 丢弃 |
|---|---|---|---|
| `apps/server/src/agent/runtime/types.ts` | `AgentEvent` 联合：`plan`、`goal`、`goalRound`、`text`/`thinking`（`blockId`、`delta`、`content`、`done`）、`retry`、`compaction`、`tool`、`canvasCall`、`question`、`error`、`session`、`userMessage`、`subAgent`、`subAgentEvent`、`report`、`agentMessage`、`accepted`、`queue`、`stats`、`done`；`AgentSchedule`、`AgentAutomation*`、`AgentGoal`、`AgentMention`、`AgentSubAgent`、`AgentQueue`、`AgentStats`、`AgentContext` | 事件集合与字段语义（`ui` 依赖）；调度四种；目标状态 `active/paused/completed/blocked`；子 Agent 状态 `running/completed/error/limited/cancelled/inputRequired` | `canvasCall` 回传 HTTP 桥的形态（改为 `app` 端口） |
| `.../runtime/sessions.ts`（718 行） | 活跃会话与运行登记、停止、队列（取回、改为插话）、命令（计划、目标）、子 Agent 更新、用户消息校验（附件最多 20 个，类型限图片、视频、`text/plain` 或可读文档）、`getAgentTaskId`（任务边界：用户消息、`openflowDeletedUser`、目标轮次、发起新一轮的同伴消息）；会话文件在 `<工作区>/.agent/sessions/<名>.jsonl`，名字匹配 `^[\w-]+\.jsonl$` | 会话目录、文件名规则、任务边界规则、队列语义（已被取走但未显示的消息不能再编辑）、请求进入时即登记（停止可覆盖授权与初始化期间）、进程退出不恢复任务 | 文件锁与单进程假设的 SDK 细节 |
| `.../runtime/prompt.ts` | 默认系统提示词（Openflow 创作搭档）、回复语言规则、`buildSystemPrompt`（技能目录、平台、时间、条件块与插值，只支持单层条件块）、长度上限 50000 | 提示词内容与上限；回复沿用用户本轮语言和字形 | 无 |
| `.../runtime/model.ts`、`requests.ts`（407 行） | 模型配置组装（旧版 `off` 档位语义）；请求配置：重试与退避（真正开始下一次生成才替换失败片段）、请求体与图片大小限制、图片附件化、上传后文件 ID 不占内联预算、停止时不等待挂起的返回 | 重试语义、预算规则（部分移入 `providers`） | Pi 的钩子机制 |
| `.../runtime/plan.ts`、`goal.ts` | 计划模式：开启后只读，方案完整后调用 `exit_plan_mode` 提交 Markdown，批准才执行；目标：`id`、`revision`、`objective`、`status`、`rounds`、`maxRounds`、`reason`、`running`，命令 `create/edit/pause/resume/clear` 需 `revision` 匹配 | 全部状态机与乐观并发（`revision`） | 无 |
| `.../runtime/subAgent.ts`、`delegation.ts`、`agentTeam.ts`、`tools/subAgent.ts`、`tools/agentTeam.ts`、`tools/report.ts` | 子 Agent 运行与用量累加；委派；团队成员沿会话树读取；汇报；"提出问题后不再执行本批后续操作" | 委派授权规则、汇报与同伴消息、`inputRequired` 状态 | 无 |
| `.../runtime/automations.ts`、`schedule.ts`、`tools/automation.ts` | 自动化：同步提交认领与下一次时间以防重启后重复投递；至多每分钟校正系统时钟；`nextScheduleAt`；运行状态 `running/completed/failed/interrupted/cancelled` | 调度计算与防重复；时区校验 | 无 |
| `.../runtime/mentions.ts`、`agent/mentionFiles.ts`、`mentionSources.ts`、`imageAttachments.ts`、`resources.ts`、`delivery.ts` | `@` 提及（画布节点输出或素材文件）、图片附件处理、消息投递 | 提及数据形状 | 无 |
| `apps/server/src/agent/tools/`（`memory.ts` 等）、`packages/tools/*`（`askUser`、`assetOperator`、`browser`、`canvas`、`ffmpeg`、`pluginDeveloper`、`sandbox`、`skillOperator`、`webFetch`、`webSearch`、`workspace`） | 内置工具集；每个工具的名称、描述、参数 schema、执行模式（`parallel`/`sequential`） | 工具名称与参数以保持对模型的稳定；具体实现分别落在 `app`（画布、工作区、素材）、`connectors`（浏览器、搜索、抓取）、`media`（ffmpeg） | 工具作为 TS 插件加载的机制 |
| `apps/server/src/agent/skills/`、`teams/`、`utils/skills/`、`utils/teams/`、`resources/skills/`、`resources/teams/storyboardTeam/` | 技能目录（`SKILL.md` 形式）；团队 `team.json`：`name`、`displayName`、`description`、`version`、`author`、`entry`、`members{description, instructions, delegates, tools, skills, knowledge}`；成员说明在 `members/*.md`；知识库在 `knowledge/` | 团队与技能的目录与 JSON 格式（旧团队原样可用） | 远程团队（`teams/remote.ts`）经 A2A，归 `connectors` |
| `apps/server/src/agent/a2a/`、`bridge/canvas.ts`、`bridge/question.ts` | A2A 出站；画布与提问回传桥 | 提问流程：工具发出 `question`，`app` 转给 `ui`，用户回答后回到工具 | HTTP 桥（改端口） |
| `apps/web/src/components/agent/replyStream.ts`、`apps/web/src/lib/agentControl.ts` | 前端对事件的消费方式 | 作为"事件必须足以重建界面"的对照 | 属于 `ui` |
| `patches/piAgentCore.patch`（114 行）、`piCodingAgent.patch`（264 行） | 对 Pi 的本地补丁：改动 `agent-session`（取消、队列、重试）与 `compaction`（压缩） | **逐处阅读补丁，补丁修正的行为就是验收用例** | 补丁本身 |

## 边界（不做什么）

- **不直接发 HTTP**：模型请求用 `providers::TextClient`（本模块与 `providers` 是仅有的内部依赖边）。
- **不碰画布、文件、素材、浏览器**：这些能力由 `app` 注册成 `Tool` 实现后注入；本模块不知道画布存在。
- **不写文件**：会话文件的读写字节经 `SessionStore` 端口交给 `app`，由 `app` 通过 `workspace` 落盘。
- **不渲染、不做界面文案**：事件与错误只有稳定码，`ui` 本地化。系统提示词是给模型的，不是界面文案，留在本模块。
- **不做 MCP、A2A、浏览器的协议**：那些在 `connectors`，经 `app` 变成工具。
- **不做账户与计费**。

## 允许的依赖

内部：`types`、`providers`、`logging`。第三方：

| 用途 | 选型 | 说明 |
|---|---|---|
| 异步与流 | `tokio`、`futures` | |
| 序列化 | `serde`、`serde_json` | 会话与事件 |
| 时间与调度 | `time`、`cron`（评估）或自写 | 四种调度类型很简单，可自写，需时区库 `jiff` 或 `chrono-tz` |
| 令牌估算 | `tiktoken-rs`（评估）或按字符粗估 | 上下文占用估算（旧版用 Pi 的 `estimateTokens`） |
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
```

### 会话文件

沿用旧格式：每个会话是一个 JSONL 文件，位于工作区 `.agent/sessions/`，内容是一棵**带分支的条目树**（条目有 `id` 与父指针）。已知的条目种类：消息（用户、助手、工具结果）、自定义条目（`openflowAttachments`、`openflowUserMessage`、`openflowDeletedUser`、`openflowSubAgent`、`openflowSubAgentInfo`）、自定义消息条目（`openflowGoalRound`、`agentMessage`、`subAgentReport`）、压缩条目。**Pi 的精确字段不在仓库里**（依赖包的源码），必须在开工前从 Pi 0.85.1 的发布包中整理成格式说明并加入 `tests/fixtures/`，否则不能保证旧会话原样打开。未知条目与未知字段一律原样保留。

### 一轮对话

1. 登记运行（`RunId`），此后立即可以停止。
2. 组装请求：系统提示词（用户自定义的系统提示词，上限 50000 字符）、技能目录、历史、`@` 提及展开、图片附件按大小预算处理。
3. 流式消费 `TextEvent`，转成 `AgentEvent`（文本与思考以 `blockId` 分块）。
4. 遇到工具调用：校验参数，按工具的执行模式调度；提出问题时暂停该批后续操作，等待用户回答。
5. 工具结果追加到会话，进入下一次请求；无工具调用则结束。
6. 失败按重试策略退避；真正开始下一次生成时才替换失败片段，原始记录与用量保留。
7. 上下文接近上限时压缩，压缩期间发出 `compaction` 事件。
8. 结束时发出 `stats`（用量、速度、上下文占用）与 `done`。

### 队列与取消

运行中的新消息进入 `steering`（打断当前轮后立刻处理）或 `followUp`（当前轮结束后处理）。队列有 `revision`，编辑与取回要求 `revision` 匹配。取消通过 `CancellationToken` 传到模型请求和每个工具；取消后发出 `done` 并保留已产生的内容。进程重启不恢复运行中的任务。

### 并发约束

同一会话同一时间只有一个活跃运行。多个会话可并行。工具并行度由工具声明（`parallel`/`sequential`）决定，同一画布的写操作按序（由 `app` 的画布工具保证）。

## 契约（Contracts）

状态：**草案，未冻结**。

### 对外提供

```rust
pub struct AgentRuntime { }
impl AgentRuntime {
    pub fn new(dependencies: AgentDependencies) -> Self;
    pub async fn open_session(&self, workspace: WorkspaceId, file: Option<SessionFile>) -> Result<SessionHandle, AgentError>;
    pub async fn send(&self, session: &SessionHandle, message: UserMessage, options: RunOptions) -> Result<RunHandle, AgentError>;
    pub async fn stop(&self, run: &RunId) -> Result<(), AgentError>;
    pub fn subscribe(&self, session: &SessionHandle) -> EventStream;
    pub async fn queue(&self, session: &SessionHandle) -> AgentQueue;
    pub async fn edit_queued(&self, session: &SessionHandle, command: QueueCommand) -> Result<(), AgentError>;
    pub async fn apply(&self, session: &SessionHandle, command: AgentCommand) -> Result<(), AgentError>;
    pub async fn automations(&self, workspace: WorkspaceId) -> Vec<Automation>;
    pub async fn update_automation(&self, workspace: WorkspaceId, command: AutomationCommand) -> Result<Automation, AgentError>;
    pub async fn answer(&self, call: QuestionId, answer: Answer) -> Result<(), AgentError>;
}

pub struct UserMessage { pub id: String, pub content: String, pub attachments: Vec<Attachment>, pub mentions: Vec<Mention>, pub delivery: Option<Delivery> }

pub struct RunOptions { pub provider_id: String, pub model_id: String, pub thinking: ThinkingLevel, pub plan_mode: bool }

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
    Done,
}

pub trait Tool: Send + Sync {
    fn definition(&self) -> ToolDefinition;
    async fn execute(&self, call: ToolInvocation, context: ToolContext) -> Result<ToolOutput, ToolError>;
}

pub struct ToolDefinition { pub name: String, pub description: String, pub parameters: serde_json::Value, pub execution: ExecutionMode }
pub enum ExecutionMode { Parallel, Sequential }
```

事件的字段与旧版 `AgentEvent` 对应（见 master 参考），`ui` 用它重建界面；Rust 版把 `canvasCall` 去掉，因为画布工具现在就是普通 `Tool`。

### 需要的端口

| 端口 | 由谁实现 | 作用 |
|---|---|---|
| `SessionStore` | `app`（经 `workspace`） | 列出、读取、追加条目、原子改写会话文件；只收发字节与条目 |
| `Tool`（每个工具一个实现） | `app` 与 `connectors`/`media` 的适配 | 画布、工作区、素材、浏览器、搜索、抓取、ffmpeg、技能管理、提问等 |
| `SkillCatalog` | `app` | 列出技能与读取 `SKILL.md` |
| `TeamCatalog` | `app` | 读取团队定义（`team.json`、成员说明、知识库） |
| `Clock` | `app` | 自动化与重试的时间，测试注入假时钟 |
| `QuestionSink` | `app` → `ui` | 工具提问转交界面并等待回答 |

测试用内存实现（假 `SessionStore`、脚本化的假 `TextClient`、假 `Tool`、假 `Clock`）。

### 事件与错误

`AgentError`（`#[non_exhaustive]`，稳定码）：`agent.session_not_found`、`agent.session_invalid`（会话文件损坏或版本不支持）、`agent.run_active`（同一会话已有运行）、`agent.model_unavailable`、`agent.provider_error`（携带 `providers` 的码）、`agent.tool_failed`、`agent.context_overflow`、`agent.queue_conflict`（`revision` 不匹配）、`agent.invalid_command`、`agent.cancelled`。工具错误作为工具结果回给模型，不终止运行，除非是取消。

### 数据格式

- 会话：`<工作区>/.agent/sessions/<名>.jsonl`，见"设计"。
- 自动化：旧版存放位置与结构待核对（`automations.ts` 读写 `cwd` 下的文件），字段按 `AgentAutomation`：`id`、`revision`、`name`、`prompt`、`schedule`、`sessionFile`、`providerId`、`modelId`、`thinkingLevel`、`enabled`、`createdAt`、`nextRunAt`、`runs[]`。
- 团队、技能：见 master 参考；`resources/` 下的内置团队与技能原样复用。
- 提及：`{id, label, source: canvas{...} | asset{path}, dataType, value}`。

### 并发与线程

运行在 `tokio`；`AgentRuntime` 可克隆、`Send + Sync`。事件流有界，订阅者落后时丢弃旧事件并发出"需要刷新"标记（`ui` 用会话快照重建）。所有对外方法不阻塞调用线程。

### 稳定性

事件与命令为 `#[non_exhaustive]`；新增事件对旧订阅者是安全的。

## 对其他模块的要求

- `app` 把画布、工作区、素材等操作注册成 `Tool`；不要把 `Canvas*` 类型传进本模块。
- `ui` 用事件重建界面；快照来自 `SessionStore` 读出的会话，而不是依赖事件完整。
- 日志：运行与会话各开 span（`run_id`、`session_id`）；不记录提示词、回复、工具参数与结果内容，只记录条数、字节数、模型 ID、耗时、重试次数、结束原因。

## 验收与测试

`cargo test -p agent`，使用脚本化假模型与假工具，不联网：

- **旧会话兼容**：来自 master 的真实 JSONL 会话（含分支、压缩、自定义条目、子 Agent、目标轮次；已脱敏）能打开、续写，读后写回未知条目与字段不丢。
- **对话循环**：文本、思考、多轮工具、并行与顺序工具、工具错误回给模型、提问暂停与回答、重试退避与片段替换、压缩触发、上下文溢出。
- **取消**：模型流中、工具执行中、提问等待中、子 Agent 中、排队消息；取消后状态一致，已产生内容保留。
- **队列**：steer 与 followUp；编辑与取回的 `revision` 冲突；已被取走的消息不可编辑。
- **计划与目标**：计划模式只读、批准后执行；目标状态机与 `revision`、`maxRounds`、受阻。
- **子 Agent 与团队**：委派授权、汇报、同伴消息、`inputRequired`、团队成员读取（含会话损坏时拒绝授权）。
- **自动化**：四种调度的 `nextScheduleAt`（时区与夏令时）、重启后不重复投递、认领原子性、取消与暂停。
- **Pi 补丁行为**：逐条补丁行为各有对应用例（取消、队列、重试、压缩）。
- **事件完整性**：由事件重放得到的界面状态等于由会话文件重建的状态。
- **提示词**：`buildSystemPrompt` 条件块与插值的快照；长度上限。
- **日志**：没有提示词或回复内容进入 `info` 及以上。

## 待定问题

- **Pi 行为说明**：整理 Pi 0.85.1 及两处补丁的行为说明与会话格式（`MIGRATION_PLAN.md` 已列为待办），是本模块开工的前置。需要所有者提供或确认获取 Pi 源码的方式。
- **压缩算法**：沿用 Pi 的摘要式压缩还是重新设计；是否要与旧压缩结果可互读。
- **令牌估算**：用 `tiktoken-rs` 还是字符粗估；不同供应商的差异。
- **自动化存放位置**：核对 `automations.ts` 后写明路径与格式；多窗口时由谁认领。
- **自动化在应用关闭时**：旧版是独立服务单进程；桌面应用关闭后是否还运行（建议不运行，启动时补跑策略待定）。
- **长期记忆工具**：`tools/memory.ts` 的存储位置与迁移。
- **记忆与技能管理工具**：归 `agent` 还是 `app`；建议 `app`，经 `Tool` 注入。
