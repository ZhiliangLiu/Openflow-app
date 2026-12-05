# `app`

> 优先级：P0（首条保存链路）、P1（任务）　负责 agent：未分配　类型：业务 crate（组合根）　位置：`crates/app/`

## 职责

组合根，无 GPUI：持有应用状态，装配全部业务模块，实现各模块定义的端口，编排跨模块流程，向 `ui` 暴露**一个**面向界面的 API。可无界面做集成测试。

- **启动与关闭**：初始化 `logging`，打开 `workspace`，构造各模块并注入端口适配器；关闭时按顺序停止任务、保存、`logging` 最后停止。
- **项目与画布会话**：打开与关闭项目，管理已打开画布的 `CanvasSession`，保存、冲突检测、未保存内容保护。
- **端口适配**：把一个模块的需求接到另一个模块（见下表）。
- **流程编排**：生成媒体（`providers` → `workspace` → `canvas`）、Agent 工具（`agent` → `canvas`/`workspace`/`media`/`connectors`）、导入导出、文档保存、插件安装。
- **任务中心**：所有长任务（`TaskEvent`）的登记、进度汇总、取消、结果交付，提供可重新读取的任务和待处理交互状态。
- **设置**：读写全局与项目设置，向各模块分发配置变化。
- **界面面向的 API**：`AppHandle`，方法为命令与查询，事件为 `AppEvent`；不含任何 GPUI 类型。

首批交付只装配 `logging`、`types`、`workspace` 和 `canvas`，完成无界面的项目与画布保存链路。文件管理、任务、可恢复副本及其业务适配按后续批次交付。

## master 参考

`app` 迁移分布在桌面壳、服务与前端状态中的业务编排。路径相对仓库根目录，用 `git show master:<路径>` 查看。

| 路径 | 内容 | 保留 | 丢弃 |
|---|---|---|---|
| `apps/web/src/pages/workspace/panels/canvas/index.vue`、`apps/web/src/pages/workspace/panels/canvas/canvasHost.vue` | `saveCanvas`、`scheduleCanvasSave`、`flushCanvasSave`、`flushSave`、`ensureCanvas`、`performFileAction`、`checkNodeResources` | 保存尾沿防抖 500 ms，按序写入，旧快照完成不能清除新编辑。已开启画布保留到离开项目。重命名、移动和删除时协调保存，活动任务或撤销历史仍持有的素材路径不得移动。 | Vue 生命周期和响应式状态 |
| `apps/web/src/pages/workspace/index.vue`、`apps/server/src/routes/workspaces/files/write.ts` | `flushSave`、离开项目守卫、写入请求的 `expectedRevision` | 切换前完成在途写入，失败保留当前编辑。原生画布保存也使用内容修订比较。 | Vue 路由守卫和 HTTP 外壳 |
| `apps/server/src/utils/workspace/files.ts`、`apps/web/src/pages/workspace/panels/canvas/canvasFiles.ts` | `removeWorkspaceFile`、`hasCanvasFile`、`findRemainingCanvas`、`copyCanvasFiles` | 项目至少保留一个画布，排除 `assets`、`.agent` 和正在删除的路径，保存文件副本前复制并更新素材引用。 | HTTP 文件接口 |
| `apps/web/src/stores/workspace.ts`、`apps/web/src/stores/settings.ts` | `useWorkspaceStore`、`settingsStorage` | 恢复 `settings.stores["openflow.projectList"]` 的最近项目与场景，更新一项时保留其他设置。 | Pinia 和网页缓存 |
| `apps/server/src/agent/bridge/canvas.ts`、`apps/server/src/agent/bridge/question.ts` | `createCanvasContext`、`finishCanvasCall`、`createQuestionContext`、`answerQuestion` | 工具参数和调用归属，提问可挂起、验证答案、恢复或取消。回复只完成所属项目中的活动提问。 | HTTP 传输 |
| `apps/server/src/utils/media/tasks.ts`、`apps/web/src/pages/workspace/panels/canvas/useMediaToolResults.ts` | `start`、`status`、`cancel`、`wait`、`getSnapshot` | 同任务状态可按 ID 查询。媒体结果在完成并可用于画布前不进入正常画布快照。保留可恢复任务语义，详见 [providers](providers.md)。 | HTTP 轮询和旧服务端计费封装 |
| `apps/desktop/src/index.ts`、`apps/desktop/src/connection.ts`、`apps/desktop/src/protocol.ts` | `dataDirectory`、`createDesktopConnection`、`parseInstallUrl` | 开发模式使用仓库 `data/`。在应用生命周期挂接自动化调度，保留安装链接队列和确认语义。 | Electrobun、WebView 和本地监听端口 |

## 边界（不做什么）

