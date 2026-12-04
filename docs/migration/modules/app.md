# `app`

> 状态：契约草案　优先级：P1　负责 agent：未分配　类型：业务 crate（组合根）　位置：`crates/app/`

## 职责

组合根，无 GPUI：持有应用状态，装配全部业务模块，实现各模块定义的端口，编排跨模块流程，向 `ui` 暴露**一个**面向界面的 API。可无界面做集成测试。

- **启动与关闭**：初始化 `logging`，打开 `workspace`，构造各模块并注入端口适配器；关闭时按顺序停止任务、保存、`logging` 最后停止。
- **项目与画布会话**：打开与关闭项目，管理已打开画布的 `CanvasSession`，保存、冲突检测、未保存内容保护。
- **端口适配**：把一个模块的需求接到另一个模块（见下表）。
- **流程编排**：生成媒体（`providers` → `workspace` → `canvas`）、Agent 工具（`agent` → `canvas`/`workspace`/`media`/`connectors`）、导入导出、文档保存、插件安装。
- **任务中心**：所有长任务（`TaskEvent`）的登记、进度汇总、取消、结果交付；界面只订阅。
- **设置**：读写全局与项目设置，向各模块分发配置变化。
- **界面面向的 API**：`AppHandle`，方法为命令与查询，事件为 `AppEvent`；不含任何 GPUI 类型。

## master 参考

`app` 没有单一的旧模块；它取代 Express 路由层之上的**业务编排**。路径相对仓库根目录，用 `git show master:<路径>` 查看。HTTP 外壳（`apps/server/src/app.ts`、`core.ts`、`router.ts`、`routes/` 的路由包装）不迁移。

| 路径 | 内容 | 保留 | 丢弃 |
|---|---|---|---|
| `apps/server/src/routes/**` 背后的业务逻辑、`apps/server/src/utils/**`（项目、素材、画布、设置、插件、自动化） | 每条旧路由的真正行为：参数校验、顺序、错误、副作用 | **每条路由的业务行为**，作为 `AppHandle` 方法与验收来源；先列出路由清单，逐条映射到方法或标记不迁移 | 路径、中间件、鉴权、多租户 |
| `apps/server/src/agent/bridge/canvas.ts`、`question.ts`、`agent/index.ts`、`agent/assets.ts` | Agent 与画布、提问的桥：工具调用转画布操作、`askUser` 的挂起与回答 | 工具集合与参数（见 `agent` 与 `canvas`），提问的挂起与恢复语义 | HTTP 与事件流传输 |
| `apps/web/src/stores/workspace.ts`、`settings.ts`、`developer.ts`、`hello.ts` | 前端的工作区、设置、开发者状态 | 状态的含义与默认值；"已打开的画布保留到退出工作区"的策略（见 `canvasHost.vue`） | Pinia 与响应式细节 |
| `apps/web/src/pages/workspace/canvasFile.ts`、`panels/canvas/canvasFiles.ts`、`canvasQueries.ts`、`useMediaToolResults.ts`、`canvasDrop.ts` | 画布文件的读写、重命名与移动（包含撤销历史并保守合并大小写；节点资源仍被运行时持有时拒绝移动）、查询、媒体工具结果落到画布、拖放导入 | 全部规则 | Vue 组合式函数 |
| `apps/desktop/src/index.ts`、`bootstrap.ts`、`connection.ts`、`protocol.ts`、`saveFile.ts`、`windowAppearance.ts`、`windowsNotification.ts`、`linuxLauncher.ts` | 桌面壳：窗口、菜单、`openflow://` 协议（安装链接排队：运行时准备窗口收到的链接在主进程接管后交回同一队列）、开发模式使用仓库根 `data/`、系统通知、保存对话框 | 协议处理与安装队列的语义、开发模式数据目录规则、单实例行为 | Electrobun 与 WebView 相关 |
| `apps/server/src/utils/multiTenant/` 等 | 多租户 | 不迁移 | 全部 |

## 边界（不做什么）

