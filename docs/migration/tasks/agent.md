# Agent 施工单

## 1. 概览

实现 [agent 模块规格](../modules/agent.md)：在 `crates/agent` 编写回合循环、工具框架、命令与补丁工具、macOS 沙箱和 multi-agent v2，复制 Codex 的 Seatbelt 策略文件，并接入 Openflow 的会话记录日志、模型适配、团队、自动化与宿主端口。复制规则见 [crates/AGENTS.md](../../../crates/AGENTS.md#copied-upstream-code)，来源映射见[规格的 Codex 来源](../modules/agent.md#codex-来源)。通过 `app` 的无界面集成验收真实会话存储、画布撤销、审批与调度租约。

## 2. 实施者规则

- 在独立 worktree 工作，只改任务列出的文件，按 [Rust 约定](../../../crates/AGENTS.md) 和 [迁移依赖规则](../AGENTS.md) 执行。
- Openflow 编写的文件不写注释，测试之外禁止 `unwrap`、`panic!`，禁止 `unsafe`。只使用迁移计划已批准的依赖，新增依赖只在 AGX-1 登记。
- 复制的文件按 [Copied upstream code](../../../crates/AGENTS.md#copied-upstream-code) 处理：保留上游注释、许可证头和 `unsafe`，文件首行写明来源路径、固定修订与 `verbatim` 或 `adapted`。
- 复制方法：用 `gh api repos/openai/codex/contents/codex-rs/<路径>?ref=01bc072f45c6283e3af55b9d4ab32f88c9818a91` 或本地克隆在同一修订下取文件，目标路径按规格的路径规则（`codex-rs/<crate 目录>/src/<相对路径>` 到 `crates/agent/src/codex/<crate 目录，连字符改下划线>/<相对路径>`）。改写 `codex_<name>::` 与 `crate::` 路径使其指向 `crate::codex::<name>::`，再运行一次 `cargo fmt`。其余改动才算 `adapted`，每个 `adapted` 文件在 `UPSTREAM.md` 用一行写明改了什么。
- 上游测试随被测文件复制。依赖已排除功能而无法运行的测试删除，并在 `UPSTREAM.md` 写明原因，不得用 `#[ignore]` 保留。
- 不复制规格"不复制"清单里的内容。遇到对它们的引用，在截断点按 `UPSTREAM.md` 截断表的处理方式处理：删除调用、改用 Openflow 的 trait，或替换为常量。
- 对照旧行为时用 `git show master:<路径>`。文本流使用脚本化 `ModelStream`，存储使用内存假端口或临时目录，不联网。
- 结构化日志只记录会话与运行 ID、字节数、计数、耗时和稳定码；命令文本与输出不进入 `info` 及以上。i18n 交接遵循 [UI 多语言映射](../modules/ui.md#多语言)，本模块只返回稳定码与模型可见文本。
- 沙箱与命令相关测试只在 macOS 运行，用 `#[cfg(target_os = "macos")]` 隔离，其他平台这些测试不编译。

## 3. 依赖图与并行顺序

| 波次 | 任务 | 前置 |
|---|---|---|
| 1 | AGX-1 脚手架、闭包结论与策略复制；AGX-2 契约增量 | 无 |
| 2 | AGX-3 会话记录日志；AGX-4 模型适配；AGX-5 沙箱与命令解析；AGX-6 补丁与文件端口；AGX-7 上下文与压缩 | AGX-1、AGX-2 |
| 3 | AGX-8 工具框架与内置工具 | AGX-5、AGX-6、AGX-7 |
| 4 | AGX-9 回合循环与运行时 | AGX-3、AGX-4、AGX-7、AGX-8 |
| 5 | AGX-10 子 Agent 与团队 | AGX-9 |
| 6 | AGX-11 Openflow 工具与模式迁移 | AGX-9、AGX-10 |
| 7 | AGX-12 清理与依赖边；AGX-13 合并验收 | AGX-11 |

共享文件只由一个任务修改：`crates/agent/Cargo.toml`、根 `Cargo.lock`、`src/agent.rs` 与 `src/codex.rs` 由 AGX-1 预先声明，其余任务只往自己的目录和文件里填内容并保持 crate 可构建。`src/codex_tools.rs` 由 AGX-8 拥有，`src/builtin_tools.rs` 的多 Agent 工具由 AGX-10 拥有。合并人按波次集成并运行最终验收。

## 4. 最终文件树

| 文件 | 所属任务与职责 |
|---|---|
| `crates/agent/{Cargo.toml,LICENSE,NOTICE,UPSTREAM.md}`、`Cargo.lock`、`src/agent.rs`、`src/codex.rs` | AGX-1。声明、依赖、许可证、来源登记与闭包结论 |
| `src/codex/sandboxing/` | AGX-1/AGX-5。Seatbelt 策略文件；沙箱调用由 AGX-5 编写 |
| `src/contracts.rs` | AGX-2。增量契约 |
| `src/session.rs`、`src/session_list.rs`、`tests/session_files.rs`、`tests/fixtures/sessions/` | AGX-3。会话记录日志格式、列表与夹具 |
| `src/model_client.rs`、`tests/model_client.rs` | AGX-4。`ResponseItem` 与 `providers` 的互转 |
| `src/codex/sandboxing.rs`、`src/codex/sandboxing/`、`tests/sandbox.rs` | AGX-5。Seatbelt 调用、命令解析与策略 |
| `src/codex/apply_patch.rs`、`src/execution.rs`、`tests/patch.rs` | AGX-6。补丁、文件端口与 `WorkspaceFiles` 适配 |
| `src/context.rs`、`tests/compaction.rs` | AGX-7。上下文与本地压缩（Openflow 编写） |
| `src/codex_tools.rs`、`src/builtin_tools.rs`、`tests/tools.rs` | AGX-8。工具框架与命令、补丁、图片、工具搜索、待办清单 |
| `src/runtime.rs`、`src/turn.rs`、`src/context.rs`、`tests/runtime.rs`、`tests/lifecycle.rs`、`tests/retry.rs` | AGX-9。回合循环与 Openflow 层运行时（Openflow 编写） |
| `src/team.rs`、`src/builtin_tools.rs`、`tests/team.rs` | AGX-10。子 Agent 与团队（Openflow 编写） |
| `src/builtin_tools.rs`、`src/modes.rs`、`src/automation.rs`、`src/automation_tool.rs`、`src/temporary.rs`、`src/attachments.rs`、`src/mentions.rs`、`tests/{automation,temporary}.rs` | AGX-11。Openflow 工具与模式 |
| 被替换的旧文件与旧会话夹具、`tests/fixtures/README.md` 的会话部分 | AGX-12。清理 |

## 5. 数据流

```
AppHandle → 已登记的 RunId → 宿主绑定 → RunHandle::start
                                         ↓
SessionStore → 记录日志 → ResponseItem 历史 → Thread 回合
                                         ↓
                 ModelClient（经 ModelStream 与 providers）→ 流事件 → AgentEvent
                                         ↓
              完整调用批 → 路由 → 审批（QuestionSink::approve）→ 沙箱 / WorkspaceFiles / Tool
                                         ↓
                      SessionStore 提交结果 → 下一次请求或终态
AutomationStore → 持久认领 → RunAdmission → 同一运行入口
```

## 6. 任务

### AGX-1 脚手架、闭包结论与策略复制

- **目的**　固定复制范围、依赖与许可证，让其余任务只往各自目录填内容。缺少它，后续任务会各自重复计算闭包并争用共享文件。
- **前置**　无。读[规格的 Codex 来源](../modules/agent.md#codex-来源)。
- **文件**　修改 `crates/agent/Cargo.toml`、根 `Cargo.lock`、`crates/agent/src/agent.rs`。创建 `crates/agent/{LICENSE,NOTICE,UPSTREAM.md}`、`src/codex.rs`、`src/codex/sandboxing/` 下的三个 Seatbelt 策略文件。
- **接口**　`src/codex.rs` 声明复制子树。`UPSTREAM.md` 含固定修订、复制文件清单（路径、上游路径、状态、改动说明）、闭包结论与删除的测试清单。
- **步骤**
  1. 复制 Codex 仓库根的 `LICENSE` 与 `NOTICE` 到 `crates/agent/`。
  2. 从 `core/src/codex_thread.rs`、`core/src/tools/orchestrator.rs`、`core/src/tools/handlers/unified_exec/exec_command.rs`、`apply-patch/src/lib.rs`、`sandboxing/src/seatbelt.rs`、`core/src/agent/api.rs`、`core/src/compact.rs` 计算闭包。结论：闭包覆盖 `core` 的 482 个文件（467 个非测试文件加 15 个测试文件），244 个直接引用被排除的 crate；回合循环不能在不引入 `thread-store`、`rollout`、`history`、`exec-server`、`extension-api`、MCP、otel、config 等功能的条件下截断。
  3. 按闭包结论缩小复制：只复制 `sandboxing/src/seatbelt_base_policy.sbpl`、`seatbelt_network_policy.sbpl`、`seatbelt_preferences_policy.sbpl`，路径为 `src/codex/sandboxing/`。回合循环、工具框架、命令、补丁、上下文压缩与子 Agent 由 Openflow 编写。闭包结论写入 `UPSTREAM.md`。
  4. 在 `src/codex.rs` 声明复制子树；沙箱调用文件由 AGX-5 创建。
  5. 依赖只增加 `tokio` 的 `process` 与 `io-util` feature；不新增第三方 crate。
- **注意事项与陷阱**　策略文件保持上游注释。`include_str!` 路径随文件移动要核对。复制子树只含 `.sbpl` 数据文件，不需要 lint allow。
- **测试**　`tests/sandbox.rs` 覆盖复制的策略文件在 macOS 上的读写与网络限制。
- **日志**　无日志（只有声明与复制）。**i18n**　无。
- **来源 Codex**　`codex-rs/sandboxing/src/seatbelt_*.sbpl`，状态 `verbatim`。
- **完成条件**　`cargo build -p agent --locked`、`cargo test -p agent --locked --lib -- codex::sandboxing codex::apply_patch`、`cargo fmt --check` 退出 0；`UPSTREAM.md` 的文件清单与 `src/codex/` 下的文件一一对应。

### AGX-2 契约增量

- **目的**　固定命令、补丁、审批与执行环境的公开边界，让 `app` 可对着假实现并行开发。
- **前置**　无。读[规格的契约](../modules/agent.md#契约contracts)。
- **文件**　修改 `crates/agent/src/contracts.rs`。
- **接口**　新增 `ApprovalRequest`、`CommandApproval`、`PatchApproval`、`ApprovalDecision`、`ExecutionHost`、`ExecutionRequest`、`ExecutionEnvironment`、`WorkspaceFiles`、`PatchFileView`；`QuestionSink::approve`（默认返回 `Denied`）；`AgentDependencies::with_execution_host`；`AgentEvent::{Approval, CommandOutput, Patch, Checklist}`、`ChecklistItem { step, status }`、`ChecklistStatus`（`Pending`、`InProgress`、`Completed`）；`AgentError` 的 `SandboxUnavailable`（`agent.sandbox_unavailable`）与 `ApprovalInvalid`（`agent.approval_invalid`），都映射到 `AppError`。
- **步骤**
  1. 在 `contracts.rs` 按规格的代码草图添加类型和 trait，公开数据类型加 `#[non_exhaustive]` 与构造器。`WorkspaceFiles` 的方法集合取 `codex-rs/file-system/src/lib.rs` 中 `ExecutorFileSystem` 的读、写、元数据、建目录、删除、复制、列目录，去掉沙箱上下文参数，返回 `AgentError`。
  2. 给新错误变体添加稳定码与 `AppError` 转换。
  3. `AgentDependencies` 增加私有的 `execution_host` 字段和 builder 方法，默认 `None`。
- **注意事项与陷阱**　`QuestionSink::approve` 的默认实现必须拒绝，不能批准。不要改现有字段与方法签名，`app` 现有适配器无需改动即可编译。
- **测试**　在 `contracts.rs` 覆盖新错误码的稳定码字符串、`approve` 默认拒绝、新类型的 serde 往返。
- **日志**　无日志。**i18n**　新增 `error.agent.sandbox_unavailable` 与 `error.agent.approval_invalid` 的键，英文"Commands cannot run in a sandbox on this system."、"This approval request is no longer valid."，中文"此系统无法在沙箱中运行命令。"、"此审批请求已失效。"，由 `ui` 施工单添加。
- **来源 Codex**　`codex-rs/file-system/src/lib.rs` 的 `ExecutorFileSystem`（只参考方法集合）。
- **完成条件**　`cargo build -p agent --locked`、`cargo test -p agent --locked --lib contracts` 退出 0，`cargo build -p app --locked` 仍退出 0。

### AGX-3 会话记录日志

- **目的**　实现规格的会话文件格式，让会话读写、列表、分支和历史改写都基于它。
- **前置**　AGX-1、AGX-2。读[会话文件](../modules/agent.md#会话文件)。
- **文件**　修改 `crates/agent/src/session.rs`、`src/session_list.rs`、`tests/session_files.rs`。创建 `tests/fixtures/sessions/`（含 `README.md`）。
- **接口**　`SessionDocument::parse(bytes: &[u8]) -> Result<SessionDocument, AgentError>`，`encode(&self) -> Result<Vec<u8>, AgentError>`，`project(&self) -> Projection`（有效记录、上下文 `ResponseItem` 序列、界面消息）。追加记录、`rewind`、`delete`、`branch(entry_id)` 返回新文档字节。
- **步骤**
  1. 在 `session.rs` 解析 header 与四类记录，未知记录与字段保留原文。header 缺少 `format`、`version` 超前或首行不是 header 时返回 `agent.session_invalid` 并标记只读。
  2. 实现投影：按顺序重放，处理 `openflowRewind`、`openflowDeleted`、`openflowRetriedMessage`、`compaction` 的 `replacement`。
  3. 实现创建、追加、改名、分支（独占创建新文件，header 带 `parentSession`）和重发（追加 `openflowRewind`）。写回只改变追加和被编辑的行，其余行逐字节保持。
  4. 在 `session_list.rs` 保留（文件，修订）摘要缓存，无法识别格式的文件给出 `readonly` 摘要。
- **注意事项与陷阱**　记录 ID 在文件内唯一，生成后不重用。禁止据 header 的 `cwd` 或 `parentSession` 开放其他目录。冲突报 `agent.session_write_conflict`，读不存在报 `agent.session_not_found`，普通 IO 失败报 `agent.session_store_io`。
- **测试**　`session_files.rs`：往返与逐字节保持、未知记录、rewind 与 delete 投影、压缩投影、分支新文件、`master` 格式的文件为只读且字节不变、空会话先写 header、复制项目不开放旧 `cwd`、修订冲突。夹具在 `tests/fixtures/sessions/` 手写，`README.md` 说明每个样本的用途。
- **日志**　会话打开完成 `info`（文件数与字节数），读取耗时 `debug`，失败由调用者记录。**i18n**　复用现有会话错误码键。
- **来源 Codex**　不复制；item 是 Openflow 定义的消息对象子集，字段语义参考 `codex-rs/protocol/src/models.rs` 的 `ResponseItem`。
- **来源 master**　`master:apps/server/src/agent/runtime/sessions.ts`（读 `getAgentTaskId`、历史操作、会话命名），只保留行为，不保留 Pi 的树形 JSONL。
- **完成条件**　`cargo test -p agent --locked --test session_files` 退出 0。

### AGX-4 模型适配

- **目的**　让回合循环经 `ModelStream` 与 `providers` 请求模型，三种协议都可用。
- **前置**　AGX-1、AGX-2。读 [providers 文本契约](../modules/providers.md#对外提供)。
- **文件**　实现 `crates/agent/src/model_client.rs`，创建 `crates/agent/tests/model_client.rs`。
- **接口**　`model_client::reasoning_replay(part, selection) -> Option<providers::ReasoningReplay>` 按供应商、协议与连接修订过滤思考回传；`context::build_request` 把历史、工具定义、附件与系统指令转成 `providers::TextRequest`；`turn::consume_turn` 把 `providers::TextEvent` 转成回合状态与 `AgentEvent`。
- **步骤**
  1. 在 `context.rs` 实现请求映射：消息、思考回传、工具调用与输出、图片与视频块、工具 schema。
  2. 在 `turn.rs` 实现事件映射：文本与思考增量带块 ID，工具调用按调用 ID 缓存，仅在 `Finished { reason: FinishReason::ToolCalls }` 且全部完整时一并输出；过滤、长度截断、未知原因与取消不输出调用。
  3. 在 `model_client.rs` 集中思考回传范围检查；把 `providers::ProviderError` 的 `retryable()` 映射为回合重试。
- **注意事项与陷阱**　不得向循环暴露 `providers` 之外的 HTTP 细节。思考回传数据按规格核对供应商、协议与连接修订，不匹配时省略。
- **测试**　`model_client.rs`：脚本化 `ModelStream` 覆盖三种协议的文本、思考、分片的工具参数、截断批不派发、取消、可重试分类、回传范围。
- **日志**　请求开始与结束 `debug`，仅记录协议、块数与耗时。**i18n**　无。
- **来源 Codex**　不复制；适配 `core/src/client*.rs` 的调用形态，只作参考。
- **完成条件**　`cargo test -p agent --locked --test model_client` 退出 0。

### AGX-5 沙箱与命令解析

- **目的**　取得 macOS Seatbelt 沙箱与命令安全判定，支持 Apple 芯片与 Intel。
- **前置**　AGX-1、AGX-2。读[命令执行与沙箱](../modules/agent.md#命令执行与沙箱)。
- **文件**　创建 `crates/agent/src/codex/sandboxing.rs`，填充 `src/codex/sandboxing/`（已由 AGX-1 复制策略文件），创建 `tests/sandbox.rs`。
- **接口**　`SandboxPolicy`（`ReadOnly`、`WorkspaceWrite`）；`build_profile(policy, environment) -> String`；`run(CommandRequest, environment, cancel) -> Result<CommandResult, SandboxError>`；固定路径 `/usr/bin/sandbox-exec`。`tests/sandbox.rs` 直接调用 `sandbox-exec` 验证策略文件。
- **步骤**
  1. 用 `include_str!` 加载三个策略文件，拼接只读、工作区写、保护路径与网络拒绝规则；路径先规范化，避免 `/var` 与 `/private/var` 不一致。
  2. 用 `tokio::process` 启动 `/usr/bin/sandbox-exec -p <profile> -- <argv>`，设置工作目录、过滤敏感环境变量、进程组。
  3. 取消或超时时向整个进程组发送 `SIGKILL` 并等待收尾；输出按字符上限截断。
  4. 在 `tests/sandbox.rs` 用临时目录验证根内写入、根外写入、保护路径、只读与网络。
- **注意事项与陷阱**　不要在 Openflow 文件中写 `unsafe`；终止进程组用 `/bin/kill`。受保护路径列表来自 `ExecutionEnvironment`，不要硬编码画布文件。非 macOS 返回 `SandboxUnavailable`。
- **测试**　`sandbox.rs`（仅 macOS）：根内写入成功；根外写入被拒；`protected_paths` 下写入被拒；`ReadOnly` 下任何写入被拒；网络连接被拒。`codex::sandboxing` 的单测覆盖 profile、取消与敏感环境过滤。
- **日志**　沙箱选择与拒绝 `debug`，只记录沙箱类型、退出类别、耗时。**i18n**　无。
- **来源 Codex**　`codex-rs/sandboxing/src/seatbelt*.sbpl`（已复制，AGX-1）；`sandboxing/src/seatbelt.rs` 与 `shell-command/` 只作行为参考，沙箱调用和已知安全判定由本任务编写。
- **完成条件**　`cargo test -p agent --locked --lib -- codex::sandboxing` 与 `cargo test -p agent --locked --test sandbox` 在 macOS 退出 0。

### AGX-6 补丁与文件端口

- **目的**　让 `apply_patch` 只经 `WorkspaceFiles` 写文件，使补丁写入仍然经过 `workspace`。
- **前置**　AGX-1、AGX-2。
- **文件**　创建 `crates/agent/src/codex/apply_patch.rs`，实现 `crates/agent/src/execution.rs`，创建 `tests/patch.rs`。
- **接口**　`apply_patch::parse(&str) -> Result<Patch, AgentError>`；`Patch::apply(&SandboxedFiles)`；`Patch::views() -> Vec<PatchFileView>`。`execution.rs` 的 `SandboxedFiles` 包装 `Arc<dyn WorkspaceFiles>` 与 `ExecutionEnvironment`，逐组件校验根、拒绝保护路径。
- **步骤**
  1. 实现 `*** Begin Patch`、`*** Add File:`、`*** Update File:`、`*** Delete File:`、`*** Move to:`、`@@` 与 `+`/`-`/空格行的解析。
  2. 在 `execution.rs` 实现包装：每个路径逐组件校验，拒绝根外与保护路径，写入委托给 `WorkspaceFiles`。
  3. 在 `apply_patch.rs` 的测试模块与 `tests/patch.rs` 用内存 `WorkspaceFiles` 假实现覆盖补丁。
- **注意事项与陷阱**　多文件补丁按顺序应用；失败时已应用的部分保留并通过 `Patch` 事件报告。删除只允许文件，不递归删目录。符号链接由 `WorkspaceFiles` 适配器拒绝。
- **测试**　`patch.rs`：新增、修改、删除、移动；根外路径、保护路径被拒；修订冲突原文件不变。
- **日志**　补丁应用 `info`（文件数、增删行数、耗时，不记路径与内容）。**i18n**　无。
- **来源 Codex**　`apply-patch/src/parser.rs` 与 `apply-patch/src/lib.rs` 的补丁语法只作行为参考；解析与应用由本任务编写，写入经 `WorkspaceFiles`。
- **完成条件**　`cargo test -p agent --locked --lib -- codex::apply_patch` 与 `cargo test -p agent --locked --test patch` 退出 0。

### AGX-7 上下文与压缩

- **目的**　取得历史管理与本地压缩，并把压缩结果写成 `compaction` 记录。
- **前置**　AGX-1、AGX-2。读[一轮对话](../modules/agent.md#一轮对话)。
- **文件**　修改 `crates/agent/src/context.rs` 与 `crates/agent/src/runtime.rs` 的压缩路径，创建 `tests/compaction.rs`。
- **接口**　`build_request` 投影历史、提及与附件；`maybe_compact` 与 `compact_run` 生成摘要并追加 `compaction` 记录；令牌估算与上下文窗口来自 `ModelSelection`。
- **步骤**
  1. 上下文投影按最近一条 `compaction` 的 `replacement` 取代之前条目，保留界面历史。
  2. 摘要请求经 `ModelStream`；摘要为空、失败或取消时保留原上下文。
  3. 用中文长会话夹具测量令牌估算偏差，偏低时增加字符估算并在 `UPSTREAM.md` 记录。
- **注意事项与陷阱**　空历史返回 `agent.nothing_to_compact`。压缩不删除历史，只追加记录。
- **测试**　`compaction.rs`：触发点、替换历史形状、摘要失败与取消、`compaction` 记录的投影、中文长会话偏差。
- **日志**　压缩开始与结束 `info`（令牌前后、耗时）。**i18n**　复用 `agent.compaction_failed`、`agent.nothing_to_compact`。
- **来源 Codex**　不复制；上下文投影与压缩由 Openflow 编写，令牌估算参考 `compact_token_budget.rs`。
- **完成条件**　`cargo test -p agent --locked --lib -- compaction` 与 `cargo test -p agent --locked --test compaction` 退出 0。

### AGX-8 工具框架与内置工具

- **目的**　取得注册表、路由、并行调度、审批与命令、补丁、图片、工具搜索和待办清单工具。
- **前置**　AGX-5、AGX-6、AGX-7。读[审批](../modules/agent.md#审批)与[运行装配](../modules/agent.md#运行装配与工具作用域)。
- **文件**　创建 `crates/agent/src/codex_tools.rs`，修改 `crates/agent/src/builtin_tools.rs` 与 `crates/agent/src/runtime.rs` 的工具注册，创建 `tests/tools.rs`。
- **接口**　`exec_command`、`write_stdin`、`apply_patch`、`view_image`、`tool_search`、`update_plan` 实现 `Tool`。`ToolDefinition::execution_mode` 决定并行与顺序。审批经 `QuestionSink::approve`，决定只允许 `Approved`、`Denied`、`Abort`，不实现"本会话同意"和前缀同意。
- **步骤**
  1. 在 `codex_tools.rs` 实现命令、补丁、图片、工具搜索与待办清单工具；命令只在 macOS 且有 `ExecutionHost` 时注册。
  2. 把审批请求桥接到 `ApprovalRequest`；沙箱拒绝后的逃逸重试要求 `unsandboxed: true` 的新审批。
  3. 按作用域表注册内置工具：`Scheduled` 命令固定只读沙箱且不审批，补丁只允许工作区根内。
  4. 在命令执行后发出 `CommandOutput`，补丁前后发出 `Patch`。
  5. `update_plan` 成功后发出 `Checklist`；计划模式下返回工具错误。
- **注意事项与陷阱**　取消必须终止整个进程组。重名检查对内置工具与宿主工具同样生效，报 `agent.tool_duplicate`。
- **测试**　`tools.rs`：审批批准、拒绝、中止、取消；迟到答复返回 `agent.approval_invalid`；`Scheduled` 从不请求审批；已知安全命令免审批；输出截断；并行与顺序；计划模式降为只读；宿主工具重名；`update_plan` 的事件、重订阅后从历史重建最近清单、计划模式拒绝。
- **日志**　工具开始与结束 `debug`（调用 ID、工具名、耗时、退出类别），审批请求与决定 `info`（只记 ID 与决定类别）。**i18n**　复用 AGX-2 的键。
- **来源 Codex**　不复制；工具注册、路由、并行调度、命令、补丁、图片、工具搜索与待办清单由 Openflow 编写，行为参考 `core/src/tools/` 与 `core/src/unified_exec/`。
- **完成条件**　`cargo test -p agent --locked --lib -- codex_tools` 与 `cargo test -p agent --locked --test tools` 退出 0。

### AGX-9 回合循环与运行时

- **目的**　在 Openflow 的 `turn.rs` 回合循环之上重写 `AgentRuntime`，驱动会话、队列、取消与订阅。
- **前置**　AGX-3、AGX-4、AGX-7、AGX-8。读[一轮对话](../modules/agent.md#一轮对话)、[队列与取消](../modules/agent.md#队列与取消)。
- **文件**　改写 `src/runtime.rs`、`src/turn.rs`、`src/context.rs`；修改 `tests/runtime.rs`、`tests/lifecycle.rs`、`tests/retry.rs`。
- **接口**　`AgentRuntime` 的公开方法与事件不变。`runtime.rs` 把 Thread 的事件投影为 `AgentEvent`，把 Openflow 队列的 `steering` 与 `followUp` 交给回合输入注入点，把记录交给 AGX-3 的会话记录适配。
- **步骤**
  1. 回合循环保持 `turn.rs` 的文本、思考、工具调用、重试与结束原因处理；按规格补上 `Prepared`、唯一终态与 `ResultUnknown`。
  2. 在 `runtime.rs` 实现运行准备、队列、取消、快照订阅（`ResyncRequired`）与运行释放。
  3. 迁移原有对话循环测试到新实现，保持断言。
- **注意事项与陷阱**　订阅等待、网络、工具和磁盘 IO 都释放状态锁。不用订阅者数量驱动运行生命周期。已有调用记录但缺少结果时，重开只投影待核对状态。
- **测试**　`runtime.rs`、`lifecycle.rs`、`retry.rs`：启动前阻塞与取消、放弃句柄后终态可观察、长思考、完整与截断调用、变更成功后记录保存失败、重开不自动派发、并行与顺序、提问串行、重试片段替换与隐藏、`steering`/`followUp` 注入点、取消后取回、重订阅。
- **日志**　运行开始、取消与终态 `info` 并记录耗时，重试与恢复 `debug`；每次运行打开携带 `run_id`、`session_id` 的 span。**i18n**　沿用 Agent 稳定错误码。
- **来源 Codex**　不复制；回合循环、重试、会话提交与订阅由 Openflow 编写，行为参考 `core/src/codex_thread.rs` 与 `core/src/tasks/`。
- **来源 master**　`master:apps/server/src/agent/runtime/sessions.ts`（队列、取消、运行登记）、`types.ts`（`AgentEvent`）。保留事件名、字段与队列语义，丢弃 HTTP 外壳与多租户。
- **完成条件**　`cargo test -p agent --locked --test runtime --test lifecycle --test retry` 与 `cargo test -p agent --locked --lib -- session turn` 退出 0。

### AGX-10 子 Agent 与团队

- **目的**　实现 multi-agent v2 工具集，并让团队成员以 Agent 角色运行。
- **前置**　AGX-3、AGX-8、AGX-9。读[团队与子 Agent](../modules/agent.md#团队与子-agent)。
- **文件**　修改 `crates/agent/src/builtin_tools.rs` 与 `crates/agent/src/runtime.rs` 的工具注册，修改 `src/team.rs`、`tests/team.rs`。
- **接口**　`spawn_agent` 带 `task`、`team`、`taskId`、`contextId`；`send_message`、`followup_task`、`wait_agent`、`interrupt_agent`、`stop_agent`、`list_agents`；子运行经 `RunAdmission` 登记；远程团队经 `RemoteTeamPort`；`report` 在 `Child` 作用域可用。
- **步骤**
  1. 在 `builtin_tools.rs` 实现七个工具，沿用现有子会话、邮箱、生成数量与深度限制。
  2. 在 `team.rs` 把 `TeamDefinition` 成员映射为角色，实现 `delegate`、`teamResources`、`requestInput`。
  3. 子会话与邮箱消息写成 AGX-3 定义的记录，`inputRequired` 暂停同批后续操作。
- **注意事项与陷阱**　子会话身份由已授权工作区、父会话记录和子会话元数据共同证明，缺失或不一致时拒绝。子运行继承并只可收窄父运行权限，取消沿父子关系传播。旧 `subAgent`、`listAgents`、`sendAgentMessage` 记录只读展示，不注册。
- **测试**　`team.rs`：并发生成与等待、委派授权、汇报、邮箱消息往返、远程团队 `inputRequired` 续接、会话损坏时拒绝授权、用量按运行 ID 归并一次、旧 `subAgent` 记录只读展示。
- **日志**　父子运行 ID、状态与耗时 `info`，拒绝授权记稳定码。**i18n**　沿用团队与子 Agent 的稳定码。
- **来源 Codex**　不复制；子 Agent 工具、邮箱、等待与中断由 Openflow 编写，行为参考 `core/src/agent/` 与 `multi_agents_v2`。
- **来源 master**　`master:apps/server/src/agent/runtime/subAgent.ts`、`delegation.ts`。保留团队成员、委派授权与远程团队续接语义，丢弃 `subAgent tasks[]` 工具形态。
- **完成条件**　`cargo test -p agent --locked --test team` 与 `cargo test -p agent --locked --lib -- team` 退出 0。

### AGX-11 Openflow 工具与模式迁移

- **目的**　把计划、目标、记忆、自动化管理、临时会话、附件与提及迁到新循环，行为不变。
- **前置**　AGX-9、AGX-10。读[计划、目标与团队](../modules/agent.md#计划目标与团队)、[自动化调度](../modules/agent.md#自动化调度认领与恢复)、[临时会话](../modules/agent.md#临时会话)。
- **文件**　修改 `crates/agent/src/{builtin_tools,modes,automation,automation_tool,temporary,attachments,mentions}.rs`、`tests/{automation,temporary}.rs`。
- **接口**　`exit_plan_mode`、目标工具、`memory`、`report`、`manageAutomation` 实现为复制框架里的动态工具；计划模式降低命令沙箱并拒绝 `apply_patch`。
- **步骤**
  1. 在 `builtin_tools.rs` 与 `modes.rs` 把原有工具改为新的工具接口。
  2. 在 `automation.rs`、`temporary.rs` 改为通过新运行入口启动，租约与认领逻辑不变。
  3. 保持原有测试断言，只改装配。
- **注意事项与陷阱**　`Scheduled` 工具集合按规格表。计划模式的限制在调度入口统一执行，子运行继承。
- **测试**　`automation.rs`、`temporary.rs` 与 `modes.rs`、`builtin_tools.rs` 文件内测试保持通过，并增加计划模式下命令只读与补丁被拒的用例。
- **日志**　沿用原有事件。**i18n**　沿用原有稳定码。
- **来源 Codex**　无。
- **来源 master**　`master:apps/server/src/agent/runtime/plan.ts`、`goal.ts`、`automations.ts`。行为不变，只换工具接口与启动入口。
- **完成条件**　`cargo test -p agent --locked --test automation --test temporary` 与 `cargo test -p agent --locked --lib -- modes builtin_tools` 退出 0。

### AGX-12 清理与依赖边

- **目的**　删除被替换的旧实现与旧会话夹具，确认依赖边与复制清单一致。
- **前置**　AGX-11。
- **文件**　删除 `crates/agent/tests/fixtures/session-v1.jsonl`、`session-v2.jsonl`、`session-v3.jsonl`，修改 `tests/fixtures/README.md` 去掉会话部分，删除不再被引用的旧源文件，修改 `UPSTREAM.md`。
- **步骤**　删除后运行 `cargo build -p agent --locked` 找出残留引用；核对 `UPSTREAM.md` 与 `src/codex/` 逐一对应；核对 `cargo metadata` 的依赖边。
- **注意事项与陷阱**　不删除 `agent-automations.json` 与其说明。
- **测试**　全量 `cargo test -p agent --locked`。
- **日志**　无。**i18n**　无。
- **来源 Codex**　无。
- **完成条件**　`cargo clippy -p agent --locked --all-targets -- --deny warnings`、`cargo metadata --locked --no-deps --format-version 1` 退出 0，`agent` 的内部依赖只有 `logging`、`providers`、`types`。

### AGX-13 合并验收与宿主交接

- **目的**　确认双架构、审批、沙箱和宿主端口通过正常入口工作。
- **前置**　AGX-12。
- **文件**　不新增源文件。发现跨模块缺口时由对应模块所有者处理。
- **步骤**
  1. 在 Apple 芯片上运行 `cargo test -p agent --locked`，再运行 `rustup target add x86_64-apple-darwin` 与 `cargo test -p agent --locked --target x86_64-apple-darwin`（需要 Rosetta）。
  2. 对照规格验收清单逐项检查，记录未具备的平台证据。
  3. `app` 的集成验收使用真实会话存储、已注册画布工具、`ExecutionHost` 与任务快照，模型使用本地假供应商，由 [app 施工单](app.md#8-供应商与-agent-装配) 负责。
- **测试**　对应规格验收各项。
- **日志**　无。**i18n**　记录交付时的错误码映射。
- **来源 Codex**　无。
- **完成条件**　第 7 节命令退出 0，两个目标下 `cargo test -p agent --locked` 退出 0。

## 7. 最终验收

```sh
cargo fmt --check
cargo build -p agent --locked
cargo clippy -p agent --locked --all-targets -- --deny warnings
cargo test -p agent --locked
cargo test -p agent --locked --target x86_64-apple-darwin
cargo metadata --locked --no-deps --format-version 1
git diff --check
```

所有命令退出 0。核对 `agent` 的公开契约、`UPSTREAM.md` 与 `src/codex/` 逐一对应、固定修订与规格一致、仓库外部依赖和数据写入端口。完成条件对应：契约与代码一致由 AGX-2、AGX-3 的测试证明；取消、失败、进度路径由 AGX-8、AGX-9、AGX-10 的测试证明；平台证据由 AGX-13 记录。

## 8. 待定问题

见[规格的待定问题](../modules/agent.md#待定问题)。
