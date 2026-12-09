# 桌面端视觉改版工作计划

以 [设计规范](DESIGN_SPEC.md) 和其中的 Figma PNG 为验收依据。所有路径相对于仓库根目录。每个文件只有一个写入工作包，涉及多个功能的文件由所属工作包完成其中的全部视觉迁移。手动验收从 Graphite Light / Dark 开始，再检查 Tactile、Paper、Tide 和现有自定义强调色。各工作包保留动作、快捷键、本地化、数据校验及失败反馈。

## 1. 主题与 Kit 投影

**目标**　让现有配色、两种几何风格和组件尺寸在同一解析结果中可用，修复导致表面、文字与互动状态趋同的 Kit 投影。

**独占路径**　`library/theme/src/`。

**契约与前置**　此包先落地。保留 `ThemeRegistry::resolve`、`theme::install`、`cx.global::<theme::AppTheme>()`、`AppTheme::shadow(Elevation)` 和 `top_highlight()`。下游按现有 `AppTheme.colors.*`、`style.radius/border/space/font/elevation/canvas` 及 `style.default_size` 开发。补充以下只读 API，其他包可以在实现合入前按签名写调用。

- `AppTheme::accent_pressed(&self) -> Hsla`，将按下覆层合成到 accent.hover。
- `StyleTokens::focus_ring_width(&self) -> Pixels` 和 `disabled_opacity(&self) -> f32`，分别读 2 px 和 0.45。
- `StyleTokens::size_metrics(&self, size: Size) -> SizeMetrics`，字段与设计规范的 Size 表同名。Kit 自定义尺寸检查继续使用其既有规则。
- `StyleTokens::typography(&self, role: TypographyRole, size: Size) -> TypographyMetrics`，按字体表返回 family、size、line_height、weight。应用字体安装和平台回退由现有初始化接入点读取。
- `apply_to_kit` 统一设置 Kit 主色、disabled 派生所需的语义色、表面、控件投影和字体。Kit 已通过 `Theme::update` 同步 base theme，继续走同一入口。

**匹配**　[令牌与色板](figma/themeTokens.png)、[按钮与控件状态](figma/themeCore.png)、[两种风格的面板](figma/themeWorkspace.png)。

**验收**　六组内置色逐项等于表格，现有自定义配色导入格式与主题偏好可读。普通层、下陷层、弹出层、状态栏和焦点的角色正确。Palette、Style 或 Appearance 切换后，普通 Kit 控件和自绘控件同时刷新。Tactile 推进边框、阴影和内高光时使用既有 elevation 路径。

## 2. 共享控件、状态与手形光标

**目标**　在共享 Kit 样式入口处理状态、尺寸、可访问名称和可点击区域，向其余包提供可直接采用的控件样式。

**独占文件**　`crates/ui/src/ui.rs`（模块入口及必要的全局字体接入）、`crates/ui/src/design.rs`（新增，共享样式入口）。共享样式确需拆分时，由此包独占 `crates/ui/src/design/`。

**契约与前置**　依赖 P1。供 P3–P7 使用的 `crate::design` 入口集中提供按钮和交互行样式、输入、菜单行和 Dialog / AlertDialog 样式。保留 Kit 控件类型与 FluentBuilder 调用链。约定 `action_button(id, enabled, cx) -> Button`、`menu_item(label, enabled, cx) -> PopupMenuItem`、`dialog_style(dialog, preferred_width, cx) -> Dialog`、`alert_dialog_style(dialog, preferred_width, cx) -> AlertDialog` 为首批调用面。菜单行继续挂接现有 action 或回调、a11y 标签、勾选等，适配器支持图标和快捷键。标签和列表项在已有 Kit 样式扩展点应用同一可操作样式。

Kit 0.12.0 的 `Button::render` 默认强制箭头，并只给 link/text 变体默认手形，但最后会重放实例 `StyleRefinement`。共享按钮构造器以实例 cursor 样式覆盖，依据 enabled/loading 设置互斥的指针和禁用行为。Tab/ListItem 使用实例样式。PopupMenu 的普通 Item 无实例样式挂接点，优先用 `PopupMenuItem::element` 复用 Kit 的焦点、选择及动作模型，并检查行首、行末和外留白命中区。若原生菜单项余量或自带触发器超出扩展点，汇总到本包的共享菜单适配，一次解决调用方。现有系统原生菜单沿用平台规则。

**匹配**　[按钮](figma/familyButtonStates.png)、[输入](figma/familyInputStates.png)、[切换](figma/familyChoices.png)、[菜单](figma/familyMenus.png)、[弹窗](figma/familyDialogs.png)、[标签](figma/familyTags.png)、[反馈](figma/familyFeedback.png)。

