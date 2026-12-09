# Openflow 界面目标

本文按界面列出每个路由和浮层需要达到的目标与表现力定位，每条都指向实现它的共享组件（[组件接口](COMPONENTS.md)）或令牌（[设计语言](DESIGN_LANGUAGE.md)）。规则本身由 [交互规范](UX_GUIDELINES.md) 拥有，这里只写落到具体界面上的结果。界面名与 `ui_snapshot` 的路由和浮层 slug 一致（`crates/ui/README.md`），验收时按 slug 重新截图对照。

## 页面原型与表现力

每个界面的构图原型见 [页面布局 · 页面原型](LAYOUT.md#页面原型)，表现力级别见 [设计语言 · 表现力分级](DESIGN_LANGUAGE.md#表现力分级)。"个性来源"一列是该界面区别于其他界面的元素，验收时按 [防止千篇一律](DESIGN_LANGUAGE.md#防止千篇一律) 的剪影测试检查。

| 界面 | 原型 | 级别 | 个性来源 | 表现元素（≤ 上限） |
| --- | --- | --- | --- | --- |
| `home` | A 首页 | E3 / E2 / E1 | 问候英雄区 + 输入框；"继续创作"封面特色行 | HeroHeader（`hero_wash` + `Display`）、FeatureRow、输入框聚焦辉光 |
| `welcome` | H 向导 | E3 | Vivid 生成图形占右半屏 + `Hero` 标题 | GenerativeArt、`Hero`、首次揭示 |
| `projects` | B 浏览 | E1 | 首屏"最近打开"特色行，封面主导的卡片 | FeatureRow |
| `assets` | B 浏览 | E1 | 类型计数条（分类色点）+ 媒体优先网格，可切换等高行 | 类型计数条 |
| `plugins` | B 浏览 | E1 | 标准页头，有意保持朴素 | 0 |
| `truman-map` | F 画布（预览优先） | E2 | 按画幅比例显示的预览画面占据主体 | 预览画面（作品，不计数）、生成按钮 `accent_gradient()` |
| 工作区画布 | F 画布 | E2 | 分类色节点、活动辉光；空画布为 E3 空状态 | 活动辉光、生成按钮；空画布时 GenerativeArt |
| 工作区文档 | E 编辑 | E1 | 居中阅读列 | 0 |
| AI 助手 | 侧面板 | E1；空会话 E3 | 空会话品牌氛围 | BrandBackdrop（仅空会话） |
| 媒体查看器 | G 全屏媒体 | E2 | 中性底上的作品 | 生成揭示 |
| 设置各页 | D 设置 / C 详情 | E0 | 无，作为对比 | 0 |

## 全局外壳

| 目标 | 组件 / 令牌 |
| --- | --- |
| 侧栏选中项改为 `state.selected` 底 + `accent.text`，不再是大块饱和色；导航项、最近打开项的图标列与文字起点对齐到同一左缘 | NavItem、AppSidebar |
| 侧栏可折叠为 52 宽图标栏，快捷键与命令面板命令可达，状态持久化 | AppSidebar、`layout.rail_width` |
| 底部工作区行补圆形头像标记，与导航项同内距 | NavItem |
| 设置页与主界面使用同一侧栏组件，设置分区带图标，顶部为"返回"行 | AppSidebar |
| 按钮与菜单项不再显示手形光标 | 删除 `design.rs:296` `clickable` |
| 修饰键符号按平台统一（macOS `⌘`，其他 `Ctrl`），同屏不混用 | Kit `Kbd` |
| 窄窗阈值由 900 改为 1100（现值小于最小窗口宽，自动折叠从不触发）；Compact 下侧栏为图标栏，展开时覆盖内容 | `crate::layout` WindowClass、[页面布局 · 窗口尺寸](LAYOUT.md#窗口尺寸) |
| 侧栏底部在有后台任务时显示任务入口，有音频在播放时显示迷你播放器 | TaskCenterButton、MiniPlayer |
| 概念图标统一：素材库 `Images`、插件 `Puzzle`、白模预演 `Box`；设置分区"文本模型"改 `Cpu`、"媒体模型"改 `Clapperboard` | ConceptIcon、[图标与插画 · 概念与图标](ICONOGRAPHY.md#概念与图标) |
| `F6` / `Shift+F6` 在区域间循环焦点；非焦点区域的选中项显示为非活动选中 | [页面布局 · 多面板焦点](LAYOUT.md#多面板焦点) |

## 路由

### `home` 首页

| 目标 | 组件 / 令牌 |
| --- | --- |
| 问候区为 E3 英雄区：问候用 `Display`，副句 `Body` `text.secondary`，背后 `hero_wash()`；命令面板按钮与标题行垂直居中；Short 高度下问候降为 `PageTitle` | HeroHeader |
| Composer 下增加"试试："建议芯片（3–4 条，点击填入）；底部工具条附件、项目、模型三个控件同高，"开始创作"与它们同高 | Kit `Tag` 作为芯片、`size_metrics` |
| Composer 聚焦时为全屏唯一的英雄元素：描边换 `border.focus` 之外加 `accent.glow` 外光 | `accent_glow()` |
| 快速开始四张卡改为图标在上、标题与单行描述在下，描述单行省略，四卡等高 | Surface Interactive、`category()` 着色图标 |
| 快速开始首卡跨两列，其余为小卡；与"继续创作"构图不同 | `col_span(2)`、[页面布局 · 打破默认网格](LAYOUT.md#打破默认网格) |
| 继续创作为特色行：最近项目大封面跨 2 × 2，右侧 3 张小卡；一个项目时只显示大卡；Compact 下改为横向滚动行 | FeatureRow、CoverArt、HorizontalScroller |
| 活动栏顶部为"开始使用"清单（连接模型、创建项目、第一次生成），全部完成或关闭后消失；Compact 下活动栏移到主列下方 | [通用模式 · 首次运行](PATTERNS.md#首次运行与空项目) |
| 附件显示为 AttachmentChip，图片带 56 缩略图 | AttachmentChip |
| 右侧活动栏：任务与动态为空时使用 Inline 空状态并给出动作（"新建项目""打开示例"），不留大片空白；提示卡改为普通卡面 + 左侧 3 px 色条 | EmptyState Inline、Surface |
| "全部 / 需处理"使用 SegmentedControl，选中项清晰可辨 | SegmentedControl |
| 首次绘制时区块错峰揭示 | 首次揭示模式 |

### `projects` 项目

| 目标 | 组件 / 令牌 |
| --- | --- |
| 页面骨架、标题 + 计数（"项目 24"，筛选后"12 / 24"）、页头动作与内容列右缘对齐；内容最大宽 1440 | PageScaffold `Browse`、`.count()` |
| 首屏、未筛选、按最近排序时第一行为特色行（最近打开的项目大封面） | FeatureRow |
| 取消每页 12 项的分页（`home/projects.rs:27`），改为虚拟化滚动；返回时恢复滚动位置 | MediaGrid 的网格实现、ScrollRegion |
| 搜索框带放大镜并与排序选择器同高；状态筛选放在同一工具行左侧分组 | SearchField、`size_metrics` |
| 网格 / 列表切换为带 Tooltip 的图标 SegmentedControl | SegmentedControl |
| 项目卡：生成封面、深色下有清晰边框、悬停描边加强并投影、"…"按钮仅悬停或焦点时出现且与标题垂直居中 | CoverArt、Surface Interactive |
| 列表视图行使用 SimpleTable，44 高，状态列 StatusBadge | SimpleTable、StatusBadge |
| 总数显示在页头计数中，不再放页脚 | PageScaffold `.count()` |
| 无项目时 Page 空状态；有筛选无结果时 Inline 空状态 + 清除筛选 | EmptyState |

### `welcome` 欢迎

| 目标 | 组件 / 令牌 |
| --- | --- |
| 向导原型首步：左侧内容列（Logo 48、`Hero` 标题、一句价值说明、新建项目 Primary、打开文件夹 Outline），右半屏 Vivid 生成图形；Compact 下生成图形退到内容后方作背景 | HeroHeader、GenerativeArt、`TypographyRole::Hero` |
| 后续步骤：连接模型供应商（可跳过）→ 创建第一个项目或打开示例；每步一个主操作，"跳过"在右上 | [页面布局 · 向导与引导](LAYOUT.md#h-向导与引导) |
| 侧栏已有最近项目时，欢迎卡第三个动作为"继续上次的项目" | NavItem 数据 |
| 语言切换与侧栏品牌行同一基线，字号 `Control` | Kit `DropdownMenu` |

### `workspace` 工作区外壳

| 目标 | 组件 / 令牌 |
| --- | --- |
| 顶栏面包屑 13 号（项目名 500、文件名 400）；"历史""分享"为 Ghost 图标 + 文字按钮；"运行"为唯一 Primary | Kit `Breadcrumb`、Kit `Button` |
| 保存状态只在顶栏显示一处（状态点 + 文字），状态栏不重复；保存中 → 已保存时状态点颜色过渡，2 s 后回到中性 | StatusDot、状态色过渡 |
| 文档标签为实底圆角变体，带关闭按钮，未保存时显示圆点 | `tab_style` 迁移到 Kit Tab 投影 |
| 左侧文件面板去掉外框，过滤框带图标，Files / Outline / Assets / Skills 为 Underline Tabs，补"大纲"分组 | Row、SearchField |
| 状态栏分隔符统一为 ` · `，缩放比例只在缩放条显示；"N 个任务运行中"改为任务入口，点击打开任务 Popover | 状态栏、TaskCenter |
| 三栏改用 AppSplit：双击分隔线恢复默认，空间不足先收起右面板；Compact 下两侧面板不同时显示，手动打开的面板以覆盖层出现 | AppSplit、OverlayPanel |
| 文档编辑器有焦点时 `Cmd/Ctrl+B` 只做加粗，不切换左面板（`workspace/workspace.rs:36` 与 `library/rich-text/src/editor.rs:509` 冲突） | [页面布局 · 多面板焦点](LAYOUT.md#多面板焦点) |

### 画布（`workspace` 中的画布区）

| 目标 | 组件 / 令牌 |
| --- | --- |
| 端口直径随缩放变化：`6 × zoom` 夹到 4–8，默认实心 `canvas.port` 40%；节点悬停或拖线时变为 9 px 空心高亮 | `library/node-graph/src/render.rs:39-40` `PORT_DIAMETER_PX` 改为由缩放计算 |
| 连线从输出端口水平引出、水平进入输入端口，控制点水平偏移不小于两端距离的 40%，不穿过卡片主体 | `render.rs` `paint_edge` |
| 节点卡：Node 投影、`radius.md`、2 px 分类色顶部色条、头部只保留分类图标 + 标题；状态点并入图标右下角；"输入 / 输出"标签与操作图标只在悬停时出现；估价中显示 12 px Spinner | `category()`、StatusDot、`canvas/node_card.rs` |
| 选中节点 2 px `accent.default` 描边 + `accent.glow` 外光 | `accent_glow()` |
| 活动连线辉光，运行开始时一次亮点 | 活动连线模式 |
| 深色非活动连线降到 `canvas.edge` 70% 不透明度 | [设计语言 · 待定问题](DESIGN_LANGUAGE.md#待定问题) #4 |
| 缩放条"适配"改为图标按钮；右下显示小地图（`node_graph::MiniMap`），整图可见时自动隐藏 | FloatingToolbar、IconButton、[通用模式 · 画布交互](PATTERNS.md#画布交互) |
| 工具条增加"吸附到网格"开关；拖动节点时显示对齐参考线 | [通用模式 · 画布交互](PATTERNS.md#画布交互) |
| 图像节点按原比例显示（高 124–293，Contain），视频节点显示封面帧、时长与悬停预览，音频节点显示波形；节点删除按钮图标改为 `Trash` | MediaFrame、Waveform、ConceptIcon |
| 生成节点结果区为 GenerationFrame，七种状态完整；用户正在看的结果完成时辉光级庆祝；首个项目、首次生成为粒子级 | GenerationFrame、Celebration |
| 空画布为 E3 空状态：生成图形、"从一句话开始"输入框、三个起始模板 | EmptyState `.art()`、GenerativeArt |
| 缩略图解码按显示尺寸 × 缩放因子取阶梯档，替代固定 160 档 | MediaFrame、[媒体呈现 · 尺寸](MEDIA.md#尺寸) |
| RunBar 运行按钮为多状态按钮 | MultiStateButton |

### 文档（`workspace` 中的文档区）

| 目标 | 组件 / 令牌 |
| --- | --- |
| 头部与底栏使用 SectionHeader 与状态栏规则 | SectionHeader |
| 正文为居中 720 阅读列，宽内容可到 960；文档工具栏 40 高固定在顶部 | [页面布局 · 编辑页](LAYOUT.md#e-编辑页) |
| 外部修改提示改为文档区顶部的 InlineAlert（Warning），带"重新载入" | InlineAlert |
| 保存冲突、覆盖磁盘版本为 Destructive AppDialog，写明后果 | AppDialog |
| 画布 ↔ 文档分栏切换使用内容换位 | 内容换位模式 |

### `assets` 素材库

| 目标 | 组件 / 令牌 |
| --- | --- |
| 文件夹面板与内容区底边对齐；面板 216 宽（`home/assets.rs:40`）、标题 `Eyebrow`、行用 Row；内容区宽 < 900 时隐藏 | Row、PageScaffold `Browse` |
| 筛选栏：搜索、类型筛选、排序为左侧一组，视图（网格 / 等高行 / 列表）与密度在右，导入按钮在页头；控件同高 | FilterBar |
| 页头下为类型计数条：每种类型一个分类色点 + 数量，点击即筛选；这是素材页区别于项目页的个性来源 | `category()`、FilterBar |
| 网格三档密度（120 / 180 / 260）；文字在图片下方，不覆盖素材；非图片类型显示类型图标（视频 `Film`、音频 `AudioLines`） | MediaGrid、MediaCard、ConceptIcon |
| 详情栏 300 宽、可调 260–420，内容区 < 1100 时以覆盖层出现；元数据用 MediaInfo，生成素材显示来源 | AppSplit、OverlayPanel、MediaInfo |
| 整个网格区是拖放目标；多选时筛选栏换为 SelectionBar，批量删除用按住确认 | DropZone、SelectionBar、HoldToConfirmButton |
| 缓存条目上限按字节预算计算，不再固定 64 项 | `ThumbnailCache`、[媒体呈现 · 性能](MEDIA.md#性能) |
| 面包屑与计数分两种灰度，间距 12 / 16 | `text.secondary` / `text.muted` |
| 空素材库使用 Page 空状态，按钮为"打开示例素材"或 Outline 的导入（页头已有 Primary 导入）；拖放提示收进空状态描述 | EmptyState Page |
| 素材卡悬停描边加强，类型角标用分类色；选中框画在图片外侧，不叠选中色覆层 | MediaCard、`category()` |
| 预览改为 MediaViewer：从卡片位置过渡打开、中性媒体底、首尾不循环、`Cmd/Ctrl` + 滚轮缩放、无修饰滚轮平移、胶片条与信息栏、对比模式 | MediaViewer、CompareView、[媒体呈现 · 预览与查看器](MEDIA.md#预览与查看器) |
| 视频在查看器内播放，替换只弹 AlertDialog 的现有实现（`home/asset_viewer.rs:505-549`）；网格卡片显示封面帧、时长与悬停预览，音频卡片显示波形与播放按钮；编码不受支持时在查看器内显示 InlineAlert 与"用默认应用播放" | MediaViewer、VideoPlayer、Waveform、[媒体呈现 · 视频](MEDIA.md#视频) |
| 缩略图与查看器解码应用 EXIF 方向；查看器不再经 PNG 重新编码 | MediaFrame |

### `plugins` 插件

| 目标 | 组件 / 令牌 |
| --- | --- |
| 去掉写死 402 高的空盒；此构建不可用时显示 InlineAlert Info，说明原因与可用的替代（连接器页） | InlineAlert、PageScaffold |
| 保持标准页头与规则网格（最小卡宽 280），不加特色行：插件页是 E1 中的朴素页，与项目、素材形成对比 | PageScaffold `Wide` |

### `truman-map` 白模预演

| 目标 | 组件 / 令牌 |
| --- | --- |
| 预览优先：所选画幅的预览画面 Contain 居中占据主体，表单在预览下方的 720 列内；生成按钮用 `accent_gradient()` | [页面布局 · 画布页](LAYOUT.md#f-画布页)、MediaFrame |
| 字段标签与占位符分开：标签"场景描述"，占位符给示例 | Field |
| 比例、时长使用 SegmentedControl，选中清晰 | SegmentedControl |
| 页面有明确主操作；编辑器不可用时主操作禁用并在 Tooltip 与 InlineAlert 中说明 | InlineAlert、Kit `Button` |

### AI 助手（`workspace` 中的 AI 侧栏）

| 目标 | 组件 / 令牌 |
| --- | --- |
| 空会话使用品牌氛围 + 标题 + 3 张建议卡（可点击填入 Composer） | BrandBackdrop、Surface Interactive |
| Composer 底栏：左侧模型选择器，右侧上下文用量读数（`Metadata`）与发送按钮；发送为多状态按钮，生成中可停止 | MultiStateButton、`TypographyRole::Metadata` |
| 发送按钮由禁用变为可用时颜色过渡 | 状态色过渡 |
| 运行阶段用分段进度；工具调用卡可展开；复制消息与代码块用图标确认 | StageProgress、Disclosure、IconButton `.confirming()` |
| 卡片统一为 Surface Inset，不再各自设置边框 | Surface |
| 思考中为三点脉冲，窗口失焦停止；完成后思考卡折叠为"思考了 12 s" | 加载与思考模式、[通用模式 · AI 对话](PATTERNS.md#ai-对话) |
| 用户向上滚动后停止自动跟随，出现"跳到最新"；限流错误显示倒计时，到时变为"重试" | [通用模式 · AI 对话](PATTERNS.md#ai-对话) |
| 消息中的图片按 320 × 240 内原比例显示，点击打开 MediaViewer；对项目对象的引用显示为链接 Chip | MediaFrame、MediaViewer |

### 设置

所有设置页：PageScaffold `Reading`；卡片为 Surface Card + SectionHeader；即时设置为 SettingRow；文本字段组为 Field + FormActions；一屏最多一个 Primary；破坏性操作在"危险区"。设置是 E0 表面：不使用渐变、生成图形、`Display` 字号与庆祝，空状态只用图标。


| 路由 | 目标 | 组件 / 令牌 |
| --- | --- | --- |
| `settings-general` | 每行补一句说明；行高一致；语言、明暗为 SegmentedControl；开关关态轨道有 `border.strong` 描边 | SettingRow、SegmentedControl |
| `settings-text-models` | 卡头只有一个 Primary（添加供应商），编辑供应商进入行菜单；表格同字号、第一列 500；空值 `—`；选中行后详情在表格下方以内容换位出现 | SimpleTable、AppMenuItem、内容换位 |
| `settings-media-models` | 供应商筛选与类型筛选合并为一行：类型为 SegmentedControl，供应商为 Select；状态列 StatusBadge；表格有行线与悬停 | SegmentedControl、StatusBadge、SimpleTable |
| `settings-appearance` | 风格、配色、明暗改为带 ThemePreview 的 ChoiceCard；强调色为 ColorSwatch；界面缩放滑杆轨道可见；自定义颜色输入前有色块；"恢复默认"在卡片底部分隔线之后；增加"减弱动态效果"三态设置 | ChoiceCard、ThemePreview、ColorSwatch、[待定问题](DESIGN_LANGUAGE.md#待定问题) #7 |
| `settings-personalization` | 记忆为空时用 Inline 空状态而不是占位文字；"删除本地记忆"为 DangerOutline 放在危险区，无记忆时禁用；两张卡按钮位置与语义一致 | EmptyState、FormActions |
| `settings-connectors` | 只有页头"添加连接器"为 Primary；MCP、A2A 空卡用 Inline 空状态并带添加入口；网页搜索摘要改为带标签的 Field 只读值（供应商显示名、单位）；浏览器路径带"选择…"按钮 | EmptyState、Field、FormActions |
| `settings-plugins` | 按钮文案写动作（"打开插件页"）；插件页不可用时不链接过去，改为 InlineAlert | InlineAlert |
| `settings-developer` | 只保留页面卡片中的一次确认，不再弹出内容相同的弹窗；确认卡带 Warning 图标 | InlineAlert Warning |
| `settings-developer-unlocked` | 提示词文本域显示内置提示词作为只读参考或占位；"保存"只在有修改时可用 | Field、FormActions |
| `settings-logs` / `settings-logs-seeded` | 表格直接铺在卡面上，不再套带边框容器，高度随内容；时间戳 `Metadata`；级别列 StatusBadge；展开 chevron 在行首，详情区缩进 + `surface.sunken` + 左竖线 | Kit `DataTable` 投影、StatusBadge、Disclosure |
| `settings-about` | 品牌卡使用品牌氛围；未配置更新源时"检查更新"禁用并在 Tooltip 说明；仓库行右侧显示地址；数据目录路径 `Code` 字体；"在访达中显示"按平台切换文案 | BrandBackdrop、Kit `Button`、`TypographyRole::Code` |

## 浮层

| slug | 目标 | 组件 / 令牌 |
| --- | --- | --- |
| `command-palette` | 挂在窗口根层，`scrim_soft` 遮罩，按窗口居中、顶边 12%；去掉每行重复的分组名，右列只放快捷键 | Surface Overlay、`scrim_soft()`、Kit `Kbd` |
| `quick-open` | 同上；文件行右侧显示相对路径（`text.muted` 单行省略）；结果少时面板高度随内容 | 同上 |
| `canvas-add-node-menu` | 右列为分类色小图标而不是重复的类型名；与工具条间距 4；搜索框焦点环内嵌 | Surface Floating、`category()`、SearchField |
| `canvas-context-menu` | 深色下边缘清晰（内高光）；整组图标列对齐；"添加节点"显示快捷键 | AppMenu、`floating_shadow()` |
| `canvas-node-context-menu` | 复制、删除都有图标与快捷键；菜单不盖住节点标题 | AppMenu |
| `workspace-file-tree-context-menu` | 全部条目有图标，重命名、删除显示快捷键 | AppMenu |
| `workspace-tab-context-menu` | 无图标时不预留图标列；补关闭与重新打开的快捷键；禁用项对比符合 `text.muted` | AppMenu |
| `hover-primary-button` | 悬停为 `accent.hover`，光标为箭头 | Kit `Button` 投影 |
| `new-project` | Form AppDialog Medium；页脚统一 DialogActions；禁用"创建"为 Kit 禁用样式并带原因 Tooltip；路径行同高；占位符给示例 | AppDialog、Field |
| `projects-rename` | Form AppDialog Small；统一顶边定位；名称主干预选 | AppDialog |
| `workspace-file-rename` | 同上，标题 `ModalTitle` 16；输入框有焦点环；预选文件名主干 | AppDialog |
| `workspace-file-delete-confirm` | Destructive AppDialog：危险图标、标题 `删除"画布1.json"？`、一句后果说明（是否删除磁盘文件、能否恢复）、按钮"删除文件" | AppDialog Destructive |
| `settings-add-connector` | Form AppDialog Large；全部上置标签；参数与环境变量为 Textarea；"导入 MCP JSON"放进默认收起的分组；测试连接失败用输入拒绝反馈 | Field、FormSection、输入拒绝模式 |
| `settings-text-provider-editor` | 页脚左侧"删除供应商"为 DangerOutline，右侧"取消 / 保存"；"获取模型"为多状态按钮放在模型字段旁；API 密钥说明放字段下方 | DialogActions、MultiStateButton、Field |
| `settings-text-model-editor` | 推理、协议用 SegmentedControl 或 Select，选中清晰；空数值字段占位"继承"并带 tokens 单位 | SegmentedControl、Field |
| `settings-media-configure` | 标题"配置 Snapshot Media"一行，供应商名不再作为第二个更大的标题 | AppDialog `subtitle` |
| `settings-media-cost-reminder` | 统一字段间距与上置标签；复选框焦点环不溢出弹窗内距；金额带货币前缀 | Field、焦点环 Inset 规则 |
| `settings-logs-export` | 标签与控件基线对齐（上置标签）；深色下弹窗边缘清晰；导出为多状态按钮 + 分段进度 | Field、`floating_shadow()`、MultiStateButton、StageProgress |
| **NEW** `media-viewer` | 需要在 `ui_snapshot` 中新增带固定素材的浮层；中性底、文件名与"3 / 24"、胶片条、信息栏；另截 `media-viewer-compare` 滑块对比 | MediaViewer、CompareView |
| **NEW** `task-center` | 新增浮层：两条运行中、一条排队、一条失败的任务，展示进度、取消与重试 | TaskCenter |
| Toast（全部） | Surface Floating + 左侧语气色条；动效来自令牌；按语气区分自动消失 | Toast |
