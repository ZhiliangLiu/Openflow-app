# Openflow 原生桌面版重构方案

## 1. 目标、指标与范围

### 1.1 目标

用 Rust + GPUI 重写 Openflow，将产品收敛为 Windows、macOS 和 Linux 上的原生桌面应用。正式发行版由桌面进程直接运行本地业务，移除 Electrobun、WebView、Bun/JS 运行时、Express 路由、本地 HTTP 监听和浏览器创作入口。**正式版不含任何 JS 运行时。**

动机：降低性能与内存开销；统一技术栈到 Rust。

两项改造放在同一个项目里推进：先确定纯桌面架构，再按功能同时完成 Rust 迁移和去 Server，每条功能链路直接接入进程内接口。旧版在开发期作为行为对照，也可以暂时为未迁移的功能提供服务。

### 1.2 指标（先测基线，再定目标）

先在现有 Electrobun 版本上用同一设备测出基线，再把原生版目标写成具体数字，作为 §4、§5 的验收依据：

- 大画布（如 2k / 5k 节点）拖动与缩放的帧耗时
- 长思考流期间的输入响应延迟
- 空闲与峰值内存
- 冷启动时间
- 安装包体积

基线与目标数值待测量后填入此处。

### 1.3 范围

- 继续使用现有仓库。所有 Rust 代码合入 `rust` 分支，`main` 分支作为行为与数据格式的对照参考；原生版验收后切换默认分支与发布，并给最后一个 TS/Vue 版本保留 Git tag。
- 已删的移动端、独立 Server 入口、云社区和在线插件市场不进入迁移范围。多租户（Web 管理、账号、网关、账务）不在本项目考虑范围内，原生版不为其保留任何接口。
- 桌面应用继续主动调用模型供应商、外部浏览器和远程 MCP 等服务。FFmpeg、浏览器以及需要隔离的执行器可继续作为子进程运行。已有 MCP、A2A 入站服务随 HTTP 宿主退出；将来若需要外部程序控制桌面应用，再单独设计进程通信及授权接口。

### 1.4 待确认项

- **入站服务**：去掉 MCP / A2A 入站后，是否有用户把 Openflow 当作 MCP Server 使用，是否接受这项功能倒退。
- **旧版功能冻结**：约定冻结时间点，或维护一张功能对齐清单，避免两边同时开发时原生版一直追不上。
- **插件破坏性变更**：见 §3.1。

## 2. Rust 应用结构

一个 Cargo workspace，每个业务模块一个 crate，由编译器强制模块边界。目标是各模块可以由一个 agent 独立开发、独立验证、独立测试、独立交付：先为每个模块设计并冻结契约（contracts），再各自实现。

- 依赖规则、协作方式（端口注入）、契约流程、交付标准：见 [`AGENTS.md`](AGENTS.md)。
- 每个模块的职责、契约、master 参考位置、验收与待定问题：见 [`modules/`](modules/)。

### 2.1 crate 划分

