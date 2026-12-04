# `ui`

> 状态：契约草案　优先级：P1　负责 agent：未分配　类型：二进制 crate（可执行入口）　位置：`crates/ui/`

## 职责

GPUI 界面与可执行文件：窗口、所有视图、菜单、快捷键、输入法接入、主题、多语言文案、插件声明式 UI 的渲染、3D 纹理合成、平台打包。**只通过 `app` 访问业务**。

- **应用外壳**：窗口与标题栏、主菜单与上下文菜单、托盘（如需要）、对话框与通知（实现 `PlatformPorts`）、协议链接注册、单实例、窗口状态记忆。
- **首页**：项目列表与选择、素材库、最近项目。
- **工作区**：多标签与分栏的面板、画布面板、文档面板、悬浮 Agent、工具按钮、工作区菜单。
- **画布视图**：用 `library/node-graph` 承载节点；节点内容（文本、图片、视频、音频、生成类、分组、插件节点）的视图；选择工具条、节点搜索、右键菜单、资产浏览器。
- **文档视图**：用 `library/rich-text` 的编辑器；Markdown 原文模式；图片与文本预览。
- **Agent 界面**：会话列表、消息流（Markdown 渲染、思考、工具调用卡片、提问卡片、模型选择、上下文用量）、团队与自动化界面。
- **设置**：供应商、模型、Agent、插件、语言、主题、日志面板与诊断包导出。
- **插件 UI**：渲染 `plugins::UiTree`，回传 `UiEvent`。
- **多语言**：`rust-i18n`，全部可见文案的唯一来源；所有业务错误码到文案的映射。
- **主题**：语义化令牌（颜色、间距、圆角、字体、阴影），亮暗两套。
- **打包**：macOS 先行（`.app`/DMG 或 PKG，见待定问题）、Windows、Linux 的打包与更新。

## master 参考

路径相对仓库根目录，用 `git show master:<路径>` 查看。旧版是 Vue 3 + Element Plus（`apps/web`）。视图不逐文件翻译，而是以**行为清单**驱动：每个页面与组件列出"用户能做什么、能看到什么、边界与空状态"，在 `tasks/ui.md` 中拆成任务。