- **不绘制、不持有窗口与视图状态**：`ui` 做。`app` 不依赖 `gpui`。
- **不实现业务算法**：画布规则、供应商协议、Agent 循环、转码都在各自 crate；`app` 只装配与编排。
- **不直接写磁盘**：用户数据写入全部经 `workspace`。
- **不做 UI 文案**：只发类型化事件与错误，`ui` 本地化。
- **界面业务入口**通过 `AppHandle` 提供，视图需要的业务数据类型由 `app` 重导出。

## 允许的依赖

首批内部依赖为 `logging`、`types`、`workspace` 和 `canvas`，异步运行使用 Tokio。后续允许依赖全部业务 crate（`types`、`logging`、`canvas`、`workspace`、`agent`、`providers`、`media`、`local-models`、`text`、`connectors`、`plugins`、`scene`、`trumanmap`）。其中 `scene` 提供离屏渲染能力，`trumanmap` 提供场景接口和消费方端口。`app` 的依赖图与 GPUI、`ui` 和通用控件包隔离。第三方依赖如下。

| 用途 | 选型 | 说明 |
|---|---|---|
| 异步 | `tokio` | 任务运行时 |
| 事件通道 | `tokio::sync`（`mpsc`、`broadcast`、`watch`） | 向 `ui` 推送 |
| 序列化 | `serde`、`serde_json` | 需要落盘的恢复记录与旧设置值 |
| 错误 | `types` 的 `AppError` | 公共 API 直接返回，不再另定义错误类型 |
| 文件变更 | [workspace](workspace.md) 提供的通知 | 外部变更提示，保存仍校验内容修订号 |

## 设计

### 装配图

```
ui ──AppHandle(命令/查询)──▶ app ──▶ canvas / workspace / providers / agent / media / ...
ui ◀─AppEvent(事件流)──────── app ◀── 任务事件、端口回调
```

### 端口适配表

| 端口（定义于） | 作用 | `app` 的适配实现 |
|---|---|---|
| `CanvasTool`（Agent 的 `Tool` trait，`agent`） | Agent 读写画布 | 把参数转为 `CanvasCommand`/`CanvasQuery`，提供 `CanvasQueryContext` 所需的选区、项目画布列表和可用节点类型。编辑进入同一撤销栈，工具列表及权限由 `app` 提供 |
| `WorkspaceTool`、`MediaTool`、`ConnectorTool`、`PluginTool` | Agent 读写素材、调用媒体、联网、插件工具 | 各自包装，权限与确认由 `app` 决定 |
| `SessionStore`、`SkillCatalog`、`TeamCatalog`、`AutomationStore`、`Clock`、`QuestionSink`（`agent`） | 会话持久化、技能、团队、时间、向用户提问 | 项目会话经 `workspace` 读写 `.agent/`。自动化配置和认领状态用数据目录的 `agentAutomations.json`，调度占用该目录的进程级独占租约。登记提问后再通知 `ui` 并等待回答 |
| `MediaProviderPlugin`、`TaskCheckpointSink`（`providers`） | 插件供应商、任务断点 | `plugins` 的 provider 世界；每个 `TaskId` 的检查点经 `workspace` 原子写入，失败回传给提供方，进程内保留已观察到的远端 ID |
| `ModelStore`（`local-models`） | 模型文件存取 | 经 `workspace` 的数据目录 |
| `HostServices`、`PluginStorage`（`plugins`） | 插件宿主能力与存储 | 经 `workspace`、`connectors` |
| `ApprovalPrompt`（`connectors`） | 启动外部程序、导航等确认 | 登记待处理审批和所属对象，再通知 `ui`。只有当前有效请求可以决议 |
| `SceneStorage`、`AssistantPort`、`VideoExporter`（`trumanmap`） | 场景落盘、AI 布景、视频导出 | 经 `workspace` 先保存场景和素材，再更新画布引用。保存失败保留旧引用和原件。助手和导出使用 `agent`、`media` |
| 场景预览（`scene`） | 预览渲染与合成 | `app` 将尺寸和相机输入交给 `scene` 的离屏渲染器，并把预览帧交给 `ui` 合成。详见 [scene](scene.md)。 |
| 插件界面（`plugins`） | 声明式描述与交互 | `app` 向 `ui` 交付声明式界面树和更新，将界面事件转交插件宿主。详见 [plugins](plugins.md)。 |

适配器写在 `crates/app/src/adapters/` 内，每个端口一个文件；它们是 `app` 最需要集成测试的部分。

### 项目打开与锁