**验收**　按钮、链接、可用 Tab、菜单项和可选列表行的实际命中区出现手形，鼠标移过会关闭或禁用的控件时回到规定状态。文本编辑、拖动和静态状态保留对应光标。禁用状态无点击，焦点、悬停、按下、持久选中可区分。渐进采用主题已有控件能力，不新增依赖。通知的关闭按钮及轮廓符合参考，键盘导航和读屏名称可用。

## 3. 新建项目和通用模态实例

**目标**　修复 A4 裁切，并让独立文档预览、媒体和项目级模态使用同一尺寸约束。

**独占文件**

- `crates/ui/src/home/new_project.rs`、`crates/ui/src/home/asset_viewer.rs`
- `crates/ui/src/shell/menu_and_window.rs`、`crates/ui/src/canvas/save_status.rs`

**前置与搭接**　依赖 P1、P2，共享 Dialog / AlertDialog 样式从 P2 取得。P5 负责文件树和文档实例，P6 负责设置实例，P7 负责项目列表、素材列表及应用外壳中内联的实例。本包仅改上述文件，新建项目调用方保留现有入口 `show_new_project_dialog`。

**匹配**　[A4 新建项目](figma/screenA4NewProjectLight.png)、[A8 已有内容](figma/screenA8ExistingFolderDark.png)、[C5 图片](figma/screenC5ImagePreviewLight.png)、[C6 视频](figma/screenC6VideoPreviewDark.png)、[B3 运行结果](figma/screenB3ReviewRunLight.png)、[模态组件](figma/familyDialogs.png)。

**验收**　以 A4 外宽 440 和内宽 398 为宽窗基准。移除对话框子内容固定 520 的约束，路径使用 `flex_1().min_w_0()`，Choose 保持自然宽或换行。Textarea 与正文同宽，footer Create / Cancel 完整可见。窄窗、长路径、长语言标签和已有目录状态下可继续选择与提交。媒体查看、运行结果确认和工作区分离确认在视口内关闭、切换和操作。

## 4. 画布浮层、工具条和全局命令面板

**目标**　统一画布右键菜单、Add node、全局命令面板及浮动工具容器。画布中的位置、工具与快捷键使用已有交互信号。

**独占文件**　`crates/ui/src/canvas/panel.rs`、`crates/ui/src/shell/command_palette.rs`。

**前置与搭接**　依赖 P1、P2。P4 调用共享菜单组件并保留 Canvas graph event 的定位映射。P5 对其余工作区和节点文件采用相同组件，P6/P7 迁移各自下拉和弹出入口。P4 拥有 `CanvasPanel` 内的 `graph_element`、`toolbar`、`zoom_controls` 和 context menu；P5 提供同一主题的底层绘制。

**匹配**　[菜单](figma/familyMenus.png)、[浮层](figma/familyPopovers.png)、[B1 工具条](figma/screenB1WorkspaceDark.png)、[B2 添加节点](figma/screenB2AddNodeDark.png)、[A7 全局命令](figma/screenA7GlobalCommandLight.png)。

**验收**　空白处右键 Add node、Undo、Redo 左对齐，有对应图标、分组和已注册的快捷键。点节点及连线出现相应的可用动作，危险动作颜色正确。菜单在四角均能完整显示，子菜单、Esc、外点关闭和焦点恢复工作，Add node 仍在原世界坐标插入。背景、工具条、缩放、迷你地图和命令面板在两种外观下可分辨。

## 5. 工作区、文件树、节点、文档与 AI

**目标**　完成三栏工作区层次及其内容组件，保留编辑、编排和会话状态。

**独占路径**

- `crates/ui/src/workspace.rs`、`crates/ui/src/workspace/`
- `crates/ui/src/canvas/node_card.rs`、`crates/ui/src/canvas/nodes.rs`、`crates/ui/src/canvas/nodes/`
- `crates/ui/src/agent.rs`、`crates/ui/src/agent/`、`crates/ui/src/document.rs`、`crates/ui/src/document/`
- `library/node-graph/src/render.rs`、`library/node-graph/src/minimap.rs`、`library/rich-text/src/editor.rs`、`library/rich-text/src/input.rs`、`library/rich-text/src/table_view.rs`（仅需改动时，限主题消费与绘制）

**前置与搭接**　依赖 P1、P2，使用 P4 的画布与弹出面板外观以及 P3 的模态验收规则。文件树菜单、工作区标签菜单、搜索、文件重命名／删除确认、文档冲突／覆盖确认、AI 历史对话菜单、模型／推理选择及提及菜单由本包跟进。

**匹配**　[B1 三栏](figma/screenB1WorkspaceLight.png)、[自绘组件](figma/familyCanvas.png)、[侧栏](figma/familyShell.png)、[消息与附件](figma/familyMessages.png)、[C1 文档](figma/screenC1RichTextLight.png)、[C2 分栏](figma/screenC2DocumentSplitLight.png)、[C3 保存冲突](figma/screenC3SaveConflictDark.png)、[C7 素材拖入](figma/screenC7DragAssetDark.png)、[C8 覆盖](figma/screenC8OverwriteDocumentLight.png)。

