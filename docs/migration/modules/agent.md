# `agent`

> 优先级：P1　负责 agent：未分配　类型：业务 crate　位置：`crates/agent/`

本规格定义 `crates/agent/` 的运行时契约、旧会话兼容与模块验收。实施见 [agent 施工单](../tasks/agent.md)。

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
| `apps/server/src/agent/runtime/plan.ts`（`createPlanTool`）、`apps/server/src/agent/runtime/goal.ts`（`applyGoalCommand`） | 计划模式：开启后只读，方案完整后调用 `exit_plan_mode` 提交 Markdown，批准才执行；目标：`id`、`revision`、`objective`、`status`、`rounds`、`maxRounds`、`reason`、`running`，命令 `create` 不需要引用；`edit/pause/resume/clear` 需 `id` 与 `revision` 匹配 | 全部状态机与乐观并发（`revision`） | 无 |
| `apps/server/src/agent/runtime/subAgent.ts`、`apps/server/src/agent/runtime/delegation.ts`、`apps/server/src/agent/runtime/agentTeam.ts`（`getAgentTeam`）及 `apps/server/src/agent/tools/subAgent.ts`、`apps/server/src/agent/tools/agentTeam.ts`、`apps/server/src/agent/tools/report.ts` | 子 Agent、团队、委派与累计用量 | 授权、汇报、同伴消息、`inputRequired`；遇到提问时暂停该批后续操作 | 无 |
| `apps/server/src/agent/runtime/automations.ts`（`readStore`、`saveStore`、`launch`、`execute`、`restoreSchedule`、`startAutomations`、`stopAutomations`）、`apps/server/src/agent/runtime/schedule.ts`（`automationSchema`、`nextScheduleAt`）及 `apps/server/src/agent/tools/automation.ts` | 自动化格式校验、认领、定时、手动派发、关停和恢复 | 一次提交运行 ID、手动队列请求与下次时间；切换系统时间后重算、会话忙时稍后尝试；重启标记中断 | SDK 调用和在单 JS 事件循环中同步记账的实现 |
| `apps/server/src/utils/conf/index.ts`（`configDirectory`、`config`）、`apps/desktop/src/connection.ts`（`createDesktopConnection`） | 设置数据目录与桌面调度器的启动、退出时机 | 自动化文件和 `settings.json` 同级；生命周期由宿主驱动 | HTTP 宿主 |
| `apps/server/src/agent/runtime/mentions.ts`（`snapshotMentions`）、`apps/server/src/agent/runtime/imageAttachments.ts`（`getAgentImageReference`、`saveAgentImage`）、`apps/server/src/agent/runtime/delivery.ts`（`configureAgentDelivery`）、`apps/server/src/agent/mentionFiles.ts`、`apps/server/src/agent/mentionSources.ts` | `@` 提及、图像附件引用与消息投递 | 提及、外置图像和消息来源的数据形状 | JS SDK 钩子 |
| `apps/server/src/utils/personalization.ts`（`readDocument`、`saveDocument`、`isMemoryEnabled`）、`apps/server/src/agent/runtime/resources.ts`（`createAgentResources`） | 全局指令与长期记忆 | 数据根路径、默认开关、内容修订与提示词注入 | JS SDK 资源钩子 |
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
| 时间与调度 | `chrono` 0.4、`chrono-tz` 0.10 | 保留旧调度的夏令时与周序；等待与墙钟由 `Clock` 端口隔离，测试注入假时钟 |
| 令牌估算 | Pi 0.85.1 与 CJK 补丁的字符估算 | 首先复现旧压缩触发点与切分点，供应商实际用量从 `providers` 获取 |
| JSON Schema | 内部 draft-07 子集校验 | 校验工具参数的类型、必填、枚举、对象、数组与组合关键字；不引入额外依赖 |
| 错误 | `thiserror` | |
| 标识与哈希 | `uuid` 1（`v4`）、`sha2` 0.10 | 会话条目 ID、运行来源 ID、附件与思考块内容哈希 |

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
| 扩展记录 | `custom.{customType,data?}` 保存状态。`custom_message.{customType,content,display,details?}` 还参与上下文投影。未知 `customType`、未知字段和未知条目必须原样往返。 |

Openflow 扩展记录及其投影规则：

| `customType` / 记录 | 内容 | 投影或行为 |
|---|---|---|
| `openflowAttachments`、`openflowUserMessage` | `messageId`、`content`、`attachments`、`mentions`、`delivery`、`automation`、`queueId` | 用户原文、附件、提及和投递来源；快照按 `messageId` 关联用户消息 |
| `openflowDeletedUser`、`openflowDeletedEntry` | 可选 `data.delivery` | 保留节点与 `parentId`，历史投影不显示正文 |
| `openflowSubAgent`、`openflowSubAgentInfo` | `file`、`runId`、`parentFile`、`name`、`task`、`status`、`result`、模型与思考档 | 父会话记录委派，子会话记录身份；同一 `file` 以最后一条为准 |
| `openflowPlanMode` | bool | 当前分支的计划模式开关 |
| `openflowGoal` | 目标对象或 `null` | 目标状态机；`revision` 随每轮和每条命令递增 |
| `openflowGoalRound` | 轮次说明正文（`custom_message`） | 任务边界，`GoalRound { reply_to }` 使用该条目的 ID |
| `openflowReasoning` | `{ thinkingLevel }` | 当前思考档；新运行写入，旧会话缺省为 `off` |
| `openflowRetriedMessage` | `{ messageId }` | 历史投影隐藏被重试替换的失败 assistant 片段 |
| `openflowTiming` | `{ outputTokens, decodeMs }` | 统计 tokens/s；只记录有首个内容增量的生成 |
| `openflowImageAttachment` | `ImageReference` | 外置图片引用；请求投影按引用读取原图或发送版 |
| `openflowImageOffload` | `{ images, thinking }` | 记录已移出请求预算的图片与需要丢弃的思考块 |
| `openflowInterrupted` | 工具结果 `details` 中的 bool | 工具被取消时标记 `Interrupted`，不当作普通失败 |
| `agentMessage`、`subAgentReport` | 同伴消息 / 子 Agent 上报的 `details` | 作为 assistant 投影，`startsTurn` 改变任务边界 |
| `session_info`、`model_change`、`thinking_level_change`、`label`、`compaction`、`branch_summary` | Pi 0.85.1 记录 | 名称、模型、思考档、标签、压缩与分支摘要按会话文件规则处理 |

