# Openflow 原生桌面版重构方案

## 1. 目标、指标与范围

### 1.1 目标

用 Rust + GPUI 重写 Openflow，将产品收敛为 Windows、macOS 和 Linux 上的原生桌面应用。正式发行版由桌面进程直接运行本地业务，移除 Electrobun、WebView、Bun/JS 运行时、Express 路由、本地 HTTP 监听和浏览器创作入口。**正式版不含任何 JS 运行时。**

动机：降低性能与内存开销；统一技术栈到 Rust。

两项改造放在同一个项目里推进：先确定纯桌面架构，再按功能同时完成 Rust 迁移和去 Server，每条功能链路直接接入进程内接口。`master`（文档中称"旧版"）在开发期作为行为对照，也可以暂时为未迁移的功能提供服务。

### 1.2 指标（先测基线，再定目标）

先在 `master` 的 Electrobun 版本上用同一设备测出以下基线，再据此确定原生版目标，作为 §4、§5 的验收依据：

- 大画布（如 2k / 5k 节点）拖动与缩放的帧耗时
- 长思考流期间的输入响应延迟
- 空闲与峰值内存
- 冷启动时间
- 安装包体积

### 1.3 范围

- 继续使用本仓库。所有 Rust 代码合入 `rust` 分支，`master` 分支作为行为与数据格式的对照参考；原生版验收后切换默认分支与发布，并给最后一个 TS/Vue 版本保留 Git tag。
- 移动端、独立 Server 入口、云社区和在线插件市场不进入迁移范围。多租户（Web 管理、账号、网关、账务）不在本项目考虑范围内，原生版不为其保留任何接口。
- 桌面应用继续主动调用模型供应商、外部浏览器和远程 MCP 等服务。FFmpeg、浏览器以及需要隔离的执行器可继续作为子进程运行。MCP、A2A 入站服务随 HTTP 宿主退出；将来若需要外部程序控制桌面应用，再单独设计进程通信及授权接口。

### 1.4 待确认项

- **入站服务**：去掉 MCP / A2A 入站后，是否有用户把 Openflow 当作 MCP Server 使用，是否接受这项功能倒退。
- **旧版功能范围对齐**：约定对齐时间点，或维护一张功能对齐清单，避免两边同时开发时原生版一直追不上。
- **插件破坏性变更**：见 §3.1。

## 2. Rust 应用结构

