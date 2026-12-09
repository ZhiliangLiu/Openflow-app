# Openflow 交互规范

本文规定在什么场景使用什么组件，以及浮层、通知、表单、导航、列表、交互状态、空/加载/错误状态、键盘与无障碍的规则，并列出每种动效模式的使用位置。视觉令牌与动效参数见 [设计语言](DESIGN_LANGUAGE.md)，控件量测见 [设计规范](DESIGN_SPEC.md)，组件接口见 [组件接口](COMPONENTS.md)。文中组件名指 [组件接口](COMPONENTS.md) 中的共享组件或 gpui-kit 组件。页面构图与分栏见 [页面布局](LAYOUT.md)，媒体见 [媒体呈现](MEDIA.md)，搜索、多选、拖放、长任务、AI 等模式见 [通用模式](PATTERNS.md)，文案见 [文案与格式](WRITING.md)，图标见 [图标与插画](ICONOGRAPHY.md)；按场景查找见 [设计文档索引](README.md)。

## 组件选择

### 反馈与浮层：选最轻、够用的表面

按"打断程度"从轻到重排列。先从表顶往下找第一个满足需求的组件。

| 需求 | 组件 | 不要用于 | Openflow 例子 |
| --- | --- | --- | --- |
| 解释一个图标、显示快捷键或禁用原因 | Tooltip | 重复按钮上已有的文字；可交互内容 | 画布工具栏图标、禁用的"检查更新"说明原因 |
| 字段格式或取值错误 | 字段下方的错误文字（Field 的 `error`） | 弹窗、Toast | 连接器"启动命令"为空；金额不是数字 |
| 某区域内持续存在、需要用户注意但不阻塞的情况 | InlineAlert（页内横幅），放在受影响区域顶部 | 普通说明；空状态装饰 | 获取模型列表失败（D10）；文档在磁盘上被外部修改；插件管理在此构建不可用 |
| 异步结果，不需要决定 | Toast | 结果已在界面上可见的成功；关键错误的唯一出口 | 素材已添加到画布（C9）、诊断包已导出（D8）、删除节点后带"撤销" |
| 应用不在前台时完成的长任务 | 系统通知（Kit `Notification::system`） | 前台可见的结果 | 后台视频生成完成 |
| 与某个对象绑定、不打断任务的少量控件 | Popover | 多步流程、主流程 | 节点属性快速编辑、颜色选择、`@` 提及 |
| 一组可执行命令的可见入口 | DropdownMenu | 只有一个命令 | 项目卡"…"、文档操作、AI 历史 |
| 指针下对象的命令 | ContextMenu | 命令的唯一入口（必须另有菜单、按钮或快捷键） | 画布空白处、节点、连线、文件树、标签 |
| 在任意位置执行命令或跳转 | 命令面板 | 表单输入 | `Cmd/Ctrl+K` 全局命令、`Cmd/Ctrl+P` 快速打开 |
| 需要用户专注完成的短任务（一屏内、一个提交） | Dialog | 信息展示；超过一屏的配置 | 新建项目（A4）、重命名、添加连接器、编辑供应商 |
| 后果严重且不可撤销的确认 | AlertDialog | 可撤销操作 | 覆盖磁盘版本（C8）、保存冲突（C3）、删除磁盘上的画布文件、删除本地记忆 |
| 可撤销的破坏性操作 | 直接执行 + 带"撤销"的 Toast；批量或高代价时用按住确认 | 不可撤销操作 | 删除节点、删除会话、从素材库移除素材 |
| 边看主对象边做的较长辅助工作 | Sheet（右侧） | 简单操作；遮挡主对象的必要部分 | AI 历史会话、插件详情、素材详情 |
| 整页级的不同任务 | 路由（页面） | 临时任务 | 设置、项目、素材库 |

规则：

