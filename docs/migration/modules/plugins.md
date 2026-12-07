# `plugins`

> 优先级：P3　负责 agent：未分配　类型：业务 crate　位置：`crates/plugins/`

## 职责

插件系统的**宿主与数据结构**。插件是 **WebAssembly 组件（Wasmtime + WIT）**，界面用**声明式描述**，由宿主用 GPUI 渲染，运行时不包含 JavaScript。

- **插件包与清单**：包格式、元数据、版本（SemVer）、安装与升级规则、权限声明。
- **宿主**：用 Wasmtime 加载组件、实例管理、资源限制（内存、时间、燃料）、取消。
- **WIT 接口**：节点、工具、文档扩展、供应商适配器四种插件世界；宿主向插件提供的能力（日志、HTTP、受限文件、配置、时间）。
- **权限**：按清单声明与用户授权；默认零权限。
- **声明式 UI 描述**：组件集合、状态绑定、事件回传的数据结构（渲染在 `ui`）。
- **内容类插件**：技能（`SKILL.md` 与资源）、团队（`team.json`）这两类不含代码，沿用旧格式。
- **配置与菜单**：每个插件的配置存取（经 `app`）、节点菜单的规范化。

## master 参考

路径相对仓库根目录，用 `git show master:<路径>` 查看。

| 路径 | 内容 | 保留 | 丢弃 |
|---|---|---|---|
| `apps/server/src/utils/plugins/install.ts`（`skillZip`、`skillArchive`、`installSkill`） | 安装：节点（`.umd.js`，文件头注释 `/*! openflowNode:{...} */` 含 `version`，必须导出 `openflowNodes.<名>`）、文档扩展、工具、技能（Markdown、ZIP、TAR / TAR.GZ）；SemVer 比较（`requireNewerVersion`）；安装时间 `pluginInstalledAt`（最近一次成功安装含更新）；`skillZip`：只支持存储与 Deflate，先验证目录与声明大小再限量解压，不直接把压缩包释放到磁盘，拒绝复杂的 PAX/GNU 扩展；`force` 覆盖与市场版本 `marketVersion` | 版本规则、安装记录、**技能 ZIP 的全部安全规则**（技能与团队格式不变）；文件名与导出名一致的校验思想 | 对 `.umd.js` 与 JS 源码的静态检查、Bun 模块缓存处理 |
| `apps/server/src/utils/conf/index.ts` | `conf` 的顶层设置类型 | 插件配置、安装时间和技能禁用列表的 JSON 层级 | JS 配置库 |
| `apps/server/src/utils/plugins/initialize.ts`、`apps/server/src/utils/plugins/initializeExt.ts` | 把内置插件同步到数据目录：版本同步只覆盖匹配的内置单文件，同目录 `rename` 保证失败时保留旧文件 | 同步语义（升级内置、不动用户插件） | JS 文件 |
| `.../plugins/nodes.ts`、`tools.ts`、`ext.ts`、`modelContext.ts`、`development.ts` | 已安装插件列举、启用与禁用、配置清理（`cleanNodeMenuSettings`：仅扫描已安装文件名；禁用节点保留配置；只对升级前的旧安装禁用一次）、模型上下文、插件开发助手 | 启用状态与配置保留规则 | 开发助手（`pluginDeveloper` 工具另议） |
| `apps/server/src/lib/nodeMenu.ts` | 节点菜单：`NodeMenuItem`、`StoredNodeMenuItem`（字符串或 `{type, alias?, hidden?}` 或分组）；`normalizeNodeMenu`（超过三级的旧配置提升子项并保留隐藏状态）、`resolveNodeMenu`、`filterNodeMenu`、`serializeNodeMenu` | 全部规范化规则（旧配置要读得懂） | 无 |
| `packages/nodeScaffold/`、`nodeShared/`、`toolScaffold/`、`extScaffold/`、`teamScaffold/`（readme） | 脚手架约定：节点骨架（标题栏、内容卡、连接点）、固定输出结构、输入读取、事件、插件多语言（插件目录下 `i18n/*.json` 并入产物）、共享 Markdown 编辑依赖 | **插件能力清单**：节点的输入输出端口、输出类型、事件（输入、输出、删除、连接校验）、文件能力、生成与历史等 `nodeShared` 业务复用；工具插件的参数 schema 与"本地模型"能力；扩展的组件上下文（文本绑定、保存、搜索、链接打开） | Vue 组件、Vite 构建 |
| `packages/pluginServer/src/`、`apps/server/src/utils/pluginServer/`、`routes/pluginServer/`、`packages/extScaffold/readme.md` 的"HTTP 与 WebSocket 服务" | 插件后台服务：HTTP 与 WebSocket 路由、握手 30 秒、整消息 8 MB 上限、进程内租约 | 能力需求（插件需要后台逻辑与双向消息）→ 以 WIT 的导出函数与宿主事件替代 | **HTTP 与 WebSocket 本身**（不监听端口） |
| `packages/tools/*`（`askUser`、`assetOperator`、`browser`、`canvas`、`ffmpeg`、`pluginDeveloper`、`sandbox`、`skillOperator`、`webFetch`、`webSearch`、`workspace`） | **内置工具**：名称、参数 schema、执行模式 | 这些变为内置 Rust 工具（在 `app` 注册给 `agent`），不再是插件；留下"第三方工具插件"这一接口 | `sandbox`（JS 沙箱，无对应；命令执行由 `agent` 的 `exec_command` 在 macOS 沙箱内提供，不是插件能力） |
| `packages/ext/*`（`canvasNode`、`image`、`md`、`media`、`txt`） | 内置文件扩展：后缀关联、元数据（`id`、`displayName`、`icon`、`extensions`、`resourceKind`、`text`） | 后缀关联与元数据（`settings` 里的关联表） | 内置扩展改为 `ui` 内置视图，第三方扩展走声明式 UI |
| `apps/server/src/routes/plugins/`、`nodes/`、`tools/`、`ext/` | 列举、安装、启用、配置、卸载 | 业务行为：安装前确认（`pluginInstallConfirmation.ts` 在前端） | 路由壳 |
| `packages/skills/canvas/SKILL.md`、`packages/teams/storyboardTeam/team.json` | 技能与团队内容 | 原样复用 | 无 |