一个 Cargo workspace，每个业务模块一个 crate。`app` 组合模块，`ui` 负责主窗口与交互。[TrumanMap 编辑器](modules/trumanmap.md#进程与窗口)使用受 `app` 监督的附属进程，随桌面应用发行。模块文档记录契约和验收条件，并保持与实现一致。下表记录目标依赖方向，工作区清单用 `cargo metadata --locked --no-deps --format-version 1` 检查。

- 依赖规则、端口注入、契约流程与独立交付见 [迁移规则](AGENTS.md)。
- 各模块的职责、接口、`master` 对照位置与验收见下表。

### 2.1 crate 划分

| crate | 职责 | 允许的内部依赖 | 文档 |
|---|---|---|---|
| `logging` | P0 日志与诊断基础设施。SQLite 默认保留 7 天，数据库与 WAL 合计触发软清理，公开丢弃计数和降级状态。 | 无 | [logging](modules/logging.md) |
| `types` | 标识、稳定错误码与阶段码、任务事件、取消令牌和通用错误 `AppError`。序列化限于实际交换或持久化字段。 | 无 | [types](modules/types.md) |
| `canvas` | 旧画布格式、命令、撤销、排版。输入输出为字节或值。 | types、logging | [canvas](modules/canvas.md) |
| `workspace` | 目录能力、路径验证、文件修订与安全发布、项目列表、全局设置。用户数据的磁盘写入由本模块管理。 | types、logging | [workspace](modules/workspace.md) |
| `agent` | Openflow 的回合循环、工具框架、命令与补丁工具、macOS 沙箱和子 Agent；Seatbelt 策略取自 Codex。会话记录日志、上下文、模型流、团队、自动化调度与恢复由 Openflow 编写。所需能力由端口注入。 | types、providers、logging | [agent](modules/agent.md) |
| `providers` | 文本协议、媒体生成与查询、检查点和重复提交控制。 | types、logging | [providers](modules/providers.md) |
| `media` | 录音、播放、探测、预览、转码、导出。 | types、logging | [media](modules/media.md) |
| `local-models` | 模型目录、下载、进程内推理与语音处理。 | types、logging | [local-models](modules/local-models.md) |
| `text` | 文档格式、编码、原文字节、旧数据往返与文档抽取。 | types、logging | [text](modules/text.md) |
| `connectors` | 出站 MCP、A2A、浏览器 CDP、网页搜索与抓取。 | types、logging | [connectors](modules/connectors.md) |
| `plugins` | Wasmtime 宿主、WIT、权限、插件数据和声明式 UI。 | types、logging | [plugins](modules/plugins.md) |
| `scene` | 全景、打光、多角度预览。独立 wgpu 设备，初始输出 CPU 预览帧。 | types、logging | [scene](modules/scene.md) |
| `trumanmap` | 轨道 E。场景、导航和镜头编辑，附属进程拥有独立 Bevy 窗口。 | types、logging | [trumanmap](modules/trumanmap.md) |
| `app` | 组合根。装配业务模块、维护任务快照和审批、协调保存、恢复和跨模块流程。 | types、logging、业务 crate | [app](modules/app.md) |
| `ui` | 可执行入口、GPUI 视图和输入、系统集成与声明式插件渲染。业务操作经 `app`。 | app、logging、通用 UI 包 | [ui](modules/ui.md) |

`logging` 独立写入其专属日志目录。`types` 和通用包不依赖 `logging`。其余业务 crate 通过 `logging` 导出的接口记录日志。模块之间通过消费方端口协作，由 `app` 实现适配。常规业务模块间唯一直接依赖为 `agent → providers`。

### 2.2 `library/` 通用包

`node-graph` 与 `rich-text` 是自研的通用控件包，参考项目与许可证规则见 [§3.3](#33-自研控件的参考项目)。`theme` 是视觉基础设施，供 `ui` 与其他通用 UI 包依赖。旧格式、项目路径、撤销和节点业务分别留在所属业务 crate。

| 包 | 验证方向 | 使用方 | 文档 |
|---|---|---|---|
| `node-graph` | 自研 GPUI 无限画布控件：受控图、命中、驻留图数据，以及 2k/5k 节点的交互性能。 | `ui` | [node-graph](modules/node-graph.md) |
| `theme` | 风格、调色板与明暗模式三层令牌，合成唯一外观来源并投影到 GPUI Kit `Theme`。Kit `Theme` 只有单层颜色与圆角，缺少风格层令牌、画布语义色和投影参数，且 `node-graph`、`rich-text` 不能依赖 `crates/` 下的 crate。 | `ui`、`node-graph`、`rich-text` | [theme](modules/theme.md) |
| `rich-text` | 自研 GPUI 富文本编辑器：中文输入法、结构化编辑、复杂表格与源块写回。 | `ui`。若通用文档树确有必要，再评估由 `text` 使用，并同步修改依赖表与模块契约 | [rich-text](modules/rich-text.md) |

## 3. 模块迁移与依赖选型

先筛选旧行为与格式兼容、许可证和目标平台均合格的候选，再优先选择其中最流行的现成库。Star 数用于同类候选比较，与维护活动和发布可复现性一并审查。表中核查基于 **2026-12-05（新加坡时间）** 的仓库、发布记录和 API 文档，维护日期为最近推送或注明的发布日。平台列区分上游声明与待跑的原型。引入依赖前复核，Git 依赖锁定精确 `rev`。表中的候选仍待本项目验收。

| 领域与候选 | Star、维护活动与许可证 | 平台线索 | 选用条件 |
|---|---|---|---|
| [GPUI Kit 0.12.0 + GPUI](https://gpui-kit.com/docs/installation/) | Kit 21,962★，Zed 96,387★，均 12-04 推送。发布的 `gpui-kit` 与 `gpui-pre 0.3.15` 为 Apache-2.0 | 上游安装指南覆盖 macOS 15+、Windows 10+ MSVC、Linux Wayland/X11 | 优先按 Kit 发布清单成对使用，复用其 `TextView` 与原文编辑器。三平台运行窗口、菜单、IME 与高 DPI，并用 `cargo tree` 确认 GPUI 及配套 crate 源一致，发行功能使用原生窗口。 |
| [markdown 1.0.0](https://github.com/wooorm/markdown-rs)、[html5ever 0.27](https://github.com/servo/html5ever)、`markup5ever_rcdom` 0.3、`unicode-segmentation` | markdown-rs 1,602★，2025-04-23 推送，MIT；html5ever 为 MIT 或 Apache-2.0（2026-12-07 核查）。四者均已是 GPUI Kit `gpui-base` 的非可选依赖，不新增包 | 纯 Rust，随 GPUI Kit 在三平台构建 | `rich-text` 用 `markdown` 解析带字节偏移的块树，与 `TextView` 预览的块边界一致；旧版混合 HTML 用 `html5ever` 与 `markup5ever_rcdom`。备选 `pulldown-cmark`（2,773★，2026-11-30 推送，MIT，`into_offset_iter` 提供偏移）更活跃，但新增依赖且与预览解析器不同；`comrak`（BSD-2-Clause）只提供行列位置。`markdown` 长期无维护导致无法随 Kit 升级时，改用 `pulldown-cmark` 并在同一变更中更新本表。 |
| [rust-sugiyama 0.4.0](https://docs.rs/rust-sugiyama/0.4.0/rust_sugiyama/fn.from_graph.html) | 28★，2025-09-21 发布，MIT | 纯 Rust 图布局，三平台构建待验证 | `from_graph` 的回调可提供节点宽高。用旧 Node Dagre 夹具比较对齐、间距、分组约束和耗时。重新排版由用户显式触发。 |
| [AnyDoc 0.2.4 Rust 核心](https://docs.rs/anydoc/0.2.4/anydoc/) | 上游 23,842★，11-18 推送，MIT | 内存字节接口，三平台构建待验证 | 以旧 AnyDoc 0.2.4 结果为基准，验证二进制 Office 格式、加密或损坏文件、旧输入与输出限额。保持原文字节和编辑后的编码规则。 |
| [cap-std / cap-fs-ext](https://github.com/cap-std/cap-std)、[notify](https://github.com/notify-rs/notify)、[sha2](https://github.com/RustCrypto/hashes) | 849★ / 12-02 / Apache-2.0 WITH LLVM-exception 或 Apache-2.0 或 MIT。约 3,500★ / 11-21 发布 / CC0-1.0。约 2,400★ / 11-30 发布 / MIT 或 Apache-2.0 | Unix 与 Windows 目录能力及监听接口，SHA-256 为纯 Rust | 在三平台通过逐组件拒绝符号链接与重解析点、句柄相对发布、独占创建和修订冲突测试后采用文件原语。监听以外部变更提示为验收，事件丢失须能触发重扫。保存仍校验内容修订号。 |
| [tracing](https://github.com/tokio-rs/tracing)、[rusqlite](https://github.com/rusqlite/rusqlite) | 7,110★ / 11-12 / MIT。4,611★ / 12-03 / MIT | SQLite 本地存储，三平台打包时验证绑定和 SQLite 版本 | 按 [logging](modules/logging.md) 验证脱敏、队列背压与丢弃统计、降级、期限和 checkpoint。 |
| [Rig](https://github.com/0xPlaygrounds/rig)、[genai](https://github.com/jeremychone/rust-genai) | 9,388★ / 12-04 / MIT。960★ / 12-03 / MIT 或 Apache-2.0 | Rust 协议层，验证三平台同一 TLS 与代理设置 | 先验证 Rig 的三种协议、思考增量、工具参数分片、图像与用量，再按同一验收评估 genai 以填补缺口。 |
| [OpenAI Codex `codex-rs`](https://github.com/openai/codex) | 137,499★，2026-12-07 推送，Apache-2.0。crates.io 上无 `codex-core`，workspace 版本为 `0.0.0` | 复制的命令沙箱只覆盖 macOS（Apple 芯片与 Intel），其他平台不注册命令工具 | 按固定修订复制 Seatbelt 策略文件；工具框架、命令与补丁、回合循环和 multi-agent v2 由 Openflow 编写，范围与规则见 [agent](modules/agent.md#codex-来源)。复制文件保留上游许可证头，crate 内保留 `LICENSE` 与 `NOTICE`。 |
| [rmcp](https://github.com/modelcontextprotocol/rust-sdk) | 4,192★，12-03 推送，Apache-2.0 | Rust stdio 子进程和 Streamable HTTP，均须跑三平台连接测试 | 统一采用官方 SDK 两种出站传输。原生配置仅接受这两种出站传输。旧独立 SSE 数据随设置保留，连接器不读取旧配置。 |
| [官方 A2A Rust SDK](https://a2a-protocol.org/latest/sdk/rust/) | [a2aproject/a2a-rs](https://github.com/a2aproject/a2a-rs) 128★，12-04 推送，Apache-2.0 | 纯客户端 Rust 路径，三平台及旧远端团队实测待完成 | 优先官方发布的 [`a2a-client-lf`](https://docs.rs/crate/a2a-client-lf/latest)，在 Rust 中导入为 `a2a_client`，核对 Cargo 源。用旧 Agent Card、JSON-RPC、流、补充输入、状态查询和取消作验收。 |
| [Wasmtime](https://github.com/bytecodealliance/wasmtime) + WIT | 18,940★，12-04 推送，Apache-2.0 WITH LLVM-exception | 有 [分平台支持层级](https://docs.wasmtime.dev/stability-tiers.html) | 在三平台验证组件模型与所选架构。测客体和宿主导入的共同期限、取消和授权。 |
| [ort](https://github.com/pykeio/ort)、[whisper-rs](https://codeberg.org/tazz4843/whisper-rs)、[DeepFilterNet](https://github.com/Rikorose/DeepFilterNet) | 2,644★ / 12-03 / MIT 或 Apache-2.0。Codeberg 68★ / 03-12 发布 / Unlicense。5,169★ / 11-06 / `deep_filter` 为 MIT 或 Apache-2.0 | 依赖原生运行库和后端，CPU 与加速后端分平台验证 | 保留旧版的模型安装和语音处理行为。实测 `RunOptions::terminate`、Whisper abort callback、CPU 回退与运行库分发，核对模型和运行库授权。 |
| [FFmpeg / ffprobe](https://ffmpeg.org/legal.html)、[ffmpeg-next](https://github.com/zmwangx/rust-ffmpeg)、[rsmpeg](https://github.com/larksuite/rsmpeg) | 68,880★ / 12-04 / LGPL 或 GPL 视构建。2,033★ / 11-30 / WTFPL。878★ / 2025-08-24 / MIT。绑定另核对应原生库许可证 | 三平台的具体构建、编解码器和加速能力分别核对 | 首阶段用可执行文件探测、预览和导出。只有定位、同步或多节点预览达不到基线目标时才实测绑定的收益与发布成本。 |
| [wgpu](https://github.com/gfx-rs/wgpu) | 18,706★，12-04 推送，MIT 或 Apache-2.0 | macOS Metal、Windows DX12、Linux Vulkan 等，本项目需验证选定的实际后端 | `scene` 先通过有界异步读回建立多节点性能基线。针对各自窗口后端验证纹理交接、同步及资源生命周期，再按平台评估零拷贝。 |
| [Bevy](https://github.com/bevyengine/bevy)、[rerecast](https://github.com/janhohenheim/rerecast)、[polyanya](https://github.com/vleue/polyanya)、[vleue_navigator](https://github.com/vleue/vleue_navigator)、[dodgy_2d](https://github.com/andriyDev/dodgy) | 50,199★ / 12-04。188★ / 11-15。532★ / 11-09。507★ / 10-27。39★ / 03-09。均 MIT 或 Apache-2.0 | Bevy 桌面三平台与生态版本并行验证，导航和避让为 Rust 实现 | 在独立轨道对照真实场景，验证 glTF、寻路、避让、三平台独立窗口、场景与画布保存顺序。 |
| [cargo-packager / updater](https://github.com/crabnebula-dev/cargo-packager) | 516★，12-03 推送，MIT 或 Apache-2.0 | NSIS、DMG、deb、AppImage；按 §3.2 验证安装和更新产物 | 以平台包和签名更新的安装、升级及数据保留测试为准。2026-12-08 锁定 `cargo-packager-updater 0.2.3`，仅 `app` 使用；本地签名夹具验证清单、下载、签名拒绝和失败保留旧版本。 |
| [interprocess](https://crates.io/crates/interprocess) | 2026-12-08 核查：`2.4.11`，0BSD OR Apache-2.0，rust-version 1.75 | Unix 本地套接字、Windows 命名管道；同一 OS 用户 | 仅 `ui` 用于单实例：每用户端点、有界类型化启动请求、首实例竞争、接收确认与超时；不使用 TCP 监听。 |
| [keyring](https://crates.io/crates/keyring) | 2026-12-08 核查：`4.2.0`，MIT OR Apache-2.0，rust-version 1.88 | macOS Keychain、Windows Credential Manager、Linux Secret Service | 仅 `app` 用于供应商 API Key；设置只存 `apiKeyRef`，凭据库失败返回稳定错误，不回退明文。测试使用内存替身。 |
| [rfd](https://github.com/PolyMeilex/rfd) | 2026-12-08 核查：`0.18.0`，~856★，MIT | macOS（AppKit）、Windows（COM）、Linux（XDG Portal / GTK3）原生异步文件对话框 | 供 `ui` 实现 `Dialogs`（目录、文件、保存位置）；在三平台验证异步对话框不阻塞 GPUI 事件循环。 |

各模块规格列出其基础候选和用法。例如 `tokio`、`reqwest`、`serde`、`thiserror` 用于通用运行时和数据，`cpal`、`symphonia`、`rubato` 用于音频，`rust-i18n`（锁文件 `4.2.4`）用于文案，`image`（锁文件 `0.25.10`）用于位图解码与缩略图缩放，`chromiumoxide`、`scraper`、`htmd` 用于连接器。这些依赖随对应模块原型一起复核和锁定。`agent` 的日历调度使用 `chrono` 0.4 与 `chrono-tz` 0.10 读取 IANA 时区，夏令时跳过与回拨按 [agent](modules/agent.md#自动化调度认领与恢复) 的固定样本验收。

### 3.1 插件破坏性变更

正式版没有 JS 运行时，因此第三方 JS 插件和 JS 供应商脚本全部失效。已决定：插件 UI 采用声明式描述，由宿主用 GPUI 渲染，插件不直接绘制界面。待办：

- 设计声明式 UI 的描述格式（组件集合、状态绑定、事件回传），并在 WIT 中定义。
- 迁移指南与弃用时间表。
- extScaffold、toolScaffold、nodeScaffold、teamScaffold 对应的 Rust / WIT 脚手架作为交付物。

内置节点、工具和扩展迁成 Rust，沿用清单、配置、提示词、技能、预设和业务数据。

### 3.2 发行与旧数据目录

| 平台与渠道 | 首装 | 更新 |
|---|---|---|
| Windows | NSIS `.exe` | 签名的原始 NSIS 安装器 `.exe`，清单格式 `nsis` |
| macOS | `.dmg` 内的已签名和公证的 `.app` | 签名的 `.app.tar.gz`，清单格式 `app` |
| Linux AppImage | `.AppImage` | 签名的原始 `.AppImage`，清单格式 `appimage` |
| Linux Debian | `.deb` | 由系统包管理器管理安装和升级 |

首装、更新支持范围分别以构建产物和端到端测试为准。按发布版本与架构生成清单，校验签名后更新。上述更新形状对应 updater 0.2.3 的实际安装入口。Windows 和 Linux 入口直接写入已校验的载荷，macOS 入口解包 gzip/tar。更换 updater 版本时重新核对产物和签名格式。 [cargo-packager](https://docs.rs/crate/cargo-packager/latest/source/README.md) · [cargo-packager-updater 0.2.3](https://docs.rs/crate/cargo-packager-updater/0.2.3)

`workspace` 经打开的数据根处理写入。默认目录是下表的目标默认路径，显式 `--data-dir` 只接受绝对路径并优先；开发构建需要仓库 `data/` 时显式传入。不自动探测、复制或迁移旧安装旁 `data/`：既有文件保持原状，用户可显式指定数据根并打开项目，「关于」显示 `StoragePaths` 的实际结果。

| 平台 | 目标默认路径 | 旧路径（仅兼容参考，不自动探测） |
|---|---|---|
| Windows | `%LOCALAPPDATA%/Openflow/data` | 安装根的 `data/`。`apps/desktop/installer/installer.nsi` 记录 `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\local.openflow.desktop.stable` 的 `openflowInstallDirectory`，以及 `openflow.ini` 的 `[application]` 节，默认安装根是 `%LOCALAPPDATA%/local.openflow.desktop/stable`。 |
| macOS | `~/Library/Application Support/Openflow` | 旧 `.app` 同级的 `data/`。依据 `apps/desktop/src/index.ts` 的 `installDirectory` / `dataDirectory` 与 `apps/desktop/scripts/packageMacPkg.ts` 的 `/Applications` 安装位置。 |
| Linux | `${XDG_DATA_HOME:-$HOME/.local/share}/openflow/data` | 与上方目标路径一致。`apps/desktop/src/linuxLauncher.ts` 接受绝对且非根目录的 `XDG_DATA_HOME`。 |

更新、卸载、签名失败与更新中止均须验证数据保留。项目列表中的项目目录独立于应用数据根，继续按各自路径打开。

### 3.3 自研控件的参考项目

`node-graph`、`rich-text` 与视频播放器自研。GPUI 生态中同类开源实现 Star 少、维护不活跃，且多数锁定与 GPUI Kit 不同的 GPUI 来源，不作为依赖。下表项目只作实现参考，数据为 2026-12-07 的 GitHub 仓库信息，用 `gh api repos/<仓库>` 复查。

Openflow 保持 MIT 许可证。参考规则：

- 可以阅读任何项目的公开文档与行为。
- 复制 MIT 或 Apache-2.0 代码时，在文件头保留原版权与许可证声明；Apache-2.0 另保留 NOTICE 内容。
- 不复制 GPL、AGPL 或未声明许可证项目的代码。Zed 的界面与编辑器 crate（`editor`、`markdown`、`markdown_preview`、`image_viewer`、`keymap_editor`、`agent_ui`、`ui` 等）为 GPL-3.0-or-later，并依赖 Zed 自身的 `workspace`、`project`、`settings` 与 git 版 `gpui`，与 GPUI Kit 使用的 `gpui-pre` 不是同一个包，因此不复用。Zed 中 Apache-2.0 的只有 `gpui`、`sum_tree`、`collections`、`util`、`gpui_macros` 等底层 crate，GPUI Kit 已覆盖所需部分。

| 控件 | 参考项目 | Star、许可证、GPUI 来源 | 可参考内容 |
|---|---|---|---|
| `node-graph` | [tu6ge/ferrum-flow](https://github.com/tu6ge/ferrum-flow) | 98★，Apache-2.0，`gpui 0.2.2`，最近推送 2026-06-07 | 插件式交互、视口与连线绘制 |
| `node-graph` | [pacifio/gpui-flow](https://github.com/pacifio/gpui-flow) | 57★，MIT，Zed git `gpui`，最近推送 2026-03-23 | 仿 React Flow 的节点渲染、吸附与多选拖动、适配视图 |
| `node-graph` | [JetSquirrel/gpui-graph](https://github.com/JetSquirrel/gpui-graph) | 5★，Apache-2.0，`gpui-base 0.12.0`（与 GPUI Kit 同源） | 在同一 GPUI 版本上的绘制与输入接入 |
| `rich-text` | [wabzqem/gpui-kit-markdown-editor](https://github.com/wabzqem/gpui-kit-markdown-editor) | 25★，Apache-2.0（`Cargo.toml`），基于 GPUI Kit 的编辑器宿主接口 | 块编辑、跨块选择、输入法、输入规则与撤销 |
| `rich-text` | [mattrbdr/gpui-editor-ui](https://github.com/mattrbdr/gpui-editor-ui) | 1★，MIT，核心 crate 不依赖 GPUI | ProseMirror/Tiptap JSON 无损往返的块文档模型、斜杠与提及菜单 |
| 视频播放器 | [cijiugechu/gpui-video-player](https://github.com/cijiugechu/gpui-video-player) | 104★，MIT，GStreamer，`gpui-pre =0.3.9` | 帧上传为纹理、YUV 转换、播放状态与控件 |
| 视频播放器 | [karyalabs/gpui-av](https://github.com/karyalabs/gpui-av) | 0★，MIT，实验性 | 平台原生解码器接入 |

视频播放器不引入 GStreamer：解码与音画同步由 [media](modules/media.md#播放) 负责，`ui` 只呈现帧与控件，见 [ui 组件映射](modules/ui.md#组件映射)。

## 4. 数据兼容与性能验收

下列为验收项。先用 `master` 的行为和脱敏历史样本固定输入，再记录测试命令、平台、输入规模、指标与结果。

| 验收 | 样本与操作 | 应验证的结果 |
|---|---|---|
| 旧数据往返 | 从 `master` 复制画布、项目列表及设置样本。逐一执行打开、编辑、保存、重开和导出。 | 未知字段、旧 ID、端口、分组坐标和素材相对路径保留。文本无编辑时逐字节一致。设置损坏与读取失败分开处理。 |
| 写入安全与撤销 | 并发保存、外部修改、跨项目粘贴、删除最后一个画布、发布中断、Unix 符号链接与 Windows 重解析点。 | 完整文件独占发布，旧修订不会覆盖新内容，失败后编辑仍为未保存。画布命令与撤销可对照，保留最后一个画布。 |
| 任务与订阅恢复 | 脚本化模型流与本地假供应商的会话夹具，模拟订阅落后、待审批时重订阅、退出和自动化认领后崩溃。 | 保留可重取快照、审批和终态。验证流式工具分片、取消、分支、压缩和恢复，无重复认领和派发。 |
| 重复付费提交 | 假供应商先接单再超时、返回 5xx、应用写检查点失败或重启。 | 显示结果未知，优先恢复远端 ID 和已验证产物，无幂等支持时提交计数保持一次。 |
| 三平台构建与 IME | 在各平台用目标工具链运行 GPUI 原型和 `cargo tree`，实际录入中文拼音及编辑复杂表格。 | 依赖来源一致、窗口正常、组合输入与撤销可靠，旧文档结构保留。 |
| GPU 与媒体性能 | 同一设备和旧版基线运行 2k/5k 节点、持续预览、定位与长流输入。单测 GPU 读回、合成和多节点压力。 | 报告帧耗时、输入响应、资源上限、音画误差和画质，按 §1.2 的基线确定选用路径。 |
| 安装升级 | 用各平台的旧数据目录副本安装和升级，模拟未签名/损坏包、包安装失败、新旧目录并存和卸载。 | 每个安装及更新格式正确路由，来源可验证，既有项目与两份数据均保留。 |

## 5. 实施顺序与切换条件

### 阶段 0：技术验证（3–4 周，含放弃条件）

先验证 `logging` 和 `types`，优先交付 `logging`。其他候选按 §3 的选用条件独立收集原型证据；模块契约依赖某个候选之前，先复核该候选的结果。

- 三个平台分别验证 GPUI 窗口、菜单、中文输入法、高 DPI 和依赖来源。
- 同一设备用 2k/5k 节点测受控画布交互与命中。文档原型验证 AnyDoc 限制、编辑器输入法与复杂表格。
- 媒体实测定位、同步与多预览。3D 建立有界异步读回基线，逐平台评估纹理传递。Bevy 的轨道 E 独立验证。
- 验证打开目录能力与原子发布，回放出站协议、付费提交恢复和本地推理取消。

原型未通过时记录缺口与测量结果。对应的兼容、许可、平台或性能门槛满足后再确定该模块的契约。

### 阶段 1：首条原生链路

在独立分支建立 Rust 工作区，完成「打开旧项目 → 编辑画布 → 撤销 → 保存 → 重开」。这条链路直接调用进程内 Rust 模块，验证旧格式和保存安全。大图交互随 GPUI 原型验收。首批任务见 [workspace 施工单](tasks/workspace.md) 与 [canvas 施工单](tasks/canvas.md)。两者独立验证后，由 `app` 串联目录项身份、磁盘修订号和画布编辑修订号。

### 阶段 2：并行轨道

先确定 `providers` 的文本请求和流事件契约。契约确定后，`providers` 的文本协议、媒体生成及恢复，可与 `agent` 的会话、团队、自动化及工具实现并行。`agent` 通过脚本化模型流独立验收，两个模块通过各自完整的验收矩阵后，由 `app` 用真实模块、脱敏数据和本地假供应商跑通无界面链路。施工顺序见 [任务索引](tasks/README.md#供应商与-agent)。

GPUI 产品界面在两个模块及 `app` 无界面链路均验收通过后开工；`library/` 下的 `theme`、`node-graph` 与 `rich-text` 不依赖业务模块，不受此限，可提前实施，见[任务索引](tasks/README.md#library-通用包)。外部连接器、媒体处理和插件宿主各按本轨道交付，各模块对这些能力的端口验收使用假实现。

| 轨道 | 内容 |
|---|---|
| A 核心 | 供应商、工作区、画布、项目与设置、GPUI 外壳及安装能力。 |
| B agent | 编写回合循环、工具框架、命令与补丁工具、macOS 沙箱和子 Agent；Seatbelt 策略取自 Codex，自研会话记录日志、团队与自动化。以脚本化模型流和「长思考流 → 工具修改当前画布 → 取消或撤销」验收。 |
| C 媒体与本地模型 | 媒体节点、录音播放、导出、本地推理。每迁完一条链路，就移除它对旧运行时的依赖。 |
| D 文档编辑器 | 交付自研的 GPUI 富文本编辑器，验收中文输入法、表格、任务列表与旧数据往返。 |
| E TrumanMap | 独立验证 Bevy 编辑器及其与桌面应用的装配。主线切换时是否允许暂缺，需在立项时写明。 |

每条轨道有自己的验收与切换条件，旧版保留作为数据格式和行为对照。

### 阶段 3：切换正式发行

原生版通过功能兼容、性能和平台验收后，切换默认构建。正式安装包仅包含原生桌面运行时及保留功能所需的工具（如 FFmpeg）。保留旧版 tag，供回退和旧项目对照。

## 6. 前置规范与风险

- **Rust 规范见 AGENTS.md**：命名遵循 Rust 惯例（`snake_case` / `UpperCamelCase`），`rust` 分支允许并要求新增测试，重点覆盖旧数据往返、agent 行为对照、写入安全和画布撤销。
- **主要风险**：GPUI 快照与 Kit 的版本一致性及辅助技术支持、跨 GPU 后端的纹理交接、富文本和 TrumanMap 的旧格式兼容、Codex 复制件的闭包范围与自动化恢复。