- **标题写具体问题**：`删除"画布1.json"？` 而不是 `确定吗？`。AlertDialog 正文用一句话写后果（是否可恢复、是否删除磁盘文件），按钮写动作本身（`删除文件`），不写 `确定`。
- **成功不弹窗**：成功用 Toast、行内状态或图标确认。
- **重复出现的警告**提供"不再提示"复选框并持久化。
- **不叠模态**：Dialog 上最多再叠一个 AlertDialog（例：放弃未保存的更改）。Dialog 内不打开第二个 Dialog；需要第二个任务时先关闭当前 Dialog 或改用内容换位。
- **页面已用一张卡片承载确认时，不再弹出内容相同的弹窗**（开发者选项只保留页面卡片里的确认）。

### 选择控件

| 需求 | 组件 |
| --- | --- |
| 立即生效的二元设置 | Switch |
| 表单内、提交时生效的二元选项；多选 | Checkbox |
| 2–4 个互斥选项，选项短，需要全部可见 | SegmentedControl |
| 2–5 个互斥选项，选项需要说明 | RadioGroup |
| 5 个以上或动态的互斥选项 | Select；可搜索时 Combobox |
| 视觉性选项（配色、风格、强调色） | ChoiceCard（带预览的可选卡片）或 ColorSwatch |
| 连续数值 | Slider，旁边显示数值；需要精确输入时 NumberInput |
| 视图切换（网格 / 列表） | SegmentedControl 的图标变体，带 Tooltip |
| 页面内同级内容切换 | Underline Tabs |
| 打开的文档 | 文档标签（实底圆角变体） |

## 浮层层级与遮罩

自下而上的层级：

| 层 | 内容 | 遮罩 | 关闭方式 |
| --- | --- | --- | --- |
| 1 页面 | 内容、固定页头、固定表头 | — | — |
| 2 页内浮动 | 画布工具条、缩放条、小地图、拖拽预览 | — | — |
| 3 弹出 | DropdownMenu、ContextMenu、Popover、Select 下拉、添加节点面板 | 无 | Esc、点外部、执行命令 |
| 4 通知 | Toast | 无 | 自动或关闭按钮 |
| 5 非阻塞居中 | 命令面板、快速打开 | `surface.scrim_soft` | Esc、点遮罩、执行命令 |
| 6 Sheet | 右侧 Sheet | `surface.scrim_soft`；不阻塞时无遮罩 | Esc、关闭按钮、点遮罩 |
| 7 模态 | Dialog、AlertDialog | `surface.scrim` | Esc、取消；点遮罩只关闭**未修改**的非破坏性 Dialog |
| 8 提示 | Tooltip | 无 | 指针离开、Esc |

规则：

- 所有浮层经 Kit `Root` 打开（`crates/ui/AGENTS.md` "Bootstrap, `Root`, and overlays"）；Esc 关闭最上层并把焦点还给触发器。
- 命令面板与快速打开挂在窗口根层，水平按**窗口**居中，顶边位于视口高 12%，宽 `min(560, 窗口宽 − 2 × overlay_edge_margin)`，下铺 `scrim_soft`。
- Dialog 与 AlertDialog 用同一纵向定位：顶边位于视口高 15%、最小 48（`Dialog::margin_top`，`gpui-component-0.12.0/src/dialog/dialog.rs:535`）；内容超出视口时 Kit 把它贴到边距内（`dialog.rs:709-720`），正文滚动、标题与操作固定。
- Dialog 宽度只取三档 `layout.dialog_sm/md/lg`（360 / 440 / 560），实际宽度为 `min(档位, 视口宽 − 2 × overlay_edge_margin)`。
- 弹出层与其触发器之间留 4 px；鼠标触发的 ContextMenu 从指针位置展开，在窗口边缘翻转；菜单不应盖住被操作对象的名称时，优先向下展开、其次向右。
- 弹出层不叠弹出层，子菜单除外。

## 通知、横幅与状态