当前实现写入 `openflowUserMessage`、`openflowDeletedUser`、`openflowDeletedEntry`、`openflowSubAgent`、`openflowSubAgentInfo`、`openflowPlanMode`、`openflowGoal`、`openflowGoalRound`、`openflowReasoning`、`openflowTiming`；读取并投影 `openflowRetriedMessage`、`openflowImageAttachment`、`openflowImageOffload`、`openflowInterrupted`。`openflowImageAttachment` 和 `openflowImageOffload` 的写入缺口列在待定问题。

v1 的顺序条目按 Pi 迁移规则补为链式 ID，并将压缩的 `firstKeptEntryIndex` 映射为 `firstKeptEntryId`。v2 的 `message.role:"hookMessage"` 读为 v3 的 `custom`。初次打开只构建内存视图，首次显式保存时经 `SessionStore` 按已读修订原子写入迁移后的版本。保持未知字段和未知条目，展示损坏文件时只用可确认的条目。无法确认结构或版本超前时拒绝续写和重写。Pi 的容错解析会跳过破损行，因此不能用于证明重写安全。参照发布包 `dist/core/session-manager.js`、`dist/core/session-manager.d.ts` 和 `pi-ai/dist/types.d.ts`。 [Pi 0.85.1 会话管理源码](https://github.com/earendil-works/pi/blob/v0.85.1/packages/coding-agent/src/core/session-manager.ts)

新写入的 assistant 思考块可带可选扩展 `openflowReasoningReplay`，保存 `providerId`、`protocol`、`connectionRevision` 和原样 `data`。协议要求保留但没有可见思考文本时，允许以空文本关联该块。旧会话中的供应商签名保留原字段。回传前由 `agent` 核对当前已授权的供应商、协议及连接修订。`app` 在实际开启流时用同一份已解析连接配置复核，地址、账户或凭据变更后必须使用新修订。来源不明或任一项改变时省略不透明数据，仅保留允许的可见内容。只有正常结束并提交的 assistant 块可用于回传，失败或取消请求的块只用于恢复可见历史。快照、事件、工具参数、摘要输入与日志均排除不透明数据。

### 历史操作、附件与长期记忆

- 列表只显示工作区能力根内的合法会话文件。创建和分支独占发布完整 JSONL。改名追加 `session_info`，重发按当前分支上的用户消息 ID 取回原文、附件和提及。删除消息经宿主取得操作确认，保留旧版删除占位与节点关系。忙碌会话拒绝历史改写。磁盘修订冲突保留原件并要求调用方重取快照。
- 外置图像引用沿用 `openflowImage`，包含 `id`、`path`、`sourcePath`、`mimeType`、`bytes` 和可选 `note`。原图和发送版都使用 `.agent/attachments/<sha256>.<ext>`。读取请求素材时经已授权的工作区附件端口核对长度、格式和哈希。复用已存在的附件前校验内容。`AttachmentStore::publish` 接收原图字节和 `max_send_bytes`，由宿主适配器生成发送版、维护缓存并返回引用；`agent` 不引入图像缩放依赖。缩放或发送预算不足时保留原图及引用，根据旧版规则省略超预算的请求副本。
- 全局指令读取数据根的 `AGENTS.md`。长期记忆读取 `memories/memory.md`，仅当旧设置 `settings.personalization.memoryEnabled` 明确为 `false` 时关闭注入及工具。宿主注入已授权的读取资源及 `memory` 工具。记忆工具只访问该文件，保留旧版 20000 UTF-16 码元上限、去除前导 BOM 后的 SHA-256 工具修订和读后条件写入。宿主另校验磁盘目录项与内容修订，冲突时保留现有内容。

### 一轮对话

1. 登记运行（`RunId`），此后立即可以停止。等待宿主登记任务与绑定能力，再开始准备模型请求。
2. 组装请求：系统提示词（用户自定义的系统提示词，上限 50000 字符）、技能目录、历史、`@` 提及展开、图片附件按大小预算处理。
3. 流式消费 `providers::TextEvent`，转成 `AgentEvent`。文本与思考分别使用供应商的块 ID，并在运行投影中添加请求范围以避免重试冲突。`ReasoningReplay` 按绑定的思考块保存，视为会话私有内容。`providers` 按调用 ID 拼装工具参数并验证 JSON，`agent` 使用完整参数校验工具 schema。按模型声明顺序收集本轮完整调用，仅 `Finished { reason: FinishReason::ToolCalls }` 且所有调用都已完成时调度。过滤、长度截断和未知结束原因阻止派发。取消、流中断或参数不完整均不派发该批调用。 [模型供应商规格](providers.md)
4. 工具注册表按名字拒绝重名。调用查表、验证参数、校验运行权限后才能进入宿主。未知工具、参数错误和拒绝授权作为结构化工具结果交回模型。按模型顺序把连续的 `Parallel` 调用作为一批，`Sequential` 为前后屏障。需要审批或提问的工具使用 `Sequential`，等待期间暂停后续派发。审批与回答绑定项目、会话、运行和调用 ID，只有 `app` 能提交用户交互结果。宿主在实际副作用前再次核对当前授权和取消，并核对审批仍对应原参数与目标。
5. 在派发变更前持久化 assistant 的完整调用记录。结果持久提交后才继续下一次请求。已有调用记录但缺少工具结果时保留原记录，恢复只投影待核对状态，不自动派发该调用。同一运行中以请求范围和调用 ID 保证每个调用至多派发一次。无工具调用时结束。
6. 文本请求的自动重试由 `agent` 驱动，供应商客户端单次调用只发送一次。仅对临时网络错误、限流或临时服务失败退避。每次重试前核对取消、运行归属和授权。默认最多重试三次，退避 2、4、8 秒，有效限流等待时间可以延长等待但不得超过请求期限。插话打断等待，含插话的下一轮按新请求处理。真正开始替换生成时才处理旧失败片段，原始记录与用量保留。已经派发的工具永远由原调用结算，已落盘结果继续进入上下文。
7. 上下文接近上限时按 Pi 令牌估算、CJK 补丁和切分规则压缩。压缩期间发出 `compaction` 事件。摘要为空、失败或取消时保留原上下文。摘要落盘后更新上下文投影，保留完整历史。
8. 收尾时交付 `stats` 与唯一的结构化运行结果。`app` 登记任务终态。局部错误、用户请求取消和真正的执行结果分别处理，保留已提交的会话内容。

### 队列与取消

运行中的新消息进入 `steering` 或 `followUp`。取消后由会话保留未取出的用户消息和最后的队列修订，调用方仍可按原运行 ID 取回。下一次启动只消费明确提交的消息，旧运行队列不会静默并入。`steering` 在安全的下一次模型请求前注入，`followUp` 在当前循环原本将结束时续跑。队列有 `revision`，编辑、取回与改派按消息身份和版本原子匹配；已经被 runtime 取走的消息即使尚未在界面显示，也不能再次编辑或移除。

`CancellationToken` 在授权、初始化、请求、工具、提问、子运行和压缩阶段传递。收到取消时停止发起下一次生成、重试或额外压缩，按 Pi 补丁顺序保存已取出的自定义消息；仍在队列的自定义消息移交给会话收尾处理。未发出的用户队列消息仍可由界面取回。已产生内容与取消前完成的操作保留。已得到的结果先完成必要的持久提交，主动停止等待不能覆盖已确定的结果。已派发的变更若不能确认结果，或确认副作用后无法提交会话结果记录，运行以 `ResultUnknown` 收尾，携带稳定码，由 `app` 交给用户核对。普通会话运行在重启后从已保存历史恢复界面，继续生成由用户选择。

### 计划、目标与团队

- 计划状态沿用当前分支的 `openflowPlanMode`，值只有 bool，不引入额外的“模式修订”。激活时只允许声明只读且经宿主确认的能力，以及请求用户审阅计划。限制同时应用于工具执行入口与子运行权限。提交计划须为带一级标题的 Markdown，旧版长度上限为 64000。用户批准后持久提交退出状态，同一运行的下一次请求才开放写能力。拒绝、取消和写入失败均保留计划模式。审阅与会话、分支及当前工具调用绑定；计划模式关闭、项目关闭或调用已结束时旧批准失效。计划开启与工具提交使用同一权限检查边界，已经提交的操作按原结果保留。
- 目标命令按 `id` 和 `revision` 比对，沿用 `active/paused/completed/blocked` 与默认 256 轮；`create` 不带 `revision`，仅在已有未完成目标时拒绝，`edit/pause/resume/clear` 才使用 `id` 与 `revision`。仅主会话发起目标执行，每轮递增并记录 `openflowGoalRound` 后开始请求。显式暂停、清除、达上限与失败按旧状态机收尾。仅当前目标轮次可上报完成或受阻，受阻需要理由且至少尝试三轮。继续已取消或中断的目标须由用户发起。
- 子会话身份由已授权的工作区、父会话记录和子会话元数据共同证明。同一工作区中的会话文件名只用于查找。父子关系缺失、不一致或会话损坏时拒绝委派、上报和同伴消息。子运行继承并可进一步收窄父运行权限，多级运行的取消沿父子关系传播。
- 团队解析沿用 `team.json`、成员 Markdown 与知识库。父会话记录 `openflowSubAgent`，子会话记录 `openflowSubAgentInfo`。上报与同伴消息经目标会话持久提交后投影，等待补充输入时报告 `inputRequired` 并暂停后续操作，恢复使用同一已授权的会话。子 Agent 的结果与用量按运行 ID 归并一次。

### 自动化调度、认领与恢复

1. `app` 通过已打开的数据根取得调度所有权。每个根最多有一个调度器，各应用进程竞争同一份独占租约，窗口打开或关闭不改变所有权。自动化记录的 `directory` 必须对应已授权的工作区根，会话在该根内单独校验。`AutomationStore::workspace_for_directory` 把旧绝对路径解析为当前 `WorkspaceId`；`agent` 只按该结果过滤和授权，不自行解释路径。匹配失败时保留记录并报告。
2. `once` 使用严格晚于当前时间的 UTC 毫秒；`interval` 以 `createdAt` 为锚点，间隔 300 至 2147483647 秒；`daily` 和 `weekly` 使用 `HH:mm` 与有效 IANA 时区，周一至周日为 1 至 7。夏令时跳过不存在的墙上时间，重复墙上时间取较早的一次。按最早到期项安排定时器，存在待执行时间时最迟每 60 秒用墙钟重算，空队列不轮询。
3. 读取持久快照并验证任务 `id`、`revision` 和当前运行。手动请求由持久 `manual:true` 表示。以一次带磁盘修订比对的原子替换写入新的 `run.id` 和 `running`、消费 `manual`，若当前调度项到期则推进 `nextRunAt` 或关闭一次性调度。收到持久写入成功确认后才开始运行，冲突时重读。已发现绑定会话繁忙则保留待投递状态，约 3 秒后复查。若运行准备阶段再次遇到会话锁，仅在能够确认本次请求未接受也未发出且认领仍匹配时退回或重排。
4. 绑定 `sessionFile` 的任务续用已授权的主会话。没有绑定时为每个运行新建会话，将生成的文件名按 `run.id` 持久化后才发请求。在会话原始用户消息记录中保存关联 `{taskId, runId, name}`。运行结果按 `run.id` 合并到最新快照，保留并发产生的调度编辑。运行期间错过的重复时段向前合并；没有已认领运行的过期事项在启动时最多执行一个到期实例。
5. 退出时先停止派发，再传播取消并在退出期限内提交结果。启动后取得同一数据根的所有权，检查并修复遗留的 `running` 为 `interrupted`（已有持久 `cancelledAt` 时为 `cancelled`），保留推进过的 `nextRunAt` 和已有会话内容。认领成功但未派发、已派发但终态写入失败，均不得在恢复时自动重放同一次运行。用户显式重试生成新运行 ID，旧记录保留。
6. 暂停阻止未来调度，正在运行的任务可收尾。取消同步持久化禁用与清除手动队列，向运行中的任务发取消请求。删除需要针对该记录的明确确认且任务没有正在执行的运行。损坏或普通读写失败阻止继续认领，保留原文件并给 `app` 可恢复的类型化状态。

### 并发约束

同一会话同一时间只有一个活跃运行。多个会话可并行。工具并行度由工具声明（`parallel`/`sequential`）决定，同一画布的写操作按序（由 `app` 的画布工具保证）。

## 契约（Contracts）

### 对外提供

```rust
use futures::future::BoxFuture;
use std::time::Duration;
use types::{CancellationToken, RunId};

pub struct AgentRuntime { }
impl AgentRuntime {
    pub fn new(dependencies: AgentDependencies) -> Result<Self, AgentError>;
    pub async fn open_session(&self, workspace: WorkspaceId, file: Option<SessionFile>) -> Result<SessionHandle, AgentError>;
    pub async fn list_sessions(&self, workspace: &WorkspaceId) -> Result<Vec<SessionSummary>, AgentError>;
    pub async fn send(&self, session: &SessionHandle, message: UserMessage, options: RunOptions) -> Result<SendOutcome, AgentError>;
    pub async fn stop(&self, run: &RunId) -> Result<(), AgentError>;
    pub async fn subscribe(&self, session: &SessionHandle) -> Result<(SessionSnapshot, EventStream), AgentError>;
    pub async fn queue(&self, session: &SessionHandle) -> Result<AgentQueue, AgentError>;
    pub async fn edit_queued(&self, session: &SessionHandle, command: QueueCommand) -> Result<QueueOutcome, AgentError>;
    pub async fn apply(&self, session: &SessionHandle, command: AgentCommand) -> Result<CommandOutcome, AgentError>;
    pub async fn start_automations(&self) -> Result<(), AgentError>;
    pub async fn stop_automations(&self, timeout: Duration) -> Result<(), AgentError>;
    pub async fn automations(&self, workspace: WorkspaceId) -> Result<Vec<Automation>, AgentError>;
    pub async fn update_automation(&self, workspace: WorkspaceId, command: AutomationCommand) -> Result<Vec<Automation>, AgentError>;
}

#[non_exhaustive]
pub enum SendOutcome {
    Prepared(RunHandle),
    Queued { run_id: RunId, message_id: String, queue_revision: u64 },
}

pub type RunCompletion = BoxFuture<'static, RunOutcome>;

pub struct RunHandle { }
impl RunHandle {
    pub fn id(&self) -> &RunId;
    pub fn start(&self) -> Result<(), AgentError>;
    pub fn completion(&self) -> RunCompletion;
}

#[non_exhaustive]
pub enum CommandOutcome {
    SessionChanged(SessionSnapshot),
    Branched(SessionHandle),
    Prepared(RunHandle),
}

pub struct EventStream { }
impl EventStream {
    pub async fn next(&mut self) -> Option<SessionDelivery>;
}

#[non_exhaustive]
pub enum SessionDelivery {
    Event { sequence: u64, event: AgentEvent },
    ResyncRequired,
}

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
    Error { error: AppError },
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
    fn execute(&self, call: ToolInvocation, context: ToolContext) -> BoxFuture<'_, Result<ToolOutput, ToolError>>;
}

pub enum ExecutionMode { Parallel, Sequential }
pub enum ToolAccess { ReadOnly, Mutating }

#[non_exhaustive]
pub enum RunOutcome {
    Completed,
    Failed(AgentError),
    Cancelled,
    Interrupted,
    Limited(AgentError),
    ResultUnknown(AgentError),
}

pub type ModelEvents = futures::stream::BoxStream<'static, Result<providers::TextEvent, providers::ProviderError>>;

pub trait ModelStream: Send + Sync {
    fn stream(&self, selection: ModelSelection, request: providers::TextRequest, cancel: CancellationToken)
        -> BoxFuture<'_, Result<ModelEvents, providers::ProviderError>>;
}

pub trait SessionStore: Send + Sync {
    fn list(&self, workspace: WorkspaceId) -> BoxFuture<'_, Result<Vec<SessionFile>, AgentError>>;
    fn load(&self, workspace: WorkspaceId, file: SessionFile) -> BoxFuture<'_, Result<StoredSession, AgentError>>;
    fn create(&self, workspace: WorkspaceId, file: SessionFile, bytes: Vec<u8>)
        -> BoxFuture<'_, Result<SessionRevision, AgentError>>;
    fn replace(&self, workspace: WorkspaceId, file: SessionFile, expected: SessionRevision, bytes: Vec<u8>)
        -> BoxFuture<'_, Result<SessionRevision, AgentError>>;
}

pub trait AttachmentStore: Send + Sync {
    fn read(&self, workspace: WorkspaceId, reference: ImageReference, cancel: CancellationToken)
        -> BoxFuture<'_, Result<Vec<u8>, AgentError>>;
    fn publish(&self, workspace: WorkspaceId, image: ImageInput, cancel: CancellationToken)
        -> BoxFuture<'_, Result<ImageReference, AgentError>>;
}

pub trait QuestionSink: Send + Sync {
    fn ask(&self, request: QuestionRequest, cancel: CancellationToken)
        -> BoxFuture<'_, Result<QuestionAnswer, AgentError>>;
}

pub trait SkillCatalog: Send + Sync {
    fn load(&self, workspace: WorkspaceId, cancel: CancellationToken)
        -> BoxFuture<'_, Result<PromptResources, AgentError>>;
}

pub trait TeamCatalog: Send + Sync {
    fn load(&self, workspace: WorkspaceId, team_id: String, cancel: CancellationToken)
        -> BoxFuture<'_, Result<TeamDefinition, AgentError>>;
}

pub trait Clock: Send + Sync {
    fn wall_time_ms(&self) -> i64;
    fn sleep(&self, duration: Duration, cancel: CancellationToken) -> BoxFuture<'_, ()>;
}

pub trait RunAdmission: Send + Sync {
    fn bind(&self, run: InternalRun, completion: RunCompletion, cancel: CancellationToken)
        -> BoxFuture<'_, Result<(), AgentError>>;
}

pub trait AutomationStore: Send + Sync {
    fn claim_scheduler(&self) -> BoxFuture<'_, Result<Box<dyn AutomationLease>, AgentError>>;
    fn load(&self) -> BoxFuture<'_, Result<AutomationSnapshot, AgentError>>;
    fn workspace_for_directory(&self, directory: &str)
        -> BoxFuture<'_, Result<Option<WorkspaceId>, AgentError>>;
}

pub trait AutomationLease: Send + Sync {
    fn replace<'lease>(&'lease self, expected: &'lease AutomationRevision, bytes: &'lease [u8])
        -> BoxFuture<'lease, Result<AutomationRevision, AgentError>>;
}
```

```rust
pub struct WorkspaceId(String);
pub struct SessionFile(String);
pub struct SessionRevision(String);
pub struct AutomationRevision(String);
pub struct SessionHandle { }
pub struct SessionSummary {
    pub file: SessionFile,
    pub session_id: SessionId,
    pub name: Option<String>,
    pub modified_ms: i64,
    pub message_count: usize,
    pub readonly: bool,
    pub parent_file: Option<SessionFile>,
    pub running: bool,
    pub run_id: Option<RunId>,
}
pub struct StoredSession { pub bytes: Vec<u8>, pub revision: SessionRevision }
pub struct SessionSnapshot {
    pub sequence: u64,
    pub file: SessionFile,
    pub session_id: SessionId,
    pub name: Option<String>,
    pub messages: Vec<SessionMessage>,
    pub plan: PlanState,
    pub goal: Option<GoalState>,
    pub sub_agents: Vec<SubAgentView>,
    pub provider_id: Option<String>,
    pub model_id: Option<String>,
    pub thinking_level: Option<providers::ThinkingLevel>,
    pub parent_file: Option<SessionFile>,
    pub running: bool,
    pub scheduled: bool,
    pub run_id: Option<RunId>,
    pub queue: AgentQueue,
    pub stats: AgentStats,
    pub context_usage: Option<ContextUsage>,
    pub readonly: bool,
    pub terminal: Option<RunOutcome>,
}
pub struct SessionMessage {
    pub id: String,
    pub entry_id: String,
    pub role: SessionMessageRole,
    pub content: String,
    pub parts: Vec<MessagePart>,
    pub reply_to: Option<String>,
    pub error: Option<AppError>,
    pub streaming: bool,
    pub attachments: Vec<Attachment>,
    pub mentions: Vec<AgentMention>,
    pub automation: Option<AutomationSource>,
    pub queue_id: Option<String>,
    pub delivery: Option<DeliveryMode>,
    pub report: Option<ReportView>,
    pub peer_message: Option<PeerMessageView>,
}
pub struct ModelSelection {
    pub provider_id: String,
    pub protocol: providers::Protocol,
    pub model_id: String,
    pub thinking_level: providers::ThinkingLevel,
    pub connection_revision: String,
    pub context_window: u64,
    pub max_output_tokens: u64,
}
pub struct RunOptions { pub delivery: Option<DeliveryMode>, pub selection: Option<ModelSelection> }
pub struct UserMessage { pub content: String, pub attachments: Vec<Attachment>, pub mentions: Vec<AgentMention>, pub automation: Option<AutomationSource> }
pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    pub prompt_snippet: Option<String>,
    pub prompt_guidelines: Vec<String>,
    pub parameters: serde_json::Value,
    pub execution_mode: ExecutionMode,
    pub access: ToolAccess,
    pub timeout: Option<Duration>,
}
pub struct ToolContext {
    pub run_id: RunId,
    pub session: SessionHandle,
    pub cancel: CancellationToken,
    pub questions: Arc<dyn QuestionSink>,
}
pub struct PromptResources {
    pub instructions: String,
    pub global_instructions: String,
    pub memory: Option<String>,
    pub skills: Vec<SkillEntry>,
    pub system_prompt: Option<String>,
    pub platform: String,
    pub time_zone: String,
}
pub struct GoalState {
    pub id: String,
    pub revision: u64,
    pub objective: String,
    pub status: GoalStatus,
    pub rounds: u32,
    pub max_rounds: u32,
    pub reason: Option<String>,
    pub running: bool,
}
pub enum AgentCommand {
    Rename { name: String, expected: Option<SessionRevision> },
    Branch { entry_id: Option<String>, reply_to: Option<String> },
    Resend { message_id: String, options: RunOptions },
    DeleteMessages { entry_ids: Vec<String>, reply_to: Option<String> },
    Compact { instructions: Option<String>, options: RunOptions },
    Plan { enabled: bool },
    Goal(GoalCommand),
    StartGoal { id: String, revision: u64, options: RunOptions },
}
pub enum RunOutcome { Completed, Failed(AgentError), Cancelled, Interrupted, Limited(AgentError), ResultUnknown(AgentError) }
```

`AgentRuntime::new` 返回 `Result<Self, AgentError>`，重复工具名返回 `agent.tool_duplicate`。`WorkspaceId` 由宿主分配，同时作为会话 header 的 `cwd`；它不授权访问路径，实际读写仍由 `SessionStore`、`AttachmentStore` 验证。`SessionSummary::name` 不包含“新对话”等界面文案，由 `ui` 回退。

| 类型 | 字段与行为 |
|---|---|
| `WorkspaceId`、`SessionFile`、`SessionHandle` | `WorkspaceId` 是宿主分配的活动工作区身份。`SessionFile` 验证文件名。`SessionHandle` 绑定工作区、文件与会话 ID，同一目录项的别名共享运行槽。工作区关闭时由宿主撤销访问。 |
| `SessionSummary`、`StoredSession`、`SessionRevision` | 列表项含文件名、会话 ID、可选显示名、最后活动时间、消息数、只读状态、父会话、运行状态与运行 ID；不显示子 Agent 会话。`StoredSession` 含完整字节与不透明修订。宿主修订同时验证目录项身份和内容。缺失、损坏与普通读失败分别处理。 |
| `UserMessage`、`RunOptions`、`ModelSelection` | 消息含原文、最多 20 个经宿主校验的附件、提及与自动化来源；消息 ID 在首次持久化时生成。运行选项含投递模式与模型选择；模型选择含供应商 ID、协议、模型 ID、思考档、连接修订、上下文窗口与输出上限。新运行要求有效模型选择，追加消息沿用当前运行配置。 |
| `QueueCommand`、`QueueOutcome` | 编辑、取回、改派使用当前 `run_id`、消息 ID 与队列修订。成功返回更新后的队列与被操作消息；排队消息只允许文字。修订失配或消息已出队返回冲突。 |
| `AgentCommand`、`CommandOutcome` | 重命名、分支、重发、删除消息、显式压缩、计划与目标命令。分支返回新会话句柄，重发、压缩与主动开始目标轮次返回预备运行句柄，其余返回更新后的会话状态。历史改写使用已读修订，破坏性操作经宿主确认。 |
| `SessionSnapshot`、`EventStream` | 快照含序号、历史投影、在途块、队列、计划、目标、子会话、运行状态和可见终态。建立快照与注册订阅共用观察边界。有界流掉队先交付一次 `ResyncRequired` 再结束。 |
| `ToolDefinition`、`ToolInvocation`、`ToolContext`、`ToolOutput` | 定义含名称、模型说明、参数 schema、`prompt_snippet`、`prompt_guidelines`、执行模式、访问类别和超时。调用包含模型调用 ID 与完整参数。上下文包含所属运行、已授权会话、取消令牌和 `QuestionSink`，让内置或宿主工具按当前调用提问。返回协议无关的内容与结果状态。 |
| `ImageInput`、`ImageReference` | 输入含调用方指定的图片 ID、内容和 MIME，输出含历史附件引用所需字段。无效引用、摘要不符和超限使用类型化错误，读取失败不修改历史。 |
| `QuestionRequest`、`QuestionAnswer` | 请求含归属、等待期限和表单或计划内容。宿主只接受当前请求对应的用户答复。取消或超时清除待答项，迟到的答复返回失效。 |
| `InternalRun` | 包含运行 ID、已授权工作区与会话、来源及来源关联 ID。来源区分子运行的父运行和调度的持久认领。`RunAdmission` 注册终态观察后确认绑定，不能在绑定时等待终态。已失败的绑定由宿主撤销部分登记。 |
| `PromptResources`、`TeamDefinition`、`Clock` | 资源含已授权的指令、技能及记忆文本。团队含成员角色及可读知识材料。`Clock` 分开提供墙上时间和可取消的间隔等待，调用者在等待后核对取消与到期状态。 |
| `AgentDependencies` | 按需要的端口注册模型、会话、附件、资源、工具、宿主交互、自动化存储和时钟。使用可共享的 trait 对象。 |

公开输入用私有字段、构造函数或 builder 创建。发送新消息、重发、显式压缩和主动启动目标都先返回 `Prepared`，保留会话运行槽、运行 ID 与取消令牌。在宿主登记任务并绑定运行所属项目、会话、画布和授权后调用 `RunHandle::start`。准备阶段除保留运行槽外不执行请求、不提交会话变更。启动时重新校验会话版本与命令前提。历史重发、压缩及目标变更在启动成功后按对应修订提交。

启动与取消竞争使用同一运行状态。首次成功启动后重复调用幂等，启动前先取消则返回 `agent.cancelled`。启动前停止或丢弃唯一的启动句柄会发布取消终态，并仅释放由该运行 ID 持有的会话槽。`RunCompletion` 只观察终态，持有它不会延长启动句柄生命周期。宿主先注册该观察者再确认绑定，可观察绑定后、启动前以及启动后的终态。已知终结的运行可重复停止，未知或已释放的运行返回 `agent.run_not_found`。调度与委派也经 `RunAdmission` 登记同一终态观察者并取得确认后再启动。

发送到未启动或正在收尾的运行返回 `agent.run_active`。发送到活跃运行按投递方式排队，保留原有项目、画布和授权绑定。结束时先持久提交可确认的记录，再发布唯一 `Done`。释放订阅或已启动的运行句柄不停止运行。项目关闭时由宿主先停止派发，待运行收尾后释放会话能力。

`AutomationLease` 持有宿主独占调度权，释放结束当前所有权。`AutomationSnapshot` 区分文件缺失和完整可读字节，并携带用于比较的 `AutomationRevision`。`replace` 对权限、租约、修订与原子替换负责，写失败不推进运行。`start_automations` 在持有租约且恢复完成后启动派发，重复调用幂等。`stop_automations` 停止派发并请求收尾，超时返回类型化错误且保留活跃租约。`automations` 可从快照读取，`update_automation` 只由调度所有者提交，冲突时重新加载。

### 需要的端口

| 端口 | 由谁实现 | 作用 |
|---|---|---|
| `ModelStream` | `app` 选择 `providers` 文本客户端 | 按当前模型选择开启一次可取消的文本流，复用公开请求、事件和错误类型。测试脚本化分片和完成顺序。 |
| `SessionStore` | `app` 经 `workspace` | 列出、读取完整快照及磁盘修订。能力根内独占创建会话，逻辑追加和改写按修订比较后原子提交。 |
| `AttachmentStore` | `app` 经 `workspace` | 根据工作区身份和已校验的相对引用读取或发布外置附件，独占创建或校验已有哈希。测试注入内存附件、坏哈希和越界引用。 |
| `RunAdmission` | `app` | 绑定调度和委派运行所属的任务及最小能力。测试使用可暂停、拒绝或成功确认的假宿主。 |
| `AutomationStore` | `app` 经 `workspace` | 打开数据根目录、获取调度权、读写自动化快照；写请求使用原子替换与磁盘修订比对；把旧绝对目录解析为当前 `WorkspaceId` |
| `Tool`（每个工具一个实现） | `app` 与 `connectors`/`media` 的适配 | 画布、工作区、素材、浏览器、搜索、抓取、ffmpeg、技能管理、提问等 |
| `SkillCatalog` | `app` | 列出技能与读取 `SKILL.md`，提供已授权的全局指令、记忆与项目提示资源。测试注入固定资源。 |
| `TeamCatalog` | `app` | 读取团队定义（`team.json`、成员说明、知识库） |
| `Clock` | `app` | 自动化与重试的时间，测试注入假时钟 |
| `QuestionSink` | `app` | 登记与所属项目、会话、运行和调用绑定的提问或计划审阅，等待有效答复、取消或超时。`ui` 经 `app` 操作。工具执行所需授权也由宿主校验，拒绝后返回类型化工具结果。 |

测试注入内存会话和调度存储（含认领冲突与写故障）、脚本化模型流、假工具、假提问端口与可推进的时钟。

### 事件与错误

`AgentError`（`#[non_exhaustive]`，稳定码）：`agent.session_not_found`、`agent.session_invalid`（会话文件损坏或版本不支持）、`agent.session_store_io`（普通读写失败）、`agent.session_write_conflict`、`agent.run_not_found`（从未登记或已释放的运行）、`agent.run_active`（同一会话已有运行）、`agent.model_unavailable`、`agent.provider_error`（`providers` 的码记入 `AppError` 的 `causes`）、`agent.tool_failed`（确定的工具错误）、`agent.tool_result_unknown`（副作用或会话结果记录待核对）、`agent.tool_duplicate`（工具重名）、`agent.context_overflow`、`agent.compaction_failed`、`agent.queue_conflict`（`revision` 不匹配）、`agent.invalid_command`、`agent.cancelled`、`agent.attachment_invalid`、`agent.attachment_read_failed`、`agent.attachment_publish_failed`、`agent.question_invalid`、`agent.plan_invalid`、`agent.goal_conflict`、`agent.run_failed`、`agent.automation_unavailable`、`agent.automation_conflict`、`agent.automation_store_invalid`、`agent.automation_store_io`、`agent.shutdown_timeout`。普通工具错误作为结果回给模型。会阻断后续操作的取消、持久化失败和未确认结果通过运行终态交给 `app`。

事件字段语义：

| 事件 | 规则 |
|---|---|
| `Text` / `Thinking` | 首个增量同时作为块的开始事件，`delta` 携带本次增量，`content` 为空；流结束时只发一次 `done: true`，此时 `content` 为完整正文、`delta` 为空。重试使用 `block_prefix` 删除上一轮尚未提交的块 |
| `Tool` | 调用开始时 `status: Running` 并带已知参数；参数完成后再发一次 Running；工具结束发 `Success/Error/Interrupted`，`result` 为文本结果。`block_id` 使用供应商块 ID，调用 ID 独立 |
| `Retry` | `block_prefix` 为 `"<本轮序号>:"`；`reply_to` 为当前任务边界。收到后丢弃该前缀下未提交的增量，失败片段不进入历史 |
| `Queue` / `Accepted` | `Queue.revision` 只在队列变更时递增；`Accepted` 先于 `Queue`。已被 runtime 取走的消息不再可编辑 |
| `Stats` | 每轮持久提交后发送；`context` 仅在当前运行已知上下文窗口时存在 |
| `Done` | 唯一终态，先于订阅关闭；之前所有可确认内容已提交。`RunHandle::completion` 观察同一终态 |
| 快照 | `sequence` 是会话事件序号。订阅先注册再取快照，`EventStream` 丢弃不大于快照序号的重复事件；在途 assistant 内容作为 `streaming` 消息随快照返回 |
| 子 Agent | 子会话事件经 `SubAgentEvent` 转发；子 Agent 的 `Done` 只作为子事件，父运行终态不因此改变 |

### 数据格式

- 会话：`<工作区>/.agent/sessions/<名>.jsonl`，见[会话文件](#会话文件)。
- 自动化：`dirname(conf.path)/agentAutomations.json`，即旧数据根下与 `settings.json` 同级的文件。顶层数组，每项为 `{directory, task, manual?}`，`directory` 是旧绝对工作区路径。`task` 含 `id`、`revision`、`name`、`prompt`、`schedule`、可选 `sessionFile`、`providerId`、`modelId`、可选 `thinkingLevel` 与 `protocol`、`enabled`、`createdAt`、可空 `nextRunAt`、可选 `cancelledAt`、`runs[]`。未知 `protocol` 缺省按 `openai-completions` 处理，`app` 保存时写入已解析的协议。调度的 `kind` 与参数沿旧 `automationSchema`。
- 运行记录按最新优先排列。每项含 `id`、`startedAt`、可选 `finishedAt`、`sessionFile`、`status`、可选 `error`，时间用 Unix 毫秒。保留五个旧状态 `running/completed/failed/interrupted/cancelled` 和未知字段。未能确认执行结果时持久化为 `interrupted` 并保留安全原因，活动任务中心用 `ResultUnknown` 表示。恢复路径的 `cancelled` 记录持久取消请求，已执行操作仍可能存在。界面列表的 `queued` 从 `manual` 派生；旧版每次认领只保留最近 30 次运行。原生版列表按该规模分页，保留已有磁盘记录。历史错误字符串按原格式往返，界面使用类型化状态与清洗后的信息。
- 团队、技能：沿用 master 的 `packages/teams/storyboardTeam/`、`packages/skills/` 及用户安装的同格式数据。
- 提及：`{id, label, source: canvas{...} | asset{path}, dataType, value}`。

### 并发与线程

运行在 `tokio`，`AgentRuntime` 可克隆、`Send + Sync`。模型读取、端口 IO 和调度等待在后台，前台线程只消费 `app` 投影。事件流有界，掉队订阅通过会话快照恢复，审批和任务中心则通过 `app` 恢复。

### 稳定性

事件与命令为 `#[non_exhaustive]`，只有明确标记的交换数据与持久格式承诺跨版本兼容。

### 性能与平台

分别记录首个文本增量耗时、长思考流峰值内存、取消到终态时间，以及大历史的打开和压缩耗时。用同机旧版、固定模型回放与同一份脱敏会话对照。事件积压通过有界队列与快照恢复控制，保存和工具等待期间释放会话状态锁。时区行为用固定样本回放，数据根租约、系统休眠和退出期限分别在 macOS、Windows、Linux 验证。

## 对其他模块的要求

- `app` 把画布、工作区、素材等操作注册成 `Tool`；不要把 `Canvas*` 类型传进本模块。
- `app` 持有自动化宿主生命周期，应用退出前请求停止派发、取消与收尾。`ui` 经 `app` 获取活动会话投影与任务快照。
- 每次运行与会话开启带 `run_id`、`session_id` 的 span，自动化认领和退出记录状态与耗时。日志字段限 ID、计数、字节数、耗时、重试次数和结束类别。使用稳定错误码交接 UI 本地化，映射规则见 [ui](ui.md#多语言)。

## 验收与测试

验收项如下。运行 `cargo test -p agent`，使用脚本化模型与假工具，无需联网。

- **旧会话兼容**：`crates/agent/tests/fixtures/` 现有合成样本覆盖 v1–v3、链式迁移、v2 `hookMessage`、compaction 引用、自定义条目和未知字段往返。发布前仍需用锁定的旧版录制真实分支、压缩、子 Agent 和目标轮次样本并替换合成夹具；真实样本的叶恢复、外置附件、复制项目和磁盘修订冲突是当前验收缺口。
- **运行绑定**：在启动前阻塞宿主绑定，确认无模型请求与工具调用。覆盖发送、重发、显式压缩、目标启动。启动前取消或放弃释放运行槽，开始后重复启动只启动一次。订阅释放、取消与正在返回的绑定竞争时，登记方仍看到同一终态。调度和子运行按自身运行 ID 绑定权限。
- **对话循环**：文本、思考、多轮工具、并行与顺序工具、工具错误回给模型、提问暂停与回答、重试退避与片段替换、压缩触发、上下文溢出。
- **取消**：模型流中、工具执行中、提问等待中、子 Agent 中、排队消息；取消后状态一致，已产生内容保留。
- **队列**：steer 与 followUp；编辑与取回的 `revision` 冲突；已被取走的消息不可编辑。
- **计划与目标**：计划模式只读、批准后执行；目标状态机与 `revision`、`maxRounds`、受阻。
- **子 Agent 与团队**：`subAgent` 委派、`report` 汇报、父子会话身份与子事件转发已覆盖；同伴消息工具（`listAgents`、`sendAgentMessage`）、`inputRequired` 和团队知识库读取仍是缺口。
- **自动化**：合成 `agentAutomations.json` 覆盖 `manual`、可空时间、运行状态及未知字段；保存、暂停、恢复、取消、手动派发与列表已通过内存存储验收。四种调度在时区、夏令时跳跃与回拨下的计算已覆盖；双进程认领、会话忙、认领写前与写后硬退出、派发后结果写失败、启动补跑和退出期限仍需真实存储与三平台实测。
- **Pi 补丁行为**：逐条补丁行为各有对应用例（取消、队列、重试、压缩）。
- **事件恢复**：测试快照建立时并发产生的增量、落后后重新订阅、进行中的提问及终态保留。用新快照和后续事件还原界面，最终状态与持久会话对照。
- **推理回传**：复用同供应商同协议的块数据，重开会话、切换供应商、协议或更换同名供应商连接均验证范围。失败或取消的流不能留下可用于下一请求的回传数据。快照、事件、摘要输入与日志中没有其原始数据。
- **提示词**：`buildSystemPrompt` 条件块与插值的快照；长度上限。
- **日志**：没有提示词或回复内容进入 `info` 及以上。

## 待定问题

- **兼容验证**：源码与 npm 发布包形状已核对。`tests/fixtures/` 当前是合成样本；交付前需录制旧版会话与自动化样本，并比较 Rust 压缩切点、CJK 估算误差及实际模型用量。
- **重试片段**：重试会发出 `Retry` 并丢弃未提交增量，但失败片段尚未持久化为可抑制的 assistant 记录，`tokens/s` 的解码时长也固定为零；原始失败记录与用量保留尚未达到旧版行为。
- **图片扩展写入**：`openflowImageAttachment` 与 `openflowImageOffload` 已读取并参与投影，但新图片的写入仍依赖 `app` 的 `AttachmentStore::publish` 实现；在适配器完成前，新会话不会生成这两类记录。
- **文本附件正文**：`UserMessage.attachments` 只携带名称、路径和 MIME；旧版在发送时读取 `text/plain` 正文并放进上下文。当前由模型通过 `read` 读取，纯文本附件不会自动内联；需要 `app` 在发送前附带正文或新增附件内容端口。
- **损坏会话**：解析失败时列表返回只读摘要，未构建“可确认条目”的部分历史；旧版损坏文件的展示与重写保护仍需补齐。
- **团队工具**：`TeamCatalog` 端口和 `subAgent`/`report` 已接入；`listAgents` 与 `sendAgentMessage` 的同伴消息工具尚未实现。
- **自动化协议**：旧记录没有 `protocol` 字段；保存时由 `app` 写入已解析协议，缺省按 `openai-completions`。上下文窗口与输出上限同样需要宿主提供。
- **自动化调度器**：当前调度循环串行等待一次运行收尾；`stop_automations` 已实现有界等待并返回 `agent.shutdown_timeout`，目录无法映射到工作区时只跳过记录；双窗口认领与硬退出恢复仍需真实存储验收。
- **验收缺口**：事件重订阅、推理回传、提示词快照、日志字段和 Pi 补丁逐条用例尚未覆盖；当前测试覆盖线性对话、并行/顺序工具、计划、目标、子 Agent、队列、调度计算、会话迁移和自动化保存。
- **跨平台**：单数据根调度权、休眠恢复、时区规则及退出期限需在 macOS、Windows、Linux 实测。