| crate | 职责 | 允许的内部依赖 | 文档 |
|---|---|---|---|
| `logging` | **P0，最先开发。** 日志与诊断基础设施：日志存本地 SQLite，默认保留 7 天；统一导出 `tracing` 宏供各模块使用；脱敏、`Secret` 包装、运行与崩溃记录、UI 日志面板的查询与订阅、诊断包导出。 | 无 | [logging](modules/logging.md) |
| `types` | 极小的共享契约：各种 ID、任务事件（进度、完成、失败、取消）、取消令牌、基础错误。只依赖 serde、thiserror、tokio-util（取消令牌），不放业务逻辑。 | 无 | [types](modules/types.md) |
| `canvas` | 节点、连线、分组、文档模型、编辑命令、撤销、自动排版、旧画布格式的读写（输入输出都是字节或值，**不做磁盘 IO**）。 | types、logging | [canvas](modules/canvas.md) |
| `workspace` | 项目根目录、素材相对路径、文件授权、原子保存、写入冲突、项目列表、全局设置存取。所有磁盘写入的唯一入口。 | types、logging | [workspace](modules/workspace.md) |
| `agent` | 会话、上下文、模型流、工具调度、子 Agent、团队、自动化、取消；对外启动任务、发送消息、取消、订阅事件。工具通过 `Tool` trait 注入。 | types、providers、logging | [agent](modules/agent.md) |
| `providers` | 供应商配置、协议映射、文本 / 图片 / 视频 / 音频生成与帧分析的请求、流式、轮询和取消。 | types、logging | [providers](modules/providers.md) |
| `media` | 录音、播放、缩略图、解码、转码、导出，每个任务独立进度、取消和结果。 | types、logging | [media](modules/media.md) |
| `local-models` | 本地推理：ort、Whisper、DeepFilterNet、Demucs，模型文件下载与管理。 | types、logging | [local-models](modules/local-models.md) |
| `text` | 格式识别与解码、Markdown 与富文本文档树的转换、旧数据往返、文档抽取；文档树与编辑命令在 `library/rich-text`；不含渲染与输入法控件。 | types、logging、library/rich-text | [text](modules/text.md) |
| `connectors` | 出站 MCP、A2A、浏览器 CDP、网页搜索与抓取。 | types、logging | [connectors](modules/connectors.md) |
| `plugins` | 插件清单、Wasmtime 宿主、WIT、权限，以及声明式 UI 的描述数据结构（渲染在 UI 层）。 | types、logging | [plugins](modules/plugins.md) |
| `scene` | 全景、打光、多角度的 wgpu 预览与 WGSL 着色器，输出纹理。 | types、logging | [scene](modules/scene.md) |
| `trumanmap` | TrumanMap（Bevy），轨道 E，独立构建，可单独运行。 | types、logging | [trumanmap](modules/trumanmap.md) |
| `app` | 组合根（无 GPUI）：应用状态、模块装配、端口适配（画布工具、工作区工具、媒体工具注册给 agent；保存时画布交给 workspace）、跨模块流程。可无界面做集成测试。 | 全部业务 crate、logging | [app](modules/app.md) |
| `ui` | GPUI 视图、画布与编辑器渲染、输入法、菜单、窗口、多语言文案、声明式插件 UI 渲染、3D 纹理合成。可执行文件入口。 | app、logging、gpui、gpui-component | [ui](modules/ui.md) |

除 `types` 和 `library/` 外，所有 crate 都依赖 `logging`。业务 crate 放 `crates/`，目录与 crate 同名，例如 `crates/canvas/`；自研通用包放 `library/`。workspace 成员为 `crates/*` 与 `library/*`。

### 2.2 `library/`：自研通用包

放没有现成主流 Rust 实现、又与 Openflow 业务无关的自研代码，规则见 [`AGENTS.md`](AGENTS.md)。

| 包 | 内容 | 使用方 | 文档 |
|---|---|---|---|
| `node-graph` | GPUI 无限画布控件：视口、缩放、框选、命中检测、连线绘制、虚拟化，不含节点业务。 | `ui` | [node-graph](modules/node-graph.md) |
| `rich-text` | GPUI 富文本编辑控件：输入法、表格、任务列表、查找替换，文档树模型与命令。不含 Tiptap 数据映射（留在 `text`）。 | `ui`、`text` | [rich-text](modules/rich-text.md) |

**已核查（GitHub / crates.io，2026-12）**：下列需求先找主流实现，找不到才自研。