- **不绘制、不持有窗口与视图状态**：`ui` 做。`app` 不依赖 `gpui`。
- **不实现业务算法**：画布规则、供应商协议、Agent 循环、转码都在各自 crate；`app` 只装配与编排。
- **不直接写磁盘**：用户数据写入全部经 `workspace`。
- **不做 UI 文案**：只发类型化事件与错误，`ui` 本地化。
- **不暴露模块内部类型给界面**：`ui` 只依赖 `app` 的公开面（以及 `app` 重导出的数据类型）。
- 注意：规则 2 允许 `app` 与 `ui` 依赖业务 crate；为保持 `ui` 薄，`ui` 通过 `app` 重导出使用数据类型。

## 允许的依赖

内部：全部业务 crate（`types`、`logging`、`canvas`、`workspace`、`agent`、`providers`、`media`、`local-models`、`text`、`connectors`、`plugins`、`scene`、`trumanmap`）。`trumanmap` 与 `scene` 的渲染部分只在 `ui` 使用，`app` 只依赖其数据与端口类型；不依赖 `ui`、`library/node-graph`、`library/rich-text`。第三方：

| 用途 | 选型 | 说明 |
|---|---|---|
| 异步 | `tokio` | 任务运行时 |
| 事件通道 | `tokio::sync`（`mpsc`、`broadcast`、`watch`） | 向 `ui` 推送 |
| 序列化 | `serde`、`serde_json` | 命令与事件 |
| 错误 | `thiserror` | `AppError` |
| 文件监听 | `notify` | 外部修改检测（经 `workspace`） |

## 设计

### 装配图

```
ui ──AppHandle(命令/查询)──▶ app ──▶ canvas / workspace / providers / agent / media / ...
ui ◀─AppEvent(事件流)──────── app ◀── 任务事件、端口回调
```

### 端口适配表

| 端口（定义于） | 作用 | `app` 的适配实现 |
|---|---|---|
| `CanvasTool`（Agent 的 `Tool` trait，`agent`） | Agent 读写画布 | 把参数转为 `CanvasCommand`/`CanvasQuery`，对当前 `CanvasSession` 应用，落入同一撤销栈 |
| `WorkspaceTool`、`MediaTool`、`ConnectorTool`、`PluginTool` | Agent 读写素材、调用媒体、联网、插件工具 | 各自包装，权限与确认由 `app` 决定 |
| `SessionStore`、`SkillCatalog`、`TeamCatalog`、`Clock`、`QuestionSink`（`agent`） | 会话持久化、技能、团队、时间、向用户提问 | 经 `workspace` 读写 `.agent/`；提问转为 `AppEvent::Question` 并等待 `ui` 回答 |
| `MediaProviderPlugin`、`TaskCheckpointSink`（`providers`） | 插件供应商、任务断点 | `plugins` 的 provider 世界；检查点经 `workspace` 写入 |
| `ModelStore`（`local-models`） | 模型文件存取 | 经 `workspace` 的数据目录 |
| `HostServices`、`PluginStorage`（`plugins`） | 插件宿主能力与存储 | 经 `workspace`、`connectors` |
| `ApprovalPrompt`（`connectors`） | 启动外部程序、导航等确认 | 转为 `AppEvent::Approval`，等待 `ui` |
| `SceneStorage`、`AssistantPort`、`VideoExporter`（`trumanmap`） | 场景落盘、AI 布景、视频导出 | `workspace`、`agent`、`media` |
| `SceneContext`（`scene`） | GPU 设备 | 由 `ui` 提供，`app` 不涉及 |

适配器写在 `crates/app/src/adapters/` 内，每个端口一个文件；它们是 `app` 最需要集成测试的部分。

### 保存与冲突

保存流程：`ui` 调用 `save(canvas_id)` → `app` 取 `CanvasSession` 序列化的字节与打开时的修订号 → `workspace` 原子写入并校验修订号 → 成功后标记干净；冲突或失败时**保留未保存内容**，返回 `AppError`，`ui` 提示（重新读取、另存、覆盖三选一，覆盖需用户确认）。自动保存同理，间隔与旧版一致（读 `canvasHost.vue` 后补全）。

### 任务中心

每个长任务（生成、转码、安装模型、导出）都有 `TaskId`；`app` 汇总 `TaskEvent`，维护"进行中"列表，支持取消与重试；关闭应用时询问是否取消进行中的任务；崩溃后恢复使用 `TaskCheckpointSink` 记录的断点（供应商任务）。

