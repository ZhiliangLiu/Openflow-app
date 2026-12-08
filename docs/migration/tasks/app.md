# app 施工单

## 1. 概览

`app` 持有项目租约和已打开画布的会话。本施工单实现无界面的打开、编辑、撤销、保存、重载和关闭，复用工作区写入和画布数据接口。公开签名、错误及行为以 [app 模块规格](../modules/app.md) 为准。

## 2. 实现约定

- 在独立 worktree 执行。只修改对应任务列出的文件，保持模块规格与 `src/contracts.rs` 一致。
- 复用仓库已有的 Tokio 和测试依赖。实现文件不可写注释，避免 `unwrap`、`panic!` 和 `unsafe`。通过 `workspace` 写用户文件。
- 使用 [Rust 约定](../../../crates/AGENTS.md) 和 [迁移依赖规则](../AGENTS.md)。对最终 diff 应用 code-review-skill，修复发现的问题后运行第 7 节命令。

## 3. 依赖图与并行顺序

| 波次 | 任务 | 前置与所有权 |
|---|---|---|
| 1 | T1 契约、T2 工作区校验 | T1 写 `app` 规格与施工单。T2 由 `workspace` 所有者负责，先在其规格定下接口。 |
| 2 | T3 保存链路、T4 集成测试 | T1 完成后可在独立文件并行。T3 引用 T2 的签名，T4 对照 T1 的公开契约编写。 |
| 3 | T5 合并验收 | T2–T4 完成后由 `app` 所有者同步根锁文件、复核接口和运行验收。 |

## 4. 文件

| 文件 | 职责 |
|---|---|
| `docs/migration/modules/app.md`、`docs/migration/tasks/app.md`、`docs/migration/tasks/README.md` | 公开契约、施工与索引 |
| `crates/app/Cargo.toml`、`Cargo.lock` | 接入依赖与锁定解析结果 |
| `crates/app/src/contracts.rs` | 应用公开数据、事件和相关业务重导出 |
| `crates/app/src/app.rs`、`crates/app/src/project.rs`、`crates/app/src/save.rs` | 生命周期、项目会话与画布保存 |
| `crates/app/tests/save_chain.rs` | 旧数据往返与保存行为的无界面集成测试 |
| `crates/workspace/src/files.rs`、`crates/workspace/src/settings.rs` | 校验目录项身份的写入与清除当前项目登记 |
| `crates/workspace/tests/`、`docs/migration/modules/workspace.md` | 工作区校验与对外契约 |

## 5. 数据流

```text
调用方 → AppHandle → CanvasSession → 带编辑修订号的快照
                                          ↓
                   WorkspaceEntryKey + FileRevision + 字节
                                          ↓
                 Workspace 校验并发布 → 应用记录结果 → AppEvent
```

## 6. 任务

### T1 确认契约