## 边界（不做什么）

- **不渲染界面**：声明式描述在本模块定义数据结构，渲染在 `ui`；节点内部的可视化（画布上的节点外观）由 `ui` 按描述绘制。
- **不运行 JavaScript**：旧 `.umd.js` 节点、`.js` 工具与扩展不兼容，只能提示迁移。
- **不做网络监听**：插件后台逻辑是 Wasm 导出函数。
- **不写文件**：插件包的安装由 `app` 通过 `workspace` 写入；本模块验证与加载。
- **不决定内置工具**：内置工具由 `app` 注册，不在插件机制中。
- **不依赖其他业务 crate**。

## 允许的依赖

内部：`types`、`logging`。第三方：

| 用途 | 选型 | 说明 |
|---|---|---|
| Wasm 运行时 | `wasmtime`（组件模型） | 燃料、内存与超时限制 |
| 接口 | WIT + `wit-bindgen`（插件侧）、`wasmtime::component::bindgen!`（宿主侧） | Zed 扩展系统是参考 |
| 序列化 | `serde`、`serde_json`、`toml`（清单） | |
| 版本 | `semver` | 旧版的比较规则 |
| 压缩 | `zip` | 技能包与插件包 |
| 校验 | `sha2` | 完整性 |

## 设计

### 插件世界

四种 WIT 世界，每种有明确的导出与导入：

| 世界 | 导出（插件实现） | 导入（宿主提供） |
|---|---|---|
| `node` | 端口声明、`render`（返回声明式 UI 树）、`on-event`（事件回传）、`run`（计算输出） | 日志、配置、受限文件、时间、HTTP（按权限） |
| `tool` | 工具列表与参数 schema、`execute` | 同上，加 Agent 上下文（只读） |
| `ext` | 后缀与元数据、`render`、`on-event`、文本绑定 | 同上，加当前文档文本读写 |
| `provider` | 见 `providers` 的 `MediaProviderPlugin` | 日志、HTTP（受限）、配置 |

### 声明式 UI 描述

`plugins` 定义不可变的树，`app` 把已验证的树交给 `ui`，由 `ui` 比较差异并渲染。

- **组件集合**（首批）：容器（行、列、网格、分隔）、文本、标题、图片、按钮、输入框（单行、多行、数字、滑块、开关、下拉）、列表、表格、进度、标签、卡片、占位提示。每个组件有稳定的 `id`、样式令牌（间距、对齐、强调色名，不接受任意像素与颜色）、可访问性标签。
- **状态绑定**：组件值来自插件持有的状态键或宿主提供的只读上下文；用户输入产生 `event { id, kind, value }` 回传给 `on-event`，插件返回新的树或补丁。
- **约束**：树的节点数、深度、文本长度有上限；资源（图片）只能引用插件包内或工作区授权路径。
- 新组件通过 WIT 版本升级增加，旧插件继续可用。

### 权限

清单声明所需权限：`network`（域名白名单）、`workspace-read`、`workspace-write`（限定子目录）、`clipboard`、`notification`。用户安装时确认，运行时按声明执行；未声明的调用返回错误。默认无任何权限。