| 路径 | 内容 | 保留 | 丢弃 |
|---|---|---|---|
| `apps/web/src/pages/home/`（`index.vue`、`bg.vue`、`workspacePicker.vue`、`homeAccount.vue`、`pages/assets`、`pages/home`、`pages/projects`、`pages/trumanMap`） | 首页：项目列表、工作区选择、素材库、TrumanMap 入口 | 页面功能与布局意图、空状态、项目操作 | `homeAccount.vue` 中账号相关（多租户）、Vue 路由 |
| `apps/web/src/pages/workspace/`（`index.vue`、`canvasFile.ts`、`components/`：`canvasToolButtons.vue`、`floatingAgent.vue`、`workspaceMenu.vue`） | 工作区外壳、悬浮 Agent、菜单、画布文件操作 | 标签与分栏行为、`TabAction`（关闭、关闭其他、关闭右侧、关闭全部、恢复、向右与向下分栏、固定） | 无 |
| `.../workspace/panels/canvas/`（`index.vue`、`canvasHost.vue`、`components/*`、`useCanvasTools.ts` 等） | 画布面板与交互：工具栏、资产浏览器与菜单、节点菜单与搜索、选择工具条与手柄、视口提示、分组节点、远程节点；已打开画布保留到退出工作区 | 交互清单与快捷键；选择、拖放、剪贴板规则（见 `node-graph`、`canvas`） | Vue Flow 细节 |
| `.../workspace/panels/document/`（`documentSession.ts`、`extensions.ts`、`editorHost.vue`） | 文档面板：扩展与后缀关联、会话、编辑宿主 | 后缀与扩展的关联与候选选择、保存绑定打开时的文件 | 扩展加载机制 |
| `apps/web/src/components/`（含 `messageMarkdown.vue`、`markdownOverlays.ts` 等）、`apps/web/src/lib/`、`apps/web/src/stores/` | 通用组件、前端库、状态 | 通用控件需求；与 `app` 状态的对应 | Pinia、Element Plus 具体组件 |
| `packages/nodes/*/src`（`index.vue` 等）、`packages/nodeScaffold/`、`nodeShared/`（readme 与组件） | 节点视图：骨架（标题栏、内容卡、左右连接点）、各节点的面板与参数、提示词输入、参考列表、生成历史、状态与错误解释 | **每个内置节点一份行为清单**（端口、参数、状态、空状态、错误） | Vue 与脚手架机制；第三方形态的节点改由插件的声明式 UI 承担 |
| `packages/nodes/trumanMap/src/agentConversation/*.vue` 与 `apps/web` 中 Agent 界面（`agentMessageItem`、`agentToolCall`、`agentQuestionCard`、`agentThinking`、`agentMenu`、`agentModelPicker`、`agentContextUsage`、`agentMarkdown`） | Agent 对话组件 | 消息类型与卡片的呈现、流式更新、跟随滚动（`useAgentFollow`）、剪贴板 | Vue |
| `resources/i18n/`、各包 `i18n/en.json`、`zhCn.json`（含 `nodeScaffold`、`nodeShared`、各节点、`trumanMap`） | 旧文案键值，语言：`en`、`zh-CN`（以及其他已有语言，清点后确认） | **键与文案尽量复用**：新键名在 `tasks/ui.md` 中并列旧键；占位符规则；语言列表 | 抽取脚本（`extractI18n.ts`） |
| `apps/desktop/`（`src/index.ts` 菜单与窗口、`installer/`、`scripts/package*.ts`、`native/`、`runtimeInfo.json`、`electrobun.config`） | 桌面壳与打包：macOS 菜单角色（编辑快捷键）、Windows NSIS 安装与协议注册、Linux deb 与启动器、PKG 打包与签名、更新助手 | 菜单项与快捷键；协议 `openflow://` 的注册行为；"已有注册保持不动"；应用图标与安装器文案（`localizeMac.ts`）；签名与公证流程 | Electrobun、WebView2、运行时下载器、`runtimeLauncher` |
| 主题与样式（`apps/web` 的样式与 CSS 变量） | 亮暗主题、颜色、间距 | 视觉令牌的值（读样式文件整理成语义令牌） | CSS 实现 |

## 边界（不做什么）

- **不含业务逻辑**：画布规则、保存、生成、Agent 循环都在 `app` 及各业务 crate；`ui` 只把用户操作翻译为 `AppHandle` 调用，把 `AppEvent` 翻译为视图状态。
- **不直接依赖业务 crate 的内部**：通过 `app` 重导出的数据类型。
- **不写磁盘**（用户数据）：窗口状态等界面偏好也走 `AppHandle::update_settings`；`ui` 自己不用 `std::fs` 写。
- 不实现通用控件的底层（`library/node-graph`、`library/rich-text`、`gpui-component`）。
- 不处理多租户页面与账号。

## 允许的依赖

内部：`app`、`logging`（日志初始化由 `app` 完成；`ui` 用宏记录）、`library/node-graph`、`library/rich-text`、`scene`（渲染器，需 GPU 设备）、`trumanmap`（窗口入口，见该文档）、`plugins`（仅 `UiTree` 等数据类型，经 `app` 重导出为佳）。第三方：

| 用途 | 选型 | 说明 |
|---|---|---|
| UI | `gpui`、`gpui-component`（longbridge）| 只能 git 安装，锁定 `rev` |
| 多语言 | `rust-i18n` | 复用旧键值字典；复数与性别需要时评估 `fluent` |
| 系统对话框 | `rfd` | 选文件与文件夹 |
| 菜单与托盘 | GPUI 自带优先；`muda`、`tray-icon` 备选 | macOS 主菜单走 GPUI |
| 密钥 | `keyring`（可选） | 存放 API Key，需所有者确认 |
| 语法高亮 | `tree-sitter` 及各语言语法 | 代码块、Markdown |
| 打包 | `cargo-packager`（NSIS、DMG/.app、deb、AppImage）及其 updater | PKG 见待定问题 |

