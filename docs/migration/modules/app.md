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
| `apps/server/src/routes/workspaces/files/read.ts`（`snapshot`、`maxBytes`）、`apps/web/src/lib/workspaceFiles.ts` 的 `readTextSnapshot`、`writeTextSnapshot`，`apps/web/src/pages/workspace/panels/document/documentSession.ts` 的 `createDocumentSession` | 文本快照读取（至多 20 MiB，按 BOM 识别 `utf-8`、`utf-8-bom`、`utf-16le`、`utf-16be`，严格解码，含 `\0` 视为二进制），带 `expectedRevision` 与原编码写回 | 大小上限、编码识别与写回保留编码、无法解码时拒绝打开且不改原文件、保存绑定打开时的修订，见[文档会话](#文档会话) | HTTP 外壳与 SHA-256 修订字符串（改用 `FileRevision`） |
| `apps/server/src/utils/assets/index.ts` 的 `getAssetsDirectory`、`writeAssetFile`、`createAssetDirectory`、`moveAsset`、`removeAsset`、`importAssetFile`、`queryAssets`；`apps/server/src/routes/assets/{list,mkdir,read,remove,rename,save}.ts` | 全局素材库：数据目录下 `assets/`，单文件 100 MB，移动文件夹不得进入自身子树，查询分页每页至多 50 项、每页至多扫描 2000 项、名称与路径不区分大小写包含匹配、最多 64 层 | 根位置、限额、移动与删除规则、查询语义，见[全局素材库](#全局素材库) | 进程内游标表与 HTTP 路由 |
| `apps/web/src/pages/workspace/panels/canvas/canvasDrop.ts` 的 `importCanvasSource`、`importCanvasFiles`、`getCanvasFileType`；`packages/nodeScaffold/src/workspaceFiles.ts` 的 `uploadNodeFile`；`apps/web/src/pages/workspace/panels/canvas/components/assetLibrary.vue` 的 `saveAsset`、`uploadFiles` | 素材或外部文件放入画布：按 MIME 与扩展名分为图像、音频、视频、文本，复制到 `assets/<节点 ID>/<UUID>.<扩展名>` 并创建 `remote-<种类>Node`，多个文件每个错开 32 px，文本文件以 `textSnapshot` 内嵌；节点输出存入素材库：批量时按标签命名并以 ` (n)` 顺延，不覆盖已有文件 | 节点类型、数据字段、落盘路径、偏移、单项失败不影响其余项，见[全局素材库](#全局素材库) | 浏览器拖放数据类型与 `File` 对象 |
| `apps/web/src/stores/settings.ts` 的 `customProviders`、`getMediaCostReminder`、保存时的 `customProviders` 与 `mediaProviderConfigs` 字段；`apps/web/src/components/settings/panels/languageModel/addCustomProviderDialog.vue` 的 `fetchModels`、请求头与 URL 校验；`apps/web/src/components/settings/panels/mediaModel/index.vue` | 文本供应商增删改与拉取模型列表；媒体供应商配置与旧 `.ts` 供应商的删除；费用提醒 `mediaCostReminders.<供应商 ID>`（`remindersEnabled` 缺省为真，`reminderAmount` 缺省 30） | 设置键与字段、校验规则、费用提醒的缺省与触发条件，见[供应商与模型设置](#供应商与模型设置) | 拉取 `aiModels` 的服务端缓存、多租户字段、媒体供应商源码编辑 |
| `packages/nodeShared/src/useNodeGeneration.ts` 的 `useNodeGeneration`、`apps/web/src/lib/mediaCostReminder.ts` 的 `confirmMediaCost`、`packages/nodes/textNode/src/index.vue` 的 `generateText`、`packages/nodes/*/src/index.vue` 的 `handles` 与 `node.data` | 节点级生成：媒体节点的任务状态（`submitting`、运行、中断、结果未知、失败、取消）与保存时机；文本节点按 `prompt`、`model` 与入边引用流式生成到正文；报价总额超过提醒值时请求确认 | 每种节点的输入端口与数据字段、引用内容缺失时不提交、费用确认语义，见[画布运行编排](#画布运行编排) | Vue 组合式函数与节点内工具注册 |
| `apps/web/src/components/agent/index.vue` 的 `removeConversation`、`apps/web/src/components/agent/menu.vue` 的 `renameHistory` | 历史对话的重命名与移除（删除 `.agent/sessions/<文件>`） | 重命名、移除当前会话后回到空会话，见[界面支撑接口](#界面支撑接口) | 文件名正则校验改为 `SessionFile` 校验 |
| `apps/web/src/pages/workspace/panels/document/components/workspaceSearch.vue` 的 `findMatches`、`search`、`replaceSelected`、`isCanvasText`；`apps/web/src/pages/workspace/panels/document/index.vue` 的 `replaceSearchFile` | 工作区磁盘全文搜索（字面匹配、大小写开关、跳过已知二进制后缀 / 含 `\0` / 不支持编码 / 画布 JSON / 超 2 MiB 文件；硬上限 1000 目录、1000 文件、20 MiB 文本、500 处匹配；可取消返回部分结果与前 5 项读取错误）与逐文件替换（校验原文与修订、跳过超限文件、拒绝画布 JSON、停止不回滚已完成文件） | 匹配语义、各类跳过规则、四项硬上限、部分结果、取消不回滚、逐文件结果分类；原生版有意额外跳过 `.agent/`（忽略大小写），避免搜索或替换内部会话数据，见[项目全文搜索与替换](#项目全文搜索与替换) | Vue 弹窗状态、纯前端串行 HTTP 扫描 |
| `apps/server/src/utils/personalization.ts` 的 `readDocument`、`saveDocument`、`isMemoryEnabled`、`maxDocumentLength`；`apps/server/src/routes/settings/personalization/{get,save}.ts`；`apps/server/src/agent/runtime/resources.ts` 的 `createAgentResources`；`apps/web/src/components/settings/panels/personalization/index.vue` 的 `deleteMemory` | 数据目录 `AGENTS.md` 与 `memories/memory.md` 的读写（20 000 字符上限、读取剥离 UTF-8 BOM、拒绝符号链接与非普通文件、修订冲突不覆盖）、`personalization.memoryEnabled` 开关（缺省 `true`）与清空本地记忆 | 文件位置、20 000 字符上限、BOM 剥离、符号链接与文件类型校验、修订冲突语义、`personalization.memoryEnabled` 关闭时不注入记忆且不删文件；原生版删除记忆改经 `workspace` 删除文件（缺失幂等成功），不再写入空文件占位，见[个性化文档与本地记忆](#个性化文档与本地记忆) | HTTP 路由、`x-openflow-workspace` 头与 `node:crypto` 直接文件操作 |
| `apps/server/src/agent/mentionSources.ts` 的 `queryMentionNodes`、`mentionNodeOutputs`、`createCanvasMention`、`mentionAssetType`；`apps/server/src/agent/mentionFiles.ts` 的 `listMentionCanvases`、`queryStoredMentionNodes`、`storedMentionOutput`、`selectMentionAsset`；`apps/web/src/components/agent/mentionMenu.vue` | `@` 引用候选分页（当前画布节点、其他画布列表与节点、全局素材库目录与文件；每页默认 20、至多 50、每页至多扫描 2000 节点；离线画布至多缓存 2 份 / 256 MiB；游标绑定修订与查询词）与解析为 `AgentMention`（文本至多 400 000 字节 / 100 000 字符，素材非空且至多 100 MiB） | 来源划分、标签截断与输出展开规则、分页与扫描上限、游标失效条件、引用大小限制与解析结果形状，见[界面支撑接口](#界面支撑接口) | HTTP 路由与 Vue 虚拟列表状态 |
| `apps/web/src/pages/home/pages/projects/index.vue` 的 `renameProject`、`exportProject`；`apps/web/src/stores/workspace.ts` | 项目列表重命名（仅改登记显示名，拒绝空白）、未打开项目导出 ZIP、建议导出文件名清洗（非法字符与控制字符替换为 `_`、截断 120 字符、去尾部点与空格、空名或 Windows 保留名回退为 `Openflow` 再加 `.zip`） | 显示名更新规则、未打开项目免租约只读导出、文件名清洗正则与保留名清单，见[界面支撑接口](#界面支撑接口) | Axios / Blob 下载包装与浏览器保存触发 |
| `packages/tools/canvas/src/runtime.ts` 的 `nodeToolPermissionsSchema`、`isNodeToolAllowed`；`apps/web/src/stores/settings.ts` 的 `agentNodeTools` | 设置键 `agentNodeTools`：`allowImage`、`allowVideo`、`allowAudio`（均缺省 `true`）与 `imageToolNames`、`videoToolNames`、`audioToolNames`（每项至多 100 个名称，匹配 `^[a-z][a-zA-Z0-9]{0,63}$`）；检查工具名时剥离前导 `node:`，分别控制内置 `generateImage`/`generateVideo`/`generateAudio` 及对应附加列表 | 精确设置键名、字段缺省值、名称校验与 `node:` 前缀剥离逻辑，见[Agent 装配](#agent-装配) | Zod schema 包装与 Vue computed |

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

`ApprovalRequest` 是 `app` 的非穷尽枚举，连接器相关变体为 `ProcessLaunch { server, digest }`、`NonLoopbackHttp { server, digest }`、`BundleInstall { plan }`、`BundleRemoval { bundle }`、`RuntimeProbe { kind, path }`；Agent 相关变体为 `AgentCommand { approval }` 与 `AgentPatch { approval }`，分别携带 `agent` 的 `CommandApproval` 与 `PatchApproval`，由 `QuestionSink::approve` 的适配器转换，`agent` 自己的 `ApprovalRequest` 不对外重导出。画布运行的费用确认变体为 `GenerationCost`，见[画布运行编排](#画布运行编排)。`PendingApproval` 含请求 ID、所属项目、任务或会话和 `ApprovalRequest`，先写入待处理表再通知 `ui`。`ConnectorGrant { server, scope, digest, granted_at_ms }` 是 `connectors.grants` 中的持久授权记录，`scope` 为 `ProcessLaunch` 或 `NonLoopbackHttp`，`digest` 是 [connectors](connectors.md#持久授权) 的 `ApprovalDigest`。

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

供应商完成仅表示产物已交给 `app`。媒体产物经 `workspace` 落盘，由 `app` 记录每项固定索引、预定路径、校验信息与已完成的写入；画布节点运行在产物落盘后把结果写入目标节点并保存，`GenerationRequest::target` 记录的画布路径与节点 ID 供恢复核对。恢复先检查本地文件的身份、大小和哈希，产物齐全时直接补做本地挂接。产物不齐时将已验证的索引交给 `providers`，按原索引合并缺失项。冲突文件保留。挂接前记录目标画布、节点、原引用与目标引用，保存后才发布成功。重启若已看到目标引用，直接确认已挂接。若仍是原引用且目标身份和保存基准仍有效，可应用一次挂接。无法确认状态时保留产物并报告冲突。场景保存同样先发布场景与素材，再改画布引用。

装配时从已验证的供应商设置构造注册表，并将内置适配器、模板和可用的 Wasm 适配器交给 `providers` 使用同一提交路径。`app` 以 `workspace` 的设置修订保护配置更新，凭据交给客户端使用。旧 `.ts` 供应商的迁移信息提供文件名、供应商 ID 和迁移状态，原始文件与配置保留供用户迁移。恢复检查点时核对原供应商与任务身份。适配器未安装或无法解释旧恢复数据时，保留检查点和已写产物，将未知结果交给任务中心。只有 `app` 从已授权输入重建并核验原请求后，才将可用于幂等重试的请求传给 `MediaClient::resume`。

宿主为实际使用的供应商连接计算 `connection_revision`。以本地验证密钥对无歧义编码的已解析连接配置（供应商 ID、协议、目标地址、账户及实际认证材料）计算 HMAC-SHA-256，仅保存认证标记。密钥由宿主经 `workspace` 在私有数据目录独占创建并限制访问，所有进程读取同一把已发布的密钥。每次装配重新从实际生效配置计算，避免外部编辑保留旧标记时误判连接。恢复核对标记和适配器身份，标记缺失或不匹配时只复用已校验的本地产物，其余结果保留为未知。更改无关设置不影响标记。原始配置和密钥不进入任务记录、会话投影或日志。

### Agent 装配

`app` 从当前项目会话解析 Agent 会话、画布和已授权资源。新运行先由 `agent` 返回待启动句柄，`app` 将任务和运行 ID 绑定到已验证的范围后调用 `RunHandle::start`。如果绑定失败，放弃或取消该句柄。子 Agent 继承父运行的授权上限，自动化按持久认领时核验的项目绑定，两者也须完成各自运行登记后才能派发。模型配置经 `ModelResolver` 按所选供应商和模型解析，真实模型流经 `TextClient` 接入。每次运行的工具集由 `ToolProvider` 在运行开始时固定。工具每次提交前复核项目、运行和能力授权。画布工具把参数转成已有命令，在同一会话队列提交，结果进入原有撤销栈。只读计划期间，工具执行及委派均受同一份只读授权约束。

会话、附件和自动化端口经 `workspace` 打开相应的项目根或数据根。逐层验证已有目录，目录缺失时使用 `Workspace::create_directory`。会话更新绑定读取时的文件身份与内容修订，冲突保留磁盘版本并报告。自动化调度租约与项目编辑租约使用独立的锁命名空间，关闭应用时先停止派发并等待运行收尾。提问和审批使用[任务中心](#任务中心)的作用域与快照契约，过期回复和切换项目后的旧工具提交均失败。

命令与补丁：每次运行开始时，`ExecutionHost::environment` 按作用域返回执行环境，保护路径取当时项目的全部画布文件和 `.agent/`。`AgentCommand`、`AgentPatch` 审批作为待处理审批登记，只接受批准、拒绝、中止三种答复，不提供会话级或前缀级放行；取消、超时、项目切换、运行结束使其失效，之后的答复返回 `agent.approval_invalid`。`Scheduled` 运行没有审批通道，`app` 不为它登记审批。沙箱内命令改动的项目文件对 `app` 等同外部修改：命令结束后 `app` 对所有已打开画布各做一次与重扫通知相同的修订比较（见[项目打开与锁](#项目打开与锁)的监听规则），有未保存编辑的画布走同一冲突保护。`apply_patch` 的写入经 `WorkspaceFiles` 落盘，不是外部修改。

取消通过任务 ID 传到对应运行。画布命令进入既有编辑队列后，在提交前再次核对取消状态和授权。保留已经提交的会话条目和画布命令，已提交的画布操作仍使用正常的撤销入口。工具返回 `agent.tool_result_unknown` 时，保留结果未知状态，停止后续工具派发。订阅丢失后，任务和审批经应用快照恢复，正在生成的内容经 Agent 会话快照恢复。

文本模型适配复用连接标记规则。发生同 ID 的连接配置变更时，适配器拒绝用新连接发送带旧连接推理回放数据的请求。请求校验和构造使用同一份已验证配置快照，防止验证后更换发送目标。

`ToolProvider` 在每次运行开始时读取设置路径 `["settings", "agentNodeTools"]`（读取时兼容顶层 `agentNodeTools` 回退；`allowImage`、`allowVideo`、`allowAudio` 均缺省为 `true`；`imageToolNames`、`videoToolNames`、`audioToolNames` 均缺省为空数组，每类至多 100 项，每项须匹配 `^[a-z][a-zA-Z0-9]{0,63}$`）。判断某个节点工具是否允许时先剥离可选的前导 `node:` 前缀：`allowImage` 为 `false` 时拒绝 `generateImage` 与 `imageToolNames` 中的工具；`allowVideo` 为 `false` 时拒绝 `generateVideo` 与 `videoToolNames` 中的工具；`allowAudio` 为 `false` 时拒绝 `generateAudio` 与 `audioToolNames` 中的工具。设置项格式异常时忽略无效条目且不放宽已关闭的开关。提示资源中的全局说明与本地记忆由[个性化文档与本地记忆](#个性化文档与本地记忆)定义的同一组路径提供。

### 文档会话

文档会话是画布以外的项目文本文件（Markdown、纯文本、字幕等）的打开实例，供 [ui](ui.md) 的文档面板使用。`DocumentId` 与 `CanvasId` 一样只在当前进程内有效，项目切换、关闭或重新载入后旧 ID 不再指向新会话；同一文件系统等价路径共用一个打开实例。

| 归属 | 内容 |
|---|---|
| `app` | 相对路径、打开时的目录项键、磁盘内容修订 `FileRevision`、编码、外部变更与最近保存错误 |
| `ui` | 编辑缓冲、是否有未保存修改、撤销历史、视图模式 |

- **打开**：经 `Workspace::read_limited` 读取至多 20 MiB，超出返回 `workspace.file_too_large`。按前导 BOM 识别 `utf-16le`（`FF FE`）、`utf-16be`（`FE FF`）、`utf-8-bom`（`EF BB BF`），无 BOM 视为 `utf-8`，并以纯 Rust 严格解码（遵循 [text](text.md) 编码约定）：UTF-8 / UTF-8 BOM 拒绝非法字节序列与 `\0` 字节；UTF-16 LE / UTF-16 BE 剥离 2 字节 BOM 后经 `char::decode_utf16` 严格解码，拒绝奇数字节长度、孤立代理项与解码出的 `\0` 字符（同步拦截 UTF-32 LE BOM `FF FE 00 00`）。无法解码或属于不受支持的编码返回 `app.unsupported_text_encoding`，原文件不改动。
- **保存**：`save_document` 接收 `ui` 的完整文本，按打开时的编码写回并严格保留对应 BOM（`utf-8` 无 BOM，`utf-8-bom` 写回 `EF BB BF`，`utf-16le` 写回 `FF FE` 与 `str::encode_utf16` 小端字节，`utf-16be` 写回 `FE FF` 与 `str::encode_utf16` 大端字节），以已知磁盘修订为 `WriteMode::Overwrite.expected` 并经 `Workspace::write_checked` 校验目录项键。成功后更新磁盘基准并发布 `DocumentSaved`；修订不一致返回 `app.conflict`，`DocumentSaveState::external_change` 给出已核实的磁盘状态。`SaveResolution` 的三种处置与画布相同：`Reload` 重新读取并换发新 `DocumentId`（`edit_revision` 在文档中不使用，传 0），`SaveCopy` 独占新建副本，`Overwrite` 只对确认时观察到的修订覆盖。防抖与自动保存由 `ui` 决定，`app` 对同一文档的写入串行，后到的写入等待在途写入结束后以新的磁盘基准比较。
- **外部变更**：[项目打开与锁](#项目打开与锁)的监听规则同时覆盖已打开文档：路径通知只读取匹配的文档，修订不同或目标缺失时发布 `ExternalChange { path, change }` 并写入 `DocumentSaveState::external_change`。`app` 不持有编辑缓冲，因此只报告磁盘变化，是否重载由 `ui` 按是否有未保存修改决定。
- **关闭**：`close_document` 释放会话并等待在途写入。项目关闭与切换不检查文档的未保存修改，`ui` 须先处理自己的缓冲。项目关闭时注销全部文档会话。
- **文件操作**：重命名、移动或删除已打开的文档沿用[项目文件操作](#项目文件操作)对画布的协调：暂停该文档的写入，成功后更新会话路径或注销会话。

### 全局素材库

全局素材库是数据目录下的 `assets/` 目录，与项目内的 `assets/` 无关。`app` 在首次使用时经 `workspace` 创建它，并经 `Workspace::open_directory_root` 取得独立根，所有读写都在这个根内校验路径与符号链接。`AssetPath` 是素材库根内的相对路径，与 `WorkspacePath` 同一语法；空路径表示根目录，根目录本身不能被重命名或删除（`workspace.protected`）。

| 操作 | 规则 |
|---|---|
| `list_assets` | 无查询词时列出一个目录的直接子项，按 `AssetSort` 排序（目录优先；`Name` 按名称升序，`ModifiedNewest` 按修改时间降序，`Size` 按文件字节大小降序且目录无大小，均以名称升序作为平局次序）；`ModifiedNewest` 与 `Size` 排序需要 `stat` 每一项，单目录至多 5000 项，超出时只返回前 5000 项并置 `truncated`。有查询词时经 `Workspace::list_page` 递归检索（语义见 [workspace](workspace.md#数据目录素材库与私有临时根)），只返回文件，每页至多 50 项，游标失效返回 `workspace.stale_cursor`，调用方重新查询。`AssetTypeFilter` 按扩展名与 MIME 归类为图像、视频、音频、文档、3D 和其他 |
| `asset_file_source` | 返回经校验的只读来源（规范绝对路径、大小、MIME、修改时间），视图直接读取，与 `project_file_source` 相同 |
| `import_assets` | 把用户选择的外部文件逐个经 `Workspace::import_external` 复制到目标目录，单文件 100 MiB；同名时按 ` (n)` 顺延，不覆盖。任务逐项报告成功与失败，一项失败不影响其余项，取消后已导入的文件保留 |
| `create_asset_directory`、`rename_asset` | 独占创建；重命名即移动，目标存在返回 `workspace.already_exists`，把文件夹移入自身子树返回 `app.asset_move_into_self` |
| `delete_asset` | 与 `delete_project_entry` 相同：先 `prepare_deletion`，再按 `ui` 已取得的确认执行，文件夹删除须 `recursive` 为真 |
| `add_asset_to_canvas`、`import_files_to_canvas` | 素材或外部文件放入当前项目画布。按 MIME 与扩展名分为图像、音频、视频、文本，其他类型返回 `app.asset_unsupported_type`；画布可用节点中没有对应的 `remote-<种类>Node` 时返回 `app.node_type_unavailable`。媒体文件复制到项目 `assets/<节点 ID>/<UUID>.<扩展名>`，节点 `data` 为 `{ label: 文件名, outputs: { <种类>: { dataType, value: { url, mimeType } } } }`；文本文件读入 `textSnapshot`。多个文件从放置点起每个错开 32 px，全部节点以一条 `CanvasCommand::Batch` 提交，进入同一撤销项；单项复制失败时删除该项已复制的文件并在结果中报告，其余项照常创建 |
| `save_selection_to_assets` | 把选中节点的输出写入素材库目录：媒体输出复制原文件，文本输出写为文件。`SaveToAssets::output_id` 为 `Some(id)` 时仅导出多输出节点中对应的单个输出，为 `None` 时导出选中节点的全部可用输出。单个输出使用调用方给定的文件名，批量时以节点标签为名并按 ` (n)` 顺延，均以独占创建写入，同名冲突按单项失败报告 |

素材库的变更不发布 `AppEvent`：素材库页面在每次操作结果返回后重新列出当前目录。外部程序对素材库的修改只在重新列出时可见。素材的来源（由哪个节点生成）不被记录，`AssetEntry` 只提供文件本身的信息；图像尺寸与媒体时长由 `ui` 在解码预览时取得。

### 画布运行编排

画布运行把一张画布上若干节点的生成按依赖顺序串起来，对应界面的「运行」「从此运行」「仅此节点」。节点自身的生成仍是单个任务：媒体节点走 `generate`，文本节点走一次非 Agent 的文本请求；编排本身是一个 `TaskHandle<CanvasRunOutput>`，取消它会取消所有未结束的节点任务。

**范围。** `RunScope::Node(id)` 只运行该节点；`Downstream(id)` 运行该节点及沿连线可达的全部下游节点；`All` 运行画布上全部可运行节点。范围内的节点按连线做拓扑排序，存在环时整个运行在提交任何请求前返回 `app.canvas_cycle`。分组节点与不可运行的节点不参与排序以外的工作，它们的输出原样作为下游输入。

**可运行节点与输入。** 节点类型取 `Node::node_type`。输入取自所有连到该节点 `in` 端口、且源输出类型与端口声明相符的入边：值为源节点 `data.outputs` 中与入边 `sourceHandle` 同名的项，文本节点没有内嵌输出时读取其 `textSnapshot` 或 `textPath` 正文。引用按 `data.referenceOrder.in` 记录的顺序排列，未记录的接在后面，第 N 个引用对应提示词中的 `{{ref N}}`。文本请求中每个引用以 `{{ref N}}` 开头，`STRING` 引用其后换行接正文，`FILE` 引用读为 `参考文档：<路径>` 加正文，媒体引用以文件内容附上；媒体请求中的参考媒体以项目内文件路径传给 `providers`，单个至多 100 MiB 且 MIME 须与类型相符。拼接规则以 `master:apps/server/src/utils/ai/index.ts` 与 `master:apps/server/src/utils/media/generation.ts` 为准。

| 节点类型 | 运行 | 输入与数据字段 |
|---|---|---|
| `remote-textNode` | `prompt` 非空且有 `model` 时运行：按 `model` 解析文本模型，发送 `prompt` 与入边引用，流式写入正文 `assets/<节点 ID>/content.md`（`textPath`），每 250 ms 至多提交一次 `PatchNodeData` | 入边 `STRING`、`IMAGE`、`VIDEO`、`FILE`；请求上限沿用 [providers](providers.md#master-参考) 的单次文本生成上限 |
| `remote-imageGenerationNode`、`remote-videoGenerationNode`、`remote-audioGenerationNode` | 用 `prompt`、`model` 与各自参数（`size`、`ratio`、时长、音色等 `other` 字段）构造 `MediaRequest`，经 `generate` 提交并绑定到该节点 | 图像生成：`IMAGE`、`STRING`；视频生成：`IMAGE`、`VIDEO`、`AUDIO`、`STRING`；音频生成：图像或音频至多一个，`STRING` 不限 |
| `remote-imageNode`、`remote-videoNode`、`remote-audioNode`、无 `prompt` 的 `remote-textNode` | 不运行，状态为 `Skipped` | 现有输出供下游使用 |
| `remote-frameAnalysisNode`、`remote-trumanMap` 与插件节点 | 不运行，状态为 `Skipped` | 由 [media](media.md)、[trumanmap](trumanmap.md)、[plugins](plugins.md) 各自装配后接入 |

任一引用为空（源节点在本次运行中失败、被跳过且没有输出、`STRING` 为空白、或媒体文件不存在）时，该节点不提交请求，状态为 `Failed(app.node_input_missing)`；源节点结果未知时下游为 `Blocked`。媒体节点经 `GenerationRequest::with_target(canvas, node)` 绑定挂接目标，节点 `data.mediaTask` 记录任务 ID 与状态（单任务为对象，多段任务为数组，与 `master` 相同），产物按[媒体恢复](#媒体恢复)的规则写入节点输出并保存后才算成功；文本节点的正文经 `workspace` 写入后才算成功。画布打开时，`data.mediaTask` 中尚未结束或未挂接的任务按任务 ID 交给 `resume_generation`，不重新提交。

**并发与失败。** 同一层（拓扑序中互不依赖）的节点并发提交，同一次运行至多 4 个节点同时在途。某节点失败或结果未知时，只停止它的下游，其余分支继续；运行结束时 `CanvasRunOutput` 列出每个节点的终态。同一节点已在另一运行中时，新运行把它记为 `Blocked` 并不重复提交；`RunScope::Node` 指向运行中的节点返回 `app.node_running`，指向不可运行的节点返回 `app.node_not_runnable`。画布关闭、项目切换或重新载入取消该画布的全部运行。

**报价与费用确认。** `quote_generation` 用节点即将提交的 `GenerationRequest` 构造 `PriceRequest`（参考素材只传元信息）调用 `MediaClient::price`，单次期限 8 秒；`app` 持有报价缓存：至多 500 项，成功结果缓存 30 秒，失败结果缓存 5 秒，`fresh` 为真时绕过缓存。返回 `None` 表示供应商不提供报价。`ProviderPrice::total_amount` 缺失时按 [providers](providers.md#master-参考) 的 `getQuoteTotal` 规则从展示价与提示解析总额。媒体节点提交前，读取设置路径 `["settings", "mediaCostReminders", "<供应商 ID>"]`（读取时兼容顶层 `mediaCostReminders` 回退），若 `remindersEnabled` 不为假且报价总额大于 `reminderAmount`（缺省 30），登记 `ApprovalRequest::GenerationCost` 并等待答复；同一节点的多段任务以总额合并后只确认一次。批准则提交，拒绝或中止则该节点为 `Cancelled`，其下游为 `Blocked`。报价失败或无法得到总额时不询问，直接提交。同一供应商的确认按顺序逐个登记，前一个确认改变提醒值后，后续确认按新值重新判断。「不再提醒此供应商」与修改提醒值由 `ui` 经 `MediaProviderChange::SetCostReminder` 写入后再答复。

**状态与重订阅。** 每个节点的运行状态变化发布 `NodeRunChanged`，进度只在状态内携带，按[界面支撑接口](#界面支撑接口)的规则合并。`node_run_states` 返回一张画布上全部有记录的节点状态，供订阅落后或画布面板重开后恢复。状态记录在画布会话内，画布关闭即丢弃；已提交的媒体任务仍在任务中心，结果未知的节点在重开后由 `ui` 按任务快照呈现核对入口。

### 界面支撑接口

以下接口只为 `ui` 读取或修改已有数据，不引入新业务规则。

- **待处理交互读取。** `QuestionChanged` 与 `ApprovalChanged` 只携带 ID。`pending_question`、`pending_approval` 是 O(1) 的同步读取，返回当前仍待处理的条目，已结束的返回 `None`。
- **进度合并。** 50 ms 合并按任务（`TaskId`）独立计时：同一任务只改变 `TaskProgress` 的 `TaskChanged`，距该任务上一次发布不足 50 ms 时只更新任务表，在 50 ms 窗口结束时发布一次最新快照；`TaskState` 变化、终态、提问和审批立即发布且从不合并。`NodeRunChanged` 中仅进度变化的更新按 `(CanvasId, NodeId)` 遵循同一规则合并。配合 `run_canvas` 至多 4 个并发活动节点的上限，任意时刻进度事件速率不超过 `4 × 20 = 80` 条/秒，大规模画布（如 1000 节点按 4 并发分批运行）不会让 256 容量的事件通道频繁返回 `ResyncRequired`。
- **会话、技能与自动化。** `list_agent_sessions` 调用 `agent` 的 `list_sessions` 列出当前项目的会话，`master` 写入的会话以只读项出现。重命名先 `open_agent_session(Some(file))`，再发 `AgentCommand::Rename`。`delete_agent_session` 先关闭该会话，再经 `prepare_deletion` 删除 `.agent/sessions/` 下对应的 `.jsonl` 文件，由 `ui` 事先取得确认；会话正在运行时返回 `app.session_running`，它是项目唯一的会话时返回 `app.last_session`。`list_skills` 返回 `SkillCatalog` 为当前项目加载的技能。`automations` 与 `update_automation` 转发 `agent` 同名方法，作用于当前项目。
- **引用候选。** `mention_candidates` 为输入框的 @ 菜单分页列出可引用对象，来源三种：当前画布的节点、另一张画布的节点（先列出项目画布，再列出所选画布的节点）、全局素材库的目录与文件。节点按 `data.label`（缺省为节点 ID，截断到 255 字符）匹配查询词，有多个输出的节点展开为每个输出一项，输出类型取自 `data.outputs` 与源端口声明。每页至多 50 项（缺省 20），游标绑定画布编辑修订与查询词，画布变化后返回 `app.stale_cursor`；素材来源沿用 `list_assets` 的检索与游标。`resolve_mention` 把一个候选变成 `AgentMention`：画布候选生成 `MentionSource::Canvas`，`STRING` 输出读取 `textPath` 正文；素材候选生成 `MentionSource::Asset`。候选对象已不存在返回 `app.not_found`，没有可用输出的节点返回 `app.node_input_missing`。行为以 `master:apps/server/src/agent/mentionSources.ts` 为准。
- **项目概览。** `project_overview` 对一个已登记的项目目录做只读、有上限的扫描：在项目 `assets/` 下（至多 4 层、2000 项）找最近修改的图像作为封面，统计根目录与子目录中（同样的上限，跳过 `assets` 与 `.agent`）以画布头识别的画布文件数，最近打开时间取项目登记的 `last_opened_at`。目录不存在返回 `app.not_found`，扫描达到上限时数量为下限并置 `truncated`。不打开项目、不取租约。项目登记（新建、打开、重定位、移除、改名）变化后发布 `ProjectsChanged`。`rename_project` 只改项目登记的显示名（`ProjectRegistry::rename`），不改目录与文件，空白名称返回 `workspace.invalid_name`。`export_registered_project` 导出一个已登记、未必打开的项目：以只读方式打开其根并调用与 `export_project` 相同的项目导出 ZIP，不取编辑租约；当前打开的项目先等待在途保存再导出。`project_export_file_name` 生成保存对话框的建议文件名：把 `<>:"/\|?*` 与控制字符替换为 `_`，截断到 120 个字符，去掉末尾的点与空格，结果为空或是 Windows 保留名（`con`、`prn`、`aux`、`nul`、`com1`–`com9`、`lpt1`–`lpt9`，不区分大小写，可带扩展名）时用 `Openflow`，再加 `.zip`。
- **新建画布与排版。** `create_canvas` 以独占创建写入空画布（内容同新建项目的 `画布1.json`），再按 `open_canvas` 打开。`arrange_canvas` 按[项目文件操作](#项目文件操作)的排版规则执行，`measured` 是 `ui` 测得的节点尺寸。
- **供应商与模型设置**见下一节。
- **余额。** `media_balance` 调用 `MediaClient::balance`，单次期限 20 秒；`app` 按供应商与连接修订保存最近一次快照，`fresh` 为假时直接返回快照（`from_cache() == true`），为真或无快照时重新查询并更新快照。供应商不支持余额查询时返回 `providers.unsupported`。
- **界面测试支撑（`test-support` 特性）。** 启用 Cargo 特性 `test-support` 时暴露 `app::test_support` 模块：提供可记录调用与预置应答的假 `PlatformPorts`（`RecordingPlatformPorts`）、使用临时数据目录与安装目录启动真实 `App` 的测试支架（`TestAppHarness`），以及脚本化文本/媒体供应商挂钩（`ScriptedTextProvider`、`ScriptedMediaProvider`），供 `ui` 的无网络集成测试装配。默认构建不编译该模块且不引入测试专用依赖。

#### 供应商与模型设置

所有兼容 `master` 的客户端设置统一存放在 `settings.json` 的顶层 `"settings"` 对象下（完整路径约定见[数据格式](#数据格式)）：文本供应商位于 `["settings", "customProviders"]`，媒体供应商配置位于 `["settings", "mediaProviderConfigs", <供应商 ID>]`，费用提醒位于 `["settings", "mediaCostReminders", <供应商 ID>]`（读取时兼容顶层同名键回退，写入统一落入 `["settings", ...]`），字段与兼容规则见 [providers 数据格式](providers.md#数据格式)。读写经 `workspace` 的设置修订与 `set_if`，只改动涉及的路径与条目，所有兄弟键、未知根键和条目内的未知字段保留；修订已变化返回 `app.conflict`。

- `text_provider_settings` 返回全部文本供应商（`ProviderConfig` 加是否已存密钥，不返回密钥本身）和设置修订。`apply_text_provider_settings` 接收 `TextProviderChange`：新增或替换一个供应商（含模型清单与可选新密钥，密钥缺省时沿用已存的值）、删除一个供应商、修改一个模型。提交前按 [providers](providers.md#master-参考) 的规则校验 URL（仅 HTTP(S)，无凭据、查询与片段）、Provider ID 格式（`^[A-Za-z0-9][A-Za-z0-9._-]*$`）与跨供应商大小写不敏感唯一、请求头名称与值、供应商内模型 ID 唯一，失败返回 `providers.invalid_config`。
- `discover_text_models` 用草稿配置（未保存的地址、协议、请求头与密钥）调用 `TextClient::list_models`，结果不写设置。它同时是密钥验证：`providers.unauthorized` 表示密钥无效或无权限。草稿中密钥缺省时用同 ID 已存的密钥。
- `media_provider_settings` 返回注册表中每个媒体供应商的 `ProviderDescriptor`、`["settings", "mediaProviderConfigs"]` 中的配置（不含密钥值）、每个模型是否可用（供应商已配置必填字段即可用）、费用提醒和旧 `.ts` 供应商清单（文件名、供应商 ID、SHA-256、配置键）。`apply_media_provider_settings` 接收 `MediaProviderChange`：写入或清除一个供应商的配置字段与密钥、修改费用提醒、删除一个旧 `.ts` 供应商文件（`confirmation` 须等于文件名，否则返回 `app.legacy_provider_confirmation_required`）。

插件、本地模型、媒体处理与场景的设置接口随对应模块装配；连接器操作见 `issues/app-connectors-integration.md`。

### 项目全文搜索与替换

对当前打开项目的磁盘文本文件执行字面子串搜索与按文件批量替换，所有文件读写经 `workspace` 完成，不跟随符号链接。两者均要求已打开项目（否则返回 `app.no_project`）且查询文本非空（否则返回 `app.invalid_search_query`）。

**搜索（`search_project_text`）。**

- **匹配方式**：字面子串匹配（非正则），由 `case_sensitive` 控制大小写敏感性；不区分大小写时使用 Unicode 小写折叠并保留在原文 UTF-8 字节中的准确匹配区间。
- **遍历与跳过**：从项目根起按广度优先顺序遍历（同目录按 `WorkspacePath` 字典序排序），跳过：
  - 名为 `.agent` 的目录（ASCII 大小写不敏感；与 `master` 不同，原生版明确排除 `.agent/` 以免检索或改写 Agent 会话与附件数据）；
  - 已知二进制扩展名（不读取内容，直接计入 `skipped_binary`）：`png`、`jpg`、`jpeg`、`webp`、`gif`、`bmp`、`avif`、`ico`、`tif`、`tiff`、`pdf`、`mp3`、`mp4`、`wav`、`flac`、`ogg`、`m4a`、`m4v`、`webm`、`mov`、`avi`、`mkv`、`zip`、`rar`、`7z`、`gz`、`tar`、`exe`、`dll`、`bin`、`wasm`、`woff`、`woff2`、`ttf`、`otf`、`sqlite`、`db`、`doc`、`docx`、`xls`、`xlsx`、`ppt`、`pptx`、`psd`（ASCII 大小写不敏感）；
  - 超过 `2 MiB`（`2 * 1024 * 1024` 字节）的文件（经 `Workspace::read_limited` 判定，计入 `skipped_large`）；
  - 含 `\0` 或无法按[文档会话](#文档会话)受支持文本编码严格解码的文件（计入 `skipped_binary`）；
  - 画布 JSON 文件（`.json` 后缀且经 `canvas::is_canvas_header` 或顶层 `"openflowCanvas": true` 判定，计入 `skipped_canvas`）。
- **硬上限**：每次搜索至多列出 `1000` 个目录、检查 `1000` 个文件、累计读取 `20 MiB`（`20 * 1024 * 1024` 字节）解码文本、收集 `500` 处匹配。触达任一上限即停止遍历，置 `truncated() == true` 并记录触发的 `TextSearchLimit`。某文件因触达总匹配上限而未能收集全部匹配时，该文件的 `exceeded_cap()` 为 `true`。
- **结果、错误与取消**：每份命中文件返回 `WorkspacePath`、`FileRevision`、`TextEncoding`、`matches`（1-based `line` 与 `column`、UTF-8 字节区间 `match_range`、含匹配前至多 60 字符与匹配后至多 100 字符的 `snippet`）及 `exceeded_cap`。单目录或单文件读取失败不中断遍历，累计 `read_failures` 并保留前 5 条 `TextSearchReadError`。通过 `TaskHandle::cancel()`、项目切换或关闭取消时立即停止遍历，任务中心记录 `TaskState::Cancelled`，`TaskHandle::result()` 返回 `Ok(TextSearchReport)`（携带已收集的部分结果且 `cancelled() == true`）。进度以 `StageCode` `"app.text_search"` 经 50 ms 合并发布。

**替换（`replace_project_text`）。**

- **串行执行与校验**：按请求顺序逐文件执行，先校验文件非画布 JSON、未标记 `exceeded_cap` 且 `expected_matches` 非空且区间有序不重叠（违反则返回 `ReplaceFileOutcome::Failed(AppError)`，错误码 `app.replace_mismatch`）。随后经 `workspace` 读取当前磁盘快照，先比较 `expected_revision`（不一致或文件缺失返回 `ReplaceFileOutcome::SkippedConflict`），再解码并核对每处 `expected_matches` 在当前文本中的内容（不一致或区间越界返回 `ReplaceFileOutcome::SkippedMismatch`），全部相符后按原 `TextEncoding` 编码并以 `Workspace::write_checked`（绑定读取时的 `WorkspaceEntryKey` 与 `WriteMode::Overwrite { expected: Some(expected_revision) }`）原子写入；并发冲突返回 `ReplaceFileOutcome::SkippedConflict`，其他写入错误返回 `ReplaceFileOutcome::Failed(error)`。
- **与已打开文档会话的协调**：若目标文件匹配当前项目中已打开的[文档会话](#文档会话)（同一 `WorkspaceEntryKey` 或等价路径），替换操作先等待该文档的在途 `save_document` 完成并在同一文档串行锁内执行校验与写入。由于编辑缓冲归 `ui` 持有，写入成功后 `app` 不静默推进会话的磁盘基准修订号，而是把新修订号写入 `DocumentSaveState::external_change` 并发布 `AppEvent::ExternalChange { path, change: Some(ExternalFileChange::Modified { revision }) }`：无未保存修改的文档标签由 `ui` 自动重载，有未保存修改的标签显示磁盘变更提示而不丢失用户草稿。
- **停止与不回滚**：每个文件开始前检查取消信号与项目归属；经 `TaskHandle::cancel()`、项目切换或关闭停止时，已写入的文件**不回滚**，未开始的文件标记为 `ReplaceFileOutcome::NotProcessed`，`stopped()` 为 `true`，任务中心记录 `TaskState::Cancelled`，`TaskHandle::result()` 返回 `Ok(TextReplaceReport)`。已进入原子写入阶段的单文件等待该次写入完成后再停止后续文件。进度以 `StageCode` `"app.text_replace"` 经 50 ms 合并发布。

### 个性化文档与本地记忆

`app` 是数据目录下两份跨项目个性化 Markdown 文档的唯一所有者，设置页与 [Agent 装配](#agent-装配) 的 `SkillCatalog` 适配器共用本节的读写逻辑，全部操作经 `workspace` 的数据目录根执行：

| 目标枚举 | 相对路径（数据目录下） | 对应的 `PromptResources` 字段 |
|---|---|---|
| `PersonalizationDocument::Agents` | `AGENTS.md` | `global_instructions` |
| `PersonalizationDocument::Memory` | `memories/memory.md` | `memory` |

项目内指令文件（`<项目根>/.agent/AGENTS.md` 或 `<项目根>/AGENTS.md`）仍由 `SkillCatalog` 从当前项目根读取并写入 `PromptResources::instructions`，与上述两份全局文档分离。

- **安全与格式约束**：`workspace` 逐组件校验路径，拒绝任何符号链接（包括 `memories` 目录与目标文件本身）及非普通文件，返回 `workspace.symlink_rejected` 或 `workspace.unsupported_entry`。读取时文件不存在视为有效空文档（`content` 为 `""`，`exists() == false`，修订号为缺失哨兵 `PersonalizationRevision::missing()`）；存在时先经 `Workspace::read_limited` 限制最多 `20_000 * 4 + 3` 字节（超出返回 `app.document_too_large`），严格按 UTF-8 解码（非法字节返回 `app.invalid_utf8`），剥离前导 UTF-8 BOM（`\u{feff}`），再核对 Unicode 字符数不超过 `20_000`（超出返回 `app.document_too_large`）。写入前同样剥离前导 UTF-8 BOM 并校验字符数不超过 `20_000`，以无 BOM UTF-8 写入；写入 `Memory` 前按需经 `Workspace::create_directory` 创建 `memories/` 目录。
- **读取与并发保存**：`personalization_document` 返回 `PersonalizationSnapshot`。`save_personalization_document` 对同一目标在进程内串行：当 `expected` 为缺失哨兵时以 `WriteMode::CreateNew` 写入，期间已有文件返回 `app.conflict`；当 `expected` 持有 `FileRevision` 时以 `WriteMode::Overwrite { expected: Some(revision) }` 原子替换，磁盘修订变化或文件已被删除返回 `app.conflict`，不覆盖磁盘内容。成功后返回包含规范化文本与最新修订的 `PersonalizationSnapshot`。
- **删除本地记忆**：`delete_local_memory` 在 `ui` 取得用户明确确认后调用，经 `workspace` 的 `prepare_deletion` 与 `remove` 删除 `<数据目录>/memories/memory.md`，原样保留 `AGENTS.md`；目标文件原本不存在时幂等返回 `Ok(())`。若路径为符号链接或非普通文件，拒绝操作并返回对应 `workspace.*` 错误。
- **开关与 Agent 装配**：本地记忆开关存储在设置路径 `["settings", "personalization", "memoryEnabled"]`（读取时兼容顶层 `personalization.memoryEnabled` 回退；布尔值，缺省 `true`）。开关设为 `false` 时不删除 `memories/memory.md`，仅使 `SkillCatalog::load` 将 `PromptResources::memory` 置为 `None`。当 `AGENTS.md` 或 `memories/memory.md` 因损坏、超长或非法编码无法读取时，`SkillCatalog::load` 记录结构化 `warn`（仅记 `error.code`，不记正文与路径）并省略对应内容，避免阻塞对话。

### 播放器与媒体工具装配

`MediaInput` 只接受项目相对路径、全局素材相对路径或指定画布和节点的输出 ID。项目和节点来源在调用受理时绑定项目身份、画布会话、节点与输出；使用 `workspace` 解析相对路径、检查普通文件、取得目录项键与内容修订。素材库路径使用自己的授权根。历史输出仍用相同的节点输出规则解析，不把外部 URL、绝对路径或 UI 的 `ProjectFileSource::absolute_path` 交给解码器。

跨进程解码使用 `PrivateTemporaryRoot` 打开的私有会话目录，`workspace` 把经授权读出的文件快照独占写入该目录；`media` 只接收此暂存路径或受上限限制的字节。媒体文件按 100 MiB 输入上限拒绝超额，字幕输入至多 8 MiB，拒绝空文件。暂存文件名由应用通过受支持扩展名生成，复制前先取得并发名额，始终只允许一份媒体源快照在内存复制，写入完成后释放读缓冲。取消或超时先关闭子进程再清理本次文件。路径越界、符号链接、非普通文件和修订失配返回稳定错误；播放中的文件替换不会改变已打开的快照。

`open_media_player` 在 Tokio 上准备快照并调用 [media 播放器契约](media.md#播放)。播放器句柄持有临时目录和取消令牌，关停后才移除暂存，句柄释放、项目退出或画布关闭都会终止所属会话。全局素材库播放器独立于项目退出，在查看器关闭或应用退出时释放。控制方法和单订阅者最新快照读取可以在 GPUI 执行器调用。 `seek` 返回立即申请的定位代次；播放器和 UI 都拒绝早于当前定位代次的快照，帧归属随快照携带。高频帧与波形走独立返回值，禁止把像素或音频样本写入 `AppEvent`。现有 `auto/system` 模式可使用已检测的 FFmpeg，不要求先打开 FFmpeg 设置或下载安装功能。无法直接解码且具备安全转码条件时，由同一播放会话准备经 [media](media.md) 约束的兼容预览，进度随播放器状态发布，取消则停止转换。

**处理与发布。** `start_media_operation` 将类型化工具交给 `media`、文本模型、生成供应商或本地模型；`AlignSubtitles` 的第二源独立经过 `MediaInput` 验证。长操作用 [任务中心](#任务中心) 管理。开始时捕获源文件修订、目标画布会话、关联源节点与输出；结果只落在本次任务的私有输出目录。发布前重新核对类型、尺寸与大小、文件数量、相对路径、项目租约、画布会话及绑定源；旧会话、目标删除、源输出或磁盘修订已变化返回 `app.stale_edit`。用当前会话队列串行完成素材发布和 `CanvasCommand::Batch`，复用 [放入画布的数据字段](#全局素材库)，每批仅一个撤销项。开始发布前接受取消；发布已开始时收尾本批，防止挂空引用。失败只清理本次独占创建且未被画布引用的产物，始终保留源文件和编辑；清理失败单独记录结构化错误。

**帧分析。** 任务开始前选择关键帧、视频片段与原音轨输出，基于同一授权源快照完成检测和所选产物。按旧版规则把场景编号分成每组 12 项，生成 `S01`、`M01`、`A01` 系列输出，在同一批命令中发布。AI 辅助由已选文本模型执行，参考提示最多 2000 个 Unicode 标量，先完成本地检测再执行辅助；无模型或失败时保留本地报告和错误状态。转写接入已装配的 Whisper，只在该操作使用本地模型；未装配或未就绪时返回该模块的稳定错误。片段重拍使用现有生成、询价、费用确认与结果未知链路；只有真实供应商支持重拍时允许提交，不能由本地裁剪替代。

### 离屏场景预览与取景

`render_scene_preview` 根据已打开的画布与节点核对预览类型。全景源从该节点当前已授权的图片输出取得；按文件修订读取受限图像字节，不接受外部或相对上级路径。打光与多角度使用对应 `scene` 类型。后台惰性创建共享设备，按画布、节点、输入修订串行处理同一预览的请求。取消、节点变更、画布被替换或关闭后放弃结果；预算、字节格式与 GPU 错误采用 [scene](scene.md#设备与预览读回) 的契约。交给 UI 的是一次请求的 `PreviewFrame`，无平台纹理、队列或窗口句柄。设备失败使场景预览能力降级，其余 UI 和媒体播放可以照常工作。

`start_scene_capture` 使用 `scene` 计算固定 1280×720 的 1、4 或 12 格取景和所选拼图布局。后台产出 PNG 后核对原画布和源节点、源修订，按旧版避让规则在原节点附近为整组结果找位置。经 `workspace` 独占发布并以一条 `CanvasCommand::Batch` 创建图片节点，应用播放器装配相同的取消与清理边界。结果只返回节点 ID，不把渲染字节放进任务中心。仅预览无需打开白模预演，也无需媒体或 Bevy 运行时。

### 白模预演会话与画布装配

首页列表直接经 `ProjectRegistry::{scenes,register_scene,rename_scene,forget_scene}` 管理。重命名只改列表显示名；移除只取消登记。显式新建或生成使用已选择的空文件夹；经 `WorkspaceRoot::open` 绑定目录身份与会话专用编辑租约，同一目录不可同时变成两个编辑会话。已有场景只读取并解析 `白模预演.json`；损坏文件返回 `trumanmap.invalid_scene` 并保留原件。生成路径把已验证的描述、比例、时长和参考图交给已有 Agent 装配，先独占发布空场景再登记，避免空壳登记。任一步失败报告已独占写入的文件；重试先校验现有文件，拒绝覆盖外来修改。附图校验 4 张、10 MiB/张、20 MiB/轮，实际格式仅 PNG/JPEG/WebP/GIF，建议文本与旧版模型/推理档位走既有供应商配置。

`open_truman_studio` 通过 [TrumanMap 进程协议](trumanmap.md#进程与窗口) 启动随应用一起发行的伴随程序。只允许经安装根验证的固定可执行文件。同一个会话重复打开时激活既有窗口。对于画布来源，绑定原项目编辑租约、`CanvasId`、节点 ID 与场景目录项；保存先经 `SceneStorage` 发布经验证的素材，再按场景修订原子保存，最后在同一原画布会话提交旧字段引用更新。保存失败保留未保存编辑和原引用；画布提交失败允许针对同一已保存场景安全重试。首页来源仅更新场景目录，无权向当前任意打开的画布导出。取封面只读取已提交场景目录中的固定 `truman-cover.png`；节点内场景使用 `assets/<节点 ID>/truman-cover.png`。`app` 经 `workspace` 校验读取既有 320×180 PNG，缺少封面返回 `None`，不启动编辑器，也不依赖 scene。

关闭、切换项目或退出时应用请求伴随程序关闭，并等待正常保存或用户取消；取消或保存失败则保留原会话。伴随进程崩溃时只恢复最后已提交的场景，记录失效并清理本会话暂存，不自动重放保存或启动。关停有界，子进程与管道回收后才释放场景专用租约。未发行伴随程序或 GPU 不可用时仅降级白模预演。

导出分为兼容用户选择的 `SaveTarget` 保存和从画布节点来源显式导出到原画布。格式分别验证 PNG、MP4、UTF-8 Markdown 或 HTML；导出到画布只使用受支持的图片、视频和文本节点，不把 HTML 作为可执行界面。临时输出由 `app` 核对并经 `workspace` 发布。批量到画布时按场景总览列与每镜一行布局，在目标原节点旁避让已有节点，沿用 [播放器与媒体工具装配](#播放器与媒体工具装配) 的一次提交与失败清理。已验证的独立场景文件只能导出到用户选择的保存目标。

### 生命周期

启动顺序为：解析启动记录目录，打开安装目录，初始化进程级日志，解析锁目录，读取全局设置并恢复上次活动项目，装配插件与业务模块。自动化调度仅由持有数据目录租约的实例启动，按 [agent](agent.md) 的契约持久化认领后才能派发，重启复查未完成的认领，不重新执行结果未知的操作。

关闭时先停止接收新工作，停止调度并取消可取消的活动任务。限时等待终态和检查点，尚待确认的付费结果保留检查点。下次启动重建可恢复状态，供应商网络恢复通过 `resume_generation` 显式发起。遇到保存失败时返回错误并保留会话，调用方可处置后重试。关闭时先关闭连接器：停止新派发，经 `McpClient::close` 与 `BrowserClient::shutdown` 在期限内回收子进程。项目切换同样对旧项目作用域的浏览器所有者调用 `close_owner`，并使其浏览器视图句柄失效。关闭业务模块之后在后台有界 `flush` 日志，按 [logging](logging.md) 的结果区分完整写入、降级和超时，再释放日志 guard。

### 数据目录、凭据与更新

默认数据目录是平台标准用户目录：macOS `$HOME/Library/Application Support/Openflow`，Windows `%LOCALAPPDATA%\Openflow\data`，Linux `${XDG_DATA_HOME:-$HOME/.local/share}/openflow/data`。显式 `--data-dir` 只接受绝对路径并优先于默认值；开发构建需要仓库 `data/` 时由启动方显式传入。不探测、复制或迁移 Toonflow 或旧安装旁 `data/`；既有文件保持原状，用户可显式指定数据根并打开项目。`StoragePaths` 返回实际数据、安装与日志目录，启动方和「关于」直接显示该结果。

供应商 API Key 由 `app` 写入系统凭据库。`settings.json` 的文本与媒体供应商条目只保存 `apiKeyRef`（`keyring:v1:text-provider:<id>` / `keyring:v1:media-provider:<id>`）；读取时经 `CredentialStore` 取回，运行路径使用内存中的 `Secret`。凭据库不可用返回 `app.credential_store_unavailable`，绝不把密钥回退写入设置。旧数据中的明文 `apiKey` 在读取时继续可用，在该供应商首次成功保存时迁入凭据库并改写为引用。

更新渠道、当前版本、更新端点和签名公钥由构建期元数据注入。`app` 启动后由 UI 触发检查；支持的渠道使用 `cargo-packager-updater` 的清单、下载和 minisign 签名校验，`.deb` 不提供应用内更新，开发构建显示无更新源。更新检查、下载和安装都是后台任务，可通过 `TaskHandle` 取消；失败保留当前安装与版本，状态经 `AppEvent::UpdateChanged` 发布。生产签名密钥、发布清单与安装产物不属于本轮验收。

### 降级与失败

项目监听、启动时恢复上次项目或读取设置失败，通过 `CapabilityUnavailable` 降级，并保留在当前能力快照中。日志初始化失败不阻止启动：应用在没有日志的情况下继续，能力快照登记 `app.logging_unavailable`，并调用 `logging::record_startup_failure` 向启动记录目录写入启动失败文件（文件名、内容与覆盖规则见 [logging](logging.md#启动失败文件)）。启动记录目录在日志初始化前由 `startup_directory(environment)` 解析（macOS `$HOME/Library/Application Support/Openflow Startup`，Windows `%LOCALAPPDATA%\Openflow\startup`，Linux `$XDG_STATE_HOME/openflow/startup` 或 `$HOME/.local/state/openflow/startup`）。写入失败只记入能力快照。`workspace` 无法打开项目时保留无项目状态并提示原因。设置缺失以初始值正常启动。设置损坏显示 `workspace.settings_corrupt`，原件留在原路径，应用可用临时默认设置运行并暂停持久化。权限和其他读取失败分别显示其 IO 错误，等恢复后重开。全局设置和项目登记的更新经 [workspace](workspace.md#设置文件与项目列表) 合并保存。

## 契约（Contracts）

接口覆盖旧项目保存和任务交付链路。

### 对外提供

项目与画布接口如下。数据目录、安装目录与日志目录由 `app` 解析并交给启动方，锁目录由应用在日志启动后解析。每个进程初始化一次日志和应用。

```rust
pub struct StoragePaths { }
impl StoragePaths {
    pub fn resolve(data_directory: Option<PathBuf>) -> Result<Self, AppError>;
    pub fn data(&self) -> &Path;
    pub fn installation(&self) -> &Path;
    pub fn logs(&self) -> &Path;
}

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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CanvasId { }
impl CanvasId {
    pub fn as_u64(self) -> u64;
}
impl std::fmt::Display for CanvasId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result;
}
pub struct CanvasView { }
impl CanvasView {
    pub fn id(&self) -> &CanvasId;
    pub fn path(&self) -> &WorkspacePath;
    pub fn document(&self) -> &CanvasDocument;
    pub fn edit_revision(&self) -> u64;
    pub fn content_revision(&self) -> u64;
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
    UpdateChanged {
        status: UpdateStatus,
    },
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
    pub fn storage_paths(&self) -> StoragePaths;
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
    pub async fn create_project_file(&self, path: &WorkspacePath) -> Result<(), AppError>;
    pub async fn write_project_file(&self, path: &WorkspacePath, text: &str, expected: Option<FileRevision>) -> Result<FileRevision, AppError>;
    pub async fn import_attachment(&self, source: PathBuf) -> Result<Attachment, AppError>;
    pub async fn import_node_file(&self, canvas: &CanvasId, node: &NodeId, source: PathBuf, expected_content_revision: u64) -> Result<CanvasChange, AppError>;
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
    pub async fn apply_connector_command(&self, expected: ConnectorSettingsRevision, command: ConnectorSettingsCommand) -> Result<ConnectorSettingsSnapshot, AppError>;
    pub fn start_connector_operation(&self, operation: ConnectorOperation) -> Result<TaskHandle<ConnectorOperationResult>, AppError>;
    pub fn connector_operation_result(&self, task: &TaskId) -> Result<Option<ConnectorOperationResult>, AppError>;
    pub async fn watch_connector_browser(&self, session: BrowserSessionId) -> Result<ConnectorBrowserView, AppError>;
    pub fn update_status(&self) -> UpdateStatus;
    pub fn check_update(&self) -> Result<TaskHandle<UpdateStatus>, AppError>;
    pub fn download_update(&self) -> Result<TaskHandle<UpdateStatus>, AppError>;
    pub fn install_update(&self) -> Result<TaskHandle<UpdateStatus>, AppError>;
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
    AgentCommand { approval: CommandApproval },
    AgentPatch { approval: PatchApproval },
    GenerationCost {
        canvas: CanvasId,
        node: NodeId,
        provider: String,
        total: f64,
        price: String,
        reminder: CostReminder,
    },
}

pub struct PendingApproval { }
impl PendingApproval {
    pub fn id(&self) -> &ApprovalId;
    pub fn request(&self) -> &ApprovalRequest;
    pub fn project(&self) -> Option<&ProjectSummary>;
    pub fn task(&self) -> Option<&TaskId>;
    pub fn session(&self) -> Option<&SessionHandle>;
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

#[derive(Clone, Debug, Default)]
#[non_exhaustive]
pub struct SettingsPatch { }
impl SettingsPatch {
    pub fn new(values: Map<String, Value>) -> Self;
    pub fn with_value(self, key: impl Into<String>, value: Value) -> Self;
    pub fn with_path(self, path: Vec<String>, value: Value) -> Self;
    pub fn values(&self) -> &Map<String, Value>;
    pub fn paths(&self) -> &[(Vec<String>, Value)];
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

pub trait CredentialStore: Send + Sync {
    fn get(&self, key: &CredentialKey) -> Result<Option<Secret<String>>, AppError>;
    fn set(&self, key: &CredentialKey, secret: &Secret<String>) -> Result<(), AppError>;
    fn delete(&self, key: &CredentialKey) -> Result<(), AppError>;
}

#[non_exhaustive]
pub enum UpdateStatus {
    Unavailable { channel: String, reason: String },
    PackageManager { channel: String },
    Idle { channel: String, checked_at_ms: Option<u64> },
    Checking { channel: String },
    UpToDate { channel: String, version: String, checked_at_ms: u64 },
    Available { channel: String, version: String, notes: Option<String> },
    Downloading { channel: String, version: String, received: u64, total: Option<u64> },
    Downloaded { channel: String, version: String },
    Installing { channel: String, version: String },
    Failed { channel: String, error: AppError },
}
```

- `TaskSnapshot` 提供最新进度、取消状态和终态摘要。`Failed` 与 `ResultUnknown` 携带 `AppError`。`PendingQuestion` 和 `PendingApproval` 提供请求 ID、所属对象及表单或审批内容。`CanvasSaveState` 提供画布 ID、当前编辑是否未保存、最近保存错误及已核实的外部变更。变更事件中 `None` 表示此前的变更提示已清除，重订阅可从快照读取最新状态。
- 五个连接器方法的参数、失败边界和 `ConnectorOperationResult` 由 [connectors](connectors.md#宿主装配契约) 定义，`app` 在此列出并实现；其中 `ConnectorOperation` 另含 `ImportLegacySettings`，结果另含 `LegacyImport(LegacyImportReport)`。`ConnectorSettingsSnapshot::view()` 返回不含凭据的类型化投影；UI 通过 `ConnectorSettingsCommand` 修改 MCP 服务、A2A 登记、浏览器、搜索与抓取设置，不组装 `connectors` 私有 JSON。`ConnectorSettingsChange` 保留给内部迁移与契约测试。
- `CredentialStore` 是 `app` 持有的系统凭据后端端口；默认实现使用 `keyring`，`TestAppHarness` 注入内存替身。供应商密钥只以 `apiKeyRef` 出现在设置中。
- `UpdateStatus`、`UpdateConfig` 与三个更新任务入口见[数据目录、凭据与更新](#数据目录凭据与更新)；`Cargo.toml` 的构建期变量提供渠道、端点与公钥。
- `TaskHandle<T>` 是所有长任务入口的统一返回；`send_agent_message`、`generate`、`clone_project`、`export_project` 与连接器操作都返回它，其中 `T` 为各自的输出类型。
- `update_settings` 与 `apply_connector_settings` 使用调用方观察到的修订。修订发生变化时返回 `app.conflict`，此次更新不写入。`SettingsPatch` 支持经 `with_value` 写入单段根键（保持向后兼容），以及经 `with_path` 写入多段嵌套路径（如 `["settings", "ui", "theme"]`）。先按 `values()` 的迭代顺序应用根键，再按 `paths()` 的添加顺序应用嵌套路径。经 [`SettingsStore::set_many_if`](workspace.md#设置文件与项目列表) 一次提交，保留无关字段。`with_path` 的空路径或空路径段，以及路径中的非对象中间段，均返回 `workspace.invalid_settings_value`，整个补丁不写入。空补丁仍核对磁盘修订。
- `resume_generation` 按既有任务 ID 查询、校验产物或恢复附加。并发请求共享已运行的恢复任务。无恢复证据时返回 `app.task_not_resumable`，保留结果未知状态。
- `open_agent_session` 在当前项目中打开指定会话，或在 `file` 为空时创建会话。`master` 写入的会话和格式不受支持的会话只出现在列表中，打开返回 `agent.session_invalid`。`SessionFile`、`SessionHandle`、`SessionSnapshot`、`EventStream` 和 `SessionDelivery` 经 `app` 重导出。订阅和发送均验证会话属于当前项目。Agent 会话订阅落后返回 `SessionDelivery::ResyncRequired`，通过 `subscribe_agent_session` 取新的快照与流。
- `AgentMessage` 绑定已打开的会话、可选的当前画布、消息和运行选项。`UserMessage` 与 `RunOptions` 经 `app` 重导出。`SendOutcome::Prepared` 分配新的应用任务 ID，`Queued` 返回已登记运行对应的任务句柄。`AgentOutput` 返回运行 ID、会话和终态摘要。
- `apply_agent_command` 验证会话仍属于当前项目，重导出 `AgentCommand`。`AgentCommandResult` 返回 `SessionChanged(SessionSnapshot)`、`Branched(SessionHandle)` 或 `Started(TaskHandle<AgentOutput>)`。启动类命令和发送共用待启动句柄的任务登记、作用域绑定及启动顺序。
- `AppEvents::next` 返回 `None` 表示订阅已结束。`ResyncRequired` 后停止交付旧订阅中的增量。恢复流程由 `ui` 重新调用 `subscribe`，用新快照更新界面。
- `SaveResolution::Overwrite` 的 `None` 只表示用户确认时目标缺失，提交仍使用独占新建。实时变更导致挂起冲突失效时返回新的冲突。
- 其余方法按对应业务契约补全。
- `PlatformPorts` 是 `ui`/平台提供的端口，用于让 `app` 保持无 GPUI；测试用假实现。端口见[需要的端口](#需要的端口)。
- `AppError` 是 [types](types.md) 的通用错误。业务 crate 的类型化错误由各自 crate 实现 `From` 转换；`logging` 的 `LogError` 由 `app` 用普通函数转换，保留稳定码并把原因链记为 `causes`；`app` 自己的失败使用 `app.*` 码。`ui` 按码本地化。

界面支撑接口如下，设计见[文档会话](#文档会话)、[全局素材库](#全局素材库)、[画布运行编排](#画布运行编排)、[界面支撑接口](#界面支撑接口)、[项目全文搜索与替换](#项目全文搜索与替换)与[个性化文档与本地记忆](#个性化文档与本地记忆)。`ui` 渲染所需的业务类型一并重导出；日志类型不重导出，`ui` 直接依赖 `logging`。

```rust
pub use types::{ErrorCode, ErrorId, ExternalMessage, ParamValue, StageCode};
pub use canvas::{ArrangeScope, Edge, EdgeId, NewConnection, Node, NodeStyle, Size};
pub use agent::{
    AgentMention, AgentQueue, AgentStats, Automation, AutomationCommand, AutomationInput,
    AutomationRun, AutomationRunStatus, AutomationSchedule, AutomationSource, Checklist,
    ChecklistItem, ChecklistStatus, CommandStream, ContextUsage, DeliveryMode, GoalCommand,
    GoalState, GoalStatus, MentionSource, MessagePart, ModelSelection, PatchFileView, PatchPhase,
    PeerMessageView, PlanState, QueueCommand, QueuedMessage, QuestionField, ReportView,
    SessionMessage, SessionMessageRole, SessionRevision, SessionSummary, SkillEntry,
    SubAgentStatus, SubAgentView, ToolCallView, ToolStatus, UserMessageView,
};
pub use providers::{
    AudioReference, AudioRequest, DiscoveredModel, ImageRequest, KeyBalance, MediaInput,
    MediaInputSource, MediaProviderConfig, MediaSelection, MediaSource, MediaTimeouts, MediaType,
    ModelConfig, Protocol, ProviderBalance, ProviderConfig, ProviderDescriptor, ProviderModel,
    ProviderModelType, ProviderPrice, ReasoningEfforts, ReferenceMode, ReferenceSlot,
    ThinkingLevel, VideoMode, VideoRequest,
};

pub fn project_export_file_name(name: &str) -> String;

impl AppHandle {
    pub fn pending_question(&self, id: &QuestionId) -> Option<PendingQuestion>;
    pub fn pending_approval(&self, id: &ApprovalId) -> Option<PendingApproval>;

    pub async fn list_agent_sessions(&self) -> Result<Vec<SessionSummary>, AppError>;
    pub async fn delete_agent_session(&self, file: &SessionFile) -> Result<(), AppError>;
    pub async fn list_skills(&self) -> Result<Vec<SkillEntry>, AppError>;
    pub async fn automations(&self) -> Result<Vec<Automation>, AppError>;
    pub async fn update_automation(&self, command: AutomationCommand) -> Result<Vec<Automation>, AppError>;
    pub async fn mention_candidates(&self, query: MentionQuery) -> Result<MentionPage, AppError>;
    pub async fn resolve_mention(&self, candidate: MentionCandidateRef) -> Result<AgentMention, AppError>;

    pub async fn text_provider_settings(&self) -> Result<TextProviderSettings, AppError>;
    pub async fn apply_text_provider_settings(&self, expected: SettingsRevision, change: TextProviderChange) -> Result<TextProviderSettings, AppError>;
    pub fn discover_text_models(&self, draft: TextProviderDraft) -> Result<TaskHandle<Vec<DiscoveredModel>>, AppError>;
    pub async fn media_provider_settings(&self) -> Result<MediaProviderSettings, AppError>;
    pub async fn apply_media_provider_settings(&self, expected: SettingsRevision, change: MediaProviderChange) -> Result<MediaProviderSettings, AppError>;
    pub fn media_balance(&self, provider: &str, fresh: bool) -> Result<TaskHandle<ProviderBalanceSnapshot>, AppError>;

    pub async fn open_document(&self, path: &WorkspacePath) -> Result<DocumentView, AppError>;
    pub fn document_view(&self, document: &DocumentId) -> Result<DocumentView, AppError>;
    pub async fn save_document(&self, document: &DocumentId, text: String, resolution: Option<SaveResolution>) -> Result<DocumentView, AppError>;
    pub async fn close_document(&self, document: &DocumentId) -> Result<(), AppError>;

    pub async fn create_canvas(&self, path: &WorkspacePath) -> Result<CanvasView, AppError>;
    pub async fn arrange_canvas(&self, canvas: &CanvasId, scope: ArrangeScope, measured: Vec<(NodeId, Size)>, available: Option<Size>) -> Result<CanvasChange, AppError>;
    pub async fn project_overview(&self, directory: &Path) -> Result<ProjectOverview, AppError>;
    pub async fn rename_project(&self, directory: &Path, name: &str) -> Result<ProjectSummary, AppError>;
    pub fn export_registered_project(&self, directory: &Path, target: SaveTarget) -> Result<TaskHandle<ProjectExport>, AppError>;

    pub async fn list_assets(&self, directory: &AssetPath, query: AssetQuery) -> Result<AssetPage, AppError>;
    pub async fn asset_file_source(&self, path: &AssetPath) -> Result<AssetFileSource, AppError>;
    pub fn import_assets(&self, sources: Vec<PathBuf>, directory: AssetPath) -> Result<TaskHandle<AssetImportReport>, AppError>;
    pub async fn create_asset_directory(&self, path: &AssetPath) -> Result<(), AppError>;
    pub async fn rename_asset(&self, from: &AssetPath, to: &AssetPath) -> Result<(), AppError>;
    pub async fn delete_asset(&self, path: &AssetPath, recursive: bool) -> Result<(), AppError>;
    pub async fn add_asset_to_canvas(&self, canvas: &CanvasId, assets: Vec<AssetPath>, position: Point) -> Result<CanvasImportReport, AppError>;
    pub async fn import_files_to_canvas(&self, canvas: &CanvasId, sources: Vec<PathBuf>, position: Point) -> Result<CanvasImportReport, AppError>;
    pub async fn save_selection_to_assets(&self, canvas: &CanvasId, request: SaveToAssets) -> Result<AssetSaveReport, AppError>;

    pub fn run_canvas(&self, canvas: &CanvasId, scope: RunScope) -> Result<TaskHandle<CanvasRunOutput>, AppError>;
    pub fn node_run_states(&self, canvas: &CanvasId) -> Result<Vec<(NodeId, NodeRunState)>, AppError>;
    pub fn quote_generation(&self, request: GenerationRequest, fresh: bool) -> Result<TaskHandle<Option<ProviderPrice>>, AppError>;

    pub fn search_project_text(&self, request: TextSearchRequest) -> Result<TaskHandle<TextSearchReport>, AppError>;
    pub fn replace_project_text(&self, request: TextReplaceRequest) -> Result<TaskHandle<TextReplaceReport>, AppError>;

    pub async fn personalization_document(&self, target: PersonalizationDocument) -> Result<PersonalizationSnapshot, AppError>;
    pub async fn save_personalization_document(&self, target: PersonalizationDocument, expected: &PersonalizationRevision, text: String) -> Result<PersonalizationSnapshot, AppError>;
    pub async fn delete_local_memory(&self) -> Result<(), AppError>;
}

impl AppSnapshot {
    pub fn documents(&self) -> &[DocumentSaveState];
}

impl GenerationRequest {
    pub fn with_target(self, canvas: CanvasId, node: NodeId) -> Self;
    pub fn target(&self) -> Option<(&CanvasId, &NodeId)>;
}

pub struct TextProviderSettings { }
impl TextProviderSettings {
    pub fn revision(&self) -> &SettingsRevision;
    pub fn providers(&self) -> &[TextProviderEntry];
}

pub struct TextProviderEntry { }
impl TextProviderEntry {
    pub fn config(&self) -> &ProviderConfig;
    pub fn has_api_key(&self) -> bool;
}

#[non_exhaustive]
pub enum TextProviderChange {
    Upsert { config: ProviderConfig, api_key: Option<String> },
    Remove { provider: String },
    UpdateModel { provider: String, model: ModelConfig },
}

pub struct TextProviderDraft { }
impl TextProviderDraft {
    pub fn new(config: ProviderConfig) -> Self;
    pub fn with_api_key(self, api_key: String) -> Self;
}

pub struct MediaProviderSettings { }
impl MediaProviderSettings {
    pub fn revision(&self) -> &SettingsRevision;
    pub fn providers(&self) -> &[MediaProviderEntry];
    pub fn legacy_providers(&self) -> &[LegacyMediaProvider];
}

pub struct MediaProviderEntry { }
impl MediaProviderEntry {
    pub fn descriptor(&self) -> &ProviderDescriptor;
    pub fn settings(&self) -> &Map<String, Value>;
    pub fn has_api_key(&self) -> bool;
    pub fn available_models(&self) -> &[String];
    pub fn cost_reminder(&self) -> CostReminder;
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct CostReminder {
    pub enabled: bool,
    pub amount: f64,
}
impl CostReminder {
    pub fn new(enabled: bool, amount: f64) -> Self;
}
impl Default for CostReminder {
    fn default() -> Self;
}

pub struct LegacyMediaProvider { }
impl LegacyMediaProvider {
    pub fn file_name(&self) -> &str;
    pub fn provider(&self) -> Option<&str>;
    pub fn sha256(&self) -> &str;
    pub fn config_keys(&self) -> &[String];
}

#[non_exhaustive]
pub enum MediaProviderChange {
    Configure { provider: String, settings: Map<String, Value>, api_key: Option<String> },
    Clear { provider: String },
    SetCostReminder { provider: String, reminder: CostReminder },
    RemoveLegacy { file_name: String, confirmation: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DocumentId { }
impl DocumentId {
    pub fn as_u64(self) -> u64;
}
impl std::fmt::Display for DocumentId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result;
}
pub struct DocumentView { }
impl DocumentView {
    pub fn id(&self) -> &DocumentId;
    pub fn path(&self) -> &WorkspacePath;
    pub fn text(&self) -> &Arc<str>;
    pub fn encoding(&self) -> TextEncoding;
    pub fn revision(&self) -> &FileRevision;
}

#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextEncoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
}

pub struct DocumentSaveState { }
impl DocumentSaveState {
    pub fn document(&self) -> &DocumentId;
    pub fn path(&self) -> &WorkspacePath;
    pub fn save_error(&self) -> Option<&AppError>;
    pub fn external_change(&self) -> Option<&ExternalFileChange>;
}

pub struct ProjectOverview { }
impl ProjectOverview {
    pub fn cover(&self) -> Option<&Path>;
    pub fn canvas_count(&self) -> usize;
    pub fn last_opened_ms(&self) -> Option<u64>;
    pub fn truncated(&self) -> bool;
}

pub struct AssetPath { }
impl AssetPath {
    pub fn root() -> Self;
    pub fn parse(text: &str) -> Result<Self, AppError>;
    pub fn as_str(&self) -> &str;
}

#[derive(Clone, Debug, Default)]
#[non_exhaustive]
pub struct AssetQuery {
    pub text: Option<String>,
    pub types: AssetTypeFilter,
    pub sort: AssetSort,
    pub cursor: Option<AssetCursor>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum AssetTypeFilter {
    #[default]
    All,
    Only(AssetType),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum AssetType {
    Directory,
    Image,
    Video,
    Audio,
    Document,
    Model3d,
    Other,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum AssetSort {
    #[default]
    Name,
    ModifiedNewest,
    Size,
}

pub struct AssetCursor { }
pub struct AssetPage { }
impl AssetPage {
    pub fn entries(&self) -> &[AssetEntry];
    pub fn next(&self) -> Option<&AssetCursor>;
    pub fn truncated(&self) -> bool;
}

pub struct AssetEntry { }
impl AssetEntry {
    pub fn path(&self) -> &AssetPath;
    pub fn name(&self) -> &str;
    pub fn asset_type(&self) -> AssetType;
    pub fn size(&self) -> Option<u64>;
    pub fn modified_ms(&self) -> Option<u64>;
    pub fn mime_type(&self) -> Option<&str>;
}

pub struct AssetFileSource { }
impl AssetFileSource {
    pub fn path(&self) -> &AssetPath;
    pub fn absolute_path(&self) -> &Path;
    pub fn size(&self) -> u64;
    pub fn mime_type(&self) -> &str;
    pub fn modified_ms(&self) -> u64;
}

pub struct AssetImportReport { }
impl AssetImportReport {
    pub fn imported(&self) -> &[AssetPath];
    pub fn failed(&self) -> &[(PathBuf, AppError)];
}

pub struct CanvasImportReport { }
impl CanvasImportReport {
    pub fn change(&self) -> Option<&CanvasChange>;
    pub fn nodes(&self) -> &[NodeId];
    pub fn failed(&self) -> &[(String, AppError)];
}

#[non_exhaustive]
pub struct SaveToAssets {
    pub nodes: Vec<NodeId>,
    pub directory: AssetPath,
    pub file_name: Option<String>,
    pub output_id: Option<String>,
}
impl SaveToAssets {
    pub fn new(nodes: Vec<NodeId>, directory: AssetPath) -> Self;
    pub fn with_file_name(self, file_name: String) -> Self;
    pub fn with_output_id(self, output_id: String) -> Self;
}

pub struct AssetSaveReport { }
impl AssetSaveReport {
    pub fn saved(&self) -> &[AssetPath];
    pub fn failed(&self) -> &[(String, AppError)];
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum RunScope {
    Node(NodeId),
    Downstream(NodeId),
    All,
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum NodeRunState {
    Waiting,
    Running { task: Option<TaskId>, progress: Option<TaskProgress> },
    Succeeded,
    Failed(AppError),
    ResultUnknown { task: TaskId, error: AppError },
    Cancelled,
    Blocked,
    Skipped,
}

pub struct CanvasRunOutput { }
impl CanvasRunOutput {
    pub fn nodes(&self) -> &[(NodeId, NodeRunState)];
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum MentionScope {
    CurrentCanvas { canvas: CanvasId },
    ProjectCanvases,
    CanvasFile { path: WorkspacePath },
    Assets { directory: AssetPath },
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct MentionQuery {
    pub scope: MentionScope,
    pub text: Option<String>,
    pub limit: Option<usize>,
    pub cursor: Option<MentionCursor>,
}
impl MentionQuery {
    pub fn new(scope: MentionScope) -> Self;
    pub fn with_text(self, text: impl Into<String>) -> Self;
    pub fn with_limit(self, limit: usize) -> Self;
    pub fn with_cursor(self, cursor: MentionCursor) -> Self;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MentionCursor { }

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum MentionCandidateRef {
    CanvasOutput {
        canvas: WorkspacePath,
        node: NodeId,
        output_id: Option<String>,
    },
    CanvasFile {
        path: WorkspacePath,
    },
    AssetFile {
        path: AssetPath,
    },
    AssetDirectory {
        path: AssetPath,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MentionThumbnail { }
impl MentionThumbnail {
    pub fn path(&self) -> &str;
    pub fn mime_type(&self) -> &str;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MentionCandidate { }
impl MentionCandidate {
    pub fn reference(&self) -> &MentionCandidateRef;
    pub fn label(&self) -> &str;
    pub fn detail(&self) -> Option<&str>;
    pub fn data_type(&self) -> Option<&str>;
    pub fn available(&self) -> bool;
    pub fn thumbnail(&self) -> Option<&MentionThumbnail>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MentionPage { }
impl MentionPage {
    pub fn items(&self) -> &[MentionCandidate];
    pub fn next(&self) -> Option<&MentionCursor>;
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProviderBalanceSnapshot { }
impl ProviderBalanceSnapshot {
    pub fn provider(&self) -> &str;
    pub fn balance(&self) -> &ProviderBalance;
    pub fn fetched_at_ms(&self) -> u64;
    pub fn from_cache(&self) -> bool;
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct TextSearchRequest {
    pub query: String,
    pub case_sensitive: bool,
}
impl TextSearchRequest {
    pub fn new(query: impl Into<String>) -> Self;
    pub fn with_case_sensitive(self, case_sensitive: bool) -> Self;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TextSearchLimit {
    DirectoryCap,
    FileCap,
    BytesCap,
    MatchCap,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextMatchSnippet { }
impl TextMatchSnippet {
    pub fn before(&self) -> &str;
    pub fn matched(&self) -> &str;
    pub fn after(&self) -> &str;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextSearchMatch { }
impl TextSearchMatch {
    pub fn line(&self) -> usize;
    pub fn column(&self) -> usize;
    pub fn match_range(&self) -> Range<usize>;
    pub fn snippet(&self) -> &TextMatchSnippet;
}

#[derive(Clone, Debug)]
pub struct TextSearchFileResult { }
impl TextSearchFileResult {
    pub fn path(&self) -> &WorkspacePath;
    pub fn revision(&self) -> &FileRevision;
    pub fn encoding(&self) -> TextEncoding;
    pub fn matches(&self) -> &[TextSearchMatch];
    pub fn exceeded_cap(&self) -> bool;
}

#[derive(Clone, Debug)]
pub struct TextSearchReadError { }
impl TextSearchReadError {
    pub fn path(&self) -> &WorkspacePath;
    pub fn error(&self) -> &AppError;
}

#[derive(Clone, Debug)]
pub struct TextSearchReport { }
impl TextSearchReport {
    pub fn files(&self) -> &[TextSearchFileResult];
    pub fn scanned_files(&self) -> usize;
    pub fn total_matches(&self) -> usize;
    pub fn skipped_binary(&self) -> usize;
    pub fn skipped_large(&self) -> usize;
    pub fn skipped_canvas(&self) -> usize;
    pub fn read_failures(&self) -> usize;
    pub fn read_errors(&self) -> &[TextSearchReadError];
    pub fn truncated(&self) -> bool;
    pub fn limit_reached(&self) -> Option<TextSearchLimit>;
    pub fn cancelled(&self) -> bool;
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct TextReplaceExpectedMatch {
    pub match_range: Range<usize>,
    pub expected_text: String,
}
impl TextReplaceExpectedMatch {
    pub fn new(match_range: Range<usize>, expected_text: impl Into<String>) -> Self;
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct TextReplaceFile {
    pub path: WorkspacePath,
    pub expected_revision: FileRevision,
    pub expected_matches: Vec<TextReplaceExpectedMatch>,
    pub exceeded_cap: bool,
}
impl TextReplaceFile {
    pub fn new(
        path: WorkspacePath,
        expected_revision: FileRevision,
        expected_matches: Vec<TextReplaceExpectedMatch>,
    ) -> Self;
    pub fn with_exceeded_cap(self, exceeded_cap: bool) -> Self;
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct TextReplaceRequest {
    pub query: String,
    pub case_sensitive: bool,
    pub replacement: String,
    pub files: Vec<TextReplaceFile>,
}
impl TextReplaceRequest {
    pub fn new(
        query: impl Into<String>,
        replacement: impl Into<String>,
        files: Vec<TextReplaceFile>,
    ) -> Self;
    pub fn with_case_sensitive(self, case_sensitive: bool) -> Self;
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum ReplaceFileOutcome {
    Replaced {
        count: usize,
        revision: FileRevision,
    },
    SkippedMismatch,
    SkippedConflict {
        current_revision: Option<FileRevision>,
    },
    Failed(AppError),
    NotProcessed,
}

#[derive(Clone, Debug)]
pub struct TextReplaceFileReport { }
impl TextReplaceFileReport {
    pub fn path(&self) -> &WorkspacePath;
    pub fn outcome(&self) -> &ReplaceFileOutcome;
}

#[derive(Clone, Debug)]
pub struct TextReplaceReport { }
impl TextReplaceReport {
    pub fn files(&self) -> &[TextReplaceFileReport];
    pub fn replaced_files(&self) -> usize;
    pub fn replaced_matches(&self) -> usize;
    pub fn stopped(&self) -> bool;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PersonalizationDocument {
    Agents,
    Memory,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PersonalizationRevision { }
impl PersonalizationRevision {
    pub fn missing() -> Self;
    pub fn file(&self) -> Option<&FileRevision>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PersonalizationSnapshot { }
impl PersonalizationSnapshot {
    pub fn target(&self) -> PersonalizationDocument;
    pub fn content(&self) -> &str;
    pub fn revision(&self) -> &PersonalizationRevision;
    pub fn exists(&self) -> bool;
}

#[cfg(feature = "test-support")]
pub mod test_support {
    pub use providers::{ProviderError, TextEvent, TextRequest};

    pub struct RecordingPlatformPorts { }
    impl RecordingPlatformPorts {
        pub fn new() -> Self;
        pub fn with_directory_selection(self, path: Option<PathBuf>) -> Self;
        pub fn with_file_selection(self, path: Option<PathBuf>) -> Self;
        pub fn with_save_target(self, target: Option<SaveTarget>) -> Self;
        pub fn with_confirmation(self, answer: bool) -> Self;
        pub fn with_clipboard_text(self, text: Option<String>) -> Self;
        pub fn ports(&self) -> PlatformPorts;
        pub fn revealed_paths(&self) -> Vec<PathBuf>;
        pub fn opened_urls(&self) -> Vec<String>;
        pub fn notifications(&self) -> Vec<Notification>;
        pub fn confirmations(&self) -> Vec<ConfirmationRequest>;
        pub fn clipboard_writes(&self) -> Vec<String>;
    }

    pub struct ScriptedTextStep { }
    impl ScriptedTextStep {
        pub fn events(events: Vec<TextEvent>) -> Self;
        pub fn error(error: ProviderError) -> Self;
    }

    pub struct ScriptedTextProvider { }
    impl ScriptedTextProvider {
        pub fn new() -> Self;
        pub fn push_step(&self, step: ScriptedTextStep);
        pub fn set_discovered_models(&self, models: Vec<DiscoveredModel>);
        pub fn recorded_requests(&self) -> Vec<TextRequest>;
    }

    pub struct ScriptedMediaProvider { }
    impl ScriptedMediaProvider {
        pub fn new(descriptor: ProviderDescriptor) -> Self;
        pub fn push_generation(&self, outcome: Result<Vec<GeneratedMedia>, ProviderError>);
        pub fn set_price(&self, price: Result<Option<ProviderPrice>, ProviderError>);
        pub fn set_balance(&self, balance: Result<ProviderBalance, ProviderError>);
        pub fn recorded_requests(&self) -> Vec<MediaRequest>;
    }

    pub struct TestAppHarness { }
    impl TestAppHarness {
        pub async fn start() -> Result<Self, AppError>;
        pub async fn start_with_ports(ports: RecordingPlatformPorts) -> Result<Self, AppError>;
        pub fn handle(&self) -> AppHandle;
        pub fn data_directory(&self) -> &Path;
        pub fn installation_directory(&self) -> &Path;
        pub fn ports(&self) -> &RecordingPlatformPorts;
        pub fn install_text_provider(&self, provider: Arc<ScriptedTextProvider>);
        pub fn install_media_provider(&self, provider: Arc<ScriptedMediaProvider>);
        pub async fn shutdown(self) -> Result<FlushOutcome, AppError>;
    }
}
```

`AppEvent` 在上面列出的变体之外还有：

```rust
#[non_exhaustive]
pub enum AppEvent {
    TaskChanged { task: TaskSnapshot },
    QuestionChanged { id: QuestionId },
    ApprovalChanged { id: ApprovalId },
    SettingsChanged { settings: Settings },
    ProjectsChanged,
    DocumentSaved { document: DocumentId, revision: FileRevision },
    DocumentSaveFailed { document: DocumentId, error: AppError },
    DocumentReloaded { previous: DocumentId, document: DocumentId },
    NodeRunChanged { canvas: CanvasId, node: NodeId, state: NodeRunState },
    TrumanStudioChanged { studio: TrumanStudioId, state: TrumanStudioState },
}
```

- `pending_question` 与 `pending_approval` 读取当前待处理表，不等待、不做 I/O；已回答、已失效或不存在的 ID 返回 `None`。
- `delete_agent_session` 不弹确认，调用方先向用户确认；目标不属于当前项目返回 `app.not_found`，会话运行中返回 `app.session_running`，是项目唯一会话时返回 `app.last_session`；`master` 写入的只读会话同样可删除。
- `mention_candidates` 按 `MentionScope` 分页返回可引用候选；`CurrentCanvas`、`ProjectCanvases`、`CanvasFile` 需要已打开项目（否则 `app.no_project`），`Assets` 不需要项目。每页条数限制在 `1..=50`（缺省 20），单页至多扫描 2000 节点，画布修订、素材目录或查询词变化后继续使用旧游标返回 `app.stale_cursor`。`resolve_mention` 把 `CanvasOutput` 或 `AssetFile` 解析为 `AgentMention`；传入目录或画布文件引用返回 `agent.mention_invalid`，目标不存在返回 `app.not_found`，节点无可用输出返回 `app.node_input_missing`，文本或素材超限返回 `app.file_too_large`。
- `discover_text_models` 只在任务内访问网络，结果不写入设置；取消句柄即中止请求。失败沿用 `providers.*` 稳定码。
- `TextProviderChange::Upsert` 的 `api_key` 为 `None` 时保留已存密钥；`Some("")` 清除密钥。`MediaProviderChange::Configure` 同理。返回值不包含任何密钥。
- `media_balance` 校验供应商非空（空白返回 `providers.invalid_config`）后返回 `TaskHandle<ProviderBalanceSnapshot>`，单次查询上限 20 秒；`fresh` 为假且同连接修订缓存命中时立即完成（`from_cache() == true`），供应商不支持时返回 `providers.unsupported`，取消句柄即中止请求并返回 `app.cancelled`。
- `open_document` 对同一文件系统等价路径返回同一 `DocumentId`；`save_document` 的 `resolution` 为 `None` 时普通保存，冲突返回 `app.conflict`；`Reload` 成功后旧 ID 失效并发布 `DocumentReloaded`。`document_view` 对失效 ID 返回 `app.not_found`。`CanvasId` 与 `DocumentId` 均提供 `as_u64` 与 `Display`（十进制无符号整数），便于 `ui` 构造稳定的 `ElementId`。
- `project_overview` 不要求项目已打开；`cover` 是项目目录内的绝对路径，只供视图读取缩略图。
- `rename_project` 只更新项目登记中的显示名，空白名称返回 `workspace.invalid_name`，未登记目录返回 `workspace.not_found`；成功后发布 `ProjectsChanged`（若为当前打开项目一并更新会话摘要并发布 `ProjectChanged`）。
- `export_registered_project` 导出任意已登记项目的 ZIP 包，目标校验与 `export_project` 相同；未登记目录返回 `app.not_found`。若目标即当前打开项目，先等待已打开画布的在途保存再打包；否则只读打开其根而不取编辑租约。取消句柄中止打包并返回 `app.cancelled`。
- `project_export_file_name` 为纯函数，不访问文件系统或状态，返回清洗后带 `.zip` 后缀的建议文件名。
- `AssetPath::parse` 拒绝绝对路径、`..` 与平台保留名，错误码 `workspace.invalid_path`。素材库接口不要求已打开项目；`add_asset_to_canvas`、`import_files_to_canvas`、`save_selection_to_assets` 要求画布属于当前项目，否则返回 `app.no_project` 或 `app.not_found`。`SaveToAssets::with_output_id` 用于在多输出节点上指定保存单个输出，未指定时导出所选节点的全部可用输出。
- `add_asset_to_canvas` 与 `import_files_to_canvas` 在至少一项成功时返回 `CanvasImportReport::change`，全部失败时返回首个错误；`failed` 的字符串是文件名，不是完整路径。
- `run_canvas` 校验画布与范围后立即返回句柄；环、不可运行的单节点和运行中的单节点在返回句柄前报错。`CanvasRunOutput` 在全部节点结束后给出，句柄取消后仍返回已结束节点的终态。`node_run_states` 是 O(1) 读取，画布已关闭返回 `app.not_found`。
- `quote_generation` 根据 `GenerationRequest` 构造只含元信息的 `PriceRequest` 并以 8 秒超时调用 `MediaClient::price`；成功缓存 30 秒、失败缓存 5 秒（上限 500 项，取消不入缓存），`fresh` 为真绕过缓存。供应商不提供报价返回 `Ok(None)`，取消句柄返回 `app.cancelled`。
- `ApprovalRequest::GenerationCost` 与其他审批一样登记在待处理表中；`price` 是供应商给出的展示价文本，`total` 是解析出的总额。只接受 `Approve`、`Deny`、`Abort`，后两者使节点为 `Cancelled`。
- `search_project_text` 与 `replace_project_text` 在返回句柄前校验已打开项目（`app.no_project`）与非空查询文本（`app.invalid_search_query`）。两者均支持 `TaskHandle::cancel()`，取消后返回已收集的部分报告（`cancelled() == true` 或 `stopped() == true`）且任务状态记为 `TaskState::Cancelled`；替换不回滚已写入文件，并发修改分别以 `SkippedConflict` 或 `SkippedMismatch` 报告，画布 JSON、超限文件与无效区间在对应文件结果中以 `Failed(app.replace_mismatch)` 报告。
- `personalization_document`、`save_personalization_document`、`delete_local_memory` 不要求已打开项目，均经数据目录根的 `workspace` 执行。超 20 000 字符返回 `app.document_too_large`，非法 UTF-8 返回 `app.invalid_utf8`，保存修订不一致返回 `app.conflict`，符号链接或非普通文件返回 `workspace.*` 错误；`delete_local_memory` 对缺失文件幂等返回 `Ok(())`。
- `test_support` 模块仅在启用 `test-support` 特性时编译，不向生产构建暴露任何测试替身或临时目录依赖。

`AppHandle` 在 crate 根；对应数据类型分别从 `app::media_view`、`app::scene_view`、`app::truman_studio` 取得。仅下列无路径权限的值直接重导出：来自 `media` 的 `PlayerOptions`、`PlayerState`、`PlayerSnapshot`、`PlayerEvents`、`VideoFrame`、`MediaInfo`、`FramePosition`、`FrameAnalysisOptions`、`FrameAnalysisReport`、`SubtitleAnchor`；来自 `scene` 的 `PreviewSize`、`PreviewFrame`、`PanoramaMode`、`PanoramaView`、`PanoramaCount`、`PanoramaLayout`、`LightingSettings`、`MultiAngleSettings`、`OrbitCamera`。TrumanMap 的 `ExportRequest` 重导出为 `TrumanExportRequest`。

```rust
#[non_exhaustive]
pub enum MediaInput {
    ProjectFile(WorkspacePath),
    Asset(AssetPath),
    NodeOutput { canvas: CanvasId, node: NodeId, output_id: String },
}

pub struct MediaPlayback { }
impl MediaPlayback {
    pub fn snapshot(&self) -> PlayerSnapshot;
    pub fn subscribe(&self) -> PlayerEvents;
    pub fn play(&self);
    pub fn pause(&self);
    pub fn seek(&self, position: Duration) -> Option<u64>;
    pub fn set_volume(&self, volume: f32);
    pub fn set_muted(&self, muted: bool);
    pub fn set_rate(&self, rate: f32);
    pub fn set_looping(&self, looping: bool);
    pub fn close(&self);
}

#[non_exhaustive]
pub enum MediaOperation {
    CaptureFrame { position: FramePosition },
    ExtractAudio,
    SplitAudioVideo,
    Trim { start: Duration, end: Duration },
    ChangeSpeed { rate: f32 },
    AdjustColor { brightness: f32, contrast: f32, saturation: f32, temperature: f32, sharpness: f32 },
    AlignSubtitles { subtitle: MediaInput, first: SubtitleAnchor, second: Option<SubtitleAnchor> },
    AnalyzeFrames { options: FrameAnalysisOptions, assistant: Option<FrameAnalysisAssistant> },
    Transcribe { language: Option<String> },
    Retake { request: MediaRequest },
}

pub struct FrameAnalysisAssistant { }
impl FrameAnalysisAssistant {
    pub fn new(model: String, focus: String) -> Self;
}

pub struct MediaAnalysis { }
impl MediaAnalysis {
    pub fn report(&self) -> &FrameAnalysisReport;
    pub fn assistant_error(&self) -> Option<&AppError>;
}

pub struct MediaOperationRequest { }
impl MediaOperationRequest {
    pub fn new(input: MediaInput, operation: MediaOperation) -> Self;
    pub fn with_canvas_target(self, canvas: CanvasId, node: NodeId) -> Self;
}

pub struct MediaOperationOutput { }
impl MediaOperationOutput {
    pub fn nodes(&self) -> &[NodeId];
    pub fn analysis(&self) -> Option<&MediaAnalysis>;
}

#[non_exhaustive]
pub enum ScenePreview {
    Panorama { mode: PanoramaMode, view: PanoramaView },
    Lighting { settings: LightingSettings, camera: OrbitCamera },
    MultiAngle { settings: MultiAngleSettings, camera: OrbitCamera },
}

pub struct ScenePreviewRequest { }
impl ScenePreviewRequest {
    pub fn new(canvas: CanvasId, node: NodeId, size: PreviewSize, view: ScenePreview) -> Self;
}

pub struct SceneCaptureRequest { }
impl SceneCaptureRequest {
    pub fn new(canvas: CanvasId, node: NodeId, mode: PanoramaMode, view: PanoramaView, count: PanoramaCount, layout: PanoramaLayout) -> Self;
}

pub struct SceneCaptureOutput { }
impl SceneCaptureOutput {
    pub fn nodes(&self) -> &[NodeId];
}

pub struct RegisteredScene { }
impl RegisteredScene {
    pub fn name(&self) -> &str;
    pub fn directory(&self) -> &Path;
    pub fn last_opened_at(&self) -> u64;
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TrumanStudioId { }

#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum TrumanStudioState {
    Ready,
    Closing,
    Closed,
    Failed(AppError),
}

#[non_exhaustive]
pub enum TrumanSource {
    Registered(RegisteredScene),
    CanvasNode { canvas: CanvasId, node: NodeId },
}

pub struct TrumanPrompt { }
impl TrumanPrompt {
    pub fn new(description: String, aspect_ratio: String) -> Self;
    pub fn with_duration(self, seconds: u16) -> Self;
    pub fn with_model(self, model: String, reasoning_effort: Option<String>) -> Self;
    pub fn with_reference_images(self, images: Vec<TrumanReferenceImage>) -> Self;
}

pub struct TrumanReferenceImage { }
impl TrumanReferenceImage {
    pub fn new(bytes: Vec<u8>, mime_type: String) -> Self;
}

#[non_exhaustive]
pub enum TrumanExportTarget {
    Save(SaveTarget),
    SourceCanvas,
}

pub struct TrumanExportOutput { }
impl TrumanExportOutput {
    pub fn nodes(&self) -> &[NodeId];
}

impl AppHandle {
    pub async fn open_media_player(&self, input: MediaInput, options: PlayerOptions, cancel: CancellationToken) -> Result<MediaPlayback, AppError>;
    pub async fn media_probe(&self, input: MediaInput, cancel: CancellationToken) -> Result<MediaInfo, AppError>;
    pub async fn media_waveform(&self, input: MediaInput, bars: u16, cancel: CancellationToken) -> Result<Vec<f32>, AppError>;
    pub fn start_media_operation(&self, request: MediaOperationRequest) -> Result<TaskHandle<MediaOperationOutput>, AppError>;

    pub async fn render_scene_preview(&self, request: ScenePreviewRequest, cancel: CancellationToken) -> Result<PreviewFrame, AppError>;
    pub fn start_scene_capture(&self, request: SceneCaptureRequest) -> Result<TaskHandle<SceneCaptureOutput>, AppError>;

    pub async fn truman_scenes(&self) -> Result<Vec<RegisteredScene>, AppError>;
    pub async fn truman_cover(&self, source: TrumanSource, cancel: CancellationToken) -> Result<Option<Vec<u8>>, AppError>;
    pub async fn create_truman_scene(&self, directory: PathBuf, prompt: Option<TrumanPrompt>) -> Result<TrumanStudioId, AppError>;
    pub async fn rename_truman_scene(&self, scene: RegisteredScene, name: String) -> Result<RegisteredScene, AppError>;
    pub async fn forget_truman_scene(&self, scene: RegisteredScene) -> Result<(), AppError>;
    pub async fn open_truman_studio(&self, source: TrumanSource) -> Result<TrumanStudioId, AppError>;
    pub async fn close_truman_studio(&self, studio: TrumanStudioId) -> Result<(), AppError>;
    pub fn truman_studio_state(&self, studio: &TrumanStudioId) -> Option<TrumanStudioState>;
    pub fn start_truman_export(&self, studio: TrumanStudioId, request: TrumanExportRequest, target: TrumanExportTarget) -> Result<TaskHandle<TrumanExportOutput>, AppError>;
}
```

`MediaAnalysis`、`RegisteredScene` 与 `TrumanStudioId` 只能从有效结果取得。即使持有句柄，后续操作仍核对当前根、会话身份、资产修订及已获权限。要创建输出节点的媒体操作必须指定 `with_canvas_target`，重拍还须验证请求与该节点一致。取消仍使用已有任务或会话令牌；实时预览不登记长任务。TrumanMap 导出 `Save` 使用一次性文件授权，`SourceCanvas` 只能绑定于来自画布节点的会话。

打开成功后先登记 `Ready`，再发出 `TrumanStudioChanged`。用户直接关闭伴随窗口也走 `Closing` → `Closed`；取消或保存失败保留会话并恢复 `Ready`。异常退出提交 `Failed` 后发事件，每个会话只发布一次终态，最近 32 条终态保留在进程内。订阅落后时，`truman_studio_state` 同步读取给定会话最新状态，未知或已淘汰的会话返回 `None`，不做 I/O。

### 需要的端口

`PlatformPorts` 含 `Dialogs`（`select_directory`、`select_file`、`select_save_file(file_name) -> Option<SaveTarget>`、操作确认）、`FileManager::reveal(path)`、`UrlOpener::open(url)`、`Notifications` 与 `ClipboardAccess`，由 `ui` 实现。`SaveTarget` 是一次性的保存授权，只对一次写入有效。其余端口由 `app` 自己适配，见上表。

### 事件与错误

| 稳定码 | 含义 |
|---|---|
| `app.no_project`、`app.not_found` | 操作需要已打开的项目或对象已不存在 |
| `app.stale_edit`、`app.canvas_already_open` | 已确认重载后发生了新编辑、媒体或场景的工作结果不再属于原来源及画布，或重载将重复打开同一目录项 |
| `app.conflict` | 修订冲突（画布保存、文档保存、设置写入、个性化文档保存）；画布与文档的 `external_change` 提供已核实的磁盘修订或缺失状态 |
| `app.lock_directory_unavailable`、`app.project_in_installation`、`app.project_contains_application_directory` | 无法确定当前用户的固定锁目录；候选项目位于应用安装目录内；候选项目是安装、数据或锁目录的祖先或同一目录 |
| `app.runtime_unavailable` | 没有提供也取不到 Tokio 运行时 |
| `app.project_not_empty`、`app.project_is_open` | 带初始消息的新建要求空文件夹；不能从最近列表移除当前项目 |
| `app.operation_in_progress` | 离开项目时不可取消的画布操作未在期限内结束 |
| `app.logging_unavailable`、`app.worker_failed` | 日志初始化失败（应用降级继续，登记于能力快照），或受应用所有的异步任务未能完成 |
| `app.workspace_watcher_unavailable` | 项目文件变更监听不可用，保留手动重载和保存冲突检查 |
| `app.invalid_project_archive` | 项目包没有可打开的画布 |
| `media.*`、`scene.*`、`trumanmap.*`、`local_models.*` | 经 `app` 传播对应模块的稳定码，详见[媒体](media.md#事件与错误)、[离屏场景](scene.md#事件与错误)、[白模预演](trumanmap.md#事件与错误)、[本地模型](local-models.md#事件与错误) |
| `workspace.project_in_use` | 另一 Openflow 进程正在编辑同一项目 |
| `app.last_canvas` | 删除将移除项目最后一个可打开的画布 |
| `app.clipboard_expired`、`app.clipboard_project_mismatch` | 令牌已经失效，或快照仍引用另一项目的文件 |
| `app.task_not_found`、`app.task_not_resumable`、`app.request_expired` | 任务不存在、缺少安全恢复所需证据，或提问与审批已结束、重复应答 |
| `app.capability_unavailable`、`app.shutdown_in_progress` | 能力不可用，或应用已停止接收新命令 |
| `workspace.settings_corrupt`、`workspace.permission_denied`、`workspace.io` | 设置内容损坏、无权限、其他 IO 错误分别提示 |
| `providers.result_unknown` | 请求可能已经提交，需核对远端结果 |
| `app.cancelled` | 应用任务（项目克隆、导出、素材导入、画布运行、模型发现、余额与报价查询、项目全文搜索与替换）在完成前被取消，或用户关闭了任务所需的选择对话框 |
| `app.port_unavailable`、`app.unavailable` | 启动方未提供所需的平台端口（对话框、文件管理器、链接打开）；应用未完成装配或已关闭，接口暂不可用 |
| `app.settings_unavailable` | 设置读取失败后以临时默认值运行，写设置被拒绝 |
| `app.io` | 应用自身的文件系统检查（目录状态、项目概览扫描）失败 |
| `app.invalid_path`、`app.invalid_file_name`、`app.invalid_url` | 导出目标路径无效；保存文件名不符合[旧路由入口](#旧路由入口)的规则；项目包地址不是无凭据的 HTTPS |
| `app.invalid_chat_image` | 聊天图片不是受支持的位图格式或超过大小限制 |
| `app.approval_not_found`、`app.invalid_approval_decision` | 审批 ID 不存在或已结束；答复不属于该审批允许的选项 |
| `app.connector_operation_unavailable`、`app.connectors_invalid_settings` | 连接器操作在当前装配下不可用；连接器设置内容无法解析 |
| `app.credential_store_unavailable`、`app.invalid_credential_reference` | 系统凭据库不可用或凭据引用无效 |
| `app.update_source_unavailable`、`app.update_source_invalid`、`app.update_not_available`、`app.update_failed` | 更新源未配置或不合法、没有待安装更新、检查/下载/安装失败 |
| `app.credential_store_unavailable`、`app.invalid_credential_reference` | 系统凭据库不可用或密钥引用格式无效；设置不写入明文 |
| `app.update_source_unavailable`、`app.update_source_invalid`、`app.update_not_available`、`app.update_failed` | 构建未提供更新源、更新源或公钥无效、没有可安装的已检查更新，或检查、下载、签名校验、安装失败 |
| `app.legacy_provider_invalid`、`app.legacy_provider_confirmation_required` | 旧 `.ts` 媒体供应商文件名或目录无效；删除旧供应商文件的确认与文件名不一致 |
| `app.project_changed`、`app.edit_target_not_found`、`app.file_too_large`、`app.invalid_utf8` | 项目在操作期间已切换；要替换的原文不在文件中；读取的文件或引用文本超过上限；文件或个性化文档不是合法 UTF-8 文本 |
| `app.unsupported_text_encoding` | 文档不是可解码的文本，原文件未改动 |
| `app.session_running`、`app.last_session` | 正在运行的 Agent 会话不能删除；删除将移除项目唯一的 Agent 会话 |
| `app.stale_cursor` | `@` 引用候选的分页游标已过期（画布修订、素材目录或查询词已变化），需重新查询 |
| `app.invalid_search_query`、`app.replace_mismatch` | 项目全文搜索或替换的查询文本为空；全文替换目标不受支持或匹配范围无效（画布 JSON、超限文件、空匹配集或重叠/越界区间） |
| `app.document_too_large` | 个性化文档超过 20 000 个字符上限 |
| `app.asset_move_into_self`、`app.asset_unsupported_type`、`app.node_type_unavailable` | 素材文件夹不能移入自身子树；文件类型不能放入画布；画布缺少承载该文件的节点类型 |
| `app.canvas_cycle`、`app.node_not_runnable`、`app.node_running`、`app.node_input_missing` | 运行范围内的连线成环；节点类型不可运行或缺少提示词与模型；节点已在运行；上游或被引用节点没有可用输出 |
| `workspace.*`、`canvas.*`、`providers.*`、`agent.*` 等 | 模块错误透传稳定码及原因链 |

`TaskHandle` 提供任务 ID、取消和 `result().await`。调用方可以随时由 `AppHandle::task` 读取最新任务状态。取消已终结的已知任务是幂等操作。输入无效的审批和提问应答保持请求挂起并返回类型化错误。审批超时与撤销是否可重试由对应操作判定。

### 数据格式

画布、设置、会话和自动化采用对应模块的格式。`app` 还持久化媒体检查点和产物引用，格式单独版本化并经 `workspace` 写入。持久化的终态带 `AppError` 时同时记录终态时间（UTC Unix 微秒），因为 `AppError` 不带时间，日志只保留 7 天。沿用画布 JSON 与旧设置登记格式。画布会话 ID、应用事件和订阅游标仅在当前进程内有效。任务摘要和待处理审批随对应业务启用，也按当前进程管理。启动从检查点、自动化记录及会话 JSONL 重建可恢复状态。

`settings.json` 中所有兼容 `master` 的客户端设置均存放在顶层 `"settings"` 对象下，与 `crates/workspace/tests/fixtures/legacy-settings.json` 及 `master:apps/web/src/stores/settings.ts` 保持一致，写入统一经 `SettingsStore::set_if`（或 `SettingsPatch::with_path`）按嵌套路径提交并保留所有兄弟键与未知根/嵌套字段：

| 嵌套路径 | 用途 |
|---|---|
| `["settings", "ui", ...]` | 主题、语言、缩放、圆角、启动动画、文档自动保存等界面偏好 |
| `["settings", "general", ...]` | 通用与画布设置、快捷键、节点菜单、素材树默认展开状态 |
| `["settings", "customProviders"]` | 文本模型供应商数组（`model_stream` / `model_resolver` 优先读取，并兼容顶层回退与旧 `providers` / `ai.providers` / `stores["openflow.providers"]`） |
| `["settings", "mediaProviderConfigs", <provider>]` | 媒体供应商配置对象（`media_provider_plugin` 优先读取，并兼容顶层回退与旧配置键） |
| `["settings", "mediaCostReminders", <provider>]` | 媒体供应商费用提醒（`remindersEnabled`、`reminderAmount`） |
| `["settings", "personalization", "memoryEnabled"]` | 本地记忆注入开关（缺省 `true`） |
| `["settings", "agentNodeTools"]` | Agent 节点工具权限开关与附加工具列表 |
| `["settings", "documentExtensions"]` | 文档打开扩展名偏好 |
| `["settings", "agentSystemPrompt"]` | Agent 系统提示词设置 |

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
| 文档会话 | `master` 写出的四种编码文本原样打开，保存后字节除编辑处外不变（BOM 保留）；20 MiB 上限与含 `\0`、非法编码被拒且原文件不变。外部修改、移走、保存冲突的三种处置、重载换发 ID、同一路径别名共用会话、重命名与删除已打开文档、项目关闭注销会话。 |
| 全局素材库 | 以 `master` 素材库目录副本验证列出、三种排序（名称、最近修改、大小）、类型筛选、递归检索翻页与游标失效、导入顺延命名与单项失败、新建与重命名、移入自身子树被拒、递归删除须确认。放入画布：四类文件的节点类型、数据字段、落盘路径和 32 px 偏移与 `master` 一致，单项失败只删除该项已复制文件，整批一次撤销。存入素材库：单项、多输出节点按 `output_id` 精确保存与批量命名、不覆盖。 |
| 画布运行编排 | 用假文本与假媒体供应商覆盖三种范围的拓扑顺序、环在提交前被拒、同层并发不超过 4、失败与结果未知只阻断下游、源节点无输出时下游不提交、同一节点不被两个运行重复提交、取消运行取消在途节点、画布关闭取消运行。报价与费用确认：`quote_generation` 30 秒成功缓存 / 5 秒失败缓存 / 500 项上限 / `fresh` 绕过 / 8 秒超时 / 取消不入缓存；低于提醒值不询问、报价失败不询问、`ApprovalRequest::GenerationCost` 的批准、拒绝与中止、同一供应商顺序询问且采用新提醒值。文本节点正文流式写入并最终保存，媒体节点产物挂接后才成功，`open_canvas` 恢复未结束的 `data.mediaTask`。`node_run_states` 在订阅落后后恢复全部状态。 |
| 界面支撑接口 | 待处理交互的同步读取与事件 ID 对应；4 个并发活动任务（及按 4 并发分批执行的 1000 节点运行）每个任务每秒发出数十次进度更新时，经按任务 50 ms 合并（≤ 80 条/秒），单个订阅者在 256 容量下不触发 `ResyncRequired`，终态、提问与审批从不被合并。`SettingsPatch` 原子提交混合根键和嵌套路径，保留全部兄弟键与未知字段。无效路径和修订冲突均不落盘，空补丁仅校验修订。会话列出、重命名、删除确认、运行中拒绝（`app.session_running`）与唯一会话拒绝（`app.last_session`）；技能与自动化转发；`mention_candidates` 三类来源分页、2000 节点扫描上限、游标过期返回 `app.stale_cursor`，`resolve_mention` 解析画布输出与素材并拦截不存在 / 无输出 / 超限。供应商设置读写落入 `["settings", ...]` 并保留未知键与未知字段、密钥不出现在返回值、过期修订返回 `app.conflict`、URL 查询/非法 Provider ID/跨供应商大小写重复/模型 ID 重复返回 `providers.invalid_config`、模型列表拉取与密钥错误、旧 `.ts` 文件删除须文件名确认、`media_balance` 按连接修订缓存与 `fresh` 强制刷新、不支持返回 `providers.unsupported`，且 `model_stream`/`media_provider_plugin` 立即读取新写入的配置。项目概览的封面、画布计数与扫描上限，登记变化发布 `ProjectsChanged`；`rename_project` 仅改显示名且拒绝空白；`export_registered_project` 免租约导出未打开项目并在当前打开项目上先等在途保存；`project_export_file_name` 覆盖非法字符、控制字符、120 字符截断、尾部点空格与 Windows 保留名。新建画布独占创建，排版结果一次提交。 |
| 项目全文搜索与替换 | 字面匹配与大小写开关；跳过 `.agent/`、已知二进制扩展名、含 `\0`、不支持编码、超 2 MiB 文件与画布 JSON；验证 1000 目录 / 1000 文件 / 20 MiB 文本 / 500 处匹配四项硬上限与文件级 `exceeded_cap`；验证取消返回部分结果并置 `cancelled`、读取失败保留前 5 条错误。替换按文件顺序执行，验证修订冲突（`SkippedConflict`）、文本漂移（`SkippedMismatch`）、画布 JSON / 超限文件 / 无效区间拒绝（`Failed(app.replace_mismatch)`）、停止后不回滚已完成文件且未处理文件为 `NotProcessed`，以及对已打开文档会话的串行写入与 `ExternalChange` 通知。 |
| 个性化文档与本地记忆 | 读取与保存 `<数据目录>/AGENTS.md` 与 `<数据目录>/memories/memory.md`：缺失视为空、剥离 UTF-8 BOM、拒绝超 20 000 字符（`app.document_too_large`）、非法 UTF-8（`app.invalid_utf8`）、符号链接与非普通文件、修订冲突返回 `app.conflict` 不覆盖磁盘；`delete_local_memory` 删除记忆文件并保留 `AGENTS.md`，缺失幂等成功。`["settings", "personalization", "memoryEnabled"]` 缺省为 `true`，设为 `false` 时 `SkillCatalog` 省略 `memory` 且不删文件。`ToolProvider` 读取 `["settings", "agentNodeTools"]` 控制内置与附加节点工具并剥离 `node:` 前缀。 |
| 界面测试支撑 | 启用 `test-support` 特性运行 `cargo test -p app --features test-support`：验证 `TestAppHarness` 在临时数据目录启动与关闭、`RecordingPlatformPorts` 记录调用并返回预置应答、`ScriptedTextProvider` 与 `ScriptedMediaProvider` 驱动无网络对话、模型发现、报价、余额与生成流程；默认特性构建不编入 `test_support` 与 `tempfile`。 |
| 依赖边界 | 用 `cargo metadata --locked --no-deps` 核对 `app` 的直接依赖。验证不含 `gpui`、`ui`、`library/*`。 |

对话框、通知和 `openflow://` 协议注册在 [ui](ui.md) 与平台层验收。

供应商与 Agent 的无界面整体验收须使用真实 `providers`、`agent`、`canvas`、`workspace`，用本地假供应商控制协议响应及提交次数。可选外部能力经对应端口注入测试替身。执行项见 [装配施工单](../tasks/app.md#8-供应商与-agent-装配) 与 [界面支撑接口施工单](../tasks/app.md#9-界面支撑接口)。

媒体与场景装配另运行 [app 施工单 §10](../tasks/app.md#10-媒体与场景装配) 的真实适配器与脚本化宿主验收。必须覆盖授权坏路径、过期源文件修订、关闭/换项目后迟到结果、任务取消、批次原子边界、白模预演进程或保存失败、以及降级能力互不阻断。

## 待定问题

- **未保存内容的恢复副本**位置与格式：属于用户数据，写入须经 `workspace`；建议放项目的 `.openflow/recovery/`（待所有者确认目录约定）。恢复副本尚未纳入本规格的数据格式与任何保存语义。
- **协议链接 `openflow://`**：平台注册、启动参数转发与首页就绪前的入口队列由 `ui` 负责。插件安装链接的业务校验与确认随插件装配由 `app` 提供。
- **TrumanMap 与主应用的装配方式**见 [TrumanMap 窗口方案](trumanmap.md#进程与窗口)。