### 生命周期

启动：`logging` → 全局设置 → `workspace` → 各模块 → 插件扫描 → 恢复上次项目 → 通知 `ui`。关闭：停止接受命令 → 取消任务并等待（限时）→ 保存未保存内容的恢复副本 → 关闭模块 → `logging` 关闭（≤3s）。

### 降级与失败

模块初始化失败不拖垮应用：对应能力标记为不可用（`AppEvent::CapabilityUnavailable`），其余继续；`workspace` 失败则进入"无项目"状态；日志初始化失败回退到控制台。

## 契约（Contracts）

状态：**草案，未冻结**。`AppHandle` 的方法随各模块契约冻结后逐一补全，下面是骨架。

### 对外提供

```rust
pub struct App { }
impl App {
    pub async fn start(config: AppConfig, ports: PlatformPorts) -> Result<(App, AppEvents), AppError>;
    pub fn handle(&self) -> AppHandle;
    pub async fn shutdown(self) -> Result<(), AppError>;
}

#[derive(Clone)]
pub struct AppHandle { }
impl AppHandle {
    pub async fn open_project(&self, location: ProjectLocation) -> Result<ProjectSummary, AppError>;
    pub async fn close_project(&self) -> Result<(), AppError>;
    pub async fn list_projects(&self) -> Result<Vec<ProjectSummary>, AppError>;
    pub async fn open_canvas(&self, path: &WorkspacePath) -> Result<CanvasView, AppError>;
    pub async fn apply_canvas(&self, canvas: &CanvasId, command: CanvasCommand) -> Result<CanvasChange, AppError>;
    pub async fn save_canvas(&self, canvas: &CanvasId, resolution: Option<SaveResolution>) -> Result<(), AppError>;
    pub async fn undo(&self, canvas: &CanvasId) -> Result<Option<CanvasChange>, AppError>;
    pub async fn redo(&self, canvas: &CanvasId) -> Result<Option<CanvasChange>, AppError>;

    pub fn generate(&self, request: GenerationRequest) -> TaskHandle<GenerationOutput>;
    pub fn send_agent_message(&self, request: AgentMessage) -> TaskHandle<AgentOutput>;
    pub fn cancel(&self, task: &TaskId);
    pub fn answer_question(&self, id: QuestionId, answer: QuestionAnswer);
    pub fn answer_approval(&self, id: ApprovalId, decision: ApprovalDecision);

    pub async fn settings(&self) -> Result<Settings, AppError>;
    pub async fn update_settings(&self, patch: SettingsPatch) -> Result<Settings, AppError>;

    pub fn logs(&self) -> LogsHandle;
}

pub struct AppEvents { }
impl AppEvents { pub async fn next(&mut self) -> Option<AppEvent>; }

#[non_exhaustive]
pub enum AppEvent {
    ProjectChanged(ProjectSummary),
    CanvasChanged { canvas: CanvasId, change: CanvasChange },
    CanvasDirty { canvas: CanvasId, dirty: bool },
    SaveFailed { canvas: CanvasId, error: AppError },
    Task { id: TaskId, event: TaskEventSummary },
    Agent { session: SessionId, event: AgentEvent },
    Question { id: QuestionId, question: Question },
    Approval { id: ApprovalId, request: ApprovalRequest },
    ExternalChange { path: WorkspacePath },
    CapabilityUnavailable { capability: Capability, reason: AppError },
    SettingsChanged(Settings),
}

pub struct PlatformPorts { pub dialogs: Arc<dyn Dialogs>, pub notifications: Arc<dyn Notifications>, pub clipboard: Arc<dyn ClipboardAccess> }
```

- 完整方法列表由"旧路由清单 → `AppHandle` 方法"表驱动；每条路由要么有对应方法，要么在本文标注不迁移与原因。该表在读完 `routes/` 后写入（见待定问题）。
- `PlatformPorts` 是 `ui`/平台提供的最小端口（对话框、通知、剪贴板），用于让 `app` 保持无 GPUI；测试用假实现。
- `AppError` 是各模块错误的包装（保留稳定码与原因链），`ui` 按码本地化。

### 需要的端口