## 设计

### 视图层次

```
Window
 └ Root（主题、语言、全局快捷键）
    ├ Home（项目列表、素材库）
    └ Workspace
       ├ Dock（标签与分栏，gpui-component Dock）
       │   ├ CanvasPanel（NodeGraph + 节点视图 + 工具条）
       │   └ DocumentPanel（RichTextEditor / 预览）
       ├ FloatingAgent / AgentPanel
       └ Overlays（搜索、菜单、对话框、提示）
```

### 状态与数据流

- 每个视图持有 `Entity` 状态；业务状态不在 `ui` 复制，而是从 `AppEvent` 更新的**投影**（`CanvasView`、任务列表、设置快照）。
- 用户操作 → `AppHandle` 异步调用（`cx.spawn`）→ 结果与事件回到前台线程更新实体；错误统一进入全局"提示中心"。
- 画布命令乐观更新只做**瞬态预览**（拖动中），提交以 `app` 返回的 `CanvasChange` 为准。

### 多语言

- 所有可见文案走 `t!("key")`；键命名 `area.component.item`，与旧键并列记录于 `tasks/ui.md`；默认语言 `en`，另有 `zh-CN`，其余语言按旧版已有的补齐。
- **错误码映射**：每个稳定错误码（如 `workspace.path_outside_root`、`providers.rate_limited`）对应一个键 `error.<code>`；未映射的码显示通用错误并附码，且在测试中被检出。每个业务模块文档的"事件与错误"列出需要本地化的码，`tasks/ui.md` 汇总为表。
- 插件提供的文案来自插件包 `i18n/*.json`，与宿主语言联动；缺失时回落英文。
- 无障碍标签可保持英文。

### 主题

语义令牌集（背景层级、前景、强调、边框、状态色、间距尺度、圆角、字号、阴影），亮暗两套；组件按令牌取值，不写死颜色。尺寸体系 `xs/sm/md/lg`。桌面习惯：按钮用默认光标，仅链接用手形。

### 3D 与插件视图

- `scene` 与 `trumanmap`：提供 `wgpu` 设备、目标纹理与输入翻译；无 GPU 时显示降级提示。
- 插件 `UiTree`：映射到固定的组件集合与主题令牌，不允许插件指定任意样式或脚本；树节点与深度有上限；事件回传 `UiEvent`。

### 输入与快捷键

快捷键表按平台（macOS 用 Cmd，其余用 Ctrl）；编辑类快捷键由对应控件处理；输入法由 GPUI 输入处理器接入（阶段 0 在三个平台验证中文输入法与高 DPI）。

### 性能预算

窗口交互 60 fps；5k 节点画布平移缩放达标（见 `node-graph`）；长流式输出（思考与回复）期间输入框延迟不劣化（基线与目标见 `MIGRATION_PLAN.md` §1.2）；冷启动到首页可交互的耗时；节点视图在视口外不构建。

## 契约（Contracts）

状态：**草案，未冻结**。`ui` 是叶子（可执行文件），对外没有 Rust 公共 API；它的"契约"是对 `app` 的**使用约定**与自身的**可测试面**。

### 对外提供

- 可执行文件 `openflow`（入口 `crates/ui/src/main.rs`）。
- 命令行：`openflow [--data-dir <路径>] [--workspace <路径>] [--log-level <级别>] [<openflow://...>]`（开发模式默认使用仓库根 `data/`，延续旧版规则）。
- 协议：`openflow://` 链接（安装插件、技能等），冷启动与已运行实例均能接收。
- 实现 `PlatformPorts`：`Dialogs`、`Notifications`、`ClipboardAccess`。

### 需要的端口

只使用 `app::AppHandle` 与 `AppEvents`。测试时用 `app` 提供的假实现装配（`App` 以假模块启动）。

### 事件与错误

`ui` 消费 `AppEvent` 与 `AppError`，把它们翻译成视图状态与提示；规则：

