# Agent 施工单

## 1. 概览

实现 [agent 模块规格](../modules/agent.md) 定义的会话、模型循环、工具调度、团队和自动化。使用旧版会话与调度记录在隔离目录中验证数据兼容。通过 `app` 的无界面集成验收真实会话存储、画布撤销和调度租约。

## 2. 实现约定

- 在独立 worktree 工作。只改任务列出的文件，按 [Rust 约定](../../../crates/AGENTS.md) 和 [迁移依赖规则](../AGENTS.md) 执行。实现文件不写注释，测试之外禁止 `unwrap`、`panic!` 和 `unsafe`。只使用迁移计划已批准的依赖。时区使用 `chrono` 0.4 + `chrono-tz` 0.10，固定样本与依赖变更一起评审。
- 以模块规格的公开契约为准。对照旧行为时用 `git show master:<路径>`。会话夹具使用锁定的 Pi 0.85.1、`bun.lock` 校验和与 Openflow 补丁，去除凭据、可识别路径、个人内容，保留字段和记录顺序。
- 文本流使用脚本化 `ModelStream`，存储使用内存假端口或临时目录。录制、回放和自动验收均使用固定输入。真实适配器由 `app` 接入，验收范围见 [app 契约](../modules/app.md#契约contracts)。
- 核对本施工单列出的构建和验收命令。结构化日志只记录会话与运行 ID、字节数、计数、耗时和稳定码。i18n 交接遵循 [UI 多语言映射](../modules/ui.md#多语言)；本模块只返回稳定码与模型可见的工具/提示词文本，不生成界面文案。`ui` 施工单建立时按模块文档的错误码表补键。

## 3. 依赖图与并行顺序

| 波次 | 并行组 | 前置 |
|---|---|---|
| 1 | T1 契约与骨架 | `providers` 文本契约已确定 |
| 2 | T2 会话与附件、T3 调度规则与旧快照 | T1，各自使用独立文件 |
| 3 | T4 对话、工具与运行生命周期 | T2，可使用脚本化文本流 |
| 4 | T5 计划、目标与团队、T6 自动化认领和恢复 | T3、T4，共用运行契约 |
| 5 | T7 合并验收与宿主交接 | T5、T6，真实 `providers` 文本适配用于 `app` 集成验收 |

T1 单独更新 crate 根、清单和工作区锁文件。各任务分支只改表中的文件。T1 建立空模块，后续任务填入自己的模块并保持 crate 可构建。调度与委派经 T4 建立的内部运行准备与启动入口接入。合并人按波次集成，运行最终验收并处理评审发现。

## 4. 文件

| 文件 | 所属任务与职责 |
|---|---|
| `crates/agent/src/agent.rs`、`crates/agent/src/contracts.rs`、`crates/agent/src/session.rs`、`crates/agent/src/schedule.rs`、`crates/agent/src/runtime.rs`、`crates/agent/src/modes.rs`、`crates/agent/src/automation.rs`、`crates/agent/Cargo.toml`、`Cargo.lock` | T1。模块声明、共享输入输出、宿主端口、依赖与可编译的占位实现 |
| `crates/agent/src/session.rs`、`crates/agent/tests/fixtures/session-v1.jsonl`、`crates/agent/tests/fixtures/session-v2.jsonl`、`crates/agent/tests/fixtures/session-v3.jsonl`、`crates/agent/tests/fixtures/README.md` | T2。旧会话树、历史操作、附件读取与覆盖；夹具来源与缺口见 README |
| `crates/agent/src/schedule.rs`、`crates/agent/tests/fixtures/agent-automations.json` | T3。日历计算、自动化快照与旧格式夹具 |
| `crates/agent/src/runtime.rs`、`crates/agent/tests/runtime.rs` | T4。模型循环、工具派发、队列、快照与取消 |
| `crates/agent/src/modes.rs` | T5。计划与目标状态机；测试在文件内 |
| `crates/agent/src/automation.rs`、`crates/agent/tests/automation.rs` | T6。认领、时钟、退出和失败恢复 |

## 5. 数据流

~~~
AppHandle → 已登记的 RunId → 宿主绑定 → RunHandle::start
                                         ↓
SessionStore → 会话树 → ModelStream → 文本事件 → 快照 / 增量
                                         ↓
                                完整调用 → 权限校验 → Tool
                                         ↓
                                SessionStore 提交结果 → 下一轮
AutomationStore → 持久认领 → RunAdmission → 同一运行入口
~~~

## 6. 任务

### T1 定型公开契约与端口

- **目的**　固定 Agent、供应商与宿主间的运行和持久化边界，供后续任务使用假端口独立验收。
- **前置**　阅读 [Agent 公开契约](../modules/agent.md#对外提供) 和 [供应商文本契约](../modules/providers.md#对外提供)。对照 `master:apps/server/src/agent/runtime/types.ts` 的事件、队列、团队和调度数据。对照当前 `crates/types/src/contracts.rs` 的 ID 和取消令牌。
- **文件**　修改 `crates/agent/src/agent.rs` 的模块声明与重导出，填充 `crates/agent/src/contracts.rs`。修改 `crates/agent/Cargo.toml` 与 `Cargo.lock`。创建第 4 节列出的五个空私有实现文件供后续任务使用。
- **接口**　按规格声明公开输入输出、错误与宿主端口。保留 `RunId`、`SessionId` 和 `CancellationToken` 的现有共享类型。所有需要动态注入的异步端口使用 `BoxFuture`。`AgentRuntime`、启动句柄、`RunCompletion` 与事件流的行为在 T4 实现。
- **步骤**
  1. 在 `contracts.rs` 定义会话、运行、队列、工具、模式和调度值类型。定义 `SessionStore`、`AttachmentStore`、`ModelStream`、`QuestionSink`、`RunAdmission`、`AutomationStore`、`AutomationLease`、`SkillCatalog`、`TeamCatalog` 和 `Clock`，为试验使用的假端口保留相同签名。
  2. 在 `contracts.rs` 给 `AgentError` 实现稳定码和 `AppError` 转换。供应商错误用稳定码作为原因。构造器校验文件名、ID 与受限输入。
  3. 在 crate 根声明实现模块，统一公开重导出。写入并固定以下依赖：`chrono` 0.4、`chrono-tz` 0.10、`futures` 0.3、`serde` 1（`derive`）、`serde_json` 1、`sha2` 0.10、`thiserror` 2、`tokio` 1（`macros`、`rt`、`sync`、`time`）、`uuid` 1（`v4`）；测试依赖 `insta` 1（`json`）与 `tempfile` 3。时区选择用固定样本复核后与 `MIGRATION_PLAN.md` §3 一并登记。
- **要点**　`SessionRevision` 和 `AutomationRevision` 是宿主管理的比较标记，Agent 只传递。`RunAdmission` 接收所有权独立的 `RunCompletion`。宿主登记观察者后才返回确认，启动仍竞争同一取消状态。契约声明不执行 I/O，错误码由 UI 本地化，无运行日志。
- **测试**　在 `contracts.rs` 覆盖会话文件名、输入限制、稳定码与原因链，使用固定字符串。
- **完成条件**　`cargo build -p agent --locked`、`cargo test -p agent --locked contracts`、`cargo metadata --locked --no-deps --format-version 1` 均退出 0。Agent 本地依赖边为 `logging`、`providers` 和 `types`。

### T2 保存会话树与旧附件

- **目的**　继续旧会话、改名、分支与恢复时保留未知字段、分支结构及原始附件引用。
- **前置**　T1 的 `SessionStore`、`AttachmentStore` 与会话数据。对照 `master:apps/server/src/agent/runtime/sessions.ts` 的 `createAgentConversation`、`branchAgentConversation`、`getAgentSession`、`renameAgentSession`、`deleteAgentMessage`，以及 `master:apps/server/src/agent/runtime/imageAttachments.ts` 的 `getAgentImageReference`、`readAgentImage`、`saveAgentImage`。按规格校核 Pi 会话管理发布包。
- **文件**　实现 `crates/agent/src/session.rs`。创建第 4 节三份会话夹具。
- **接口**　实现 `SessionStore` 语义对应的会话读取、创建与提交辅助函数。`SessionDocument::parse(bytes: &[u8]) -> Result<SessionDocument, AgentError>` 构建历史树与只读状态，`SessionDocument::encode(&self) -> Result<Vec<u8>, AgentError>` 为可编辑会话生成完整提交字节。会话投影按 [会话文件](../modules/agent.md#会话文件) 还原。
- **步骤**
  1. 在 `session.rs` 读取头、版本和有序条目，构建当前叶及分支投影。对 v1/v2 按规格做内存升级，对未来版本和无法安全续写的数据保留只读状态。
  2. 在 `session.rs` 实现独占创建和分支、追加改名、显式确认后的消息删除占位、重发消息选择与修订比较。按原顺序写回未知记录及字段。
  3. 在 `session.rs` 从已授权附件端口取回模型请求所需图片，验证长度、哈希与 MIME。保存原图与发送版引用后再记录会话条目。用旧版语义恢复原文、提及与已移出请求预算的附件。
- **要点**　禁止根据旧 header 的 `cwd` 或 `parentSession` 开放其他目录。无编辑时不触发迁移写入。冲突报 `agent.session_write_conflict`，坏格式报 `agent.session_invalid`，读取不存在报 `agent.session_not_found`，普通 IO 失败报 `agent.session_store_io`。会话读取的耗时与字节数用 `debug`，会话打开完成用 `info`，失败由调用者记录。
- **测试**　在 `session.rs` 的单元测试用录制的 v3 及按发布包规则构造的 v1/v2 夹具，覆盖最后叶、压缩、未知记录、空会话独占创建、复制项目、同目录项别名、内容和目录项冲突、坏文件、未来版本与外置图像引用。断言失败后原始字节一致。
- **完成条件**　`cargo build -p agent --locked` 和 `cargo test -p agent --locked --lib session` 均退出 0。

### T3 复现调度规则与快照格式

- **目的**　使到期计算可用固定时钟独立验收，并保留旧自动化文件中未知数据。
- **前置**　T1 的调度、快照和错误值。对照 `master:apps/server/src/agent/runtime/schedule.ts` 的 `automationSchema`、`automationCommandSchema`、`nextScheduleAt` 与 `master:apps/server/src/agent/runtime/automations.ts` 的 `readStore`、`listAutomations`。
- **文件**　实现 `crates/agent/src/schedule.rs`。创建 `crates/agent/tests/fixtures/agent-automations.json`。
- **接口**　`next_schedule_at(schedule: &AutomationSchedule, after_ms: i64, anchor_ms: i64) -> Result<Option<i64>, AgentError>` 返回严格晚于给定时间的下次到期毫秒。`AutomationDocument::parse(bytes: &[u8]) -> Result<AutomationDocument, AgentError>` 和 `encode(&self) -> Result<Vec<u8>, AgentError>` 用于调度写回。
- **步骤**
  1. 在 `schedule.rs` 实现 `once`、`interval`、`daily` 和 `weekly`，按规格处理起算点、夏令时和整数边界。使用 T1 已验证并锁定的时区依赖。
  2. 在 `schedule.rs` 解码旧数组，区分缺失文件、空数组和损坏内容。保留 `manual`、可空时间、五种旧运行状态以及未知字段。命令验证与读旧记录分开。
  3. 在 `schedule.rs` 的单元测试比较回放的下次到期时间及序列化结果。命令错误用 `agent.invalid_command`，损坏文件用 `agent.automation_store_invalid`。纯计算无日志。
- **要点**　墙上时间重复时取较早的一次。已经过去的重复时段由 T6 合并。禁止按界面分页批量截断磁盘历史。
- **测试**　覆盖 UTC 边界、最长间隔、跨午夜、周序、跳过与重复时刻、无效时区、未知字段和破损快照。
- **完成条件**　`cargo build -p agent --locked` 和 `cargo test -p agent --locked --lib schedule` 均退出 0。

### T4 运行、工具、队列与事件

- **目的**　使用户运行和后续的内部运行共用可停止、可重订阅的模型循环。
- **前置**　T1 的模型流、工具、提问及运行绑定接口，T2 的会话树与条件提交。对照 `master:apps/server/src/agent/runtime/index.ts`、`requests.ts`、`delivery.ts`、`prompt.ts`、`resources.ts`、`sessions.ts` 的运行、队列与资源函数，以及 `master:patches/piAgentCore.patch`、`master:patches/piCodingAgent.patch`。在 `master:apps/server/src/agent/runtime/` 下按完整路径分别读取。
- **文件**　实现 `crates/agent/src/runtime.rs`。创建 `crates/agent/tests/runtime.rs`。
- **接口**　实现规格中的 `open_session`、`list_sessions`、`send`、`stop`、`subscribe`、`queue`、`edit_queued`、`apply`、`RunHandle::start`、`RunHandle::completion` 和 `EventStream::next`。运行内提供 `exit_plan_mode`、`getGoal`、`updateGoal`、`subAgent`、`report` 五个内置工具；前三个调用 `modes.rs` 的状态机，后两个使用 `RunAdmission` 和子会话。`AgentRuntime::new` 校验工具重名并返回 `Result`。
- **步骤**
  1. 在 `runtime.rs` 用一个准备入口供发送新消息、重发、显式压缩和目标启动登记运行及取消令牌。启动前保留运行槽，不执行请求和会话变更。在同一观察边界决定先启动还是先取消。先启动的运行仍可接受后续取消。在取消或放弃未启动句柄时发布终态并按运行 ID 释放运行槽。终态观察者不保留启动所有权。
  2. 在 `runtime.rs` 组装系统提示词、授权资源、附件、历史和压缩上下文，消费规范化文本流。以请求范围和供应商块 ID 识别文本与思考。只从已成功提交的块回传不透明数据，并核对当前供应商、协议与宿主连接修订。仅在 `FinishReason::ToolCalls` 且所有调用完整时调度。检查计划模式、工具权限与 schema，持久提交变更调用记录后再派发。宿主实际提交前再次核对权限。普通工具错误进入模型上下文，副作用待核对或会话结果写入失败使用 `agent.tool_result_unknown` 停止运行。提问只等待所属请求的有效宿主答复。
  3. 在 `runtime.rs` 实现消息身份与修订检查、退避、取消和压缩。已完成内容与工具结果先持久提交再继续。模型请求只按规定边界重试，已派发的工具由原调用收尾。重开时投影未确认的工具结果。保留未取出的取消队列，继续运行须明确投递。
  4. 在 `runtime.rs` 将快照与订阅序号一起获取，积压时发出一次 `ResyncRequired`。收尾发布唯一 `Done`，运行句柄保留结果供等待者重取。
- **要点**　禁止用订阅者数量驱动运行生命周期。建立快照和发送增量共享观察边界。订阅等待、网络、工具和磁盘 IO 均释放状态锁。运行开始、取消和终态用 `info` 并记录耗时。重试及恢复用 `debug`。工具失败、模型异常、队列冲突、会话冲突及取消使用 [Agent 稳定错误码](../modules/agent.md#事件与错误)。
- **测试**　使用脚本化模型、可推进时钟、暂停写入的存储与假工具。覆盖启动前阻塞与取消、放弃句柄后终态可观察、旧运行取消收尾不清除新运行、长思考、完整与截断调用、模型同时返回调用和截断原因、变更成功后记录保存失败、重开不自动派发、多轮和并行与顺序、提问串行、冲突与取消、重试片段替换、上下文压缩、切换供应商或连接修订丢弃回传、失败或取消的回传数据不再请求、公开投影和日志无其原始数据、错误终态、同文异 ID、取消后取回以及重订阅。
- **完成条件**　`cargo build -p agent --locked` 和 `cargo test -p agent --locked --test runtime` 均退出 0。

### T5 计划、目标与团队

- **目的**　让计划、目标和团队流程复用同一会话身份、取消链和宿主交互。
- **前置**　T2 的分支和持久提交、T4 的运行准备与计划模式工具限制。对照 `master:apps/server/src/agent/runtime/plan.ts` 的 `createPlanTool`、`readAgentPlan`，`master:apps/server/src/agent/runtime/goal.ts` 的 `applyGoalCommand`、`beginGoalRound`、`finishGoalRun`，以及规格列出的 `subAgent.ts`、`delegation.ts`、`agentTeam.ts` 和 `report.ts`。
- **文件**　实现 `crates/agent/src/modes.rs`，测试放在文件内的 `#[cfg(test)]`。
- **接口**　实现 `modes.rs` 的计划与目标状态机：`read_plan`、`save_plan`、`read_goal`、`apply_goal_command`、`begin_goal_round`、`finish_goal_run`、`update_goal`。`AgentRuntime::apply` 的分派和内置计划/目标工具在 `runtime.rs` 调用这些函数。团队目录（`TeamCatalog`）与同伴消息工具仍按规格保留端口，但本任务只验证券商无关的状态机。
- **步骤**
  1. 在 `modes.rs` 按分支保存计划状态，验证提交的 Markdown，通过 `QuestionSink` 等待审阅。仅当前项目、分支与当前工具调用的批准有效；计划状态保持 bool，不引入额外模式修订。状态持久提交后打开写能力。
  2. 在 `modes.rs` 实现目标引用、每轮持久记录、轮次上限、暂停和受阻。以旧版 `revision` 和 `maxRounds` 作为验收对照。
  3. `TeamCatalog` 读取与同伴消息工具按规格保留端口；`subAgent`/`report` 已在 `runtime.rs` 用 `RunAdmission`、父子会话身份和取消链实现。`listAgents`、`sendAgentMessage`、`inputRequired` 与团队知识库读取是当前交付缺口，列在 §8。
- **要点**　计划模式的限制由执行阶段强制。损坏或属于其他项目的会话不能证明授权，项目旧路径不能提供授权。等补充输入时使用 `inputRequired`。仅记录父子运行 ID、状态和耗时，拒绝授权记录稳定码。计划、目标、团队状态交给 UI 本地化。
- **测试**　固定 `QuestionSink` 和团队目录，覆盖无回复、拒绝、批准、旧模式或旧分支的答复、取消、持久化失败、计划写入拦截、达轮次上限、目标版本冲突、伪造或损坏会话拒绝授权、用量去重，以及子运行不得在绑定之前产生请求。
- **完成条件**　`cargo build -p agent --locked` 和 `cargo test -p agent --locked --lib modes` 均退出 0。

### T6 自动化认领与恢复

- **目的**　使定时与手动运行在重启、写入失败和并发下保持单次持久认领。
- **前置**　T1 的 `AutomationStore`、`AutomationLease`、`Clock`、`RunAdmission`，T3 的时间与存储格式，T4 的运行入口。对照 `master:apps/server/src/agent/runtime/automations.ts` 的 `launch`、`execute`、`restoreSchedule`、`startAutomations`、`stopAutomations`。
- **文件**　实现 `crates/agent/src/automation.rs`。创建 `crates/agent/tests/automation.rs`。
- **接口**　实现 `start_automations`、`stop_automations`、`automations`、`update_automation`。由 `AutomationLease::replace` 返回提交后的比较标记，调度器持有该租约至派发停止且活跃运行收尾完成。
- **步骤**
  1. 在 `automation.rs` 取得同一数据根唯一的调度租约，读取并恢复快照。调度器按最早到期与墙钟复查上限等待，可手动唤醒。
  2. 在 `automation.rs` 用单次比较写入认领，把 `running`、新运行 ID、消费手动请求及下次执行时间一起提交。绑定会话繁忙时保留计划，短暂延迟后复查。新会话的文件名先写回认领记录。
  3. 在 `automation.rs` 通过 `RunAdmission` 绑定归属并登记 `RunCompletion` 后才启动模型运行。终态按运行 ID 合并到最新快照，保留其他编辑。恢复时修复遗留运行状态，保留旧记录，不自动重放同一认领。
  4. 在 `automation.rs` 实现暂停、显式重试、取消、删除前确认和有界停止。停止超时时保留租约以等待仍在收尾的运行。
- **要点**　磁盘比较冲突读取最新快照，普通错误使用 `agent.automation_store_io`，损坏用 `agent.automation_store_invalid`，无法取得租约用 `agent.automation_unavailable`，退出超时用 `agent.shutdown_timeout`。认领、取消和结束在同一运行 span 用 `info`，恢复发现的故障用 `warn`，仅记录 ID、稳定码与耗时。
- **测试**　用可推进时钟与有故障注入的存储覆盖双调度器、墙钟变化、会话忙、认领前后退出、绑定期间取消、派发后终态写失败、手动重试、未知字段和退出超时。记录脚本模型请求次数，以认领 ID 断言至多一次派发。
- **完成条件**　`cargo build -p agent --locked` 和 `cargo test -p agent --locked --test automation` 均退出 0。

### T7 合并验收与宿主交接

- **目的**　核对模块通过正常入口支撑桌面任务，并使旧数据、权限和恢复能被外部测试检验。
- **前置**　T1–T6。`app` 的集成验收使用真实会话存储、已注册画布工具与任务快照，模型使用本地假供应商。其他工具模块按各自规格装配。
- **文件**　复核第 4 节变更与 [app 装配契约](../modules/app.md#契约contracts)。发现跨模块契约缺失时由对应模块所有者处理。
- **接口**　`app` 注入 [Agent 所需端口](../modules/agent.md#需要的端口)，消费运行结果和订阅快照，向调用方提供稳定码和待处理交互。
- **步骤**　对照规格审查 diff，验证普通消息、显式重发、压缩、目标、委派及自动化的派发前宿主绑定。检查启动取消、唯一终态、快照重订阅和旧格式往返。运行第 7 节命令与宿主侧无界面验收。记录未具备的平台证据。
- **要点**　跨模块失败由处理错误的宿主记录一次。窗口或流消费者离开后任务仍可重取。记录交付时的本地化状态与错误码映射。
- **测试**　在宿主集成测试中用旧项目副本打开会话，让脚本模型调用已授权的画布操作，观察流事件，取消或撤销已完成的操作，保存后重新打开。并验证宿主尚未绑定、项目切换、待答提问以及重订阅。
- **完成条件**　第 7 节命令全部退出 0，且 `cargo test -p agent --locked` 覆盖本模块。宿主侧画布、会话、任务与自动化的验收由 [app 施工单](app.md#9-供应商与-agent-装配) 负责，不在本模块独立交付门槛内。

## 7. 最终验收

~~~sh
cargo fmt --check
cargo build -p agent --locked
cargo clippy -p agent --locked --all-targets -- --deny warnings
cargo test -p agent --locked
cargo metadata --locked --no-deps --format-version 1
git diff --check
~~~

所有命令退出 0。核对 `agent` 的公开契约、仓库外部依赖和数据写入端口。各测试组分别验证旧数据、取消、进度、失败收尾和状态重取。编写实现后按根目录规则复核 diff，并在验收记录注明实际平台与证据。

## 8. 待定问题与已知缺口

- 当前 `crates/agent/tests/fixtures/` 是按文档格式构造的合成样本，覆盖 v1/v2/v3、compaction 与未知字段；发布前仍需用锁定的 Pi 0.85.1 和 Openflow 补丁录制、脱敏并替换，再复测压缩切点与 CJK 估算。
- 时区选择为 `chrono-tz` 0.10 + `chrono` 0.4；数据根独占、休眠恢复和关停期限需要 macOS、Windows、Linux 实测。
- 团队目录与同伴消息工具（`listAgents`、`sendAgentMessage`）尚未接入；`subAgent` 与 `report` 已通过假宿主验收。`openflowImageAttachment`/`openflowImageOffload` 目前只读取和投影，写入仍待附件适配器。
- 纯文本附件当前只传路径，未像旧版在发送时读取正文；需要 `app` 附带正文或新增附件内容端口。
- 损坏会话解析失败时列表只返回只读摘要，未构建可确认条目的部分历史。
- 失败重试片段的持久化、`tokens/s` 解码时长仍是缺口；当前丢弃未提交增量并记录零解码时长。并行工具批次与 `Sequential` 屏障已有运行时用例。
- 自动化保存时 `protocol` 缺省按 `openai-completions`；`app` 应在保存命令中写入已解析协议，并按供应商配置提供上下文与输出上限。
- 自动化调度器当前串行等待单次运行收尾；`stop_automations` 已实现有界等待与 `agent.shutdown_timeout`，目录无法映射到工作区时只跳过记录；认领冲突、硬退出的真实存储验收仍待补。
- 事件重订阅、推理回传、提示词快照、日志字段和 Pi 补丁逐条用例尚未覆盖；当前测试覆盖线性对话、并行/顺序工具、计划、目标、子 Agent、队列、调度计算、会话迁移和自动化保存。
- 浏览器、远程连接、媒体和插件工具通过端口验收 Agent 调度。真实端口实现随对应模块交付。
