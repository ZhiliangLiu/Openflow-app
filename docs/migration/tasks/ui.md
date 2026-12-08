# ui 施工单

## 1. 概览

`ui` 是 Openflow 桌面应用的可执行入口与 GPUI 视图层，负责主页、项目、全局素材库、工作区（画布、文档、分栏、AI 助手）、整页设置、全局命令面板、原生菜单、多语言、主题挂载、插件声明式渲染与 `PlatformPorts` 实现。所有业务逻辑、文件写入与设置持久化经 `app::AppHandle` 完成，不直接依赖业务 crate，也不使用 `std::fs` 读写用户数据。屏幕设计、性能预算、视觉交互约束与接口契约以 [ui 模块规格](../modules/ui.md) 和 [app 模块规格](../modules/app.md) 为准，本文只说明分步施工、文件归属与验收命令。

本文用到的术语：

| 术语 | 含义 |
|---|---|
| 原型帧 ID | Figma 文件 `Openflow`（`DoruiFxLIlXrBfCn0tEFkG`）`Theme / 05 · Screens` 中每屏暗 / 亮两版的节点 ID，完整索引见 [ui 规格 › 原型与设计源](../modules/ui.md#原型与设计源)。 |
| Kit 主题 | `gpui_kit::component::Theme`；由 `theme::install` 投影并经 `Theme::update` 调整 `font_size`（驱动 `window.rem_size()`），不可直接修改 `Theme::global_mut`。 |
| 工作量计数 | `crates/ui/src/perf.rs` 记录的确定性统计项（重建节点数、`GraphData::replace` 调用数、投影次数、转录刷新行数、会话通知次数），供 CI 在 `TestAppContext` 中断言。 |
| 细节分级 | `node-graph` 的 `DetailLevel::{Full, Simplified}`，以及 `ui` 在 `Simplified` 下以 `zoom < 0.25` 进一步区分的色块层。 |
| 尾随滚动 | `MessageScrollerState` 在距底 48 px 内自动跟随新追加内容；用户上滚即停止跟随并展示「回到最新」。 |

## 2. 实施者规则

1. 在独立 git worktree 中实施，基于 `rust` 分支。只修改本任务「文件」一栏列出的路径；需要改别的文件时停止并上报。禁止创建任何 `mod.rs` 文件（统一使用 Rust 2018+ 同级模块文件如 `src/state.rs`、`src/canvas/nodes.rs`）。
2. 代码中不写任何注释（`//`、`///`、`//!`、`/* */`），TOML 与 YAML 清单也不写 `#` 注释。`#[expect(..., reason = "...")]` 等属性不算注释，不得用来掩盖未处理的中间警告。
3. 生产代码禁止 `unwrap()`、`expect()`、`panic!`、`unreachable!`、`todo!`、`unimplemented!`、`unsafe`，以及可能越界的下标（使用 `.get(...)`、迭代器、`zip`）。测试代码允许 `unwrap()` 与 `assert!`。
4. 只使用 `UI-1` 声明的依赖。禁止直接引入 `gpui`、`gpui-pre`、`gpui-component`、`gpui-base`、`gpui-shell` 或除 `app`、`logging` 外的任何业务 crate；GPUI 类型一律经 `gpui_kit` 重导出导入，业务类型一律经 `app` 重导出导入。禁止直接调用 `std::fs` 读写用户数据。
5. 严格遵守 [crates/ui/AGENTS.md](../../../crates/ui/AGENTS.md) 与 `.agents/skills/gpui-kit`、`.agents/skills/gpui-kit-design-guides` 的规范：
   - `render()` 必须纯净：不在 `render()` 中修改状态、调用 `cx.notify()`、创建 `Entity` 或 `FocusHandle`、注册 `cx.subscribe`/`cx.observe` 或 `cx.spawn`。
   - 全高多栏横排（侧栏 + 内容、工作区三栏、主从分栏）使用 `h_flex().items_stretch().size_full()`；可收缩滚动子容器设置 `flex_1().min_w_0().min_h_0()`；滚动条归属滚动容器边缘，内边距写在滚动容器内部。
   - 重复、交互与滚动元素一律使用稳定的业务领域 `ElementId`（如 `canvas_id.as_u64()`、`document_id.as_u64()`、节点 ID、会话文件、静态键），禁用列表下标或译文。
   - 交互视图的 `FocusHandle` 显式调用 `.tab_stop(true)`；模态层使用 `FocusTrapElement`；Escape 关闭最上层浮层并将焦点还给触发者。
   - 所有应用内命令与页内导航用 `Button`（低强调选 `ghost` / `outline`），`Link` 仅用于外部 URL；`primary` 仅授予决策区默认 `Enter` 提交；选中态用条目自身表面填充，不画左侧竖条。
   - 颜色、圆角、阴影、高光、毛玻璃、间距与字号只取 `AppTheme` / `cx.theme()` 令牌（`AppTheme::shadow`、`AppTheme::top_highlight`、`style.material.backdrop_blur`、`colors.surface.scrim`）和 rem 缩放辅助（`p_2`、`gap_3`、`text_sm`）；禁止十六进制/`rgb`/`rgba`/`hsla` 字面量；`px(...)` 只用于有文档说明的物理几何（画布坐标、1 px 细线、位图尺寸、基准字号）。
   - 全部动效必须经 `crates/ui/src/motion.rs` 与 `gpui_kit::base::motion::{Presence, MotionReveal, Keyframes, Stagger, Transition, Easing}`、`TextViewMotion`、`ShimmerText`、`MessageScroller::with_bottom_fade`、`node_graph::EdgePresentation` 实现，遵守系统「减少动态效果」与**空闲零重绘**，禁止在视图中散落自建循环定时器。
   - 快捷键绑定（`cx.bind_keys`）必须在构建原生菜单（`cx.set_menus`）之前；每次 `theme::install` 后必须立即重施当前 `ui.fontScale`（基于 `style.font.size_md = 14 px`）并通过 `rem_revision` 失效受 `window.rem_size()` 影响的缓存（`MessageScrollerState::remeasure`、节点卡测量）。
   - 所有可见文案走 `t!("area.component.item")`；打开对话框/侧拉面板的命令以单个省略号 `…` 结尾（不用 `...`）；删除类 `AlertDialog` 点名具体对象与动词（如「删除“主流程.canvas”？」+「删除」），绝不提供「全部同意」，取消不调用 `app`。
6. 日志一律经 `logging::{info!, debug!, warn!, trace!}` 输出结构化字段，不覆盖默认 target，禁止 `println!`、`eprintln!`、`dbg!`；绝不记录提示词、回复、文件内容、文件路径、URL 或密钥。
7. UI 集成测试使用 `#[gpui_kit::test]` 与 `gpui_kit::test::{TestWindowExt, TestSupportExt, TestInput, TestAppContextExt}`，测试文件按需显式导入 Kit 类型，禁止 `use gpui_kit::*;`（会遮蔽 Rust 内置 `#[test]`）；自定义可测元素把 `.id(...).test_support()` 放在 `.track_focus(&handle)` 之前；后端统一使用 `app::test_support::{TestAppHarness, RecordingPlatformPorts, ScriptedTextProvider, ScriptedMediaProvider}`。
8. 写代码前用 `git -C <主检出路径> show master:<路径>` 阅读任务列出的 `master` 文件；只读行为与旧 i18n 键，绝不粘贴 TypeScript。
9. 每个任务结束时必须通过本任务「完成条件」中的命令。中间任务允许未接线的 `pub(crate)` 项出现 `dead_code` 警告，不得抑制；波次 4b 合入后 `cargo clippy -p ui --all-targets --locked -- --deny warnings` 须零警告。

## 3. 依赖图与并行波次

依赖关系：

- `UI-2`、`UI-3`、`UI-4`、`UI-P` 需要 `UI-1`。
- `UI-5` 需要 `UI-2`、`UI-3`、`UI-4`。
- `UI-6`、`UI-7`、`UI-8` 需要 `UI-5`（并行推进；其中 `UI-6`、`UI-7` 在 `app` 的 `U2`、`U6` 合入前针对 `U1` 桩与 `U9` 假实现开工）。
- `UI-9`、`UI-10`、`UI-11a`、`UI-13` 需要 `UI-5`、`UI-P`。
- `UI-12` 需要 `UI-11a`（独立于 `UI-11b` 先行合入）。
- `UI-11b` 需要 `UI-9`、`UI-11a`、`UI-12` 以及 [node-graph 施工单 T10](node-graph.md#t10-宿主交互与连线表现扩展)。
- `UI-14`、`UI-15a`、`UI-16`、`UI-17`、`UI-18`、`UI-19`、`UI-20`、`UI-21` 需要波次 3c（`UI-11b`、`UI-12`、`UI-13`、`UI-10`）；其中括号内为对应的 `app` 真实实现任务，合入前可依据 `U1` 契约桩与 `U9` 测试夹具开工。
- `UI-15b` 需要 `UI-15a` 及 `app` 的 `U2`、`U3`、`U4`、`U11`。
- `UI-F` 需要 `UI-1`，以合成帧夹具验收，可在媒体和场景业务实现前交付。
- `UI-22` 需要波次 4b、`UI-F` 与 [app U14](app.md#u14-播放器与媒体工具装配)。`UI-24` 先后均可，采用已配置的系统 FFmpeg 完成 `UI-22` 的播放与本地处理验收。
- `UI-23`、`UI-24` 需要波次 4b 及各自的业务装配。
- `UI-25a` 需要波次 4b、`UI-F` 与 [app U15](app.md#u15-离屏场景预览与取景)。`UI-25b` 需要波次 4b 与 [app U16](app.md#u16-白模预演会话与画布装配)。两项各自验收。
- `UI-26` 需要波次 4b（原生菜单与打包不依赖未交付模块；波次 5 接入后无需返工）。
- `UI-27` 在波次 0–4b 和 `UI-26` 完成后先执行首轮验收。波次 5 合入后复跑最终验收，并核对波次 5 的真实能力。

| 波次 | 同波可并行任务 | 开工前须已合入 | 跨模块前置（[app 施工单 §9](app.md#9-界面支撑接口) 等） |
|---|---|---|---|
| 0 | `UI-1` 脚手架、跨模块桩签名与依赖锁定 | 无 | `app` `U1`（提供全部重导出与方法桩） |
| 1 | `UI-2` i18n 与错误/阶段映射、`UI-3` 平台端口、`UI-4` 应用状态桥与偏好、`UI-P` 性能夹具与基准骨架 | `UI-1` | `UI-4` 合并前需 `U2`；`UI-P` 需 `U9` |
| 2 | `UI-5` 主页外壳、路由与动效策略、`UI-6` 首页 A1 与白模预演入口、`UI-7` 项目页与新建项目 A2–A6/A8、`UI-8` 全局命令面板 A7 | 波次 1（`UI-6`–`UI-8` 可针对 `UI-1` 预声明签名与 `UI-5` 并行，合并在 `UI-5` 之后） | `UI-6`/`UI-7` 真实集成需 `U2`、`U6` |
| 3a | `UI-9` 工作区外壳与标签、`UI-10` 文件树与大纲、`UI-11a` 画布增量投影与引用索引、`UI-13` 画布保存冲突与外部变更 | `UI-5`、`UI-P` | `UI-9` 导出需 `U6` |
| 3b | `UI-12` 节点卡骨架、缩略图缓存与基础内置节点 | `UI-11a` | 无 |
| 3c | `UI-11b` 画布面板交互、连线表现与 1000 节点基准 | `UI-9`、`UI-11a`、`UI-12` | `U6`、`U7`、[node-graph T10](node-graph.md#t10-宿主交互与连线表现扩展) |
| 4a | `UI-14` 文档面板与全文搜索替换、`UI-15a` 会话转录模型与百万字基准、`UI-16` 素材库与图像查看器、`UI-17` 运行编排与生成节点/费用确认/B3、`UI-18` 设置外壳/外观/通用/个性化/开发者/关于、`UI-19` 文字与媒体模型/余额、`UI-20` 连接器设置、`UI-21` 日志与诊断 | 波次 3c | `UI-14` 需 `U5`/`U10`；`UI-16` 需 `U7`；`UI-17` 需 `U8`；`UI-18` 个性化需 `U11`；`UI-19` 需 `U4`；`UI-20` 完整操作随 [`issues/app-connectors-integration.md`](../../../issues/app-connectors-integration.md) |
| 4b | `UI-15b` AI 助手完整视图（卡片、输入框、历史、自动化） | `UI-15a` | `U2`、`U3`、`U4`、`U11`（`agentNodeTools`） |
| 独立前置 | `UI-F` 视频与离屏预览共用帧合成 | `UI-1` | 无 |
| 5 | `UI-22` 视频/音频播放与媒体节点、`UI-23` 插件页与 `UiTree`、`UI-24` FFmpeg 与本地模型设置、`UI-25a` 离屏预览、`UI-25b` 白模预演 | 波次 4b；`UI-22`、`UI-25a` 另需 `UI-F` | `UI-22` 需 `U14`；`UI-25a` 需 `U15`；`UI-25b` 需 `U16`；其余按各任务前置 |
| 6 | `UI-26` 原生菜单、窗口状态、单实例、协议链接与打包更新 → `UI-27` 验收 | 首轮需波次 0–4b 和 `UI-26`；完整验收另需波次 5 | 首轮所用 `app` 接口及 `node-graph` T10 已验收；`UI-20` 按自身可用性条件验收 |

**文件归属与防冲突规则**：

- 共享清单与入口文件（根 `Cargo.toml`、`Cargo.lock`、`crates/ui/Cargo.toml`、`crates/ui/src/main.rs`、`crates/ui/src/ui.rs` 及各同级父模块文件 `src/{state,shell,home,workspace,canvas,document,agent,settings}.rs`、`src/canvas/nodes.rs`）**只由 `UI-1` 修改**（`main.rs` 仅在 `UI-26` 接入单实例转发时再做一次明确修改）。`UI-1` 一次性创建全部源码桩文件、预声明全部跨波次 `pub(crate)` 分发签名（节点体分发、设置分区分发、菜单与窗口守卫入口、左栏素材与视频查看器入口）及全部 21 个空词条文件 `crates/ui/locales/<area>.yml`；后续任何任务都只填充自己的文件，绝不修改共享清单或跨任务文件。
- 词条防冲突：每个任务只编辑自己专属的 `crates/ui/locales/<area>.yml`（如 `errors.yml`、`shell.yml`、`home.yml`、`canvas.yml`、`local_models.yml`），使用 `rust-i18n` 的 `_version: 2` 格式在编译期合并，避免并行合并冲突。
- `Cargo.lock` 串行：`UI-1` 更新锁文件前先同步 `rust` 分支最新的 `Cargo.lock`；与 `tasks/app.md` 的 `U1` 串行更新锁文件。
- 合并策略：每波结束后由 `ui` 负责人依次合并本波分支并执行本波全部任务的「完成条件」，按 [§7 最终验收](#7-最终验收) 分别记录首轮与波次 5 合入后的证据。

## 4. 最终文件树

| 仓库根路径 | 职责 | 所属任务 |
|---|---|---|
| `Cargo.toml`、`Cargo.lock` | 工作区依赖登记 `rfd`、`rust-i18n`、`tokio`、`image` 并锁定版本 | `UI-1` |
| `crates/ui/Cargo.toml` | 声明内部 `[lib] path = "src/ui.rs"` 与 `[[bin]] name = "openflow"`，启用 `gpui-kit` 的 `assets`/`syntect`（开发依赖 `test-support`）与 `app` 的开发特性 `test-support` | `UI-1` |
| `crates/ui/src/main.rs` | 极薄可执行入口：解析 CLI、单实例转发并调用 `ui::run` | `UI-1`、`UI-26` |
| `crates/ui/src/ui.rs` | 库根：声明全部私有与 `pub` 模块、`rust_i18n::i18n!("locales", fallback = "en")` 与 `run` 引导函数 | `UI-1` |
| `crates/ui/src/cli.rs` | CLI 参数解析（`--data-dir`、`--workspace`、`--log-level`、`openflow://`） | `UI-1` |
| `crates/ui/src/i18n.rs` | 语言解析与切换、`localize_error`、`localize_stage`、旧键兼容辅助与完整性校验入口 | `UI-2` |
| `crates/ui/src/platform.rs` | 实现 `PlatformPorts` 五个端口（`rfd` 对话框、GPUI `AlertDialog` 确认、文件管理器、链接打开、通知、剪贴板） | `UI-3` |
| `crates/ui/src/perf.rs` | 工作量计数器（原子计数/快照）、帧耗时统计（p50/p95/p99）与 `rem_size` 失效版本 | `UI-P` |
| `crates/ui/src/bench_fixtures.rs` | 确定性夹具生成器（1000 节点 + 3000 连线带引用画布、100 万字流式会话、无头测试窗口启动辅助；供 `tests/` 与 `examples/` 共用，无 `mod.rs`） | `UI-P` |
| `crates/ui/src/motion.rs` | 统一动效策略 `MotionPolicy`、时长阶梯、标准 `Easing`、系统减少动态效果与 `Presence`/`MotionReveal`/`Keyframes`/`Stagger` 辅助 | `UI-5` |
| `crates/ui/src/state.rs` | 状态父模块声明与导出 | `UI-1` |
| `crates/ui/src/state/app_state.rs` | `AppState` 实体、`EventPump` 后台订阅、按帧合并事件、`ResyncRequired` 恢复、项目会话与本地模型/ASR 就绪状态 | `UI-4` |
| `crates/ui/src/state/preferences.rs` | `UiPreferences` 实体、500 ms 合并提交（经 `SettingsPatch::with_path` 读写 `settings.*` 嵌套路径）、`app.conflict` 重读重放、主题与 `ui.fontScale` 联动同步 | `UI-4` |
| `crates/ui/src/state/errors.rs` | `ErrorCenter` 实体、5 秒同码同对象合并计数、可恢复通知与阻断对话框分发 | `UI-4` |
| `crates/ui/src/shell.rs` | 外壳父模块声明与导出 | `UI-1` |
| `crates/ui/src/shell/root.rs` | `AppShell`、`Route`、主页外壳 `HomeShell`（240/72 px `Sidebar` 平滑过渡、窄窗收起）、全局快捷键、焦点管理与通知/错误层 | `UI-5` |
| `crates/ui/src/shell/command_palette.rs` | 全局命令面板（A7，⌘K / ⌘P，前缀 `>`/`@`/`#`，10000 项扫描上限、后台索引与 ≤ 16 ms 过滤） | `UI-8` |
| `crates/ui/src/shell/menu_and_window.rs` | 原生菜单（`cx.bind_keys` 后 `cx.set_menus`）、`AppMenuBar` 回落、窗口几何恢复、单实例与 `openflow://` 队列、更新界面 | `UI-26` |
| `crates/ui/src/home.rs` | 主页父模块声明与导出 | `UI-1` |
| `crates/ui/src/home/home.rs` | 首页（A1：问候、创作输入、10 占位语、附件规则、快速开始 4 卡、继续创作 3 卡、任务队列、Agent 动态、提示卡、`ui.startupAnimation` 错峰入场）与白模预演主页入口 | `UI-6`、`UI-25b`（接入真实场景操作） |
| `crates/ui/src/home/projects.rs` | 项目页（A2/A3 网格与列表、搜索、排序、分页、重命名、导出、重定位、移除）、A5 欢迎与 A6 空态 | `UI-7` |
| `crates/ui/src/home/new_project.rs` | 新建项目对话框（A4/A8 目录检查、非空带指令「移除指令并打开」） | `UI-7` |
| `crates/ui/src/home/assets.rs` | 全局素材库（C4 文件夹树、筛选计数、虚拟网格、多选序号、详情栏、「保存到素材库」对话框） | `UI-16` |
| `crates/ui/src/home/asset_viewer.rs` | C5 图像查看器（缩放/平移/切换/Escape）与 C6 视频查看器壳 | `UI-16`（C5）、`UI-22`（C6 帧接入） |
| `crates/ui/src/home/plugins.rs` | 本地插件管理页（安装、启停、配置、导出分享、卸载确认） | `UI-23` |
| `crates/ui/src/workspace.rs` | 工作区父模块声明与导出 | `UI-1` |
| `crates/ui/src/workspace/workspace.rs` | `WorkspaceShell`（标题栏、标签行、左/中/右 `h_resizable` 三栏、分栏切换、状态栏、离开保存守卫、导出项目包） | `UI-9` |
| `crates/ui/src/workspace/tabs.rs` | 标签模型（预览标签替换与固定、同名父路径、右键 `TabAction`、关闭栈 20、拖动排序） | `UI-9` |
| `crates/ui/src/workspace/file_tree.rs` | 左栏文件树（虚拟化、200 ms 递归筛选、画布展开为节点、多选批量进度、650 ms 拖悬展开、键盘与右键菜单）与大纲 | `UI-10` |
| `crates/ui/src/workspace/search.rs` | 项目全文搜索与替换面板（⌘⇧F，`search_project_text` / `replace_project_text`、`Diff` 预览、可停止替换） | `UI-14` |
| `crates/ui/src/canvas.rs` | 画布父模块声明与导出 | `UI-1` |
| `crates/ui/src/canvas/projection.rs` | `CanvasProjection`、`NodeViewModel` 缓存、`Arc::ptr_eq` 增量更新、`ReferenceIndex`（O(度) 邻接与引用序）与三档缩放分级 | `UI-11a` |
| `crates/ui/src/canvas/panel.rs` | `CanvasPanel`（`node-graph` 宿主、`EdgePresentation` 显隐/着色/流动动画、三种空态、工具条、缩放、小地图、选区工具条、选区连接柄、添加节点 B2、右键菜单、快捷键、剪贴板与拖放 C7/C9） | `UI-11b` |
| `crates/ui/src/canvas/save_status.rs` | 画布保存状态、冲突对话框（重新载入/另存副本/二次确认覆盖）、外部变更横幅与监听降级手动重载 | `UI-13` |
| `crates/ui/src/canvas/node_card.rs` | 通用节点卡骨架（三档细节、`AppTheme::shadow(Elevation::Node)`、标题重命名、端口、引用高亮、状态点 `Keyframes` 呼吸）与 256 MiB 视口优先 LRU 缩略图解码缓存 | `UI-12` |
| `crates/ui/src/canvas/nodes.rs` | 内置与插件节点分发（按节点类型路由到 `basic`/`generation`/`media_nodes`/`scene_nodes`/`truman_map`/`plugin_ui`） | `UI-1` |
| `crates/ui/src/canvas/nodes/basic.rs` | 文本节点、图像节点、分组节点视图与工具操作 | `UI-12`、`UI-25a`（接入三个图像工具） |
| `crates/ui/src/canvas/nodes/generation.rs` | 图像生成、视频生成（含 6 模式与 `retake`）、音频生成、文本生成视图，引用序 `{{ref N}}`、价格标签、历史记录（20/页）与运行编排/费用确认/B3 | `UI-17` |
| `crates/ui/src/canvas/nodes/media_nodes.rs` | 视频节点、音频节点、帧分析节点与播放器控件 | `UI-22` |
| `crates/ui/src/live_frame.rs` | 有界 RGBA8 帧转换、窗口图集逐出和视图生命周期 | `UI-F` |
| `crates/ui/src/canvas/nodes/scene_nodes.rs` | 全景、打光、多角度离屏预览及取景 | `UI-25a` |
| `crates/ui/src/canvas/nodes/truman_map.rs` | TrumanMap 节点封面、编辑和导出入口 | `UI-25b` |
| `crates/ui/src/document.rs` | 文档父模块声明与导出 | `UI-1` |
| `crates/ui/src/document/panel.rs` | `DocumentPanel`（C1 富文本 / C2 原文 / 预览三态、4 种编码、400 ms 自动保存、C3/C8/C10/C11 冲突与外部变更、`openWithDialog`） | `UI-14` |
| `crates/ui/src/agent.rs` | AI 助手父模块声明与导出 | `UI-1` |
| `crates/ui/src/agent/transcript.rs` | `TranscriptModel`（行模型、8 KB Markdown 块边界切段、按帧刷新缓冲、尾段无高亮流式 + 封段单次 `syntect` 着色、`MessageScrollerState` 48 px 尾随 + `with_bottom_fade`、后台预解析 `splice`、`rem_size` 失效） | `UI-15a` |
| `crates/ui/src/agent/panel.rs` | `AgentPanel` 壳、头部（重命名、子 Agent 弹层、节点工具控制）、目标栏、自动化状态条、排队面板与计划评审卡 | `UI-15b` |
| `crates/ui/src/agent/cards.rs` | 思考卡（`ShimmerText` + `MotionReveal`）、工具调用卡（≤ 16 KB JSON / > 16 KB 纯文本）、命令卡与全文侧拉面板、浏览器回合面板、补丁审批卡（`DiffState` 折叠）、多字段提问卡、计划清单、子 Agent 卡 | `UI-15b` |
| `crates/ui/src/agent/composer.rs` | AI 输入框（可调高度、`@` 三来源提及菜单、`/` 命令与技能菜单、附件与长粘贴转文件、Enter 排队 / ⌘Enter 引导、模型与推理弹层、上下文用量环、ASR 就绪语音入口） | `UI-15b` |
| `crates/ui/src/agent/history_and_auto.rs` | 历史对话侧拉面板（分组、只读旧会话、删除与最后会话保护）与自动化三视图侧拉面板 | `UI-15b` |
| `crates/ui/src/settings.rs` | 设置父模块声明与分区分发 | `UI-1` |
| `crates/ui/src/settings/shell_and_general.rs` | `SettingsShell`、外观（D4 含 `ui.fontScale` 实时预览）、通用（语言/通知/连线/快捷键录制/3 级节点菜单/默认打开方式）、个性化（`AGENTS.md` 与本地记忆）、开发者、关于 | `UI-18` |
| `crates/ui/src/settings/models.rs` | 文字模型设置（D1–D3/D10–D12/D14–D16/D24/D27/D33/D37）与媒体模型设置（D13/D17–D23/D25–D26/D28–D32/D35–D36，含余额、费用提醒与旧 `.ts` 删除） | `UI-19` |
| `crates/ui/src/settings/connectors.rs` | 连接器设置（D5/D9 MCP 表、快速/JSON/MCPB 导入、测试连接、A2A 团队、连接器授权审批卡） | `UI-20` |
| `crates/ui/src/settings/logs.rs` | 日志与诊断设置（D6–D8 `DataTable` 后台查询、行展开、诊断包导出与取消、`app.logging_unavailable` 空态） | `UI-21` |
| `crates/ui/src/settings/media_and_local_models.rs` | FFmpeg 设置（检测、下载线路与取消、路径）与本地模型设置（ONNX Runtime / whisper.cpp 状态、下载与导入） | `UI-24` |
| `crates/ui/src/plugin_ui.rs` | 声明式 `UiTree` 校验与 GPUI 组件渲染、`UiEvent` 回传 | `UI-23` |
| `crates/ui/locales/*.yml` | 21 个按区域拆分的 `_version: 2` 双语词条（`errors.yml`、`shell.yml`、`home.yml`、`projects.yml`、`command.yml`、`workspace.yml`、`file_tree.yml`、`canvas.yml`、`canvas_nodes.yml`、`document.yml`、`agent.yml`、`assets.yml`、`settings_general.yml`、`settings_models.yml`、`settings_connectors.yml`、`settings_logs.yml`、`media.yml`、`plugins.yml`、`local_models.yml`、`scene.yml`、`menu.yml`） | `UI-1` 创建空壳，各任务填各自文件 |
| `crates/ui/tests/*.rs` | 各任务独立 UI 集成测试文件（按任务命名，互不冲突，均从 `ui::bench_fixtures` 导入公共夹具，无 `mod.rs`） | 各任务各自创建 |
| `crates/ui/examples/canvas_bench.rs` | 1000 节点 + 3000 连线 + 10% 图像节点真实窗口基准（支持 `--bench` 输出 p50/p95/p99） | `UI-P` 骨架，`UI-11b` 接真实 `CanvasPanel` |
| `crates/ui/examples/chat_bench.rs` | 100 万字流式会话（6000 字/秒 + 思考 + 50 工具卡）真实窗口基准（支持 `--bench` 输出帧耗时与按键延迟） | `UI-P` 骨架，`UI-15a` 接真实 `TranscriptModel` |

## 5. 架构与数据流草图

```mermaid
flowchart LR
  app["app::AppHandle<br/>subscribe() / async methods"] --> pump["EventPump<br/>后台 tokio 任务"]
  pump -->|每帧批量取出并按对象合并| state["AppState<br/>前台窄实体分发"]
  state --> pref["UiPreferences<br/>500ms 合并 + 主题/rem 同步"]
  state --> err["ErrorCenter<br/>5s 去重 + 通知/对话框"]
  state --> shell["AppShell / Route<br/>Home / Workspace / Settings"]
  state --> proj["CanvasProjection<br/>Arc::ptr_eq 增量 + ReferenceIndex"]
  proj --> canvas["CanvasPanel<br/>node-graph 受控宿主 + 256MiB 缩略图 LRU"]
  state --> doc["DocumentPanel<br/>RichText / Editor / TextView"]
  state --> trans["TranscriptModel<br/>8KB 切段 + MessageScroller"]
  trans --> agent["AgentPanel<br/>独立 Composer 实体不受流式通知"]
  pref -->|Theme::update font_size| rem["window.rem_size() 版本递增<br/>失效行高与测量缓存"]
```

数据流不变量：

- `EventPump` 不阻塞 GPUI 线程；事件通道掉队返回 `ResyncRequired` 时，统一回到 `subscribe()` 取最新 `AppSnapshot` 并通知打开的画布、文档与 Agent 会话重新同步。
- 画布拖动、框选、缩放由 `node-graph` 内部维护瞬态预览，宿主每帧零投影；释放后提交单条 `CanvasCommand`。
- 对话流式增量按帧刷新，只通知 `TranscriptModel` 尾行 `remeasure_items`；`Composer` 是独立实体，流式期间不被通知，保证输入框按键延迟 ≤ 16.7 ms。

## 6. 任务

### UI-1 脚手架、跨模块桩签名与依赖锁定

- **目的**　一次性固定工作区新依赖、`crates/ui` 的库与可执行目标、启动顺序、全部无 `mod.rs` 的同级模块文件桩、跨波次 `pub(crate)` 分发签名和全部 21 个词条文件桩，使后续所有波次在独立文件中零冲突并行推进。
- **前置**　[app 施工单 U1](app.md#u1-脚手架重导出与公共契约) 已合入（或本任务先针对已存在签名建桩，在 `U1` 合入后立即联编）。阅读 `library/theme/examples/gallery.rs`、`library/node-graph/examples/large_graph.rs` 的窗口引导，以及 `master:apps/desktop/src/index.ts` 的启动参数与默认数据目录逻辑。
- **文件**

| 路径 | 动作 | 说明 |
|---|---|---|
| `Cargo.toml` | 修改 | 在 `[workspace.dependencies]` 追加 `rust-i18n = "4"`（复用锁文件 `4.2.4`）、`rfd = { version = "0.18", default-features = false, features = ["xdg-portal"] }`（2026-12-08 核查 `0.18.0`，MIT）、`tokio = { version = "1", features = ["rt-multi-thread", "sync", "time"] }`（复用锁文件 `1.54.1`）、`image = "0.25"`（复用锁文件 `0.25.10`） |
| `Cargo.lock` | 修改 | 依赖写入清单后运行 `cargo build -p ui`，由 Cargo 更新锁文件；随后以 `--locked` 验证 |
| `crates/ui/Cargo.toml` | 修改 | 声明 `[lib] name = "ui" path = "src/ui.rs"` 与 `[[bin]] name = "openflow" path = "src/main.rs"`；依赖 `app`、`logging`、`theme`、`node-graph`、`rich-text`、`gpui-kit`（workspace + `features = ["assets", "syntect"]`）、`tokio`、`rust-i18n`、`rfd`、`serde`、`serde_json`、`image`；开发依赖 `gpui-kit`（workspace + `features = ["test-support"]`）、`app`（workspace + `features = ["test-support"]`）、`insta` |
| `crates/ui/src/main.rs` | 修改 | 解析 `CliArgs` 并调用 `ui::run` |
| `crates/ui/src/ui.rs` | 创建 | 库根：`rust_i18n::i18n!("locales", fallback = "en")`、全部模块声明、`run(CliArgs)` 启动管线（调用 `shell::menu_and_window` 预声明桩） |
| `crates/ui/src/cli.rs` | 创建 | `CliArgs` 解析 `--data-dir`、`--workspace`、`--log-level` 与位置 `openflow://` 链接 |
| `crates/ui/src/{i18n,platform,perf,bench_fixtures,motion,plugin_ui,live_frame,state,shell,home,workspace,canvas,document,agent,settings}.rs`、`crates/ui/src/canvas/nodes.rs` 及各子模块桩文件 | 创建 | 按 §4 最终文件树建全全部同级父模块与子模块可编译桩（禁止任何 `mod.rs`），预声明跨波次 `pub(crate)` 分发函数 |
| `crates/ui/locales/*.yml`（21 个文件） | 创建 | 均只写 `_version: 2`，含 `local_models.yml`，供各任务独立填充 |

- **接口**

```rust
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CliArgs {
    pub data_dir: Option<PathBuf>,
    pub workspace: Option<PathBuf>,
    pub log_level: Option<String>,
    pub protocol_urls: Vec<String>,
}

impl CliArgs {
    pub fn parse_from<I, S>(iter: I) -> Result<Self, String>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>;
}

pub fn run(args: CliArgs) -> std::process::ExitCode;
```

在对应父模块文件中预先声明以下跨波次 `pub(crate)` 桩（默认返回降级占位或空操作，由各自负责任务填实现，从而后续任务绝不修改其他任务文件）：
- `canvas::nodes::render_node_body(node_type: &str, vm: &NodeViewModel, zoom_tier: ZoomTier, ...)`（按类型路由到 `basic`、`generation`、`media_nodes`、`scene_nodes`、`truman_map`、`plugin_ui`）；
- `settings::render_settings_section(section: SettingsSection, ...)`（按分区路由到 `shell_and_general`、`models`、`connectors`、`logs`、`media_and_local_models` 与 `home::plugins`）；
- `shell::menu_and_window::{sync_keymap_and_menus, clamp_window_bounds, install_close_guard, enqueue_protocol_urls, drain_protocol_urls}`；
- `home::assets::render_sidebar_browser(...)` 与 `home::asset_viewer::open_video_viewer(...)`。

- **步骤**
  1. 在根 `Cargo.toml` 的 `[workspace.dependencies]` 中追加 `tokio`、`rust-i18n`、`rfd`、`image`，保持现有 `gpui-kit` 版本不变。
  2. 更新 `crates/ui/Cargo.toml`，同时声明 `[lib]` 与 `[[bin]]`，启用 `gpui-kit` 的 `assets`（Lucide 图标）和 `syntect`（代码块高亮），并在 `[dev-dependencies]` 启用 `gpui-kit` 与 `app` 的 `test-support`。
  3. 编写 `crates/ui/src/cli.rs`，纯解析命令行参数，不触碰文件系统；非法参数返回可读错误并退出码 2。
  4. 编写 `crates/ui/src/ui.rs`，按严格顺序编排启动：构建 Tokio 多线程运行时 → 构造 `AppConfig::with_runtime(rt.handle().clone())` 与 `PlatformPorts` → 在 Tokio 上 `App::start` → `gpui_kit::application().with_assets(gpui_kit::assets::Assets).run(|cx| { gpui_kit::init(cx); theme::install(...); shell::menu_and_window::sync_keymap_and_menus(...); gpui_kit::open_window(...); })`；窗口关闭时经 `App::shutdown` 刷盘退出。
  5. 创建 §4 最终文件树中全部同级父模块文件、子模块可编译桩（含上述预声明 `pub(crate)` 分发入口，严禁 `mod.rs`）与 21 个 `_version: 2` 词条桩文件。
  6. 运行 `cargo tree -d` 确认 `gpui-pre` 未重复，`cargo build -p ui` 通过。
- **注意事项与陷阱**
  - 绝不可在 `crates/ui/Cargo.toml` 直接添加 `gpui` 或 `gpui-pre`；`with_assets(gpui_kit::assets::Assets)` 需要 `gpui-kit` 的 `assets` 特性。
  - `gpui_kit::init(cx)` 必须在 `theme::install(...)` 和任何组件构造之前调用；`open_window` 自动挂载 `Root`，不要在视图内手动再包一层 `Root`。
  - 禁止在 GPUI 主线程调用 `rt.block_on(...)` 执行长任务，只在 `App::start` 之前与 `App::shutdown` 退出收尾时等待运行时。
- **日志**　在 `ui::run` 记录启动与退出 `logging::info!(has_workspace_arg, protocol_url_count, "ui startup")`，绝不记录 `--data-dir`、`--workspace` 完整路径或 `openflow://` 原始 URL。
- **i18n**　仅创建 21 个 `_version: 2` 词条文件空壳；CLI 参数错误在日志与本地化初始化前输出标准英文短语。
- **测试**　创建 `crates/ui/tests/cli.rs`，测试合法参数、重复标志、未知标志、`openflow://` 链接收集与空参数默认值。
- **完成条件**　`cargo build -p ui`、`cargo test -p ui --test cli`、`cargo tree -d -p ui`（确认无重复 GPUI 包）全部通过；`cargo metadata --locked --no-deps --format-version 1` 显示 `ui` 的工作区直接依赖仅为 `app`、`logging`、`theme`、`node-graph`、`rich-text`。

---

### UI-2 i18n 基础与错误/阶段映射

- **目的**　建立 `rust-i18n` 语言切换、`AppError` 稳定错误码映射、`StageCode` 阶段码映射以及 `theme` 交接词条，确保全应用所有可见文案、错误和进度条均无硬编码和缺漏。
- **前置**　`UI-1`；阅读 [ui 规格 › 多语言](../modules/ui.md#多语言)、[app 规格 › 事件与错误](../modules/app.md#事件与错误)、[theme 施工单 › UI 本地化交接](theme.md) 以及各已交付业务模块（`types`、`workspace`、`canvas`、`providers`、`agent`、`connectors`、`logging`）的「事件与错误」章节；用 `git show master:packages/i18n/src/locales/{en,zhCn}.json` 核对复用旧键。
- **文件**

| 路径 | 动作 | 说明 |
|---|---|---|
| `crates/ui/src/i18n.rs` | 修改 | 填充语言解析、切换、`LocalizedError`、`localize_error`、`localize_stage`、`localize_palette_error` |
| `crates/ui/locales/errors.yml` | 修改 | 写入全部已交付模块稳定错误码 `error.<code>`、全部阶段码 `task.stage.<code>`、`theme.*` 与 `workspace`/`canvas` 交接词条 |
| `crates/ui/tests/i18n.rs` | 创建 | 扫描全部 `locales/*.yml` 与各模块文档稳定码，校验键完整性、占位符一致、无 `...`、英文资源不含中文 |

- **接口**

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalePreference {
    System,
    En,
    ZhCn,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalizedError {
    pub message: String,
    pub error_id: String,
    pub code: String,
    pub external_quote: Option<String>,
    pub retryable: bool,
}

pub fn apply_locale(preference: LocalePreference, system_locale: Option<&str>) -> &'static str;
pub fn localize_error(error: &app::AppError) -> LocalizedError;
pub fn localize_stage(stage: &app::StageCode) -> String;
pub fn localize_palette_error(error: &theme::PaletteError) -> String;
```

- **步骤**
  1. 实现 `LocalePreference` 与 `ui.language` 设置字符串（`"system"` / `"en"` / `"zh-CN"`，兼容旧 `"zhCn"`/`"zh-cn"`）双向映射，调用 `rust_i18n::set_locale`。
  2. 实现 `localize_error`：拼接 `format!("error.{}", error.code().as_str())` 查询词条，将 `error.params()` 中的 `ParamValue::{Text, Integer, Bool}` 替换 `%{name}` 占位符；缺失键时退回 `error.unknown`（附带码）并按每个缺失码只记一次 `logging::warn!`；把 `error.external_message()` 填入 `external_quote` 供视图作为次要引文渲染，绝不替代主文案。
  3. 实现 `localize_stage`：映射 `task.stage.<code>`，缺失时退回空串并记一次 `warn`。
  4. 实现 `localize_palette_error`：把 `theme::PaletteError` 映射到 `theme.palette_error.*` 键（`parse`、`too_large`、`reserved_id`、`missing_token`、`invalid_color`、`contrast`、`contrast_item`）。
  5. 在 `crates/ui/locales/errors.yml` 补全全部稳定码词条，包括：`workspace.*`（24 个）、`canvas.*`（19 个）、`app.*`（含 `app.last_session`、`app.stale_cursor`、`app.invalid_search_query`、`app.replace_mismatch`、`app.document_too_large` 及 `app.md` 错误表全部项）、`providers.*`（13 个错误码与 4 个阶段码）、`agent.*`（33 个）、`connectors.*`（39 个）、`theme.palette.*` / `theme.style.*` / `theme.appearance.*`、`workspace`/`canvas` 交接键，以及全部 `task.stage.*`。
- **注意事项与陷阱**
  - `rust-i18n` `_version: 2` 的占位符语法为 `%{name}`（不是旧版 `{0}`）；核对 `AppError::params()` 的真实键名，不可拼错。
  - `external_message` 属于不可信远端文本，绝不写入日志，且在界面中以次要引文样式呈现。
  - 严格禁用三个句点 `...`，统一使用单个省略号 `…`。
- **日志**　未映射错误码或阶段码时，每个唯一码首次遇到记录 `logging::warn!(code = %code, "missing i18n key")`（用 `Mutex<HashSet<String>>` 去重，防止刷屏）。
- **i18n**　在 `crates/ui/locales/errors.yml` 写入全部错误码、阶段码与交接键，其中新增的 `app.*` 关键错误码与全部阶段码如下（其余 `workspace.*`/`canvas.*` 复用 [ui 规格 › 多语言](../modules/ui.md#多语言) 表格，`providers.*`/`agent.*`/`connectors.*` 逐项对照对应模块文档「事件与错误」）：

| 键 | en | zh-CN | 复用的旧键 |
|---|---|---|---|
| `error.unknown` | An unexpected error occurred (%{code}). | 发生了未知错误（%{code}）。 | 操作失败，请重试 |
| `error.app.last_session` | Cannot delete the only session in this project. | 无法删除项目中唯一的会话。 | 移除历史对话失败 |
| `error.app.stale_cursor` | Results changed. Please search again. | 列表已变化，请重新搜索。 | — |
| `error.app.invalid_search_query` | Search query cannot be empty. | 搜索文本不能为空。 | — |
| `error.app.replace_mismatch` | This file changed or cannot be replaced. Search again. | 文件内容已变化或不支持替换，请重新搜索。 | 磁盘内容已变化，请重新搜索 |
| `error.app.document_too_large` | Personalization document cannot exceed 20,000 characters. | 个性化文档不能超过 20,000 个字符。 | 个性化文档不能超过 {0} 个字符 |
| `task.stage.providers.submitting` | Submitting request… | 正在提交请求… | — |
| `task.stage.providers.polling` | Generating… | 正在生成… | — |
| `task.stage.providers.downloading` | Downloading result… | 正在下载结果… | — |
| `task.stage.providers.checkpoint_unsaved` | Saving recovery checkpoint… | 正在保存恢复检查点… | — |
| `task.stage.local_models.downloading` | Downloading local model… | 正在下载本地模型… | 正在下载 |
| `task.stage.app.text_search` | Searching workspace… | 正在搜索磁盘文件… | 正在搜索磁盘文件… |
| `task.stage.app.text_replace` | Replacing text… | 正在替换文件… | — |
| `task.stage.app.canvas_run` | Running canvas… | 正在运行画布… | — |
| `task.stage.app.asset_import` | Importing assets… | 正在导入素材… | — |
| `task.stage.app.project_export` | Exporting project… | 正在导出项目包… | — |
| `task.stage.app.model_discovery` | Fetching model list… | 正在获取模型列表… | — |
| `task.stage.app.media_balance` | Refreshing balance… | 正在查询余额… | — |
| `task.stage.app.media_quote` | Estimating cost… | 正在估价… | 正在估价… |

- **测试**　`crates/ui/tests/i18n.rs`：断言 `en` 与 `zh-CN` 键集合完全一致、每个键的 `%{...}` 占位符集合一致、无 `...` 残留、`en` 译文不含 CJK 字符；解析 `docs/migration/modules/{workspace,canvas,app,providers,agent,connectors}.md` 中的稳定错误码并断言全部存在于 `errors.yml`；测试 `localize_error` 参数替换、`external_quote` 透传、未知码回退与去重。
- **完成条件**　`cargo test -p ui --test i18n --locked` 全绿。

---

### UI-3 平台端口实现

- **目的**　实现 `app::PlatformPorts` 的 5 个端口（`Dialogs`、`FileManager`、`UrlOpener`、`Notifications`、`ClipboardAccess`），使 `app` 无须依赖 GPUI 或系统 UI 库即可调用对话框、访达、浏览器、通知和剪贴板。
- **前置**　`UI-1`、`UI-2`（本地化 `ConfirmationRequest` 与 `Notification` 的 code）；阅读 `crates/app/src/contracts.rs` 中的五个端口 trait 与 `master:apps/desktop/src/{saveFile.ts,windowsNotification.ts}`。
- **文件**

| 路径 | 动作 | 说明 |
|---|---|---|
| `crates/ui/src/platform.rs` | 修改 | 实现 `DesktopDialogs`、`DesktopFileManager`、`DesktopUrlOpener`、`DesktopNotifications`、`DesktopClipboard` 与 `build_platform_ports` |
| `crates/ui/tests/platform.rs` | 创建 | 测试确认桥接取消/批准、同一时刻单保存对话框串行互斥、通知按焦点与设置路由、剪贴板读写 |

- **接口**

```rust
pub struct UiPortBridge { }

impl UiPortBridge {
    pub fn new() -> (Self, PlatformPortReceiver);
    pub fn set_window_focused(&self, focused: bool);
    pub fn set_notifications_enabled(&self, enabled: bool);
}

pub fn build_platform_ports(bridge: Arc<UiPortBridge>) -> app::PlatformPorts;
```

- **步骤**
  1. `DesktopDialogs`：`select_directory`、`select_file`、`select_save_file` 调用 `rfd::AsyncFileDialog`（不阻塞 GPUI 或 Tokio worker）；`select_save_file` 用异步互斥锁保证同一时刻只有一个保存对话框打开，取消返回 `Ok(None)`，选定返回 `SaveTarget::new(path)`；`confirm(req)` 通过 `UiPortBridge` 通道向前台窗口派发 `AlertDialog` 请求（点名对象与动作动词，无「全部同意」），等待 `oneshot` 布尔结果，窗口关闭或通道断开返回 `false`。
  2. `DesktopFileManager::reveal`：macOS 执行 `open -R <path>`，Windows 执行 `explorer /select,<path>`，Linux 打开父目录 `xdg-open <parent>`，非零退出映射为 `app.io` 错误。
  3. `DesktopUrlOpener::open`：通过 `UiPortBridge` 派发给 GPUI 前台 `cx.open_url(&url)`；窗口不可用返回 `app.port_unavailable`。
  4. `DesktopNotifications::notify`：读取焦点标志与 `general.agentNotificationsEnabled` 开关；窗口聚焦时派发到 GPUI Kit `push_notification`，失焦且开关开启时触发系统通知，开关关闭时静默忽略。
  5. `DesktopClipboard::{read_text, write_text}`：经 `UiPortBridge` 派发至 GPUI 前台 `cx.read_from_clipboard()` / `cx.write_to_clipboard(ClipboardItem::new_string(text))`。
- **注意事项与陷阱**
  - `rfd` 在 macOS 上部分对话框需要主线程调用；若采用异步接口，必须在 macOS 真机实测确认不会在非主线程触发 AppKit 断言，必要时经 `UiPortBridge` 投递到 GPUI 主线程窗口上下文打开。
  - `confirm` 绝不可默认返回 `true`；任何通道取消或丢弃必须返回 `false`。
- **日志**　在端口调用边界记录 `logging::debug!(port = "dialogs.save", outcome = "cancelled" | "selected")`；失败时在返回 `AppError` 前不重复打 `error`，不记录文件路径、URL 或剪贴板正文。
- **i18n**　复用 `UI-2` 的 `errors.yml` 键渲染 `ConfirmationRequest::code()` 与 `Notification::code()`；本任务不新增独立 `.yml` 词条。
- **测试**　`crates/ui/tests/platform.rs`：用无头 `TestAppContext` 验证 `confirm` 批准/取消/窗口关闭返回 `false`、`DesktopUrlOpener` 转发到 `cx.opened_url()`、`DesktopClipboard` 与 `cx.read_from_clipboard()` 往返、`Notifications` 聚焦/失焦/禁用三种分支、并发 `select_save_file` 串行互斥。
- **完成条件**　`cargo test -p ui --test platform --locked` 全绿。

---

### UI-4 应用状态桥、偏好与错误中心

- **目的**　建立 `AppState`（唯一订阅 `AppHandle` 并按帧合并分发事件）、`UiPreferences`（500 ms 合并提交设置、冲突重放、同步主题/缩放/语言）与 `ErrorCenter`（5 秒同码同对象去重与通知/对话框分级），为所有视图提供窄粒度的状态源。
- **前置**　`UI-1`、`UI-2`、`UI-3`；合并前需 [app U2](app.md#u2-同步待处理读取与进度事件合并)（未合入前可用 `U1` 桩与 `U9` 假实现开发）。阅读 `master:apps/web/src/stores/settings.ts` 核对全部旧设置键名与默认值。
- **文件**

| 路径 | 动作 | 说明 |
|---|---|---|
| `crates/ui/src/state/app_state.rs` | 修改 | `AppState`、`EventPump`、每帧事件合并、`ResyncRequired` 重取、项目与任务快照及本地模型/ASR 就绪状态访问器 |
| `crates/ui/src/state/preferences.rs` | 修改 | `UiPreferences`、`WorkspaceLayoutState`、`WindowGeometryState`、嵌套 `settings.*` 读写、主题与 `ui.fontScale`（14 px 基准）同步、`rem_size` 失效广播 |
| `crates/ui/src/state/errors.rs` | 修改 | `ErrorCenter`、`ErrorBannerItem`、5 秒合并计数、可恢复动作枚举 |
| `crates/ui/tests/app_state.rs` | 创建 | 订阅、同帧事件合并、`ResyncRequired` 恢复、`legacy-settings.json` 嵌套 `settings.*` 读写与偏好冲突重放、5 秒错误去重、`ui.fontScale`（14 px 基准）在主题切换后保持并递增 `rem_revision` |

- **接口**

```rust
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LocalModelSummary {
    Disabled,
    Idle,
    Running,
    Downloading { percent: u8 },
}

#[derive(Clone, Debug)]
pub enum AppStateEvent {
    SnapshotReplaced,
    ProjectChanged,
    ProjectsListChanged,
    CanvasChanged { canvas: app::CanvasId, change: app::CanvasChange },
    CanvasSaveStateChanged { canvas: app::CanvasId },
    DocumentChanged { document: app::DocumentId },
    NodeRunBatchUpdated { canvas: app::CanvasId, nodes: Vec<app::NodeId> },
    TasksUpdated,
    PendingInteractionsUpdated,
    ExternalChange { path: app::WorkspacePath, change: Option<app::ExternalFileChange> },
    CapabilitiesChanged,
    LocalModelsChanged,
}

pub struct AppState { }
impl AppState {
    pub fn new(handle: app::AppHandle, cx: &mut gpui_kit::Context<Self>) -> Self;
    pub fn handle(&self) -> &app::AppHandle;
    pub fn snapshot(&self) -> &app::AppSnapshot;
    pub fn local_model_status(&self) -> &LocalModelSummary;
    pub fn is_asr_ready(&self) -> bool;
    pub fn resync(&mut self, cx: &mut gpui_kit::Context<Self>);
}

pub struct UiPreferences { }
impl UiPreferences {
    pub fn new(handle: app::AppHandle, cx: &mut gpui_kit::Context<Self>) -> Self;
    pub fn font_scale(&self) -> u16;
    pub fn set_font_scale(&mut self, scale: u16, cx: &mut gpui_kit::Context<Self>);
    pub fn theme_preference(&self) -> &theme::ThemePreference;
    pub fn set_theme_preference(&mut self, pref: theme::ThemePreference, system: Option<theme::ResolvedMode>, cx: &mut gpui_kit::Context<Self>);
    pub fn locale(&self) -> crate::i18n::LocalePreference;
    pub fn set_locale(&mut self, locale: crate::i18n::LocalePreference, cx: &mut gpui_kit::Context<Self>);
    pub fn rem_revision(&self) -> u64;
}

pub struct ErrorCenter { }
impl ErrorCenter {
    pub fn push(&mut self, scope: String, error: app::AppError, action: Option<ErrorRecoveryAction>, cx: &mut gpui_kit::Context<Self>);
}
```

- **步骤**
  1. `AppState::new` 调用 `handle.subscribe()` 保存初始 `AppSnapshot`，在后台任务运行 `EventPump` 消费 `AppEvents::next()`：收到事件压入有界无锁/互斥队列并仅在队列从空变非空时唤醒一次前台 flush，确保一帧内同一画布的多次 `NodeRunChanged` 或 `TaskChanged` 合并为单次通知，只 `cx.emit` 窄事件而不全局重绘。暴露 `local_model_status()`（默认 `LocalModelSummary::Disabled`，波次 5 `local-models` 接入后随任务与运行时状态更新并广播 `LocalModelsChanged`）与 `is_asr_ready()`，供主页侧栏底部与 AI 输入框麦克风按钮响应式订阅而无需跨任务修改彼此文件。
  2. 收到 `AppEventDelivery::ResyncRequired` 时记录 `debug` 计数并重新调用 `handle.subscribe()`，替换完整 `AppSnapshot` 后发出 `AppStateEvent::SnapshotReplaced`；同时对 `QuestionChanged` / `ApprovalChanged` 调用 `handle.pending_question` / `handle.pending_approval` 做 O(1) 同步读取更新待处理表。
  3. `UiPreferences` 从 `handle.settings()` 的嵌套 `"settings"` 对象下读取全部 `master` 旧键（`["settings", "ui", "language"]`、`["settings", "ui", "theme"]`、`["settings", "ui", "primaryColor"]`、`["settings", "ui", "fontScale"]`、`["settings", "ui", "startupAnimation"]`、`["settings", "general", ...]`、`["settings", "documentExtensions"]`、`["settings", "personalization", "memoryEnabled"]`、`["settings", "agentNodeTools"]`、`["settings", "agentSystemPrompt"]`，与 `crates/workspace/tests/fixtures/legacy-settings.json` 及 `master:apps/web/src/stores/settings.ts` 保持原位兼容）与 `["settings", "ui", ...]` 新键（`theme_style`、`theme_palette`、`window`、`workspace_layouts`、`projects`, `home`, `document`, `developer_unlocked`）；保留任意层级未知键；写操作经 500 ms 尾沿防抖合并为多条 `SettingsPatch::with_path(vec!["settings".into(), ...], value)` 调用 `handle.update_settings`，若返回 `app.conflict` 则重新读取最新设置与修订号并重放本地尚未落盘的路径补丁（最多重试 3 次，失败推入 `ErrorCenter`）。
  4. `UiPreferences` 变更主题时先调用 `theme::install(resolved, cx)`，再**立即**按当前 `ui.fontScale`（钳制 85–125、步进 5，100% 基准取 `resolved.style.font.size_md`，即 `14.0 px`）调用 `gpui_kit::component::Theme::update(cx, |t| t.font_size = gpui_kit::px(resolved.style.font.size_md.as_f32() * f32::from(scale) / 100.0))` 防止 `theme::install` 把字号重置回 `14 px`；单独变更 `ui.fontScale` 时调用同一 `Theme::update` 并递增 `rem_revision`，通知受 `window.rem_size()` 影响的缓存视图重算。
  5. `ErrorCenter` 按 `(error.code(), scope)` 在 5 秒窗口内去重累加 `count`；将 `workspace.settings_corrupt`、`workspace.project_in_use` 归为阻断对话框，其余可恢复错误推向通知队列。
- **注意事项与陷阱**
  - 绝不可修改 `Theme::global_mut(cx)`；必须走 `theme::install` 或 `Theme::update`。
  - `SettingsStore::set_if` 对单段键里的 `.` 按字面量处理，所有嵌套客户设置必须使用 `SettingsPatch::with_path`（而非含点单段键），否则无法与 `master` 的 `legacy-settings.json` 互通。
  - 订阅返回 `None` 表示 `app` 已关闭，退出 `EventPump` 而不重连死循环。
  - `ui.workspace_layouts` 按项目目录保存且最多保留 20 项（按最近使用 LRU 淘汰），防止设置文件无限膨胀。
- **日志**　`logging::debug!(resync_count, "app state resynced")`、`logging::warn!(error.code = %err.code(), error.id = %err.id(), "ui error surfaced")`；不记录设置值中的路径或密钥。
- **i18n**　复用 `errors.yml`；`ErrorCenter` 的通用动作按钮文案（重试 / 重新载入 / 另存 / 打开设置 / 关闭）由 `UI-5` 的 `shell.yml` 提供。
- **测试**　`crates/ui/tests/app_state.rs`：使用 `TestAppHarness` 验证同帧 100 次 `TaskChanged` 仅触发 1 次 `TasksUpdated`、模拟 `ResyncRequired` 后快照完整恢复、加载 `legacy-settings.json` 结构往返读写嵌套 `settings.*` 键、`app.conflict` 冲突下路径补丁自动重放且保留未知键、5 秒内同码错误合并计数、`set_font_scale(125)` 使 `cx.theme().font_size == px(17.5)`（`14.0 * 1.25`）且随后调用 `set_theme_preference` 切换主题风格/明暗后仍保持 `px(17.5)` 且 `rem_revision` 递增。
- **完成条件**　`cargo test -p ui --test app_state --locked` 全绿。

---

### UI-P 性能夹具、工作量计数器与双基准骨架

- **目的**　在波次 1 就位确定性性能夹具生成器、CI 可断言的工作量计数器以及 `canvas_bench` / `chat_bench` 真实窗口基准框架，使后续画布和对话任务在开发当天就能持续度量是否满足预算。
- **前置**　`UI-1`、[app U9](app.md#u9-界面测试支撑)；阅读 `library/node-graph/examples/large_graph.rs` 复用其 `--bench` 计时与统计输出格式。
- **文件**

| 路径 | 动作 | 说明 |
|---|---|---|
| `crates/ui/src/perf.rs` | 修改 | `WorkloadCounters`（原子计数 + 快照差值）、`FrameTimer`（环形缓冲 + p50/p95/p99 毫秒统计）、`BudgetResult` |
| `crates/ui/src/bench_fixtures.rs` | 修改 | `build_dense_canvas_fixture(1000, 3000, 0.10)`（含跨全图长连线、节点 `data.referenceOrder` 互相引用、10% 图像节点、分组）、`build_million_char_session_fixture()`（含 30 万字单条回复、10 万字思考、50 张大参数/长输出工具卡与 6000 字/秒流式脚本）、`open_test_window` 辅助（零 `mod.rs`，供 `tests/` 与 `examples/` 共同导入） |
| `crates/ui/examples/canvas_bench.rs` | 创建 | 真实窗口基准骨架：解析 `--nodes`、`--edges`、`--frames`、`--bench`，先承载占位视口验证窗口与计时循环（`UI-11b` 切换为真实 `CanvasPanel`） |
| `crates/ui/examples/chat_bench.rs` | 创建 | 真实窗口基准骨架：解析 `--chars`、`--rate`、`--frames`、`--bench`，验证流式计时与按键到绘制统计（`UI-15a` 切换为真实 `TranscriptModel` + 独立输入实体） |
| `crates/ui/tests/perf_fixtures.rs` | 创建 | 校验夹具规模、引用图连通性、百万字字符数与 `FrameTimer` 分位数算法 |

- **接口**

```rust
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WorkloadSnapshot {
    pub node_view_models_rebuilt: u64,
    pub graph_data_replaces: u64,
    pub reference_index_rebuilds: u64,
    pub projection_runs: u64,
    pub transcript_rows_remeasured: u64,
    pub transcript_flushes: u64,
    pub composer_notifies: u64,
}

pub struct WorkloadCounters { }
impl WorkloadCounters {
    pub fn new() -> Self;
    pub fn snapshot(&self) -> WorkloadSnapshot;
    pub fn diff(&self, since: WorkloadSnapshot) -> WorkloadSnapshot;
}

pub struct FramePercentiles {
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub p99_ms: f64,
    pub max_ms: f64,
}
```

- **步骤**
  1. 在 `crates/ui/src/perf.rs` 用 `AtomicU64`（`Ordering::Relaxed`）实现无锁工作量计数器与 `FrameTimer`，支持从连续帧耗时计算 p50 / p95 / p99 / max 毫秒值。
  2. 在 `crates/ui/src/bench_fixtures.rs` 实现确定性伪随机（固定种子）的 `build_dense_canvas_fixture`：生成 1000 个节点（100 个图像节点指向临时生成的合法 PNG、其余为文本/生成/分组节点）和 3000 条连线（含 20% 跨全图长连线与扇入引用 `data.referenceOrder`），保证无环且可直接写入临时项目打开。
  3. 实现 `build_million_char_session_fixture`：生成累计 ≥ 1_000_000 Unicode 字符的 `SessionSnapshot`（含 1 条 30 万字多代码块 Markdown 回复、1 条 10 万字思考、50 张含 > 16 KB JSON 参数与长命令输出的工具卡），并提供按 6000 字/秒节拍推送增量的 `ScriptedTextProvider` 脚本构造器。
  4. 按 `library/node-graph/examples/large_graph.rs` 的 `--bench` 模式搭建 `canvas_bench.rs` 与 `chat_bench.rs` 命令行参数和 JSON/表格报告输出（退出码在 `--check-budget` 超预算时非零）。
- **注意事项与陷阱**
  - 夹具生成器必须使用确定性种子，不依赖系统随机或当前时间，保证 CI 复现。
  - `WorkloadCounters` 仅做整数自增，不在热路径分配内存或加互斥锁。
- **日志**　在 `FrameTimer` 连续 30 帧超过 16.7 ms 时输出一次 `logging::warn!(p95_ms, "frame budget exceeded")`，每帧诊断仅 `trace`。
- **i18n**　无 i18n（性能计数器与基准 CLI 面向开发者与 CI，不进入应用界面）。
- **测试**　`crates/ui/tests/perf_fixtures.rs`：验证 1000 节点夹具节点数/连线数/图像占比/无环性、百万字夹具总字符数 ≥ 1_000_000、`WorkloadCounters::diff` 精度和 `FrameTimer` 分位数计算。
- **完成条件**　`cargo test -p ui --test perf_fixtures --locked` 全绿；`cargo build -p ui --examples --locked` 编译通过。

---

### UI-5 主页外壳、路由、动效策略与全局快捷键框架

- **目的**　搭建顶层 `AppShell`（唯一路由 `Route`、全局快捷键绑定、焦点管理、Escape 浮层栈、`ErrorCenter` 通知与阻断对话框挂载、`UiPortBridge` 消费）、统一动效策略 `motion.rs` 和主页侧栏 `HomeShell`，为全部功能页提供稳定的外壳、质感层与动效基座。
- **前置**　`UI-2`、`UI-3`、`UI-4`；阅读 `master:apps/web/src/pages/home/index.vue`、`library/theme/examples/gallery.rs`（窗口外观与材质令牌）及 `gpui_kit::base::motion` 导出。对照原型帧：A1 暗 `34:14089` / 亮 `39:20028`（侧栏结构）。
- **文件**

| 路径 | 动作 | 说明 |
|---|---|---|
| `crates/ui/src/motion.rs` | 修改 | `MotionPolicy`（读取 `cx.reduce_motion()`）、`MotionDuration`（`Fast = 100 ms` / `Normal = 180 ms` / `Emphasis = 260 ms`）、标准 `Easing` 与 `Presence`/`MotionReveal`/`Keyframes`/`Stagger`/`Transition` 统一构造辅助 |
| `crates/ui/src/shell/root.rs` | 修改 | `Route`、`SettingsSection`、`AppShell`、`HomeShell`、全局 `actions!` 定义、窗口外观观察、侧栏 240↔72 px `Transition`、能力降级状态图标与 `ErrorCenter` 浮层消费 |
| `crates/ui/locales/shell.yml` | 修改 | 主页侧栏、通用动作、错误恢复按钮与能力降级词条 |
| `crates/ui/tests/shell_routing.rs` | 创建 | 路由切换与状态保留、侧栏 240/72 px 收起与 ≤ 900 px 自动收起、⌘, 进入/返回设置、Escape 归还焦点、通知与阻断弹窗、`MotionPolicy::reduced_motion` 降级与单帧切换主题 |

- **接口**

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MotionDuration {
    Fast,
    Normal,
    Emphasis,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MotionPolicy {
    pub reduced_motion: bool,
}

impl MotionPolicy {
    pub fn from_app(cx: &gpui_kit::App) -> Self;
    pub fn duration(&self, tier: MotionDuration) -> std::time::Duration;
    pub fn allows_ambient(&self) -> bool;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SettingsSection {
    General,
    TextModels,
    MediaModels,
    Appearance,
    Personalization,
    Connectors,
    Plugins,
    Developer,
    Logs,
    About,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Route {
    Home,
    Projects,
    Assets,
    Plugins,
    TrumanMap,
    Workspace,
    Settings(SettingsSection),
}

pub struct AppShell { }
impl AppShell {
    pub fn new(
        app_state: gpui_kit::Entity<crate::state::AppState>,
        prefs: gpui_kit::Entity<crate::state::UiPreferences>,
        errors: gpui_kit::Entity<crate::state::ErrorCenter>,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> Self;
    pub fn navigate(&mut self, route: Route, cx: &mut gpui_kit::Context<Self>);
    pub fn current_route(&self) -> Route;
}
```

- **步骤**
  1. 在 `crates/ui/src/motion.rs` 实现 `MotionPolicy` 与全部动效原语封装：按 [ui 规格 › 视觉与交互体验](../modules/ui.md#视觉与交互体验) 定义三档时长（`Fast = 100 ms` / `Normal = 180 ms` / `Emphasis = 260 ms`）、标准缓动（`Easing::EaseOut` 入场 / `Easing::EaseIn` 退场 / `Easing::EaseInOut` 布局过渡，或 `Easing::CubicBezier`），封装 `Presence`、`MotionReveal::new(id, progress, child)`（由 `Transition`/`Presence` 驱动归一化 `progress: f32`）、`Keyframes`、`Stagger`、`Transition`；`MotionPolicy::from_app(cx)` 直接读取 `cx.reduce_motion()`（由 `gpui_kit::init(cx)` 自动同步系统减少动态效果且在测试调度器下保持确定性），在 `reduced_motion == true` 时时长归零且 `allows_ambient() == false`；测试经 `gpui_kit::base::set_reduce_motion_preference` 或 `cx.set_reduce_motion(true)` 同步切换 `MotionPolicy` 与全部 Kit 动效原语。
  2. 定义全局 GPUI `actions!`（`OpenCommandPalette`、`OpenSettings`、`NewProject`、`OpenProject`、`CloseTab`、`ReopenClosedTab`、`NextTab`、`PrevTab`、`ToggleLeftSidebar`、`ToggleAgentPanel`、`ToggleSplitMode`）及 `bind_global_keys(cx)`，在 `AppShell::new` 中注册 `key_context("AppShell")` 与 `on_action` 处理器。
  3. 实现启动路由决策：若 `AppSnapshot::project()` 有已打开项目进入 `Route::Workspace`；否则若 `list_projects` 为空进入 `Route::Projects`（呈现 A5 欢迎）；有最近项目进入 `Route::Home`。进入 `Settings` 时记住前驱路由，点击「返回」还原；再次进入设置回到上次访问的 `SettingsSection`。
  4. 搭建 `HomeShell`：采用 `h_flex().items_stretch().size_full()` 组合 `Sidebar` 与主内容区 `div().flex_1().min_w_0().min_h_0()`。侧栏宽 240 px，点击折叠按钮经 `Transition`（180 ms `Easing::EaseOut`，`reduced_motion` 下瞬时切换）收起到 72 px；窗口宽度 ≤ 900 px 时自动收起；切换导航项时主内容滚动容器回到顶部。
  5. 按原型实现侧栏 4 段：顶部 Openflow 标志 + 搜索 `Button`（点击/聚焦触发 `OpenCommandPalette`）；导航 5 项（首页、项目含数量、素材库含数量、插件、白模预演 — 不出现「探索」，不用左侧竖条标选中态）；「最近打开」最多 5 个项目（当前项目附运行/待核对状态点）；底部「本地工作区 · 本地模型状态」（响应式读取 `AppState::local_model_status()`，无需波次 5 修改本文件）与设置齿轮 `Button`。
  6. 通过 `window.observe_window_appearance` 监听系统外观变化，在 `AppearanceMode::System` 下立即向 `UiPreferences` 传入真实 `ResolvedMode` 并经 `theme::install` 单帧重涂（不加整窗色彩淡入淡出过渡）。
  7. 订阅 `ErrorCenter` 与 `UiPortBridge`：可恢复错误经 `window.push_notification` 显示带操作按钮的通知，阻断错误与 `Dialogs::confirm` 经 `window.open_alert_dialog`（叠加 `Presence`、`colors.surface.scrim` 与 `AppTheme::shadow(Elevation::Popover)`，其中 Tactile 已内置 `top_highlight()`）显示（点名对象与动词）；能力降级（`unavailable_capabilities`）在底部/状态栏显示警示按钮并列出全部降级原因。
- **注意事项与陷阱**
  - `HomeShell` 顶层横排必须显式加 `.items_stretch()`，否则高内容列会被 `h_flex()` 默认垂直居中导致顶栏被裁切。
  - 搜索入口是应用内命令，用 `Button` 实现并设置 `.id("sidebar-search").test_support()`；所有导航项使用 `SidebarMenuItem` 的表面选中态。
  - 所有动效必须经 `motion.rs` 驱动，空闲态零重绘；路由切换不销毁其他页面的轻量滚动/筛选状态，保存在进程内状态映射中。
- **日志**　路由切换记录 `logging::debug!(from = ?prev, to = ?next, "route changed")`，不记录项目路径。
- **i18n**　填充 `crates/ui/locales/shell.yml`：

| 键 | en | zh-CN | 复用的旧键 |
|---|---|---|---|
| `shell.sidebar.search` | Search projects, assets, commands | 搜索项目、素材、命令 | — |
| `shell.sidebar.home` | Home | 首页 | 首页 |
| `shell.sidebar.projects` | Projects | 项目 | 项目 |
| `shell.sidebar.assets` | Assets | 素材库 | 素材库 |
| `shell.sidebar.plugins` | Plugins | 插件 | 插件 |
| `shell.sidebar.truman_map` | Previs | 白模预演 | 白模预演 |
| `shell.sidebar.recent` | Recent | 最近打开 | — |
| `shell.sidebar.local_workspace` | Local workspace | 本地工作区 | — |
| `shell.sidebar.local_model_disabled` | Local model · Off | 本地模型 · 未启用 | — |
| `shell.sidebar.collapse` | Collapse sidebar | 收起侧栏 | 收起侧栏 |
| `shell.sidebar.expand` | Expand sidebar | 展开侧栏 | 展开侧栏 |
| `shell.sidebar.settings` | Settings | 设置 | 设置 |
| `shell.action.retry` | Retry | 重试 | 重试 |
| `shell.action.reload` | Reload | 重新载入 | 重新载入 |
| `shell.action.save_copy` | Save copy… | 保存副本… | 另存副本 |
| `shell.action.open_settings` | Open settings | 打开设置 | — |
| `shell.action.cancel` | Cancel | 取消 | 取消 |
| `shell.action.close` | Close | 关闭 | 关闭 |
| `shell.action.undo` | Undo | 撤销 | 撤销 |
| `shell.degraded.title` | Limited capabilities | 部分能力不可用 | — |

- **测试**　`crates/ui/tests/shell_routing.rs`：使用 `#[gpui_kit::test]` + `TestWindowExt`，点击侧栏各导航项验证路由与选中态、验证无「探索」项、调用 `simulate_window_resize` 缩至 `840x600` 断言侧栏自动收起、按 `secondary-,` 进入设置再点「返回」恢复原路由、验证 `ErrorCenter` 阻断弹窗按 Escape 关闭并将焦点还给触发控件。
- **完成条件**　`cargo test -p ui --test shell_routing --locked` 全绿；对照 A1 暗 `34:14089` / 亮 `39:20028` 核对侧栏明暗两版视觉。

---

### UI-6 首页（A1）与白模预演主页入口

- **目的**　实现首页 A1（问候、创作输入框、10 条轮换占位语、附件规则、快速开始 4 卡、继续创作 3 卡、任务队列、Agent 动态、提示卡）与白模预演主页表单入口，让用户打开应用即可从一句描述启动创作并全局掌控在途任务。
- **前置**　`UI-5`；真实封面与快照依赖 [app U2](app.md#u2-同步待处理读取与进度事件合并) 与 [app U6](app.md#u6-项目概览改名导出与画布排版)（未合入前用 `U1`/`U9` 假实现）。阅读 `master:apps/web/src/pages/home/pages/home/index.vue` 与 `master:apps/web/src/pages/home/pages/trumanMap/*`。对照原型帧：A1 暗 `34:14089` / 亮 `39:20028`。
- **文件**

| 路径 | 动作 | 说明 |
|---|---|---|
| `crates/ui/src/home/home.rs` | 修改 | `HomeView`（A1 全部区域）与 `TrumanMapHomeView`（白模预演主页表单与场景列表） |
| `crates/ui/locales/home.yml` | 修改 | A1 问候、10 占位语、试用提示词、快速开始 4 卡、任务队列、Agent 动态、提示卡与白模预演词条 |
| `crates/ui/tests/home_view.rs` | 创建 | 创作输入 3 种项目选择、附件限制与还原文本、快速开始预填、任务队列取消、Agent 动态筛选与跳转、提示卡关闭持久化 |

- **接口**

```rust
pub struct HomeView { }
impl HomeView {
    pub fn new(
        app_state: gpui_kit::Entity<crate::state::AppState>,
        prefs: gpui_kit::Entity<crate::state::UiPreferences>,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> Self;
}

pub struct TrumanMapHomeView { }
impl TrumanMapHomeView {
    pub fn new(
        app_state: gpui_kit::Entity<crate::state::AppState>,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> Self;
}
```

- **步骤**
  1. 实现本地时间分档问候（早上 / 下午 / 晚上）、副标题与「⌘K 命令面板」`Button`。首次呈现首页且 `ui.startupAnimation == true`、`MotionPolicy::reduced_motion == false` 时，通过 `motion.rs` 的 `Stagger`（30 ms 间隔）+ `Presence` 对问候、创作输入、快速开始与继续创作做总时长 ≤ 260 ms 的非阻塞错峰入场，**不延迟首次可交互或输入框聚焦**；关闭设置或开启减少动态效果时跳过。
  2. 实现创作输入框（采用 `AppTheme::shadow(Elevation::Control)`，Tactile 已自动包含 `top_highlight()`，3–8 行多行 `Input`，10 条轮换占位语；遵守减少动态效果时固定第 1 条）：支持按钮选择、粘贴与拖入附件（拖入以 `Presence` 淡入「松开添加附件」覆盖层），经 `AppHandle::import_attachment` 异步导入并做类型、非空、单文件 ≤ 100 MB、文本 ≤ 400 KB、最多 20 个校验，文本附件支持「还原到输入框」；项目下拉（默认当前项目 + 最近项目 +「新建项目」）；文字模型与推理档位弹层（来自 `text_provider_settings`，无可用文字模型时显示提示与「前往文字模型设置」`Button`）；「开始创作」（`primary`，决策区默认 Enter 提交）：已有项目打开后发送首条消息，新建项目进入 A4 并预填指令。
  3. 实现「试试」提示词块与快速开始 4 卡（「空白画布」直接打开 A4；「小说 → 分镜」「角色设定集」「图生视频」填入对应模板并聚焦输入框）。
  4. 实现「继续创作」最近 3 个项目卡（`Project/Card`：封面经 `project_overview` 按目录缓存并懒加载，缺失显示项目名首字占位块；副标题「n 个画布 · 最近打开时间」；仅当前项目附运行中/待核对状态标签；「全部项目」切到 `Route::Projects`）。
  5. 实现右栏「任务队列」（`AppSnapshot::tasks()` 未终结任务，显示 `localize_stage` 阶段文案、等宽数字进度条、取消按钮，标题旁计数「n 运行中」）、「Agent 动态」（最近 20 条终态/待批准/失败/结果待核对，筛选「全部 / 需处理」，点击待批准跳到对应会话审批卡、失败带「重试」）与可关闭的「提示」卡（存 `ui.home.tips_dismissed`）。
  6. 实现 `TrumanMapHomeView`：预演描述、画面比例（16:9 / 9:16 / 2.39:1 / 1.85:1 / 4:3）、时长（自动 / 5 / 10 / 15 秒）、粘贴参考图校验（≤ 4 张 PNG/JPEG/WebP/GIF，单张 ≤ 10 MB、合计 ≤ 20 MB）、3 条示例描述与「我的白模场景」列表；在 `trumanmap` 接入前明确展示未启用提示。
- **注意事项与陷阱**
  - 占位语轮换定时器仅在 `Route::Home` 可见且窗口聚焦且未开启减少动态效果时运行，切走路由或失焦立即停止（零空闲重绘）。
  - 禁止出现「已完成」「草稿」等假项目状态标签。
- **日志**　点击快速开始、发起创作、取消任务记录 `logging::debug!(action = "home.start_creation", mode = "existing" | "new")`；不记录提示词正文与附件路径。
- **i18n**　填充 `crates/ui/locales/home.yml`（含 10 条轮换占位语与白模预演文案，关键键如下）：

| 键 | en | zh-CN | 复用的旧键 |
|---|---|---|---|
| `home.greeting.morning` | Good morning | 早上好 | — |
| `home.greeting.afternoon` | Good afternoon | 下午好 | — |
| `home.greeting.evening` | Good evening | 晚上好 | — |
| `home.subtitle` | What would you like to create today? | 今天要做点什么？ | 今天要做点什么？ |
| `home.composer.start` | Start creating | 开始创作 | 发送 |
| `home.composer.drop_hint` | Release to add attachments | 松开添加附件 | 松开添加附件 |
| `home.composer.restore_text` | Restore to input | 还原到输入框 | 还原到输入框 |
| `home.composer.no_model` | Configure a text model to start creating. | 配置文字模型后即可开始创作。 | 配置第三方模型后即可开始创作。 |
| `home.composer.err_too_large` | Attachments cannot be empty or exceed 100 MB. | 附件不能为空且不能超过 100 MB。 | 附件不能为空且不能超过 100 MB |
| `home.composer.err_text_limit` | Text attachments cannot exceed 400 KB. | 文本附件不能超过 400 KB。 | 文本附件不能超过 400 KB（400000 字节），请缩减内容后重试。 |
| `home.composer.err_max_count` | Up to 20 attachments per message. | 每条消息最多添加 20 个附件。 | 每条消息最多添加 20 个附件 |
| `home.quickstart.blank` | Blank canvas | 空白画布 | — |
| `home.quickstart.storyboard` | Novel to storyboard | 小说 → 分镜 | — |
| `home.quickstart.character` | Character sheet | 角色设定集 | — |
| `home.quickstart.img2vid` | Image to video | 图生视频 | — |
| `home.recent.title` | Continue creating | 继续创作 | 项目 |
| `home.recent.all` | All projects | 全部项目 | 更多 |
| `home.tasks.title` | Task queue | 任务队列 | — |
| `home.tasks.running` | %{count} running | %{count} 运行中 | — |
| `home.activity.title` | Agent activity | Agent 动态 | — |
| `home.activity.all` | All | 全部 | 全部 |
| `home.activity.needs_attention` | Needs attention | 需处理 | — |
| `home.tips.title` | Tip | 提示 | — |
| `home.truman.title` | Previs | 白模预演 | 白模预演 |
| `home.truman.generate` | Generate previs | 生成预演 | 生成预演 |

- **测试**　`crates/ui/tests/home_view.rs`：使用 `TestWindowExt` 测试点击快速开始卡填充输入框并聚焦、提交超大/超数量附件显示错误且不发请求、文本附件「还原到输入框」、选择已有项目与新建项目两条路径、任务队列点击取消调用 `AppHandle::cancel`、关闭提示卡写入 `ui.home.tips_dismissed`、无文字模型时禁用发送并可跳转设置，以及 `ui.startupAnimation == false` 与 `reduced_motion == true` 时立即静态呈现且零定时重绘。
- **完成条件**　`cargo test -p ui --test home_view --locked` 全绿；对照 A1 暗 `34:14089` / 亮 `39:20028` 核对明暗两版视觉。

---

### UI-7 项目页、新建项目与欢迎/空态（A2–A6、A8）

- **目的**　实现项目列表/网格页（搜索、排序、分页、打开/重命名/导出项目包/重定位/移除）、新建项目与非空目录冲突对话框（A4/A8）以及首次欢迎（A5）与项目空态（A6）。
- **前置**　`UI-5`；真实概览/改名/未打开项目导出依赖 [app U6](app.md#u6-项目概览改名导出与画布排版)。阅读 `master:apps/web/src/pages/home/pages/projects/*` 与 `master:apps/web/src/pages/hello/index.vue`。对照原型帧：A2 `39:14983`/`39:20882`、A3 `39:15230`/`39:21028`、A4 `39:15515`/`39:21204`、A5 `39:15658`/`39:21372`、A6 `39:15837`/`39:21437`、A8 `40:28599`/`41:29140`。
- **文件**

| 路径 | 动作 | 说明 |
|---|---|---|
| `crates/ui/src/home/projects.rs` | 修改 | `ProjectsView`（A2 网格、A3 列表、A5 欢迎、A6 空态、分页与行菜单） |
| `crates/ui/src/home/new_project.rs` | 修改 | `open_new_project_dialog`（A4 表单 + A8 非空带指令警示与切换） |
| `crates/ui/locales/projects.yml` | 修改 | A2–A6、A8 与项目操作菜单、目录检查错误词条 |
| `crates/ui/tests/projects.rs` | 创建 | 网格/列表切换持久化、搜索排序分页、缺失目录重定位、重命名、导出未打开项目、移除当前项目被拒、A4/A8 四种目录状态、A5 语言切换 |

- **接口**

```rust
pub struct ProjectsView { }
impl ProjectsView {
    pub fn new(
        app_state: gpui_kit::Entity<crate::state::AppState>,
        prefs: gpui_kit::Entity<crate::state::UiPreferences>,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> Self;
}

pub fn open_new_project_dialog(
    initial_prompt: Option<String>,
    app_state: gpui_kit::Entity<crate::state::AppState>,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
);
```

- **步骤**
  1. `ProjectsView`：无任何项目且 `helloCompleted` 未设置时呈现 A5 欢迎（标题、说明、右上角语言选择 `ui.language`、无文字模型时「配置文字模型」入口、「新建项目…」「打开项目…」）；无项目时呈现 A6 空态；有项目时呈现工具条（「打开项目…」「新建项目…」、搜索、状态筛选「全部 / 当前项目」、排序「最近打开 / 名称」、网格/列表切换存 `ui.projects.view`）与每页 12 项的 `Pagination`。
  2. 网格用 `Project/Card`，列表用 `Project/TableRow`（名称、画布数摘要、当前打开项目状态、最近打开时间，对齐脊线与等宽数字）。行菜单（`DropdownMenu` + `ContextMenu` 同源）：
     - 打开：若目录缺失弹窗「工作目录不存在」（「重新选择…」「取消」），选定后调用 `relocate_project` 重开；
     - 重命名…：弹窗输入新显示名（拒绝空白），调用 `rename_project`；
     - 导出项目包…：经 `project_export_file_name` 生成清洗文件名 → `select_save_file` → 当前项目调 `export_project`，未打开项目调 `export_registered_project`；
     - 在访达中显示：调用 `FileManager::reveal`；
     - 重新定位…：选择目录调用 `relocate_project`（目录缺失时项目卡主操作即此项）；
     - 从最近列表移除：不弹确认、不删文件，调用 `forget_project`；当前打开项目禁用并提示 `error.app.project_is_open`。
  3. `open_new_project_dialog`（A4/A8）：项目文件夹（readonly `Input` + 「选择文件夹…」）、提示文案、多行初始指令。选定目录后异步调用 `check_project_directory`（附请求序号防过期结果覆盖）：
     - 不存在或不可写：字段下内联报错，禁用主按钮；
     - 空文件夹：主按钮「创建项目」（`primary`）；
     - 非空且无指令：主按钮变为「打开项目」；
     - 非空且有指令：展示 A8 `Alert` 警示「此文件夹已有内容…」，主按钮变为「移除指令并打开」（清空指令后调用 `create_project` 按已有项目打开）。
     - 提交失败时对话框保持打开并内联显示 `localize_error`。
- **注意事项与陷阱**
  - `project_overview` 按目录与 `last_opened_ms` 缓存，仅对当前分页可见的 12 项发起扫描，不在首帧并发扫描上百个历史项目。
  - A4/A8 对话框用 `window.open_dialog` 打开并带焦点陷阱，按 Escape 关闭后将焦点归还触发按钮。
- **日志**　记录 `logging::debug!(action = "projects.rename" | "projects.export" | "projects.relocate" | "projects.forget" | "projects.create")`，不记录目录路径与项目名。
- **i18n**　填充 `crates/ui/locales/projects.yml`：

| 键 | en | zh-CN | 复用的旧键 |
|---|---|---|---|
| `projects.action.open` | Open project… | 打开项目… | 打开项目 |
| `projects.action.new` | New project… | 新建项目… | 新建项目 |
| `projects.action.rename` | Rename… | 重命名… | 重命名 |
| `projects.action.export` | Export archive… | 导出项目包… | 打包导出 ZIP |
| `projects.action.reveal` | Show in Finder | 在访达中显示 | 以资源管理器打开 |
| `projects.action.relocate` | Relocate… | 重新定位… | 重新选择 |
| `projects.action.remove` | Remove from recent | 从最近列表移除 | 移除项目 |
| `projects.search.placeholder` | Search projects | 搜索项目 | — |
| `projects.filter.all` | All | 全部 | 全部 |
| `projects.filter.current` | Open project | 当前项目 | — |
| `projects.sort.recent` | Last opened | 最近打开 | — |
| `projects.sort.name` | Name | 名称 | 名称 |
| `projects.missing_dir.title` | Folder not found | 工作目录不存在 | 工作目录不存在 |
| `projects.missing_dir.body` | The folder for "%{name}" no longer exists. Choose its new location? | 项目“%{name}”的文件夹不存在，是否重新选择文件夹？ | 项目“{0}”的文件夹不存在，是否重新选择文件夹？ |
| `projects.new.title` | New project | 新建项目 | 新建项目 |
| `projects.new.folder_hint` | Project files and assets will be saved in this folder. | 项目文件和素材将保存在这个文件夹。 | 请先选择一个空文件夹作为工作目录，画布和素材会保存在这里。 |
| `projects.new.non_empty_warn` | This folder already contains files. Remove the initial prompt to open it as an existing project. | 此文件夹已有内容。移除初始指令后可按已有项目打开。 | 该文件夹不为空，请重新选择空文件夹；已有项目请使用“新建项目”入口或点击项目列表打开。 |
| `projects.new.remove_prompt_open` | Remove prompt and open | 移除指令并打开 | — |
| `projects.new.create` | Create project | 创建项目 | 创建项目 |
| `projects.welcome.title` | Welcome to Openflow | 欢迎使用 Openflow | — |
| `projects.empty.title` | No projects yet | 暂无项目 | — |

- **测试**　`crates/ui/tests/projects.rs`：覆盖网格/列表切换与 `ui.projects.view` 持久化、搜索/排序/12 项分页、缺失目录打开触发重定位、重命名调用 `rename_project`（空白校验）、导出非当前项目调用 `export_registered_project`、当前项目移除禁用、A4/A8 四种目录状态按钮文案与提交行为、A5 语言切换即时刷新。
- **完成条件**　`cargo test -p ui --test projects --locked` 全绿；对照 A2/A3/A4/A5/A6/A8 明暗共 12 个原型帧核对视觉。

---

### UI-8 全局命令面板（A7）

- **目的**　实现全应用任意路由可通过 ⌘K（工作区另支持 ⌘P 文件模式、⌘F 画布节点模式）唤出的全局命令面板，聚合项目、当前项目文件与画布节点、全局素材、技能与桌面命令，并满足打开 ≤ 50 ms、按键过滤 ≤ 16 ms 的交互预算。
- **前置**　`UI-5`；阅读 `master:apps/web/src/pages/workspace/panels/document/components/quickOpen.vue` 与 `master:apps/web/src/pages/workspace/panels/canvas/components/nodeSearch.vue`。对照原型帧：A7 暗 `39:16025` / 亮 `39:21527`。
- **文件**

| 路径 | 动作 | 说明 |
|---|---|---|
| `crates/ui/src/shell/command_palette.rs` | 修改 | `CommandPaletteModal`、`CommandIndex`（后台索引构建与前缀排序） |
| `crates/ui/locales/command.yml` | 修改 | 分组标题、前缀提示、截断提示、命令名与空状态词条 |
| `crates/ui/tests/command_palette.rs` | 创建 | ⌘K / ⌘P / `#` 打开模式、多词与前缀排序、10000 项扫描上限与前 100 项截断、过滤耗时断言、Escape 关闭与焦点归还、缩放切换后 `CommandState` 滚动定位正确 |

- **接口**

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaletteInitialMode {
    All,
    Files,
    CanvasNodes,
    Commands,
}

pub fn open_command_palette(
    mode: PaletteInitialMode,
    app_state: gpui_kit::Entity<crate::state::AppState>,
    prefs: gpui_kit::Entity<crate::state::UiPreferences>,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
);
```

- **步骤**
  1. 使用 GPUI Kit `Command` / `CommandState` 搭建模态浮层（外层经 `motion.rs` `Presence` 150 ms 进退场、叠加 `colors.surface.scrim` 与 `AppTheme::shadow(Elevation::Popover)`），分组标题清晰分离：最近使用、项目、当前项目文件、当前画布节点、素材、技能、命令（不混排）。
  2. 索引在后台线程构建（扫描当前项目文件与画布节点上限 10000 项，超出显示截断提示），带项目与修订版本号丢弃过期索引；前台每次按键只在内存索引上做多词字面匹配（所有词均须匹配、标签前缀匹配优先，每组或总计最多展示 100 项），确保 ≤ 16 ms。
  3. 支持前缀过滤：`>` 只搜命令、`@` 只搜文件、`#` 只搜当前画布节点；选中画布节点后切换至对应画布并调用 `GraphController::fit_with_max_zoom(Some(&[node_id]), 0.4, 1.4, window)`；选中命令派发与工具栏/菜单完全相同的 GPUI `Action`。
  4. 底栏显示「↑↓ 选择 ↵ 打开 Esc 关闭」键盘提示；GPUI Kit `CommandState` 在 `window.rem_size()` 变更时自动重测可变行高，无需宿主手动调用重测方法。
- **注意事项与陷阱**
  - 每次按键不可触发磁盘或 `AppHandle` 异步扫描；索引在面板打开或后台变更时异步刷新，前台过滤纯内存 O(N)。
  - Escape 必须关闭面板并恢复打开前的聚焦控件（如编辑器或画布）。
- **日志**　记录 `logging::debug!(mode = ?mode, index_items, filter_ms, "command palette filtered")`，不记录用户输入的查询字符串。
- **i18n**　填充 `crates/ui/locales/command.yml`：

| 键 | en | zh-CN | 复用的旧键 |
|---|---|---|---|
| `command.placeholder` | Search projects, files, assets, or type > for commands… | 搜索项目、文件、素材，或输入 > 执行命令… | 输入文件路径或节点名称 |
| `command.group.recent` | Recent | 最近使用 | — |
| `command.group.projects` | Projects | 项目 | 项目 |
| `command.group.files` | Files | 当前项目文件 | 工作区文件 |
| `command.group.nodes` | Canvas nodes | 画布节点 | 画布节点搜索 |
| `command.group.assets` | Assets | 素材 | 素材库 |
| `command.group.skills` | Skills | 技能 | 技能 |
| `command.group.commands` | Commands | 命令 | 命令 |
| `command.truncated_100` | Showing top 100 matches. Refine your query. | 仅展示前 100 个匹配，请缩小范围。 | ，仅展示前 100 个匹配，请缩小范围 |
| `command.truncated_10000` | Workspace exceeds 10,000 entries; searching loaded entries only. | 工作区超过 10,000 个条目，仅搜索已读取部分。 | 工作区超过 10000 个条目，仅搜索已读取部分；其余文件可从文件树打开。 |
| `command.footer.hints` | ↑↓ Select · ↵ Open · Esc Close | ↑↓ 选择 · ↵ 打开 · Esc 关闭 | — |
| `command.empty` | No matching results | 没有匹配的结果 | 没有匹配的文件或节点 |

- **测试**　`crates/ui/tests/command_palette.rs`：构造 10000 项模拟索引断言过滤耗时 < 16 ms 且结果 ≤ 100 项、前缀匹配排在中间匹配之前、测试 `>` / `@` / `#` 前缀隔离、↑↓/Enter 执行命令、Escape 归还焦点。
- **完成条件**　`cargo test -p ui --test command_palette --locked` 全绿；对照 A7 暗 `39:16025` / 亮 `39:21527` 核对视觉。

---

### UI-9 工作区外壳、标签模型与分栏

- **目的**　实现工作区三栏布局（`TitleBar`、`TabBar`、可调宽左栏与右栏、中区画布/文档/分栏切换、`StatusBar`）、预览标签与关闭栈、离开保存守卫以及项目包导出，为画布、文档与 AI 助手提供统一宿主。
- **前置**　`UI-5`、`UI-P`；导出项目包文件名清洗依赖 [app U6](app.md#u6-项目概览改名导出与画布排版)。阅读 `master:apps/web/src/pages/workspace/index.vue`、`workspaceMenu.vue`、`panels/document/index.vue`、`editorTab.vue`。对照原型帧：B1 `34:14284`/`39:20219`、C2 `39:16476`/`39:22193`。
- **文件**

| 路径 | 动作 | 说明 |
|---|---|---|
| `crates/ui/src/workspace/tabs.rs` | 修改 | `TabStripModel`（预览标签替换与固定、同名父路径、右键 `TabAction`、关闭栈 20、拖动排序） |
| `crates/ui/src/workspace/workspace.rs` | 修改 | `WorkspaceShell`（`TitleBar`、`TabBar`、`h_resizable` 三栏与分栏、`StatusBar` + `LiveRegion`、离开守卫、导出项目包与布局持久化） |
| `crates/ui/locales/workspace.yml` | 修改 | 标题栏、标签右键菜单、模式切换、离开未保存确认、状态栏与导出提示词条 |
| `crates/ui/tests/workspace_shell.rs` | 创建 | 预览标签替换/双击固定/同名父路径/⌘⇧T 重开、分栏切换与双击分隔条 1:1、栏宽与收起持久化恢复、离开文档/项目保存守卫、导出与取消 |

- **接口**

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CenterMode {
    Canvas,
    Document,
    Split,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum WorkspaceTabTarget {
    Canvas(app::WorkspacePath),
    Document(app::WorkspacePath),
}

pub struct TabStripModel { }
impl TabStripModel {
    pub fn open_preview(&mut self, target: WorkspaceTabTarget);
    pub fn open_pinned(&mut self, target: WorkspaceTabTarget);
    pub fn pin_active(&mut self);
    pub fn close(&mut self, target: &WorkspaceTabTarget);
    pub fn close_others(&mut self, keep: &WorkspaceTabTarget);
    pub fn close_right(&mut self, pivot: &WorkspaceTabTarget);
    pub fn close_all(&mut self);
    pub fn reopen_closed(&mut self) -> Option<WorkspaceTabTarget>;
}

pub struct WorkspaceShell { }
```

- **步骤**
  1. `TabStripModel`：单击文件树以预览标签打开（替换当前未修改的预览标签）；双击、出现编辑脏标记或右键「保留打开」固定；同名标签自动显示父目录名（根目录为「工作区」）；关闭项入栈（上限 20），支持 ⌘⇧T 重开、中键或 ⌘W 关闭、拖动排序与完整右键菜单。
  2. 标题栏（`TitleBar`）：保留窗口拖动区；面包屑「项目 / 目录 / 文件」（点击目录段定位文件树）；保存状态 `Tag`（已保存 / 未保存 / 保存中 / 保存失败 / 有冲突，点击失败或冲突打开处置）；「历史」（打开 AI 助手历史对话）、「分享」（`project_export_file_name` → `select_save_file` → `export_project`，完成通知带「在访达中显示」）、「运行」（中区非画布时禁用，运行中切为「停止」）。
  3. 标签行（`TabBar`）：固定「项目」`Button`（切回 `Route::Projects` 但保持项目打开）、文件标签、「+」菜单（新建画布经 `create_canvas`、新建文档、打开文件）、右侧分段控件「画布 / 文档 / 分栏」；分栏左为最近文档标签、右为最近画布标签；双击分隔条恢复 1:1。
  4. 三栏用 `h_resizable`（左栏 180–420 px 默认 240，⌘B 收起；中区 `flex_1().min_w_0()`；右栏 320–640 px 默认 380，⌘J 收起），禁用 `DockArea`；打开的标签、模式、栏宽、分栏比例与文件树展开状态按项目目录写入 `UiPreferences` 的 `ui.workspace_layouts`（恢复时按当前窗口尺寸钳制）。
  5. 离开文档模式前刷盘保存，失败停留并提示；离开项目前刷盘保存文档与画布，画布在途保存时阻止离开，保存失败弹 `AlertDialog`「项目未保存」（「仍然退出」调 `close_project_discarding_unsaved` /「留在项目」）。
  6. 状态栏（`StatusBar`）：左显示保存状态与任务摘要（点击打开任务队列浮层），右显示画布「节点 n · 连线 m」与缩放比例或文档「富文本/原文 · 编码 · 已保存」，并挂载 `LiveRegion` 播报状态变更。
- **注意事项与陷阱**
  - 切走画布标签时保持已打开画布的 `CanvasPanel` 后台订阅存活，确保在途生成任务状态不丢失。
  - 标签切换耗时须 ≤ 100 ms 并完整保留视图滚动位置、选择与输入草稿。
- **日志**　记录 `logging::debug!(mode = ?mode, tab_count, "workspace mode changed")` 与导出开始/取消/完成 `logging::info!(task_id = %id, "project export finished")`。
- **i18n**　填充 `crates/ui/locales/workspace.yml`：

| 键 | en | zh-CN | 复用的旧键 |
|---|---|---|---|
| `workspace.titlebar.history` | History | 历史 | 历史对话 |
| `workspace.titlebar.share` | Export… | 分享 | 打包导出 ZIP |
| `workspace.titlebar.run` | Run | 运行 | — |
| `workspace.titlebar.stop` | Stop | 停止 | 停止生成 |
| `workspace.mode.canvas` | Canvas | 画布 | 画布 |
| `workspace.mode.document` | Document | 文档 | 文档 |
| `workspace.mode.split` | Split | 分栏 | — |
| `workspace.tab.projects` | Projects | 项目 | 项目 |
| `workspace.tab.root_dir` | Workspace | 工作区 | 工作区 |
| `workspace.tab.keep_open` | Keep open | 保留打开 | 保留打开 |
| `workspace.tab.close` | Close | 关闭 | 关闭 |
| `workspace.tab.close_others` | Close others | 关闭其他标签 | 关闭其他标签 |
| `workspace.tab.close_right` | Close to the right | 关闭右侧标签 | 关闭右侧标签 |
| `workspace.tab.close_all` | Close all | 关闭全部标签 | 关闭全部标签 |
| `workspace.tab.reopen` | Reopen closed tab | 重新打开已关闭标签 | 重新打开已关闭标签 |
| `workspace.tab.new_canvas` | New canvas… | 新建画布… | — |
| `workspace.tab.new_doc` | New document… | 新建文档… | 新建文件 |
| `workspace.leave.saving` | Canvas save is still in progress. Try leaving again shortly. | 画布操作尚未完成，请稍后退出。 | 画布操作尚未完成，请稍后退出 |
| `workspace.leave.unsaved_title` | Unsaved project changes | 项目未保存 | 项目未保存 |
| `workspace.leave.discard` | Leave anyway | 仍然退出 | 仍然退出 |
| `workspace.leave.stay` | Stay in project | 留在项目 | 留在项目 |
| `workspace.exit.confirm_title` | Leave current project? | 退出当前项目并返回首页？ | 是否退出当前项目并返回首页？ |
| `workspace.status.saved` | Saved | 已保存 | — |
| `workspace.status.unsaved` | Unsaved | 有未保存修改 | 尚未保存 |
| `workspace.status.saving` | Saving… | 保存中… | — |
| `workspace.status.nodes_edges` | %{nodes} nodes · %{edges} edges | 节点 %{nodes} · 连线 %{edges} | — |

- **测试**　`crates/ui/tests/workspace_shell.rs`：测试预览标签替换与双击固定、同名标签父路径显示、关闭栈 20 项 ⌘⇧T 重开、分栏切换与栏宽/收起跨重启恢复、离开项目保存失败触发「项目未保存」确认、导出项目包及取消。
- **完成条件**　`cargo test -p ui --test workspace_shell --locked` 全绿；对照 B1 `34:14284`/`39:20219` 与 C2 `39:16476`/`39:22193` 核对工作区外壳明暗视觉。

---

### UI-10 左栏文件树、大纲与项目文件操作

- **目的**　实现工作区左栏四个标签页（文件树与可折叠大纲、全高大纲、左栏素材与技能列表），支持大项目虚拟化浏览、画布展开为节点、200 ms 递归筛选、多选批量操作进度与完整键盘/拖放/右键菜单。
- **前置**　`UI-5`、`UI-P`；阅读 `master:apps/web/src/pages/workspace/panels/document/components/fileTree.vue`。对照原型帧：B1 `34:14284`/`39:20219`、C1 `39:16243`/`39:22058`。
- **文件**

| 路径 | 动作 | 说明 |
|---|---|---|
| `crates/ui/src/workspace/file_tree.rs` | 修改 | `LeftSidebarPanel`、`FileTreeView`（虚拟列表、200 ms 筛选、画布节点展开、多选批量、拖放 650 ms 展开）、`OutlineView`（虚拟列表）、`LeftAssetsTab`、`LeftSkillsTab` |
| `crates/ui/locales/file_tree.yml` | 修改 | 文件树工具条、多选批量进度、右键菜单、副本命名、删除确认与大纲/技能词条 |
| `crates/ui/tests/file_tree.rs` | 创建 | 虚拟化渲染、排序规则、画布展开节点、`assets/<id>` 命名、200 ms 筛选、多选批量删除确认与取消不调 `app`、拖放自目录拒绝、完整键盘导航 |

- **接口**

```rust
pub struct LeftSidebarPanel { }
impl LeftSidebarPanel {
    pub fn new(
        app_state: gpui_kit::Entity<crate::state::AppState>,
        prefs: gpui_kit::Entity<crate::state::UiPreferences>,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> Self;
    pub fn reveal_path(&mut self, path: &app::WorkspacePath, cx: &mut gpui_kit::Context<Self>);
}
```

- **步骤**
  1. 文件树数据模型按目录懒加载 `list_project_entries`，排序规则：文件夹优先，再按扩展名与名称自然排序；画布文件可展开为节点及分组层级；`assets/<node_id>` 子目录自动解析对应节点名并显示「节点名 · 前 8 位 ID」；展开路径集合按项目持久化到 `ui.workspace_layouts`。
  2. 头部按钮：新建文件（默认名 `文档.md`，经 `AppHandle::create_project_file` 独占创建后打开）、新建文件夹、刷新；工具条：筛选框（200 ms 防抖，匹配文件名、相对路径与画布节点名）、快速打开、全文搜索（⌘⇧F）、定位当前标签、多选开关（多选时展示「已选 n 项」批量条：复制、剪切、删除，批量操作展示「已完成 n / m 项」进度）。
  3. 列表通过 `v_virtual_list` 渲染，每行稳定 `ElementId` 为规范相对路径（或 `canvas_path + node_id`）。单击选中并预览（目录切换展开），双击或 Enter 固定打开。拖动移动到目录时，指针悬停在折叠目录上 650 ms 自动展开，拖入自身或其子树拒绝并提示。
  4. 完整键盘支持：↑/↓/←/→、Home/End、Space、⇧F10（打开右键菜单）、⌘C/⌘X/⌘V（副本命名「名 副本」「名 副本 2」）、F2 重命名、Delete 删除。右键菜单覆盖：在画布上聚焦、打开方式…、新建文件…、新建文件夹…、在访达中显示、复制、剪切、粘贴、复制相对路径、复制绝对路径、重命名、删除（始终经 `AlertDialog` 确认，点名文件或「文件夹及其全部内容」，禁止点击遮罩关闭，取消不调 `app`；尝试删除最后一个画布时清晰提示 `error.app.last_canvas`）。
  5. 大纲标签页与文件树下部可折叠大纲共用虚拟化大纲视图：画布显示「节点 · 画布名」带分组层级与状态点，点击调用画布定位；文档显示后台提取的标题层级，点击滚动定位。
  6. 技能标签页读取 `list_skills`，点击将 `/skill:<name>` 插入 AI 助手输入框；素材标签页复用 `UI-16` 的素材列表组件。
- **注意事项与陷阱**
  - 删除与重命名画布或已打开文档前必须遵守 `app` 校验边界，不绕过确认对话框。
  - 筛选输入框的 200 ms 防抖定时器在输入清空或卸载时立即取消，不留僵尸任务。
- **日志**　批量文件操作记录 `logging::debug!(action = "file_tree.batch_delete", total, completed, failed)`，不记录文件路径。
- **i18n**　填充 `crates/ui/locales/file_tree.yml`：

| 键 | en | zh-CN | 复用的旧键 |
|---|---|---|---|
| `file_tree.tab.files` | Files | 文件 | 工作区文件 |
| `file_tree.tab.outline` | Outline | 大纲 | — |
| `file_tree.tab.assets` | Assets | 素材 | 素材库 |
| `file_tree.tab.skills` | Skills | 技能 | 技能 |
| `file_tree.action.new_file` | New file… | 新建文件… | 新建文件… |
| `file_tree.action.new_folder` | New folder… | 新建文件夹… | 新建文件夹… |
| `file_tree.action.refresh` | Refresh | 刷新文件树 | 刷新文件树 |
| `file_tree.action.locate` | Locate active tab | 定位当前标签 | 定位当前标签 |
| `file_tree.action.focus_node` | Focus on canvas | 在画布上聚焦 | 在画布上聚焦 |
| `file_tree.action.open_with` | Open with… | 打开方式… | 打开方式… |
| `file_tree.action.copy_rel_path` | Copy relative path | 复制路径（相对） | 复制路径（相对） |
| `file_tree.action.copy_abs_path` | Copy absolute path | 复制绝对路径 | 复制绝对路径 |
| `file_tree.filter.placeholder` | Filter files and nodes | 筛选文件与节点 | 搜索文件与节点 |
| `file_tree.batch.selected` | %{count} selected | 已选 %{count} 项 | 已选 {0} 项 |
| `file_tree.batch.progress` | Completed %{done} / %{total} | 已完成 %{done} / %{total} 项 | 已完成 {0} / {1} 项 |
| `file_tree.default_file_name` | Document.md | 文档.md | 文档.md |
| `file_tree.copy_suffix` | %{name} copy | %{name} 副本 | — |
| `file_tree.err.paste_into_self` | Cannot move a folder into itself or its subfolder. | 不能将文件夹粘贴到自身或其子目录。 | 不能将文件夹粘贴到自身或其子目录 |
| `file_tree.delete.title` | Delete "%{name}"? | 删除“%{name}”？ | 删除{0}？{1}此操作不可恢复。 |
| `file_tree.delete.confirm` | Delete | 删除 | 删除 |

- **测试**　`crates/ui/tests/file_tree.rs`：测试目录优先排序、画布展开为节点与分组、`assets/<node_id>` 标签映射、200 ms 筛选、多选批量删除弹出明确确认且取消不调用 `delete_project_entry`、拖放自身子树被拒、删除最后画布展示 `app.last_canvas`、方向键/F2/Delete 键盘流。
- **完成条件**　`cargo test -p ui --test file_tree --locked` 全绿；对照 B1 `34:14284`/`39:20219` 核对左栏明暗视觉。

---

### UI-11a 画布增量投影、`NodeViewModel` 缓存与引用索引

- **目的**　实现面向 **1000 节点 + 3000 互相引用连线** 的纯数据投影层 `CanvasProjection`、`NodeViewModel` 缓存、`ReferenceIndex`（O(度) 邻接与引用序索引）和三档缩放细节分类，并在 CI 中用确定性工作量计数器锁死零冗余重建不变量。
- **前置**　`UI-5`、`UI-P`；阅读 `crates/canvas/src/{document.rs,session.rs}` 与 `library/node-graph/src/{contracts.rs,data.rs}` 确认 `Arc<Node>` / `Arc<Edge>` 与 `GraphData::replace` 精确签名。
- **文件**

| 路径 | 动作 | 说明 |
|---|---|---|
| `crates/ui/src/canvas/projection.rs` | 修改 | `CanvasProjection`、`NodeViewModel`、`ReferenceIndex`、`ZoomTier`、`ProjectionOutcome` |
| `crates/ui/tests/canvas_projection.rs` | 创建 | 1000 节点 + 3000 连线增量投影、单节点改文案零 `GraphData::replace`、重订阅未变节点零重建、视口变化零投影、O(度) 引用高亮与 `data.referenceOrder` 顺序测试 |

- **接口**

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZoomTier {
    Full,
    SimplifiedCard,
    ColorBlock,
}

#[derive(Clone, Debug)]
pub struct NodeViewModel {
    pub id: app::NodeId,
    pub node_type: gpui_kit::SharedString,
    pub title: gpui_kit::SharedString,
    pub summary: gpui_kit::SharedString,
    pub detail_meta: Option<gpui_kit::SharedString>,
    pub run_state: Option<app::NodeRunState>,
    pub quote_label: Option<gpui_kit::SharedString>,
    pub has_image: bool,
    pub image_key: Option<gpui_kit::SharedString>,
}

#[derive(Clone, Debug, Default)]
pub struct ReferenceIndex {
    incoming: std::collections::HashMap<app::NodeId, Vec<app::EdgeId>>,
    outgoing: std::collections::HashMap<app::NodeId, Vec<app::EdgeId>>,
    neighbors: std::collections::HashMap<app::NodeId, Vec<app::NodeId>>,
    ordered_refs: std::collections::HashMap<app::NodeId, Vec<app::NodeId>>,
}

impl ReferenceIndex {
    pub fn rebuild(doc: &app::CanvasDocument) -> Self;
    pub fn related_edges(&self, node: &app::NodeId) -> impl Iterator<Item = &app::EdgeId>;
    pub fn related_nodes(&self, node: &app::NodeId) -> &[app::NodeId];
    pub fn ordered_references(&self, node: &app::NodeId) -> &[app::NodeId];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProjectionOutcome {
    pub graph_replaced: bool,
    pub rebuilt_nodes: usize,
    pub reference_index_rebuilt: bool,
}

pub struct CanvasProjection { }
impl CanvasProjection {
    pub fn new(counters: std::sync::Arc<crate::perf::WorkloadCounters>) -> Self;
    pub fn sync_full(
        &mut self,
        doc: &app::CanvasDocument,
        graph: &gpui_kit::Entity<node_graph::GraphData>,
        cx: &mut gpui_kit::App,
    ) -> ProjectionOutcome;
    pub fn apply_change(
        &mut self,
        doc: &app::CanvasDocument,
        change: &app::CanvasChange,
        graph: &gpui_kit::Entity<node_graph::GraphData>,
        cx: &mut gpui_kit::App,
    ) -> ProjectionOutcome;
    pub fn apply_run_states(
        &mut self,
        updates: &[(app::NodeId, app::NodeRunState)],
    ) -> bool;
    pub fn apply_node_measured(&mut self, node: &app::NodeId, size: node_graph::Size);
    pub fn view_model(&self, node: &app::NodeId) -> Option<&NodeViewModel>;
    pub fn references(&self) -> &ReferenceIndex;
    pub fn node_count(&self) -> usize;
    pub fn edge_count(&self) -> usize;
    pub fn detail_level(zoom: f32) -> node_graph::DetailLevel;
    pub fn zoom_tier(zoom: f32) -> ZoomTier;
}
```

- **步骤**
  1. 以 `HashMap<NodeId, (Arc<Node>, NodeViewModel, GraphNode)>` 缓存每个节点；在 `sync_full` 中对每个新节点先按 `Arc::ptr_eq` 比对缓存指针，指针相等直接跳过构建（0 次分配、0 次字符串截断）。
  2. 在 `apply_change` 中仅遍历 `change` 标记的增删改节点与连线；比较新旧 `GraphNode` 几何/端口/层级字段和连线集合：若只有正文、标题、运行状态或报价改变，**不调用** `GraphData::replace`，只更新对应 `NodeViewModel` 并返回 `graph_replaced: false`。
  3. 仅在 `change.edges_changed()` 或增删连线/修改 `data.referenceOrder` 时重建 `ReferenceIndex`（O(V + E)）；悬停与选中高亮相关节点与连线直接查表 O(度)。
  4. `NodeViewModel::summary` 截取正文前 200 个 Unicode 字符（纯文本，不做 Markdown 解析、不读文件、不格式化 JSON）；标题优先 `data.label`，回退旧顶层 `label`，最终回退节点类型本地化名。
  5. 实现三档缩放分级：`detail_level(zoom)` 在 `zoom >= 0.5` 返回 `DetailLevel::Full`，否则返回 `DetailLevel::Simplified`；`zoom_tier(zoom)` 在 `>= 0.5` 返回 `Full`、`0.25..0.5` 返回 `SimplifiedCard`、`< 0.25` 返回 `ColorBlock`。
  6. 每次重建节点、调用 `GraphData::replace`、重建 `ReferenceIndex` 与运行投影均递增 `WorkloadCounters`，便于 CI 精确断言。
- **注意事项与陷阱**
  - `ViewportChanged` 绝不调用 `CanvasProjection` 任何方法。
  - `NodeMeasured` 仅写入宿主测量尺寸表（供 `arrange_canvas` 使用），绝不提交 `CanvasCommand` 或污染撤销栈。
  - 文本截断按 `char` 边界截取，避免多字节 UTF-8 切片 panic。
- **日志**　在 `sync_full` / `apply_change` 结束记录 `logging::trace!(nodes = self.node_count(), rebuilt = outcome.rebuilt_nodes, graph_replaced = outcome.graph_replaced, "canvas projection updated")`。
- **i18n**　无新增词条（纯投影层；回退类型名从调用方映射）。
- **测试**　`crates/ui/tests/canvas_projection.rs`：加载 `UI-P` 的 1000 节点 + 3000 连线夹具，断言：
  - 修改 1 个节点正文：`rebuilt_nodes == 1`、`graph_replaced == false`、`reference_index_rebuilt == false`、投影耗时 < 2 ms；
  - 重订阅相同 `CanvasDocument`：`rebuilt_nodes == 0`、`graph_replaced == false`；
  - 移动 1 个节点：`rebuilt_nodes == 1`、`graph_replaced == true`、`reference_index_rebuilt == false`；
  - 批量更新 50 个 `NodeRunState`：`graph_replaced == false`、`projection_runs == 0`；
  - 校验 `ReferenceIndex::ordered_references` 与 `data.referenceOrder` 一致且查询 1000 次邻接耗时 < 1 ms。
- **完成条件**　`cargo test -p ui --test canvas_projection --locked` 全绿，所有工作量计数断言通过。

---

### UI-13 画布保存状态、冲突弹窗与外部变更

- **目的**　实现画布保存状态展示、磁盘冲突对话框（重新载入 / 另存副本 / 二次确认覆盖）、外部修改与移走横幅及监听降级时的手动重载入口，保障画布编辑数据安全不丢失。
- **前置**　`UI-5`、`UI-P`；阅读 `docs/migration/modules/app.md#保存与冲突` 与 `master:apps/web/src/pages/workspace/panels/canvas/index.vue`。对照原型帧：C3 `39:16801`/`39:22445`、C8 `41:28714`/`41:29913`、C10 `41:31146`/`41:31743`、C11 `41:31999`/`41:32315`（冲突与覆盖交互模式复用）。
- **文件**

| 路径 | 动作 | 说明 |
|---|---|---|
| `crates/ui/src/canvas/save_status.rs` | 修改 | `CanvasSaveBanner`、`open_canvas_conflict_dialog`、`open_canvas_overwrite_confirm`、`CanvasSaveBadgeState` |
| `crates/ui/tests/canvas_save_status.rs` | 创建 | 外部修改（未脏自动提示 / 已脏确认重载）、文件移走重建确认、保存冲突三种处置（重载/另存/二次确认覆盖）、`app.stale_edit` 竞态处理、监听降级手动重载 |

- **接口**

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CanvasSaveBadgeState {
    Saved,
    Unsaved,
    Saving,
    Conflict,
    Failed,
}

pub fn canvas_save_badge(state: &app::CanvasSaveState) -> CanvasSaveBadgeState;

pub fn open_canvas_conflict_dialog(
    canvas: app::CanvasId,
    file_name: String,
    external_removed: bool,
    app_state: gpui_kit::Entity<crate::state::AppState>,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
);
```

- **步骤**
  1. 将 `CanvasSaveState`（`is_modified()`、`save_error()`、`external_change()`）映射为标题栏与状态栏的 `CanvasSaveBadgeState`；点击 `Conflict` 或 `Failed` 标签直接打开对应处置对话框或重试保存。
  2. 收到 `AppEvent::ExternalChange` 指向当前画布：文件被修改时在画布顶部呈现非阻断横幅（`workspace.file.external_modified` +「从磁盘重新载入」`Button`）；文件移走时呈现 `workspace.file.external_removed` +「另存副本…」/「原位置重建…」；重订阅或收到 `change: None` 时清除横幅。
  3. 冲突对话框（沿用 C3 版式）：「取消」「重新加载」（有未保存修改时二次确认丢弃 → `save_canvas(id, Some(SaveResolution::Reload { edit_revision }))`，处理 `CanvasReloaded { previous, canvas }` 替换槽位 ID）、「保存副本…」（输入项目内新路径 → `SaveResolution::SaveCopy`）、「覆盖…」（进入二次确认 `AlertDialog` 沿用 C8 版式 → `SaveResolution::Overwrite`）。
  4. 若 `SaveResolution::Reload` 返回 `app.stale_edit`（确认期间出现新编辑），保留对话框并提示重新确认；监听降级（`app.workspace_watcher_unavailable`）时在横幅/标题栏保留「从磁盘重新载入」入口。
- **注意事项与陷阱**
  - 覆盖磁盘版本必须经过两次明确动作（冲突框「覆盖…」→ 二次 `AlertDialog`「覆盖」），绝不可一键覆盖。
  - `CanvasReloaded` 会换发新 `CanvasId`，所有订阅和挂起任务引用必须同步切到新 ID。
- **日志**　记录 `logging::info!(action = "canvas.conflict_resolve", resolution = "reload" | "save_copy" | "overwrite")`，不记录文件路径。
- **i18n**　复用 `errors.yml` 中的 `workspace.file.*` 与 `UI-14` 的冲突对话框共享键（或在 `canvas.yml` 补全画布专属冲突标题，由 `UI-11b` 与 `UI-13` 不交叉：本任务复用 `errors.yml` 交接键 + `workspace.yml` 保存标签，不改 `canvas.yml` 以保证波次 3a 零文件冲突）。
- **测试**　`crates/ui/tests/canvas_save_status.rs`：模拟磁盘外部修改后触发 `app.conflict`，依次验证点击「取消」不调 `save_canvas`、点击「重新加载」更新 `CanvasId`、点击「覆盖…」弹二次确认且取消不覆盖、确认后调用 `SaveResolution::Overwrite`、以及 `app.workspace_watcher_unavailable` 降级下手动重载可用。
- **完成条件**　`cargo test -p ui --test canvas_save_status --locked` 全绿；对照 C3/C8/C10/C11 明暗原型帧核对对话框与通知版式。

---

### UI-12 节点卡骨架、缩略图缓存与基础内置节点（文本 / 图像 / 分组）

- **目的**　实现所有画布节点共用的三档细节节点卡骨架（含 `AppTheme::shadow(Elevation::Node)` 与运行态呼吸动效）、256 MiB 视口优先 LRU 后台缩略图解码缓存，以及文本、图像、分组三类内置节点的渲染与编辑交互，确保 1000 节点含 100 张图像节点缩放流畅无掉帧。
- **前置**　`UI-11a`（波次 3b，独立于 `UI-11b` 先行合入）；阅读 `master:packages/nodeScaffold/src/nodeSkeleton.vue`、`master:packages/nodes/{textNode,imageNode}/src/index.vue` 与 `library/rich-text/src/contracts.rs`。对照原型帧：B1 `34:14284`/`39:20219`。
- **文件**

| 路径 | 动作 | 说明 |
|---|---|---|
| `crates/ui/src/canvas/node_card.rs` | 修改 | `NodeCardRenderer`（`ZoomTier::{Full, SimplifiedCard, ColorBlock}` 三档渲染、`AppTheme::shadow(Elevation::Node)`、双击/F2 标题重命名、端口行、选中/悬停引用高亮、运行态 `Keyframes` 呼吸）与 `ThumbnailCache`（256 MiB LRU + 视口优先后台解码队列 + 离屏取消） |
| `crates/ui/src/canvas/nodes/basic.rs` | 修改 | `TextNodeView`（摘要 200 字、激活打开 `RichTextEditor`/原文切换）、`ImageNodeView`（缩略图、激活打开 C5、对比原图/涂抹重画/光线/视角/全景/切图/标记工具入口）、`GroupNodeView`（标题与半透明背景色）与未就绪模块节点的降级卡片 |
| `crates/ui/locales/canvas_nodes.yml` | 修改 | 节点卡操作（刷新/移除/更多/输入/输出）、基础节点与通用工具菜单词条 |
| `crates/ui/tests/canvas_nodes_basic.rs` | 创建 | 三档缩放细节切换（< 0.25 零文字排版）、`ThumbnailCache` 256 MiB 淘汰与离屏取消、文本节点激活 `RichTextEditor` 并在 `UnsupportedStructure` 回落原文 `Editor`、图像节点激活打开查看器、未就绪模块节点显示降级提示且数据不变、运行呼吸在非运行或 `reduced_motion` 时停机 |

- **接口**

```rust
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ThumbnailKey {
    pub path: gpui_kit::SharedString,
    pub revision_tag: gpui_kit::SharedString,
    pub bucket_px: u16,
}

pub struct ThumbnailCache { }
impl ThumbnailCache {
    pub fn new(max_bytes: usize) -> Self;
    pub fn request(
        &mut self,
        key: ThumbnailKey,
        source_path: std::path::PathBuf,
        in_viewport: bool,
        cx: &mut gpui_kit::Context<Self>,
    ) -> Option<std::sync::Arc<gpui_kit::Image>>;
    pub fn mark_visible(&mut self, visible_keys: &std::collections::HashSet<ThumbnailKey>);
    pub fn bytes_used(&self) -> usize;
}
```

- **步骤**
  1. 实现 `ThumbnailCache`（默认上限 256 MiB）：后台线程池通过 `image` 解码缩放为目标 `bucket_px`（设备像素比对齐至 128 / 256 / 512 / 1024）PNG 字节构造 `Arc<gpui_kit::Image>`；滚动离开视口加外扩区时，通过 `mark_visible` 取消队列中尚未启动的离屏解码任务；超出 256 MiB 按 LRU 淘汰并记录 `debug` 统计。
  2. 实现 `NodeCardRenderer`：
     - `ZoomTier::Full`（`zoom >= 0.5`）：卡片容器应用 `AppTheme::shadow(Elevation::Node)`（Precision 返回空列表靠 `border/default` 分层，Tactile 自动包含外投影与 1 px 顶部内高光，不重复叠加 `top_highlight()`）；顶部状态点在 `NodeRunState::Running` 时经 `motion.rs` `Keyframes` 执行 1.2 s 呼吸脉冲（离开运行态、离开视口或 `reduced_motion == true` 时立即停止为静态状态色，零空闲重绘）；图标、标题（双击或 F2 内联重命名，IME 安全）、元信息、类型标签、操作按钮（刷新 / 移除 / 更多）；正文区经 `UI-1` 预声明的 `canvas::nodes::render_node_body` 分发；底部「输入 / 输出」端口行。
     - `ZoomTier::SimplifiedCard`（`0.25..0.5`）：仅标题条与状态色，不渲染正文、阴影细节与端口标签。
     - `ZoomTier::ColorBlock`（`< 0.25`）：仅渲染圆角色块与状态点，零文字排版。
     - `NodeViewModel` 缓存文本摘要（≤ 200 字），`render` 内绝不解析 Markdown 或读取磁盘。
  3. 实现 `TextNodeView`：默认态展示 200 字纯文本摘要（SRT/VTT 字幕纯文本）；激活后在弹层/编辑态用 `RichTextEditor::open` 编辑 `assets/<id>/content.md`，遇到 `EditError::UnsupportedStructure` 回落原文 `Editor`；读取失败提供「复制正文」与「重新读取磁盘」。
  4. 实现 `ImageNodeView`：空态展示「上传」「从素材库选择」`Button`；有图展示 `ThumbnailCache` 缩略图与分辨率，激活打开 C5 图像查看器；选中顶部工具条提供对比原图、全景图、涂抹重画（标注后生成子节点）、调整光线、更换视角、分格切图、替换图片、标记与更多修图/抠图工具入口（依赖媒体处理或生成任务）。
  5. 实现 `GroupNodeView` 与依赖未就绪模块（`media`、`scene`、`plugins`）节点的降级卡片（「此节点需要 X」，数据原样保留）。
- **注意事项与陷阱**
  - `ThumbnailCache` 只能从 `app` 返回的已校验路径（`ProjectFileSource::absolute_path` / `AssetFileSource::absolute_path`）解码，绝不自行拼接路径。
  - 节点尺寸或 `window.rem_size()` 变更时更新节点卡布局度量缓存。
- **日志**　缩略图解码失败记 `logging::warn!(bucket_px, "thumbnail decode failed")`（不记路径）；缓存淘汰记 `trace`。
- **i18n**　填充 `crates/ui/locales/canvas_nodes.yml`（节点卡骨架与基础内置节点词条；波次 4a 的 `UI-17` 串行增补生成节点专属词条，无并发冲突）：

| 键 | en | zh-CN | 复用的旧键 |
|---|---|---|---|
| `node.port.input` | Input | 输入 | — |
| `node.port.output` | Output | 输出 | — |
| `node.action.refresh` | Refresh node | 刷新节点 | 刷新节点 |
| `node.action.remove` | Remove node | 移除节点 | 移除节点 |
| `node.action.more` | More actions | 更多操作 | 更多操作 |
| `node.action.save_asset` | Save to assets… | 保存到素材库… | 保存到素材库 |
| `node.empty.upload` | Upload | 上传 | 上传 |
| `node.empty.pick_asset` | Choose from assets… | 从素材库选择… | 全局素材库 |
| `node.text.edit` | Edit text | 编辑文本 | 编辑文本 |
| `node.text.reload_disk` | Reload from disk | 重新读取磁盘 | 重新读取磁盘 |
| `node.text.copy_body` | Copy text | 复制正文 | 复制正文 |
| `node.image.compare` | Compare original | 对比原图 | — |
| `node.image.inpaint` | Inpaint | 涂抹重画 | — |
| `node.image.relight` | Adjust lighting | 调整光线 | — |
| `node.image.angle` | Change angle | 更换视角 | — |
| `node.image.split_grid` | Split grid | 分格切图 | — |
| `node.image.annotate` | Annotate | 标记 | — |
| `node.unavailable` | This node requires %{module}. | 此节点需要 %{module}。 | — |

- **测试**　`crates/ui/tests/canvas_nodes_basic.rs`：测试 `ZoomTier` 三档渲染输出差异、`ThumbnailCache` 超出自定义小上限（如 1 MiB）按 LRU 淘汰与离屏取消、文本节点激活 `RichTextEditor` 并在不支持结构时回落原文且不丢字、标题双击重命名提交 `RenameNodes` 与 Escape 取消，以及非运行态或 `reduced_motion == true` 时呼吸动画不触发定时重绘。
- **完成条件**　`cargo test -p ui --test canvas_nodes_basic --locked` 全绿；对照 B1 `34:14284`/`39:20219` 核对节点卡明暗视觉。

---

### UI-11b 画布面板交互、连线表现、添加节点（B2）与 1000 节点基准

- **目的**　将 `node-graph` 受控宿主（含连线表现扩展）与 `CanvasProjection`、`UI-12` 节点卡接入真实画布面板 `CanvasPanel`，实现三种空态、浮层工具条与毛玻璃材质、缩放、小地图、选区工具条与选区连接柄、添加节点菜单（B2）、右键菜单、全键盘与剪贴板/拖放，并在 `canvas_bench` 上验证 1000 节点 + 3000 互相引用连线的帧耗时预算。
- **前置**　`UI-9`、`UI-11a`、`UI-12`、`UI-P` 以及 [node-graph 施工单 T10](node-graph.md#t10-宿主交互与连线表现扩展)；自动排列与素材拖入真实集成依赖 [app U6](app.md#u6-项目概览改名导出与画布排版) 与 [app U7](app.md#u7-全局素材库与画布素材互转)。阅读 `master:apps/web/src/pages/workspace/panels/canvas/{index.vue,canvasHost.vue,canvasDrop.ts}` 及 `components/{nodeMenu,canvasControls,selectionToolbar,nodeSearch}.vue`，以及 `library/node-graph/src/{element.rs,controller.rs,minimap.rs}`。对照原型帧：B1 `34:14284`/`39:20219`、B2 `37:14669`/`39:21744`、C7 `39:19456`/`39:23245`、C9 `41:30805`/`41:31402`。
- **文件**

| 路径 | 动作 | 说明 |
|---|---|---|
| `crates/ui/src/canvas/panel.rs` | 修改 | `CanvasPanel`、`AddNodePopover`（B2）、`SelectionToolbar`、`SelectionConnectHandle`、`EdgePresentation` 装配、右键菜单与全快捷键/剪贴板/拖放处理 |
| `crates/ui/examples/canvas_bench.rs` | 修改 | 将 `UI-P` 骨架接入真实 `CanvasPanel`、`CanvasProjection` 与 `UI-12` 节点卡（1000 节点 + 3000 连线 + 10% 图像节点），输出平移/缩放/拖动/全图适配/全选 p50/p95/p99 与单命令投影耗时 |
| `crates/ui/locales/canvas.yml` | 修改 | 画布空态、工具条、缩放、添加节点 B2、选区工具条、右键菜单、快捷键提示、剪贴板与拖放 C7/C9 词条 |
| `crates/ui/tests/canvas_panel.rs` | 创建 | 拖动释放单次提交、Alt/⌥⌘ 拖动复制同批撤销、非法连线拒绝、选区连接柄回溯匹配、双击画布打开 B2、悬停节点 O(度) 连线高亮与 `EdgePresentation` 流动开关/平移自动暂停、剪贴板令牌/跨项目/位图/文本、拖放 C7/C9 与 Escape 取消、整理画布撤销、焦点与全键盘 |

- **接口**

```rust
pub struct CanvasPanel { }
impl CanvasPanel {
    pub fn new(
        canvas_id: app::CanvasId,
        app_state: gpui_kit::Entity<crate::state::AppState>,
        prefs: gpui_kit::Entity<crate::state::UiPreferences>,
        counters: std::sync::Arc<crate::perf::WorkloadCounters>,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> Self;
    pub fn focus_node(&mut self, node_id: &app::NodeId, window: &mut gpui_kit::Window, cx: &mut gpui_kit::Context<Self>);
    pub fn zoom_percent(&self) -> u32;
}
```

- **步骤**
  1. 将 `CanvasPanel` 接入 `node_graph::NodeGraph::new(("canvas-graph", canvas_id.as_u64()), graph_data)`：传入 `.selection`、`.viewport`、`.config`（zoom 0.2–8.0、网格吸附 16 px、工具 Select/Pan/Marquee）、`.controller(&self.controller)`、`.detail_level(CanvasProjection::detail_level)`、`.edge_presentation(EdgePresentation::new().with_visible(...).with_active_color(...).with_highlighted_edges(...).with_animated(...).with_reduced_motion(...))`（汇总 `ReferenceIndex` 对悬停/选中节点的 O(度) 邻接连线、连线总显隐、按 `general.canvasEdgeColorMode` / `general.canvasEdgeColor` 计算高亮色、按 `general.canvasEdgeAnimationEnabled && !viewport_moving && motion.allows_ambient()` 控制流动动画）、`.validate_connection`（按 `ReferenceIndex` 与端口类型规则预检：拒绝自连、支持 `*`/数组、音频生成禁止图像与音频共存）、`.node_renderer`（委托 `UI-12` 节点卡）与 `.on_event`。
  2. 实现全部 `GraphEvent` 映射：
     - `NodesMoved` → 一次 `MoveNodes`（跨组归入最小最深分组时一次 `FinishGroupDrag`；按住 `Alt` / `⌥⌘` 拖动复制时同批 `DuplicateNodes` + `FinishGroupDrag`）；
     - `NodeResized` → `ResizeNodes`（分组最小 120×80）；
     - `NodeMeasured` → 写入 `CanvasProjection::apply_node_measured`（不触发命令）；
     - `CanvasDoubleClicked { position }` → 在画布落点打开 B2 `AddNodePopover`；
     - `NodeHovered(node_id)` → 查 `ReferenceIndex` 更新 `EdgePresentation` 悬停关联连线集（**零投影、零 `GraphData::replace`**）；
     - `Connected` → `Connect`；`ConnectionDropped` → 在落点打开仅列兼容类型的 B2 弹层，选中后自动连线；
     - `ViewportChanged` → 仅更新瞬态 `self.viewport` 与将 `viewport_moving = true` 暂停连线流动动画（**零投影、零 `GraphData::replace`**），手势停顿 300 ms 后提交单次 `SetViewport` 并恢复空闲态；
     - `EdgeActivated` → 选中连线并在中点浮现「断开连接」按钮；`EdgeRemoveRequested` → `DeleteEdges`；
     - `Drop { position, payload: DropPayload::Files(files) }` → 以 `Presence` 渲染 C7 落点幽灵占位卡「松开以创建图像/视频/音频/文本节点」，松开调 `import_files_to_canvas` 并弹 C9「已添加到画布」+「撤销」通知，对新增节点触发单次 450 ms `Keyframes` 高亮边框闪烁（`reduced_motion` 退化为瞬时选中态），拖出或 Escape 取消。
  3. 实现三种空态（无画布、空画布带 4 个快捷生成按钮、视窗内无节点带「返回节点」`GraphController::fit`）、悬浮控件材质统一使用 `AppTheme::shadow(Elevation::Panel)`（Tactile 已自动包含内高光，不重复叠加 `top_highlight()`）并根据 `style.material.backdrop_blur > px(0.)` 切换底面（Precision 用 `colors.surface.panel`，Tactile 用高不透明度 `colors.surface.raised` + 细线分层作为 `gpui-pre 0.3.15` 无元素级模糊 API 时的质感回落）：左上工具条（`+ 节点`、选择/抓手/框选、节点搜索、自动排列 `arrange_canvas` + 一次性「撤销整理」提示、网格吸附 16 px、显示/隐藏连线、显示/隐藏小地图、帮助菜单含外部 `Link`）、左下缩放控件（滚轮 1% 微调与 20%–800% 输入、适配）与右下可收起 `MiniMap`。
  4. 实现选区工具条（选中计数、单选运行入口、分组 11 色卡 + 自定义透明度默认 25%、水平/垂直/宫格 80 px 排列、创建副本保留入边、打组/合并分组/解组、保存到素材库、删除）与**选区连接柄**（多选或分组右侧虚线圆柄，拖至目标节点回溯匹配源端口、画合法/非法预览线、靠边 40 px 自动平移、落空弹仅列接收全部源类型的 B2 弹层）。
  5. 实现 B2 `AddNodePopover`（经 `motion.rs` `Presence` 150 ms 进退场、`Elevation::Popover`）：顶部搜索框 + 按 `general.nodeMenu` 至多 3 级树形分组与别名/隐藏规则展示节点，支持双击画布、右键、Tab、工具条与端口拖空五种入口及 ↑↓/→/←/Enter/Esc 完整键盘导航。
  6. 持有 `.tab_stop(true)` 的 `FocusHandle`，按 `general.canvasShortcuts` 处理 Delete/Backspace、⌘A/C/X/V/D/Z/⇧⌘Z/G/⌥⌘G/⇧⌘G/F/0/=/−、Tab、V/H、Alt+Shift+F、空格临时抓手、方向键微移（松开提交一次）、F2 重命名、Escape 取消拖动或清选。单选图像输出节点按 ⌘C 复制位图并提示「已复制图片」；其余走 `copy_canvas_nodes` / `paste_canvas_nodes`；系统剪贴板含文件或纯文本时创建对应节点。`focus_node` 调用 `GraphController::fit_with_max_zoom(Some(&[node_id]), 0.4, 1.4, window)`。
  7. 在画布宿主跟踪已打开的交互预览。复用视口、缩放、活跃标签与节点几何，在这些状态变化后更新当前预览的可见性，节点删除或画布离开时撤销。只检查有预览的节点，使用真实可见区，排除过扫描区，禁止从 `node_renderer` 中直接启动或停止后台任务。
  8. 更新 `crates/ui/examples/canvas_bench.rs` 驱动真实 `CanvasPanel` 跑完 1000 节点 + 3000 连线（10% 图像）的平移、缩放、拖动、全图适配、单命令提交与全选基准并核对预算。
- **注意事项与陷阱**
  - `node-graph` 不持有 `FocusHandle`，切勿依赖 `node-graph` 的默认 Delete 行为；所有画布快捷键统一由 `CanvasPanel` 监听并在节点内文本编辑聚焦时让渡编辑快捷键。
  - 相关连线高亮与流动经 `EdgePresentation` 在隐藏连线状态下仍保持高亮边与端口可见；视口移动期间或 `reduced_motion == true` 时自动停机（空闲无选中/悬停时零定时重绘）。
  - 删除节点须按规则确认（分组含不可删节点时给出提示）；取消不调用 `apply_canvas`。
- **日志**　记录 `logging::debug!(action = "canvas.arrange" | "canvas.paste" | "canvas.drop", count)`；拖动与视口帧事件最多 `trace`。
- **i18n**　填充 `crates/ui/locales/canvas.yml`：

| 键 | en | zh-CN | 复用的旧键 |
|---|---|---|---|
| `canvas.empty.no_canvas` | Open or create a canvas to start creating. | 从左侧打开或新建画布开始创作。 | 从左上角打开一个画布，就可以开始创作啦 |
| `canvas.empty.no_nodes` | Double-click the canvas to add a node | 双击画布添加节点 | 双击画布 自由生成节点 |
| `canvas.empty.out_of_view` | No nodes in the current view | 当前视窗没有节点 | 当前视窗没有节点 |
| `canvas.empty.return_to_nodes` | Return to nodes | 返回节点 | 返回节点 |
| `canvas.toolbar.add_node` | Add node | 添加节点 | 添加节点 |
| `canvas.toolbar.select` | Select | 移动 | 移动 |
| `canvas.toolbar.pan` | Hand tool | 抓手工具 | 抓手工具 |
| `canvas.toolbar.marquee` | Marquee select | 框选与多选 | 框选与多选 |
| `canvas.toolbar.arrange` | Auto arrange | 自动排列 | 整理画布 |
| `canvas.toolbar.undo_arrange` | Undo arrange | 撤销整理 | 撤销整理 |
| `canvas.toolbar.snap` | Snap to grid | 网格吸附 | 开启网格吸附 |
| `canvas.toolbar.edges` | Toggle connections | 显示 / 隐藏连线 | 显示连线 |
| `canvas.toolbar.minimap` | Toggle minimap | 显示 / 隐藏地图 | 显示地图 |
| `canvas.zoom.fit` | Fit | 适配 | 适应视图 |
| `canvas.add_node.placeholder` | Search nodes… | 搜索节点… | 搜索节点名称或类型 |
| `canvas.add_node.no_compatible` | No compatible nodes | 没有可连接的节点 | 没有可连接的节点 |
| `canvas.add_node.created_unconnected` | Node created, but no compatible port could connect. | 节点已创建，但没有兼容的端口可连接。 | 节点已创建，但没有兼容的端口可连接。 |
| `canvas.selection.count` | %{count} selected | 选中 %{count} 个节点 | 已选 {0} 项 |
| `canvas.selection.run_node` | This node only | 仅此节点 | — |
| `canvas.selection.run_downstream` | Run from here | 从此运行 | — |
| `canvas.selection.group` | Group | 打组 | 打组 |
| `canvas.selection.merge_groups` | Merge groups | 合并分组 | 合并分组 |
| `canvas.selection.ungroup` | Ungroup | 解组 | 解组 |
| `canvas.selection.duplicate` | Duplicate | 创建副本 | 创建副本 |
| `canvas.selection.align_h` | Align horizontally | 水平排列 | 水平排列 |
| `canvas.selection.align_v` | Align vertically | 垂直排列 | 垂直排列 |
| `canvas.selection.align_grid` | Arrange in grid | 宫格排列 | 宫格排列 |
| `canvas.edge.disconnect` | Disconnect | 断开连接 | 断开连接 |
| `canvas.clipboard.image_copied` | Image copied | 已复制图片 | 已复制图片 |
| `canvas.drop.create_image` | Release to create image node | 松开以创建图像节点 | — |
| `canvas.drop.added` | Added to canvas | 已添加到画布 | — |
| `canvas.drop.unsupported` | This file type cannot be added to the canvas. | 该文件类型暂不支持导入画布。 | 该文件类型暂不支持导入画布 |

- **测试**　`crates/ui/tests/canvas_panel.rs`：使用 `TestWindowExt` + `TestAppHarness` 验证拖动期间零 `apply_canvas` 且释放提交 1 次 `MoveNodes`、Alt 拖动复制与同批撤销、双击画布打开 B2、悬停节点 O(度) 更新 `EdgePresentation` 且视口平移期间暂停流动动画、拖出端口落空仅列兼容节点并自动连线、选区连接柄多源匹配、剪贴板令牌过期（`app.clipboard_expired`）与跨项目被拒（`app.clipboard_project_mismatch`）、系统文件拖入与 Escape 取消、整理画布与撤销、视口缩放平移期间 `WorkloadCounters::projection_runs == 0`。
- **完成条件**　`cargo test -p ui --test canvas_panel --locked` 全绿；对照 B1/B2/C7/C9 明暗原型帧核对视觉；在真实窗口运行 `cargo run -p ui --release --example canvas_bench -- --nodes 1000 --edges 3000 --bench --check-budget`，确认平移/缩放/拖动与全图适配 p95 ≤ 16.7 ms、p99 ≤ 33 ms、打开首帧 ≤ 500 ms、单命令投影 ≤ 2 ms、全选 ≤ 50 ms。

---

### UI-14 文档面板（C1–C3、C8、C10、C11）、打开方式与项目全文搜索替换

- **目的**　实现项目文档的富文本 / 原文 / 预览三态编辑（支持 `app` 全部 4 种文本编码、400 ms 自动保存、焦点重读、保存冲突与二次确认覆盖、文件扩展打开方式）以及项目全文搜索与可停止差异替换面板（⌘⇧F）。
- **前置**　波次 3c；真实持久化依赖 [app U5](app.md#u5-文档会话) 与 [app U10](app.md#u10-项目全文搜索与替换)。阅读 `master:apps/web/src/pages/workspace/panels/document/{index.vue,documentSession.ts,components/{extView,openWithDialog,workspaceSearch}.vue}` 与 `library/rich-text/src/contracts.rs`。对照原型帧：C1 `39:16243`/`39:22058`、C2 `39:16476`/`39:22193`、C3 `39:16801`/`39:22445`、C8 `41:28714`/`41:29913`、C10 `41:31146`/`41:31743`、C11 `41:31999`/`41:32315`。
- **文件**

| 路径 | 动作 | 说明 |
|---|---|---|
| `crates/ui/src/document/panel.rs` | 修改 | `DocumentPanel`（富文本/原文/预览三态共享缓冲、400 ms 自动保存、焦点重读、C3/C8 冲突与覆盖确认、C10/C11 提示、后台大纲提取、`open_with_dialog`） |
| `crates/ui/src/workspace/search.rs` | 修改 | `ProjectSearchPanel`（⌘⇧F：`search_project_text`、`replace_project_text`、`DiffState` 差异预览、可停止逐文件替换） |
| `crates/ui/locales/document.yml` | 修改 | 文档三态工具条、编码标签、冲突 C3/C8、通知 C10/C11、打开方式、项目全文搜索与替换词条 |
| `crates/ui/tests/document_and_search.rs` | 创建 | 三态共享缓冲切换、4 种编码显示与保存、> 20 MiB 或二进制被拒、`UnsupportedStructure` 自动回落原文、C3 四按钮与 C8 二次确认、外部修改自动重载/横幅、打开方式写 `documentExtensions`、全文搜索上限与取消、替换差异预览与中途停止 |

- **接口**

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocumentViewMode {
    RichText,
    Source,
    Preview,
}

pub struct DocumentPanel { }
impl DocumentPanel {
    pub fn open(
        path: app::WorkspacePath,
        app_state: gpui_kit::Entity<crate::state::AppState>,
        prefs: gpui_kit::Entity<crate::state::UiPreferences>,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> Self;
    pub fn flush_save(&mut self, cx: &mut gpui_kit::Context<Self>) -> gpui_kit::Task<Result<(), app::AppError>>;
    pub fn reveal_line_column(&mut self, line: usize, column: usize, cx: &mut gpui_kit::Context<Self>);
}

pub struct ProjectSearchPanel { }
```

- **步骤**
  1. 打开文档先校验非画布 `.json`，调用 `open_document(path)` 取得 `DocumentView`（`id`、`text`、`encoding: TextEncoding::{Utf8, Utf8Bom, Utf16Le, Utf16Be}`、`revision`）；若返回 `app.unsupported_text_encoding` 或 `workspace.file_too_large` 则展示明确错误状态且不改动原文件。
  2. 三态共享同一内存文本与 `FileRevision`：
     - 富文本（C1）：`RichTextEditor::open`，工具条含正文/标题 1–3、粗体、斜体、列表、链接、插入素材…；监听 `EditorEvent::{Changed, LinkActivated, ImageRequested, PasteRequested}`，图片经 `project_file_source` 校验后 `provide_image`，拒绝路径与远程 URL 显示占位符；收到 `EditError::UnsupportedStructure` 自动切到原文并弹一次性提示。
     - 原文（C2）：GPUI Kit `Editor`（启用 `syntect` Markdown 高亮、行号、换行开关、⌘F 查找替换、底部编码标签显示真实 `TextEncoding`）。
     - 预览：`TextViewState::markdown` 配合 `TextView::image_source` 与 `TextView::on_link_click`（走 `open_url`）。
  3. 400 ms 尾沿自动保存（受 `ui.document.autosave` 控制，默认开）、⌘S 手动保存（C10「已保存」提示仅在显式触发或恢复时提示，不刷屏）、窗口聚焦或标签恢复可见时对未脏标签复查磁盘变更（并发至多 2 个读取）。编辑停止 300 ms 后后台提取 Markdown 标题更新大纲。
  4. 冲突与外部变更：C3 对话框（「取消」「重新加载」「保存副本…」「覆盖…」）→「覆盖…」进 C8 二次 `AlertDialog` 确认；外部修改且未脏自动 `Reload` 并显示 C11「已载入磁盘版本」，已脏则显示顶部内联横幅「磁盘上的文件已修改」+「从磁盘重新载入」；`DocumentReloaded` 更新 `DocumentId`。
  5. 实现 `open_with_dialog`：读写设置键 `documentExtensions`，列出候选文件扩展（单选，默认勾选「对此类文件设为默认」），单一候选或已设默认直接打开。
  6. 实现 `ProjectSearchPanel`（⌘⇧F）：字面搜索框、区分大小写开关、替换框、「搜索」「取消」「预览替换」按钮。调用 `search_project_text`：展示按文件分组的复选框、「行:列」与片段，展示命中上限提示（1000 文件 / 1000 文件夹 / 20 MiB / 500 处）与前 5 条 `TextSearchReadError`；点击命中调用 `reveal_line_column` 跳转。「预览替换」以 GPUI Kit `DiffState` 呈现选中文件的 −/+ 差异（标注超上限文件不参与替换），确认后调用 `replace_project_text` 并提供「停止后续替换」按钮，报告每文件 `ReplaceFileOutcome`（已替换 / 内容不匹配 / 修订冲突 / 失败 / 未处理）。
- **注意事项与陷阱**
  - 切换富文本 / 原文 / 预览不触发落盘保存，但必须同步内存缓冲，不能丢失编辑。
  - `open_document` 原生支持 4 种 `TextEncoding`，绝不可把 UTF-16 文件误标为只读或不支持。
- **日志**　记录 `logging::debug!(action = "document.save" | "document.search" | "document.replace", encoding = ?enc, files_count)`，绝不记录搜索词、替换文本、文档正文或文件路径。
- **i18n**　填充 `crates/ui/locales/document.yml`：

| 键 | en | zh-CN | 复用的旧键 |
|---|---|---|---|
| `doc.mode.rich` | Rich text | 富文本 | 富文本 |
| `doc.mode.source` | Source | 原文 | 原文 |
| `doc.mode.preview` | Preview | 预览 | — |
| `doc.action.save` | Save | 保存 | 保存 |
| `doc.action.insert_asset` | Insert asset… | 插入素材… | — |
| `doc.status.saved` | Saved | 已保存 | — |
| `doc.status.disk_loaded` | Loaded version from disk | 磁盘版本已载入 | 载入磁盘版本 |
| `doc.conflict.title` | "%{name}" changed elsewhere | “%{name}”已在其他地方修改 | — |
| `doc.conflict.reload` | Reload | 重新加载 | 载入磁盘版本 |
| `doc.conflict.save_copy` | Save copy… | 保存副本… | 另存副本 |
| `doc.conflict.overwrite` | Overwrite… | 覆盖… | — |
| `doc.overwrite.title` | Overwrite "%{name}" on disk? | 覆盖“%{name}”的磁盘版本？ | — |
| `doc.overwrite.confirm` | Overwrite | 覆盖 | — |
| `doc.open_with.title` | Choose how to open | 选择打开方式 | 选择打开方式 |
| `doc.open_with.set_default` | Always use for this file type | 对此类文件设为默认 | 对此类文件设为默认 |
| `doc.search.title` | Workspace search | 工作区全文搜索 | 工作区全文搜索 |
| `doc.search.query_placeholder` | Search text (literal match) | 查找文本（字面匹配） | 查找文本（字面匹配） |
| `doc.search.case_sensitive` | Match case | 区分大小写 | 区分大小写 |
| `doc.search.replace_placeholder` | Replace with (empty to delete) | 替换为（留空表示删除） | 替换为（留空表示删除） |
| `doc.search.preview_replace` | Preview replace | 预览替换 | 预览替换 |
| `doc.search.confirm_replace` | Replace selected files | 确认替换勾选文件 | 确认替换勾选文件 |
| `doc.search.stop_replace` | Stop remaining | 停止后续替换 | 停止后续替换 |
| `doc.search.over_cap_excluded` | Matches in this file exceed the display limit and are excluded from replace. | 此文件的匹配超过本次展示限制，暂不参与替换。 | 此文件的匹配超过本次展示限制，暂不参与替换。 |

- **测试**　`crates/ui/tests/document_and_search.rs`：覆盖富文本/原文/预览共享缓冲切换、UTF-8 BOM 与 UTF-16 LE 往返保留编码、二进制/超 20 MiB 拒绝、C3 四按钮与 C8 二次确认、外部修改未脏自动载入（C11）与已脏横幅、远程图片在预览与富文本中渲染占位符、全文搜索取消返回部分结果、替换 `Diff` 预览与中途停止保留已完成文件。
- **完成条件**　`cargo test -p ui --test document_and_search --locked` 全绿；对照 C1/C2/C3/C8/C10/C11 明暗共 12 个原型帧核对视觉。

---

### UI-15a 会话转录模型（`TranscriptModel`）与百万字流式基准

- **目的**　实现面向 **100 万字会话 + 6000 字/秒流式渲染** 的核心数据与虚拟化模型 `TranscriptModel`：8 KB Markdown 块边界切段、尾段 `TextViewState::push_str` 与 `MessageScrollerState::remeasure_items`、每帧合并刷新缓冲、后台预解析 `splice` 保锚点、`window.rem_size()` 失效，以及 `chat_bench` 真实窗口基准。
- **前置**　波次 3c、`UI-P`；阅读 `master:apps/web/src/components/agent/{replyStream.ts,conversation/messageList.vue}`、`master:apps/web/src/components/messageMarkdown.vue`，以及 `gpui-component-0.12.0/src/message_scroller.rs`、`gpui-base-0.12.0/src/text/{state.rs,stream_fade.rs}`。
- **文件**

| 路径 | 动作 | 说明 |
|---|---|---|
| `crates/ui/src/agent/transcript.rs` | 修改 | `TranscriptModel`、`TranscriptRow`、`split_markdown_chunks`（8 KB 块边界不切代码围栏 + 链接定义前置）、帧合并流缓冲、尾段无高亮流式 + 封段单次 `syntect` 着色、`MessageScroller::with_bottom_fade` 装配、512 图自然尺寸缓存、后台预解析 `splice`、`rem_size` 失效 |
| `crates/ui/examples/chat_bench.rs` | 修改 | 接入真实 `TranscriptModel`、`MessageScroller` 与示例内最小独立 `InputState` 实体（不依赖波次 4b 的 `UI-15b`），驱动 100 万字流式（6000 字/秒 + 30 万字回复 + 10 万字思考 + 50 大工具卡）+ 滚动 + 按键到绘制基准 |
| `crates/ui/tests/agent_transcript.rs` | 创建 | 8 KB 切段边界（含代码围栏与引用链接）、百万字流式每帧只刷新 1 行工作量计数、输入框按键零通知会话实体、折叠思考卡不构建全文行、尾段流式禁用 `syntect` 且封段后切为带高亮渲染、打开百万字快照后台预解析 `splice` 不跳锚点、`rem_size` 变更触发 `remeasure` |

- **接口**

```rust
pub const MARKDOWN_CHUNK_BYTES: usize = 8 * 1024;
pub const TAIL_FOLLOW_THRESHOLD_PX: f32 = 48.0;
pub const IMAGE_SIZE_CACHE_CAPACITY: usize = 512;

pub enum TranscriptRow {
    Welcome,
    UserMessage { entry_id: gpui_kit::SharedString, view: app::UserMessageView, steered: bool, from_automation: bool },
    AssistantChunk { entry_id: gpui_kit::SharedString, chunk_ix: usize, text_view: gpui_kit::Entity<gpui_kit::base::text::TextViewState>, sealed: bool },
    ThinkingCard { entry_id: gpui_kit::SharedString, elapsed_tenths: u32, streaming: bool, expanded: bool, tail_preview: gpui_kit::SharedString, full_text: std::sync::Arc<str> },
    ThinkingExpandedChunk { entry_id: gpui_kit::SharedString, chunk_ix: usize, text_view: gpui_kit::Entity<gpui_kit::base::text::TextViewState> },
    ToolCall { entry_id: gpui_kit::SharedString, tool: app::ToolCallView, expanded: bool },
    BrowserTurn { turn_id: gpui_kit::SharedString, calls: Vec<app::ToolCallView> },
    CommandCall { entry_id: gpui_kit::SharedString, command: gpui_kit::SharedString, cwd: gpui_kit::SharedString, unsandboxed: bool, tail_lines: Vec<gpui_kit::SharedString>, total_lines: usize },
    Approval { id: app::ApprovalId, expired: bool },
    Question { id: app::QuestionId },
    PlanChecklist { checklist: app::Checklist },
    SubAgent { view: app::SubAgentView },
    StatusNotice { code: gpui_kit::SharedString, retryable: bool },
}

pub fn split_markdown_chunks(source: &str, max_bytes: usize) -> Vec<String>;

pub struct TranscriptModel { }
impl TranscriptModel {
    pub fn new(
        counters: std::sync::Arc<crate::perf::WorkloadCounters>,
        prefs: gpui_kit::Entity<crate::state::UiPreferences>,
        cx: &mut gpui_kit::Context<Self>,
    ) -> Self;
    pub fn load_snapshot_background(&mut self, snapshot: app::SessionSnapshot, cx: &mut gpui_kit::Context<Self>);
    pub fn push_stream_event(&mut self, event: app::AgentEvent, cx: &mut gpui_kit::Context<Self>);
    pub fn flush_frame(&mut self, cx: &mut gpui_kit::Context<Self>);
    pub fn toggle_thinking(&mut self, entry_id: &str, cx: &mut gpui_kit::Context<Self>);
    pub fn scroller(&self) -> &gpui_kit::Entity<gpui_kit::component::message_scroller::MessageScrollerState>;
    pub fn unread_while_scrolled_up(&self) -> usize;
    pub fn jump_to_latest(&mut self, cx: &mut gpui_kit::Context<Self>);
}
```

- **步骤**
  1. 实现纯函数 `split_markdown_chunks(source, 8192)`：扫描 Markdown 顶层块边界（空行、标题、列表、表格），跟踪围栏状态（```` ``` ```` / `~~~`）确保绝不在代码围栏内部切开；提取文档内全部引用式链接定义（`[id]: url`）并前置到每个分块；验证分片 `push_str` 与整段 `markdown` 渲染结果一致。
  2. 实现帧合并缓冲：`push_stream_event` 把 `Text` / `Thinking` / `CommandOutput` 增量写入待刷新缓冲，通过 `cx.on_next_frame` 或定时每帧最多 `flush_frame` 一次：
     - 助手文本：追加到当前未封段尾块的 `TextViewState::push_str`（尾段渲染使用 `gpui_kit::base::text::TextView::new(&state).code_block_highlighter(|_| Vec::new()).motion(TextViewMotion::default().with_stream_fade(Duration::from_millis(280)).with_stream_fade_stagger(Duration::from_millis(10)))`，`cx.reduce_motion()` 开启时自动关闭淡入）；若该块超过 `MARKDOWN_CHUNK_BYTES` 且到达块边界，将其标记 `sealed = true` 并用 `MessageScrollerState::append(1, cx)` 新增下一尾块；仅对变化的单行调用 `remeasure_items(last..last + 1, cx)`，已封段行永不重排。
     - 思考增量：流式期间只更新 `elapsed_tenths` 与末 3 行纯文本预览，不创建 `TextViewState`；思考结束或正文/工具开始时自动折叠；仅在用户调用 `toggle_thinking` 展开时后台切段并用 `splice` 插入 `ThinkingExpandedChunk` 行，折叠时移除。
     - 命令输出：行内环形缓冲只保留末 200 行，完整行列表按只追加分块存内存供侧拉面板虚拟列表读取。
  3. 后台预解析与锚点保持：`load_snapshot_background` 收到 100 万字 `SessionSnapshot` 时，优先在后台解析末尾 1 屏（约 15 行）立即渲染呈现（≤ 300 ms），剩余历史行在后台切段解析完成后通过 `MessageScrollerState::splice(0..0, prefix_count, cx)` 插入，保持当前滚动锚点与可视内容零跳动。
  4. 代码块高亮、底部渐隐与图片尺寸缓存：活跃流式尾段（`sealed == false`）通过 `gpui_kit::base::text::TextView::code_block_highlighter(|_| Vec::new())` 跳过 `syntect`，消除 6000 字/秒流式期间每帧重复着色开销；一旦块封段（`sealed == true`）或流式结束，切回 `gpui_kit::component::text::TextView::new(&state)` 复用 `gpui-component` 自动安装的 `syntect` 后端（`gpui-base` 在 `CodeBlock` 上按块缓存高亮样式，每个 ≤ 8 KB 块至多着色一次，无需新增第三方依赖）。滚动容器挂载 `MessageScroller::with_bottom_fade(colors.surface.panel)` 柔和衔接输入框边界。`TextView::image_source` 拒绝未授权远程 URI（输出占位符），缓存最近 512 张图自然尺寸预留高度防回流，流式未闭合图片保持惰性不加载。
  5. 订阅 `UiPreferences::rem_revision`：`ui.fontScale` 变化时遍历可见/已建 `TextViewState::invalidate_inline_layout` 并调用 `MessageScrollerState::remeasure(cx)`。
  6. 接入 `crates/ui/examples/chat_bench.rs`（配合最小独立 `InputState` 输入实体）运行百万字流式 + 滚动 + 独立输入框按键延迟基准并断言预算。
- **注意事项与陷阱**
  - `TranscriptModel` 绝不持有输入框状态；流式 `flush_frame` 只通知 `TranscriptModel`，绝不通知 `Composer` 实体。
  - `MessageScrollerState::is_scrolled_up()` 为真（距底 > 48 px）时停止尾随并累计 `unread_while_scrolled_up`；发送新消息或点击「回到最新」调用 `scroll_to_end`。
- **日志**　每帧刷新记 `logging::trace!(flushed_bytes, remeasured_rows, "transcript frame flushed")`；打开大会话首屏完成记 `logging::debug!(total_chars, first_paint_ms, "session transcript loaded")`，不记消息内容。
- **i18n**　本任务为纯转录模型，所有卡片与按钮文案归 `UI-15b` 的 `agent.yml`。
- **测试**　`crates/ui/tests/agent_transcript.rs`：加载 `UI-P` 百万字夹具，断言：
  - `split_markdown_chunks` 不切开代码围栏且保留引用链接；
  - 模拟 6000 字/秒流式推送 120 帧：`transcript_rows_remeasured <= transcript_flushes`（每帧至多刷新 1 行）、`composer_notifies == 0`；
  - 10 万字思考卡折叠态零 `TextViewState` 构造，展开后正确插入虚拟化块；
  - 加载百万字快照首屏行在 < 300 ms 内就绪，`splice` 历史后可视末行锚点不变；
  - 修改 `ui.fontScale` 触发 `remeasure`。
- **完成条件**　`cargo test -p ui --test agent_transcript --locked` 全绿；真实窗口运行 `cargo run -p ui --release --example chat_bench -- --chars 1000000 --rate 6000 --bench --check-budget`，确认流式帧耗时 p95 ≤ 16.7 ms、输入框按键到绘制 p95 ≤ 16.7 ms、打开到末屏可见 ≤ 300 ms、滚动 p95 ≤ 16.7 ms。

---

### UI-16 全局素材库与图像查看器（C4、C5、C7、C9）

- **目的**　实现主页全局素材库（C4：文件夹树、类型筛选计数、虚拟网格、多选序号、详情栏、导入与管理）、全屏图像查看器（C5）、「保存到素材库」对话框，以及向画布拖入（C7）与添加提示（C9）的完整素材闭环。
- **前置**　波次 3c；真实持久化依赖 [app U7](app.md#u7-全局素材库与画布素材互转)。阅读 `master:apps/web/src/pages/home/pages/assets/index.vue` 与 `master:apps/web/src/pages/workspace/panels/canvas/components/{assetLibrary,assetBrowser}.vue`。对照原型帧：C4 `39:17051`/`39:22712`、C5 `39:17346`/`39:22876`、C7 `39:19456`/`39:23245`、C9 `41:30805`/`41:31402`。
- **文件**

| 路径 | 动作 | 说明 |
|---|---|---|
| `crates/ui/src/home/assets.rs` | 修改 | `AssetLibraryView`（C4 完整页、左栏紧凑素材浏览器复用视图、多选序号模式、「保存到素材库」对话框） |
| `crates/ui/src/home/asset_viewer.rs` | 修改 | `open_image_viewer`（C5 全屏图像查看器）与 `open_video_viewer` 壳（`media` 接入前降级提示 +「在访达中显示」） |
| `crates/ui/locales/assets.yml` | 修改 | C4/C5/C6 占位、筛选计数、右键菜单、保存到素材库与永久删除确认词条 |
| `crates/ui/tests/assets.rs` | 创建 | 列表分页与 `workspace.stale_cursor` 重查、导入与取消、文件夹新建/重命名/移入自身被拒、删除确认与取消不调 `app`、C5 缩放/平移/←→/Escape、添加到画布与撤销 |

- **接口**

```rust
pub struct AssetLibraryView { }
impl AssetLibraryView {
    pub fn new_page(
        app_state: gpui_kit::Entity<crate::state::AppState>,
        prefs: gpui_kit::Entity<crate::state::UiPreferences>,
        thumbnails: gpui_kit::Entity<crate::canvas::node_card::ThumbnailCache>,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> Self;
    pub fn new_sidebar_browser(
        app_state: gpui_kit::Entity<crate::state::AppState>,
        prefs: gpui_kit::Entity<crate::state::UiPreferences>,
        thumbnails: gpui_kit::Entity<crate::canvas::node_card::ThumbnailCache>,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> Self;
}

pub fn open_image_viewer(
    items: Vec<app::AssetFileSource>,
    initial_ix: usize,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
);

pub fn open_save_to_assets_dialog(
    canvas: app::CanvasId,
    nodes: Vec<app::NodeId>,
    app_state: gpui_kit::Entity<crate::state::AppState>,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
);
```

- **步骤**
  1. C4 三列布局（`h_flex().items_stretch().size_full()`）：左列文件夹树（默认展开遵循 `general.assetFoldersExpanded`）；中列工具条（「新建文件夹…」「导入素材…」多选 ≤ 100 MB 走 `import_assets`）、搜索、类型筛选 chips（全部 / 图像 / 视频 / 音频 / 文档 / 3D / 其他，附计数）、排序（`AssetSort::{ModifiedNewest, Name, Size}`）、面包屑与「n 项」、虚拟化网格（`Asset/GridItem` 复用 `ThumbnailCache` 仅请求可见 + 前后一屏）；右列详情栏（预览、「预览…」「添加到画布」、类型、尺寸、大小、来源、位置，底部提示「可将素材拖入已打开的画布」）。
  2. 分页与游标：有查询词时滚动到底自动续页 `list_assets`，遇到 `workspace.stale_cursor` 自动回到首页重查；无查询词时单目录最多返回 5000 项并显示截断提示。多选模式下网格项角标显示选择序号，底部显示「已选 n 项 / 取消 / 确定」。
  3. 右键菜单：预览、添加到画布（`add_asset_to_canvas(canvas, vec![asset], position)` → C9 通知带「撤销」）、移动到…、在访达中显示（`FileManager::reveal`）、重命名（`rename_asset`）、删除（`AlertDialog` 点名名称与「永久删除」/ 文件夹「含全部内容」，确认后 `delete_asset`，取消不调用 `app`）。
  4. C5 图像查看器：基于全屏 `Dialog`（经 `motion.rs` `Presence` 进退场、叠加 `colors.surface.scrim` 与 `Elevation::Popover` 控制条）呈现「1 / n」、关闭、← / → 切换、− / 百分比 / ＋ / 适配缩放、拖动平移、滚轮缩放、Escape 关闭并还焦点；C6 视频查看器在 `UI-22` 接入前展示「无法预览此视频」与「在访达中显示」。
  5. 实现 `open_save_to_assets_dialog`：文件名输入、多输出节点选择（经 `SaveToAssets::with_output_id` 传递）与目标文件夹树，提交调用 `save_selection_to_assets`。
- **注意事项与陷阱**
  - 缩略图离开可见 + 前后一屏立即从 `ThumbnailCache::mark_visible` 移除以取消队列解码。
  - 删除文件夹必须传 `recursive = true` 且确认文案明确写明「及其中的全部内容」。
- **日志**　记录 `logging::debug!(action = "assets.import" | "assets.delete" | "assets.add_to_canvas", count)`，不记录文件名或路径。
- **i18n**　填充 `crates/ui/locales/assets.yml`：

| 键 | en | zh-CN | 复用的旧键 |
|---|---|---|---|
| `assets.title` | Asset library | 素材库 | 素材库 |
| `assets.action.new_folder` | New folder… | 新建文件夹… | 新建文件夹 |
| `assets.action.import` | Import assets… | 导入素材… | 本地上传 |
| `assets.action.preview` | Preview… | 预览… | — |
| `assets.action.add_to_canvas` | Add to canvas | 添加到画布 | 插入到画布 |
| `assets.action.move_to` | Move to… | 移动到… | 移动到 |
| `assets.filter.all` | All | 全部 | 全部 |
| `assets.filter.image` | Images | 图像 | 图片 |
| `assets.filter.video` | Videos | 视频 | 视频 |
| `assets.filter.audio` | Audio | 音频 | 音频 |
| `assets.filter.document` | Documents | 文档 | 文档 |
| `assets.filter.model3d` | 3D | 3D | — |
| `assets.filter.other` | Other | 其他 | 其他 |
| `assets.detail.drag_hint` | Drag assets onto an open canvas | 可将素材拖入已打开的画布 | — |
| `assets.save_dialog.title` | Save to asset library | 保存到素材库 | 保存到素材库 |
| `assets.viewer.prev` | Previous | 上一项 | — |
| `assets.viewer.next` | Next | 下一项 | — |
| `assets.viewer.video_unavailable` | Video preview is unavailable. | 无法预览此视频。 | — |
| `assets.delete.title` | Permanently delete "%{name}"? | 永久删除“%{name}”？ | 确定删除文件“{0}”？此操作无法撤销。 |
| `assets.delete.folder_body` | This permanently deletes the folder and everything in it. | 这将永久删除该文件夹及其中的全部内容。 | 确定删除文件夹“{0}”及其全部内容？此操作无法撤销。 |

- **测试**　`crates/ui/tests/assets.rs`：覆盖导入与取消、新建与重命名文件夹、移入自身子树提示 `app.asset_move_into_self`、删除确认与取消不调 `delete_asset`、添加到画布弹 C9 并点击「撤销」、C5 查看器 ←/→/缩放/Escape 关闭归还焦点。
- **完成条件**　`cargo test -p ui --test assets --locked` 全绿；对照 C4/C5 明暗原型帧核对视觉。

---

### UI-17 画布运行编排、生成节点、费用确认与结果待核对（B3）

- **目的**　实现画布运行编排入口（整张画布 / 从此运行 / 仅此节点）、4 类生成节点视图（图像生成、视频生成、音频生成、文本生成）、引用序 `data.referenceOrder` 与 `{{ref N}}`、生成前报价标签与费用提醒弹窗（`ApprovalRequest::GenerationCost`）、图片/视频历史记录（20/页）以及结果待核对（B3）与复查恢复流。
- **前置**　波次 3c；真实运行与报价依赖 [app U8](app.md#u8-画布运行编排报价与费用确认)。阅读 `master:packages/nodeShared/src/{useNodeGeneration.ts,useNodeReferences.ts,components/mediaHistory.vue}`、`master:packages/nodes/{imageGenerationNode,videoGenerationNode,audioGenerationNode,textNode}/src/index.vue`、`master:apps/web/src/components/generationCostDialog.vue`。对照原型帧：B1 `34:14284`/`39:20219`、B3 `41:29511`/`41:30359`。
- **文件**

| 路径 | 动作 | 说明 |
|---|---|---|
| `crates/ui/src/canvas/nodes/generation.rs` | 修改 | 4 类生成节点视图（参数面板、引用卡拖拽与 `Alt+←/→`、`{{ref N}}` 与 `@` 引用菜单、报价标签、发送/停止/复查任务）、`open_media_history_dialog`（20/页 + 设为当前结果）、`open_generation_cost_dialog`（`ApprovalRequest::GenerationCost`）、B3 结果待核对与「AI 解释」错误通知 |
| `crates/ui/locales/canvas_nodes.yml` | 修改 | 增补生成节点参数、视频 6 模式与 `retake`、历史记录、估价标签、费用提醒弹窗、B3 结果待核对与 AI 解释词条（波次 4a 晚于 `UI-12` 的波次 3b，无并发冲突） |
| `crates/ui/tests/canvas_generation.rs` | 创建 | 三种 `RunScope` 运行与停止、环拒绝（`app.canvas_cycle`）、估价标签与加载禁用、费用提醒弹窗编辑阈值/不再提醒/取消/继续、B3 结果待核对点击「核对任务状态」调 `resume_generation`、历史记录翻页与切换当前结果、引用顺序调整 |

- **接口**

```rust
pub fn trigger_canvas_run(
    canvas: app::CanvasId,
    scope: app::RunScope,
    app_state: gpui_kit::Entity<crate::state::AppState>,
    cx: &mut gpui_kit::App,
);

pub fn open_generation_cost_dialog(
    approval_id: app::ApprovalId,
    canvas: app::CanvasId,
    node: app::NodeId,
    provider: String,
    total: f64,
    price: String,
    reminder: app::CostReminder,
    app_state: gpui_kit::Entity<crate::state::AppState>,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
);

pub fn open_media_history_dialog(
    canvas: app::CanvasId,
    node: app::NodeId,
    media_type: app::MediaType,
    app_state: gpui_kit::Entity<crate::state::AppState>,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
);
```

- **步骤**
  1. 接入运行入口：标题栏「运行」= `run_canvas(canvas, RunScope::All)`，选区工具条与节点右键「仅此节点」= `RunScope::Node(id)`、「从此运行」= `RunScope::Downstream(id)`；运行中「运行」变为「停止」调用 `TaskHandle::cancel()`。监听 `AppStateEvent::NodeRunBatchUpdated` 批量刷新 `CanvasProjection::apply_run_states`。
  2. 实现引用管理与提示词编辑器：显示上游引用卡（按 `ReferenceIndex::ordered_references` 排列），支持拖拽或 `Alt+←/→` 调整并写入 `data.referenceOrder`；提示词编辑器支持插入 `{{ref N}}` 芯片，输入 `@` 弹出三级菜单（参考引用 / 素材引用 / 全局素材库，选中节点或素材自动创建连线）；空引用提示 `app.node_input_missing`。
  3. 实现 4 类生成节点底部参数面板与模型选择（按媒体类型记忆上次选择）：
     - 图像生成：分辨率、比例、张数、动态规则表单、历史记录；
     - 视频生成：6 种生成模式（文生视频 / 单图参考 / 首尾帧必填 / 尾帧可选 / 首帧可选 / 混合参考，随连入引用自动切换）+ `retake` 片段重拍轨道（≤ 5 段、每段 4–30 秒）、时长、分辨率、比例、生成音频开关、历史记录；
     - 音频生成：语种（中文/英文）、采样率（8k–48k）、输出格式（wav/mp3/pcm/ogg_opus）；
     - 文本生成：文本模型与推理档位、流式写入 `assets/<id>/content.md`（无费用弹窗）。
  4. 报价标签与费用确认：参数或引用变更后防抖调用 `quote_generation(request, false)`，展示「正在估价…」「展示价」「无法计算价格」；提醒开启且估价加载中时禁用提交。收到 `ApprovalRequest::GenerationCost` 时弹出费用提醒对话框（预计费用、行内编辑提醒值 ≥ 0 写 `MediaProviderChange::SetCostReminder`、复选框「不再提醒此供应商」、「取消」回 `Deny`、「继续生成」回 `Approve`）。
  5. **B3 结果待核对与失败处理**：节点进入 `NodeRunState::ResultUnknown { task, error }` 时展示警示标签「结果待核对」与文案「供应商是否收到请求尚未确认。」，提供「核对任务状态」/「复查任务」按钮调用 `resume_generation(task)`；节点失败通知附「错误详情」与「AI 解释」（选用已配置文本模型解释错误）及「重试」。
  6. 实现图片与视频「历史记录」对话框：按 `assets/<id>` 每页 20 项展示缩略图与「当前结果」标签，点击「设为当前结果」更新节点输出。
- **注意事项与陷阱**
  - 同一供应商多个费用确认严格顺序弹窗，前一个确认修改 `CostReminder` 后先提交 `apply_media_provider_settings` 再应答 `answer_approval`。
  - 结果待核对状态绝不可自动重发生成请求，必须经用户显式点击「核对任务状态」走 `resume_generation`。
- **日志**　记录 `logging::info!(action = "canvas.run", scope = ?scope)`、`logging::debug!(action = "canvas.cost_approval", decision = "approve" | "deny")`，不记录提示词与模型密钥。
- **i18n**　增补 `crates/ui/locales/canvas_nodes.yml`：

| 键 | en | zh-CN | 复用的旧键 |
|---|---|---|---|
| `node.run.waiting` | Waiting | 等待 | — |
| `node.run.running` | Running | 运行中 | — |
| `node.run.generating_progress` | Generating %{done}/%{total} | 生成中 %{done}/%{total} | — |
| `node.run.result_unknown` | Needs check | 结果待核对 | — |
| `node.run.result_unknown_body` | It is not confirmed whether the provider received the request. | 供应商是否收到请求尚未确认。 | 上次生成结果未知，可能已接单或扣费；重新生成前请先核对供应商任务。 |
| `node.run.check_status` | Check task status | 核对任务状态 | 复查任务 |
| `node.run.stop` | Stop | 停止生成 | 停止生成 |
| `node.quote.loading` | Estimating… | 正在估价… | 正在估价… |
| `node.quote.unavailable` | Price unavailable | 无法计算价格 | 无法计算价格 |
| `node.cost.title` | %{provider} cost reminder | %{provider} 费用提醒 | {0} 费用提醒 |
| `node.cost.estimated` | Estimated cost for this generation | 本次生成预计费用 | 本次图片生成预计费用 |
| `node.cost.threshold` | Remind when estimate exceeds %{amount} | 单次报价超过 %{amount} 时提醒 | 单次报价超过 {0} 时提醒 |
| `node.cost.disable_provider` | Don't remind for this provider | 不再提醒此供应商 | 不再提醒此供应商 |
| `node.cost.continue` | Continue | 继续生成 | 继续生成 |
| `node.history.title` | Generation history | 历史记录 | 历史记录 |
| `node.history.current` | Current | 当前结果 | 当前结果 |
| `node.history.set_current` | Set as current | 设为当前结果 | 设为当前结果 |
| `node.error.ai_explain` | Explain with AI | AI 解释 | AI 解释 |

- **测试**　`crates/ui/tests/canvas_generation.rs`：用 `ScriptedMediaProvider` + `ScriptedTextProvider` 验证三种范围运行与取消、环报错 `app.canvas_cycle`、报价加载禁用与价格显示、超阈值触发费用确认弹窗（改阈值/不再提醒/拒绝取消节点与阻断下游/批准提交）、B3 结果待核对展示与点击「核对任务状态」调 `resume_generation`、历史记录切换当前结果。
- **完成条件**　`cargo test -p ui --test canvas_generation --locked` 全绿；对照 B1/B3 明暗原型帧核对视觉。

---

### UI-18 设置外壳、外观（D4）、通用、个性化、开发者与关于

- **目的**　实现整页设置外壳（侧栏返回 + 10 个分区导航）及外观（D4 含 `ui.fontScale` 实时缩放与预览）、通用（语言、通知、连线着色与动画、画布快捷键录制/手动填写、3 级节点菜单编辑器、默认打开方式）、个性化（Openflow 说明与本地记忆）、开发者与关于 6 个设置分区。
- **前置**　波次 3c；个性化读写依赖 [app U11](app.md#u11-个性化文档本地记忆与节点工具权限)。阅读 `master:apps/web/src/components/settings/panels/{general/*,personalization/*,developer/*,about/*}` 与 `master:apps/web/src/stores/settings.ts`。对照原型帧：D4 `39:18279`/`39:20508`。
- **文件**

| 路径 | 动作 | 说明 |
|---|---|---|
| `crates/ui/src/settings/shell_and_general.rs` | 修改 | `SettingsShell`、`AppearancePage`（D4）、`GeneralPage`（含 `ShortcutRecorder`、`NodeMenuEditor`、`DefaultOpenWithDialog`）、`PersonalizationPage`、`DeveloperPage`、`AboutPage` |
| `crates/ui/locales/settings_general.yml` | 修改 | 设置侧栏 10 分区标题、D4 外观、通用（含 22 个默认画布快捷键名与验证错误）、个性化、开发者与关于词条 |
| `crates/ui/tests/settings_general.rs` | 创建 | 侧栏切区零假加载、D4 外观切换与 `ui.fontScale` 实时更新 `rem`、恢复默认保留语言与启动动画、快捷键录制/冲突校验/手动模式、节点菜单 3 级编辑、个性化 20000 字修订冲突保留草稿与删除记忆确认、开发者遮罩与系统提示词占位符校验 |

- **接口**

```rust
pub struct SettingsShell { }
impl SettingsShell {
    pub fn new(
        initial_section: crate::shell::root::SettingsSection,
        app_state: gpui_kit::Entity<crate::state::AppState>,
        prefs: gpui_kit::Entity<crate::state::UiPreferences>,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> Self;
    pub fn select_section(&mut self, section: crate::shell::root::SettingsSection, cx: &mut gpui_kit::Context<Self>);
}
```

- **步骤**
  1. `SettingsShell`：左栏顶部「返回」`Button` + 标题「设置」+ 10 分区导航（通用、文字模型、媒体模型、外观、个性化、连接器、插件、开发者、日志与诊断、关于），右侧按分区渲染 `SettingPage` / `SettingGroup`（切换已就绪分区即时显示，不渲染假骨架）。
  2. **外观（D4）**：外观模式（系统 / 亮 / 暗，`ToggleGroup` 写 `["settings", "ui", "theme"]`）、视觉风格（Precision / Tactile，`["settings", "ui", "theme_style"]`）、配色（Graphite / Paper / Tide，`["settings", "ui", "theme_palette"]`）、强调色覆盖（6 预设色卡 + `#rrggbb` 校验，`["settings", "ui", "primaryColor"]`）、启动动画开关（`["settings", "ui", "startupAnimation"]`）、界面缩放滑块（85%–125%、步进 5%、`["settings", "ui", "fontScale"]`，基于 `style.font.size_md = 14 px` 即 11.9–17.5 px，经 `UiPreferences::set_font_scale` 实时改 `rem` 基准并在切换主题后自动保持）、「恢复界面默认设置」（重置外观但保留 `ui.language` 与 `ui.startupAnimation`），右侧实时缩小工作区预览（「Precision · Graphite · 暗」）。主题与明暗切换经 `theme::install` 单帧重涂（有意不加整窗色彩淡入过渡，详见 `ui.md`）。折叠设置分组与快捷键录制详情通过 `Transition`（180 ms `Easing::EaseOut`）驱动进度传给 `MotionReveal::new`。
  3. **通用**：
     - 语言（`ui.language` 即时切换）、Agent 通知开关（`general.agentNotificationsEnabled`）、素材库文件夹默认展开（`general.assetFoldersExpanded`）、连线动画开关（`general.canvasEdgeAnimationEnabled`）、连线高亮颜色（`general.canvasEdgeColorMode`：`none` / `theme` / `custom` + `general.canvasEdgeColor`）。
     - **画布快捷键**：模式切换（按键录制 / 手动填写）、恢复默认、两列网格（含只读手势行：触摸板缩放/双指滑动/鼠标中键平移）；录制模式屏蔽 IME 组合与长按重复，Escape/失焦取消，长按型只接受修饰键并在松开时提交，同手势类型冲突报错「与“X”重复，请换一个快捷键。」，写入 `general.canvasShortcuts.<action>`。
     - **节点菜单编辑**：至多 3 级级联列（一级/二级/三级），支持拖拽排序与进出分组、隐藏开关、≤ 40 字别名、新建分组、移除分组保留子项、恢复默认，写入 `general.nodeMenu`。
     - **默认打开方式**：对话框表格读写 `documentExtensions`，可清除为「自动选择 / 每次询问」，已卸载扩展标注「（不可用）」。
  4. **个性化**：
     - Openflow 说明（`personalization_document(PersonalizationDocument::Agents)`）：多行编辑 ≤ 20000 字、字符计数、未保存提示、「重新加载」（放弃修改确认）、「保存」（`save_personalization_document` 带 `PersonalizationRevision`，`app.conflict` 保留当前草稿并提示）。
     - 启用本地记忆开关（`personalization.memoryEnabled`，默认开）、「查看 / 编辑本地记忆」对话框（`PersonalizationDocument::Memory`，无内容显示「暂无本地记忆」）、「删除本地记忆」（`AlertDialog` 写明「将删除所有工作区共用的本地记忆，此操作无法撤销。Openflow 说明会保留。」，确认调 `delete_local_memory`，取消不调 `app`）。
  5. **开发者**：首次进入显示确认遮罩（确认后存 `ui.developer_unlocked`）；Agent 系统提示词（`agentSystemPrompt`，须校验保留 `{{tools}}`、`{{guidelines}}`、`{{environment}}` 占位符，附「恢复默认」）；日志级别；「打开数据目录」「打开日志目录」（`FileManager::reveal`）；重置首次欢迎状态（`helloCompleted`）；手动安装本地插件入口（接入 `UI-23` 前禁用说明）。
  6. **关于**：标志、版本号、Desktop 标签、「GitHub 仓库」外部 `Link`（走 `open_url`）、MIT License、「检查更新」（`.deb` 显示系统包管理器提示）、当前数据目录与「在访达中显示」。
- **注意事项与陷阱**
  - 「关于」里的 GitHub 仓库是外部 URL，使用 `Link`；设置页内所有切换与操作均用 `Button`。
  - 修订冲突（`app.conflict`）绝不可悄悄覆盖用户草稿，必须保留草稿并提供重新读取入口。
- **日志**　记录 `logging::debug!(section = ?section, "settings section opened")` 与 `logging::info!(action = "personalization.delete_memory")`；绝不记录系统提示词、说明或本地记忆正文。
- **i18n**　填充 `crates/ui/locales/settings_general.yml`：

| 键 | en | zh-CN | 复用的旧键 |
|---|---|---|---|
| `settings.title` | Settings | 设置 | 设置 |
| `settings.back` | Back | 返回 | 返回 |
| `settings.section.general` | General | 通用 | 通用设置 |
| `settings.section.text_models` | Text models | 文字模型 | 文本模型 |
| `settings.section.media_models` | Media models | 媒体模型 | 媒体模型 |
| `settings.section.appearance` | Appearance | 外观 | 外观模式 |
| `settings.section.personalization` | Personalization | 个性化 | 个性化 |
| `settings.section.connectors` | Connectors | 连接器 | MCP连接器 |
| `settings.section.plugins` | Plugins | 插件 | 插件 |
| `settings.section.developer` | Developer | 开发者 | 开发者选项 |
| `settings.section.logs` | Logs & diagnostics | 日志与诊断 | — |
| `settings.section.about` | About | 关于 | 关于 |
| `settings.appearance.mode` | Mode | 外观模式 | 外观模式 |
| `settings.appearance.style` | Style | 视觉风格 | — |
| `settings.appearance.palette` | Palette | 配色 | — |
| `settings.appearance.scale` | Interface scale | 界面缩放 | 界面缩放 |
| `settings.appearance.startup_anim` | Startup animation | 启动动画 | 启动动画 |
| `settings.appearance.preview` | Live preview | 实时预览 | — |
| `settings.appearance.reset` | Reset appearance | 恢复界面默认设置 | 恢复界面默认设置 |
| `settings.general.language` | Language | 语言 | 语言 |
| `settings.general.notifications` | Agent notifications | Agent 通知 | Agent 通知 |
| `settings.general.edge_color` | Connection highlight | 节点连线高亮颜色 | 节点连线高亮颜色 |
| `settings.general.shortcuts` | Canvas shortcuts | 画布快捷键 | 画布快捷键 |
| `settings.general.shortcut_conflict` | Conflicts with "%{other}". Choose another shortcut. | 与“%{other}”重复，请换一个快捷键。 | 与「X」重复，请换一个快捷键。 |
| `settings.general.node_menu` | Node menu | 节点菜单管理 | 节点菜单管理 |
| `settings.general.open_with` | Default handlers… | 默认打开方式… | 默认打开方式 |
| `settings.personalization.agents_title` | Openflow instructions | Openflow 说明 | — |
| `settings.personalization.memory_enabled` | Enable local memory | 启用本地记忆 | 启用本地记忆 |
| `settings.personalization.memory_empty` | No local memory yet | 暂无本地记忆 | 暂无本地记忆 |
| `settings.personalization.delete_memory_title` | Delete local memory? | 删除本地记忆？ | — |
| `settings.personalization.delete_memory_body` | This permanently deletes local memory shared across all workspaces. Openflow instructions will be kept. | 将删除所有工作区共用的本地记忆，此操作无法撤销。Openflow 说明会保留。 | 将删除所有工作区共用的本地记忆…此操作无法撤销。Openflow 说明会保留。 |
| `settings.developer.gate_title` | Enter developer options | 确认进入开发者选项 | 确认进入开发者选项 |
| `settings.developer.prompt_placeholder_err` | Must keep {{tools}}, {{guidelines}}, and {{environment}} placeholders. | 必须保留 {{tools}}、{{guidelines}} 与 {{environment}} 占位符。 | — |
| `settings.about.github` | GitHub repository | GitHub 仓库 | GitHub 仓库 |

- **测试**　`crates/ui/tests/settings_general.rs`：验证外观缩放 85%/125% 更新 `cx.theme().font_size`、恢复默认保留 `ui.language` 与 `ui.startupAnimation`、快捷键同手势冲突拦截与 IME 组合忽略、个性化修订冲突保留用户输入草稿、删除本地记忆取消不调 `delete_local_memory` 确认后调用、开发者系统提示词缺占位符拒保存、点击 GitHub 外链进入 `cx.opened_url()`。
- **完成条件**　`cargo test -p ui --test settings_general --locked` 全绿；对照 D4 `39:18279`/`39:20508` 核对明暗视觉。

---

### UI-19 文字与媒体模型设置（D1–D3、D10–D37）

- **目的**　实现设置「文字模型」与「媒体模型」两套完整页面与对话框（供应商切换 chips、模型表、详情栏、编辑/添加供应商与模型、获取模型列表成功/失败/取消、自定义请求头与思考档位、媒体余额刷新、费用提醒配置与旧 `.ts` 供应商确认删除）。
- **前置**　波次 3c；真实持久化与余额/模型发现依赖 [app U4](app.md#u4-供应商模型设置与余额查询)。阅读 `master:apps/web/src/components/settings/panels/{languageModel/*,mediaModel/*}`。对照原型帧：D1–D3、D10–D12、D14–D16、D24、D27、D33、D37（文字模型 13 屏）与 D13、D17–D23、D25–D26、D28–D32、D35–D36（媒体模型 17 屏；原型无 D34），暗/亮共 60 个帧。
- **文件**

| 路径 | 动作 | 说明 |
|---|---|---|
| `crates/ui/src/settings/models.rs` | 修改 | `TextModelsPage`、`EditTextProviderDialog`、`ModelDiscoveryDialog`、`EditTextModelDialog`、`MediaModelsPage`、`ConfigureMediaProviderDialog`、`CostReminderDialog`、`LegacyProvidersList` |
| `crates/ui/locales/settings_models.yml` | 修改 | D1–D37 全部标签、表头、校验错误、获取模型列表、余额、费用提醒与旧 `.ts` 删除确认词条 |
| `crates/ui/tests/settings_models.rs` | 创建 | 供应商增删改校验（ID/URL/请求头）、获取模型列表成功/失败（D10/D11）/取消、模型思考档位三模式、媒体按供应商与类型筛选、配置供应商与余额刷新、费用提醒保存、旧 `.ts` 输错文件名拒删/输对确认删除、修订冲突提示 |

- **接口**

```rust
pub struct TextModelsPage { }
pub struct MediaModelsPage { }
```

- **步骤**
  1. **文字模型页（D1、D12、D15、D27）**：顶部「n 个模型」、供应商切换 chips、「添加供应商…」「编辑供应商…」；虚拟化 `DataTable`（模型、供应商、上下文、最大输出、推理）；右侧详情栏（模型 ID、供应商、上下文窗口、最大输出、推理档位、「编辑模型…」）。
  2. **编辑/添加文字供应商对话框（D2、D10、D11、D33）**：Provider ID（正则 `^[A-Za-z0-9][A-Za-z0-9._-]*$`，大小写不敏感唯一）、显示名称、协议（`Protocol::{OpenAiCompletions, OpenAiResponses, AnthropicMessages}`）、Base URL（HTTP(S) 无凭据/查询/片段）、API 密钥（密码框，可显隐，留空保留已存值或用于无鉴权本地服务）、自定义请求头（名称 HTTP token 唯一、值 Latin-1 无控制字符）。「获取模型列表」调用 `discover_text_models(draft)`：按钮进入加载且支持取消；失败展示 D10 内联错误与「重试获取」；成功展示 D11「找到 n 个可用模型」虚拟表多选并「添加勾选的模型（n）」。删除供应商须二次 `AlertDialog`（「删除供应商“X”及其全部模型？」）。
  3. **编辑文字模型对话框（D3、D14、D24、D37）**：模型 ID（编辑时 readonly，手动添加时唯一必填）、显示名称、上下文窗口（正整数）、最大输出（正整数）、思考强度档位（继承目录 / 禁用 / 自定义 `off`–`max` 各档接口值，仅 `off` 允许空值）。保存调 `apply_text_provider_settings`，成功弹 D16「已保存模型设置」。
  4. **媒体模型页（D13、D17–D23、D25、D28–D31）**：供应商 chips（全部 + 各注册供应商）、媒体类型 chips（全部 / 图像 / 视频 / 音频）、「n 个模型」、模型表（模型、供应商、类型、状态 可用 / 待配置）、右侧详情栏（模型 ID、供应商、媒体类型、支持输入、连接状态、余额展示经 `media_balance(provider, false)` 与「刷新」`fresh = true`、「费用提醒…」「配置供应商…」）。
  5. **配置媒体供应商（D20、D26、D32、D35、D36）与费用提醒 / 旧 `.ts` 清单**：按 `ProviderDescriptor` 字段渲染密码框/配置项与说明「应用将使用此密钥连接 X。」；保存调 `apply_media_provider_settings(Configure)`，成功弹 D21/D31「已保存供应商设置」。费用提醒弹窗读写 `CostReminder`（启用开关 + 提醒值 ≥ 0，默认 true / 30）。旧 `.ts` 供应商只读清单列出文件名、供应商 ID、SHA-256、配置键，删除弹窗须用户输入完整文件名匹配后才启用「删除」（调 `MediaProviderChange::RemoveLegacy`）。
- **注意事项与陷阱**
  - 表单绝不可回显已存 API 密钥原文（`TextProviderEntry` / `MediaProviderEntry` 只提供 `has_api_key()`）；未改动密码框传 `api_key: None`，显式点击「清除密钥」传 `Some(String::new())`。
  - 每次修改均按值传入最新 `expected: SettingsRevision`，遇到 `app.conflict` 重新读取并提示用户确认后重试。
- **日志**　记录 `logging::debug!(action = "settings.text_provider.save" | "settings.media_provider.save" | "settings.discover_models" | "settings.media_balance")`，绝不记录 API Key、请求头值或 Base URL。
- **i18n**　填充 `crates/ui/locales/settings_models.yml`：

| 键 | en | zh-CN | 复用的旧键 |
|---|---|---|---|
| `models.count` | %{count} models | %{count} 个模型 | {0} 个模型 |
| `models.text.add_provider` | Add provider… | 添加供应商… | 添加供应商 |
| `models.text.edit_provider` | Edit provider… | 编辑供应商… | 编辑供应商 |
| `models.text.edit_model` | Edit model… | 编辑模型… | 编辑模型 |
| `models.text.fetch_models` | Fetch models | 获取模型列表 | 获取模型列表 |
| `models.text.retry_fetch` | Retry fetch | 重试获取 | — |
| `models.text.found_models` | Found %{count} available models | 找到 %{count} 个可用模型 | — |
| `models.text.saved` | Model settings saved | 已保存模型设置 | — |
| `models.text.err_id_exists` | Provider ID already exists. | Provider ID 已存在。 | Provider ID 已存在 |
| `models.text.err_model_dup` | Model ID cannot be empty or duplicated. | 模型 ID 不能为空或重复。 | 模型 ID 不能为空或重复 |
| `models.text.err_tokens` | Token limits must be positive integers or empty. | token 限制必须为正整数或留空。 | token 限制必须为正整数或留空 |
| `models.media.configure` | Configure provider… | 配置供应商… | — |
| `models.media.saved` | Provider settings saved | 已保存供应商设置 | — |
| `models.media.status_ready` | Ready | 可用 | — |
| `models.media.status_unconfigured` | Setup needed | 待配置 | — |
| `models.media.balance` | Balance | 余额 | 余额 |
| `models.media.cost_reminder` | Cost reminder… | 费用提醒… | 费用提醒 |
| `models.media.legacy_title` | Legacy .ts providers | 旧版 .ts 供应商 | — |
| `models.media.legacy_delete_hint` | Type "%{file}" to confirm deletion. | 输入“%{file}”以确认删除。 | — |
| `models.delete_provider.title` | Delete provider "%{name}" and its models? | 确定删除供应商“%{name}”及其全部模型？ | 确定删除此供应商及其模型？ |

- **测试**　`crates/ui/tests/settings_models.rs`：覆盖非法 URL/重复 ID/重复请求头拦截、获取模型列表成功（勾选添加）/ 失败（`providers.unauthorized` D10）/ 取消、编辑模型思考档位校验、媒体供应商按类型筛选与配置后状态从未配置变为可用、余额刷新缓存与 `fresh`、旧 `.ts` 文件名不匹配禁用删除与匹配后删除、修订冲突 `app.conflict` 处理。
- **完成条件**　`cargo test -p ui --test settings_models --locked` 全绿；逐一抽核 D1–D3、D10–D37 明暗关键原型帧视觉。

---

### UI-20 连接器设置（D5、D9）与授权审批卡

- **目的**　实现设置「连接器」分区（D5 MCP 服务器表、连接详情、A2A 团队连接/断开；D9 添加 MCP 服务器含快速创建、JSON 导入、`.dxt`/`.mcpb` 导入与测试连接）以及连接器 5 类 `ApprovalRequest` 的明确授权弹窗。
- **前置**　波次 3c；MCP 测试/MCPB/A2A 运行操作随 [`issues/app-connectors-integration.md`](../../../issues/app-connectors-integration.md) 合入，合入前已实现的 `connector_settings()` / `apply_connector_command` / `ImportMcpServers` / 审批走真实实现；页面只读取 `ConnectorSettingsSnapshot::view()` 并通过类型化 `ConnectorSettingsCommand` 修改，不组装私有 JSON，其余操作遇到 `app.connector_operation_unavailable` 呈现清晰不可用说明。阅读 `master:apps/web/src/components/settings/panels/pluginMarket/mcpServers.vue`、`master:apps/web/src/components/settings/panels/pluginMarket/mcpImportForm.vue` 与 `docs/migration/modules/connectors.md`。对照原型帧：D5 `39:18626`/`39:23959`、D9 `39:19864`/`39:24446`。
- **文件**

| 路径 | 动作 | 说明 |
|---|---|---|
| `crates/ui/src/settings/connectors.rs` | 修改 | `ConnectorsPage`（D5）、`AddMcpServerDialog`（D9 快速/JSON/MCPB 三模式）、`ConnectorDetailSheet`、`A2aTeamDialog`、`render_connector_approval_dialog` |
| `crates/ui/locales/settings_connectors.yml` | 修改 | D5/D9 MCP、A2A 与连接器五种授权审批提示词条 |
| `crates/ui/tests/settings_connectors.rs` | 创建 | MCP 增删改与修订冲突、D9 表单校验、删除二次确认、连接器 5 类 `ApprovalRequest` 展示摘要并强调不覆盖外部可执行文件变化、`app.connector_operation_unavailable` 降级提示 |

- **接口**

```rust
pub struct ConnectorsPage { }

pub fn open_connector_approval_dialog(
    approval: app::PendingApproval,
    app_state: gpui_kit::Entity<crate::state::AppState>,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
);
```

- **步骤**
  1. D5 页面上半部分为 MCP 服务器 `DataTable`（名称、类型 stdio / Streamable HTTP / SSE、状态 运行中 / 已停止 / 连接失败、启停开关、查看连接详情…、删除二次确认）+「添加连接器…」按钮；下半部分为 A2A 团队列表（名称、地址、在线标签、「断开连接」）+「连接团队…」。
  2. D9 添加 MCP 服务器对话框支持三页签：快速创建（名称 ≤ 100、传输方式、命令与每行一个参数或 HTTP(S) URL、工作目录、环境变量/请求头键值对、「测试连接」调 `start_connector_operation`、提示「保存后在下一轮 Agent 对话生效」）、从 JSON 导入（≤ 1 MB）、导入 DXT/MCPB 包（≤ 50 MB）。
  3. 连接详情侧拉面板显示已发现工具列表、最近错误与当前 `connector_grants` 授权摘要。
  4. `open_connector_approval_dialog` 处理 `ApprovalRequest::{ProcessLaunch, NonLoopbackHttp, BundleInstall, BundleRemoval, RuntimeProbe}`，展示 `ApprovalDigest` 摘要并明确提示「授权绑定当前配置摘要，不覆盖外部可执行文件内容的变化」；按批准范围提交 `answer_approval`。
- **注意事项与陷阱**
  - 不实现“Openflow 作为 MCP 服务器”或入站 A2A 设置面板。
  - 删除 MCP 服务器必须经 `AlertDialog` 点名服务器名称，取消不调 `apply_connector_command`。
- **日志**　记录 `logging::debug!(action = "connectors.save" | "connectors.test" | "connectors.approval")`，不记录请求头、环境变量、URL 或访问令牌。
- **i18n**　填充 `crates/ui/locales/settings_connectors.yml`：

| 键 | en | zh-CN | 复用的旧键 |
|---|---|---|---|
| `connectors.mcp.title` | MCP servers | MCP 服务器 | MCP连接器 |
| `connectors.mcp.add` | Add connector… | 添加连接器… | — |
| `connectors.mcp.detail` | View details… | 查看连接详情… | — |
| `connectors.mcp.test` | Test connection | 测试连接 | 测试连接 |
| `connectors.mcp.next_turn_hint` | Takes effect on the next Agent turn. | 保存后在下一轮 Agent 对话生效。 | 保存后在下一轮 Agent 对话生效 |
| `connectors.mcp.delete_title` | Delete MCP server "%{name}"? | 确定删除“%{name}”？ | 确定删除"X"吗？ |
| `connectors.a2a.title` | A2A teams | A2A 团队 | — |
| `connectors.a2a.connect` | Connect team… | 连接团队… | — |
| `connectors.a2a.disconnect` | Disconnect | 断开连接 | — |
| `connectors.approval.binary_caveat` | Approval covers this configuration digest only and does not cover later changes to external executables. | 此授权仅覆盖当前配置摘要，不覆盖外部可执行文件后续内容变化。 | — |

- **测试**　`crates/ui/tests/settings_connectors.rs`：覆盖添加/编辑/删除 MCP 服务器、修订冲突提示、删除取消不调用 `app`、五类连接器审批展示与决定回传、未装配操作返回 `app.connector_operation_unavailable` 显示可读提示。
- **完成条件**　`cargo test -p ui --test settings_connectors --locked` 全绿；对照 D5 `39:18626`/`39:23959` 与 D9 `39:19864`/`39:24446` 核对明暗视觉。

---

### UI-21 日志与诊断设置（D6–D8）

- **目的**　实现设置「日志与诊断」分区（D6 时间范围/级别/搜索过滤与虚拟化 `DataTable`、行展开结构化字段；D7 导出诊断包对话框与取消；D8 导出完成对话框与「在访达中显示」），并保证所有 SQLite 查询在后台线程执行、绝不阻塞 UI 线程。
- **前置**　波次 3c；阅读 `crates/logging/src/handle.rs` 与 `docs/migration/modules/logging.md`。对照原型帧：D6 `39:19021`/`39:24055`、D7 `39:19286`/`39:24174`、D8 `39:19732`/`39:24316`。
- **文件**

| 路径 | 动作 | 说明 |
|---|---|---|
| `crates/ui/src/settings/logs.rs` | 修改 | `LogsDiagnosticsPage`（D6）、`ExportDiagnosticsDialog`（D7）、`ExportCompleteDialog`（D8） |
| `crates/ui/locales/settings_logs.yml` | 修改 | D6–D8 时间范围、级别、表头、导出说明、日志不可用空态词条 |
| `crates/ui/tests/settings_logs.rs` | 创建 | 后台分页查询与筛选防抖、行展开结构化字段、导出诊断包与中途取消、D8 在访达中显示、`app.logging_unavailable` 空态 |

- **接口**

```rust
pub struct LogsDiagnosticsPage { }
```

- **步骤**
  1. 检查 `app_state.handle().logs().handle()`：为 `None`（`app.logging_unavailable`）时呈现空状态与降级原因；存在时在后台线程调用 `LogHandle::query(LogQuery)` 分页读取，并订阅 `LogHandle::subscribe()` 接收实时增量（按帧合并）。
  2. D6 筛选栏：时间范围（最近 15 分钟 / 30 分钟 / 1 小时 / 24 小时 / 7 天）、级别（全部 / 错误 / 警告 / 信息 / 调试）、搜索框（200 ms 防抖）、「导出诊断包…」。虚拟化 `DataTable` 列：时间（等宽数字）、级别（语义 `Tag`）、来源（target）、事件消息；点击行经 `motion.rs` `MotionReveal` 展开结构化字段表。
  3. D7 导出对话框：导出范围（按时间范围 / 全部）、时间范围选择、说明「诊断包将保存在 Openflow 日志目录的 exports 文件夹。」「取消」「导出」。导出经 `cx.background_spawn` 调用 `LogHandle::export_diagnostics(range, &|| cancel_flag.load(Ordering::Relaxed))`，任务登记进度并随时可取消。
  4. D8 完成对话框：显示导出文件名（如 `openflow-diagnostics-*.zip`）、「完成」「在访达中显示」（`FileManager::reveal`）。
- **注意事项与陷阱**
  - `LogHandle::query` 与 `LogHandle::export_diagnostics` 是同步 SQLite/IO 调用，绝不可在 GPUI 前台线程调用。
  - 搜索或切换时间范围时递增请求序号，丢弃晚到的旧查询结果。
- **日志**　导出开始与完成记 `logging::debug!(action = "logs.export", cancelled)`，不记录导出文件完整路径或搜索词。
- **i18n**　填充 `crates/ui/locales/settings_logs.yml`：

| 键 | en | zh-CN | 复用的旧键 |
|---|---|---|---|
| `logs.range.15m` | Last 15 minutes | 最近 15 分钟 | — |
| `logs.range.30m` | Last 30 minutes | 最近 30 分钟 | — |
| `logs.range.1h` | Last 1 hour | 最近 1 小时 | — |
| `logs.range.24h` | Last 24 hours | 最近 24 小时 | — |
| `logs.range.7d` | Last 7 days | 最近 7 天 | — |
| `logs.level.all` | All levels | 全部级别 | — |
| `logs.search.placeholder` | Search logs | 搜索日志 | — |
| `logs.export.button` | Export diagnostics… | 导出诊断包… | — |
| `logs.export.title` | Export diagnostics | 导出诊断包 | — |
| `logs.export.hint` | The bundle will be saved in the exports folder inside the Openflow log directory. | 诊断包将保存在 Openflow 日志目录的 exports 文件夹。 | — |
| `logs.export.done_title` | Diagnostics exported | 诊断包已导出 | — |
| `logs.export.done` | Done | 完成 | — |
| `logs.unavailable.title` | Logging is unavailable | 日志暂不可用 | — |

- **测试**　`crates/ui/tests/settings_logs.rs`：写入真实临时日志记录，验证时间/级别/关键字筛选、行展开字段、导出生成 zip 后打开 D8 并点「在访达中显示」触发 `RecordingPlatformPorts`、取消导出不弹 D8、以及 `app.logging_unavailable` 空态。
- **完成条件**　`cargo test -p ui --test settings_logs --locked` 全绿；对照 D6/D7/D8 明暗 6 个原型帧核对视觉。

---

### UI-15b AI 助手完整视图（卡片、输入框、历史与自动化）

- **目的**　在 `UI-15a` 的百万字高性能 `TranscriptModel` 之上，构建工作区右侧完整「AI 助手」面板：头部与子 Agent / 节点工具控制、目标栏 / 自动化状态条 / 排队面板 / 计划评审卡、全部消息卡片、全功能输入框（`@` 三来源提及、`/` 命令与技能、附件与长粘贴转文件、Enter 排队 / ⌘Enter 引导、模型与推理弹层、上下文用量环）、历史对话与自动化三视图侧拉面板。
- **前置**　`UI-15a` 及 [app U2](app.md#u2-同步待处理读取与进度事件合并)、[U3](app.md#u3-会话管理技能自动化与引用候选)、[U4](app.md#u4-供应商模型设置与余额查询)、[U11](app.md#u11-个性化文档本地记忆与节点工具权限)。阅读 `master:apps/web/src/components/agent/**`、`master:apps/web/src/components/modelPopover.vue`、`master:packages/nodes/trumanMap/src/agentConversation/agentQuestionCard.vue`。对照原型帧：B1 `34:14284`/`39:20219`、B3 `41:29511`/`41:30359`。
- **文件**

| 路径 | 动作 | 说明 |
|---|---|---|
| `crates/ui/src/agent/panel.rs` | 修改 | `AgentPanel` 壳、头部（双击/Enter 内联重命名 1–80 字、长思考标签、子 Agent 弹层与返回父 Agent、节点工具控制对话框 `agentNodeTools`、⋯ 菜单）、目标栏、自动化状态条、排队面板、计划评审卡 |
| `crates/ui/src/agent/cards.rs` | 修改 | 全部转录行渲染：空态欢迎卡、用户气泡与操作、助手 Markdown 块、思考卡（微光末 3 行 + 折叠展开）、工具卡（专用卡 + 浏览器回合面板 + ≤ 16 KB JSON / > 16 KB 纯文本）、命令卡 + 完整输出虚拟列表侧拉面板、补丁审批卡（`DiffState` > 3 文件或 > 500 行默认折叠）、多字段提问卡、计划清单、子 Agent 卡 |
| `crates/ui/src/agent/composer.rs` | 修改 | 独立 `Composer` 实体（流式期间不被通知）：顶部拖柄调高（44 px 至半屏，↑/↓ 16 px）、`@` 三来源提及菜单（`mention_candidates` / `resolve_mention`，180 ms 防抖、多输出多选、最多 20）、`/` 命令与技能菜单（规范化 `／`/`、`）、附件与 > 2000 字 / 30 行粘贴转 `粘贴文本.txt`（可还原）、Enter 排队 / ⌘Enter 引导、模型与推理弹层、上下文用量环形指示（75% 警示 / 90% 危险） |
| `crates/ui/src/agent/history_and_auto.rs` | 修改 | 历史对话侧拉面板（按天分组、只读旧会话、重命名/分支/删除与最后会话保护 `app.last_session`）与自动化三视图侧拉面板（列表 / 新建编辑 / 运行记录与结果定位高亮） |
| `crates/ui/locales/agent.yml` | 修改 | AI 助手全套词条（头部、目标、自动化、排队、计划评审、审批/提问/工具/思考卡、提及/技能/附件、历史对话、节点工具控制） |
| `crates/ui/tests/agent_panel.rs` | 创建 | 完整流式与停止、排队（Enter）与引导（⌘Enter）及编辑撤回、IME 组合期间 Enter 不发送（`TestInput`）、`/` 命令与 `@` 三来源多输出提及、> 2000 字粘贴转附件与还原、命令与补丁审批三种答复与失效态及无沙箱醒目标示、多字段提问表单与跳过、计划评审三按钮、只读旧会话、删除最后会话禁用与 `app.last_session`、自动化增删改与删除确认 |

- **接口**

```rust
pub struct AgentPanel { }
impl AgentPanel {
    pub fn new(
        app_state: gpui_kit::Entity<crate::state::AppState>,
        prefs: gpui_kit::Entity<crate::state::UiPreferences>,
        counters: std::sync::Arc<crate::perf::WorkloadCounters>,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> Self;
    pub fn open_history_sheet(&mut self, window: &mut gpui_kit::Window, cx: &mut gpui_kit::Context<Self>);
    pub fn insert_skill_command(&mut self, skill_name: &str, window: &mut gpui_kit::Window, cx: &mut gpui_kit::Context<Self>);
    pub fn jump_to_approval(&mut self, approval_id: &app::ApprovalId, cx: &mut gpui_kit::Context<Self>);
}
```

- **步骤**
  1. `AgentPanel` 维护项目内多活动会话视图缓存（切走保留流式订阅，项目切换自动停止并清理），遵循纵向栈布局：头部 → `MessageScroller`（`flex_1().min_h_0()`）→ 压缩状态条 → 目标栏 → 自动化状态条 → 排队面板 → 计划评审卡（等待 `exit_plan_mode` 时替换输入框）→ 独立 `Composer` 实体。
  2. 头部实现双击/Enter 内联重命名（1–80 字，IME 安全；新会话首条发送自动截取前 80 字命名）、子 Agent 弹层（切入子会话显示「返回父 Agent」）、节点工具控制对话框（读写 `agentNodeTools`：3 开关 + 每类 ≤ 100 额外工具名校验 `^[a-z][a-zA-Z0-9]{0,63}$` 自动去 `node:`）与 ⋯ 菜单（新对话、分支、压缩、历史、自动化、在访达中显示）。
  3. 卡片渲染（`cards.rs`）：
     - 思考卡：流式自动展开并计时 1 位小数秒 + `ShimmerText` 末 3 行（思考结束或 `cx.reduce_motion()` 时立即停止为静态次要文字），结束自动折叠，点击展开经 `Transition`（180 ms `Easing::EaseOut`）驱动 `MotionReveal::new` 展开并按需构建虚拟化块；首字返回前显示 `Keyframes` 三点脉冲（首字到达或取消立即销毁）；
     - 工具调用卡：画布工具渲染可点击定位的节点 chip；单回合浏览器工具合并为单一浏览器面板；原始参数/结果经 `MotionReveal` 展开，≤ 16 KB 高亮 JSON（默认 20 行 / 4 KB），> 16 KB 纯文本滚动视图 + 复制；
     - 命令卡：不带沙箱时以醒目 `Alert`/警示色标示，卡内保留末 200 行，「查看全部输出」以 `Presence` + `Elevation::Popover` 打开 `Sheet` 虚拟列表；
     - 补丁审批卡：使用 `DiffState` 渲染，> 3 文件或 > 500 行调用 `set_file_collapsed` 默认折叠并设置 `with_syntax_max_line_length`；仅提供「拒绝」「中止」「批准」（无「全部同意」），失效变灰标「已失效」；
     - 提问卡：支持多字段表单（radio / checkbox / select / number / switch / textarea / input，≤ 8000 字）必填校验与「跳过」；
     - B3 结果待核对工具卡展示「请求可能已提交。请先核对供应商的任务状态。」与「核对任务状态」（`resume_generation`）。
  4. 独立 `Composer` 实体：
     - 输入框与 `TranscriptModel` 完全解耦，采用 `AppTheme::shadow(Elevation::Control)`（Tactile 已自动包含内高光），流式期间 `WorkloadCounters::composer_notifies == 0`；
     - `@` 菜单调用 `mention_candidates`（当前画布 / 其他画布 / 全局素材），180 ms 防抖搜索、虚拟化列表（`Presence` + `Elevation::Popover`）、分页「加载更多」、多输出节点多选「插入引用」后调 `resolve_mention` 插入芯片（最多 20 个，点击芯片预览文本截断 12000 字）；
     - `/` 菜单自动规范化全角 `／` 和 `、`：内置 `/plan`、`/goal`、`/compact`、`/automations`、`/timer` 与 `/skill:<name>`；
     - 附件 ≤ 100 MB、文本 ≤ 400 KB、最多 20 个，粘贴 > 2000 字或 > 30 行自动转为 `粘贴文本.txt`（≤ 100000 字）并可还原；
     - 运行中 Enter 发送纯文字排队（`DeliveryMode::FollowUp`），⌘Enter 引导（`DeliveryMode::Steer`），禁止带附件/提及并提示；空闲时 ↑ 编辑上一条消息；IME 组合期间拦截 Enter/Esc/方向键交给输入法；
     - 底栏模型与推理弹层使用 GPUI Kit `List`（`ListState::searchable(true)` 按供应商分组可搜索，切换模型重置非法档位）、上下文用量环（75% 警示、90% 危险，悬停明细）以及响应式读取 `AppState::is_asr_ready()` 的语音输入麦克风按钮（ASR 未就绪自动隐藏，无需波次 5 修改本文件）。
  5. 历史对话与自动化侧拉面板：均经 `Presence` + `Elevation::Popover` 进退场；历史按今天/昨天/更早分组，旧 `master` 会话标「只读」并打开显示 `agent.session_invalid`，删除调 `delete_agent_session`（仅剩 1 个会话隐藏/禁用并兜底 `app.last_session`）；自动化覆盖列表/编辑（频率、时区、运行位置、模型、全部校验）/运行记录三视图，结果或审批跳转定位到目标消息时触发一次 600 ms `Keyframes` 高亮闪烁（`reduced_motion` 下改为静态强调边框）。
- **注意事项与陷阱**
  - 审批卡与提问卡始终以 `pending_approval(id)` / `pending_question(id)` 为准，不可依赖本地缓存假定请求仍有效；迟到提交收到 `agent.approval_invalid` 立即切换已失效态。
  - 删除消息与编辑重发在运行中禁止；编辑重发必须等服务端确认后再截断并替换本地后续转录。
- **日志**　记录 `logging::debug!(action = "agent.send" | "agent.steer" | "agent.stop" | "agent.approval" | "agent.delete_session")`（带 `session_id` / `task_id` span），绝不记录提示词、回复、附件名、命令或补丁正文。
- **i18n**　填充 `crates/ui/locales/agent.yml`（关键键如下，完整覆盖上述全部区域）：

| 键 | en | zh-CN | 复用的旧键 |
|---|---|---|---|
| `agent.title` | AI assistant | AI 助手 | AI 对话 |
| `agent.long_thinking` | Long thinking | 长思考 | — |
| `agent.new_chat` | New chat | 新对话 | 新对话 |
| `agent.branch` | Branch conversation | 分支当前会话 | 从此消息创建分支 |
| `agent.compact` | Compact context | 压缩上下文 | 压缩上下文 |
| `agent.history` | Conversation history | 历史对话 | 历史对话 |
| `agent.automations` | Automations | 自动化 | 自动化任务 |
| `agent.node_tools` | Node tool permissions… | 节点工具控制… | 节点工具控制 |
| `agent.subagent.back` | Back to parent Agent | 返回父 Agent | 返回父 Agent |
| `agent.thinking.active` | Thinking · %{seconds}s | 思考中 · %{seconds} 秒 | {0} 秒 |
| `agent.thinking.done` | Thought for %{seconds}s | 已思考 %{seconds} 秒 | — |
| `agent.thinking.expand` | Expand | 展开 | — |
| `agent.approval.patch_title` | Approval needed · Modify %{count} files | 需要批准 · 修改 %{count} 个文件 | — |
| `agent.approval.unsandboxed` | Runs without sandbox | 不带沙箱运行 | — |
| `agent.approval.approve` | Approve | 批准 | 批准执行 |
| `agent.approval.deny` | Deny | 拒绝 | — |
| `agent.approval.abort` | Abort | 中止 | — |
| `agent.approval.expired` | Expired | 已失效 | — |
| `agent.plan_review.title` | Plan review | 计划评审 | 计划评审 |
| `agent.plan_review.discuss` | Discuss | 讨论 | 讨论 |
| `agent.plan_review.revise` | Keep planning | 继续规划 | 继续规划 |
| `agent.plan_review.approve` | Approve & run | 批准执行 | 批准执行 |
| `agent.composer.placeholder` | Continue… @ to mention nodes or files, / for skills | 继续说… @ 引用节点或文件，/ 调用技能 | 输入消息，@ 提及… |
| `agent.composer.send` | Send | 发送 | 发送消息 |
| `agent.composer.queue` | Queue | 排队发送 | 排队发送 |
| `agent.composer.steer` | Steer | 引导 | 引导 |
| `agent.composer.stop` | Stop | 停止 | 停止生成 |
| `agent.composer.jump_latest` | Jump to latest | 回到最新消息 | 回到最新消息 |
| `agent.context.label` | Context %{percent}% · %{used}/%{limit} | 上下文 %{percent}% · %{used}/%{limit} | 上下文用量 |
| `agent.mention.current_canvas` | Current canvas | 当前画布 | 当前画布 |
| `agent.mention.other_canvases` | Other canvases | 其他画布 | 其他画布 |
| `agent.mention.global_assets` | Global assets | 全局素材 | 全局素材 |
| `agent.mention.insert` | Insert mention | 插入引用 | 插入引用 |
| `agent.history.readonly` | Readonly | 只读 | — |
| `agent.history.delete_title` | Delete conversation "%{name}"? | 删除对话“%{name}”？ | 移除历史对话 |
| `agent.question.submit` | Submit answer | 提交回答 | 提交回答 |
| `agent.question.skip` | Skip | 跳过 | 跳过 |

- **测试**　`crates/ui/tests/agent_panel.rs`：使用 `TestWindowExt` + `TestInput` + `ScriptedTextProvider`，验证流式输出期间按键输入 `WorkloadCounters::composer_notifies == 0`、IME `compose_text` 时按 `enter` 不触发发送而 `commit_text` 后发送、运行中 Enter 排队与 ⌘Enter 引导、队列编辑与删除、`/` 命令与 `@` 三来源多输出选择、> 2000 字粘贴自动转 `粘贴文本.txt` 并可还原、命令审批不带沙箱警示与三种答复、大补丁（4 文件 600 行）默认折叠、`agent.approval_invalid` 切换已失效态、多字段提问必填校验与跳过、只读旧会话打开提示 `agent.session_invalid`、仅剩 1 个会话禁用删除、自动化新建/编辑/删除确认（取消不调 `update_automation`）。
- **完成条件**　`cargo test -p ui --test agent_panel --locked` 全绿；对照 B1 `34:14284`/`39:20219` 与 B3 `41:29511`/`41:30359` 明暗原型帧核对视觉。

---

### UI-F 视频与离屏预览共用帧合成

- **目的**　让 C6 和三个离屏预览工具在同一套跨平台 GPUI 路径中显示最新帧，确保换帧和关闭后图集可回收。
- **前置**　`UI-1` 已声明 `live_frame` 模块并锁定 GPUI Kit。阅读 [帧合成规格](../modules/ui.md#视频与离屏预览的帧合成) 和锁定版本的 `RenderImage::new`、`Window::{on_next_frame, drop_image, has_image_atlas_entry}`。
- **文件**

| 路径 | 动作 | 说明 |
|---|---|---|
| `crates/ui/src/live_frame.rs` | 修改 | 只负责帧边界验证、转换、窗口合成与释放 |

- **接口**

```rust
pub(crate) struct LiveFrameSurface { }

impl LiveFrameSurface {
    pub(crate) fn new(window: &mut gpui_kit::Window, cx: &mut gpui_kit::Context<Self>) -> Self;
    pub(crate) fn reset(&mut self, keep_current: bool, window: &mut gpui_kit::Window, cx: &mut gpui_kit::Context<Self>) -> u64;
    pub(crate) fn submit(&mut self, generation: u64, sequence: u64, width: u32, height: u32, rgba8: std::sync::Arc<[u8]>, window: &mut gpui_kit::Window, cx: &mut gpui_kit::Context<Self>) -> bool;
}
```

- **步骤**
  1. `reset` 撤销当前代次的待处理帧并返回新代次；只有同源定位或相机刷新可保留当前图像。换来源、隐藏、关闭一律释放。令 `submit` 对无效尺寸、字节数、代次或非递增序号返回 `false`，其余帧替换唯一待处理槽。
  2. 仅允许一项后台转换或一份待交付结果。使用弱实体接收结果，重新校验代次。准备好新图像后用 `Window::on_next_frame` 合并窗口更新，替换成功才通知视图并逐出旧图集条目。无提交和完成回调时不唤醒窗口。
  3. `render` 只读取当前 `Arc<RenderImage>` 并用 `img` 按原比例呈现。用持有的释放订阅及调用方隐藏/关闭事件移除最后图像。窗口已关闭时由窗口销毁释放其图集；后台任务不得延长窗口生命周期。
- **注意事项与陷阱**　`RenderImage` 以 BGRA 上传；使用现有 `image::Frame` 和 `RenderImage::new([frame])`，不增加依赖。不得用重复 ImageId 伪装纹理更新，也不得只释放 CPU 引用。
- **日志**　拒绝非法尺寸记一次 `warn`（宽、高、错误类别），逐出失败记录 `warn`，帧计数用 `trace`。无像素或路径日志。
- **i18n**　无用户文案，由 C6 和场景调用方显示各自的错误状态。
- **测试**　在 `live_frame.rs` 的 `tests` 模块内用红蓝像素夹具核对通道；在 GPUI 测试窗口顺序渲染、换帧、隐藏与重开，通过 `has_image_atlas_entry` 先断言首帧已上传，再验证换帧后的旧图像和关闭后的末帧已逐出。用慢消费者、旧代次、过大尺寸和暂停验证容量上限及无额外帧。
- **完成条件**　`cargo test -p ui --lib --locked live_frame::tests` 全绿。真实 GPU 的连续播放/拖动和资源峰值按 [真实窗口性能](../../../issues/ui-real-window-performance.md) 验收。

---

### UI-22 视频/音频播放（C6）与媒体内置节点（视频 / 音频 / 帧分析）

- **目的**　在 `media` 模块及其 `app` 装配交付后，接入真实音视频帧播放、C6 视频查看器及视频、音频、帧分析三类内置节点视图与处理工具。
- **前置**　波次 4b、`UI-F` 和 [app U14](app.md#u14-播放器与媒体工具装配) 已合入。阅读 `master:apps/web/src/components/videoPlayer.vue` 与 `master:packages/nodes/{videoNode,audioNode,frameAnalysisNode}/src/index.vue`。对照原型帧：C6 `39:17532`/`39:23062`。
- **文件**

| 路径 | 动作 | 说明 |
|---|---|---|
| `crates/ui/src/home/asset_viewer.rs` | 修改 | 将 `open_video_viewer` 的降级壳替换为真实 `media` 帧播放、播放/暂停、进度拖动、±5 s、音量、倍速、全屏与兼容预览提示 |
| `crates/ui/src/canvas/nodes/media_nodes.rs` | 修改 | `VideoNodeView`（悬停播放、截取当前/首/尾帧、片段重拍、提取声音、分离音视频、剪辑/调色/字幕工具）、`AudioNodeView`（波形播放器、语音转文字、剪辑、倍速）、`FrameAnalysisNodeView`（关键帧/片段/音轨勾选、AI 辅助 ≤ 2000 字、12 项分组导出 `S01`/`M01`/`A01`） |
| `crates/ui/locales/media.yml` | 修改 | C6 播放器、视频/音频/帧分析节点工具与兼容预览转码词条 |
| `crates/ui/tests/media_nodes.rs` | 创建 | C6 空格/←→/↑↓/Escape 控制、视频节点截取帧与工具生成子节点、音频波形与转文字入口、帧分析取消与分组输出、FFmpeg 缺失提示入口 |

- **接口**

```rust
pub struct VideoPlayerView { }
pub struct AudioWaveformPlayer { }
```

- **步骤**
  1. 在 `asset_viewer.rs` 实现 `VideoPlayerView`（C6）：经 `AppHandle::open_media_player` 取得会话，订阅状态并用 `app::media_view::VideoFrame::shared_rgba` 将最新帧交给 `LiveFrameSurface`。定位时根据 `MediaPlayback::seek` 返回的最小播放代次拒绝旧快照，并重置合成代次。关闭、换源和画布悬停退出停止订阅和解码。提供播放/暂停（空格）、等宽时间「00:00 / 00:08」、进度滑块、←/→ ±5 秒、↑/↓ 音量与静音、倍速、全屏、截图与「正在生成兼容预览…」状态条。
  2. 在 `media_nodes.rs` 替换 `UI-12` 的降级卡片为 `VideoNodeView`、`AudioNodeView`、`FrameAnalysisNodeView`，实现完整参数面板、工具对话框（预设、微调参数、输入源选择、「应用到新节点」）与处理遮罩「取消处理」。
  3. 波形走 `AppHandle::media_waveform`，本地工具与帧分析经 `AppHandle::start_media_operation`，从 `TaskHandle` 读取进度与取消，成功后刷新原项目和画布。语音转写、AI 辅助和片段重拍走 U14 公共契约的相应装配，以能力状态控制入口。功能不可用时展示原因。帧分析在同一请求传入媒体种类复选框；响应后显示报告与已提交分组。
  4. 遇到 `media.ffmpeg_missing` 时提供恢复方式。若 `UI-24` 已接入，确认后跳转 FFmpeg 设置；否则保留缺失提示，使用设置中已识别的系统 FFmpeg 即可验收本地播放与处理。
- **注意事项与陷阱**
  - 播放中按最新帧通知刷新；暂停时仅采用定位产生的单帧。隐藏、切走标签或结束悬停时暂停或关闭会话，并释放动态图像。素材预览与节点播放器复用同一合成实现。
- **日志**　记录 `logging::debug!(action = "media.play" | "media.extract_frame" | "media.frame_analysis")`，不记录媒体文件路径。
- **i18n**　填充 `crates/ui/locales/media.yml`。添加 [media 事件与错误](../modules/media.md#事件与错误)和对应 U14 能力的 `error.<code>`、`task.stage.<code>` 键，测试两个语言键集合和参数一致。

| 键 | en | zh-CN | 复用的旧键 |
|---|---|---|---|
| `media.player.play` | Play | 播放 | — |
| `media.player.pause` | Pause | 暂停 | — |
| `media.player.speed` | Playback speed | 播放速度 | 播放速度 |
| `media.player.fullscreen` | Fullscreen | 全屏 | 全屏 |
| `media.player.transcoding` | Preparing compatible preview… | 正在生成兼容预览… | 正在生成兼容预览… |
| `media.ffmpeg.required_title` | FFmpeg required | 需要 FFmpeg | — |
| `media.ffmpeg.required_body` | This audio or video action requires FFmpeg. Download and install it now? | 这项音视频处理需要 FFmpeg，现在下载并安装吗？ | 这项音视频处理需要 FFmpeg…现在下载并安装吗？ |
| `media.ffmpeg.missing_body` | This audio or video action requires an available FFmpeg installation. | 此操作需要可用的 FFmpeg。 | — |
| `media.video.capture_frame` | Capture frame | 截取视频帧 | — |
| `media.audio.transcribe` | Transcribe to text | 语音转文字 | — |
| `media.frame_analysis.start` | Start analysis | 开始分析 | — |
| `media.tool.apply_new_node` | Apply to new node | 应用到新节点 | 应用到新节点 |

- **测试**　`crates/ui/tests/media_nodes.rs`：用假帧流验证 C6 键盘控制（空格、←/→、↑/↓、Escape 释放播放句柄）、视频节点取消处理、帧分析勾选导出、以及 `media.ffmpeg_missing` 在有无设置入口时给出对应的恢复动作。
- **完成条件**　`cargo test -p ui --test media_nodes --locked` 全绿；在真实窗口经系统 FFmpeg 播放、定位和取消，核对 C6 `39:17532`/`39:23062`。语音转写、AI 辅助及重拍接入后，逐项补验；假端口结果单独报告。

---

### UI-23 插件页与声明式 `UiTree` 渲染

- **目的**　在 `plugins` 模块及其 `app` 装配交付后，实现主页与设置共用的本地「插件」管理页以及把插件声明式 `UiTree` 安全渲染为 GPUI Kit 组件的 `plugin_ui` 渲染器。
- **前置**　波次 4b；[plugins 模块规格](../modules/plugins.md) 及其 `app` 装配验收通过。阅读 `master:apps/web/src/components/settings/panels/pluginMarket/index.vue`、`master:apps/web/src/components/settings/panels/pluginMarket/pluginConfigDialog.vue` 与 `master:apps/web/src/components/settings/panels/pluginMarket/skillEditorDialog.vue`。
- **文件**

| 路径 | 动作 | 说明 |
|---|---|---|
| `crates/ui/src/plugin_ui.rs` | 修改 | `render_ui_tree`（严格校验节点数/深度上限与固定组件白名单、只用 `AppTheme` 令牌、事件回传 `UiEvent`） |
| `crates/ui/src/home/plugins.rs` | 修改 | `PluginsView`（搜索、安装本地插件包 ≤ 20 MB、类型筛选带计数：全部/节点/文件扩展/技能/工具、隐藏内置、启停、配置表单、导出分享、技能/README 查看、卸载二次确认） |
| `crates/ui/locales/plugins.yml` | 修改 | 插件页、安装风险提示、不支持格式、卸载确认与非法 `UiTree` 降级词条 |
| `crates/ui/tests/plugins_ui.rs` | 创建 | 固定组件白名单渲染与 `UiEvent` 回传、超深度/超节点数/非法组件树拒绝、安装确认与取消、卸载确认与取消、插件文案缺失回落英文 |

- **接口**

```rust
pub const MAX_UI_TREE_NODES: usize = 512;
pub const MAX_UI_TREE_DEPTH: usize = 16;

pub fn validate_and_render_ui_tree(
    tree: &app::UiTree,
    on_event: impl Fn(app::UiEvent, &mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) -> Result<gpui_kit::AnyElement, crate::plugin_ui::UiTreeValidationError>;
```

- **步骤**
  1. `plugin_ui.rs` 实现白名单校验（节点总数 ≤ 512、深度 ≤ 16、仅允许 `plugins.md` 规定的声明式组件与语义样式枚举，禁止任意样式或脚本）并映射到 GPUI Kit 对应控件；交互事件构造 `UiEvent` 经回调交给 `app`；插件文案优先按当前语言取自插件包 `i18n/*.json`，缺失回落英文。
  2. `home/plugins.rs` 实现本地插件管理页（不出现任何在线市场或云安装入口）：搜索、安装文件选择（≤ 20 MB，安装前展示风险提示「插件可能执行代码并访问本地文件…」并确认）、类型筛选 chips 带计数、「隐藏内置插件」复选框、插件卡片（启停开关、配置对话框带未填必填项红点、导出分享、点击打开技能文件树/Markdown 编辑或 README、卸载 `AlertDialog`「卸载“X”及其附属文件？」）。
  3. 同步接入设置「插件」的「已安装」页签与画布插件节点视图。
- **注意事项与陷阱**
  - 非法 `UiTree` 绝不可 panic 或阻塞画布渲染，统一回落安全降级卡片并记一次 `warn`。
  - 技能文件编辑器关闭前若未保存须弹「放弃修改 / 继续编辑」确认。
- **日志**　非法树记 `logging::warn!(reason = ?err, "plugin ui tree rejected")`；安装与卸载记 `logging::info!(action = "plugins.install" | "plugins.uninstall")`，不记录插件本地路径。
- **i18n**　填充 `crates/ui/locales/plugins.yml`：

| 键 | en | zh-CN | 复用的旧键 |
|---|---|---|---|
| `plugins.title` | Plugins | 插件 | 插件 |
| `plugins.install` | Install plugin… | 安装插件… | 安装插件 |
| `plugins.hide_builtin` | Hide built-in plugins | 隐藏内置插件 | 隐藏内置插件 |
| `plugins.install_warning` | Plugins may execute code and access local files. Install only from sources you trust. | 插件可能执行代码并访问本地文件，请仅安装来自可信来源的插件。 | 插件可能执行代码并访问本地文件… |
| `plugins.uninstall.title` | Uninstall "%{name}" and its files? | 确定卸载“%{name}”及其附属文件？ | 确定卸载"X"(及其附属文件)吗？ |
| `plugins.uninstall.confirm` | Uninstall | 卸载 | — |
| `plugins.ui_tree.invalid` | Plugin interface could not be rendered. | 插件界面描述无效，无法渲染。 | 工具界面加载失败，请停止后重试：{0} |

- **测试**　`crates/ui/tests/plugins_ui.rs`：覆盖合法 `UiTree` 渲染与按钮/输入回传 `UiEvent`、超深度（17 层）与超节点数（513 个）树被拒并显示降级卡、安装与卸载取消不调用 `app`。
- **完成条件**　`cargo test -p ui --test plugins_ui --locked` 全绿。

---

### UI-24 FFmpeg 与本地模型设置

- **目的**　在 `media` 与 `local-models` 及其 `app` 装配交付后，实现设置「插件」页签下的 FFmpeg 与本地模型管理界面，以及主页侧栏底部实时本地模型状态和语音输入麦克风入口。
- **前置**　波次 4b；[media](../modules/media.md) 与 [local-models](../modules/local-models.md) 及其 `app` 装配验收通过。阅读 `master:apps/web/src/components/settings/panels/pluginMarket/ffmpeg.vue` 与 `master:apps/web/src/components/settings/panels/pluginMarket/localModels.vue`。
- **文件**

| 路径 | 动作 | 说明 |
|---|---|---|
| `crates/ui/src/settings/media_and_local_models.rs` | 修改 | `FfmpegSettingsTab`（`ffmpeg.mode`/`ffmpeg.source`、状态、重新检测、线路下载与取消、阶段进度字节数、高级路径）与 `LocalModelsSettingsTab`（ONNX Runtime / whisper.cpp 状态、缺失依赖提示、线路下载、导入文件、删除确认） |
| `crates/ui/locales/local_models.yml` | 修改 | FFmpeg 检测/线路/阶段进度/高级路径与本地模型管理专属词条（独立词条文件，与同波 `UI-22`/`UI-23` 零冲突） |
| `crates/ui/tests/settings_local_models.rs` | 创建 | FFmpeg 检测/下载取消/切换系统路径、本地模型下载进度与取消、删除本地模型确认与取消、与 `AppState::local_model_status()` / `is_asr_ready()` 联动 |

- **接口**

```rust
pub struct FfmpegSettingsTab { }
pub struct LocalModelsSettingsTab { }
```

- **步骤**
  1. `FfmpegSettingsTab`：状态标签（检测失败 / 检测中 / 已就绪 / 待配置）、「重新检测」、下载线路选择（常用线路 / 更多加速线路）、「下载并安装 / 重新安装 / 重试安装」与下载中「取消」、阶段进度（等待下载 → 正在下载 → 正在校验 → 正在安装 → 完成/失败/已取消，带等宽字节计数）、高级设置（运行方式 `auto`/`download`/`system` 写 `["settings", "ffmpeg", "mode"]` 与自定义路径 `["settings", "ffmpeg", "source"]`）。
  2. `LocalModelsSettingsTab`：实时订阅本地模型状态（ONNX Runtime、whisper.cpp 等），每项展示状态、大小、缺失依赖提示、进度条、分裂下载按钮（含线路选择）、导入本地文件与删除确认（`AlertDialog` 点名模型名，取消不调 `app`）。
  3. 侧栏底部状态（`UI-5`）与 AI 输入框语音按钮（`UI-15b`）已在波次 2 / 4b 响应式订阅 `AppState::local_model_status()` 与 `AppState::is_asr_ready()`，本任务只需确保安装/删除/下载动作经 `app` 刷新状态，**不修改** `shell/root.rs` 或 `agent/composer.rs`。
- **注意事项与陷阱**
  - 绝不引入在线模型市场弹窗（`modelInstallDialog` 已明确不迁移）；仅管理 `local-models` 规格内的本地运行时与模型目录。
- **日志**　记录 `logging::info!(action = "local_models.download" | "local_models.delete" | "ffmpeg.install", cancelled)`。
- **i18n**　填充 `crates/ui/locales/local_models.yml`：

| 键 | en | zh-CN | 复用的旧键 |
|---|---|---|---|
| `local_models.ffmpeg.title` | FFmpeg | FFmpeg | FFmpeg |
| `local_models.ffmpeg.recheck` | Recheck | 重新检测 | 重新检测 |
| `local_models.ffmpeg.install` | Download & install | 下载并安装 | 下载并安装 |
| `local_models.ffmpeg.mode` | Runtime mode | 运行方式 | 运行方式 |
| `local_models.ffmpeg.custom_path` | Custom path | 自定义路径 | 自定义路径 |
| `local_models.title` | Local models | 本地模型 | 本地模型 |
| `local_models.download` | Download | 下载 | 下载 |
| `local_models.import` | Import file… | 导入文件… | 导入文件 |
| `local_models.missing_dep` | Missing dependency: %{dep} | 缺少依赖：%{dep} | — |
| `local_models.delete.title` | Delete local model "%{name}"? | 确定删除本地模型“%{name}”？ | — |
| `local_models.delete.confirm` | Delete | 删除 | 删除 |

- **测试**　`crates/ui/tests/settings_local_models.rs`：覆盖 FFmpeg 下载阶段流转与取消、本地模型缺失依赖展示、删除本地模型取消不调用 `app`、下载/就绪状态经 `AppState` 正确反映到 `local_model_status()` 与 `is_asr_ready()`。
- **完成条件**　`cargo test -p ui --test settings_local_models --locked` 全绿。

---

### UI-25a 全景、打光与多角度离屏预览

- **目的**　在图像节点工具入口接入可交互的离屏预览和全景取景，保证无 GPU 时仍可查看原图。
- **前置**　波次 4b、`UI-F` 和 [app U15](app.md#u15-离屏场景预览与取景)。阅读 `master:packages/nodes/imageNode/src/{imagePanorama.ts,imageLighting.ts,imageMultiAngle.ts,usePanoramaCapture.ts}` 与 [scene](../modules/scene.md#设备与预览读回)。
- **文件**

| 路径 | 动作 | 说明 |
|---|---|---|
| `crates/ui/src/canvas/nodes/basic.rs` | 修改 | 使图像节点既有全景、打光和多角度按钮打开对应工具 |
| `crates/ui/src/canvas/nodes/scene_nodes.rs` | 修改 | 三类预览输入、可见性与 `LiveFrameSurface` 绑定；全景取景调用 |
| `crates/ui/locales/scene.yml` | 修改 | 三种离屏预览、取景和降级词条 |
| `crates/ui/tests/scene_preview.rs` | 创建 | 可见性、错误与取景交互 |

- **接口**　经 `AppHandle::render_scene_preview` / `start_scene_capture`，构造 `app::scene_view::ScenePreviewRequest` / `SceneCaptureRequest`。预览实体用 `PreviewFrame::shared_rgba8` 提供共享像素。
- **步骤**
  1. 在图像节点的三个工具入口装配对应面板。工具保留旧设置的鼠标与键盘操作。经 `app` 请求当前节点与预览参数的帧，使用真实可见区、缩放档和编辑器状态确定是否发起。
  2. 同一视图最多一个在途渲染请求和一个最新待请求参数；相机或灯光变化时覆盖待请求参数。换源、节点移除、工具关闭或退出有效视口时取消在途请求并移除动态图像。继续可见的场景保持上一有效帧，按请求序号呈现新帧；`scene.preview_busy` 时保留画面，在下一次参数变化或用户触发「重试」时再请求。如果尚无有效帧，显示可重试状态，不持续轮询。
  3. 取景调用 `start_scene_capture`，显示进度和取消。只有 `app` 完成文件发布和画布批次后刷新节点；尺寸与数量由取景契约决定。GPU 不可用时保留原图、当前参数和场景数据。
- **注意事项与陷阱**　预览只读。控件变更的保存与取景分别走已有画布编辑和新任务接口。采用 CPU 帧路径，TrumanMap 窗口状态与此任务无关。
- **日志**　记录预览降级的稳定码和取景耗时。帧计数用 `trace`，不记录像素、路径和提示词。
- **i18n**　`scene.gpu_unavailable`（en: 3D preview is unavailable on this GPU.，zh-CN: 当前 GPU 无法提供 3D 预览。）；`scene.capture`（en: Capture views，zh-CN: 截取视角）；复用原有全景、灯光、相机词条。用 `scene.yml` 覆盖 [scene 稳定码](../modules/scene.md#事件与错误)，测试两种语言一致。
- **测试**　验证三种工具的请求形状，快速调整只保留最新待请求参数，迟到帧不会覆盖新来源，缩小或隐藏立即取消，忙与缺帧保持上一帧，GPU 不可用保留原图，成功取景刷新目标画布且取消无新增节点。
- **完成条件**　`cargo test -p ui --test scene_preview --locked` 全绿。真实窗口验证三类预览、连续调整及取景，按 [真实窗口性能](../../../issues/ui-real-window-performance.md) 记录资源占用。

---

### UI-25b TrumanMap 白模预演入口

- **目的**　完成首页与画布对真实 TrumanMap 编辑器的启动、场景管理及导出联动，保留旧场景及引用。
- **前置**　波次 4b 与 [app U16](app.md#u16-白模预演会话与画布装配)。Bevy 附属程序按 [TrumanMap 规格](../modules/trumanmap.md#进程与窗口) 验收。阅读 `master:apps/web/src/pages/home/pages/trumanMap/index.vue` 的 `createScene`、`renameScene`、`generate` 和 `master:packages/nodes/trumanMap/src/index.vue` 的 `sceneFilePath`、`openEditor`、`writeSceneText`。
- **文件**

| 路径 | 动作 | 说明 |
|---|---|---|
| `crates/ui/src/home/home.rs` | 修改 | 接通 `UI-6` 主页表单和「我的白模场景」列表 |
| `crates/ui/src/canvas/nodes/truman_map.rs` | 修改 | 节点封面、编辑入口与导出反馈 |
| `crates/ui/locales/home.yml` | 修改 | 白模预演操作、编辑器不可用与失败信息 |
| `crates/ui/tests/truman_map.rs` | 创建 | 首页、节点、启动与导出的交互门控 |

- **接口**　使用 U16 的场景列表、创建、改名、移除登记、`open_truman_studio` 及 `start_truman_export`。用 `AppEvent::TrumanStudioChanged` 更新活动编辑器状态，订阅恢复时读取 `AppHandle::truman_studio_state`。列表更新和原画布输出分别跟随相应提交结果。
- **步骤**
  1. 将描述、比例、时长及参考图按 `UI-6` 表单传给创建请求。选择文件夹后由 `app` 校验空目录并提交 `白模预演.json`。列表的打开、改名与移除登记调用同一服务；移除登记保留项目文件。
  2. 主页和画布调用同一个编辑启动入口。封面经 `AppHandle::truman_cover` 读取可用的静态 PNG，无封面时使用场景图标，封面查询不启动编辑器。显示启动和关闭反馈；未启用、进程启动失败或 GPU 不可用时保留当前场景入口和旧引用。只处理当前会话 ID 的状态事件；伴随窗口主动关闭或异常退出时收起当前运行状态，显示可恢复错误，不轮询进程。
  3. 订阅导出任务状态。按 U16 区分预演 MP4、镜头表与分镜结果，只有真实任务成功时刷新原画布。切换项目时不把旧导出结果写入新画布，取消和异常保留草稿。
- **注意事项与陷阱**　`ui` 不启动 Bevy、不直接操作场景文件和资源。没有可用附属程序时只显示能力提示，不把降级状态计为交付。
- **日志**　记录入口、稳定错误码、任务标识与耗时。无场景路径、对白和提示词。
- **i18n**　`home.truman.open_editor`（en: Open scene editor，zh-CN: 打开场景编辑器）；`home.truman.unavailable`（en: The scene editor is unavailable.，zh-CN: 场景编辑器暂不可用。）；场景校验、保存和导出失败按 [trumanmap 稳定码](../modules/trumanmap.md#事件与错误)映射，在 `home.yml` 同步两种语言和参数。
- **测试**　验证创建参数、非空目录错误、移除登记保留文件、已有会话聚焦、进程失败与重试、导出取消与原画布归属。
- **完成条件**　`cargo test -p ui --test truman_map --locked` 全绿；真实附属程序在三平台完成打开旧场景、保存、导出到指定画布及进程回收。缺少目标平台证据时按 [平台和发行验收](../../../issues/ui-platform-verification.md) 记录。

---

### UI-26 原生菜单、窗口状态、单实例、协议链接与打包更新界面

- **目的**　补齐原生桌面集成：跨平台原生菜单栏（严格先 `cx.bind_keys` 后 `cx.set_menus`）、窗口几何恢复与防越界、关闭未保存询问、单实例与 `openflow://` 冷热启动排队，以及按安装渠道呈现的应用更新界面。发布脚本与签名产物由[发行验收](../../../issues/ui-platform-verification.md)跟踪。
- **前置**　波次 4b；先解决 [UI 规格待定问题](../modules/ui.md#待定问题)中的单实例 IPC 选型。阅读 `master:apps/desktop/src/{index.ts,protocol.ts}` 与 [迁移计划 §3.2](../MIGRATION_PLAN.md#32-发行与旧数据目录)。
- **文件**

| 路径 | 动作 | 说明 |
|---|---|---|
| `crates/ui/src/shell/menu_and_window.rs` | 修改 | `install_native_menus`（`cx.bind_keys` 后 `cx.set_menus` + Windows/Linux `AppMenuBar` 回落）、窗口位置/尺寸/全屏恢复（最小 960×600 并钳制到当前显示器）、窗口关闭未保存确认守卫、单实例转发与 `openflow://` 队列、按渠道更新检查与提示 UI |
| `crates/ui/src/main.rs` | 修改 | 接入单实例检查（第二实例转发参数与 `openflow://` 链接后立即退出码 0） |
| `crates/ui/locales/menu.yml` | 修改 | 原生菜单（Openflow / 文件 / 编辑 / 视图 / 窗口 / 帮助）、关闭窗口保存确认、更新渠道与 `.deb` 包管理器提示词条 |
| `crates/ui/tests/desktop_integration.rs` | 创建 | `bind_keys` 先于 `set_menus` 与切语言重建菜单、窗口越界几何钳制回显示器、最小尺寸 960×600、冷启动 `openflow://` 排队待首页就绪后派发、关闭窗口有未保存文档弹出三选确认、`.deb` 渠道显示系统包管理器提示 |

- **接口**

```rust
pub fn sync_keymap_and_menus(
    prefs: &crate::state::UiPreferences,
    cx: &mut gpui_kit::App,
);

pub fn clamp_window_bounds(
    saved: crate::state::WindowGeometryState,
    displays: &[gpui_kit::Bounds<gpui_kit::Pixels>],
) -> gpui_kit::Bounds<gpui_kit::Pixels>;
```

- **步骤**
  1. 填充 `UI-1` 已在 `crates/ui/src/shell/menu_and_window.rs` 预声明的全部 `pub(crate)` 桩（无需修改 `ui.rs`）：`sync_keymap_and_menus` 在每次启动、用户在设置中修改快捷键或切换 `ui.language` 时，**先**重新调用 `cx.bind_keys(...)`，**再**调用 `cx.set_menus(...)`（Windows/Linux 同步更新 `AppMenuBar`），确保菜单项右侧显示的快捷键与实际按键行为永不漂移；所有菜单项派发与工具栏/右键菜单完全相同的 GPUI `Action`。
  2. 窗口几何：启动时从 `ui.window` 恢复位置、尺寸与全屏标志，经 `clamp_window_bounds` 保证最小 960×600 且标题栏位于当前在线显示器可见区内；窗口移动/缩放防抖写入 `ui.window`。
  3. 窗口关闭守卫：捕获窗口关闭事件；若存在未保存文档或画布保存失败，弹窗三选（「保存」「不保存」「取消」），取消留在窗口，其余执行 `App::shutdown` 有界刷盘日志后退出（无托盘常驻）。
  4. 单实例与 `openflow://` 链接：启动时检查单实例锁/IPC，第二实例把 `CliArgs` 与 `openflow://` 链接转发给已运行实例，收到接收确认才退出码 0。未确认时报告错误；已运行实例取消最小化并激活窗口。冷启动链接排队到首页与 `AppState` 就绪后按序派发。插件装配尚不可用时显示提示，真实安装在 `UI-23` 与 `app` 装配就绪后走业务校验与用户确认。
  5. 更新界面：按 [迁移计划 §3.2](../MIGRATION_PLAN.md#32-发行与旧数据目录) 区分 macOS DMG/tar.gz、Windows NSIS、Linux AppImage 与 Linux `.deb`（`.deb` 隐藏应用内下载，仅显示系统包管理器升级指引）；在「关于」中展示当前数据目录并支持旧数据根并存提示。
- **注意事项与陷阱**
  - `cx.set_menus` 在调用瞬间快照键位映射：如果在 `cx.set_menus` 之后才调用 `cx.bind_keys`，原生菜单将不显示也不响应快捷键。
  - 外接显示器拔出后 `ui.window` 可能记录屏幕外坐标，`clamp_window_bounds` 必须回退到主屏居中区域。
- **日志**　记录 `logging::info!(action = "window.close", unsaved_prompted)`、`logging::debug!(action = "protocol.queued", count)`，绝不记录 `openflow://` 原始 URL 内容。
- **i18n**　填充 `crates/ui/locales/menu.yml`：

| 键 | en | zh-CN | 复用的旧键 |
|---|---|---|---|
| `menu.file` | File | 文件 | — |
| `menu.edit` | Edit | 编辑 | 编辑 |
| `menu.view` | View | 视图 | — |
| `menu.window` | Window | 窗口 | — |
| `menu.help` | Help | 帮助 | 帮助 |
| `menu.quit` | Quit Openflow | 退出 Openflow | — |
| `window.close.unsaved_title` | Save changes before closing? | 关闭前是否保存更改？ | — |
| `window.close.save` | Save | 保存 | 保存 |
| `window.close.dont_save` | Don't save | 不保存 | — |
| `update.check` | Check for updates | 检查更新 | — |
| `update.deb_managed` | Updates are managed by your system package manager. | 当前安装由系统包管理器管理，请通过系统更新升级。 | — |

- **测试**　`crates/ui/tests/desktop_integration.rs`：覆盖越界坐标钳制与最小 960×600、切换语言调用 `sync_keymap_and_menus` 更新菜单标签、冷启动 `openflow://` 队列在就绪前不派发且就绪后按序派发、插件未装配时禁止执行安装、第二实例转发成功和未收到确认的结果、关闭窗口有未保存编辑时点击「取消」不关闭、`.deb` 渠道文案断言。
- **完成条件**　`cargo test -p ui --test desktop_integration --locked` 全绿。

---

### UI-27 最终验收、静态扫描与全平台核对

- **目的**　验证真实业务联调、源码静态规则、双性能预算、原型与平台行为。用同一套回归检查验证首轮与波次 5 接入后的交付。
- **前置**　首轮为波次 0–4b 与 `UI-26` 已完成，且所用 `app` 接口及 `node-graph` T10 已验收。`UI-20` 尚未装配的操作验证不可用提示。完整验收另需波次 5 已完成，连接器真实操作的补验见 [连接器联调](../../../issues/app-connectors-integration.md)。
- **文件**

| 路径 | 动作 | 说明 |
|---|---|---|
| `crates/ui/tests/e2e_acceptance.rs` | 创建 | 真实 `app`（无假业务模块，仅假供应商与临时目录）+ 真实 `CanvasSession` + 真实剪贴板令牌联调：跨项目粘贴拒签、过期令牌、Alt 拖动复制同批撤销、测量前布局、磁盘冲突重载、最后画布保护、1000 节点工作量计数、百万字流式工作量计数、85%/100%/125% `rem` 缩放（14 px 基准）在主题切换后保持与对齐脊线、`reduced_motion` 降级与空闲零重绘检查 |
| `crates/ui/tests/style_hygiene.rs` | 创建 | 静态扫描 `crates/ui/` 断言：零 `mod.rs` 文件、无 `#xxxxxx`/`rgb(`/`rgba(`/`hsla(` 颜色字面量、无未登记的裸 `px(`、无 `motion.rs` 之外的自建动画定时器、无 `std::fs`、无 `println!`/`eprintln!`/`dbg!`、无代码注释、应用内无误用 `Link` |

- **接口**　无新增公开或内部 API。
- **步骤**
  1. 编写 `crates/ui/tests/e2e_acceptance.rs`，完整覆盖 [`issues/canvas-app-ui-integration.md`](../../../issues/canvas-app-ui-integration.md) 列出的真实联调项（剪贴板令牌过期/跨项目/撤销、拖动复制同批撤销、测量完成前布局与取消、磁盘冲突重载、最后画布保护）以及全链路用户旅程（A5 → A4 新建 → B1 画布编辑/运行/B3 核对 → C1/C3 文档编辑/冲突 → C4/C7 素材拖入 → AI 助手流式/审批/提问 → D 设置改主题缩放并持久化）。
  2. 编写 `crates/ui/tests/style_hygiene.rs` 执行源码静态扫描，并在关键视图结构稳定后补齐 `insta` 布局快照。
  3. 运行 [§7 最终验收](#7-最终验收) 的全部自动化命令与双性能基准（`canvas_bench`、`chat_bench`），记录真实机器帧耗时与冷启动时间。
  4. 按 [§7 的覆盖范围](#7-最终验收) 核对亮暗截图和平台手测，记录测试环境、帧 ID、结果与缺少证据的项目。
  5. 若所有联调项通过，按 `issues/AGENTS.md` 关闭并归档 [`issues/canvas-app-ui-integration.md`](../../../issues/canvas-app-ui-integration.md)。
- **注意事项与陷阱**
  - `style_hygiene.rs` 仅对白名单物理几何常量（画布世界坐标、1 px 细线、窗口最小尺寸 960×600、基准字号 `style.font.size_md.as_f32() * scale / 100.0`）放行 `px(...)`，其余一律报错；并断言 `crates/ui/` 下不存在任何 `mod.rs` 文件、视图层不存在 `motion.rs` 之外的自建动画循环定时器。
  - 自动测试与真机手测证据分开汇报，不得用无头测试冒充真机 IME 或渲染像素验证。
- **日志**　无新增业务日志（测试文件按需验证日志不含密钥/路径/用户正文）。
- **i18n**　无新增词条（`i18n.rs` 测试做最终全量键与错误码扫描）。
- **测试**　`crates/ui/tests/e2e_acceptance.rs` 与 `crates/ui/tests/style_hygiene.rs`。
- **完成条件**　按 §7 覆盖范围验证并据实报告。所需证据齐全、检查全部通过时，才可报告相应范围的验收通过。

## 7. 最终验收

首轮与完整交付共用下方命令和性能预算。首轮以波次 0–4b、`UI-26` 及其依赖为准，逐项运行这些任务的完成条件。波次 5 合入后运行 `UI-F`、`UI-22`–`UI-24`、`UI-25a` 与 `UI-25b` 的完成条件，再复跑本节全部命令与人工检查。

| 验收项 | 首轮 | 波次 5 合入后 |
|---|---|---|
| 原型 | 核对 A1–A8、B1–B3、C1–C5、C7–C11、D1–D33、D35–D37 的亮暗截图，共 114 帧。D5/D9 未装配的操作验证清楚的不可用提示，记录原型差异。 | 补核 C6 的亮暗截图，确保 116 帧均有对照记录；复核受新能力影响的既有帧。 |
| 依赖未就绪 | 验证 C6 入口、媒体节点、插件、FFmpeg/本地模型、3D 与白模预演按规格呈现降级，且节点与项目数据保持原样。 | 验证真实媒体、插件、本地模型、3D 与白模预演；按连接器联调 issue 补验已接入的操作。 |
| 真实环境 | 运行千节点画布和百万字对话双基准，完成首轮功能的三平台手测。 | 复跑双基准与受影响的手测路径。 |

缺少真实窗口、原型访问或目标平台时，分别在 [真实窗口性能](../../../issues/ui-real-window-performance.md)、[原型对照](../../../issues/ui-prototype-verification.md)、[平台和发行验收](../../../issues/ui-platform-verification.md) 的范围内报告待验证项。自动化用例通过可独立记录；人工证据缺失时，对应验收项仍待验证。

执行以下命令并确认退出码均为 0：

```sh
cargo fmt --check
cargo build -p ui --locked
cargo clippy -p ui --all-targets --locked -- --deny warnings
cargo test -p ui --locked
cargo tree -d -p ui
cargo metadata --locked --no-deps --format-version 1
cargo run -p ui --release --example canvas_bench -- --nodes 1000 --edges 3000 --bench --check-budget
cargo run -p ui --release --example chat_bench -- --chars 1000000 --rate 6000 --bench --check-budget
git diff --check
```

完成条件核对表（对应 [迁移规则 › 完成条件](../AGENTS.md#完成条件独立交付) 与 [ui 规格 › 验收与测试](../modules/ui.md#验收与测试)）：

| 验收维度 | 证明命令或测试 |
|---|---|
| 契约与依赖边界 | `cargo metadata --locked --no-deps --format-version 1` 核对 `ui` 直接工作区依赖仅 `app`、`logging`、`theme`、`node-graph`、`rich-text`；`cargo tree -d -p ui` 确认 GPUI 仅单一来源与版本 |
| 格式、Lint 与零警告 | `cargo fmt --check`、`cargo clippy -p ui --all-targets --locked -- --deny warnings` |
| 静态卫生与设计规范 | `cargo test -p ui --test style_hygiene --locked`（零 `mod.rs`、零硬编码颜色、零非几何 `px(`、零视图散落动画定时器、零 `std::fs`、零注释、无误用 `Link`） |
| 多语言完整性 | `cargo test -p ui --test i18n --locked`（全量 `t!` 键、全部业务稳定错误码 `error.<code>`、全部阶段码 `task.stage.<code>`、占位符一致、无 `...`、英文无中文） |
| 全屏幕功能、动效与交互脚本 | `cargo test -p ui --locked`（覆盖所属交付范围内的屏幕和降级、焦点与 Escape、IME `TestInput` 组合、85%–125% `rem` 缩放、主题切换保持缩放、`reduced_motion` 降级与空闲零重绘、取消与删除确认） |
| 画布 1000 节点 + 引用性能 | `cargo test -p ui --test canvas_projection --locked` + `canvas_bench --nodes 1000 --edges 3000 --bench --check-budget`（p95 ≤ 16.7 ms、p99 ≤ 33 ms、首帧 ≤ 500 ms、单命令投影 ≤ 2 ms、全选 ≤ 50 ms） |
| AI 百万字流式性能 | `cargo test -p ui --test agent_transcript --locked` + `chat_bench --chars 1000000 --rate 6000 --bench --check-budget`（流式与滚动与按键 p95 ≤ 16.7 ms、打开末屏 ≤ 300 ms、输入框零流式通知） |
| 真实 `app`/`canvas` 联调 | `cargo test -p ui --test e2e_acceptance --locked`（覆盖 [`issues/canvas-app-ui-integration.md`](../../../issues/canvas-app-ui-integration.md) 全部缺口） |
| 视觉与三平台手测（CI 环境外） | 按本节范围核对明暗帧；记录 macOS / Windows / Linux 真机 IME 拼音组合、高 DPI、原生菜单、快捷键、协议链接、单实例与打包安装/升级/卸载结果 |

## 8. 待定问题

本施工单不重复列出待定设计问题；应用商店、API Key 存放、`cargo-packager` 更新产物与 3D 纹理共享的待决项统一由 [ui 模块规格 › 待定问题](../modules/ui.md#待定问题) 维护。