| 需求 | 现有开源实现 | 结论 |
|---|---|---|
| 分层图排版 | `rust-sugiyama`（28★，近 9 万下载，基于 petgraph，MIT）；Dagre 移植 `dagre`（0.1.2，约 1.2 万下载，仓库 6★）、`dagre-rs`（10★）等均为个位数 Star | **不自研。** 用 `rust-sugiyama`，不追求与 Dagre 坐标一致（旧坐标按原样打开，仅显式重新排版才更新）。阶段 0 验证其是否支持节点尺寸与分组，不支持再评估 `dagre` 或自研。 |
| 导航网格与寻路 | `rerecast`（Recast 移植，188★，v1.0.0）、`polyanya`（532★）、`vleue_navigator`（507★，Bevy 集成）；`oxidized_navigation` 已归档 | **不自研。** TrumanMap 用 `rerecast` 生成、`polyanya` / `vleue_navigator` 寻路。 |
| 人群避让 | `dodgy_2d`（ORCA，39★，约 4 万下载，Apache-2.0） | **不自研避让算法。** 用 `dodgy_2d`；人群行为和世界生活逻辑属于 TrumanMap 业务，留在 `trumanmap`。 |
| GPUI 节点图画布 | `ferrum-flow`（97★）、`gpui-flow`（56★）、`gpui-ui-kit` 的 workflow 画布（108★） | 均低于 1k Star、处于早期，也不覆盖分组、撤销和大画布虚拟化。**自研 `node-graph`**，可参考 ferrum-flow（Apache-2.0）的设计。 |
| GPUI 富文本编辑 | `gpdoc`（6★，headless）、`gpui-editor`（17★）、`kael` 的 `rich_text`（只读展示）；`quiet-md`（3.4k★，MIT）与 `velotype`（669★，Apache-2.0）是应用而非可复用库 | 没有可依赖的库。**自研 `rich-text`**，输入法与块模型可参考 quiet-md、velotype 的实现。 |

因此 `library/` 初始只有两个包。若阶段 0 前出现合格的主流实现，就删掉对应条目。

## 3. 模块迁移与依赖选型

选型原则：优先选 Rust 社区的事实标准，或有大型产品在生产中使用的方案；没有主流方案的明确写「自研」，不拿小库凑数。所有 Star 数、版本、许可证和平台支持在引入前于 GitHub / crates.io 实时复核，本文不写未核实的数字。

