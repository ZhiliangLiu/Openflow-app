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
