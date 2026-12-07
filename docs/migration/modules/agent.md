# `agent`

> 优先级：P1　负责 agent：未分配　类型：业务 crate　位置：`crates/agent/`

本规格定义 `crates/agent/` 的运行时契约、会话文件格式与模块验收。回合循环、工具框架、命令与补丁工具、macOS 沙箱和多 Agent 生命周期取自 OpenAI Codex（下称 Codex）的 Rust 实现，按[Codex 来源](#codex-来源)复制并改编。会话存储、团队、自动化、提示词与宿主端口由 Openflow 编写。实施见 [agent 施工单](../tasks/agent.md)。

## 职责

Agent 的**运行时**：会话、上下文、模型流消费、工具编排、命令与补丁、子 Agent、团队、自动化、取消。模型请求通过 `providers` 完成。

- **会话**：创建、续写、分支、压缩、重试、取消；会话使用 Openflow 的 JSONL 记录日志格式，见[会话文件](#会话文件)。
- **一轮对话**：Codex 的回合（turn）循环：组装系统提示词、技能目录、上下文，调用模型，处理思考、文本、工具调用，直到完成或被打断。
- **工具编排**：Codex 的注册表、路由、编排器与并行调度。宿主工具经 `Tool` trait 注入，支持授权、超时、取消、提问（向用户询问）。
- **待办清单**：`update_plan` 让模型维护可见的步骤清单，随 `Checklist` 事件交给界面。
- **命令与补丁**：`exec_command`、`write_stdin` 在 macOS Seatbelt 沙箱内执行命令，`apply_patch` 经 `WorkspaceFiles` 端口修改工作区文件。命令与补丁的审批逐次向用户确认。
- **消息队列**：运行中收到的新消息分"插话（steer）"与"追加（followUp）"，可编辑、取回、改派。队列由 Openflow 层持有，在 Codex 回合的注入点交付。
- **计划模式、目标模式**：计划模式只读探索并提交计划；目标模式按轮次推进直到完成、暂停或受阻。
- **子 Agent 与团队**：Codex multi-agent v2 的生成、消息、等待与中断；团队成员映射为 Agent 角色；汇报、同伴消息、远程团队。
- **自动化**：定时任务（一次、间隔、每日、每周），认领防重复，运行记录。
- **运行装配**：每次运行按作用域取得工具、解析模型、取得执行环境；都经端口提供。
- **临时会话**：只存在于内存、不写会话文件的对话，供 `trumanmap` 的 AI 布景等调用方使用。
- **事件**：向外发出统一事件流，供 `ui` 渲染。

## master 参考

路径相对仓库根目录，用 `git show master:<路径>` 查看。事件集合、队列语义、提示词、团队与自动化的字段语义以 `master` 为准对照。`master` 写入的会话文件（基于 `@earendil-works/pi-coding-agent` 0.85.1 的树形 JSONL）不迁移，见[会话文件](#会话文件)。

| 路径 | 内容 | 保留 | 丢弃 |
|---|---|---|---|
| `apps/server/src/agent/runtime/types.ts` | `AgentEvent` 联合：`plan`、`goal`、`goalRound`、`text`/`thinking`（`blockId`、`delta`、`content`、`done`）、`retry`、`compaction`、`tool`、`canvasCall`、`question`、`error`、`session`、`userMessage`、`subAgent`、`subAgentEvent`、`report`、`agentMessage`、`accepted`、`queue`、`stats`、`done`；`AgentSchedule`、`AgentAutomation*`、`AgentGoal`、`AgentMention`、`AgentSubAgent`、`AgentQueue`、`AgentStats`、`AgentContext` | 事件集合与字段语义（`ui` 依赖）；调度四种；目标状态 `active/paused/completed/blocked`；子 Agent 状态 `running/completed/error/limited/cancelled/inputRequired` | `canvasCall` 回传 HTTP 桥的形态（改为 `app` 端口） |
| `apps/server/src/agent/runtime/sessions.ts` | 活跃会话与运行登记、停止、队列（取回、改为插话）、命令（计划、目标）、子 Agent 更新、用户消息校验（附件最多 20 个，类型限图片、视频、`text/plain` 或可读文档）、`getAgentTaskId`（任务边界：用户消息、`openflowDeletedUser`、目标轮次、发起新一轮的同伴消息）；会话文件在 `<工作区>/.agent/sessions/<名>.jsonl`，名字匹配 `^[\w-]+\.jsonl$` | 会话目录、文件名规则、任务边界规则、队列语义（已被取走但未显示的消息不能再编辑）、请求进入时即登记（停止可覆盖授权与初始化期间）、进程退出不恢复任务 | 文件锁与单进程假设的 SDK 细节 |
| `apps/server/src/agent/runtime/prompt.ts` | 默认系统提示词（Openflow 创作搭档）、回复语言规则、`buildSystemPrompt`（技能目录、平台、时间、条件块与插值，只支持单层条件块）、长度上限 50000 | 提示词内容与上限；回复沿用用户本轮语言和字形 | 无 |
| `apps/server/src/agent/runtime/model.ts`（`getAgentModelConfiguration`）、`apps/server/src/agent/runtime/requests.ts`（`configureAgentRequests`） | 模型配置组装：`thinkingLevel` 为 `off` 而模型没有声明 `off` 档时按未指定处理；指定了模型不支持的档位返回 400 `UNSUPPORTED_REASONING_EFFORT`；未指定时有效档位为 `off`，`openflowReasoning` 写 `null`。请求配置：重试与退避（真正开始下一次生成才替换失败片段，只有排队的插话用户消息能唤醒退避）、请求体与图片大小限制、图片附件化、上传后文件 ID 不占内联预算、停止时不等待挂起的返回 | 档位语义、预算规则（部分移入 `providers`）；重试节奏与退避由复制的重试逻辑决定 | Pi 的钩子机制 |
| `apps/server/src/agent/runtime/plan.ts`（`createPlanTool`）、`apps/server/src/agent/runtime/goal.ts`（`applyGoalCommand`） | 计划模式：开启后只读，方案完整后调用 `exit_plan_mode` 提交 Markdown，批准才执行；目标：`id`、`revision`、`objective`、`status`、`rounds`、`maxRounds`、`reason`、`running`，命令 `create` 不需要引用；`edit/pause/resume/clear` 需 `id` 与 `revision` 匹配 | 全部状态机与乐观并发（`revision`） | 无 |
| `apps/server/src/agent/runtime/subAgent.ts`、`apps/server/src/agent/runtime/delegation.ts`、`apps/server/src/agent/runtime/agentTeam.ts`（`getAgentTeam`）及 `apps/server/src/agent/tools/subAgent.ts`、`apps/server/src/agent/tools/agentTeam.ts`、`apps/server/src/agent/tools/report.ts` | 子 Agent、团队、委派与累计用量 | 授权、汇报、同伴消息、`inputRequired`；遇到提问时暂停该批后续操作 | 无 |
| `apps/server/src/agent/runtime/automations.ts`（`readStore`、`saveStore`、`launch`、`execute`、`restoreSchedule`、`startAutomations`、`stopAutomations`）、`apps/server/src/agent/runtime/schedule.ts`（`automationSchema`、`nextScheduleAt`）及 `apps/server/src/agent/tools/automation.ts`（`manageAutomation`） | 自动化格式校验、认领、定时、手动派发、关停和恢复；`manageAutomation` 工具的动作（`list`、`create`、`edit`、`pause`、`resume`、`run`、`cancel`、`delete`）、`destination`（`current`、`new`）、`after` 相对秒数调度和修订校验 | 一次提交运行 ID、手动队列请求与下次时间；切换系统时间后重算、会话忙时稍后尝试；重启标记中断 | SDK 调用和在单 JS 事件循环中同步记账的实现 |
| `apps/server/src/utils/conf/index.ts`（`configDirectory`、`config`）、`apps/desktop/src/connection.ts`（`createDesktopConnection`） | 设置数据目录与桌面调度器的启动、退出时机 | 自动化文件和 `settings.json` 同级；生命周期由宿主驱动 | HTTP 宿主 |
| `apps/server/src/agent/runtime/mentions.ts`（`snapshotMentions`）、`apps/server/src/agent/runtime/imageAttachments.ts`（`getAgentImageReference`、`saveAgentImage`）、`apps/server/src/agent/runtime/delivery.ts`（`configureAgentDelivery`）、`apps/server/src/agent/mentionFiles.ts`、`apps/server/src/agent/mentionSources.ts` | `@` 提及、图像附件引用与消息投递 | 提及、外置图像和消息来源的数据形状 | JS SDK 钩子 |
| `apps/server/src/utils/personalization.ts`（`readDocument`、`saveDocument`、`isMemoryEnabled`）、`apps/server/src/agent/runtime/resources.ts`（`createAgentResources`） | 全局指令与长期记忆；工作区根目录的 `AGENTS.md`（只读根目录，不向父目录扫描，缺失按空，读取失败报错）；设置 `agentSystemPrompt` 作为默认系统提示词 | 数据根路径、默认开关、内容修订与提示词注入、`AGENTS.md` 读取规则、`agentSystemPrompt` | JS SDK 资源钩子 |
| `apps/server/src/utils/singleAgent/`、`apps/server/src/routes/singleAgent/`（`create`、`run`、`control`、`answer`、`toolResult`） | 临时对话：内存会话、客户端工具回调、`pause`/`resume`/`stop`/`close`、提问回答、一次只允许一个运行（409）、没有指定目录时在数据目录下为会话建私有目录并在关闭时删除；`create` 的 `tools` 最多 128 项、`systemPrompt` 最多 100 000 字符、客户端工具参数 schema 不超过 100 KB；`run` 的图片最多 16 张、单张 10 MiB、总量 64 MiB，压缩默认关闭 | 全部语义 | HTTP 路由壳、多租户 |
| `apps/server/src/agent/tools/index.ts`（`createAgentTools`）、`apps/server/src/agent/tools/memory.ts`、`packages/tools/` | 内置工具注册、参数与执行模式 | 工具名、描述、参数 schema 和并行或顺序语义；画布、工作区、素材、浏览器和转码由 `app` 注入 | TS 插件加载机制 |
| `apps/server/src/agent/skills/index.ts`（`loadAgentSkills`）、`apps/server/src/utils/skills/files.ts`（`locate`）、`apps/server/src/utils/teams/files.ts`、`apps/server/src/agent/teams/index.ts`、`apps/server/src/agent/teams/remote.ts`、`packages/teams/storyboardTeam/team.json`、`packages/skills/canvas/SKILL.md` | `SKILL.md`、`team.json`（`name`、`displayName`、`description`、`version`、`entry`、`members.<名>.{description, instructions, delegates, tools, skills, knowledge}`、团队私有 `tools`）、`members/*.md`、`knowledge/` 的读取；`teamResources`、`delegate`、`requestInput` 三个团队内工具；`/skill:<名>` 命令 | 旧团队和技能文件、成员的工具与资源引用 | 远程团队传输归 `connectors`，本模块只定义端口 |
| `apps/server/src/agent/a2a/index.ts`、`apps/server/src/agent/bridge/canvas.ts`（`createCanvasContext`）、`apps/server/src/agent/bridge/question.ts`（`createQuestionContext`、`answerQuestion`） | A2A 出站、画布与提问回传 | 工具提出问题，宿主转交界面并把回答送回原工具 | HTTP 桥 |
| `apps/web/src/components/agent/replyStream.ts`、`apps/web/src/lib/agentControl.ts` | 前端消费流事件及停止请求 | 事件字段、内容增量和取消时序作为 `app` 和 `ui` 的对照 | Web 界面实现 |

## Codex 来源

[openai/codex](https://github.com/openai/codex) 的 `codex-rs` 为 Apache-2.0 许可，仓库根目录有 `NOTICE`。其 workspace 版本为 `0.0.0`，crates.io 上不存在 `codex-core`（2026-12-07 查询），因此以复制代码的方式引入。复制规则见 [crates/AGENTS.md](../../../crates/AGENTS.md#copied-upstream-code)。

- **固定修订**：`01bc072f45c6283e3af55b9d4ab32f88c9818a91`（`main`，2026-12-07）。更换修订是单独的变更，更新 `crates/agent/UPSTREAM.md` 与本节。
- **规模**（该修订下非测试 `.rs`，2026-12-07 统计）：`core` 497 个文件 6.5 MiB，`protocol` 69 个 1.0 MiB，`utils` 94 个 715 KiB，`shell-command` 18 个 276 KiB，`sandboxing` 22 个 205 KiB，`apply-patch` 9 个 152 KiB，`tools` 28 个 137 KiB，`file-system` 7 个 48 KiB，`execpolicy` 7 个 35 KiB。`core` 的 `session/` 与 `state/` 同时牵连 guardian、realtime、插件和 MCP，因此只从回合循环入口沿真实的 `use` 闭包向外取，遇到下表"不复制"的功能就在边界处截断。闭包的实际文件集合由施工单的闭包任务固定，写入 `UPSTREAM.md`。
- **路径规则**：`codex-rs/<crate 目录>/src/<相对路径>` 复制到 `crates/agent/src/codex/<crate 目录>/<相对路径>`，目录名中的连字符改为下划线（`shell-command` 对应 `shell_command`）。上游 `codex_<name>::` 路径与 `crate::` 路径改写为 `crate::codex::<name>::`，这类改写不使文件变为 `adapted`。
- **测试**：上游测试与被测文件一起复制。依赖已排除功能而无法运行的测试删除，并在 `UPSTREAM.md` 写明原因。

| 功能 | 上游路径（`codex-rs/` 下） | 状态 | 说明 |
|---|---|---|---|
| 回合循环 | `core/src/{session/,tasks/,state/,codex_thread.rs,thread_manager.rs,thread_input.rs,turn_diff_tracker.rs,turn_timing/,stream_events_utils.rs,responses_retry.rs}` | 改编 | 截断 guardian、realtime、插件、MCP 刷新与扩展钩子。记录由 `session.rs` 的记录日志适配器写入。重试依据 `providers::ProviderError` 的可重试分类 |
| 上下文与压缩 | `core/src/{context_manager/,context/,compact.rs,compact_token_budget.rs,compact_pending_input.rs,compact_retained_tool_outputs.rs}`、`core/src/session/{context_window.rs,compaction_replacement.rs}` | 改编 | 只取本地压缩，结果写成 `compaction` 条目 |
| 工具框架 | `core/src/tools/{registry,router,orchestrator,parallel,approvals,sandboxing,context,events,lifecycle,spec_plan}.rs`、`tools/src/` | 改编 | 宿主工具以 `dynamic.rs` 的动态工具形态接入 |
| 命令工具 | `core/src/tools/handlers/{unified_exec/,shell_spec.rs}`、`core/src/tools/runtimes/unified_exec/`、`core/src/unified_exec/`、`core/src/{exec.rs,exec_env.rs,exec_policy.rs,exec_policy/,safety.rs}` | 改编 | 仅在 macOS 注册。网络审批、Windows 与 Linux 分支截断 |
| 命令解析与策略 | `shell-command/src/{bash.rs,parse_command.rs,shell_detect.rs,command_safety/}`、`execpolicy/src/`、`utils/pty/`、`process-hardening/src/` | 原样为主 | 已知安全命令清单与前缀规则解析 |
| 补丁与文件端口 | `apply-patch/src/`（不含 `main.rs`、`standalone_executable.rs`）、`core/src/tools/handlers/{apply_patch.rs,apply_patch_spec.rs}`、`core/src/tools/runtimes/apply_patch.rs`、`file-system/src/` | 改编 | `ExecutorFileSystem` 的实现是 `WorkspaceFiles`，补丁不经子进程 |
| 其他内置工具 | `core/src/tools/handlers/{view_image.rs,view_image_spec.rs,tool_search.rs,tool_search_spec.rs,plan.rs,plan_spec.rs,dynamic.rs}` | 改编 | `plan.rs` 是 `update_plan` 待办清单工具，与计划模式的 `exit_plan_mode` 无关；截断其 `code_mode` 与 `ModeKind` 依赖 |
| 沙箱 | `sandboxing/src/{lib.rs,manager.rs,policy_transforms.rs,seatbelt.rs,seatbelt_base_policy.sbpl,seatbelt_network_policy.sbpl,seatbelt_preferences_policy.sbpl,spawn.rs,denial.rs,violation.rs}`、`core/src/{sandbox_tags.rs,sandboxing/}` | 原样为主 | 只含 macOS Seatbelt |
| 子 Agent | `core/src/agent/`、`core/src/tools/handlers/{multi_agents_v2/,multi_agents_common.rs}`、`agent-roles/src/` | 改编 | 子会话与邮箱消息写入会话记录日志的 Openflow 记录 |
| 协议类型 | `protocol/src/` 中被闭包到达的文件（`models.rs`、`items/`、`approvals.rs`、`permissions*`、`exec_output.rs`、`parse_command.rs`、`error.rs` 等） | 原样为主 | |
| 通用工具 | `utils/{absolute-path,path-utils,output-truncation,string,cache,process,elapsed,head-tail-buffer}/` 中被闭包到达的文件 | 原样 | |

**不复制**：guardian 与审阅、realtime 与语音、`statsig`、`analytics`、`otel` 及遥测、`login`、`chatgpt`、`cloud-*`、`app-server*`、`exec-server`（只取 `ExecutorFileSystem` 相关类型）、`code-mode*` 与 V8、`plugins` 与 `skills`（技能由 `SkillCatalog` 提供）、`mcp`/`rmcp-client`（出站 MCP 属 `connectors`）、`hooks`、`memories`（`memory` 工具由 Openflow 提供）、`codex-api`、`client*.rs` 与 Responses 请求代码（模型请求属 `providers`）、`compact_remote_*`、`linux-sandbox`、`windows-sandbox*`、`network-proxy`、`config`（模型与上限来自 `ModelSelection`）、`rollout`、`thread-store`、状态数据库（会话存储是 `SessionStore` 上的记录日志）、`tui`、`cli`、`agent-message-board*`、`request_user_input`、`goal` 工具（Openflow 的提问与目标状态机保留，见[计划、目标与团队](#计划目标与团队)）。

## 边界（不做什么）

- **不直接发 HTTP**：模型请求用 `providers::TextClient`。业务 crate 之间的特许边为 `agent → providers`，共享依赖沿用 `types` 和 `logging`。Codex 的 Responses 客户端不复制。
- **不碰画布、文件、素材、浏览器**：这些能力由 `app` 注册成 `Tool` 实现后注入；本模块不知道画布存在。命令工具启动的子进程与 `apply_patch` 能写的范围由 `ExecutionHost` 给出的工作区根与保护路径限定。
- **磁盘由宿主管理**。会话与自动化字节分别经 `SessionStore`、`AutomationStore` 交给 `app`，补丁写入经 `WorkspaceFiles`，均由 `app` 经 `workspace` 落盘。沙箱内命令写项目目录是[命令执行与沙箱](#命令执行与沙箱)规定的例外。
- **不渲染、不做界面文案**：事件与错误只有稳定码，`ui` 本地化。系统提示词是给模型的，不是界面文案，留在本模块。
- **不做 MCP、A2A、浏览器的协议**：那些在 `connectors`，经 `app` 变成工具。
- **会话格式是 Openflow 记录日志**：不使用 Codex 的 rollout 与状态数据库（二者牵连账户、线程历史模式和 SQLite），`ResponseItem` 与压缩替换历史的类型取自复制的 `protocol`。
- **临时会话不落盘**：历史只在内存，私有工作目录由 `app` 创建并在关闭时删除。
- **不做 Linux、Windows 的命令沙箱**：这两个平台不注册命令工具。
- **不做账户与计费**。

## 允许的依赖

内部：`types`、`providers`、`logging`。第三方：

| 用途 | 选型 | 说明 |
|---|---|---|
| 异步与流 | `tokio`、`futures` | |
| 序列化 | `serde`、`serde_json` | 会话 JSONL、自动化快照和明确需要交换的记录；内部运行事件无需格式承诺 |
| 时间与调度 | `chrono` 0.4、`chrono-tz` 0.10 | 保留旧调度的夏令时与周序；等待与墙钟由 `Clock` 端口隔离，测试注入假时钟 |
| 回合、工具、命令、补丁、沙箱、子 Agent | 复制自 Codex，见[Codex 来源](#codex-来源) | 复制文件使用的第三方 crate 由施工单的依赖任务逐个核对许可证与 macOS 双架构支持后登记到 `MIGRATION_PLAN.md` §3。不引入 Codex 的网络、登录和遥测依赖 |
| 令牌估算与压缩触发 | 复制的 `compact*.rs` 与 `ContextManager` | 供应商实际用量从 `providers` 获取。对 CJK 文本的偏差见待定问题 |
| JSON Schema | 内部 draft-07 子集校验 | 校验宿主与 Openflow 工具的参数类型、必填、枚举、对象、数组与组合关键字；不引入额外依赖 |
| 日志 | `logging`；复制文件直接使用 `tracing` | Openflow 编写的文件只用 `logging` 的宏。`tracing` 只为复制子树声明依赖，事件同样被采集，见[迁移规则的日志一节](../AGENTS.md#日志) |
| 错误 | `thiserror` | |
| 标识与哈希 | `uuid` 1（`v4`）、`sha2` 0.10 | 会话条目 ID、运行来源 ID、附件与思考块内容哈希 |

## 设计

### 分层

```
AgentRuntime（Openflow 层：会话表、运行登记、队列、命令、事件投影、自动化）
  └─ Thread（Codex 层：回合循环、任务、历史、压缩、重试）
       ├─ 模型适配（ResponseItem 与 providers::TextRequest、TextEvent 互转，经 ModelStream）
       ├─ 工具编排（registry、router、orchestrator、parallel、approvals）
       │    ├─ 复制的工具：exec_command、write_stdin、apply_patch、view_image、tool_search、multi-agent v2
       │    └─ Openflow 工具：宿主工具、memory、report、exit_plan_mode、目标、manageAutomation、团队工具
       ├─ 沙箱（Seatbelt，经 /usr/bin/sandbox-exec）
       └─ 会话记录适配（ResponseItem 与记录日志互转，session.rs）
SessionStore 端口（读写会话 JSONL）
AutomationStore 端口（同一数据根内独占调度与持久认领）
ModelResolver 端口（把供应商、模型与档位解析为 ModelSelection）
ToolProvider 端口（按运行作用域提供宿主工具）
ExecutionHost 端口（工作区根、保护路径、`WorkspaceFiles`）
RemoteTeamPort 端口（远程团队的出站调用）
```

Openflow 层与 Codex 层的分工：Openflow 层决定"谁可以运行、用哪个模型、用哪些工具、写到哪个文件"，Codex 层决定"一轮里怎么循环"。Codex 层不读取设置、不直接访问磁盘或网络，所有外部能力都经上面的端口与适配器。
### 会话文件

会话文件保留在已打开工作区的 `.agent/sessions/<名>.jsonl`。文件名允许 ASCII 字母、数字、下划线或连字符，后缀为 `.jsonl`。路径授权以当前根目录为准。复制项目保留 header 的历史 `cwd` 与 `parentSession`，元数据中的旧路径不授权访问其他根。

会话是线性的记录日志，整个文件经 `SessionStore` 按修订原子替换。每行一条 JSON 记录：

| 记录 | 字段与规则 |
|---|---|
| `header` | 首行。`format: "openflow-session"`、`version`（当前为 1）、`id`（会话 UUID）、`timestamp`、`cwd`（`WorkspaceId`）、可选 `parentSession`。全新空会话先独占写入 header，之后才可被历史面板列出。 |
| `item` | `id`、`timestamp`、`item`：Codex 的一个 `ResponseItem`（用户与 assistant 消息、思考、工具调用、工具输出、同伴消息），序列化形态取复制的 `protocol/src/models.rs`。每条 `item` 是进入模型上下文与界面历史的原子单位。 |
| `compaction` | `id`、`timestamp`、`replacement`（复制的本地压缩给出的替换历史，`ResponseItem` 序列）、`tokensBefore`。上下文投影用 `replacement` 取代该记录之前的全部上下文，界面历史仍显示被取代的条目。 |
| `custom` | `id`、`timestamp`、`customType`、`data`。Openflow 的状态与标注，见下表。 |

投影按顺序重放有效记录：`openflowRewind` 把有效记录截断到 `entryId`（含），其后的记录留在文件中但不再参与投影，之后追加的新记录重新生效。上下文投影等于最近一条有效 `compaction` 的 `replacement`，加上其后的有效 `item`，去掉被 `openflowDeleted` 与 `openflowRetriedMessage` 隐藏的条目。记录 ID 在文件内唯一，与文件名无关。

未知 `customType`、未知字段和未知记录原样往返，无编辑的写回逐字节保持其余行不变。`master` 写入的会话文件（树形 JSONL，首行没有 `format` 字段）、`version` 高于当前实现的文件和首行不是 header 的文件，在列表中以 `readonly` 摘要出现，不打开、不改写、不删除；打开返回 `agent.session_invalid`。

Openflow 记录（`custom`）：

| `customType` | `data` | 投影或行为 |
|---|---|---|
| `session_info` | `name` | 最新一条为会话显示名 |
| `model_change`、`thinking_level_change` | `provider`、`modelId`；`thinkingLevel` | 当前模型与思考档，缺省思考档为 `off` |
| `label` | `targetId`、`label` | 条目标签 |
| `openflowUserMessage` | `entryId`、`messageId`、`content`、`attachments`、`mentions`、`delivery`、`automation`、`queueId` | 关联一条用户 `item`：用户原文、附件、提及与投递来源；快照按 `messageId` 关联用户消息 |
| `openflowDeleted` | `entryIds`、可选 `delivery` | 这些 `item` 不进入上下文，界面历史不显示正文 |
| `openflowRewind` | `entryId` | 见上；重发使用它回到被重发消息之前 |
| `openflowSubAgent`、`openflowSubAgentInfo` | `file`、`runId`、`parentFile`、`name`、`task`、`status`、`result`、模型与思考档 | 父会话记录委派，子会话记录身份；同一 `file` 以最后一条为准 |
| `openflowPlanMode` | bool | 计划模式开关，取最新一条 |
| `openflowGoal` | 目标对象或 `null` | 目标状态机；`revision` 随每轮和每条命令递增 |
| `openflowGoalRound` | `entryId` | 指向轮次说明的用户 `item`，是任务边界；`GoalRound { reply_to }` 使用该 ID |
| `openflowReasoning` | `thinkingLevel` | 当前思考档；新运行写入 |
| `openflowRetriedMessage` | `messageId` | 历史投影隐藏被重试替换的失败 assistant 片段 |
| `openflowUsage` | `entryId`、`usage` | assistant 片段的用量，失败片段保留 |
| `openflowTiming` | `outputTokens`、`decodeMs` | 统计 tokens/s；只记录有首个内容增量的生成 |
| `openflowToolDetails` | `callId`、`details`、`interrupted` | 工具结果的细节（命令的退出码、耗时、沙箱类型等）；被取消的工具标记 `interrupted`，不当作普通失败 |
| `openflowImageAttachment` | `ImageReference` | 外置图片引用；请求投影按引用读取原图或发送版 |
| `openflowImageOffload` | `images`、`thinking` | 记录已移出请求预算的图片与需要丢弃的思考块 |
| `openflowPeerMessage`、`subAgentReport` | `entryId`、`fromFile`、`fromName`、`toFile`、`toName`、`startsTurn`；上报内容 | 与对应的 `item` 关联；`startsTurn` 改变任务边界 |
| `openflowReasoningReplay` | `entryId`、`providerId`、`protocol`、`connectionRevision`、`data` | 思考 `item` 的回传数据，见下 |

思考 `item` 的回传数据保存在 `openflowReasoningReplay` 中。协议要求保留但没有可见思考文本时，允许以空文本的思考 `item` 关联。回传前由 `agent` 核对当前已授权的供应商、协议及连接修订。`app` 在实际开启流时用同一份已解析连接配置复核，地址、账户或凭据变更后必须使用新修订。来源不明或任一项改变时省略不透明数据，仅保留允许的可见内容。只有正常结束并提交的 assistant 块可用于回传，失败或取消请求的块只用于恢复可见历史。快照、事件、工具参数、摘要输入与日志均排除不透明数据。

### 历史操作、附件与长期记忆

- 列表只显示工作区能力根内的会话文件。创建独占发布 header；分支把有效记录投影到所选条目，独占创建新文件，header 带 `parentSession`。改名追加 `session_info`，重发按用户 `item` ID 取回原文、附件和提及，追加 `openflowRewind` 回到该消息之前再运行。删除消息经宿主取得操作确认，追加 `openflowDeleted`。忙碌会话拒绝历史改写。磁盘修订冲突保留原件并要求调用方重取快照。
- 外置图像引用沿用 `openflowImage`，包含 `id`、`path`、`sourcePath`、`mimeType`、`bytes` 和可选 `note`。原图和发送版都使用 `.agent/attachments/<sha256>.<ext>`。读取请求素材时经已授权的工作区附件端口核对长度、格式和哈希。复用已存在的附件前校验内容。`AttachmentStore::publish` 接收原图字节和 `max_send_bytes`，由宿主适配器生成发送版、维护缓存并返回引用；`agent` 不引入图像缩放依赖。缩放或发送预算不足时保留原图及引用，根据旧版规则省略超预算的请求副本。
- 全局指令读取数据根的 `AGENTS.md`。长期记忆读取 `memories/memory.md`，仅当旧设置 `settings.personalization.memoryEnabled` 明确为 `false` 时关闭注入及工具。宿主注入已授权的读取资源及 `memory` 工具。记忆工具只访问该文件，保留旧版 20000 UTF-16 码元上限、去除前导 BOM 后的 SHA-256 工具修订和读后条件写入。宿主另校验磁盘目录项与内容修订，冲突时保留现有内容。

### 一轮对话

1. 登记运行（`RunId`），此后立即可以停止。等待宿主登记任务与绑定能力，再开始准备模型请求。
2. 组装请求：系统提示词（用户自定义的系统提示词，上限 50000 字符）作为 Thread 的基础指令，技能目录、历史、`@` 提及展开和附件作为上下文项。图片预算按图片块计：请求超出预算时，从最旧的图片块开始卸载，先追加 `openflowImageOffload` 再重建请求，同一次请求最多重建 4 次，仍超出则返回 `agent.context_overflow`。工具结果里的图片在持久化前经 `AttachmentStore::publish` 外置并追加 `openflowImageAttachment`。
3. 模型适配层经 `ModelStream` 消费 `providers::TextEvent`，转成 Codex 层的流事件和 `AgentEvent`。文本与思考分别使用供应商的块 ID，并在运行投影中添加请求范围以避免重试冲突。`ReasoningReplay` 按绑定的思考块保存，视为会话私有内容。`providers` 按调用 ID 拼装工具参数并验证 JSON。适配层按模型声明顺序缓存本轮的完整调用，仅在 `Finished { reason: FinishReason::ToolCalls }` 且所有调用都已完成时一并交给 Thread。过滤、长度截断和未知结束原因阻止派发。取消、流中断或参数不完整均不派发该批调用。 [模型供应商规格](providers.md)
4. 工具编排由复制的注册表、路由器与编排器执行：按名字查表，用完整参数校验 schema，校验运行权限后才能进入宿主或沙箱。未知工具、参数错误和拒绝授权作为结构化工具结果交回模型。并行与顺序由复制的调度器决定，宿主工具的 `ExecutionMode` 映射为它的并行声明。需要审批或提问的调用等待期间暂停后续派发。审批与回答绑定项目、会话、运行和调用 ID，只有 `app` 能提交用户交互结果。宿主在实际副作用前再次核对当前授权和取消，并核对审批仍对应原参数与目标。
5. 在派发变更前持久化 assistant 的完整调用记录。结果持久提交后才继续下一次请求。已有调用记录但缺少工具结果时保留原记录，恢复只投影待核对状态，不自动派发该调用。同一运行中以请求范围和调用 ID 保证每个调用至多派发一次。无工具调用时结束。
6. 文本请求的自动重试由复制的重试逻辑驱动，供应商客户端单次调用只发送一次。可重试的错误是 `providers::ProviderError` 中分类为临时网络错误、限流或临时服务失败的变体。每次重试前核对取消、运行归属和授权。失败的 assistant 片段（含已收到的文本、思考、工具调用和用量）照常持久化为 `item` 与 `openflowUsage`，下一次尝试的首个事件到来时追加 `openflowRetriedMessage`，历史投影隐藏该片段，原始记录与用量保留。已经派发的工具永远由原调用结算，已落盘结果继续进入上下文。
7. 上下文接近 `ModelSelection::context_window` 时由复制的本地压缩任务生成摘要。压缩期间发出 `compaction` 事件。摘要为空、失败或取消时保留原上下文。替换历史落盘为 `compaction` 记录后更新上下文投影，完整历史保留。
8. 收尾时交付 `stats` 与唯一的结构化运行结果。`app` 登记任务终态。局部错误、用户请求取消和真正的执行结果分别处理，保留已提交的会话内容。

### 队列与取消

运行中的新消息进入 `steering` 或 `followUp`，队列由 Openflow 层持有。`steering` 在 Thread 的下一次模型请求前作为待处理输入注入，`followUp` 在当前循环原本将结束时作为下一轮输入提交。队列有 `revision`，编辑、取回与改派按消息身份和版本原子匹配；已经被 Thread 取走的消息即使尚未在界面显示，也不能再次编辑或移除。取消后由会话保留未取出的用户消息和最后的队列修订，调用方仍可按原运行 ID 取回。下一次启动只消费明确提交的消息，旧运行队列不会静默并入。

`CancellationToken` 在授权、初始化、请求、工具、命令、提问、子运行和压缩阶段传递。收到取消时 Thread 中断当前回合：停止发起下一次生成、重试或额外压缩，终止仍在运行的命令进程组。仍在队列的自定义消息移交给会话收尾处理，未发出的用户队列消息仍可由界面取回。已产生内容与取消前完成的操作保留。已得到的结果先完成必要的持久提交，主动停止等待不能覆盖已确定的结果。已派发的变更若不能确认结果，或确认副作用后无法提交会话结果记录，运行以 `ResultUnknown` 收尾，携带稳定码，由 `app` 交给用户核对。普通会话运行在重启后从已保存历史恢复界面，继续生成由用户选择。

### 计划、目标与团队

- 计划状态取最新一条 `openflowPlanMode`，值只有 bool，不引入额外的“模式修订”。激活时只允许声明只读且经宿主确认的能力，以及请求用户审阅计划；命令工具的沙箱降为只读，`apply_patch` 被拒绝。限制在工具调度入口统一执行，并通过 `ToolContext::plan_active()` 暴露给包装其他能力的工具（例如 `spawn_agent`、`manageAutomation`），子运行继承父运行的计划状态。提交计划须为带一级标题的 Markdown，旧版长度上限为 64000。用户批准后持久提交退出状态，同一运行的下一次请求才开放写能力。拒绝、取消和写入失败均保留计划模式。审阅与会话、分支及当前工具调用绑定；计划模式关闭、项目关闭或调用已结束时旧批准失效。计划开启与工具提交使用同一权限检查边界，已经提交的操作按原结果保留。
- 目标命令按 `id` 和 `revision` 比对，沿用 `active/paused/completed/blocked` 与默认 256 轮；`create` 不带 `revision`，仅在已有未完成目标时拒绝，`edit/pause/resume/clear` 才使用 `id` 与 `revision`。仅主会话发起目标执行，每轮递增并记录 `openflowGoalRound` 后开始请求。显式暂停、清除、达上限与失败按旧状态机收尾。仅当前目标轮次可上报完成或受阻，受阻需要理由且至少尝试三轮。继续已取消或中断的目标须由用户发起。
- 子会话身份由已授权的工作区、父会话记录和子会话元数据共同证明。同一工作区中的会话文件名只用于查找。父子关系缺失、不一致或会话损坏时拒绝委派、上报和同伴消息。子运行继承并可进一步收窄父运行权限，多级运行的取消沿父子关系传播。
- 团队解析沿用 `team.json`、成员 Markdown 与知识库，完整字段见[团队与子 Agent](#团队与子-agent)。父会话记录 `openflowSubAgent`，子会话记录 `openflowSubAgentInfo`。上报与同伴消息经目标会话持久提交后投影，等待补充输入时报告 `inputRequired` 并暂停后续操作，恢复使用同一已授权的会话。子 Agent 的结果与用量按运行 ID 归并一次。

### 运行装配与工具作用域

每次运行开始前，`agent` 向 `ToolProvider` 请求本次运行的宿主工具，向 `ExecutionHost` 请求执行环境，请求带工作区、会话、运行 ID、作用域和（团队成员运行时）成员名，宿主按作用域返回已授权的工具集合。`AgentRuntime` 不持有静态工具表，同一进程的不同工作区、不同运行可以拿到不同的工具。宿主返回的工具与内置工具重名时，该次运行以 `agent.tool_duplicate` 失败。

作用域四种：`Main`（用户发起的主会话运行）、`Child`（子会话运行）、`Scheduled`（自动化发起的主会话运行）、`Temporary`（临时会话运行）。`agent` 自带的工具按下表注册，宿主不能覆盖：

| 工具 | `Main` | `Child` | `Scheduled` | `Temporary` |
|---|---|---|---|---|
| `exec_command`、`write_stdin`（仅 macOS 且有 `ExecutionHost`） | 工作区可写沙箱，逐次审批 | 继承父运行的沙箱与审批 | 只读沙箱，不审批 | 否 |
| `apply_patch` | 是，逐次审批 | 继承父运行 | 是，只允许工作区根内，不审批 | 否 |
| `view_image`、`tool_search` | 是 | 是 | 是 | 否 |
| `update_plan`（待办清单） | 是 | 是 | 是 | 否 |
| `spawn_agent`、`send_message`、`followup_task`、`wait_agent`、`interrupt_agent`、`stop_agent`、`list_agents` | 是 | 是 | 是 | 否 |
| `delegate`、`teamResources`、`requestInput`（团队成员运行） | 按团队定义 | 按团队定义 | 按团队定义 | 否 |
| `memory`（记忆开启时） | 是 | 是 | 是 | 否 |
| `report` | 否 | 是 | 否 | 否 |
| 计划与目标工具 | 是 | 否 | 是 | 否 |
| `manageAutomation` | 是 | 否 | 否 | 否 |

`update_plan` 只维护模型自己的待办清单，不改变权限；计划模式下调用它返回工具错误，计划方案只经 `exit_plan_mode` 提交。显式压缩、目标启动与自动化命令在子会话中返回 `agent.invalid_command`。模型由 `ModelResolver` 解析：自动化、团队成员、子 Agent 和临时会话在只有供应商 ID、模型 ID 与可选思考档时，都经同一端口得到 `ModelSelection`（协议、连接修订、上下文窗口与输出上限来自当前供应商配置），不得使用固定默认值。思考档按[会话命名与思考档](#会话命名与思考档)处理。

用户发起的运行不经过 `RunAdmission`：`app` 拿到 `Prepared` 的 `RunHandle` 后自行登记并调用 `start`。`RunAdmission` 只服务 `InternalRun`，即调度认领与子运行。

会话与运行的状态有明确的释放点：`AgentRuntime::close_session` 在项目关闭时由宿主调用，停止接受新运行、释放会话文档与事件发送器；已启动的运行先收尾。运行登记只在运行期间强引用，终态后以弱引用保留到 `Done` 已被观察者取走，之后释放；对已释放的运行 `stop` 返回 `agent.run_not_found`。关闭后可重新打开同一会话。

### 命令执行与沙箱

- **平台**：命令工具只在 macOS 注册，Apple 芯片（`aarch64-apple-darwin`）与 Intel（`x86_64-apple-darwin`）都支持。Seatbelt 通过固定路径 `/usr/bin/sandbox-exec` 调用，策略文件与调用方式与架构无关，代码中没有按架构分支的逻辑。其他平台不注册命令工具；宿主强制要求命令工具时返回 `agent.sandbox_unavailable`。`apply_patch` 与 `view_image` 在所有平台可用。
- **沙箱策略**：`ReadOnly` 与 `WorkspaceWrite` 两种。`WorkspaceWrite` 的可写根是 `ExecutionEnvironment::root` 与 `temporary_directory`，禁止网络。可写根内的 `protected_paths`（至少含 `.agent/` 与画布文件，另沿用复制的受保护元数据名）仍为只读。没有"完全放开"的策略。
- **逃逸**：命令被沙箱拒绝时，Codex 的编排器可请求不带沙箱重试。Openflow 保留这一步，但它是一次新的审批，请求带 `unsandboxed: true` 并显示完整命令。`Scheduled` 作用域没有审批通道，沙箱拒绝作为工具结果交回模型。
- **环境**：子进程环境使用复制的环境过滤，工作目录必须位于可写根或已授权的只读位置。
- **输出与取消**：输出按复制的截断规则交给模型，同时以 `CommandOutput` 事件按帧合并交给界面。取消终止整个进程组并等待收尾。命令超时由工具参数和复制的默认值决定。
- **写入与 workspace**：沙箱内的命令直接写项目目录，不经 `workspace`。`app` 的目录监听把这些变化当作外部修改处理（见 [app](app.md)）。画布文件与 `.agent/` 受保护，所以会话和画布仍只经 `workspace` 写入。
- **日志**：命令文本、参数、输出、工作目录的完整路径不进入 `info` 及以上。记录调用 ID、退出类别、耗时、字节数和沙箱类型。

### 审批

- 命令与补丁的审批策略固定为"仅已知安全命令免审批"（上游的 `UnlessTrusted`）：复制的已知安全命令清单中的只读命令在沙箱内直接运行，其余命令、所有 `apply_patch` 和所有不带沙箱的重试都请求审批。`Scheduled` 作用域不请求审批：命令固定只读沙箱，补丁只允许工作区根内。
- 决定只有三种：`Approved`、`Denied`、`Abort`。不提供"本会话一律同意"和"同类命令前缀一律同意"。`Abort` 终止当前回合。
- 审批请求绑定项目、会话、运行和调用 ID，显示完整命令（或补丁涉及的文件与增删行数）、工作目录和是否不带沙箱。取消、超时与迟到的答复使旧请求失效，返回 `agent.approval_invalid`。
- 审批经 `QuestionSink::approve` 登记，界面只能经 `app` 提交答复。拒绝后返回给模型的是结构化工具结果，不是运行错误。
### 提及、附件与技能命令

- 提及校验：每条提及的 `id` 是 UUID，`label` 1 到 500 字符；`source` 为画布来源（带画布、节点，输出引用须同时带输出 ID 与名称，节点引用不得带输出）或素材来源（路径）；`dataType` 与 `value` 必须匹配（媒体类型要求 `{url, mimeType}` 且 MIME 属于该大类，`NODE` 的值为空，`STRING`/`INT`/`FLOAT`/`BOOLEAN` 按类型）；每条值是深度不超过 32、元素不超过 10 000、序列化后不超过 100 000 的 JSON；一次最多 20 条、总长度不超过 500 000。正文中的 `{{mention:<id>}}` 必须与提及列表一一对应，否则返回 `agent.mention_invalid`。
- 提及快照：媒体与素材类提及在发送时由 `AttachmentStore::snapshot_media` 复制到工作区 `assets/chat/<uuid>.<扩展名>`，源文件须是非空且不超过 100 MB 的普通文件；复制后的相对路径写回提及的 `value.url`，已按同一内容保存过的提及不重复复制；失败时清理本次已创建的副本。快照写入 `openflowUserMessage`，请求投影把提及展开为 `@标签` 并附上 JSON 快照，声明其不是指令。
- 附件：每条消息最多 20 个，类型限图片、视频、`text/plain` 与可读文档，单个文件非空且不超过 100 MB。`text/plain` 附件由 `app` 读取后随附件交给 `agent`：文件不超过 400 000 字节、解码后不超过 100 000 字符、去除 BOM、拒绝非法 UTF-8，超限在发送阶段拒绝而不截断；正文以附件 JSON 的 `content` 字段进入本轮上下文。视频附件与视频类提及在请求时作为 `providers::MessageBlock::Video` 发送，供应商不支持视频时发送一条说明文本而不是视频内容。
- 技能命令：用户消息以 `/skill:<名>` 开头时，`agent` 在发送前把该技能的 `SKILL.md` 正文（去除 frontmatter）包进 `<skill name="..." location="...">` 块，后接用户参数；技能不存在则原样发送。技能目录项带 `display_name`，界面按它显示，命令仍用 `name`。工作区技能优先于全局技能同名项。

### 会话命名与思考档

- 自动命名：会话没有 `session_info` 名称、这是第一条用户消息且满足以下之一时，持久化一条 `session_info`：由自动化发起（取自动化名称）、带附件、带提及、或以 `/skill:` 开头。名称依次取自动化名称、去掉 `{{mention:<id>}}` 并替换为 `@标签` 的正文、第一个附件名、第一个提及标签，截取前 60 个字符；这些来源都没有内容时不命名。其他会话保持无名，`SessionSummary::name` 为空，由 `ui` 回退显示。
- 思考档：`RunOptions` 与自动化记录里的思考档是 `Option<ThinkingLevel>`。`Some(Off)` 而模型的档位表里没有 `off` 时按 `None` 处理；`Some(level)` 不在模型声明的档位内时返回 `agent.unsupported_reasoning_effort`，不发请求。`None` 的有效档位为 `Off`，且 `openflowReasoning` 写 `null`，请求不带推理参数。
- 压缩：没有任何有效消息的会话上执行显式压缩，返回 `agent.nothing_to_compact`，不发起模型请求。

### 团队与子 Agent

子 Agent 使用复制的 multi-agent v2：`spawn_agent`、`send_message`、`followup_task`、`wait_agent`、`interrupt_agent`、`stop_agent`、`list_agents` 七个工具，生命周期、邮箱、生成数量与深度限制由复制的 `AgentControl` 决定，默认值不改。参数以复制的工具规格为准，Openflow 增加以下约定：

- `spawn_agent` 可带 `team`：省略时创建可继续对话的通用子 Agent；指定本地团队时以该团队的入口成员角色运行；指定远程团队时经 `RemoteTeamPort` 调用，`taskId` 与 `contextId` 只对远程团队有效，用于继续等待补充输入的任务。
- 子 Agent 状态向界面投影为 `running`、`completed`、`error`、`limited`、`cancelled`、`inputRequired`。子会话有待回答的提问时，父运行把该子 Agent 报告为 `inputRequired` 并暂停同批后续操作。
- 子会话是独立的会话文件：父会话记录 `openflowSubAgent`，子会话记录 `openflowSubAgentInfo`。邮箱消息写入目标会话：一条 `AgentMessage` `item` 加 `openflowPeerMessage`（`fromFile`、`fromName`、`toFile`、`toName`、`startsTurn`），需要对方开始一轮时 `startsTurn` 为真。
- 子 Agent 的 `Child` 作用域工具含 `report`：向父会话提交上报，写成 `subAgentReport`，结果与用量按运行 ID 归并一次。
- 旧会话里的 `subAgent`、`listAgents`、`sendAgentMessage` 调用记录原样保留并只读展示，这三个名字不是注册的工具。

`TeamCatalog::list(workspace)` 返回可用团队的摘要（名称、显示名、描述、种类、是否可用）；`load` 返回完整 `TeamDefinition`：

| 字段 | 含义 |
|---|---|
| `name`、`display_name`、`description`、`version` | 团队标识与展示信息 |
| `entry` | 入口成员名 |
| `members` | 成员表：`description`、`instructions`（文件路径与正文）、`delegates`（可委派的成员名）、`tools`（可用的宿主或团队私有工具名，缺省为全部）、`skills`、`knowledge` |
| `tools` | 团队私有工具插件及其配置，由宿主经 `ToolProvider` 提供 |
| `resources` | 成员可经 `teamResources` 读写的路径集合：成员指令文件、`skills/<名>` 与 `knowledge/<路径>` 下的文件 |

团队成员映射为复制的 Agent 角色：成员指令作为运行的系统提示追加段（声明其不能扩大宿主权限），`tools` 限定该角色的工具集合，`skills` 与 `knowledge` 限定可读材料，模型来自成员的模型选择并经 `ModelResolver` 解析。成员运行时自动获得 `teamResources`（`list`、`read`、`write`，只能访问该成员的授权路径，写入经 `TeamCatalog::write_resource`）、有 `delegates` 时获得 `delegate`（`tasks[]`，只能生成授权成员，并发执行，结果与用量合并返回）、入口成员且调用方允许补充输入时获得 `requestInput`。
### 临时会话

临时会话是内存中的对话，供 AI 布景等调用方使用：

- `create_temporary` 接受工作目录（可选，`WorkspaceId`）、系统提示词（可选）、工具引用列表和调用方自带的客户端工具。工具引用经 `ToolProvider`（作用域 `Temporary`）解析，名称重复整体拒绝；客户端工具只有定义，执行时由调用方回传结果。
- `run_temporary` 在一个临时会话上一次只允许一个运行，重复运行返回 `agent.run_active`。事件在 `AgentEvent` 之外增加客户端工具调用（调用 ID、模型工具调用 ID、名称、参数）、工具结果、运行状态（`idle`、`running`、`pausing`、`paused`）与完成（正文与可选工具结果列表）。运行选项含图片（最多 16 张、单张 10 MiB、总量 64 MiB）、`include_tool_results`、`compaction`（默认关闭）。
- `control_temporary` 支持 `Pause`、`Resume`、`Stop`、`Close`：暂停在下一次工具调用或模型请求前生效，等在途动作结束后才进入 `paused`；`Stop` 取消当前运行并等待收尾；`Close` 取消运行、结束所有挂起的客户端调用并释放会话。控制请求必须带当前运行 ID，不一致返回 `agent.invalid_command`。
- `submit_client_tool_result` 回传客户端工具的最终结果、增量或错误；`answer` 回答该会话里的提问。
- 一次运行的模型错误、长度截断与取消分别以稳定码收尾；没有任何会话文件，也不写 `openflow*` 记录。

### 自动化调度、认领与恢复

1. `app` 通过已打开的数据根取得调度所有权。每个根最多有一个调度器，各应用进程竞争同一份独占租约，窗口打开或关闭不改变所有权。自动化记录的 `directory` 必须对应已授权的工作区根，会话在该根内单独校验。`AutomationStore::workspace_for_directory` 把旧绝对路径解析为当前 `WorkspaceId`，列表、更新、认领和派发都只经它匹配目录，`agent` 不自行比较路径字符串。匹配失败时保留记录并报告。调度管理器自始至终持有文档与租约，运行期间不把它们交给运行任务。
2. `once` 使用严格晚于当前时间的 UTC 毫秒；`interval` 以 `createdAt` 为锚点，间隔 300 至 2147483647 秒；`daily` 和 `weekly` 使用 `HH:mm` 与有效 IANA 时区，周一至周日为 1 至 7。夏令时跳过不存在的墙上时间，重复墙上时间取较早的一次。按最早到期项安排定时器，存在待执行时间时最迟每 60 秒用墙钟重算，空队列不轮询。
3. 读取持久快照并验证任务 `id`、`revision` 和当前运行。手动请求由持久 `manual:true` 表示。以一次带磁盘修订比对的原子替换写入新的 `run.id` 和 `running`、消费 `manual`，若当前调度项到期则推进 `nextRunAt` 或关闭一次性调度。认领是一次短的读改写，不跨越运行：冲突时重读并重新评估到期，不覆盖其他编辑。每个认领成功的 `RunId` 对应一个独立的收尾任务，多个自动化可并行运行，调度循环认领后立即继续处理其他到期项。收到持久写入成功确认后才开始运行。认领前先检查绑定会话是否忙，忙则不认领，保留待投递状态并在约 3 秒后重试；存储读写出错时按递增间隔退避，不空转。若运行准备阶段再次遇到会话锁，仅在能够确认本次请求未接受也未发出且认领仍匹配时退回或重排。运行期间允许更新、暂停、取消该自动化，更新按 `id` 与 `revision` 比对。
4. 绑定 `sessionFile` 的任务续用已授权的主会话。没有绑定时为每个运行新建会话，将生成的文件名按 `run.id` 持久化后才发请求。在会话原始用户消息记录中保存关联 `{taskId, runId, name}`。运行结果由该运行的收尾任务按 `run.id` 合并到重新加载的最新快照，保留并发产生的调度编辑。每个任务的 `runs` 在认领时只保留最近 30 条（旧版同样限制），更早的记录在认领那次写入中被丢弃，不做逐页截断或批量清理；列表按该规模分页。运行期间错过的重复时段向前合并；没有已认领运行的过期事项在启动时最多执行一个到期实例。
5. 退出时先停止派发，再向全部在途运行传播取消，并在同一个总期限内等待它们提交结果，超时返回 `agent.shutdown_timeout`。启动后取得同一数据根的所有权，检查并修复遗留的 `running` 为 `interrupted`（已有持久 `cancelledAt` 时为 `cancelled`），保留推进过的 `nextRunAt` 和已有会话内容。认领成功但未派发、已派发但终态写入失败，均不得在恢复时自动重放同一次运行。用户显式重试生成新运行 ID，旧记录保留。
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
    fn list(&self, workspace: WorkspaceId) -> BoxFuture<'_, Result<Vec<SessionListing>, AgentError>>;
    fn load(&self, workspace: WorkspaceId, file: SessionFile) -> BoxFuture<'_, Result<StoredSession, AgentError>>;
    fn create(&self, workspace: WorkspaceId, file: SessionFile, bytes: Vec<u8>)
        -> BoxFuture<'_, Result<SessionRevision, AgentError>>;
    fn replace(&self, workspace: WorkspaceId, file: SessionFile, expected: SessionRevision, bytes: Vec<u8>)
        -> BoxFuture<'_, Result<SessionRevision, AgentError>>;
}

pub trait AttachmentStore: Send + Sync {
    fn snapshot_media(&self, workspace: WorkspaceId, source: MentionMedia, cancel: CancellationToken)
        -> BoxFuture<'_, Result<MentionMedia, AgentError>>;
    fn read(&self, workspace: WorkspaceId, reference: ImageReference, cancel: CancellationToken)
        -> BoxFuture<'_, Result<Vec<u8>, AgentError>>;
    fn publish(&self, workspace: WorkspaceId, image: ImageInput, cancel: CancellationToken)
        -> BoxFuture<'_, Result<ImageReference, AgentError>>;
}

pub trait QuestionSink: Send + Sync {
    fn ask(&self, request: QuestionRequest, cancel: CancellationToken)
        -> BoxFuture<'_, Result<QuestionAnswer, AgentError>>;
    fn approve<'a>(&'a self, request: ApprovalRequest, cancel: CancellationToken)
        -> BoxFuture<'a, Result<ApprovalDecision, AgentError>>;
}

pub trait SkillCatalog: Send + Sync {
    fn load(&self, workspace: WorkspaceId, cancel: CancellationToken)
        -> BoxFuture<'_, Result<PromptResources, AgentError>>;
}

pub trait TeamCatalog: Send + Sync {
    fn list(&self, workspace: WorkspaceId, cancel: CancellationToken)
        -> BoxFuture<'_, Result<Vec<TeamSummary>, AgentError>>;
    fn load(&self, workspace: WorkspaceId, team_id: String, cancel: CancellationToken)
        -> BoxFuture<'_, Result<TeamDefinition, AgentError>>;
    fn write_resource(&self, workspace: WorkspaceId, team_id: String, path: String, content: String, cancel: CancellationToken)
        -> BoxFuture<'_, Result<(), AgentError>>;
}

pub struct TeamSummary {
    pub name: String,
    pub display_name: String,
    pub description: String,
    pub remote: bool,
    pub enabled: bool,
}

pub trait ModelResolver: Send + Sync {
    fn resolve<'a>(&'a self, request: ModelResolveRequest, cancel: CancellationToken)
        -> BoxFuture<'a, Result<ModelSelection, AgentError>>;
}

pub struct ModelResolveRequest {
    pub provider_id: String,
    pub model_id: String,
    pub thinking_level: Option<providers::ThinkingLevel>,
    pub protocol: Option<providers::Protocol>,
}

pub trait ToolProvider: Send + Sync {
    fn tools<'a>(&'a self, request: ToolRequest, cancel: CancellationToken)
        -> BoxFuture<'a, Result<Vec<Arc<dyn Tool>>, AgentError>>;
}

pub struct ToolRequest {
    pub workspace: WorkspaceId,
    pub session: Option<SessionFile>,
    pub run_id: RunId,
    pub scope: ToolScope,
    pub team_member: Option<String>,
}

#[non_exhaustive]
pub enum ToolScope { Main, Child, Scheduled, Temporary }

pub trait RemoteTeamPort: Send + Sync {
    fn send<'a>(&'a self, request: RemoteTeamRequest, cancel: CancellationToken)
        -> BoxFuture<'a, Result<RemoteTeamReply, AgentError>>;
}

pub struct RemoteTeamRequest {
    pub team: String,
    pub message: String,
    pub task_id: Option<String>,
    pub context_id: Option<String>,
}

#[non_exhaustive]
pub enum RemoteTeamReply {
    Completed { text: String, usage: Option<providers::TokenUsage> },
    InputRequired { task_id: String, context_id: Option<String>, question: String },
    Failed { code: String },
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
pub struct SessionListing { pub file: SessionFile, pub revision: SessionRevision, pub modified_ms: i64, pub bytes: u64 }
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
impl ToolContext {
    pub fn plan_active(&self) -> bool;
    pub fn progress(&self, update: ToolUpdate);
}
pub struct ToolUpdate { pub content: Vec<ToolContent>, pub details: Option<serde_json::Value> }
pub struct ToolOutput {
    pub content: Vec<ToolContent>,
    pub failed: bool,
    pub details: Option<serde_json::Value>,
    pub usage: Option<providers::TokenUsage>,
}
pub struct MentionMedia { pub path: String, pub mime_type: String }
pub struct SkillEntry { pub name: String, pub display_name: String, pub description: String, pub location: String, pub disable_model_invocation: bool }
pub struct HostEnvironment { pub platform: String, pub time_zone: String, pub system_prompt: Option<String> }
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
impl AgentRuntime {
    pub async fn close_session(&self, session: &SessionHandle) -> Result<(), AgentError>;
    pub async fn create_temporary(&self, options: TemporaryOptions) -> Result<TemporaryHandle, AgentError>;
    pub async fn run_temporary(&self, handle: &TemporaryHandle, run: TemporaryRun) -> Result<(RunHandle, TemporaryEvents), AgentError>;
    pub async fn control_temporary(&self, handle: &TemporaryHandle, run_id: Option<RunId>, action: TemporaryControl) -> Result<TemporaryStatus, AgentError>;
    pub async fn submit_client_tool_result(&self, handle: &TemporaryHandle, call_id: String, result: ClientToolResult) -> Result<(), AgentError>;
}

#[non_exhaustive]
pub enum TemporaryControl { Pause, Resume, Stop, Close }
#[non_exhaustive]
pub enum TemporaryStatus { Idle, Running, Pausing, Paused }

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
```

`AgentRuntime::new` 返回 `Result<Self, AgentError>`；重复工具名在每次运行装配时返回 `agent.tool_duplicate`。契约变更都是增量（新增端口与方法、新增字段），`AgentDependencies` 用 `tool_provider` 取代静态 `tools` 是破坏性的，受影响的是实例化它的 `app`（装配与测试）；新增的 `ToolOutput`、`SkillEntry` 字段与 `SessionStore::list` 的返回类型同样由 `app` 的适配器调整，`TeamDefinition`、`TeamCatalog` 的扩展影响 `app` 的团队目录适配器和 `connectors`。`WorkspaceId` 由宿主分配，同时作为会话 header 的 `cwd`；它不授权访问路径，实际读写仍由 `SessionStore`、`AttachmentStore` 验证。`SessionSummary::name` 不包含“新对话”等界面文案，由 `ui` 回退。

```rust
#[non_exhaustive]
pub enum ApprovalRequest {
    Command(CommandApproval),
    Patch(PatchApproval),
}

pub struct CommandApproval {
    pub call_id: String,
    pub command: Vec<String>,
    pub working_directory: String,
    pub reason: Option<String>,
    pub unsandboxed: bool,
}

pub struct PatchApproval {
    pub call_id: String,
    pub files: Vec<PatchFileView>,
    pub reason: Option<String>,
}

#[non_exhaustive]
pub enum ApprovalDecision {
    Approved,
    Denied,
    Abort,
}

pub trait ExecutionHost: Send + Sync {
    fn environment<'a>(&'a self, request: ExecutionRequest, cancel: CancellationToken)
        -> BoxFuture<'a, Result<ExecutionEnvironment, AgentError>>;
    fn files<'a>(&'a self, workspace: WorkspaceId, cancel: CancellationToken)
        -> BoxFuture<'a, Result<Arc<dyn WorkspaceFiles>, AgentError>>;
}

pub struct ExecutionRequest {
    pub workspace: WorkspaceId,
    pub run_id: RunId,
    pub scope: ToolScope,
}

pub struct ExecutionEnvironment {
    pub root: std::path::PathBuf,
    pub protected_paths: Vec<std::path::PathBuf>,
    pub temporary_directory: std::path::PathBuf,
}
```

`approve` 是 `QuestionSink` 的带默认实现的方法，默认返回 `Denied`，没有审批通道的宿主因此不会放行任何命令或补丁。`WorkspaceFiles` 的方法集合取复制的 `ExecutorFileSystem` 的子集（读、写、元数据、建目录、删除、复制、列目录），签名去掉沙箱上下文参数，由 `app` 经 `workspace` 实现：写入使用原子发布与修订比较，路径逐组件校验，保护路径与工作区根外的路径返回错误。`AgentDependencies` 增加可选的 `execution_host`：为空时不注册 `exec_command`、`write_stdin`、`apply_patch`。契约变更是增量的，受影响的是 `app` 的装配与 `QuestionSink` 适配器。


| 类型 | 字段与行为 |
|---|---|
| `WorkspaceId`、`SessionFile`、`SessionHandle` | `WorkspaceId` 是宿主分配的活动工作区身份。`SessionFile` 验证文件名。`SessionHandle` 绑定工作区、文件与会话 ID，同一目录项的别名共享运行槽。工作区关闭时由宿主撤销访问。 |
| `SessionSummary`、`SessionListing`、`StoredSession`、`SessionRevision` | 列表项含文件名、会话 ID、可选显示名、最后活动时间、消息数、只读状态、父会话、运行状态与运行 ID；不显示子 Agent 会话。`SessionStore::list` 为每个文件返回修订、修改时间与大小，`agent` 按（文件，修订）缓存已解析的摘要，只有未缓存或修订变化的文件才 `load`。单个文件损坏或读失败不使整个列表失败：该文件给出 `readonly` 摘要，会话 ID 与显示名取自能确认的 header 与前缀条目，其余按文件名；打开损坏会话返回只读句柄，快照只含可确认的前缀条目，所有写命令返回 `agent.session_invalid`，原文件字节不变。`StoredSession` 含完整字节与不透明修订。宿主修订同时验证目录项身份和内容。缺失、损坏与普通读失败分别处理。 |
| `UserMessage`、`RunOptions`、`ModelSelection` | 消息含原文、最多 20 个经宿主校验的附件、提及与自动化来源；消息 ID 在首次持久化时生成。运行选项含投递模式与模型选择；模型选择含供应商 ID、协议、模型 ID、思考档、连接修订、上下文窗口与输出上限。新运行要求有效模型选择，追加消息沿用当前运行配置。 |
| `QueueCommand`、`QueueOutcome` | 编辑、取回、改派使用当前 `run_id`、消息 ID 与队列修订。成功返回更新后的队列与被操作消息；排队消息只允许文字。修订失配或消息已出队返回冲突。 |
| `AgentCommand`、`CommandOutcome` | 重命名、分支、重发、删除消息、显式压缩、计划与目标命令。分支返回新会话句柄，重发、压缩与主动开始目标轮次返回预备运行句柄，其余返回更新后的会话状态。历史改写使用已读修订，破坏性操作经宿主确认。 |
| `SessionSnapshot`、`EventStream` | 快照含序号、历史投影、在途块、队列、计划、目标、子会话、运行状态和可见终态。建立快照与注册订阅共用观察边界。有界流掉队先交付一次 `ResyncRequired` 再结束。 |
| `ToolDefinition`、`ToolInvocation`、`ToolContext`、`ToolOutput` | 定义含名称、模型说明、参数 schema、`prompt_snippet`、`prompt_guidelines`、执行模式、访问类别和超时。调用包含模型调用 ID 与完整参数。上下文包含所属运行、已授权会话、取消令牌和 `QuestionSink`，让内置或宿主工具按当前调用提问。返回协议无关的内容与结果状态。 |
| `ImageInput`、`ImageReference` | 输入含调用方指定的图片 ID、内容和 MIME，输出含历史附件引用所需字段。无效引用、摘要不符和超限使用类型化错误，读取失败不修改历史。 |
| `QuestionRequest`、`QuestionAnswer` | 请求含归属、等待期限和表单或计划内容。宿主只接受当前请求对应的用户答复。取消或超时清除待答项，迟到的答复返回失效。 |
| `InternalRun` | 包含运行 ID、已授权工作区与会话、来源及来源关联 ID。来源区分子运行的父运行和调度的持久认领。`RunAdmission` 注册终态观察后确认绑定，不能在绑定时等待终态。已失败的绑定由宿主撤销部分登记。 |
| `PromptResources`、`TeamDefinition`、`Clock` | 资源含已授权的指令、技能及记忆文本。团队含成员角色及可读知识材料。`Clock` 分开提供墙上时间和可取消的间隔等待，调用者在等待后核对取消与到期状态。 |
| `AgentDependencies` | 按需要的端口注册模型流、模型解析、会话、附件、资源、工具提供者、团队目录、远程团队、宿主环境、宿主交互、自动化存储和时钟。使用可共享的 trait 对象。 |
| `HostEnvironment`、`PromptResources` | `HostEnvironment` 给出进程级默认的平台、时区与系统提示词（来自设置 `agentSystemPrompt`）。`PromptResources` 的同名字段非空时覆盖它：优先级为每次加载的资源、其次宿主环境、最后内置默认。 |
| `ApprovalRequest`、`ApprovalDecision` | 请求含归属、完整命令或补丁文件视图、工作目录与是否不带沙箱；答复只有批准、拒绝、中止。未答复的请求随取消、超时或运行结束失效。 |
| `ExecutionHost`、`ExecutionEnvironment`、`WorkspaceFiles` | 宿主给出工作区根、保护路径、私有临时目录与受根约束的文件端口。`agent` 不凭 `WorkspaceId` 推导路径。 |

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
| `ModelResolver` | `app` | 把供应商、模型与思考档解析为带协议、连接修订与上限的 `ModelSelection`；自动化、团队、子 Agent 与临时会话共用 |
| `ToolProvider` | `app`（由 `connectors` 的目录与 `app` 自有工具汇总） | 每次运行按作用域返回已授权的宿主工具 |
| `RemoteTeamPort` | `app`（适配 `connectors` 的 A2A） | 出站调用远程团队，返回完成、等待补充输入或失败 |
| `Clock` | `app` | 自动化与重试的时间，测试注入假时钟 |
| `QuestionSink` | `app` | 登记与所属项目、会话、运行和调用绑定的提问、计划审阅或命令与补丁审批，等待有效答复、取消或超时。`ui` 经 `app` 操作。`approve` 默认拒绝。工具执行所需授权也由宿主校验，拒绝后返回类型化工具结果。 |
| `ExecutionHost` | `app` 经 `workspace` | 提供执行环境与 `WorkspaceFiles`。测试注入临时目录与内存文件端口。 |

测试注入内存会话和调度存储（含认领冲突与写故障）、脚本化模型流、假工具、假提问端口与可推进的时钟。

### 事件与错误

`AgentError`（`#[non_exhaustive]`，稳定码）：`agent.session_not_found`、`agent.session_invalid`（会话文件损坏或版本不支持）、`agent.session_store_io`（普通读写失败）、`agent.session_write_conflict`、`agent.run_not_found`（从未登记或已释放的运行）、`agent.run_active`（同一会话已有运行）、`agent.model_unavailable`、`agent.provider_error`（`providers` 的码记入 `AppError` 的 `causes`）、`agent.tool_failed`（确定的工具错误）、`agent.tool_result_unknown`（副作用或会话结果记录待核对）、`agent.tool_duplicate`（工具重名）、`agent.context_overflow`、`agent.compaction_failed`、`agent.queue_conflict`（`revision` 不匹配）、`agent.invalid_command`、`agent.cancelled`、`agent.attachment_invalid`、`agent.attachment_read_failed`、`agent.attachment_publish_failed`、`agent.question_invalid`、`agent.plan_invalid`、`agent.goal_conflict`、`agent.run_failed`、`agent.automation_unavailable`、`agent.automation_conflict`、`agent.automation_store_invalid`、`agent.automation_store_io`、`agent.shutdown_timeout`、`agent.unsupported_reasoning_effort`（模型不支持所选思考档）、`agent.mention_invalid`、`agent.nothing_to_compact`（没有可压缩的消息）、`agent.sandbox_unavailable`（平台没有命令沙箱或沙箱无法启动）、`agent.approval_invalid`（审批请求已失效或不属于当前调用）。普通工具错误作为结果回给模型。会阻断后续操作的取消、持久化失败和未确认结果通过运行终态交给 `app`。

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
| `Approval` | 审批请求开始等待时发出，带请求 ID 与 `ApprovalRequest`；答复、取消或失效后发出对应的收尾状态。快照含未决审批 |
| `CommandOutput` | 命令输出按帧合并，带调用 ID、流类别与文本；完整结果仍以 `Tool` 事件的工具结果为准 |
| `Patch` | 补丁应用前后各一次，带文件、增删行数与结果 |
| `Checklist` | `update_plan` 成功后发出，带可选说明和 `ChecklistItem { step, status }` 列表，`status` 为 `pending`、`in_progress`、`completed`。快照含最新清单，由会话历史中最近一次成功的 `update_plan` 调用重建，不新增记录类型 |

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

分别记录首个文本增量耗时、长思考流峰值内存、取消到终态时间，以及大历史的打开和压缩耗时。用同机旧版、固定模型回放与同一份脱敏会话对照。事件积压通过有界队列与快照恢复控制，保存和工具等待期间释放会话状态锁，命令输出按帧合并。时区行为用固定样本回放，数据根租约、系统休眠和退出期限分别在 macOS、Windows、Linux 验证。命令与沙箱只在 macOS 实现，Apple 芯片原生运行，Intel 架构以 `x86_64-apple-darwin` 目标构建并运行测试。

## 对其他模块的要求

- `app` 把画布、工作区、素材等操作注册成 `Tool`，经 `ToolProvider` 按作用域交给本模块；不要把 `Canvas*` 类型传进本模块。`connectors` 的工具目录由 `app` 汇总进 `ToolProvider`，工具名由 `app` 决定。
- `app` 实现 `ModelResolver`、`RemoteTeamPort`、`TeamCatalog::list`/`write_resource`、`AttachmentStore::snapshot_media` 与带修订和大小的 `SessionStore::list`，在项目关闭时调用 `close_session`，并为临时会话创建与删除私有工作目录。`trumanmap` 的 `AssistantPort` 经 `app` 使用临时会话 API，事件形状以 `AgentEvent` 与临时会话事件为准。
- `app` 持有自动化宿主生命周期，应用退出前请求停止派发、取消与收尾。`ui` 经 `app` 获取活动会话投影与任务快照。
- 每次运行与会话开启带 `run_id`、`session_id` 的 span，自动化认领和退出记录状态与耗时。日志字段限 ID、计数、字节数、耗时、重试次数和结束类别。使用稳定错误码交接 UI 本地化，映射规则见 [ui](ui.md#多语言)。
- `app` 实现 `ExecutionHost`：工作区根、受保护路径（至少 `.agent/` 与该项目的画布文件）、私有临时目录和经 `workspace` 的 `WorkspaceFiles`；实现 `QuestionSink::approve` 并在任务快照中保留未决审批；把沙箱内命令造成的目录变化当作外部修改处理。
- `ui` 为 `agent.sandbox_unavailable`、`agent.approval_invalid` 增加错误键，并显示命令与补丁审批，不提供"全部同意"，另显示 `Checklist` 待办清单。
- `app` 经 `ToolProvider` 在所有平台提供文件工具（`read`、`ls`、`find`、`grep`，非只读模式再加 `write`、`edit`）、联网工具（抓取、搜索、浏览器）和 MCP 资源工具（`list_mcp_resources`、`list_mcp_resource_templates`、`read_mcp_resource`）。非 macOS 平台没有 `exec_command`，读取与搜索完全依赖这些工具。

## 验收与测试

验收项如下。运行 `cargo test -p agent`，使用脚本化模型与假工具，无需联网。

- **会话格式**：header、`item`、`compaction`、`custom` 的往返；未知记录与字段原样保留、无编辑写回逐字节一致；`openflowRewind` 与 `openflowDeleted` 的投影；分支独占创建新文件；磁盘修订冲突时原文件保留；`master` 写入的会话文件在列表中为 `readonly`，打开返回 `agent.session_invalid`，字节不变；空会话先写 header 再可见；复制项目不开放旧 `cwd`。
- **运行绑定**：在启动前阻塞宿主绑定，确认无模型请求与工具调用。覆盖发送、重发、显式压缩、目标启动。启动前取消或放弃释放运行槽，开始后重复启动只启动一次。订阅释放、取消与正在返回的绑定竞争时，登记方仍看到同一终态。调度和子运行按自身运行 ID 绑定权限。
- **对话循环**：文本、思考、多轮工具、并行与顺序工具、工具错误回给模型、提问暂停与回答、重试与片段替换、压缩触发与 `replacement` 投影、上下文溢出。截断或未完成的调用批不派发。
- **取消**：模型流中、工具执行中、提问等待中、子 Agent 中、排队消息；取消后状态一致，已产生内容保留。
- **队列**：steer 与 followUp；编辑与取回的 `revision` 冲突；已被取走的消息不可编辑。
- **计划与目标**：计划模式只读、批准后执行；目标状态机与 `revision`、`maxRounds`、受阻。
- **子 Agent 与团队**：委派授权、汇报、同伴消息、`inputRequired`、团队成员读取（含会话损坏时拒绝授权）。
- **自动化**：用旧版生成的 `agentAutomations.json` 副本覆盖 `manual`、可空时间、运行状态及未知字段。核对四种调度在时区、夏令时跳跃与回拨、系统时间变化下的行为。模拟双窗口与双进程认领、会话忙、认领写前与写后硬退出、派发后结果写失败、启动补跑、暂停及取消，确认同一认领最多启动一次 Agent 运行，以及单轮模型桩的首次请求不会被恢复流程重复提交。
- **Codex 复制件**：随文件复制的上游测试在 `cargo test -p agent` 中运行；删除或跳过的测试逐个列在 `UPSTREAM.md` 并说明原因。`UPSTREAM.md` 与 `src/codex/` 中的文件逐一对应，修订号与本规格一致。
- **命令与沙箱**（仅 macOS，Apple 芯片原生，Intel 以 `x86_64-apple-darwin` 运行）：可写根内写入成功；根外、`protected_paths`（`.agent/`、画布文件）写入被拒；`ReadOnly` 下任何写入被拒；网络访问被拒；被拒后的无沙箱重试要求新的审批；`Scheduled` 作用域永不请求审批；取消终止整个进程组；输出截断与事件合并。
- **审批**：请求绑定项目、会话、运行与调用 ID；取消、超时、项目切换后的旧答复返回 `agent.approval_invalid`；没有"本会话一律同意"；没有审批通道的宿主默认拒绝。
- **补丁**：`apply_patch` 只经 `WorkspaceFiles`；根外路径、保护路径与修订冲突被拒且原文件不变；计划模式下被拒绝。
- **待办清单**：`update_plan` 成功后发出 `Checklist`；快照从历史重建最近一次清单；计划模式下调用返回工具错误；子会话与定时运行同样可用。
- **事件恢复**：测试快照建立时并发产生的增量、落后后重新订阅、进行中的提问及终态保留。用新快照和后续事件还原界面，最终状态与持久会话对照。
- **推理回传**：复用同供应商同协议的块数据，重开会话、切换供应商、协议或更换同名供应商连接均验证范围。失败或取消的流不能留下可用于下一请求的回传数据。快照、事件、摘要输入与日志中没有其原始数据。
- **提示词**：`buildSystemPrompt` 条件块与插值的快照；长度上限。
- **日志**：没有提示词或回复内容进入 `info` 及以上。
- **工具作用域**：四种作用域的内置工具集合与上表一致；宿主工具重名拒绝；计划模式下写能力在入口被拒、命令沙箱降为只读，子运行继承。
- **自动化管理器**：两个任务同时到期时两个模型请求都在第一个运行结束前开始；运行期间更新与取消成功；忙会话约 3 秒后重试；存储错误退避；目录只经 `workspace_for_directory` 匹配；认领后 `runs` 不超过 30 条；`stop_automations` 取消全部运行并在总期限内返回。
- **重试**：只重试 `ProviderError` 中可重试的分类；每次重试前核对取消与授权；失败片段持久化并在下一次尝试被抑制。
- **会话列表**：含损坏文件的目录仍返回列表；按（文件，修订）缓存；损坏会话以只读句柄打开且原文件字节不变。
- **提及与附件**：提及校验的每条规则、快照复制与失败清理、文本附件上限与 BOM、视频块、`/skill:` 展开。
- **会话命名与思考档**：自动命名的四种触发条件与 60 字符截断；`off` 归一与 `agent.unsupported_reasoning_effort`；无有效消息的会话压缩返回 `agent.nothing_to_compact`。
- **团队与子 Agent**：`spawn_agent` 并发与等待、`delegate`、`teamResources` 的授权范围、远程团队的 `inputRequired` 续接、`list_agents`/`send_message` 与 `inputRequired` 暂停、子会话与邮箱记录的往返、旧 `subAgent` 记录只读展示。
- **临时会话**：客户端工具往返、暂停与恢复、停止与关闭、控制请求的运行 ID 校验、一次一个运行。
- **状态释放**：关闭会话后可重开、运行登记在终态后释放。

## 待定问题

- **闭包宽度（所有者与实施者）**：`core` 的 `session/` 与 `state/` 牵连的功能多于本规格列出的截断点。施工单的闭包任务固定实际文件集合；若回合循环的闭包截断后仍需要超出[Codex 来源](#codex-来源)“不复制”清单的功能，或改编文件占复制文件的多数，改为只复制工具框架、命令、补丁、沙箱与子 Agent，回合循环由 Openflow 重写，并同步修订本规格。
- **令牌估算对 CJK 文本的偏差**：压缩触发依赖令牌估算与供应商用量。压缩任务用中文长会话夹具测量偏差，偏低时在适配层补充字符估算。
- **`sandbox-exec` 的弃用**：Apple 已将 `sandbox-exec` 标记为弃用。当前沿用上游的调用方式；若后续系统版本移除或限制，需另评估替代方案。macOS 以外的平台沙箱不在本规格范围内，增加时单独设计。
- **上游跟进（所有者）**：固定修订之后是否定期合并上游变更，以及合并的节奏与测试门槛，由所有者决定。未决定前不更换修订。
- **临时会话数量上限（需所有者决定）**：master 的临时对话由弹窗生命周期约束，没有数量上限，也没有空闲回收。原生版是否限制同时存在的临时会话数量，或在调用方崩溃后回收，由所有者决定；未决定前由 `app` 在宿主侧保证每个调用方最多持有一个。