| 领域 | 选型 | 说明 |
|---|---|---|
| UI 框架 | **GPUI + gpui-component**（longbridge） | Zed 与 Longbridge Pro 在生产中使用，提供 60 多个组件（Dock、表格、输入框、编辑器）。二者只能从 git 依赖，必须锁定 rev。备选 Iced，仅在阶段 0 失败时启用；不选 Slint（GPL 或商业授权）。 |
| 渲染与 3D 预览 | **wgpu** | GPUI 在 Linux 已改用 wgpu（2026-02 起），macOS 为 Metal，Windows 为 DirectX。3D 视口的纹理共享需按平台分别验证。全景 GLSL 移植到 WGSL，保留相机行为和 PNG 导出。 |
| TrumanMap | **Bevy** | glTF 用 Bevy 自带加载。导航网格用 **rerecast**（生成）+ **polyanya** / vleue_navigator（寻路），人群避让用 **dodgy_2d**；世界生活与舞台逻辑自研，留在 `trumanmap`。 |
| 异步、网络、数据 | **tokio、reqwest、serde / serde_json** | 画布和插件数据结构用 `#[serde(flatten)]` 的 extra 字段保留未知字段，保证旧数据原样往返。 |
| 错误与日志 | **thiserror + anyhow、tracing** | |
| 文件 | 标准库 + **tempfile**（原子覆盖）+ **notify**（监听） | 取代 `@openflow/file`，保留原子覆盖、独占创建与路径校验。 |
| 画布图结构 | **petgraph** | 图结构与算法；连线、分组、视口、缩放、框选、命中和撤销自研。 |
| 自动排版 | **rust-sugiyama**（基于 petgraph） | 已有主流实现，不自研；Graphviz 需额外打包 C 程序。旧画布坐标按原样打开，只有显式重新排版才更新位置，因此不要求与 Dagre 坐标一致。阶段 0 验证节点尺寸与分组支持。 |
| Markdown | **pulldown-cmark**（渲染、流式聊天）+ **comrak**（文档编辑往返，GFM 表格与任务列表） | pulldown-cmark 不擅长回写 Markdown。 |
| 代码高亮 | **tree-sitter** | |
| 富文本编辑器 | **自研**（`library/rich-text`），基于 gpui-component 的输入与编辑组件 | Rust 没有主流富文本编辑组件。Tiptap 数据映射、表格、任务列表、图片、查找替换自行实现，重点验收中文输入法与旧数据往返。 |
| 图片 | **image + fast_image_resize + imageproc** | Photon 仅在需要与旧滤镜逐像素一致时作为参考。 |
| 文档抽取 | **calamine**（表格）、**pdfium-render**（PDF）、docx 用 zip + quick-xml | 备选 kreuzberg，核对许可证后再定。 |
| 音视频 | **ffmpeg-next / rsmpeg**（解码、播放），导出转码继续用 FFmpeg 程序 | 单一 FFmpeg 栈，避免 GStreamer 在 Windows / macOS 的打包负担。验证多节点预览、定位、字幕、音画同步、导出和取消。 |
| 音频 I/O | **cpal + symphonia + rubato** | 录音与输出、解码、重采样。 |
| 本地推理 | **ort**（ONNX）、**whisper-rs**、DeepFilterNet 官方 Rust 库 | 尽量在进程内运行。Demucs 前后处理按现有模型输入输出移植。 |
| LLM 供应商层 | **Rig**（仅用其 provider、streaming、tool 层） | agent 循环、会话 JSONL、分支、压缩、取消、队列改派自研，以 Pi 0.85.1 链路和 Openflow 本地补丁的行为说明为验收依据。各供应商的思考增量与工具参数分片逐个验证。开发期可用现有 Pi 做行为对照，正式版不含。 |
| MCP | **rmcp**（官方） | 仅出站。 |
| A2A | 待核实 | 复核 a2a-rs 是否官方、是否活跃；否则自研出站客户端。 |
| 浏览器 CDP | **chromiumoxide** | 异步，与 tokio 一致；以当前 CDP 行为和实时预览验收。 |
| 网页抓取 | **scraper + htmd** | 搜索、抓取工具保留现有操作契约与确认流程。 |
| 插件 | **Wasmtime + WIT 组件模型** | 参考 Zed 扩展系统的 WIT 设计。用 WIT 定义宿主能力，明确文件、网络和工具权限。 |
| 多语言 | **rust-i18n**（复用旧键值字典），需复数与性别规则时用 **fluent** | 主题、图标、快捷键和中英翻译资源继续复用。 |
| 系统集成 | **rfd**（文件对话框）、**muda**（菜单）、**tray-icon**（托盘） | macOS 主菜单优先用 GPUI 自带能力。保留深链接、文件关联、窗口状态和安装数据目录。 |
| 打包与更新 | **cargo-packager** + 其 updater | 覆盖 NSIS、DMG、deb、AppImage。macOS 由 PKG 改为 DMG：现有 PKG 的主要用途是 postinstall 准备 Bun 运行时，原生版不再需要。macOS 数据目录不再放在 `.app` 同级（`/Applications` 下普通用户无写权限），改放 `~/Library/Application Support/`；Windows 与 Linux 的数据目录规则另行确认。 |

### 3.1 插件破坏性变更

正式版没有 JS 运行时，因此第三方 JS 插件和 JS 供应商脚本全部失效。已决定：插件 UI 采用声明式描述，由宿主用 GPUI 渲染，插件不直接绘制界面。待办：

- 设计声明式 UI 的描述格式（组件集合、状态绑定、事件回传），并在 WIT 中定义。
- 迁移指南与弃用时间表。
- extScaffold、toolScaffold、nodeScaffold、teamScaffold 对应的 Rust / WIT 脚手架作为交付物。

内置节点、工具和扩展迁成 Rust，沿用清单、配置、提示词、技能、预设和业务数据。

## 4. 数据兼容与性能验收