| 通道 | 何时 | 规则 |
| --- | --- | --- |
| 字段错误 | 单个字段无效 | 在字段下方，`status.danger` 文字 + 描边；不弹 Toast |
| InlineAlert | 区域级的持续情况 | 放在受影响区域顶部、内容之前；语气 Info / Warning / Danger / Success；情况解除时自动消失；只有非关键情况可手动关闭；最多一个操作按钮（`重试`、`重新载入`） |
| Toast | 异步结果 | 窗口右下角、状态栏之上，最多同时显示 3 条，新的在下；一行消息 + 至多一个操作；Info / Success 5 s 自动消失，悬停时暂停计时；Error 有操作时不自动消失，无操作时 8 s；同一来源的重复 Toast 用 `id1` 合并而不是堆叠 |
| 状态栏 / 行内状态 | 持续的、低重要度的状态 | 保存状态、节点数、缩放比例；同一信息只在一处出现 |
| 系统通知 | 应用在后台时完成的长任务 | 只在应用不在前台时发送；点击回到对应项目 |

同一事件只走一个通道。错误文字先写本地化的"发生了什么、怎么恢复"，`external_message` 作为次级引用文字放在下方（`crates/ui/AGENTS.md` "Error and stage localization"）。

## 表单

### 布局

| 规则 | 内容 |
| --- | --- |
| 列数 | 表单一律单列。只有语义成对的短字段才并排：宽 / 高、最小 / 最大、最大结果数 / 超时，用 FieldRow 等分。两个互不相关的长字段不并排。 |
| 标签位置 | 默认上置：标签在控件上方 6 px，说明与错误在控件下方 4 px。设置页的"即时设置行"用左右布局：左侧标签 + 说明，右侧控件（Switch、Select、SegmentedControl）。不再使用 84 px 固定左标签列。 |
| 分组 | 字段按语义分组，组标题用 `SectionTitle`；字段间 12，组间 20。超过 8 个字段的表单必须分组；可选的高级字段放进默认收起的"高级"分组。 |
| 字段宽度 | 名称、路径、密钥、URL、多行文本：占满列宽。Select：自然宽，最小 200、最大 320。数值：120（带单位后缀）。路径行：路径输入弹性填充且 `min_w_0()`，"选择…"按钮自然宽，窄时换到下一行。 |
| 多行 | 明确要求多行的值（参数、环境变量、提示词）用 Textarea，最少 3 行，不用单行输入。 |
| 占位文字 | 示例值或格式（`例如 npx -y @modelcontextprotocol/server`），不重复标签文字。空的可选数值显示"继承"或单位提示。 |
| 只读值 | 用 `Body` 文字或 Code 文字显示，不用禁用的输入框。空值显示 `—`。 |
| 宽度上限 | 页面表单在 `layout.reading_width` 720 列内；弹窗表单占满弹窗内宽。 |

### 校验时机

1. 输入过程中不报错。
2. 字段失焦后校验格式；某字段已显示错误后，改为输入时实时校验，输入合法立即清除错误。
3. 提交时校验全部字段，一次性显示全部错误，焦点移到第一个无效字段；用户输入全部保留。
4. 需要网络的校验（测试连接、获取模型）由显式按钮触发，结果显示在按钮旁边或字段下方。
5. 主操作在"无效"时保持可点，点击即显示全部错误；只有"未修改"或"正在提交"时禁用。单字段弹窗（重命名）在字段为空时禁用主操作，并用 Tooltip 说明原因。

### 保存与应用

| 场景 | 模型 |
| --- | --- |
| Switch、Select、SegmentedControl、Slider 等即时设置 | 立即生效，无保存按钮；失败时回滚控件并在行内显示错误 |
| 设置卡中的文本字段组 | 显式保存：卡片底部右侧 `还原`（Ghost）+ `保存`（Primary）；只有修改后才可用；未修改时 `保存` 禁用而不是隐藏，位置不变 |
| 弹窗表单 | `创建` / `保存` 提交；`取消` 放弃；有修改时按 Esc 或点遮罩先确认"放弃更改？" |
| 正在提交 | 主操作进入多状态按钮的"进行中"，其余字段保持可编辑但不再提交；完成后关闭弹窗或显示行内结果 |

