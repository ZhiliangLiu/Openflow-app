# Openflow 设计文档

本目录是 Openflow 桌面端的设计规范。先按下面的"文档地图"了解每份文档管什么，遇到具体问题时查 [场景索引](#场景索引)。

## 文档地图

| 文档 | 拥有的内容 | 什么时候读 |
| --- | --- | --- |
| [设计语言](DESIGN_LANGUAGE.md) | 原则、表现力分级、颜色与派生色、渐变、字体角色、材质与层级、圆角、间距、动效令牌与模式、庆祝、GPUI 可行性边界、已决定与待定问题 | 定义任何视觉或动效之前 |
| [设计规范](DESIGN_SPEC.md) | 30 个颜色令牌取值、几何与尺寸表、每个控件的量测值、Figma 对照 | 实现或检查一个控件的具体数值 |
| [交互规范](UX_GUIDELINES.md) | 组件选择、浮层层级、通知通道、表单、导航与侧栏、列表表格卡片、交互状态矩阵、空 / 加载 / 错误、键盘与无障碍、动效落点 | 决定"用哪个组件、在什么状态下长什么样" |
| [页面布局](LAYOUT.md) | 窗口尺寸分级、外壳区域、八种页面原型、宽度与栅格、区域间距、页头、工具栏、分栏、滚动与吸顶、打破网格、多面板焦点 | 搭一个页面或面板 |
| [媒体呈现](MEDIA.md) | 缩略图与比例、尺寸、视图与密度、加载与异常、AI 生成状态、查看器、视频、音频、元数据、选择、拖放、背景与色彩、性能 | 显示任何图片、视频、音频 |
| [通用模式](PATTERNS.md) | 搜索筛选排序、长列表、多选、拖放、撤销、快捷键与命令面板、右键菜单、长任务、AI 对话、文本渲染、首次运行、错误类别、文件选择、徽标与标签、身份、插画、图表、画布交互、多窗口、性能预算 | 实现跨页面反复出现的交互 |
| [图标与插画](ICONOGRAPHY.md) | 图标来源与风格、尺寸、颜色与状态、概念对照表、类型与状态图标、新增图标、品牌标记、生成图形插画 | 放一个图标、做空状态或占位图形 |
| [文案与格式](WRITING.md) | 语气、术语表、按钮 / 错误 / 空状态 / 确认文案、标点、数据格式、中英文差异 | 写任何可见文字或格式化数据 |
| [组件接口](COMPONENTS.md) | 共享组件的统一接口、每个组件的 API 与替代的旧代码、新增主题令牌及其向 gpui-kit 的投影 | 写代码之前确认该用哪个共享组件 |
| [界面目标](SCREENS.md) | 每个路由与浮层的验收目标、原型与表现力定位 | 改某个具体界面、做截图验收 |
| [工作包](WORK_PLAN.md) | 设计落地的工作包与验收 | 安排工作 |
| [评审清单](REVIEW_CHECKLIST.md) | 评审任何界面 diff 时逐项检查的清单，每项链接到它检查的规则；标出可机检的条目 | 每次界面改动后的代码评审 |

文档之间的优先级：数值以 [设计规范](DESIGN_SPEC.md) 为准；规则以拥有该主题的文档为准，其他文档只引用。截图验收使用 `ui_snapshot`（`crates/ui/README.md`），界面名与路由、浮层 slug 一致。

## 场景索引

### 页面与布局

| 我要… / 我遇到… | 规则 | 组件 |
| --- | --- | --- |
| 新建一个页面，不知道怎么构图 | [页面布局 · 页面原型](LAYOUT.md#页面原型) | PageScaffold、HeroHeader |
| 决定页面内容最大宽 | [页面布局 · 内容宽度与栅格](LAYOUT.md#内容宽度与栅格) | PageScaffold `.width()` |
| 页头放标题、计数、主操作、筛选 | [页面布局 · 页头结构](LAYOUT.md#页头结构) | PageScaffold、FilterBar |
| 页面在小窗口或超宽屏上变形 | [页面布局 · 窗口尺寸](LAYOUT.md#窗口尺寸)、[大屏与超宽](LAYOUT.md#大屏与超宽) | `crate::layout`、`container_query` |
| 加一个可拖拽调宽的侧面板 | [页面布局 · 分栏](LAYOUT.md#分栏) | AppSplit、OverlayPanel |
| 页头或表头要不要吸顶 | [页面布局 · 滚动与吸顶](LAYOUT.md#滚动与吸顶) | ScrollRegion |
| 想让某一行比其他卡片大 | [页面布局 · 打破默认网格](LAYOUT.md#打破默认网格) | FeatureRow |
| 键盘焦点在多个面板之间怎么走 | [页面布局 · 多面板焦点](LAYOUT.md#多面板焦点) | — |
| 一个快捷键在两个区域含义冲突 | [页面布局 · 多面板焦点](LAYOUT.md#多面板焦点) | — |
| 做向导或首次运行流程 | [页面布局 · 向导与引导](LAYOUT.md#h-向导与引导)、[通用模式 · 首次运行](PATTERNS.md#首次运行与空项目) | HeroHeader |

### 个性与视觉

| 我要… / 我遇到… | 规则 | 组件 |
| --- | --- | --- |
| 这个页面能不能用渐变、大字、插画 | [设计语言 · 表现力分级](DESIGN_LANGUAGE.md#表现力分级) | — |
| 页面看起来和别的页面一模一样 | [设计语言 · 防止千篇一律](DESIGN_LANGUAGE.md#防止千篇一律)、[界面目标 · 页面原型与表现力](SCREENS.md#页面原型与表现力) | FeatureRow、HeroHeader |
| 页面元素太多、显得吵 | [设计语言 · 表现力分级](DESIGN_LANGUAGE.md#表现力分级)（表现元素上限） | — |
| 给生成完成、首个项目做庆祝 | [设计语言 · 庆祝](DESIGN_LANGUAGE.md#庆祝) | Celebration |
| 项目没有封面 | [设计语言 · 生成图形](DESIGN_LANGUAGE.md#生成图形) | CoverArt、GenerativeArt |
| 选颜色：强调色、状态色、分类色 | [设计语言 · 颜色](DESIGN_LANGUAGE.md#颜色) | `AppTheme` |
| 选字号 | [设计语言 · 字体](DESIGN_LANGUAGE.md#字体)、[设计规范 · 字体](DESIGN_SPEC.md#字体) | `TypographyRole` |
| 卡片要不要边框、投影 | [设计语言 · 材质与层级](DESIGN_LANGUAGE.md#材质与层级) | Surface |
| 加动画 | [设计语言 · 动效模式](DESIGN_LANGUAGE.md#动效模式)、[交互规范 · 动效落点](UX_GUIDELINES.md#动效落点) | `crate::motion` |
| 某个效果 GPUI 做不到 | [设计语言 · GPUI 可行性边界](DESIGN_LANGUAGE.md#gpui-可行性边界) | — |
| 尊重"减弱动态效果" | [设计语言 · 减弱动效](DESIGN_LANGUAGE.md#减弱动效) | `crate::motion` |

### 图标与插画

| 我要… / 我遇到… | 规则 | 组件 |
| --- | --- | --- |
| 选一个图标表示某个概念 | [图标与插画 · 概念与图标](ICONOGRAPHY.md#概念与图标) | ConceptIcon |
| 图标多大、离文字多远 | [图标与插画 · 尺寸与间距](ICONOGRAPHY.md#尺寸与间距) | Kit `Icon` |
| 图标什么颜色、选中时怎么变 | [图标与插画 · 颜色与状态](ICONOGRAPHY.md#颜色与状态) | — |
| 只放图标行不行 | [图标与插画 · 使用方式](ICONOGRAPHY.md#使用方式) | IconButton |
| Lucide 默认集里没有需要的图标 | [图标与插画 · 新增图标](ICONOGRAPHY.md#新增图标) | `ExtraIcons` |
| 文件类型、状态用什么图标 | [图标与插画 · 类型、文件与状态图标](ICONOGRAPHY.md#类型文件与状态图标) | ConceptIcon |
| 放 Openflow 标志或供应商标志 | [图标与插画 · 品牌标记](ICONOGRAPHY.md#品牌标记) | `logo_mark` |
| 空状态要不要插画 | [图标与插画 · 插画](ICONOGRAPHY.md#插画) | EmptyState `.art()`、GenerativeArt |

### 组件与状态

| 我要… / 我遇到… | 规则 | 组件 |
| --- | --- | --- |
| 在 Tooltip、Popover、Dialog、Toast 之间选 | [交互规范 · 组件选择](UX_GUIDELINES.md#组件选择) | — |
| 选单选、分段、下拉、开关 | [交互规范 · 选择控件](UX_GUIDELINES.md#选择控件) | SegmentedControl |
| 控件的悬停、按下、选中、禁用态 | [交互规范 · 交互状态](UX_GUIDELINES.md#交互状态) | Surface、Row、IconButton |
| 做表单：标签位置、校验时机、保存 | [交互规范 · 表单](UX_GUIDELINES.md#表单) | Field、FormSection、FormActions |
| 做弹窗 | [交互规范 · 弹窗结构](UX_GUIDELINES.md#弹窗结构) | AppDialog |
| 空、加载、错误、成功状态 | [交互规范 · 空、加载、错误与成功](UX_GUIDELINES.md#空加载错误与成功) | EmptyState、InlineAlert、Skeleton |
| 列表、表格还是卡片 | [交互规范 · 列表、表格与卡片](UX_GUIDELINES.md#列表表格与卡片) | Row、SimpleTable、Surface |
| 状态点、计数、徽标 | [通用模式 · 徽标、计数与状态点](PATTERNS.md#徽标计数与状态点) | StatusDot、StatusBadge、CountBadge |
| 标签、Chip、@ 提及 | [通用模式 · 标签与 Chip](PATTERNS.md#标签与-chip) | Kit `Tag` |
| 工作区、项目、供应商的标识 | [通用模式 · 身份标识](PATTERNS.md#身份标识) | — |
| 加一张图表 | [通用模式 · 图表](PATTERNS.md#图表) | Kit `chart` |

### 集合与操作

| 我要… / 我遇到… | 规则 | 组件 |
| --- | --- | --- |
| 加搜索、筛选、排序 | [通用模式 · 搜索、筛选与排序](PATTERNS.md#搜索筛选与排序) | FilterBar、SearchField |
| 列表有几千项 | [通用模式 · 长列表与分页](PATTERNS.md#长列表与分页) | `uniform_list`、`list`、Kit `DataTable` |
| 支持多选和批量删除 | [通用模式 · 多选与批量操作](PATTERNS.md#多选与批量操作) | SelectionBar、HoldToConfirmButton |
| 支持拖拽排序或拖入 | [通用模式 · 拖放](PATTERNS.md#拖放)、[媒体呈现 · 拖放](MEDIA.md#拖放) | DropZone |
| 删除东西：确认还是撤销 | [交互规范 · 破坏性操作](UX_GUIDELINES.md#破坏性操作)、[通用模式 · 撤销与重做](PATTERNS.md#撤销与重做) | HoldToConfirmButton、Toast、AppDialog |
| 右键菜单里放什么、什么顺序 | [通用模式 · 右键菜单](PATTERNS.md#右键菜单) | AppMenuItem |
| 加快捷键、显示快捷键 | [交互规范 · 键盘与无障碍](UX_GUIDELINES.md#键盘与无障碍)、[通用模式 · 快捷键与命令面板](PATTERNS.md#快捷键与命令面板) | Kit `Kbd` |
| 让新命令能在命令面板里找到 | [通用模式 · 命令面板条目](PATTERNS.md#命令面板条目) | — |
| 选文件或文件夹 | [通用模式 · 文件与文件夹选择](PATTERNS.md#文件与文件夹选择) | 系统对话框、MediaGrid 选择器 |

### 媒体

| 我要… / 我遇到… | 规则 | 组件 |
| --- | --- | --- |
| 缩略图该裁切还是完整显示 | [媒体呈现 · 缩略图与比例](MEDIA.md#缩略图与比例) | MediaFrame |
| 某个场景下缩略图多大 | [媒体呈现 · 尺寸](MEDIA.md#尺寸) | MediaFrame |
| 缩略图发虚 | [媒体呈现 · 尺寸](MEDIA.md#尺寸)（解码尺寸） | MediaFrame |
| 手机照片横着显示 | [媒体呈现 · 能力边界](MEDIA.md#gpui-能力)（EXIF 方向） | MediaFrame |
| 网格、等高行还是列表；密度 | [媒体呈现 · 视图与密度](MEDIA.md#视图与密度) | MediaGrid |
| 图片还没加载 / 加载失败 / 文件丢失 | [媒体呈现 · 加载](MEDIA.md#加载)、[异常状态](MEDIA.md#异常状态) | MediaFrame |
| AI 正在生成、排队、失败 | [媒体呈现 · AI 生成状态](MEDIA.md#ai-生成状态) | GenerationFrame |
| 做大图预览、缩放、上一张下一张 | [媒体呈现 · 预览与查看器](MEDIA.md#预览与查看器) | MediaViewer |
| 比较两张图 | [媒体呈现 · 对比](MEDIA.md#对比) | CompareView |
| 播放视频、悬停预览、自动播放 | [媒体呈现 · 视频](MEDIA.md#视频) | VideoPlayer |
| 播放音频、波形、切页后继续播放 | [媒体呈现 · 音频](MEDIA.md#音频) | Waveform、MiniPlayer |
| 选择解码库、接入平台媒体栈、决定何时用 FFmpeg | [媒体呈现 · 播放后端](MEDIA.md#播放后端) | VideoPlayer、AudioPlayer |
| 显示尺寸、时长、模型、提示词 | [媒体呈现 · 元数据](MEDIA.md#元数据) | MediaInfo |
| 透明图片、背景色、颜色准不准 | [媒体呈现 · 背景、透明与色彩](MEDIA.md#背景透明与色彩) | `media_backdrop()` |
| 图片多了很卡 | [媒体呈现 · 性能](MEDIA.md#性能) | `ThumbnailCache` |
| 附件在输入框里怎么显示 | [媒体呈现 · 尺寸](MEDIA.md#尺寸) | AttachmentChip |

### 任务、AI 与错误

| 我要… / 我遇到… | 规则 | 组件 |
| --- | --- | --- |
| 一个操作要等几秒或几分钟 | [通用模式 · 长任务与队列](PATTERNS.md#长任务与队列) | MultiStateButton、StageProgress、TaskCenter |
| 取消、重试、排队 | [通用模式 · 长任务与队列](PATTERNS.md#长任务与队列) | TaskCenter |
| 任务完成了要不要通知 | [通用模式 · 长任务与队列](PATTERNS.md#长任务与队列)、[交互规范 · 通知](UX_GUIDELINES.md#通知横幅与状态) | Toast |
| 流式输出、思考、工具调用 | [通用模式 · AI 对话](PATTERNS.md#ai-对话) | — |
| 显示模型、用量、费用 | [通用模式 · AI 对话](PATTERNS.md#ai-对话) | — |
| 供应商报错、限流、密钥失效 | [通用模式 · 错误类别](PATTERNS.md#错误类别) | InlineAlert |
| 离线、无权限、磁盘满 | [通用模式 · 错误类别](PATTERNS.md#错误类别) | InlineAlert、ErrorCenter |
| 显示 Markdown、代码块、长文本 | [通用模式 · 文本渲染](PATTERNS.md#文本渲染) | Kit `TextView` |
| 名称太长被截断 | [通用模式 · 文本渲染](PATTERNS.md#文本渲染) | Tooltip |
| 画布上选择、吸附、缩放、小地图 | [通用模式 · 画布交互](PATTERNS.md#画布交互) | `node_graph` |
| 想开第二个窗口 | [通用模式 · 多窗口](PATTERNS.md#多窗口) | — |
| 动画或列表掉帧 | [通用模式 · 性能预算](PATTERNS.md#性能预算) | `crates/ui/src/perf.rs` |

### 文案与格式

| 我要… / 我遇到… | 规则 | 组件 |
| --- | --- | --- |
| 写按钮文字 | [文案与格式 · 按钮与操作](WRITING.md#按钮与操作) | — |
| 写错误信息 | [文案与格式 · 错误信息](WRITING.md#错误信息) | InlineAlert |
| 写空状态 | [文案与格式 · 空状态](WRITING.md#空状态) | EmptyState |
| 写删除确认 | [文案与格式 · 确认](WRITING.md#确认) | AppDialog、HoldToConfirmButton |
| 不确定某个概念叫什么 | [文案与格式 · 术语](WRITING.md#术语) | — |
| 格式化大小、时长、日期、相对时间、费用 | [文案与格式 · 数据格式](WRITING.md#数据格式) | `crate::format` |
| 英文版按钮放不下 | [文案与格式 · 中英文差异与文本扩展](WRITING.md#中英文差异与文本扩展) | — |
| 语气该正式还是温暖 | [文案与格式 · 语气](WRITING.md#语气) | — |

### 评审与约束

| 我要… / 我遇到… | 规则 | 组件 |
| --- | --- | --- |
| 评审一个界面改动 | [评审清单](REVIEW_CHECKLIST.md) | — |
| 编码代理写界面代码前该读什么 | `crates/ui/AGENTS.md`、`.agents/skills/openflow-ui/SKILL.md` | — |
| 风格检查测试报错 | [评审清单](REVIEW_CHECKLIST.md)（标 [机检] 的条目） | `crates/ui/tests/style_hygiene.rs` |