### 资源限制

实例限制内存、燃料和并发数。调用入队时记录单调时钟的绝对期限，排队、客体执行、每次宿主导入共享剩余时间。客体执行用燃料与 epoch 检查中断。宿主导入须为可取消的异步操作，`HostServices` 接收同一取消令牌与期限，子操作的超时最多等于剩余预算。阻塞且无法在期限内解除的能力不得作为宿主导入暴露。

到期或取消时停止新工作并返回相应错误。取消后停止等待不可回滚的在途外部副作用，禁止自动重放，已开始的原子发布依照 `workspace` 的提交边界收尾并核对结果。释放或重建被中断的实例，再接收后续调用。Wasmtime 的 epoch 与燃料只处理客体执行。 [Wasmtime Config](https://docs.wasmtime.dev/api/wasmtime/struct.Config.html#method.epoch_interruption)

### 旧插件处理

旧 `.umd.js` 节点与 JS 工具、扩展不加载；安装列表里显示为"不兼容"，附带迁移说明与弃用时间表（见待定问题）。技能与团队原样可用。

## 契约（Contracts）

WIT 文件在 `crates/plugins/wit/`，版本化。

### 对外提供

```rust
pub struct PluginHost { }
impl PluginHost {
    pub fn new(config: HostConfig) -> Result<Self, PluginError>;
    pub fn inspect(&self, package: &[u8]) -> Result<PluginManifest, PluginError>;
    pub fn load(&self, package: Vec<u8>, grants: PermissionGrants) -> Result<PluginHandle, PluginError>;
    pub fn unload(&self, id: &PluginId);
    pub fn list(&self) -> Vec<PluginSummary>;
}

pub struct PluginHandle { }
impl PluginHandle {
    pub fn manifest(&self) -> &PluginManifest;
    pub async fn render(&self, request: RenderRequest, cancel: CancellationToken) -> Result<UiTree, PluginError>;
    pub async fn handle_event(&self, event: UiEvent, cancel: CancellationToken) -> Result<UiUpdate, PluginError>;
    pub async fn run(&self, input: PluginInput, cancel: CancellationToken) -> Result<PluginOutput, PluginError>;
    pub async fn call_tool(&self, name: &str, arguments: serde_json::Value, cancel: CancellationToken) -> Result<serde_json::Value, PluginError>;
}

pub struct PluginManifest {
    pub id: PluginId,
    pub name: String,
    pub version: semver::Version,
    pub kind: PluginKind,
    pub permissions: Vec<Permission>,
    pub extra: serde_json::Map<String, serde_json::Value>,
}

pub enum PluginKind { Node, Tool, Extension, Provider, Skill, Team }

pub struct UiTree { }
pub struct UiEvent { pub component: ComponentId, pub kind: UiEventKind, pub value: serde_json::Value }
pub struct UiUpdate { pub tree: Option<UiTree>, pub state: Option<serde_json::Value> }

pub fn normalize_node_menu(value: &serde_json::Value) -> Vec<NodeMenuItem>;
pub fn resolve_node_menu(saved: &[NodeMenuItem], nodes: &[NodeSummary]) -> Vec<NodeMenuItem>;
pub fn serialize_node_menu(items: &[NodeMenuItem], installed: Option<&HashSet<String>>) -> Vec<StoredNodeMenuItem>;

pub fn require_newer_version(current: &str, incoming: &str) -> Result<(), PluginError>;
pub fn read_skill_package(file_name: &str, bytes: &[u8], limits: ArchiveLimits) -> Result<SkillPackage, PluginError>;
```

`UiTree`、`UiEvent` 和 `UiUpdate` 由本模块定义，随 WIT 同步。字段详见 `wit/`。供界面使用的类型经 [app](app.md) 重导出。

### 需要的端口

| 端口 | 由谁实现 | 作用 |
|---|---|---|
| `HostServices`（HTTP、受限文件、配置、剪贴板、通知） | `app`（文件经 `workspace`，HTTP 经 [connectors](connectors.md) 的 `WebClient::request`）| 插件导入的宿主能力；每个调用先检查权限，接收绝对期限与取消令牌，超时和取消都要向下传递。HTTP 只能访问清单 `network` 权限声明的主机，目标须解析到公网地址，宿主不提供其他 HTTP 出口 |
| `PluginStorage` | `app`（经 `workspace`） | 保存与读取已安装的插件包与每个插件的配置 |

### 事件与错误

`PluginError`（稳定码）：`plugins.invalid_package`、`plugins.incompatible_version`（宿主与 WIT 版本不符）、`plugins.not_newer`（升级须更新）、`plugins.permission_denied`、`plugins.resource_limit`、`plugins.trap`（插件崩溃，含插件 ID，不含内部地址）、`plugins.timeout`、`plugins.cancelled`、`plugins.legacy_unsupported`（旧 JS 插件）。

### 数据格式

- **插件包**：`.ofplugin`（ZIP：`plugin.toml` 清单、`plugin.wasm` 组件、可选 `i18n/*.json`、资源）；最终命名待定。
- **技能包**：按文件名识别单 Markdown（安装为 `SKILL.md`）、ZIP、TAR、TAR.GZ 或 TGZ。文件和解包各以 20 MiB 为上限，压缩包最多 2000 条目。恰好一个 `SKILL.md`，全部资源位于其目录内，安装资源为普通文件。ZIP 仅支持存储与 Deflate，拒绝 ZIP64 与分卷。TAR 拒绝复杂 PAX/GNU 扩展。沿用路径、重名、条目长度和校验值验证，拒绝链接和特殊文件。
- **团队**：`team.json` 加成员 Markdown 与知识库。
- **设置**：`settings.json` 根层级保留 `nodeConfigs`、`toolConfigs`、`extConfigs`、`pluginInstalledAt`、`disabledSkills` 及未知字段。节点菜单单独在 `settings.general.nodeMenu`。
- **旧设置与技能包**：从 `master` 生成脱敏设置副本，插件配置修改后根键与未知字段仍在原位置。分别导入单 Markdown、ZIP、TAR 与 TAR.GZ，校验资源与旧版限制。
- **节点菜单**：`StoredNodeMenuItem` 沿用。

### 并发与线程

每个插件实例在专用线程或线程池任务中运行；调用 `async`，不阻塞调用线程；`PluginHandle` 可克隆，同一实例的调用串行。

### 稳定性

WIT 以包版本区分，宿主同时支持当前与前一个主版本；新增组件与能力是新增导出或可选字段。

## 对其他模块的要求

- `ui` 渲染 `app` 交付的 `UiTree`，把样式令牌映射到主题，并把 `UiEvent` 交给 `app`。
- `app` 通过 `PluginHandle` 请求初始树、转发用户事件并交付 `UiUpdate`。
- `app` 在安装前向用户展示权限并确认；把插件工具注册给 `agent`，把插件供应商注册给 `providers`。
- 日志：插件 ID、版本、调用名、耗时、燃料用量；不记录参数与返回值内容。

## 验收与测试

验收项如下。运行 `cargo test -p plugins`，用仓库内构建的测试插件（`tests/fixtures/` 放预编译的小 `wasm`，构建脚本也放在其中）：

- **清单与包**：合法与非法包；版本比较与 `not_newer`；技能 ZIP 的安全用例逐项移植自 master（路径穿越、符号链接、超限、复杂 TAR/ZIP 头）。
- **加载与调用**：节点、工具、扩展、供应商四种世界各一个插件；渲染、事件、运行、工具调用。
- **权限**：未声明的网络与文件调用被拒；声明但用户未授权被拒；路径越界被拒。
- **资源限制**：死循环（燃料耗尽）、内存膨胀、超时、并发限制；超限只终止该实例，宿主继续运行。
- **取消与超时**：覆盖排队取消、Wasm 循环中断和未响应的假 HTTP / 文件宿主导入。共享的截止时间到达后调用返回 `timeout`，用户取消返回 `cancelled`，后续调用仍能执行，已开始的副作用不重放。
- **声明式 UI**：树大小与深度限制；非法组件被拒；事件往返；补丁应用。
- **节点菜单**：`normalizeNodeMenu` 等用 master 的真实旧配置样本，输出与旧版一致（超过三级的提升、隐藏状态）。
- **旧插件**：`.umd.js` 被识别为 `legacy_unsupported` 且不执行。
- **日志**：没有插件参数或返回内容进入 `info` 及以上。

## 待定问题

- **插件包格式与命名**（仅所有者可决定）：`.ofplugin`、WIT 包名、版本策略。
- **声明式 UI 的首批组件与表达力**：旧节点（图像、视频、音频、生成节点）内部界面复杂，部分无法用声明式描述；需要决定哪些变为内置节点（由 `ui` 实现），哪些允许第三方插件。建议内置节点全部内置，第三方插件首批只支持"工具"与"供应商"，节点与扩展待声明式 UI 成熟后开放。
- **迁移指南与弃用时间表**：旧 JS 插件的处理；市场（`marketVersion`）是否继续。
- **WIT 的参考设计**：对照 Zed 扩展系统的 WIT 与权限设计，阶段 0 验证 Wasmtime 组件模型的启动耗时与内存。
- **插件后台服务**：旧 `pluginServer` 的使用场景清单，确认是否都能用导出函数加宿主事件替代。