一屏只有一个实心主按钮：设置页多个卡片各自有保存时，只有有修改的那张卡的 `保存` 是 Primary，其余为禁用。

### 破坏性操作

- 弹窗页脚：危险动作放在**左侧**，样式为 `DangerOutline`；`取消` 与主操作在右侧，主操作最靠右。危险动作不出现在页脚中间。
- 设置页的破坏性操作集中在页面或卡片底部的"危险区"分组，按钮为 `DangerOutline`。只有 AlertDialog 中的确认按钮使用实心 `Danger`。
- 没有可删除的内容时，删除按钮禁用（例：本地记忆为空）。
- 确认文案写明对象与范围：`删除 3 个节点`、`删除"Night Courier"的本地记忆`。不提供"全部批准"（`crates/ui/AGENTS.md` "Explicit destructive confirmation"）。

### 弹窗结构

| 区 | 规则 |
| --- | --- |
| 标题区 | 标题 `ModalTitle` 16/22 600，纯文本（Kit 由 `.title()` 文本派生可访问名称）；可选副标题 `Body` `text.secondary`，用于对象名或后果说明；危险确认在标题左侧放 32 px `status.danger_surface` 圆形图标容器。不出现两行标题。 |
| 正文 | 内距 20（Precision）/ 24（Tactile）；标题到首个字段 16；字段间 12 |
| 页脚 | 统一 DialogActions：底色 `surface.sunken`，上边 `border.subtle`，内距 12 × 16（Tactile 12 × 20），按钮间 8，右对齐；左侧可放一个次要或危险动作 |

## 导航与侧栏

### 全局侧栏

- 结构：品牌行（Logo + 名称 + 折叠按钮）→ 搜索入口（打开命令面板）→ 主导航 → `最近打开` 分组 → 底部工作区行。设置页使用**同一个**侧栏组件，主导航换成设置分区，顶部为"返回"行。
- 导航项 NavItem：30 高（Precision）/ 34（Tactile），图标 16 + 文字 `Navigation` 13/18，左右内距 10，圆角 `radius.md`。选中：`state.selected` 底 + `accent.text` 文字与图标 + 500 字重；悬停 `state.hover`；键盘焦点 2 px 内嵌焦点环（侧栏会裁切外环）。
- 导航项与"最近打开"项共用同一左缘：图标列 16 宽，状态点放在图标列内居中。
- 计数（项目数）用 `Metadata` 右对齐。

### 折叠与展开