**验收**　顶栏、Files/Outline/Assets/Skills、中心内容、AI 面板和状态栏清楚分层，文件树层级、选中、展开和可点击状态易识别。工作区标签、搜索与分栏窄宽不挤压右侧操作。普通节点与选中节点、端口与连线可辨；画布缩放、拖拽和光标反馈保留。AI 编写区、模型条、消息、审批及状态卡有各自层级。文档分栏、冲突和覆盖操作符合对应画板。

## 6. 设置外壳、所有设置页和页内模态

**目标**　统一设置导航、内容宽度、组卡、列表／详情、上置标签和操作区，解决连接器字段将标签、伸展输入和保存挤在一行的问题。

**独占路径**　`crates/ui/src/settings.rs`、`crates/ui/src/settings/`。

**前置与搭接**　依赖 P1、P2。依照 P3 的模态规则应用于设置实例，复用 P4 同样的菜单行为约定。调用 P7 现有 `brand_header`、导航与回退接口。覆盖 `SettingsSection::ALL` 的 General、TextModels、MediaModels、Appearance、Personalization、Connectors、Plugins、Developer、Logs、About。含 Models 的供应商／模型新增编辑删除与获取结果、Connectors 的 MCP 新增删除／详情和 A2A、Logs 导出流程、常规页和个性化确认。

**匹配**　[设置组件](figma/familySettings.png)、[表单组](figma/familyForms.png)、[D1 供应商和模型](figma/screenD1ModelOverviewDark.png)、[D4 外观](figma/screenD4AppearanceLight.png)、[D5 连接器](figma/screenD5ConnectorsDark.png)、[D6 日志](figma/screenD6DiagnosticsLight.png)、[D9 MCP](figma/screenD9AddMcpServerLight.png)、[D12 文字模型](figma/screenD12TextModelsLight.png)、[D13 媒体模型](figma/screenD13MediaModelsDark.png) 及设计规范所列其它 D 系列。现有通用、个性化、插件、开发者和关于页面复用设置组件。

**验收**　浏览器路径、Web Search、Web Fetch 各自成组，上置标签和有宽度上限的控件独占一列，保存放在字段区后靠右。不同高度的控制、错误和说明对齐，结果通知可辨。同一页面滚动后内容与导航保持可达，模态、列表详情和动作区在窄宽、长文案、错误与加载状态可用。模型和连接器的读写、测试连接、日志过滤及导出仍走原动作。

## 7. 应用外壳、首页、项目、素材、插件、欢迎与白模预演

**目标**　统一非工作区的侧栏、内容层、卡片、空状态及页面入口，覆盖未单独绘制的已有页面。

**独占文件**

- `crates/ui/src/shell/root.rs`
- `crates/ui/src/home.rs`、`crates/ui/src/home/home.rs`、`crates/ui/src/home/projects.rs`、`crates/ui/src/home/assets.rs`、`crates/ui/src/home/plugins.rs`、`crates/ui/src/home/welcome.rs`
- `crates/ui/src/i18n.rs`、`crates/ui/src/state/errors.rs`（仅限现有通知饰件和展示）

**前置与搭接**　依赖 P1、P2。调用 P3 的新建与素材预览入口，P4 的命令面板；保持 `control_size`、`brand_header`、路由和返回约定供 P5/P6 使用。此包拥有项目改名、素材删除及外壳内联确认和页面内菜单的外观。

**匹配**　[A1 首页](figma/screenA1HomeDark.png)、[A2 项目网格](figma/screenA2ProjectGridLight.png)、[A3 项目列表](figma/screenA3ProjectListDark.png)、[A5 欢迎](figma/screenA5WelcomeLight.png)、[A6 空状态](figma/screenA6EmptyProjectsDark.png)、[C4 素材库](figma/screenC4AssetLibraryLight.png)、[C9 素材已添加](figma/screenC9AssetAddedDark.png)，以及 [项目卡](figma/projectCard.png)、[项目表格行](figma/projectTableRow.png)、[素材格](figma/assetGridItem.png)。插件和白模预演取现有内容，套用同一外壳、组件及空状态。

**验收**　侧栏与主面有层次，导航选中、项目列表／网格切换、素材选中和按钮状态符合规范。首页输入区、最近项目及活动区保留各自层级，欢迎与空状态有明确主操作。插件页和白模预演保留当前入口与内容。打开项目、素材浏览、文件已存在提示、语言切换和应用通知继续可操作。

## 集成顺序

P1 提供主题契约，P2 先发布共享控件调用面。P3–P7 可按文档签名并行修改所属文件，合入后由各包回查自己文件中的 Kit 调用与页面内手写交互。最终以明暗画板成对走查实际屏幕，并用窄窗、长文本、键盘、禁用以及运行时切换模式覆盖图稿之外的状态。以光标实际命中区、可点击性、宽度约束与视觉层级作为共同验收条件。