- **目的**　将本施工单交付的入口与其余业务接口明确下来。
- **前置**　读取 `master:apps/web/src/pages/workspace/panels/canvas/index.vue` 中的 `scheduleCanvasSave`、`saveCanvas`、`flushCanvasSave`，`master:apps/web/src/pages/workspace/index.vue` 的 `flushSave` 和离开守卫，`master:apps/web/src/stores/workspace.ts` 的 `useWorkspaceStore`，以及 `master:apps/server/src/routes/workspaces/files/write.ts` 的 `expectedRevision` 比较。
- **文件**　修改 `docs/migration/modules/app.md`；新增本施工单并更新 `docs/migration/tasks/README.md`。
- **接口**　见 [公开契约](../modules/app.md#对外提供)。确认 `CanvasId` 是进程内会话标识，`WorkspacePath` 是持久化数据所用的相对路径。
- **步骤**　记录 500 ms 尾沿保存、项目切换先保存、旧设置原地兼容和内容修订比较。将关闭失败定义为保留项目及编辑后返回原错误。
- **注意事项**　保存成功只确认该次提交的修订。日志结构和 i18n 码在规格中定义，测试直接比对状态和稳定码。
- **测试与完成条件**　逐项核对规格与上一版本源码，再运行 `git diff --check`。

### T2 将保存绑定到目录项

- **目的**　即使另一个目录中有同名且字节完全相同的文件，旧画布也不能误写到替换后的目录项。
- **前置**　`Workspace::read`、`WorkspaceEntryKey`、`WriteMode` 与 `ProjectRegistry` 的现有契约。
- **文件**　修改 `crates/workspace/src/files.rs`、`crates/workspace/src/settings.rs` 和工作区现有集成测试、模块规格。由工作区所有者负责。
- **接口**　`FileContent::path(&self) -> &WorkspacePath`、`Workspace::write_checked(&self, path: &WorkspacePath, bytes: &[u8], mode: WriteMode, expected_entry: &WorkspaceEntryKey) -> Result<FileRevision, WorkspaceError>`、`ProjectRegistry::clear_current(&self, root: &Path) -> Result<(), WorkspaceError>`。
- **步骤**　在读取快照返回规范路径。附带目录项键的写入在工作区内部校验身份及原有内容修订，目录项失配返回冲突。清除当前项目使用现有设置写入锁，只清除与传入根路径匹配的当前记录，保留最近项目、场景和未知字段。
- **注意事项**　保留既有 `write` 行为。由现有结构化写入日志记录发布结果，调用方呈现 `workspace.revision_conflict` 或映射后的 `app.conflict`。
- **测试与完成条件**　通过 `cargo test -p workspace --locked`，覆盖同内容父目录替换、目录项别名和登记字段保留。

### T3 实现应用状态与保存

- **目的**　提供项目会话、可重试关闭和可订阅的保存状态。
- **前置**　T1 的公开签名和 T2 的目录项校验入口。
- **文件**　修改 `crates/app/src/app.rs`、`crates/app/src/contracts.rs`、`crates/app/Cargo.toml`，新增私有模块 `crates/app/src/project.rs` 与 `crates/app/src/save.rs`。
- **接口**　使用 [公开契约](../modules/app.md#对外提供) 中的 `App`、`AppHandle`、`CanvasView`、`SaveResolution` 和事件。重载用新会话 ID 发布 `CanvasReloaded { previous, canvas }`。
- **步骤**　用目录同一性合并项目别名。获取候选项目的租约，暂停接收旧项目的写命令并等保存完成，登记成功后才切换。按 `WorkspaceEntryKey` 索引已打开画布并复用 `CanvasSession`。同一画布串行派发写入，写入期间重复编辑只更新最新待保存状态。监听复查在该文件的写入完成后比较状态，项目已切换时丢弃旧通知。快照读取、事件序号与订阅注册在同一观察边界内。
- **注意事项**　调用者停止等待后仍等待已派发写入。确认重建缺失目标使用 `CreateNew`。重载成功前核对本地编辑修订号。覆盖仅对先前观察的磁盘修订进行条件写入。记录打开与关闭的 `info` 和冲突的 `warn`，使用错误码与结构化状态，避免文件内容及完整路径。i18n 由调用方使用模块规格的稳定码。
- **测试与完成条件**　`cargo build -p app --locked` 和 T4 的集成测试通过。

### T4 覆盖旧数据、竞争与关闭失败

- **目的**　验证从正常入口调用时，旧格式和用户编辑能跨保存和关闭完整保留。
- **前置**　T1 的 `AppHandle` 接口。读取 `crates/canvas/tests/fixtures/legacy-canvas.json` 与 `crates/workspace/tests/fixtures/legacy-settings.json` 的脱敏样本。
- **文件**　新增 `crates/app/tests/save_chain.rs` 并复用现有样本。在 `app` 私有测试使用可暂停的 Tokio 时钟与受控写入顺序。
- **步骤**　覆盖打开旧项目、命令修改、撤销、保存及重开。用受控时钟检查 500 ms 尾沿和写入期间的更新。覆盖外部替换、删除、另存、确认后再修改、旧画布 ID、订阅落后、监听降级和保存失败重试。
- **注意事项**　使用临时目录，断言磁盘内容、未保存状态和稳定错误码。日志生命周期的真实初始化用隔离进程。测试本身不添加业务日志及文案。
- **测试与完成条件**　`cargo test -p app --locked` 通过。

### T5 复核

- **目的**　验证跨模块契约、依赖及文件系统行为。
- **前置**　T2–T4 完成。
- **文件**　根 `Cargo.lock` 仅更新本次依赖边，检查整个 worktree 的 diff。
- **步骤**　比较模块规格与公共实现。按 code-review-skill 复核，重点检查关闭与在途写入、目录项校验、订阅边界、数据兼容及错误处理。
- **测试与完成条件**　第 7 节命令全部通过并记录实际验证平台与跳过项。

## 7. 最终验收

```sh
cargo fmt --check
cargo build -p app --locked
cargo clippy -p app -p workspace --locked --all-targets -- --deny warnings
cargo test -p app --locked
cargo test -p workspace --locked
cargo metadata --locked --no-deps --format-version 1
git diff --check
```

所有命令退出码为 0。`app` 在本施工单的本地依赖为 `logging`、`types`、`workspace` 和 `canvas`。无 GPUI 依赖。

## 8. 供应商与 Agent 装配

此批次由 `app` 所有者在 [providers](providers.md) 和 [agent](agent.md) 独立验收通过后执行。沿用第 2 节约定。只使用已通过两份施工单验收的依赖。公共接口以 [app 规格](../modules/app.md#对外提供)为准。

**文件归属。** `crates/app/src/{app,contracts,adapters}.rs`、`crates/app/Cargo.toml` 与根 `Cargo.lock` 只由 [remediation 施工单](remediation.md) 的 `APP-1` 脚手架任务编辑：它预先声明本节与 [connectors 施工单](connectors.md#t7-应用装配与无界面验收)用到的全部模块和公开类型，并把每个端口适配器创建为 `crates/app/src/adapters/<port>.rs` 的可编译桩。I1–I3 与 connectors T7 只填充各自列出的适配器文件和测试，不得修改共享文件。

**前置清单。** I2 开工前须具备：`agent` 的按运行 `ToolProvider`、`ModelResolver`、`ExecutionHost`、`QuestionSink::approve`、远程团队端口与 `close_session`（以 [agent 施工单](agent.md)验收通过的契约为准）；`providers::TextClient`；`workspace` 的设置修订与 `set_if`；`app` 的运行时桥接与 `CanvasSlot`（`APP-2`）；本节 I1 的任务中心。

### I1 接入应用任务与审批

- **目的**　为 Agent 运行与媒体生成提供同一任务生命周期，并确保用户回复只影响所属操作。
- **前置**　两个模块的终态、取消和事件契约，以及 T3 的快照与订阅边界。核对 [app 规格](../modules/app.md#连接器授权与审批)中 `AgentCommand`、`AgentPatch` 变体。
- **文件**　创建（填充脚手架桩）`crates/app/src/tasks.rs` 和 `crates/app/tests/task_integration.rs`。不修改共享文件。
- **接口**　实现 `AppHandle::{task,cancel,answer_question,answer_approval}` 和 `AppSnapshot::{tasks,pending_questions,pending_approvals}`。
- **步骤**　任务先登记再消费业务事件。登记提问与审批后才通知订阅者。核对项目、运行与请求 ID，结束时原子移除未决项。`answer_approval` 对 Agent 审批只接受批准、拒绝、中止，请求已失效时返回 `agent.approval_invalid`。终态提交后可经新订阅读取。日志记录任务 ID 和终态类别。本地化从 `AppError` 稳定码和任务状态取得。
- **测试与完成条件**　`cargo test -p app --locked --test task_integration` 通过。覆盖取消与成功竞争、掉队重订阅、重复回复和项目切换时的旧回复。同一 `TaskId` 恢复后，旧句柄保留原执行终态，旧取消和迟到事件不影响新执行。

### I2 装配 Agent 会话与工具

- **目的**　把运行交到项目、会话和任务的共同作用域，让画布操作经过原有编辑和保存机制。
- **前置**　I1、`agent` 运行及存储端口、`providers` 文本客户端。核对 `master:apps/server/src/agent/bridge/canvas.ts` 的 `createCanvasContext`、`finishCanvasCall` 和 `bridge/question.ts` 的 `createQuestionContext`、`answerQuestion`，保留调用归属和等待行为。
- **文件**　填充脚手架桩 `crates/app/src/adapters/{session_store,attachment_store,skill_catalog,team_catalog,automation_store,clock,question_sink,execution_host,model_resolver,model_stream,run_admission,canvas_tools,tool_provider}.rs`，创建 `crates/app/tests/agent_integration.rs`。不修改共享文件和 `Cargo.toml`。
- **接口**　实现 `AppHandle::{open_agent_session,subscribe_agent_session,send_agent_message,apply_agent_command}`（方法体放在适配器文件的 `impl AppHandle` 块中）、`agent` 定义的宿主端口（含 `QuestionSink::approve` 和仅 macOS 装配的 `ExecutionHost`、`WorkspaceFiles`，见 [app 规格](../modules/app.md#agent-装配)）、`ModelResolver`、按运行 `ToolProvider`（聚合画布、工作区文件（`read`、`ls`、`find`、`grep`，非只读模式再加 `write`、`edit`）、媒体工具，连接器（含 MCP 资源三个工具）与插件工具由各自任务提供）以及真实 `TextClient` 的模型流适配。纯文本附件由 `app` 读取（至多 400 000 字节、100 000 字符，去 BOM，拒绝非法 UTF-8）后嵌入用户消息。使用已有 `AppHandle::undo` 和保存接口。
- **步骤**　取得待启动句柄后绑定项目、会话、画布和运行，再启动模型流。宿主端口用 `workspace` 验证路径、文件身份及写入修订。画布调用在应用队列复核授权后提交。`execution_host.rs` 按每次运行取当前项目的画布列表计算保护路径（`.agent/` 与全部画布文件），`WorkspaceFiles` 的写入走 `workspace` 的原子发布与修订比较；`Scheduled` 运行不登记审批；命令结束后对已打开画布做一次外部变更比较。项目切换或应用退出取消所属运行和待处理请求。自动化用独立命名空间持有数据根租约直至收尾。日志只记录任务、会话标识与结果类别。本地化沿用模块稳定码。
- **测试与完成条件**　`cargo test -p app --locked --test agent_integration` 通过。用本地流式响应和临时旧项目验证发送及启动类命令在绑定前均无模型请求、思考、画布修改、撤销、保存重开、模型流和待答取消、订阅恢复、磁盘写冲突、迟到调用与调度租约。macOS 上另测命令与补丁审批的三种答复、取消与项目切换使审批失效、沙箱外与保护路径写入被拒、命令改文件后的外部变更提示、补丁写入无外部变更提示；`master` 写入的会话文件在列表中只读且打开返回 `agent.session_invalid`。

### I3 装配媒体任务与恢复

- **目的**　让用户在应用重启后继续查询原任务或完成产物挂接，避免为同一次任务重复付费。
- **前置**　I1、I2 的依赖调整、`providers` 注册表与检查点契约。核对 `master:apps/server/src/utils/media/generation.ts` 的 `generateMedia`、`isMediaNotSubmitted` 和 `tasks.ts` 的任务状态与恢复路径。
- **文件**　填充脚手架桩 `crates/app/src/media_generation.rs` 与 `crates/app/src/adapters/{task_checkpoint_sink,media_provider_plugin}.rs`，创建 `crates/app/tests/media_integration.rs` 和 `crates/app/tests/fixtures/legacy-media-task.json`。不修改共享文件。
- **接口**　实现 `AppHandle::{generate,resume_generation}` 和 `providers::TaskCheckpointSink`。经注册表挂接可用的内置、模板和 Wasm 适配器。
- **步骤**　持有项目租约时登记任务并独占创建原生记录，再按检查点契约提交。按 `TaskId` 合并并发恢复，校验已有产物并把已验证索引传给供应商层。读取检查点时核对工作区、适配器与有效供应商连接，复用可验证产物，按索引合并缺失结果。挂接前记录原引用和目标引用，确认画布已保存后发布成功。日志记录阶段、任务 ID 和稳定码。清洗后的 `AppError` 为界面提供本地化输入。
- **测试与完成条件**　`cargo test -p app --locked --test media_integration` 通过。用脱敏 v1 样本验证兼容恢复和原件保留。验证并发恢复与项目切换、接单后超时、检查点写入失败、只有部分索引有效、画布保存后终态写入失败及用户修改原引用。统计假供应商提交和查询次数，确认连接改变但旧标记仍在时没有历史查询，重启及修改无关设置时原连接仍可恢复，完整本地产物不依赖供应商在线，且已保存挂接只确认一次。

### 整体验收

```sh
cargo fmt --check
cargo build -p app --locked
cargo clippy -p app --locked --all-targets -- --deny warnings
cargo test -p app --locked
cargo metadata --locked --no-deps --format-version 1
git diff --check
```

应用既有保存链路和三份新集成测试均通过。核对 `app` 对两个业务 crate 的依赖，保持与 GPUI 隔离。记录真实供应商和跨平台租约实测的平台与结果，第三方可选模块通过端口测试，真实装配随各自模块交付。此批次验收通过后开工 UI。

## 9. 界面支撑接口

本节补齐 [app 模块规格](../modules/app.md) 面向 `ui` 的全部支撑接口：公共类型重导出、同步待处理交互查询、50 ms 进度事件合并、会话/技能/自动化/引用候选查询、供应商与模型设置及余额查询、文档会话、项目概览/改名/未打开项目导出/新建画布与排版、全局素材库与画布素材互转、画布运行编排/报价与费用确认、`test-support` 测试支架、项目全文搜索与替换，以及个性化文档/本地记忆与 `agentNodeTools` 权限。

### 实施者规则

- 在独立 worktree 中执行，只修改所领任务**文件**一栏列出的路径，严禁改动其他任务的文件。
- 全部公开签名、类型形状、错误码与事件以 [app 模块规格](../modules/app.md#契约contracts) 为准；不得在任务中发明未写入规格的公开 API。
- 代码中严禁出现任何注释（`//` 或 `/* */`）；测试之外严禁使用 `unwrap`、`expect`、`panic!`、`todo!`、`unimplemented!` 与 `unsafe`。
- 所有用户数据与项目/数据目录磁盘写入一律经 `workspace` 完成，不得绕过 `workspace` 直接使用 `std::fs` 或 `tokio::fs` 写入用户文件。
- `crates/app` 严禁依赖 `gpui`、`ui` 或 `library/*`，也不得产生任何 UI 本地化文案，所有错误与状态使用 `AppError` 稳定码和 `StageCode`。
- 不新增未经 `MIGRATION_PLAN.md` §3 批准的第三方依赖；`test-support` 特性仅允许把已有的 `tempfile` 提升为可选依赖，默认构建不得编入 `tempfile` 或 `test_support`。
- 每个任务结束时运行该任务**完成条件**列出的命令并确认全部通过。

### 依赖图与并行波次

- 依赖关系：`U2`–`U9`、`U11` 依赖 `U1`。在 `U5` 合入后启动 `U10`，复用实际文档锁与编解码器。`U12` 依赖 `U2`–`U11`。
- 共享文件（`Cargo.toml`、`Cargo.lock`、`crates/workspace/src/settings.rs`、`src/app.rs`、`src/contracts.rs`、`src/runtime.rs`、`src/startup.rs`、`src/project.rs`、`src/project_library.rs`、`src/watcher.rs`、`src/save.rs`、`src/platform_entry.rs`、`src/media_generation.rs`、`src/adapters/{connector_approvals,run_admission,model_stream,media_provider_plugin}.rs`）全部由波次 1 的 `U1` 唯一编辑；此外 `U1` 在波次 1 结束前为 `src/tasks.rs` 预置方法桩签名、为 `src/adapters/tool_provider.rs` 接入 `Weak<Shared>` 构造参数，并为波次 2 每个新模块预置可编译桩和跨模块 `pub(crate)` 钩子。波次 2 仅在波次 1 合入后启动，因此 `U1` 对 `tasks.rs` 和 `tool_provider.rs` 的前置改动与波次 2 的 `U2`/`U11` 零并发冲突。
- 波次 2 的任务各有独占文件。`U2`–`U9` 与 `U11` 可并行，`U10` 以已合入 `U5` 的分支为基线，可与其余仍在执行的任务并行。
- 合并策略：波次 1 合入后分发波次 2；每个子 agent 只提交自己清单内的路径；波次 3 的 `U12` 负责合并、执行跨模块联调测试、按 `code-review-skill` 复核并跑通最终验收命令。

| 波次 | 任务 | 前置 | 独占文件所有权 |
|---|---|---|---|
| 1 | U1 脚手架、重导出与公共契约 | 第 8 节验收通过 | 全部共享文件、既有生命周期/监听/协调钩子，以及 9 个新模块的可编译桩 |
| 2 | U2 同步待处理读取与进度事件合并 | U1 | `crates/app/src/tasks.rs`、`crates/app/tests/ui_support_events.rs` |
| 2 | U3 会话管理、技能、自动化与引用候选 | U1 | `crates/app/src/agent_queries.rs`、`crates/app/tests/agent_queries.rs` |
| 2 | U4 供应商、模型设置与余额查询 | U1 | `crates/app/src/provider_settings.rs`、`crates/app/tests/provider_settings.rs` |
| 2 | U5 文档会话 | U1 | `crates/app/src/documents.rs`、`crates/app/tests/documents.rs` |
| 2 | U6 项目概览、改名、导出与画布排版 | U1 | `crates/app/src/project_overview.rs`、`crates/app/tests/project_overview.rs` |
| 2 | U7 全局素材库与画布素材互转 | U1 | `crates/app/src/asset_library.rs`、`crates/app/tests/asset_library.rs` |
| 2 | U8 画布运行编排、报价与费用确认 | U1 | `crates/app/src/canvas_run.rs`、`crates/app/tests/canvas_run.rs` |
| 2 | U9 界面测试支撑 | U1 | `crates/app/src/test_support.rs`、`crates/app/tests/test_support_smoke.rs` |
| 2 | U10 项目全文搜索与替换 | U5 合入 | `crates/app/src/text_search.rs`、`crates/app/tests/text_search.rs` |
| 2 | U11 个性化文档、本地记忆与节点工具权限 | U1 | `crates/app/src/personalization.rs`、`crates/app/src/adapters/{tool_provider,skill_catalog}.rs`、`crates/app/tests/personalization.rs` |
| 3 | U12 合并复核与整体验收 | U2–U11 | 跨模块联调验证、根 `Cargo.lock` 终审与整体验收 |

### 最终文件树（本节新增与修改）

| 文件 | 职责 |
|---|---|
| `crates/app/Cargo.toml`、`Cargo.lock` | 声明 `test-support` 特性与可选 `tempfile` 依赖 |
| `crates/workspace/src/settings.rs` | `SettingsStore::set_many_if` 与设置批次原子性测试，由 U1 独占 |
| `crates/app/src/app.rs` | 注册 8 个新业务模块与条件编译 `test_support` 模块 |
| `crates/app/src/contracts.rs` | 重导出业务类型、扩展 `SettingsPatch::{with_path, paths}`、`CanvasId`/`DocumentId` 的 `as_u64` 与 `Display`、`SaveToAssets::{output_id, with_output_id}`、`AssetSort::Size`、公开全部新结构体/枚举、`project_export_file_name`、`ApprovalRequest::GenerationCost` 与 `AppEvent` 新变体 |
| `crates/app/src/runtime.rs`、`startup.rs` | 扩展 `Shared`（余额缓存、报价缓存、个性化写锁、测试供应商注入槽）与 `Project`（文档表、节点运行状态表）；`update_settings` 经 `SettingsStore::set_many_if` 原子提交 `SettingsPatch::values()` 与 `paths()` |
| `crates/app/src/project.rs`、`project_library.rs`、`watcher.rs`、`save.rs`、`platform_entry.rs`、`media_generation.rs` | 挂接 `ProjectsChanged`、文档外部变更与关闭/文件操作协调、画布运行取消与未结束媒体任务恢复、目标挂接与测试替身挂钩 |
| `crates/app/src/adapters/{connector_approvals,run_admission,model_stream,media_provider_plugin}.rs` | 补齐 `GenerationCost` 分支匹配；提升 `AgentManager`/`for_handle`/`ensure_current_project` 为 `pub(crate)` 并新增 `runtime()`、`close_session_by_file` 与向 `AppToolProvider` 注入 `Weak<Shared>`；`model_stream` 读取 `settings.customProviders` 与测试文本供应商挂钩；`media_provider_plugin` 读取 `settings.mediaProviderConfigs` |
| `crates/app/src/tasks.rs` | 同步读取待处理提问/审批、`GenerationCost` 审批生命周期、50 ms 进度事件合并 |
| `crates/app/src/agent_queries.rs` | 会话列表/删除、技能与自动化查询、`mention_candidates` 与 `resolve_mention` |
| `crates/app/src/provider_settings.rs` | 文本与媒体供应商设置读写、模型发现、旧 `.ts` 删除、`media_balance` 与缓存 |
| `crates/app/src/documents.rs` | 文档会话（打开、编码识别与写回、保存与冲突、外部变更、关闭与重命名/删除协调） |
| `crates/app/src/project_overview.rs` | 项目概览、项目改名、未打开项目导出、`project_export_file_name`、新建画布与画布排版 |
| `crates/app/src/asset_library.rs` | 全局素材库 CRUD/检索/导入、素材与外部文件放入画布、选中节点输出存入素材库 |
| `crates/app/src/canvas_run.rs` | 画布拓扑运行编排、并发限制、文本节点流式生成、报价缓存与 `GenerationCost` 确认、重开恢复 |
| `crates/app/src/test_support.rs` | `#[cfg(feature = "test-support")]` 测试支架、记录型假平台端口与脚本化供应商 |
| `crates/app/src/text_search.rs` | 项目磁盘全文搜索（四项硬上限与跳过规则）与串行批量替换（含已打开文档协调） |
| `crates/app/src/personalization.rs` | `<数据目录>/AGENTS.md` 与 `<数据目录>/memories/memory.md` 的唯一读写与删除入口 |
| `crates/app/src/adapters/skill_catalog.rs`、`crates/app/src/adapters/tool_provider.rs` | 接入个性化文档与 `["settings", "personalization", "memoryEnabled"]` 开关；接入 `["settings", "agentNodeTools"]` 节点工具权限过滤（使用 U1 注入的 `Weak<Shared>`） |
| `crates/app/tests/{ui_support_events,agent_queries,provider_settings,documents,project_overview,asset_library,canvas_run,test_support_smoke,text_search,personalization}.rs` | 对应每个 Wave 2 任务的无界面集成测试 |

### 数据流草图

```text
ui ─AppHandle─▶ contracts / runtime
                  ├── tasks.rs (pending_question/approval, 50ms coalescer, GenerationCost)
                  ├── agent_queries.rs ──▶ AgentManager / SkillCatalog / AssetLibrary
                  ├── provider_settings.rs ──▶ SettingsStore / TextClient / MediaClient
                  ├── documents.rs ──▶ Workspace (read_limited / write_checked) ◀── watcher.rs
                  ├── project_overview.rs ──▶ ProjectRegistry / Workspace / CanvasDocument
                  ├── asset_library.rs ──▶ data_dir/assets WorkspaceRoot ◀──▶ CanvasSlot
                  ├── canvas_run.rs ──▶ CanvasSlot + TextClient + MediaClient + tasks.rs
                  ├── text_search.rs ──▶ Workspace + documents.rs (串行锁与 ExternalChange)
                  └── personalization.rs ──▶ data_dir Workspace ──▶ skill_catalog.rs
```

### U1 脚手架、重导出与公共契约

- **目的**　一次性建立所有共享类型、重导出、生命周期钩子与可编译模块桩，使波次 2 的任务按依赖顺序进入各自的独占文件，并可独立通过 `cargo build -p app`。
- **前置**　第 8 节验收通过。对照 [app 模块规格](../modules/app.md#契约contracts) 以及 `crates/{types,workspace,canvas,agent,providers}/src/contracts.rs` 逐项核对重导出符号。
- **文件**
  - 修改：`crates/workspace/src/settings.rs`（按 [workspace 设置契约](../modules/workspace.md#设置文件与项目列表) 实现 `SettingsStore::set_many_if` 与原子性单元测试）。
  - 修改：`crates/app/Cargo.toml`、`Cargo.lock`（将 `tempfile = { version = "3", optional = true }` 加入 `[dependencies]`，添加 `[features] test-support = ["dep:tempfile"]`，保持 `[dev-dependencies]` 兼容）。
  - 修改：`crates/app/src/app.rs`（声明新模块 `agent_queries`、`asset_library`、`canvas_run`、`documents`、`personalization`、`project_overview`、`provider_settings`、`text_search` 及 `#[cfg(feature = "test-support")] pub mod test_support;`）。
  - 修改：`crates/app/src/contracts.rs`（添加全部新 `pub use` 重导出、`SettingsPatch` 扩展 `pub fn with_path(mut self, path: Vec<String>, value: Value) -> Self` 与 `pub fn paths(&self) -> &[(Vec<String>, Value)]`、`CanvasId` 与 `DocumentId` 添加 `pub fn as_u64(self) -> u64` 与 `impl std::fmt::Display`、`SaveToAssets` 含 `pub output_id: Option<String>` 与 `pub fn with_output_id(mut self, output_id: String) -> Self`、`AssetSort` 含 `Name`/`ModifiedNewest`/`Size`、`apply_text_provider_settings` 与 `apply_media_provider_settings` 按值接收 `expected: SettingsRevision`、`pub fn project_export_file_name(name: &str) -> String`、`ApprovalRequest::GenerationCost`、`AppEvent` 新增变体 `ProjectsChanged`/`DocumentSaved`/`DocumentSaveFailed`/`DocumentReloaded`/`NodeRunChanged`、`AppSnapshot::documents()`、`GenerationRequest::{with_target, target}`、以及全部新公开结构体与枚举）。
  - 修改：`crates/app/src/runtime.rs`、`crates/app/src/startup.rs`（在 `Shared` 中新增余额缓存容器、报价缓存容器、个性化文档写锁、以及 `#[cfg(feature = "test-support")]` 脚本化文本/媒体供应商注入槽；在 `Project` 中新增已打开文档索引与画布运行状态索引；`AppHandle::subscribe()` 填充 `AppSnapshot::documents()`；在 `startup.rs` 的 `AppHandle::update_settings` 中拒绝空的嵌套路径及空路径段，再将根键按 `patch.values()` 的迭代顺序、嵌套路径按 `patch.paths()` 的添加顺序一次交给 `store.set_many_if`，保留既有错误映射，在成功后发布 `SettingsChanged`）。
  - 修改：`crates/app/src/project.rs`、`crates/app/src/project_library.rs`、`crates/app/src/watcher.rs`、`crates/app/src/save.rs`、`crates/app/src/platform_entry.rs`、`crates/app/src/media_generation.rs`（挂接 `ProjectsChanged`、文档关闭/外部变更/文件操作协调、画布运行取消与未结束 `data.mediaTask` 恢复、`GenerationRequest::target()` 绑定，以及 `#[cfg(feature = "test-support")]` 媒体测试替身挂钩）。
  - 修改：`crates/app/src/adapters/connector_approvals.rs`（在两个 `ApprovalRequest` `match` 中补齐 `ApprovalRequest::GenerationCost { .. }` 分支）。
  - 修改：`crates/app/src/adapters/run_admission.rs`（将 `AgentManager`、`AgentManager::for_handle`、`AgentManager::ensure_current_project` 提升为 `pub(crate)`；新增 `pub(crate) fn runtime(&self) -> &AgentRuntime` 与 `pub(crate) async fn close_session_by_file(&self, project_id: u64, file: &SessionFile) -> Result<(), AppError>`，在 `projects` 锁内按 `SessionFile` 查找并移除活动的 `SessionHandle`、释放锁后调用 `self.runtime.close_session(&handle)` 并忽略 `AgentError::SessionNotFound`，未打开时直接返回 `Ok(())`；在构造 `AppToolProvider` 处传入 `Weak::clone(&weak)`）。
  - 修改：`crates/app/src/adapters/tool_provider.rs`（仅为 `AppToolProvider` 新增 `handle: Weak<Shared>` 字段并将构造签名更新为 `pub(crate) fn new(handle: Weak<Shared>, providers: Vec<Arc<dyn ToolProvider>>) -> Self`，在 `tools()` 开头检查 `self.handle.upgrade().is_none()` 返回 `Err(AgentError::Cancelled)` 以避免未用字段警告；`agentNodeTools` 过滤逻辑留待波次 2 的 U11 实现，确保 U11 无需触碰 `run_admission.rs`）。
  - 修改：`crates/app/src/adapters/model_stream.rs`（更新 `provider_values_from_settings`：优先读取 `snapshot["settings"]["customProviders"]` 与顶层 `snapshot["customProviders"]` 回退，再沿用既有 `providers` / `ai.providers` / `stores["openflow.providers"]`；并在 `#[cfg(feature = "test-support")]` 下优先使用 `Shared` 中注入的 `ScriptedTextProvider`）。
  - 修改：`crates/app/src/adapters/media_provider_plugin.rs`（更新 `extract_provider_configs`：在既有来源之后追加顶层 `mediaProviderConfigs` 与 `settings.mediaProviderConfigs`，使后者在 `collect_provider_configs` 合并时拥有最高优先级）。
  - 修改：`crates/app/src/tasks.rs`（仅新增 `pub(crate)` 桩方法签名 `emit_node_run_progress` 与 `register_generation_cost_approval` 以及 `pending_question`/`pending_approval` 空桩，确保波次 2 的 U2 与 U8 互不阻塞）。
  - 创建（可编译桩）：`crates/app/src/agent_queries.rs`、`crates/app/src/provider_settings.rs`、`crates/app/src/documents.rs`（为 U1 的生命周期接线提供 `refresh_external_change`、`coordinate_entry_change`、`close_all_for_project` 的 `pub(crate)` 桩，空文档表时保持原有操作行为）、`crates/app/src/project_overview.rs`、`crates/app/src/asset_library.rs`、`crates/app/src/canvas_run.rs`、`crates/app/src/text_search.rs`、`crates/app/src/personalization.rs`、`crates/app/src/test_support.rs`。
- **接口**　严格按 [app 模块规格](../modules/app.md#对外提供) 完整声明所有公开重导出、`SettingsPatch::{with_path, paths}`、`CanvasId::{as_u64, Display}`、`DocumentId::{as_u64, Display}`、`SaveToAssets::{output_id, with_output_id}`、`AssetSort::Size`、自由函数 `project_export_file_name`、`AppHandle` 新方法签名（其中 `apply_text_provider_settings` 与 `apply_media_provider_settings` 按值接收 `expected: SettingsRevision`）、所有公开结构体/枚举、`AppEvent` 新变体、`ApprovalRequest::GenerationCost` 与 `#[cfg(feature = "test-support")] pub mod test_support`。跨 crate 边界的全部公有字段结构体和公开枚举标记 `#[non_exhaustive]`，并为公有字段结构体提供 `new(...)` 与链式构建器。
- **步骤**
  1. 更新 `crates/app/Cargo.toml`，添加可选 `tempfile` 依赖与 `test-support` 特性，运行 `cargo metadata --no-deps` 与 `cargo check -p app --features test-support` 同步 `Cargo.lock`（不改动其他 crate 版本）。
  2. 在 `crates/app/src/contracts.rs` 添加全部新重导出、`SettingsPatch::{with_path, paths}`、`CanvasId` 与 `DocumentId` 的 `as_u64` / `Display`、`SaveToAssets::{output_id, with_output_id}`、`AssetSort::Size`、全部类型定义/构建器/访问器、`ApprovalRequest::GenerationCost` 与 `AppEvent` 新变体，并在 `contracts.rs` 的 `contracts_compile` 单测中补充新类型的 `Send + Sync`、构建器、格式化与尺寸检查。
  3. 在 `crates/app/src/adapters/connector_approvals.rs` 两个匹配 `ApprovalRequest` 的分支补齐 `ApprovalRequest::GenerationCost { .. }`。
  4. 在 `crates/workspace/src/settings.rs` 实现 `SettingsStore::set_many_if`，复用现有的设置写锁、磁盘修订校验、路径应用、权限与缓存更新。先在候选对象完整应用所有变更，再执行最多一次原子写入。空批次走同样的修订校验且不写盘。在 `crates/app/src/runtime.rs` 与 `startup.rs` 扩展 `Shared` 和 `Project` 字段，在 `AppHandle::subscribe()` 填充 `documents`，将 `AppHandle::update_settings` 接到批量设置接口。
  5. 在 `crates/app/src/project.rs`、`project_library.rs`、`watcher.rs`、`save.rs`、`platform_entry.rs`、`media_generation.rs`、`adapters/run_admission.rs`（提升 `AgentManager`/`for_handle`/`ensure_current_project`，新增 `runtime()` 与 `close_session_by_file`，传入 `Weak::clone(&weak)` 至 `AppToolProvider::new`）、`adapters/tool_provider.rs`（接入 `handle: Weak<Shared>`）、`adapters/model_stream.rs`（`provider_values_from_settings` 支持 `settings.customProviders` 及顶层回退）、`adapters/media_provider_plugin.rs`（`extract_provider_configs` 支持 `settings.mediaProviderConfigs` 及顶层回退）、`tasks.rs` 接入前述 `pub(crate)` 钩子与空桩。
  6. 在 `crates/app/src/app.rs` 声明全部新模块并创建 9 个新模块桩文件（其公开方法返回 `Err(unavailable())` 或空 `Vec`，文档生命周期钩子在空表时不改变现有保存、监听与项目关闭行为）。
- **注意事项与陷阱**
  - 不得重导出 `agent::ApprovalRequest` 或 `agent::ApprovalDecision`，避免与 `app` 同名类型冲突。
  - 所有标记 `#[non_exhaustive]` 且带公有字段的结构体（如 `CostReminder`、`SaveToAssets`、`MentionQuery`、`TextSearchRequest`、`TextReplaceExpectedMatch`、`TextReplaceFile`、`TextReplaceRequest`）必须提供 `pub fn new(...)`（或 `Default`），否则外部 crate `ui` 无法构造。
  - `test_support` 模块与 `Shared` 中的测试注入槽必须全部用 `#[cfg(feature = "test-support")]` 严格隔离，确保默认构建零警告、零测试依赖。
  - `crates/app/src/tasks.rs` 与 `crates/app/src/adapters/tool_provider.rs` 在波次 1（U1）合入后再分发波次 2；U1 在 `tasks.rs` 中仅添加方法签名桩、在 `tool_provider.rs` 中仅接入 `handle: Weak<Shared>` 构造参数，合并波次 2 时分别以 U2 的 `tasks.rs` 和 U11 的 `tool_provider.rs` 为准，不存在并行冲突。
  - `extract_provider_configs` 按数组顺序调用 `target.insert` 覆盖旧条目，因此 `settings.mediaProviderConfigs` 必须排在 `sources` 最后（紧接顶层 `mediaProviderConfigs` 之后），确保它覆盖旧键而不被旧 `providers` 键反向覆盖。
  - `close_session_by_file` 必须在释放 `self.projects` 锁后再 `.await` `self.runtime.close_session(&handle)`，绝不在持有 `StateMutex` 时跨 `.await` 点。
- **日志**　无新增业务日志（本任务仅搭建契约与桩；各业务日志由对应波次 2 任务发出）。
- **i18n**　无新增业务文案；确认 `contracts.rs` 不含任何 UI 显示字符串，所有错误保持 `ErrorCode` 稳定码。
- **测试**　在 `crates/app/src/contracts.rs` 内扩展 `contracts_compile` 单元测试，覆盖全部新公开类型的 `Send + Sync` 约束、构建器与默认构造（如 `CostReminder::default()` 为 `enabled: true, amount: 30.0`、`PersonalizationRevision::missing().file().is_none()`、`SettingsPatch::with_path`、`SaveToAssets::with_output_id`、`AssetSort::Size`、`CanvasId`/`DocumentId` 的 `as_u64` 与 `Display`）；并在对应模块单元测试中验证 `update_settings` 混用根键和 `SettingsPatch::with_path` 写入 `["settings", "ui", "theme"]` 时按顺序生效且保留兄弟键与未知根键（空路径和空路径段返回 `workspace.invalid_settings_value` 且不写入）、`provider_values_from_settings` 读取 `settings.customProviders` 以及 `extract_provider_configs` 读取 `settings.mediaProviderConfigs`。
  - 在 `crates/workspace/src/settings.rs` 验证：同批根键和嵌套键按顺序生效并保留无关字段；后续路径无效时先前变更也不会写入，磁盘和缓存保持原状；缓存或磁盘修订冲突时不写入；空批次仍检查已被外部修改的磁盘修订，成功的空批次保留修订，文件不存在时也不创建文件。
- **完成条件**　`cargo build -p app --locked`、`cargo build -p app --features test-support --locked`、`cargo clippy -p app --all-targets --all-features --locked -- --deny warnings`、`cargo test -p app --lib --locked` 与 `cargo test -p workspace --lib --locked settings::tests` 全部通过（退出码 0，0 警告），且现有全部集成测试不退化。

### U2 同步待处理读取与进度事件合并

- **目的**　为 `ui` 提供 O(1) 的待处理提问与审批读取，支持 `GenerationCost` 审批的独立失效语义，并通过按任务 50 ms 窗口合并高频进度事件（配合 `run_canvas` 至多 4 个并发活动节点的上限，将进度事件速率控制在 ≤ `4 × 20 = 80` 条/秒），避免大规模画布运行导致 256 容量事件通道频繁返回 `ResyncRequired`。
- **前置**　U1 完成。阅读 `crates/app/src/tasks.rs` 现有任务/提问/审批表实现与 `crates/app/src/adapters/connector_approvals.rs` 的待处理连接器审批接口。
- **文件**
  - 修改：`crates/app/src/tasks.rs`（实现 `pending_question`、`pending_approval`、`GenerationCost` 审批登记与应答语义、50 ms 进度事件合并调度器）。
  - 创建：`crates/app/tests/ui_support_events.rs`（集成测试）。
- **接口**
  - `AppHandle::pending_question(&self, id: &QuestionId) -> Option<PendingQuestion>`
  - `AppHandle::pending_approval(&self, id: &ApprovalId) -> Option<PendingApproval>`
  - `pub(crate) fn AppHandle::emit_node_run_progress(&self, canvas: CanvasId, node: NodeId, state: NodeRunState, progress_only: bool)`
  - `pub(crate) fn AppHandle::register_generation_cost_approval(&self, project_id: u64, summary: ProjectSummary, task_id: TaskId, execution_id: u64, request: ApprovalRequest) -> (ApprovalId, oneshot::Receiver<Result<ApprovalDecision, AppError>>)`
- **步骤**
  1. 在 `crates/app/src/tasks.rs` 实现 `pending_question`（读 `state.tasks.pending_questions`）与 `pending_approval`（先查 `state.tasks.pending_approvals`，未命中再查 `self.connector_pending_approvals()`），均 O(1) 无 I/O 无 `await`。
  2. 在 `TaskRegistry` 中区分 Agent 审批（`AgentCommand`/`AgentPatch`，失效/重复应答返回 `agent.approval_invalid`）与费用审批（`GenerationCost`，失效/重复应答返回 `app.request_expired`，接受 `Approve`/`Deny`/`Abort`）。实现 `register_generation_cost_approval`，项目切换或任务结束/取消时原子清理并唤醒等待方。
  3. 在 `update_task_progress` 中区分“仅 `TaskProgress` 变化”与“`TaskState` 变化”：当任务处于 `TaskState::Running` 且距该 `TaskId` 上次发布 `TaskChanged` 不足 50 ms 时，只更新任务表中的最新 `TaskProgress` 并为该 `TaskId` 登记一个在 50 ms 窗口末触发的延迟刷出任务（复用 `Shared::runtime`）；`TaskState` 变化、终态、取消请求、提问与审批事件一律立即发布并取消该任务的待刷出标记。
  4. 按同一 50 ms 合并规则实现 `emit_node_run_progress`：对同一 `(CanvasId, NodeId)` 仅进度变化的 `NodeRunChanged` 合并，状态变体变化或终态立即发布；画布或项目关闭时清理待刷出状态。
- **注意事项与陷阱**
  - 50 ms 定时器必须在 `self.0.runtime.spawn(...)` 内创建，严禁在调用方线程调用 `tokio::time`，保证非 Tokio 线程（GPUI 线程）调用同步方法绝不 panic。
  - 窗口末刷出时须复核该任务/节点仍未进入终态且尚未被即时事件刷出，避免旧进度倒流覆盖终态事件。
  - `pending_approval` 不得在持有 `self.state()` 锁时调用 `connector_pending_approvals()`（遵守先外部锁或分别短暂加锁，避免死锁）。
- **日志**　在 `register_generation_cost_approval` 与 `answer_approval` 处理费用审批时记录 `logging::info!`（字段：`approval_id`、`task_id`、`decision` 或 `outcome`，禁止记录提示词或供应商密钥）；高频进度合并在 `trace` 级别记录或省略，绝不在 `debug` 及以上逐次打日志。
- **i18n**　不产生 UI 文案。`ui` 本地化码：`app.request_expired`（`en`: `"Request expired or already resolved."`，`zh-CN`: `"请求已失效或已处理。"`）、`agent.approval_invalid`（复用既有 agent 码）。
- **测试**　在 `crates/app/tests/ui_support_events.rs` 中：
  - 验证 `QuestionChanged`/`ApprovalChanged` 通知的 ID 可经 `pending_question`/`pending_approval` 立即读出（覆盖 Agent、连接器、费用确认三种审批），应答或项目切换后立即返回 `None`。
  - 验证 `GenerationCost` 的 `Approve`/`Deny`/`Abort`、重复应答与项目切换返回 `app.request_expired`，而 `AgentCommand` 失效仍返回 `agent.approval_invalid`。
  - 用可控时钟模拟 4 个并发活动任务（以及按 4 并发分批执行的 1000 节点运行场景）在每个任务每秒发出数十次进度更新时，经按任务 50 ms 合并（速率 ≤ 80 条/秒），单个订阅者在 256 通道容量下不收到 `ResyncRequired`，且最终总能收到最新进度与全部终态、提问和审批事件（终态、提问与审批从不被合并或吞并）。
  - 验证 `NodeRunChanged` 仅进度更新被 50 ms 合并，状态切换（`Running` → `Succeeded`/`Failed`）立即发布。
- **完成条件**　`cargo test -p app --locked --test ui_support_events` 与 `cargo test -p app --locked --test task_integration` 全部通过。

### U3 会话管理、技能、自动化与引用候选

- **目的**　提供当前项目的 Agent 会话列出与安全删除、技能列表、自动化配置转发，以及输入框 `@` 菜单的三类来源分页检索与引用解析。
- **前置**　U1 完成。阅读 `master:apps/web/src/components/agent/index.vue`（`removeConversation`）、`master:apps/web/src/components/agent/menu.vue`（`renameHistory`）、`master:apps/server/src/agent/mentionSources.ts`（`queryMentionNodes`、`mentionNodeOutputs`、`createCanvasMention`、`mentionAssetType`）、`master:apps/server/src/agent/mentionFiles.ts`（`listMentionCanvases`、`queryStoredMentionNodes`、`storedMentionOutput`、`selectMentionAsset`）与 `master:apps/web/src/components/agent/mentionMenu.vue`；核对 `crates/agent/src/contracts.rs` 中的 `AgentMention`、`MentionSource`、`SessionSummary`、`SkillEntry`、`Automation`、`AutomationCommand`。
- **文件**
  - 修改（填充桩）：`crates/app/src/agent_queries.rs`。
  - 创建：`crates/app/tests/agent_queries.rs`。
- **接口**
  - `AppHandle::list_agent_sessions(&self) -> Result<Vec<SessionSummary>, AppError>`
  - `AppHandle::delete_agent_session(&self, file: &SessionFile) -> Result<(), AppError>`
  - `AppHandle::list_skills(&self) -> Result<Vec<SkillEntry>, AppError>`
  - `AppHandle::automations(&self) -> Result<Vec<Automation>, AppError>`
  - `AppHandle::update_automation(&self, command: AutomationCommand) -> Result<Vec<Automation>, AppError>`
  - `AppHandle::mention_candidates(&self, query: MentionQuery) -> Result<MentionPage, AppError>`
  - `AppHandle::resolve_mention(&self, candidate: MentionCandidateRef) -> Result<AgentMention, AppError>`
- **步骤**
  1. 在 `crates/app/src/agent_queries.rs` 通过 `AgentManager::for_handle(self)?`、`manager.ensure_current_project()?` 与 `manager.runtime()` 转发 `list_agent_sessions`、`automations` 与 `update_automation` 到 `AgentRuntime` 的当前项目工作区（无打开项目返回 `app.no_project`）。
  2. 实现 `list_skills`：调用 `AppSkillCatalog::load`（携带当前项目 `WorkspaceId`）并返回 `resources.skills`。
  3. 实现 `delete_agent_session`：在项目级文件操作协调内先经 `manager.ensure_current_project()?` 取得 `(project_id, _, workspace_id, workspace)`，调用 `manager.runtime().list_sessions(&workspace_id)` 核对目标属于当前项目（缺失返回 `app.not_found`）、不在运行中（否则 `app.session_running`）、且项目会话总数大于 1（否则 `app.last_session`）；调用 `manager.close_session_by_file(project_id, file).await?` 释放内存中对应活动会话状态，再经 `Workspace::prepare_deletion` + `remove` 删除 `.agent/sessions/<file>`；`master` 写入的只读会话同样允许删除。
  4. 实现 `mention_candidates`：
     - `CurrentCanvas { canvas }`：读取已打开 `CanvasSlot` 快照，按节点 `data.label`（缺省节点 ID，截断到 255 字符）与节点 ID 不区分大小写匹配查询词；多输出节点展开为每输出一项（输出名截断 160 字符），输出类型与缩略图按 `mentionSources.ts` 规则提取；单页限额夹紧 `1..=50`（缺省 20），单页至多扫描 2000 节点；游标绑定 `(canvas_edit_revision, normalized_query, offset)`，不匹配返回 `app.stale_cursor`。
     - `ProjectCanvases`：遍历当前项目（跳过 `assets` 与 `.agent`，ASCII 大小写不敏感），用 `canvas::is_canvas_header` 识别画布并按名称排序，支持查询词过滤与分页。
     - `CanvasFile { path }`：若该画布已打开则复用 `CanvasSlot`，否则只读解析并维护最多 2 份 / 合计 256 MiB 的离线画布缓存（每次核对 `FileRevision`），按同 `CurrentCanvas` 的分页与游标规则返回节点候选。
     - `Assets { directory }`：委托 `AppHandle::list_assets` 检索并将 `AssetEntry` 映射为 `MentionCandidateRef::{AssetDirectory, AssetFile}`，把 `workspace.stale_cursor` 统一映射为 `app.stale_cursor`。
  5. 实现 `resolve_mention`：
     - 传入 `CanvasFile` 或 `AssetDirectory` 返回 `agent.mention_invalid`。
     - `CanvasOutput { canvas, node, output_id }`：优先从已打开画布读取节点，否则读磁盘画布；节点不存在返回 `app.not_found`；`output_id` 为 `None` 时返回 `dataType: "NODE", value: null`；指定输出无可用内容返回 `app.node_input_missing`；`STRING` 输出若来自 `textPath` 则经 `Workspace::read_limited` 读至多 400 000 字节并校验解码后不超过 100 000 字符（超出返回 `app.file_too_large`）；生成 `MentionSource::Canvas` 与截断到 500 字符的 `label`。
     - `AssetFile { path }`：从全局素材库根读取元信息，不存在返回 `app.not_found`，空文件返回 `agent.mention_invalid`，超 100 MiB 返回 `app.file_too_large`；按 `mentionAssetType` 分类，文本类型按 400 000 字节 / 100 000 字符上限读取正文，其他类型返回 `{ url, mimeType }`，生成 `MentionSource::Asset`。
- **注意事项与陷阱**
  - 游标解析失败（畸形游标、跨作用域游标、画布修订变更、查询词变更）一律返回 `app.stale_cursor`，不得 panic 或回退到第 0 页。
  - 文本截断（255 / 160 / 500 字符）必须按 Unicode 字符边界（`chars().take(n)`），严禁按字节切片。
  - `delete_agent_session` 删除未打开或 `master` 只读历史会话时，`manager.close_session_by_file` 会因无活动句柄或忽略 `AgentError::SessionNotFound` 而安全返回 `Ok(())`，随后照常删除磁盘文件。
  - 波次 2 并行阶段 `Assets` 作用域依赖 U7 的 `list_assets` 实现；本任务测试聚焦画布/会话/技能/自动化路径，素材引用端到端路径在 U12 合并后由同一测试套件覆盖。
- **日志**　`delete_agent_session` 成功时 `logging::info!(session_file = %file, "agent session deleted")`；`mention_candidates` 离线画布缓存失效或解析失败记录 `logging::warn!`（仅 `error.code`，不记录查询词与节点正文）。
- **i18n**　不产生 UI 文案。`ui` 本地化码：`app.session_running`（`en`: `"Cannot delete a running session."`，`zh-CN`: `"无法删除正在运行的会话。"`）、`app.last_session`（`en`: `"Cannot delete the only session in the project."`，`zh-CN`: `"无法删除项目中唯一的会话。"`）、`app.stale_cursor`（`en`: `"Results changed. Please search again."`，`zh-CN`: `"列表已变化，请重新搜索。"`）、`app.node_input_missing`、`app.file_too_large`、`agent.mention_invalid`。
- **测试**　在 `crates/app/tests/agent_queries.rs` 中覆盖：
  - `list_agent_sessions` 列出原生与 `master` 只读会话、`delete_agent_session` 成功删除普通与只读会话、拒绝运行中会话（`app.session_running`）、拒绝唯一会话（`app.last_session`）、拒绝不存在会话（`app.not_found`）。
  - `list_skills` 合并项目与全局技能；`automations` 与 `update_automation` 往返。
  - `mention_candidates`：`CurrentCanvas` 多输出展开、标签截断、分页游标与编辑后失效返回 `app.stale_cursor`、2000 节点扫描上限、`ProjectCanvases` 跳过 `assets` 与 `.agent`、`CanvasFile` 读取未打开画布。
  - `resolve_mention`：画布文本（内嵌与 `textPath`）、媒体输出、无输出节点返回 `app.node_input_missing`、超 100 000 字符返回 `app.file_too_large`、不存在节点返回 `app.not_found`、传入 `CanvasFile`/`AssetDirectory` 返回 `agent.mention_invalid`。
- **完成条件**　`cargo test -p app --locked --test agent_queries` 全部通过。

### U4 供应商、模型设置与余额查询

- **目的**　提供文本/媒体供应商设置的修订安全读写（保留未知字段、绝不泄露密钥）、草稿配置的模型列表发现、旧 `.ts` 媒体供应商安全删除，以及带连接修订缓存的媒体余额查询。
- **前置**　U1 完成。阅读 `master:apps/web/src/stores/settings.ts`（`customProviders`、`getMediaCostReminder`、`mediaProviderConfigs`）、`master:apps/web/src/components/settings/panels/languageModel/addCustomProviderDialog.vue`（`fetchModels`）、`master:apps/web/src/components/settings/panels/mediaModel/index.vue`、`crates/app/src/adapters/legacy_providers.rs`、`crates/app/src/adapters/media_provider_plugin.rs`、`crates/providers/src/contracts.rs`（`TextClient::list_models`、`MediaClient::balance`、`ProviderBalance`、`KeyBalance`、`provider_config_from_value`）。
- **文件**
  - 修改（填充桩）：`crates/app/src/provider_settings.rs`。
  - 创建：`crates/app/tests/provider_settings.rs`。
- **接口**
  - `AppHandle::text_provider_settings(&self) -> Result<TextProviderSettings, AppError>`
  - `AppHandle::apply_text_provider_settings(&self, expected: SettingsRevision, change: TextProviderChange) -> Result<TextProviderSettings, AppError>`
  - `AppHandle::discover_text_models(&self, draft: TextProviderDraft) -> Result<TaskHandle<Vec<DiscoveredModel>>, AppError>`
  - `AppHandle::media_provider_settings(&self) -> Result<MediaProviderSettings, AppError>`
  - `AppHandle::apply_media_provider_settings(&self, expected: SettingsRevision, change: MediaProviderChange) -> Result<MediaProviderSettings, AppError>`
  - `AppHandle::media_balance(&self, provider: &str, fresh: bool) -> Result<TaskHandle<ProviderBalanceSnapshot>, AppError>`
- **步骤**
  1. 实现 `text_provider_settings`：从 `SettingsStore` 读取 `["settings", "customProviders"]`（兼容顶层 `customProviders` 回退）与当前 `SettingsRevision`，用 `providers::provider_config_from_value` 解析条目，只暴露 `ProviderConfig` 与 `has_api_key: bool`（密钥本身剥离不返回）。
  2. 实现 `apply_text_provider_settings`：除调用 `ProviderConfig::validate()`（HTTP(S)、无凭据与片段、合法请求头、非空 ID/标签等）外，直接在 `crates/app/src/provider_settings.rs` 补充以下校验，任一不通过返回 `providers.invalid_config`：
     - URL 不得含查询串：`config.api_url.query().is_none()`；
     - Provider ID 格式匹配 `^[A-Za-z0-9][A-Za-z0-9._-]*$`（首字符为 ASCII 字母或数字，其余字符为 ASCII 字母、数字或 `.`/`_`/`-`）；
     - 跨供应商 Provider ID 按 ASCII 大小写不敏感唯一（`Upsert` 修改同 ID 允许替换自身，但不得与另一条已存供应商的 `id` 大小写折叠后冲突）；
     - 同一供应商 `config.models` 内 `model.id` 唯一（`Upsert` 与 `UpdateModel` 均不得产生重复 `model.id`）。
     `Upsert` 中 `api_key: None` 沿用同 ID 已存密钥，`Some("")` 清除密钥；保留 `["settings", "customProviders"]` 外所有 `"settings"` 兄弟键、未知根键及条目内未知字段（`extra`），经 `SettingsStore::set_if(&expected, &["settings", "customProviders"], ...)` 提交，修订不匹配返回 `app.conflict`，成功后发布 `SettingsChanged`。
  3. 实现 `discover_text_models`：解析草稿密钥（缺省时从 `["settings", "customProviders"]` 或顶层回退读取同 ID 已存密钥），执行上述 `ProviderConfig::validate()` + URL 查询串与 Provider ID 格式校验，登记任务并在异步任务内调用 `TextClient::new(config, Secret::new(key))?.list_models(cancel)`（`#[cfg(feature = "test-support")]` 且存在注入 `ScriptedTextProvider` 时直接返回其预置列表）；结果绝不写入设置，取消句柄即中止请求并返回 `app.cancelled`。
  4. 实现 `media_provider_settings`：装配媒体注册表获取每个供应商的 `ProviderDescriptor`，从 `["settings", "mediaProviderConfigs", <id>]`（兼容顶层 `mediaProviderConfigs.<id>` 回退）合并配置（过滤密钥字段，仅置 `has_api_key`）、按必填字段计算 `available_models`、从 `["settings", "mediaCostReminders", <id>]`（兼容顶层 `mediaCostReminders.<id>` 回退）读取费用提醒（缺省 `CostReminder::new(true, 30.0)`），并调用 `adapters::legacy_providers::scan_providers` 列出旧 `.ts` 供应商。
  5. 实现 `apply_media_provider_settings`：`Configure`/`Clear` 写入 `["settings", "mediaProviderConfigs", <provider>]`（`Clear` 移除对应供应商键后回写 `["settings", "mediaProviderConfigs"]`）、`SetCostReminder` 写入 `["settings", "mediaCostReminders", <provider>]`，均经 `SettingsStore::set_if(&expected, ...)` 保留所有 `"settings"` 兄弟键、未知根键与未知字段并发布 `SettingsChanged`（`Configure` 的 `api_key: None` 沿用已存、`Some("")` 清除）；`RemoveLegacy { file_name, confirmation }` 先校验 `confirmation == file_name`（否则 `app.legacy_provider_confirmation_required`），再调用 `adapters::legacy_providers::delete_provider`。
  6. 实现 `media_balance`：校验 `provider` 非空（空白返回 `providers.invalid_config`），计算该供应商当前有效 `connection_revision`；`fresh == false` 且 `Shared` 余额缓存命中 `(provider, connection_revision)` 时直接完成并返回 `from_cache() == true`；否则登记任务并以 20 秒超时调用 `MediaClient::balance(provider, cancel)`（支持取消与 `#[cfg(feature = "test-support")]` 替身），成功后更新缓存并返回 `from_cache() == false`。
- **注意事项与陷阱**
  - 严禁在返回值（`MediaProviderEntry::settings()`、`TextProviderEntry`）、日志或错误参数中泄露任何 `apiKey`/`token`/`secret` 值。
  - 修改媒体供应商配置或密钥会改变 `connection_revision`，缓存按 `(provider, connection_revision)` 为键可自动失效旧账户余额。
  - `SettingsStore` 不可用（损坏降级）时写入必须返回 `app.settings_unavailable`，绝不静默丢弃修改。
- **日志**　配置变更记录 `logging::info!(provider = %id, "provider settings updated")`；`discover_text_models` 与 `media_balance` 记录任务开始/结束与耗时（含 `task_id`、`provider`、`from_cache`），失败记录 `logging::warn!` 仅带 `error.code`；严禁记录密钥、请求头值与响应体。
- **i18n**　不产生 UI 文案。`StageCode`：`"app.model_discovery"`、`"app.media_balance"`。`ui` 本地化码：`app.conflict`、`app.settings_unavailable`、`app.legacy_provider_confirmation_required`、`app.legacy_provider_invalid`、`app.cancelled` 及 `providers.*`（含 `providers.invalid_config`、`providers.unauthorized`、`providers.unsupported`）。
- **测试**　在 `crates/app/tests/provider_settings.rs` 中用 `crates/workspace/tests/fixtures/legacy-settings.json` 与本地假 HTTP 服务覆盖：
  - 文本供应商新增/修改/删除/改单模型：写入落入 `settings.customProviders` 且完整保留 `legacy-settings.json` 中的 `settings.ui`、`settings.stores`、`pluginInstalledAt`、`unknownRoot` 及条目未知字段，`api_key: None` 保留原密钥、`Some("")` 清空、返回值无密钥、过期修订返回 `app.conflict`、含查询串的 URL（`?k=v`）、非法 Provider ID（首字符非字母数字或含空格/斜杠）、跨供应商大小写重复 ID（`OpenAI` vs `openai`）与重复 `model.id` 均返回 `providers.invalid_config`，且 `model_stream` / `model_resolver` 可立即读取新保存的供应商。
  - `discover_text_models`：成功发现模型、401 返回 `providers.unauthorized`、取消任务返回 `app.cancelled` 且设置文件不变。
  - 媒体供应商配置/清除/费用提醒默认值（`enabled: true, amount: 30.0`）与修改：写入落入 `settings.mediaProviderConfigs` 与 `settings.mediaCostReminders` 且 `media_provider_plugin` 可立即读取；旧 `.ts` 扫描及错误确认码被拒（`app.legacy_provider_confirmation_required`）与正确文件名删除。
  - `media_balance`：首次查询写入缓存、`fresh: false` 命中缓存（`from_cache() == true`）、`fresh: true` 强制刷新、改密钥后缓存按连接修订自动失效、不支持余额返回 `providers.unsupported`、超时与取消。
- **完成条件**　`cargo test -p app --locked --test provider_settings` 全部通过。

### U5 文档会话

- **目的**　实现画布以外项目文本文件的会话管理，提供严格编码识别与写回、基于目录项键与内容修订的并发安全保存与冲突处置，以及与文件监听和文件操作的协同。
- **前置**　U1 完成。阅读 `master:apps/server/src/routes/workspaces/files/read.ts`（`snapshot`、`maxBytes`）、`master:apps/web/src/lib/workspaceFiles.ts`（`readTextSnapshot`、`writeTextSnapshot`）、`master:apps/web/src/pages/workspace/panels/document/documentSession.ts`（`createDocumentSession`）；核对 [app 规格文档会话](../modules/app.md#文档会话) 与 `crates/app/src/save.rs` 的冲突处置模型。
- **文件**
  - 修改（填充桩）：`crates/app/src/documents.rs`。
  - 创建：`crates/app/tests/documents.rs`。
- **接口**
  - `AppHandle::open_document(&self, path: &WorkspacePath) -> Result<DocumentView, AppError>`
  - `AppHandle::document_view(&self, document: &DocumentId) -> Result<DocumentView, AppError>`
  - `AppHandle::save_document(&self, document: &DocumentId, text: String, resolution: Option<SaveResolution>) -> Result<DocumentView, AppError>`
  - `AppHandle::close_document(&self, document: &DocumentId) -> Result<(), AppError>`
  - `pub(crate)` 内部协作函数：`decode_text_bytes`、`encode_text_bytes`、`refresh_external_change`、`coordinate_entry_change`、`close_all_for_project`、`lock_document_for_replace`、`notify_open_document_replaced`。
- **步骤**
  1. 在 `crates/app/src/documents.rs` 直接实现纯 Rust 四编码 `decode_text_bytes` 与 `encode_text_bytes`（约 30 行，无需等待 `text` crate）：按前导 BOM 依次识别 `TextEncoding::Utf16Le`（`FF FE`）、`TextEncoding::Utf16Be`（`FE FF`）、`TextEncoding::Utf8Bom`（`EF BB BF`），无 BOM 视为 `TextEncoding::Utf8`。`Utf8` / `Utf8Bom` 剥离可选 BOM 后拒绝含 `\0` 字节的输入并经 `std::str::from_utf8` 严格解码；`Utf16Le` / `Utf16Be` 剥离 2 字节 BOM 后校验剩余字节数为偶数，按小端/大端读取 `u16` 码元经 `char::decode_utf16` 严格解码并拒绝孤立代理项与解码出的 `\0` 字符（同步拦截 UTF-32 LE BOM `FF FE 00 00`）；任何非法或不受支持的编码返回 `app.unsupported_text_encoding`。`encode_text_bytes` 写回时严格保留原编码与 BOM：`Utf8` 直接输出 UTF-8 字节，`Utf8Bom` 写入 `EF BB BF` + UTF-8，`Utf16Le` 写入 `FF FE` + `str::encode_utf16` 小端字节，`Utf16Be` 写入 `FE FF` + `str::encode_utf16` 大端字节。
  2. 实现 `open_document`：经 `Workspace::read_limited(path, 20 * 1024 * 1024, &cancel)` 读取文件（超限返回 `workspace.file_too_large`），按 `WorkspaceEntryKey` 复用同一项目内等价路径的已打开 `DocumentId`；新建会话时登记 `DocumentSlot`（持有每文档串行 `tokio::sync::Mutex`、路径、目录项键、磁盘 `FileRevision`、`TextEncoding`、`Arc<str>` 最近磁盘文本、最近保存错误与外部变更状态）。
  3. 实现 `document_view`（O(1) 读取，失效 ID 返回 `app.not_found`）与 `close_document`（先等该文档在途保存完成再注销槽位）。
  4. 实现 `save_document`：在文档串行锁内按原编码编码 `text`：
     - `None`：用当前已知 `FileRevision` 与 `WorkspaceEntryKey` 调用 `Workspace::write_checked`，成功更新基准、清除 `save_error` 与 `external_change`、发布 `DocumentSaved { document, revision }`；冲突时读取已核实磁盘状态写入 `external_change`、记录 `save_error`、发布 `DocumentSaveFailed` 并返回 `app.conflict`。
     - `SaveResolution::Reload { .. }`：重读并严格解码文件，换发新 `DocumentId` 替换旧槽位，发布 `DocumentReloaded { previous, document }` 并返回新 `DocumentView`。
     - `SaveResolution::SaveCopy(target)`：以 `WriteMode::CreateNew` 独占写入副本，不改动原文档会话的基准与状态。
     - `SaveResolution::Overwrite { observed_revision }`：`Some(rev)` 用 `WriteMode::Overwrite { expected: Some(rev) }` 条件覆盖；`None` 用 `WriteMode::CreateNew` 独占重建已移走目标（期间新出现的文件仍返回 `app.conflict`）。
  5. 实现 `refresh_external_change`（供 `watcher.rs` 调用，在文档串行锁后重读比较修订，相同则清除旧提示，不同或缺失写入 `external_change` 并发布 `ExternalChange`）、`coordinate_entry_change`（供 `platform_entry.rs` 重命名/删除时暂停并等待在途写入，更新路径或注销会话）、`close_all_for_project`（项目关闭时清理全部文档会话），以及 `lock_document_for_replace` / `notify_open_document_replaced`（供 U10 全文替换串行协作与发布 `ExternalChange`）。
- **注意事项与陷阱**
  - 锁顺序必须与 `CanvasSlot` 一致：先文档 slot 串行锁，后全局 `State` 锁；绝不在持有 `State` 锁时执行任何 `workspace` I/O。
  - `open_document` 失败（含编码不支持或超 20 MiB）绝不创建槽位、绝不修改原文件字节。
  - 外部变更只更新 `external_change` 并发布 `ExternalChange`，绝不自动覆盖 `DocumentView` 或静默推进基准修订。
- **日志**　打开/关闭/重载记录 `logging::info!`（含 `document_id`、`encoding`，不记录正文与完整路径）；保存冲突与外部变更记录 `logging::warn!`（含 `error.code` 与 `state`）。
- **i18n**　不产生 UI 文案。`ui` 本地化码：`app.unsupported_text_encoding`（`en`: `"This file is binary or uses an unsupported text encoding."`，`zh-CN`: `"文件为二进制或使用不支持的文本编码。"`）、`app.conflict`、`app.not_found`、`workspace.file_too_large`。
- **测试**　在 `crates/app/tests/documents.rs` 中覆盖：
  - UTF-8、UTF-8 BOM、UTF-16 LE（带 BOM，含代理对非 BMP 字符）与 UTF-16 BE（带 BOM，含代理对非 BMP 字符）四种编码打开与写回字节保持（BOM 保留）；含 `\0` 的 UTF-8、非法 UTF-8、奇数字节 UTF-16、含孤立代理项的 UTF-16、含 `\0` 码元的 UTF-16（含 UTF-32 LE BOM）均被拒返回 `app.unsupported_text_encoding` 且原文件字节不变；超 20 MiB 返回 `workspace.file_too_large`。
  - 同一文件及大小写别名（在大小写不敏感文件系统上）复用同一 `DocumentId`。
  - 并发 `save_document` 串行执行；外部修改引发 `app.conflict` 与 `DocumentSaveFailed`，以及 `Reload`（换发新 ID 并发布 `DocumentReloaded`，旧 ID 失效）、`SaveCopy`（独占创建不改原会话）、`Overwrite`（含二次修改再冲突与移走后独占重建）。
  - 文件监听触发 `ExternalChange`（修改与移走）、重命名/删除已打开文档的会话协同、项目关闭注销全部文档会话。
- **完成条件**　`cargo test -p app --locked --test documents` 全部通过。

### U6 项目概览、改名、导出与画布排版

- **目的**　补齐项目列表页与画布工具条所需的只读项目概览、项目显示名修改、未打开项目 ZIP 导出、导出文件名清洗、空画布新建与后台画布自动排版。
- **前置**　U1 完成。阅读 `master:apps/web/src/pages/home/pages/projects/index.vue`（`renameProject`、`exportProject`）、`master:apps/web/src/stores/workspace.ts`、`crates/workspace/src/settings.rs`（`ProjectRegistry::rename`、`ProjectEntry::last_opened_at`）、`crates/canvas/src/layout.rs`（`CanvasDocument::arrangement_input`、`ArrangementInput::compute`）、`crates/app/src/adapters/project_export.rs`（`validate_target`、`export`）。
- **文件**
  - 修改（填充桩）：`crates/app/src/project_overview.rs`。
  - 创建：`crates/app/tests/project_overview.rs`。
- **接口**
  - `pub fn project_export_file_name(name: &str) -> String`
  - `AppHandle::project_overview(&self, directory: &Path) -> Result<ProjectOverview, AppError>`
  - `AppHandle::rename_project(&self, directory: &Path, name: &str) -> Result<ProjectSummary, AppError>`
  - `AppHandle::export_registered_project(&self, directory: &Path, target: SaveTarget) -> Result<TaskHandle<ProjectExport>, AppError>`
  - `AppHandle::create_canvas(&self, path: &WorkspacePath) -> Result<CanvasView, AppError>`
  - `AppHandle::arrange_canvas(&self, canvas: &CanvasId, scope: ArrangeScope, measured: Vec<(NodeId, Size)>, available: Option<Size>) -> Result<CanvasChange, AppError>`
- **步骤**
  1. 实现纯函数 `project_export_file_name`：把 `<>:"/\|?*` 及控制字符（`U+0000..=U+001F`、`U+007F..=U+009F`）逐字符替换为 `_`，按 Unicode 字符截断至最多 120 字符，去除末尾 `.` 与空格；若为空或首段（`.` 之前或全文）ASCII 不区分大小写匹配 `con`、`prn`、`aux`、`nul`、`com1`–`com9`、`lpt1`–`lpt9` 则替换为 `"Openflow"`，最后追加 `".zip"`。
  2. 实现 `project_overview`：不获取编辑租约、不切换当前项目；打开 `WorkspaceRoot::open(directory)`（不存在映射为 `app.not_found`），在 `assets/` 下广度优先扫描（最多 4 层、最多 2000 项）找最近修改时间的支持图像文件（`png`/`jpg`/`jpeg`/`webp`/`gif`/`avif`/`bmp`）作为 `cover` 绝对路径；在项目根下同样上限（跳过 `assets` 与 `.agent`）扫描 `.json` 并用 `canvas::is_canvas_header` 统计画布数；任一扫描触顶置 `truncated = true`；从 `ProjectRegistry::recent()` 取 `last_opened_at`（毫秒）。
  3. 实现 `rename_project`：调用 `ProjectRegistry::rename(directory, name)`（遇设置冲突时重载重试一次，空白名透传 `workspace.invalid_name`，未登记透传 `workspace.not_found`）；若目录与当前已打开项目为同一目录，更新内存中 `Project::summary` 并发布 `ProjectChanged(Some(summary))`；随后发布 `ProjectsChanged`。
  4. 实现 `export_registered_project`：先校验 `target`（`adapters::project_export::validate_target`），核对 `directory` 存在于 `ProjectRegistry::recent()` 或等于当前打开项目（否则返回 `app.not_found`）；登记任务并在任务内执行：若目标即当前打开项目，先等待当前项目所有已打开画布的在途保存完成再复用其 `Workspace` 导出；否则只读调用 `WorkspaceRoot::open(directory)` 而不获取编辑租约，调用 `adapters::project_export::export`，并把 `workspace.cancelled` 统一映射为 `app.cancelled`。
  5. 实现 `create_canvas`：要求已打开项目（否则 `app.no_project`），以 `WriteMode::CreateNew` 独占写入空画布 `CanvasDocument::new().to_bytes()?`，成功后调用 `open_canvas(path)` 返回 `CanvasView`。
  6. 实现 `arrange_canvas`：读取目标 `CanvasSlot` 当前快照的 `edit_revision` 与 `document.arrangement_input(scope, measured, available)`；把 `ArrangementInput::compute` 放到 `spawn_blocking` 后台计算；计算完成后回到同一 `CanvasSlot` 校验会话身份仍有效，通过 `apply_canvas(canvas, CanvasCommand::Arrange { expected_revision: edit_revision, arrangement })` 一次提交（期间若有编辑则返回 `canvas.stale_arrangement`）。
- **注意事项与陷阱**
  - `project_overview` 与 `export_registered_project`（对未打开项目）绝对不能获取 `try_lock_editing` 租约，也不得在扫描时跟随符号链接。
  - `project_export_file_name` 必须处理诸如 `"CON.txt"`、`"aux   "`、`"...."`、多字节中文截断 120 字符不破坏 UTF-8 边界。
  - `arrange_canvas` 在后台计算期间绝不能持有 `CanvasSlot` 的 `session` 锁，避免阻塞其他画布交互。
- **日志**　`rename_project`、`create_canvas`、`arrange_canvas` 记录 `logging::info!`（不含路径原文，仅记录操作与计数）；`export_registered_project` 记录任务开始/成功/取消/失败及 `task_id`、`entries`、`archive_bytes`。
- **i18n**　不产生 UI 文案。`StageCode`：`"app.project_export"`。`ui` 本地化码：`app.not_found`、`app.no_project`、`app.cancelled`、`app.invalid_path`、`app.invalid_file_name`、`workspace.invalid_name`、`workspace.not_found`、`workspace.already_exists`、`canvas.stale_arrangement`。
- **测试**　在 `crates/app/tests/project_overview.rs` 中覆盖：
  - `project_export_file_name` 表格驱动测试（非法字符、控制字符、120 Unicode 字符截断、尾部点空格、全部 Windows 保留名含带扩展名、空串）。
  - `project_overview`：封面选择最新图片、跳过 `assets` 与 `.agent` 的画布计数、2000 项与 4 层截断标志 `truncated`、目录缺失返回 `app.not_found`、不取项目锁。
  - `rename_project`：未打开项目与当前打开项目改名、发布 `ProjectsChanged`（打开项目同时发布 `ProjectChanged`）、空白名返回 `workspace.invalid_name`、未登记目录返回 `workspace.not_found`。
  - `export_registered_project`：导出未打开已登记项目（含同时被另一进程锁定时仍可只读导出）、导出当前打开项目先等待未落盘保存、未登记返回 `app.not_found`、取消返回 `app.cancelled`。
  - `create_canvas` 独占创建与重名冲突；`arrange_canvas` 正常一次提交可撤销与并发编辑触发 `canvas.stale_arrangement`。
- **完成条件**　`cargo test -p app --locked --test project_overview` 全部通过。

### U7 全局素材库与画布素材互转

- **目的**　提供独立于项目的 `<数据目录>/assets` 全局素材库管理，以及素材/外部文件放入画布、画布选中节点输出保存到素材库的完整闭环。
- **前置**　U1 完成。阅读 `master:apps/server/src/utils/assets/index.ts`（`getAssetsDirectory`、`writeAssetFile`、`createAssetDirectory`、`moveAsset`、`removeAsset`、`importAssetFile`、`queryAssets`）、`master:apps/server/src/routes/assets/list.ts`、`master:apps/web/src/pages/workspace/panels/canvas/canvasDrop.ts`（`importCanvasSource`、`importCanvasFiles`、`getCanvasFileType`）、`master:packages/nodeScaffold/src/workspaceFiles.ts`（`uploadNodeFile`）、`master:apps/web/src/pages/workspace/panels/canvas/components/assetLibrary.vue`（`saveAsset`、`uploadFiles`）；核对 `crates/workspace/src/directories.rs`（`Workspace::open_directory_root`、`Workspace::list_page`、`DirectoryPageRequest`）与 `crates/workspace/src/operations.rs`（`import_external`、`prepare_deletion`、`remove`、`rename`、`create_directory`）。
- **文件**
  - 修改（填充桩）：`crates/app/src/asset_library.rs`。
  - 创建：`crates/app/tests/asset_library.rs`。
- **接口**
  - `AssetPath::{root, parse, as_str}`
  - `AppHandle::list_assets(&self, directory: &AssetPath, query: AssetQuery) -> Result<AssetPage, AppError>`
  - `AppHandle::asset_file_source(&self, path: &AssetPath) -> Result<AssetFileSource, AppError>`
  - `AppHandle::import_assets(&self, sources: Vec<PathBuf>, directory: AssetPath) -> Result<TaskHandle<AssetImportReport>, AppError>`
  - `AppHandle::create_asset_directory(&self, path: &AssetPath) -> Result<(), AppError>`
  - `AppHandle::rename_asset(&self, from: &AssetPath, to: &AssetPath) -> Result<(), AppError>`
  - `AppHandle::delete_asset(&self, path: &AssetPath, recursive: bool) -> Result<(), AppError>`
  - `AppHandle::add_asset_to_canvas(&self, canvas: &CanvasId, assets: Vec<AssetPath>, position: Point) -> Result<CanvasImportReport, AppError>`
  - `AppHandle::import_files_to_canvas(&self, canvas: &CanvasId, sources: Vec<PathBuf>, position: Point) -> Result<CanvasImportReport, AppError>`
  - `AppHandle::save_selection_to_assets(&self, canvas: &CanvasId, request: SaveToAssets) -> Result<AssetSaveReport, AppError>`
- **步骤**
  1. 封装素材库根访问：首次使用时经数据目录根 `Workspace::create_directory("assets")` 创建 `<数据目录>/assets`，再调用 `Workspace::open_directory_root` 取得独立根；`AssetPath::parse` 复用 `WorkspacePath::parse`（空串代表根，拒绝绝对路径、`..` 与保留名，失败透传 `workspace.invalid_path`）。根目录用于 `rename_asset` 或 `delete_asset` 时返回 `workspace.protected`。
  2. 实现 `list_assets`：
     - 无查询词时调用 `Workspace::list` 获取直接子项，按 `AssetTypeFilter` 过滤并按 `AssetSort` 排序（目录优先；`Name` 按名称升序，`ModifiedNewest` 经 `stat` 按修改时间降序，`Size` 经 `stat` 按文件字节大小降序且目录无大小，平局按名称升序），单目录最多返回 5000 项并置 `truncated`。
     - 有查询词时调用 `Workspace::list_page` 递归检索（每页至多 50 项、至多扫描 2000 项、最多 64 层，不区分大小写包含匹配），仅返回文件并过滤 `AssetTypeFilter`，游标失效透传 `workspace.stale_cursor`。
  3. 实现 `asset_file_source`：校验目标为普通文件并返回规范绝对路径、大小、MIME 与修改时间（毫秒）。
  4. 实现 `import_assets`：登记任务并在异步任务内逐个把 `sources` 经 `Workspace::import_external`（单文件上限 100 MiB）导入 `directory`；目标同名冲突时自动追加 ` (1)`、` (2)`… 顺延独占创建，绝不覆盖；单项失败记入 `failed` 不中断其余项；取消后保留已导入文件，进度经 `StageCode` `"app.asset_import"` 报告。
  5. 实现 `create_asset_directory`、`rename_asset`（检测目标位于源目录自身子树时返回 `app.asset_move_into_self`，目标已存在透传 `workspace.already_exists`）与 `delete_asset`（文件夹非空须 `recursive == true`，经 `prepare_deletion` + `remove` 执行）。
  6. 实现 `add_asset_to_canvas` 与 `import_files_to_canvas`：要求已打开项目且 `canvas` 属于当前项目；按扩展名与 MIME 归类为图像/音频/视频/文本（其他返回 `app.asset_unsupported_type`），核对对应 `remote-<种类>Node` 可用（否则 `app.node_type_unavailable`）；媒体文件复制到项目 `assets/<节点 ID>/<UUID>.<扩展名>` 并构建 `outputs` 数据，文本文件读取内嵌到 `textSnapshot`；多个文件从 `position` 起每项 X/Y 各错开 32 px，所有成功项以单条 `CanvasCommand::Batch` 提交进入一次撤销；若某项失败则清理该项已复制文件并在 `failed` 中仅记录文件名（非完整路径），全部失败时返回首个错误。
  7. 实现 `save_selection_to_assets`：读取画布选中节点的输出，媒体输出经 `workspace` 复制到素材库，文本输出写为文件；当 `request.output_id` 为 `Some(id)` 时仅导出多输出节点中对应的该输出项（缺失记入 `failed`），为 `None` 时导出所选节点的全部可用输出；单输出用 `request.file_name`，批量按节点 `label` 并以 ` (n)` 顺延独占创建（不覆盖），冲突按单项失败报告。
- **注意事项与陷阱**
  - 素材库所有读写不发布 `AppEvent`（规格明确由 `ui` 操作完成后重新列出）。
  - `rename_asset` 判断子树归属时在大小写不敏感文件系统上须统一大小写比较路径段，防止通过改变大小写绕过 `app.asset_move_into_self`。
  - `add_asset_to_canvas` / `import_files_to_canvas` 在 `CanvasCommand::Batch` 提交失败时必须尽力清理本次已写入项目的媒体文件，避免孤儿文件。
- **日志**　导入任务记录 `logging::info!(task_id = %id, imported, failed, "assets imported")`；创建/移动/删除/存入画布/存入素材库记录 `logging::info!`（仅计数与操作名，不记录完整路径或文件内容）；单项失败在 `warn` 级别仅记 `error.code`。
- **i18n**　不产生 UI 文案。`StageCode`：`"app.asset_import"`。`ui` 本地化码：`app.asset_move_into_self`（`en`: `"Cannot move a folder into itself."`，`zh-CN`: `"不能将文件夹移入其自身子目录。"`）、`app.asset_unsupported_type`（`en`: `"Unsupported file type for canvas."`，`zh-CN`: `"该文件类型无法放入画布。"`）、`app.node_type_unavailable`（`en`: `"Required node type is unavailable."`，`zh-CN`: `"画布缺少承载该文件的节点类型。"`）、`app.no_project`、`app.not_found`、`workspace.invalid_path`、`workspace.protected`、`workspace.stale_cursor`、`workspace.already_exists`。
- **测试**　在 `crates/app/tests/asset_library.rs` 中用临时素材目录（含仿 `master` 多层素材样本）覆盖：
  - `list_assets` 三种排序（`Name`、`ModifiedNewest`、`Size`）、类型筛选、5000 项截断、有查询词分页与游标失效（`workspace.stale_cursor`）。
  - `import_assets` 同名顺延 ` (1)`/` (2)`、超 100 MiB 单项失败不影响其余项、中途取消保留已导入项。
  - `create_asset_directory`、`rename_asset` 移入自身子树返回 `app.asset_move_into_self`、根目录重命名/删除返回 `workspace.protected`、`delete_asset` 递归与非递归规则。
  - `add_asset_to_canvas` 与 `import_files_to_canvas`：图像/音频/视频/文本四类节点类型与 `outputs`/`textSnapshot`、落盘 `assets/<节点 ID>/<UUID>.<扩展名>`、32 px 错开、单条撤销、单项失败清理已复制文件。
  - `save_selection_to_assets`：单项指定文件名、多输出节点通过 `with_output_id` 精确保存指定输出、批量顺延命名、同名冲突不覆盖。
- **完成条件**　`cargo test -p app --locked --test asset_library` 全部通过。

### U8 画布运行编排、报价与费用确认

- **目的**　按连线拓扑顺序编排画布节点生成，提供媒体报价缓存与超额费用审批，并在打开画布时自动恢复未结束的 `data.mediaTask`。
- **前置**　U1 完成。阅读 `master:packages/nodeShared/src/useNodeGeneration.ts`（`useNodeGeneration`）、`master:apps/web/src/lib/mediaCostReminder.ts`（`confirmMediaCost`）、`master:packages/nodes/textNode/src/index.vue`（`generateText`）、`master:apps/server/src/utils/ai/index.ts`、`master:apps/server/src/utils/media/generation.ts`；核对 `crates/providers/src/contracts.rs` 中的 `PriceRequest`、`PriceReference`、`ProviderPrice`、`quote_total`、`TextRequestLimits::node_generation()`、`MediaClient::price`。
- **文件**
  - 修改（填充桩）：`crates/app/src/canvas_run.rs`。
  - 创建：`crates/app/tests/canvas_run.rs`。
- **接口**
  - `AppHandle::run_canvas(&self, canvas: &CanvasId, scope: RunScope) -> Result<TaskHandle<CanvasRunOutput>, AppError>`
  - `AppHandle::node_run_states(&self, canvas: &CanvasId) -> Result<Vec<(NodeId, NodeRunState)>, AppError>`
  - `AppHandle::quote_generation(&self, request: GenerationRequest, fresh: bool) -> Result<TaskHandle<Option<ProviderPrice>>, AppError>`
  - `pub(crate)` 内部协作函数：`cancel_for_canvas`、`cancel_all_for_project`、`resume_pending_node_tasks`。
- **步骤**
  1. 实现 `quote_generation`：从 `GenerationRequest` 构造只含元信息（`mime_type`、`size_bytes`、尺寸/时长等，绝不内联文件字节）的 `PriceRequest`；在 `Shared` 报价缓存（最多 500 项，键含 `provider_id`、`connection_revision`、`model`、`kind`、规范化参数与参考元信息）中检查命中（成功缓存 30 s，失败缓存 5 s，`fresh == true` 跳过缓存）；未命中时登记任务并以 8 s 超时调用 `MediaClient::price`（支持取消与 `#[cfg(feature = "test-support")]` 替身），取消不写入失败缓存。
  2. 实现 `run_canvas` 同步预校验：确认画布属于当前项目；根据 `RunScope`（`Node`、`Downstream`、`All`）收集子图节点并做 Kahn 拓扑排序，检测到环在返回句柄前返回 `app.canvas_cycle`；`RunScope::Node(id)` 目标不可运行（如静态媒体节点、无 `prompt` 或无 `model` 的文本节点、分组/未装配插件节点）返回 `app.node_not_runnable`，已在运行中返回 `app.node_running`；多节点范围内已在运行的节点记为 `NodeRunState::Blocked`。
  3. 实现拓扑执行器：每层至多 4 个节点并发在途（`tokio::sync::Semaphore::new(4)`）；对每个节点收集按 `data.referenceOrder.in` 排序的入边引用（未列入的接在后面，映射为 `{{ref N}}`），校验类型与内容非空（缺失或上游失败/无输出则直接记为 `Failed(app.node_input_missing)` 且阻断下游；上游为 `ResultUnknown` 时下游记为 `Blocked`）；只停止失败/未知节点的下游，其余独立分支继续。
  4. 实现节点执行分支：
     - `remote-textNode`：按 `model` 解析文本模型，校验 `TextRequestLimits::node_generation()`，调用 `TextClient::stream`（或测试替身），流式累积正文，至多每 250 ms 提交一次 `CanvasCommand::PatchNodeData` 更新预览，结束后经 `workspace` 写入 `assets/<节点 ID>/content.md` 并提交最终 `textPath` 后置 `Succeeded`。
     - `remote-imageGenerationNode`、`remote-videoGenerationNode`、`remote-audioGenerationNode`：提交前按供应商串行执行费用确认——从 `SettingsStore` 读取 `["settings", "mediaCostReminders", <provider>]`（兼容顶层 `mediaCostReminders.<provider>` 回退，缺省 `enabled: true, amount: 30.0`），启用时调用 `quote_generation` 并取 `total_amount.or_else(|| providers::quote_total(&price.price, &price.tips))`，当总额严格大于提醒值时经 `register_generation_cost_approval` 登记 `ApprovalRequest::GenerationCost`（多段任务合并总额只问一次）；同一供应商的确认按序排队，每次进入确认前重读最新提醒值；批准后用 `GenerationRequest::with_target(canvas, node)` 调用 `generate`，更新 `data.mediaTask`，等产物落盘挂接并保存后置 `Succeeded`；拒绝或中止置 `Cancelled` 并阻断下游；报价失败或无法解析总额时直接提交不询问。
     - 不可运行节点置 `Skipped`。
  5. 实现状态同步与生命周期：每次节点状态变化更新画布会话内的 `node_run_states` 表并通过 `emit_node_run_progress` 发布 `NodeRunChanged`（仅进度变化走 50 ms 合并）；实现 O(1) `node_run_states`；实现 `cancel_for_canvas`、`cancel_all_for_project`（取消所有在途运行与节点任务）；实现 `resume_pending_node_tasks`（画布打开时扫描 `data.mediaTask` 中未终结或未挂接的任务 ID 并交 `resume_generation`）。
- **注意事项与陷阱**
  - 同一供应商的费用确认必须串行，且第二个确认进入前必须重读 `SettingsStore` 中的 `["settings", "mediaCostReminders", <provider>]`（含顶层回退），保证用户在第一个确认勾选「不再提醒」或修改阈值后立即生效。
  - 取消 `TaskHandle<CanvasRunOutput>` 时必须取消全部未结束的子任务（文本流与媒体等待）与挂起的 `GenerationCost` 审批，并仍向调用方返回 `CanvasRunOutput` 记录各节点最终状态。
  - `TextRequest` 的流式 `PatchNodeData` 节流（250 ms）必须在画布运行取消或流结束时立即冲刷最终写入并清理定时器。
  - 参考媒体传给 `providers` 前必须校验大小 ≤ 100 MiB 且 MIME 与端口类型匹配。
- **日志**　在 `run_canvas` 开启 `task_id` span，记录开始/结束/取消的 `logging::info!`（字段：`task_id`、`node_count`、`succeeded`、`failed`、`cancelled`、`blocked`）；节点失败与报价失败记 `logging::warn!`（字段：`task_id`、`node_id`、`error.code`，不记录提示词或正文）；`quote_generation` 记录缓存命中与耗时（`debug`）。
- **i18n**　不产生 UI 文案。`StageCode`：`"app.canvas_run"`、`"app.media_quote"`。`ui` 本地化码：`app.canvas_cycle`（`en`: `"Canvas connections contain a cycle."`，`zh-CN`: `"画布连线存在环，无法按依赖顺序运行。"`）、`app.node_not_runnable`（`en`: `"This node cannot be run."`，`zh-CN`: `"该节点不可运行或缺少必要配置。"`）、`app.node_running`（`en`: `"This node is already running."`，`zh-CN`: `"该节点已在运行中。"`）、`app.node_input_missing`（`en`: `"Referenced upstream input is missing."`，`zh-CN`: `"引用的上游输入内容为空或不可用。"`）、`app.cancelled`、`app.not_found`。
- **测试**　在 `crates/app/tests/canvas_run.rs` 中用假文本与假媒体供应商覆盖：
  - `Node`/`Downstream`/`All` 三种范围的拓扑顺序、环被拒返回 `app.canvas_cycle`、不可运行与运行中单节点报错（`app.node_not_runnable`、`app.node_running`）、同层并发严格 ≤ 4。
  - 失败与 `ResultUnknown` 只阻断下游不阻断独立分支、上游无输出返回 `app.node_input_missing`、双运行并发不重复提交同一节点、取消运行与关闭画布取消在途节点。
  - `quote_generation` 30 s 成功缓存 / 5 s 失败缓存 / 500 项淘汰 / `fresh: true` 绕过 / 8 s 超时 / 取消不入缓存。
  - `ApprovalRequest::GenerationCost`：低于阈值不询问、报价失败不询问、批准提交、拒绝/中止置 `Cancelled` 并阻断下游、同一供应商顺序确认并采用已更新的新阈值。
  - 文本节点流式写入 `assets/<node>/content.md`、画布重开自动调用 `resume_generation` 恢复未结束 `data.mediaTask`、`node_run_states` 在重订阅后完整恢复。
- **完成条件**　`cargo test -p app --locked --test canvas_run` 全部通过。

### U9 界面测试支撑

- **目的**　在 `test-support` 特性下为 `ui` 集成测试提供无网络、可记录调用、自动隔离临时目录的应用测试支架与脚本化文本/媒体供应商。
- **前置**　U1 完成。核对 [app 模块规格](../modules/app.md#对外提供) 中 `#[cfg(feature = "test-support")] pub mod test_support` 的全部签名，以及 [ui 模块规格](../modules/ui.md#对其他模块的要求) 对测试装配的说明。
- **文件**
  - 修改（填充桩）：`crates/app/src/test_support.rs`。
  - 创建：`crates/app/tests/test_support_smoke.rs`。
- **接口**　`#[cfg(feature = "test-support")] pub mod test_support` 内的 `RecordingPlatformPorts`、`ScriptedTextStep`、`ScriptedTextProvider`、`ScriptedMediaProvider`、`TestAppHarness` 及重导出 `providers::{ProviderError, TextEvent, TextRequest}`（完整签名见 [app 规格](../modules/app.md#对外提供)）。
- **步骤**
  1. 实现 `RecordingPlatformPorts`：以内部 `Arc<Mutex<...>>` 保存预置的 `select_directory`/`select_file`/`select_save_file`/`confirm`/`clipboard` 应答队列或默认值，同时记录每次 `reveal`、`open_url`、`notify`、`confirm`、`clipboard.write_text` 调用参数；`ports(&self) -> PlatformPorts` 构造完整 `PlatformPorts`。
  2. 实现 `ScriptedTextProvider` 与 `ScriptedTextStep`：维护 `VecDeque<ScriptedTextStep>` 响应队列、可配置的 `Vec<DiscoveredModel>` 与已收到 `TextRequest` 记录；供 U1 在 `adapters/model_stream.rs` 与 U4 在 `provider_settings.rs`（`#[cfg(feature = "test-support")]` 下）调用。
  3. 实现 `ScriptedMediaProvider`：实现 `providers::MediaProviderPlugin` trait，按队列返回预置的生成结果/错误、可配置的报价与余额，并记录所有 `MediaRequest`；供 U1 在 `media_generation.rs` 与 U4/U8 的媒体客户端装配下注入。
  4. 实现 `TestAppHarness`：创建独立临时 `data_directory` 与 `installation_directory`（持有 `tempfile::TempDir` 随 `Drop` 清理），构造测试用 `LogConfig` 与 `AppConfig`，启动真实 `App::start`，提供 `handle()`、`data_directory()`、`installation_directory()`、`ports()`、`install_text_provider()`、`install_media_provider()` 与 `shutdown()`。
- **注意事项与陷阱**
  - 整个 `crates/app/src/test_support.rs` 仅在 `#[cfg(feature = "test-support")]` 编译，默认特性编译不得引用其中任何符号或 `tempfile`。
  - `TestAppHarness::start` 必须在有或无既有 Tokio 运行时下均可工作（若调用方已在 Tokio 运行时内，自动复用 `Handle::current()`；不可在 `Drop` 中阻塞 Tokio 工作线程）。
  - 避免在 `test_support.rs` 内使用 `unwrap` 或 `expect`，哪怕它只用于测试支撑——仍作为 `app` 库代码接受 `--deny warnings` 与仓库代码规范检查。
- **日志**　无新增业务日志（复用 `App::start`/`shutdown` 与业务模块既有日志，测试日志写入临时目录的隔离日志目录）。
- **i18n**　无 i18n（测试替身不产出 UI 文本，错误直接返回 `AppError` 或 `ProviderError`）。
- **测试**　在 `crates/app/tests/test_support_smoke.rs`（以 `#![cfg(feature = "test-support")]` 门控）中覆盖：
  - `TestAppHarness::start` 与 `start_with_ports` 启动、创建项目、操作画布与干净 `shutdown`。
  - `RecordingPlatformPorts` 记录 `open_url`、`reveal_project_entry`、`select_save_file` 并返回预置结果。
  - `ScriptedTextProvider` 与 `ScriptedMediaProvider` 注入并记录请求（模型流步进、错误注入、生成/报价/余额脚本化响应）。
- **完成条件**　`cargo test -p app --features test-support --locked --test test_support_smoke` 通过，且 `cargo build -p app --locked`（不启用 `test-support`）编译通过且不链接 `tempfile`。

### U10 项目全文搜索与替换

- **目的**　为文档工作区提供当前项目磁盘文本的字面子串全文搜索（含跳过规则、四项硬上限与部分结果取消）与逐文件修订校验批量替换（含已打开文档会话的串行协调）。
- **前置**　U5 已合入。复用 `documents.rs` 的编解码与文档串行锁接口。阅读 `master:apps/web/src/pages/workspace/panels/document/components/workspaceSearch.vue`（`findMatches`、`search`、`replaceSelected`、`isCanvasText`）与 `master:apps/web/src/pages/workspace/panels/document/index.vue`（`replaceSearchFile`）；核对 [app 规格项目全文搜索与替换](../modules/app.md#项目全文搜索与替换)。
- **文件**
  - 修改（填充桩）：`crates/app/src/text_search.rs`。
  - 创建：`crates/app/tests/text_search.rs`。
- **接口**
  - `AppHandle::search_project_text(&self, request: TextSearchRequest) -> Result<TaskHandle<TextSearchReport>, AppError>`
  - `AppHandle::replace_project_text(&self, request: TextReplaceRequest) -> Result<TaskHandle<TextReplaceReport>, AppError>`
- **步骤**
  1. 在 `search_project_text` 返回句柄前校验应用可用、当前已打开项目（否则 `app.no_project`）及 `request.query` 非空（否则 `app.invalid_search_query`）；登记任务并绑定项目 ID，确保项目切换/关闭自动取消。
  2. 实现广度优先搜索循环：队列初值为 `WorkspacePath::parse("")`，每层经 `Workspace::list` 获取条目并按路径字典序处理；跳过名为 `.agent` 的目录（ASCII 大小写不敏感）；按已知二进制扩展名清单跳过并递增 `skipped_binary`；调用 `Workspace::read_limited(path, 2 * 1024 * 1024, &cancel)`（超限递增 `skipped_large`），用 `documents::decode_text_bytes` 严格解码（含 `\0` 或不支持编码递增 `skipped_binary`）；对 `.json` 文件用 `canvas::is_canvas_header` 与顶层 JSON 检查跳过画布并递增 `skipped_canvas`。
  3. 强制执行四项硬上限：最多列出 1000 目录（`TextSearchLimit::DirectoryCap`）、最多检查 1000 文件（`FileCap`）、累计读取解码文本 ≤ 20 MiB（`BytesCap`）、累计匹配 ≤ 500 处（`MatchCap`）；单文件触达剩余匹配上限时置该文件 `exceeded_cap = true`。
  4. 实现字面子串匹配：区分大小写与 Unicode 大小写折叠两种模式，确保 `match_range` 精准落在原文 UTF-8 字符边界上，计算 1-based `line` 与 `column` 以及前后至多 60 / 100 字符的 `TextMatchSnippet`（不跨换行，去尾部 `\r`，截断处加 `…`）。单目录/单文件 I/O 失败递增 `read_failures` 并仅保留前 5 条 `TextSearchReadError`。取消时停止遍历，任务状态记为 `TaskState::Cancelled`，`TaskHandle::result()` 返回 `Ok(report)` 且 `report.cancelled() == true`。
  5. 实现 `replace_project_text`：返回句柄前校验已打开项目（`app.no_project`）与非空 `query`（`app.invalid_search_query`）；登记任务并按请求顺序逐文件串行处理：
     - 处理前检查取消与项目归属；若已停止，将该文件及剩余全部文件标为 `ReplaceFileOutcome::NotProcessed`、置 `stopped = true`、任务记 `TaskState::Cancelled` 并返回 `Ok(report)`（不回滚已写入文件）。
     - 校验文件非画布 JSON、未标记 `exceeded_cap`、`expected_matches` 非空且区间严格递增不重叠（否则 `ReplaceFileOutcome::Failed(app.replace_mismatch)`）。
     - 若路径匹配已打开文档会话，经 `documents::lock_document_for_replace` 在该文档串行锁内操作。
     - 经 `Workspace::read_limited` 读磁盘快照：文件缺失或修订与 `expected_revision` 不等返回 `SkippedConflict { current_revision }`；解码并验证每个 `expected_match` 区间落在合法 UTF-8 边界且切片等于 `expected_text`（否则 `SkippedMismatch`）；按倒序或分段拼接替换文本，按原 `TextEncoding` 经 `documents::encode_text_bytes` 编码并调用 `Workspace::write_checked`（绑定 `expected_revision` 与 `WorkspaceEntryKey`）；写入冲突返回 `SkippedConflict`，成功返回 `Replaced { count, revision }`，并对匹配的已打开文档调用 `documents::notify_open_document_replaced` 发布 `ExternalChange`。
- **注意事项与陷阱**
  - 不区分大小写匹配时，某些 Unicode 字符（如 `İ`、`ß`）小写折叠后的字节长度与原文不同；必须按字符索引映射回原文精确的 UTF-8 字节区间，绝不能把折叠后字符串的字节偏移直接当原文偏移切片。
  - 搜索单文件若在 20 MiB 累计阈值之后超限，停止遍历且不把该文件纳入 `scanned_files` 或结果列表。
  - 替换单文件进入 `Workspace::write_checked` 后不得在写入中途取消半成品；等该次原子写入收尾后再检查取消标记停止后续文件。
  - 使用 U5 的真实文档会话验证已打开文档的协调路径，U12 再与其他业务模块联调复核。
- **日志**　搜索与替换在 `task_id` span 内记录开始、结束与取消的 `logging::info!`（仅计数、上限类型、耗时与 `stopped`/`cancelled`，绝不记录查询词、替换文本、匹配片段或文件名原文）；单文件读取/替换失败记 `logging::warn!` 仅带 `error.code`。
- **i18n**　不产生 UI 文案。`StageCode`：`"app.text_search"`、`"app.text_replace"`。`ui` 本地化码：`app.no_project`、`app.invalid_search_query`（`en`: `"Search query cannot be empty."`，`zh-CN`: `"搜索文本不能为空。"`）、`app.replace_mismatch`（`en`: `"File cannot be replaced or match range is invalid."`，`zh-CN`: `"该文件不支持替换或匹配范围无效。"`）、`app.cancelled`。
- **测试**　在 `crates/app/tests/text_search.rs` 中覆盖：
  - 字面匹配（含正则元字符 `.*+?[]()` 不当正则解释）、大小写敏感/不敏感（含多字节 UTF-8 与 Unicode 大小写折叠的准确 `line`/`column`/`match_range`/`snippet`）。
  - 跳过 `.agent/`、已知二进制后缀、含 `\0` 文件、非法 UTF-8、超 2 MiB 文件、画布 JSON，断言各类计数准确。
  - 1000 目录 / 1000 文件 / 20 MiB 文本 / 500 匹配四项硬上限、`truncated`、`limit_reached` 与文件级 `exceeded_cap`；读取失败计数与最多保留前 5 条 `read_errors`；取消返回部分结果并置 `cancelled == true` 且任务终态为 `TaskState::Cancelled`。
  - 替换成功保留 UTF-8 BOM、多文件串行替换、修订漂移返回 `SkippedConflict`、文本漂移返回 `SkippedMismatch`、画布 JSON / `exceeded_cap` / 重叠区间返回 `Failed(app.replace_mismatch)`、中途取消不回滚已写文件且剩余文件为 `NotProcessed`。
- **完成条件**　`cargo test -p app --locked --test text_search` 全部通过。

### U11 个性化文档、本地记忆与节点工具权限

- **目的**　实现数据目录下 `AGENTS.md` 与 `memories/memory.md` 的唯一安全读写与删除入口，把 `SkillCatalog` 统一到同一数据源与 `personalization.memoryEnabled` 开关，并在 `ToolProvider` 中按 `agentNodeTools` 过滤节点工具。
- **前置**　U1 完成。阅读 `master:apps/server/src/utils/personalization.ts`（`readDocument`、`saveDocument`、`isMemoryEnabled`、`maxDocumentLength`）、`master:apps/server/src/routes/settings/personalization/{get,save}.ts`、`master:apps/server/src/agent/runtime/resources.ts`（`createAgentResources`）、`master:apps/web/src/components/settings/panels/personalization/index.vue`（`deleteMemory`）、`master:packages/tools/canvas/src/runtime.ts`（`nodeToolPermissionsSchema`、`isNodeToolAllowed`）与 `master:apps/web/src/stores/settings.ts`（`agentNodeTools`）；核对 `crates/app/src/adapters/skill_catalog.rs` 与 `crates/app/src/adapters/tool_provider.rs`。
- **文件**
  - 修改（填充桩）：`crates/app/src/personalization.rs`。
  - 修改：`crates/app/src/adapters/skill_catalog.rs`（改为通过 `personalization` 读取 `<数据目录>/AGENTS.md` 填充 `PromptResources::global_instructions`，按设置路径 `["settings", "personalization", "memoryEnabled"]` 及顶层回退决定是否读取 `<数据目录>/memories/memory.md` 填充 `PromptResources::memory`）。
  - 修改：`crates/app/src/adapters/tool_provider.rs`（基于 U1 注入的 `handle: Weak<Shared>`，实现 `["settings", "agentNodeTools"]` 及顶层回退的解析与节点工具过滤逻辑并接入 `AppToolProvider::tools`）。
  - 创建：`crates/app/tests/personalization.rs`。
- **接口**
  - `AppHandle::personalization_document(&self, target: PersonalizationDocument) -> Result<PersonalizationSnapshot, AppError>`
  - `AppHandle::save_personalization_document(&self, target: PersonalizationDocument, expected: &PersonalizationRevision, text: String) -> Result<PersonalizationSnapshot, AppError>`
  - `AppHandle::delete_local_memory(&self) -> Result<(), AppError>`
  - `pub(crate)` 辅助：`read_personalization_for_prompt`（供 `skill_catalog.rs` 复用）、`is_node_tool_allowed`（供 `tool_provider.rs` 过滤）。
- **步骤**
  1. 在 `crates/app/src/personalization.rs` 映射 `PersonalizationDocument::Agents` → `"AGENTS.md"`、`PersonalizationDocument::Memory` → `"memories/memory.md"`，全部经 `WorkspaceRoot::open(&self.0.data_directory)` 与 `Workspace::new(root)` 读写。
  2. 实现 `personalization_document`：读取前经 `Workspace::read_limited(path, 20_000 * 4 + 3, &cancel)`，不存在时返回 `content = ""`、`exists = false`、`revision = PersonalizationRevision::missing()`；字节超限映射到 `app.document_too_large`，符号链接与非普通文件透传 `workspace.symlink_rejected`/`workspace.unsupported_entry`；严格 `String::from_utf8`（失败返回 `app.invalid_utf8`），剥离前导 `\u{feff}`，校验 `chars().count() <= 20_000`（超限返回 `app.document_too_large`）。
  3. 实现 `save_personalization_document`：在 `Shared` 个性化写锁内串行；先剥离前导 `\u{feff}` 并校验 `chars().count() <= 20_000`（超限返回 `app.document_too_large`）；保存 `Memory` 前经 `Workspace::create_directory("memories")` 确保目录存在（遇符号链接透传 `workspace` 错误）；`expected.file()` 为 `None` 时用 `WriteMode::CreateNew`（已有文件映射为 `app.conflict`），为 `Some(rev)` 时用 `WriteMode::Overwrite { expected: Some(rev.clone()) }`（修订冲突或目标不存在映射为 `app.conflict`）；返回新 `PersonalizationSnapshot`。
  4. 实现 `delete_local_memory`：在个性化写锁内检查 `<数据目录>/memories/memory.md`，不存在则幂等返回 `Ok(())`；存在则校验为普通文件后经 `Workspace::prepare_deletion` + `remove` 删除，`AGENTS.md` 原样保留。
  5. 更新 `crates/app/src/adapters/skill_catalog.rs`：保留项目根 `.agent/AGENTS.md`/`AGENTS.md` → `PromptResources::instructions` 与技能扫描；全局说明统一调用 `personalization` 读取 `<数据目录>/AGENTS.md` → `global_instructions`；读取设置路径 `["settings", "personalization", "memoryEnabled"]`（兼容顶层 `personalization.memoryEnabled` 回退，缺省 `true`），为 `false` 时 `memory = None`，为 `true` 时调用 `personalization` 读取 `<数据目录>/memories/memory.md`（非空白时 `Some(text)`）；任一全局个性化文件校验失败时记录 `logging::warn!`（仅 `error.code`）并省略该项而不中断对话。
  6. 更新 `crates/app/src/adapters/tool_provider.rs`：使用 U1 注入到 `AppToolProvider` 的 `self.handle: Weak<Shared>`（无需修改 `run_admission.rs`）在运行开始收集工具时从 `SettingsStore` 读取设置路径 `["settings", "agentNodeTools"]`（兼容顶层 `agentNodeTools` 回退；`allowImage`/`allowVideo`/`allowAudio` 缺省 `true`；`imageToolNames`/`videoToolNames`/`audioToolNames` 每类最多 100 项，逐项校验匹配 `^[a-z][a-zA-Z0-9]{0,63}$`，超限或非法条目忽略）；对每个候选工具名剥离可选前导 `node:`，按三类开关过滤内置 `generateImage`/`generateVideo`/`generateAudio` 及对应附加列表。
- **注意事项与陷阱**
  - 长度上限是 20 000 个 Unicode 标量值（`chars().count()`），不是字节数；BOM 不计入 20 000 字符上限且保存后不写回 BOM。
  - `["settings", "personalization", "memoryEnabled"]` 设为 `false` 时绝不能删除 `memories/memory.md`，重新开启后原有记忆立即可用。
  - 设置项路径必须是 `["settings", "agentNodeTools"]`（读取时兼容顶层 `agentNodeTools` 回退，与 `master:apps/web/src/stores/settings.ts` 中的存储键一致，不要误用该文件中的计算属性变量名）；若设置对象损坏或某字段类型错误，不得 panic，且已明确设为 `false` 的开关绝不能被放宽。
- **日志**　读取/保存/删除记录 `logging::info!(target = ..., exists, "personalization document updated")`；保存冲突与 `SkillCatalog` 降级记录 `logging::warn!`（仅 `error.code` 与目标类别，绝不记录文档正文、记忆内容或绝对路径）。
- **i18n**　不产生 UI 文案。`ui` 本地化码：`app.document_too_large`（`en`: `"Document exceeds the 20,000-character limit."`，`zh-CN`: `"个性化文档不能超过 20,000 个字符。"`）、`app.conflict`、`app.invalid_utf8`、`workspace.symlink_rejected`、`workspace.unsupported_entry`。
- **测试**　在 `crates/app/tests/personalization.rs` 中覆盖：
  - `AGENTS.md` 与 `memories/memory.md` 缺失视为空（`exists() == false`）、首次保存与二次保存、剥离 UTF-8 BOM、刚好 20 000 个多字节 Unicode 字符成功与 20 001 字符返回 `app.document_too_large`、非法 UTF-8 返回 `app.invalid_utf8`。
  - Unix 下符号链接（`AGENTS.md`、`memories` 目录、`memories/memory.md`）及目录替代文件被拒；缺失哨兵遇外部新建返回 `app.conflict`、过期修订保存返回 `app.conflict` 且不覆盖磁盘内容。
  - `delete_local_memory` 删除记忆后 `AGENTS.md` 完整保留、重复调用幂等返回 `Ok(())`。
  - `SkillCatalog::load` 联动：`AGENTS.md` 填充 `global_instructions`、`memories/memory.md` 填充 `memory`、经 `SettingsPatch::default().with_path(vec!["settings".into(), "personalization".into(), "memoryEnabled".into()], Value::Bool(false))` 关闭后 `memory` 为 `None` 且磁盘文件仍在、损坏文件降级不阻塞。
  - `ToolProvider` 联动：`["settings", "agentNodeTools"]` 缺省放行全部；经 `SettingsPatch::with_path` 关闭 `allowImage`/`allowVideo`/`allowAudio` 分别拦截 `generateImage`/`generateVideo`/`generateAudio`（带或不带 `node:` 前缀）及对应附加名称；兼容顶层 `agentNodeTools` 回退；忽略非法名称与超 100 项的冗余条目。
- **完成条件**　`cargo test -p app --locked --test personalization` 全部通过。

### U12 合并复核与整体验收

- **目的**　将 U2–U11 的变更合并后验证跨模块协同、契约与文档 100% 一致性、依赖边界及无警告构建。
- **前置**　U2–U11 全部完成并通过各自测试。
- **文件**　核对整个 worktree diff，必要时在 `crates/app/tests/` 中补充跨任务联调断言（不修改任何公共契约，除非同步更新 `docs/migration/modules/app.md`）。
- **接口**　无新增公开接口；逐项比对 `crates/app/src/contracts.rs` 与 [app 模块规格](../modules/app.md#契约contracts)。
- **步骤**
  1. 合并 U2–U11 变更，确认无文件冲突且 `crates/app/src/contracts.rs` 与 `docs/migration/modules/app.md` 中的全部重导出、方法签名、枚举变体、构建器、错误码与 `test-support` 模块逐字一致。
  2. 验证跨任务联调场景：
     - U3 + U7：`mention_candidates(MentionScope::Assets { .. })` 与 `resolve_mention(MentionCandidateRef::AssetFile { .. })` 端到端通过。
     - U5 + U10：`replace_project_text` 替换已打开文档（含 UTF-8 BOM 与 UTF-16 LE/BE 编码保留）时走同一串行锁并发布 `ExternalChange`，保护未保存缓冲。
     - U2 + U8：大规模画布运行的进度经 50 ms 合并且 `GenerationCost` 审批走 `pending_approval`/`answer_approval`。
     - U4 + U8 + U9：`TestAppHarness` 注入 `ScriptedTextProvider`/`ScriptedMediaProvider` 端到端跑通 `discover_text_models`、`media_balance`、`quote_generation` 与 `run_canvas`。
  3. 对完整 diff 运行 `code-review-skill` 复核，重点检查锁顺序、非 Tokio 线程调用安全、密钥脱敏、符号链接与路径越界、代码无注释及测试外无 `unwrap`/`panic!`/`unsafe`，修复所有发现项。
  4. 按顺序运行下方**界面支撑整体验收**全部命令，并用 `cargo metadata` 核对 `app` 不含 `gpui`、`ui`、`library/*` 依赖，且默认特性不含 `tempfile`。
- **注意事项与陷阱**
  - 必须同时验证默认特性与 `--features test-support` 两种构建和测试配置，确保特性门控无遗漏。
  - 若发现某项无法在当前变更内修复的能力缺陷，按 `issues/AGENTS.md` 登记到 `issues/`，不在代码或规格中留占位标记。
- **日志**　抽查各新集成测试的日志输出，确认 `info` 及以上级别无密钥、无提示词、无文档正文、无工作区外完整路径。
- **i18n**　核对 `app` 新增的全部 `app.*` 稳定码与 `StageCode` 均已登记在 [app 模块规格事件与错误](../modules/app.md#事件与错误)，并确认无任何硬编码 UI 文案。
- **测试**　运行 `app` 全量单元与集成测试（默认特性与 `--features test-support`）。
- **完成条件**　下方**界面支撑整体验收**全部命令退出码为 0。

### 界面支撑整体验收

```sh
cargo fmt --check
cargo build -p app --locked
cargo build -p app --features test-support --locked
cargo clippy -p app --all-targets --all-features --locked -- --deny warnings
cargo test -p app --locked
cargo test -p app --features test-support --locked
cargo test -p workspace --lib --locked settings::tests
cargo metadata --locked --no-deps --format-version 1
git diff --check
```

全部命令退出码为 0。`app` 的直接工作区依赖仍仅限于业务 crate（`logging`、`types`、`canvas`、`workspace`、`agent`、`providers`、`connectors`），不含 `gpui`、`ui` 或 `library/*`，且默认特性下不引入 `tempfile`。本节验收通过后即可交付 `ui` 实施。

## 10. 媒体与场景装配

`ui` 只经 `AppHandle` 操作授权媒体、离屏场景与白模预演。 [app 模块规格](../modules/app.md) 的「播放器与媒体工具装配」「离屏场景预览与取景」「白模预演会话与画布装配」定义安全、任务与提交边界；类型签名见同一规格的「对外提供」。

| 顺序 | 任务 | 前置 |
|---|---|---|
| 1 | U13 媒体与场景装配脚手架 | U12 |
| 2 | U14 播放器与媒体工具装配 | U13、[media 施工单](media.md) M1–M3 |
| 2 | U15 离屏场景预览与取景 | U13、[scene 施工单](scene.md) S3 |
| 3 | U16 白模预演会话与画布装配 | U13、U14 的媒体引擎配置、[media M4](media.md#m4-白模预演视频编码)、[trumanmap 施工单](trumanmap.md) T1–T4 |

U14 与 U15 各修改自己的文件，可独立合入。U16 无需等待 U15。U13 独占清单、锁文件和共享生命周期接线，按 [联动顺序](README.md#界面) 串行同步根 `Cargo.lock`。本节仅增媒体和场景业务依赖；代码无注释，禁用未列出的新依赖、生产 `unwrap`、`panic!` 与 `unsafe`，不绕过 `workspace` 持久化。UI 消费真实功能以前可通过本节测试装配验证取消和降级。

### U13 媒体与场景装配脚手架

- **目的**　固定已有模块与新的 AppHandle 方法各自的文件归属；集中处理项目、画布、应用关闭时的后台资源释放。
- **前置**　U12 通过。阅读 `crates/app/src/{runtime,startup,project,canvas_slot}.rs` 和 `crates/workspace/src/{private_temporary,files}.rs`。
- **文件**
  - 修改：`crates/app/Cargo.toml`、`Cargo.lock`，声明 `media`、`scene`、`trumanmap` 的 workspace 依赖，以及文件转写装配所需的 `local-models` workspace 依赖。 `trumanmap` 使用不拉取 Bevy 编辑器的库目标。
  - 修改：`crates/app/src/{app,contracts}.rs`，在 `app.rs` 声明装配文件，在 `contracts.rs` 声明白模会话标识、状态及 `AppEvent::TrumanStudioChanged`。其余公开类型由各装配模块提供。
  - 修改：`crates/app/src/{runtime,startup,project,canvas_slot}.rs`，加入三个装配的惰性状态与统一关停接线；不在启动时创建 GPU、打开音频设备或启动编辑器。
  - 创建：`crates/app/src/{media_view,scene_view,truman_studio}.rs`、`crates/app/src/media_scene_files.rs`。前三个文件由对应任务填充，最后一个只由 U13 编辑，复用已授权文件快照、暂存和批次发布，并在该文件内验证私有接口。
- **接口**　U13 声明白模会话标识、状态和事件，U14–U16 负责实际功能与各装配模块的公开类型。U13 的共享函数只在 crate 内暴露。发布目标记录原项目、画布、节点及源文件修订；预览快照无需画布输出目标。
- **步骤**
  1. 声明三个装配为 `pub` 子模块，通过 AppHandle 现有入口调用。脚手架合入时三个模块无需对外导出业务类型；各执行者在自己文件中声明和重导出规格列出的公开类型，保持 `AppHandle` 在 crate 根。子模块最初只声明已存在的 `pub(crate)` 生命周期入口和最小惰性状态，不引用仍在实施的模块类型；不预定义空壳公开帧类型。
  2. 在 `media_scene_files.rs` 通过 `workspace` 读取带目录项键和修订的授权快照。用 `PrivateTemporaryRoot::create_directory` 分配源和输出目录；单次最多一份输入快照在复制中，完成写入后释放读缓冲。分配输出前检查大小和并发预算。分组发布复用 U7 的媒体节点数据映射，驱动同一原画布会话队列；通过独占路径写入媒体后，以一条 `CanvasCommand::Batch` 提交节点。发布前检查权属和源修订，同一会话队列内复核目标身份。失败只回收本任务尚未引用的独占临时文件和产物。
  3. 在画布关闭、重载、项目切换和应用关闭前通知受影响的装配状态，按模块释放会话。凡可能持有磁盘写入的会话，必须等待完成、取消或报告保存失败后再释放租约。取消后在租约与状态表中留下可核对的终态。
- **注意事项与陷阱**　从启动作用域退出并不等于后台 IO 已确认结束。不要全局同步关闭依赖另一个未装配模块的任务。 `file_ops`、会话串行队列、全局状态锁沿用 §9 的顺序。
- **日志**　调试记录授权、暂存和清理的状态与计数；清理失败记录错误码与阶段。禁止记录绝对路径、媒体内容和场景内容。
- **i18n**　无新增文案。返回 `workspace.*`、`app.stale_edit`、`app.cancelled`。
- **测试**　原始文件链接替换、无授权路径、私有暂存、关闭后迟到结果以及批次创建失败清理均在临时目录验证；项目源与全局素材源的关闭范围互不干扰。
- **完成条件**　`cargo build -p app --locked`、`cargo test -p app --lib --locked media_scene_files` 与 `git diff --check` 退出码为 0。

### U14 播放器与媒体工具装配

- **目的**　给 C6 和媒体节点接入真实播放、探测、波形、处理、分析与导出；所有文件按原工作区授权，长任务经现有任务中心。
- **前置**　U13、[media](media.md) M1–M3；复用 U7 的素材/画布映射、U8 的询价及生成、U9 的测试支架。阅读 `master:packages/nodes/frameAnalysisNode/src/resultNodes.ts` 的分组结果和 `master:packages/nodes/videoNode/src/index.vue` 的片段重拍、字幕和导出工具。核对 [播放器与媒体工具装配](../modules/app.md#播放器与媒体工具装配)。
- **文件**
  - 修改：`crates/app/src/media_view.rs`，实现本任务方法、播放器租约、领域类型重导出与仅 `test-support` 下的测试替身装配。
  - 创建：`crates/app/tests/media_view.rs`，使用同一 AppHandle 真正走授权与提交。
- **接口**　`open_media_player`、`media_probe`、`media_waveform`、`start_media_operation` 和对应 app 契约。测试替身由 `TestAppHarness::install_media_view_fake(&self, fake: Arc<MediaViewFake>)` 注入本实例；`MediaViewFake::new()` 创建独立假设备，`push_playback(&self, snapshot: PlayerSnapshot)` 和 `push_operation(&self, output: Result<MediaOperationOutput, AppError>)` 提供脚本样本，`take_calls(&self) -> Vec<MediaViewCall>` 核对实际控制、取消和释放。
- **步骤**
  1. 解析输入并调用 U13 暂存路径或经验证的 bytes；`MediaInput::NodeOutput` 用绑定的输出 ID 和同版本节点数据，禁止从 UI 接受原始 URL。按 [media 播放契约](../modules/media.md#播放) 校验播放器参数、状态与 FFmpeg 兼容路径。句柄持有暂存，关闭后撤销订阅与播放器控制，再释放暂存占用。
  2. 复用 U13 当前会话检查，转发探测、波形和类型化操作。媒体工具结果文件名只接受相对单段，由 `workspace` 验证普通文件和格式；来源必须经 U13 授权，字幕是多源操作。长操作用分配的 `TaskId` 映射进度、取消与终态，将已经授权的输出批量发布到 `with_canvas_target` 的原画布。
  3. 帧分析基于开始时选定的输出类型生成报告及所需产物，再按旧版每 12 场景分组发布。AI 辅助沿用已选文本供应商，失败时保留本地报告与错误状态。上限错误、来源失效与用户取消不触发模型调用。
  4. 转写调用已装配的本地模型，保留语言参数与原节点，在目标画布生成文本节点。无模型的环境验证可恢复的不可用响应，有安装的环境须验收真实文件转写。重拍复用 `GenerationRequest::with_target`、询价、费用确认与结果未知链路；绑定用户确认的源和输出，不重放提交。
  5. 让配置完成的 `MediaEngine` 由 `app` 持有，供 U16 复用 FFmpeg 发现与模式设置；预演视频编码接线归 U16。
- **注意事项与陷阱**　切关注的播放器无需结束用户独立启动的媒体工具任务；项目或画布失效后不能再提交任何结果。系统 FFmpeg 已可用时，能力无需依赖 UI-24 的设置界面。
- **日志**　用 `task_id`、操作种类、帧/产物计数、稳定码和阶段追踪；不记录源文件路径、字幕、文本提示或模型密钥。
- **i18n**　稳定码与阶段由 [media](../modules/media.md#事件与错误)、[本地模型](../modules/local-models.md#事件与错误) 与既有生成状态定义；新增 app 语境走 `app.stale_edit`、`app.cancelled` 或 `app.capability_unavailable`。
- **测试**　覆盖播放状态、慢消费者与迟到帧、快照临时文件释放、兼容预览后取消、字幕路径越界、源修订改变拒绝导出、按原节点一次提交、FFmpeg 缺失与可用、转写未就绪、重拍未经批准无提交。
- **完成条件**　`cargo test -p app --features test-support --test media_view --locked` 和 `cargo build -p app --locked` 退出码为 0；真实模块入口另按 media 施工单跑受控 FFmpeg 和音频设备样本。

### U15 离屏场景预览与取景

- **目的**　桥接 `scene` 的 CPU RGBA 预览，并把真正取景结果写入原画布；不依赖白模预演窗口。
- **前置**　U13、[scene](scene.md) S3；阅读 `master:packages/nodes/imageNode/src/usePanoramaCapture.ts` 的取景布局和 [app 槽位约定](../modules/app.md#运行时与画布槽位)。
- **文件**
  - 修改：`crates/app/src/scene_view.rs`，实现离屏设备惰性装配、带范围的请求、取景发布和测试替身。
  - 创建：`crates/app/tests/scene_view.rs`，验证 GPU 可用性与真实提交边界。
- **接口**　`render_scene_preview`、`start_scene_capture` 和对应 app 契约。测试替身由 `TestAppHarness::install_scene_view_fake(&self, fake: Arc<SceneViewFake>)` 注入；`SceneViewFake::new()`、`push_preview(&self, result: Result<PreviewFrame, AppError>)`、`push_capture(&self, result: Result<Vec<Vec<u8>>, AppError>)`、`take_calls(&self) -> Vec<SceneViewCall>`。
- **步骤**
  1. 在 `Shared` 的惰性场景状态中创建一次 `scene::SceneContext`。在 Tokio 上解析原画布、节点以及输入；全景图从该节点经白名单图像路径读取，再调用 `PanoramaRenderer::set_image`。使用 app 暂存边界限制文件读入，按 scene 模块限制解码尺寸。打光与多角度使用场景模块规范化参数。
  2. 将真实渲染器输出的 `PreviewFrame` 直接返回给仍处于原画布的请求。提前取消和并发预算拒绝只产生稳定错误和相应事件；不把过期渲染放进下一项目。
  3. 让取景任务调用 `scene` 的 `capture`，遵守布局、视角顺序和返回 PNG 数量。重新验证帧输出、原路径和修订，沿用 U13 的批量发布，将图片放在原节点附近并向下避让。返回创建的节点 ID。
- **注意事项与陷阱**　像素数据不转进全局事件，避免广播占满。项目切换不能等待 GPU 读回完成才释放调用方；设备端恢复资源由 scene 管理。
- **日志**　用请求尺寸、耗时、后台结果和稳定码；不记录文件名、图像内容、场景内容。
- **i18n**　来自 [scene](../modules/scene.md#事件与错误) 及 `app.stale_edit`，由 UI 本地化。
- **测试**　使用假帧验证有效结果、队列满、取消和切项目后迟到结果；验证真实 U13 发布不写错画布、输出 PNG 失败后只清理本任务文件。
- **完成条件**　`cargo test -p app --features test-support --test scene_view --locked` 和 `cargo build -p app --locked` 退出码为 0。

### U16 白模预演会话与画布装配

- **目的**　围绕伴随 Bevy 编辑器交付首页入口、场景跟踪、保存、生成、关闭与导出。
- **前置**　U13、U14 的媒体引擎配置、[media M4](media.md#m4-白模预演视频编码)、[trumanmap](trumanmap.md) T1–T4；阅读 `master:apps/web/src/pages/home/pages/trumanMap/index.vue` 的 `createScene`、`renameScene`、`generate` 及 `master:packages/nodes/trumanMap/src/index.vue` 的 `sceneFilePath`、`writeSceneText` 和 `exportCanvas`。
- **文件**
  - 修改：`crates/app/src/truman_studio.rs`，实现受限伴随进程配置、会话登记、保存/Agent/媒体编码端口、既有列表适配和测试替身。
  - 创建：`crates/app/tests/truman_studio.rs`，用脚本化伴随进程与临时目录验收。
- **接口**　`truman_scenes`、`truman_cover`、`create_truman_scene`、`rename_truman_scene`、`forget_truman_scene`、`open_truman_studio`、`close_truman_studio`、`truman_studio_state`、`start_truman_export` 及对应 app 契约。测试装配 `TestAppHarness::install_truman_studio_fake(&self, fake: Arc<TrumanStudioFake>)` 提供受控伴随进程；`TrumanStudioFake::new()`、`push_event(&self, event: TrumanStudioFakeEvent)`、`take_calls(&self) -> Vec<TrumanStudioCall>`。
- **步骤**
  1. 复用 `ProjectRegistry::scenes`、`register_scene`、`rename_scene`、`forget_scene` 管理登记。新建时获取已授权空目录的编辑租约，写入旧名 `白模预演.json` 并登记；打开既有则验证目录与文件，不建立伪新场景。重命名和移除不会改动源目录。经现有授权读取固定 320×180 PNG 封面；缺封面时返回 `None`。
  2. 使用先验校验的安装根固定路径，调用 `trumanmap::Studio::run`。按编辑会话绑定 scope，提供 `SceneStorage`、`AssistantPort` 和 `VideoExporter`。输入文件、Agent 消息、临时媒体都先经 app 授权；管道消息不能选择工作区路径或程序。
  3. 采用 `master` 场景路径、复制快照和恢复字段。先按修订写素材与场景，再通过原画布会话写入引用；处理退出和重试时重新校验目标修订。若关闭需要保存，等待同一会话保存结果；明确取消退出时不释放任何仍活动的编辑状态。
  4. 接入生成的文案、比例、时长和附件校验，使用真实 Agent 端口；无供应商或失败时保留已创建的场景以供继续编辑。复用 U14 的媒体引擎配置，适配 `trumanmap::VideoExporter` 到 M4 的 `MediaEngine::encode_rgba_video`，按序转发共享帧。只有生产者明确成功时才向编码器结束输入，通过校验后保存到一次性 `SaveTarget` 或绑定原画布中，开启时筛除不存在的节点类型。导出画布时不使用当前焦点或当前活跃画布推断目标。
  5. 提交会话状态后发出 `TrumanStudioChanged`，暴露按 ID 同步读取。伴随程序主动关闭、取消关闭和崩溃均进入相应终态或返回 `Ready`。缺失、GPU 不可用或崩溃按稳定能力码降级。由 app 关闭 stdin 和进程句柄并有界等待；相关项目退出前回收工作和暂存。
- **注意事项与陷阱**　关闭/崩溃不同于删除；保存和导出都不得改动旧引用或跨项目写入。保证伴随程序生命周期与 workspace 原租约相交，拒绝“重新启动后重放之前写入”。
- **日志**　记录会话 ID、任务 ID、生命周期阶段、结果数量和错误码；不记录对白、剧本、提示词、参考图片内容或绝对路径。
- **i18n**　由 [trumanmap 稳定错误码](../modules/trumanmap.md#事件与错误) 及现有 app/Agent 码映射。
- **测试**　覆盖空/非空/失效目录、打开旧场景与引用、移除登记保留文件、重复打开复用会话、取消关闭保留编辑、跨项目迟到事件拒绝、保存故障、进程崩溃回收、先提交状态再发事件、订阅恢复后读取会话终态、文件导出、预演编码进度与取消、批量原画布发布。
- **完成条件**　`cargo test -p app --features test-support --test truman_studio --locked` 和 `cargo build -p app --locked` 退出码为 0；与 [TrumanMap T1](trumanmap.md) 的真实三平台记录核对窗口和回收。

### 媒体与场景装配验收

```sh
cargo build -p app --locked
cargo clippy -p app --all-targets --all-features --locked -- --deny warnings
cargo test -p app --locked
cargo test -p app --features test-support --locked
cargo metadata --locked --no-deps --format-version 1
cargo fmt --check
git diff --check
```

命令返回 0。默认和测试特性保持独立，`app` 只引入列出的业务依赖。没有白模预演伴随程序的安装仍可播放媒体与显示离屏场景；没有 GPU 的环境可以继续播放或处理媒体。真实环境验收分别见对应模块的施工单。