| 项 | 规则 |
| --- | --- |
| 形态 | 展开 `layout.sidebar_width` 232；折叠为 `layout.rail_width` 52 的图标栏，只显示图标，名称放入 Tooltip；`最近打开` 在图标栏中隐藏 |
| 触发 | 品牌行的折叠按钮；快捷键 macOS `Cmd+\`、其他平台 `Ctrl+\`；命令面板命令"切换侧栏" |
| 动效 | Kit `Sidebar` 的 `collapsible` 图标模式，宽度裁切过渡 200 ms `ease_in_out_cubic`（Kit 内置，`gpui-component-0.12.0/src/sidebar/mod.rs:30`），内容在目标宽度上直接排版、不逐帧重排；文字随裁切消失，不单独位移 |
| 减弱动效 | 立即到位（`EffectTransition` 经 `with_animation`，`gpui-base-0.12.0/src/animation.rs:221-231`） |
| 记忆 | 折叠状态与拖拽宽度持久化到界面偏好 |
| 窄窗 | 窗口宽 < 1100 时默认折叠为图标栏；用户展开后覆盖在内容上方，点外部收回 |
| 拖拽调宽 | 拖拽期间只更新预览宽度，松手提交一次；双击分隔线恢复默认宽 |

工作区左侧文件面板、AI 侧栏遵循同一套折叠规则：左面板 `Cmd/Ctrl+B`、AI 侧栏 `Cmd/Ctrl+J` 切换（`crates/ui/src/workspace/workspace.rs:36-37`），宽度范围、让位顺序与持久化见 [页面布局 · 分栏](LAYOUT.md#分栏)。

### 标签与面包屑

- 工作区顶栏面包屑：`项目名 / 文件名`，`Control` 13 字号，项目名 500、文件名 400，可点击段为链接样式。
- 文档标签：实底圆角变体（[设计规范 · 切换、导航与工具栏](DESIGN_SPEC.md#切换导航与工具栏)），每个标签有关闭按钮；未保存时关闭按钮位置显示圆点，悬停时变为关闭按钮。

## 列表、表格与卡片

| 形态 | 何时 | 规则 |
| --- | --- | --- |
| 列表 | 单一主属性、可扫读的条目（文件树、搜索结果、最近项目、菜单） | 行高按 Size 表 `list_row_height`；可交互行不低于 22；左侧图标列、右侧尾部操作列稳定 |
| 表格 | 多属性比较（模型、日志、MCP 服务器） | 行高按 `table_row_height`；表头固定、`surface.sunken`、`Caption` `text.secondary`；数值、时间、ID 用 `Metadata`；状态列用 StatusBadge；空值 `—`；第一列 500 字重 |
| 卡片网格 | 视觉对象（项目、素材、快速开始） | 卡片最小宽 240（项目）/ 素材按密度 120 / 180 / 260（[媒体呈现 · 视图与密度](MEDIA.md#视图与密度)），列数 = floor((可用宽 + 间距) / (最小宽 + 间距))，列宽等分；项目少于列数时保持列宽、不拉伸；间距 16 |

规则：

- 同一表面内部的行分隔用 `border.hairline`，不再加外框；卡片内的表格不再套带边框容器。
- 表格行可展开时：chevron 在行首，展开区缩进到第二列起点，底色 `surface.sunken`，左侧 2 px `border.default` 竖线。
- 超过 200 行的集合用虚拟列表（`uniform_list` 或 Kit `DataTable`），选择按领域 ID 保持，不按索引。
- 悬停才出现的行内操作只能是别处可达命令的快捷入口；项目卡"…"按钮静止时隐藏，悬停或键盘焦点进入卡片时出现。
- 密度：Precision 默认 `Size::Small`，Tactile 默认 `Size::Medium`；同一页面不混用两档行高。

## 交互状态

状态优先级：禁用 > 按下 > 悬停 > 默认；选中是持久状态，与前四者叠加；键盘焦点独立绘制，与悬停、选中同时可见。悬停与按下覆层是即时的离散样式；选中、开关、启用状态的变化按 `motion.normal` 过渡（见 [设计语言 · 可行性边界](DESIGN_LANGUAGE.md#gpui-可行性边界)）。光标规则见 [设计语言 · 光标](DESIGN_LANGUAGE.md#光标)。

| 组件族 | 悬停 | 按下 | 键盘焦点 | 选中 / 打开 | 禁用 | 加载 |
| --- | --- | --- | --- | --- | --- | --- |
| Primary 按钮 | `accent.hover` | `accent_pressed()`；Tactile 去掉 Control 投影 | 外扩 2 px 焦点环，与填充之间留 2 px 表面色间隙 | — | Kit 禁用样式（主色 15% 底、`muted_foreground` 50% 字），不再叠加整体不透明度；Tooltip 说明原因 | 多状态按钮的"进行中" |
| Outline / Default 按钮 | `raised` + `state.hover` | `raised` + `state.pressed`；去掉 Control 投影 | 外扩焦点环 | — | 同上 | 同上 |
| Ghost / 图标按钮 | `state.hover` | `state.pressed` | 外扩焦点环 | 工具切换：`state.selected` + `accent.text` | 同上 | 图标换为 Spinner |
| Danger / DangerOutline | 基色 + `state.hover` | 基色 + `state.pressed` | 外扩焦点环 | — | 同上 | — |
| 输入、Select、Textarea | 描边换 `border.strong` | — | 2 px `border.focus` 描边（替换原描边，不外扩） | Select 打开时 chevron 翻转 | `state.hover` 底，文字 `text.muted`，无描边 | 尾部 Spinner |
| 列表行、导航项、表格行 | `state.hover` | `state.pressed` | 2 px 内嵌焦点环 | `state.selected` + `accent.text`（导航、树）或仅底色（表格） | `text.muted`，无悬停 | — |
| 交互卡片 | 描边 `border.strong` + `Elevation::Node`；隐藏的"…"出现 | `state.pressed` 覆层，投影去掉 | 外扩焦点环，圆角 +2 | 2 px `accent.default` 描边 | 不出现 | 封面上 Shimmer |
| SegmentedControl | 未选中项 `state.hover` | `state.pressed` | 选中项外扩焦点环 | `surface.raised` + Control 投影 + `text.primary` 500；指示器滑动 | 整体 Kit 禁用 | — |
| Underline Tab | `text.primary` | — | 内嵌焦点环 | 2 px `accent.default` 下划线 + 500 | `text.muted` | — |
| 菜单项 | `state.hover` | `state.pressed` | 键盘高亮同悬停 | 勾选标记 | `text.muted`，无悬停 | — |
| Switch / Checkbox / Radio | 轨道或框描边 `border.strong` | — | 外扩焦点环 | 开态 `accent.default`；拇指与勾选用 `spring_control` | Kit 禁用 | — |
| 画布节点 | 描边 `border.strong`，端口放大并显示 | — | 2 px `border.focus` | 2 px `accent.default` 描边 + `accent.glow` 外光 | — | 头部右侧 Spinner 12 |
| 画布端口 | 9 px 空心高亮，`canvas.edge_active` 描边 | — | — | 拖线时可连接端口 `accent.default`，不可连接端口 35% 不透明度 | — | — |
| 画布连线 | 2 px，`canvas.edge_active` | — | — | 活动：`accent.glow` 辉光 | — | — |

焦点环统一：宽 `focus_ring_width()` 2 px、颜色 `border.focus`；可外扩时外扩 2 px（圆角 +2），被容器裁切的场景（侧栏、表格、菜单、滚动列表）改为内嵌。焦点环只在键盘导航时出现（`focus_visible`，`gpui-pre-0.3.15/src/elements/div.rs:1342`）。

## 空、加载、错误与成功

| 状态 | 规则 | 组件 |
| --- | --- | --- |
| 首次为空 | 说明这里会出现什么 + 一个下一步动作。页面级：32 px 图标在 64 px `accent.subtle` 圆形容器中，标题 `SectionTitle`，说明 `Body` 至多两行，一个按钮；页头已有同名主按钮时，空状态按钮用 Outline 或改为补充动作（如"打开示例项目"）。容器高度由父级决定，内容在可用区域的上 40% 处 | EmptyState Page |
| 区域内为空 | 一行说明 + 可选的文字链接动作；不占满整个侧栏高度，下方留给后续内容 | EmptyState Inline |
| 搜索 / 筛选无结果 | 写明当前条件，给"清除筛选"；与"没有数据"区分 | EmptyState Inline + 清除按钮 |
| 功能不可用 | 说明原因与替代路径；不链接到另一个同样不可用的页面 | InlineAlert Info |
| 加载 < 300 ms | 不显示加载指示 | — |
| 加载，形状已知 | 骨架（Kit `Skeleton`），只在首次加载 | Skeleton |
| 加载，形状未知或局部 | Spinner 16，放在将出现内容的位置 | Spinner |
| 长任务 | 分段进度 + 当前阶段名 + 取消 | StageProgress |
| 错误（区域） | 发生了什么 + 怎么恢复 + `重试`；保留已加载内容 | InlineAlert Danger |
| 错误（字段） | 字段下方 | Field `error` |
| 成功 | 结果可见时不额外提示；结果不可见时用图标确认或 Toast | IconConfirm / Toast |

## 键盘与无障碍

- 每个指针可达的操作都有键盘路径。Tab 在控件间移动；列表、表格、树、菜单内用方向键；←/→ 展开收起树节点。
- 主命令用 `Cmd`（macOS）/ `Ctrl`（其他）+ 字母；快捷键出现在菜单项尾部和 Tooltip 中，用 Kit `Kbd`，文字为当前平台的修饰键符号；同一屏不混用 `⌘` 与 `Ctrl`。
- 菜单项显示该命令已注册的快捷键；常用命令缺少绑定时补全：复制节点 `Cmd/Ctrl+D`、重命名 `F2`、删除 `Delete`、关闭标签 `Cmd/Ctrl+W`、重新打开标签 `Cmd/Ctrl+Shift+T`。新增绑定前检查与现有绑定及文本编辑快捷键不冲突。
- Dialog 中 Enter 触发主操作（焦点不在 Textarea 时），Esc 等于取消；打开时焦点进入第一个字段，关闭后回到触发器。
- 图标按钮必须有可访问名称；状态不能只靠颜色表达，状态点旁必须有文字或 Tooltip。
- 文字对比：正文 ≥ 4.5:1，`text.muted` 只用于辅助文字（主题对比测试位于 `library/theme/src/contrast.rs`）。
- 尊重系统减弱动态效果，见 [设计语言 · 减弱动效](DESIGN_LANGUAGE.md#减弱动效)。
- 可见文字全部本地化（`t!(...)`），可访问名称可保持英文（`crates/AGENTS.md` 组件设计第 5 条）。

## 动效落点

模式参数见 [设计语言 · 动效模式](DESIGN_LANGUAGE.md#动效模式)。未列出的位置不加动效。

| 模式 | 使用位置 |
| --- | --- |
| 浮层出入 | 全部 Dialog / AlertDialog（FadeSlide）；命令面板与快速打开（即时出现、淡出）；菜单、Popover、Tooltip（即时） |
| 状态色过渡 | 导航与列表选中底色、开关轨道、主按钮由禁用变为可用（如 AI 发送、新建项目"创建"）、保存状态点 |
| 滑动指示器 | SegmentedControl（网格 / 列表、全部 / 需处理、比例、时长、语言、Files / Outline / Assets / Skills）；设置页 Underline Tabs |
| 内容换位 | 设置模型页"列表 → 详情"；供应商配置弹窗"配置 → 已配置"；素材预览图像 ↔ 视频切换；工作区画布 ↔ 文档分栏切换 |
| 展开收起 | 日志行详情；Agent 工具调用卡；表单"高级"分组；文件树文件夹（只旋转 chevron，子项即时出现） |
| 共享元素 | 素材卡缩略图 → 素材预览；Agent 工具调用行 → 详情。项目卡 → 工作区只做交叉淡入 |
| 多状态按钮 | 画布 RunBar 运行（空闲 → 运行中 → 待核对）；AI Composer 发送（发送 → 生成中可停止）；导出诊断包；供应商"获取模型" |
| 分段进度 | Agent 运行阶段（`StageCode`）；导出诊断包；获取模型列表 |
| 按住确认 | 删除选中的多个节点、删除会话、从素材库移除素材（均配撤销 Toast） |
| 图标确认 | 复制消息、复制代码块、复制路径、导出完成 |
| 输入拒绝 | 添加连接器测试连接失败；供应商密钥校验失败 |
| 首次揭示 | 首页首次绘制的问候、Composer、快速开始、继续创作 |
| 加载与思考 | AI 思考中、节点估价中、模型列表获取中 |
| 活动连线 | 画布运行中的连线与选中节点相连的连线 |