- 每个稳定错误码有文案键；用户可恢复的错误提供对应动作（重试、重新读取、另存）。
- `app.conflict` 弹出三选一对话框；覆盖需要二次确认。
- 删除类操作（节点、画布文件、素材、会话）在 `app` 要求"明确确认"时由 `ui` 弹出针对该操作的确认，不提供"全部同意"。
- 日志记录用户操作的**类别**与耗时（`debug`），不记录内容。

### 数据格式

`ui` 不拥有持久化格式；界面偏好（语言、主题、窗口状态、面板布局）作为设置项经 `app` 保存，键名沿用旧 `settings.json` 中已有项，新增项加前缀并保留未知键。

### 并发与线程

所有视图与状态在前台线程；异步工作通过 `cx.spawn` 调用 `AppHandle`，禁止在渲染里阻塞或做 IO；`AppEvents` 在单独的前台任务里消费并 `cx.notify()`；高频事件（进度、流式 token）按帧合并。

### 稳定性

对 `app` 的依赖随 `AppHandle` 冻结；视图内部随时可改。

## 对其他模块的要求

- `app` 提供足够的投影数据，避免 `ui` 反向拼装业务规则。
- 业务模块的"事件与错误"必须列全稳定码，`ui` 据此生成键表；新增码需同步 `ui`。
- 日志：`ui` 通过 `logging` 记录启动、窗口、渲染降级、未映射错误码（`warn`）；帧级事件 `trace`。

## 验收与测试

`cargo test -p ui`，GPUI 测试上下文（`TestAppContext`、`VisualTestContext`）与假 `app`：

- **多语言完整性**：所有 `t!` 键在 `en` 与 `zh-CN` 中存在；所有稳定错误码有 `error.<code>` 键（脚本从各模块契约收集）；占位符一致；与旧键对应表中的旧键文案在复用处一致。
- **视图行为**（集成测试，按行为清单）：首页项目操作、工作区标签与分栏（`TabAction` 全部）、画布交互（选择、拖放、连接、右键菜单）、文档编辑与保存冲突对话框、Agent 对话（流式、取消、提问、审批）、设置修改与持久化、日志面板查询与诊断导出。
- **删除确认**：每个删除入口都需要针对该操作的确认；取消时不调用 `app`（用假 `app` 断言）。
- **插件 UI**：`UiTree` 渲染的组件覆盖、非法树被拒、事件回传。
- **主题**：亮暗令牌覆盖所有组件，无硬编码颜色（脚本检查）。
- **性能**：5k 节点画布帧耗时、长流式输出时的输入延迟、冷启动耗时（基准，需要真实窗口与 GPU，CI 标记为需要环境）。
- **平台**：中文输入法与高 DPI、菜单与快捷键、协议链接、安装包安装与卸载在 macOS、Windows、Linux 各自验证（手工清单，CI 无法覆盖）。
- **视觉**：关键视图的 `insta` 截图或布局快照，仅在稳定后加入。
- 已覆盖项与缺口在实现后逐条标注。

## 待定问题

- **macOS 打包格式**（仅所有者可决定）：旧版有 PKG 流程（`packageMacPkg.ts`），`cargo-packager` 产出 DMG/.app 而不出 PKG。选项：DMG（建议）、保留 `pkgbuild` 脚本；Mac App Store 是否需要决定沙盒要求。
- **语言范围**：旧版 `i18n` 的实际语言列表需清点后确认。
- **密钥存放**：API Key 继续放设置文件，还是用 `keyring`；涉及迁移与旧数据兼容，需所有者决定。
- **节点视图清单**：逐个内置节点（文本、图片、视频、音频、各生成节点、分组、画布引用等）整理行为清单，写入 `tasks/ui.md`；工作量最大，按轨道拆分。
- **托盘与后台常驻**：旧版是否有，读 `apps/desktop/src/index.ts` 后确认。
- **更新机制**：`cargo-packager` updater 与旧 `updateHelper` 的行为差异；签名与公证流程沿用。
- **嵌入 3D 的纹理共享**：见 `scene.md` 与 `trumanmap.md`，阶段 0 决定。
- **GPUI 与 `gpui-component` 的版本锁定**：只能 git 依赖，需固定 `rev` 并记录升级流程。