`app` 从平台取得固定的当前用户私有锁目录，位置独立于 `OPENFLOW_DATA_DIR`。首批 macOS 使用 `~/Library/Application Support/Openflow Locks/projects`。后续 Windows 使用 `%LOCALAPPDATA%/Openflow/locks/projects`，Linux 使用 `~/.local/state/openflow/locks/projects`。这些目录不随项目或数据目录迁移。所选项目须在安装目录之外。打开根后先比较它与当前项目的文件系统身份。身份相同则复用当前会话及其租约，否则调用 `WorkspaceRoot::try_lock_editing`，成功后才登记项目并启动监听。其他实例占用同一项目时返回 `workspace.project_in_use`，项目列表与当前会话保持原状。不同项目可由不同进程编辑。切换或关闭时暂停接收当前项目的编辑，等待已派发写入并立即保存剩余修改。保存或登记失败时仍持有项目会话、撤销栈和编辑租约，恢复接收命令并允许重试。关闭成功后停止监听并释放租约。显式关闭清除当前项目登记并保留最近列表，应用退出保留当前登记供下次启动。

### 保存与冲突

打开时用 `Workspace::read` 获取同一快照的规范相对路径、目录项键、字节和磁盘内容修订号 `FileRevision`，解析成 `CanvasSession`，由会话维护独立递增的编辑修订号。保存队列以读取快照的 `WorkspaceEntryKey` 为键。文件系统等价路径共用同一会话和队列，多个画布之间可并行。用会话编辑修订号是否变化判断命令是否产生持久化改动。

