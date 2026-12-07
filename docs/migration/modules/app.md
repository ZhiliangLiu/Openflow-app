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
| `apps/web/src/pages/home/index.vue`、`apps/web/src/stores/workspace.ts` | `createProject`、`openProject(path, previousDirectory)`、`removeProject`、`pendingAgentMessage` | 选择空文件夹新建并独占写入 `画布1.json`（空画布 `{"openflowCanvas":true,"nodes":[],"edges":[],"viewport":{"x":0,"y":0,"zoom":1}}`）；带提示词的入口要求文件夹为空；文件夹丢失时重选并替换最近列表中的原项；从最近列表移除项目；提示词与附件作为待发送消息带入新项目。 | Pinia、路由与加载动画 |
| `apps/web/src/pages/workspace/index.vue` | `onBeforeRouteLeave`、`saveBusy` | 画布操作未完成时拒绝离开；保存失败时由用户选择留下或丢弃未保存修改后离开。 | Vue 路由守卫 |
| `apps/server/src/routes/workspaces/{check,clone}.ts`、`routes/workspaces/files/{export,reveal,link,stream,importImage,copy,mkdir}.ts`、`apps/server/src/utils/workspace/{download,chatImages}.ts` | 目录核对、项目包克隆（HTTPS、512 MB、2 万条目、300 秒）、项目导出 ZIP（1 GB、1 万条目）、在文件管理器中显示、签名文件链接与流、聊天图片导入（20 MB、30 秒、魔数识别 PNG/JPEG/WebP/GIF/AVIF/BMP、按 URL 的 SHA-256 缓存到 `assets/chatImages`）、复制、新建目录 | 全部行为保留，入口见[旧路由入口](#旧路由入口)。 | HTTP 外壳、签名链接和 Range 流：原生视图直接读取经校验的文件 |
| `apps/server/src/routes/desktop/{openUrl,saveFile,selectSaveFile,providerFile/*}.ts`、`apps/desktop/src/saveFile.ts` | 打开外部链接、先选保存位置再写入的一次性令牌、文件名校验（≤240 字符、无路径与控制字符、不以点或空格结尾）、旧 `.ts` 供应商文件选择 | 链接与文件名校验、一次保存对话框、保存位置只授权一次写入。旧供应商文件选择只用于 [providers](providers.md) 的清单登记，不读取源码执行。 | 令牌中转的 HTTP 往返 |

## 边界（不做什么）

- **不绘制、不持有窗口与视图状态**：`ui` 做。`app` 不依赖 `gpui`。
- **不实现业务算法**：画布规则、供应商协议、Agent 循环、转码都在各自 crate；`app` 只装配与编排。
- **不直接写磁盘**：用户数据写入全部经 `workspace`。
- **不做 UI 文案**：只发类型化事件与错误，`ui` 本地化。
- **界面业务入口**通过 `AppHandle` 提供，视图需要的业务数据类型由 `app` 重导出。

## 允许的依赖

异步运行使用 Tokio。允许依赖全部业务 crate（`types`、`logging`、`canvas`、`workspace`、`agent`、`providers`、`media`、`local-models`、`text`、`connectors`、`plugins`、`scene`、`trumanmap`）。其中 `scene` 提供离屏渲染能力，`trumanmap` 提供场景接口和消费方端口。`app` 的依赖图与 GPUI、`ui` 和通用控件包隔离。第三方依赖如下。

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
| `ToolProvider`（`agent`，按运行取得工具快照） | Agent 本次运行可用的工具集 | 聚合画布、`WorkspaceTool`（所有平台提供 `read`、`ls`、`find`、`grep`，非只读模式再加 `write`、`edit`、`downloadImage`）、`MediaTool`、连接器与插件工具。连接器工具含 MCP 资源的 `list_mcp_resources`、`list_mcp_resource_templates`、`read_mcp_resource`，经 `McpConnection` 的资源接口调用，只对已启用且已授权的服务可见。每次运行开始时固定授权与连接修订，权限与确认由 `app` 决定 |
| `SessionStore`、`AttachmentStore`、`SkillCatalog`、`TeamCatalog`、`AutomationStore`、`Clock`、`QuestionSink`（`agent`） | 会话与附件持久化、技能、团队、时间、向用户提问与审批 | 项目会话和附件经 `workspace` 读写 `.agent/`。自动化配置和认领状态用数据目录的 `agentAutomations.json`，调度占用该目录的进程级独占租约。登记提问或审批后再通知 `ui` 并等待回答；`approve` 的答复只有批准、拒绝、中止 |
| `ExecutionHost`、`WorkspaceFiles`（`agent`） | 命令与补丁的执行环境和受限文件端口 | 仅在 macOS 装配。返回项目根、受保护路径（`.agent/` 与该项目全部画布文件）、私有临时目录；`WorkspaceFiles` 的写入经 `workspace` 的原子发布与修订比较，路径逐组件校验，根外与保护路径返回错误。其他平台不设置 `execution_host`，`agent` 因此不注册命令与补丁工具 |
| `ModelResolver`、`ModelStream`（`agent`） | 解析模型选择并打开模型流 | `ModelResolver` 由自动化、团队和子 Agent 共用，从已验证设置解析供应商和模型；`ModelStream` 用 `providers::TextClient` 发请求 |
| 远程团队端口（`agent`） | 把子任务委派给 A2A 远端团队 | 核对团队启用状态、连接身份与授权后调用 `connectors::A2aClient`，事件投影为 agent 的子任务结果 |
| `RunAdmission`（`agent`） | 登记子 Agent 和自动化运行 | 核对父运行及其授权，或核对持久认领与项目权限。绑定运行与应用任务并登记 `RunCompletion` 后再确认绑定。失败时清理临时登记 |
| `MediaProviderPlugin`、`TaskCheckpointSink`（`providers`） | 插件供应商、任务断点 | `plugins` 的 provider 世界；每个 `TaskId` 的检查点经 `workspace` 原子写入，失败回传给提供方，进程内保留已观察到的远端 ID |
| `FileCache`（`providers`） | 文本请求的文件上传 ID 缓存 | 缓存文件放在数据目录并经 `workspace` 读写，键包含供应商连接修订，不保存密钥；过期与失效重试规则见 [providers](providers.md) |
| 临时会话（`agent` 的 `create_temporary` 等） | 无项目文件的一次性对话，供 AI 布景等入口使用 | 为每个临时会话经 `PrivateTemporaryRoot::create_directory` 创建私有目录，结束时清理；`trumanmap` 的 `AssistantPort` 经它调用，所有者 ID 由 `app` 分配 |
| `ModelStore`（`local-models`） | 模型文件存取 | 经 `workspace` 的数据目录 |
| `HostServices`、`PluginStorage`（`plugins`） | 插件宿主能力与存储 | 文件与存储经 `workspace`；HTTP 经 `connectors::WebClient::request`，限定在插件清单 `network` 权限声明的主机内 |
| 审批（`app` 自有，不是端口） | 启动外部程序、非回环明文 HTTP、MCPB 安装与删除等确认 | 登记[待处理审批](#连接器授权与审批)和所属对象，再通知 `ui`。只有当前有效请求可以决议。`connectors` 不定义端口，也不回调 |
| `SceneStorage`、`AssistantPort`、`VideoExporter`（`trumanmap`） | 场景落盘、AI 布景、视频导出 | 经 `workspace` 先保存场景和素材，再更新画布引用。保存失败保留旧引用和原件。助手和导出使用 `agent`、`media` |
| 场景预览（`scene`） | 预览渲染与合成 | `app` 将尺寸和相机输入交给 `scene` 的离屏渲染器，并把预览帧交给 `ui` 合成。详见 [scene](scene.md)。 |
| 插件界面（`plugins`） | 声明式描述与交互 | `app` 向 `ui` 交付声明式界面树和更新，将界面事件转交插件宿主。详见 [plugins](plugins.md)。 |

适配器写在 `crates/app/src/adapters/<port>.rs`，每个端口一个文件，由 `adapters.rs` 声明；它们是 `app` 最需要集成测试的部分。共享文件（`app.rs`、`contracts.rs`、`adapters.rs`）只由脚手架任务编辑，各端口任务只改自己的适配器文件。

### 运行时与画布槽位

GPUI 的执行器不在 Tokio 运行时内。`tokio::spawn`、`spawn_blocking`、`tokio::time` 和 `tokio::fs` 在运行时之外调用会 panic（[`tokio::spawn` 文档](https://docs.rs/tokio/latest/tokio/task/fn.spawn.html#panics)），而 `tokio::sync` 的锁与通道不依赖运行时。因此 `Shared` 持有 `tokio::runtime::Handle`，由 `AppConfig::with_runtime` 提供；未提供时 `App::start` 取 `Handle::try_current()`，取不到返回 `app.runtime_unavailable`。规则：

- 异步的 `AppHandle` 方法先 `runtime.spawn(...)`，再等待 `JoinHandle`；`JoinHandle` 不依赖调用方的执行器。方法体内的定时器、`spawn_blocking` 与文件操作都在这个任务里。
- 同步方法（`subscribe`、`canvas_view`、`task`、`cancel` 等）必须是 O(1)，不启动任务、不使用定时器、不做 I/O。
- 保存的防抖定时器在运行时任务中创建，不在调用方线程。

每个已打开画布对应一个 `Arc<CanvasSlot>`，保存在 `HashMap<CanvasId, Arc<CanvasSlot>>`：

| 字段 | 说明 |
|---|---|
| `session` | `tokio::sync::Mutex<CanvasSession>`，画布命令、撤销、重做和重载在该锁内串行 |
| `published` | `std::sync::Mutex<Arc<CanvasView 的共享快照>>`，每次提交后在 slot 锁内替换，只持锁复制指针 |
| 保存通道 | 该画布自己的保存队列、防抖定时器、磁盘修订、冲突与错误状态 |

`canvas_view` 与保存快照读取 `published`，是 O(1) 的 `Arc` 克隆，依赖 [canvas](canvas.md) 的 `Arc<CanvasDocument>` 写时复制快照。锁顺序固定为先 slot 锁，后全局状态锁；全局状态锁只用于分配序号、发布事件和读写项目登记，持有期间不调用画布命令、不做 I/O、不 `await`。一个画布的长命令不阻塞其他画布，也不阻塞 `subscribe` 与 `canvas_view`。

### 项目打开与锁

锁目录由纯函数 `lock_directory(environment: &DirectoryEnvironment) -> Result<PathBuf, AppError>` 解析，`DirectoryEnvironment` 是环境变量与平台标识的值快照，函数不读取进程环境，因此可单元测试。macOS 为 `$HOME/Library/Application Support/Openflow Locks/projects`，Windows 为 `%LOCALAPPDATA%\Openflow\locks\projects`，Linux 为 `$XDG_STATE_HOME/openflow/locks/projects`，`XDG_STATE_HOME` 未设置或不是绝对路径时用 `$HOME/.local/state/openflow/locks/projects`。变量缺失、为空或不是绝对路径返回 `app.lock_directory_unavailable`。解析发生在日志启动之后；失败只让 `open_project` 返回该错误并记入能力快照，应用其余部分继续运行。锁目录位置独立于 `OPENFLOW_DATA_DIR`，不随项目或数据目录迁移，目录与锁文件仅当前 OS 用户可访问（Windows 的文件锁与 SID 核对由 [workspace](workspace.md) 实现）。该锁只排除同一 OS 用户的多个实例：不同 OS 用户同时编辑同一项目不被排除，共享项目目录的多用户场景不受支持。

所选项目须在安装目录之外，并且不得是安装目录、数据目录或锁目录的祖先或同一目录，否则返回 `app.project_contains_application_directory`；安装目录内的项目返回 `app.project_in_installation`。比较使用 `WorkspaceRoot` 的目录身份与路径，遵循所在文件系统的大小写规则。打开根后先比较它与当前项目的文件系统身份。身份相同则复用当前会话及其租约，否则调用 `WorkspaceRoot::try_lock_editing`，成功后才登记项目并启动监听。其他实例占用同一项目时返回 `workspace.project_in_use`，项目列表与当前会话保持原状。不同项目可由不同进程编辑。切换或关闭时暂停接收当前项目的编辑，等待已派发写入并立即保存剩余修改。保存或登记失败时仍持有项目会话、撤销栈和编辑租约，恢复接收命令并允许重试。关闭成功后停止监听并释放租约。显式关闭清除当前项目登记并保留最近列表，应用退出保留当前登记供下次启动。

### 保存与冲突

打开时用 `Workspace::read` 获取同一快照的规范相对路径、目录项键、字节和磁盘内容修订号 `FileRevision`，解析成 `CanvasSession`，由会话维护独立递增的编辑修订号。保存队列以读取快照的 `WorkspaceEntryKey` 为键。文件系统等价路径共用同一会话和队列，多个画布之间可并行。用会话编辑修订号是否变化判断命令是否产生持久化改动。

1. 编辑后设为未保存，500 ms 尾沿防抖合并快照；手动保存、项目切换和正常关闭跳过防抖。后续接入节点级保存时，先等节点级保存。写入进行时，只保留最新待保存内容。已派发的写入由应用等待结果，调用方停止等待不会中断发布。
2. 队首写入使用本文件最新的**已知磁盘内容修订号**作为 `WriteMode::Overwrite.expected`，并绑定快照所含的**编辑修订号**与会话身份。后续写入以之前成功发布所得的磁盘修订号继续，未完成或失败的写入不更新基准。`Workspace::write_checked` 同时校验最初打开时的目录项键，由 `workspace` 在写入许可内比较修订并发布。外部程序在最终比较与发布之间修改文件的窗口见 [workspace](workspace.md#验收与测试)。
3. 写入成功后更新磁盘基准并调用同一会话的 `mark_saved(edit_revision)`；当前编辑修订号相同才清除未保存状态。有新编辑或会话已替换时保留当前未保存状态。写入失败保留编辑和错误。冲突时暂停该文件的自动覆盖，等待用户处置。
4. 重新载入绑定明确确认时的编辑修订号，读取并验证新内容，再复核编辑修订号。成功后用新 ID 代替原会话并发布 `CanvasReloaded`。另存使用 `CreateNew`，原画布仍标记未保存。经确认的覆盖只使用用户确认时已观察的磁盘修订号重新比较，期间再变更则再次返回冲突。若用户确认重建已移走的目标，只允许独占发布，新出现的文件仍受保护。

`Workspace::watch` 通知单一路径变更或要求重扫。路径通知只作用于路径等于或位于该路径之下的已打开画布，在其保存队列之后重读并比较内容修订号；位于 `.agent` 或 `assets` 目录段下的变更被忽略，除非某个已打开画布位于其中。路径比较遵循文件系统的大小写规则。没有匹配画布的通知不触发任何读取，只有重扫通知才检查所有已打开文件。与已知磁盘基准相同的修订号包括本次应用已提交的保存，清除旧提示并避免生成新提示。修订号不同或目标缺失时记录外部变更并发布 `ExternalChange`。读取失败发布 `CanvasCheckFailed`，未验证的通知不更新保存基准。丢弃来自已关闭或已替换项目的通知。已打开的缓冲由用户决定是否重载，未保存编辑按同一冲突规则保护。

监听不可用或流结束时在能力快照中登记 `app.workspace_watcher_unavailable` 并发布 `CapabilityUnavailable`。保存仍比较内容修订号。普通 IO 错误保留编辑，并支持手动重试。定时任务、立即请求和已提交快照均不得跨已关闭项目写入。

### 项目库操作

- **新建项目**：`create_project` 接收一个文件夹和可选的初始消息。空文件夹先以独占创建写入空画布 `画布1.json`，再按普通流程打开并登记。非空文件夹且没有初始消息时按已有项目打开；带初始消息而文件夹非空返回 `app.project_not_empty`，不创建任何文件。初始消息（提示词与附件）保存为应用内待发送消息，由 `ui` 在项目打开后经 `take_pending_agent_message` 取出并发送。
- **重定位**：最近列表中的项目文件夹不存在时，`open_project` 返回 `app.not_found`；用户重选文件夹后调用 `relocate_project(previous, location)`，以新位置打开并替换列表中的 `previous` 项，对应 `ProjectRegistry::register` 的 `previous_directory` 参数。
- **从最近列表移除**：`forget_project(directory)` 调用 `ProjectRegistry::forget`，只移除登记，不删除任何文件；当前打开的项目返回 `app.project_is_open`。
- **离开项目**：关闭或切换时先停止受理新操作，再等待在途画布操作（保存、排版、复制画布、素材挂接、删除）收尾，最多 10 秒，仍未完成的可取消操作被取消，不可取消的写入继续等待其结束。随后对本项目的每个 Agent 会话调用 `close_session` 释放运行状态。保存失败时项目保持打开并返回错误；用户明确选择丢弃未保存修改后，`close_project_discarding_unsaved` 才放弃这些修改并关闭。

### 旧路由入口

每个旧路由或桌面入口映射为一个 `AppHandle` 方法或 `PlatformPorts` 端口，参数先经 `WorkspacePath` 与根目录校验。

| 旧入口 | 原生入口 | 说明 |
|---|---|---|
| `workspaces/list`、`workspaces/check`、`selectDirectory` | `list_projects`、`check_project_directory(directory) -> ProjectDirectoryStatus`、`Dialogs::select_directory` | 状态含存在、是否为空、是否可写 |
| `workspaces/clone` | `clone_project(request) -> TaskHandle<ProjectSummary>` | 经 `WebClient::download`（HTTPS、512 MiB、300 秒）取得包，再按[项目文件操作](#项目文件操作)校验与发布，期限与取消随任务 |
| `files/list`、`read`、`write`、`rename`、`remove` | `list_project_entries`、`read_project_file`、画布保存链路、`rename_project_entry`、`delete_project_entry` | 写入只经保存链路与 `workspace`；写画布以外文件须带内容修订 |
| `files/copy`、`mkdir` | `copy_project_entry(source, target)`、`create_project_directory(path)` | 保护项目根；复制部分失败时报告已发布内容 |
| `files/link`、`files/stream` | `project_file_source(path) -> ProjectFileSource` | 不做签名链接与 HTTP；返回经校验的只读来源（规范路径、大小、MIME），视图直接读取 |
| `files/export` | `export_project(target) -> TaskHandle<ProjectExport>` | 由 `workspace` 的项目导出 ZIP 执行，目标 `SaveTarget` 来自 `Dialogs::select_save_file`，只授权一次写入 |
| `files/reveal` | `reveal_project_entry(path)`，`FileManager::reveal` | 校验路径在项目内后交平台端口 |
| `files/importImage` | `import_chat_image(url) -> ImportedImage` | 经 `WebClient::download`（20 MiB、30 秒）；按魔数识别格式，拒绝 SVG；以 URL 的 SHA-256 为名经 `workspace` 写入 `assets/chatImages` |
| `desktop/openUrl` | `open_url(url)`，`UrlOpener::open` | 只接受无内嵌凭据的 HTTP(S) |
| `desktop/selectSaveFile`、`saveFile` | `Dialogs::select_save_file(file_name) -> Option<SaveTarget>`、`save_project_file_as(path, target)` | 文件名校验同旧版；同一时刻只有一个保存对话框 |
| `desktop/providerFile/*` | `Dialogs::select_file` | 仅供旧 `.ts` 供应商清单登记 |
| `desktop/clipboard`、`notification` | `ClipboardAccess`、`Notifications` | 平台端口 |

### 连接器授权与审批

`ApprovalRequest` 是 `app` 的非穷尽枚举，连接器相关变体为 `ProcessLaunch { server, digest }`、`NonLoopbackHttp { server, digest }`、`BundleInstall { plan }`、`BundleRemoval { bundle }`、`RuntimeProbe { kind, path }`；Agent 相关变体为 `AgentCommand { approval }` 与 `AgentPatch { approval }`，分别携带 `agent` 的 `CommandApproval` 与 `PatchApproval`，由 `QuestionSink::approve` 的适配器转换，`agent` 自己的 `ApprovalRequest` 不对外重导出。`PendingApproval` 含请求 ID、所属项目、任务或会话和 `ApprovalRequest`，先写入待处理表再通知 `ui`。`ConnectorGrant { server, scope, digest, granted_at_ms }` 是 `connectors.grants` 中的持久授权记录，`scope` 为 `ProcessLaunch` 或 `NonLoopbackHttp`，`digest` 是 [connectors](connectors.md#持久授权) 的 `ApprovalDigest`。

用户批准后，`app` 用 `SettingsStore::set_if` 带期望修订写入授权记录；派发前重新计算当前配置摘要并与记录比较，不一致视为未授权，同时核对进程内连接修订。服务被删除时同时删除它的授权。授权不覆盖外部可执行文件内容的变化，界面须说明这一点。

### 旧连接器设置导入

`ConnectorOperation::ImportLegacySettings` 是用户确认后的一次性任务，不在启动时自动执行。输入是旧设置根键 `mcpServers`、`mcpBundles`、`remoteConnections` 与 `toolConfigs` 下的 `webSearch`、`webFetch`、`browser`；`a2a`（入站设置）不导入。

| 旧数据 | 转换 |
|---|---|
| `mcpServers` | 转为导入 JSON 后调用 `McpServerDraft::parse_import`；`http` 映射为 Streamable HTTP，`sse` 条目跳过并报告；全部以停用状态导入，授权记录为空，须用户逐个重新审批；旧 ID 不沿用 |
| `mcpBundles` 对应的服务 | 作为普通 stdio 服务导入，不建立 MCPB 关联；旧包目录 `<设置目录>/mcpBundles/<bundleId>` 仅在用户经 `BundleRemoval` 审批后删除，导入本身不删除；用户可用原 `.mcpb` 重新安装以获得完整树摘要保护 |
| `remoteConnections` | 写入 `a2a.remote_teams`，`cardUrl`、`token`、`enabled` 沿用，`approved_service_origin` 不设置；导入任务对每个团队重新获取 Agent Card，失败的团队保持停用并报告 |
| `toolConfigs.webSearch` | `provider`、`apiKey`（DeepSeek）、`tavilyApiKey`、`maxResults`、`timeoutMs` 映射到 `web_search` 的 `provider`、各服务密钥、`max_results`、`timeout_ms` |
| `toolConfigs.webFetch` | `timeoutMs`、`maxChars` 映射到 `web_fetch`，`network` 取 `direct` |
| `toolConfigs.browser` | `executablePath` 映射到 `browser.executable_path`，路径须经用户授权 |

全部转换在一次 `set_if` 中提交，旧键原样保留，完成标记最后写入，重复执行按服务名与传输配置去重。任务结果 `LegacyImportReport` 列出已导入项和被跳过项及原因。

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

恢复沿用原 `TaskId`，并在同一状态更新中登记新的执行实例。事件、终态提交和 `TaskHandle` 均绑定创建它们的执行实例。旧句柄能读取原执行的终态，取消旧句柄不会影响新执行。`AppHandle::cancel` 在处理调用时按 ID 找到当前执行并取消。旧执行的迟到更新不能更改新执行的快照或持久记录。

提问和审批包含所属项目、任务或会话及本次请求 ID，先写入待处理表再发事件。用户有效回应、所属操作取消或结束时原子移除对应条目，过期、重复或不属于当前操作的回应返回类型化错误。项目切换和应用退出使所属审批失效。重启后恢复工作若仍需审批，应产生新请求。

`AppHandle::subscribe` 在一次状态读取中取得快照、游标和后续事件订阅。每条更新先提交状态再发布递增序号。通道满导致丢失事件时向该订阅者返回 `ResyncRequired`，调用方重新取得快照与新订阅，再消费严格晚于快照游标的事件。终态、审批和提问的正确性来自可重取的状态，进度或流式增量可以丢失。重新订阅后所需的画布或会话详情使用各自的当前快照。

### 媒体恢复

`app` 将同一个 `TaskId` 传给 `MediaClient::generate` 或 `resume`，通过 `TaskCheckpointSink` 等待提交意图和检查点落盘。只有明确允许的情况下采用供应商的幂等重试。接单后若检查点写入失败，保留已观察到的远端 ID 供本次运行继续查询。重启只使用已持久化的远端 ID 或其他可核实的记录，校验和复用已经保存的产物。`TaskEvent::ResultUnknown` 表示本地已结束等待且远端结果待查，保持检查点并提供查询或手动处置。仅取消本地等待不能将这类任务显示为已撤销。详见 [providers](providers.md)。

媒体任务绑定项目身份和项目编辑租约。新任务独占创建原生记录后才允许提交。恢复在持有原项目租约的前提下读取或导入记录，并按 `TaskId` 合并同进程并发请求。项目关闭或切换时停止接收该项目的提交与恢复，取消在途等待，完成已开始的持久更新后才释放租约。未收尾的任务不得在另一进程取得同一项目租约后继续写入。

供应商完成仅表示产物已交给 `app`。媒体产物经 `workspace` 落盘，由 `app` 记录每项固定索引、预定路径、校验信息与已完成的写入。恢复先检查本地文件的身份、大小和哈希，产物齐全时直接补做本地挂接。产物不齐时将已验证的索引交给 `providers`，按原索引合并缺失项。冲突文件保留。挂接前记录目标画布、节点、原引用与目标引用，保存后才发布成功。重启若已看到目标引用，直接确认已挂接。若仍是原引用且目标身份和保存基准仍有效，可应用一次挂接。无法确认状态时保留产物并报告冲突。场景保存同样先发布场景与素材，再改画布引用。

装配时从已验证的供应商设置构造注册表，并将内置适配器、模板和可用的 Wasm 适配器交给 `providers` 使用同一提交路径。`app` 以 `workspace` 的设置修订保护配置更新，凭据交给客户端使用。旧 `.ts` 供应商的迁移信息提供文件名、供应商 ID 和迁移状态，原始文件与配置保留供用户迁移。恢复检查点时核对原供应商与任务身份。适配器未安装或无法解释旧恢复数据时，保留检查点和已写产物，将未知结果交给任务中心。只有 `app` 从已授权输入重建并核验原请求后，才将可用于幂等重试的请求传给 `MediaClient::resume`。

宿主为实际使用的供应商连接计算 `connection_revision`。以本地验证密钥对无歧义编码的已解析连接配置（供应商 ID、协议、目标地址、账户及实际认证材料）计算 HMAC-SHA-256，仅保存认证标记。密钥由宿主经 `workspace` 在私有数据目录独占创建并限制访问，所有进程读取同一把已发布的密钥。每次装配重新从实际生效配置计算，避免外部编辑保留旧标记时误判连接。恢复核对标记和适配器身份，标记缺失或不匹配时只复用已校验的本地产物，其余结果保留为未知。更改无关设置不影响标记。原始配置和密钥不进入任务记录、会话投影或日志。

### Agent 装配

`app` 从当前项目会话解析 Agent 会话、画布和已授权资源。新运行先由 `agent` 返回待启动句柄，`app` 将任务和运行 ID 绑定到已验证的范围后调用 `RunHandle::start`。如果绑定失败，放弃或取消该句柄。子 Agent 继承父运行的授权上限，自动化按持久认领时核验的项目绑定，两者也须完成各自运行登记后才能派发。模型配置经 `ModelResolver` 按所选供应商和模型解析，真实模型流经 `TextClient` 接入。每次运行的工具集由 `ToolProvider` 在运行开始时固定。工具每次提交前复核项目、运行和能力授权。画布工具把参数转成已有命令，在同一会话队列提交，结果进入原有撤销栈。只读计划期间，工具执行及委派均受同一份只读授权约束。

会话、附件和自动化端口经 `workspace` 打开相应的项目根或数据根。逐层验证已有目录，目录缺失时使用 `Workspace::create_directory`。会话更新绑定读取时的文件身份与内容修订，冲突保留磁盘版本并报告。自动化调度租约与项目编辑租约使用独立的锁命名空间，关闭应用时先停止派发并等待运行收尾。提问和审批使用[任务中心](#任务中心)的作用域与快照契约，过期回复和切换项目后的旧工具提交均失败。

命令与补丁：每次运行开始时，`ExecutionHost::environment` 按作用域返回执行环境，保护路径取当时项目的全部画布文件和 `.agent/`。`AgentCommand`、`AgentPatch` 审批作为待处理审批登记，只接受批准、拒绝、中止三种答复，不提供会话级或前缀级放行；取消、超时、项目切换、运行结束使其失效，之后的答复返回 `agent.approval_invalid`。`Scheduled` 运行没有审批通道，`app` 不为它登记审批。沙箱内命令改动的项目文件对 `app` 等同外部修改：命令结束后 `app` 对所有已打开画布各做一次与重扫通知相同的修订比较（见[项目打开与锁](#项目打开与锁)的监听规则），有未保存编辑的画布走同一冲突保护。`apply_patch` 的写入经 `WorkspaceFiles` 落盘，不是外部修改。

取消通过任务 ID 传到对应运行。画布命令进入既有编辑队列后，在提交前再次核对取消状态和授权。保留已经提交的会话条目和画布命令，已提交的画布操作仍使用正常的撤销入口。工具返回 `agent.tool_result_unknown` 时，保留结果未知状态，停止后续工具派发。订阅丢失后，任务和审批经应用快照恢复，正在生成的内容经 Agent 会话快照恢复。

文本模型适配复用连接标记规则。发生同 ID 的连接配置变更时，适配器拒绝用新连接发送带旧连接推理回放数据的请求。请求校验和构造使用同一份已验证配置快照，防止验证后更换发送目标。

### 生命周期

启动顺序为：解析启动记录目录，打开安装目录，初始化进程级日志，解析锁目录，读取全局设置并恢复上次活动项目，装配插件与业务模块。自动化调度仅由持有数据目录租约的实例启动，按 [agent](agent.md) 的契约持久化认领后才能派发，重启复查未完成的认领，不重新执行结果未知的操作。

关闭时先停止接收新工作，停止调度并取消可取消的活动任务。限时等待终态和检查点，尚待确认的付费结果保留检查点。下次启动重建可恢复状态，供应商网络恢复通过 `resume_generation` 显式发起。遇到保存失败时返回错误并保留会话，调用方可处置后重试。关闭时先关闭连接器：停止新派发，经 `McpClient::close` 与 `BrowserClient::shutdown` 在期限内回收子进程。项目切换同样对旧项目作用域的浏览器所有者调用 `close_owner`，并使其浏览器视图句柄失效。关闭业务模块之后在后台有界 `flush` 日志，按 [logging](logging.md) 的结果区分完整写入、降级和超时，再释放日志 guard。

### 降级与失败

项目监听、启动时恢复上次项目或读取设置失败，通过 `CapabilityUnavailable` 降级，并保留在当前能力快照中。日志初始化失败不阻止启动：应用在没有日志的情况下继续，能力快照登记 `app.logging_unavailable`，并调用 `logging::record_startup_failure` 向启动记录目录写入启动失败文件（文件名、内容与覆盖规则见 [logging](logging.md#启动失败文件)）。启动记录目录在日志初始化前由 `startup_directory(environment)` 解析（macOS `$HOME/Library/Application Support/Openflow Startup`，Windows `%LOCALAPPDATA%\Openflow\startup`，Linux `$XDG_STATE_HOME/openflow/startup` 或 `$HOME/.local/state/openflow/startup`）。写入失败只记入能力快照。`workspace` 无法打开项目时保留无项目状态并提示原因。设置缺失以初始值正常启动。设置损坏显示 `workspace.settings_corrupt`，原件留在原路径，应用可用临时默认设置运行并暂停持久化。权限和其他读取失败分别显示其 IO 错误，等恢复后重开。全局设置和项目登记的更新经 [workspace](workspace.md#设置文件与项目列表) 合并保存。

## 契约（Contracts）

接口覆盖旧项目保存和任务交付链路。

### 对外提供

项目与画布接口如下。数据目录和安装目录由启动方提供，锁目录由应用在日志启动后解析。每个进程初始化一次日志和应用。

```rust
pub struct AppConfig { }
impl AppConfig {
    pub fn new(data_directory: PathBuf, installation_directory: PathBuf, log_config: LogConfig) -> Self;
    pub fn with_runtime(self, runtime: tokio::runtime::Handle) -> Self;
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

普通保存传入 `None`。调用方从 `CanvasSaveState::external_change` 读取已核实的磁盘修订或缺失状态，通过 `save_error` 读取最近失败。无项目或会话已结束时返回稳定错误，未产生修改的命令不安排保存。订阅落后时重新订阅，再用 `canvas_view` 取得当前文档。快照的 `unavailable_capabilities` 提供带稳定码的 `AppError`。

任务、项目库、旧路由入口、Agent、媒体、连接器与设置接口如下。

```rust
impl AppHandle {
    pub async fn create_project(&self, request: NewProject) -> Result<ProjectSummary, AppError>;
    pub async fn relocate_project(&self, previous: &Path, location: ProjectLocation) -> Result<ProjectSummary, AppError>;
    pub async fn forget_project(&self, directory: &Path) -> Result<(), AppError>;
    pub async fn close_project_discarding_unsaved(&self) -> Result<(), AppError>;
    pub fn take_pending_agent_message(&self) -> Option<PendingAgentMessage>;
    pub async fn check_project_directory(&self, directory: &Path) -> Result<ProjectDirectoryStatus, AppError>;
    pub fn clone_project(&self, request: CloneProjectRequest) -> Result<TaskHandle<ProjectSummary>, AppError>;
    pub fn export_project(&self, target: SaveTarget) -> Result<TaskHandle<ProjectExport>, AppError>;
    pub async fn list_project_entries(&self, path: &WorkspacePath) -> Result<Vec<ProjectEntry>, AppError>;
    pub async fn read_project_file(&self, path: &WorkspacePath) -> Result<Vec<u8>, AppError>;
    pub async fn rename_project_entry(&self, from: &WorkspacePath, to: &WorkspacePath) -> Result<(), AppError>;
    pub async fn copy_project_entry(&self, source: &WorkspacePath, target: &WorkspacePath) -> Result<(), AppError>;
    pub async fn create_project_directory(&self, path: &WorkspacePath) -> Result<(), AppError>;
    pub async fn project_file_source(&self, path: &WorkspacePath) -> Result<ProjectFileSource, AppError>;
    pub async fn reveal_project_entry(&self, path: &WorkspacePath) -> Result<(), AppError>;
    pub async fn import_chat_image(&self, url: &str) -> Result<ImportedImage, AppError>;
    pub async fn save_project_file_as(&self, path: &WorkspacePath, target: SaveTarget) -> Result<(), AppError>;
    pub async fn open_url(&self, url: &str) -> Result<(), AppError>;
    pub async fn delete_project_entry(&self, path: &WorkspacePath, recursive: bool) -> Result<(), AppError>;
    pub async fn copy_canvas_nodes(&self, canvas: &CanvasId, selection: &[NodeId]) -> Result<(), AppError>;
    pub async fn paste_canvas_nodes(&self, canvas: &CanvasId, token: &str, position: Point) -> Result<CanvasChange, AppError>;

    pub fn generate(&self, request: GenerationRequest) -> Result<TaskHandle<GenerationOutput>, AppError>;
    pub fn resume_generation(&self, task: &TaskId) -> Result<TaskHandle<GenerationOutput>, AppError>;
    pub async fn open_agent_session(&self, file: Option<SessionFile>) -> Result<SessionHandle, AppError>;
    pub async fn subscribe_agent_session(&self, session: &SessionHandle) -> Result<(SessionSnapshot, EventStream), AppError>;
    pub async fn send_agent_message(&self, request: AgentMessage) -> Result<TaskHandle<AgentOutput>, AppError>;
    pub async fn apply_agent_command(&self, session: &SessionHandle, command: AgentCommand) -> Result<AgentCommandResult, AppError>;
    pub fn task(&self, task: &TaskId) -> Option<TaskSnapshot>;
    pub fn cancel(&self, task: &TaskId) -> Result<(), AppError>;
    pub fn answer_question(&self, id: QuestionId, answer: QuestionAnswer) -> Result<(), AppError>;
    pub fn answer_approval(&self, id: ApprovalId, decision: ApprovalDecision) -> Result<(), AppError>;

    pub async fn settings(&self) -> Result<Settings, AppError>;
    pub async fn update_settings(&self, expected: SettingsRevision, patch: SettingsPatch) -> Result<Settings, AppError>;

    pub async fn connector_settings(&self) -> Result<ConnectorSettingsSnapshot, AppError>;
    pub async fn apply_connector_settings(&self, expected: ConnectorSettingsRevision, change: ConnectorSettingsChange) -> Result<ConnectorSettingsSnapshot, AppError>;
    pub fn start_connector_operation(&self, operation: ConnectorOperation) -> Result<TaskHandle<ConnectorOperationResult>, AppError>;
    pub fn connector_operation_result(&self, task: &TaskId) -> Result<Option<ConnectorOperationResult>, AppError>;
    pub async fn watch_connector_browser(&self, session: BrowserSessionId) -> Result<ConnectorBrowserView, AppError>;
    pub fn logs(&self) -> LogsHandle;
}

impl AppSnapshot {
    pub fn tasks(&self) -> &[TaskSnapshot];
    pub fn pending_questions(&self) -> &[PendingQuestion];
    pub fn pending_approvals(&self) -> &[PendingApproval];
}

pub struct TaskHandle<T> { }
impl<T> TaskHandle<T> {
    pub fn id(&self) -> &TaskId;
    pub fn cancel(&self);
    pub async fn result(self) -> Result<T, AppError>;
}

#[non_exhaustive]
pub enum ApprovalRequest {
    ProcessLaunch { server: McpServerId, digest: ApprovalDigest },
    NonLoopbackHttp { server: McpServerId, digest: ApprovalDigest },
    BundleInstall { plan: McpBundleDigest },
    BundleRemoval { bundle: Uuid },
    RuntimeProbe { kind: McpBundleRuntimeKind, path: PathBuf },
}

pub struct PendingApproval { }
impl PendingApproval {
    pub fn id(&self) -> &ApprovalId;
    pub fn request(&self) -> &ApprovalRequest;
}

pub struct ConnectorGrant { }
impl ConnectorGrant {
    pub fn server(&self) -> &McpServerId;
    pub fn scope(&self) -> ConnectorGrantScope;
    pub fn digest(&self) -> &ApprovalDigest;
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
- 五个连接器方法的参数、失败边界和 `ConnectorOperationResult` 由 [connectors](connectors.md#宿主装配契约) 定义，`app` 在此列出并实现；其中 `ConnectorOperation` 另含 `ImportLegacySettings`，结果另含 `LegacyImport(LegacyImportReport)`。
- `TaskHandle<T>` 是所有长任务入口的统一返回；`send_agent_message`、`generate`、`clone_project`、`export_project` 与连接器操作都返回它，其中 `T` 为各自的输出类型。
- `update_settings` 与 `apply_connector_settings` 带调用方观察到的修订；修订已变化时返回 `app.conflict`，不写入。
- `resume_generation` 按既有任务 ID 查询、校验产物或恢复附加。并发请求共享已运行的恢复任务。无恢复证据时返回 `app.task_not_resumable`，保留结果未知状态。
- `open_agent_session` 在当前项目中打开指定会话，或在 `file` 为空时创建会话。`master` 写入的会话和格式不受支持的会话只出现在列表中，打开返回 `agent.session_invalid`。`SessionFile`、`SessionHandle`、`SessionSnapshot`、`EventStream` 和 `SessionDelivery` 经 `app` 重导出。订阅和发送均验证会话属于当前项目。Agent 会话订阅落后返回 `SessionDelivery::ResyncRequired`，通过 `subscribe_agent_session` 取新的快照与流。
- `AgentMessage` 绑定已打开的会话、可选的当前画布、消息和运行选项。`UserMessage` 与 `RunOptions` 经 `app` 重导出。`SendOutcome::Prepared` 分配新的应用任务 ID，`Queued` 返回已登记运行对应的任务句柄。`AgentOutput` 返回运行 ID、会话和终态摘要。
- `apply_agent_command` 验证会话仍属于当前项目，重导出 `AgentCommand`。`AgentCommandResult` 返回 `SessionChanged(SessionSnapshot)`、`Branched(SessionHandle)` 或 `Started(TaskHandle<AgentOutput>)`。启动类命令和发送共用待启动句柄的任务登记、作用域绑定及启动顺序。
- `AppEvents::next` 返回 `None` 表示订阅已结束。`ResyncRequired` 后停止交付旧订阅中的增量。恢复流程由 `ui` 重新调用 `subscribe`，用新快照更新界面。
- `SaveResolution::Overwrite` 的 `None` 只表示用户确认时目标缺失，提交仍使用独占新建。实时变更导致挂起冲突失效时返回新的冲突。
- 其余方法按对应业务契约补全。
- `PlatformPorts` 是 `ui`/平台提供的端口，用于让 `app` 保持无 GPUI；测试用假实现。端口见[需要的端口](#需要的端口)。
- `AppError` 是 [types](types.md) 的通用错误。业务 crate 的类型化错误由各自 crate 实现 `From` 转换；`logging` 的 `LogError` 由 `app` 用普通函数转换，保留稳定码并把原因链记为 `causes`；`app` 自己的失败使用 `app.*` 码。`ui` 按码本地化。

### 需要的端口

`PlatformPorts` 含 `Dialogs`（`select_directory`、`select_file`、`select_save_file(file_name) -> Option<SaveTarget>`、操作确认）、`FileManager::reveal(path)`、`UrlOpener::open(url)`、`Notifications` 与 `ClipboardAccess`，由 `ui` 实现。`SaveTarget` 是一次性的保存授权，只对一次写入有效。其余端口由 `app` 自己适配，见上表。

### 事件与错误

| 稳定码 | 含义 |
|---|---|
| `app.no_project`、`app.not_found` | 操作需要已打开的项目或对象已不存在 |
| `app.stale_edit`、`app.canvas_already_open` | 已确认重载后发生了新编辑，或重载将重复打开同一目录项 |
| `app.conflict` | 保存冲突，`CanvasSaveState::external_change` 提供已核实的磁盘修订或缺失状态 |
| `app.lock_directory_unavailable`、`app.project_in_installation`、`app.project_contains_application_directory` | 无法确定当前用户的固定锁目录；候选项目位于应用安装目录内；候选项目是安装、数据或锁目录的祖先或同一目录 |
| `app.runtime_unavailable` | 没有提供也取不到 Tokio 运行时 |
| `app.project_not_empty`、`app.project_is_open` | 带初始消息的新建要求空文件夹；不能从最近列表移除当前项目 |
| `app.operation_in_progress` | 离开项目时不可取消的画布操作未在期限内结束 |
| `app.logging_unavailable`、`app.worker_failed` | 日志初始化失败（应用降级继续，登记于能力快照），或受应用所有的异步任务未能完成 |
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

画布、设置、会话和自动化采用对应模块的格式。`app` 还持久化媒体检查点和产物引用，格式单独版本化并经 `workspace` 写入。持久化的终态带 `AppError` 时同时记录终态时间（UTC Unix 微秒），因为 `AppError` 不带时间，日志只保留 7 天。沿用画布 JSON 与旧设置登记格式。画布会话 ID、应用事件和订阅游标仅在当前进程内有效。任务摘要和待处理审批随对应业务启用，也按当前进程管理。启动从检查点、自动化记录及会话 JSONL 重建可恢复状态。

原生媒体记录存放于数据根 `mediaTasks/v2/<task-id>.json`，文件名使用经 `TaskId` 验证的 UUID 小写形式。记录包含 `version`、原任务 ID、已授权项目定位、可选挂接意图、供应商与模型标识、应用任务状态、`providers` 检查点和已发布产物引用。通过 `workspace` 独占创建或按文件身份及修订原子替换。恢复先读原生记录，缺失时按 `master:apps/server/src/utils/media/tasks.ts` 的 `taskPath` 查找旧 `version: 1` 记录。只读适配旧任务中可验证的工作区、任务、产物及供应商数据。后续写入使用原生记录，旧文件保留。读取原生记录失败时保留该记录并报告失败，以免旧记录覆盖更晚的恢复证据。

### 并发与线程

`AppHandle` 可克隆且为 `Send + Sync`，方法不阻塞 GPUI 线程，也不要求调用方位于 Tokio 运行时内，规则见[运行时与画布槽位](#运行时与画布槽位)。画布命令按 `CanvasSlot` 处理，磁盘写入按文件串行，保护最后画布的文件操作按项目串行。有界事件通道服务视图增量，快照读取和注册订阅与状态提交共用顺序。全局状态锁在 IO、用户确认或模块调用前释放，保存队列和文件操作许可贯穿各自的异步流程。

### 稳定性

`AppHandle` 方法只增不改。公开事件及处置枚举为 `#[non_exhaustive]`。

## 对其他模块的要求

- 各业务模块把端口定义在自己的 `contracts.rs` 并写出假实现；`app` 的适配器单测使用这些假实现。
- `ui` 只通过 `AppHandle`/`AppEvent` 访问业务；不得直接构造业务模块对象。
- 日志：启动与关闭各阶段、端口适配器的错误（在处理处记录一次）、任务生命周期（`info`）、保存冲突（`warn`）。跨模块 span 携带适用且能通过白名单的 `task_id`、`session_id`。应用进程的 `run_id` 由 `logging` 附加。 [标识符与错误的日志规则](types.md#对其他模块的要求)
- i18n：`app` 不产生文字；`AppError` 码与 `AppEvent` 中的状态由 `ui` 映射到键。

## 验收与测试

覆盖旧项目与设置、保存顺序与冲突、项目锁与监听、关闭失败后重试、订阅恢复和依赖边界。文件系统验收使用 macOS 默认大小写不敏感的 APFS。

验收项如下，运行 `cargo test -p app`。使用模块假实现、临时目录和 `master` 版本生成的脱敏项目副本。用虚拟时钟和受控完成顺序验证竞争条件。

| 场景 | 验收 |
|---|---|
| 打开、编辑、撤销、保存、重开 | 旧项目和设置可原地打开，节点 ID、坐标、端口、素材引用及未知设置键保留。覆盖当前项目、项目列表与场景列表的迁移。 |
| 保存顺序与冲突 | 499 ms 未写入，最后一次编辑后 500 ms 提交。保存期间编辑或撤销，旧提交只能更新磁盘修订号。后续快照使用新基准；同路径别名共用保存队列。注入写入错误、外部修改与移动。验证重开、独占另存、确认覆盖、覆盖前的二次修改及关闭失败后的编辑和租约保留。 |
| 项目锁与监听 | 同一根的别名不能绕过跨进程编辑锁。另一个项目可打开，原进程退出后可重试。覆盖自己的保存、外部替换和删除、重扫、监听中断及旧项目迟到事件。 |
| 项目包 | 无有效画布时目标不出现。覆盖取消、损坏候选、同名目标竞争、有效旧包完整发布及发布后登记。 |
| 文件操作 | 同时删除两个画布只能成功一次。覆盖递归删除、忽略素材和会话目录、候选损坏或不可读、批准已过期以及删后仍有待保存快照。移动活动或撤销历史中使用的素材被拒。 |
| 剪贴板 | 最新令牌、过期令牌、旧运行时令牌。同项目保留相对引用，跨项目仅允许无工作区文件引用的快照。验证节点插件不可用、复制正文快照且拒绝粘贴时画布不变。 |
| 设置恢复 | 文件缺失可启动，损坏、权限失败和其他 IO 失败分别可见。失败时原件完整，无自动覆盖和落盘临时默认值。 |
| 任务与审批 | 用模块返回 ID 的假实现验证首次轮询前已登记。排队取消仅发布一次 `Cancelled`；取消分别与已确定的成功、失败竞争时保留原结果。发布者可持续写入，有界订阅变慢返回 `ResyncRequired`。重取当前游标时同时见到最新进度、待处理审批和已完成任务。另覆盖订阅交界、重复回答、切换项目和关闭视图。 |
| Agent 与旧项目 | 本地假供应商返回思考、工具调用和后续文本。经 `AppHandle` 启动真实运行，将批准的画布修改提交到当前会话，验证可撤销、保存并重开。覆盖流中取消、等待提问时取消、旧项目迟到提交、订阅重取及磁盘修订冲突。会话和附件经真实 `workspace` 读写，`master` 写入的会话文件只读且字节不变。命令与补丁（仅 macOS）：批准、拒绝、中止三种答复；取消与项目切换使审批失效；`Scheduled` 运行不登记审批；沙箱外写入与保护路径写入被拒；命令改动项目文件后已打开画布出现外部变更提示；补丁写入经 `workspace` 且无外部变更提示。 |
| 媒体与场景恢复 | 假供应商模拟发送后超时、5xx 和检查点写失败，保留结果未知状态，除供应商明确支持的幂等重试外，不自动重复提交。重启优先复用远端 ID 和已校验产物。场景和媒体先写文件后改引用，注入局部失败后恢复接续。 |
| 启动与退出 | 模块失败可降级。调度实例独占、认领落盘后派发，强制退出重开不会重放结果未知的自动化。日志最后有界刷盘并报告降级或超时。 |
| 运行时桥接与画布槽位 | 用不带 Tokio 上下文的执行器（`futures::executor::block_on`）调用全部异步 `AppHandle` 方法不 panic；一个画布的长命令执行期间，`subscribe`、`canvas_view` 与其他画布的命令不被阻塞；`canvas_view` 返回的快照与槽位发布的快照 `Arc::ptr_eq`。2k 与 5k 节点画布的命令耗时和视图读取记录在变更说明中。 |
| 锁目录与启动 | `lock_directory` 与 `startup_directory` 的三平台环境快照用例，含缺失、空和相对路径；日志初始化失败时应用仍启动、能力快照含 `app.logging_unavailable`、启动失败文件存在；锁目录解析失败只让 `open_project` 失败。 |
| 项目根与监听范围 | 安装、数据、锁目录的祖先被拒绝；`.agent` 与 `assets` 下的变更不触发已打开画布的读取；大小写不同的路径在不区分大小写的文件系统上等同。 |
| 项目库 | 新建空画布独占创建、带消息的非空文件夹被拒绝、重定位替换列表项、移除不删文件、离开项目时等待与取消在途操作、丢弃后关闭。 |
| 旧路由入口 | 每个入口的成功、越界路径、取消与失败；导出、克隆、聊天图片使用本地假服务和临时目录。 |
| 连接器装配 | 持久授权按摘要保存且配置变更后失效；旧连接器设置导入的映射表逐行断言，`sse` 被跳过，旧键保留；其余场景见[装配施工单](../tasks/connectors.md#t7-应用装配与无界面验收)。 |
| 依赖边界 | 用 `cargo metadata --locked --no-deps` 核对 `app` 的直接依赖。验证不含 `gpui`、`ui`、`library/*`。 |

对话框、通知和 `openflow://` 协议注册在 [ui](ui.md) 与平台层验收。

供应商与 Agent 的无界面整体验收须使用真实 `providers`、`agent`、`canvas`、`workspace`，用本地假供应商控制协议响应及提交次数。可选外部能力经对应端口注入测试替身。执行项见 [装配施工单](../tasks/app.md#8-供应商与-agent-装配)。

## 待定问题

- **未保存内容的恢复副本**位置与格式：属于用户数据，写入须经 `workspace`；建议放项目的 `.openflow/recovery/`（待所有者确认目录约定）。恢复副本尚未纳入本规格的数据格式与任何保存语义。
- **数据目录的默认位置**（所有者问题）：旧版在 macOS 与 Windows 使用安装目录旁的 `data`，Linux 使用 `<appData>/openflow/data`，`OPENFLOW_DATA_DIR` 优先。选项：保留旧位置，旧用户原地打开（建议，符合“能打开旧数据”）；或改用各平台标准用户数据目录并提供一次性复制。依赖 `ui` 启动方构造 `AppConfig`。
- **协议链接 `openflow://`**：安装链接的排队与确认在 `app`，注册在平台层（`ui`）；Windows 注册表与 macOS Info.plist 的分工。
- **TrumanMap 与主应用的装配方式**见 [TrumanMap 窗口方案](trumanmap.md#进程与窗口)。