仅 `PlatformPorts`（`Dialogs`：选择文件夹与文件、保存对话框；`Notifications`：系统通知；`ClipboardAccess`），由 `ui` 实现。其余端口由 `app` 自己适配，见上表。

### 事件与错误

`AppError`（稳定码，嵌套模块码）：`app.no_project`、`app.not_found`、`app.conflict`（保存冲突，携带 `SaveConflict` 数据）、`app.capability_unavailable`、`app.task_not_found`、`app.shutdown_in_progress`、以及透传的 `workspace.*`、`canvas.*`、`providers.*`、`agent.*` 等。`TaskHandle` 提供事件流、`cancel()`、`result().await`。

### 数据格式

`app` 不引入新格式。它读写的格式属各模块（画布、设置、`.agent/` 会话等）；本模块新增的只有"未保存内容的恢复副本"，位置与格式待定（见待定问题）。

### 并发与线程

`AppHandle` 可克隆、`Send + Sync`，方法在 `tokio` 运行时执行，不阻塞调用线程；画布命令按画布串行；事件通道有界（慢订阅者丢弃中间态事件，保留终态，并以 `warn` 记录）；`app` 内部锁不跨 `await`。

### 稳定性

`AppHandle` 方法只增不改；`AppEvent`、`AppConfig` 为 `#[non_exhaustive]`。

## 对其他模块的要求

- 各业务模块把端口定义在自己的 `contracts.rs` 并写出假实现；`app` 的适配器单测使用这些假实现。
- `ui` 只通过 `AppHandle`/`AppEvent` 访问业务；不得直接构造业务模块对象。
- 日志：启动与关闭各阶段、端口适配器的错误（在**处理处**记录一次）、任务生命周期（`info`）、保存冲突（`warn`）；跨模块 span 带 `task_id`、`session_id`、`run_id`；不记录用户内容。
- i18n：`app` 不产生文字；`AppError` 码与 `AppEvent` 中的状态由 `ui` 映射到键。

## 验收与测试

`cargo test -p app`，全部使用各模块的假实现与临时目录，不触碰真实用户数据与网络：

- **启动与关闭**：正常、某模块初始化失败降级、关闭时有未完成任务（取消并等待、限时）、日志最后关闭。
- **保存**：成功、冲突（三种处理）、磁盘失败后保留未保存内容、自动保存、关闭前恢复副本。
- **旧项目**：用 master 的真实项目样本（脱敏）`open_project` → `open_canvas` → 不改动保存，字节与 master 保存结果一致或仅差已记录的规范化。
- **端口适配**：Agent 的画布工具对画布的修改进入同一撤销栈并产生 `CanvasChanged`；`askUser` 的挂起与回答；`ApprovalPrompt`；插件供应商接入。
- **生成流程**：假 `providers` 返回结果 → 文件经 `workspace` 落盘 → 画布节点更新；取消；失败不留半成品。
- **任务中心**：进度汇总、取消、重试、崩溃后恢复断点。
- **事件**：慢订阅者不阻塞，终态事件不丢。
- **隔离**：依赖图符合规则（`cargo metadata` 检查：`app` 不依赖 `gpui`、`ui`、`library/*`）。
- 平台相关（对话框、通知、`openflow://` 协议）在 `ui` 与平台层验证，`app` 内用假端口。

## 待定问题

- **旧路由清单与映射表**：需要通读 `apps/server/src/routes/` 逐条整理；这是 `AppHandle` 契约的前置，冻结前必须完成。
- **未保存内容的恢复副本**位置与格式：属于用户数据，写入须经 `workspace`；建议放项目的 `.openflow/recovery/`（待所有者确认目录约定）。
- **自动保存间隔与合并策略**：读 `canvasHost.vue` 后确定。
- **协议链接 `openflow://`**：安装链接的排队与确认在 `app`，注册在平台层（`ui`）；Windows 注册表与 macOS Info.plist 的分工。
- **单实例与多开**：旧版单机多开最多尝试 32 个相邻端口（针对入站服务，已不迁移）；新版应用本身是否限制单实例由所有者决定。
- **`trumanmap` 作为独立进程时与 `app` 的通信**：见 `trumanmap.md`。