1. 编辑后设为未保存，500 ms 尾沿防抖合并快照；手动保存、项目切换和正常关闭跳过防抖。后续接入节点级保存时，先等节点级保存。写入进行时，只保留最新待保存内容。已派发的写入由应用等待结果，调用方停止等待不会中断发布。
2. 队首写入使用本文件最新的**已知磁盘内容修订号**作为 `WriteMode::Overwrite.expected`，并绑定快照所含的**编辑修订号**与会话身份。后续写入以之前成功发布所得的磁盘修订号继续，未完成或失败的写入不更新基准。`Workspace::write_checked` 同时校验最初打开时的目录项键，由 `workspace` 在写入许可内比较修订并发布。外部程序在最终比较与发布之间修改文件的窗口见 [workspace](workspace.md#验收与测试)。
3. 写入成功后更新磁盘基准并调用同一会话的 `mark_saved(edit_revision)`；当前编辑修订号相同才清除未保存状态。有新编辑或会话已替换时保留当前未保存状态。写入失败保留编辑和错误。冲突时暂停该文件的自动覆盖，等待用户处置。
4. 重新载入绑定明确确认时的编辑修订号，读取并验证新内容，再复核编辑修订号。成功后用新 ID 代替原会话并发布 `CanvasReloaded`。另存使用 `CreateNew`，原画布仍标记未保存。经确认的覆盖只使用用户确认时已观察的磁盘修订号重新比较，期间再变更则再次返回冲突。若用户确认重建已移走的目标，只允许独占发布，新出现的文件仍受保护。

`Workspace::watch` 通知单一路径变更或要求重扫。针对当前项目的已打开文件，在其保存队列之后重读并比较内容修订号。重扫时检查所有已打开文件。项目文件列表随文件管理批次接入。与已知磁盘基准相同的修订号包括本次应用已提交的保存，清除旧提示并避免生成新提示。修订号不同或目标缺失时记录外部变更并发布 `ExternalChange`。读取失败发布 `CanvasCheckFailed`，未验证的通知不更新保存基准。丢弃来自已关闭或已替换项目的通知。已打开的缓冲由用户决定是否重载，未保存编辑按同一冲突规则保护。

监听不可用或流结束时在能力快照中登记 `app.workspace_watcher_unavailable` 并发布 `CapabilityUnavailable`。保存仍比较内容修订号。普通 IO 错误保留编辑，并支持手动重试。定时任务、立即请求和已提交快照均不得跨已关闭项目写入。

### 项目文件操作

- `CanvasId` 是进程内打开实例的标识，项目切换、关闭或画布重载后，旧标识不能指向新的会话。相对路径通过 `CanvasView::path` 读取。路径经 `WorkspacePath` 校验后才进行 IO，文件系统等价路径共用一个打开实例。画布内节点 ID 的兼容规则见 [canvas](canvas.md#文档模型)。
- 重命名、移动或删除涉及打开的画布时暂停相关保存队列，完成文件操作前等待进行中的写入。成功后用实际目标路径和目录项键更新会话索引，或取消待保存快照。失败保留会话与未保存内容，按仍存在的路径恢复保存能力。保留旧版素材保护，活动节点和撤销历史里仍持有的相交素材路径不得移动。普通画布切换保留已打开会话及后台任务。
- 先通过 `Workspace::prepare_deletion` 记录待确认目标的身份和范围。用户确认后把 `DeletionTarget` 转成一次性 `DeletionApproval`，在项目级独占操作中重新检查目标并执行删除。扫描目标及项目余下路径，两处都跳过 `assets` 和 `.agent`（目录名大小写不敏感），且剩余路径排除待删目标子树。按 [canvas](canvas.md#校验) 确认可打开的画布后才计入保留数，只剩损坏文件时拒绝删掉最后一份可打开画布。读取失败导致无法确认时暂停删除并报告。与可能移除剩余画布的应用内文件操作共享此协调；确认删除成功后注销该会话和待保存快照，避免后台重建文件。删除只影响批准目标，保留其素材。具体文件操作由 `Workspace::remove` 执行。
- `app` 保存仅当前进程最新的节点剪贴板快照及源项目身份。令牌完全匹配才读取快照，再检查节点插件可用性和 [canvas](canvas.md#剪贴板) 所述跨项目限制，成功时提交一条粘贴命令。令牌文本本身不授权读文件。
- 复制节点时，按选区读取可访问的正文并给 `ClipboardPayload::copy` 提供可内嵌的正文快照。复制画布时，向 `CanvasDocument::copy_with_remap` 提供新节点 ID 以及经过 `workspace` 校验的自有素材目录和正文路径映射。先发布副本所需的素材，再独占发布画布。部分失败报告已发布内容。
- 清理素材前收集当前项目所有画布及已打开会话的 `retained_nodes`，计算未引用的自有目录候选。扫描不完整时跳过清理。对候选重新验证归属并经逐次确认后按文件删除流程执行。
- 画布排版先取 `CanvasDocument::arrangement_input`，后台计算与开始时的会话身份和编辑修订号绑定。回到会话队列核对身份，再通过 `CanvasCommand::Arrange` 校验修订号并提交一次结构编辑。过期结果丢弃并返回 `canvas.stale_arrangement`。
- 项目包下载沿用 [workspace 的旧版参考](workspace.md#master-参考) 所列 HTTPS、包大小和期限约束。将包交给 `Workspace::stage_project_archive`，经暂存视图读出大小不超过 20 MiB、后缀为 `.json` 的候选，跳过路径中含 `assets` 目录段的文件，均按 ASCII 大小写不敏感比较，至少一份通过 `CanvasDocument::parse` 才调用 `StagedProject::publish`。未通过时调用 `StagedProject::discard` 并返回 `app.invalid_project_archive`；清理失败记录结构化警告，保留验证错误。验证过程中取消时同样显式清理。发布成功后才打开并登记目标项目。

### 任务中心

调用方提供的 `TaskId` 由 `app` 分配或从已验证的检查点恢复，在分发前登记。模块提供 ID 时，`app` 在第一次轮询其事件流前登记。任务表保存最新进度、取消请求、恢复状态及终态摘要，终态在当前应用进程内仍可按 ID 查询。成功结果的大块字节由负责模块或工作区承载，任务表只保留摘要或引用。关闭视图或订阅只解除观察。一次执行只提交一次终态，取消与已确定结果的竞争按 [任务协议](types.md#任务协议) 处理。

提问和审批包含所属项目、任务或会话及本次请求 ID，先写入待处理表再发事件。用户有效回应、所属操作取消或结束时原子移除对应条目，过期、重复或不属于当前操作的回应返回类型化错误。项目切换和应用退出使所属审批失效。重启后恢复工作若仍需审批，应产生新请求。

`AppHandle::subscribe` 在一次状态读取中取得快照、游标和后续事件订阅。每条更新先提交状态再发布递增序号。通道满导致丢失事件时向该订阅者返回 `ResyncRequired`，调用方重新取得快照与新订阅，再消费严格晚于快照游标的事件。终态、审批和提问的正确性来自可重取的状态，进度或流式增量可以丢失。重新订阅后所需的画布或会话详情使用各自的当前快照。

### 媒体恢复

`app` 将同一个 `TaskId` 传给 `MediaClient::generate` 或 `resume`，通过 `TaskCheckpointSink` 等待提交意图和检查点落盘。只有明确允许的情况下采用供应商的幂等重试。接单后若检查点写入失败，保留已观察到的远端 ID 供本次运行继续查询。重启只使用已持久化的远端 ID 或其他可核实的记录，校验和复用已经保存的产物。`TaskEvent::ResultUnknown` 表示本地已结束等待且远端结果待查，保持检查点并提供查询或手动处置。仅取消本地等待不能将这类任务显示为已撤销。详见 [providers](providers.md)。

供应商完成仅表示产物已交给 `app`。媒体产物经 `workspace` 落盘。`app` 使用同一任务 ID 记录预定路径、校验信息与已完成的写入。恢复时查验目标是否已有匹配产物，冲突不覆盖。文件完整后更新画布节点并确认保存，再发布应用任务的成功终态。文件已发布但画布更新失败时保留产物，恢复只补做附加与保存。场景保存同样先发布场景与素材，再改画布引用。

### 生命周期

首批启动打开安装目录并取得用户锁目录，初始化进程级日志，读取全局设置并恢复上次活动项目。插件扫描与其业务装配在对应批次接入。自动化调度仅由持有数据目录租约的实例启动，按 [agent](agent.md) 的契约持久化认领后才能派发，重启复查未完成的认领，不重新执行结果未知的操作。

关闭时先停止接收新工作，停止调度并取消可取消的活动任务。限时等待终态和检查点，尚待确认的付费结果保留检查点并在下次启动恢复。首批遇到保存失败时返回错误并保留会话，调用方可处置后重试。未保存内容的恢复副本由后续批次实现。关闭业务模块之后在后台有界 `flush` 日志，按 [logging](logging.md) 的结果区分完整写入、降级和超时，再释放日志 guard。

### 降级与失败

项目监听、启动时恢复上次项目或读取设置失败，通过 `CapabilityUnavailable` 降级，并保留在当前能力快照中。日志初始化失败会阻止启动。`workspace` 无法打开项目时保留无项目状态并提示原因。设置缺失以初始值正常启动。设置损坏显示 `workspace.settings_corrupt`，原件留在原路径，应用可用临时默认设置运行并暂停持久化。权限和其他读取失败分别显示其 IO 错误，等恢复后重开。全局设置和项目登记的更新经 [workspace](workspace.md#设置文件与项目列表) 合并保存。

## 契约（Contracts）

接口覆盖旧项目保存和任务交付链路。

### 对外提供

首批项目与画布接口如下。数据目录和安装目录由启动方提供，平台私有锁目录由应用在启动时取得。每个进程初始化一次日志和应用。项目须在安装目录之外。

```rust
pub struct AppConfig { }
impl AppConfig {
    pub fn new(data_directory: PathBuf, installation_directory: PathBuf, log_config: LogConfig) -> Self;
}

#[derive(Default)]
#[non_exhaustive]
pub struct PlatformPorts { }

pub struct ProjectLocation { }
impl ProjectLocation {
    pub fn new(directory: PathBuf) -> Self;
}

pub struct App { }
impl App {
    pub async fn start(config: AppConfig, ports: PlatformPorts) -> Result<App, AppError>;
    pub fn handle(&self) -> AppHandle;
    pub async fn shutdown(&mut self) -> Result<FlushOutcome, AppError>;
}

#[derive(Clone)]
pub struct AppHandle { }
impl AppHandle {
    pub async fn open_project(&self, location: ProjectLocation) -> Result<ProjectSummary, AppError>;
    pub async fn close_project(&self) -> Result<(), AppError>;
    pub async fn list_projects(&self) -> Result<Vec<ProjectSummary>, AppError>;
    pub async fn open_canvas(&self, path: &WorkspacePath) -> Result<CanvasView, AppError>;
    pub fn canvas_view(&self, canvas: &CanvasId) -> Result<CanvasView, AppError>;
    pub async fn apply_canvas(&self, canvas: &CanvasId, command: CanvasCommand) -> Result<CanvasChange, AppError>;
    pub async fn undo(&self, canvas: &CanvasId) -> Result<Option<CanvasChange>, AppError>;
    pub async fn redo(&self, canvas: &CanvasId) -> Result<Option<CanvasChange>, AppError>;
    pub async fn save_canvas(&self, canvas: &CanvasId, resolution: Option<SaveResolution>) -> Result<(), AppError>;
    pub fn subscribe(&self) -> (AppSnapshot, AppEvents);
}

pub struct ProjectSummary { }
impl ProjectSummary {
    pub fn directory(&self) -> &Path;
    pub fn name(&self) -> &str;
}

pub struct CanvasId { }
pub struct CanvasView { }
impl CanvasView {
    pub fn id(&self) -> &CanvasId;
    pub fn path(&self) -> &WorkspacePath;
    pub fn document(&self) -> &CanvasDocument;
    pub fn edit_revision(&self) -> u64;
    pub fn can_undo(&self) -> bool;
    pub fn can_redo(&self) -> bool;
}

#[non_exhaustive]
pub enum SaveResolution {
    Reload { edit_revision: u64 },
    SaveCopy(WorkspacePath),
    Overwrite { observed_revision: Option<FileRevision> },
}

pub struct CanvasSaveState { }
impl CanvasSaveState {
    pub fn canvas(&self) -> &CanvasId;
    pub fn is_modified(&self) -> bool;
    pub fn save_error(&self) -> Option<&AppError>;
    pub fn external_change(&self) -> Option<&ExternalFileChange>;
}

pub struct AppSnapshot { }
impl AppSnapshot {
    pub fn sequence(&self) -> u64;
    pub fn project(&self) -> Option<&ProjectSummary>;
    pub fn canvases(&self) -> &[CanvasSaveState];
    pub fn unavailable_capabilities(&self) -> &[AppError];
}

pub struct AppEvents { }
impl AppEvents {
    pub async fn next(&mut self) -> Option<AppEventDelivery>;
}

#[non_exhaustive]
pub enum AppEventDelivery {
    Event { sequence: u64, event: AppEvent },
    ResyncRequired,
}

#[non_exhaustive]
pub enum AppEvent {
    ProjectChanged(Option<ProjectSummary>),
    CanvasOpened { canvas: CanvasId },
    CanvasChanged { canvas: CanvasId, change: CanvasChange },
    CanvasDirty { canvas: CanvasId, dirty: bool },
    CanvasReloaded { previous: CanvasId, canvas: CanvasId },
    SaveFailed { canvas: CanvasId, error: AppError },
    SaveSucceeded { canvas: CanvasId },
    CanvasCheckFailed { canvas: CanvasId, error: AppError },
    ExternalChange { path: WorkspacePath, change: Option<ExternalFileChange> },
    CapabilityUnavailable(AppError),
}

#[non_exhaustive]
pub enum ExternalFileChange {
    Modified { revision: FileRevision },
    Removed,
}
```

普通保存传入 `None`。调用方从 `CanvasSaveState::external_change` 读取已核实的磁盘修订或缺失状态，通过 `save_error` 读取最近失败。无项目或会话已结束时返回稳定错误，未产生修改的命令不安排保存。订阅落后时重新订阅，再用 `canvas_view` 取得当前文档。首批快照的 `unavailable_capabilities` 提供带稳定码的 `AppError`。

后续批次目标接口如下，随各自能力接入。

```rust
impl AppHandle {
    pub async fn delete_project_entry(&self, path: &WorkspacePath, recursive: bool) -> Result<(), AppError>;
    pub async fn copy_canvas_nodes(&self, canvas: &CanvasId, selection: &[NodeId]) -> Result<(), AppError>;
    pub async fn paste_canvas_nodes(&self, canvas: &CanvasId, token: &str, position: Point) -> Result<CanvasChange, AppError>;

    pub fn generate(&self, request: GenerationRequest) -> Result<TaskHandle<GenerationOutput>, AppError>;
    pub fn resume_generation(&self, task: &TaskId) -> Result<TaskHandle<GenerationOutput>, AppError>;
    pub fn send_agent_message(&self, request: AgentMessage) -> Result<TaskHandle<AgentOutput>, AppError>;
    pub fn task(&self, task: &TaskId) -> Option<TaskSnapshot>;
    pub fn cancel(&self, task: &TaskId) -> Result<(), AppError>;
    pub fn answer_question(&self, id: QuestionId, answer: QuestionAnswer) -> Result<(), AppError>;
    pub fn answer_approval(&self, id: ApprovalId, decision: ApprovalDecision) -> Result<(), AppError>;

    pub async fn settings(&self) -> Result<Settings, AppError>;
    pub async fn update_settings(&self, patch: SettingsPatch) -> Result<Settings, AppError>;
    pub fn logs(&self) -> LogsHandle;
}

impl AppSnapshot {
    pub fn tasks(&self) -> &[TaskSnapshot];
    pub fn pending_questions(&self) -> &[PendingQuestion];
    pub fn pending_approvals(&self) -> &[PendingApproval];
}

pub struct TaskSnapshot { }
impl TaskSnapshot {
    pub fn id(&self) -> &TaskId;
    pub fn progress(&self) -> Option<&TaskProgress>;
    pub fn cancellation_requested(&self) -> bool;
    pub fn state(&self) -> &TaskState;
}

#[non_exhaustive]
pub enum TaskState {
    Queued,
    Running,
    Succeeded,
    Failed(AppError),
    Cancelled,
    Interrupted,
    ResultUnknown(AppError),
}
```

`AppEvent` 随后增加任务、Agent、待处理交互和设置事件。

- `TaskSnapshot` 提供最新进度、取消状态和终态摘要。`Failed` 与 `ResultUnknown` 携带 `AppError`。`PendingQuestion` 和 `PendingApproval` 提供请求 ID、所属对象及表单或审批内容。`CanvasSaveState` 提供画布 ID、当前编辑是否未保存、最近保存错误及已核实的外部变更。变更事件中 `None` 表示此前的变更提示已清除，重订阅可从快照读取最新状态。
- `resume_generation` 按既有任务 ID 查询、校验产物或恢复附加。并发请求共享已运行的恢复任务。无恢复证据时返回 `app.task_not_resumable`，保留结果未知状态。
- `AppEvents::next` 返回 `None` 表示订阅已结束。`ResyncRequired` 后停止交付旧订阅中的增量。恢复流程由 `ui` 重新调用 `subscribe`，用新快照更新界面。
- `SaveResolution::Overwrite` 的 `None` 只表示用户确认时目标缺失，提交仍使用独占新建。实时变更导致挂起冲突失效时返回新的冲突。
- 其余方法按对应业务契约补全。旧版业务映射的未验证项见待定问题。
- `PlatformPorts` 是 `ui`/平台提供的最小端口（对话框、通知、剪贴板），用于让 `app` 保持无 GPUI；测试用假实现。
- `AppError` 是 [types](types.md) 的通用错误。业务 crate 的类型化错误由各自 crate 实现 `From` 转换；`logging` 的 `LogError` 由 `app` 用普通函数转换，保留稳定码并把原因链记为 `causes`；`app` 自己的失败使用 `app.*` 码。`ui` 按码本地化。

### 需要的端口

首批无需平台回调，`PlatformPorts` 为空类型。后续使用 `PlatformPorts`（`Dialogs`：选择文件夹与文件、保存与操作确认；`Notifications`：系统通知；`ClipboardAccess`），由 `ui` 实现。其余端口由 `app` 自己适配，见上表。

### 事件与错误

| 稳定码 | 含义 |
|---|---|
| `app.no_project`、`app.not_found` | 操作需要已打开的项目或对象已不存在 |
| `app.stale_edit`、`app.canvas_already_open` | 已确认重载后发生了新编辑，或重载将重复打开同一目录项 |
| `app.conflict` | 保存冲突，`CanvasSaveState::external_change` 提供已核实的磁盘修订或缺失状态 |
| `app.lock_directory_unavailable`、`app.project_in_installation` | 无法确定当前用户的固定锁目录，或候选项目位于应用安装目录内 |
| `app.logging_unavailable`、`app.worker_failed` | 日志初始化失败，或受应用所有的异步任务未能完成 |
| `app.workspace_watcher_unavailable` | 项目文件变更监听不可用，保留手动重载和保存冲突检查 |
| `app.invalid_project_archive` | 项目包没有可打开的画布 |
| `workspace.project_in_use` | 另一 Openflow 进程正在编辑同一项目 |
| `app.last_canvas` | 删除将移除项目最后一个可打开的画布 |
| `app.clipboard_expired`、`app.clipboard_project_mismatch` | 令牌已经失效，或快照仍引用另一项目的文件 |
| `app.task_not_found`、`app.task_not_resumable`、`app.request_expired` | 任务不存在、缺少安全恢复所需证据，或提问与审批已结束、重复应答 |
| `app.capability_unavailable`、`app.shutdown_in_progress` | 能力不可用，或应用已停止接收新命令 |
| `workspace.settings_corrupt`、`workspace.permission_denied`、`workspace.io` | 设置内容损坏、无权限、其他 IO 错误分别提示 |
| `providers.result_unknown` | 请求可能已经提交，需核对远端结果 |
| `workspace.*`、`canvas.*`、`providers.*`、`agent.*` 等 | 模块错误透传稳定码及原因链 |

`TaskHandle` 提供任务 ID、取消和 `result().await`。调用方可以随时由 `AppHandle::task` 读取最新任务状态。取消已终结的已知任务是幂等操作。输入无效的审批和提问应答保持请求挂起并返回类型化错误。审批超时与撤销是否可重试由对应操作判定。

### 数据格式

画布、设置、会话和自动化采用对应模块的格式。`app` 还持久化媒体检查点、产物引用和未保存内容的恢复副本，格式单独版本化并经 `workspace` 写入。持久化的终态带 `AppError` 时同时记录终态时间（UTC Unix 微秒），因为 `AppError` 不带时间，日志只保留 7 天。首批沿用画布 JSON 与旧设置登记格式。画布会话 ID、应用事件和订阅游标仅在当前进程内有效。任务摘要和待处理审批随对应业务启用，也按当前进程管理。启动从检查点、自动化记录及会话 JSONL 重建可恢复状态。

### 并发与线程

`AppHandle` 可克隆且为 `Send + Sync`，方法不阻塞 GPUI 线程。画布命令按会话处理，磁盘写入按文件串行，保护最后画布的文件操作按项目串行。有界事件通道服务视图增量，快照读取和注册订阅与状态提交共用顺序。应用状态锁在 IO、用户确认或模块调用前释放，保存队列和文件操作许可贯穿各自的异步流程。

### 稳定性

`AppHandle` 方法只增不改。公开事件及处置枚举为 `#[non_exhaustive]`。

## 对其他模块的要求

- 各业务模块把端口定义在自己的 `contracts.rs` 并写出假实现；`app` 的适配器单测使用这些假实现。
- `ui` 只通过 `AppHandle`/`AppEvent` 访问业务；不得直接构造业务模块对象。
- 日志：启动与关闭各阶段、端口适配器的错误（在处理处记录一次）、任务生命周期（`info`）、保存冲突（`warn`）。跨模块 span 携带适用且能通过白名单的 `task_id`、`session_id`。应用进程的 `run_id` 由 `logging` 附加。 [标识符与错误的日志规则](types.md#对其他模块的要求)
- i18n：`app` 不产生文字；`AppError` 码与 `AppEvent` 中的状态由 `ui` 映射到键。

## 验收与测试

首批覆盖旧项目与设置、保存顺序与冲突、项目锁与监听、关闭失败后重试、订阅恢复和依赖边界。文件系统验收使用 macOS 默认大小写不敏感的 APFS。其他行为随对应批次加入验收。

验收项如下，运行 `cargo test -p app`。使用模块假实现、临时目录和 `master` 版本生成的脱敏项目副本。用虚拟时钟和受控完成顺序验证竞争条件。

| 场景 | 验收 |
|---|---|
| 打开、编辑、撤销、保存、重开 | 旧项目和设置可原地打开，节点 ID、坐标、端口、素材引用及未知设置键保留。覆盖当前项目、项目列表与场景列表的迁移。 |
| 保存顺序与冲突 | 499 ms 未写入，最后一次编辑后 500 ms 提交。保存期间编辑或撤销，旧提交只能更新磁盘修订号。后续快照使用新基准；同路径别名共用保存队列。注入写入错误、外部修改与移动。验证重开、独占另存、确认覆盖、覆盖前的二次修改及关闭失败后的编辑和租约保留。恢复副本随其实现验收。 |
| 项目锁与监听 | 同一根的别名不能绕过跨进程编辑锁。另一个项目可打开，原进程退出后可重试。覆盖自己的保存、外部替换和删除、重扫、监听中断及旧项目迟到事件。 |
| 项目包 | 无有效画布时目标不出现。覆盖取消、损坏候选、同名目标竞争、有效旧包完整发布及发布后登记。 |
| 文件操作 | 同时删除两个画布只能成功一次。覆盖递归删除、忽略素材和会话目录、候选损坏或不可读、批准已过期以及删后仍有待保存快照。移动活动或撤销历史中使用的素材被拒。 |
| 剪贴板 | 最新令牌、过期令牌、旧运行时令牌。同项目保留相对引用，跨项目仅允许无工作区文件引用的快照。验证节点插件不可用、复制正文快照且拒绝粘贴时画布不变。 |
| 设置恢复 | 文件缺失可启动，损坏、权限失败和其他 IO 失败分别可见。失败时原件完整，无自动覆盖和落盘临时默认值。 |
| 任务与审批 | 用模块返回 ID 的假实现验证首次轮询前已登记。排队取消仅发布一次 `Cancelled`；取消分别与已确定的成功、失败竞争时保留原结果。发布者可持续写入，有界订阅变慢返回 `ResyncRequired`。重取当前游标时同时见到最新进度、待处理审批和已完成任务。另覆盖订阅交界、重复回答、切换项目和关闭视图。 |
| 媒体与场景恢复 | 假供应商模拟发送后超时、5xx 和检查点写失败，保留结果未知状态，除供应商明确支持的幂等重试外，不自动重复提交。重启优先复用远端 ID 和已校验产物。场景和媒体先写文件后改引用，注入局部失败后恢复接续。 |
| 启动与退出 | 模块失败可降级。调度实例独占、认领落盘后派发，强制退出重开不会重放结果未知的自动化。日志最后有界刷盘并报告降级或超时。 |
| 依赖边界 | 用 `cargo metadata --locked --no-deps` 核对 `app` 的直接依赖。验证不含 `gpui`、`ui`、`library/*`。 |

对话框、通知和 `openflow://` 协议注册在 [ui](ui.md) 与平台层验收。

## 待定问题

- **旧路由清单与映射表**：需要通读 `apps/server/src/routes/` 逐条整理；首批以本规格已列出的项目、保存和设置路径为对照，其余路由在对应接口交付前梳理。
- **未保存内容的恢复副本**位置与格式：属于用户数据，写入须经 `workspace`；建议放项目的 `.openflow/recovery/`（待所有者确认目录约定）。
- **协议链接 `openflow://`**：安装链接的排队与确认在 `app`，注册在平台层（`ui`）；Windows 注册表与 macOS Info.plist 的分工。
- **TrumanMap 与主应用的装配方式**见 [TrumanMap 窗口方案](trumanmap.md#进程与窗口)。