- **旧项目可原地打开。** 保留画布节点 ID、端口、分组坐标、插件数据、素材相对路径、配置、项目列表和对话历史。当前源码写入的画布标记是 `openflowCanvas`，实际支持范围以历史项目样本验证。用副本验证打开、编辑、保存、重开和导出。
- **先固化格式说明。** 从现有 TS 代码整理画布、对话、配置的格式说明，并收集真实历史项目样本，作为两版共同的依据。
- **写入安全从首条链路做起。** 保留原子覆盖、独占创建、工作区根目录与符号链接校验、写入顺序和已有冲突检测。保存失败时保留未保存内容并显示错误。迁移过程保留原始数据，不启动旧的多租户服务或清理线上数据。
- **Agent 兼容验证使用真实会话副本。** 以项目当前 Pi 0.85.1 链路为基准，覆盖思考增量、工具参数分片、取消、历史 JSONL、分支、压缩、恢复，以及本地补丁的队列改派和移除。切换项目、关闭面板和退出应用时也要验证任务生命周期。
- **性能用相同输入对比。** 在同一设备上用真实大画布、长思考流和媒体节点，对照 §1.2 的基线与目标测帧耗时、输入响应与峰值内存。3D 验收增加多节点连续预览、纹理合成开销和截图画质。发布前验证 Windows、macOS、Linux 的安装、升级、旧数据路径和中文输入。

## 5. 实施顺序与切换条件

### 阶段 0：技术验证（3–4 周，含放弃条件）

**开发顺序：`logging` 与 `types` 的契约最先冻结，`logging` 最先交付**，之后其他模块和本阶段的验证才开始。理由：阶段 0 的结论（输入法、纹理共享、帧耗时、依赖冲突）和之后所有模块的故障排查都靠日志；master 只有 Windows 上追加写入 `app.log` 的临时方案（无分级、无轮转、无脱敏），新版需要一个真正的日志系统。

在 Windows、macOS、Linux 上验证：

- GPUI 窗口、菜单、中文输入法、高 DPI。
- 在各平台各自的渲染路径上嵌入 wgpu / Bevy 视口，验证 GPU 纹理共享，不经 CPU 读回。
- 5k 节点画布原型的帧耗时，对比 §1.2 基线。
- GPUI、gpui-component、wgpu、Bevy、ffmpeg-next 可共同编译，锁定各依赖的 git rev 与版本。

任一项不通过，记录原因并改方案：换用 Iced，或 3D 改用独立窗口。不带着未解决的问题进入后续阶段。

### 阶段 1：首条原生链路

在独立分支建立 Rust 工作区，完成「打开旧项目 → 编辑画布 → 撤销 → 保存 → 重开」。这条链路直接调用进程内 Rust 模块，验证旧格式、保存安全和大图交互。

### 阶段 2：并行轨道

| 轨道 | 内容 |
|---|---|
| A 核心 | GPUI 外壳、工作区、画布、项目与设置、供应商、安装能力。 |
| B agent | 自研 agent 循环，跑通「长思考流 → 工具修改当前画布 → 取消或撤销」，并通过旧会话副本验收。 |
| C 媒体与本地模型 | 媒体节点、录音播放、导出、本地推理。每迁完一条链路，就移除它对旧运行时的依赖。 |
| D 文档编辑器 | 自研富文本编辑，单独排期，验收中文输入法、表格、任务列表与旧数据往返。 |
| E TrumanMap | 作为 Bevy 项目单独立项。主线切换时是否允许暂缺，需在立项时写明。 |

每条轨道有自己的验收与切换条件，旧版保留作为数据格式和行为对照。

### 阶段 3：切换正式发行

原生版通过功能兼容、性能和平台验收后，切换默认构建。正式安装包仅包含原生桌面运行时及保留功能所需的工具（如 FFmpeg）。保留旧版 tag，供回退和旧项目对照。

## 6. 前置规范与风险

- **Rust 规范已写入 AGENTS.md**：命名遵循 Rust 惯例（`snake_case` / `UpperCamelCase`），`rust` 分支允许并要求新增测试，重点覆盖旧数据往返、agent 行为对照、写入安全和画布撤销。
- **主要风险**：GPUI 无稳定版本，只能锁 git rev，且无障碍能力有限；GPUI 与 wgpu / Bevy 同窗口的纹理共享；富文本编辑器与 TrumanMap（约 14.9 万行 TS）体量；Pi 行为的自研复刻。

## 7. 状态说明

本文基于现有源码与上游资料整理。尚未进行候选库联合编译、性能实测、三平台安装或旧数据往返，选型表均待阶段 0 与引入前复核后确认。
